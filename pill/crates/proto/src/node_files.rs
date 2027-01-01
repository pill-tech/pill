//! Files a task needs, and files read from other nodes through the hub.
//!
//! When Hive starts or files a task it may say where it runs (`place`) and
//! which files and folders it needs (`paths`): the folders it works in and
//! hands on. Reading is not held to them: an agent of the owner's lists a
//! folder with `files.list_on_node` and reads a file with
//! `files.read_from_node`, any path on any connected node (and the files
//! the hub keeps, `node: "hub"`), at once and with no ask; the hub sends the
//! node's own `ListFolder` / `ReadFile` order as a member's own read
//! (`unrestricted`). A contact's conversation reads none of it.
//!
//! Plain data and pure checks: the record keeps the paths, the hub reads.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::{NodeId, PlaceId, ThreadId};
use crate::rows::SentFolder;

/// The most paths one task names.
pub const TASK_PATHS_MOST: usize = 32;
/// The longest one path may be, in characters.
pub const TASK_PATH_CHARS_MOST: usize = 1_024;
/// The most bytes one read from a node gives back.
pub const NODE_READ_MOST: u64 = 256 * 1024;
/// The most entries one page of a folder gives back.
pub const NODE_LIST_MOST: u32 = 500;

/// What every thread in a project is told of the node file tools.
pub const NODE_FILES_BRIEF: &str = "Files on other machines: list a folder with `files_list_on_node` and read a file with `files_read_from_node`, naming the `node` (or `place`) and a full `path` (or one under ~); the hub fetches it from that machine. A listing goes `depth` folders down, held to a `glob`; a read takes a line range (`start_line`, `end_line`) or the last lines (`tail_lines`). Find files by name with `files_find` and search inside them with `files_grep`. A path on a machine your work reaches is read at once, but for keys and logins (never read), a project's `.env` (the member is asked first) and, where folder access is fine-grained, one outside your folders (ask with `thread_allow_paths`). Name the node \"hub\" for the files the hub keeps, such as channel attachments. Change files there with `files_write_on_node`, `files_edit_on_node`, `files_move_on_node`, `files_delete_on_node` and `files_mkdir_on_node`: what they replace or delete is kept first, and never a key, a login or Pill's own state.";

/// A path put in one form: trimmed, `//` and `/./` collapsed, no trailing
/// `/` (but `/` itself). `None` for an empty one.
pub fn normal_path(path: &str) -> Option<String> {
    let path = path.trim();
    if path.is_empty() {
        return None;
    }
    let (lead, rest) = if let Some(rest) = path.strip_prefix('/') {
        ("/", rest)
    } else if path == "~" {
        return Some("~".into());
    } else if let Some(rest) = path.strip_prefix("~/") {
        ("~/", rest)
    } else {
        ("", path)
    };
    let parts: Vec<&str> = rest.split('/').filter(|part| !part.is_empty() && *part != ".").collect();
    let joined = parts.join("/");
    Some(match (lead, joined.is_empty()) {
        ("/", true) => "/".into(),
        ("~/", true) => "~".into(),
        _ => format!("{lead}{joined}"),
    })
}

/// `path` as a drive that folds letters reads it ([`crate::wire::folded`]),
/// put in one form again: a part left empty or `.` once its invisible
/// characters are gone (`/etc/\u{200B}/shadow`, `~/.\u{200B}/.pill`) is taken
/// out as [`normal_path`] takes any. `None` when nothing is left.
pub(crate) fn as_read(path: &str) -> Option<String> {
    normal_path(&crate::wire::folded(path))
}

/// Whole folders a task never names: the machine, a home folder, the
/// system's own. Matched without regard to case (macOS folders are not).
pub const BROAD: &[&str] = &[
    "/", "~", "~/library", "/users", "/home", "/root", "/etc", "/var", "/private", "/private/etc", "/private/var", "/system", "/library", "/usr", "/bin",
    "/sbin", "/opt", "/volumes", "/system/volumes", "/mnt", "/srv", "/applications",
];

/// The folder in a thread's own folder where a node keeps the homes it makes
/// for the thread's harnesses. A harness's sign-in is linked into them: on
/// Windows by a hard link, which looks like any file of the thread's and
/// leads nowhere to be told by, so the folder is held whole.
pub const THREAD_OVERLAYS: &str = ".pill-overlays";

/// Folders and files that hold secrets, by the names they go by inside
/// any folder: a thread's harnesses' homes, keys, cloud logins, the harnesses' and Git's sign-ins,
/// keychains and Pill's own state. A path that reaches into one is never a
/// task's, wherever it sits.
pub const SECRET_FOLDERS: &[&[&str]] = &[
    &[THREAD_OVERLAYS],
    &[".ssh"],
    &[".gnupg"],
    &[".aws"],
    &[".kube"],
    &[".docker"],
    &[".config", "gcloud"],
    &[".config", "gh"],
    &[".config", "glab-cli"],
    &[".local", "share", "pill"],
    &[".local", "share", "opencode", "auth.json"],
    &[".codex", "auth.json"],
    &[".claude", ".credentials.json"],
    &[".gemini", "oauth_creds.json"],
    &[".netrc"],
    &[".git-credentials"],
    &[".npmrc"],
    &["library", "keychains"],
    &["library", "application support", "pill"],
    // What runs on its own at login, at boot or on the next commit: a
    // folder a thread works in is never one that plants it.
    &["library", "launchagents"],
    &["library", "launchdaemons"],
    &[".git", "hooks"],
    &[".config", "systemd", "user"],
];

/// Folders that hold secrets only where a home folder keeps them: Pill's
/// own state is `~/.pill`, while a `.pill` inside a project's folder holds
/// a thread's attachments and is read like any other.
pub const HOME_SECRET_FOLDERS: &[&[&str]] = &[&[".pill"]];

