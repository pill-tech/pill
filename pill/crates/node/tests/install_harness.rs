//! `pill-node install-harness antigravity [--dir <path>]`, what the hub's
//! warm base runs before it is saved: Antigravity's adapter in the adapters
//! folder a sandbox server reads, and nothing of a node (no id, no key, no
//! store) anywhere.
//!
//! The live test fetches google's real archives (about 450 MB, 1.4 GB
//! unpacked), installs them as an image would bake them, links them as a
//! sandbox server does and starts the linked server:
//! `PILL_LIVE_AGY_INSTALL=1 cargo test -p pill-node --test install_harness -- --ignored`.

#[cfg(unix)]
#[path = "common/files.rs"]
mod files;
#[cfg(unix)]
use files::write_executable;

use std::path::{Path, PathBuf};
use std::process::Command;

const NODE: &str = env!("CARGO_BIN_EXE_pill-node");

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pill-install-harness-{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// `pill-node` with nothing of the caller's environment but `PATH`, with
/// `home` as its `HOME` and `data` as the node's folder.
fn node(home: &Path, data: &Path) -> Command {
    let mut cmd = Command::new(NODE);
    cmd.env_clear().env("PATH", std::env::var_os("PATH").unwrap_or_default()).env("HOME", home).env("PILL_NODE_DATA", data);
    // Never the host's own image folder (a sandbox's baked adapters): one beside the test's, never made.
    cmd.env("PILL_SYSTEM_ADAPTERS_DIR", home.with_file_name("no-image-adapters"));
    cmd.env("PILL_SYSTEM_HARNESSES_DIR", home.with_file_name("no-image-harnesses"));
    cmd
}

/// Every file and folder under `dir`, relative to it.
fn everything(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(at) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&at) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            out.push(path.strip_prefix(dir).unwrap().to_string_lossy().into_owned());
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                stack.push(path);
            }
        }
    }
    out.sort();
    out
}

/// One of Antigravity's two downloads as pinned for this platform.
struct AgyPin {
    version: String,
    entry: String,
    sha512: String,
}

/// What `pill/packaging/harness-pins.json` pins of the archive `name` for
/// this platform (the harness crate's own pins are held to that file by its
/// `harness_contracts` test). None: a platform Antigravity has no build for.
fn agy_pin(name: &str) -> Option<AgyPin> {
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        "linux" => "linux",
        _ => return None,
    };
    let pins: serde_json::Value = serde_json::from_str(pill_node::harness_install::HARNESS_PINS_JSON).unwrap();
    let pinned = pins["harnesses"]["antigravity"]["install"]["pinned"].as_array().unwrap();
    let archive = pinned.iter().find(|one| one["name"] == name).unwrap_or_else(|| panic!("harness-pins.json pins {name}"));
    let build = &archive["platforms"][format!("{os}-{}", std::env::consts::ARCH)];
    let text = |value: &serde_json::Value| value.as_str().unwrap_or_else(|| panic!("{name}: {archive}")).to_owned();
    Some(AgyPin { version: text(&archive["version"]), entry: text(&build["entry"]), sha512: text(&build["sha512"]) })
}

