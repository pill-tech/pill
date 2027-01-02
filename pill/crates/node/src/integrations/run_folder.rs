//! What of this machine's own a run is given past its profile: the folder it
//! starts in, where that is not one made for it alone, and the person's
//! kubeconfig.
//!
//! - **A thread's own folder** ([`RunFolder::Thread`]), for a tool audited to
//!   work on the files beside it (Bruno, MLflow, Pandoc), on a run from this
//!   machine alone. The hub names the thread, the folder it was given and
//!   may write (never one a caller names; none, and it is the one this node
//!   made for it) and, apart, the one in it the caller asked for. Here its
//!   links are followed and what they lead to is held inside the thread's own
//!   and out of pill's integrations (profiles, secrets, other runs).
//! - **One the profile keeps** ([`RunFolder::Profile`]), on a call from
//!   elsewhere alone: inside the profile's folder, and granted to that call's
//!   sandbox with it, or by itself where the tool is kept from the rest
//!   ([`between_calls`]). Never for a run from this machine, which nothing
//!   confines and which would start among what a confined one left there.
//! - **The kubeconfig** ([`host_kubeconfig`]) is this module's own list, never
//!   a manifest's word: no integration asks for a file of the person's.

use std::ffi::OsString;

use pill_proto::integrations_exec::{PROFILE_RUN_FOLDER, RunFolder, run_folder_within_check};

use super::*;

/// The variable `kubectl` and Helm read their configuration's place from.
pub(super) const KUBECONFIG: &str = "KUBECONFIG";

/// The integrations, by catalog id and program, that act on the clusters the
/// person's own kubeconfig names and have no sign-in of their own.
const HOST_KUBECONFIG: &[(&str, &str)] = &[("kubectl", "kubectl"), ("helm", "helm")];

/// The folder `run` starts in, where it names one: checked, its links
/// followed. `dir`: its profile's own, made already. Any that is not what it
/// should be refuses the run, never falls back to another folder.
pub(super) fn folder(run: &IntegrationRunSpec, data: &Path, dir: &Path) -> Result<Option<PathBuf>, String> {
    match &run.run_folder {
        None => Ok(None),
        Some(RunFolder::Profile) => {
            if !run.proxied {
                return Err("only a call from elsewhere starts in a folder its profile keeps".into());
            }
            let kept = dir.join(PROFILE_RUN_FOLDER);
            private_dir(&kept)?;
            Ok(Some(kept))
        }
        Some(RunFolder::Thread { thread, root, within }) => {
            if run.proxied {
                return Err("a call from elsewhere never starts in a thread's folder on this machine".into());
            }
            // `CreateProcess` looks for a program in the folder it starts in
            // before `PATH`: a tool's helper there would be the thread's.
            if cfg!(windows) {
                return Err("on Windows an integration starts in an empty folder of its own: name files by their full paths".into());
            }
            thread_folder(thread, root.as_deref(), within.as_deref(), data).map(Some)
        }
    }
}

/// `within` in `thread`'s folder, both with their links followed: `root`, the
/// one it was given, else the one this node made for it.
fn thread_folder(thread: &pill_proto::ThreadId, root: Option<&str>, within: Option<&str>, data: &Path) -> Result<PathBuf, String> {
    if let Some(within) = within {
        run_folder_within_check(within)?;
    }
    let own = match root {
        Some(root) => {
            let root = crate::sessions::expand(root);
            if !root.is_absolute() {
                return Err("this thread's folder is not a full path".into());
            }
            std::fs::canonicalize(&root).map_err(|err| format!("this thread's folder could not be opened: {err}"))?
        }
        None => crate::file_write::own_folder(data, thread.as_str()).ok_or("this thread has no folder of its own on this machine")?,
    };
    if own.parent().is_none() {
        return Err("a run never starts in the whole disk: give this thread a folder".into());
    }
    let named = within.unwrap_or(".");
    let real = std::fs::canonicalize(own.join(named)).map_err(|err| format!("`{named}` in this thread's folder could not be opened: {err}"))?;
    if !real.starts_with(&own) {
        return Err(format!("`{named}` leads out of this thread's folder"));
    }
    if !real.is_dir() {
        return Err(format!("`{named}` in this thread's folder is not a folder"));
    }
    let pills = data.join(DIR);
    if real.starts_with(std::fs::canonicalize(&pills).unwrap_or(pills)) {
        return Err("a run never starts in the folder Pill keeps integrations in".into());
    }
    Ok(real)
}