/// The parts of an absolute path as they sit on the data volume: the
/// data volume's other names taken off, one by one, while something
/// follows them (`/System/Volumes/Data/Users/ana` and `/Volumes/Macintosh
/// HD/Users/ana` are `/Users/ana`). A folder on another disk named like a
/// system folder at its top (`/Volumes/<disk>/Users`) reads as one too:
/// it may be another Mac's, and is kept to what that would be.
fn on_data_volume<'a>(parts: &'a [&'a str]) -> &'a [&'a str] {
    let mut on = parts;
    loop {
        match on {
            ["system", "volumes", "data", rest @ ..] | ["volumes", _, rest @ ..] if !rest.is_empty() => on = rest,
            _ => return on,
        }
    }
}

/// The parts of an absolute path by the one name each folder has: as
/// [`on_data_volume`] gives them, and with macOS's `/private` taken off
/// too (`/private/tmp` is `/tmp`, `/private/var/root` is `/var/root`),
/// whichever comes first, while something follows them. For telling what a
/// folder is, never for reaching it.
fn one_name<'a>(parts: &'a [&'a str]) -> &'a [&'a str] {
    let mut on = on_data_volume(parts);
    while let ["private", rest @ ..] = on {
        if rest.is_empty() {
            break;
        }
        on = on_data_volume(rest);
    }
    on
}

/// Whether the parts of an absolute path are a whole volume:
/// `/volumes/<disk>` or `/system/volumes/<volume>`, also behind the data
/// volume's other names ([`on_data_volume`]).
fn volume_root_parts(parts: &[&str]) -> bool {
    let mut on = parts;
    loop {
        match on {
            ["volumes", _] | ["system", "volumes", _] => return true,
            ["system", "volumes", "data", rest @ ..] | ["volumes", _, rest @ ..] => on = rest,
            _ => return false,
        }
    }
}

/// Whether `path` (absolute, or under `~`) is a whole machine, a home
/// folder or one of the system's own ([`BROAD`]), also behind the data
/// volume's other names: `/System/Volumes/Data/Users` is `/Users`,
/// `/Volumes/Macintosh HD/Users/ana` a home. A home's own `Library`
/// (`/Users/ana/Library`, as `~/Library` is once `~` is expanded) is too,
/// and so is macOS's root's own home (`/var/root`).
/// Matched without regard to case. Never a task's folder, nor one an agent
/// moves or deletes.
pub fn too_broad(path: &str) -> bool {
    let Some(path) = normal_path(path) else { return false };
    let lower = path.to_lowercase();
    let parts: Vec<&str> = lower.split('/').filter(|part| !part.is_empty()).collect();
    let absolute = lower.starts_with('/');
    let on_volume: &[&str] = if absolute { on_data_volume(&parts) } else { &parts };
    let a_home = absolute && matches!(on_volume, ["users" | "home", _] | ["users" | "home", _, "library"] | ["root", "library"] | ["var", "root"] | ["var", "root", "library"] | ["private", "var", "root"] | ["private", "var", "root", "library"]);
    BROAD.contains(&lower.as_str()) || a_home || (absolute && on_volume.len() < parts.len() && BROAD.contains(&format!("/{}", on_volume.join("/")).as_str()))
}

/// Whether `path` is a whole volume (`/Volumes/<disk>`,
/// `/System/Volumes/<volume>`, or either behind the data volume's other
/// names), as it is written: one a sandbox is never sent, as its pack
/// could fill the machine's disk ([`crate::sandbox_jobs::pack_line`]
/// refuses one by its real path too), or as a drive that folds letters
/// reads it ([`as_read`]: `/Volume\u{17F}/Disk`). Matched without regard to
/// case.
pub fn whole_volume(path: &str) -> bool {
    let whole = |path: String| {
        let lower = path.to_lowercase();
        let parts: Vec<&str> = lower.split(['/', '\\']).filter(|part| !part.is_empty()).collect();
        lower.starts_with('/') && volume_root_parts(&parts)
    };
    normal_path(path).is_some_and(whole) || as_read(path).is_some_and(whole)
}

/// What follows the home folder in a path, part by part: after `~`, or
/// after `/Users/<name>`, `/home/<name>` or `/root`, also behind the data
/// volume's other names ([`on_data_volume`]).
pub fn under_home<'a>(parts: &'a [&'a str], absolute: bool) -> Option<&'a [&'a str]> {
    let parts = if absolute { on_data_volume(parts) } else { parts };
    match parts {
        ["~", rest @ ..] if !absolute => Some(rest),
        ["users" | "home", _, rest @ ..] if absolute => Some(rest),
        ["root", rest @ ..] if absolute => Some(rest),
        _ => None,
    }
}

/// Files that hold secrets, by their whole path.
pub const SECRET_FILES: &[&str] = &["/etc/shadow", "/etc/sudoers", "/etc/master.passwd", "/private/etc/shadow", "/private/etc/sudoers", "/private/etc/master.passwd"];

/// Whether a path (put in one form, see [`normal_path`]) reaches into a
/// folder or file that holds secrets: one of [`SECRET_FOLDERS`] anywhere
/// in it, or one of [`SECRET_FILES`]. By the path as written alone: one to
/// refuse is held to what a drive reads as well ([`secret_as_read`]).
pub fn path_is_secret(path: &str) -> bool {
    let lower = path.to_lowercase();
    let parts: Vec<&str> = lower.split(['/', '\\']).filter(|part| !part.is_empty() && *part != ".").collect();
    let whole = format!("/{}", parts.join("/"));
    if lower.starts_with('/') && SECRET_FILES.iter().any(|file| whole == *file || whole.starts_with(&format!("{file}/")) || whole.starts_with(&format!("{file}.d"))) {
        return true;
    }
    if SECRET_FOLDERS.iter().any(|folder| parts.windows(folder.len()).any(|window| window == *folder)) {
        return true;
    }
    under_home(&parts, lower.starts_with('/')).is_some_and(|rest| HOME_SECRET_FOLDERS.iter().any(|folder| rest.starts_with(folder)))
}

/// [`path_is_secret`], of the path as written or as a drive that folds
/// letters reads it ([`as_read`]): `~/.\u{17F}sh` is `~/.ssh` there,
/// `~/.p\u{200B}ill` is `~/.pill`, `/etc/\u{200B}/shadow` is `/etc/shadow`.
/// What a caller refuses by; one that lets a thread's own folder through
/// all the same tells it by the path as written ([`thread_workspace_of`]).
pub fn secret_as_read(path: &str) -> bool {
    path_is_secret(path) || as_read(path).is_some_and(|read| path_is_secret(&read))
}

/// Folders and files of the machine's user that hold keys and logins, by
/// the names they go by inside any folder: what an agent's read of a
/// machine never reaches ([`host_read`]). [`SECRET_FOLDERS`] without
/// Pill's own state (held by the walls of its data folders, which open onto
/// the threads the caller sees) and without what only runs on its own
/// (`.git/hooks`, `LaunchAgents`: never written, but read as any file is).
pub const HOST_VAULTS: &[&[&str]] = &[
    &[SSH_FOLDER],
    &[".gnupg"],
    &[".aws"],
    &[".kube"],
    &[".docker"],
    &[".config", "gcloud"],
    &[".config", "gh"],
    &[".config", "glab-cli"],
    &[".local", "share", "opencode", "auth.json"],
    &[".codex", "auth.json"],
    &[".claude", ".credentials.json"],
    &[".gemini", "oauth_creds.json"],
    &["library", "keychains"],
];

/// The files right under a home that hold logins, as [`HOST_VAULTS`] are
/// for a machine that resolves them where they really lie.
pub const HOST_LOGIN_FILES: &[&str] = &[".netrc", ".git-credentials", ".npmrc", ".pypirc", ".pgpass", ".htpasswd"];

/// The folder that holds SSH's keys: its public ones alone are read and
/// listed.
const SSH_FOLDER: &str = ".ssh";

/// The system's password files in `/etc` (`/private/etc` on macOS), and the
/// copies it keeps of them.
const HOST_SYSTEM_FILES: &[&str] = &["shadow", "shadow-", "gshadow", "gshadow-", "sudoers", "sudoers.d", "master.passwd"];

/// What an agent's read of a path on a machine of the owner's is, by the
/// names in it ([`host_read`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostRead {
    /// Read as any file.
    Open,
    /// A public key in the SSH folder (`~/.ssh/<name>.pub`): read, once it is
    /// seen to be a plain file of its own.
    PublicKey,
    /// A project's `.env`: read from another place only once the member
    /// said so, and never searched.
    Env,
    /// Keys and logins: never read, listed nor searched, and never asked
    /// about.
    Never,
}

/// A path as [`host_read`] compares it: the letters a drive takes for others
/// folded in, lower-cased, `/` between its parts, a `file://` and Windows'
/// `\\?\` taken off.
fn host_form(path: &str) -> String {
    let named = path.trim();
    let named = crate::wire::folded(named.strip_prefix("file://").unwrap_or(named)).replace('\\', "/").to_lowercase();
    match named.strip_prefix("//?/") {
        Some(rest) => rest.to_owned(),
        None => named,
    }
}

fn host_parts(form: &str) -> Vec<&str> {
    form.split('/').filter(|part| !part.is_empty() && *part != ".").collect()
}

/// Whether the parts of a path, written as [`host_form`] writes them, reach
/// into one of [`HOST_VAULTS`] or name one of the system's password files.
fn in_host_vault(parts: &[&str], absolute: bool) -> bool {
    if HOST_VAULTS.iter().any(|vault| parts.windows(vault.len()).any(|window| window == *vault)) {
        return true;
    }
    if !absolute {
        return false;
    }
    let on = match on_data_volume(parts) {
        ["private", rest @ ..] => rest,
        rest => rest,
    };
    matches!(on, ["etc", name, ..] if HOST_SYSTEM_FILES.contains(name))
}

/// Whether a file's name (one part of a path) says it is a private key, a
/// key store or a file of logins, wherever it lies.
pub fn is_private_key_or_vault_file(name: &str) -> bool {
    let name = host_form(name);
    if matches!(name.as_str(), "id_rsa" | "id_dsa" | "id_ecdsa" | "id_ed25519" | "id_ecdsa_sk" | "id_ed25519_sk") || HOST_LOGIN_FILES.contains(&name.as_str()) {
        return true;
    }
    name.rsplit_once('.').is_some_and(|(_, ext)| matches!(ext, "pem" | "key" | "p12" | "pfx" | "jks" | "keystore" | "kdbx" | "ppk" | "gpg" | "age"))
}

/// Whether a file's name (one part of a path) is a project's `.env`
/// (`.env`, `.env.local`, `.env.production`...), never its examples
/// (`.env.example`, `.env.sample`...), which hold no secret.
pub fn is_project_env(name: &str) -> bool {
    let name = host_form(name);
    match name.strip_prefix(".env") {
        Some("") => true,
        Some(rest) => rest.strip_prefix('.').is_some_and(|rest| !matches!(rest, "example" | "sample" | "template" | "dist" | "defaults" | "schema")),
        None => false,
    }
}

/// Whether a name (one part of a path) is a public key's (`<name>.pub`).
pub fn is_public_key_name(name: &str) -> bool {
    host_form(name).strip_suffix(".pub").is_some_and(|stem| !stem.is_empty())
}

/// Whether `path` is an SSH folder itself, in no other vault: listed, its
/// public keys alone.
pub fn is_ssh_folder(path: &str) -> bool {
    let form = host_form(path);
    matches!(host_parts(&form).split_last(), Some((last, above)) if *last == SSH_FOLDER && !in_host_vault(above, form.starts_with('/')))
}

/// What an agent's read of `path` is, by the names in it alone: whichever
/// way it is written (any case, letters a drive folds, a `file://`). Held
/// alike by the hub, before a machine is asked and on what it answers, and by
/// the machine, of the path as named and as it resolves (`pill_files`), which
/// alone knows a home kept elsewhere and what a link leads to.
pub fn host_read(path: &str) -> HostRead {
    let form = host_form(path);
    let absolute = form.starts_with('/');
    let parts = host_parts(&form);
    let Some((leaf, above)) = parts.split_last() else { return HostRead::Open };
    if is_private_key_or_vault_file(leaf) {
        return HostRead::Never;
    }
    if in_host_vault(&parts, absolute) {
        return match above.split_last() {
            Some((folder, rest)) if *folder == SSH_FOLDER && is_public_key_name(leaf) && !in_host_vault(rest, absolute) => HostRead::PublicKey,
            _ => HostRead::Never,
        };
    }
    if is_project_env(leaf) {
        return HostRead::Env;
    }
    HostRead::Open
}

/// What a read refused by [`HostRead::Never`] is said, of the path as asked:
/// never whether it is there.
pub fn host_never_read(path: &str) -> String {
    format!("{} holds keys, logins or Pill's own state, and is never read", path.trim())
}

/// What a read is said of a file with another name on the machine (a hard
/// link), where a folder of keys and logins there holds more files than are
/// looked at: it may be one of them, so it is refused, by its real reason.
pub fn host_link_unsure(path: &str) -> String {
    format!(
        "{} has another name on this machine (a hard link), and a folder of keys and logins there (`~/.docker` or `~/.kube`, say) holds too many files to tell whether it is one of them, so it is not read",
        path.trim()
    )
}

/// Whether a folder a task may name is still one to ask about before it
/// leaves the machine unasked: a whole volume ([`whole_volume`]), whose
/// pack could fill the machine's disk (a sandbox job is refused one
/// outright, [`crate::sandbox_jobs::JobSandbox::check_for`]; a task's
/// paths name one only where the thread was given it), or a folder
/// that holds a secret of [`SECRET_FOLDERS`] named in several parts
/// (`~/.codex` holds `auth.json`, `~/.config` holds `gh`). A pack leaves
/// the secret itself out by its full path; what lies beside it, the
/// settings and history of the program that keeps it, would still go.
/// `library` and `library/application support` count only right under a
/// home (through the data volume's other names too), so a project's own
/// `library` is not one. Told of the path as written and as a drive that
/// folds letters reads it ([`as_read`]): `~/.con\u{FB01}g` is `~/.config`.
pub fn folder_sent_only_when_asked(path: &str) -> bool {
    let Some(path) = normal_path(path) else { return true };
    asked_as_written(&path) || as_read(&path).is_none_or(|read| asked_as_written(&read))
}

/// [`folder_sent_only_when_asked`], of a path in one form as it is given.
fn asked_as_written(path: &str) -> bool {
    let lower = path.to_lowercase();
    let absolute = lower.starts_with('/');
    let parts: Vec<&str> = lower.split(['/', '\\']).filter(|part| !part.is_empty()).collect();
    // A volume reached through another's name
    // (`/System/Volumes/Data/Volumes/<disk>`, `/Volumes/Macintosh
    // HD/System/Volumes/Data`) is still a whole volume.
    if absolute && volume_root_parts(&parts) {
        return true;
    }
    let home_rest = under_home(&parts, absolute);
    SECRET_FOLDERS.iter().filter(|secret| secret.len() > 1).any(|secret| {
        (1..secret.len()).any(|n| {
            let start = &secret[..n];
            if secret[0] == "library" {
                home_rest.is_some_and(|rest| rest == start)
            } else {
                parts.ends_with(start)
            }
        })
    })
}

/// The parts of Pill's state a thread's own folder sits under, after the
/// home folder: `~/.pill/node/threads/<thread>` (a standalone node), or
/// `~/.pill/hub/local-node/data/threads/<thread>` (a hub's bundled local node).
/// Under a home alone: a node whose data lies elsewhere (`PILL_DATA_DIR`) is
/// not told by its path's shape, which any folder may be given.
const THREADS_UNDER_HOME: &[&[&str]] = &[
    &[".pill", "node", "threads"],
    &[".pill", "hub", "local-node", "data", "threads"],
];

/// A thread's own folder a path lies in, when it lies in one: the
/// thread's id as the path names it, and the folder itself
/// (`~/.pill/node/threads/<thread>`, `~/.pill/hub/local-node/data/threads/<thread>`,
/// or either under `/Users/<name>`, `/home/<name>` or `/root`), both as the
/// path writes them. Only a path a
/// task could name otherwise (one form, absolute or under the home folder,
/// no `..`, no `\`, no control characters, not too long), whose thread is
/// a well-formed thread id, and with nothing inside the thread's folder
/// that holds secrets (a `.ssh`, a `.aws`, a `.netrc`...): never
/// `~/.pill`, `~/.pill/node`, `~/.pill/node/threads` itself, nor any
/// other part of Pill's state.
/// By the path as written alone: what a drive that folds letters makes of
/// it is for [`thread_workspace`] and [`thread_workspace_named`] to weigh.
fn workspace_as_written(path: &str) -> Option<(String, String)> {
    if path.contains('\\') {
        return None;
    }
    let path = normal_path(path)?;
    if path.chars().count() > TASK_PATH_CHARS_MOST || path.chars().any(|c| c == '\0' || c.is_control()) {
        return None;
    }
    if !(path.starts_with('/') || path.starts_with("~/")) || path.split('/').any(|part| part == "..") {
        return None;
    }
    let lower = path.to_lowercase();
    // `to_lowercase` keeps ASCII where it was, and a thread's folder is all
    // ASCII, so the parts line up with the path as written up to the thread.
    let parts: Vec<&str> = lower.split('/').filter(|part| !part.is_empty()).collect();
    let rest = under_home(&parts, lower.starts_with('/'))?;
    let prefix = THREADS_UNDER_HOME.iter().find(|prefix| rest.len() > prefix.len() && rest.starts_with(prefix))?;
    let inside = &rest[prefix.len() + 1..];
    let at = parts.len() - inside.len() - 1;
    // Nothing that holds secrets anywhere along it (`/home/.ssh/.pill/...`),
    // and nothing inside the thread's folder that would hold them were it
    // read from there (`<thread>/~/.pill/...`).
    if SECRET_FOLDERS.iter().any(|folder| parts.windows(folder.len()).any(|window| window == *folder)) {
        return None;
    }
    if !inside.is_empty() && path_is_secret(&inside.join("/")) {
        return None;
    }
    // The thread's id and its folder as the path writes them.
    let written: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let thread = written.get(at)?.to_string();
    if !thread.is_ascii() || crate::ids::ThreadId::parse(&thread).is_err() {
        return None;
    }
    let lead = if path.starts_with('/') { "/" } else { "" };
    Some((thread, format!("{lead}{}", written[..=at].join("/"))))
}

/// [`workspace_as_written`], where nothing in the path holds secrets or
/// climbs out as a drive that folds letters reads it either
/// ([`as_read`]: `<thread>/.\u{17F}sh` is its `.ssh`). A lookalike
/// of a thread's folder (`~/.p\u{200B}ill/...`) is never one: it is another
/// folder on most drives.
fn thread_workspace(path: &str) -> Option<(String, String)> {
    let (thread, root) = workspace_as_written(path)?;
    let fold = as_read(path)?.to_lowercase();
    let parts: Vec<&str> = fold.split('/').filter(|part| !part.is_empty()).collect();
    if parts.contains(&"..") || SECRET_FOLDERS.iter().any(|folder| parts.windows(folder.len()).any(|window| window == *folder)) {
        return None;
    }
    // As if read from the thread's folder too (`<thread>/~/.p\u{200B}ill`).
    let inside = normal_path(path)?.strip_prefix(root.as_str())?.trim_start_matches('/').to_owned();
    if secret_inside(&inside) {
        return None;
    }
    Some((thread, root))
}

/// What lies inside a thread's own folder (`inside`, relative to it) as a
/// drive that folds letters reads it from there ([`as_read`]): still
/// relative where its first part is nothing once folded, so
/// `<thread>/\u{200B}/~/.pill` is held to what `<thread>/~/.pill` is.
/// Told beside [`secret_as_read`], never in its place: a caller refuses by
/// either.
fn inside_as_read(inside: &str) -> Option<String> {
    as_read(inside).map(|read| read.trim_start_matches('/').to_owned())
}

/// Whether what lies inside a thread's own folder (`inside`, relative to it)
/// holds secrets: [`secret_as_read`], or as a drive that folds letters reads
/// it from there, still inside the folder where its first part is nothing once
/// folded (`<thread>/\u{200B}/~/.pill`). By its path in there alone, wherever
/// the folder lies. Not whether it climbs out (`..`): a caller refuses that
/// by itself.
pub fn secret_inside(inside: &str) -> bool {
    secret_as_read(inside) || inside_as_read(inside).is_some_and(|inside| path_is_secret(&inside))
}

/// The thread whose own folder a path lies in by its shape alone
/// ([`THREADS_UNDER_HOME`], then a thread's id), whatever lies inside it,
/// keys and logins too, and in whatever case the id is written: the id as
/// the record writes it. None for a path that climbs with `..`, which no
/// caller lets through and whose words do not say where it leads.
fn workspace_by_shape(path: &str) -> Option<String> {
    let lower = normal_path(path)?.to_lowercase();
    let parts: Vec<&str> = lower.split('/').filter(|part| !part.is_empty()).collect();
    if parts.contains(&"..") {
        return None;
    }
    let rest = under_home(&parts, lower.starts_with('/'))?;
    THREADS_UNDER_HOME.iter().find_map(|prefix| {
        let id = rest.strip_prefix(*prefix)?.first()?;
        crate::ids::ThreadId::parse(id).ok().map(|thread| thread.to_string())
    })
}

/// The thread whose own folder (`~/.pill/node/threads/<thread>`) `path`
/// lies in, as the path names it: see [`thread_workspace`]. `None` for any
/// other path, and for one that reaches into a folder that holds secrets
/// inside the thread's. For letting a path through as a thread's folder;
/// to keep others' folders out, [`thread_workspace_named`].
pub fn thread_workspace_of(path: &str) -> Option<String> {
    thread_workspace(path).map(|(thread, _)| thread)
}

/// The thread whose own folder `path` may lie in, as the record writes its
/// id: the one the path names as written, else as a drive that folds letters
/// reads it ([`as_read`]), so `~/.p\u{200B}ill/node/threads/<thread>` names
/// that thread's, and so does `~/.pill/node/threads/THR_...`. A path that
/// reaches a folder of keys or logins inside it (`<thread>/.ssh`) names it
/// too. Told to keep others' folders out, never to let one in: a lookalike
/// is no thread's own ([`own_thread_workspace_path`]), not even that of the
/// thread it names.
pub fn thread_workspace_named(path: &str) -> Option<String> {
    workspace_by_shape(path).or_else(|| workspace_by_shape(&as_read(path)?))
}

/// The folder of a thread's own `path` lies in, as the path writes it
/// (`~/.pill/node/threads/<thread>`): see [`thread_workspace`].
pub fn thread_workspace_root(path: &str) -> Option<String> {
    thread_workspace(path).map(|(_, root)| root)
}

/// Whether `path` lies in `thread`'s own folder in Pill's state
/// (`~/.pill/node/threads/<thread>`, or the same under `/Users/<name>`,
/// `/home/<name>` or `/root`), with nothing inside it that holds secrets.
/// Pill's state is never a task's ([`path_is_secret`]); a thread's own
/// folder is its own all the same, and no other thread's is, nor a path
/// that only a drive that folds letters reads as its own.
pub fn own_thread_workspace_path(path: &str, thread: &str) -> bool {
    if crate::ids::ThreadId::parse(thread).is_err() {
        return false;
    }
    thread_workspace_of(path).is_some_and(|named| named.eq_ignore_ascii_case(thread))
}

/// Folders any program on a machine may write in, part by part, by the one
/// name each has ([`one_name`]): a node's data is never one of them itself,
/// only a folder inside one.
const SHARED_FOLDERS: &[&[&str]] = &[&["tmp"], &["var", "tmp"], &["dev"], &["dev", "shm"], &["run"], &["proc"], &["sys"], &["var", "lib"], &["var", "run"], &["usr", "local"]];

/// Whether `path` (absolute) is one of [`SHARED_FOLDERS`], by whatever name
/// it goes: `/private/tmp` and `/System/Volumes/Data/private/tmp` are
/// `/tmp`. Matched without regard to case.
fn shared_folder(path: &str) -> bool {
    let lower = path.to_lowercase();
    let parts: Vec<&str> = lower.split('/').filter(|part| !part.is_empty()).collect();
    SHARED_FOLDERS.contains(&one_name(&parts))
}

/// The folder a node says it keeps its threads' own folders in
/// (`<node data>/threads`, [`crate::wire::Hello::threads_dir`]), in one form
/// ([`normal_path`]), when it is one a thread's folder may be told by: an
/// absolute path, no `..`, no `\`, no control characters, not too long, its
/// last part `threads`, in a folder that is a node's own (never a whole
/// machine, home, system or shared folder, nor a whole volume), and with
/// nothing along it that holds keys, logins or Pill's state, each also as a
/// drive that folds letters reads it ([`as_read`]). A node whose
/// data lies under a home's `.pill` needs none: its threads' folders are
/// told by [`own_thread_workspace_path`].
pub fn threads_dir_ok(said: &str) -> Option<String> {
    if said.contains('\\') || said.chars().any(char::is_control) {
        return None;
    }
    let dir = normal_path(said)?;
    if !dir.starts_with('/') || dir.chars().count() > TASK_PATH_CHARS_MOST || dir.split('/').any(|part| part == "..") {
        return None;
    }
    let read = as_read(&dir)?;
    if read.split('/').any(|part| part == "..") {
        return None;
    }
    let broad = |path: &str| path.is_empty() || too_broad(path) || whole_volume(path) || shared_folder(path);
    for dir in [&dir, &read] {
        if broad(dir.strip_suffix("/threads")?) || broad(dir) {
            return None;
        }
    }
    if secret_as_read(&dir) || host_read(&dir) == HostRead::Never {
        return None;
    }
    Some(dir)
}

/// `thread`'s own folder when `path` lies in it, as the path writes it: the
/// one Pill's state gives it ([`own_thread_workspace_path`]), or, on a node
/// that said where it keeps its threads' folders (`threads_dir`, held to
/// [`threads_dir_ok`] again here), `<threads_dir>/<thread>`. Never
/// `threads_dir` itself, another thread's folder, a path that climbs with
/// `..`, nor one with a key, a login or anything else that holds secrets
/// inside the thread's folder. Told by where the node said the folder is,
/// never by a path that only looks like one.
pub fn own_thread_workspace_root_under(path: &str, thread: &str, threads_dir: Option<&str>) -> Option<String> {
    if own_thread_workspace_path(path, thread) {
        return thread_workspace_root(path);
    }
    let threads = threads_dir_ok(threads_dir?)?;
    if crate::ids::ThreadId::parse(thread).is_err() || path.contains('\\') || path.chars().any(char::is_control) {
        return None;
    }
    let path = normal_path(path)?;
    if path.chars().count() > TASK_PATH_CHARS_MOST || path.split('/').any(|part| part == "..") {
        return None;
    }
    let rest = path.strip_prefix(threads.as_str())?.strip_prefix('/')?;
    let (named, inside) = rest.split_once('/').unwrap_or((rest, ""));
    if !named.eq_ignore_ascii_case(thread) {
        return None;
    }
    if crate::wire::folded(inside).split('/').any(|part| part == "..") {
        return None;
    }
    let read = inside_as_read(inside);
    if !inside.is_empty() && [Some(inside), read.as_deref(), Some(path.as_str())].into_iter().flatten().any(|path| secret_as_read(path) || host_read(path) == HostRead::Never) {
        return None;
    }
    Some(format!("{threads}/{named}"))
}

/// Whether `path` lies in `thread`'s own folder: as
/// [`own_thread_workspace_path`] says, or inside `<threads_dir>/<thread>` on
/// the node that said `threads_dir` ([`own_thread_workspace_root_under`]).
pub fn own_thread_workspace_path_under(path: &str, thread: &str, threads_dir: Option<&str>) -> bool {
    own_thread_workspace_root_under(path, thread, threads_dir).is_some()
}

/// Whether `path` is where a node keeps its threads' own folders
/// (`threads_dir`, held to [`threads_dir_ok`] again here) or lies in it, by
/// whatever name it goes: without regard to case, with both as a drive that
/// folds letters reads them ([`as_read`]), behind the data
/// volume's other names or `/private` ([`one_name`]), and under `~` where the
/// node's lie under a home. Told to keep others' folders out, never to let
/// one in: a path that only may be there counts.
fn in_threads_dir(path: &str, threads_dir: Option<&str>) -> bool {
    let Some(threads) = threads_dir.and_then(threads_dir_ok) else { return false };
    lies_in(path, &threads) || as_read(path).zip(as_read(&threads)).is_some_and(|(path, threads)| lies_in(&path, &threads))
}

/// [`in_threads_dir`], of the two as they are given.
fn lies_in(path: &str, threads: &str) -> bool {
    let Some(path) = normal_path(path) else { return false };
    let (threads, path) = (threads.to_lowercase(), path.to_lowercase());
    let split = |path: &str| path.split('/').filter(|part| !part.is_empty()).map(str::to_owned).collect::<Vec<_>>();
    let (threads, parts) = (split(&threads), split(&path));
    let threads: Vec<&str> = threads.iter().map(String::as_str).collect();
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    let (threads, absolute) = (one_name(&threads), path.starts_with('/'));
    if absolute {
        return one_name(&parts).starts_with(threads);
    }
    match (under_home(&parts, false), under_home(threads, true)) {
        (Some(path), Some(threads)) => path.starts_with(threads),
        _ => false,
    }
}

/// Whether `path` lies where a node keeps its threads' own folders
/// (`threads_dir`), or is that folder itself, and is not `thread`'s to use:
/// neither in its own folder there ([`own_thread_workspace_path_under`]) nor
/// in one its line gave it (`given`, which counts only where it names a
/// folder in there itself: a wider one given, `/srv`, gives none of them).
/// The same for these as [`thread_workspace_named`] tells for the folders
/// under a home.
pub fn anothers_thread_folder(path: &str, thread: &str, threads_dir: Option<&str>, given: &[String]) -> bool {
    in_threads_dir(path, threads_dir)
        && !own_thread_workspace_path_under(path, thread, threads_dir)
        && !given.iter().any(|root| in_threads_dir(root, threads_dir) && path_within(path, std::slice::from_ref(root)))
}

/// The parts of an absolute path behind the names macOS gives the same
/// folder (`/System/Volumes/Data/x` and `/private/x` are `/x`, and so is
/// `/Volumes/Macintosh HD/x`), taken off while something follows them. Unlike
/// [`one_name`], another disk's folder stays that disk's: `/Volumes/A/site`
/// is not `/Volumes/B/site`.
fn same_disk_name<'a>(parts: &'a [&'a str]) -> &'a [&'a str] {
    let mut on = parts;
    while let ["system", "volumes", "data", rest @ ..] | ["volumes", "macintosh hd", rest @ ..] | ["private", rest @ ..] = on {
        if rest.is_empty() {
            break;
        }
        on = rest;
    }
    on
}

/// Whether `folder` is `other`, or a folder that holds it, by whatever name
/// either goes on their machine: without regard to case, as a drive that
/// folds letters reads them ([`host_form`]), with `\` as `/`, behind macOS's
/// other names for one folder ([`same_disk_name`]), a `..` followed by the
/// path's words, and `~` written out with the machine's `home` where it said
/// one (else told by what follows any home, [`under_home`]). Told to keep a
/// thread out of a folder, never to let one in: two a drive tells apart by
/// case alone count as one. By the words alone: a link is the node's to
/// follow.
pub fn is_or_holds_folder(folder: &str, other: &str, home: Option<&str>) -> bool {
    /// The parts of a path, and whether they are from the top of a disk.
    fn read(path: &str, home: Option<&str>) -> Option<(bool, Vec<String>)> {
        let form = host_form(path);
        let form = form.trim();
        if form.is_empty() {
            return None;
        }
        let mut parts: Vec<&str> = Vec::new();
        for part in host_parts(form) {
            if part == ".." {
                parts.pop();
            } else {
                parts.push(part);
            }
        }
        let whole = form.starts_with('/') || form.as_bytes().get(1) == Some(&b':');
        match (whole, parts.split_first(), home) {
            (false, Some((&"~", rest)), Some(home)) => {
                let (from_top, mut at) = read(home, None)?;
                at.extend(rest.iter().map(|part| (*part).to_owned()));
                Some((from_top, at))
            }
            (true, ..) => Some((true, same_disk_name(&parts).iter().map(|part| (*part).to_owned()).collect())),
            _ => Some((false, parts.into_iter().map(str::to_owned).collect())),
        }
    }
    let (Some((folder_whole, folder)), Some((other_whole, other))) = (read(folder, home), read(other, home)) else { return false };
    if folder_whole == other_whole {
        return other.starts_with(&folder);
    }
    // One from `~` on a machine that said no home: by what follows a home.
    let after_home = |whole: bool, parts: &[String]| -> Option<Vec<String>> {
        let parts: Vec<&str> = parts.iter().map(String::as_str).skip_while(|part| whole && part.ends_with(':')).collect();
        under_home(&parts, whole).map(|rest| rest.iter().map(|part| (*part).to_owned()).collect())
    };
    matches!((after_home(folder_whole, &folder), after_home(other_whole, &other)), (Some(folder), Some(other)) if other.starts_with(&folder))
}

/// The paths a task names, put right: each in one form ([`normal_path`]),
/// absolute (`/srv/data/project`) or under the home folder
/// (`~/work/notes`), never climbing out with `..`, at most
/// [`TASK_PATH_CHARS_MOST`] characters; never a whole machine, home or
/// system folder (`/`, `~`, `/Users`, `/etc`...), a home folder by its
/// full name (`/Users/ana`), nor anything that reaches into a folder that
/// holds secrets ([`path_is_secret`]), each also as a drive that folds
/// letters reads it ([`crate::wire::folded`]); no path twice, at most
/// [`TASK_PATHS_MOST`] of them.
pub fn task_paths_ok(given: &[String]) -> Result<Vec<String>, String> {
    task_paths_ok_of(given, &[])
}

/// As [`task_paths_ok`], for a thread: its own folder in Pill's state
/// (`~/.pill/node/threads/<own_thread>`, [`own_thread_workspace_path`]) is
/// one it may name too. No other thread's, and nothing else of Pill's
/// state.
pub fn task_paths_ok_for(given: &[String], own_thread: Option<&str>) -> Result<Vec<String>, String> {
    task_paths_ok_of(given, own_thread.as_slice())
}

/// As [`task_paths_ok`], where the own folders of `threads` in Pill's
/// state ([`own_thread_workspace_path`]) may be named too: a thread's own,
/// and those of the threads it comes from, whose folders it may have been
/// given. Whether the caller holds them is the caller's to check.
pub fn task_paths_ok_of(given: &[String], threads: &[&str]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for raw in given {
        let Some(path) = normal_path(raw) else {
            return Err("a task's path cannot be empty".into());
        };
        let path = path.as_str();
        if path.chars().count() > TASK_PATH_CHARS_MOST {
            return Err(format!("a task's path is at most {TASK_PATH_CHARS_MOST} characters"));
        }
        if path.chars().any(|c| c == '\0' || c.is_control()) {
            return Err(format!("a task's path has no control characters: `{}`", path.escape_debug()));
        }
        if !(path.starts_with('/') || path == "~" || path.starts_with("~/")) {
            // As it was given (`./repo`, `.`), never as put right: what
            // the caller sent is what it looks for.
            return Err(format!("a task's path is absolute (`/srv/data`) or under the home folder (`~/notes`): `{}` is not", raw.trim()));
        }
        // Were nothing left of it, it would be the whole machine: refused.
        let fold = as_read(path).unwrap_or_else(|| "/".into());
        if [path, fold.as_str()].iter().any(|path| path.split('/').any(|part| part == "..")) {
            return Err(format!("a task's path never climbs out with `..`: `{path}`"));
        }
        if too_broad(path) || too_broad(&fold) {
            return Err(format!("a task names the folders it needs, never a whole machine, home or system folder: `{path}` is too broad"));
        }
        if secret_as_read(path) && !threads.iter().any(|thread| own_thread_workspace_path(path, thread)) {
            // Another thread's own folder is what one reaches for to take up
            // its work: told how that is handed on. By the path's shape
            // alone, so it says nothing of what is there; and with no tool
            // named, as a contact's conversation is refused here too and
            // holds none of them. A path of keys or logins is told nothing.
            let hint = if workspace_as_written(path).or_else(|| workspace_as_written(&as_read(path)?)).is_some() { "; a thread's work is handed on another way: a published branch, a page or a board post" } else { "" };
            return Err(format!("a task never reads a folder that holds keys, logins or Pill's own state: `{path}`{hint}"));
        }
        if !out.iter().any(|had| had == path) {
            out.push(path.to_owned());
        }
    }
    if out.len() > TASK_PATHS_MOST {
        return Err(format!("a task names at most {TASK_PATHS_MOST} paths"));
    }
    Ok(out)
}

/// The paths a record holds that are still a task's to read: each put
/// right as [`task_paths_ok`] would, and any it refuses (one an older
/// record kept, such as `~`) left out, never failing the whole.
pub fn task_paths_kept(held: &[String]) -> Vec<String> {
    task_paths_kept_of(held, &[])
}

/// As [`task_paths_kept`], for a thread: its own folder in Pill's state is
/// kept too ([`task_paths_ok_for`]).
pub fn task_paths_kept_for(held: &[String], own_thread: Option<&str>) -> Vec<String> {
    task_paths_kept_of(held, own_thread.as_slice())
}

/// As [`task_paths_kept`], keeping the own folders of `threads` in Pill's
/// state too ([`task_paths_ok_of`]): what a thread was given of its own
/// and of the threads it comes from.
pub fn task_paths_kept_of(held: &[String], threads: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for path in held {
        if let Ok(mut ok) = task_paths_ok_of(std::slice::from_ref(path), threads) {
            if let Some(path) = ok.pop() {
                if !out.contains(&path) {
                    out.push(path);
                }
            }
        }
    }
    out.truncate(TASK_PATHS_MOST);
    out
}

/// The folders a project sends with its work, put right: each path as
/// [`task_paths_ok`] puts it, a path named twice on the same machine kept
/// once (the same path on two machines is two folders), at most
/// [`TASK_PATHS_MOST`] of them.
pub fn sent_folders_ok(given: &[SentFolder]) -> Result<Vec<SentFolder>, String> {
    let mut out: Vec<SentFolder> = Vec::new();
    for folder in given {
        let Some(path) = task_paths_ok(std::slice::from_ref(&folder.path))?.pop() else { continue };
        let folder = SentFolder { path, node: folder.node.clone() };
        if !out.contains(&folder) {
            out.push(folder);
        }
    }
    if out.len() > TASK_PATHS_MOST {
        return Err(format!("a project sends at most {TASK_PATHS_MOST} folders"));
    }
    Ok(out)
}

/// The folders a record holds that its work still reads, as
/// [`task_paths_kept`] keeps paths: any [`sent_folders_ok`] refuses left
/// out, never failing the whole.
pub fn sent_folders_kept(held: &[SentFolder]) -> Vec<SentFolder> {
    let mut out: Vec<SentFolder> = Vec::new();
    for folder in held {
        if let Ok(mut ok) = sent_folders_ok(std::slice::from_ref(folder)) {
            if let Some(folder) = ok.pop() {
                if !out.contains(&folder) {
                    out.push(folder);
                }
            }
        }
    }
    out.truncate(TASK_PATHS_MOST);
    out
}

/// The paths of the folders a project sends ([`sent_folders_kept`]), each
/// once, on whichever machine.
pub fn sent_folder_paths(held: &[SentFolder]) -> Vec<String> {
    sent_folder_paths_on_node(held, None)
}

/// As [`sent_folder_paths`], for work on `node`: a folder on any machine,
/// or on that one; never one bound to another machine. `None` keeps all.
pub fn sent_folder_paths_on_node(held: &[SentFolder], node: Option<&NodeId>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for folder in sent_folders_kept(held) {
        if node.is_some_and(|node| !folder.read_on(node)) || out.contains(&folder.path) {
            continue;
        }
        out.push(folder.path);
    }
    out
}

/// A cloud sandbox's workspace as one a turn may be trusted to work in, put
/// in one form: a path a task may name ([`task_paths_ok`]), never a folder
/// sent only when asked ([`folder_sent_only_when_asked`]) nor one nothing
/// is ever written to ([`crate::wire::write_path_refused`]): so never a
/// whole machine, home, system folder, volume, a folder of secrets or of
/// programs, nor Pill's own state. None when it is not one.
pub fn sandbox_workspace_ok(workspace: &str) -> Option<String> {
    let path = task_paths_ok_for(&[workspace.to_owned()], None).ok()?.pop()?;
    let lower = path.to_lowercase();
    // A machine's shared scratch folder is everyone's, never one workspace.
    if SHARED_SCRATCH.contains(&lower.as_str()) {
        return None;
    }
    // Neither the folder nor a file landing in it is one nothing is written to.
    let refused = crate::wire::write_path_refused(&path).is_some() || crate::wire::write_path_refused(&format!("{path}/x")).is_some();
    (!folder_sent_only_when_asked(&path) && !refused).then_some(path)
}

/// A machine's shared scratch folders: never a sandbox's workspace
/// ([`sandbox_workspace_ok`]).
const SHARED_SCRATCH: &[&str] = &["/tmp", "/var/tmp", "/private/tmp", "/private/var/tmp", "/dev/shm"];

/// Linux cloud-sandbox folders wiped across a sleep and cold resume (tmpfs,
/// or left out of the snapshot: see `sandbox-boat`'s cold resume). Never a
/// folder a `job_start` may upload from a thread in a cloud sandbox.
pub const CLOUD_SANDBOX_EPHEMERAL: &[&str] = &["/tmp", "/var/tmp", "/dev/shm", "/run", "/var/run", "/var/cache"];

/// Whether `path` is one of [`CLOUD_SANDBOX_EPHEMERAL`] or inside one,
/// folder by folder once put in one form ([`normal_path`]): `/tmp/x` is,
/// `/tmp2` is not. What this says yes to is refused, so a `..` is followed
/// by the path's words (never above `/`), where [`path_within`], which lets
/// in, takes none: `/workspace/../tmp/x` is `/tmp/x`. A path not from `/`
/// is in none.
pub fn cloud_sandbox_ephemeral_path(path: &str) -> bool {
    let Some(path) = normal_path(path).filter(|path| path.starts_with('/')) else { return false };
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/').filter(|part| !part.is_empty()) {
        if part == ".." {
            parts.pop();
        } else {
            parts.push(part);
        }
    }
    let path = format!("/{}", parts.join("/"));
    CLOUD_SANDBOX_EPHEMERAL.iter().any(|root| path.strip_prefix(root).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')))
}

/// Whether `path` is one of `roots` or inside one, folder by folder:
/// `/srv/data/x` is inside `/srv/data`, `/srv/database` is not. Both are
/// put in one form first ([`normal_path`]). A path that climbs out with
/// `..` is inside nothing.
pub fn path_within(path: &str, roots: &[String]) -> bool {
    let Some(path) = normal_path(path) else { return false };
    if path.split('/').any(|part| part == "..") {
        return false;
    }
    roots.iter().filter_map(|root| normal_path(root)).any(|root| {
        path == root || (root == "/" && path.starts_with('/')) || path.strip_prefix(root.as_str()).is_some_and(|rest| rest.starts_with('/'))
    })
}

/// Whether every one of `paths` is inside `held` ([`path_within`]). A
/// thread of the owner's passes on any path a task may name (B98); a
/// contact's conversation passes on only what it holds (the record's
/// `item::paths_the_caller_holds` says which).
pub fn paths_covered(paths: &[String], held: &[String]) -> bool {
    paths.iter().all(|path| path_within(path, held))
}

/// A path the member let one thread read on one node only: what a read
/// past its task's paths asked for ("To read X on <node>").
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodePath {
    pub node: NodeId,
    pub path: String,
}

/// The folders a thread was given on `node` by the member's own word: what
/// its project sends there, the paths he let it use on every machine
/// ([`crate::Thread::granted_paths`]) and on this one. What it may use under
/// [`crate::FolderAccessMode::FineGrained`], beside the folder it works in.
/// Never the rest of its `paths`, which it may have named for itself. `line`:
/// the threads whose own folders in Pill's state it may have been given
/// ([`task_paths_kept_of`]).
pub fn folders_granted_on(thread: &crate::Thread, project: Option<&crate::ProjectSettings>, node: &NodeId, line: &[&str]) -> Vec<String> {
    let mut out = project.map(|project| sent_folder_paths_on_node(&project.sent.folders, Some(node))).unwrap_or_default();
    let on_node = thread.node_paths.iter().filter(|grant| &grant.node == node).map(|grant| grant.path.clone()).collect::<Vec<_>>();
    for path in task_paths_kept_of(&thread.granted_paths, line).into_iter().chain(on_node.iter().flat_map(|path| task_paths_kept(std::slice::from_ref(path)))) {
        if !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

/// What a machine says of a path outside the folders an agent is allowed
/// there ([`crate::FolderAccessMode::FineGrained`]): the hub adds how to
/// ask for it.
pub const OUTSIDE_ALLOWED: &str = "is not inside a folder this thread is allowed";

/// The paths a thread may read on `node`: its task's paths, which hold on
/// every node, and those it was let read on that node alone.
pub fn paths_on_node(paths: &[String], node_paths: &[NodePath], node: &NodeId) -> Vec<String> {
    let mut out = paths.to_vec();
    for grant in node_paths.iter().filter(|grant| &grant.node == node) {
        if !out.contains(&grant.path) {
            out.push(grant.path.clone());
        }
    }
    out
}

/// `files.list_on_node`: one page of a folder on a connected node.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeListArgs {
    /// The node, by its id or its name. Left out: the node of `place`, or
    /// the one node connected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// The place whose node reads it, instead of `node`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PlaceId>,
    /// The folder: absolute, or under the home folder (`~/...`).
    pub path: String,
    /// The name the previous page ended at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// How many entries, at most 500 (200 by default when `depth` is more
    /// than 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// How many levels down, 1 to 5 (1 by default): more lists the tree
    /// under the folder, each entry named by its path from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<u32>,
    /// Only entries matching this glob (`*.rs`, `src/**/*.ts`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glob: Option<String>,
    /// Dot files and folders below the first level too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_hidden: Option<bool>,
    /// Below the first level, `.git`, `node_modules`, `target`, `.next`,
    /// `dist`, `build` and `__pycache__` too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_ignored: Option<bool>,
}

/// `files.list_on_node`: the most levels down one listing goes.
pub const NODE_TREE_DEPTH_MOST: u32 = 5;
/// `files.list_on_node`: entries a listing more than one level deep gives
/// when `limit` is left out.
pub const NODE_TREE_LIMIT: u32 = 200;

/// `files.read_from_node`: a piece of a file on a connected node.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeReadArgs {
    /// The node, by its id or its name. Left out: the node of `place`, or
    /// the one node connected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// The place whose node reads it, instead of `node`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PlaceId>,
    /// The file: absolute, or under the home folder (`~/...`).
    pub path: String,
    /// Where to start, in bytes.
    #[serde(default)]
    pub offset: u64,
    /// How many bytes, at most 262144 (256 KiB).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<u64>,
    /// Read from this line, counted from 1 (with or without `end_line`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_line: Option<u32>,
    /// Read up to this line, counted from 1, and with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<u32>,
    /// Read the last lines, this many: never with `start_line`, `end_line` or an `offset`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tail_lines: Option<u32>,
    /// Each line's number before it: true by default when reading by lines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line_numbers: Option<bool>,
}

impl NodeReadArgs {
    /// Whether it reads by lines.
    pub fn by_lines(&self) -> bool {
        self.start_line.is_some() || self.end_line.is_some() || self.tail_lines.is_some()
    }

    /// Why a read by lines is asked wrongly, if it is: `tail_lines` beside
    /// `start_line`, `end_line` or an `offset`; a line 0; an `end_line`
    /// before `start_line`; `tail_lines` 0; any line beside an `offset`.
    pub fn lines_refused(&self) -> Option<String> {
        if self.tail_lines.is_some() && (self.start_line.is_some() || self.end_line.is_some()) {
            return Some("`tail_lines` reads the end of a file: name it alone, without `start_line` or `end_line`".into());
        }
        if self.by_lines() && self.offset > 0 {
            return Some("a read by lines starts at a line, not a byte: leave `offset` out (or 0)".into());
        }
        if self.start_line == Some(0) || self.end_line == Some(0) {
            return Some("lines are counted from 1".into());
        }
        if self.tail_lines == Some(0) {
            return Some("`tail_lines` is at least 1".into());
        }
        if let (Some(start), Some(end)) = (self.start_line, self.end_line) {
            if end < start {
                return Some(format!("`end_line` ({end}) is before `start_line` ({start})"));
            }
        }
        None
    }
}

/// `files.grep`: a folder on a connected node searched, file contents line
/// by line or file names, the way ripgrep searches (`.gitignore`d and
/// hidden files left out).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeGrepArgs {
    /// What to look for: plain text, or a regular expression with `regex`.
    pub query: String,
    /// The folder searched: absolute, or under the home folder (`~/...`).
    pub path: String,
    /// The node, by id or name. Left out: `place`'s, or the one connected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// The place whose node searches, instead of `node`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PlaceId>,
    /// `contents` (the default) or `names`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub what: Option<GrepWhat>,
    /// `query` is a regular expression.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub regex: bool,
    /// Whether case counts. Left out: only when `query` holds a capital letter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub case_sensitive: Option<bool>,
    /// Only files matching this glob (`*.rs`, `src/**/*.ts`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glob: Option<String>,
    /// Lines of context before and after each match, 0 to 5 (0 by default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_lines: Option<u32>,
    /// Matches, 50 by default, at most 200.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// What `files.grep` looks at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GrepWhat {
    #[default]
    Contents,
    Names,
}

/// `files.grep`: matches when `limit` is left out, and at most.
pub const GREP_LIMIT: u32 = 50;
pub const GREP_LIMIT_MOST: u32 = 200;
/// `files.grep`: the longest query, in characters.
pub const GREP_QUERY_CHARS_MOST: usize = 1_024;
/// `files.grep`: the longest glob, in characters.
pub const GLOB_CHARS_MOST: usize = 256;

/// `thread.allow_paths`: paths added to what a task may read. The
/// member's: a thread's call always asks him.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ThreadAllowPaths {
    /// Left out by a thread: itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    pub paths: Vec<String>,
    /// The node they may be read on. Left out: every node, as a task's
    /// own paths are. A read past a task's paths asks for its node alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    /// Why the task needs them, in a line, for the member.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

// --- volumes, Quick Go-To and recent files ---------------------------------------
//
// `files.volumes`, `files.find` and `files.recent`: the same names, arguments
// and answers for the apps (`Wanted::Read`), MCP (`files_volumes`,
// `files_find`, `files_recent`) and the CLI. The node answers each with its
// own frame (`wire::{VolumesPage, FilesFound, RecentFilesPage}`); the hub
// holds a thread's own folder to the caller's sight before it answers.

/// `files.find`: how many hits when none is named, and at most.
pub const FIND_LIMIT: u32 = 50;
pub const FIND_LIMIT_MOST: u32 = 200;
/// `files.recent`: thread groups when `limit` is left out, and at most.
pub const RECENT_THREADS: u32 = 30;
pub const RECENT_THREADS_MOST: u32 = 100;
/// `files.recent`: files across Home and volumes, by default and at most.
pub const RECENT_FILES: u32 = 30;
pub const RECENT_FILES_MOST: u32 = 200;
/// `files.recent`: entries per thread, by default and at most.
pub const RECENT_PER_THREAD: u32 = 5;
pub const RECENT_PER_THREAD_MOST: u32 = 50;
/// The top of a hit's `score`: the same scale on every machine.
pub const SCORE_MOST: u32 = 10_000;
/// The most protected folders a home volume names as `denied`.
pub const DENIED_MOST: usize = 16;

/// What a volume is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VolumeKind {
    Home,
    Internal,
    #[default]
    External,
    Removable,
    Network,
    /// A value from a newer machine: read, never refused.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// Whether a volume, or a path on one, can be read now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VolumeStatus {
    #[default]
    Ready,
    NeedsPermission,
    Unreadable,
    Unmounted,
    /// A value from a newer machine: read, never refused.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// Which permission the system wants given before a path can be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PermissionKind {
    /// macOS: Privacy & Security → Files and Folders → Removable Volumes.
    MacosRemovableVolumes,
    /// macOS: Privacy & Security → Full Disk Access.
    MacosFullDiskAccess,
    /// macOS: Privacy & Security → Files and Folders (Desktop, Documents, Downloads).
    MacosFilesAndFolders,
    /// The system refused the read (Linux, Windows): the node's user may not read it.
    OsDenied,
    /// macOS's privacy service (tccd) did not answer whether the node may read it.
    TccdInterrupted,
    /// A value from a newer machine: read, never refused.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// How far Quick Go-To has indexed a volume.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VolumeIndexState {
    Ready,
    Building,
    /// Indexed up to its share of entries: the rest was left out.
    Partial,
    /// Browsable, not indexed (the startup disk, a network mount, one not readable).
    #[default]
    Off,
    /// A value from a newer machine: read, never refused.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// A protected folder in a home that the system refused to read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DeniedFolder {
    pub path: String,
    pub permission_kind: PermissionKind,
}

/// One volume on a node: its home, the startup disk, and each mounted drive.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Volume {
    /// Stable across plugs where the system gives a volume id: `vol:home`, `vol:system`, `vol:<slug>-<hash>`.
    pub id: String,
    pub name: String,
    pub path: String,
    pub kind: VolumeKind,
    #[serde(default)]
    pub removable: bool,
    pub status: VolumeStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_kind: Option<PermissionKind>,
    /// The app the system asks about (`pill-node`, `Terminal`...), with `permission_kind`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_subject: Option<String>,
    /// What to do, in plain words, when it is not ready.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fs_type: Option<String>,
    #[serde(default)]
    pub index: VolumeIndexState,
    #[serde(default)]
    pub indexed_files: u64,
    #[serde(default)]
    pub indexing: bool,
    /// Protected folders in a home the system refused (at most 16).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub denied: Vec<DeniedFolder>,
}