#[test]
fn it_takes_the_shipped_harnesses_alone_and_says_how() {
    let dir = scratch("args");
    let (home, data) = (dir.join("home"), dir.join("data"));
    let help = node(&home, &data).args(["install-harness", "--help"]).output().unwrap();
    assert!(help.status.success());
    let usage = String::from_utf8_lossy(&help.stdout);
    assert!(usage.contains("install-harness antigravity") && usage.contains("claude-code|codex|codex-security|opencode|pi|muse"), "{usage}");
    for wrong in [
        &["install-harness"][..],
        &["install-harness", "cursor"],
        &["install-harness", "not-a-harness"],
        &["install-harness", "antigravity", "--dir"],
        &["install-harness", "muse", "--version", "1.4.0"],
        &["install-harness", "opencode", "--version", "1.2.0"],
        &["install-harness", "pi", "--version", "0.9.0"],
        &["install-harness", "pi", "--version", "$(id)"],
    ] {
        let out = node(&home, &data).args(wrong).output().unwrap();
        assert!(!out.status.success(), "{wrong:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("install-harness"), "{wrong:?}: {}", String::from_utf8_lossy(&out.stderr));
    }
    assert!(!home.exists() && !data.exists(), "a refused call writes nothing");
    let _ = std::fs::remove_dir_all(dir);
}

/// A stand-in `npm` in `bin`: `pack` writes `tarball` and says its
/// integrity is `reported`; `install` lays `package` at `version` out under
/// `--prefix` with a `bin` command, as npm does. Every call is noted in
/// `bin/calls` with the variables it ran with.
#[cfg(unix)]
fn fake_npm(bin: &Path, package: &str, version: &str, command: &str, tarball: &[u8], reported: &str) {
    std::fs::create_dir_all(bin).unwrap();
    std::fs::write(bin.join("tarball"), tarball).unwrap();
    let script = format!(
        r#"#!/bin/sh
echo "$@ cache=$npm_config_cache fund=$npm_config_fund audit=$npm_config_audit dnt=$DO_NOT_TRACK" >> '{calls}'
case "$1" in
pack)
  cp '{tarball}' ./pkg-{version}.tgz
  echo '[{{"name":"{package}","version":"{version}","filename":"pkg-{version}.tgz","integrity":"{reported}"}}]'
  ;;
install)
  shift
  while [ $# -gt 0 ]; do case "$1" in --prefix) p="$2"; shift ;; esac; shift; done
  mkdir -p "$p/node_modules/{package}/bin" "$p/node_modules/.bin"
  echo '{{"name":"{package}","version":"{version}"}}' > "$p/node_modules/{package}/package.json"
  printf '#!/bin/sh
echo {command} {version}
' > "$p/node_modules/{package}/bin/{command}"
  chmod 755 "$p/node_modules/{package}/bin/{command}"
  ln -s "../{package}/bin/{command}" "$p/node_modules/.bin/{command}"
  ;;
esac
"#,
        calls = bin.join("calls").display(),
        tarball = bin.join("tarball").display(),
    );
    write_executable(&bin.join("npm"), script);
}

/// An npm harness at a named version: packed, its tarball's SHA-512 checked
/// against what npm says the registry's is, installed from that very file
/// with npm's telemetry off, its command a wrapper naming the version; run
/// again, nothing is fetched; a tarball whose digest is not the one said
/// leaves nothing behind; and the node's folder holds nothing of a node.
#[cfg(unix)]
#[test]
fn an_npm_harness_is_verified_installed_and_kept() {
    let dir = scratch("npm");
    let (home, data, fake) = (dir.join("home"), dir.join("data"), dir.join("fake-bin"));
    let tarball = b"a pi tarball".to_vec();
    // Named versions no pin will be: the pinned one is checked against its
    // pin, not what npm says.
    let digest = {
        let tgz = dir.join("t.tgz");
        std::fs::write(&tgz, &tarball).unwrap();
        pill_node::harness_install::sha512_integrity(&tgz).unwrap()
    };
    fake_npm(&fake, "@earendil-works/pi-coding-agent", "1.99.0", "pi", &tarball, &digest);
    let with_npm = |cmd: &mut Command| {
        cmd.env("PATH", format!("{}:/usr/bin:/bin", fake.display()));
    };
    let mut cmd = node(&home, &data);
    with_npm(&mut cmd);
    let out = cmd.args(["install-harness", "pi", "--version", "1.99.0"]).output().unwrap();
    let (said, err) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "{said}{err}");
    assert!(said.contains("pi 1.99.0 installed in"), "{said}");
    let harnesses = data.join("engine/harnesses");
    let folder = harnesses.join("pi/1.99.0");
    assert_eq!(std::fs::read_to_string(folder.join(".pill-install-ok")).unwrap().trim(), digest);
    assert!(!folder.join("pack").exists() && !folder.join("npm-cache").exists(), "its tarball and cache are gone");
    assert_eq!(std::fs::read_to_string(folder.join("pkg/package.json")).unwrap(), "{\"private\":true}\n", "a project of its own: npm never looks above it");
    let wrapper = std::fs::read_to_string(harnesses.join("bin/pi")).unwrap();
    assert!(wrapper.starts_with("#!/bin/sh\n# pill-harness: pi 1.99.0 sha512-"), "{wrapper}");
    assert!(wrapper.contains(&format!("# pill-harness-target: {}", folder.join("pkg/node_modules/.bin/pi").display())), "{wrapper}");
    assert!(!wrapper.contains("PATH"), "the wrapper never changes PATH: {wrapper}");
    let ran = Command::new(harnesses.join("bin/pi")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&ran.stdout).trim(), "pi 1.99.0");
    let calls = std::fs::read_to_string(fake.join("calls")).unwrap();
    let lines: Vec<&str> = calls.lines().collect();
    assert_eq!(lines.len(), 3, "{calls}");
    assert!(lines[0].starts_with("config get registry"), "which cutoff override npm takes is asked first: {calls}");
    assert!(lines[1].starts_with("pack --json --ignore-scripts @earendil-works/pi-coding-agent@1.99.0"), "{calls}");
    assert!(lines[2].starts_with("install ") && lines[2].contains("--ignore-scripts"), "Pi's pin installs with scripts off: {calls}");
    assert!(lines.iter().all(|line| line.contains("fund=false audit=false dnt=1") && line.contains("npm-cache")), "{calls}");
    assert_eq!(everything(&data).iter().filter(|path| !path.starts_with("engine")).count(), 0, "nothing of a node: {:?}", everything(&data));
    assert!(!home.exists(), "nothing in the home");

    // Again: already installed, nothing fetched.
    std::fs::remove_file(fake.join("calls")).unwrap();
    let mut cmd = node(&home, &data);
    with_npm(&mut cmd);
    let out = cmd.args(["install-harness", "pi", "--version", "1.99.0"]).output().unwrap();
    assert!(out.status.success() && String::from_utf8_lossy(&out.stdout).contains("already installed"), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(!fake.join("calls").exists(), "no npm call");

    // A tarball that is not what npm said: refused, nothing left behind.
    fake_npm(&fake, "@earendil-works/pi-coding-agent", "1.99.1", "pi", b"tampered", &digest);
    let before = everything(&harnesses);
    let mut cmd = node(&home, &data);
    with_npm(&mut cmd);
    let out = cmd.args(["install-harness", "pi", "--version", "1.99.1"]).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not the sha512-"), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(everything(&harnesses), before, "nothing half-made, the command as it was");

    // The pinned build, through a stand-in whose tarball is not the pinned
    // one: refused before any install.
    fake_npm(&fake, "@earendil-works/pi-coding-agent", "1.11.0", "pi", &tarball, &digest);
    let mut cmd = node(&home, &data);
    with_npm(&mut cmd);
    let out = cmd.args(["install-harness", "pi"]).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not the pinned"), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(std::fs::read_to_string(fake.join("calls")).unwrap().lines().filter(|line| line.starts_with("install")).count(), 0, "never installed");
    assert_eq!(everything(&harnesses), before);
    let _ = std::fs::remove_dir_all(dir);
}

