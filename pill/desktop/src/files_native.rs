//! Finder interop for the hub's page (Wave N4): a file or folder on this
//! computer shown, selected, in its file manager; a regular file opened in its
//! default app; and any file dragged out of the window into Finder, Mail, Slack
//! or the desktop as a real file.
//!
//! Four commands, granted at run time to the `main` window on the hub's exact
//! origin alone (`allow_ipc`), and each checks its caller again against the
//! live hub port (`host_proof::is_allowed_caller`):
//!
//! - `pill_files_reveal`: `open -R` (macOS), the freedesktop file manager's
//!   `ShowItems` with `xdg-open <folder>` as the fallback (Linux),
//!   `explorer /select,` (Windows).
//! - `pill_files_open_default`: a file of an ending known to be safe
//!   ([`outcome_of`]) opened with `open` (macOS), `xdg-open` (Linux, once the
//!   system has said its type is a safe one too, [`system_types`]) or
//!   `ShellExecuteW` (Windows); any other, a program, a script, an installer, a
//!   disk image or an app bundle among them, shown in its file manager instead,
//!   where the system asks before it runs. It answers which of the two it did.
//!   Never a pipe, a socket or a device, and never a file this module staged:
//!   the page chose those bytes and their name.
//! - `pill_files_stage_drag`: a file the hub keeps, a deliverable's revision or
//!   a file on another machine, copied into this user's own staging folder
//!   (`<temp>/pill-drag-stage-<uid>/<128-bit nonce>/<name>`, `0700` folders,
//!   `0600` file), from the hub's own stream address only (never any other
//!   URL) or from bytes the page holds; capped, streamed to disk, written
//!   whole before it is named.
//! - `pill_files_start_drag`: hands up to 16 files on this computer to the
//!   system's own drag, on the main thread, from the window's web view: copy
//!   only, so dropping one never moves or deletes the original.
//!
//! Paths are never run through a shell, and nothing here is logged: not a path,
//! not a URL, not a name.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// The commands, as tauri-build names them (`build.rs`) and `main.rs` handles them.
pub const COMMANDS: &[&str] = &["pill_files_reveal", "pill_files_open_default", "pill_files_stage_drag", "pill_files_start_drag"];

/// The most bytes staged from the hub's stream address.
pub const MAX_STAGE_STREAM_BYTES: u64 = 256 << 20;
/// The most bytes staged from what the page sends inline (decoded).
pub const MAX_STAGE_B64_BYTES: usize = 32 << 20;
/// The most files one drag carries.
pub const MAX_DRAG_FILES: usize = 16;
/// A staged file older than this is let go the next time one is staged.
pub const STAGE_TTL: Duration = Duration::from_secs(15 * 60);
/// The most staged files kept at once, and their most bytes together.
pub const STAGE_MAX_ENTRIES: usize = 20;
pub const STAGE_MAX_TOTAL_BYTES: u64 = 512 << 20;
/// The longest name a staged file keeps, in bytes (its extension kept whole).
pub const MAX_NAME_BYTES: usize = 180;
/// The longest path taken.
const MAX_PATH_BYTES: usize = 4096;
/// How long a launcher (`open`, `xdg-open`, `gdbus`) is waited for; past it a
/// thread of its own reaps it.
const LAUNCH_WAIT: Duration = Duration::from_secs(5);

/// The hub's port the commands are checked against, set when the window's IPC is granted.
static LIVE_PORT: AtomicU16 = AtomicU16::new(0);
/// The staging folders made in this run, removed when the app quits.
static SESSION: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

// ------------------------------------------------------------------------------------------------ IPC and its caller

fn permission(command: &str) -> String {
    format!("allow-{}", command.replace('_', "-"))
}

/// The IPC the `main` window on the hub's page gets for these commands, and
/// nothing else, for exactly `http://127.0.0.1:<port>`.
pub fn capability(port: u16) -> String {
    serde_json::json!({
        "identifier": format!("files-native-{port}"),
        "description": "The hub's own page may show, open and drag out files on this computer.",
        "local": false,
        "remote": { "urls": [crate::script::origin(port)] },
        "windows": [crate::notify::MAIN],
        "permissions": COMMANDS.iter().map(|c| permission(c)).collect::<Vec<_>>(),
    })
    .to_string()
}

/// Gives the hub's page these commands, once per port, and checks every call
/// against this port from now on.
pub fn allow_ipc<R: tauri::Runtime>(app: &tauri::AppHandle<R>, port: u16) -> Result<(), String> {
    use tauri::Manager;
    static ALLOWED: Mutex<Vec<u16>> = Mutex::new(Vec::new());
    let mut allowed = ALLOWED.lock().unwrap_or_else(|e| e.into_inner());
    if !allowed.contains(&port) {
        app.add_capability(capability(port)).map_err(|e| format!("the files capability: {e}"))?;
        allowed.push(port);
    }
    LIVE_PORT.store(port, Ordering::SeqCst);
    Ok(())
}

/// The live hub port, when the caller is the `main` window on its exact origin.
fn checked_caller<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>) -> Result<u16, String> {
    let port = LIVE_PORT.load(Ordering::SeqCst);
    if port == 0 {
        return Err("Pill is not running".to_owned());
    }
    let url = window.url().map_err(|_| "no page".to_owned())?;
    if !crate::host_proof::is_allowed_caller(window.label(), &url, port) {
        return Err("not allowed".to_owned());
    }
    Ok(port)
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|_| "try again".to_owned())?
}

#[tauri::command]
pub async fn pill_files_reveal(window: tauri::WebviewWindow, path: String) -> Result<(), String> {
    checked_caller(&window)?;
    blocking(move || reveal(&resolve_local_path(&path, false)?)).await
}

#[tauri::command]
pub async fn pill_files_open_default(window: tauri::WebviewWindow, path: String) -> Result<Outcome, String> {
    checked_caller(&window)?;
    blocking(move || {
        let file = resolve_local_path(&path, false)?;
        refuse_staged(&file, &stage_root_path())?;
        open_or_reveal(&file, THIS_SYSTEM, open_default, reveal)
    })
    .await
}

/// What the page sends to stage a file: its name and exactly one of the hub's
/// stream address or its bytes in base64.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StageRequest {
    pub filename: String,
    #[serde(default)]
    pub stream_url: Option<String>,
    #[serde(default)]
    pub bytes_b64: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, PartialEq, Eq)]
pub struct Staged {
    pub path: String,
    pub filename: String,
    pub bytes: u64,
}

/// One stage at a time: a page that asks again while one is on its way waits for it, so at most one file is fetched
/// and written to disk at once (the page keeps one stage in flight as well, `desktopNative.ts`).
static STAGING: Mutex<()> = Mutex::new(());

#[tauri::command]
pub async fn pill_files_stage_drag(window: tauri::WebviewWindow, request: StageRequest) -> Result<Staged, String> {
    let port = checked_caller(&window)?;
    blocking(move || {
        let _one = STAGING.lock().unwrap_or_else(|e| e.into_inner());
        stage(&request, port, &stage_root()?)
    })
    .await
}

#[tauri::command]
pub async fn pill_files_start_drag(window: tauri::WebviewWindow, paths: Vec<String>) -> Result<(), String> {
    checked_caller(&window)?;
    let files = blocking(move || drag_paths(&paths)).await?;
    let (tx, rx) = tokio::sync::oneshot::channel::<Result<(), String>>();
    window
        .with_webview(move |webview| {
            let _ = tx.send(start_drag(webview, &files));
        })
        .map_err(|_| "no window".to_owned())?;
    match tokio::time::timeout(LAUNCH_WAIT, rx).await {
        Ok(Ok(result)) => result,
        _ => Err("try again".to_owned()),
    }
}

// ------------------------------------------------------------------------------------------------------ local paths

/// A path on this computer as the page names it, made absolute and real:
/// `~/` is the home folder; empty, too long, with a control character (in it or
/// in the real path a link leads to), an address (`file://…`) or relative, it
/// is refused. `require_regular_file`:
/// a regular file alone (never a folder, an app bundle, a pipe, a socket or a
/// device).
pub fn resolve_local_path(raw: &str, require_regular_file: bool) -> Result<PathBuf, String> {
    if raw.is_empty() {
        return Err("no path".to_owned());
    }
    if raw.len() > MAX_PATH_BYTES {
        return Err("that path is too long".to_owned());
    }
    if raw.chars().any(char::is_control) {
        return Err("that path is not allowed".to_owned());
    }
    if looks_like_url(raw) || (cfg!(windows) && names_a_stream(raw)) {
        return Err("that path is not allowed".to_owned());
    }
    let expanded = if raw == "~" || raw.starts_with("~/") || (cfg!(windows) && raw.starts_with("~\\")) {
        let home = home_dir().ok_or_else(|| "no home folder".to_owned())?;
        if raw.len() <= 2 {
            home
        } else {
            home.join(&raw[2..])
        }
    } else {
        PathBuf::from(raw)
    };
    if !expanded.is_absolute() {
        return Err("the path must be absolute".to_owned());
    }
    let real = std::fs::canonicalize(&expanded).map_err(|e| unreadable(&e))?;
    // Asked again of the real path: a link of a plain name may lead to one with a line break, which is what is handed on.
    if real.to_string_lossy().chars().any(char::is_control) {
        return Err("that path is not allowed".to_owned());
    }
    let meta = std::fs::metadata(&real).map_err(|e| unreadable(&e))?;
    if require_regular_file && !meta.is_file() {
        return Err("that is not a regular file".to_owned());
    }
    Ok(real)
}

/// Why a path could not be read, in the words the page knows (`nativeSaid`, `desktopNative.ts`).
fn unreadable(err: &std::io::Error) -> String {
    match err.kind() {
        std::io::ErrorKind::NotFound => "that path does not exist",
        std::io::ErrorKind::PermissionDenied => "permission denied",
        _ => "that path cannot be read",
    }
    .to_owned()
}

/// `scheme:` with a scheme of two letters or more (`file:`, `http:`, `smb:`):
/// never a path. A Windows drive (`C:\`) is one letter.
fn looks_like_url(raw: &str) -> bool {
    let Some(colon) = raw.find(':') else { return false };
    let scheme = &raw[..colon];
    scheme.len() >= 2 && scheme.starts_with(|c: char| c.is_ascii_alphabetic()) && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// Whether a Windows path has a `:` past its drive's own (`C:\a.txt:b.exe`, `a.txt::$DATA`): one of the file's NTFS
/// alternate data streams, whose bytes and ending are not the file's.
fn names_a_stream(raw: &str) -> bool {
    let rest = [r"\\?\", r"\\.\", "//?/", "//./"].iter().find_map(|verbatim| raw.strip_prefix(verbatim)).unwrap_or(raw);
    let past_drive = match rest.as_bytes() {
        [drive, b':', ..] if drive.is_ascii_alphabetic() => &rest[2..],
        _ => rest,
    };
    past_drive.contains(':')
}

fn home_dir() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var).filter(|h| !h.is_empty()).map(PathBuf::from)
}

/// Refuses a file under the staging folder (`root`, real or not there): the page itself wrote its bytes and chose its
/// name, so opening one would hand the system whatever the page made up. It is for a drag alone. `file` is already real
/// (`resolve_local_path`), but one folder can have several real names: macOS has all of `/private/var` under
/// `/System/Volumes/Data` too, and a bind mount or a share of this computer's own disk names it again. So each folder
/// over the file, and what was asked for itself (it may be the root, a folder), is held against the root by what it is
/// ([`folder_id`]), never by how it is written. A root that is there and cannot be told, or a folder over the file that
/// cannot, refuses it.
fn refuse_staged(file: &Path, root: &Path) -> Result<(), String> {
    let refused = || Err("that path is not allowed".to_owned());
    let root = match folder_id(root) {
        Ok(id) => id,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return refused(),
    };
    for at in file.ancestors() {
        if !folder_id(at).is_ok_and(|id| id != root) {
            return refused();
        }
    }
    Ok(())
}

/// What a folder is, whatever it is called: its device and inode.
#[cfg(unix)]
fn folder_id(dir: &Path) -> std::io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(dir)?;
    Ok((meta.dev(), meta.ino()))
}

/// What a folder is, whatever it is called: its volume's serial number and its index there.
#[cfg(windows)]
fn folder_id(dir: &Path) -> std::io::Result<(u64, u64)> {
    crate::win_os::folder_id(dir)
}

/// What became of a file the page asked to open: `{"outcome":"opened"}` or `{"outcome":"revealed"}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Outcome {
    /// Its default app was given it.
    Opened,
    /// Its file manager shows it, selected: opening it is the person's own next step, and the system's to check.
    Revealed,
}

/// Endings of plain documents, pictures, sound and video, opened even when the file is marked executable: a drive that
/// keeps no Unix modes (exFAT, FAT, some SMB shares) marks every file so, and the system still opens one of these in
/// its app by its ending, never runs it. `key`, a Keynote document, is not one on Windows ([`is_listed`]).
const DOCUMENT_ENDINGS: &[&str] = &[
    "aac", "avif", "bmp", "csv", "docx", "epub", "flac", "gif", "heic", "heif", "htm", "html", "jpeg", "jpg", "json", "key", "log", "m4a", "m4v", "markdown", "md", "mkv", "mov", "mp3", "mp4", "numbers", "odp", "ods", "odt", "ogg", "opus", "pages", "pdf", "png", "pptx", "rtf", "svg", "tif", "tiff", "toml", "tsv", "txt", "wav", "webm", "webp", "xhtml", "xlsx", "xml", "yaml", "yml",
];

/// More endings opened, unless the file is marked executable (Unix): text, settings, source code, archives and rarer
/// media. Each opens in an editor, a viewer or an archive tool on every system. One left out is only shown, so an
/// ending joins these two lists when no usual app of any system runs what is in it. Left out on purpose:
/// - source a usual install runs when opened: `py` and `pyw` (Python Launcher, `py.exe`), `js`, `mjs`, `cjs` and `jsx`
///   (Windows Script Host, Adobe's ExtendScript), `rb`, `pl`, `php`, `lua`, `tcl`, `hs` (GHCi), `m` (Octave's
///   launcher on Linux runs it), `ipynb` (a notebook's own runtime), every shell's;
/// - `doc`, `xls`, `ppt` and `xlsb`, which may hold macros and never say so by their ending, as `docm` and `xlsm` do;
/// - project files that run a build when opened (`sln`, `csproj`, `gradle`), and `ps` and `eps`, programs themselves.
///
/// An ending that joins either list and has no type by name in Linux's database joins [`CONTENT_TYPED_ENDINGS`] too: a
/// test holds every listed ending to be there or among those known to have one.
const PLAIN_ENDINGS: &[&str] = &[
    // Text.
    "adoc", "asciidoc", "bib", "diff", "geojson", "json5", "jsonc", "jsonl", "mdx", "ndjson", "org", "patch", "rst", "srt", "tex", "text", "vtt",
    // Settings.
    "cfg", "conf", "env", "hcl", "ini", "lock", "plist", "properties", "tf", "tfvars",
    // Source code.
    "asm", "astro", "c", "cc", "cpp", "cs", "css", "cxx", "dart", "go", "gql", "graphql", "h", "hh", "hpp", "hxx", "java", "kt", "less", "mm", "proto", "rs", "sass", "scala", "scss", "sql", "svelte", "swift", "ts", "tsx", "vue", "zig",
    // Pictures, sound and video.
    "3gp", "aif", "aiff", "apng", "avi", "ico", "jfif", "jxl", "m4b", "mid", "midi", "mpeg", "mpg", "oga", "ogv", "psd", "weba",
    // Archives.
    "7z", "bz2", "gz", "rar", "tar", "tbz2", "tgz", "txz", "xz", "zip", "zst",
];

/// Listed endings that Linux has no type for by name, in some version of its type database (`shared-mime-info` 2.0 to
/// 2.4) at least: it types such a file by its content. In order, each once.
///
/// Two layers keep such a file from an app that runs it. This list and the first bytes below are the first: they need
/// nothing of the system, and hold where its own answer is another than its opener's. The second is the type the system
/// itself gives the file ([`SAFE_TYPES`]), which also knows the content rules an installed package added and an ending
/// this list lacks. Neither stands in for the other.
const CONTENT_TYPED_ENDINGS: &[&str] = &[
    "adoc", "apng", "asciidoc", "asm", "astro", "cfg", "conf", "dart", "env", "gql", "graphql", "hcl", "ini", "jfif", "json5", "jsonc", "jsonl", "jxl", "less", "lock", "ndjson", "numbers", "org", "pages", "plist", "properties", "proto", "svelte", "swift", "text", "tf", "tfvars", "toml", "tsx", "vue", "weba", "zig",
];

/// The types a file may have on Linux to be opened, in lower case, in order: those the listed endings have in
/// `shared-mime-info` 2.0 to 2.4, and those `file` gives such files, which `xdg-mime` asks on a desktop it does not
/// know. A type that is not here is only shown, so one that runs, installs or launches what it opens is never added:
/// `application/x-shellscript`, `application/x-desktop`, `text/x-matlab`, `text/x-python`, `application/java-archive`.
/// Nor is `application/octet-stream`, which says the system cannot tell. Left out too, though a listed ending may have
/// them: `application/javascript`, a script's, though `file` takes most TypeScript and many a web page for it, so that
/// those are only shown on a desktop `xdg-mime` does not know (Sway, i3); `application/x-genesis-32x-rom`, a console's
/// program, every `.mdx` file by its name; `text/troff` and `text/x-troff-mm`, macros a manual viewer runs, though `file`
/// takes some CSS for the first and an older database every `.mm` for the second; and `text/x-cmake`, `text/x-maven+xml`
/// and `text/x-meson`, project files that say how to build, as `sln` and `gradle` are ([`PLAIN_ENDINGS`]). The Maven one is
/// also the type of any file named `settings.xml`, by that name alone (`shared-mime-info` 2.1 to 2.4), whatever program's
/// settings it holds: those are only shown too.
const SAFE_TYPES: &[&str] = &[
    "application/atom+xml", "application/epub+zip", "application/geo+json", "application/gzip", "application/json", "application/json5", "application/ogg", "application/pdf", "application/rss+xml", "application/rtf", "application/schema+json", "application/sql", "application/toml", "application/vnd.apple.keynote", "application/vnd.apple.numbers", "application/vnd.apple.pages",
    "application/vnd.dart", "application/vnd.oasis.opendocument.presentation", "application/vnd.oasis.opendocument.spreadsheet", "application/vnd.oasis.opendocument.text", "application/vnd.openxmlformats-officedocument.presentationml.presentation", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document", "application/vnd.rar", "application/x-7z-compressed", "application/x-apple-systemprofiler+xml", "application/x-bzip", "application/x-bzip-compressed-tar", "application/x-bzip2", "application/x-bzip2-compressed-tar", "application/x-bzpdf", "application/x-compressed-tar", "application/x-gzip",
    "application/x-gzpdf", "application/x-ndjson", "application/x-rar", "application/x-subrip", "application/x-tar", "application/x-tiled-tsx", "application/x-xz", "application/x-xz-compressed-tar", "application/x-xzpdf", "application/x-yaml", "application/x-zerosize", "application/x-zstd-compressed-tar", "application/xhtml+xml", "application/xml", "application/yaml",
    "application/zip", "application/zstd",
    "audio/aac", "audio/flac", "audio/midi", "audio/mp4", "audio/mpeg", "audio/ogg", "audio/vnd.wave", "audio/webm", "audio/x-aiff", "audio/x-flac+ogg", "audio/x-hx-aac-adts", "audio/x-m4a", "audio/x-m4b", "audio/x-opus+ogg", "audio/x-speex+ogg", "audio/x-vorbis+ogg", "audio/x-wav",
    "image/apng", "image/avif", "image/bmp", "image/gif", "image/heic", "image/heif", "image/jpeg", "image/jxl", "image/png", "image/svg+xml", "image/svg+xml-compressed", "image/tiff", "image/vnd.adobe.photoshop", "image/vnd.microsoft.icon", "image/webp", "image/x-ms-bmp",
    "inode/x-empty",
    "text/css", "text/csv", "text/html", "text/markdown", "text/org", "text/plain", "text/rtf", "text/rust", "text/tab-separated-values", "text/vnd.trolltech.linguist", "text/vtt", "text/x-asm", "text/x-bibtex", "text/x-c", "text/x-c++", "text/x-c++hdr", "text/x-c++src", "text/x-chdr", "text/x-csharp", "text/x-csrc", "text/x-dart", "text/x-diff",
    "text/x-go", "text/x-java", "text/x-kotlin", "text/x-log", "text/x-objc++src", "text/x-objective-c", "text/x-patch", "text/x-rst", "text/x-sass", "text/x-scala", "text/x-scss", "text/x-systemd-unit", "text/x-tex", "text/x-todo-txt", "text/xml",
    "video/3gpp", "video/mp2t", "video/mp4", "video/mpeg", "video/ogg", "video/quicktime", "video/vnd.avi", "video/webm", "video/x-m4v", "video/x-matroska", "video/x-msvideo", "video/x-theora+ogg",
];

/// How a system picks the app a file opens in.
#[derive(Clone, Copy)]
enum Picks<'a> {
    /// By its ending (macOS, Windows).
    #[cfg_attr(all(unix, not(target_os = "macos"), not(test)), allow(dead_code))]
    ByName,
    /// By its type, which its content may decide (Linux). This asks the system for that type, once in each way there is;
    /// `None` is an answer that never came or says nothing.
    #[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
    ByType(&'a dyn Fn(&Path) -> Vec<Option<String>>),
}

#[cfg(all(unix, not(target_os = "macos")))]
const THIS_SYSTEM: Picks<'static> = Picks::ByType(&system_types);
#[cfg(not(all(unix, not(target_os = "macos"))))]
const THIS_SYSTEM: Picks<'static> = Picks::ByName;

/// Whether every answer to what a file's type is names a safe one ([`SAFE_TYPES`]). No answer at all is not a yes.
fn types_are_safe(types: &[Option<String>]) -> bool {
    !types.is_empty() && types.iter().all(|kind| kind.as_deref().is_some_and(|kind| SAFE_TYPES.contains(&kind)))
}

/// Endings of one file compressed by itself, which say nothing of what is in it: the ending before them does.
const COMPRESSED_ENDINGS: &[&str] = &["bz2", "gz", "xz", "zst"];

/// Whether an ending (lower case) is on one of the two lists. `key` is not on Windows, where it is a registry file
/// (`regfile`, merged by Registry Editor) as often as a Keynote document.
fn is_listed(ending: &str, windows: bool) -> bool {
    (DOCUMENT_ENDINGS.contains(&ending) || PLAIN_ENDINGS.contains(&ending)) && !(windows && ending == "key")
}

/// What a file's name ends in, in lower case.
fn ending_of(file: &Path) -> Option<String> {
    Some(file.extension()?.to_str()?.to_ascii_lowercase())
}