/// Which entries `files.find` gives.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FindKind {
    #[default]
    Any,
    File,
    Folder,
    /// A value from a newer machine: read, never refused.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// A file or a folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HitKind {
    #[default]
    File,
    Folder,
    /// A value from a newer machine: read, never refused.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// How a hit was found: the index, or the path the query names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HitVia {
    #[default]
    Index,
    Path,
    /// A value from a newer machine: read, never refused.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// What the path a query names turned out to be.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JumpStatus {
    Found,
    #[default]
    NotFound,
    NeedsPermission,
    Unreadable,
    Unmounted,
    /// A value from a newer machine: read, never refused.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// A query that is a path (`/...`, `~/...`, `C:\...`): whether it is there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PathJump {
    pub path: String,
    pub status: JumpStatus,
    /// The thread whose own folder on the node the path is in: the hub
    /// says such a path is not there to a caller that may not see it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<HitKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_kind: Option<PermissionKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission_subject: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

/// One `files.find` hit. `name_matches` and `path_matches` are UTF-16
/// code-unit indices into `name` and `path` (as JavaScript indexes a
/// string): the first unit of each matched character.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FindHit {
    pub path: String,
    pub name: String,
    pub parent: String,
    pub kind: HitKind,
    #[serde(default)]
    pub volume_id: Option<String>,
    /// Set for a hit inside a thread's own folder on the node.
    #[serde(default)]
    pub thread_id: Option<String>,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub modified: Option<i64>,
    /// 0..=10000, from the query, name, path, kind and time alone: comparable across machines.
    pub score: u32,
    #[serde(default)]
    pub name_matches: Vec<u32>,
    #[serde(default)]
    pub path_matches: Vec<u32>,
    #[serde(default)]
    pub via: HitVia,
}

