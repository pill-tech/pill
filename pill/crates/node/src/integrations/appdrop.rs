//! AppDrop's data plane on this node (`dev.pill.appdrop`, Slice 1): the
//! hub's `integration_appdrop_publish` reads a build and uploads it where
//! the build is (this machine, or the calling thread's cloud sandbox),
//! while the hub alone keeps the drop's manage key and talks to AppDrop's
//! control API.
//!
//! - **Held to the caller's folders.** A build is read only inside the
//!   folders the hub names (`within`: what the calling thread may read
//!   here), as [`pill_files::Places`] holds a file read: links followed,
//!   a path that climbs out with `..` refused, never a place that holds
//!   secrets. A Mac `.app` folder is read whole only when no link inside it
//!   leads out of it, and no build is larger than
//!   [`APPDROP_MAX_BYTES`].
//! - **The pinned package, and no other.** The driver imports `appdrop`
//!   only from this node's own install of the pinned version
//!   (`<data>/integrations/installs/dev.pill.appdrop/0.14.1/node_modules/appdrop`),
//!   checked by its `package.json`; never a copy on the `PATH`.
//! - **The node's own driver.** `appdrop-driver.mjs` ([`DRIVER_SOURCE`]) is
//!   written read-only to the node's runtime folder as Uber's guard is
//!   ([`super::uber_guard::materialize_source_off_tokio`]) and run as
//!   `node <driver>`, with an environment of the node's own (no
//!   `APPDROP_*`), in a private folder removed when it ends.
//! - **The token on stdin alone.** The one-time upload token goes to the
//!   driver in the JSON it reads on stdin: never in its arguments or
//!   environment, never in what is said back (scrubbed from every error).
//!   The driver talks to `https://appdrop.app` alone, never through a
//!   redirect.
//! - **The very file that was checked.** The node passes the build's
//!   `(dev, ino)` as it checked them ([`Build`]); the driver opens a file
//!   once (`O_NOFOLLOW | O_NONBLOCK`), holds it to that identity and reads
//!   only through that handle, and re-checks a `.app` bundle's root right
//!   before zipping it, so a build swapped for another file or a link
//!   between the check and the read is refused.
//! - **Nothing left behind.** The driver runs in a process group of its
//!   own, killed whole when it runs out of time (a Mac bundle's `ditto`
//!   included), and its stderr is drained to its end so it never blocks.
//! - **No `APPDROP_*` override in a run.** A run of the `appdrop` CLI
//!   itself (`integration_exec`) never carries `APPDROP_ORIGIN`,
//!   `APPDROP_MANAGE_KEY` or `APPDROP_CONVERSATION` ([`strip_env`]), so no
//!   manifest, profile or environment points it at another server, hands
//!   it a key or binds it to a conversation.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use pill_proto::integrations_exec::{AppDropEndpointKind, AppDropMetadata, AppDropUploadToken, IntegrationResult, APPDROP_ICON_MAX_BYTES, APPDROP_MAX_BYTES, APPDROP_PACKAGE, APPDROP_PLUGIN_ID, APPDROP_VERSION};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::Runner;

/// The driver, as the node ships it.
pub(crate) const DRIVER_SOURCE: &str = include_str!("appdrop-driver.mjs");
/// AppDrop's ids: the catalog's and the manifest's.
const IDS: [&str; 2] = ["appdrop", APPDROP_PLUGIN_ID];
/// What a run of the `appdrop` CLI never carries in its environment.
pub(crate) const RESERVED_ENV: [&str; 3] = ["APPDROP_ORIGIN", "APPDROP_MANAGE_KEY", "APPDROP_CONVERSATION"];
/// How long a build's read may take (a Mac `.app` zipped first).
pub(crate) const INSPECT_MS: u64 = 12 * 60 * 1000;
/// How long an upload may take, every part of it.
pub(crate) const UPLOAD_MS: u64 = 60 * 60 * 1000;
/// The most the driver may print: one line, an icon in base64 at most.
const STDOUT_MOST: usize = 4 * 1024 * 1024;
/// The most of what the driver writes to stderr that is read (and
/// dropped).
const STDERR_MOST: usize = 64 * 1024;
/// The longest error said back.
const ERROR_MOST: usize = 600;
/// The extensions of the builds AppDrop takes (`fileArtifactType`).
const EXTENSIONS: [&str; 7] = ["ipa", "apk", "aab", "apks", "zip", "dmg", "pkg"];

/// Whether a run is AppDrop's CLI.
pub(crate) fn is_appdrop(integration_id: &str) -> bool {
    IDS.contains(&integration_id)
}