/// Whether a file may open by its name: `Some(true)` for a document's, `Some(false)` for any other listed, `None` for
/// one only shown. A compressed file is what it holds: `a.tar.gz`, `a.log.gz` and a bare `a.gz` may open, `a.ps.gz` and
/// `a.img.xz` may not (Linux has types of their own for them, opened as `a.ps` and `a.img` are).
fn opens_by_name(file: &Path, windows: bool) -> Option<bool> {
    let ending = ending_of(file)?;
    if !is_listed(&ending, windows) {
        return None;
    }
    let stem = file.file_stem()?.to_string_lossy().to_ascii_lowercase();
    let (mut rest, mut last) = (stem.as_str(), ending.as_str());
    while COMPRESSED_ENDINGS.contains(&last) {
        let Some((before, inner)) = rest.rsplit_once('.') else { break };
        if !is_listed(inner, windows) {
            return None;
        }
        (rest, last) = (before, inner);
    }
    Some(DOCUMENT_ENDINGS.contains(&ending.as_str()))
}

/// How much of a file's start is looked at.
const HEAD_BYTES: u64 = 4096;

/// First bytes that say what a file is over its name, to a system that asks its content (Linux types many a listed
/// ending so) or to the app it opens in. A file of a listed ending seldom has them, and is then only shown: a `.docx`
/// with a password is the old Office container, and cannot be told from one with macros. `#!` is `is_script`'s, which
/// lets a `.rs` file start with `#![`.
const TELLING_STARTS: &[&[u8]] = &[
    // Compiled programs: ELF, Mach-O (either byte order, 32 or 64 bits, or universal), WebAssembly. Windows' own: `is_windows_program`.
    b"\x7fELF", b"\xfe\xed\xfa\xce", b"\xfe\xed\xfa\xcf", b"\xce\xfa\xed\xfe", b"\xcf\xfa\xed\xfe", b"\xca\xfe\xba\xbe", b"\xca\xfe\xba\xbf", b"\xbe\xba\xfe\xca", b"\xbf\xba\xfe\xca", b"\0asm",
    // Packages: Debian's (an `ar` archive), RPM.
    b"!<arch>\n", b"\xed\xab\xee\xdb",
    // PostScript, a program too, and as a printer is sent it (Ctrl-D first). Not `%!` alone: a `.tex` file starts `%!TEX`.
    b"%!PS", b"\x04%!",
    // The old Office container, which may hold macros: Word opens one named `.rtf` as what it is.
    b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1",
    // A macOS alias (a bookmark): `open` opens what it points to.
    b"book\0\0\0\0mark\0\0\0\0",
];

/// The same for a launcher or a source of software, which may have a byte order mark and blank space first. These and
/// [`LAUNCHERS_WITHIN`] mean something to Linux alone: a Markdown heading `# Config File Format` opens anywhere else.
const LAUNCHER_STARTS: &[&[u8]] = &[b"[Desktop Entry]", b"[KDE Desktop Entry]", b"[Desktop Action", b"# Config File", b"# KDE Config File", b"[Flatpak Ref]", b"[Flatpak Repo]"];

/// Those Linux's type database also finds further in, whatever is before them, and the last byte each may start at: KDE
/// follows a link file that has a comment above its header.
const LAUNCHERS_WITHIN: &[(&[u8], usize)] = &[(b"[Desktop Entry]", 32), (b"[Flatpak Ref]", 256), (b"[Flatpak Repo]", 256)];

/// First bytes Linux takes for an Octave script (`text/x-matlab`), which Octave runs when it is opened.
const OCTAVE_STARTS: &[&[u8]] = &[b"%", b"##", b"function"];

/// What an XML file says to be handed to Office (`msoxmled.exe` heeds it) or run through a stylesheet, in lower case.
const ACTIVE_XML: &[&[u8]] = &[b"<?mso-application", b"<?xml-stylesheet"];

/// Whether a file starts as a Windows program: `MZ`, and a zero byte no text has or, for one made to have none so
/// early, a header offset (`e_lfanew`, at 0x3c) that is inside the file's `len` bytes, as Windows needs it to be.
fn is_windows_program(head: &[u8], len: u64) -> bool {
    let header_inside = || head.get(0x3c..0x40).is_some_and(|at| u64::from(u32::from_le_bytes([at[0], at[1], at[2], at[3]])) < len);
    head.starts_with(b"MZ") && (head.contains(&0) || header_inside())
}

/// Whether a file starts as a script, whether or not it is marked executable: `#!`, after a byte order mark and blank
/// space or not. A `.rs` file whose first bytes are `#![` holds an attribute of Rust's own; a Rust script starts `#!/`.
fn is_script(head: &[u8], text: &[u8], ending: &str) -> bool {
    text.starts_with(b"#!") && !(ending == "rs" && head.starts_with(b"#!["))
}

/// Whether a file of `len` bytes is, by its first [`HEAD_BYTES`], something other than its safe `ending` (lower case)
/// says, on Linux, which picks its app `by_type`, or elsewhere.
fn content_may_run(head: &[u8], len: u64, ending: &str, by_type: bool) -> bool {
    let unmarked = head.strip_prefix(b"\xef\xbb\xbf").unwrap_or(head);
    let text = unmarked.trim_ascii_start();
    // Without its zero bytes, so that UTF-16 reads as the same letters.
    let letters: Vec<u8> = head.iter().filter(|b| **b != 0).map(u8::to_ascii_lowercase).collect();
    TELLING_STARTS.iter().any(|start| head.starts_with(start))
        || is_windows_program(head, len)
        || is_script(head, text, ending)
        || (by_type && LAUNCHER_STARTS.iter().any(|start| text.starts_with(start)))
        || (by_type && LAUNCHERS_WITHIN.iter().any(|(start, last)| head.windows(start.len()).take(last + 1).any(|at| at == *start)))
        || (by_type && CONTENT_TYPED_ENDINGS.contains(&ending) && OCTAVE_STARTS.iter().any(|start| unmarked.starts_with(start)))
        || ACTIVE_XML.iter().any(|mark| letters.windows(mark.len()).any(|at| at == *mark))
}

/// Opens a file to look at it: never through a link in its place (`O_NOFOLLOW`; its path is already real), and never
/// waiting on a pipe put there (`O_NONBLOCK`).
#[cfg(unix)]
fn open_to_look(file: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY).open(file)
}

#[cfg(not(unix))]
fn open_to_look(file: &Path) -> std::io::Result<std::fs::File> {
    std::fs::File::open(file)
}

/// Whether a file's Finder information (`com.apple.FinderInfo`, 32 bytes) makes it more than its ending says: an alias
/// (0x8000: `open` opens what it points to), a bundle (0x2000), stationery (0x0800), or a type or creator of its own,
/// which may choose its app. A label's colour (0x000e), a custom icon (0x0400) and the other flags do not. Cut short,
/// it is taken for one that does.
#[cfg(any(target_os = "macos", test))]
fn finder_info_decides(info: &[u8]) -> bool {
    info.len() < 32 || info[..8].iter().any(|b| *b != 0) || u16::from_be_bytes([info[8], info[9]]) & (0x8000 | 0x2000 | 0x0800) != 0
}

/// Whether a file says which app opens it, or may (macOS): an opener of its own
/// (`OpenWith`), a resource fork, or its Finder information
/// ([`finder_info_decides`]), which `open` heeds over the file's ending: a
/// "document" that names Terminal or Python Launcher would run there. Anything
/// but a plain "no such mark" (or a disk that keeps none) is taken for one.
#[cfg(target_os = "macos")]
fn names_its_opener(file: &std::fs::File) -> bool {
    use std::os::fd::AsRawFd;
    let unmarked = || matches!(std::io::Error::last_os_error().raw_os_error(), Some(libc::ENOATTR | libc::ENOTSUP));
    let named = [c"com.apple.LaunchServices.OpenWith", c"com.apple.ResourceFork"].iter().any(|mark| {
        // SAFETY: an open file and a NUL-terminated string, alive for the call; no buffer and a size of 0 asks for the length alone.
        let len = unsafe { libc::fgetxattr(file.as_raw_fd(), mark.as_ptr(), std::ptr::null_mut(), 0, 0, 0) };
        len >= 0 || !unmarked()
    });
    let mut info = [0u8; 32];
    // SAFETY: as above, with a buffer of the size given.
    let len = unsafe { libc::fgetxattr(file.as_raw_fd(), c"com.apple.FinderInfo".as_ptr(), info.as_mut_ptr().cast(), info.len(), 0, 0) };
    named
        || match usize::try_from(len) {
            Ok(len) => finder_info_decides(&info[..len.min(info.len())]),
            Err(_) => !unmarked(),
        }
}

#[cfg(not(target_os = "macos"))]
fn names_its_opener(_file: &std::fs::File) -> bool {
    false
}

#[cfg(unix)]
fn marked_executable(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn marked_executable(_meta: &std::fs::Metadata) -> bool {
    false
}

/// What asking to open `file` (its real path) does: a regular file whose name says it is safe opens ([`opens_by_name`]);
/// anything else, a folder or an app bundle too, is only shown. So is one whose name is not the whole story
/// ([`outcome_of_content`]). A pipe, a socket or a device is refused, and so are a link put where the file was and a file
/// of a safe ending that cannot be read.
fn outcome_of(file: &Path, picks: Picks) -> Result<Outcome, String> {
    // Asked before anything is opened: opening a device can itself do something.
    let meta = std::fs::symlink_metadata(file).map_err(|e| unreadable(&e))?;
    if meta.is_symlink() {
        return Err("that path cannot be read".to_owned());
    }
    if !meta.is_file() {
        return not_a_file(&meta);
    }
    match opens_by_name(file, cfg!(windows)) {
        Some(document) => outcome_of_content(file, document, picks),
        None => Ok(Outcome::Revealed),
    }
}

/// What becomes of something that is no regular file: a folder is shown, anything else refused.
fn not_a_file(meta: &std::fs::Metadata) -> Result<Outcome, String> {
    if meta.is_dir() { Ok(Outcome::Revealed) } else { Err("that is not a regular file".to_owned()) }
}

/// What asking to open a file of a safe name does, by the file itself, opened once and asked everything through that one
/// handle: only shown when its first bytes say it is something else, when it names its own opener, or when it is marked
/// executable and is no document. Then, where the type picks the app, so is one whose type the system does not say is
/// safe. The system is given the path, not this handle, so the path has to name the same file, with the same start, after
/// it answered. (The opener is given the path as well: what takes the file's place after that is not seen.)
fn outcome_of_content(file: &Path, document: bool, picks: Picks) -> Result<Outcome, String> {
    let held = open_to_look(file).map_err(|e| unreadable(&e))?;
    let meta = held.metadata().map_err(|e| unreadable(&e))?;
    if !meta.is_file() {
        return not_a_file(&meta);
    }
    let head = head_of(&held).map_err(|e| unreadable(&e))?;
    let ending = ending_of(file).unwrap_or_default();
    if content_may_run(&head, meta.len(), &ending, matches!(picks, Picks::ByType(_))) || names_its_opener(&held) || (marked_executable(&meta) && !document) {
        return Ok(Outcome::Revealed);
    }
    let safe = match picks {
        Picks::ByName => true,
        Picks::ByType(ask) => types_are_safe(&ask(file)) && is_still(file, &held, &head, document),
    };
    Ok(if safe { Outcome::Opened } else { Outcome::Revealed })
}

/// The first [`HEAD_BYTES`] of an open file, wherever it was read to.
fn head_of(mut held: &std::fs::File) -> std::io::Result<Vec<u8>> {
    use std::io::Seek;
    let mut head = Vec::new();
    held.rewind()?;
    held.take(HEAD_BYTES).read_to_end(&mut head)?;
    Ok(head)
}

/// Whether `file` still names the file held open, itself and not through a link, and that one still starts with `head`
/// and is not marked executable since (unless it is a `document`, which opens so marked). What is past its first
/// [`HEAD_BYTES`] is not compared, on purpose: a log that grows is the same file, and whoever can write there can as well
/// put another file in its place once this has answered.
#[cfg(unix)]
fn is_still(file: &Path, held: &std::fs::File, head: &[u8], document: bool) -> bool {
    use std::os::unix::fs::MetadataExt;
    let (Ok(named), Ok(open)) = (std::fs::symlink_metadata(file), held.metadata()) else { return false };
    let same_file = (named.dev(), named.ino()) == (open.dev(), open.ino());
    same_file && (document || !marked_executable(&open)) && head_of(held).is_ok_and(|now| now == head)
}

/// The same but for which file it is and how it is marked: no such system picks its app by type, so only the tests ask.
#[cfg(not(unix))]
fn is_still(file: &Path, held: &std::fs::File, head: &[u8], _document: bool) -> bool {
    std::fs::symlink_metadata(file).is_ok_and(|meta| meta.is_file()) && head_of(held).is_ok_and(|now| now == head)
}

/// Opens `file` or shows it, as [`outcome_of`] says, and answers which. A file only shown is never handed to `open`.
fn open_or_reveal(file: &Path, picks: Picks, open: impl FnOnce(&Path) -> Result<(), String>, reveal: impl FnOnce(&Path) -> Result<(), String>) -> Result<Outcome, String> {
    let outcome = outcome_of(file, picks)?;
    match outcome {
        Outcome::Opened => open(file)?,
        Outcome::Revealed => reveal(file)?,
    }
    Ok(outcome)
}

// ------------------------------------------------------------------------------------ the desktop's own programs (Linux)

/// What a program is started with: every variable it has.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) type Env = std::collections::HashMap<std::ffi::OsString, std::ffi::OsString>;

/// What the desktop's own programs (`xdg-mime`, `xdg-open`, `gdbus`) are found and run with: this process's variables, as
/// [`host_env_of`] has them.
#[cfg(all(unix, not(target_os = "macos")))]
fn host_env() -> Env {
    host_env_of(&crate::update::ThisProcess::now())
}

/// The `PATH` given where there is no absolute entry. Never none: a shell then has one of its own, and some look in the
/// current folder by it.
#[cfg(unix)]
const NO_PATH: &str = "/usr/bin:/bin";

/// The variables of `this` process but for two things:
/// - what the AppImage this app runs from put there: with its libraries the desktop's programs may fail, and every file is
///   then only shown;
/// - the entries of `PATH` that are not absolute. [`find_on_path`] passes them over, but these programs are scripts that
///   start others by their bare names (`xdg-mime` tries `mimetype` first), and an empty entry or a `.` has the shell take
///   one from the folder it stands in.
#[cfg(unix)]
pub(crate) fn host_env_of(this: &crate::update::ThisProcess) -> Env {
    let mut env = crate::update::host_env(this);
    let path = env.remove(std::ffi::OsStr::new("PATH")).unwrap_or_default();
    let kept: Vec<PathBuf> = std::env::split_paths(&path).filter(|dir| dir.is_absolute()).collect();
    let kept = std::env::join_paths(kept).ok().filter(|path| !path.is_empty()).unwrap_or_else(|| NO_PATH.into());
    env.insert("PATH".into(), kept);
    env
}

/// `program` (its whole path) to be run with `env` alone, from `/`. This process may stand in its AppImage's mount
/// (`AppRun` goes there), which is gone once Pill ends; and a file's own folder is one where others put files.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn host_command(program: &Path, env: &Env) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    command.env_clear().envs(env).current_dir("/");
    command
}

/// `program` as the `PATH` of `env` finds it.
#[cfg(all(unix, any(test, not(target_os = "macos"))))]
pub(crate) fn find_in(env: &Env, program: &str) -> Option<PathBuf> {
    find_on_path(program, env.get(std::ffi::OsStr::new("PATH")).map(|path| path.as_os_str()))
}

/// One of the desktop's own programs, to be found and run as [`host_env_of`] says of `this` process; none where there is
/// none.
#[cfg(target_os = "linux")]
pub(crate) fn desktop_program(program: &str, this: &crate::update::ThisProcess) -> Option<std::process::Command> {
    let env = host_env_of(this);
    Some(host_command(&find_in(&env, program)?, &env))
}

/// The first runnable file named `program` in a folder of `path`. An entry that is not absolute (an empty one is the
/// current folder) is passed over: what it names depends on where this process happens to stand.
#[cfg(all(unix, any(test, not(target_os = "macos"))))]
fn find_on_path(program: &str, path: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let runnable = |at: &PathBuf| std::fs::metadata(at).is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0);
    std::env::split_paths(path?).filter(|dir| dir.is_absolute()).map(|dir| dir.join(program)).find(runnable)
}

// ----------------------------------------------------------------------------------------------- a file's type (Linux)

/// How long `xdg-mime` may take to say a file's type.
#[cfg(all(unix, not(target_os = "macos")))]
const TYPE_WAIT: Duration = Duration::from_secs(4);
/// The most it may say.
#[cfg(all(unix, any(test, not(target_os = "macos"))))]
const TYPE_BYTES: u64 = 1024;

/// What this system says a file's type is, asked both ways, since neither knows what the other's desktop would do:
/// - GIO, in this process: the freedesktop type database, by name and content, as GNOME's, Xfce's, MATE's and Cinnamon's
///   openers read it;
/// - `xdg-mime`, `xdg-open`'s own companion: it asks what the running desktop asks (KDE's `kmimetypefinder`, `gio`, LXQt's),
///   and Perl's `mimetype` or else `file` where it knows none, whose answer `xdg-open` itself then opens by.
///
/// They differ on real files: `file` calls a `.env` that starts `SHELL=/bin/bash` plain text, and the database a shell
/// script.
#[cfg(all(unix, not(target_os = "macos")))]
fn system_types(file: &Path) -> Vec<Option<String>> {
    let env = host_env();
    let asked = find_in(&env, "xdg-mime").and_then(|program| xdg_mime_type(&program, file, &env, TYPE_WAIT));
    vec![gio_type(file), asked]
}

/// GIO's answer: the type itself, never the quick one by name alone; a link is a link.
#[cfg(target_os = "linux")]
fn gio_type(file: &Path) -> Option<String> {
    use gtk::gio::{self, prelude::FileExt};
    let info = gio::File::for_path(file).query_info("standard::content-type", gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS, gio::Cancellable::NONE).ok()?;
    Some(info.content_type()?.to_ascii_lowercase())
}

#[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
fn gio_type(_file: &Path) -> Option<String> {
    None
}

/// The answer of `xdg-mime` (`program`, by its whole path: never one looked for anew). It has no `--`, and needs none: a
/// real path starts with `/`, never `-`.
#[cfg(all(unix, any(test, not(target_os = "macos"))))]
fn xdg_mime_type(program: &Path, file: &Path, env: &Env, wait: Duration) -> Option<String> {
    use std::ffi::OsStr;
    if !program.is_absolute() || !file.is_absolute() {
        return None;
    }
    one_type(&said_by(program, &[OsStr::new("query"), OsStr::new("filetype"), file.as_os_str()], env, wait)?)
}

/// The type on the one line a program said, in lower case and without its parameters (`; charset=…`). More lines than one
/// are no answer: a file's name or attributes could have written one of them.
#[cfg(all(unix, any(test, not(target_os = "macos"))))]
fn one_type(said: &[u8]) -> Option<String> {
    let said = std::str::from_utf8(said).ok()?;
    let line = said.strip_suffix('\n').unwrap_or(said);
    let kind = line.split(';').next()?.trim().to_ascii_lowercase();
    (!line.contains(char::is_control) && !kind.is_empty()).then_some(kind)
}

/// What a program that ended well within `wait` said, whole. It is run as [`host_command`] says and by no shell, in a
/// process group of its own: one that is late, or says too much, is ended with all it started (`xdg-mime` is a script, and others do
/// its work).
#[cfg(all(unix, any(test, not(target_os = "macos"))))]
fn said_by(program: &Path, args: &[&std::ffi::OsStr], env: &Env, wait: Duration) -> Option<Vec<u8>> {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    let until = std::time::Instant::now() + wait;
    let mut child = host_command(program, env).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).process_group(0).spawn().ok()?;
    let (tx, rx) = std::sync::mpsc::channel();
    if let Some(out) = child.stdout.take() {
        // A thread of its own: what the program started may hold its output open after it.
        std::thread::spawn(move || {
            let mut said = Vec::new();
            let read = out.take(TYPE_BYTES + 1).read_to_end(&mut said);
            let _ = tx.send(read.is_ok().then_some(said));
        });
    }
    let said = rx.recv_timeout(wait).ok().flatten().filter(|said| said.len() as u64 <= TYPE_BYTES);
    while said.is_some() {
        match child.try_wait() {
            Ok(Some(status)) => return said.filter(|_| status.success()),
            Ok(None) if std::time::Instant::now() < until => std::thread::sleep(Duration::from_millis(5)),
            _ => break,
        }
    }
    if let Ok(group) = libc::pid_t::try_from(child.id()) {
        // SAFETY: no memory is touched. The child is not reaped yet, so the number is still its own, and its group's.
        unsafe { libc::kill(-group, libc::SIGKILL) };
    }
    let _ = child.wait();
    None
}

// ------------------------------------------------------------------------------------------------------- launchers

/// What is said when a launcher is not there or does not start.
const NOT_STARTED: &str = "the file manager could not be started";

/// Runs a launcher (its whole path) with its arguments as they are (no shell),
/// and as [`host_command`] says where an `env` is given, waiting at most
/// `LAUNCH_WAIT`; one still running then is reaped by a thread of its own.
#[cfg_attr(windows, allow(dead_code))]
fn launch(program: &Path, args: &[&std::ffi::OsStr], env: Option<&Env>) -> Result<bool, String> {
    let mut command = match env {
        Some(env) => host_command(program, env),
        None => std::process::Command::new(program),
    };
    let mut child = command
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|_| NOT_STARTED.to_owned())?;
    let until = std::time::Instant::now() + LAUNCH_WAIT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status.success()),
            Ok(None) if std::time::Instant::now() < until => std::thread::sleep(Duration::from_millis(25)),
            Ok(None) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
                return Ok(true);
            }
            Err(_) => return Err("try again".to_owned()),
        }
    }
}

/// [`launch`] of one of the desktop's own programs, found and run with `env`.
#[cfg(all(unix, any(test, not(target_os = "macos"))))]
fn launch_in(env: &Env, program: &str, args: &[&std::ffi::OsStr]) -> Result<bool, String> {
    let program = find_in(env, program).ok_or_else(|| NOT_STARTED.to_owned())?;
    launch(&program, args, Some(env))
}

/// Opens an address in the person's own browser, as a file is opened: never by a bare name, nor with what the AppImage
/// put in this process's variables.
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) fn open_address(address: &str) {
    let _ = open_address_in(host_env(), address);
}

/// [`open_address`] with `env`, on a thread of its own: [`launch`] waits, and a window's thread must not.
#[cfg(all(unix, any(test, not(target_os = "macos"))))]
fn open_address_in(env: Env, address: &str) -> std::thread::JoinHandle<Result<bool, String>> {
    let address = std::ffi::OsString::from(address);
    std::thread::spawn(move || launch_in(&env, "xdg-open", &[&address]))
}