/// What `files.recent` covers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RecentScope {
    Threads,
    Volumes,
    #[default]
    All,
    /// A value from a newer machine: read, never refused.
    #[serde(other)]
    #[schemars(skip)]
    Unknown,
}

/// One entry of a thread's own folder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RecentEntry {
    pub name: String,
    pub path: String,
    pub kind: HitKind,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub modified: Option<i64>,
    #[serde(default)]
    pub hidden: bool,
}

/// A thread's own folder on the node: its newest entries, files first. The
/// hub fills in what the record says of the thread.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RecentThread {
    pub thread_id: String,
    #[serde(default)]
    pub thread_title: Option<String>,
    #[serde(default)]
    pub thread_role: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub project_name: Option<String>,
    pub folder: String,
    #[serde(default)]
    pub last_at: Option<i64>,
    /// The newest entry's time.
    #[serde(default)]
    pub newest_at: Option<i64>,
    #[serde(default)]
    pub total_entries: u64,
    #[serde(default)]
    pub has_more: bool,
    #[serde(default)]
    pub entries: Vec<RecentEntry>,
}

/// A file changed lately in Home or on a volume.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RecentFile {
    pub path: String,
    pub name: String,
    pub parent: String,
    pub kind: HitKind,
    #[serde(default)]
    pub volume_id: Option<String>,
    #[serde(default)]
    pub thread_id: Option<String>,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub modified: Option<i64>,
}

/// `files.volumes`: the volumes of a connected node.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeVolumesArgs {
    /// The node, by id or name. Left out: `place`'s, or the one connected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// The place whose node answers, instead of `node`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PlaceId>,
    /// Look again now (after a permission is granted or a drive plugged in).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fresh: bool,
}

/// `files.find`: Quick Go-To on a connected node.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeFindArgs {
    /// The node, by id or name. Left out: `place`'s, or the one connected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// The place whose node answers, instead of `node`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PlaceId>,
    /// Name or path words, fuzzy; or a path (`/..`, `~/..`, `C:\..`). Empty: warm the index.
    #[serde(default)]
    pub query: String,
    /// Only this volume (`vol:...` from `files_volumes`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<String>,
    /// Only under this folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    #[serde(default)]
    pub kind: FindKind,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_hidden: bool,
    /// Hits, 50 by default, at most 200.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Index again now.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fresh: bool,
}

/// `files.recent`: what changed lately in threads' folders and on volumes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeRecentArgs {
    /// The node, by id or name. Left out: `place`'s, or the one connected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// The place whose node answers, instead of `node`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PlaceId>,
    #[serde(default)]
    pub scope: RecentScope,
    /// Thread groups (30, at most 100) and volume files (30, at most 200).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Entries per thread, 5 by default, at most 50.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per_thread_limit: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_hidden: bool,
}

/// `files.reveal`: show a file or folder in the desktop's file manager on
/// a connected machine (Finder, Explorer, the Linux desktop's), selected in
/// its folder. Only a machine whose `files.volumes` says `can_reveal`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NodeRevealArgs {
    /// The node, by id or name. Left out: `thread`'s, `place`'s, or the one connected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// The place whose node shows it, instead of `node`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PlaceId>,
    /// The thread whose machine shows it; a path not absolute is in its folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// Absolute, or under the home folder (`~/...`).
    pub path: String,
}

// --- crash-safe writes: stat, stage, commit, history, restore ---------------------
//
// `file.stat`, `file.stage`, `file.commit`, `file.history` and `file.restore`:
// the arguments and answers the hub and a node share for a deliverable saved
// back to the machine that keeps it (`pill_files::write`). A save is staged
// next to its file, then committed only if the file is still the version the
// saver last saw (`expected_version`) and no newer editing lease has written
// it since (`lease_epoch`); the bytes it replaces are kept first, so every
// save (and every restore) can be undone. Plain data and pure checks: the
// node does the writing, the hub routes it.

/// The most bytes one `file.stage` chunk carries (before base64).
pub const STAGE_CHUNK_MOST: u64 = 1 << 20;
/// The most bytes one staged file may hold, unless a node is set otherwise.
pub const STAGE_SIZE_MOST: u64 = 512 << 20;
/// The earlier versions kept per file, unless a node is set otherwise, and at most.
pub const SNAPSHOTS_PER_FILE: usize = 20;
pub const SNAPSHOTS_PER_FILE_MOST: usize = 100;
/// `file.history`: entries when `limit` is left out, and at most.
pub const HISTORY_LIMIT: u32 = 20;
pub const HISTORY_LIMIT_MOST: u32 = 100;
/// The longest a save's note may be, and who made it, in characters.
pub const WRITE_NOTE_CHARS_MOST: usize = 500;
pub const WRITE_ACTOR_CHARS_MOST: usize = 200;
/// A stage's token: this many lowercase hex characters.
pub const STAGE_TOKEN_CHARS: usize = 32;
/// Saves staged at once on a node, by one caller, and for one file, unless
/// the node is set otherwise: past them a new one is refused.
pub const STAGES_MOST: usize = 64;
pub const STAGES_PER_ACTOR: usize = 16;
pub const STAGES_PER_TARGET: usize = 4;
/// The largest file whose version is kept before a save replaces it, unless
/// the node is set otherwise: past it a commit is refused, unless the saver
/// names `without_snapshot`.
pub const SNAPSHOT_BYTES_MOST: u64 = 512 << 20;
/// The bytes of earlier versions kept per file, unless the node is set
/// otherwise: the oldest go first past it.
pub const HISTORY_BYTES_PER_FILE: u64 = 2 << 30;
/// The largest file `file.stat` hashes: past it a version names its size
/// and last change alone (`sha256` empty), and is compared by those.
pub const STAT_HASH_MOST: u64 = 512 << 20;

/// One version of a file on a machine: its content's SHA-256 (lowercase
/// hex), size and last change (ns since the epoch). A file not there is
/// `exists: false`, with an empty hash; a file larger than a stat hashes
/// ([`STAT_HASH_MOST`]) is there with an empty hash too. Two versions are
/// the same file when their content is ([`FileVersion::same_content`]): a
/// touch alone is never a conflict. `mtime_ns` is past what a JavaScript
/// number holds exactly: a screen keeps it as it came, never compares it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FileVersion {
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub mtime_ns: i64,
    pub exists: bool,
}

impl FileVersion {
    /// No file there.
    pub fn absent() -> FileVersion {
        FileVersion::default()
    }

    /// Whether `other` is the same content: both absent, or both there with
    /// the same size and hash (case aside). Where either was too large to
    /// hash, the same size and last change.
    pub fn same_content(&self, other: &FileVersion) -> bool {
        match (self.exists, other.exists) {
            (false, false) => true,
            (true, true) if self.sha256.is_empty() || other.sha256.is_empty() => self.size == other.size && self.mtime_ns == other.mtime_ns,
            (true, true) => self.size == other.size && self.sha256.eq_ignore_ascii_case(&other.sha256),
            _ => false,
        }
    }

    /// A strong HTTP entity tag for this content (`"sha256:<hex>"`), when
    /// the file is there and its hash is a SHA-256.
    pub fn etag(&self) -> Option<String> {
        if !self.exists {
            return None;
        }
        strong_etag_of(&self.sha256)
    }
}

/// A strong HTTP entity tag (RFC 9110 §8.8.3) for content whose SHA-256 is
/// `sha256` (hex): `"sha256:<lowercase hex>"`. None for anything else.
pub fn strong_etag_of(sha256: &str) -> Option<String> {
    sha256_hex_ok(sha256).then(|| format!("\"sha256:{}\"", sha256.to_ascii_lowercase()))
}

/// Whether `text` is a SHA-256 in hex: 64 hex digits.
pub fn sha256_hex_ok(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Whether `token` could be a stage's token: [`STAGE_TOKEN_CHARS`]
/// lowercase hex characters, so it is never a path.
pub fn stage_token_ok(token: &str) -> bool {
    token.len() == STAGE_TOKEN_CHARS && token.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whether `id` could be a snapshot's id: `<ms>-<12 hex>`, with `-<n>` when
/// two were taken in the same ms. Never a path.
pub fn snapshot_id_ok(id: &str) -> bool {
    let mut parts = id.split('-');
    let (Some(ms), Some(short)) = (parts.next(), parts.next()) else { return false };
    let digits = |text: &str| !text.is_empty() && text.len() <= 20 && text.bytes().all(|b| b.is_ascii_digit());
    let short_ok = short.len() == 12 && short.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    let rest_ok = match (parts.next(), parts.next()) {
        (None, _) => true,
        (Some(n), None) => digits(n) && n.len() <= 6,
        _ => false,
    };
    digits(ms) && short_ok && rest_ok
}

/// A note or a saver's name held to its bounds: no control characters, at
/// most `most` characters.
pub fn write_text_ok(text: &str, most: usize) -> bool {
    text.chars().count() <= most && !text.chars().any(char::is_control)
}

/// `file.stat`: a file's current version on a connected machine.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileStatArgs {
    /// The node, by id or name. Left out: `place`'s, or the one connected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// The place whose node answers, instead of `node`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PlaceId>,
    /// The thread whose machine and folder it is in; a path not absolute is in its folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// Absolute, or under the home folder (`~/...`).
    pub path: String,
}

/// What `file.stat` says.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileStatReply {
    /// The file, resolved.
    pub path: String,
    pub version: FileVersion,
    /// Whether this machine's user may replace it (or make it, when absent).
    pub writable: bool,
    /// Its type, sniffed from its first bytes; none when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    /// The newest editing lease that has written it, when the machine keeps its history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease_epoch: Option<u64>,
}

/// `file.stage`: one chunk of a save, staged beside its file. The first
/// chunk names no `token` and gets one; each later one names it and starts
/// where the last ended (`offset`). The `last` chunk may name the whole
/// file's `sha256`, checked before it is staged for good.
///
/// A stage belongs to the caller that began it: the hub names its caller to
/// the node with every order, never one the arguments say, and only that
/// caller may add to it, finish it, drop it or commit it. The token is a
/// capability of its own, never the staged file's name, so a listing of the
/// folder never gives it away.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileStageArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PlaceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// The file the save is for: absolute, or under the home folder.
    pub path: String,
    /// Left out on the first chunk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    /// Where this chunk starts, in bytes: what was staged so far.
    #[serde(default)]
    pub offset: u64,
    /// The chunk's bytes, in base64; at most 1 MiB of them.
    #[serde(default)]
    pub base64: String,
    /// The last chunk: the file is synced to disk once it is written.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub last: bool,
    /// The whole file's SHA-256 (hex), checked with the last chunk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

impl FileStageArgs {
    /// Its own bounds, before anything is staged.
    pub fn check(&self) -> Result<(), String> {
        if self.path.trim().is_empty() {
            return Err("name the file's `path`".into());
        }
        if self.token.as_deref().is_some_and(|token| !stage_token_ok(token)) {
            return Err("that is not a stage's token".into());
        }
        if self.token.is_none() && self.offset != 0 {
            return Err("a save's first chunk starts at 0".into());
        }
        // Base64 is 4 characters for every 3 bytes.
        if self.base64.len() as u64 > STAGE_CHUNK_MOST.div_ceil(3) * 4 {
            return Err(format!("a chunk holds at most {STAGE_CHUNK_MOST} bytes"));
        }
        if self.sha256.as_deref().is_some_and(|sha| !sha256_hex_ok(sha)) {
            return Err("`sha256` is 64 hex digits".into());
        }
        if self.sha256.is_some() && !self.last {
            return Err("`sha256` comes with the last chunk".into());
        }
        Ok(())
    }
}

/// What `file.stage` says: the token, and how much is staged so far; with
/// the last chunk, the staged file's hash.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileStageReply {
    pub token: String,
    pub received: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}

/// `file.commit`: puts a staged save in its file's place, at once and
/// whole, if the file is still `expected_version` (left out: whatever it
/// is) and no newer lease than `lease_epoch` has written it. What it
/// replaces is kept first, for `file.history` and `file.restore`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileCommitArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PlaceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    pub path: String,
    pub token: String,
    /// The version the saver last saw; `exists: false` makes it only if it is not there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_version: Option<FileVersion>,
    /// The saver's editing lease: never lower than one that wrote the file before.
    #[serde(default)]
    pub lease_epoch: u64,
    /// Why, in a line, kept with what it replaced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Replace a file larger than [`SNAPSHOT_BYTES_MOST`] without keeping
    /// what it held: the save cannot be undone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub without_snapshot: bool,
}

impl FileCommitArgs {
    pub fn check(&self) -> Result<(), String> {
        if self.path.trim().is_empty() {
            return Err("name the file's `path`".into());
        }
        if !stage_token_ok(&self.token) {
            return Err("that is not a stage's token".into());
        }
        check_note(self.note.as_deref())
    }
}

fn check_note(note: Option<&str>) -> Result<(), String> {
    match note {
        Some(note) if !write_text_ok(note, WRITE_NOTE_CHARS_MOST) => Err(format!("a note is one line of at most {WRITE_NOTE_CHARS_MOST} characters")),
        _ => Ok(()),
    }
}

/// How a commit (or a restore) ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum FileCommitOutcome {
    /// In its place. `snapshot_id` names what it replaced, when there was a file.
    Committed {
        new_version: FileVersion,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        snapshot_id: Option<String>,
        lease_epoch: u64,
    },
    /// The file is not the version the saver saw: nothing was written, and
    /// the staged save is kept to commit again once reconciled.
    Conflict { current: FileVersion },
    /// A newer lease has written the file: nothing was written, and the
    /// staged save is dropped.
    StaleLease { current_epoch: u64 },
}

/// `file.history`: the versions kept of a file, newest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileHistoryArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PlaceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    pub path: String,
    /// Entries, 20 by default, at most 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

impl FileHistoryArgs {
    /// How many entries to give.
    pub fn limit(&self) -> usize {
        self.limit.map_or(HISTORY_LIMIT, |limit| limit.clamp(1, HISTORY_LIMIT_MOST)) as usize
    }
}

/// One earlier version of a file, kept when a save replaced it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SnapshotEntry {
    pub snapshot_id: String,
    pub sha256: String,
    pub size: u64,
    /// When the save that replaced it was made, in ms since the epoch.
    pub captured_at_ms: i64,
    /// Who made that save.
    pub actor: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// What `file.history` says.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileHistoryReply {
    pub path: String,
    pub entries: Vec<SnapshotEntry>,
    /// The newest editing lease that has written it.
    #[serde(default)]
    pub lease_epoch: u64,
}

/// `file.restore`: puts an earlier version back, as a save of its own (the
/// same checks, and what it replaces kept too), so a restore is undone the
/// same way.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileRestoreArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<PlaceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    pub path: String,
    pub snapshot_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_version: Option<FileVersion>,
    #[serde(default)]
    pub lease_epoch: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl FileRestoreArgs {
    pub fn check(&self) -> Result<(), String> {
        if self.path.trim().is_empty() {
            return Err("name the file's `path`".into());
        }
        if !snapshot_id_ok(&self.snapshot_id) {
            return Err("that is not a snapshot's id".into());
        }
        check_note(self.note.as_deref())
    }
}

