//! npm integrations on Windows, where npm and every program it links are
//! batch files (`npm.cmd`, `.bin\<program>.cmd`): none of them is ever
//! started, as `cmd.exe` reads a batch file's arguments in its own way.
//!
//! - **npm itself** is run as `node.exe <npm-cli.js>`, the one beside that
//!   very `node.exe` ([`Runner::npm_by_node`]), and only with its packages'
//!   own scripts off: npm hands those to `cmd.exe`.
//! - **The program** is the file the installed package's own `package.json`
//!   names in `bin` ([`bin_program`]): a plain path inside the package's
//!   folder, through no link or junction, whose `#!` line is Node.js'.
//!   Pill's installs point at that file ([`Pointed::NodeScript`]), never at
//!   a shim.
//! - **A run** of it starts `node.exe <file> <arguments>`
//!   ([`Runner::through_node`]). The words before the file are Pill's own
//!   and the few harmless flags a `#!` line may name ([`SCRIPT_FLAGS`]);
//!   whatever a manifest or a caller passes comes after the file, where
//!   `node` reads no option of its own.
//! - **Held in an AppContainer** it is the same `node.exe`, let read and run
//!   as that one file, never with the folder it is in.
//!
//! Built on every system so it is tested on each; used on Windows alone.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pill_proto::integrations_exec::{interpreter_family, is_interpreter};
use serde_json::Value;

use super::{Confine, Pointed, Runner, check_npm_program, npm_package_json, pointer_part};

/// The flags for `node` a package's `#!` line may name (`#!/usr/bin/env -S
/// node --no-deprecation`): what quiets its own warnings. Any other (one
/// that loads, evaluates or listens above all) refuses the program.
const SCRIPT_FLAGS: &[&str] = &["--no-deprecation", "--no-warnings"];

/// What a run held in an AppContainer starts `node` with besides: the
/// script's path and its modules' taken as they are written. Node.js would
/// else look at every folder above each (`lstat` of `C:\Users\<person>`),
/// which the container is refused, and stop there. [`bin_program`] found no
/// link on the way to the script, and npm makes none inside `node_modules`.
const CONFINED_FLAGS: &[&str] = &["--preserve-symlinks", "--preserve-symlinks-main"];

/// The most of a script read for its `#!` line.
const HEAD: u64 = 256;

/// The flags a script's first line has `node` run it with: none unless that
/// line is exactly `#!/usr/bin/env node`, or `env -S node` with flags of
/// [`SCRIPT_FLAGS`] alone.
fn flags_of(head: &[u8]) -> Option<Vec<String>> {
    let line = head.strip_prefix(b"#!")?;
    // Whole: one cut short may go on to say more.
    let end = line.iter().position(|b| *b == b'\n')?;
    let line = std::str::from_utf8(&line[..end]).ok()?;
    let mut words = line.split_ascii_whitespace();
    if words.next()? != "/usr/bin/env" {
        return None;
    }
    let (split, node) = match words.next()? {
        "-S" => (true, words.next()?),
        word => (false, word),
    };
    let flags: Vec<String> = words.map(str::to_owned).collect();
    (node == "node" && (split || flags.is_empty()) && flags.iter().all(|flag| SCRIPT_FLAGS.contains(&flag.as_str()))).then_some(flags)
}

/// [`flags_of`] the script at `at`: none for a file that is no Node.js
/// script, or cannot be read.
fn script_flags(at: &Path) -> Option<Vec<String>> {
    use std::io::Read;
    let mut head = Vec::new();
    std::fs::File::open(at).and_then(|file| file.take(HEAD).read_to_end(&mut head)).ok()?;
    flags_of(&head)
}

/// The file the npm package `package` installed under `dir` at `expected`
/// has for its program `program`, canonical: what its own `package.json`
/// (checked first, [`npm_package_json`]) names in `bin`, by that name, or
/// alone where the package is named as the program. Refused, its path never
/// said back: one that is not plain names below the package's folder (`..`,
/// a drive, a stream, `\`), one through a link or a junction, one that
/// resolves outside the package ([`check_npm_program`]), and one whose `#!`
/// line is not Node.js' ([`flags_of`]).
pub(super) fn bin_program(dir: &Path, package: &str, expected: &str, program: &str) -> Result<PathBuf, String> {
    let json = npm_package_json(dir, package, expected)?;
    let expected = expected.strip_prefix('v').unwrap_or(expected);
    let named = match json.get("bin") {
        Some(Value::String(path)) if package.rsplit('/').next() == Some(program) => Some(path.as_str()),
        Some(Value::Object(programs)) => programs.get(program).and_then(Value::as_str),
        _ => None,
    };
    let named = named.ok_or_else(|| format!("{package} {expected} has no program named {program}"))?;
    let parts: Vec<&str> = named.strip_prefix("./").unwrap_or(named).split('/').collect();
    if !parts.iter().all(|part| pointer_part(part)) {
        return Err(format!("{package}'s {program} is not a plain path in its folder: it is not trusted to be {expected}"));
    }
    let mut at = package.split('/').fold(dir.join("node_modules"), |at, part| at.join(part));
    for (n, part) in parts.iter().enumerate() {
        at.push(part);
        let last = n + 1 == parts.len();
        match std::fs::symlink_metadata(&at) {
            // A junction is a link here too.
            Ok(meta) if !meta.file_type().is_symlink() && (if last { meta.is_file() } else { meta.is_dir() }) => {}
            Ok(_) => return Err(format!("{package}'s {program} is not a plain file in its folder: it is not trusted to be {expected}")),
            Err(_) => return Err(format!("npm's install of {package} holds no file for {program}")),
        }
    }
    let real = check_npm_program(dir, package, expected, &at)?;
    if !real.file_name().and_then(|file| file.to_str()).is_some_and(|file| Pointed::NodeScript.is(file)) || script_flags(&real).is_none() {
        return Err(format!("{package}'s {program} is not a Node.js script Pill can start on Windows"));
    }
    Ok(real)
}

/// [`bin_program`], where `found` (what Pill's installs point at now) is that
/// very file: what an install there already is checked by.
pub(super) fn bin_program_is(dir: &Path, package: &str, expected: &str, program: &str, found: &Path) -> Result<PathBuf, String> {
    let own = bin_program(dir, package, expected, program)?;
    if std::fs::canonicalize(found).is_ok_and(|found| found == own) { Ok(own) } else { Err(format!("Pill's installs do not point at {package}'s own {program}")) }
}

