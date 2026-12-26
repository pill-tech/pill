//! git kept by the system to the folders it is to write: Landlock on Linux,
//! Seatbelt (`sandbox-exec`) on macOS. It reads, runs and connects as it would.
//!
//! One whose words are passed on ([`crate::Git::reading_within`]) is kept in
//! what it reads as well ([`reading_only`]): its folders, git itself and what
//! any program needs of the system's.
//!
//! Where neither is (Windows, a Linux kernel without Landlock) git runs with
//! what was looked at before it alone ([`pill_git_confine::hold_within`]): a
//! folder swapped for a link in the moment after is followed. No Isolated VM,
//! whose guest writes the folder from outside this machine's own rules, runs
//! on such a Linux (its helper is held by Landlock, or not started).

use std::path::Path;
#[cfg(any(target_os = "linux", target_os = "macos", test))]
use std::path::PathBuf;
use std::process::Command;

use pill_git_confine::Folder;

/// The git at `bin`, to be given its arguments, that writes in `folders`
/// alone. They may be closed before it is started.
#[cfg(target_os = "linux")]
pub(crate) fn writing_only(bin: &Path, folders: &[&Folder]) -> Result<Command, String> {
    use pill_platform::confinement::linux;
    use std::os::fd::AsFd;
    use std::os::unix::process::CommandExt;

    let mut command = Command::new(bin);
    let abi = linux::abi();
    if abi >= 1 {
        let plan = linux::writer_plan(&folders.iter().map(|folder| folder.as_fd()).collect::<Vec<_>>(), abi)?;
        // SAFETY: `apply` makes system calls alone, on data made before the
        // fork; should it fail, git is not run.
        unsafe { command.pre_exec(move || linux::apply(&plan)) };
    }
    Ok(command)
}

#[cfg(target_os = "macos")]
pub(crate) fn writing_only(bin: &Path, folders: &[&Folder]) -> Result<Command, String> {
    let profile = seatbelt(&folders.iter().map(|folder| folder.path()).collect::<Vec<_>>())?;
    let mut command = Command::new("/usr/bin/sandbox-exec");
    command.arg("-p").arg(profile).arg(bin);
    Ok(command)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) fn writing_only(bin: &Path, _folders: &[&Folder]) -> Result<Command, String> {
    Ok(Command::new(bin))
}

/// [`writing_only`] for a git that also reads in `reads` and `writes` alone,
/// and what it needs of the system's.
#[cfg(target_os = "linux")]
pub(crate) fn reading_only(bin: &Path, reads: &[&Folder], writes: &[&Folder]) -> Result<Command, String> {
    use pill_platform::confinement::linux;
    use std::os::fd::AsFd;
    use std::os::unix::process::CommandExt;

    let mut command = Command::new(bin);
    let abi = linux::abi();
    if abi >= 1 {
        let paths: Vec<PathBuf> = SYSTEM.iter().map(PathBuf::from).chain(programs(bin)).collect();
        let plan = linux::reader_plan(&reads.iter().map(|folder| folder.as_fd()).collect::<Vec<_>>(), &paths, &writes.iter().map(|folder| folder.as_fd()).collect::<Vec<_>>(), abi)?;
        // SAFETY: as in [`writing_only`].
        unsafe { command.pre_exec(move || linux::apply(&plan)) };
    }
    Ok(command)
}

#[cfg(target_os = "macos")]
pub(crate) fn reading_only(bin: &Path, reads: &[&Folder], writes: &[&Folder]) -> Result<Command, String> {
    let paths = |folders: &[&Folder]| folders.iter().map(|folder| folder.path().to_path_buf()).collect::<Vec<_>>();
    let profile = seatbelt_reading(&paths(reads), &programs(bin), &paths(writes))?;
    let mut command = Command::new("/usr/bin/sandbox-exec");
    command.arg("-p").arg(profile).arg(bin);
    Ok(command)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) fn reading_only(bin: &Path, _reads: &[&Folder], _writes: &[&Folder]) -> Result<Command, String> {
    Ok(Command::new(bin))
}