// --- an agent's writes on a machine: a file written or edited, a folder made,
// a file or folder moved, a file or empty folder deleted ------------------------
//
// `files_*_on_node` (the hub's own tools): the hub says who writes and where
// (an agent's [`crate::wire::WriteAuthority::Agent`], any path the machine's
// user may write but one that holds keys, logins or Pill's own state), the
// node does it. A write goes as a save does (`file.stat`, `file.stage`,
// `file.commit`); the rest are orders of their own. Whatever an agent
// replaces or deletes is kept first in the node's history, as a save's is.

/// The most bytes `files_write_on_node` writes in one call (decoded).
pub const NODE_WRITE_MOST: u64 = 8 << 20;
/// The largest file `files_edit_on_node` edits, and the most bytes its
/// `old_text` and `new_text` each hold.
pub const NODE_EDIT_MOST: u64 = 16 << 20;

/// What a path an agent moved or deleted was.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    #[default]
    File,
    Folder,
}

/// Whether `text` could be a SHA-256 an agent names, when it names one.
fn check_sha(sha: Option<&str>) -> Result<(), String> {
    match sha {
        Some(sha) if !sha256_hex_ok(sha) => Err("`expected_sha256` is 64 hex digits".into()),
        _ => Ok(()),
    }
}

/// `file.edit` on the node: an exact text replaced in a UTF-8 file, read,
/// changed and saved there in one go, under the hub's lease.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileEditArgs {
    pub path: String,
    pub old_text: String,
    pub new_text: String,
    /// Every match, else exactly one.
    #[serde(default)]
    pub replace_all: bool,
    /// Edit only if the file is still this content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl FileEditArgs {
    pub fn check(&self) -> Result<(), String> {
        if self.path.trim().is_empty() {
            return Err("name the file's `path`".into());
        }
        if self.old_text.is_empty() {
            return Err("`old_text` names the text to replace".into());
        }
        if self.old_text == self.new_text {
            return Err("`new_text` is the same as `old_text`: nothing to change".into());
        }
        if self.old_text.len() as u64 > NODE_EDIT_MOST || self.new_text.len() as u64 > NODE_EDIT_MOST {
            return Err(format!("`old_text` and `new_text` hold at most {NODE_EDIT_MOST} bytes each"));
        }
        check_sha(self.expected_sha256.as_deref())?;
        check_note(self.note.as_deref())
    }
}

/// What `file.edit` did: how many matches it replaced, the file's version
/// now, the version kept of what it replaced, and the lease it was saved under.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileEditReply {
    pub path: String,
    pub replacements: u64,
    pub version: FileVersion,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_id: Option<String>,
    #[serde(default)]
    pub lease_epoch: u64,
}

/// `file.mkdir` on the node: a folder made, with the folders above it
/// unless `parents` is false.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileMkdirArgs {
    pub path: String,
    #[serde(default = "yes")]
    pub parents: bool,
}

impl Default for FileMkdirArgs {
    fn default() -> Self {
        FileMkdirArgs { path: String::new(), parents: true }
    }
}

fn yes() -> bool {
    true
}

/// What `file.mkdir` did: the folder, resolved, and whether it was made
/// now (false: it was there already).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileMkdirReply {
    pub path: String,
    pub created: bool,
}

/// `file.move` on the node: a file or folder moved or renamed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileMoveArgs {
    pub from: String,
    pub to: String,
    /// Replace a file at `to` (kept first), or an empty folder.
    #[serde(default)]
    pub overwrite: bool,
    /// Make the folders above `to` first.
    #[serde(default)]
    pub create_parents: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl FileMoveArgs {
    pub fn check(&self) -> Result<(), String> {
        if self.from.trim().is_empty() || self.to.trim().is_empty() {
            return Err("name both `from` and `to`".into());
        }
        check_note(self.note.as_deref())
    }
}

/// What `file.move` did: both paths, resolved, what moved, and the version
/// kept of a file it replaced at `to`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileMoveReply {
    pub from: String,
    pub to: String,
    pub kind: EntryKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_id: Option<String>,
}

/// `file.delete` on the node: a file (kept first) or an empty folder;
/// never a folder that holds anything.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileDeleteArgs {
    pub path: String,
    /// Delete a file only if it is still this content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl FileDeleteArgs {
    pub fn check(&self) -> Result<(), String> {
        if self.path.trim().is_empty() {
            return Err("name the `path` to delete".into());
        }
        check_sha(self.expected_sha256.as_deref())?;
        check_note(self.note.as_deref())
    }
}