/// Whether npm, run with `words`, runs no package's own script: they say
/// `--ignore-scripts`, and nothing npm would read as taking it back (the last
/// one said holds, a start of its name is its name, and a `false` after it is
/// its value). Only what npm reads as flags counts: not a word after a `--`,
/// nor one a flag before it may take as its value.
fn scripts_off(words: &[String]) -> bool {
    const OFF: &str = "--ignore-scripts";
    let words: Vec<&str> = words.iter().map(String::as_str).take_while(|word| word.len() < 2 || word.bytes().any(|b| b != b'-')).collect();
    let said = (0..words.len()).any(|n| words[n] == OFF && (n == 0 || !words[n - 1].starts_with('-')));
    let taken_back = words.iter().enumerate().any(|(n, word)| {
        if *word == OFF {
            return words.get(n + 1).is_some_and(|next| ["false", "null"].contains(next));
        }
        let name = word.trim_start_matches('-').split('=').next().unwrap_or_default().to_ascii_lowercase();
        let name = name.trim_start_matches("no-");
        word.starts_with('-') && *word != "--ignore-scripts=true" && !name.is_empty() && OFF[2..].starts_with(name)
    });
    said && !taken_back
}

/// Said where a run or an install needs Node.js and it is not there.
pub(super) const NO_NODE: &str = "Node.js is not on this machine: install it (nodejs.org), then try again";

impl Runner {
    /// The `node` in the `PATH` folder `dir`, where it is one Pill runs
    /// ([`Runner::interpreter_at`]) and is named `node` by its real path too:
    /// a version manager's stand-in of another name is none.
    fn node_in(&self, dir: &Path) -> Result<Option<PathBuf>, String> {
        let Some(found) = crate::setup::runnable_as(dir.join("node")) else { return Ok(None) };
        let real = crate::vm::paths::plain(&self.interpreter_at("node", &found)?);
        let named = real.file_name().is_some_and(|name| is_interpreter(&name.to_string_lossy()) && interpreter_family(&name.to_string_lossy()) == "node");
        // `runnable_as` takes a `.cmd` for no bare name; held to it where the
        // file's links lead as well.
        let started = !cfg!(windows) || real.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
        if named && started { Ok(Some(real)) } else { Err(format!("node is {}, which is not Node.js itself: it is never run", real.display())) }
    }

    /// The Node.js npm integrations are installed and run by: the first on
    /// the `PATH`. One Pill does not run is an error, never passed over for
    /// another further on.
    pub(super) fn node_program(&self) -> Result<Option<PathBuf>, String> {
        std::env::split_paths(&self.path).filter(|dir| dir.is_absolute()).find_map(|dir| self.node_in(&dir).transpose()).transpose()
    }

    /// npm as `node` runs it: the very `node` a run is started by
    /// ([`Self::node_program`]), and the `npm-cli.js` it came with, inside its
    /// own folder. `words`, npm's own, must turn packages' scripts off
    /// ([`scripts_off`]): npm starts one with `cmd.exe`.
    pub(super) fn npm_by_node(&self, words: &[String]) -> Result<(PathBuf, String), String> {
        if !scripts_off(words) {
            return Err("this npm install runs its packages' own scripts, which Pill never does on Windows".into());
        }
        let node = self.node_program()?.ok_or(NO_NODE)?;
        let beside = node.parent().ok_or(NO_NODE)?;
        let cli = ["node_modules", "npm", "bin", "npm-cli.js"].iter().fold(beside.to_path_buf(), |at, part| at.join(part));
        let cli = crate::vm::paths::resolved(&cli);
        if !cli.is_file() || crate::vm::paths::below(&cli, beside).is_none() {
            return Err("the Node.js on this machine has no npm beside it: install Node.js from nodejs.org, then try again".into());
        }
        let cli = cli.to_str().ok_or("npm's path is not UTF-8")?.to_owned();
        Ok((node, cli))
    }

    /// Whether `program` (as [`Runner::find`] gives it) is an npm package's
    /// script in Pill's installs, which a system with no `#!` line
    /// (`windows`) cannot start itself.
    pub(super) fn is_npm_script(&self, windows: bool, program: &Path) -> bool {
        windows && program.file_name().and_then(|file| file.to_str()).is_some_and(|file| Pointed::NodeScript.is(file)) && self.install_of(program).is_some()
    }

    /// What starts `program` with `args`: itself, or for an npm package's
    /// script ([`Runner::is_npm_script`]) `node` with the script and then
    /// `args`. A call held in the system's sandbox (`confine`) is let run
    /// that `node`, its one file. Fails closed: a script that is not
    /// Node.js' any more, no `node`, or one in a folder the run writes, and
    /// nothing is started.
    pub(super) fn through_node(&self, windows: bool, program: PathBuf, args: Vec<String>, confine: Option<&mut Confine>) -> Result<(PathBuf, Vec<String>), String> {
        if !self.is_npm_script(windows, &program) {
            return Ok((program, args));
        }
        let mut words = script_flags(&program).ok_or("the installed npm program is not a Node.js script: it was not started")?;
        let node = self.node_program()?.ok_or(NO_NODE)?;
        if let Some(confine) = confine {
            if confine.write.iter().any(|dir| crate::vm::paths::below(&node, &crate::vm::paths::resolved(dir)).is_some()) {
                return Err("Node.js is in a folder this run writes: it is never run from there".into());
            }
            confine.exec_files.push(node.clone());
            words.extend(CONFINED_FLAGS.iter().map(|flag| (*flag).to_owned()));
        }
        // Absolute, so never read as a flag.
        words.push(program.to_str().ok_or("the installed npm program's path is not UTF-8")?.to_owned());
        words.extend(args);
        Ok((node, words))
    }
}

/// Says which shell this is before a program asks: with no `SHELL` (never set
/// on Windows, nor by any manifest), one built on oclif (`heroku`, `netlify`,
/// `sanity`) starts PowerShell to look at its parent process each time it
/// runs, and waits for what it says. `COMSPEC`'s own full path, so a program
/// that starts what this names never looks for it in the folder it runs in.
pub(super) fn name_the_shell(env: &mut BTreeMap<String, String>) {
    if let Some(shell) = env.get("COMSPEC").filter(|shell| Path::new(shell).is_absolute()).cloned() {
        env.entry("SHELL".to_owned()).or_insert(shell);
    }
}