/// What a git reads of the system's: programs and their libraries, and the
/// few files any program is started by. No `/opt`, `/srv`, `/usr/src` or all
/// of `/etc`: a repository may be there.
#[cfg(target_os = "linux")]
const SYSTEM: &[&str] = &[
    "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/libx32", "/usr/bin", "/usr/sbin", "/usr/lib", "/usr/lib32", "/usr/lib64", "/usr/libx32", "/usr/libexec", "/usr/share/git-core",
    "/usr/local/bin", "/usr/local/lib", "/usr/local/lib64", "/usr/local/libexec", "/usr/local/share/git-core", "/nix/store", "/gnu/store", "/run/current-system", "/snap",
    "/home/linuxbrew/.linuxbrew/bin", "/home/linuxbrew/.linuxbrew/lib", "/home/linuxbrew/.linuxbrew/opt", "/home/linuxbrew/.linuxbrew/Cellar",
    "/etc/alternatives", "/etc/gitattributes", "/etc/group", "/etc/ld.so.cache", "/etc/ld.so.conf", "/etc/ld.so.conf.d", "/etc/ld.so.preload", "/etc/localtime", "/etc/nsswitch.conf", "/etc/passwd",
    "/proc/cpuinfo", "/proc/meminfo", "/proc/stat", "/sys/devices/system/cpu",
];

/// Where the git at `bin` is, and what is its own: the file itself, its own
/// programs, and the programs and libraries beside them (one in a folder of the
/// member's brings its own). Git LFS too, the one program a `status` commonly
/// runs.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn programs(bin: &Path) -> Vec<PathBuf> {
    static KNOWN: std::sync::Mutex<std::collections::BTreeMap<PathBuf, Vec<PathBuf>>> = std::sync::Mutex::new(std::collections::BTreeMap::new());
    let known = || KNOWN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(found) = known().get(bin) {
        return found.clone();
    }
    let mut found: Vec<PathBuf> = [bin, Path::new("git-lfs")].into_iter().filter_map(on_path).collect();
    // (Asked of git, in no repository.)
    let mut asked = Command::new(bin);
    asked.arg("--exec-path").current_dir("/").stdin(std::process::Stdio::null());
    for var in pill_git_confine::AMBIENT_VARS {
        asked.env_remove(var);
    }
    // One that could not be started now may be the next time.
    let Ok(said) = asked.output() else { return found };
    if let Some(own) = String::from_utf8(said.stdout).ok().filter(|_| said.status.success()).and_then(|said| Path::new(said.trim()).canonicalize().ok()) {
        let home = std::env::var_os("HOME").and_then(|home| Path::new(&home).canonicalize().ok());
        found.extend(beside(&own, home.as_deref()));
    }
    found.retain(|path| path.exists());
    known().insert(bin.to_path_buf(), found.clone());
    found
}

/// What goes with git's own programs, which are at `own`: `<prefix>/libexec/
/// git-core`, or `<prefix>/lib/git-core`. Those alone where the prefix is the
/// member's `home` or a folder that is in, whose `lib` may hold anything. All
/// of an Xcode's tools, which Apple's `git` looks for its own among.
#[cfg(any(target_os = "linux", target_os = "macos", test))]
fn beside(own: &Path, home: Option<&Path>) -> Vec<PathBuf> {
    let mut found = vec![own.to_path_buf()];
    let prefix = own.parent().filter(|_| own.ends_with("git-core")).and_then(Path::parent);
    if let Some(prefix) = prefix.filter(|prefix| prefix.parent().is_some() && !home.is_some_and(|home| home.starts_with(prefix))) {
        found.extend(["bin", "lib", "lib64", "share/git-core", "etc/gitattributes"].map(|name| prefix.join(name)));
    }
    found.extend(own.ancestors().find(|at| at.ends_with("Contents/Developer")).map(Path::to_path_buf));
    found
}

/// The program `bin`, as it is found to be run, every link followed.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn on_path(bin: &Path) -> Option<PathBuf> {
    if bin.components().count() > 1 {
        return bin.canonicalize().ok();
    }
    std::env::split_paths(&std::env::var_os("PATH")?).map(|dir| dir.join(bin)).find(|at| at.is_file())?.canonicalize().ok()
}