/// A run's environment without what would point AppDrop's CLI elsewhere,
/// hand it a key or bind it to a conversation: only for AppDrop's runs.
pub(crate) fn strip_env(integration_id: &str, env: &mut BTreeMap<String, String>) {
    if is_appdrop(integration_id) {
        for name in RESERVED_ENV {
            env.remove(name);
        }
    }
}

/// A build as [`contained`] checked it: its resolved path and the
/// `(dev, ino)` it had then, which the driver holds what it reads to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Build {
    pub(crate) path: PathBuf,
    pub(crate) dev: u64,
    pub(crate) ino: u64,
}

/// The `(dev, ino)` of what `meta` describes.
#[cfg(unix)]
fn identity(meta: &std::fs::Metadata) -> Result<(u64, u64), String> {
    use std::os::unix::fs::MetadataExt;
    Ok((meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
fn identity(_meta: &std::fs::Metadata) -> Result<(u64, u64), String> {
    Err("AppDrop publishes builds from macOS or Linux".into())
}

/// `path`, resolved, when it lies inside one of `within` and is a build
/// AppDrop takes: a file of a kind it reads, or a Mac `.app` folder none
/// of whose links leads out of it, of at most [`APPDROP_MAX_BYTES`] in all;
/// with the `(dev, ino)` it was checked at ([`Build`]).
pub(crate) fn contained(data: &Path, path: &str, within: &[String]) -> Result<Build, String> {
    let bare = path.trim();
    if bare.is_empty() {
        return Err("name the build's `path`".into());
    }
    if Path::new(bare).components().any(|part| matches!(part, Component::ParentDir)) || bare.split(['/', '\\']).any(|part| part == "..") {
        return Err("a build's path may not climb out with `..`".into());
    }
    if !(Path::new(bare).is_absolute() || bare.starts_with("~/")) {
        return Err(format!("{bare} is not a full path"));
    }
    let places = pill_files::Places::in_state(within, None, Some(&data.join("threads"))).map_err(|why| format!("{bare} is outside the folders this thread may read: {why}"))?;
    let resolved = places.inside(bare).map_err(|why| format!("{bare} is not a build this thread may read: {why}"))?;
    let meta = std::fs::symlink_metadata(&resolved).map_err(|err| format!("{bare}: {err}"))?;
    let name = resolved.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if meta.is_file() {
        let extension = name.rsplit_once('.').map(|(_, ext)| ext).unwrap_or_default();
        if !EXTENSIONS.contains(&extension) {
            return Err("choose an .ipa, .apk, .aab, .apks, or a Mac .app (zipped), .dmg or .pkg".into());
        }
        if meta.len() > APPDROP_MAX_BYTES {
            return Err(format!("{bare} is larger than AppDrop's 500 MB limit"));
        }
        let (dev, ino) = identity(&meta)?;
        return Ok(Build { path: resolved, dev, ino });
    }
    if meta.is_dir() {
        if !name.ends_with(".app") {
            return Err("a folder is taken only as a Mac .app bundle".into());
        }
        bundle_size(&resolved)?;
        let (dev, ino) = identity(&meta)?;
        return Ok(Build { path: resolved, dev, ino });
    }
    Err(format!("{bare} is not a file or a Mac .app bundle"))
}

/// The size of a Mac `.app` bundle's files, refused when a link inside it
/// leads out of it (or nowhere), when it holds anything but files, folders
/// and links, or when it is larger than [`APPDROP_MAX_BYTES`].
fn bundle_size(root: &Path) -> Result<u64, String> {
    let mut total: u64 = 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir).map_err(|err| format!("the app bundle could not be read: {err}"))?;
        for entry in entries {
            let entry = entry.map_err(|err| format!("the app bundle could not be read: {err}"))?;
            let at = entry.path();
            let meta = std::fs::symlink_metadata(&at).map_err(|err| format!("the app bundle could not be read: {err}"))?;
            let kind = meta.file_type();
            if kind.is_symlink() {
                let leads = std::fs::canonicalize(&at).map_err(|_| "a link inside the app bundle leads nowhere: refused".to_owned())?;
                if !leads.starts_with(root) {
                    return Err("a link inside the app bundle leads out of it: refused".into());
                }
            } else if kind.is_dir() {
                stack.push(at);
            } else if kind.is_file() {
                total = total.saturating_add(meta.len());
            } else {
                return Err("the app bundle holds something that is not a file, a folder or a link: refused".into());
            }
            if total > APPDROP_MAX_BYTES {
                return Err("the app bundle is larger than AppDrop's 500 MB limit".into());
            }
        }
    }
    Ok(total)
}

/// The pinned package's folder in this node's own installs, checked: no
/// link out of the version's folder, and a `package.json` that says
/// `appdrop` at [`APPDROP_VERSION`].
pub(crate) fn package_dir(runner: &Runner) -> Result<PathBuf, String> {
    let install = runner.install_dir(APPDROP_PLUGIN_ID, APPDROP_VERSION)?;
    let not_installed = || format!("AppDrop {APPDROP_VERSION} is not installed on this machine yet");
    let install = std::fs::canonicalize(&install).map_err(|_| not_installed())?;
    let package = std::fs::canonicalize(install.join("node_modules").join(APPDROP_PACKAGE)).map_err(|_| not_installed())?;
    if !package.starts_with(&install) {
        return Err("AppDrop's install leads out of its own folder: refused".into());
    }
    let said: Value = std::fs::read(package.join("package.json")).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).ok_or_else(not_installed)?;
    if said.get("name").and_then(Value::as_str) != Some(APPDROP_PACKAGE) || said.get("version").and_then(Value::as_str) != Some(APPDROP_VERSION) {
        return Err(format!("the AppDrop installed here is not {APPDROP_VERSION}: install it again from Settings, Integrations"));
    }
    Ok(package)
}

