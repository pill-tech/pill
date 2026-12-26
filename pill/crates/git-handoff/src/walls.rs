//! git kept by the system to the folders it is to write: Landlock on Linux,
//! Seatbelt (`sandbox-exec`) on macOS. It reads, runs and connects as it would.
//!
//! Where neither is (Windows, a Linux kernel without Landlock) git runs with
//! what was looked at before it alone ([`pill_git_confine::hold_within`]): a
//! folder swapped for a link in the moment after is followed. No Isolated VM,
//! whose guest writes the folder from outside this machine's own rules, runs
//! on such a Linux (its helper is held by Landlock, or not started).

use std::path::Path;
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
        let path = folder.to_str().filter(|path| !path.chars().any(char::is_control)).ok_or_else(|| format!("{}: a folder of this name cannot be told to the system's sandbox", folder.display()))?;
        rules.push_str(&format!("(allow file-write* file-link (subpath \"{}\"))\n", path.replace('\\', "\\\\").replace('"', "\\\"")));
    }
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
}