/// The kubeconfig `run` is told to read: the node's own `KUBECONFIG`, else
/// the person's `~/.kube/config`, for the tools that act on it alone
/// ([`HOST_KUBECONFIG`]); none for any other.
///
/// Always said, there or not. On Linux `HOME` is the profile's own, where
/// the tool would find none; and a call from elsewhere may write there, so a
/// kubeconfig one left (its `exec:` names a program to run) is never read by
/// a run nothing confines.
pub(super) fn host_kubeconfig(run: &IntegrationRunSpec, host: impl Fn(&str) -> Option<OsString>) -> Option<String> {
    if !HOST_KUBECONFIG.iter().any(|(id, program)| *id == run.integration_id && *program == run.program) {
        return None;
    }
    // Full paths alone: the node was started in one folder, the run in
    // another.
    let said: Vec<PathBuf> = host(KUBECONFIG).map(|said| std::env::split_paths(&said).filter(|path| path.is_absolute()).collect()).unwrap_or_default();
    // Windows sets no `HOME`: the person's is `USERPROFILE` there.
    let own = || host(ISOLATED_HOME.0).filter(|home| !home.is_empty()).or_else(|| if cfg!(windows) { host("USERPROFILE") } else { None }).map(PathBuf::from).filter(|home| home.is_absolute()).map(|home| home.join(".kube").join("config"));
    let paths = if said.is_empty() { own().into_iter().collect() } else { said };
    let joined = std::env::join_paths(paths).ok().and_then(|joined| joined.into_string().ok()).filter(|joined| !joined.is_empty());
    // No home at all: an empty configuration, never the profile's.
    Some(joined.unwrap_or_else(|| if cfg!(windows) { "NUL" } else { "/dev/null" }.to_owned()))
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-run-folder-{name}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(dir).unwrap()
    }

    fn at(proxied: bool, folder: RunFolder) -> IntegrationRunSpec {
        IntegrationRunSpec { integration_id: "bruno".into(), profile: "default".into(), program: "bru".into(), proxied, run_folder: Some(folder), ..IntegrationRunSpec::default() }
    }

    const THREAD: &str = "thr_01ARZ3NDEKTSV4RRFFQ69G5F01";

    fn thread(root: &Path, within: Option<&str>) -> RunFolder {
        RunFolder::Thread { thread: THREAD.parse().unwrap(), root: Some(root.to_string_lossy().into_owned()), within: within.map(str::to_owned) }
    }

    /// A thread given no folder works in the one this node made for it, by
    /// its own name alone: never another thread's through a link, and none
    /// where there is none.
    #[test]
    fn a_thread_given_no_folder_starts_in_the_one_made_for_it() {
        let dir = scratch("made");
        let (data, other) = (dir.join("data"), "thr_01ARZ3NDEKTSV4RRFFQ69G5F02");
        let start = |id: &str, within: Option<&str>| folder(&at(false, RunFolder::Thread { thread: id.parse().unwrap(), root: None, within: within.map(str::to_owned) }), &data, &dir.join("profile"));
        assert!(start(THREAD, None).unwrap_err().contains("no folder of its own"));
        let own = data.join("threads").join(THREAD);
        std::fs::create_dir_all(own.join("api")).unwrap();
        assert_eq!(start(THREAD, None), Ok(Some(own.clone())));
        assert_eq!(start(THREAD, Some("api")), Ok(Some(own.join("api"))));
        symlink(&own, data.join("threads").join(other)).unwrap();
        assert!(start(other, None).unwrap_err().contains("no folder of its own"), "a link to another thread's");
        std::fs::create_dir(data.join("threads/neighbour")).unwrap();
        symlink("../neighbour", own.join("next")).unwrap();
        assert!(start(THREAD, Some("next")).unwrap_err().contains("leads out"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The thread's own folder or one in it, by its real path; a link that
    /// stays inside is followed.
    #[test]
    fn a_run_starts_in_the_threads_folder_or_one_in_it() {
        let dir = scratch("fine");
        let (work, data) = (dir.join("work"), dir.join("data"));
        std::fs::create_dir_all(work.join("api/users")).unwrap();
        symlink("api", work.join("link")).unwrap();
        symlink(&work, dir.join("work-link")).unwrap();
        let start = |root: &Path, within| folder(&at(false, thread(root, within)), &data, &dir.join("profile"));
        assert_eq!(start(&work, None), Ok(Some(work.clone())));
        assert_eq!(start(&work, Some(".")), Ok(Some(work.clone())));
        assert_eq!(start(&work, Some("api/users")), Ok(Some(work.join("api/users"))));
        assert_eq!(start(&work, Some("link/users")), Ok(Some(work.join("api/users"))));
        assert_eq!(start(&dir.join("work-link"), Some("api")), Ok(Some(work.join("api"))), "the thread's own folder may itself be a link");
        let none = IntegrationRunSpec { run_folder: None, ..at(false, RunFolder::Profile) };
        assert_eq!(folder(&none, &data, &dir), Ok(None), "none named: its own empty one");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Nothing a caller names, and no link planted in the thread's folder,
    /// starts a run outside it, nor in pill's own.
    #[test]
    fn a_run_never_starts_outside_the_threads_folder() {
        let dir = scratch("escape");
        let (work, data) = (dir.join("work"), dir.join("data"));
        let (outside, profile) = (dir.join("work-other"), data.join(DIR).join(PROFILES).join("x/y"));
        for made in [&work.join("api"), &outside.join("deep"), &profile] {
            std::fs::create_dir_all(made).unwrap();
        }
        std::fs::write(work.join("file"), "").unwrap();
        symlink(&outside, work.join("abs-link")).unwrap();
        symlink("../work-other", work.join("rel-link")).unwrap();
        symlink("/", work.join("api/root")).unwrap();
        symlink(&profile, work.join("to-profile")).unwrap();
        symlink("hop2", work.join("hop1")).unwrap();
        symlink(&outside, work.join("hop2")).unwrap();
        symlink("nowhere", work.join("dangling")).unwrap();
        let refused = |root: &Path, within: Option<&str>, says: &str| {
            let why = folder(&at(false, thread(root, within)), &data, &dir.join("profile")).unwrap_err();
            assert!(why.contains(says), "{} {within:?}: {why}", root.display());
        };
        for link in ["abs-link", "abs-link/deep", "rel-link", "api/root", "api/root/etc", "to-profile", "hop1"] {
            refused(&work, Some(link), "leads out of this thread's folder");
        }
        for climb in ["..", "../work-other", "api/../../work-other", "abs-link/.."] {
            refused(&work, Some(climb), "`..`");
        }
        let full = outside.to_string_lossy().into_owned();
        for full in [full.as_str(), "/etc", "~", "~/x"] {
            refused(&work, Some(full), "never an absolute path");
        }
        refused(&work, Some("file"), "not a folder");
        refused(&work, Some("dangling"), "could not be opened");
        refused(&work, Some("absent"), "could not be opened");
        refused(&dir.join("absent"), None, "could not be opened");
        refused(Path::new("work"), None, "not a full path");
        refused(Path::new("/"), None, "whole disk");
        // A thread whose folder holds pill's data (a whole home) starts in
        // no profile's folder through it.
        refused(&dir, Some("data/integrations/profiles/x/y"), "Pill keeps integrations in");
        refused(&profile, None, "Pill keeps integrations in");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Each kind is for one side alone, whatever the hub sent.
    #[test]
    fn a_call_from_elsewhere_never_starts_in_a_threads_folder_nor_a_run_from_here_in_the_profiles() {
        let dir = scratch("sides");
        let profile = dir.join("profile");
        std::fs::create_dir_all(&profile).unwrap();
        assert!(folder(&at(true, thread(&dir, None)), &dir.join("data"), &profile).unwrap_err().contains("never starts in a thread's folder"));
        assert!(folder(&at(false, RunFolder::Profile), &dir.join("data"), &profile).unwrap_err().contains("only a call from elsewhere"));
        assert!(!profile.join(PROFILE_RUN_FOLDER).exists());
        let kept = folder(&at(true, RunFolder::Profile), &dir.join("data"), &profile).unwrap().unwrap();
        assert!(kept == profile.join(PROFILE_RUN_FOLDER) && kept.is_dir());
        // A link left where it goes is refused, never followed.
        std::fs::remove_dir(&kept).unwrap();
        symlink(&dir, &kept).unwrap();
        assert!(folder(&at(true, RunFolder::Profile), &dir.join("data"), &profile).unwrap_err().contains("is a link"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `kubectl` and Helm are told the person's kubeconfig; nothing else is.
    #[test]
    fn the_persons_kubeconfig_is_for_kubectl_and_helm_alone() {
        let run = |id: &str, program: &str| IntegrationRunSpec { integration_id: id.into(), profile: "default".into(), program: program.into(), ..IntegrationRunSpec::default() };
        let host = |said: Option<&'static str>, home: Option<&'static str>| move |name: &str| match name {
            "KUBECONFIG" => said.map(OsString::from),
            "HOME" => home.map(OsString::from),
            other => panic!("{other} is not its to read"),
        };
        for id in ["kubectl", "helm"] {
            let told = |said, home| host_kubeconfig(&run(id, id), host(said, home)).unwrap();
            assert_eq!(told(None, Some("/home/ada")), "/home/ada/.kube/config");
            assert_eq!(told(Some(""), Some("/home/ada")), "/home/ada/.kube/config", "said empty is not said");
            assert_eq!(told(Some("/etc/k/one:/etc/k/two"), Some("/home/ada")), "/etc/k/one:/etc/k/two", "every one it lists");
            assert_eq!(told(Some("rel/config:/etc/k/two"), Some("/home/ada")), "/etc/k/two", "a relative one is of another folder");
            assert_eq!(told(Some("rel/config"), Some("/home/ada")), "/home/ada/.kube/config");
            assert_eq!(told(None, None), "/dev/null", "never the profile's own by default");
        }
        for (id, program) in [("argocd", "argocd"), ("kubectl", "helm"), ("me.someone.kubectl", "kubectl"), ("gcp", "gcloud")] {
            assert_eq!(host_kubeconfig(&run(id, program), host(Some("/etc/k/one"), Some("/home/ada"))), None, "{id}");
        }
    }
}