/// The driver's file name, by what it holds.
fn driver_name() -> String {
    let digest = Sha256::digest(DRIVER_SOURCE.as_bytes());
    let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("appdrop-driver-{hex}.mjs")
}

/// `text` with the token (and its URL-encoded form) never in it, cut to
/// [`ERROR_MOST`].
pub(crate) fn scrub_token(text: &str, token: Option<&str>) -> String {
    let mut out = text.to_owned();
    if let Some(token) = token.filter(|t| !t.is_empty()) {
        out = out.replace(token, "[REDACTED]");
        let encoded: String = token.bytes().map(|b| if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
        out = out.replace(&encoded, "[REDACTED]");
    }
    if out.len() > ERROR_MOST {
        let mut cut = ERROR_MOST;
        while !out.is_char_boundary(cut) {
            cut -= 1;
        }
        out.truncate(cut);
        out.push('…');
    }
    out
}

/// One request run through the driver, as `node <driver>` in a private
/// folder of its own with the node's own environment: its `result`, or
/// why not. `token` is scrubbed from anything said back.
async fn run_driver(runner: &Runner, request: Value, token: Option<&str>, timeout: Duration) -> Result<Value, String> {
    let driver = super::uber_guard::materialize_source_off_tokio(&runner.data, &driver_name(), DRIVER_SOURCE, "AppDrop's driver").await?;
    let node = super::on_path(&runner.path, "node").ok_or("Node.js is not on this machine's PATH: AppDrop's driver needs it")?;
    let root = runner.data.join(super::DIR);
    super::private_dir(&root)?;
    super::private_dir(&root.join(super::RUNS))?;
    let folder = root.join(super::RUNS).join(uuid::Uuid::new_v4().simple().to_string());
    std::fs::create_dir(&folder).map_err(|err| format!("a folder for AppDrop's driver could not be made: {err}"))?;
    let scratch = super::Scratch(folder);
    super::private_dir(&scratch.0)?;
    let scratch_text = scratch.0.to_string_lossy().into_owned();
    let mut command = tokio::process::Command::new(&node);
    command
        .arg(&driver)
        .env_clear()
        .env("PATH", &runner.path)
        .env("HOME", &scratch_text)
        .env("TMPDIR", &scratch_text)
        .env("LANG", "C.UTF-8")
        .current_dir(&scratch.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // A group of its own: a timeout ends the driver and anything it started
    // (`ditto` zipping a Mac bundle), never leaving one behind.
    #[cfg(unix)]
    command.process_group(0);
    let mut child = crate::process::with_spawn_lock(|| command.spawn()).map_err(|err| format!("AppDrop's driver could not start: {err}"))?;
    let mut group = crate::connections::Ends::new(child.id());
    let mut stdin = child.stdin.take().ok_or("AppDrop's driver has no input")?;
    let mut stdout = child.stdout.take().ok_or("AppDrop's driver has no output")?;
    let mut stderr = child.stderr.take().ok_or("AppDrop's driver has no output")?;
    let mut body = serde_json::to_vec(&request).map_err(|_| "AppDrop's request could not be written".to_owned())?;
    let ran = tokio::time::timeout(timeout, async {
        let write = async {
            let wrote = stdin.write_all(&body).await;
            drop(stdin);
            wrote
        };
        let read_out = async {
            let mut out = Vec::new();
            let mut limited = (&mut stdout).take(STDOUT_MOST as u64 + 1);
            limited.read_to_end(&mut out).await.map(|_| out)
        };
        // Read to its end, keeping at most STDERR_MOST (and saying none of
        // it): a driver that writes more never blocks on a full pipe.
        let read_err = crate::connections::drain(&mut stderr, STDERR_MOST);
        let (wrote, out, _) = tokio::join!(write, read_out, read_err);
        wrote.map_err(|err| format!("AppDrop's driver did not take its request: {err}"))?;
        let out = out.map_err(|err| format!("AppDrop's driver's answer could not be read: {err}"))?;
        let status = child.wait().await.map_err(|err| format!("AppDrop's driver did not end: {err}"))?;
        Ok::<_, String>((out, status))
    })
    .await;
    // The request held the token: its bytes wiped once written.
    body.iter_mut().for_each(|byte| *byte = 0);
    let (out, status) = match ran {
        Ok(done) => done?,
        Err(_) => {
            group.fire();
            crate::tasks::kill_within(&mut child, crate::tasks::REAP).await;
            return Err("AppDrop's driver did not finish in time".into());
        }
    };
    drop(group);
    drop(scratch);
    if out.len() > STDOUT_MOST {
        return Err("AppDrop's driver said more than it may".into());
    }
    let text = String::from_utf8_lossy(&out);
    let line = text.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or_default();
    let said: Value = serde_json::from_str(line).map_err(|_| format!("AppDrop's driver ended ({status}) without an answer it may give"))?;
    match said.get("ok").and_then(Value::as_bool) {
        Some(true) => said.get("result").cloned().ok_or_else(|| "AppDrop's driver gave no result".to_owned()),
        _ => Err(scrub_token(said.get("error").and_then(Value::as_str).unwrap_or("AppDrop's driver failed"), token)),
    }
}

/// What the driver said of a build, held to [`AppDropMetadata`]'s fields
/// and their bounds.
fn metadata_of(result: &Value) -> Result<AppDropMetadata, String> {
    let text = |key: &str, most: usize| -> Result<String, String> {
        let value = result.get(key).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()).ok_or_else(|| format!("AppDrop's driver did not say the build's {key}"))?;
        if value.len() > most || value.chars().any(char::is_control) {
            return Err(format!("AppDrop's driver said a {key} no build has"));
        }
        Ok(value.to_owned())
    };
    let optional = |key: &str, most: usize| -> Option<String> { result.get(key).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty() && v.len() <= most && !v.chars().any(char::is_control)).map(str::to_owned) };
    let platform = text("platform", 16)?;
    if !matches!(platform.as_str(), "ios" | "android" | "macos") {
        return Err("AppDrop's driver said a platform no build has".into());
    }
    let artifact_type = text("artifact_type", 16)?;
    if !matches!(artifact_type.as_str(), "ipa" | "apk" | "aab" | "apks" | "macos-zip" | "macos-dmg" | "macos-pkg") {
        return Err("AppDrop's driver said a kind of build AppDrop does not take".into());
    }
    let icon_base64 = result.get("icon_base64").and_then(Value::as_str).filter(|icon| icon.len() <= APPDROP_ICON_MAX_BYTES.div_ceil(3) * 4 && icon.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))).map(str::to_owned);
    let size_bytes = result.get("size_bytes").and_then(Value::as_u64).filter(|size| *size > 0 && *size <= APPDROP_MAX_BYTES).ok_or("AppDrop's driver said no size a build may have")?;
    let warnings = result.get("warnings").and_then(Value::as_array).map(|items| items.iter().filter_map(Value::as_str).take(8).map(|w| scrub_token(w, None)).collect()).unwrap_or_default();
    Ok(AppDropMetadata {
        name: text("name", 200)?,
        bundle_id: text("bundle_id", 255)?,
        platform,
        version: text("version", 64)?,
        short_version: optional("short_version", 64),
        icon_base64,
        artifact_type,
        vision_os: result.get("vision_os").and_then(Value::as_bool).unwrap_or(false),
        size_bytes,
        filename: text("filename", 255)?,
        default_label: optional("default_label", 60),
        warnings,
    })
}