/// Live: the pinned builds (Muse's binary, SHA-256; the npm harnesses,
/// SHA-512) named in `PILL_LIVE_HARNESSES` (default muse, pi, codex)
/// installed as a warm base bakes them, made read-only as an image's layer
/// is, linked into a node's own folder, and run through the linked
/// commands; Codex Security's linked command resolves to its package as the
/// engine resolves it: `PILL_LIVE_HARNESS_INSTALL=1 cargo test -p pill-node
/// --test install_harness -- --ignored live_managed`.
#[cfg(unix)]
#[test]
#[ignore = "fetches Muse, Pi and Codex: PILL_LIVE_HARNESS_INSTALL=1"]
fn live_managed_harnesses_are_installed_linked_and_run() {
    if std::env::var_os("PILL_LIVE_HARNESS_INSTALL").is_none() {
        return;
    }
    let dir = scratch("live-managed");
    let (home, data, system) = (dir.join("home"), dir.join("data"), dir.join("opt/pill-harnesses/managed"));
    let wanted: Vec<&str> = std::env::var("PILL_LIVE_HARNESSES").ok().map(|list| list.leak().split(',').collect()).unwrap_or_else(|| vec!["muse", "pi", "codex"]);
    for harness in &wanted {
        let at = std::time::Instant::now();
        let mut cmd = node(&home, &data);
        cmd.env("HOME", std::env::var_os("HOME").unwrap_or_default());
        let out = cmd.args(["install-harness", harness, "--dir"]).arg(&system).output().unwrap();
        eprintln!("install-harness {harness}: {:?} in {:?}
{}{}", out.status, at.elapsed(), String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert!(out.status.success(), "{harness}");
        // Again: nothing fetched.
        let mut cmd = node(&home, &data);
        cmd.env("HOME", std::env::var_os("HOME").unwrap_or_default());
        let again = cmd.args(["install-harness", harness, "--dir"]).arg(&system).output().unwrap();
        assert!(again.status.success() && String::from_utf8_lossy(&again.stdout).contains("already installed"), "{harness}");
    }
    for never in ["node.sqlite3", "device-id", "ipc-token", "sandbox-secret"] {
        assert!(!data.join(never).exists() && !system.join(never).exists(), "{never}");
    }
    assert!(Command::new("chmod").args(["-R", "go-w"]).arg(&system).status().unwrap().success());
    assert!(Command::new("chmod").args(["-R", "a-w"]).arg(&system).status().unwrap().success());
    let root = pill_node::harness_install::harnesses_dir_with(&data, |_| None);
    let mut linked = pill_node::sandbox_server::link_system_harnesses(&system, &root);
    linked.sort();
    let mut expected: Vec<String> = wanted.iter().map(|h| format!("{h}/{}", pill_node::harness_install::pin(h).unwrap().version)).collect();
    expected.sort();
    assert_eq!(linked, expected);
    for harness in &wanted {
        let pin = pill_node::harness_install::pin(harness).unwrap();
        let command = root.join("bin").join(&pin.bin);
        let out = Command::new(&command).arg("--version").env("HOME", dir.join("run-home")).env("DO_NOT_TRACK", "1").env("MUSE_NO_AUTO_UPDATE", "1").output().unwrap();
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        eprintln!("{harness} --version: {said}");
        assert!(out.status.success(), "{harness}: {said}");
        assert!(pill_node::harness_install::version_meets_floor(said.lines().next().unwrap_or_default(), &pin.version), "{harness}: {said}");
        let wrapper = std::fs::read_to_string(&command).unwrap();
        assert!(!wrapper.contains("PATH"), "{harness}: {wrapper}");
        if *harness == "codex-security" {
            let install = zeron_harness::codex_security::install::resolve_from_cli(&command, std::env::consts::OS, std::env::consts::ARCH);
            assert!(install.is_ok(), "codex-security's linked command resolves to its package: {:?}", install.err());
        }
    }
    let _ = Command::new("chmod").args(["-R", "u+w"]).arg(&system).status();
    let _ = std::fs::remove_dir_all(dir);
}

/// Live: a new machine, with no Node.js anywhere a person's could be, a
/// `PATH` of the system's folders alone and an empty home. Each npm harness
/// named in `PILL_LIVE_HARNESSES` (default all five) is installed, two at a
/// time as onboarding does, on one Node.js Pill fetches; its command says
/// its version with no `node` on `PATH`, and is the one the harness crate
/// resolves; a sweep of the node's folder leaves that Node.js there.
/// `PILL_LIVE_HARNESS_INSTALL=1 cargo test -p pill-node --test
/// install_harness -- --ignored live_fresh`.
#[cfg(unix)]
#[test]
#[ignore = "fetches Node.js and the npm harnesses: PILL_LIVE_HARNESS_INSTALL=1, on a machine with no Node.js"]
fn live_fresh_machine_with_no_node_installs_and_runs_every_npm_harness() {
    if std::env::var_os("PILL_LIVE_HARNESS_INSTALL").is_none() {
        return;
    }
    const BARE: &str = "/usr/bin:/bin";
    for dir in BARE.split(':').chain(pill_node::node_runtime::STANDARD_DIRS.iter().copied()) {
        for name in ["node", "npm"] {
            assert!(!Path::new(dir).join(name).exists(), "this machine has {dir}/{name}: it is not a new one");
        }
    }
    let dir = scratch("live fresh");
    let (home, data) = (dir.join("home"), dir.join("data"));
    std::fs::create_dir_all(&home).unwrap();
    let wanted: Vec<String> = std::env::var("PILL_LIVE_HARNESSES").map(|list| list.split(',').map(str::to_owned).collect()).unwrap_or_else(|_| ["codex", "claude-code", "codex-security", "opencode", "pi"].map(str::to_owned).to_vec());
    for pair in wanted.chunks(2) {
        let running: Vec<_> = pair
            .iter()
            .map(|harness| {
                let mut cmd = node(&home, &data);
                cmd.env("PATH", BARE).args(["install-harness", harness]).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
                (harness, std::time::Instant::now(), cmd.spawn().unwrap())
            })
            .collect();
        for (harness, at, child) in running {
            let out = child.wait_with_output().unwrap();
            eprintln!("install-harness {harness}: {:?} in {:?}\n{}{}", out.status, at.elapsed(), String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            assert!(out.status.success(), "{harness}");
        }
    }
    let harnesses = data.join("engine/harnesses");
    let runtime = harnesses.join("_node").join(&pill_node::node_runtime::node_pin().version);
    assert!(runtime.join("bin/node").is_file());
    for harness in &wanted {
        let pin = pill_node::harness_install::pin(harness).unwrap();
        let command = harnesses.join("bin").join(&pin.bin);
        let out = Command::new(&command).arg("--version").env_clear().env("PATH", BARE).env("HOME", &home).env("DISABLE_AUTOUPDATER", "1").output().unwrap();
        let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        eprintln!("{harness} --version: {said}");
        assert!(out.status.success() && pill_node::harness_install::version_said(&said).as_deref() == Some(pin.version.as_str()), "{harness}: {said}");
        let wrapper = zeron_harness::managed_wrapper(&command).unwrap();
        assert!(wrapper.intact());
        if let Some((node, _)) = &wrapper.node {
            assert_eq!(node, &std::fs::canonicalize(&runtime).unwrap().join("bin/node"), "{harness}");
        }
    }
    // As the engine finds it.
    // SAFETY: the one live test asked for by name; the others in this
    // binary start their own processes with their own environments.
    unsafe {
        std::env::set_var(pill_node::harness_install::MANAGED_HARNESS_BIN_VAR, harnesses.join("bin"));
        std::env::set_var("PATH", BARE);
        std::env::set_var("HOME", &home);
    }
    if wanted.iter().any(|harness| harness == "codex") {
        assert_eq!(zeron_harness::codex::resolve_codex_executable(), Some(harnesses.join("bin/codex")));
    }
    let before = everything(&harnesses.join("_node"));
    std::fs::write(data.join("node.sqlite3"), "").unwrap();
    let swept = node(&home, &data).args(["gc", "--dir"]).arg(&data).output().unwrap();
    eprintln!("gc: {:?} {}{}", swept.status, String::from_utf8_lossy(&swept.stdout), String::from_utf8_lossy(&swept.stderr));
    assert_eq!(everything(&harnesses.join("_node")), before, "a sweep never takes the Node.js the harnesses run on");
    let _ = std::fs::remove_dir_all(dir);
}

/// Installed already (here: put in place as a completed install of the
/// pinned builds), nothing is fetched and it says so; the node's folder
/// holds the adapters folder and nothing else: no id, no key, no store.
#[test]
fn an_install_writes_the_adapters_folder_and_nothing_of_a_node() {
    let (Some(server), Some(cli)) = (agy_pin("agy_acp_server"), agy_pin("antigravity-cli")) else { return };
    let dir = scratch("offline");
    let (home, data) = (dir.join("home"), dir.join("data"));
    let adapters = data.join("engine/adapters");
    let put = |path: PathBuf, body: &str| {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    };
    let server_dir = adapters.join("antigravity-acp").join(&server.version);
    let cli_dir = adapters.join("antigravity-cli").join(&cli.version);
    put(server_dir.join(&server.entry), "server");
    put(server_dir.join(".zeron-install-ok"), &format!("{}\n", server.sha512));
    put(cli_dir.join(&cli.entry), "cli");
    put(cli_dir.join(".zeron-install-ok"), &format!("{}\n", cli.sha512));
    let before = everything(&data);

    // Its default folder: the one a sandbox server on PILL_NODE_DATA reads.
    let out = node(&home, &data).args(["install-harness", "antigravity"]).output().unwrap();
    let (said, err) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "{said}{err}");
    assert!(said.contains(&format!("antigravity-acp {} installed in", server.version)) && said.contains(&format!("antigravity-cli {}", cli.version)), "{said}");
    assert_eq!(everything(&data), before, "nothing but what was there: no device-id, ipc-token or node.sqlite3");
    // The stand-ins themselves: a marker that is not the pinned digest
    // would have google's real archives fetched over them.
    assert_eq!(std::fs::read_to_string(server_dir.join(&server.entry)).unwrap(), "server", "nothing fetched");
    assert_eq!(std::fs::read_to_string(cli_dir.join(&cli.entry)).unwrap(), "cli", "nothing fetched");
    assert!(!home.exists(), "nothing in the home");

    // `--dir` elsewhere: the folder named, nothing in the node's.
    let base = dir.join("base/adapters");
    std::fs::create_dir_all(base.parent().unwrap()).unwrap();
    std::fs::rename(&adapters, &base).unwrap();
    let out = node(&home, &data).args(["install-harness", "antigravity", "--dir"]).arg(&base).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stdout).contains(&base.display().to_string()));
    assert_eq!(everything(&data), vec!["engine".to_owned()], "the node's folder holds nothing but what was moved out of it");
    let _ = std::fs::remove_dir_all(dir);
}