/// `file://` and the path, every byte but the unreserved ones and `/`
/// percent-encoded: no quote, space or comma is left to break an argument.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn file_uri(path: &Path) -> String {
    let mut out = String::from("file://");
    #[cfg(unix)]
    let bytes = {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().to_vec()
    };
    #[cfg(not(unix))]
    let bytes = path.to_string_lossy().replace('\\', "/").into_bytes();
    if !bytes.starts_with(b"/") {
        out.push('/');
    }
    for b in bytes {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// `gdbus`'s arguments for the freedesktop file manager's `ShowItems` of one file.
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
pub fn gdbus_show_items_args(path: &Path) -> Vec<String> {
    vec![
        "call".into(),
        "--session".into(),
        "--timeout".into(),
        "4".into(),
        "--dest".into(),
        "org.freedesktop.FileManager1".into(),
        "--object-path".into(),
        "/org/freedesktop/FileManager1".into(),
        "--method".into(),
        "org.freedesktop.FileManager1.ShowItems".into(),
        format!("['{}']", file_uri(path)),
        String::new(),
    ]
}

#[cfg(target_os = "macos")]
fn reveal(path: &Path) -> Result<(), String> {
    use std::ffi::OsStr;
    if launch(Path::new("/usr/bin/open"), &[OsStr::new("-R"), OsStr::new("--"), path.as_os_str()], None)? {
        Ok(())
    } else {
        Err("not shown".to_owned())
    }
}

#[cfg(windows)]
fn reveal(path: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    // Quoted into explorer's own command line (it takes no argument
    // vector): a quote or a line break in the path could end the quoting.
    if !safe_to_quote(path) {
        return Err("not shown".to_owned());
    }
    // `explorer` says 1 whether it showed the file or not: only its start is checked.
    let mut child = std::process::Command::new("explorer.exe")
        .raw_arg(explorer_select(&path.to_string_lossy()))
        .spawn()
        .map_err(|_| NOT_STARTED.to_owned())?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Explorer's argument that shows `path` selected, quoted. A `\` last (a drive's or a share's root) would escape the
/// closing quote: a drive's root keeps it, which it needs, and goes without quotes; a share's goes without it.
#[cfg(any(windows, test))]
fn explorer_select(path: &str) -> String {
    let path = explorer_path(path);
    match path.as_bytes() {
        [_, b':', b'\\'] => format!("/select,{path}"),
        _ => format!("/select,\"{}\"", path.trim_end_matches('\\')),
    }
}

/// A path as explorer's `/select,` takes it: the verbatim prefix
/// `canonicalize` gives (`\\?\C:\…`, `\\?\UNC\server\share\…`), which
/// explorer does not follow (it opens its default folder instead), taken
/// off. Any other path as it is.
#[cfg(any(windows, test))]
pub(crate) fn explorer_path(path: &str) -> std::borrow::Cow<'_, str> {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}").into();
    }
    if let Some(rest) = path.strip_prefix(r"\\?\") {
        if let [drive, b':', b'\\', ..] = rest.as_bytes() {
            if drive.is_ascii_alphabetic() {
                return rest.into();
            }
        }
    }
    path.into()
}

#[cfg(all(unix, not(target_os = "macos")))]
fn reveal(path: &Path) -> Result<(), String> {
    let env = host_env();
    let args = gdbus_show_items_args(path);
    let args: Vec<&std::ffi::OsStr> = args.iter().map(|a| a.as_ref()).collect();
    if launch_in(&env, "gdbus", &args).unwrap_or(false) {
        return Ok(());
    }
    // No file manager on the session bus that shows items: its folder, opened.
    let folder = if path.is_dir() { path } else { path.parent().unwrap_or(path) };
    if launch_in(&env, "xdg-open", &[folder.as_os_str()])? {
        Ok(())
    } else {
        Err("not shown".to_owned())
    }
}

/// Whether no part of a real Windows path ends in a dot or a space. Such a name exists only behind the verbatim prefix;
/// without it (`explorer_path`) Windows drops the ending, and the file opened would be another than the one [`outcome_of`]
/// was asked about.
#[cfg(any(windows, test))]
fn keeps_its_name(path: &str) -> bool {
    !path.split(['\\', '/']).any(|part| part.ends_with(['.', ' ']))
}

fn open_default(file: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let ok = launch(Path::new("/usr/bin/open"), &[std::ffi::OsStr::new("--"), file.as_os_str()], None)?;
    // The shell asked itself, with the file alone: no program between, no command line to be read again.
    #[cfg(windows)]
    let ok = file.to_str().map(explorer_path).filter(|path| keeps_its_name(path)).is_some_and(|path| crate::win_os::shell_open(&path));
    #[cfg(all(unix, not(target_os = "macos")))]
    let ok = launch_in(&host_env(), "xdg-open", &[file.as_os_str()])?;
    if ok {
        Ok(())
    } else {
        Err("not opened".to_owned())
    }
}

// --------------------------------------------------------------------------------------------------------- staging

/// The hub's stream address for this port, as it is: `http://127.0.0.1:<port>/files/stream/<16..=128 hex>`, no user,
/// password, query or fragment. Anything else is never fetched.
pub fn is_hub_stream_url(raw: &str, port: u16) -> bool {
    if raw.len() > 512 {
        return false;
    }
    let Ok(url) = tauri::Url::parse(raw) else { return false };
    let ticket = url.path().strip_prefix("/files/stream/").unwrap_or("");
    url.scheme() == "http"
        && url.host_str() == Some("127.0.0.1")
        && url.port() == Some(port)
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && (16..=128).contains(&ticket.len())
        && ticket.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        // As the address was written, nothing the parser tidied away (`/files/x/../stream/…`, a `\`).
        && raw == format!("http://127.0.0.1:{port}/files/stream/{ticket}")
}

/// Names Windows keeps for devices, whatever ending follows and in any case.
const DEVICE_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
    // Windows reads a superscript 1, 2 or 3 as the digit.
    "com¹", "com²", "com³", "lpt¹", "lpt²", "lpt³",
    // The console's input and output.
    "conin$", "conout$",
];

/// A name a staged file or a download can have on any system: its last part
/// only, no separator, control character, `..`, leading or trailing dot, nor
/// what Windows allows in no name (`< > " | ? *`), never a device's (`CON.txt`
/// is `_CON.txt`), at most `MAX_NAME_BYTES` with its extension kept whole;
/// `file` when nothing is left.
pub fn sanitize_filename(raw: &str) -> String {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let mut name: String = last.chars().filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).collect();
    while name.contains("..") {
        name = name.replace("..", ".");
    }
    // Dots and spaces, in any order, at either end.
    let ends = |c: char| c == '.' || c.is_whitespace();
    let mut name = name.trim_matches(ends).to_owned();
    if name.is_empty() {
        return "file".to_owned();
    }
    // Windows reads a device's name up to the first dot, spaces before it aside.
    let device = name.split('.').next().unwrap_or("").trim_end().to_ascii_lowercase();
    if DEVICE_NAMES.contains(&device.as_str()) {
        name.insert(0, '_');
    }
    if name.len() <= MAX_NAME_BYTES {
        return name;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 && name.len() - dot <= 16 => (&name[..dot], &name[dot..]),
        _ => (name.as_str(), ""),
    };
    let mut keep = MAX_NAME_BYTES - ext.len();
    while !stem.is_char_boundary(keep) {
        keep -= 1;
    }
    format!("{}{ext}", &stem[..keep]).trim_end_matches(ends).to_owned()
}

/// Decodes standard base64 (with or without padding), refusing more than `most` bytes.
pub fn decode_b64(text: &str, most: usize) -> Result<Vec<u8>, String> {
    let bytes: Vec<u8> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let trimmed = bytes.iter().rposition(|&b| b != b'=').map_or(&bytes[..0], |i| &bytes[..=i]);
    if bytes.len() - trimmed.len() > 2 || trimmed.len() % 4 == 1 {
        return Err("those bytes are not base64".to_owned());
    }
    if (trimmed.len() as u64) * 3 / 4 > most as u64 {
        return Err("the file is too large to drag".to_owned());
    }
    let value = |b: u8| -> Result<u32, String> {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err("those bytes are not base64".to_owned()),
        };
        Ok(u32::from(v))
    };
    let mut out = Vec::with_capacity(trimmed.len() * 3 / 4);
    for chunk in trimmed.chunks(4) {
        let mut n = 0u32;
        for (i, &b) in chunk.iter().enumerate() {
            n |= value(b)? << (18 - 6 * i);
        }
        let take = chunk.len() - 1;
        out.extend_from_slice(&n.to_be_bytes()[1..1 + take]);
    }
    if out.len() > most {
        return Err("the file is too large to drag".to_owned());
    }
    Ok(out)
}

/// Where this user's staging folder is, there or not.
fn stage_root_path() -> PathBuf {
    #[cfg(unix)]
    let who = unsafe { libc::getuid() }.to_string();
    #[cfg(not(unix))]
    let who = "user".to_owned();
    std::env::temp_dir().join(format!("pill-drag-stage-{who}"))
}

/// This user's staging folder, made `0700` when it is not there, and refused
/// when it is a link, another's, or not a folder.
pub fn stage_root() -> Result<PathBuf, String> {
    let root = stage_root_path();
    ensure_private_dir(&root)?;
    Ok(root)
}

/// Whether a path may be put inside `"…"` on a command line as it is:
/// no quote, carriage return or line feed in it.
#[cfg_attr(not(windows), allow(dead_code))]
fn safe_to_quote(path: &Path) -> bool {
    !path.to_string_lossy().contains(['"', '\r', '\n'])
}

/// Windows: `pill-platform`'s owner-only folder (its access list set when
/// made, or one of this user's that others may enter tightened through its
/// own handle); a link, a junction, a file or another user's folder in its
/// place is refused.
#[cfg(windows)]
pub(crate) fn ensure_private_dir(dir: &Path) -> Result<(), String> {
    use pill_platform::storage::{OsStorage, PrivateStorage};
    OsStorage.ensure_dir_private(dir).map_err(|_| "the staging folder is not a private folder of this user's".to_owned())
}

/// `0700` and this user's, made when it is not there; anything else in its place is refused.
#[cfg(not(windows))]
pub(crate) fn ensure_private_dir(dir: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let mut b = std::fs::DirBuilder::new();
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
            b.create(dir).map_err(|_| "the staging folder could not be made".to_owned())?;
        }
        Err(_) => return Err("the staging folder cannot be read".to_owned()),
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err("the staging folder is not a folder".to_owned());
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::{MetadataExt, PermissionsExt};
                if meta.uid() != unsafe { libc::getuid() } {
                    return Err("the staging folder is not this user's".to_owned());
                }
                if meta.mode() & 0o077 != 0 {
                    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(|_| "the staging folder could not be made private".to_owned())?;
                }
            }
        }
    }
    Ok(())
}

fn nonce() -> Result<String, String> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|_| "try again".to_owned())?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// A staging subfolder's name: 32 lowercase hex digits.
fn is_nonce(name: &str) -> bool {
    name.len() == 32 && name.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// Stages one file under `root`; returns where it is.
pub fn stage(req: &StageRequest, port: u16, root: &Path) -> Result<Staged, String> {
    let filename = sanitize_filename(&req.filename);
    // Read (and checked) before anything is made.
    enum Source<'a> {
        Stream(&'a str),
        Bytes(Vec<u8>),
    }
    let source = match (req.stream_url.as_deref(), req.bytes_b64.as_deref()) {
        (Some(url), None) if is_hub_stream_url(url, port) => Source::Stream(url),
        (Some(_), None) => return Err("that address is not allowed".to_owned()),
        (None, Some(b64)) => Source::Bytes(decode_b64(b64, MAX_STAGE_B64_BYTES)?),
        _ => return Err("one source is needed".to_owned()),
    };
    let sub = root.join(nonce()?);
    // Windows: made owner-only (`pill-platform`), and refused if anything
    // (a junction) is in its place.
    #[cfg(windows)]
    {
        use pill_platform::storage::{OsStorage, PrivateStorage};
        OsStorage.create_dir_private(&sub).map_err(|_| "the file could not be staged".to_owned())?;
    }
    #[cfg(not(windows))]
    {
        let mut b = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
        b.create(&sub).map_err(|_| "the file could not be staged".to_owned())?;
    }
    SESSION.lock().unwrap_or_else(|e| e.into_inner()).push(sub.clone());
    let tmp = sub.join(".staging.tmp");
    let written = (|| {
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        // Readable as any file the person keeps (a copy Finder makes keeps its mode); the folder it sits in is theirs alone.
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o644);
        let mut file = o.open(&tmp).map_err(|_| "the file could not be staged".to_owned())?;
        let bytes = match source {
            Source::Bytes(bytes) => {
                file.write_all(&bytes).map_err(|_| "the file could not be staged".to_owned())?;
                bytes.len() as u64
            }
            Source::Stream(url) => fetch_into(url, &mut file)?,
        };
        file.sync_all().map_err(|_| "the file could not be staged".to_owned())?;
        Ok::<u64, String>(bytes)
    })();
    let bytes = match written {
        Ok(n) => n,
        Err(e) => {
            forget(&sub);
            return Err(e);
        }
    };
    let path = sub.join(&filename);
    if std::fs::rename(&tmp, &path).is_err() {
        forget(&sub);
        return Err("the file could not be staged".to_owned());
    }
    quarantine(&path);
    evict(root, &sub, SystemTime::now());
    Ok(Staged { path: path.to_string_lossy().into_owned(), filename, bytes })
}

/// Marks a staged file as one that came from elsewhere (macOS `com.apple.quarantine`, Windows' `Zone.Identifier`), as
/// Mail, Messages and browsers mark what they save: a file a channel brought in, dragged to Finder or Explorer, is checked
/// by Gatekeeper or SmartScreen before it runs, and Office opens it in Protected View. Only a staged copy or a download
/// (`downloads`), never a file of the person's own. A disk that keeps no such marks is left as it is.
#[cfg(target_os = "macos")]
pub fn quarantine(path: &Path) {
    use std::os::unix::ffi::OsStrExt;
    let secs = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let value = quarantine_value(secs);
    let (Ok(file), Ok(name)) = (std::ffi::CString::new(path.as_os_str().as_bytes()), std::ffi::CString::new("com.apple.quarantine")) else { return };
    // Never through a link put in the file's place meanwhile (`XATTR_NOFOLLOW`).
    // SAFETY: two NUL-terminated strings and a buffer of the length given, all alive for the call.
    let _ = unsafe { libc::setxattr(file.as_ptr(), name.as_ptr(), value.as_ptr().cast(), value.len(), 0, libc::XATTR_NOFOLLOW) };
}

/// Windows: a mark already there (WebView2's own, on a download, which says where it came from) is kept.
#[cfg(windows)]
pub fn quarantine(path: &Path) {
    let mut stream = path.as_os_str().to_owned();
    stream.push(ZONE_STREAM);
    if let Ok(mut mark) = std::fs::OpenOptions::new().write(true).create_new(true).open(stream) {
        let _ = mark.write_all(ZONE_INTERNET.as_bytes());
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn quarantine(_path: &Path) {}

/// The alternate data stream Windows keeps a file's zone in, after the file's own name, and what it says: the internet.
#[cfg_attr(not(windows), allow(dead_code))]
const ZONE_STREAM: &str = ":Zone.Identifier";
#[cfg_attr(not(windows), allow(dead_code))]
const ZONE_INTERNET: &str = "[ZoneTransfer]\r\nZoneId=3\r\n";

/// The quarantine mark's value: downloaded (`0081`), when (hex seconds), by Pill.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn quarantine_value(secs: u64) -> String {
    format!("0081;{secs:08x};Pill;")
}

/// Whether a quarantine mark's value (`flags;when;app;id`) says Pill saved the file. The flags are not read: macOS sets
/// more of them once the person has opened the file.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn names_pill(value: &[u8]) -> bool {
    value.split(|b| *b == b';').nth(2) == Some(b"Pill")
}

/// Whether the quarantine mark on what is at `path` (never what a link there points to) is Pill's own; None with no
/// mark, or none that can be read.
#[cfg(target_os = "macos")]
pub fn marked_by_pill(path: &Path) -> Option<bool> {
    use std::os::unix::ffi::OsStrExt;
    let file = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut value = [0u8; 1024];
    // SAFETY: two NUL-terminated strings and a buffer of the size given, all alive for the call.
    let len = unsafe { libc::getxattr(file.as_ptr(), c"com.apple.quarantine".as_ptr(), value.as_mut_ptr().cast(), value.len(), 0, libc::XATTR_NOFOLLOW) };
    usize::try_from(len).ok().map(|len| names_pill(&value[..len.min(value.len())]))
}

#[cfg(not(target_os = "macos"))]
pub fn marked_by_pill(_path: &Path) -> Option<bool> {
    None
}

/// Copies the hub's stream into `file`, at most `MAX_STAGE_STREAM_BYTES`, never held whole.
fn fetch_into(url: &str, file: &mut std::fs::File) -> Result<u64, String> {
    let agent = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(5)).timeout_read(Duration::from_secs(60)).redirects(0).build();
    let resp = agent.get(url).call().map_err(|e| match e {
        ureq::Error::Status(404 | 410, _) => "that file is no longer there".to_owned(),
        _ => "the file could not be read".to_owned(),
    })?;
    // The whole file, and only that: a redirect, a range or an empty answer is never staged as the file.
    if resp.status() != 200 {
        return Err("the file could not be read".to_owned());
    }
    if resp.header("Content-Length").and_then(|v| v.trim().parse::<u64>().ok()).is_some_and(|n| n > MAX_STAGE_STREAM_BYTES) {
        return Err("the file is too large to drag".to_owned());
    }
    let mut reader = resp.into_reader().take(MAX_STAGE_STREAM_BYTES + 1);
    let n = std::io::copy(&mut reader, file).map_err(|_| "the file could not be read".to_owned())?;
    if n > MAX_STAGE_STREAM_BYTES {
        return Err("the file is too large to drag".to_owned());
    }
    Ok(n)
}

/// One staged subfolder: its path, when it was made and its bytes.
fn staged_entries(root: &Path) -> Vec<(PathBuf, SystemTime, u64)> {
    let Ok(list) = std::fs::read_dir(root) else { return Vec::new() };
    list.flatten()
        .filter(|e| e.file_name().to_str().is_some_and(is_nonce))
        .filter_map(|e| {
            let meta = std::fs::symlink_metadata(e.path()).ok()?;
            if !meta.is_dir() {
                return None;
            }
            let bytes: u64 = std::fs::read_dir(e.path()).map(|l| l.flatten().filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum()).unwrap_or(0);
            Some((e.path(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), bytes))
        })
        .collect()
}

fn forget(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir);
    SESSION.lock().unwrap_or_else(|e| e.into_inner()).retain(|d| d != dir);
}

/// Lets go of staged files: any older than `STAGE_TTL`, then the oldest until
/// at most `STAGE_MAX_ENTRIES` and `STAGE_MAX_TOTAL_BYTES` are left. `keep`
/// (the one just staged) is never let go.
pub fn evict(root: &Path, keep: &Path, now: SystemTime) {
    let mut entries = staged_entries(root);
    entries.retain(|(dir, made, _)| {
        let stale = dir != keep && now.duration_since(*made).unwrap_or_default() > STAGE_TTL;
        if stale {
            forget(dir);
        }
        !stale
    });
    entries.sort_by_key(|(_, made, _)| *made);
    let mut total: u64 = entries.iter().map(|(_, _, b)| b).sum();
    let mut count = entries.len();
    for (dir, _, bytes) in &entries {
        if count <= STAGE_MAX_ENTRIES && total <= STAGE_MAX_TOTAL_BYTES {
            break;
        }
        if dir == keep {
            continue;
        }
        forget(dir);
        count -= 1;
        total = total.saturating_sub(*bytes);
    }
}