/// [`pill_proto::integrations_exec::IntegrationOp::AppDropInspect`]: the
/// build held to `within`, read offline by the pinned package.
pub(crate) async fn inspect(runner: &Runner, path: &str, within: &[String]) -> IntegrationResult {
    let done = async {
        let build = contained(&runner.data, path, within)?;
        let package = package_dir(runner)?;
        let request = json!({ "op": "inspect", "package_dir": package, "path": build.path, "max_bytes": APPDROP_MAX_BYTES, "expect_dev": build.dev.to_string(), "expect_ino": build.ino.to_string() });
        let result = run_driver(runner, request, None, Duration::from_millis(INSPECT_MS)).await?;
        metadata_of(&result)
    }
    .await;
    match done {
        Ok(meta) => IntegrationResult::AppDropInspected(meta),
        Err(why) => IntegrationResult::Refused { reason: runner.redact(&why) },
    }
}

/// [`pill_proto::integrations_exec::IntegrationOp::AppDropUpload`]: the
/// same build, held to `within` again, uploaded with `token` on the
/// driver's stdin alone.
pub(crate) async fn upload(runner: &Runner, path: &str, within: &[String], drop_id: &str, endpoint: AppDropEndpointKind, token: &AppDropUploadToken, expect_size: u64) -> IntegrationResult {
    let secret = token.expose();
    let done = async {
        if !pill_proto::integrations_exec::appdrop_drop_id_ok(drop_id) {
            return Err("that is not an AppDrop drop's id".to_owned());
        }
        pill_proto::integrations_exec::appdrop_token_check(secret)?;
        let build = contained(&runner.data, path, within)?;
        let package = package_dir(runner)?;
        let request = json!({
            "op": "upload",
            "package_dir": package,
            "path": build.path,
            "max_bytes": APPDROP_MAX_BYTES,
            "expect_dev": build.dev.to_string(),
            "expect_ino": build.ino.to_string(),
            "drop_id": drop_id,
            "endpoint": endpoint.as_str(),
            "token": secret,
            "expect_size": expect_size,
        });
        let result = run_driver(runner, request, Some(secret), Duration::from_millis(UPLOAD_MS)).await?;
        let size_bytes = result.get("size_bytes").and_then(Value::as_u64).ok_or("AppDrop's driver did not say what it uploaded")?;
        let clean = |key: &str| result.get(key).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty() && v.len() <= 200 && !v.chars().any(char::is_control)).map(|v| scrub_token(v, Some(secret)));
        Ok(IntegrationResult::AppDropUploaded { size_bytes, name: clean("name"), has_icon: result.get("has_icon").and_then(Value::as_bool), artifact_type: clean("artifact_type") })
    }
    .await;
    match done {
        Ok(result) => result,
        Err(why) => IntegrationResult::Refused { reason: scrub_token(&runner.redact(&why), Some(secret)) },
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-appdrop-{name}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(dir).unwrap()
    }

    fn within(dir: &Path) -> Vec<String> {
        vec![dir.to_string_lossy().into_owned()]
    }

    #[test]
    fn a_build_is_read_only_inside_the_callers_folders() {
        let data = scratch("data");
        let work = scratch("work");
        let other = scratch("other");
        std::fs::write(work.join("App.ipa"), b"PK").unwrap();
        std::fs::write(other.join("Secret.ipa"), b"PK").unwrap();
        let ok = contained(&data, &work.join("App.ipa").to_string_lossy(), &within(&work)).unwrap();
        assert_eq!(ok.path, work.join("App.ipa"));
        // The identity it was checked at: the file's own (dev, ino).
        {
            use std::os::unix::fs::MetadataExt;
            let meta = std::fs::metadata(work.join("App.ipa")).unwrap();
            assert_eq!((ok.dev, ok.ino), (meta.dev(), meta.ino()));
        }
        // Outside every folder named.
        assert!(contained(&data, &other.join("Secret.ipa").to_string_lossy(), &within(&work)).is_err());
        // Climbing out, by name.
        let climb = format!("{}/../{}/Secret.ipa", work.display(), other.file_name().unwrap().to_string_lossy());
        assert!(contained(&data, &climb, &within(&work)).unwrap_err().contains(".."));
        // A link inside the folder that leads out of it.
        std::os::unix::fs::symlink(other.join("Secret.ipa"), work.join("Link.ipa")).unwrap();
        assert!(contained(&data, &work.join("Link.ipa").to_string_lossy(), &within(&work)).is_err());
        // Not a full path; nothing named at all; no folder named.
        assert!(contained(&data, "App.ipa", &within(&work)).is_err());
        assert!(contained(&data, "  ", &within(&work)).is_err());
        assert!(contained(&data, &work.join("App.ipa").to_string_lossy(), &[]).is_err());
        // A kind of file AppDrop does not take.
        std::fs::write(work.join("notes.txt"), b"x").unwrap();
        assert!(contained(&data, &work.join("notes.txt").to_string_lossy(), &within(&work)).unwrap_err().contains(".ipa"));
        // A folder that is not an app bundle.
        std::fs::create_dir(work.join("Build")).unwrap();
        assert!(contained(&data, &work.join("Build").to_string_lossy(), &within(&work)).is_err());
    }

    #[test]
    fn a_build_larger_than_appdrops_limit_is_refused() {
        let data = scratch("data");
        let work = scratch("big");
        let file = std::fs::File::create(work.join("Big.apk")).unwrap();
        file.set_len(APPDROP_MAX_BYTES + 1).unwrap();
        assert!(contained(&data, &work.join("Big.apk").to_string_lossy(), &within(&work)).unwrap_err().contains("500 MB"));
        let file = std::fs::File::create(work.join("Edge.apk")).unwrap();
        file.set_len(APPDROP_MAX_BYTES).unwrap();
        assert!(contained(&data, &work.join("Edge.apk").to_string_lossy(), &within(&work)).is_ok());
    }

    #[test]
    fn an_app_bundle_whose_links_lead_out_of_it_is_refused() {
        let data = scratch("data");
        let work = scratch("bundle");
        let outside = scratch("outside");
        std::fs::write(outside.join("secret"), b"x").unwrap();
        let app = work.join("Demo.app");
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::write(app.join("Contents/Info.plist"), b"<plist/>").unwrap();
        // A link that stays inside the bundle (as frameworks' `Current` do).
        std::os::unix::fs::symlink("Info.plist", app.join("Contents/Current")).unwrap();
        assert!(contained(&data, &app.to_string_lossy(), &within(&work)).is_ok());
        std::os::unix::fs::symlink(outside.join("secret"), app.join("Contents/MacOS/escape")).unwrap();
        assert!(contained(&data, &app.to_string_lossy(), &within(&work)).unwrap_err().contains("leads out"));
        std::fs::remove_file(app.join("Contents/MacOS/escape")).unwrap();
        std::os::unix::fs::symlink(work.join("nowhere"), app.join("Contents/MacOS/dangling")).unwrap();
        assert!(contained(&data, &app.to_string_lossy(), &within(&work)).unwrap_err().contains("nowhere"));
    }

    #[test]
    fn appdrops_runs_never_carry_an_origin_a_key_or_a_conversation() {
        let mut env: BTreeMap<String, String> = RESERVED_ENV.iter().map(|name| ((*name).to_owned(), "x".to_owned())).collect();
        env.insert("APPDROP_HOME".into(), "/p".into());
        env.insert("PATH".into(), "/bin".into());
        let mut other = env.clone();
        strip_env("appdrop", &mut env);
        assert_eq!(env.keys().cloned().collect::<Vec<_>>(), vec!["APPDROP_HOME".to_owned(), "PATH".to_owned()]);
        let mut by_manifest_id = other.clone();
        strip_env(APPDROP_PLUGIN_ID, &mut by_manifest_id);
        assert_eq!(by_manifest_id, env);
        // Any other integration's environment is its own.
        let before = other.clone();
        strip_env("github", &mut other);
        assert_eq!(other, before);
    }

    #[test]
    fn a_token_is_scrubbed_from_what_is_said_and_long_words_are_cut() {
        let said = scrub_token("PUT failed: bad token tok/en+1 (tok%2Fen%2B1)", Some("tok/en+1"));
        assert!(!said.contains("tok/en+1") && !said.contains("tok%2Fen%2B1"), "{said}");
        assert_eq!(said.matches("[REDACTED]").count(), 2);
        assert!(scrub_token(&"x".repeat(5000), None).chars().count() <= ERROR_MOST + 1);
    }

    #[test]
    fn only_the_pinned_package_in_the_nodes_own_installs_is_used() {
        let data = scratch("pkg");
        let runner = Runner { data: data.clone(), path: std::ffi::OsString::from("/usr/bin:/bin"), clipboard: crate::integrations::Clipboard::Unavailable, mcp: None };
        assert!(package_dir(&runner).unwrap_err().contains("not installed"));
        let package = runner.install_dir(APPDROP_PLUGIN_ID, APPDROP_VERSION).unwrap().join("node_modules").join(APPDROP_PACKAGE);
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(package.join("package.json"), br#"{"name":"appdrop","version":"0.15.0"}"#).unwrap();
        assert!(package_dir(&runner).unwrap_err().contains(APPDROP_VERSION));
        std::fs::write(package.join("package.json"), br#"{"name":"appdrop","version":"0.14.1"}"#).unwrap();
        assert_eq!(package_dir(&runner).unwrap(), std::fs::canonicalize(&package).unwrap());
        // A package folder that is a link out of the version's folder.
        let elsewhere = scratch("elsewhere");
        std::fs::write(elsewhere.join("package.json"), br#"{"name":"appdrop","version":"0.14.1"}"#).unwrap();
        std::fs::remove_dir_all(&package).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &package).unwrap();
        assert!(package_dir(&runner).unwrap_err().contains("leads out"));
    }

    #[test]
    fn what_the_driver_says_is_held_to_a_builds_fields() {
        let good = json!({ "name": "Demo", "bundle_id": "dev.demo", "platform": "ios", "version": "7", "short_version": "1.2", "icon_base64": "iVBORw0KGgo=", "artifact_type": "ipa", "vision_os": false, "size_bytes": 1234, "filename": "Demo.ipa", "default_label": "main", "warnings": ["Removed 1 Mac metadata file(s) that iOS would refuse."] });
        let meta = metadata_of(&good).unwrap();
        assert_eq!((meta.platform.as_str(), meta.size_bytes, meta.short_version.as_deref()), ("ios", 1234, Some("1.2")));
        for (key, bad) in [("platform", json!("windows")), ("artifact_type", json!("exe")), ("size_bytes", json!(0)), ("size_bytes", json!(APPDROP_MAX_BYTES + 1)), ("name", json!("")), ("bundle_id", json!("a\u{0}b"))] {
            let mut said = good.clone();
            said[key] = bad;
            assert!(metadata_of(&said).is_err(), "{key}");
        }
        let mut odd_icon = good.clone();
        odd_icon["icon_base64"] = json!("not base64!");
        assert_eq!(metadata_of(&odd_icon).unwrap().icon_base64, None);
    }

    /// A zip of stored entries, as an `.ipa` is laid out.
    fn stored_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let (mut locals, mut centrals) = (Vec::new(), Vec::new());
        for (name, data) in files {
            let mut crc = flate2::Crc::new();
            crc.update(data);
            let (crc, size, name_len) = (crc.sum(), u32::try_from(data.len()).unwrap(), u16::try_from(name.len()).unwrap());
            let offset = u32::try_from(locals.len()).unwrap();
            locals.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            locals.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            for word in [crc, size, size] {
                locals.extend_from_slice(&word.to_le_bytes());
            }
            locals.extend_from_slice(&name_len.to_le_bytes());
            locals.extend_from_slice(&[0, 0]);
            locals.extend_from_slice(name.as_bytes());
            locals.extend_from_slice(data);
            centrals.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            centrals.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            for word in [crc, size, size] {
                centrals.extend_from_slice(&word.to_le_bytes());
            }
            centrals.extend_from_slice(&name_len.to_le_bytes());
            centrals.extend_from_slice(&[0; 12]);
            centrals.extend_from_slice(&offset.to_le_bytes());
            centrals.extend_from_slice(name.as_bytes());
        }
        let count = u16::try_from(files.len()).unwrap();
        let (dir_len, dir_at) = (u32::try_from(centrals.len()).unwrap(), u32::try_from(locals.len()).unwrap());
        let mut out = locals;
        out.extend_from_slice(&centrals);
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&dir_len.to_le_bytes());
        out.extend_from_slice(&dir_at.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out
    }

    /// A stand-in for appdrop@0.14.1 in this node's own install of it, as
    /// much as the driver imports: an .ipa's Info.plist read from its
    /// stored entry, no Finder metadata to strip, no git branch.
    fn stub_package(runner: &Runner) {
        let package = runner.install_dir(APPDROP_PLUGIN_ID, APPDROP_VERSION).unwrap().join("node_modules").join(APPDROP_PACKAGE);
        std::fs::create_dir_all(&package).unwrap();
        std::fs::write(package.join("package.json"), br#"{"name":"appdrop","version":"0.14.1","type":"module"}"#).unwrap();
        std::fs::write(
            package.join("artifact-types.mjs"),
            r#"export function artifactType(app) { return app?.artifactType ?? "ipa"; }
export function fileArtifactType(name) { if (/\.ipa$/i.test(name)) return "ipa"; throw new Error("the stand-in reads .ipa builds alone"); }
"#,
        )
        .unwrap();
        std::fs::write(
            package.join("lib.mjs"),
            r#"export function stripMacMetadata(buffer) { return { buffer, removed: [] }; }
export function summarizeApp(buffer) {
  const text = buffer.toString("latin1");
  if (!text.includes("Payload/Demo.app/Info.plist")) throw new Error("no Payload/<App>.app/Info.plist");
  const info = {};
  for (const [, key, value] of text.matchAll(/<key>([^<]*)<\/key>\s*<string>([^<]*)<\/string>/g)) info[key] = value;
  return { name: info.CFBundleDisplayName, bundleId: info.CFBundleIdentifier, version: info.CFBundleVersion, shortVersion: info.CFBundleShortVersionString ?? null, icon: null };
}
export async function gitBranch() { return null; }
"#,
        )
        .unwrap();
    }

    /// Review 2 M4: the `(dev, ino)` the node checks a build at
    /// ([`contained`], `symlink_metadata`) is the very one the driver holds
    /// its handle to (`fh.stat({ bigint: true })`): a real tiny .ipa read
    /// end to end through `node appdrop-driver.mjs` and the pinned
    /// package's place, when Node.js is here; and an identity off by one is
    /// refused, so the match is no accident.
    #[tokio::test]
    async fn the_nodes_build_identity_is_the_drivers_on_the_same_file() {
        let path = std::env::var_os("PATH").unwrap_or_default();
        if super::super::on_path(&path, "node").is_none() {
            eprintln!("skipped: Node.js is not on the PATH");
            return;
        }
        let data = scratch("e2e");
        let work = scratch("e2ework");
        let runner = Runner { data: data.clone(), path, clipboard: crate::integrations::Clipboard::Unavailable, mcp: None };
        stub_package(&runner);
        let plist = br#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>dev.pill.demo</string>
  <key>CFBundleDisplayName</key><string>Demo</string>
  <key>CFBundleVersion</key><string>42</string>
  <key>CFBundleShortVersionString</key><string>1.2.3</string>
</dict></plist>"#;
        let ipa = stored_zip(&[("Payload/Demo.app/Info.plist", &plist[..]), ("Payload/Demo.app/Demo", &b"\x7fELF demo"[..])]);
        let file = work.join("Demo.ipa");
        std::fs::write(&file, &ipa).unwrap();
        match inspect(&runner, &file.to_string_lossy(), &within(&work)).await {
            IntegrationResult::AppDropInspected(meta) => {
                assert_eq!((meta.name.as_str(), meta.bundle_id.as_str(), meta.platform.as_str(), meta.version.as_str()), ("Demo", "dev.pill.demo", "ios", "42"));
                assert_eq!((meta.short_version.as_deref(), meta.artifact_type.as_str(), meta.filename.as_str()), (Some("1.2.3"), "ipa", "Demo.ipa"));
                assert_eq!(meta.size_bytes, u64::try_from(ipa.len()).unwrap());
            }
            other => panic!("the driver refused the node's own identity of the build: {other:?}"),
        }
        // The same request with the inode the node did not check: refused.
        let build = contained(&runner.data, &file.to_string_lossy(), &within(&work)).unwrap();
        let request = json!({ "op": "inspect", "package_dir": package_dir(&runner).unwrap(), "path": build.path, "max_bytes": APPDROP_MAX_BYTES, "expect_dev": build.dev.to_string(), "expect_ino": (build.ino + 1).to_string() });
        let refused = run_driver(&runner, request, None, Duration::from_millis(INSPECT_MS)).await.unwrap_err();
        assert!(refused.contains("changed since it was checked"), "{refused}");
    }

    /// The driver's file is tried again before a run is refused for it, off
    /// Tokio: another first run may have it open (Windows).
    #[tokio::test]
    async fn a_driver_that_cannot_be_written_is_tried_again_off_tokio() {
        let data = scratch("retry");
        let runner = Runner { data: data.clone(), path: std::ffi::OsString::new(), clipboard: crate::integrations::Clipboard::Unavailable, mcp: None };
        std::fs::create_dir_all(runner.data.join(super::super::DIR).join(super::super::uber_guard::RUNTIME).join(driver_name())).unwrap();
        let refused = super::super::uber_guard::retried_off_tokio(run_driver(&runner, json!({}), None, Duration::from_secs(5))).await.unwrap_err();
        assert!(refused.starts_with("AppDrop's driver could not be written"), "{refused}");
        let _ = std::fs::remove_dir_all(data);
    }

    /// The driver itself, run as the node runs it, when Node.js is here:
    /// refused before any network for a build outside the folders named,
    /// and for an install that is not there.
    #[tokio::test]
    async fn an_inspect_outside_the_callers_folders_never_reaches_the_driver() {
        let data = scratch("run");
        let work = scratch("runwork");
        std::fs::write(work.join("App.ipa"), b"PK").unwrap();
        let runner = Runner { data: data.clone(), path: std::env::var_os("PATH").unwrap_or_default(), clipboard: crate::integrations::Clipboard::Unavailable, mcp: None };
        match inspect(&runner, &work.join("App.ipa").to_string_lossy(), &[data.to_string_lossy().into_owned()]).await {
            IntegrationResult::Refused { reason } => assert!(reason.contains("outside") || reason.contains("not a build"), "{reason}"),
            other => panic!("{other:?}"),
        }
        match inspect(&runner, &work.join("App.ipa").to_string_lossy(), &within(&work)).await {
            IntegrationResult::Refused { reason } => assert!(reason.contains("not installed"), "{reason}"),
            other => panic!("{other:?}"),
        }
        let token = AppDropUploadToken::new("secret-token-123").unwrap();
        match upload(&runner, &work.join("App.ipa").to_string_lossy(), &within(&work), "abcde12345", AppDropEndpointKind::Ipa, &token, 2).await {
            IntegrationResult::Refused { reason } => assert!(!reason.contains("secret-token-123"), "{reason}"),
            other => panic!("{other:?}"),
        }
        match upload(&runner, &work.join("App.ipa").to_string_lossy(), &within(&work), "../../etc", AppDropEndpointKind::Ipa, &token, 2).await {
            IntegrationResult::Refused { reason } => assert!(reason.contains("drop's id"), "{reason}"),
            other => panic!("{other:?}"),
        }
    }
}
