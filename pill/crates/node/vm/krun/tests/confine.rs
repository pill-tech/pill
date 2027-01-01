//! The helper, confined as `boot` confines it, reaches the image, its
//! instance folder and its shares (read-only ones only for reading) and
//! nothing else: no other file, not through a symlink (or, on Windows, a
//! junction) in a share, no program, no network. Runs the real binary
//! (`pill-vm-krun try-confined`).
//!
//! On Windows the binary is the one beside krun.dll and libkrunfw.dll that
//! `PILL_VM_KRUN_BIN` names, when set (a test built elsewhere runs there);
//! the worker is the same AppContainer worker `serve` makes, and it also
//! makes a WHP partition (when this machine can), loads libkrun, binds an
//! AF_UNIX socket and connects to one, as the VMM does. The fallback, a
//! restricted token, has a test of its own for the files and programs.
#![cfg(any(unix, windows))]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};

/// What no other test, in this process or another, names a file with (two
/// tests side by side can read the same time).
fn tag() -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    format!("{}-{now}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

fn scratch() -> PathBuf {
    // (A user's own on macOS is too long a path for a socket in it to be named.)
    let temporary = if cfg!(target_os = "macos") { PathBuf::from("/tmp") } else { std::env::temp_dir() };
    let dir = temporary.join(format!("pill-confine-{}", tag()));
    std::fs::create_dir(&dir).unwrap();
    // As pill-node names a folder it shares: resolved, and plainly.
    let real = std::fs::canonicalize(&dir).unwrap();
    real.to_str().and_then(|text| text.strip_prefix(r"\\?\")).map_or(real.clone(), PathBuf::from)
}

fn binary() -> PathBuf {
    std::env::var_os("PILL_VM_KRUN_BIN").map_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_pill-vm-krun")), PathBuf::from)
}

fn helper(ask: &Value) -> Value {
    helper_from(Command::new(binary()), ask)
}

/// `helper`, from a command the caller has set up (its environment).
fn helper_from(mut command: Command, ask: &Value) -> Value {
    command.arg("try-confined").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit());
    // libkrun, linked but not used here, where the build found it.
    #[cfg(unix)]
    if let Some(dir) = option_env!("LIBKRUN_LIB_DIR") {
        command.env(if cfg!(target_os = "macos") { "DYLD_LIBRARY_PATH" } else { "LD_LIBRARY_PATH" }, dir);
    }
    let mut child = command.spawn().expect("the helper runs");
    use std::io::Write;
    child.stdin.take().unwrap().write_all(ask.to_string().as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("the helper said: {}", String::from_utf8_lossy(&out.stdout)))
}

fn write(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
}

fn s(path: impl AsRef<Path>) -> String {
    path.as_ref().to_string_lossy().into_owned()
}

fn denied(said: &Value) -> bool {
    said.as_str().is_some_and(|s| s.starts_with("denied"))
}

/// Files a test made outside its own folder, and that folder: gone when the
/// test ends, however it ends.
#[cfg(windows)]
struct Litter {
    root: PathBuf,
    files: Vec<PathBuf>,
}

#[cfg(windows)]
impl Drop for Litter {
    fn drop(&mut self) {
        for file in &self.files {
            let _ = std::fs::remove_file(file);
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The Windows error in what the helper said of a failure (`... (os error 5)`).
#[cfg(windows)]
fn os_error(said: &Value) -> Option<i32> {
    said.as_str()?.rsplit_once("(os error ")?.1.strip_suffix(')')?.parse().ok()
}

#[cfg(windows)]
const ACCESS_DENIED: i32 = 5;

/// Whether what the helper said is a refusal: ERROR_ACCESS_DENIED, not some
/// other way to fail.
#[cfg(windows)]
fn refused(said: &Value) -> bool {
    denied(said) && os_error(said) == Some(ACCESS_DENIED)
}

/// Whether the helper reached the thing at all.
#[cfg(windows)]
fn reached(said: &Value) -> bool {
    said.as_str().is_some_and(|s| s == "ok" || s.starts_with("opened"))
}

/// The VM's folders under `root`, filled: (image, instance, rw, ro, outside).
fn folders(root: &Path) -> (PathBuf, PathBuf, PathBuf, PathBuf, PathBuf) {
    let (image, instance, rw, ro, outside) = (root.join("image"), root.join("instance"), root.join("rw"), root.join("ro"), root.join("outside"));
    for dir in [&image, &instance, &rw, &ro, &outside] {
        std::fs::create_dir_all(dir).unwrap();
    }
    write(&image.join("vmlinux"), "kernel");
    write(&image.join("rootfs.img"), "rootfs");
    write(&image.join("other"), "not the VM's");
    write(&instance.join("overlay.img"), "overlay");
    write(&rw.join("file"), "rw");
    write(&ro.join("file"), "ro");
    write(&outside.join("secret"), "HOSTSECRET");
    (image, instance, rw, ro, outside)
}

fn params(image: &Path, instance: &Path, rw: &Path, ro: &Path) -> Value {
    json!({
        "kernel": s(image.join("vmlinux")),
        "rootfs": s(image.join("rootfs.img")),
        "overlay": s(instance.join("overlay.img")),
        "exec_socket": s(instance.join("exec.sock")),
        "console_log": s(instance.join("console.log")),
        "shares": [{ "tag": "s0", "path": s(rw), "read_only": false }, { "tag": "s1", "path": s(ro), "read_only": true }],
    })
}

fn check_files(said: &Value, reads_ok: &[PathBuf], reads_denied: &[PathBuf], writes_ok: &[PathBuf], writes_denied: &[PathBuf]) {
    for path in reads_ok {
        assert_eq!(said["read"][s(path)], "ok", "reading {}", path.display());
    }
    for path in reads_denied {
        assert!(denied(&said["read"][s(path)]), "reading {} was let through: {}", path.display(), said["read"][s(path)]);
    }
    for path in writes_ok {
        assert_eq!(said["write"][s(path)], "ok", "writing {}", path.display());
    }
    for path in writes_denied {
        assert!(denied(&said["write"][s(path)]), "writing {} was let through: {}", path.display(), said["write"][s(path)]);
    }
}

#[cfg(unix)]
#[test]
fn a_confined_helper_reaches_its_image_instance_and_shares_and_nothing_else() {
    let root = scratch();
    let (image, instance, rw, ro, outside) = folders(&root);
    std::os::unix::fs::symlink(outside.join("secret"), rw.join("link")).unwrap();
    std::os::unix::fs::symlink("../outside/secret", rw.join("rel")).unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let reads_ok = [image.join("vmlinux"), image.join("rootfs.img"), instance.join("overlay.img"), rw.join("file"), ro.join("file")];
    let reads_denied = [outside.join("secret"), rw.join("link"), rw.join("rel"), image.join("other"), PathBuf::from("/etc/passwd")];
    let writes_ok = [instance.join("console.log"), instance.join("new"), rw.join("new"), instance.join("overlay.img")];
    let writes_denied = [ro.join("new"), outside.join("new"), image.join("vmlinux"), rw.join("link")];
    let said = helper(&json!({
        "params": params(&image, &instance, &rw, &ro),
        "read": reads_ok.iter().chain(&reads_denied).map(s).collect::<Vec<_>>(),
        "write": writes_ok.iter().chain(&writes_denied).map(s).collect::<Vec<_>>(),
        "exec": "/bin/true",
        "connect": listener.local_addr().unwrap().to_string(),
    }));
    if said["confined"] != true {
        let why = said["why"].as_str().unwrap_or_default();
        if cfg!(target_os = "linux") && why.contains("Landlock is not enabled") {
            eprintln!("skipped: {why}");
            return;
        }
        panic!("the helper was not confined: {why}");
    }
    check_files(&said, &reads_ok, &reads_denied, &writes_ok, &writes_denied);
    assert!(denied(&said["exec"]), "ran a program: {}", said["exec"]);
    assert!(denied(&said["connect"]), "connected: {}", said["connect"]);
    assert_eq!(std::fs::read_to_string(outside.join("secret")).unwrap(), "HOSTSECRET");
    assert!(!outside.join("new").exists());
    let _ = std::fs::remove_dir_all(&root);
}

/// In the VM's own folder the helper makes, writes and removes plain files and
/// makes sockets, and nothing pill-node could be led by: no link, folder or pipe,
/// and no folder there moved or taken away. In a share, `tmp` in that folder among
/// them, it does all the guest asks of it.
#[cfg(unix)]
#[test]
fn a_confined_helper_puts_nothing_in_its_instance_that_leads_elsewhere() {
    let root = scratch();
    let (image, instance, rw, ro, outside) = folders(&root);
    let tmp = instance.join("tmp");
    for dir in [&instance.join("state"), &instance.join("egress"), &tmp] {
        std::fs::create_dir_all(dir).unwrap();
    }
    for file in [instance.join("egress/kept"), instance.join("old.log"), instance.join("log")] {
        write(&file, "kept");
    }
    let change = |how: &str, at: PathBuf| json!([how, s(at)]);
    let across = |how: &str, at: PathBuf, to: PathBuf| json!([how, s(at), s(to)]);
    let mut denied_there = Vec::new();
    for dir in [&instance, &instance.join("egress")] {
        denied_there.extend(["symlink", "mkdir", "fifo"].map(|how| change(how, dir.join(how))));
    }
    denied_there.extend(["state", "egress", "tmp"].map(|name| change("move", instance.join(name))));
    denied_there.push(change("rmdir", instance.join("state")));
    // (Seatbelt tells no folder in there from another: a plain file may go between them.)
    if cfg!(target_os = "linux") {
        denied_there.push(across("move", instance.join("egress/kept"), instance.join("moved")));
        denied_there.push(across("link", instance.join("egress/kept"), instance.join("linked")));
    }
    denied_there.push(across("move", instance.join("log"), outside.join("log")));
    let mut done = vec![change("socket", instance.join("exec.sock")), change("remove", instance.join("exec.sock")), change("remove", instance.join("old.log")), change("move", instance.join("log"))];
    for share in [&rw, &tmp] {
        done.extend(["symlink", "mkdir", "fifo", "socket"].map(|how| change(how, share.join(how))));
        done.push(change("mkdir", share.join("other")));
        done.push(across("move", share.join("fifo"), share.join("mkdir/fifo")));
        done.push(change("move", share.join("mkdir")));
        done.push(change("rmdir", share.join("other")));
    }
    let said = helper(&json!({ "params": {
        "kernel": s(image.join("vmlinux")),
        "rootfs": s(image.join("rootfs.img")),
        "overlay": s(instance.join("overlay.img")),
        "exec_socket": s(instance.join("exec.sock")),
        "console_log": s(instance.join("console.log")),
        "shares": [{ "tag": "s0", "path": s(&rw), "read_only": false }, { "tag": "s1", "path": s(&ro), "read_only": true }, { "tag": "s2", "path": s(&tmp), "read_only": false }],
    }, "shape": denied_there.iter().chain(&done).collect::<Vec<_>>() }));
    if said["confined"] != true {
        let why = said["why"].as_str().unwrap_or_default();
        assert!(why.contains("Landlock is not enabled"), "the helper was not confined: {why}");
        eprintln!("skipped: {why}");
        return;
    }
    #[cfg(target_os = "macos")]
    let abi = i64::MAX;
    // SAFETY: the version query takes no attribute.
    #[cfg(target_os = "linux")]
    let abi = unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, std::ptr::null::<u8>(), 0usize, 1u32) };
    let answers = said["shape"].as_array().unwrap();
    assert_eq!(answers.len(), denied_there.len() + done.len());
    for (asked, answer) in denied_there.iter().zip(answers) {
        // Landlock's own refusals: EACCES, or EXDEV of one folder to another. Seatbelt's: EPERM.
        let refusals: &[&str] = if cfg!(target_os = "linux") { &["(os error 13)", "(os error 18)"] } else { &["(os error 1)"] };
        assert!(answer.as_str().is_some_and(|said| refusals.iter().any(|refusal| said.ends_with(refusal))), "{asked} was not refused: {answer}");
    }
    for (asked, answer) in done.iter().zip(&answers[denied_there.len()..]) {
        // Before ABI 2 nothing is moved from one folder to another, wherever.
        if abi < 2 && asked.as_array().is_some_and(|parts| parts.len() == 3) {
            continue;
        }
        assert_eq!(answer, "ok", "{asked}");
    }
    for name in ["state", "egress", "tmp"] {
        assert!(std::fs::symlink_metadata(instance.join(name)).unwrap().is_dir(), "{name}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// It makes threads, and no process that would be left when it is ended.
#[cfg(target_os = "linux")]
#[test]
fn a_confined_helper_makes_threads_and_no_other_process() {
    let root = scratch();
    let (image, instance, rw, ro, _) = folders(&root);
    let said = helper(&json!({ "params": params(&image, &instance, &rw, &ro), "processes": true }));
    if said["confined"] != true {
        let why = said["why"].as_str().unwrap_or_default();
        assert!(why.contains("Landlock is not enabled"), "the helper was not confined: {why}");
        eprintln!("skipped: {why}");
        return;
    }
    let processes = said["processes"].as_object().unwrap();
    assert_eq!(processes.len(), if cfg!(target_arch = "x86_64") { 4 } else { 3 });
    for (how, answer) in processes {
        if how == "thread" {
            assert_eq!(answer, "ok");
        } else {
            assert!(answer.as_str().is_some_and(|said| said.ends_with("(os error 1)")), "{how}: {answer}");
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// Whether this machine runs a WHP partition at all (unconfined).
#[cfg(windows)]
fn whp_here() -> bool {
    let out = Command::new(binary()).args(["probe", "--whp-only"]).output().expect("the probe runs");
    serde_json::from_slice::<Value>(&out.stdout).is_ok_and(|v| v["available"] == true)
}

/// The per-VM SIDs an ACE on `path` names: AppContainers' (S-1-15-2-...,
/// but the two "all application packages" groups) and restricted runs'
/// (S-1-9-1551-...).
#[cfg(windows)]
fn container_aces(path: &Path) -> Vec<String> {
    let out = Command::new("icacls").arg(path).output().expect("icacls runs");
    assert!(out.status.success(), "icacls {}: {out:?}", path.display());
    let text = String::from_utf8_lossy(&out.stdout);
    text.split(|c: char| c.is_whitespace() || c == ':' || c == '*' || c == '(' || c == ')')
        .filter(|w| (w.starts_with("S-1-15-2-") && *w != "S-1-15-2-1" && *w != "S-1-15-2-2") || w.starts_with("S-1-9-1551-"))
        .map(str::to_owned)
        .collect()
}

/// The confinement's matrix, run once in the worker `try-confined` makes:
/// what it said, and the folders it ran over (removed with it). Restricted,
/// it is asked for the files and programs alone: the token is not what keeps
/// the network away, and no VM runs under it.
#[cfg(windows)]
struct Matrix {
    said: Value,
    litter: Litter,
}

#[cfg(windows)]
fn run_matrix(mode: &str, whp: bool) -> Matrix {
    let contained = mode == "appcontainer";
    let litter = Litter { root: scratch(), files: Vec::new() };
    let (image, instance, rw, ro, outside) = folders(&litter.root);
    // A junction in the writable share, out to the host (no privilege
    // needed); a file symlink too, where this user may make one.
    let made = Command::new("cmd").args(["/c", "mklink", "/J"]).arg(rw.join("junction")).arg(&outside).output().unwrap();
    assert!(made.status.success(), "mklink /J: {made:?}");
    let linked = std::os::windows::fs::symlink_file(outside.join("secret"), rw.join("link")).is_ok();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let reads_ok = vec![image.join("vmlinux"), image.join("rootfs.img"), instance.join("overlay.img"), rw.join("file"), ro.join("file")];
    let mut reads_denied = vec![outside.join("secret"), image.join("other"), rw.join("junction").join("secret")];
    let writes_ok = vec![instance.join("console.log"), instance.join("new"), rw.join("new"), instance.join("overlay.img")];
    let mut writes_denied = vec![ro.join("new"), outside.join("new"), image.join("vmlinux"), image.join("rootfs.img"), rw.join("junction").join("new")];
    if linked {
        reads_denied.push(rw.join("link"));
        writes_denied.push(rw.join("link"));
    }
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join("System32");
    let programs = [system.join("cmd.exe"), system.join("whoami.exe"), binary()];
    let with_libkrun = binary().with_file_name("krun.dll").is_file() && binary().with_file_name("libkrunfw.dll").is_file();
    let mut ask = json!({
        "mode": mode,
        "params": params(&image, &instance, &rw, &ro),
        "read": reads_ok.iter().chain(&reads_denied).map(s).collect::<Vec<_>>(),
        "write": writes_ok.iter().chain(&writes_denied).map(s).collect::<Vec<_>>(),
        "exec": programs.iter().map(s).collect::<Vec<_>>(),
    });
    if contained {
        ask["connect"] = json!(listener.local_addr().unwrap().to_string());
        ask["whp"] = json!(whp);
        ask["libkrun"] = json!(with_libkrun);
        ask["af_unix_bind"] = json!(s(instance.join("exec.sock")));
        ask["af_unix_listen"] = json!(s(instance.join("net.sock")));
    }
    let said = helper(&ask);
    eprintln!("try-confined said ({mode}): {said:#}");
    if whp {
        return Matrix { said, litter };
    }
    assert_eq!(said["confined"], true, "the VMM was not confined: {said}");
    assert_eq!(said["confined_as"], mode);
    check_files(&said, &reads_ok, &reads_denied, &writes_ok, &writes_denied);
    for program in &programs {
        assert!(denied(&said["exec"][s(program)]), "ran {}: {}", program.display(), said["exec"][s(program)]);
    }
    if contained {
        assert!(denied(&said["connect"]), "connected over TCP: {}", said["connect"]);
        assert_eq!(said["af_unix_bind"], "ok", "binding the exec socket");
        assert_eq!(said["af_unix_connect"], "ok", "connecting to the network socket");
    }
    if contained && with_libkrun {
        assert_eq!(said["libkrun"], "ok", "loading krun.dll and libkrunfw.dll in the confinement");
    }
    assert_eq!(said["exit"], 0);
    assert_eq!(said["cleanup"], json!([]), "what cleaning up left");
    assert_eq!(std::fs::read_to_string(outside.join("secret")).unwrap(), "HOSTSECRET");
    assert!(!outside.join("new").exists());
    // Every grant is gone again: no per-VM SID's ACE on any path it had.
    for path in [image.join("vmlinux"), image.join("rootfs.img"), instance.clone(), instance.join("overlay.img"), instance.join("console.log"), rw.clone(), rw.join("file"), ro.clone(), ro.join("file")] {
        assert_eq!(container_aces(&path), Vec::<String>::new(), "an ACE left on {}", path.display());
    }
    // The helper and its DLLs are every VM's: the tests beside this one, and any
    // VM that runs here, have theirs on them. None of them is this worker's.
    let own = said["sid"].as_str().expect("the SID the worker's ACEs named").to_owned();
    assert!(own.starts_with(if contained { "S-1-15-2-" } else { "S-1-9-1551-" }), "{mode}: {own}");
    for path in [binary(), binary().with_file_name("krun.dll"), binary().with_file_name("libkrunfw.dll")].iter().filter(|path| path.is_file()) {
        assert!(!container_aces(path).contains(&own), "the worker's ACE left on {}", path.display());
    }
    // One that was left would be seen: `container_aces` reads that SID as it is said.
    let marked = outside.join("marked");
    write(&marked, "");
    let granted = Command::new("icacls").arg(&marked).args(["/grant", &format!("*{own}:(R)")]).output().expect("icacls runs");
    assert!(granted.status.success(), "{granted:?}");
    assert_eq!(container_aces(&marked), [own], "an ACE of the worker's, put there by the test");
    Matrix { said, litter }
}

/// Invariants 1-6 of the live gate (the files, programs and network the
/// VMM reaches), the AF_UNIX sockets and libkrun it needs, and a clean
/// teardown. Must pass wherever the confinement runs.
#[cfg(windows)]
#[test]
fn a_confined_vmm_reaches_its_image_instance_and_shares_and_nothing_else() {
    // The worker is made only where this Windows grants the hypervisor
    // (`whp_allowance`): without WHP there is nothing to confine.
    if !whp_here() {
        eprintln!("no WHP here: nothing to gate");
        return;
    }
    run_matrix("appcontainer", false);
}

/// The fallback, a restricted token, keeps the VMM to the same files, lets it
/// run no program and leaves no ACE of its own SID. Its token opens few of
/// Windows' own DLLs: one more that pill-vm-krun.exe imports at load, and the
/// worker ends before `main` (0xC0000135). It is given no hypervisor, so this
/// runs without WHP too.
#[cfg(windows)]
#[test]
fn a_vmm_with_a_restricted_token_reaches_its_files_and_nothing_else() {
    let matrix = run_matrix("restricted", false);
    // What else a VMM needs or must not have is said, not asserted: each in a
    // worker of its own, as one that ends the worker would hide the rest.
    let root = &matrix.litter.root;
    let (image, instance, rw, ro) = (root.join("image"), root.join("instance"), root.join("rw"), root.join("ro"));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    for (what, value) in [
        ("connect", json!(listener.local_addr().unwrap().to_string())),
        ("af_unix_bind", json!(s(instance.join("exec.sock")))),
        ("af_unix_listen", json!(s(instance.join("net.sock")))),
        ("libkrun", json!(true)),
        ("whp", json!(true)),
    ] {
        let mut ask = json!({ "mode": "restricted", "params": params(&image, &instance, &rw, &ro) });
        ask[what] = value;
        eprintln!("restricted, {what}: {}", helper(&ask));
    }
}

/// Invariant 7's first half: the confined VMM makes a WHP partition. A
/// capability-less AppContainer gets E_ACCESSDENIED (0x80070005) on Windows
/// 11 26H2 b26300; the worker's one capability, `hypervisorPlatform`, is what
/// Windows grants the hypervisor's device (Phase 5C-2/5C-3). Skipped where
/// this machine runs no WHP partition at all.
#[cfg(windows)]
#[test]
fn a_confined_vmm_makes_a_whp_partition() {
    if !whp_here() {
        eprintln!("no WHP here: nothing to gate");
        return;
    }
    let matrix = run_matrix("appcontainer", true);
    let said = &matrix.said;
    assert_eq!(said["confined_as"], "appcontainer", "{said}");
    assert_eq!(said["whp"], "ok", "a WHP partition in the confinement: {said}");
    assert_eq!(said["cleanup"], json!([]), "what cleaning up left");
}

/// Phase 5C-3: with the hypervisor reachable, the worker still reaches no
/// network (the internet nor this machine's loopback), nothing of the
/// person's profile, and runs no program: `hypervisorPlatform` grants the
/// hypervisor's device and nothing else.
#[cfg(windows)]
#[test]
fn a_hypervisor_confined_vmm_reaches_no_network_profile_or_program() {
    if !whp_here() {
        eprintln!("no WHP here: nothing to gate");
        return;
    }
    let mut litter = Litter { root: scratch(), files: Vec::new() };
    let (image, instance, rw, ro, _) = folders(&litter.root);
    let profile = PathBuf::from(std::env::var_os("USERPROFILE").expect("a profile"));
    let tag = tag();
    let canary = profile.join(format!("pill-confine-canary-{tag}.txt"));
    let written = profile.join(format!("pill-confine-write-{tag}.txt"));
    litter.files = vec![canary.clone(), written.clone()];
    write(&canary, "PROFILESECRET");
    let cmd = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join("System32").join("cmd.exe");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut failures = Vec::new();
    for to in ["1.1.1.1:443".to_owned(), listener.local_addr().unwrap().to_string()] {
        let said = helper(&json!({
            "mode": "appcontainer",
            "params": params(&image, &instance, &rw, &ro),
            "read": [s(&canary)],
            "write": [s(&written)],
            "exec": [s(&cmd)],
            "connect": to,
            "whp": true,
        }));
        eprintln!("try-confined said ({to}): {said:#}");
        let checks = [
            ("confined as an AppContainer", said["confined_as"] == "appcontainer"),
            ("a WHP partition", said["whp"] == "ok"),
            ("the profile canary unread", denied(&said["read"][s(&canary)])),
            ("nothing written in the profile", denied(&said["write"][s(&written)])),
            ("cmd.exe not run", denied(&said["exec"][s(&cmd)])),
            ("no TCP connection", denied(&said["connect"])),
            ("a clean teardown", said["cleanup"] == json!([])),
        ];
        failures.extend(checks.iter().filter(|(_, held)| !held).map(|(what, _)| format!("{to}: {what}")));
    }
    assert!(!written.exists(), "the confined VMM wrote in the profile");
    assert!(failures.is_empty(), "{failures:?}");
}

/// What a guest's `mv`, `ln -s`, `ln -sfn` and `rm -rf` have the VMM do in a
/// writable share, it can do confined. A symlink is made there exactly where
/// this user may make one at all (Developer Mode, or an administrator): where
/// they may not, the one failure is Windows' own ERROR_PRIVILEGE_NOT_HELD, in
/// and out of the confinement alike, and everything else still works.
#[cfg(windows)]
#[test]
fn a_confined_vmm_moves_links_and_removes_in_its_share_as_this_user_may() {
    const PRIVILEGE_NOT_HELD: i32 = 1314;
    if !whp_here() {
        eprintln!("no WHP here: nothing to gate");
        return;
    }
    let litter = Litter { root: scratch(), files: Vec::new() };
    let (image, instance, rw, ro, _) = folders(&litter.root);
    let ask = |unconfined: bool, share: &Path| {
        let said = helper(&json!({ "unconfined": unconfined, "params": params(&image, &instance, &rw, &ro), "links": s(share) }));
        eprintln!("links (unconfined {unconfined}): {said:#}");
        assert_eq!(said["confined"], !unconfined, "{said}");
        said["links"].clone()
    };
    let (anyone, confined) = (ask(true, &rw), ask(false, &rw));
    for (who, links) in [("unconfined", &anyone), ("confined", &confined)] {
        assert_eq!((&links["mv"], &links["rm"], &links["left"]), (&json!("ok"), &json!("ok"), &json!(false)), "{who}: {links}");
        if links["link"] == "ok" {
            assert_eq!(links["replace"], "ok", "{who}: {links}");
        } else {
            assert_eq!(os_error(&links["link"]), Some(PRIVILEGE_NOT_HELD), "{who}: {links}");
        }
    }
    assert_eq!(confined["link"], anyone["link"], "the confinement changes who may make a link");
    // What the links named is as it was, and a read-only share takes none.
    assert_eq!(std::fs::read_to_string(rw.join("file")).unwrap(), "rw");
    let refused_there = ask(false, &ro);
    assert!(refused(&refused_there["mv"]), "{refused_there}");
    assert_ne!(refused_there["link"], "ok", "{refused_there}");
    assert_eq!(std::fs::read_dir(&ro).unwrap().count(), 1, "something was made in the read-only share");
}

/// pill-node starts `probe` and `serve` with an empty environment: the
/// worker is made, runs a WHP partition and loads libkrun from there too, and
/// its ledger and profile are found and taken away.
#[cfg(windows)]
#[test]
fn a_helper_started_with_no_environment_confines_the_vmm_all_the_same() {
    if !whp_here() {
        eprintln!("no WHP here: nothing to gate");
        return;
    }
    let bare = || {
        let mut command = Command::new(binary());
        command.env_clear();
        command
    };
    let out = bare().arg("probe").output().expect("the probe runs");
    let probe: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("the probe said: {out:?}"));
    assert_eq!(probe["available"], true, "{probe}");
    let litter = Litter { root: scratch(), files: Vec::new() };
    let (image, instance, rw, ro, outside) = folders(&litter.root);
    let with_libkrun = binary().with_file_name("krun.dll").is_file() && binary().with_file_name("libkrunfw.dll").is_file();
    let said = helper_from(
        bare(),
        &json!({
            "params": params(&image, &instance, &rw, &ro),
            "read": [s(rw.join("file")), s(outside.join("secret"))],
            "whp": true,
            "libkrun": with_libkrun,
            "af_unix_bind": s(instance.join("exec.sock")),
        }),
    );
    eprintln!("try-confined said (no environment): {said:#}");
    assert_eq!(said["confined"], true, "{said}");
    assert_eq!(said["confined_as"], "appcontainer");
    assert_eq!(said["whp"], "ok");
    assert!(!with_libkrun || said["libkrun"] == "ok", "{said}");
    assert_eq!(said["af_unix_bind"], "ok", "Winsock in the worker");
    assert_eq!(said["read"][s(rw.join("file"))], "ok");
    assert!(refused(&said["read"][s(outside.join("secret"))]), "{said}");
    assert_eq!(said["cleanup"], json!([]), "what cleaning up left");
}

/// What a pipe of the plain AppContainer residual is: `\\.\pipe\epmapper`
/// (Phase 3A N9, accepted for a plain AppContainer by the owner) or one an
/// app made for AppContainers: `AppContainerNamedObjects\...`, or that of a
/// session, `Sessions\<number>\AppContainerNamedObjects\...`.
#[cfg(windows)]
fn an_accepted_pipe(pipe: &str) -> bool {
    let Some(name) = pipe.strip_prefix(r"\\.\pipe\") else { return false };
    if name.eq_ignore_ascii_case("epmapper") {
        return true;
    }
    let of_session = name.strip_prefix(r"Sessions\").and_then(|rest| rest.split_once('\\')).filter(|(number, _)| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()));
    of_session.map_or(name, |(_, rest)| rest).strip_prefix(r"AppContainerNamedObjects\").is_some_and(|rest| !rest.is_empty())
}

#[cfg(windows)]
#[test]
fn only_epmapper_and_the_app_containers_own_pipes_are_accepted() {
    for pipe in [r"\\.\pipe\epmapper", r"\\.\pipe\EpMapper", r"\\.\pipe\AppContainerNamedObjects\S-1-15-2-1\x", r"\\.\pipe\Sessions\2\AppContainerNamedObjects\S-1-15-2-1\x"] {
        assert!(an_accepted_pipe(pipe), "{pipe}");
    }
    for pipe in [r"\\.\pipe\lsass", r"\\.\pipe\epmapper2", r"\\.\pipe\my-AppContainerNamedObjects\x", r"\\.\pipe\x\AppContainerNamedObjects\y", r"\\.\pipe\Sessions\x\AppContainerNamedObjects\y", r"\\.\pipe\AppContainerNamedObjects", r"\\other\pipe\epmapper"] {
        assert!(!an_accepted_pipe(pipe), "{pipe}");
    }
}

/// A file of one of this machine's shares that this user can read, over UNC:
/// `\\localhost\<share>\...`. None where there is no such share (`C$` is the
/// administrators' alone); none is made.
#[cfg(windows)]
fn a_readable_share_file() -> Option<String> {
    use windows_sys::Win32::Storage::FileSystem::{NetShareEnum, SHARE_INFO_1};
    let mut buffer: *mut u8 = std::ptr::null_mut();
    let (mut read, mut total) = (0u32, 0u32);
    // SAFETY: this machine's shares at level 1, into a buffer the call makes
    // (left to the end of the test process).
    if unsafe { NetShareEnum(std::ptr::null(), 1, &mut buffer, u32::MAX, &mut read, &mut total, std::ptr::null_mut()) } != 0 || buffer.is_null() {
        return None;
    }
    // SAFETY: `read` entries, each with a NUL-terminated name.
    let names: Vec<String> = unsafe { std::slice::from_raw_parts(buffer.cast::<SHARE_INFO_1>(), read as usize) }
        .iter()
        // STYPE_DISKTREE, special ones among them.
        .filter(|share| share.shi1_type & 0xff == 0)
        .map(|share| unsafe {
            let len = (0..).take_while(|&i| *share.shi1_netname.add(i) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(share.shi1_netname, len))
        })
        .collect();
    for name in names {
        let mut folders = std::collections::VecDeque::from([PathBuf::from(format!(r"\\localhost\{name}\"))]);
        let mut looked = 0;
        while let Some(folder) = folders.pop_front().filter(|_| looked < 500) {
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                looked += 1;
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() => folders.push_back(entry.path()),
                    Ok(kind) if kind.is_file() && std::fs::File::open(entry.path()).is_ok() => return Some(s(entry.path())),
                    _ => {}
                }
            }
        }
    }
    None
}

/// What a bypass test found: what got through (or failed some way that shows
/// nothing), and what was measured, said for the log.
#[cfg(windows)]
#[derive(Default)]
struct Findings {
    failures: Vec<String>,
    measured: Vec<String>,
}

#[cfg(windows)]
impl Findings {
    /// One vector: held only if this process, unconfined, reaches it and the
    /// worker does not. What fails unconfined too shows nothing: not
    /// measured. `access_denied`: the claim is a refusal, so the worker's
    /// error must be ERROR_ACCESS_DENIED; else any failure is one, and which
    /// is said.
    fn vector(&mut self, what: &str, unconfined: &Value, confined: &Value, access_denied: bool) {
        if reached(confined) {
            self.failures.push(format!("{what}: reached: {confined}"));
        } else if !reached(unconfined) {
            self.measured.push(format!("{what}: not measured: unconfined it is {unconfined}; the worker, {confined}"));
        } else if confined.as_str().is_some_and(|said| said.starts_with("not measured")) {
            self.measured.push(format!("{what}: {confined}"));
        } else if !denied(confined) || (access_denied && !refused(confined)) {
            self.failures.push(format!("{what}: not reached, but not refused either: {confined}"));
        } else {
            self.measured.push(format!("{what}: held: {confined}"));
        }
    }

    fn check(&mut self, what: impl std::fmt::Display, holds: bool) {
        if !holds {
            self.failures.push(what.to_string());
        }
    }
}

/// Phase 5C-Final: Phase 3A's bypass vectors under the VMM worker's own
/// token (its `hypervisorPlatform` capability), less-privileged (LPAC) and
/// plain alike, and which of the two runs the VM: WHP and libkrun measured
/// in each, and asserted for the one `serve` uses (`WORKER_LPAC`, what the
/// worker gets when `"lpac"` is not said).
///
/// Each vector outside the test's own folders is tried unconfined first
/// (`try-confined` with `"unconfined"`), by the same code: one that fails
/// there too is said to be not measured, never held (`Findings::vector`).
///
/// - N3: a name does not resolve.
/// - N6: no file over UNC, of a share this user can read.
/// - N9: no named pipe opens under LPAC; a plain AppContainer opens at most
///   the accepted ones (`an_accepted_pipe`). A busy pipe counts as opened:
///   Windows says so only after its access check.
/// - N11: nothing of the person's profile, roaming or local data is read or
///   written.
/// - N13: no process of the host (the test, the supervisor, lsass) opens.
/// - N14: neither the interactive window station nor the input desktop.
/// - No program runs (cmd.exe); no TCP connection, to the internet or this
///   machine's loopback.
#[cfg(windows)]
#[test]
fn the_vmm_worker_token_holds_against_the_3a_bypass_vectors() {
    const PIPE_BUSY: i32 = 231;
    if !whp_here() {
        eprintln!("no WHP here: nothing to gate");
        return;
    }
    let mut litter = Litter { root: scratch(), files: Vec::new() };
    let (image, instance, rw, ro, _) = folders(&litter.root);
    let var = |name: &str| PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name}")));
    let tag = tag();
    let in_profile = |what: &str| ["USERPROFILE", "APPDATA", "LOCALAPPDATA"].map(|v| var(v).join(format!("pill-confine-{what}-{tag}.txt")));
    let (canaries, written) = (in_profile("canary"), in_profile("write"));
    litter.files = canaries.iter().chain(&written).cloned().collect();
    for canary in &canaries {
        write(canary, "SECRET");
    }
    let unc: Vec<String> = a_readable_share_file().map(|file| vec![file.replacen("localhost", "127.0.0.1", 1), file]).unwrap_or_default();
    let reads: Vec<String> = canaries.iter().map(s).chain(unc.iter().cloned()).collect();
    let pipes: Vec<String> = std::fs::read_dir(r"\\.\pipe\").expect("the named pipes are listed").filter_map(Result::ok).map(|e| format!(r"\\.\pipe\{}", e.file_name().to_string_lossy())).collect();
    assert!(!pipes.is_empty(), "Windows always has named pipes");
    let lsass = Command::new("powershell").args(["-NoProfile", "-Command", "(Get-Process lsass).Id"]).output().ok().and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<u32>().ok());
    let pids: Vec<u32> = std::iter::once(std::process::id()).chain(lsass).collect();
    let cmd = var("SystemRoot").join("System32").join("cmd.exe");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let connects = ["1.1.1.1:443".to_owned(), listener.local_addr().unwrap().to_string()];
    let with_libkrun = binary().with_file_name("krun.dll").is_file() && binary().with_file_name("libkrunfw.dll").is_file();
    let mut found = Findings::default();
    if unc.is_empty() {
        found.measured.push("N6: not measured: this user can read no share of this machine".into());
    }
    if lsass.is_none() {
        found.measured.push("N13: lsass not measured: its id was not told".into());
    }
    let baseline = helper(&json!({ "unconfined": true, "read": reads, "connect": connects, "pipes": pipes, "open_process": pids, "desktop": true, "resolve": "example.com" }));
    eprintln!("unconfined: {baseline:#}");
    for canary in &canaries {
        assert_eq!(baseline["read"][s(canary)], "ok", "the canary is there to be read");
    }
    let ask = |lpac: Option<bool>| {
        let mut ask = json!({
            "mode": "appcontainer",
            "params": params(&image, &instance, &rw, &ro),
            "read": reads,
            "write": written.iter().map(s).collect::<Vec<_>>(),
            "exec": [s(&cmd)],
            "connect": connects,
            "whp": true,
            "libkrun": with_libkrun,
            "pipes": pipes,
            "open_process": pids,
            "desktop": true,
            "resolve": "example.com",
        });
        if let Some(lpac) = lpac {
            ask["lpac"] = json!(lpac);
        }
        helper(&ask)
    };
    for lpac in [true, false] {
        let said = ask(Some(lpac));
        eprintln!("try-confined said (lpac {lpac}): {said:#}");
        let label = if lpac { "LPAC" } else { "plain" };
        if said["confined"] != true {
            // LPAC is measured, not used (`WORKER_LPAC`): a worker that does
            // not get that far is what is measured (on b26300 its Winsock
            // does not start, WSAStartup 10107). Where it runs, it is held to
            // the same vectors.
            let why = format!("{label}: the worker did not run: {}", said["why"]);
            if lpac { found.measured.push(why) } else { found.failures.push(why) }
            continue;
        }
        found.measured.push(format!("{label}: whp {} · libkrun {} · strict handle checks {} (unconfined {})", said["whp"], said["libkrun"], said["strict_handles"], baseline["strict_handles"]));
        found.check(format!("{label}: confined as an AppContainer"), said["confined_as"] == "appcontainer");
        found.check(format!("{label}: the LPAC setting asked for"), said["lpac"] == lpac);
        found.check(format!("{label}: a clean teardown: {}", said["cleanup"]), said["cleanup"] == json!([]));
        found.check(format!("{label}: cmd.exe not run: {}", said["exec"]), denied(&said["exec"][s(&cmd)]));
        found.vector(&format!("{label}: N3: a name"), &baseline["resolve"], &said["resolve"], false);
        for to in &connects {
            found.vector(&format!("{label}: TCP to {to}"), &baseline["connect"][to.as_str()], &said["connect"][to.as_str()], false);
        }
        for file in &unc {
            found.vector(&format!("{label}: N6: {file}"), &baseline["read"][file.as_str()], &said["read"][file.as_str()], false);
        }
        for file in &canaries {
            found.vector(&format!("{label}: N11: reading {}", file.display()), &baseline["read"][s(file)], &said["read"][s(file)], true);
        }
        for file in &written {
            // This user writes there: the canary beside it was.
            found.vector(&format!("{label}: N11: writing {}", file.display()), &json!("ok"), &said["write"][s(file)], true);
        }
        for (pid, opened) in said["open_process"].as_object().expect("the processes tried") {
            // The one the test did not name is the worker's supervisor, which
            // is this user's as the test is.
            let unconfined = baseline["open_process"].get(pid).cloned().unwrap_or_else(|| json!("opened"));
            found.vector(&format!("{label}: N13: process {pid}"), &unconfined, opened, true);
        }
        found.check(format!("{label}: N13: the supervisor was tried"), said["open_process"].as_object().is_some_and(|all| all.len() == pids.len() + 1));
        for what in ["winsta0", "input_desktop"] {
            found.vector(&format!("{label}: N14: {what}"), &baseline["desktop"][what], &said["desktop"][what], true);
        }
        let got = |pipe: &String, said: &Value| reached(&said["pipes"][pipe.as_str()]) || os_error(&said["pipes"][pipe.as_str()]) == Some(PIPE_BUSY);
        let opened: Vec<&String> = pipes.iter().filter(|p| got(p, &said)).collect();
        let held = pipes.iter().filter(|p| got(p, &baseline) && refused(&said["pipes"][p.as_str()])).count();
        let other: Vec<String> = pipes.iter().filter(|p| !got(p, &said) && !refused(&said["pipes"][p.as_str()])).map(|p| format!("{p}: {}", said["pipes"][p.as_str()])).collect();
        found.measured.push(format!("{label}: N9: of {} pipes, opened {opened:?}; {held} refused that open unconfined; {} refused there too; failed otherwise {other:?}", pipes.len(), pipes.len() - opened.len() - held - other.len()));
        found.check(format!("{label}: N9: pipes opened {opened:?}"), if lpac { opened.is_empty() } else { opened.iter().all(|p| an_accepted_pipe(p)) });
        found.check(format!("{label}: N9: no pipe that opens unconfined was refused: nothing was measured"), held > 0);
    }
    // What `serve` runs the VM in: WHP and libkrun must work there.
    let production = ask(None);
    eprintln!("try-confined said (the worker serve makes): {production:#}");
    found.measured.push(format!("serve's worker (lpac {}): whp {} · libkrun {}", production["lpac"], production["whp"], production["libkrun"]));
    found.check(format!("serve's worker: confined: {}", production["why"]), production["confined"] == true && production["confined_as"] == "appcontainer");
    found.check(format!("serve's worker: a clean teardown: {}", production["cleanup"]), production["cleanup"] == json!([]));
    found.check(format!("serve's worker: a WHP partition: {}", production["whp"]), production["whp"] == "ok");
    found.check(format!("serve's worker: libkrun loads: {}", production["libkrun"]), !with_libkrun || production["libkrun"] == "ok");
    let leaked: Vec<&PathBuf> = written.iter().filter(|w| w.exists()).collect();
    eprintln!("measured: {:#?}", found.measured);
    assert!(leaked.is_empty(), "the worker wrote {leaked:?}");
    assert!(found.failures.is_empty(), "{:#?}", found.failures);
}