/// Seatbelt goes by where a file really is, every link followed: a link in the
/// place of one of `folders` leads out of it. (Apple's `/usr/bin/git` keeps a
/// cache of where the real one is, `xcrun_db`, in the temporary folder: not
/// written here, as anything by that name would be.)
#[cfg(any(target_os = "macos", test))]
fn seatbelt(folders: &[&Path]) -> Result<String, String> {
    let mut rules = String::from(
        "(version 1)\n(allow default)\n(deny file-write* file-link)\n\
         (allow file-write* (literal \"/dev/null\") (literal \"/dev/zero\") (literal \"/dev/tty\") (literal \"/dev/dtracehelper\") (regex #\"^/dev/fd/\"))\n",
    );
    for folder in folders {
        rules.push_str(&format!("(allow file-write* file-link (subpath {}))\n", quoted(folder)?));
    }
    Ok(rules)
}

/// A path as a profile says it.
#[cfg(any(target_os = "macos", test))]
fn quoted(path: &Path) -> Result<String, String> {
    let text = path.to_str().filter(|text| !text.chars().any(char::is_control)).ok_or_else(|| format!("{}: a folder of this name cannot be told to the system's sandbox", path.display()))?;
    Ok(format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"")))
}

/// [`seatbelt`] for a git that reads nothing but `reads`, `programs`, `writes`
/// and what any program needs of the system's. The last rule that matches
/// holds. What is there, and how large, is still told: git looks at each folder
/// on the way to its own.
///
/// (Of `/usr/local`, `/opt` and `/Library`, where a repository may be, programs
/// alone. `xcrun_db` is where Apple's `git` finds the real one, at a cost each
/// time it cannot: in the temporary folder the system gives each user.)
#[cfg(any(target_os = "macos", test))]
fn seatbelt_reading(reads: &[PathBuf], programs: &[PathBuf], writes: &[PathBuf]) -> Result<String, String> {
    const SYSTEM: [&str; 32] = [
        "/System", "/bin", "/sbin", "/dev", "/usr/bin", "/usr/sbin", "/usr/lib", "/usr/libexec", "/usr/share", "/Library/Apple", "/Library/Developer", "/Applications", "/private/var/db", "/private/etc/gitattributes", "/private/etc/localtime", "/usr/local/bin", "/usr/local/lib", "/usr/local/libexec",
        "/usr/local/Cellar", "/usr/local/opt", "/usr/local/share/git-core", "/opt/homebrew/bin", "/opt/homebrew/lib", "/opt/homebrew/libexec", "/opt/homebrew/Cellar", "/opt/homebrew/opt", "/opt/homebrew/share/git-core", "/opt/local/bin", "/opt/local/lib", "/opt/local/libexec", "/opt/local/share/git-core", "/nix/store",
    ];
    let mut rules = seatbelt(&writes.iter().map(PathBuf::as_path).collect::<Vec<_>>())?;
    rules.push_str("(deny file-read-data (subpath \"/\"))\n(allow file-read-data (literal \"/\"))\n");
    for path in SYSTEM.iter().map(Path::new).chain(programs.iter().chain(reads).chain(writes).map(PathBuf::as_path)) {
        // (All there is would be let in again.)
        if path.parent().is_none() {
            return Err(format!("{}: git is not kept to what it reads in all of a disk", path.display()));
        }
        rules.push_str(&format!("(allow file-read-data (subpath {}))\n", quoted(path)?));
    }
    rules.push_str("(allow file-read-data (regex #\"^/private/var/folders/[^/]+/[^/]+/T/xcrun_db$\"))\n");
    Ok(rules)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_macs_profile_names_each_folder_and_no_more() {
        let profile = seatbelt(&[Path::new("/Users/a/own"), Path::new("/Users/a/q\"u\\o")]).unwrap();
        assert!(profile.starts_with("(version 1)\n(allow default)\n(deny file-write* file-link)\n"), "{profile}");
        assert!(profile.ends_with("(allow file-write* file-link (subpath \"/Users/a/own\"))\n(allow file-write* file-link (subpath \"/Users/a/q\\\"u\\\\o\"))\n"), "{profile}");
        assert!(seatbelt(&[Path::new("/a\n(allow file-write*)")]).is_err());
    }

    #[test]
    fn a_macs_profile_for_a_reader_keeps_all_but_its_folders_from_it() {
        let of = |paths: &[&str]| paths.iter().map(PathBuf::from).collect::<Vec<_>>();
        let profile = seatbelt_reading(&of(&["/code/a/own"]), &of(&["/Users/a/git/bin/git"]), &of(&["/private/var/folders/x/pill-git-1"])).unwrap();
        // All is denied first, and nothing after.
        let denied = profile.find("(deny file-read-data (subpath \"/\"))\n").unwrap();
        assert_eq!(profile.matches("(deny file-read").count(), 1, "{profile}");
        assert!(!profile[..denied].contains("allow file-read"), "{profile}");
        let given: Vec<&str> = profile.lines().filter_map(|line| line.strip_prefix("(allow file-read-data (subpath \"")?.strip_suffix("\"))")).collect();
        for path in ["/code/a/own", "/Users/a/git/bin/git", "/private/var/folders/x/pill-git-1", "/usr/lib", "/usr/local/Cellar", "/nix/store"] {
            assert!(given.contains(&path), "{path}: {profile}");
        }
        // No folder a repository may be kept in is given whole.
        for path in ["/", "/code", "/Users", "/Volumes", "/Library", "/opt", "/opt/homebrew", "/opt/local", "/private", "/private/etc", "/private/tmp", "/private/var", "/private/var/folders", "/usr", "/usr/local", "/usr/local/var", "/nix", "/nix/var"] {
            assert!(!given.contains(&path), "{path}: {profile}");
        }
        assert_eq!(profile.matches("(regex").count(), 2, "{profile}");
        assert!(profile.ends_with("(allow file-read-data (regex #\"^/private/var/folders/[^/]+/[^/]+/T/xcrun_db$\"))\n"), "{profile}");
        assert_eq!(profile.matches("(allow file-write* file-link (subpath").count(), 1, "{profile}");
        assert!(profile.contains("(allow file-write* file-link (subpath \"/private/var/folders/x/pill-git-1\"))"));
        assert!(seatbelt_reading(&of(&["/a\n(allow file-read-data)"]), &[], &[]).is_err());
        assert!(seatbelt_reading(&of(&["/"]), &[], &[]).is_err());
    }

    #[test]
    fn a_git_of_the_members_own_brings_what_is_beside_it_and_no_home() {
        let beside = |own: &str| beside(Path::new(own), Some(Path::new("/Users/a"))).iter().map(|path| path.to_str().unwrap().to_owned()).collect::<Vec<_>>();
        let tools = beside("/Users/a/tools/git/libexec/git-core");
        assert!(tools.contains(&"/Users/a/tools/git/bin".to_owned()) && tools.contains(&"/Users/a/tools/git/lib".to_owned()), "{tools:?}");
        for own in ["/Users/a/libexec/git-core", "/Users/libexec/git-core", "/libexec/git-core", "/Users/a/odd"] {
            assert_eq!(beside(own), [own], "{own}");
        }
        let xcode = beside("/Volumes/x/Xcode.app/Contents/Developer/usr/libexec/git-core");
        assert!(xcode.contains(&"/Volumes/x/Xcode.app/Contents/Developer".to_owned()), "{xcode:?}");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_git_and_its_own_programs_are_found() {
        let found = programs(Path::new("git"));
        assert!(found.iter().any(|path| path.is_file() && path.file_name().is_some_and(|name| name == "git")), "{found:?}");
        assert!(found.iter().any(|path| path.ends_with("git-core") && path.is_dir()), "{found:?}");
        assert!(!SYSTEM.contains(&"/etc") && !SYSTEM.contains(&"/opt") && !SYSTEM.contains(&"/usr"));
    }
}
