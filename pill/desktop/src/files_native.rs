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
//! - `pill_files_open_default`: a regular file alone (never a folder, an app
//!   bundle, a pipe, a socket or a device, never a program, and never a file
//!   this module staged: the page chose those bytes and their name), `open`
//!   (macOS), `xdg-open` (Linux) or `ShellExecuteW` (Windows).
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
pub async fn pill_files_open_default(window: tauri::WebviewWindow, path: String) -> Result<(), String> {
    checked_caller(&window)?;
    blocking(move || {
        let file = resolve_local_path(&path, true)?;
        refuse_staged(&file, &stage_root_path())?;
        refuse_programs(&file)?;
        open_default(&file)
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
/// `~/` is the home folder; empty, too long, with a control character, an
/// address (`file://…`) or relative, it is refused. `require_regular_file`:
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
/// over the file is held against the root by what it is ([`folder_id`]), never by how it is written. A root that is
/// there and cannot be told, or a folder over the file that cannot, refuses it.
fn refuse_staged(file: &Path, root: &Path) -> Result<(), String> {
    let refused = || Err("that path is not allowed".to_owned());
    let root = match folder_id(root) {
        Ok(id) => id,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return refused(),
    };
    for over in file.ancestors().skip(1) {
        if !folder_id(over).is_ok_and(|id| id != root) {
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

/// Endings a system runs rather than opens. "Open in default app" never starts
/// a program: a script, an installer, a launcher or a link that runs one opens
/// from the file manager, where the system asks first.
const PROGRAM_ENDINGS: &[&str] = &[
    "app", "appimage", "bat", "bin", "cmd", "com", "command", "cpl", "desktop", "exe", "fileloc", "hta", "inetloc", "jar", "jnlp", "jse", "lnk", "mpkg", "msi", "pkg", "ps1", "py", "pyw", "reg", "run", "scpt", "scptd", "scr", "sh", "terminal", "tool", "url", "vbs", "webloc", "workflow", "wsf", "wsh",
];

/// Endings of plain documents, pictures, sound and video: a drive that keeps
/// no Unix modes (exFAT, FAT, some SMB shares) marks every file executable, and
/// the system still opens one of these in its app by its ending, never runs it.
#[cfg(unix)]
const DOCUMENT_ENDINGS: &[&str] = &[
    "aac", "avif", "bmp", "csv", "doc", "docx", "epub", "flac", "gif", "heic", "heif", "htm", "html", "jpeg", "jpg", "json", "key", "log", "m4a", "m4v", "markdown", "md", "mkv", "mov", "mp3", "mp4", "numbers", "odp", "ods", "odt", "ogg", "opus", "pages", "pdf", "png", "ppt", "pptx", "rtf", "svg", "tif", "tiff", "toml", "tsv", "txt", "wav", "webm", "webp", "xhtml", "xls", "xlsx", "xml", "yaml", "yml",
];

/// Whether a file's first bytes are a program's: a script's `#!`, ELF, or
/// Mach-O (either byte order, 32 or 64 bits, or universal).
#[cfg(unix)]
fn starts_as_program(file: &Path) -> std::io::Result<bool> {
    let mut head = Vec::with_capacity(4);
    std::fs::File::open(file)?.take(4).read_to_end(&mut head)?;
    Ok(head.starts_with(b"#!")
        || matches!(
            head[..],
            [0x7f, b'E', b'L', b'F'] | [0xfe, 0xed, 0xfa, 0xce | 0xcf] | [0xce | 0xcf, 0xfa, 0xed, 0xfe] | [0xca, 0xfe, 0xba, 0xbe | 0xbf] | [0xbe | 0xbf, 0xba, 0xfe, 0xca]
        ))
}

/// Whether a file says which app opens it, or may (macOS): an opener of its own
/// (`OpenWith`) or a resource fork, which `open` heeds over the file's ending. A
/// "document" marked executable that names Terminal would run there, `#!` or
/// not. Anything but a plain "no such mark" (or a disk that keeps none) is taken
/// for one.
#[cfg(target_os = "macos")]
fn names_its_opener(file: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(file.as_os_str().as_bytes()) else { return true };
    [c"com.apple.LaunchServices.OpenWith", c"com.apple.ResourceFork"].iter().any(|mark| {
        // SAFETY: two NUL-terminated strings alive for the call; no buffer and a size of 0 asks for the length alone.
        let len = unsafe { libc::getxattr(path.as_ptr(), mark.as_ptr(), std::ptr::null_mut(), 0, 0, libc::XATTR_NOFOLLOW) };
        len >= 0 || !matches!(std::io::Error::last_os_error().raw_os_error(), Some(libc::ENOATTR | libc::ENOTSUP))
    })
}

#[cfg(all(unix, not(target_os = "macos")))]
fn names_its_opener(_file: &Path) -> bool {
    false
}

/// Refuses a program: a file of an ending the system runs, or (Unix) one
/// marked executable, unless its ending and its first bytes are a document's
/// and it names no opener of its own. One whose marks cannot be read, or a
/// document so marked that cannot be, is refused too, and said to be that, not
/// a program.
pub fn refuse_programs(file: &Path) -> Result<(), String> {
    let ending = file.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    let program = PROGRAM_ENDINGS.contains(&ending.as_str());
    #[cfg(unix)]
    let program = program || {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(file).map_err(|e| unreadable(&e))?.permissions().mode() & 0o111 != 0
            && (!DOCUMENT_ENDINGS.contains(&ending.as_str()) || starts_as_program(file).map_err(|e| unreadable(&e))? || names_its_opener(file))
    };
    if program {
        return Err("that file is a program".to_owned());
    }
    Ok(())
}

// ------------------------------------------------------------------------------------------------------- launchers

/// Runs a launcher with its arguments as they are (no shell), waiting at most
/// `LAUNCH_WAIT`; one still running then is reaped by a thread of its own.
#[cfg_attr(windows, allow(dead_code))]
fn launch(program: &str, args: &[&std::ffi::OsStr]) -> Result<bool, String> {
    let mut child = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|_| "the file manager could not be started".to_owned())?;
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
    if launch("/usr/bin/open", &[OsStr::new("-R"), OsStr::new("--"), path.as_os_str()])? {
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
        .raw_arg(format!("/select,\"{}\"", explorer_path(&path.to_string_lossy())))
        .spawn()
        .map_err(|_| "the file manager could not be started".to_owned())?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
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
    let args = gdbus_show_items_args(path);
    let args: Vec<&std::ffi::OsStr> = args.iter().map(|a| a.as_ref()).collect();
    if launch("gdbus", &args).unwrap_or(false) {
        return Ok(());
    }
    // No file manager on the session bus that shows items: its folder, opened.
    let folder = if path.is_dir() { path } else { path.parent().unwrap_or(path) };
    if launch("xdg-open", &[folder.as_os_str()])? {
        Ok(())
    } else {
        Err("not shown".to_owned())
    }
}

/// Whether no part of a real Windows path ends in a dot or a space. Such a name exists only behind the verbatim prefix;
/// without it (`explorer_path`) Windows drops the ending, and `a.exe.` names `a.exe`, a program `refuse_programs` never
/// saw.
#[cfg(any(windows, test))]
fn keeps_its_name(path: &str) -> bool {
    !path.split(['\\', '/']).any(|part| part.ends_with(['.', ' ']))
}

fn open_default(file: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let ok = launch("/usr/bin/open", &[std::ffi::OsStr::new("--"), file.as_os_str()])?;
    // The shell asked itself, with the file alone: no program between, no command line to be read again.
    #[cfg(windows)]
    let ok = file.to_str().map(explorer_path).filter(|path| keeps_its_name(path)).is_some_and(|path| crate::win_os::shell_open(&path));
    #[cfg(all(unix, not(target_os = "macos")))]
    let ok = launch("xdg-open", &[file.as_os_str()])?;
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
        let at = |what: &str| command.find(what).expect(what);
        assert!(at("refuse_staged(&file, &stage_root_path())?;") < at("refuse_programs(&file)?;") && at("refuse_programs(&file)?;") < at("open_default(&file)"));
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

    #[cfg(unix)]
    #[test]
    fn a_program_is_never_opened() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("programs");
        let doc = dir.join("notes.md");
        std::fs::write(&doc, b"# hi").unwrap();
        assert!(refuse_programs(&doc).is_ok());
        for name in ["run.sh", "Launch.command", "x.desktop", "setup.PKG", "tool.exe", "link.webloc", "tool.py", "gui.pyw", "start.jnlp", "page.hta", "do.wsf"] {
            let p = dir.join(name);
            std::fs::write(&p, b"x").unwrap();
            assert_eq!(refuse_programs(&p).unwrap_err(), "that file is a program", "{name}");
        }
        let exec = dir.join("plain-name");
        std::fs::write(&exec, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&exec, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(refuse_programs(&exec).is_err(), "marked executable");
        // What cannot be asked is never taken for a document; an ending the system runs says enough by itself.
        assert_eq!(refuse_programs(&dir.join("gone.pdf")), Err("that path does not exist".to_owned()));
        assert_eq!(refuse_programs(&dir.join("gone")), Err("that path does not exist".to_owned()));
        assert_eq!(refuse_programs(&dir.join("gone.sh")), Err("that file is a program".to_owned()));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// exFAT, FAT and some SMB shares mark every file executable.
    #[cfg(unix)]
    #[test]
    fn a_document_marked_executable_opens_and_a_program_never_does() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("exfat");
        let marked = |name: &str, bytes: &[u8]| {
            let p = dir.join(name);
            std::fs::write(&p, bytes).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o777)).unwrap();
            refuse_programs(&p)
        };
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
            assert_eq!(marked(name, bytes), Ok(()), "{name}");
        }
        // A program under a document's name, by its first bytes.
        let programs: [(&str, &[u8]); 9] = [
            ("script.html", b"#!/bin/sh\n"),
            ("elf.pdf", b"\x7fELF\x02"),
            ("macho64.html", b"\xcf\xfa\xed\xfe\x07"),
            ("macho32.txt", b"\xce\xfa\xed\xfe\x07"),
            ("macho-be.txt", b"\xfe\xed\xfa\xcf\x01"),
            ("fat.png", b"\xca\xfe\xba\xbe\x00"),
            ("fat64.png", b"\xca\xfe\xba\xbf\x00"),
            // An ending the system runs, whatever is in it.
            ("run.command", b"<html>"),
            ("page.html.sh", b"<html>"),
        ];
        for (name, bytes) in programs {
            assert_eq!(marked(name, bytes).unwrap_err(), "that file is a program", "{name}");
        }
        // No ending, or one not known as a document's: refused as before.
        for name in ["plain-name", "thing.xyz", "macro.docm", "tool.rb", "bundle.zip"] {
            assert!(marked(name, b"hello").is_err(), "{name}");
        }
        // One that cannot be read is refused as that, never called a program. (Root reads any file.)
        let locked = dir.join("locked.html");
        std::fs::write(&locked, b"<html>").unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o111)).unwrap();
        if std::fs::File::open(&locked).is_err() {
            assert_eq!(refuse_programs(&locked).unwrap_err(), "permission denied");
        }
        assert_eq!(starts_as_program(&dir.join("gone.html")).map_err(|e| unreadable(&e)), Err("that path does not exist".to_owned()));
        assert_eq!(unreadable(&std::io::ErrorKind::PermissionDenied.into()), "permission denied");
        assert_eq!(unreadable(&std::io::ErrorKind::InvalidData.into()), "that path cannot be read");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `open` heeds a file's own opener over its ending: a "document" that names Terminal would run there.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_document_marked_executable_that_names_its_opener_is_refused() {
        use std::os::unix::{ffi::OsStrExt, fs::PermissionsExt};
        let dir = scratch("opener");
        for mark in [c"com.apple.LaunchServices.OpenWith", c"com.apple.ResourceFork"] {
            let p = dir.join("report.html");
            std::fs::write(&p, b"echo hi").unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(refuse_programs(&p), Ok(()), "with no mark");
            let path = std::ffi::CString::new(p.as_os_str().as_bytes()).unwrap();
            // SAFETY: two NUL-terminated strings and a buffer of the length given.
            assert_eq!(unsafe { libc::setxattr(path.as_ptr(), mark.as_ptr(), b"mark".as_ptr().cast(), 4, 0, 0) }, 0);
            assert!(refuse_programs(&p).is_err(), "{mark:?}");
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert_eq!(refuse_programs(&p), Ok(()), "not marked executable: as before");
            std::fs::remove_file(&p).unwrap();
        }
        assert!(names_its_opener(&dir.join("gone.html")), "what cannot be asked is taken for one");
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

    /// Whether this run must be on a real Windows (`windows-smoke.yml` says so): what a stand-in (Wine) or a person's
    /// own machine may lack is then a failure, never a skip.
    #[cfg(windows)]
    fn needs_real_windows() -> bool {
        std::env::var_os("PILL_REQUIRE_REAL_WINDOWS").is_some_and(|said| said == "1")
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
        refuse_programs(&file).unwrap();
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
}