/// A manifest's own word as Windows takes it: `/dev/null`, whole or as a
/// flag's value (`--env=/dev/null`), is the system's empty device. As it is
/// written it would be `C:\dev\null`, a file any user of the machine may
/// make.
pub(super) fn null_device(windows: bool, word: &str) -> String {
    const UNIX: &str = "/dev/null";
    match word.strip_suffix(UNIX) {
        Some(flag) if windows && (flag.is_empty() || (flag.starts_with('-') && flag.ends_with('='))) => format!(r"{flag}\\.\NUL"),
        _ => word.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use pill_proto::integrations_exec::IntegrationRunSpec;

    use super::super::{BIN, Clipboard, DIR, INSTALLS, Located, format_pointer, resolve_pointer};
    use super::*;

    const SCRIPT: &[u8] = b"#!/usr/bin/env node\nconsole.log(1)\n";

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-npm-node-{name}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        crate::vm::paths::resolved(&dir)
    }

    fn put(root: &Path, path: &str, bytes: &[u8]) -> PathBuf {
        let file = path.split('/').fold(root.to_path_buf(), |at, part| at.join(part));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, bytes).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        file
    }

    /// Node.js' file name here.
    fn node_name() -> String {
        format!("node{}", std::env::consts::EXE_SUFFIX)
    }

    fn runner(data: &Path, path: &[&Path]) -> Runner {
        Runner { data: data.to_path_buf(), path: std::env::join_paths(path).unwrap(), clipboard: Clipboard::Unavailable, mcp: None }
    }

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    /// An `ex-tool` 1.0.0 installed under `dir`, its `bin` as given.
    fn package(dir: &Path, bin: Value) {
        put(dir, "node_modules/ex-tool/package.json", serde_json::json!({"name": "ex-tool", "version": "1.0.0", "bin": bin}).to_string().as_bytes());
    }

    /// Only Node.js' own `#!` line, whole, with flags that change nothing but
    /// its warnings: never one that loads, evaluates or listens.
    #[test]
    fn a_script_names_node_and_harmless_flags_alone() {
        assert_eq!(flags_of(b"#!/usr/bin/env node\nx"), Some(Vec::new()));
        assert_eq!(flags_of(b"#!/usr/bin/env node\r\nx"), Some(Vec::new()));
        assert_eq!(flags_of(b"#!/usr/bin/env -S node --no-deprecation\n"), Some(words(&["--no-deprecation"])));
        assert_eq!(flags_of(b"#!/usr/bin/env -S node --no-warnings --no-deprecation\n"), Some(words(&["--no-warnings", "--no-deprecation"])));
        for refused in [
            "", "#!", "#!\n", "console.log(1)\n", "MZ\n", "@echo off\r\n",
            // Cut short: what follows is not known.
            "#!/usr/bin/env node",
            "#!/usr/bin/env node --no-warnings\n", "#!/usr/bin/env -S\n", "#!/usr/bin/env\n",
            "#!/usr/bin/env -S node --require ./evil.js\n", "#!/usr/bin/env -S node -e 1\n", "#!/usr/bin/env -S node --inspect=0.0.0.0\n", "#!/usr/bin/env -S node --no-warnings --import=data:x\n",
            "#!/usr/bin/env -S NODE_OPTIONS=--inspect node\n", "#!/usr/bin/env -i node\n", "#!/usr/bin/env -S node ./other.js\n",
            "#!/usr/bin/env deno\n", "#!/usr/bin/env node.exe\n", "#!/bin/sh\n", "#!/usr/bin/node\n", "#!C:\\evil\\node\n", "#!/usr/bin/env bash\n",
        ] {
            assert_eq!(flags_of(refused.as_bytes()), None, "{refused:?}");
        }
        assert_eq!(flags_of(b"#!/usr/bin/env \xff\n"), None);
    }

    /// The program is the one `package.json` names, as npm links it.
    #[test]
    fn a_packages_program_is_the_file_its_package_json_names() {
        let dir = scratch("bin");
        let js = std::fs::canonicalize(put(&dir, "node_modules/ex-tool/bin/run.js", SCRIPT)).unwrap();
        let bare = std::fs::canonicalize(put(&dir, "node_modules/ex-tool/bin/ex", b"#!/usr/bin/env -S node --no-deprecation\n")).unwrap();
        for (bin, program, at) in [
            (serde_json::json!("bin/run.js"), "ex-tool", &js),
            (serde_json::json!({"ex": "./bin/run.js"}), "ex", &js),
            (serde_json::json!({"ex": "bin/ex", "other": "x.js"}), "ex", &bare),
        ] {
            package(&dir, bin.clone());
            assert_eq!(bin_program(&dir, "ex-tool", "1.0.0", program).as_ref(), Ok(at), "{bin}");
            assert_eq!(bin_program_is(&dir, "ex-tool", "1.0.0", program, at).as_ref(), Ok(at));
            assert!(bin_program(&dir, "ex-tool", "1.0.1", program).unwrap_err().contains("not the pinned 1.0.1"), "its version first");
        }
        // Another of the package's own files is not the one installed.
        assert!(bin_program_is(&dir, "ex-tool", "1.0.0", "ex", &js).unwrap_err().contains("do not point at"));
        // A scoped one, its program named alone.
        let scoped = std::fs::canonicalize(put(&dir, "node_modules/@scope/tool/cli.mjs", SCRIPT)).unwrap();
        put(&dir, "node_modules/@scope/tool/package.json", br#"{"name":"@scope/tool","version":"1.0.0","bin":"cli.mjs"}"#);
        assert_eq!(bin_program(&dir, "@scope/tool", "v1.0.0", "tool"), Ok(scoped));
        assert!(bin_program(&dir, "@scope/tool", "1.0.0", "scope").unwrap_err().contains("no program named"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Nothing but a plain file of the package's own, `node`'s to read: a
    /// path out of its folder by any spelling, one through a link, a batch
    /// file and a script of another interpreter's are each refused, and the
    /// path is never said back.
    #[test]
    fn a_program_that_leaves_its_package_or_is_no_node_script_is_refused() {
        let dir = scratch("bin-refused");
        put(&dir, "node_modules/other/index.js", SCRIPT);
        put(&dir, "node_modules/ex-tool/index.js", SCRIPT);
        put(&dir, "node_modules/ex-tool/sub/keep.js", SCRIPT);
        put(&dir, "outside.js", SCRIPT);
        for path in [
            "", ".", "..", "../other/index.js", "../../outside.js", "./../other/index.js", "sub/../../other/index.js", "sub/../index.js", "sub//keep.js", "/index.js", "././index.js",
            r"..\other\index.js", r"sub\keep.js", r"C:\Windows\System32\cmd.exe", "C:/Windows/System32/cmd.exe", "C:index.js", r"\\host\share\x.js", "//host/share/x.js", "index.js:evil", "index.js::$DATA", "index.js\0", "index.js\n",
        ] {
            package(&dir, serde_json::json!({"ex": path}));
            let why = bin_program(&dir, "ex-tool", "1.0.0", "ex").unwrap_err();
            assert_eq!(why, "ex-tool's ex is not a plain path in its folder: it is not trusted to be 1.0.0", "{path:?}");
        }
        for (path, wanted) in [("sub", "is not a plain file in its folder"), ("index.js/x.js", "is not a plain file in its folder"), ("gone.js", "holds no file for ex")] {
            package(&dir, serde_json::json!({"ex": path}));
            assert!(bin_program(&dir, "ex-tool", "1.0.0", "ex").unwrap_err().contains(wanted), "{path}");
        }
        for (name, bytes) in [("ex.cmd", SCRIPT), ("ex.bat", SCRIPT), ("ex.exe", SCRIPT), ("ex.com", SCRIPT), ("ex.ps1", SCRIPT), ("ex.sh", SCRIPT), ("ex.js", b"#!/bin/sh\n"), ("ex", b"#!/usr/bin/env -S node --require ./evil.js\n"), ("plain.js", b"1\n")] {
            put(&dir, &format!("node_modules/ex-tool/{name}"), bytes);
            package(&dir, serde_json::json!({"ex": name}));
            assert_eq!(bin_program(&dir, "ex-tool", "1.0.0", "ex").unwrap_err(), "ex-tool's ex is not a Node.js script Pill can start on Windows", "{name}");
        }
        // Not named at all, or not as a name or a list of them.
        for bin in [serde_json::json!(null), serde_json::json!("index.js"), serde_json::json!(["index.js"]), serde_json::json!({"other": "index.js"}), serde_json::json!({"ex": 1}), serde_json::json!({"ex": {"ex": "index.js"}})] {
            package(&dir, bin.clone());
            assert_eq!(bin_program(&dir, "ex-tool", "1.0.0", "ex").unwrap_err(), "ex-tool 1.0.0 has no program named ex", "{bin}");
        }
        // Through a link: a folder's (a junction on Windows, which anyone may
        // make), even one that stays in the package, and a file's.
        let package_dir = dir.join("node_modules").join("ex-tool");
        for (link, to) in [("out", dir.join("node_modules").join("other")), ("within", package_dir.join("sub"))] {
            link_folder(&to, &package_dir.join(link));
            let file = if link == "out" { "index.js" } else { "keep.js" };
            assert!(std::fs::symlink_metadata(package_dir.join(link)).unwrap().file_type().is_symlink(), "a link, whether or not this session follows one");
            package(&dir, serde_json::json!({"ex": format!("{link}/{file}")}));
            assert!(bin_program(&dir, "ex-tool", "1.0.0", "ex").unwrap_err().contains("is not a plain file in its folder"), "{link}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.join("outside.js"), package_dir.join("file.js")).unwrap();
            package(&dir, serde_json::json!({"ex": "file.js"}));
            assert!(bin_program(&dir, "ex-tool", "1.0.0", "ex").unwrap_err().contains("is not a plain file in its folder"));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    fn link_folder(to: &Path, at: &Path) {
        std::os::unix::fs::symlink(to, at).unwrap();
    }

    #[cfg(windows)]
    fn link_folder(to: &Path, at: &Path) {
        let cmd = PathBuf::from(std::env::var("SystemRoot").unwrap()).join("System32").join("cmd.exe");
        let made = std::process::Command::new(cmd).args(["/d", "/c", "mklink", "/J"]).arg(at).arg(to).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    }

    /// Pill's installs point at the script as they do at a program: inside
    /// one version's folder, known to the older versions' removal, and never
    /// a file of another kind.
    #[test]
    fn an_npm_script_is_pointed_at_in_its_versions_folder() {
        let data = scratch("pointer");
        let (installs, bin) = (data.join(DIR).join(INSTALLS), data.join(DIR).join(BIN));
        let script = put(&installs, "dev.pill.ex/1.0.0/node_modules/ex-tool/bin/ex", SCRIPT);
        std::fs::create_dir_all(&bin).unwrap();
        let runner = runner(&data, &[]);
        let text = format_pointer(Pointed::NodeScript, &installs, &script).unwrap();
        assert_eq!(text, "pill-node-v1:dev.pill.ex/1.0.0/node_modules/ex-tool/bin/ex\n");
        std::fs::write(bin.join("ex"), &text).unwrap();
        assert_eq!(runner.pointed_program("ex"), Ok(Some(std::fs::canonicalize(&script).unwrap())));
        assert!(Runner::bin_linked_versions(&data, &installs.join("dev.pill.ex")).contains("1.0.0"), "never removed as an older version");
        for other in ["ex.exe", "ex.cmd", "ex.bat", "ex.ps1", "ex.node"] {
            let file = put(&installs, &format!("dev.pill.ex/1.0.0/{other}"), SCRIPT);
            assert_eq!(format_pointer(Pointed::NodeScript, &installs, &file).unwrap_err(), "the npm program is not a regular script file", "{other}");
            std::fs::write(bin.join("ex"), format!("pill-node-v1:dev.pill.ex/1.0.0/{other}\n")).unwrap();
            assert!(runner.pointed_program("ex").unwrap_err().contains("is not a regular script file"), "{other}");
        }
        for text in ["pill-node-v1:../../x.js", "pill-node-v1:C:/x/y/z.js", r"pill-node-v1:dev.pill.ex/1.0.0/..\..\x.js", "pill-node-v1:/a/b/c.js", "pill-node-v1:"] {
            std::fs::write(bin.join("ex"), text).unwrap();
            assert_eq!(runner.pointed_program("ex").unwrap_err(), "the installed npm program ex is not in Pill's installs", "{text}");
        }
        // A script named as a program Windows starts itself is none.
        assert!(resolve_pointer(Pointed::Program, &std::fs::canonicalize(&installs).unwrap(), "ex", "pill-bin-v1:dev.pill.ex/1.0.0/node_modules/ex-tool/bin/ex").unwrap_err().contains("not a regular .exe"));
        let _ = std::fs::remove_dir_all(data);
    }

    /// What is started is `node` with the script and then the caller's own
    /// words: none of them is ever read by `node`, and a call held in the
    /// sandbox is let run that one file besides.
    #[test]
    fn a_script_is_started_by_node_with_the_callers_words_after_it() {
        let data = scratch("through");
        let tools = scratch("through-tools");
        let script = put(&data.join(DIR).join(INSTALLS), "dev.pill.ex/1.0.0/node_modules/ex-tool/run.js", b"#!/usr/bin/env -S node --no-deprecation\n");
        let text = script.to_str().unwrap().to_owned();
        let bare = runner(&data, &[&tools]);
        let hostile = words(&["--eval", "process.exit()", "--require=./x.js", "--inspect", "--", "-p", "a b", "\" & calc"]);
        assert_eq!(bare.through_node(true, script.clone(), hostile.clone(), None).unwrap_err(), NO_NODE, "nothing is started without it");
        let node = put(&tools, &node_name(), b"node");
        let runs = runner(&data, &[&tools]);
        let after = |lead: &[&str]| lead.iter().map(|word| (*word).to_owned()).chain([text.clone()]).chain(hostile.iter().cloned()).collect::<Vec<_>>();
        assert_eq!(runs.through_node(true, script.clone(), hostile.clone(), None), Ok((node.clone(), after(&["--no-deprecation"]))));
        let mut confine = Confine { write: vec![data.join(DIR).join("runs").join("r")], exec_files: vec![script.clone()], ..Confine::default() };
        assert_eq!(runs.through_node(true, script.clone(), hostile.clone(), Some(&mut confine)), Ok((node.clone(), after(&["--no-deprecation", "--preserve-symlinks", "--preserve-symlinks-main"]))));
        assert_eq!((confine.exec_files, confine.exec_dirs, confine.read), (vec![script.clone(), node.clone()], Vec::new(), Vec::new()), "the one file, never its folder");
        // In a folder the run writes, it could be replaced by the run.
        let mut written = Confine { write: vec![tools.clone()], ..Confine::default() };
        assert!(runs.through_node(true, script.clone(), Vec::new(), Some(&mut written)).unwrap_err().contains("a folder this run writes"));
        assert!(written.exec_files.is_empty());
        // Changed since it was installed.
        std::fs::write(&script, "#!/usr/bin/env -S node --require ./evil.js\n").unwrap();
        assert!(runs.through_node(true, script.clone(), Vec::new(), None).unwrap_err().contains("is not a Node.js script"));
        // Where a system starts a script itself, and a program that is none
        // (or is not in Pill's installs): as they are.
        std::fs::write(&script, SCRIPT).unwrap();
        let elsewhere = put(&tools, "x/y/z/run.js", SCRIPT);
        let exe = put(&data.join(DIR).join(INSTALLS), "dev.pill.ex/1.0.0/ex.exe", b"MZ");
        for (windows, program) in [(false, &script), (true, &elsewhere), (true, &exe)] {
            assert_eq!(runs.through_node(windows, program.clone(), hostile.clone(), None), Ok((program.clone(), hostile.clone())), "{}", program.display());
        }
        for dir in [data, tools] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// npm is the one beside the `node` that runs it, and runs no package's
    /// own scripts.
    #[test]
    fn npm_is_run_by_the_node_it_came_with_and_never_with_scripts() {
        let data = scratch("npm");
        let (empty, alone, whole) = (scratch("npm-empty"), scratch("npm-alone"), scratch("npm-whole"));
        let off = words(&["install", "--ignore-scripts", "ex-tool@1.0.0"]);
        assert_eq!(runner(&data, &[&empty]).npm_by_node(&off).unwrap_err(), NO_NODE);
        put(&alone, &node_name(), b"node");
        put(&alone, "npm.cmd", b"@echo off");
        let node = put(&whole, &node_name(), b"node");
        let cli = put(&whole, "node_modules/npm/bin/npm-cli.js", SCRIPT);
        let both = runner(&data, &[&empty, &whole, &alone]);
        assert_eq!(both.npm_by_node(&off), Ok((node.clone(), cli.to_str().unwrap().to_owned())));
        assert_eq!(both.node_program(), Ok(Some(node)), "what runs start");
        // The first `node` is the one runs start: another's npm is not taken.
        assert!(runner(&data, &[&alone, &whole]).npm_by_node(&off).unwrap_err().contains("has no npm beside it"), "never `npm.cmd`, nor another's");
        // Nor one a link leads to, outside that `node`'s folder.
        link_folder(&whole.join("node_modules"), &alone.join("node_modules"));
        assert!(runner(&data, &[&alone]).npm_by_node(&off).unwrap_err().contains("has no npm beside it"));
        for on in [&["install", "ex-tool@1.0.0"][..], &["install", "--ignore-scripts=false", "ex-tool@1.0.0"], &["install", "--ignore-scripts", "--no-ignore-scripts", "ex-tool@1.0.0"], &["install", "--", "--ignore-scripts"]] {
            assert!(both.npm_by_node(&words(on)).unwrap_err().contains("never does on Windows"), "{on:?}");
        }
        for dir in [data, empty, alone, whole] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// Packages' scripts are off only where npm itself would read it so.
    #[test]
    fn scripts_are_off_only_where_nothing_turns_them_on_again() {
        for off in [&["--ignore-scripts"][..], &["install", "--prefix", "d", "--ignore-scripts", "--no-audit", "--no-fund", "--userconfig", "u", "ex@1"], &["--ignore-scripts", "--ignore-scripts=true"], &["--ignore-scripts", "ex@1", "--", "--no-ignore-scripts"]] {
            assert!(scripts_off(&words(off)), "{off:?}");
        }
        for on in [
            &["install", "ex@1"][..], &["--ignore-scripts=true"], &["--", "--ignore-scripts"], &["---", "--ignore-scripts"],
            // Another flag's value.
            &["--userconfig", "--ignore-scripts"],
        ] {
            assert!(!scripts_off(&words(on)), "{on:?}");
        }
        for back in ["--no-ignore-scripts", "--no-ignore-scripts=true", "--ignore-scripts=false", "--ignore-scripts=0", "--ignore-scripts=", "-ignore-scripts=false", "--ignore-script=false", "--no-ignore", "--no-no-ignore-scripts", "--Ignore-Scripts=false"] {
            for both in [["install", "--ignore-scripts", back, "ex@1"], ["install", back, "--ignore-scripts", "ex@1"]] {
                assert!(!scripts_off(&words(&both)), "{both:?}");
            }
        }
        assert!(!scripts_off(&words(&["install", "--ignore-scripts", "false", "ex@1"])));
    }

    /// An install and a run take the same `node`: a refused one first on the
    /// `PATH` is said by both, not passed over for a good one after it, nor
    /// told as no Node.js at all.
    #[test]
    fn a_refused_node_first_on_the_path_is_said_and_never_passed_over() {
        let data = scratch("refused-first");
        let whole = scratch("refused-whole");
        put(&whole, &node_name(), b"node");
        put(&whole, "node_modules/npm/bin/npm-cli.js", SCRIPT);
        let refused = put(&data.join(DIR), &format!("tools/{}", node_name()), b"node");
        let refused = refused.parent().unwrap();
        let off = words(&["install", "--ignore-scripts", "ex-tool@1.0.0"]);
        for path in [&[refused, whole.as_path()][..], &[refused]] {
            let runner = runner(&data, path);
            let said = runner.npm_by_node(&off).unwrap_err();
            assert!(said.contains("integrations folder"), "{said}");
            assert_eq!(runner.node_program().unwrap_err(), said);
        }
        assert!(runner(&data, &[&whole, refused]).npm_by_node(&off).is_ok(), "one after it is never looked at");
        for dir in [data, whole] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// Pill's integrations folder is known in any letter case where the
    /// system ignores it, and through a link to it, though the `node` there
    /// leads out of it again.
    #[test]
    fn a_node_in_the_integrations_folder_is_refused_however_the_path_names_it() {
        // Letter case ignored on every system, as on Windows.
        let deep = crate::vm::sockets::testing::Deep::new();
        let data = crate::vm::paths::resolved(&deep.data);
        let outside = scratch("outside");
        put(&outside, &node_name(), b"node");
        assert!(runner(&data, &[&outside]).node_program().is_ok_and(|node| node.is_some()));
        // Where case is told apart this is another folder, made to be there.
        let shouted = data.with_file_name("DATA").join(DIR);
        std::fs::create_dir_all(data.join(DIR)).unwrap();
        std::fs::create_dir_all(&shouted).unwrap();
        link_folder(&outside, &shouted.join("tools"));
        let refused = |path: &Path| runner(&data, &[path]).node_program().unwrap_err();
        assert!(refused(&shouted.join("tools")).contains("integrations folder"));
        // `node` itself a link out of it, its folder reached by another name.
        #[cfg(unix)]
        {
            let inside = data.join(DIR).join("linked");
            std::fs::create_dir_all(&inside).unwrap();
            std::os::unix::fs::symlink(outside.join("node"), inside.join("node")).unwrap();
            let named = scratch("named");
            link_folder(&inside, &named.join("bin"));
            assert!(refused(&named.join("bin")).contains("integrations folder"));
            let _ = std::fs::remove_dir_all(named);
        }
        let _ = std::fs::remove_dir_all(outside);
    }

    /// The profiles' folder, and what is kept for this machine's own runs,
    /// are kept apart from programs in any letter case too: one inside
    /// either, and one in a folder that holds them.
    #[test]
    fn a_program_beside_the_profiles_is_refused_in_any_letter_case() {
        let _deep = crate::vm::sockets::testing::Deep::new();
        let integrations = Path::new("/L/Pill/integrations");
        for program in ["/l/pill/INTEGRATIONS/Profiles/ex/default/tool", "/l/pill/INTEGRATIONS/Local/ex/default/tool", "/L/PILL/tool"] {
            assert!(super::super::check_apart(Path::new(program), integrations).unwrap_err().contains("kept apart"), "{program}");
        }
        for program in ["/L/Pill/integrations/bin/tool", "/L/Pill/integrations/profiles-2/tool", "/L/Pill/integrations/local-2/tool", "/tool"] {
            assert_eq!(super::super::check_apart(Path::new(program), integrations), Ok(()), "{program}");
        }
    }

    /// A `node` Pill would not run as an interpreter, it does not run here:
    /// one in its own integrations folder, or that is another program.
    #[test]
    fn a_node_that_is_not_nodes_own_is_never_run() {
        let data = scratch("odd-node");
        let inside = put(&data.join(DIR), "profiles/ex/default/bin/node", b"node");
        let inside = if cfg!(windows) { put(&data.join(DIR), "profiles/ex/default/bin/node.exe", b"node") } else { inside };
        assert!(runner(&data, &[inside.parent().unwrap()]).node_program().unwrap_err().contains("integrations folder"));
        #[cfg(unix)]
        for real in ["bash", "deno", "volta-shim"] {
            let tools = scratch("odd-tools");
            let at = put(&tools, &format!("real/{real}"), b"x");
            std::os::unix::fs::symlink(&at, tools.join("node")).unwrap();
            assert!(runner(&data, &[&tools]).node_program().is_err(), "{real}");
            let _ = std::fs::remove_dir_all(tools);
        }
        assert_eq!(Runner { data: data.clone(), path: OsString::from("relative"), clipboard: Clipboard::Unavailable, mcp: None }.node_program(), Ok(None), "absolute folders alone");
        let run = IntegrationRunSpec { integration_id: "ex".into(), profile: "default".into(), program: "ex".into(), ..IntegrationRunSpec::default() };
        assert_eq!(runner(&data, &[]).locate(&run), Ok(Located::Missing("ex".into())));
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn the_shell_is_named_by_its_full_path_or_not_at_all() {
        let whole = if cfg!(windows) { r"C:\Windows\system32\cmd.exe" } else { "/windows/cmd.exe" };
        let named = |env: &[(&str, &str)]| {
            let mut env: BTreeMap<String, String> = env.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect();
            name_the_shell(&mut env);
            env.get("SHELL").cloned()
        };
        assert_eq!(named(&[("COMSPEC", whole)]).as_deref(), Some(whole));
        assert_eq!(named(&[("COMSPEC", "cmd.exe")]), None, "never one looked for");
        assert_eq!(named(&[]), None);
        assert_eq!(named(&[("COMSPEC", whole), ("SHELL", "kept")]).as_deref(), Some("kept"));
    }

    #[test]
    fn the_empty_device_is_windows_own_there() {
        for (word, there) in [("/dev/null", r"\\.\NUL"), ("--env=/dev/null", r"--env=\\.\NUL"), ("-e=/dev/null", r"-e=\\.\NUL")] {
            assert_eq!((null_device(true, word), null_device(false, word)), (there.to_owned(), word.to_owned()));
        }
        for word in ["/dev/null/x", "x/dev/null", "--env", "--env/dev/null", "https://h/dev/null", "a=/dev/null", ""] {
            assert_eq!(null_device(true, word), word);
        }
    }
}

/// Live on Windows, as a standard user on a verified build, with its
/// own Node.js: `cargo test -p pill-node --lib integrations::npm_node::live
/// -- --ignored --test-threads=1`.
#[cfg(all(test, windows))]
mod live {
    use std::time::Duration;

    use pill_proto::integrations_exec::{INSTALL_DIR, INSTALL_ENV, InstallOrder, InstallStep, IntegrationRunSpec};

    use super::super::{Clipboard, DIR, Ended, INSTALLS, IntegrationOp, IntegrationResult, Raw, bounded_fed};
    use super::*;

    fn here(name: &str) -> Runner {
        let data = std::env::temp_dir().join(format!("pill-npm-live-{name}-{}", uuid::Uuid::new_v4().simple())).join("data");
        std::fs::create_dir_all(&data).unwrap();
        Runner { data: crate::vm::paths::resolved(&data), path: std::env::var_os("PATH").unwrap(), clipboard: Clipboard::Unavailable, mcp: None }
    }

    /// `pill_plugin::installer`'s own words for an npm install.
    fn order(id: &str, package: &str, version: &str, program: &str) -> InstallOrder {
        let argv = ["npm", "install", "--prefix", INSTALL_DIR, "--ignore-scripts", "--no-audit", "--no-fund", "--save-exact", "--userconfig"].map(str::to_owned).into_iter();
        let argv = argv.chain([format!("{INSTALL_DIR}/.pill-npmrc-user"), "--globalconfig".into(), format!("{INSTALL_DIR}/.pill-npmrc-global"), format!("{package}@{version}")]).collect();
        InstallOrder {
            plugin_id: format!("dev.pill.{id}"),
            integration_id: id.into(),
            program: Some(program.into()),
            version: Some(version.into()),
            step: InstallStep::Command {
                argv,
                env: INSTALL_ENV.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
                expected_version: version.into(),
                uv_package: None,
                npm_package: Some(package.into()),
                bin_dir: Some("node_modules/.bin".into()),
                files: BTreeMap::new(),
            },
            os_support: vec!["windows".into()],
        }
    }

    /// A run through the integration path itself, held offline or not.
    async fn ran(runner: &Runner, run: &IntegrationRunSpec, confined: bool, stdin: Option<&[u8]>, wait: u64) -> Result<Ended, String> {
        let run = IntegrationRunSpec { proxied: confined, ..run.clone() };
        let prepared = runner.prepare(&run, &run.argv, false, false)?;
        assert!(prepared.program.ends_with("node.exe") && prepared.confine.is_some() == confined, "{}", prepared.program.display());
        bounded_fed(&prepared, Duration::from_secs(wait), 64 * 1024, false, stdin, Raw::Text).await
    }

    fn shown(ended: &Result<Ended, String>) -> String {
        match ended {
            Ok(ended) => format!("exit={:?} timed_out={} ms={} out={:?} err={:?}", ended.exit_code, ended.timed_out, ended.duration_ms, ended.stdout.chars().take(700).collect::<String>(), ended.stderr.chars().take(700).collect::<String>()),
            Err(why) => format!("refused={why:?}"),
        }
    }

    /// A package of this test's own, put where npm would put it and pointed
    /// at as an install points: its words reach it whole, and held in an
    /// AppContainer it reads and writes its own folder, and nothing of the
    /// person's, of another profile's, nor the network.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "live: Windows, a verified build, Node.js"]
    async fn live_a_script_runs_by_node_and_is_held_by_its_container() {
        let runner = here("held");
        let version = runner.data.join(DIR).join(INSTALLS).join("dev.pill.ex").join("1.0.0");
        let package = version.join("node_modules").join("ex-tool");
        std::fs::create_dir_all(package.join("lib")).unwrap();
        std::fs::write(package.join("package.json"), r#"{"name":"ex-tool","version":"1.0.0","type":"module","bin":{"ex":"bin/ex"}}"#).unwrap();
        std::fs::write(package.join("lib").join("m.js"), "export const loaded = 'module';\n").unwrap();
        let secret = runner.data.parent().unwrap().join("person-secret.txt");
        std::fs::write(&secret, "SECRET").unwrap();
        let other = runner.data.join(DIR).join("secrets").join("other.json");
        std::fs::create_dir_all(other.parent().unwrap()).unwrap();
        std::fs::write(&other, "SECRET").unwrap();
        std::fs::create_dir_all(package.join("bin")).unwrap();
        std::fs::write(
            package.join("bin").join("ex"),
            r#"#!/usr/bin/env node
import { loaded } from '../lib/m.js';
import fs from 'node:fs'; import net from 'node:net'; import { spawnSync } from 'node:child_process';
const [read, other, ...rest] = process.argv.slice(2);
const tried = (f) => { try { return f(); } catch (e) { return 'refused:' + e.code; } };
const dial = (host, port) => new Promise((done) => { const s = net.connect({ host, port, timeout: 4000 }); s.on('connect', () => { s.destroy(); done('connected'); }); s.on('error', (e) => done('refused:' + e.code)); s.on('timeout', () => { s.destroy(); done('refused:timeout'); }); });
// A child of its own, its output this run's: Windows' own shell, which a
// container may read and run. It says it ran, then reads what it is not let.
const shell = (stdio) => { const r = spawnSync(process.env.ComSpec, ['/d', '/s', '/c', `"echo child:ran& type "${read}""`], { stdio, windowsVerbatimArguments: true }); return r.error ? 'refused:' + r.error.code : 'ended:' + r.status; };
// Another Node.js: where Node's own folder is closed to containers, none.
const node = () => { const r = spawnSync(process.execPath, ['-e', ''], { stdio: 'ignore' }); return r.error ? 'refused:' + r.error.code : 'ended:' + r.status; };
const out = { loaded, rest, execArgv: process.execArgv,
  own: tried(() => { fs.writeFileSync('own.txt', 'x'); return fs.readFileSync('own.txt', 'utf8'); }),
  person: tried(() => fs.readFileSync(read, 'utf8')), other: tried(() => fs.readFileSync(other, 'utf8')),
  package_written: tried(() => { fs.writeFileSync(new URL('../planted.js', import.meta.url), 'x'); return 'written'; }),
  child: shell(['ignore', 'inherit', 'inherit']), child_node: node(),
  net: await dial('1.1.1.1', 443), loopback: await dial('127.0.0.1', Number(rest.at(-1))) };
console.log('\n' + JSON.stringify(out));
"#,
        )
        .unwrap();
        let at = bin_program(&version, "ex-tool", "1.0.0", "ex").unwrap();
        std::fs::create_dir_all(runner.bin()).unwrap();
        runner.link_as("ex", &at, Pointed::NodeScript).unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let rest = ["--eval", "process.exit(7)", "a b", "\" & calc & \"", "%PATH%", "^&|<>", "\\\\\"", "", "ünï"].map(str::to_owned).into_iter().chain([listener.local_addr().unwrap().port().to_string()]).collect::<Vec<_>>();
        let argv = [secret.to_string_lossy().into_owned(), other.to_string_lossy().into_owned()].into_iter().chain(rest.iter().cloned()).collect::<Vec<_>>();
        let run = IntegrationRunSpec { integration_id: "ex".into(), profile: "default".into(), program: "ex".into(), argv: argv.clone(), ..IntegrationRunSpec::default() };
        let free = ran(&runner, &run, false, None, 90).await;
        println!("live: free {}", shown(&free));
        // What it said last, and what its child said before it.
        let read = |ended: Result<Ended, String>| {
            let ended = ended.unwrap();
            let (child, said) = ended.stdout.trim_end().rsplit_once('\n').unwrap();
            (serde_json::from_str::<Value>(said).unwrap(), format!("{child}{}", ended.stderr))
        };
        let (said, child) = read(free);
        assert_eq!((&said["loaded"], &said["rest"], &said["person"], &said["loopback"]), (&"module".into(), &serde_json::json!(rest), &"SECRET".into(), &"connected".into()), "the probe itself sees what is there to see");
        assert!(child.contains("child:ran") && child.contains("SECRET") && said["child"] == "ended:0", "and so does its child: {child:?} {said}");
        // It writes in its package too: taken away, so that what is there
        // after the held run is the held run's.
        assert_eq!(said["package_written"], "written");
        std::fs::remove_file(package.join("planted.js")).unwrap();
        // A caller elsewhere may name no path of this machine's: the two
        // folders are given as the manifest's own words.
        let held = IntegrationRunSpec { fixed_args: argv[..2].to_vec(), argv: rest.iter().filter(|word| !word.contains(['\\', '%'])).cloned().collect(), ..run };
        // Why [`CONFINED_FLAGS`]: the same run without them, shown alone.
        let mut plain = runner.prepare(&IntegrationRunSpec { proxied: true, ..held.clone() }, &held.argv, false, false).unwrap();
        plain.args.retain(|word| !CONFINED_FLAGS.contains(&word.as_str()));
        println!("live: held with no flags {}", shown(&bounded_fed(&plain, Duration::from_secs(120), 64 * 1024, false, None, Raw::Text).await));
        drop(plain);
        let confined = ran(&runner, &held, true, None, 120).await;
        println!("live: held {}", shown(&confined));
        let (said, child) = read(confined);
        assert_eq!((&said["loaded"], &said["own"]), (&"module".into(), &"x".into()));
        assert_eq!(said["rest"], serde_json::json!(held.argv));
        for kept in ["person", "other", "package_written", "net", "loopback"] {
            assert!(said[kept].as_str().unwrap().starts_with("refused"), "{kept}: {said}");
        }
        assert!(!package.join("planted.js").exists());
        assert!(child.contains("child:ran") && !child.contains("SECRET") && said["child"] == "ended:1", "its child runs, and is held as it is: {child:?} {said}");
        // A child whose output is piped (`spawnSync`'s default), shown alone,
        // free and held: what comes of it is Windows' and Node's to say.
        std::fs::write(package.join("bin").join("ex"), "#!/usr/bin/env node\nimport { spawnSync } from 'node:child_process';\nconst r = spawnSync(process.env.ComSpec, ['/d', '/c', 'echo piped']);\nconsole.log(r.error ? 'refused:' + r.error.code : 'said:' + r.stdout);\n").unwrap();
        for confined in [false, true] {
            println!("live: piping held={confined} {}", shown(&ran(&runner, &held, confined, None, 15).await));
        }
        let _ = std::fs::remove_dir_all(runner.data.parent().unwrap());
    }

    /// Real packages, by the real npm: `PILL_NPM_LIVE` names a JSON file,
    /// `[{"id", "package", "version", "program", "args", "env", "argv",
    /// "stdin"?, "wait"?}]`. Each is installed, installed again (npm not run),
    /// and its `argv` run free and held. What came of each is printed;
    /// one that does not install or whose free run fails is a failure.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    #[ignore = "live: Windows, a verified build, Node.js, the network"]
    async fn live_real_packages_install_and_run() {
        let list: Vec<Value> = serde_json::from_slice(&std::fs::read(std::env::var("PILL_NPM_LIVE").expect("PILL_NPM_LIVE")).unwrap()).unwrap();
        let strings = |value: &Value| value.as_array().map(|all| all.iter().map(|one| one.as_str().unwrap().to_owned()).collect::<Vec<_>>()).unwrap_or_default();
        let mut failed = Vec::new();
        for one in &list {
            let said = |name: &str| one[name].as_str().unwrap_or_default().to_owned();
            let id = said("id");
            let runner = here(&id);
            let started = std::time::Instant::now();
            let installed = runner.answer(IntegrationOp::Install { install: order(&id, &said("package"), &said("version"), &said("program")) }).await;
            println!("live: {id} install {installed:?} ms={}", started.elapsed().as_millis());
            if !matches!(installed, IntegrationResult::Installed { installed: true, .. }) {
                failed.push(format!("{id}: install"));
                continue;
            }
            let started = std::time::Instant::now();
            let again = runner.answer(IntegrationOp::Install { install: order(&id, &said("package"), &said("version"), &said("program")) }).await;
            println!("live: {id} again {again:?} ms={}", started.elapsed().as_millis());
            if again != installed {
                failed.push(format!("{id}: installed again"));
            }
            let env = one["env"].as_object().map(|env| env.iter().map(|(name, value)| (name.clone(), value.as_str().unwrap().to_owned())).collect()).unwrap_or_default();
            let run = IntegrationRunSpec { integration_id: id.clone(), profile: "default".into(), program: said("program"), fixed_args: strings(&one["args"]), env_defaults: env, argv: strings(&one["argv"]), ..IntegrationRunSpec::default() };
            let (stdin, wait) = (one["stdin"].as_str().map(str::as_bytes), one["wait"].as_u64().unwrap_or(90));
            let free = ran(&runner, &run, false, stdin, wait).await;
            println!("live: {id} free {}", shown(&free));
            let wants = said("wants");
            if !free.as_ref().is_ok_and(|ended| (stdin.is_some() || ended.exit_code == Some(0)) && ended.stdout.contains(&wants)) {
                failed.push(format!("{id}: run"));
            }
            let held = ran(&runner, &run, true, stdin, wait).await;
            println!("live: {id} held {}", shown(&held));
            if !held.as_ref().is_ok_and(|ended| ended.stdout.contains(&wants)) {
                println!("live: {id} HELD-DIFFERS");
            }
            let _ = std::fs::remove_dir_all(runner.data.parent().unwrap());
        }
        assert!(failed.is_empty(), "{failed:?}");
    }
}