/// What `file.delete` did: the path, resolved, what it was, and the
/// version kept of a file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FileDeleteReply {
    pub path: String,
    pub kind: EntryKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_id: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A whole machine, a home folder, the system's own folders and a
    /// volume's data names for them are too broad; a folder in them is not.
    /// A home's own `Library` is too, as named and once `~` is expanded,
    /// on the data volume and on another disk alike.
    /// One folder by every name it goes by, and the folders that hold it; never
    /// one beside it, inside it or on another disk.
    #[test]
    fn a_folder_is_known_by_any_name_and_so_is_one_that_holds_it() {
        let home = Some("/Users/ana");
        let site = "/Users/ana/code/site";
        for folder in [
            site,
            "/Users/ana/code/site/",
            "/users/Ana/code/SITE",
            "/Users/ana/code/si\u{200B}te",
            "/Users/ana/code/\u{17F}ite",
            "/System/Volumes/Data/Users/ana/code/site",
            "/Volumes/Macintosh HD/Users/ana/code/site",
            "/Users/ana/code/x/../site",
            "\\Users\\ana\\code\\site",
            "~/code/site",
            "~/code",
            "/Users/ana/code",
            "/Users/ana",
            "~",
            "/",
        ] {
            assert!(is_or_holds_folder(folder, site, home), "{folder:?}");
            assert!(is_or_holds_folder(folder, "~/code/site", home), "{folder:?}, from home");
        }
        assert!(is_or_holds_folder("/tmp/a", "/private/tmp/a", home));
        assert!(is_or_holds_folder("/Volumes/External", "/Volumes/External/pill", home));
        for folder in ["/Users/ana/code/site/sub", "/Users/ana/code/site-wt", "/Users/ana/code/other", "/Users/sam/code/site", "~/site", "", " "] {
            assert!(!is_or_holds_folder(folder, site, home), "{folder:?}");
        }
        assert!(!is_or_holds_folder("/Volumes/A/site", "/Volumes/B/site", home), "another disk's");
        // No home said: by what follows any.
        assert!(is_or_holds_folder("~/code/site", site, None) && is_or_holds_folder(site, "~/code/site", None) && is_or_holds_folder("~/code", site, None));
        assert!(!is_or_holds_folder("~/code/other", site, None) && !is_or_holds_folder("~/code/site", "/srv/code/site", None));
        // Windows, either slash and any case.
        let home = Some("C:\\Users\\Ana");
        for folder in ["C:\\Users\\Ana\\Site", "c:/users/ana/site", "~/site", "\\\\?\\C:\\Users\\Ana\\Site", "C:\\Users"] {
            assert!(is_or_holds_folder(folder, "C:\\Users\\Ana\\site", home), "{folder:?}");
        }
        assert!(is_or_holds_folder("~/site", "C:\\Users\\Ana\\site", None));
        assert!(!is_or_holds_folder("D:\\Users\\Ana\\site", "C:\\Users\\Ana\\site", home));
    }

    #[test]
    fn too_broad_names_machines_homes_and_system_folders_alone() {
        for broad in [
            "/", "~", "/Users", "/users/ana", "/home/ana/", "/System/Volumes/Data/Users/ana", "/Volumes/Macintosh HD/Users", "/etc", "/private/var", "/Applications", "~/Library", "/Users/ana/Library", "/home/ana/library",
            "/System/Volumes/Data/Users/ana/Library", "/Volumes/ExternalSSD/Users/ana/Library", "/root/Library", "/Library",
        ] {
            assert!(too_broad(broad), "{broad}");
        }
        for fine in ["/Users/ana/notes", "~/src/app", "/srv/data", "/Volumes/ExternalSSD/pill", "/home/ana/src/a.txt", "/srv/app/library", "/Users/ana/Library/Application Support/MyApp", ""] {
            assert!(!too_broad(fine), "{fine}");
        }
    }

    /// A folder on any machine is said as a bare path, as every record
    /// before RF-2 wrote it; one on a machine as `{path, node}`. Both read
    /// back the same, and an object with anything else is refused.
    #[test]
    fn a_sent_folder_is_a_bare_path_unless_it_names_its_machine() {
        let a: NodeId = crate::ids::IdGen::new().id(1);
        let any = SentFolder::unbound("~/work/app");
        let bound = SentFolder::on_node("/srv/app", a.clone());
        assert_eq!(serde_json::to_value(&any).unwrap(), serde_json::json!("~/work/app"));
        assert_eq!(serde_json::to_value(&bound).unwrap(), serde_json::json!({ "path": "/srv/app", "node": a.to_string() }));
        for folder in [&any, &bound] {
            let text = serde_json::to_string(folder).unwrap();
            assert_eq!(&serde_json::from_str::<SentFolder>(&text).unwrap(), folder, "{text}");
        }
        let old: crate::rows::Sent = serde_json::from_str(r#"{"folders":["~/a","/srv/b"]}"#).unwrap();
        assert_eq!(old.folders, vec![SentFolder::unbound("~/a"), SentFolder::unbound("/srv/b")]);
        assert_eq!(serde_json::from_str::<SentFolder>(r#"{"path":"~/a","node":null}"#).unwrap(), SentFolder::unbound("~/a"));
        assert_eq!(serde_json::from_str::<SentFolder>(r#"{"path":"~/a"}"#).unwrap(), SentFolder::unbound("~/a"));
        assert!(serde_json::from_str::<SentFolder>(r#"{"path":"~/a","machine":"x"}"#).is_err());
        assert!(serde_json::from_str::<SentFolder>(r#"{"path":"~/a","node":"not-an-id"}"#).is_err());
        assert!(serde_json::from_str::<SentFolder>("7").is_err());
    }

    /// Folders are put right as a task's paths are, the same path on two
    /// machines kept as two, and each machine reads only its own and those
    /// on any machine.
    #[test]
    fn sent_folders_are_checked_kept_and_read_per_machine() {
        let mut ids = crate::ids::IdGen::new();
        let (a, b): (NodeId, NodeId) = (ids.id(1), ids.id(2));
        let given = vec![SentFolder::on_node("/srv/app/", a.clone()), SentFolder::on_node("/srv/app", b.clone()), SentFolder::on_node("/srv/app", a.clone()), SentFolder::unbound("~/notes")];
        let ok = sent_folders_ok(&given).unwrap();
        assert_eq!(ok, vec![SentFolder::on_node("/srv/app", a.clone()), SentFolder::on_node("/srv/app", b.clone()), SentFolder::unbound("~/notes")]);
        assert!(sent_folders_ok(&[SentFolder::on_node("~", a.clone())]).is_err());
        assert!(sent_folders_ok(&[SentFolder::unbound("relative")]).is_err());
        let many: Vec<SentFolder> = (0..=TASK_PATHS_MOST).map(|n| SentFolder::unbound(format!("~/w/{n}"))).collect();
        assert!(sent_folders_ok(&many).is_err());
        let held = vec![SentFolder::unbound("~"), SentFolder::on_node("/srv/only-a", a.clone()), SentFolder::on_node("/srv/app", b.clone()), SentFolder::unbound("/srv/app"), SentFolder::unbound("~/notes")];
        assert_eq!(sent_folders_kept(&held).len(), 4, "`~` is left out");
        assert_eq!(sent_folder_paths(&held), vec!["/srv/only-a", "/srv/app", "~/notes"]);
        assert_eq!(sent_folder_paths_on_node(&held, Some(&a)), vec!["/srv/only-a", "/srv/app", "~/notes"]);
        assert_eq!(sent_folder_paths_on_node(&held, Some(&b)), vec!["/srv/app", "~/notes"]);
        let c: NodeId = ids.id(3);
        assert_eq!(sent_folder_paths_on_node(&[SentFolder::on_node("/srv/only-a", a)], Some(&c)), Vec::<String>::new());
    }

    /// The three reads' answers keep their wire shape: snake_case words,
    /// optional fields left out, older answers read with defaults.
    #[test]
    fn volumes_hits_and_recent_files_keep_their_wire_shape() {
        let volume = Volume { id: "vol:home".into(), name: "Home".into(), path: "/home/ana".into(), kind: VolumeKind::Home, status: VolumeStatus::NeedsPermission, permission_kind: Some(PermissionKind::MacosFilesAndFolders), index: VolumeIndexState::Partial, ..Volume::default() };
        let text = serde_json::to_value(&volume).unwrap();
        assert_eq!(text["kind"], "home");
        assert_eq!(text["status"], "needs_permission");
        assert_eq!(text["permission_kind"], "macos_files_and_folders");
        assert_eq!(text["index"], "partial");
        assert!(text.get("denied").is_none() && text.get("hint").is_none(), "{text}");
        let old: Volume = serde_json::from_str(r#"{"id":"vol:x","name":"X","path":"/mnt/x","kind":"network","status":"ready"}"#).unwrap();
        assert_eq!((old.index, old.indexed_files, old.removable), (VolumeIndexState::Off, 0, false));
        let hit: FindHit = serde_json::from_str(r#"{"path":"/a/b","name":"b","parent":"/a","kind":"folder","score":9000}"#).unwrap();
        assert_eq!((hit.kind, hit.via, hit.thread_id), (HitKind::Folder, HitVia::Index, None));
        let args: NodeFindArgs = serde_json::from_str("{}").unwrap();
        assert_eq!((args.query.as_str(), args.kind, args.limit), ("", FindKind::Any, None));
        let recent: NodeRecentArgs = serde_json::from_value(serde_json::json!({ "scope": "threads", "per_thread_limit": 3 })).unwrap();
        assert_eq!((recent.scope, recent.per_thread_limit), (RecentScope::Threads, Some(3)));
        assert_eq!(serde_json::to_value(JumpStatus::NeedsPermission).unwrap(), "needs_permission");
    }

    /// A value only a newer machine knows reads as `Unknown`, never failing
    /// the answer that carries it; and no schema offers `unknown`.
    #[test]
    fn a_newer_machines_words_read_as_unknown() {
        let newer: Volume = serde_json::from_str(r#"{"id":"vol:x","name":"X","path":"/x","kind":"tape","status":"spun_down","permission_kind":"macos_photos","index":"paused"}"#).unwrap();
        assert_eq!((newer.kind, newer.status, newer.permission_kind, newer.index), (VolumeKind::Unknown, VolumeStatus::Unknown, Some(PermissionKind::Unknown), VolumeIndexState::Unknown));
        let jump: PathJump = serde_json::from_str(r#"{"path":"/x","status":"archived","kind":"socket"}"#).unwrap();
        assert_eq!((jump.status, jump.kind), (JumpStatus::Unknown, Some(HitKind::Unknown)));
        let hit: FindHit = serde_json::from_str(r#"{"path":"/a","name":"a","parent":"/","kind":"file","score":1,"via":"spotlight"}"#).unwrap();
        assert_eq!(hit.via, HitVia::Unknown);
        let args: NodeFindArgs = serde_json::from_str(r#"{"kind":"symlink"}"#).unwrap();
        assert_eq!(args.kind, FindKind::Unknown);
        let schema = serde_json::to_string(&schemars::schema_for!(NodeFindArgs)).unwrap() + &serde_json::to_string(&schemars::schema_for!(NodeRecentArgs)).unwrap();
        assert!(!schema.contains("unknown"), "{schema}");
    }

    /// B98: whole volumes, and folders that hold a secret named in several
    /// parts, are asked about before they leave the machine; a project's
    /// folders of the same last name elsewhere are not.
    #[test]
    fn keys_and_logins_are_never_read_public_keys_are_and_an_env_is_asked() {
        for never in [
            "~/.ssh/id_ed25519", "~/.ssh/config", "~/.ssh/authorized_keys", "~/.ssh/old/id.pub", "/Users/ana/.ssh/known_hosts", "/data/homes/ana/.ssh/deploy", "~/.aws/credentials", "~/.AWS/config",
            "~/.gnupg/pubring.kbx", "~/.kube/config", "~/.docker/config.json", "~/.config/gcloud/x.db", "~/.config/gh/hosts.yml", "~/.config/glab-cli/config.yml",
            "~/.local/share/opencode/auth.json", "~/.codex/auth.json", "~/.claude/.credentials.json", "~/.gemini/oauth_creds.json", "~/.netrc", "~/.git-credentials", "~/.npmrc", "~/.pypirc", "~/.pgpass",
            "/srv/www/.htpasswd", "/Library/Keychains/System.keychain", "~/Library/Keychains/login.keychain-db", "/System/Volumes/Data/Library/Keychains/x", "/etc/shadow", "/etc/shadow-", "/etc/gshadow",
            "/etc/sudoers", "/etc/sudoers.d/ana", "/private/etc/master.passwd", "/System/Volumes/Data/private/etc/sudoers", "/repo/certs/server.pem", "/repo/TLS.KEY", "/repo/release.jks", "/repo/id_rsa",
            "C:\\Users\\ana\\.ssh\\id_rsa", "\\\\?\\C:\\Users\\ana\\.aws\\credentials", "file:///Users/ana/.ssh/id_rsa", "~/.\u{17F}sh/config", "~/./.ssh//config", "~/.s\u{200B}sh/config",
            "/repo/server.\u{212A}ey", "~/.aws/key.pub", "~/.ssh/id_rsa",
        ] {
            assert_eq!(host_read(never), HostRead::Never, "{never}");
        }
        for key in ["~/.ssh/id_ed25519.pub", "/Users/ana/.ssh/work.pub", "/data/homes/ana/.SSH/ID.PUB"] {
            assert_eq!(host_read(key), HostRead::PublicKey, "{key}");
        }
        for env in ["/repo/.env", "/repo/.env.local", "/repo/.ENV.production", "~/app/.env.test"] {
            assert_eq!(host_read(env), HostRead::Env, "{env}");
        }
        for open in [
            "/repo/src/main.rs", "/repo/.env.example", "/repo/.env.sample", "/repo/.env.template", "/repo/.env.dist", "/repo/.env.defaults", "/repo/.env.schema", "/repo/.environment", "/repo/.env/lib/x.py",
            "/repo/keys.md", "/repo/deploy.pub", "~/.config/nvim/init.lua", "/repo/.git/hooks/pre-commit", "~/.claude/CLAUDE.md", "/etc/hosts", "/repo/etc/shadow", "/", "~", "",
        ] {
            assert_eq!(host_read(open), HostRead::Open, "{open}");
        }
        for folder in ["~/.ssh", "/Users/ana/.ssh/", "/data/homes/ana/.SSH"] {
            assert!(is_ssh_folder(folder) && host_read(folder) == HostRead::Never, "{folder}");
        }
        assert!(!is_ssh_folder("~/.ssh/keys") && !is_ssh_folder("~/.aws/.ssh") && !is_ssh_folder("/srv/ssh"));
    }

    #[test]
    fn a_volume_or_a_folder_holding_a_login_is_sent_only_when_asked() {
        for asked in [
            "/Volumes/External",
            "/volumes/Macintosh HD/",
            "/System/Volumes/Data",
            "/system/volumes/data/",
            "~/.codex",
            "~/.claude",
            "~/.gemini",
            "~/.config",
            "/Users/ana/.config",
            "/srv/work/app/.config",
            "~/.local",
            "~/.local/share",
            "~/.local/share/opencode",
            "/home/ana/.local/share/",
            "/Users/ana/Library",
            "~/Library/Application Support",
            "/root/library/application support",
            "/System/Volumes/Data/Users/ana/Library",
            "/Volumes/Macintosh HD/Users/ana/Library/Application Support",
        ] {
            assert!(folder_sent_only_when_asked(asked), "{asked}");
        }
        // A whole volume behind the data volume's other names (`pwd -P`
        // makes each the volume itself on macOS), however it is written.
        for asked in [
            "/System/Volumes/Data/Volumes/External",
            "/system/volumes/data/volumes/external/",
            "/Volumes/Macintosh HD/Volumes/External",
            "/Volumes/Macintosh HD/System/Volumes/Data",
            "/volumes/macintosh hd/system/volumes/data/",
            "/Volumes/Macintosh HD/System/Volumes/Data/Volumes/External",
            "/System/Volumes/Data/Volumes/Macintosh HD",
            "/System/Volumes/Data/Users/ana/.codex",
            "/Volumes/Macintosh HD/System/Volumes/Data/Users/ana/Library",
        ] {
            assert!(folder_sent_only_when_asked(asked), "{asked}");
        }
        // As a drive that folds letters reads them.
        for asked in ["~/Library/Application \u{17F}upport", "~/.con\u{FB01}g", "~/.co\u{200B}dex", "~/.local/\u{200B}/share", "/U\u{17F}ers/ana/Library", "/Volume\u{17F}/Disk", "~/.g\u{200E}emini"] {
            assert!(folder_sent_only_when_asked(asked), "{asked:?}");
        }
        for sent in ["~/o\u{FB03}ce", "/srv/stra\u{DF}e", "/Volumes/Disk/stra\u{DF}e"] {
            assert!(!folder_sent_only_when_asked(sent), "{sent:?}");
        }
        // Folders inside them are folders, sent like any other.
        for sent in [
            "/System/Volumes/Data/Volumes/External/pill-wt-b98",
            "/Volumes/Macintosh HD/Volumes/External/pill",
            "/Volumes/Macintosh HD/System/Volumes/Data/srv/app",
            "/Volumes/Macintosh HD/System/Volumes/Data/Users/ana/work/app",
            "/System/Volumes/Data/Volumes/External/app/Library/Application Support",
        ] {
            assert!(!folder_sent_only_when_asked(sent), "{sent}");
        }
        for sent in [
            "/Volumes/External/pill-wt-b98",
            "/System/Volumes/Data/srv/app",
            "/srv/work/app",
            "~/work/app",
            "~/.config/nvim",
            "~/.local/bin",
            "~/.local/share/fonts",
            "/srv/work/app/library",
            "/srv/work/app/Library/Application Support",
            "~/Library/Fonts",
            "~/share",
        ] {
            assert!(!folder_sent_only_when_asked(sent), "{sent}");
        }
    }

    /// B98 follow-up (P2-1, P2-2, M5): a whole volume, `/System/Volumes/<x>`
    /// included, however it is reached; `/System/Volumes` itself is a whole
    /// system folder; and the data volume's other names never hide a home,
    /// `/Users`, `/Volumes` or Pill's own state from a task's paths.
    #[test]
    fn a_whole_volume_and_the_data_volumes_other_names_are_known() {
        for volume in [
            "/Volumes/External",
            "/volumes/external/",
            "/System/Volumes/Data",
            "/System/Volumes/VM",
            "/system/volumes/preboot/",
            "/System/Volumes/Data/Volumes/External",
            "/Volumes/Macintosh HD/Volumes/External",
            "/Volumes/Macintosh HD/System/Volumes/Data",
            "/Volumes/Macintosh HD/System/Volumes/Update",
            "/Volume\u{17F}/Disk",
            "/Vol\u{200B}umes/Disk/\u{200B}",
            "/System/Volume\u{17F}/Data",
        ] {
            assert!(whole_volume(volume), "{volume}");
            assert!(folder_sent_only_when_asked(volume), "{volume}");
        }
        for folder in ["/Volumes/External/pill", "/System/Volumes/Data/srv/app", "/Volumes/Macintosh HD/System/Volumes/Data/Users/ana/work", "/srv/volumes/disk", "~/Volumes/disk", "Volumes/disk", "/Volumes", "/System/Volumes"] {
            assert!(!whole_volume(folder), "{folder}");
        }
        for broad in [
            "/System/Volumes",
            "/system/volumes/",
            "/System/Volumes/Data/Users",
            "/System/Volumes/Data/Users/ana",
            "/Volumes/Macintosh HD/Users",
            "/Volumes/Macintosh HD/Users/ana",
            "/Volumes/Macintosh HD/Volumes",
            "/System/Volumes/Data/Volumes",
            "/Volumes/Macintosh HD/System/Volumes/Data/Users/ana",
            "/System/Volumes/Data/Users/ana/.pill",
            "/System/Volumes/Data/Users/ana/.pill/hub",
            "/Volumes/Macintosh HD/Users/ana/.pill/node",
            "/System/Volumes/Data/Users/ana/.ssh",
        ] {
            assert!(task_paths_ok(&[broad.into()]).is_err(), "{broad}");
        }
        // Folders inside them stay a task's.
        for fine in ["/System/Volumes/Data/Users/ana/work", "/Volumes/Macintosh HD/Users/ana/src/app", "/Volumes/External/pill", "/System/Volumes/Data/srv/app"] {
            assert_eq!(task_paths_ok(&[fine.into()]).unwrap(), vec![fine.to_owned()], "{fine}");
        }
        // A thread's own folder in Pill's state, by another name, is still its
        // own; another's never is.
        let own = "thr_01JD0000000000000000000001";
        let other = "thr_01JD0000000000000000000002";
        for spelled in [format!("/System/Volumes/Data/Users/ana/.pill/node/threads/{own}/repo"), format!("/Volumes/Macintosh HD/Users/ana/.pill/node/threads/{own}")] {
            assert!(own_thread_workspace_path(&spelled, own), "{spelled}");
            assert!(task_paths_ok_for(std::slice::from_ref(&spelled), Some(own)).is_ok(), "{spelled}");
            assert!(task_paths_ok_for(&[spelled.replace(own, other)], Some(own)).is_err(), "{spelled}");
        }
    }

    #[test]
    fn a_tasks_paths_are_put_right_and_never_climb_out() {
        let ok = task_paths_ok(&[" /srv/data/ ".into(), "~/notes".into(), "/srv/data".into(), "/srv//data/./".into()]).unwrap();
        assert_eq!(ok, vec!["/srv/data", "~/notes"]);
        for bad in ["", "relative/path", "/srv/../etc", "/", "./x", "/a\0b"] {
            assert!(task_paths_ok(&[bad.to_owned()]).is_err(), "{bad:?}");
        }
        let many: Vec<String> = (0..=TASK_PATHS_MOST).map(|n| format!("/p/{n}")).collect();
        assert!(task_paths_ok(&many).is_err());
        assert!(task_paths_ok(&[format!("/{}", "x".repeat(TASK_PATH_CHARS_MOST))]).is_err());
    }

    #[test]
    fn a_task_never_names_a_whole_home_a_system_folder_or_secrets() {
        for bad in [
            "~", "~/", "/", "//", "/Users", "/users/", "/home", "/etc", "/root", "/var", "/System", "/Library", "~/Library", "/Users/ana", "/home/ana/",
            "/private/etc", "~/.ssh", "~/.ssh/id_ed25519", "~/.gnupg", "~/.aws/credentials", "~/.kube/config", "~/.config/gcloud", "~/Library/Keychains",
            "/Users/ana/Library/Keychains/login.keychain-db", "/srv/data/.ssh", "/Users/ana/.SSH", "~/.pill/node", "~/.local/share/pill",
            "~/Library/Application Support/pill", "/etc/shadow", "/etc/sudoers", "~/.pill", "/Users/ana/.pill/node", "/home/ana/.pill", "/root/.pill",
            "~/.codex/auth.json", "~/.claude/.credentials.json", "~/.gemini/oauth_creds.json", "~/.local/share/opencode/auth.json", "~/.config/glab-cli",
            "~/.netrc", "~/.git-credentials", "~/.npmrc", "/srv/data/.netrc",
        ] {
            assert!(task_paths_ok(&[bad.to_owned()]).is_err(), "{bad:?} was let through");
        }
        // Folders inside a home or the system's are fine.
        assert!(task_paths_ok(&["/Users/ana/work/film".into(), "~/notes".into(), "/var/log/app".into(), "/srv/footage".into()]).is_ok());
        // A `.pill` in a project's folder holds a thread's attachments: it
        // is not Pill's own state, which is the home folder's alone.
        assert!(task_paths_ok(&["~/work/film/.pill".into(), "/srv/footage/.pill/attachment.txt".into(), "/Users/ana/work/.pill".into()]).is_ok());
        assert!(!path_is_secret("/Users/ana/work/.pill/attachment.txt") && path_is_secret("/Users/ana/.pill/node/key"));
    }

    /// Hill-Climb Wave 17: another thread's own folder, refused as ever, says
    /// how a thread's work is handed on instead, by the path's shape alone;
    /// keys, logins and the rest of Pill's state are told only no.
    #[test]
    fn another_threads_folder_refused_says_how_work_is_handed_on() {
        const OTHER: &str = "thr_01M9EP1RB5S2JDN5RBGCR35HKM";
        const OWN: &str = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV";
        let refused = |path: &str| task_paths_ok_of(&[path.to_owned()], &[OWN]).unwrap_err();
        for path in [format!("~/.pill/node/threads/{OTHER}"), format!("/Users/ana/.pill/node/threads/{OTHER}/out/report.md"), format!("/root/.pill/hub/local-node/data/threads/{OTHER}/a")] {
            assert_eq!(refused(&path), format!("a task never reads a folder that holds keys, logins or Pill's own state: `{path}`; a thread's work is handed on another way: a published branch, a page or a board post"));
        }
        for path in ["~/.ssh".to_owned(), "~/.pill/node/key".to_owned(), "~/.aws/credentials".to_owned(), "~/.pill/node/threads".to_owned(), format!("~/.pill/node/threads/{OTHER}/.ssh/id_rsa")] {
            assert_eq!(refused(&path), format!("a task never reads a folder that holds keys, logins or Pill's own state: `{path}`"));
        }
        assert!(task_paths_ok_of(&[format!("~/.pill/node/threads/{OWN}/a")], &[OWN]).is_ok());
    }

    /// Review 2 `#5707` R3(c): what runs on its own at login, at boot or on
    /// the next commit is a secret folder, wherever it sits and however it
    /// is cased: never a task's path, nor a thread's folder.
    #[test]
    fn folders_that_run_on_their_own_are_secret() {
        for bad in [
            "~/Library/LaunchAgents",
            "/Users/ana/Library/LaunchAgents/dev.pill.plist",
            "/Library/LaunchDaemons",
            "/library/launchdaemons/x.plist",
            "/Users/ana/work/film/.git/hooks",
            "~/work/film/.git/hooks/pre-commit",
            "~/.config/systemd/user",
            "/home/ana/.config/systemd/user/pill.service",
        ] {
            assert!(path_is_secret(bad), "{bad:?} is not secret");
            assert!(task_paths_ok(&[bad.to_owned()]).is_err(), "{bad:?} was let through");
        }
        // A thread's harnesses' homes, in any letters, by either slash.
        for bad in [".pill-overlays", ".pill-overlays/gemini-home/antigravity-acp/acp_token.json", "x/.PILL-Overlays/xdg-config", ".pill-overlays\\xdg-config\\muse\\auth.json"] {
            assert!(path_is_secret(bad), "{bad:?} is not secret");
        }
        // Their neighbours are not.
        for fine in [".pill-skills/a/SKILL.md", ".pill-overlays-notes/a.txt", "/Users/ana/work/film/.git", "/Users/ana/work/film/.git/objects", "~/.config/systemd", "/Users/ana/work/hooks", "~/work/LaunchAgents"] {
            assert!(!path_is_secret(fine), "{fine:?} is secret");
        }
    }

    const SELF: &str = "thr_01JD0000000000000000000001";
    const OTHER: &str = "thr_01JD0000000000000000000002";

    /// Paths inside a thread's own folder in Pill's state.
    fn own_paths() -> Vec<String> {
        vec![
            format!("~/.pill/node/threads/{SELF}"),
            format!("~/.pill/node/threads/{SELF}/repo"),
            format!("/Users/ana/.pill/node/threads/{SELF}/repo"),
            format!("/home/rowan/.pill/node/threads/{SELF}/a/b"),
            format!("/root/.pill/node/threads/{SELF}/a"),
            format!("~/.pill/node/threads/{SELF}/repo/"),
            format!("~/.pill/node/threads//{SELF}/./repo"),
            // Attachments and pack archives in its own `.pill`.
            format!("~/.pill/node/threads/{SELF}/.pill/sandbox-job.tgz"),
            format!("~/.pill/node/threads/{SELF}/work/.pill"),
        ]
    }

    /// Paths in Pill's state no thread `SELF` may name.
    fn never_paths() -> Vec<String> {
        vec![
            "~/.pill".into(),
            "~/.pill/".into(),
            "~/.pill/hub".into(),
            "~/.pill/hub/hub.sqlite3".into(),
            "~/.pill/node".into(),
            "~/.pill/node/keys".into(),
            "~/.pill/node/homes".into(),
            "~/.pill/node/homes/claude".into(),
            "~/.pill/node/node.sqlite3".into(),
            "~/.pill/node/threads".into(),
            "~/.pill/node/threads/".into(),
            format!("~/.pill/node/threads/{OTHER}"),
            format!("~/.pill/node/threads/{OTHER}/repo"),
            format!("/Users/ana/.pill/node/threads/{OTHER}/repo"),
            format!("~/.pill/node/threads/{SELF}/../{OTHER}"),
            format!("~/.pill/node/threads/{SELF}/repo/../../{OTHER}"),
            format!("~/.pill/node/threads/{SELF}/.ssh"),
            format!("~/.pill/node/threads/{SELF}/.ssh/id_ed25519"),
            format!("~/.pill/node/threads/{SELF}/repo/.aws"),
            format!("~/.pill/node/threads/{SELF}/repo/.aws/credentials"),
            format!("~/.pill/node/threads/{SELF}/.netrc"),
            format!("~/.pill/node/threads/{SELF}/.gnupg"),
            format!("~/.pill/node/threads/{SELF}/.kube/config"),
            format!("~/.pill/node/threads/{SELF}/.docker"),
            format!("~/.pill/node/threads/{SELF}/.config/gh"),
            format!("~/.pill/node/threads/{SELF}/.git-credentials"),
            format!("~/.pill/node/threads/{SELF}/Library/Keychains"),
            format!("~/.pill/node/threads/{SELF}/.local/share/pill"),
            format!("~/.pill/node/threads/{SELF}/.REPO/.SSH"),
            format!("~/.PILL/Node/Threads/{OTHER}"),
            format!("~/.PILL/Node/Threads/{OTHER}/repo"),
            format!("~\\.pill\\node\\threads\\{SELF}"),
            format!("~/.pill\\node\\threads\\{SELF}\\repo"),
            format!("~/.pill/node/threads/{SELF}\\..\\{OTHER}"),
            format!("~/.pill/hub/threads/{SELF}"),
            format!("~/.pill/node/sessions/{SELF}"),
            format!("~/.pill/node/threads/{SELF}x"),
            "~/.pill/node/threads/thr_nope".into(),
            "~/.pill/node/threads/..".into(),
            format!("~/.pill/node/threads/{SELF}/a\0b"),
            format!("~/.pill/node/threads/{SELF}/a\nb"),
            format!("/srv/.pill/../../Users/ana/.pill/node/threads/{OTHER}"),
            format!("/Users/ana/x/../.pill/node/threads/{OTHER}"),
            // Secrets along the way, or in the thread's folder as if from home.
            format!("/home/.ssh/.pill/node/threads/{SELF}"),
            format!("/Users/.aws/.pill/node/threads/{SELF}/repo"),
            format!("~/.pill/node/threads/{SELF}/~/.pill/x"),
            format!("~/.pill/node/threads/{SELF}/~/.pill"),
        ]
    }

    #[test]
    fn a_threads_own_folder_in_pills_state_is_its_own_and_no_other_threads() {
        for path in own_paths() {
            assert!(own_thread_workspace_path(&path, SELF), "{path:?} is its own");
            assert!(!own_thread_workspace_path(&path, OTHER), "{path:?} is not another's");
            assert!(task_paths_ok_for(std::slice::from_ref(&path), Some(SELF)).is_ok(), "{path:?}");
            assert_eq!(thread_workspace_of(&path).as_deref(), Some(SELF), "{path:?}");
            // The global check is unchanged: Pill's state is never a task's.
            assert!(path_is_secret(&normal_path(&path).unwrap()), "{path:?}");
            assert!(task_paths_ok(std::slice::from_ref(&path)).is_err(), "{path:?}");
            assert!(task_paths_ok_for(std::slice::from_ref(&path), None).is_err(), "{path:?}");
            assert!(task_paths_ok_for(std::slice::from_ref(&path), Some(OTHER)).is_err(), "{path:?}");
            assert!(task_paths_kept(std::slice::from_ref(&path)).is_empty(), "{path:?}");
            assert_eq!(task_paths_kept_for(std::slice::from_ref(&path), Some(SELF)).len(), 1, "{path:?}");
        }
        assert_eq!(thread_workspace_root(&format!("/Users/ana/.pill/node/threads/{SELF}/repo/x")).as_deref(), Some(format!("/Users/ana/.pill/node/threads/{SELF}").as_str()));
        assert_eq!(thread_workspace_root(&format!("~/.pill/node/threads/{SELF}")).as_deref(), Some(format!("~/.pill/node/threads/{SELF}").as_str()));
        for path in never_paths() {
            assert!(!own_thread_workspace_path(&path, SELF), "{path:?} let through");
            assert!(task_paths_ok_for(std::slice::from_ref(&path), Some(SELF)).is_err(), "{path:?} let through");
            assert!(task_paths_ok_of(std::slice::from_ref(&path), &[SELF, "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV"]).is_err(), "{path:?} let through");
            assert!(task_paths_kept_for(std::slice::from_ref(&path), Some(SELF)).is_empty(), "{path:?} kept");
        }
        // Never a thread id that is not one, nor none.
        for thread in ["", "..", "thr_", "thr_01JD0000000000000000000001/..", "../keys", "thr_01JD0000000000000000000001\\x", "*"] {
            assert!(!own_thread_workspace_path(&format!("~/.pill/node/threads/{SELF}"), thread), "{thread:?}");
            assert!(task_paths_ok_for(&[format!("~/.pill/node/threads/{thread}")], Some(thread)).is_err(), "{thread:?}");
        }
        // Mixed with other paths, the rest are put right as before.
        let ok = task_paths_ok_for(&["/srv/data".into(), format!("~/.pill/node/threads/{SELF}/repo/"), format!("~/.pill/node/threads/{SELF}/repo")], Some(SELF)).unwrap();
        assert_eq!(ok, vec!["/srv/data".to_owned(), format!("~/.pill/node/threads/{SELF}/repo")]);
        assert!(task_paths_ok_for(&["/srv/data".into(), "~/.ssh".into()], Some(SELF)).is_err());
        let kept = task_paths_kept_of(&["~".into(), format!("~/.pill/node/threads/{SELF}/a"), format!("~/.pill/node/threads/{OTHER}/b"), "/srv/x".into()], &[OTHER]);
        assert_eq!(kept, vec![format!("~/.pill/node/threads/{OTHER}/b"), "/srv/x".to_owned()]);
    }

    /// `thread`'s own folder written with letters a drive that folds them
    /// reads as the plain ones, or with invisible characters.
    fn lookalikes(thread: &str) -> Vec<String> {
        vec![
            format!("~/.p\u{200B}ill/node/threads/{thread}"),
            format!("~/.\u{2060}pill/node/threads/{thread}/out"),
            format!("~/.pill/no\u{00AD}de/threads/{thread}/out"),
            format!("~/.pill/node/thread\u{17F}/{thread}/out"),
            format!("~/.pill/node/\u{FEFF}threads/{thread}/out"),
            format!("~/.pill/node/threads/\u{200B}{thread}/out"),
            format!("~/.pill/node/threads/{thread}\u{200D}/out"),
            format!("~/.pill/\u{200B}/node/threads/{thread}/out"),
            format!("~/.P\u{200C}ILL/Node/Thread\u{17F}/{thread}/out"),
            format!("/Users/ana/.pi\u{200B}ll/node/threads/{thread}/out"),
            format!("/U\u{17F}ers/ana/.pill/node/threads/{thread}/out"),
            format!("/root/.pil\u{200B}l/node/threads/{thread}"),
            format!("/System/Volume\u{17F}/Data/Users/ana/.pill/node/threads/{thread}"),
            format!("~/.p\u{200B}ill/hub/local-node/data/threads/{thread}/out"),
            format!("~/.pill/hub/local-node/data/thread\u{17F}/{thread}"),
            // A part that is `.`, or nothing, once folded.
            format!("~/.\u{200B}/.pill/node/threads/{thread}/out"),
            format!("~/\u{200B}./.pill/node/threads/{thread}/out"),
            format!("~/.pill/.\u{200B}/node/\u{200B}/threads/{thread}/out"),
            format!("/Users/ana/.\u{200B}/.pill/node/threads/{thread}"),
            // What HFS+ passes over in a name.
            format!("~/.p\u{200E}ill/node/threads/{thread}/out"),
            format!("~/.pill/no\u{202A}de/threads/{thread}"),
            format!("~/.pill/node/threads\u{206F}/{thread}/out"),
        ]
    }

    /// A lookalike of a thread's folder names whose it may be, so another
    /// thread's is refused as it is by its plain name, and is no thread's own,
    /// not even that of the thread it names.
    #[test]
    fn a_lookalike_of_a_threads_folder_is_anothers_and_never_its_own() {
        for thread in [SELF, OTHER] {
            for path in lookalikes(thread) {
                assert_eq!(thread_workspace_named(&path).as_deref(), Some(thread), "{path:?}");
                assert_eq!((thread_workspace_of(&path), thread_workspace_root(&path)), (None, None), "{path:?}");
                assert!(!own_thread_workspace_path(&path, SELF), "{path:?}");
                for said in [None, Some("/srv/pill/threads")] {
                    assert!(!own_thread_workspace_path_under(&path, SELF, said), "{path:?}");
                }
                let one = std::slice::from_ref(&path);
                for refused in [task_paths_ok(one), task_paths_ok_for(one, Some(SELF)), task_paths_ok_of(one, &[SELF, OTHER])] {
                    let why = refused.unwrap_err();
                    assert!(why.contains("Pill's own state") && why.contains("a thread's work is handed on another way"), "{path:?}: {why}");
                }
                assert!(task_paths_kept_of(one, &[SELF, OTHER]).is_empty(), "{path:?}");
            }
        }
        // The id in any case, and whatever lies inside: whose it is, as the
        // record writes the id, and no way in.
        for inside in ["", "/out", "/.git/hooks", "/.ssh/id_rsa", "/.pill-overlays/x", "/.g\u{200B}it/hooks", "/~/.pill/x"] {
            for named in [OTHER.to_owned(), OTHER.to_lowercase(), OTHER.to_uppercase(), OTHER.replace("thr_", "Thr_")] {
                for state in ["~/.pill/node/threads", "/Users/ana/.p\u{200B}ill/node/threads", "~/.pill/hub/local-node/data/threads"] {
                    let path = format!("{state}/{named}{inside}");
                    assert_eq!(thread_workspace_named(&path).as_deref(), Some(OTHER), "{path:?}");
                    assert!(!own_thread_workspace_path(&path, SELF), "{path:?}");
                    assert!(task_paths_ok_for(std::slice::from_ref(&path), Some(SELF)).is_err(), "{path:?}");
                }
            }
        }
        // A lookalike letter in the id itself.
        let (id, like) = ("thr_01JD000000000000000000000S", "thr_01JD000000000000000000000\u{17F}");
        assert_eq!(thread_workspace_named(&format!("~/.pill/node/threads/{like}/out")).as_deref(), Some(id));
        // As written, it names what it did.
        for path in own_paths() {
            assert_eq!(thread_workspace_named(&path).as_deref(), Some(SELF), "{path:?}");
        }
        for path in ["/srv/data", "~/work", "~/.pill/node/threads", "~/.pi\u{200B}ll/node", "/srv/.p\u{200B}ill/node/threads/x", "~/.pill/node/threads/thr_nope/.git/hooks", "~/.pill/hub/record.db", "", "\u{200B}"] {
            assert_eq!(thread_workspace_named(path), None, "{path:?}");
        }
        assert_eq!(thread_workspace_named(&format!("~/.pill/node/threads/{OTHER}/../x")), None);
    }

    /// Letters a drive folds inside a thread's own folder, or in the home's
    /// name, leave it its own; what they make a secret or a climb never is.
    #[test]
    fn a_threads_own_folder_is_held_to_what_a_drive_reads_inside_it() {
        for path in [
            format!("~/.pill/node/threads/{SELF}/stra\u{DF}e/o\u{FB03}ce"),
            format!("/Users/strau\u{DF}/.pill/node/threads/{SELF}/repo"),
            format!("~/.pill/node/threads/{SELF}/a\u{200D}b"),
        ] {
            assert!(own_thread_workspace_path(&path, SELF), "{path:?}");
            assert_eq!(task_paths_ok_for(std::slice::from_ref(&path), Some(SELF)), Ok(vec![path.clone()]), "{path:?}");
        }
        for inside in [
            ".\u{17F}sh/id_ed25519", ".aw\u{17F}", "repo/.g\u{200B}it/hooks", ".\u{200B}./x", "~/.p\u{200B}ill/x", "Library/Keychain\u{17F}",
            // A part that is `.`, or nothing, once folded.
            ".git/.\u{200B}/hooks", ".config/\u{200B}./gh", ".config/\u{200B}/gcloud", "~/.\u{200B}/.pill/x", ".s\u{200E}sh/id_ed25519",
            // Its first part nothing once folded: still read from there, as
            // `~/.pill/x` and `~/Library/Keychains` are.
            "~/.pill/x", "\u{200B}/~/.pill/x", "\u{200B}/\u{200B}/~/.pill/x", "\u{200B}/.\u{200B}/~/.p\u{200B}ill/x", "\u{200B}/\u{200B}/~/.ssh/id_ed25519", "\u{200B}/~/Library/Keychains",
            // Refused as an absolute path is, as before.
            "\u{200B}/etc/shadow",
        ] {
            for (path, said) in [(format!("~/.pill/node/threads/{SELF}/{inside}"), None), (format!("/srv/pill/threads/{SELF}/{inside}"), Some("/srv/pill/threads"))] {
                assert!(!own_thread_workspace_path_under(&path, SELF, said), "{path:?}");
            }
            // (A climb holds no secret by itself: it is refused as one.)
            assert_eq!(secret_inside(inside), inside != ".\u{200B}./x", "{inside:?}");
            let path = format!("~/.pill/node/threads/{SELF}/{inside}");
            assert!(task_paths_ok_for(std::slice::from_ref(&path), Some(SELF)).is_err(), "{path:?}");
            // Whose it is is still told, to keep others out.
            assert_eq!(thread_workspace_named(&path).as_deref(), Some(SELF), "{path:?}");
        }
        for inside in ["sub/file", "\u{200B}/sub/file", "\u{200B}/~/notes", "\u{200B}"] {
            assert!(!secret_inside(inside), "{inside:?}");
            for (path, said) in [(format!("~/.pill/node/threads/{SELF}/{inside}"), None), (format!("/srv/pill/threads/{SELF}/{inside}"), Some("/srv/pill/threads"))] {
                assert!(own_thread_workspace_path_under(&path, SELF, said), "{path:?}");
            }
        }
        // Keys, whole homes and climbs are never a task's by a lookalike
        // either; a name that only holds such letters is.
        for bad in ["~/.\u{17F}sh", "/srv/x/.aw\u{17F}/credentials", "~/.p\u{200B}ill", "/U\u{17F}ers/ana", "/srv/\u{200B}../etc", "~/Lib\u{200B}rary", "/\u{200B}", "~/\u{200B}", "/U\u{202E}sers/ana"] {
            assert!(task_paths_ok(&[bad.to_owned()]).is_err(), "{bad:?} let through");
        }
        // Nor by a part that is `.`, or nothing, once folded.
        for bad in [
            "/etc/\u{200B}/shadow", "/etc/.\u{200B}/sudoers", "/private/\u{200B}/etc/master.passwd", "~/.\u{200B}/.pill/hub/record.db", "~/.config/.\u{200B}/gh", "/srv/repo/.git/.\u{200B}/hooks",
            "~/Library/.\u{200B}/Keychains", "~/.codex/\u{200B}/auth.json", "~/.s\u{200E}sh", "~/.\u{202A}aws", "~/.k\u{206A}ube",
        ] {
            assert!(secret_as_read(bad), "{bad:?}");
            assert!(task_paths_ok(&[bad.to_owned()]).is_err(), "{bad:?} let through");
        }
        for (path, secret) in [("/etc//shadow", true), ("/etc/./shadow", true), ("~/./.pill/x", true), ("~/.config/./gh", true), ("/srv/./app", false), ("/etc/./hosts", false)] {
            assert_eq!(path_is_secret(path), secret, "{path:?}");
        }
        for ok in ["/srv/stra\u{DF}e", "~/o\u{FB03}ce", "/Users/strau\u{DF}/work"] {
            assert_eq!(task_paths_ok(&[ok.to_owned()]), Ok(vec![ok.to_owned()]));
        }
    }

    /// A hub's bundled node keeps a thread's folder under the hub's own in
    /// `~/.pill`: that thread's alone, and nothing else of the hub's data.
    #[test]
    fn a_bundled_nodes_thread_folder_is_its_threads_own() {
        for lead in ["~", "/Users/ana", "/home/ana", "/root"] {
            for inside in ["", "/report.md", "/notes/a.md"] {
                let path = format!("{lead}/.pill/hub/local-node/data/threads/{SELF}{inside}");
                assert!(own_thread_workspace_path(&path, SELF), "{path}");
                assert!(!own_thread_workspace_path(&path, OTHER), "{path}");
                assert_eq!(thread_workspace_root(&path).unwrap(), format!("{lead}/.pill/hub/local-node/data/threads/{SELF}"));
            }
        }
        for path in [
            "~/.pill/hub/local-node/data/threads".to_owned(),
            "~/.pill/hub/local-node/data".into(),
            format!("~/.pill/hub/local-node/threads/{SELF}"),
            format!("~/.pill/hub/threads/{SELF}"),
            format!("~/.pill/hub/uploads/local-node/data/threads/{SELF}"),
            format!("~/.pill/hub/local-node/data/threads/{SELF}/.ssh/id_ed25519"),
            format!("~/.pill/hub/local-node/data/threads/{SELF}/../{OTHER}/x"),
            format!("~/.pill/hub/local-node/data/threads/{OTHER}/local-node/data/threads/{SELF}/x"),
        ] {
            assert!(!own_thread_workspace_path(&path, SELF), "{path}");
        }
    }

    /// A folder made to look like a node's is no thread's own, wherever it
    /// lies: only its place under a home says it is one.
    #[test]
    fn a_folder_shaped_like_a_nodes_elsewhere_is_no_threads_own() {
        for lead in [
            "/Users/victim/.codex",
            "/Users/victim/.config",
            "/Users/ana/Documents",
            "/Volumes/Disk/secret",
            "/srv/pill-hub-data/uploads",
            "/tmp/bench-hub",
            "/etc/shadow",
            "~/Documents",
            "",
        ] {
            for shape in ["local-node/data/threads", ".pill/node/threads", ".pill/hub/local-node/data/threads"] {
                for inside in ["", "/notes.md"] {
                    let path = format!("{lead}/{shape}/{SELF}{inside}");
                    assert!(!own_thread_workspace_path(&path, SELF), "{path}");
                    assert_eq!((thread_workspace_of(&path), thread_workspace_root(&path)), (None, None), "{path}");
                }
            }
        }
    }

    /// A node whose data lies elsewhere says where its threads' folders
    /// are: a thread's own is told by that, and by nothing that only looks
    /// like it.
    #[test]
    fn a_nodes_own_threads_folder_says_which_folder_is_a_threads_own() {
        for dir in ["/var/lib/pill-hub/local-node/data/threads", "/tmp/hivebench-x/hub-data/local-node/data/threads", "/Volumes/Disk/pill/threads", "/srv/pill/threads"] {
            assert_eq!(threads_dir_ok(dir).as_deref(), Some(dir));
            for inside in ["", "/", "/report.md", "/repo/src/a.rs", "/./report.md", "/.pill/uploads/a.png"] {
                let path = format!("{dir}/{SELF}{inside}");
                assert!(own_thread_workspace_path_under(&path, SELF, Some(dir)), "{path}");
                assert_eq!(own_thread_workspace_root_under(&path, SELF, Some(dir)), Some(format!("{dir}/{SELF}")), "{path}");
                assert!(!own_thread_workspace_path_under(&path, OTHER, Some(dir)), "{path} is not another's");
                // Told by what the node said alone.
                assert!(!own_thread_workspace_path_under(&path, SELF, None), "{path}");
                assert!(!own_thread_workspace_path_under(&path, SELF, Some("/srv/elsewhere/threads")), "{path}");
                assert!(!own_thread_workspace_path(&path, SELF), "{path}");
            }
            // An id in any case is that thread's, as under a home.
            assert!(own_thread_workspace_path_under(&format!("{dir}/{}/a", SELF.to_lowercase()), SELF, Some(dir)));
            for never in [
                dir.to_owned(),
                format!("{dir}/"),
                format!("{dir}/{OTHER}"),
                format!("{dir}/{OTHER}/{SELF}/x"),
                format!("{dir}/{SELF}x"),
                format!("{dir}/{SELF}/../{OTHER}/x"),
                format!("{dir}/{SELF}/.."),
                format!("{dir}/../threads/{SELF}/x"),
                format!("{dir}x/{SELF}/x"),
                format!("{dir}/x/{SELF}"),
                format!("x{dir}/{SELF}"),
                format!("{dir}/{SELF}\\..\\{OTHER}"),
                format!("{dir}/{SELF}/a\nb"),
                format!("{dir}/{SELF}/a\0b"),
                format!("{dir}/{SELF}/.ssh/id_ed25519"),
                format!("{dir}/{SELF}/.ssh"),
                format!("{dir}/{SELF}/repo/.aws/credentials"),
                format!("{dir}/{SELF}/repo/.git/hooks/pre-commit"),
                format!("{dir}/{SELF}/.netrc"),
                format!("{dir}/{SELF}/server.pem"),
                format!("{dir}/{SELF}/~/.pill/hub"),
                format!("{dir}/{SELF}/.{}sh/config", '\u{17f}'),
                format!("{dir}/{SELF}/{}", "a".repeat(TASK_PATH_CHARS_MOST)),
            ] {
                assert!(!own_thread_workspace_path_under(&never, SELF, Some(dir)), "{never:?} let through");
            }
            for thread in ["", "..", "thr_", "*", "thr_01JD0000000000000000000001/.."] {
                assert!(!own_thread_workspace_path_under(&format!("{dir}/{thread}/a"), thread, Some(dir)), "{thread:?}");
            }
        }
        // Under a home, as before, whatever the node said.
        for said in [None, Some("/srv/pill/threads"), Some("/")] {
            for path in own_paths() {
                assert!(own_thread_workspace_path_under(&path, SELF, said), "{path}");
                assert_eq!(own_thread_workspace_root_under(&path, SELF, said), thread_workspace_root(&path));
            }
            for path in never_paths() {
                assert!(!own_thread_workspace_path_under(&path, SELF, said), "{path:?} let through");
            }
        }
    }

    /// What lies where a node keeps its threads' folders is another's
    /// unless it is the thread's own or one its line gave it there, by
    /// whatever name the path goes; beside it, and with nothing said, no
    /// path is.
    #[test]
    fn where_a_node_keeps_its_threads_folders_all_but_a_threads_own_are_anothers() {
        let other = "thr_01JD0000000000000000000002";
        let threads = "/private/var/lib/pill/threads";
        let anothers = |path: &str, given: &[&str]| anothers_thread_folder(path, SELF, Some(threads), &given.iter().map(|g| (*g).to_owned()).collect::<Vec<_>>());
        for path in [
            threads.to_owned(),
            format!("{threads}/{other}"),
            format!("{threads}/{other}/repo"),
            format!("{threads}/notes"),
            format!("{threads}/{SELF}/../{other}"),
            format!("{threads}/{SELF}/.ssh"),
            format!("/var/lib/pill/threads/{other}"),
            format!("/System/Volumes/Data/private/var/lib/pill/threads/{other}"),
            format!("/Private/VAR/lib/pill/Threads/{other}"),
            // Lookalikes, of its own folder too: only as written is it its.
            format!("/private/var/lib/pi\u{200B}ll/threads/{other}"),
            format!("/var/lib/pill/thread\u{17F}/{other}/out"),
            format!("/var/lib/pill/thread\u{17F}/{SELF}/out"),
            format!("{threads}/{SELF}\u{200B}/out"),
        ] {
            assert!(anothers(&path, &[]), "{path}");
            // A wider folder given gives none of them.
            assert!(anothers(&path, &["/var/lib/pill", "/private/var/lib/pill", "/srv"]), "{path}");
            assert!(!anothers_thread_folder(&path, SELF, None, &[]), "{path}: nothing said");
        }
        let given = format!("{threads}/{other}/repo");
        assert!(!anothers(&format!("{given}/src"), &[&given]) && anothers(&format!("{threads}/{other}/keys"), &[&given]));
        for path in [format!("{threads}/{SELF}"), format!("{threads}/{SELF}/out"), "/private/var/lib/pill/threads-old/x".into(), "/srv/data".into(), "~/work".into(), "/var/lib/pill".into()] {
            assert!(!anothers(&path, &[]), "{path}");
        }
        // Under a home, by its short name too.
        let home = Some("/home/ana/pill-node/threads");
        assert!(anothers_thread_folder(&format!("~/pill-node/threads/{other}"), SELF, home, &[]));
        assert!(!anothers_thread_folder("~/pill-node/other", SELF, home, &[]));
    }

    /// The same where the node's own path has a part that is `.`, or
    /// nothing, once folded: told by either name, the thread's own only as
    /// the node writes it.
    #[test]
    fn a_nodes_threads_folder_with_a_part_that_folds_away_is_told_by_either_name() {
        for said in ["/srv/pill/.\u{200B}/threads", "/srv/pill/\u{200B}/threads", "/srv/\u{200B}./pill/threads"] {
            assert_eq!(threads_dir_ok(said).as_deref(), Some(said), "the premise: {said:?}");
            let anothers = |path: &str| anothers_thread_folder(path, SELF, Some(said), &[]);
            for threads in [said, "/srv/pill/threads", "/srv/./pill/threads", "/srv/pi\u{200B}ll/.\u{200B}/threads", "/Srv/pill/Threads"] {
                for path in [threads.to_owned(), format!("{threads}/{OTHER}"), format!("{threads}/{OTHER}/repo")] {
                    assert!(anothers(&path), "{said:?}: {path:?}");
                }
            }
            assert!(!anothers(&format!("{said}/{SELF}/out")), "{said:?}: its own");
            // Its own by a name the node does not write is a lookalike.
            assert!(anothers(&format!("/srv/pill/threads/{SELF}/out")), "{said:?}: its own, folded");
            for path in ["/srv/pill", "/srv/pill/threads-old/x", "/srv/data", "\u{200B}", ""] {
                assert!(!anothers(path), "{said:?}: {path:?}");
            }
        }
        // Under a home, by its short name too, folded or not.
        for said in ["/home/ana/pill-node/.\u{200B}/threads", "/home/ana/\u{200B}/pill-node/threads"] {
            assert_eq!(threads_dir_ok(said).as_deref(), Some(said), "the premise: {said:?}");
            let anothers = |path: &str| anothers_thread_folder(path, SELF, Some(said), &[]);
            for threads in [said, "/home/ana/pill-node/threads", "~/pill-node/threads", "~/pill-node/\u{200B}/threads", "~/.\u{200B}/pill-node/Threads"] {
                for path in [threads.to_owned(), format!("{threads}/{OTHER}/repo")] {
                    assert!(anothers(&path), "{said:?}: {path:?}");
                }
            }
            assert!(!anothers(&format!("{said}/{SELF}/out")), "{said:?}: its own");
            assert!(anothers(&format!("~/pill-node/threads/{SELF}/out")), "{said:?}: its own, by its short name");
            for path in ["~/pill-node", "~/pill-node/threads-old/x", "~/pill-node/\u{200B}/other", "~"] {
                assert!(!anothers(path), "{said:?}: {path:?}");
            }
        }
    }

    /// What a node says is never taken as it is: a broad, shared, relative,
    /// climbing or secret folder tells no thread's folder.
    #[test]
    fn a_threads_folder_too_broad_or_secret_is_never_taken() {
        for bad in [
            "",
            " ",
            "/",
            "~",
            "threads",
            "data/threads",
            "~/data/threads",
            "/threads",
            "/tmp",
            "/tmp/",
            "/tmp/threads",
            "/private/tmp/threads",
            "/var/tmp/threads",
            "/dev/shm/threads",
            "/var/threads",
            "/var/lib/threads",
            "/etc/threads",
            "/home/threads",
            "/home/ana/threads",
            "/Users/ana/threads",
            "/root/threads",
            "/Volumes/Disk/threads",
            "/Volumes/threads",
            "/System/Volumes/Data/Users/ana/threads",
            "/srv/pill",
            "/srv/pill/threads/x",
            "/srv/pill/Threads",
            "/srv/pill/../other/threads",
            "/srv/../threads",
            "/srv/pill\\threads",
            "/srv/pi\nll/threads",
            "C:\\pill\\threads",
            "C:/pill/threads",
            "\\\\?\\C:\\pill\\threads",
            "/home/ana/.ssh/threads",
            "/srv/.aws/x/threads",
            "/etc/shadow/threads",
            "/home/ana/.pill/node/threads",
            "/home/ana/.local/share/pill/threads",
            // The same folders by their other names.
            "/System/Volumes/Data/tmp/threads",
            "/System/Volumes/Data/private/tmp/threads",
            "/System/Volumes/Data/var/lib/threads",
            "/private/var/lib/threads",
            "/private/var/run/threads",
            "/private/dev/threads",
            "/PRIVATE/Var/Lib/threads",
            "/Volumes/Disk/tmp/threads",
            "/Volumes/Disk/private/var/tmp/threads",
            "/var/root/threads",
            "/private/var/root/threads",
            "/System/Volumes/Data/private/var/root/threads",
            // And by lookalikes of them.
            "/Users/ana/.p\u{200B}ill/threads",
            "/home/ana/.\u{17F}sh/threads",
            "/tm\u{200B}p/threads",
            "/srv/.\u{200B}./threads",
            "/srv/\u{200B}/threads",
            "/\u{200B}/threads",
            "/Volume\u{17F}/Disk/threads",
            "/var/.\u{200B}/lib/threads",
        ] {
            assert_eq!(threads_dir_ok(bad), None, "{bad:?} taken");
            assert!(!own_thread_workspace_path_under(&format!("{bad}/{SELF}/a.md"), SELF, Some(bad)) || own_thread_workspace_path(&format!("{bad}/{SELF}/a.md"), SELF), "{bad:?} let a path through");
        }
        assert!(threads_dir_ok(&format!("/srv/{}/threads", "a".repeat(TASK_PATH_CHARS_MOST))).is_none());
        // A node's own folder inside a shared one is its own all the same.
        for own in ["/srv/stra\u{DF}e/threads", "/tmp/hivebench-a1/threads", "/private/tmp/hivebench-a1/threads", "/var/lib/pill-hub/data/threads", "/private/var/lib/pill-hub/threads", "/Volumes/Disk/tmp/pill/threads"] {
            assert_eq!(threads_dir_ok(own).as_deref(), Some(own));
        }
        assert!(too_broad("/var/root") && too_broad("/private/var/root") && !too_broad("/var/root/work"));
        // Put in one form.
        assert_eq!(threads_dir_ok(" /srv//pill/./threads/ ").as_deref(), Some("/srv/pill/threads"));
    }

    #[test]
    fn paths_an_older_record_kept_that_are_too_broad_are_left_out() {
        let kept = task_paths_kept(&["~".into(), "/srv/data/".into(), "~/.ssh".into(), "/srv/data".into(), "/".into()]);
        assert_eq!(kept, vec!["/srv/data"]);
    }

    #[test]
    fn what_a_thread_passes_on_is_only_what_it_holds() {
        let held = vec!["/srv/footage".to_owned(), "~/notes".to_owned()];
        assert!(paths_covered(&["/srv/footage/trailer".into(), "~/notes".into()], &held));
        assert!(paths_covered(&[], &held));
        assert!(!paths_covered(&["/srv/footage2".into()], &held));
        assert!(!paths_covered(&["/srv".into()], &held));
        assert!(!paths_covered(&["/srv/footage/../secrets".into()], &held));
        assert!(!paths_covered(&["/srv/footage".into()], &[]));
    }

    #[test]
    fn a_path_let_read_on_one_node_is_read_there_alone() {
        let mut ids = crate::IdGen::new();
        let a: NodeId = ids.id(1);
        let b: NodeId = ids.id(2);
        let grants = vec![NodePath { node: a.clone(), path: "/mnt/archive".into() }];
        assert!(paths_on_node(&["/srv".into()], &grants, &a).contains(&"/mnt/archive".to_owned()));
        assert!(!paths_on_node(&["/srv".into()], &grants, &b).contains(&"/mnt/archive".to_owned()));
    }

    #[test]
    fn a_path_is_within_a_root_folder_by_folder() {
        let roots = vec!["/srv/data".to_owned(), "~/notes/".to_owned()];
        assert!(path_within("/srv/data", &roots));
        assert!(path_within("/srv/data/", &roots));
        assert!(path_within("/srv/data/a/b.txt", &roots));
        assert!(path_within("~/notes/today.md", &roots));
        assert!(!path_within("/srv/database", &roots));
        assert!(!path_within("/srv", &roots));
        assert!(!path_within("/srv/data/../secrets", &roots));
        assert!(!path_within("/etc/passwd", &roots));
        assert!(!path_within("/srv/data", &[]));
    }
}

#[cfg(test)]
mod write_tests {
    use super::*;

    fn sha(c: char) -> String {
        c.to_string().repeat(64)
    }

    /// A version is the same file by its content alone: a touch is never a
    /// conflict, a different hash or size is, and absent is only absent.
    #[test]
    fn versions_are_compared_by_content_and_give_a_strong_etag() {
        let a = FileVersion { sha256: sha('a'), size: 3, mtime_ns: 1, exists: true };
        let touched = FileVersion { mtime_ns: 99, ..a.clone() };
        let upper = FileVersion { sha256: sha('A'), ..a.clone() };
        assert!(a.same_content(&touched) && a.same_content(&upper));
        assert!(!a.same_content(&FileVersion { sha256: sha('b'), ..a.clone() }));
        assert!(!a.same_content(&FileVersion { size: 4, ..a.clone() }));
        assert!(!a.same_content(&FileVersion::absent()) && !FileVersion::absent().same_content(&a));
        assert!(FileVersion::absent().same_content(&FileVersion::absent()));
        // Too large to hash: the same size and last change.
        let big = FileVersion { sha256: String::new(), size: 3, mtime_ns: 1, exists: true };
        assert!(big.same_content(&a) && a.same_content(&big), "the same size and last change");
        assert!(!big.same_content(&touched), "touched, when no hash says otherwise");
        assert!(!big.same_content(&FileVersion { size: 4, ..big.clone() }));
        assert_eq!(big.etag(), None, "no hash, no tag");
        assert_eq!(a.etag().as_deref(), Some(format!("\"sha256:{}\"", sha('a')).as_str()));
        assert_eq!(upper.etag(), a.etag(), "lowercase always");
        assert_eq!(FileVersion::absent().etag(), None);
        assert_eq!(strong_etag_of("abc"), None);
        assert_eq!(strong_etag_of(&format!("{}\"", "a".repeat(63))), None, "never a quote inside");
    }

    #[test]
    fn tokens_and_snapshot_ids_are_never_paths() {
        assert!(stage_token_ok(&"0123456789abcdef".repeat(2)));
        for bad in ["", "../../etc/passwd", &"A".repeat(32), &"a".repeat(31), &"a".repeat(33), &format!("{}/", "a".repeat(31))] {
            assert!(!stage_token_ok(bad), "{bad}");
        }
        for ok in ["1797124154959-0123456789ab", "1-abcdefabcdef-2"] {
            assert!(snapshot_id_ok(ok), "{ok}");
        }
        for bad in ["", "1797124154959", "x-0123456789ab", "1-0123456789AB", "1-0123456789a", "1-0123456789ab-", "1-0123456789ab-2-3", "../1-0123456789ab", "1-0123456789ab/..", "1-0123456789ab-1234567"] {
            assert!(!snapshot_id_ok(bad), "{bad}");
        }
    }

    #[test]
    fn write_args_are_held_to_their_bounds() {
        let token = "ab".repeat(16);
        let first = FileStageArgs { path: "/a/b.xlsx".into(), base64: "AAAA".into(), ..FileStageArgs::default() };
        assert!(first.check().is_ok());
        assert!(FileStageArgs { offset: 5, ..first.clone() }.check().is_err(), "a first chunk at 0");
        assert!(FileStageArgs { token: Some("x".into()), ..first.clone() }.check().is_err());
        assert!(FileStageArgs { token: Some(token.clone()), offset: 5, ..first.clone() }.check().is_ok());
        assert!(FileStageArgs { path: " ".into(), ..first.clone() }.check().is_err());
        let most = "A".repeat((STAGE_CHUNK_MOST.div_ceil(3) * 4) as usize);
        assert!(FileStageArgs { base64: most.clone(), ..first.clone() }.check().is_ok());
        assert!(FileStageArgs { base64: format!("{most}AAAA"), ..first.clone() }.check().is_err(), "past 1 MiB");
        assert!(FileStageArgs { sha256: Some(sha('c')), ..first.clone() }.check().is_err(), "a hash with the last chunk alone");
        assert!(FileStageArgs { sha256: Some(sha('c')), last: true, ..first.clone() }.check().is_ok());
        assert!(FileStageArgs { sha256: Some("zz".into()), last: true, ..first.clone() }.check().is_err());

        let commit = FileCommitArgs { path: "/a/b.xlsx".into(), token: token.clone(), lease_epoch: 3, ..FileCommitArgs::default() };
        assert!(commit.check().is_ok());
        assert!(FileCommitArgs { token: "../x".into(), ..commit.clone() }.check().is_err());
        assert!(FileCommitArgs { note: Some("two\nlines".into()), ..commit.clone() }.check().is_err());
        assert!(FileCommitArgs { note: Some("n".repeat(WRITE_NOTE_CHARS_MOST + 1)), ..commit.clone() }.check().is_err());
        let restore = FileRestoreArgs { path: "/a/b.xlsx".into(), snapshot_id: "1-0123456789ab".into(), ..FileRestoreArgs::default() };
        assert!(restore.check().is_ok());
        assert!(FileRestoreArgs { snapshot_id: "../../x".into(), ..restore }.check().is_err());
        assert_eq!(FileHistoryArgs::default().limit(), HISTORY_LIMIT as usize);
        assert_eq!(FileHistoryArgs { limit: Some(10_000), ..FileHistoryArgs::default() }.limit(), HISTORY_LIMIT_MOST as usize);
        assert_eq!(FileHistoryArgs { limit: Some(0), ..FileHistoryArgs::default() }.limit(), 1);
    }

    /// The outcomes keep one wire shape both sides read: a tag, snake_case.
    #[test]
    fn commit_outcomes_keep_their_wire_shape() {
        let committed = FileCommitOutcome::Committed { new_version: FileVersion { sha256: sha('d'), size: 9, mtime_ns: 7, exists: true }, snapshot_id: None, lease_epoch: 4 };
        let text = serde_json::to_value(&committed).unwrap();
        assert_eq!(text["outcome"], "committed");
        assert_eq!(text["lease_epoch"], 4);
        assert!(text.get("snapshot_id").is_none(), "{text}");
        assert_eq!(serde_json::from_value::<FileCommitOutcome>(text).unwrap(), committed);
        let conflict: FileCommitOutcome = serde_json::from_value(serde_json::json!({ "outcome": "conflict", "current": { "exists": false } })).unwrap();
        assert_eq!(conflict, FileCommitOutcome::Conflict { current: FileVersion::absent() });
        assert_eq!(serde_json::to_value(FileCommitOutcome::StaleLease { current_epoch: 9 }).unwrap(), serde_json::json!({ "outcome": "stale_lease", "current_epoch": 9 }));
        let commit: FileCommitArgs = serde_json::from_value(serde_json::json!({ "path": "/a", "token": "ab".repeat(16) })).unwrap();
        assert!(!commit.without_snapshot, "a snapshot is kept unless the saver says otherwise");
        assert!(serde_json::to_value(&commit).unwrap().get("without_snapshot").is_none());
        let stage: FileStageArgs = serde_json::from_value(serde_json::json!({ "path": "/a" })).unwrap();
        assert_eq!((stage.offset, stage.last, stage.token), (0, false, None));
        let reply = serde_json::to_value(FileStatReply { path: "/a".into(), version: FileVersion::absent(), writable: true, ..FileStatReply::default() }).unwrap();
        assert!(reply.get("media_type").is_none() && reply.get("lease_epoch").is_none(), "{reply}");
    }

    /// A sandbox's workspace is trusted wherever its provider made it, and
    /// never as a whole machine, home, system folder, volume or a folder of
    /// secrets.
    #[test]
    fn a_sandbox_workspace_is_any_folder_a_task_may_name_but_never_a_broad_or_secret_one() {
        for ok in ["/workspace", "/home/user/workspace", "/srv/custom-sbx/workspace", "/workspace/"] {
            assert_eq!(super::sandbox_workspace_ok(ok).as_deref(), Some(ok.trim_end_matches('/')), "{ok}");
        }
        for bad in [
            "",
            "/",
            "~",
            "/home/user",
            "/etc",
            "/srv",
            "/Volumes/External",
            "~/.config",
            "~/.ssh/x",
            "relative",
            "/workspace/../etc",
            "/tmp",
            "/usr/local/bin",
            "/etc/cron.d",
            "~/.pill/node/threads/thr_01JD0000000000000000000001",
        ] {
            assert_eq!(super::sandbox_workspace_ok(bad), None, "{bad}");
        }
    }

    /// Every folder a cloud sandbox loses as it sleeps, and what is in it,
    /// however written, a `..` followed; never one that only starts or ends
    /// like it, nor a path not from `/`.
    #[test]
    fn a_cloud_sandboxs_ephemeral_folders_are_matched_folder_by_folder() {
        for root in CLOUD_SANDBOX_EPHEMERAL {
            for path in [(*root).to_owned(), format!("{root}/"), format!("{root}/rvp"), format!("{root}//rvp/"), format!("/{root}//rvp/"), format!(" {root}/./a/b "), format!("{root}/a/../b"), format!("/workspace/..{root}/rvp"), format!("/../..{root}/x")] {
                assert!(cloud_sandbox_ephemeral_path(&path), "{path}");
            }
            for path in [format!("{root}2"), format!("{root}2/x"), format!("{root}-work/rvp"), format!("/workspace{root}"), format!("~{root}"), format!("{root}/../workspace"), format!("..{root}")] {
                assert!(!cloud_sandbox_ephemeral_path(&path), "{path}");
            }
        }
        for path in ["/tmp", "/tmp/", "/tmp/rvp", "/tmp//rvp/", "/var/tmp/x", "/dev/shm/x", "/run/x", "/var/run/x", "/var/cache/x", "//tmp//rvp/", "/workspace/../tmp/rvp", "/tmp/a/../b", "/../../tmp/x", "/var/../tmp"] {
            assert!(cloud_sandbox_ephemeral_path(path), "{path}");
        }
        for path in ["", "/", "~", "/var", "/dev", "/tmp2", "/tmp-work/rvp", "/var/tmp2", "/var/tmp2/x", "/workspace/tmp", "/home/user/workspace/tmp", "~/tmp", "~/workspace/tmp", "tmp", "../tmp", "~/../tmp", "/tmp/../workspace", "/tmp/..", "/var/tmp/../lib", "/.."] {
            assert!(!cloud_sandbox_ephemeral_path(path), "{path}");
        }
    }
}