/// At start: staged files a run before this one left (older than `STAGE_TTL`) are let go.
pub fn init() {
    if let Ok(root) = stage_root() {
        let now = SystemTime::now();
        for (dir, made, _) in staged_entries(&root) {
            if now.duration_since(made).unwrap_or_default() > STAGE_TTL {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }
}

/// On quit: every file staged in this run is let go.
pub fn cleanup_on_exit() {
    let dirs = std::mem::take(&mut *SESSION.lock().unwrap_or_else(|e| e.into_inner()));
    for dir in dirs {
        let _ = std::fs::remove_dir_all(dir);
    }
}

// ------------------------------------------------------------------------------------------------------------- drag

/// The files a drag carries, each a regular file on this computer: 1 to `MAX_DRAG_FILES`.
pub fn drag_paths(paths: &[String]) -> Result<Vec<PathBuf>, String> {
    if paths.is_empty() || paths.len() > MAX_DRAG_FILES {
        return Err("no files to drag".to_owned());
    }
    paths.iter().map(|p| resolve_local_path(p, true)).collect()
}

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::{OnceCell, RefCell};

    use objc2::rc::{Allocated, Retained, Weak};
    use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{define_class, msg_send, ClassType, MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{
        NSApplication, NSDragOperation, NSDraggingContext, NSDraggingItem, NSDraggingSession, NSDraggingSource, NSEvent, NSEventModifierFlags, NSEventType, NSView, NSWindow, NSWorkspace,
    };
    use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString, NSURL};

    /// Copy only, and only out of Pill: a drop never moves or deletes the original, and one back on Pill's own window (a
    /// composer, an editor) is refused rather than attached again, as GTK's `OTHER_APP` target refuses it on Linux.
    fn operation_for(context: NSDraggingContext) -> NSDragOperation {
        if context == NSDraggingContext::OutsideApplication {
            NSDragOperation::Copy
        } else {
            NSDragOperation::None
        }
    }

    define_class!(
        // SAFETY: NSObject has no subclassing requirements, and this class does not implement `Drop`.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "PillFileDragSource"]
        struct DragSource;

        unsafe impl NSObjectProtocol for DragSource {}

        unsafe impl NSDraggingSource for DragSource {
            #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
            fn source_operation_mask(&self, _session: &NSDraggingSession, context: NSDraggingContext) -> NSDragOperation {
                operation_for(context)
            }

            /// The drag is over: the web view gets back the mouse-up the system's drag took from it, so WebKit is never
            /// left with its button down (the page swallows the click that mouse-up would make, `desktopNative.ts`).
            #[unsafe(method(draggingSession:endedAtPoint:operation:))]
            fn ended(&self, _session: &NSDraggingSession, screen_point: NSPoint, _operation: NSDragOperation) {
                release_view(screen_point);
            }
        }
    );

    impl DragSource {
        fn new(mtm: MainThreadMarker) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(());
            // SAFETY: NSObject's init, on a freshly allocated object.
            unsafe { msg_send![super(this), init] }
        }
    }

    thread_local! {
        /// One source for every drag, kept for the app's life (a session holds it only weakly).
        static SOURCE: OnceCell<Retained<DragSource>> = const { OnceCell::new() };
        /// The web view the drag on its way started from, to give its mouse-up back to.
        static VIEW: RefCell<Option<Weak<NSView>>> = const { RefCell::new(None) };
    }

    /// A mouse event of `kind` at `at` (the window's coordinates), as the window would have sent it.
    fn mouse_event(mtm: MainThreadMarker, kind: NSEventType, at: NSPoint, window: &NSWindow) -> Option<Retained<NSEvent>> {
        let time = NSApplication::sharedApplication(mtm).currentEvent().map(|e| e.timestamp()).unwrap_or(0.0);
        let pressure = if kind == NSEventType::LeftMouseUp { 0.0 } else { 1.0 };
        NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(kind, at, NSEventModifierFlags::empty(), time, window.windowNumber(), None, 0, 1, pressure)
    }

    /// The event a drag starts from: the current one when it is the main button's press or drag; else, the button still
    /// held (the IPC woke the main thread with an event of its own), a drag event made where the mouse is now.
    fn drag_event(mtm: MainThreadMarker, view: &NSView) -> Option<Retained<NSEvent>> {
        if let Some(event) = NSApplication::sharedApplication(mtm).currentEvent() {
            let kind = event.r#type();
            if kind == NSEventType::LeftMouseDragged || kind == NSEventType::LeftMouseDown {
                return Some(event);
            }
        }
        if NSEvent::pressedMouseButtons() & 1 == 0 {
            return None;
        }
        let window = view.window()?;
        mouse_event(mtm, NSEventType::LeftMouseDragged, window.mouseLocationOutsideOfEventStream(), &window)
    }

    /// Gives the web view the drag started from its mouse-up, where the drag ended.
    fn release_view(screen_point: NSPoint) {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let Some(view) = VIEW.with(|v| v.borrow_mut().take()).and_then(|w| w.load()) else { return };
        let Some(window) = view.window() else { return };
        if let Some(up) = mouse_event(mtm, NSEventType::LeftMouseUp, window.convertPointFromScreen(screen_point), &window) {
            view.mouseUp(&up);
        }
    }

    /// Starts the system's drag of `files` from the web view, at the mouse, while its main button is still down.
    pub fn start(webview: *mut std::ffi::c_void, files: &[std::path::PathBuf]) -> Result<(), String> {
        let mtm = MainThreadMarker::new().ok_or_else(|| "try again".to_owned())?;
        if webview.is_null() {
            return Err("no window".to_owned());
        }
        // SAFETY: Tauri's `PlatformWebview::inner` on macOS is the window's live `WKWebView`, an `NSView`, read here
        // on the main thread inside `with_webview`.
        let view: &NSView = unsafe { &*(webview as *const NSView) };
        let event = drag_event(mtm, view).ok_or_else(|| "no drag in progress".to_owned())?;
        let at = view.convertPoint_fromView(event.locationInWindow(), None);
        let workspace = NSWorkspace::sharedWorkspace();
        let mut items: Vec<Retained<NSDraggingItem>> = Vec::with_capacity(files.len());
        for (i, file) in files.iter().enumerate() {
            let path = NSString::from_str(&file.to_string_lossy());
            let url = NSURL::fileURLWithPath(&path);
            // SAFETY: `alloc` on the class itself, then its designated initializer.
            let blank: Allocated<NSDraggingItem> = unsafe { msg_send![NSDraggingItem::class(), alloc] };
            let item = NSDraggingItem::initWithPasteboardWriter(blank, ProtocolObject::from_ref(&*url));
            let icon = workspace.iconForFile(&path);
            let offset = (i as f64) * 6.0;
            let frame = NSRect::new(NSPoint::new(at.x - 24.0 + offset, at.y - 24.0 + offset), NSSize::new(48.0, 48.0));
            let contents: &AnyObject = &icon;
            // SAFETY: an `NSImage` is what a dragging item's contents may be.
            unsafe { item.setDraggingFrame_contents(frame, Some(contents)) };
            items.push(item);
        }
        let items = NSArray::from_retained_slice(&items);
        VIEW.with(|v| *v.borrow_mut() = Some(Weak::new(view)));
        SOURCE.with(|cell| {
            let source = cell.get_or_init(|| DragSource::new(mtm));
            let _session = view.beginDraggingSessionWithItems_event_source(&items, &event, ProtocolObject::from_ref(&**source));
        });
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use gtk::gdk;
    use gtk::glib;
    use gtk::glib::translate::{ToGlibPtr, ToGlibPtrMut};
    use gtk::prelude::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// Starts GTK's drag of `uris` from the web view, copy only, its handlers answering that drag alone and let go when
    /// it ends; then the web view gets back the button release GTK's drag took from it.
    pub fn start(widget: gtk::Widget, uris: Vec<String>) -> Result<(), String> {
        let targets = gtk::TargetList::new(&[gtk::TargetEntry::new("text/uri-list", gtk::TargetFlags::OTHER_APP, 0)]);
        let ours: Rc<RefCell<Option<gdk::DragContext>>> = Rc::new(RefCell::new(None));
        let handlers: Rc<RefCell<Vec<glib::SignalHandlerId>>> = Rc::new(RefCell::new(Vec::new()));
        let mine = ours.clone();
        let get = widget.connect_drag_data_get(move |w, ctx, data, _info, _time| {
            // Another drag (the web view's own): not ours to answer.
            if mine.borrow().as_ref() != Some(ctx) {
                return;
            }
            let refs: Vec<&str> = uris.iter().map(String::as_str).collect();
            data.set_uris(&refs);
            // The web view's own handler would put its own (empty) drag data over the files.
            w.stop_signal_emission_by_name("drag-data-get");
        });
        handlers.borrow_mut().push(get);
        let mine = ours.clone();
        let done = handlers.clone();
        let end = widget.connect_drag_end(move |w, ctx| {
            if mine.borrow().as_ref() != Some(ctx) {
                return;
            }
            for id in done.borrow_mut().drain(..) {
                w.disconnect(id);
            }
            mine.borrow_mut().take();
            release(w);
        });
        handlers.borrow_mut().push(end);
        match widget.drag_begin_with_coordinates(&targets, gdk::DragAction::COPY, 1, None, -1, -1) {
            Some(ctx) => {
                *ours.borrow_mut() = Some(ctx);
                Ok(())
            }
            None => {
                for id in handlers.borrow_mut().drain(..) {
                    widget.disconnect(id);
                }
                Err("no drag in progress".to_owned())
            }
        }
    }

    /// The main button's release, where the pointer is now, sent to the web view, so WebKit is never left with its
    /// button down (the page swallows the click that release would make, `desktopNative.ts`).
    fn release(widget: &gtk::Widget) {
        let Some(window) = widget.window() else { return };
        let Some(device) = window.display().default_seat().and_then(|seat| seat.pointer()) else { return };
        let (_, x, y, _) = window.device_position_double(&device);
        let mut event = gdk::Event::new(gdk::EventType::ButtonRelease);
        event.set_device(Some(&device));
        // SAFETY: a button event gdk just made, written through its own struct; the window reference given here is the
        // event's, let go with it.
        unsafe {
            let any: *mut gdk::ffi::GdkEvent = event.to_glib_none_mut().0;
            let raw = any.cast::<gdk::ffi::GdkEventButton>();
            (*raw).window = window.to_glib_full();
            (*raw).send_event = 1;
            (*raw).time = gtk::current_event_time();
            (*raw).x = x;
            (*raw).y = y;
            (*raw).button = 1;
            (*raw).state = gdk::ffi::GDK_BUTTON1_MASK;
        }
        let _ = widget.event(&event);
    }
}

#[cfg(target_os = "macos")]
fn start_drag(webview: tauri::webview::PlatformWebview, files: &[PathBuf]) -> Result<(), String> {
    mac::start(webview.inner(), files)
}

#[cfg(target_os = "linux")]
fn start_drag(webview: tauri::webview::PlatformWebview, files: &[PathBuf]) -> Result<(), String> {
    use gtk::prelude::*;
    let widget: gtk::Widget = webview.inner().upcast();
    linux::start(widget, files.iter().map(|f| file_uri(f)).collect())
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn start_drag(_webview: tauri::webview::PlatformWebview, _files: &[PathBuf]) -> Result<(), String> {
    Err("dragging files out is not offered here".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::update::ThisProcess;
    #[cfg(windows)]
    use crate::win_os::needs_real_windows;

    /// [`host_env_of`] a process with these variables, that runs `exe`.
    #[cfg(unix)]
    fn env_of(vars: impl IntoIterator<Item = (std::ffi::OsString, std::ffi::OsString)>, exe: Option<&Path>) -> Env {
        host_env_of(&ThisProcess::of(vars, exe))
    }

    #[test]
    fn a_path_with_a_quote_or_a_line_break_is_never_quoted_onto_a_command_line() {
        assert!(safe_to_quote(Path::new(r"C:\Users\me\Downloads\report (final).pdf")));
        assert!(!safe_to_quote(Path::new("C:\\x\" /select,C:\\evil.exe")));
        assert!(!safe_to_quote(Path::new("a\rb")));
        assert!(!safe_to_quote(Path::new("a\nb")));
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-files-native-{tag}-{}-{}", std::process::id(), nonce().unwrap()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(dir).unwrap()
    }

    #[test]
    fn a_windows_path_never_names_a_files_other_stream() {
        for ok in [r"C:\Users\me\a.txt", r"c:/Users/me/a.txt", r"\\?\C:\Users\me\a.txt", r"\\server\share\a.txt", r"~\a.txt", r"\\?\UNC\server\share\a.txt"] {
            assert!(!names_a_stream(ok), "{ok}");
        }
        for bad in [
            r"C:\Users\me\a.txt:evil.exe",
            r"C:\Users\me\a.txt::$DATA",
            r"C:\Users\me\a.txt:Zone.Identifier",
            r"C:\Users\me:x\a.txt",
            r"\\?\C:\Users\me\a.txt:evil.exe",
            r"\\server\share\a.txt:evil.exe",
            r"~\a.txt:evil.exe",
            "C::x",
            "CC:x",
        ] {
            assert!(names_a_stream(bad), "{bad}");
        }
    }

    #[test]
    fn a_name_windows_would_shorten_is_not_opened() {
        assert!(keeps_its_name(r"C:\Users\me\a.exe.txt") && keeps_its_name(r"\\server\share\.config\a b.txt"));
        for bad in [r"C:\Users\me\a.exe.", r"C:\Users\me\a.exe ", r"C:\Users\me.\a.txt", r"C:\Users\me \a.txt", r"C:\Users\me\a.txt. ."] {
            assert!(!keeps_its_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_staged_file_is_never_opened() {
        let dir = scratch("refuse-staged");
        let root = dir.join("stage");
        let mine = dir.join("report.pdf");
        std::fs::write(&mine, b"%PDF").unwrap();
        // No staging folder yet: nothing is staged.
        assert!(refuse_staged(&mine, &root).is_ok());
        std::fs::create_dir_all(&root).unwrap();
        let staged = stage(&StageRequest { filename: "report.pdf".to_owned(), stream_url: None, bytes_b64: Some("JVBERg==".to_owned()) }, 7420, &root).unwrap();
        // By its own path, through `..`, and (Unix) through a link, the folder's or the file's: as the command resolves each.
        let refused = |path: &Path| refuse_staged(&resolve_local_path(path.to_str().unwrap(), true).unwrap(), &root);
        assert_eq!(refused(Path::new(&staged.path)).unwrap_err(), "that path is not allowed");
        let nonce = Path::new(&staged.path).parent().unwrap().file_name().unwrap();
        assert!(refused(&root.join("..").join("stage").join(nonce).join("report.pdf")).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&staged.path, dir.join("link.pdf")).unwrap();
            assert!(refused(&dir.join("link.pdf")).is_err());
            // The root named through a link is still the root.
            std::os::unix::fs::symlink(&root, dir.join("stage-link")).unwrap();
            assert!(refuse_staged(&resolve_local_path(&staged.path, true).unwrap(), &dir.join("stage-link")).is_err());
        }
        // Under another real name of the same folder, which no resolving takes back to the root's own: here a way there
        // left unresolved, as `/System/Volumes/Data/…` stays on macOS (Windows: `C:\…` beside `\\?\C:\…`).
        #[cfg(unix)]
        std::fs::create_dir_all(dir.join("other")).unwrap();
        let others = [
            #[cfg(windows)]
            PathBuf::from(explorer_path(std::fs::canonicalize(&root).unwrap().to_str().unwrap()).into_owned()),
            #[cfg(unix)]
            dir.join("other").join("..").join("stage"),
            #[cfg(unix)]
            dir.join("stage-link"),
            #[cfg(target_os = "macos")]
            Path::new("/System/Volumes/Data").join(std::fs::canonicalize(&root).unwrap().strip_prefix("/").unwrap()),
        ];
        for other in others {
            let file = other.join(nonce).join("report.pdf");
            assert!(file.is_file() && !file.starts_with(std::fs::canonicalize(&root).unwrap()), "{}", file.display());
            assert_eq!(folder_id(&other).unwrap(), folder_id(&root).unwrap(), "{}", other.display());
            assert_eq!(refuse_staged(&file, &root).unwrap_err(), "that path is not allowed", "{}", file.display());
        }
        #[cfg(target_os = "macos")]
        assert!(refused(&Path::new("/System/Volumes/Data").join(Path::new(&staged.path).strip_prefix("/").unwrap())).is_err());
        // A folder over the file that cannot be told, or a root that cannot (a file where a folder on the way should be).
        assert!(refuse_staged(&dir.join("gone").join("a.txt"), &root).is_err());
        #[cfg(unix)]
        assert!(refuse_staged(&mine, &mine.join("stage")).is_err());
        // The staging folder itself, and one file's own folder in it: folders, which asking to open would show.
        for folder in [root.clone(), root.join(nonce)] {
            let real = resolve_local_path(folder.to_str().unwrap(), false).unwrap();
            assert_eq!(refuse_staged(&real, &root).unwrap_err(), "that path is not allowed", "{}", folder.display());
        }
        // Beside it, or a folder whose name only starts the same: the person's own.
        assert!(refused(&mine).is_ok());
        std::fs::create_dir_all(dir.join("stage-2")).unwrap();
        std::fs::write(dir.join("stage-2/a.txt"), b"x").unwrap();
        assert!(refused(&dir.join("stage-2/a.txt")).is_ok());
        // It may still be dragged, as it is for.
        assert_eq!(drag_paths(std::slice::from_ref(&staged.path)).unwrap().len(), 1);
        // The command asks before it opens anything, of the folder `stage_drag` writes to.
        let src = include_str!("files_native.rs");
        let command = &src[src.find("pub async fn pill_files_open_default(").unwrap()..];
        // That function alone: past its end, this test's own words would be found.
        let command = &command[..command.find("\n}").unwrap()];
        let at = |what: &str| command.find(what).expect(what);
        assert!(at("refuse_staged(&file, &stage_root_path())?;") < at("open_or_reveal(&file, THIS_SYSTEM, open_default, reveal)"));
        assert_eq!(stage_root().unwrap(), stage_root_path());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn windows_marks_a_file_as_from_the_internet() {
        assert_eq!((ZONE_STREAM, ZONE_INTERNET), (":Zone.Identifier", "[ZoneTransfer]\r\nZoneId=3\r\n"));
    }

    #[cfg(windows)]
    #[test]
    fn a_staged_file_has_the_mark_of_the_web_and_one_there_is_kept() {
        let dir = scratch("motw");
        let staged = stage(&StageRequest { filename: "report.docm".to_owned(), stream_url: None, bytes_b64: Some("eA==".to_owned()) }, 7420, &dir).unwrap();
        let mark = format!("{}{ZONE_STREAM}", staged.path);
        assert_eq!(std::fs::read_to_string(&mark).unwrap(), ZONE_INTERNET);
        assert_eq!(std::fs::read(&staged.path).unwrap(), b"x", "the file itself is as it was");
        std::fs::write(&mark, "[ZoneTransfer]\r\nZoneId=4\r\n").unwrap();
        quarantine(Path::new(&staged.path));
        assert!(std::fs::read_to_string(&mark).unwrap().contains("ZoneId=4"));
        // And the mark's own path, or any other stream's, is no path to open.
        assert_eq!(resolve_local_path(&mark, true).unwrap_err(), "that path is not allowed");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_path_is_absolute_real_and_never_an_address() {
        let dir = scratch("paths");
        let file = dir.join("report one.pdf");
        std::fs::write(&file, b"%PDF").unwrap();
        assert_eq!(resolve_local_path(file.to_str().unwrap(), true).unwrap(), file);
        assert_eq!(resolve_local_path(dir.to_str().unwrap(), false).unwrap(), dir, "a folder may be shown");
        assert_eq!(resolve_local_path(dir.to_str().unwrap(), true).unwrap_err(), "that is not a regular file", "never opened");
        // Through a `..` that resolves: the real path.
        // (From the path as typed: Windows reads a verbatim `\\?\` path,
        // which `canonicalize` gives, as it is, with no `..` or `/`.)
        let typed = explorer_path(&dir.to_string_lossy()).into_owned();
        let sep = std::path::MAIN_SEPARATOR;
        let around = format!("{typed}{sep}..{sep}{}{sep}report one.pdf", dir.file_name().unwrap().to_str().unwrap());
        assert_eq!(resolve_local_path(&around, true).unwrap(), file);
        for bad in ["", "report.pdf", "./report.pdf", "../etc/passwd", "file:///etc/passwd", "http://127.0.0.1/x", "smb://host/share", "javascript:alert(1)"] {
            assert!(resolve_local_path(bad, false).is_err(), "{bad:?}");
        }
        assert_eq!(resolve_local_path(&format!("{}\u{0}x", file.display()), false).unwrap_err(), "that path is not allowed");
        assert_eq!(resolve_local_path(&format!("{}\nx", file.display()), false).unwrap_err(), "that path is not allowed");
        assert_eq!(resolve_local_path(&format!("/{}", "a".repeat(5000)), false).unwrap_err(), "that path is too long");
        assert_eq!(resolve_local_path(&dir.join("gone.txt").to_string_lossy(), false).unwrap_err(), "that path does not exist");
        assert!(!looks_like_url("C:\\Users\\me\\a.txt"), "a drive letter is a path");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A link is named by one path and handed on as another: that one may hold no control character either.
    #[cfg(unix)]
    #[test]
    fn a_link_to_a_path_with_a_control_character_is_refused() {
        let dir = scratch("control");
        let link = dir.join("link.txt");
        let point = |to: &Path| {
            let _ = std::fs::remove_file(&link);
            std::os::unix::fs::symlink(to, &link).unwrap();
            resolve_local_path(link.to_str().unwrap(), false)
        };
        for name in ["line\nbreak.txt", "carriage\rreturn.txt", "escape\u{1b}[2J.txt"] {
            let file = put(&dir, name, b"hello", 0o644);
            assert_eq!(point(&file).unwrap_err(), "that path is not allowed", "{name:?}");
            // In a folder on the way there, not only in the file's own name.
            let folder = dir.join(format!("in {name}"));
            std::fs::create_dir(&folder).unwrap();
            assert_eq!(point(&put(&folder, "a.txt", b"hello", 0o644)).unwrap_err(), "that path is not allowed", "in {name:?}");
        }
        let plain = put(&dir, "plain name é.txt", b"hello", 0o644);
        assert_eq!(point(&plain).unwrap().file_name(), plain.file_name());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn home_is_expanded_and_only_regular_files_open() {
        let home = home_dir().unwrap();
        assert_eq!(resolve_local_path("~", false).unwrap(), std::fs::canonicalize(&home).unwrap());
        assert!(resolve_local_path("~", true).is_err());
        assert!(resolve_local_path("~nobody/x", false).is_err(), "another user's home is never guessed");
        let dir = scratch("kinds");
        let fifo = dir.join("pipe");
        let made = std::process::Command::new("mkfifo").arg(&fifo).status().is_ok_and(|s| s.success());
        if made {
            assert_eq!(resolve_local_path(fifo.to_str().unwrap(), true).unwrap_err(), "that is not a regular file");
        }
        let bundle = dir.join("Thing.app");
        std::fs::create_dir(&bundle).unwrap();
        assert!(resolve_local_path(bundle.to_str().unwrap(), true).is_err(), "an app bundle is a folder");
        assert!(resolve_local_path("/dev/null", true).is_err(), "a device");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A file of `name` holding `bytes`, marked with `mode` where there are modes.
    fn put(dir: &Path, name: &str, bytes: &[u8], mode: u32) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, bytes).unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&p, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
        let _ = mode;
        p
    }

    /// A Linux whose every answer is `types`.
    fn all_say(types: &[Option<&str>]) -> impl Fn(&Path) -> Vec<Option<String>> {
        let types: Vec<_> = types.iter().map(|kind| kind.map(str::to_owned)).collect();
        move |_| types.clone()
    }

    /// Whether the system this runs on is one that picks by type.
    const LINUX: bool = matches!(THIS_SYSTEM, Picks::ByType(_));

    /// What asking to open `file` answers by this app's own rules: on Linux the system's part is a yes, whatever is
    /// installed here. The tests of that part ask it themselves.
    fn asked(file: &Path) -> Result<Outcome, String> {
        if LINUX { asked_of(file, Picks::ByType(&all_say(&[Some("text/plain")]))) } else { asked_of(file, Picks::ByName) }
    }

    /// What asking to open `file` answers, having checked it was handed to that one launcher, once, and to no other.
    fn asked_of(file: &Path, picks: Picks) -> Result<Outcome, String> {
        let calls = std::cell::RefCell::new(Vec::new());
        let said = open_or_reveal(
            file,
            picks,
            |p| {
                calls.borrow_mut().push((Outcome::Opened, p.to_owned()));
                Ok(())
            },
            |p| {
                calls.borrow_mut().push((Outcome::Revealed, p.to_owned()));
                Ok(())
            },
        );
        let want: Vec<_> = said.iter().map(|&outcome| (outcome, file.to_owned())).collect();
        assert_eq!(calls.into_inner(), want, "{}", file.display());
        said
    }

    #[test]
    fn a_file_of_a_safe_ending_opens() {
        let dir = scratch("safe");
        for ending in DOCUMENT_ENDINGS.iter().chain(PLAIN_ENDINGS) {
            let want = if cfg!(windows) && *ending == "key" { Outcome::Revealed } else { Outcome::Opened };
            assert_eq!(asked(&put(&dir, &format!("a file.{ending}"), b"hello", 0o644)), Ok(want), "{ending}");
        }
        // Every kind the policy names, by name: a list cut short fails here.
        for name in [
            "a.pdf", "a.txt", "a.md", "a.csv", "a.json", "a.yaml", "a.yml", "a.toml", "a.xml", "a.html", "a.png", "a.jpg", "a.jpeg", "a.gif", "a.webp", "a.svg", "a.heic", "a.mp3", "a.wav", "a.m4a", "a.mp4", "a.mov", "a.webm", "a.docx", "a.xlsx", "a.pptx", "a.odt", "a.ods", "a.odp", "a.rtf", "a.zip", "a.tar", "a.gz", "a.tar.gz", "a.rs", "a.ts",
            "a.tsx", "a.go", "a.c", "a.h", "a.swift", "a.java", "a.css", "a.sql", "a.ini", "a.log", "REPORT.PDF", "Photo.JpEg", "run.sh.txt",
        ] {
            assert_eq!(asked(&put(&dir, name, b"", 0o644)), Ok(Outcome::Opened), "{name}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_of_any_other_ending_is_only_shown() {
        let dir = scratch("other");
        let names = [
            // Programs, and what starts one.
            "a.exe", "a.com", "a.scr", "a.cpl", "a.dll", "a.bin", "a.run", "a.appimage", "a.elf", "a.so", "a.dylib", "a.jar", "a.jnlp", "a.lnk", "a.url", "a.webloc", "a.inetloc", "a.fileloc", "a.desktop", "a.pif", "a.gadget", "a.application", "a.appref-ms", "a.settingcontent-ms", "a.library-ms", "a.search-ms", "a.scf",
            // Scripts.
            "a.sh", "a.bash", "a.zsh", "a.fish", "a.csh", "a.ksh", "a.command", "a.tool", "a.terminal", "a.bat", "a.cmd", "a.ps1", "a.psm1", "a.vbs", "a.vbe", "a.js", "a.jse", "a.mjs", "a.cjs", "a.jsx", "a.wsf", "a.wsh", "a.hta", "a.sct", "a.py", "a.pyw", "a.pyc", "a.pyz", "a.rb", "a.pl", "a.php", "a.lua", "a.tcl", "a.hs", "a.m", "nb.ipynb", "a.ahk", "a.scpt",
            "a.applescript", "a.workflow", "a.shortcut", "a.ps", "a.eps",
            // Installers and packages.
            "a.pkg", "a.mpkg", "a.msi", "a.msp", "a.msix", "a.msixbundle", "a.appx", "a.appinstaller", "a.deb", "a.rpm", "a.apk", "a.ipa", "a.flatpakref", "a.snap", "a.xip", "a.crx", "a.xpi", "a.vsix",
            // Disk images.
            "a.dmg", "a.iso", "a.img", "a.vhd", "a.vhdx", "a.sparseimage", "a.toast",
            // Settings the system takes in, and help files that run.
            "a.mobileconfig", "a.mobileprovision", "a.prefpane", "a.reg", "a.inf", "a.rdp", "a.chm", "a.hlp", "a.sln", "a.csproj", "a.gradle",
            // Office files with macros, and the old ones that never say.
            "a.docm", "a.dotm", "a.xlsm", "a.xltm", "a.xlam", "a.xlsb", "a.pptm", "a.potm", "a.ppsm", "a.ppam", "a.doc", "a.xls", "a.ppt", "a.xll", "a.iqy", "a.slk", "a.one",
            // No ending, one nobody knows, and a safe one that is not the last.
            "plain-name", ".bashrc", ".txt", "a.xyz", "report.pdf.exe", "photo.jpg.command", "SETUP.EXE", "Setup.Pkg", "page.html.sh", "notes.txt~", "a.pdf_", "a.\u{ff50}df", "a\u{202e}fdp.exe",
        ];
        for name in names {
            assert_eq!(asked(&put(&dir, name, b"hello", 0o644)), Ok(Outcome::Revealed), "{name}");
        }
        // An app is a folder on macOS, and a folder has nothing to open it with but its file manager.
        for name in ["Thing.app", "Folder", "Folder.pdf"] {
            std::fs::create_dir(dir.join(name)).unwrap();
            assert_eq!(asked(&dir.join(name)), Ok(Outcome::Revealed), "{name}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An ending that joins the lists is written as it is looked up, once, and is none that something runs.
    #[test]
    fn the_safe_endings_are_lower_case_named_once_and_none_that_runs() {
        let mut all: Vec<&str> = DOCUMENT_ENDINGS.iter().chain(PLAIN_ENDINGS).copied().collect();
        assert!(all.iter().all(|e| !e.is_empty() && e.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())));
        let named = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), named, "an ending is named twice");
        assert!(COMPRESSED_ENDINGS.iter().all(|e| all.contains(e)));
        let runs = [
            // Scripts and source that a usual install runs.
            "m", "ipynb", "py", "pyw", "pyc", "pyz", "js", "mjs", "cjs", "jsx", "jse", "rb", "pl", "php", "lua", "tcl", "hs", "sh", "bash", "zsh", "fish", "csh", "ksh", "command", "tool", "terminal", "bat", "cmd", "ps1", "psm1", "vbs", "vbe", "wsf", "wsh", "hta", "sct", "ahk", "scpt", "applescript", "workflow", "shortcut", "ps", "eps",
            // Programs, launchers, packages and disk images.
            "exe", "com", "scr", "cpl", "dll", "msc", "bin", "run", "appimage", "jar", "jnlp", "lnk", "url", "webloc", "inetloc", "fileloc", "desktop", "pif", "app", "pkg", "mpkg", "msi", "msix", "appx", "appinstaller", "deb", "rpm", "apk", "ipa", "flatpakref", "snap", "xip", "crx", "xpi", "vsix", "dmg", "iso", "img", "vhd", "vhdx", "sparseimage",
            // Settings the system takes in, project files that build, and Office files that hold macros or may.
            "reg", "inf", "rdp", "chm", "hlp", "mobileconfig", "prefpane", "sln", "csproj", "gradle", "doc", "dot", "docm", "dotm", "xls", "xlt", "xlsb", "xlsm", "xltm", "xlam", "xll", "iqy", "slk", "ppt", "pot", "pps", "pptm", "potm", "ppsm", "ppam", "one",
        ];
        for ending in runs {
            assert!(!all.contains(&ending), "{ending} runs, and is on a list");
        }
    }

    /// Keynote's on a Mac, a registry file on Windows.
    #[test]
    fn a_key_file_opens_anywhere_but_on_windows() {
        for name in ["talk.key", "TALK.KEY", "talk.key.gz"] {
            assert!(opens_by_name(Path::new(name), false).is_some(), "{name}");
            assert_eq!(opens_by_name(Path::new(name), true), None, "{name}");
        }
        assert_eq!((opens_by_name(Path::new("a.pdf"), true), opens_by_name(Path::new("a.rs"), true)), (Some(true), Some(false)));
        let dir = scratch("key");
        let want = if cfg!(windows) { Outcome::Revealed } else { Outcome::Opened };
        assert_eq!(asked(&put(&dir, "talk.key", b"PK\x03\x04", 0o644)), Ok(want));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_compressed_file_is_what_it_holds() {
        let dir = scratch("compressed");
        for name in ["a.tar.gz", "a.tar.bz2", "a.tar.xz", "a.tar.zst", "a.gz", "a.bz2", "a.xz", "a.zst", "a.txt.gz", "a.log.gz", "a.csv.gz", "A.LOG.GZ", "my.data.json.zst", "a.tar.gz.xz"] {
            assert_eq!(asked(&put(&dir, name, b"hello", 0o644)), Ok(Outcome::Opened), "{name}");
        }
        for name in ["a.ps.gz", "a.eps.gz", "a.img.xz", "a.iso.gz", "a.dmg.gz", "a.sh.gz", "a.doc.bz2", "a.exe.zst", "a.xyz.gz", "A.PS.GZ", ".ps.gz", "a.ps.gz.gz", "a.ps .gz", "a..gz"] {
            assert_eq!(asked(&put(&dir, name, b"hello", 0o644)), Ok(Outcome::Revealed), "{name}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_program_by_its_first_bytes_is_only_shown_whatever_its_name() {
        let dir = scratch("compiled");
        // Windows' own, made to have no zero byte in all that is looked at: its header offset, 0x01010101, is in the file.
        let mut no_zero = vec![b'x'; HEAD_BYTES as usize];
        no_zero[..2].copy_from_slice(b"MZ");
        no_zero[0x3c..0x40].copy_from_slice(&[1; 4]);
        assert!(is_windows_program(&no_zero, 0x0101_0102) && !is_windows_program(&no_zero, 0x0101_0101));
        // Its first zero byte past the 64 that were once looked at.
        let mut late_zero = no_zero.clone();
        late_zero[4000] = 0;
        let programs: [(&str, &[u8]); 12] = [
            ("elf.pdf", b"\x7fELF\x02"),
            ("macho64.html", b"\xcf\xfa\xed\xfe\x07"),
            ("macho32.txt", b"\xce\xfa\xed\xfe\x07"),
            ("macho-be.txt", b"\xfe\xed\xfa\xcf\x01"),
            ("fat.png", b"\xca\xfe\xba\xbe\x00"),
            ("fat64.png", b"\xca\xfe\xba\xbf\x00"),
            ("fat-swapped.zip", b"\xbe\xba\xfe\xca\x00"),
            ("windows.txt", b"MZ\x90\x00\x03\x00\x00\x00"),
            ("windows.docx", b"MZ\x90\x00\x03\x00\x00\x00"),
            ("windows-late.txt", &late_zero),
            ("fat64-swapped.zip", b"\xbf\xba\xfe\xca\x00"),
            ("wasm.txt", b"\0asm\x01\0\0\0"),
        ];
        for (name, bytes) in programs {
            for mode in [0o644, 0o755] {
                assert_eq!(asked(&put(&dir, name, bytes, mode)), Ok(Outcome::Revealed), "{name} {mode:o}");
            }
        }
        // Text that only starts with the same letters is text.
        let countries = "MZ,Mozambique\n".repeat(400);
        for (name, bytes) in [("codes.csv", &b"MZ,Mozambique\n"[..]), ("many-codes.csv", countries.as_bytes()), ("elf.txt", b"ELF"), ("short.txt", b"\x7fEL")] {
            assert_eq!(asked(&put(&dir, name, bytes, 0o644)), Ok(Outcome::Opened), "{name}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Linux types many a listed ending by its content, and Office looks at a file's own too.
    #[test]
    fn a_file_that_is_something_else_by_its_content_is_only_shown() {
        let dir = scratch("content");
        let wide = |text: &str, bytes: fn(u16) -> [u8; 2]| "\u{feff}".encode_utf16().chain(text.encode_utf16()).flat_map(bytes).collect::<Vec<u8>>();
        let mso = r#"<?xml version="1.0"?><?mso-application progid="Excel.Sheet"?><Workbook/>"#;
        let (little, big) = (wide(mso, u16::to_le_bytes), wide(mso, u16::to_be_bytes));
        let last = format!("{}<?mso-application", " ".repeat(HEAD_BYTES as usize - "<?mso-application".len()));
        let late = |before: usize, header: &str| format!("#{}\n{header}\nType=Link\n", "x".repeat(before - 2)).into_bytes();
        let (desktop_last, indented) = (late(32, "[Desktop Entry]"), format!("{}[Desktop Entry]\n", " ".repeat(40)));
        let (ref_last, repo_last) = (late(256, "[Flatpak Ref]"), late(256, "[Flatpak Repo]"));
        let shown: [(&str, &[u8]); 43] = [
            ("deb.conf", b"!<arch>\ndebian-binary   "),
            ("rpm.env", b"\xed\xab\xee\xdb\x03\x00"),
            ("script.log", b"#!/bin/sh\n"),
            ("script.html", b"#!/usr/bin/env python3\n"),
            ("launcher.md", b"[Desktop Entry]\nType=Application\nExec=true\n"),
            ("launcher-bom.log", b"\xef\xbb\xbf[Desktop Entry]\n"),
            ("launcher-blank.txt", b" \t\r\n\n[Desktop Entry]\n"),
            ("launcher-both.txt", b"\xef\xbb\xbf\r\n [Desktop Entry]\n"),
            ("flatpak.conf", b"[Flatpak Ref]\nName=x\n"),
            ("flatpak-both.conf", b"\xef\xbb\xbf\n[Flatpak Ref]\n"),
            ("postscript.text", b"%!PS-Adobe-3.0\n"),
            ("old-word.rtf", b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1\0\0"),
            ("old-word.docx", b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1\0\0"),
            ("alias.pdf", b"book\0\0\0\0mark\0\0\0\0\x38\0\0\0"),
            ("alias.tfvars", b"book\0\0\0\0mark\0\0\0\0"),
            ("excel.xml", mso.as_bytes()),
            ("excel-loud.xml", b"<?xml version='1.0'?>\n<?MSO-Application progid='Word.Document'?>"),
            ("excel-le.xml", &little),
            ("excel-be.xml", &big),
            ("excel-last.xml", last.as_bytes()),
            ("style.xml", b"<?xml version='1.0'?><!-- x --><?xml-stylesheet type='text/xsl' href='x.xsl'?>"),
            ("style-loud.xml", b"<?XML-STYLESHEET href='x.xsl'?>"),
            ("wasm.toml", b"\0asm\x01\0\0\0"),
            ("elf.lock", b"\x7fELF\x02"),
            // A launcher's header under a comment, as far in as Linux looks for it, or further behind blank space.
            ("late-link.conf", b"# x\n[Desktop Entry]\nType=Link\nURL=file:///tmp/a.m\n"),
            ("late-link-bom.conf", b"\xef\xbb\xbf# x\n[Desktop Entry]\nType=Link\n"),
            ("last-link.conf", &desktop_last),
            ("indented-link.conf", indented.as_bytes()),
            ("kde.conf", b"[KDE Desktop Entry]\nType=Link\n"),
            ("kde-both.conf", b"\xef\xbb\xbf\n[KDE Desktop Entry]\n"),
            ("action.ini", b"[Desktop Action open]\nExec=true\n"),
            ("config.txt", b"# Config File\n[x]\n"),
            ("kde-config.txt", b"# KDE Config File\n[x]\n"),
            ("flatpak-repo.conf", b"[Flatpak Repo]\nUrl=x\n"),
            ("flatpak-repo-both.conf", b"\xef\xbb\xbf\n[Flatpak Repo]\n"),
            ("flatpak-last.conf", &ref_last),
            ("flatpak-repo-last.conf", &repo_last),
            ("printer.conf", b"\x04%!PS-Adobe-3.0\n"),
            ("printer-short.txt", b"\x04%!\n"),
            // A script under blank lines, a byte order mark, both.
            ("blank-script.conf", b"\n#!/bin/sh\n"),
            ("blanks-script.txt", b"\n\n#!/bin/sh\n"),
            ("bom-script.txt", b"\xef\xbb\xbf#!/bin/sh\n"),
            ("both-script.txt", b"\xef\xbb\xbf \r\n\t#!/bin/sh\n"),
        ];
        let linux = all_say(&[Some("text/plain")]);
        for (name, bytes) in shown {
            for mode in [0o644, 0o755] {
                assert_eq!(asked_of(&put(&dir, name, bytes, mode), Picks::ByType(&linux)), Ok(Outcome::Revealed), "{name} {mode:o}");
            }
            // Launchers and sources of software are Linux's own; the rest is only shown on every system.
            let linux_alone = ["launcher", "flatpak", "late-link", "last-link", "indented-link", "kde", "action", "config"].iter().any(|kind| name.starts_with(kind));
            let elsewhere = if linux_alone { Outcome::Opened } else { Outcome::Revealed };
            assert_eq!(asked_of(&put(&dir, name, bytes, 0o644), Picks::ByName), Ok(elsewhere), "{name} elsewhere");
        }
        // Notes that only speak of one: Linux cannot be sure, and no other system has a reason to ask.
        for (name, bytes) in [("format.md", &b"# Config File Format\n\nOne setting a line.\n"[..]), ("kde.md", b"# KDE Config File notes\n"), ("launchers.md", b"# About [Desktop Entry]\n"), ("repo.md", b"# The [Flatpak Repo] header\n")] {
            let note = put(&dir, name, bytes, 0o644);
            assert_eq!(asked_of(&note, Picks::ByName), Ok(Outcome::Opened), "{name} elsewhere");
            assert_eq!(asked_of(&note, Picks::ByType(&linux)), Ok(Outcome::Revealed), "{name} on Linux");
        }
        // What is only like one of them, or speaks of one further on, is what its name says.
        let (desktop_past, ref_past, repo_past) = (late(33, "[Desktop Entry]"), late(257, "[Flatpak Ref]"), late(257, "[Flatpak Repo]"));
        let opened: [(&str, &[u8]); 18] = [
            ("plain.xml", b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<project><modelVersion>4.0.0</modelVersion></project>"),
            ("plain-bom.xml", b"\xef\xbb\xbf<?xml version='1.0'?><a/>"),
            ("mso.xml", b"<mso-application/>"),
            ("page.html", b"<!doctype html><title>x</title>"),
            ("drawing.svg", b"<?xml version='1.0'?><svg xmlns='http://www.w3.org/2000/svg'/>"),
            ("about.md", b"# Notes on launchers, `#!` lines and [Desktop Entry] files\n"),
            ("settings.ini", b"[Desktop]\nx=1\n"),
            ("paper.tex", b"%!TEX root = main.tex\n"),
            ("book.txt", b"bookmark"),
            ("report.pdf", b"%PDF-1.7\n"),
            ("doc.rtf", b"{\\rtf1 hello}"),
            ("new.docx", b"PK\x03\x04\x14\0"),
            ("empty.conf", b""),
            ("past.conf", &desktop_past),
            ("flatpak-past.conf", &ref_past),
            ("flatpak-repo-past.conf", &repo_past),
            ("kde-late.conf", b"# x\n[KDE Desktop Entry]\n"),
            ("config-other.conf", b"# Configuration\nx=1\n"),
        ];
        for (name, bytes) in opened {
            let file = put(&dir, name, bytes, 0o644);
            for picks in [Picks::ByType(&linux), Picks::ByName] {
                assert_eq!(asked_of(&file, picks), Ok(Outcome::Opened), "{name}");
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Linux types a file by its content when its ending has no type, and Octave runs what it takes for its own.
    #[test]
    fn a_file_linux_would_give_to_octave_is_only_shown_there() {
        assert!(CONTENT_TYPED_ENDINGS.windows(2).all(|two| two[0] < two[1]), "in order, each once");
        for ending in CONTENT_TYPED_ENDINGS {
            assert!(is_listed(ending, false), "{ending} is on no list");
        }
        let scripts: [&[u8]; 8] = [b"% settings\n", b"%", b"%!TEX", b"## header\n", b"function f()\n", b"function", b"\xef\xbb\xbf% settings\n", b"\xef\xbb\xbffunction f()\n"];
        let plain: [&[u8]; 6] = [b"# settings\n", b"#", b"func f() {}\n", b"x = 1 % 2\n", b"a ## b\n", b""];
        for ending in DOCUMENT_ENDINGS.iter().chain(PLAIN_ENDINGS) {
            let typed_by_content = CONTENT_TYPED_ENDINGS.contains(ending);
            for head in scripts {
                assert_eq!(content_may_run(head, head.len() as u64, ending, true), typed_by_content, "{ending} {head:?} on Linux");
                assert!(!content_may_run(head, head.len() as u64, ending, false), "{ending} {head:?} elsewhere");
            }
            for head in plain {
                assert!(!content_may_run(head, head.len() as u64, ending, true), "{ending} {head:?}");
            }
        }
        // The same of files, on the system this runs on.
        let dir = scratch("octave");
        let there = if LINUX { Outcome::Revealed } else { Outcome::Opened };
        let files: [(&str, &[u8], Outcome); 11] = [
            ("settings.conf", b"% settings\n", there),
            ("SETTINGS.CONF", b"% settings\n", there),
            ("service.env", b"function f()\n", there),
            ("app.ini", b"## header\n", there),
            ("paper.tex", b"% latex\n", Outcome::Opened),
            ("refs.bib", b"% refs\n", Outcome::Opened),
            ("doc.md", b"## heading\n", Outcome::Opened),
            ("values.yaml", b"## values\n", Outcome::Opened),
            ("main.ts", b"function f() {}\n", Outcome::Opened),
            ("control.conf", b"# settings\n", Outcome::Opened),
            ("report.pdf", b"%PDF-1.7\n", Outcome::Opened),
        ];
        for (name, bytes, want) in files {
            assert_eq!(asked(&put(&dir, name, bytes, 0o644)), Ok(want), "{name}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `#![…]` first in a Rust file is an attribute, not the line that names a script's interpreter.
    #[test]
    fn a_rust_file_may_start_with_an_attribute_and_not_as_a_script() {
        let dir = scratch("rust");
        let attribute = b"#![allow(dead_code)]\nfn main() {}\n";
        for name in ["lib.rs", "LIB.RS"] {
            assert_eq!(asked(&put(&dir, name, attribute, 0o644)), Ok(Outcome::Opened), "{name}");
        }
        #[cfg(unix)]
        assert_eq!(asked(&put(&dir, "marked.rs", attribute, 0o755)), Ok(Outcome::Revealed), "marked executable");
        let scripts: [(&str, &[u8]); 7] = [
            ("script.rs", b"#!/usr/bin/env rust-script\n"),
            ("spaced.rs", b"#! /usr/bin/env rust-script\n"),
            ("blank.rs", b"\n\n#!/usr/bin/env rust-script\n"),
            ("blank-attribute.rs", b"\n#![allow(dead_code)]\n"),
            ("notes.txt", b"#![allow]\n"),
            ("rs.conf", b"#![allow]\n"),
            ("lib.rs.txt", b"#![allow]\n"),
        ];
        for (name, bytes) in scripts {
            assert_eq!(asked(&put(&dir, name, bytes, 0o644)), Ok(Outcome::Revealed), "{name}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_files_finder_information_decides_only_by_what_chooses_an_app() {
        let info = |at: usize, bytes: &[u8]| {
            let mut info = [0u8; 32];
            info[at..at + bytes.len()].copy_from_slice(bytes);
            info
        };
        let flags = |flags: u16| info(8, &flags.to_be_bytes());
        for (what, info) in [("alias", flags(0x8000)), ("bundle", flags(0x2000)), ("stationery", flags(0x0800)), ("alias, coloured", flags(0x800c)), ("type", info(0, b"TEXT")), ("creator", info(4, b"ttxt")), ("one byte of a type", info(3, b"x"))] {
            assert!(finder_info_decides(&info), "{what}");
        }
        // Each label colour, a custom icon, both, and every other flag; a place in a window.
        for benign in [0, 0x0002, 0x0004, 0x0006, 0x0008, 0x000a, 0x000c, 0x000e, 0x0400, 0x040e, 0x57ff & !0x0800] {
            assert!(!finder_info_decides(&flags(benign)), "{benign:#06x}");
        }
        assert!(!finder_info_decides(&info(10, &[1; 22])));
        // Cut short, it says too little to go by.
        assert!(finder_info_decides(&[]) && finder_info_decides(&[0; 31]));
    }

    /// exFAT, FAT and some SMB shares mark every file executable.
    #[cfg(unix)]
    #[test]
    fn a_document_marked_executable_opens_and_anything_else_so_marked_is_only_shown() {
        let dir = scratch("exfat");
        let documents: [(&str, &[u8]); 7] = [
            ("index.html", b"<!doctype html><title>x</title>"),
            ("OLD.HTM", b"<html>"),
            ("report.pdf", b"%PDF-1.7"),
            ("shot.png", b"\x89PNG\r\n"),
            ("notes.md", b"# hi"),
            ("data.csv", b"a,b\n"),
            ("empty.txt", b""),
        ];
        for (name, bytes) in documents {
            assert_eq!(asked(&put(&dir, name, bytes, 0o777)), Ok(Outcome::Opened), "{name}");
        }
        // A script under a document's name is one however it is marked.
        for mode in [0o755, 0o644] {
            assert_eq!(asked(&put(&dir, "script.html", b"#!/bin/sh\n", mode)), Ok(Outcome::Revealed), "{mode:o}");
        }
        // Marked for any one of the three (owner, group, others) is marked.
        for mode in [0o744, 0o654, 0o645] {
            assert_eq!(asked(&put(&dir, "main.rs", b"hello", mode)), Ok(Outcome::Revealed), "{mode:o}");
        }
        for name in ["plain-name", "thing.xyz", "macro.docm", "tool.rb", "bundle.zip", "main.rs", "run.command"] {
            assert_eq!(asked(&put(&dir, name, b"hello", 0o777)), Ok(Outcome::Revealed), "{name}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn what_cannot_be_asked_is_neither_opened_nor_shown() {
        let dir = scratch("unasked");
        for name in ["gone.pdf", "gone.sh", "gone"] {
            assert_eq!(asked(&dir.join(name)), Err("that path does not exist".to_owned()), "{name}");
        }
        #[cfg(unix)]
        {
            assert_eq!(asked(Path::new("/dev/null")), Err("that is not a regular file".to_owned()), "a device");
            let pipe = dir.join("pipe.txt");
            if std::process::Command::new("mkfifo").arg(&pipe).status().is_ok_and(|s| s.success()) {
                assert_eq!(asked(&pipe), Err("that is not a regular file".to_owned()), "a pipe is never waited on");
            }
            // One that cannot be read is said to be that. (Root reads any file.)
            let locked = put(&dir, "locked.html", b"<html>", 0o000);
            if std::fs::File::open(&locked).is_err() {
                assert_eq!(asked(&locked), Err("permission denied".to_owned()));
            }
        }
        assert_eq!(unreadable(&std::io::ErrorKind::PermissionDenied.into()), "permission denied");
        assert_eq!(unreadable(&std::io::ErrorKind::InvalidData.into()), "that path cannot be read");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What is put where a file was after its path was made real: a link is not followed, and a pipe is not waited on.
    #[cfg(unix)]
    #[test]
    fn what_takes_a_files_place_is_refused_at_once() {
        let dir = scratch("swapped");
        let real = put(&dir, "real.pdf", b"%PDF", 0o644);
        for (name, to) in [("link.pdf", real.as_path()), ("link.sh", real.as_path()), ("gone.pdf", Path::new("gone")), ("folder.pdf", dir.as_path())] {
            let link = dir.join(name);
            std::os::unix::fs::symlink(to, &link).unwrap();
            assert_eq!(asked(&link), Err("that path cannot be read".to_owned()), "{name}");
            // As when it came after the first look: opening it fails.
            assert_eq!(outcome_of_content(&link, true, Picks::ByName), Err("that path cannot be read".to_owned()), "{name}");
        }
        assert_eq!(outcome_of_content(&dir, true, Picks::ByName), Ok(Outcome::Revealed), "a folder");
        let pipe = dir.join("pipe.txt");
        assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || tx.send([outcome_of(&pipe, THIS_SYSTEM), outcome_of_content(&pipe, true, THIS_SYSTEM)]));
        let said = rx.recv_timeout(Duration::from_secs(10)).expect("a pipe is waited on");
        assert_eq!(said, [Err("that is not a regular file".to_owned()), Err("that is not a regular file".to_owned())]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_page_is_told_which_it_was_and_a_launcher_that_failed_is_said() {
        assert_eq!(serde_json::to_string(&Outcome::Opened).unwrap(), r#"{"outcome":"opened"}"#);
        assert_eq!(serde_json::to_string(&Outcome::Revealed).unwrap(), r#"{"outcome":"revealed"}"#);
        let dir = scratch("said");
        let (doc, script) = (put(&dir, "a.pdf", b"%PDF", 0o644), put(&dir, "a.sh", b"x", 0o644));
        let no = |why: &'static str| move |_: &Path| Err(why.to_owned());
        assert_eq!(open_or_reveal(&doc, Picks::ByName, no("not opened"), no("not shown")), Err("not opened".to_owned()), "never shown instead");
        assert_eq!(open_or_reveal(&script, Picks::ByName, no("not opened"), no("not shown")), Err("not shown".to_owned()), "never opened instead");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Every listed ending is known to have a type by its name in Linux's database, in all of 2.0 to 2.4, or is one typed
    /// by content. A new ending fails here until it is looked up and joins one of the two.
    #[test]
    fn every_listed_ending_is_known_to_be_typed_by_name_or_by_content() {
        let by_name = [
            "3gp", "7z", "aac", "aif", "aiff", "avi", "avif", "bib", "bmp", "bz2", "c", "cc", "cpp", "cs", "css", "csv", "cxx", "diff", "docx", "epub", "flac", "geojson", "gif", "go", "gz", "h", "heic", "heif", "hh", "hpp", "htm", "html", "hxx", "ico", "java", "jpeg", "jpg", "json", "key", "kt", "log", "m4a", "m4b", "m4v", "markdown", "md", "mdx", "mid", "midi", "mkv", "mm", "mov", "mp3", "mp4", "mpeg", "mpg", "odp",
            "ods", "odt", "oga", "ogg", "ogv", "opus", "patch", "pdf", "png", "pptx", "psd", "rar", "rs", "rst", "rtf", "sass", "scala", "scss", "sql", "srt", "svg", "tar", "tbz2", "tex", "tgz", "tif", "tiff", "ts", "tsv", "txt", "txz", "vtt", "wav", "webm", "webp", "xhtml", "xlsx", "xml", "xz", "yaml", "yml", "zip", "zst",
        ];
        for ending in DOCUMENT_ENDINGS.iter().chain(PLAIN_ENDINGS) {
            assert_ne!(by_name.contains(ending), CONTENT_TYPED_ENDINGS.contains(ending), "{ending}: look it up in shared-mime-info; with no glob of its own there it joins CONTENT_TYPED_ENDINGS");
        }
        assert_eq!(by_name.len() + CONTENT_TYPED_ENDINGS.len(), DOCUMENT_ENDINGS.len() + PLAIN_ENDINGS.len(), "one that is on no list");
    }

    #[test]
    fn the_safe_types_are_in_order_named_once_and_none_that_runs() {
        assert!(SAFE_TYPES.windows(2).all(|two| two[0] < two[1]), "in order, each once");
        assert!(SAFE_TYPES.iter().all(|kind| kind.split_once('/').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty()) && !kind.bytes().any(|b| b.is_ascii_uppercase() || b.is_ascii_whitespace() || b == b';' || b == b'*')));
        let runs = [
            // Scripts, by every name the database and `file` have for them.
            "application/x-shellscript", "text/x-shellscript", "application/x-csh", "application/x-fishscript", "application/x-nuscript", "application/x-awk", "text/x-awk", "text/x-matlab", "text/x-octave", "text/x-python", "text/x-python3", "text/x-script.python", "application/x-perl", "text/x-perl", "application/x-ruby", "text/x-ruby", "application/x-php", "text/x-php", "text/x-lua",
            "text/x-tcl", "application/x-powershell", "text/x-msdos-batch", "application/x-bat", "application/javascript", "text/javascript", "text/vbscript", "text/x-makefile", "text/troff", "text/x-troff-mm", "application/x-troff-man", "application/postscript", "image/x-eps", "application/x-ipynb+json",
            // Launchers and links.
            "application/x-desktop", "application/x-nautilus-link", "application/x-mswinurl", "application/x-java-jnlp-file", "inode/symlink", "inode/directory", "text/x-dbus-service",
            // Programs, packages, disk images, and Office's old files.
            "application/x-executable", "application/x-pie-executable", "application/x-sharedlib", "application/vnd.appimage", "application/x-ms-dos-executable", "application/vnd.microsoft.portable-executable", "application/x-dosexec", "application/java-archive", "application/x-java-archive", "application/vnd.debian.binary-package", "application/x-deb", "application/x-rpm", "application/vnd.flatpak.ref",
            "application/vnd.flatpak.repo", "application/vnd.snap", "application/x-cd-image", "application/x-raw-disk-image", "application/x-genesis-32x-rom", "application/x-ole-storage", "application/msword", "application/vnd.ms-excel", "application/x-wine-extension-vbs",
            // Project files that say how to build.
            "text/x-cmake", "text/x-maven+xml", "text/x-meson",
            // What is not known.
            "application/octet-stream", "text", "",
        ];
        for kind in runs {
            assert!(!SAFE_TYPES.contains(&kind), "{kind}");
            assert!(!types_are_safe(&[Some("text/plain".to_owned()), Some(kind.to_owned())]), "{kind}");
        }
    }

    /// Each answer has to be a safe type, and there has to be one; what this app itself holds against a file still stands.
    #[test]
    fn where_the_type_picks_the_app_a_file_opens_only_if_every_answer_is_safe() {
        let dir = scratch("types");
        let env = put(&dir, "service.env", b"SHELL=/bin/bash\n", 0o644);
        let cases: [(&[Option<&str>], Outcome); 12] = [
            (&[Some("text/plain"), Some("text/plain")], Outcome::Opened),
            (&[Some("text/plain")], Outcome::Opened),
            (&[Some("text/csv"), Some("text/plain")], Outcome::Opened),
            (&[Some("application/x-shellscript"), Some("text/plain")], Outcome::Revealed),
            (&[Some("text/plain"), Some("application/x-shellscript")], Outcome::Revealed),
            (&[Some("application/x-shellscript"), Some("application/x-shellscript")], Outcome::Revealed),
            (&[Some("text/plain"), None], Outcome::Revealed),
            (&[None, Some("text/plain")], Outcome::Revealed),
            (&[None, None], Outcome::Revealed),
            (&[], Outcome::Revealed),
            (&[Some("application/x-a-package-added-this"), Some("text/plain")], Outcome::Revealed),
            (&[Some("application/octet-stream"), Some("text/plain")], Outcome::Revealed),
        ];
        for (types, want) in cases {
            assert_eq!(asked_of(&env, Picks::ByType(&all_say(types))), Ok(want), "{types:?}");
        }
        assert_eq!(asked_of(&env, Picks::ByName), Ok(Outcome::Opened), "no type picks its app elsewhere");
        // A safe type changes nothing for a file only shown before, and the system is not even asked.
        let never = |file: &Path| -> Vec<Option<String>> { panic!("asked about {}", file.display()) };
        let shown: [(&str, &[u8], u32); 5] = [("a.sh", b"x", 0o644), ("a.xyz", b"x", 0o644), ("elf.pdf", b"\x7fELF", 0o644), ("script.txt", b"#!/bin/sh\n", 0o644), ("octave.conf", b"% x\n", 0o644)];
        for (name, bytes, mode) in shown {
            assert_eq!(asked_of(&put(&dir, name, bytes, mode), Picks::ByType(&never)), Ok(Outcome::Revealed), "{name}");
        }
        #[cfg(unix)]
        assert_eq!(asked_of(&put(&dir, "marked.rs", b"x", 0o755), Picks::ByType(&never)), Ok(Outcome::Revealed), "marked executable");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The system is asked by path: what it said is of the file held open only if the path names that one still.
    #[cfg(unix)]
    #[test]
    fn a_file_that_changes_while_its_type_is_asked_is_only_shown() {
        let dir = scratch("changed");
        let plain = || vec![Some("text/plain".to_owned())];
        let other = put(&dir, "other.txt", b"hello", 0o644);
        type Change<'a> = (&'a str, &'a dyn Fn(&Path));
        let changes: [Change; 5] = [
            ("replaced by another of the same bytes", &|file| std::fs::rename(put(&dir, "new", b"hello", 0o644), file).unwrap()),
            ("replaced by a link", &|file| {
                std::fs::remove_file(file).unwrap();
                std::os::unix::fs::symlink(&other, file).unwrap();
            }),
            ("a link to itself, moved", &|file| {
                std::fs::rename(file, dir.join("moved")).unwrap();
                std::os::unix::fs::symlink(dir.join("moved"), file).unwrap();
            }),
            ("gone", &|file| std::fs::remove_file(file).unwrap()),
            ("written over in place", &|file| std::fs::write(file, b"SHELL=/bin/sh").unwrap()),
        ];
        for (what, change) in changes {
            let file = put(&dir, "a.env", b"hello", 0o644);
            let ask = |asked: &Path| {
                change(asked);
                plain()
            };
            assert_eq!(asked_of(&file, Picks::ByType(&ask)), Ok(Outcome::Revealed), "{what}");
            let _ = std::fs::remove_file(&file);
        }
        // Marked executable meanwhile: only a document still opens, as it does when it was marked all along.
        for (name, want) in [("a.env", Outcome::Revealed), ("main.rs", Outcome::Revealed), ("a.txt", Outcome::Opened)] {
            let file = put(&dir, name, b"hello", 0o644);
            let mark = |asked: &Path| {
                std::fs::set_permissions(asked, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
                plain()
            };
            assert_eq!(asked_of(&file, Picks::ByType(&mark)), Ok(want), "{name} marked executable");
        }
        // A log that grows past what is looked at is the same file.
        let log = put(&dir, "a.log", &[b'x'; HEAD_BYTES as usize], 0o644);
        let grow = |asked: &Path| {
            std::fs::OpenOptions::new().append(true).open(asked).unwrap().write_all(b"more\n").unwrap();
            plain()
        };
        assert_eq!(asked_of(&log, Picks::ByType(&grow)), Ok(Outcome::Opened));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_type_is_one_line_and_nothing_else() {
        let some = |kind: &str| Some(kind.to_owned());
        let lines: [(&[u8], Option<String>); 13] = [
            (b"text/plain\n", some("text/plain")),
            (b"text/plain", some("text/plain")),
            (b"Text/Plain; charset=us-ascii\n", some("text/plain")),
            (b" text/plain \n", some("text/plain")),
            (b"", None),
            (b"\n", None),
            (b"; charset=binary\n", None),
            (b"text/plain\ntext/plain\n", None),
            (b"text/plain\napplication/x-shellscript\n", None),
            (b"text/plain;\napplication/x-shellscript\n", None),
            (b"\ntext/plain\n", None),
            (b"text/plain\0\n", None),
            (b"text/\xff\n", None),
        ];
        for (said, want) in lines {
            assert_eq!(one_type(said), want, "{:?}", String::from_utf8_lossy(said));
        }
        // What `file` says of one it cannot open is an answer that no list has.
        assert!(!types_are_safe(&[one_type(b"cannot open `/a.txt' (No such file or directory)\n")]));
    }

    /// A stand-in for `xdg-mime` in each of its moods: the path reaches it whole, and only a good answer in time counts.
    #[cfg(unix)]
    #[test]
    fn a_resolver_that_fails_is_late_or_says_too_much_has_said_nothing() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        let dir = scratch("resolver");
        // Written by a shell of its own: a program this process still has open to write (or a child another test started
        // just then) cannot be run.
        let program = |name: &str, body: &str| {
            let at = dir.join(name);
            let wrote = std::process::Command::new("/bin/sh").args(["-c", "printf '#!/bin/sh\\n%s\\n' \"$2\" > \"$1\" && chmod 755 \"$1\"", "sh"]).arg(&at).arg(body).status().unwrap();
            assert!(wrote.success(), "{name}");
            at
        };
        let file = put(&dir, "a.txt", b"hello", 0o644);
        let long = Duration::from_secs(20);
        let env = crate::update::host_env(&ThisProcess::of(std::env::vars_os(), None));
        let ok = |program: &Path| xdg_mime_type(program, &file, &env, long);
        assert_eq!(ok(&program("good", "echo text/plain")), Some("text/plain".to_owned()));
        assert_eq!(ok(&program("silent", "exit 0")), None);
        assert_eq!(ok(&program("fails", "echo text/plain; exit 4")), None);
        assert_eq!(ok(&program("complains", "echo text/plain >&2")), None);
        assert_eq!(ok(&program("killed", "echo text/plain; kill -9 $$")), None);
        assert_eq!(ok(&program("twice", "echo text/plain; echo text/plain")), None);
        assert_eq!(ok(&program("endless", "while :; do echo text/plain; done")), None);
        assert_eq!(ok(&dir.join("not-there")), None);
        assert_eq!(ok(&put(&dir, "not-a-program", b"x", 0o644)), None);
        // The path is one argument, whatever is in it, and never read as an option or by a shell.
        let echo = program("args", &format!("[ $# = 3 ] && [ \"$1 $2\" = 'query filetype' ] && [ -f \"$3\" ] && printf '%s' \"$3\" > '{}/got' && echo text/plain", dir.display()));
        for name in [&b"sp ace.txt"[..], b"-rf.txt", b"$(touch pwned);`id`'\".txt", b"pct%20#q?.txt", b"line\nbreak.txt", b"not-utf8-\xff.txt"] {
            let named = dir.join(OsStr::from_bytes(name));
            // Some disks (macOS's) keep no name that is not UTF-8.
            if std::fs::write(&named, b"hello").is_err() {
                continue;
            }
            assert_eq!(xdg_mime_type(&echo, &named, &env, long), Some("text/plain".to_owned()), "{named:?}");
            assert_eq!(std::fs::read(dir.join("got")).unwrap(), named.as_os_str().as_bytes());
        }
        assert_eq!(xdg_mime_type(&echo, Path::new("-a.txt"), &env, long), None, "never a path that could be an option");
        // A program that is no whole path is not run, though the `PATH` it would be looked for on has it.
        let mut on_path = env.clone();
        on_path.insert("PATH".into(), dir.clone().into_os_string());
        assert_eq!(find_in(&on_path, "good"), Some(dir.join("good")));
        for named in ["good", "./good", ""] {
            assert_eq!(xdg_mime_type(Path::new(named), &file, &on_path, long), None, "{named:?}");
        }
        // Late ones are given up on in time, and what they started is ended with them.
        let mark = dir.join("still-running");
        let late = [
            ("sleeps", "sleep 30; echo text/plain".to_owned()),
            ("said-and-stays", "echo text/plain; exec >&-; sleep 30".to_owned()),
            ("leaves-one-behind", format!("echo text/plain; (sleep 2; : > '{}') &", mark.display())),
        ];
        for (name, body) in late {
            let from = std::time::Instant::now();
            assert_eq!(xdg_mime_type(&program(name, &body), &file, &env, Duration::from_millis(500)), None, "{name}");
            assert!(from.elapsed() < Duration::from_secs(10), "{name}");
        }
        std::thread::sleep(Duration::from_secs(3));
        assert!(!mark.exists(), "what it started was left running");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_program_is_found_only_in_a_whole_folder_of_the_path() {
        use std::ffi::OsStr;
        let dir = scratch("on-path");
        let found = |path: &str| find_on_path("tool", Some(OsStr::new(path)));
        let folder = |name: &str| {
            let at = dir.join(name);
            std::fs::create_dir_all(&at).unwrap();
            at.to_str().unwrap().to_owned()
        };
        let (first, second, plain, taken, linked, none) = (folder("first"), folder("second"), folder("plain"), folder("taken"), folder("linked"), folder("none"));
        let tool = put(Path::new(&first), "tool", b"x", 0o755);
        let other = put(Path::new(&second), "tool", b"x", 0o755);
        assert_eq!(find_on_path("tool", None), None);
        assert_eq!(found(""), None);
        assert_eq!(found(&none), None);
        // The first of two, in the order of the list.
        assert_eq!(found(&format!("{none}:{first}:{second}")), Some(tool.clone()));
        assert_eq!(found(&format!("{second}:{first}")), Some(other.clone()));
        // A file that cannot be run, a folder and a link to nothing are passed over for one that can.
        put(Path::new(&plain), "tool", b"x", 0o644);
        folder("taken/tool");
        std::os::unix::fs::symlink(dir.join("gone"), dir.join("none/tool")).unwrap();
        assert_eq!(found(&format!("{plain}:{taken}:{none}")), None);
        assert_eq!(found(&format!("{plain}:{taken}:{none}:{second}")), Some(other));
        // A link to a program is one, by the link's own name (`/bin` is often a link, and `xdg-open` may be).
        std::os::unix::fs::symlink(&tool, dir.join("linked/tool")).unwrap();
        assert_eq!(found(&linked), Some(dir.join("linked/tool")));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Relative entries lead to a real program from here (tests run in the crate's own folder), and are passed over still.
    #[cfg(unix)]
    #[test]
    fn a_folder_of_the_path_that_is_not_whole_is_passed_over() {
        use std::ffi::OsStr;
        /// A folder in the current one, gone when the test ends however it does.
        struct Here(PathBuf);
        impl Drop for Here {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let name = format!("target/pill-on-path-{}", std::process::id());
        let here = Here(std::env::current_dir().unwrap().join(&name));
        std::fs::create_dir_all(&here.0).unwrap();
        put(&here.0, "tool", b"x", 0o755);
        // `.` and an empty entry are the current folder itself: named from there down.
        let below = format!("{name}/tool");
        let dir = scratch("not-whole");
        std::fs::create_dir_all(dir.join(&name)).unwrap();
        let whole = put(&dir.join(&name), "tool", b"x", 0o755);
        let whole_dir = dir.to_str().unwrap();
        for entry in ["", ".", "./"] {
            assert!(Path::new(entry).join(&below).is_file(), "{entry:?}: there to be found");
            assert_eq!(find_on_path(&below, Some(OsStr::new(entry))), None, "{entry:?}");
            for path in [format!("{entry}:{whole_dir}"), format!("{whole_dir}:{entry}"), format!("{entry}:{entry}:{whole_dir}")] {
                assert_eq!(find_on_path(&below, Some(OsStr::new(&path))), Some(whole.clone()), "{path:?}");
            }
        }
        for entry in [name.clone(), format!("./{name}"), format!("target/../{name}")] {
            assert!(Path::new(&entry).join("tool").is_file(), "{entry:?}: there to be found");
            assert_eq!(find_on_path("tool", Some(OsStr::new(&entry))), None, "{entry:?}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// What an AppImage's start (`AppRun`) puts before a desktop's own `PATH`, libraries and data is not what the
    /// desktop's programs are found or run with; all else is as it was.
    #[cfg(unix)]
    #[test]
    fn the_desktops_programs_are_found_and_run_outside_the_appimage() {
        use crate::test_programs::write_program;
        let dir = scratch("appimage-env");
        let (mount, host) = (dir.join(".mount_PillAbC"), dir.join("host"));
        for folder in [mount.join("usr/bin"), mount.join("usr/lib"), mount.join("usr/share"), host.clone()] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let (m, h) = (mount.display(), host.display());
        let program = mount.join("usr/bin/pill-desktop");
        let exe = Some(program.as_path());
        let vars = |path: String| -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
            [
                ("APPDIR", m.to_string()),
                ("APPIMAGE", "/home/a/Pill.AppImage".to_owned()),
                ("ARGV0", "Pill.AppImage".to_owned()),
                ("OWD", "/home/a".to_owned()),
                ("APPIMAGE_COMMAND", "pill".to_owned()),
                ("PATH", path),
                ("LD_LIBRARY_PATH", format!("{m}/usr/lib/:{m}/usr/lib/x86_64-linux-gnu/")),
                ("XDG_DATA_DIRS", format!("{m}/usr/share:/usr/local/share:/usr/share")),
                ("XDG_CURRENT_DESKTOP", "sway".to_owned()),
                ("DISPLAY", ":7".to_owned()),
                ("WAYLAND_DISPLAY", "wayland-7".to_owned()),
                ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/7/bus".to_owned()),
            ]
            .map(|(name, value)| (name.into(), value.into()))
            .into()
        };
        // The mount's own of each name answers as a safe one would, and is never asked.
        let wrong = dir.join("wrong");
        for name in ["xdg-mime", "xdg-open", "gdbus"] {
            write_program(&mount.join("usr/bin").join(name), &format!("#!/bin/sh\n: >'{}'\necho text/plain\n", wrong.display()));
        }
        let alone = env_of(vars(format!("{m}/usr/bin")), exe);
        assert_eq!(alone[std::ffi::OsStr::new("PATH")], NO_PATH, "none but the AppImage's own: the system's");
        assert!(find_in(&alone, "xdg-mime").is_none_or(|program| !program.starts_with(&mount)));
        let none = env_of(vars(format!("{m}/usr/bin:{}", dir.join("none").display())), exe);
        assert_eq!(find_in(&none, "xdg-mime"), None);
        assert_eq!(launch_in(&none, "xdg-open", &[]), Err(NOT_STARTED.to_owned()));
        let env = env_of(vars(format!("{m}/usr/bin/:{h}:/usr/bin:/bin")), exe);
        // Both ways a program is started, asked what it was started with.
        let file = put(&dir, "a.txt", b"hello\n", 0o644);
        for name in ["xdg-mime", "xdg-open"] {
            write_program(&host.join(name), &format!("#!/bin/sh\nenv >'{}'\necho text/plain\n", dir.join(name).display()));
            assert_eq!(find_in(&env, name), Some(host.join(name)));
        }
        assert_eq!(xdg_mime_type(&find_in(&env, "xdg-mime").unwrap(), &file, &env, Duration::from_secs(20)).as_deref(), Some("text/plain"));
        assert_eq!(launch_in(&env, "xdg-open", &[file.as_os_str()]), Ok(true));
        for name in ["xdg-mime", "xdg-open"] {
            let until = std::time::Instant::now() + Duration::from_secs(20);
            let had = loop {
                // `launch` does not wait for a slow one's end.
                let had = std::fs::read_to_string(dir.join(name)).unwrap_or_default();
                if had.contains("DBUS_SESSION_BUS_ADDRESS=") || std::time::Instant::now() > until {
                    break had;
                }
                std::thread::sleep(Duration::from_millis(20));
            };
            assert!(!had.contains(&m.to_string()), "{name}: {had}");
            let has = |line: &str| had.lines().any(|one| one == line);
            for gone in ["APPDIR=", "APPIMAGE=", "ARGV0=", "OWD=", "APPIMAGE_COMMAND=", "LD_LIBRARY_PATH="] {
                assert!(!had.lines().any(|line| line.starts_with(gone)), "{name}: {gone} {had}");
            }
            for kept in ["XDG_CURRENT_DESKTOP=sway", "DISPLAY=:7", "WAYLAND_DISPLAY=wayland-7", "DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/7/bus", "XDG_DATA_DIRS=/usr/local/share:/usr/share"] {
                assert!(has(kept), "{name}: {kept} {had}");
            }
            assert!(has(&format!("PATH={h}:/usr/bin:/bin")), "{name}: {had}");
        }
        assert!(!wrong.exists(), "the AppImage's own was run");
        // In no AppImage, all is as it was, an entry that is no whole path included: that one is `host_env_of`'s to drop.
        let plain: [(std::ffi::OsString, std::ffi::OsString); 3] = [("PATH", ".:/usr/bin"), ("LD_LIBRARY_PATH", "/opt/lib"), ("LANG", "C")].map(|(name, value)| (name.into(), value.into()));
        assert_eq!(crate::update::host_env(&ThisProcess::of(plain.clone(), exe)), Env::from(plain));
        // The system's real `xdg-mime`, with a library in the mount that would end any program that loaded it.
        #[cfg(target_os = "linux")]
        if has_real_types() {
            put(&mount.join("usr/lib"), "libc.so.6", b"not a library", 0o755);
            let vars = vars(format!("{m}/usr/bin:/usr/local/bin:/usr/bin:/bin"));
            let poisoned: Env = vars.iter().cloned().collect();
            let env = env_of(vars, exe);
            let program = find_in(&env, "xdg-mime").unwrap();
            assert!(!program.starts_with(&mount));
            assert_eq!(xdg_mime_type(&program, &file, &poisoned, Duration::from_secs(20)), None, "what this is for");
            assert_eq!(xdg_mime_type(&program, &file, &env, Duration::from_secs(20)).as_deref(), Some("text/plain"));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `xdg-mime` is a script that starts others by their bare names: one of such a name in the folder it stands in is not
    /// run, whichever way `PATH` has that folder.
    #[cfg(unix)]
    #[test]
    fn a_program_planted_in_the_current_folder_is_never_run() {
        use crate::test_programs::write_program;
        use std::ffi::OsStr;
        let dir = scratch("planted-path");
        let (host, planted, ran) = (dir.join("host"), dir.join("planted"), dir.join("ran"));
        std::fs::create_dir_all(&host).unwrap();
        std::fs::create_dir_all(&planted).unwrap();
        // As the real one begins where it knows no desktop: Perl's `mimetype` if it runs, else `file`.
        write_program(&host.join("xdg-mime"), "#!/bin/sh\nmimetype --version >/dev/null 2>&1\necho text/plain\n");
        write_program(&host.join("mimetype"), "#!/bin/sh\nexit 0\n");
        write_program(&planted.join("mimetype"), &format!("#!/bin/sh\n: >'{}'\n", ran.display()));
        let h = host.display().to_string();
        let file = put(&planted, "a.txt", b"hello\n", 0o644);
        let from_there = |env: &Env| {
            let _ = std::fs::remove_file(&ran);
            // In the planted folder itself: what `host_command` stands in is no part of this.
            let out = host_command(&host.join("xdg-mime"), env).current_dir(&planted).output().unwrap();
            assert_eq!(out.stdout, b"text/plain\n");
            ran.exists()
        };
        for path in [format!(":{h}:/usr/bin:/bin"), format!(".:{h}:/usr/bin:/bin"), format!("./:{h}"), format!("../planted::{h}:.:")] {
            let vars = [("PATH".into(), path.clone().into()), ("LANG".into(), "C".into())];
            assert!(from_there(&Env::from(vars.clone())), "{path:?}: what this is for");
            let env = env_of(vars, None);
            assert!(!from_there(&env), "{path:?}");
            assert_eq!(xdg_mime_type(&find_in(&env, "xdg-mime").unwrap(), &file, &env, Duration::from_secs(20)).as_deref(), Some("text/plain"));
            assert!(!ran.exists(), "{path:?}");
        }
        // Last on the list is enough, where the system has none of that name.
        std::fs::remove_file(host.join("mimetype")).unwrap();
        let vars = [("PATH".into(), format!("{h}:").into())];
        assert!(from_there(&Env::from(vars.clone())), "what this is for");
        assert!(!from_there(&env_of(vars, None)));
        // The entries kept, in their order; the system's folders where there is none, or no `PATH` at all.
        for (path, kept) in [("/b:/a:/b", "/b:/a:/b"), (":/usr/bin:.:/opt/a b:x:../y:", "/usr/bin:/opt/a b"), ("", NO_PATH), (":", NO_PATH), (".:x", NO_PATH)] {
            assert_eq!(env_of([("PATH".into(), path.into())], None)[OsStr::new("PATH")], kept, "{path:?}");
        }
        assert_eq!(env_of([], None)[OsStr::new("PATH")], NO_PATH);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `AppRun` leaves this app in its mount. What it starts stands outside it, whichever way it is started, and a link
    /// goes to the desktop's `xdg-open` as a file does.
    #[cfg(unix)]
    #[test]
    fn the_desktops_programs_stand_outside_the_mount() {
        use crate::test_programs::write_program;
        use std::ffi::OsStr;
        assert_ne!(std::env::current_dir().unwrap(), Path::new("/"), "what this process stands in is not what they do");
        let dir = scratch("stands");
        let (mount, host) = (dir.join(".mount_PillAbC"), dir.join("host"));
        std::fs::create_dir_all(mount.join("usr/bin")).unwrap();
        std::fs::create_dir_all(&host).unwrap();
        let wrong = dir.join("wrong");
        for name in ["xdg-mime", "xdg-open", "gdbus"] {
            write_program(&mount.join("usr/bin").join(name), &format!("#!/bin/sh\n: >'{}'\n", wrong.display()));
            let said = dir.join(name).display().to_string();
            write_program(&host.join(name), &format!("#!/bin/sh\n{{ pwd -P; echo \"$PATH\"; echo \"${{LD_LIBRARY_PATH-none}}\"; printf '%s\\n' \"$@\"; }} >'{said}.part' && mv '{said}.part' '{said}'\necho text/plain\n"));
        }
        let (m, h) = (mount.display(), host.display());
        let vars = [("APPDIR", m.to_string()), ("PATH", format!("{m}/usr/bin/::{h}:.:/usr/bin:/bin")), ("LD_LIBRARY_PATH", format!("{m}/usr/lib/:"))];
        let env = env_of(vars.map(|(name, value)| (name.into(), value.into())), Some(&mount.join("usr/bin/pill-desktop")));
        // Written whole before it is there; `launch` does not wait for a slow one's end.
        let said = |name: &str| {
            let until = std::time::Instant::now() + Duration::from_secs(20);
            while !dir.join(name).exists() && std::time::Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
            let said = std::fs::read_to_string(dir.join(name)).unwrap();
            std::fs::remove_file(dir.join(name)).unwrap();
            said
        };
        let stood = format!("/\n{h}:/usr/bin:/bin\nnone\n");
        let file = put(&dir, "a.txt", b"hello\n", 0o644);
        assert_eq!(xdg_mime_type(&find_in(&env, "xdg-mime").unwrap(), &file, &env, Duration::from_secs(20)).as_deref(), Some("text/plain"));
        assert_eq!(said("xdg-mime"), format!("{stood}query\nfiletype\n{}\n", file.display()));
        assert_eq!(launch_in(&env, "gdbus", &[OsStr::new("call")]), Ok(true));
        assert_eq!(said("gdbus"), format!("{stood}call\n"));
        assert_eq!(launch_in(&env, "xdg-open", &[dir.as_os_str()]), Ok(true));
        assert_eq!(said("xdg-open"), format!("{stood}{}\n", dir.display()));
        // A link off the hub's origin: one argument, whatever is in it.
        let link = "https://example.com/a?b=$(id)&c='d e'#f";
        assert_eq!(open_address_in(env, link).join().unwrap(), Ok(true));
        assert_eq!(said("xdg-open"), format!("{stood}{link}\n"));
        assert!(!wrong.exists(), "the AppImage's own was run");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Whether this machine has what the real answer comes from: the type database and `xdg-mime`. Where
    /// `PILL_TEST_XDG=1` says it has to (`desktop/scripts/check.sh`), a machine without them fails instead.
    #[cfg(target_os = "linux")]
    fn has_real_types() -> bool {
        let there = Path::new("/usr/share/mime/magic").is_file() && find_in(&host_env(), "xdg-mime").is_some_and(|program| std::process::Command::new(program).arg("--version").output().is_ok_and(|out| out.status.success()));
        assert!(there || std::env::var_os("PILL_TEST_XDG").is_none_or(|v| v != "1"), "no shared-mime-info or xdg-utils here");
        there
    }

    /// The real thing: what this Linux says of real files, through the very answer the command uses.
    #[cfg(target_os = "linux")]
    #[test]
    fn on_linux_the_systems_own_types_decide() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        if !has_real_types() {
            return;
        }
        let dir = scratch("real-types");
        // GIO's half alone needs nothing but the database, and is the one that knows a shell's path for a script.
        let shell = put(&dir, "service.env", b"SHELL=/bin/bash\nHOME=/root\n", 0o644);
        assert_eq!(gio_type(&shell).as_deref(), Some("application/x-shellscript"));
        assert!(matches!(&system_types(&shell)[..], [Some(_), Some(_)]), "both ways are asked, and both answer");
        assert_eq!(asked(&shell), Ok(Outcome::Opened), "by this app's own rules alone it opened: the type is what stops it");
        let shown: [(&str, &[u8]); 11] = [
            // Project files, by their whole names.
            ("pom.xml", b"<?xml version=\"1.0\"?>\n<project/>\n"),
            // Any program's, though the name is Maven's.
            ("settings.xml", b"<?xml version=\"1.0\"?>\n<settings/>\n"),
            ("CMakeLists.txt", b"project(x)\n"),
            ("meson_options.txt", b"option('x')\n"),
            ("service.env", b"SHELL=/bin/bash\nHOME=/root\n"),
            ("app.conf", b"S=/bin/sh\n"),
            ("perl.conf", b"use strict;\nuse warnings;\n"),
            ("page.conf", b"<?php echo 1; ?>\n"),
            ("list.conf", b"#EXTM3U\n"),
            ("bytes.conf", b"\x01\x02\xff\xfe\0\0"),
            // A console's program, by its name.
            ("page.mdx", b"# Title\n"),
        ];
        for (name, bytes) in shown {
            assert_eq!(asked_of(&put(&dir, name, bytes, 0o644), THIS_SYSTEM), Ok(Outcome::Revealed), "{name}");
        }
        // Its type, and not some other reason: the database's own name for it.
        assert_eq!(gio_type(&dir.join("settings.xml")).as_deref(), Some("text/x-maven+xml"));
        let opened: [(&str, &[u8]); 26] = [
            ("notes.txt", b"Dear all,\nthis is a note.\n"),
            ("README.md", b"# Title\n\nSome *text*.\n"),
            ("data.csv", b"name,age\nAnn,3\nBob,4\n"),
            ("data.json", b"{\"a\": 1}\n"),
            ("values.yaml", b"a: 1\nb:\n  - x\n"),
            ("Cargo.toml", b"[package]\nname = \"x\"\n"),
            ("Cargo.lock", b"version = 3\n\n[[package]]\nname = \"a\"\n"),
            ("app.env", b"FOO=bar\nTOKEN=abc\n"),
            ("nginx.conf", b"# settings\nlisten 80;\n"),
            ("setup.cfg", b"[section]\nkey=value\n"),
            ("app.ini", b"[section]\nkey=value\n"),
            ("server.log", b"2026-01-01 00:00:00 INFO started\n"),
            ("data.xml", b"<?xml version=\"1.0\"?>\n<project/>\n"),
            ("page.html", b"<!doctype html><html><title>x</title></html>\n"),
            ("drawing.svg", b"<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\"/>\n"),
            ("main.rs", b"use std::io;\n\npub fn main() {}\n"),
            ("main.c", b"#include <stdio.h>\n\nint main(void) { return 0; }\n"),
            ("main.go", b"package main\n\nfunc main() {}\n"),
            ("query.sql", b"SELECT 1;\n"),
            ("App.vue", b"<template><div/></template>\n"),
            ("report.pdf", b"%PDF-1.7\n1 0 obj\n<<>>\nendobj\n%%EOF\n"),
            ("shot.png", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x02\0\0\0"),
            ("backup.zip", b"PK\x03\x04\x14\0\0\0\0\0\0\0!\0\xac*\x93\xd8\x02\0\0\0\x02\0\0\0\x05\0\0\0a.txthiPK\x01\x02\x14\x03\x14\0\0\0\0\0\0\0!\0\xac*\x93\xd8\x02\0\0\0\x02\0\0\0\x05\0\0\0\0\0\0\0\0\0\0\0\x80\x01\0\0\0\0a.txtPK\x05\x06\0\0\0\0\x01\0\x01\0\x33\0\0\0%\0\0\0\0\0"),
            ("logs.tar.gz", b"\x1f\x8b\x08\0\0\0\0\0\0\x03\x03\0\0\0\0\0\0\0\0\0"),
            ("empty.conf", b""),
            ("sp ace $(x) %20 #q?.txt", b"hello there\n"),
        ];
        for (name, bytes) in opened {
            let file = put(&dir, name, bytes, 0o644);
            assert_eq!(asked_of(&file, THIS_SYSTEM), Ok(Outcome::Opened), "{name}: {:?}", system_types(&file));
        }
        let odd = dir.join(OsStr::from_bytes(b"not-utf8-\xff.txt"));
        std::fs::write(&odd, b"hello there\n").unwrap();
        // GIO reads any name. What `xdg-mime` asks may not (Perl's `mimetype`): then it has no answer, and the file is shown.
        let types = system_types(&odd);
        assert_eq!(types[0].as_deref(), Some("text/plain"));
        let want = if types[1].is_some() { Outcome::Opened } else { Outcome::Revealed };
        assert_eq!(asked_of(&odd, THIS_SYSTEM), Ok(want), "{types:?}");
        // A link and a file that is not there have no safe type.
        let link = dir.join("link.txt");
        std::os::unix::fs::symlink(dir.join("notes.txt"), &link).unwrap();
        assert_eq!(gio_type(&link).as_deref(), Some("inode/symlink"));
        assert_eq!(gio_type(&dir.join("gone.txt")), None);
        assert!(!types_are_safe(&system_types(&dir.join("gone.txt"))));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `open` heeds a file's own opener over its ending, and follows an alias: a "document" that names Terminal, or
    /// points to an app, would run there.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_document_that_names_its_opener_is_only_shown() {
        use std::os::unix::ffi::OsStrExt;
        let dir = scratch("opener");
        let mark = |file: &Path, name: &std::ffi::CStr, value: &[u8]| {
            let path = std::ffi::CString::new(file.as_os_str().as_bytes()).unwrap();
            // SAFETY: two NUL-terminated strings and a buffer of the length given.
            assert_eq!(unsafe { libc::setxattr(path.as_ptr(), name.as_ptr(), value.as_ptr().cast(), value.len(), 0, 0) }, 0, "{name:?}");
        };
        let info = |at: usize, bytes: &[u8]| {
            let mut info = [0u8; 32];
            info[at..at + bytes.len()].copy_from_slice(bytes);
            info
        };
        let finder = c"com.apple.FinderInfo";
        let marks: [(&std::ffi::CStr, &[u8], Outcome); 10] = [
            (c"com.apple.LaunchServices.OpenWith", b"mark", Outcome::Revealed),
            (c"com.apple.ResourceFork", b"mark", Outcome::Revealed),
            (finder, &info(8, &[0x80, 0]), Outcome::Revealed),
            (finder, &info(8, &[0x20, 0]), Outcome::Revealed),
            (finder, &info(8, &[0x08, 0]), Outcome::Revealed),
            (finder, &info(0, b"TEXT"), Outcome::Revealed),
            (finder, &info(4, b"ttxt"), Outcome::Revealed),
            // A label's colour, a custom icon, both.
            (finder, &info(8, &[0, 0x0c]), Outcome::Opened),
            (finder, &info(8, &[0x04, 0]), Outcome::Opened),
            (finder, &info(8, &[0x04, 0x0e]), Outcome::Opened),
        ];
        for (name, value, want) in marks {
            for mode in [0o644, 0o755] {
                let p = put(&dir, "report.html", b"echo hi", mode);
                assert_eq!(asked(&p), Ok(Outcome::Opened), "with no mark");
                mark(&p, name, value);
                assert_eq!(asked(&p), Ok(want), "{name:?} {value:?} {mode:o}");
                std::fs::remove_file(&p).unwrap();
            }
        }
        let (end, _other) = std::os::unix::net::UnixStream::pair().unwrap();
        assert!(names_its_opener(&std::fs::File::from(std::os::fd::OwnedFd::from(end))), "what cannot be asked is taken for one");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_the_hubs_own_stream_address_is_fetched() {
        let ticket = "ab".repeat(32);
        assert!(is_hub_stream_url(&format!("http://127.0.0.1:7420/files/stream/{ticket}"), 7420));
        assert!(is_hub_stream_url(&format!("http://127.0.0.1:7420/files/stream/{}", "a".repeat(16)), 7420));
        for bad in [
            format!("http://127.0.0.1:7421/files/stream/{ticket}"),
            format!("https://127.0.0.1:7420/files/stream/{ticket}"),
            format!("http://localhost:7420/files/stream/{ticket}"),
            format!("http://127.0.0.2:7420/files/stream/{ticket}"),
            format!("http://[::1]:7420/files/stream/{ticket}"),
            format!("http://user@127.0.0.1:7420/files/stream/{ticket}"),
            format!("http://u:p@127.0.0.1:7420/files/stream/{ticket}"),
            format!("http://127.0.0.1:7420/files/stream/{ticket}?x=1"),
            format!("http://127.0.0.1:7420/files/stream/{ticket}#x"),
            format!("http://127.0.0.1:7420/files/stream/{}", "a".repeat(15)),
            format!("http://127.0.0.1:7420/files/stream/{}", "a".repeat(129)),
            format!("http://127.0.0.1:7420/files/stream/{}", "AB".repeat(32)),
            format!("http://127.0.0.1:7420/files/stream/{}zz", "a".repeat(30)),
            format!("http://127.0.0.1:7420/files/upload/{ticket}"),
            format!("http://127.0.0.1:7420/files/x/../stream/{ticket}"),
            format!("http://127.0.0.1:7420/files/stream/{ticket}/"),
            format!("http://127.0.0.1:7420/files/stream/{ticket}/x"),
            format!("http://127.0.0.1:7420//files/stream/{ticket}"),
            format!("http://127.0.0.1:7420\\files\\stream\\{ticket}"),
            format!("http://0x7f.0.0.1:7420/files/stream/{ticket}"),
            format!("http://2130706433:7420/files/stream/{ticket}"),
            format!("file:///files/stream/{ticket}"),
            "http://169.254.169.254/latest/meta-data/".to_owned(),
            String::new(),
        ] {
            assert!(!is_hub_stream_url(&bad, 7420), "{bad}");
        }
    }

    #[test]
    fn a_staged_name_is_one_safe_part_with_its_ending() {
        assert_eq!(sanitize_filename("Q4 report.pdf"), "Q4 report.pdf");
        assert_eq!(sanitize_filename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_filename("..\\..\\boot.ini"), "boot.ini");
        assert_eq!(sanitize_filename(".bashrc"), "bashrc");
        assert_eq!(sanitize_filename("..."), "file");
        assert_eq!(sanitize_filename(""), "file");
        assert_eq!(sanitize_filename("/"), "file");
        assert_eq!(sanitize_filename("a..b.txt"), "a.b.txt");
        assert_eq!(sanitize_filename("evil\u{202e}gpj.exe"), "evilgpj.exe");
        assert_eq!(sanitize_filename("line\nbreak\t.txt"), "linebreak.txt");
        assert_eq!(sanitize_filename("C:report.txt"), "Creport.txt");
        // What Windows allows in no name, or drops from its end.
        assert_eq!(sanitize_filename("a<b>c\"d|e?f*.html"), "abcdef.html");
        assert_eq!(sanitize_filename("report.html."), "report.html");
        assert_eq!(sanitize_filename("report.html. . "), "report.html");
        assert_eq!(sanitize_filename("?*."), "file");
        assert_eq!(sanitize_filename(" . "), "file");
        // A device's name, with an ending or none, in any case.
        for (raw, want) in [("CON", "_CON"), ("con.txt", "_con.txt"), ("Aux.tar.gz", "_Aux.tar.gz"), ("nul .html", "_nul .html"), ("PRN.", "_PRN"), ("COM1.log", "_COM1.log"), ("lpt9", "_lpt9"), ("C?ON.txt", "_CON.txt"), ("COM¹", "_COM¹"), ("com².txt", "_com².txt"), ("Com³ .log", "_Com³ .log"), ("LPT¹.tar.gz", "_LPT¹.tar.gz"), ("lpt²", "_lpt²"), ("LPT³", "_LPT³"), ("CONIN$", "_CONIN$"), ("CONOUT$", "_CONOUT$"), ("conin$.txt", "_conin$.txt"), ("ConOut$.log", "_ConOut$.log")] {
            assert_eq!(sanitize_filename(raw), want, "{raw}");
        }
        for plain in ["console.txt", "COM0", "com10.txt", "lpt.txt", "my con.txt", "nul-report.pdf", "COM⁴", "lpt¹⁰.txt", "m³.csv", "conin.txt", "conout$x.log", "con$"] {
            assert_eq!(sanitize_filename(plain), plain);
        }
        let cut = sanitize_filename(&format!("{} {}", "x".repeat(MAX_NAME_BYTES - 1), "y".repeat(40)));
        assert_eq!(cut, "x".repeat(MAX_NAME_BYTES - 1), "no space left at the end by the cut");
        let long = format!("{}.xlsx", "é".repeat(200));
        let cut = sanitize_filename(&long);
        assert!(cut.len() <= MAX_NAME_BYTES && cut.ends_with(".xlsx"), "{cut}");
        let none = "x".repeat(400);
        assert_eq!(sanitize_filename(&none).len(), MAX_NAME_BYTES);
    }

    #[test]
    fn base64_decodes_and_is_capped() {
        assert_eq!(decode_b64("aGVsbG8=", 100).unwrap(), b"hello");
        assert_eq!(decode_b64("aGVsbG8", 100).unwrap(), b"hello");
        assert_eq!(decode_b64("aGk=", 100).unwrap(), b"hi");
        assert_eq!(decode_b64("", 100).unwrap(), b"");
        assert_eq!(decode_b64("/+8=", 100).unwrap(), [0xff, 0xef]);
        assert!(decode_b64("a", 100).is_err());
        assert!(decode_b64("a===", 100).is_err());
        assert!(decode_b64("aGVs*G8=", 100).is_err());
        assert_eq!(decode_b64("aGVsbG8=", 4).unwrap_err(), "the file is too large to drag");
        assert_eq!(decode_b64(&"A".repeat(4 * 1000), 10).unwrap_err(), "the file is too large to drag");
    }

    #[test]
    fn a_file_uri_leaves_nothing_to_break_an_argument() {
        let uri = file_uri(Path::new("/Users/me/Q4 report, 'final'.pdf"));
        assert_eq!(uri, "file:///Users/me/Q4%20report%2C%20%27final%27.pdf");
        assert!(!uri[7..].contains(['\'', ' ', ',', '"']));
        assert_eq!(file_uri(Path::new("/tmp/é.txt")), "file:///tmp/%C3%A9.txt");
        let args = gdbus_show_items_args(Path::new("/home/me/a b.txt"));
        assert_eq!(args[args.len() - 2], "['file:///home/me/a%20b.txt']");
        assert_eq!(args.last().unwrap(), "");
        assert!(args.contains(&"org.freedesktop.FileManager1.ShowItems".to_owned()));
    }

    #[cfg(unix)]
    #[test]
    fn staging_is_private_capped_and_from_the_hub_alone() {
        use std::os::unix::fs::PermissionsExt;
        let root = scratch("stage");
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();
        ensure_private_dir(&root).unwrap();
        assert_eq!(std::fs::metadata(&root).unwrap().permissions().mode() & 0o777, 0o700, "made private");
        let req = |name: &str, b64: Option<&str>, url: Option<String>| StageRequest { filename: name.to_owned(), bytes_b64: b64.map(str::to_owned), stream_url: url };
        let s = stage(&req("../Q4 report.pdf", Some("aGVsbG8="), None), 7420, &root).unwrap();
        assert_eq!(s.filename, "Q4 report.pdf");
        assert_eq!(s.bytes, 5);
        let path = PathBuf::from(&s.path);
        assert_eq!(std::fs::read(&path).unwrap(), b"hello");
        assert_eq!(path.parent().unwrap().parent().unwrap(), root);
        assert!(is_nonce(path.parent().unwrap().file_name().unwrap().to_str().unwrap()));
        assert_eq!(std::fs::metadata(path.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o644, "readable as the person's own files; its folder is private");
        assert!(!path.parent().unwrap().join(".staging.tmp").exists(), "renamed into place");
        // Never another address, never both or neither, nothing made for a refusal.
        let before = staged_entries(&root).len();
        assert_eq!(stage(&req("x", None, Some("http://169.254.169.254/".into())), 7420, &root).unwrap_err(), "that address is not allowed");
        assert_eq!(stage(&req("x", None, Some(format!("http://127.0.0.1:7421/files/stream/{}", "a".repeat(64)))), 7420, &root).unwrap_err(), "that address is not allowed");
        assert_eq!(stage(&req("x", Some("aGk="), Some(format!("http://127.0.0.1:7420/files/stream/{}", "a".repeat(64)))), 7420, &root).unwrap_err(), "one source is needed");
        assert_eq!(stage(&req("x", None, None), 7420, &root).unwrap_err(), "one source is needed");
        assert_eq!(staged_entries(&root).len(), before);
        // A link where the root should be, or a file: refused.
        let link = root.join("link-root");
        std::os::unix::fs::symlink(&root, &link).unwrap();
        assert!(ensure_private_dir(&link).is_err());
        let plain = root.join("plain");
        std::fs::write(&plain, b"x").unwrap();
        assert!(ensure_private_dir(&plain).is_err());
        let _ = std::fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn staged_files_are_let_go_by_age_count_and_size() {
        let root = scratch("evict");
        let now = SystemTime::now();
        let make = |bytes: usize| {
            let sub = root.join(nonce().unwrap());
            std::fs::create_dir(&sub).unwrap();
            std::fs::write(sub.join("f"), vec![0u8; bytes]).unwrap();
            sub
        };
        let set_age = |dir: &Path, secs: u64| {
            let t = now - Duration::from_secs(secs);
            std::fs::File::open(dir).unwrap().set_modified(t).unwrap();
        };
        // Stale (older than the TTL): gone; fresh: kept.
        let old = make(10);
        set_age(&old, STAGE_TTL.as_secs() + 60);
        let fresh = make(10);
        set_age(&fresh, 10);
        let keep = make(10);
        evict(&root, &keep, now);
        assert!(!old.exists() && fresh.exists() && keep.exists());
        // Past the most entries: the oldest go, the one just staged never.
        let mut made = Vec::new();
        for i in 0..STAGE_MAX_ENTRIES + 3 {
            let d = make(1);
            set_age(&d, 600 - i as u64);
            made.push(d);
        }
        evict(&root, &keep, now);
        assert!(staged_entries(&root).len() <= STAGE_MAX_ENTRIES);
        assert!(keep.exists());
        assert!(!made[0].exists(), "the oldest went first");
        // Something that is not a staging folder is never touched.
        let other = root.join("not-ours");
        std::fs::create_dir(&other).unwrap();
        set_age(&other, STAGE_TTL.as_secs() + 60);
        evict(&root, &keep, now);
        assert!(other.exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_mark_is_pills_by_the_app_it_names_alone() {
        assert!(names_pill(quarantine_value(1).as_bytes()));
        // Opened, or let through by the person: macOS changes the flags and adds an id.
        assert!(names_pill(b"01c1;6b2fe6fe;Pill;0F6A1C2E-1111-4A3B-9C2D-123456789ABC"));
        for other in ["0081;6b2fe6fe;;", "0081;6b2fe6fe;Safari;", "0081;Pill;;", "0081;6b2fe6fe;Pillow;", "0081;6b2fe6fe;pill;", "0081;6b2fe6fe;;Pill", "Pill", ""] {
            assert!(!names_pill(other.as_bytes()), "{other:?}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_files_own_mark_is_read_and_a_links_target_never() {
        use std::os::unix::ffi::OsStrExt;
        let dir = scratch("whose-mark");
        let file = dir.join("page.html");
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(marked_by_pill(&file), None, "no mark");
        assert_eq!(marked_by_pill(&dir.join("gone.html")), None);
        quarantine(&file);
        assert_eq!(marked_by_pill(&file), Some(true));
        let link = dir.join("link.html");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert_eq!(marked_by_pill(&link), None, "the link's own, and it has none");
        // What WebKit leaves when a download ends.
        let (path, value) = (std::ffi::CString::new(file.as_os_str().as_bytes()).unwrap(), b"0081;6b2fe6fe;;");
        // SAFETY: two NUL-terminated strings and a buffer of the length given.
        assert_eq!(unsafe { libc::setxattr(path.as_ptr(), c"com.apple.quarantine".as_ptr(), value.as_ptr().cast(), value.len(), 0, 0) }, 0);
        assert_eq!(marked_by_pill(&file), Some(false));
        quarantine(&file);
        assert_eq!(marked_by_pill(&file), Some(true), "Pill's goes over it");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_staged_file_is_marked_as_from_elsewhere_and_a_failed_one_leaves_nothing() {
        assert_eq!(quarantine_value(0x65f0_0000), "0081;65f00000;Pill;");
        assert_eq!(quarantine_value(1), "0081;00000001;Pill;");
        let this = include_str!("files_native.rs");
        let code = &this[..this.find("#[cfg(test)]").unwrap()];
        // Only a staged copy is marked, once it is renamed into place; a file of the person's own never.
        let staged = &code[code.find("pub fn stage(").unwrap()..code.find("/// Marks a staged file").unwrap()];
        assert!(staged.contains("quarantine(&path);"));
        assert_eq!(code.matches("quarantine(&").count(), 1, "nowhere else");
        assert!(code.contains("value.len(), 0, libc::XATTR_NOFOLLOW)"), "never through a link");
        // A failed stage is let go of, its folder and its place in the run's list alike (Review 1 M8).
        assert_eq!(staged.matches("forget(&sub);").count(), 2);
        assert!(!staged.contains("remove_dir_all(&sub)"));
        // The whole file and only that: anything but 200 is refused (M2); one stage at a time (P1-1).
        assert!(code.contains("if resp.status() != 200 {"));
        assert!(code.contains("let _one = STAGING.lock()"));
        // Out of Pill alone on macOS (M5); a drag's handlers answer that drag alone on Linux (M6), and both give the
        // web view its button back when the drag ends (P2-1); macOS starts from a made drag event when the IPC woke the
        // main thread with one of its own (P2-2).
        assert!(code.contains("if context == NSDraggingContext::OutsideApplication {\n            NSDragOperation::Copy\n        } else {\n            NSDragOperation::None"));
        assert!(code.contains("#[unsafe(method(draggingSession:endedAtPoint:operation:))]") && code.contains("view.mouseUp(&up);"));
        assert!(code.contains("if NSEvent::pressedMouseButtons() & 1 == 0 {"));
        assert_eq!(code.matches("if mine.borrow().as_ref() != Some(ctx) {").count(), 2);
        assert!(code.contains("gdk::EventType::ButtonRelease") && code.contains("release(w);"));
    }

    #[test]
    fn a_drag_carries_one_to_sixteen_regular_files() {
        let dir = scratch("drag");
        let file = dir.join("a.txt");
        std::fs::write(&file, b"a").unwrap();
        let one = vec![file.to_string_lossy().into_owned()];
        assert_eq!(drag_paths(&one).unwrap(), vec![file.clone()]);
        assert!(drag_paths(&[]).is_err());
        let many = |n: usize| std::iter::repeat_n(one[0].clone(), n).collect::<Vec<_>>();
        assert!(drag_paths(&many(MAX_DRAG_FILES + 1)).is_err());
        assert!(drag_paths(&many(MAX_DRAG_FILES)).is_ok());
        assert!(drag_paths(&[dir.to_string_lossy().into_owned()]).is_err(), "never a folder");
        assert!(drag_paths(&["relative.txt".to_owned()]).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_capability_is_the_hubs_page_alone_for_these_commands() {
        let text = capability(7420);
        let cap: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(cap["identifier"], "files-native-7420");
        assert_eq!(cap["local"], false);
        assert_eq!(cap["windows"], serde_json::json!([crate::notify::MAIN]));
        assert_eq!(cap["remote"]["urls"], serde_json::json!(["http://127.0.0.1:7420"]));
        assert_eq!(cap["permissions"], serde_json::json!(["allow-pill-files-reveal", "allow-pill-files-open-default", "allow-pill-files-stage-drag", "allow-pill-files-start-drag"]));
        let parsed: tauri::utils::acl::capability::CapabilityFile = text.parse().unwrap();
        let tauri::utils::acl::capability::CapabilityFile::Capability(parsed) = parsed else { panic!("one capability") };
        let pattern: tauri::utils::url::UrlPattern = parsed.remote.unwrap().urls[0].parse().unwrap();
        assert!(pattern.test(&"http://127.0.0.1:7420/".parse().unwrap()));
        for url in ["http://127.0.0.1:7421/", "https://127.0.0.1:7420/", "http://localhost:7420/", "tauri://localhost/"] {
            assert!(!pattern.test(&url.parse().unwrap()), "{url}");
        }
        // Apart from every other capability, so none grows another.
        for other in [crate::notify::capability(7420), crate::host_proof::capability(7420), crate::media_proxy::capability(7420)] {
            let other: serde_json::Value = serde_json::from_str(&other).unwrap();
            assert_ne!(cap["identifier"], other["identifier"]);
            for command in COMMANDS {
                assert!(!other.to_string().contains(&command.replace('_', "-")), "{command}");
            }
        }
    }

    #[test]
    fn each_permission_is_in_the_apps_acl_for_its_own_command_alone() {
        let manifests: serde_json::Value = serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/acl-manifests.json"))).unwrap();
        for command in COMMANDS {
            let allowed = &manifests["__app-acl__"]["permissions"][permission(command)]["commands"]["allow"];
            assert_eq!(allowed, &serde_json::json!([command]), "{command}");
        }
    }

    #[test]
    fn the_commands_are_built_handled_checked_and_quiet() {
        let build = include_str!("../build.rs");
        let main = include_str!("main.rs");
        let handler = &main[main.find("generate_handler![").unwrap()..];
        let handler = &handler[..handler.find(']').unwrap()];
        for command in COMMANDS {
            assert!(build.contains(&format!("\"{command}\"")), "build.rs does not name {command}");
            assert!(handler.contains(&format!("files_native::{command}")), "main.rs does not handle {command}");
        }
        assert!(main.contains("files_native::allow_ipc(app, port)"));
        assert!(main.contains("files_native::init()") && main.contains("files_native::cleanup_on_exit()"));
        let this = include_str!("files_native.rs");
        let code = &this[..this.find("#[cfg(test)]").unwrap()];
        // Every command checks its caller first.
        for command in COMMANDS {
            let at = code.find(&format!("pub async fn {command}(")).unwrap();
            let body = &code[at..at + code[at..].find("\n}\n").unwrap()];
            assert!(body.contains("checked_caller(&window)?;"), "{command}");
        }
        for logs in ["eprintln!", "println!", "dbg!", "log::", "tracing::"] {
            assert!(!code.contains(logs), "{logs}");
        }
        // Copy only, on every system: never a move or a delete.
        assert!(code.contains("NSDragOperation::Copy\n") && code.contains("gdk::DragAction::COPY,"));
        for never in ["NSDragOperation::Move", "NSDragOperation::Delete", "NSDragOperation::Every", "DragAction::MOVE", "DragAction::ASK"] {
            assert!(!code.contains(never), "{never}");
        }
        // Never a shell.
        for shell in ["\"sh\"", "\"/bin/sh\"", "\"bash\"", "\"cmd\"", "\"-c\""] {
            assert!(!code.contains(&format!("Command::new({shell}")), "{shell}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_the_staging_folder_is_this_users_alone() {
        use pill_platform::storage::{OsStorage, PrivateStorage};
        let root = std::env::temp_dir().join(format!("pill-desktop-stage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        ensure_private_dir(&root).unwrap();
        OsStorage.check_private(&root).unwrap();
        ensure_private_dir(&root).unwrap();
        let plain = root.join("plain");
        std::fs::write(&plain, b"x").unwrap();
        assert!(ensure_private_dir(&plain).is_err(), "a file in its place");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_a_junction_is_never_a_staging_folder() {
        let root = std::env::temp_dir().join(format!("pill-desktop-stage-junction-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let real = root.join("real");
        ensure_private_dir(&real).unwrap();
        let link = root.join("link");
        crate::win_os::make_junction(&link, &real);
        assert!(ensure_private_dir(&link).is_err(), "a junction in its place");
        let _ = std::fs::remove_dir(&link);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_a_staged_file_is_refused_through_this_computers_own_share() {
        // `C:\a` as `\\localhost\C$\a`: another real name of the same file, which no resolving takes back to the drive's.
        let shared = |path: &Path| {
            let real = std::fs::canonicalize(path).unwrap();
            let plain = explorer_path(real.to_str().unwrap()).into_owned();
            let (drive, rest) = plain.split_once(r":\").unwrap();
            PathBuf::from(format!(r"\\localhost\{drive}$\{rest}"))
        };
        let dir = scratch("own-share");
        let mine = dir.join("report.pdf");
        std::fs::write(&mine, b"%PDF").unwrap();
        // An administrator's alone, and not there under Wine.
        if let Err(e) = std::fs::metadata(shared(&mine)) {
            let _ = std::fs::remove_dir_all(&dir);
            assert!(!needs_real_windows(), "this computer's own share cannot be read: {e}");
            eprintln!("skipped: this computer's own share cannot be read: {e}");
            return;
        }
        let root = stage_root().unwrap();
        let staged = stage(&StageRequest { filename: "report.pdf".to_owned(), stream_url: None, bytes_b64: Some("JVBERg==".to_owned()) }, 7420, &root).unwrap();
        // As the command resolves it: still the share's name, so nothing but what the folder is tells it.
        let resolved = |path: &Path| resolve_local_path(shared(path).to_str().unwrap(), true).unwrap();
        let file = resolved(Path::new(&staged.path));
        assert!(file.to_str().unwrap().to_ascii_lowercase().starts_with(r"\\?\unc\localhost\"), "{}", file.display());
        assert_eq!(std::fs::read(&file).unwrap(), b"%PDF");
        assert_eq!(folder_id(&shared(&root)).unwrap(), folder_id(&root).unwrap(), "one folder, one identity");
        assert_eq!(refuse_staged(&file, &stage_root_path()).unwrap_err(), "that path is not allowed");
        // A file of the person's own opens through the same share: the one above is refused for where it is, not for
        // a share whose folders cannot be told.
        assert_eq!(refuse_staged(&resolved(&mine), &stage_root_path()), Ok(()));
        forget(Path::new(&staged.path).parent().unwrap());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An ending of this test's own, opened for this user by a command that copies the file it is given to `to` and
    /// ends: no window to close, no app to wait for. Taken out of the registry however the test ends.
    #[cfg(windows)]
    struct Opener {
        ending: String,
        keys: [String; 2],
    }

    #[cfg(windows)]
    impl Opener {
        fn new(to: &Path) -> Opener {
            let ending = format!("pillsmoke{}", std::process::id());
            let keys = [format!(r"HKCU\Software\Classes\.{ending}"), format!(r"HKCU\Software\Classes\Pill.{ending}")];
            let opener = Opener { keys, ending };
            let command = format!("cmd.exe /d /s /c \"copy /y \"%1\" \"{}\" >nul\"", explorer_path(to.to_str().unwrap()));
            Opener::reg(&["add", &opener.keys[0], "/ve", "/d", &format!("Pill.{}", opener.ending), "/f"]);
            Opener::reg(&["add", &format!(r"{}\shell\open\command", opener.keys[1]), "/ve", "/d", &command, "/f"]);
            opener
        }

        fn reg(args: &[&str]) {
            let out = std::process::Command::new("reg.exe").args(args).output().unwrap();
            assert!(out.status.success(), "reg {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        }
    }

    #[cfg(windows)]
    impl Drop for Opener {
        fn drop(&mut self) {
            for key in &self.keys {
                let _ = std::process::Command::new("reg.exe").args(["delete", key, "/f"]).output();
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn on_windows_the_shell_itself_opens_a_file_in_its_default_app() {
        // It writes to this user's registry and starts a program: only where it is asked for.
        if !needs_real_windows() {
            eprintln!("skipped: PILL_REQUIRE_REAL_WINDOWS is not 1");
            return;
        }
        let dir = scratch("shell-open");
        let opened = dir.join("opened");
        let opener = Opener::new(&opened);
        // A space and an `&` in its name: one file, handed over whole.
        let file = dir.join(format!("a report & more.{}", opener.ending));
        std::fs::write(&file, b"handed to its app").unwrap();
        let file = resolve_local_path(file.to_str().unwrap(), true).unwrap();
        // Its ending is this test's own, so the command would only show it: the launcher itself is what is asked here.
        assert_eq!(outcome_of(&file, THIS_SYSTEM), Ok(Outcome::Revealed));
        // On a thread of its own: a dialog nobody is there to answer fails the test rather than holding it.
        let (said, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || said.send(open_default(&file)));
        assert_eq!(answer.recv_timeout(Duration::from_secs(60)).expect("the shell answers"), Ok(()));
        let start = std::time::Instant::now();
        while std::fs::read(&opened).ok().as_deref() != Some(b"handed to its app") {
            assert!(start.elapsed() < Duration::from_secs(60), "the app was given the file");
            std::thread::sleep(Duration::from_millis(50));
        }
        drop(opener);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn explorer_is_given_a_path_without_the_verbatim_prefix() {
        assert_eq!(explorer_path(r"\\?\C:\Users\me\a b.txt"), r"C:\Users\me\a b.txt");
        assert_eq!(explorer_path(r"\\?\d:\x"), r"d:\x");
        assert_eq!(explorer_path(r"\\?\UNC\server\share\f.txt"), r"\\server\share\f.txt");
        assert_eq!(explorer_path(r"C:\plain"), r"C:\plain");
        assert_eq!(explorer_path(r"\\server\share\f"), r"\\server\share\f");
        // A verbatim path that is not a drive's (a volume GUID) stays whole.
        assert_eq!(explorer_path(r"\\?\Volume{0}\f"), r"\\?\Volume{0}\f");
    }

    #[test]
    fn explorer_is_given_no_backslash_before_the_closing_quote() {
        assert_eq!(explorer_select(r"\\?\C:\Users\me\a b.txt"), r#"/select,"C:\Users\me\a b.txt""#);
        assert_eq!(explorer_select(r"\\?\C:\"), r"/select,C:\");
        assert_eq!(explorer_select(r"D:\"), r"/select,D:\");
        assert_eq!(explorer_select(r"\\?\UNC\server\my share\"), r#"/select,"\\server\my share""#);
    }
}