/// Live: google's archives fetched and installed as an image would bake
/// them (`/opt/pill-harnesses/adapters`, read-only), then linked into a
/// sandbox server's own adapters folder, where the harness finds a build it
/// trusts, and the linked server starts and answers ACP's `initialize`.
#[test]
#[ignore = "fetches about 450 MB from google: PILL_LIVE_AGY_INSTALL=1"]
fn live_an_image_baked_install_is_found_and_runs() {
    if std::env::var_os("PILL_LIVE_AGY_INSTALL").is_none() {
        return;
    }
    use std::io::Write;
    let (pin, cli_pin) = (agy_pin("agy_acp_server").expect("a pinned server"), agy_pin("antigravity-cli").expect("a pinned CLI"));
    let dir = scratch("live");
    let (home, data, system) = (dir.join("home"), dir.join("data"), dir.join("opt/pill-harnesses/adapters"));
    let at = std::time::Instant::now();
    let out = node(&home, &data).args(["install-harness", "antigravity", "--dir"]).arg(&system).output().unwrap();
    eprintln!("install-harness: {:?} in {:?}\n{}{}", out.status, at.elapsed(), String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success());
    assert!(!data.join("node.sqlite3").exists() && !data.join("device-id").exists());
    // Read-only, as an image's layer is.
    assert!(Command::new("chmod").args(["-R", "a-w"]).arg(&system).status().unwrap().success());

    let root = pill_node::sandbox_server::adapters_dir(&data);
    let mut linked = pill_node::sandbox_server::link_system_adapters(&system, &root);
    linked.sort();
    assert_eq!(linked, vec![format!("antigravity-acp/{}", pin.version), format!("antigravity-cli/{}", cli_pin.version)]);
    // SAFETY: the one test in this binary that touches the environment, and
    // the others start their own processes with their own.
    unsafe { std::env::set_var("ZERON_ADAPTERS_DIR", &root) };
    let (installed, pinned) = zeron_harness::acp::managed_antigravity_versions();
    assert_eq!(installed.as_deref(), pinned, "the harness trusts the linked install");
    let cli = zeron_harness::acp::installed_antigravity_cli().expect("the linked CLI is found");
    assert!(cli.starts_with(&root));

    let server_dir = root.join("antigravity-acp").join(&pin.version);
    let server = server_dir.join(&pin.entry);
    let gemini = dir.join("agy-home/.gemini");
    std::fs::create_dir_all(&gemini).unwrap();
    let version = Command::new(&server).arg("--uid=").arg("--version").env_clear().env("PATH", "/usr/local/bin:/usr/bin:/bin").env("HOME", dir.join("agy-home")).env("GEMINI_HOME", &gemini).output().unwrap();
    let said = String::from_utf8_lossy(&version.stdout);
    eprintln!("{said}");
    assert!(version.status.success() && said.contains(&format!("Build label: {}", pin.version)), "{said}{}", String::from_utf8_lossy(&version.stderr));

    let mut child = Command::new(&server)
        .arg("--uid=")
        .env_clear()
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .env("HOME", dir.join("agy-home"))
        .env("GEMINI_HOME", &gemini)
        .env("ANTIGRAVITY_HARNESS_PATH", server_dir.join("localharness_external"))
        .env("PYTHONUNBUFFERED", "1")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{"fs":{"readTextFile":false,"writeTextFile":false},"terminal":false}}}"#;
    let mut stdin = child.stdin.take().unwrap();
    writeln!(stdin, "{init}").unwrap();
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use std::io::BufRead;
        let mut line = String::new();
        let _ = std::io::BufReader::new(stdout).read_line(&mut line);
        let _ = tx.send(line);
    });
    let line = rx.recv_timeout(std::time::Duration::from_secs(60)).expect("an answer to initialize");
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    eprintln!("{line}");
    let answer: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(answer["result"]["agentInfo"]["version"], pin.version.as_str(), "{line}");
    let _ = Command::new("chmod").args(["-R", "u+w"]).arg(&system).status();
    let _ = std::fs::remove_dir_all(dir);
}
