//! Shell updates: rare, and nothing to look at. At most once a day the
//! signed manifest of the shell's channel ([`release_channel`]:
//! `PILL_RELEASE_CHANNEL`, `stable` unless said) is fetched and checked as
//! every install checks it ([`pill_release::TrustState`], kept in the app's
//! data folder: signature by that channel's own root, channel, expiry,
//! sequence, no downgrade). A newer desktop build for this
//! system is downloaded, its size and SHA-256 checked, and staged under
//! `shell-update/<version>/`, folders and files this user's alone, with the
//! signed manifest it came by. Before it is used the manifest's signature is
//! checked again and the build against it, so what is applied is what was
//! signed, whatever became of the folder meanwhile. It replaces the app after
//! the next quit:
//!
//! - macOS: a small helper waits for the app to exit, then swaps `Pill.app`
//!   for the staged one (renames on one volume), once `codesign` says it is
//!   whole and signed by the same team as the app it replaces.
//! - Linux AppImage: the same helper swaps the file `$APPIMAGE` names.
//! - Linux .deb and .rpm: left staged; their package manager updates them.
//!
//! The old app is kept beside the new one (`.<name>.pill-old`) until the new
//! one's first launch has its hub up and through the watchdog's probation
//! (a new hub runs on probation after a snapshot of its databases). If it
//! does not come up, the old app is put back and started again; the
//! watchdog has put the databases back already.
//!
//! The hub, its node and the web app update apart from this (Settings, the
//! hub's own updates): the shell only changes when its WebView side does.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use pill_release::manifest::{this_arch, this_os};
use pill_release::trust::{verify_file, write_atomic};
use pill_release::{Artifact, Check, Manifest, TrustState, Version};

/// Where each channel's manifest is published (`channels/<channel>.json`).
pub const RELEASES_BASE: &str = "https://releases.pill.dev";
/// The channel the shell follows unless `PILL_RELEASE_CHANNEL` says another.
pub const DEFAULT_CHANNEL: &str = pill_release::keys::STABLE_CHANNEL;
pub const EVERY: u64 = 86_400;
/// The largest manifest read: it is a page of text.
const MANIFEST_MAX: u64 = 1 << 20;

/// The shell's own version.
pub fn current() -> &'static str {
    option_env!("PILL_DESKTOP_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
}

/// The release channel the shell takes updates from: `PILL_RELEASE_CHANNEL`,
/// `stable` unless said. A channel this build has no root for is an error,
/// never a fallback to another channel.
pub fn release_channel() -> Result<String, String> {
    channel_from(std::env::var("PILL_RELEASE_CHANNEL").ok().as_deref())
}

/// [`release_channel`] of a given setting.
pub fn channel_from(given: Option<&str>) -> Result<String, String> {
    let channel = given.map(str::trim).filter(|c| !c.is_empty()).unwrap_or(DEFAULT_CHANNEL);
    if !pill_release::keys::CHANNELS.contains(&channel) {
        return Err(format!("PILL_RELEASE_CHANNEL `{channel}` is not one of {}", pill_release::keys::CHANNELS.join(", ")));
    }
    Ok(channel.to_owned())
}

/// The manifest of `channel`'s newest release.
pub fn channel_url(channel: &str) -> String {
    format!("{RELEASES_BASE}/channels/{channel}.json")
}

/// Whether a check is due: none yet, a day since the last, or a clock that
/// went back.
pub fn due(last: Option<u64>, now: u64) -> bool {
    match last {
        None => true,
        Some(last) => now < last || now - last >= EVERY,
    }
}

/// The desktop build for a system: its own arch, else macOS's universal one.
pub fn pick<'a>(manifest: &'a Manifest, os: &str, arch: &str) -> Option<&'a Artifact> {
    manifest.artifact(os, arch, "desktop").or_else(|| (os == "macos").then(|| manifest.artifact("macos", "universal", "desktop")).flatten())
}

#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    UpToDate,
    Stage(Artifact),
}

/// The check, without the network: the manifest's bytes and signature
/// against the kept state, for `channel` alone (its own root, its own
/// sequence floor).
#[allow(clippy::too_many_arguments)]
pub fn decide(state: &TrustState, channel: &str, bytes: &[u8], sig: &str, now: u64, current: &str, os: &str, arch: &str) -> Result<(Manifest, Decision), pill_release::Error> {
    let manifest = state.verify(bytes, &[sig.to_owned()], &Check { channel, now, current: Some(current), allow_downgrade: false })?;
    if Version::parse(&manifest.version)? <= Version::parse(current)? {
        return Ok((manifest, Decision::UpToDate));
    }
    let artifact = pick(&manifest, os, arch).cloned().ok_or_else(|| pill_release::Error::Malformed(format!("release {} has no desktop build for {os} {arch}", manifest.version)))?;
    Ok((manifest, Decision::Stage(artifact)))
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// The `User-Agent` the shell sends where releases are published (the
/// channel manifests and the desktop builds): `pill-desktop/<version>`, the
/// release alone, as `pill-hub` sends its own (`release_user_agent` in
/// `crates/hub/src/release.rs`, the same rules). A leading `v` or `V` goes,
/// build metadata (`+…`) is dropped, and so is a commit in the pre-release
/// (12 or more hex digits, either case, `git describe`'s `g` before them or
/// not) with everything after it, a `.dirty` behind it too. A pre-release
/// that names no such commit (`-dirty`, `-abc1234`) is kept as it is. A
/// version that is no release's sends `pill-desktop` alone.
pub fn release_user_agent(version: &str) -> String {
    let version = version.trim().trim_start_matches(['v', 'V']).trim();
    let release = version.split_once('+').map_or(version, |(release, _)| release).trim();
    // A commit left in a pre-release (`0.2.0-1a2b3c4d5e6f.dirty`,
    // `0.2.0-rc.1-1a2b3c4d5e6f`): it and all after it go.
    let release = match release.split_once('-') {
        Some((core, pre)) => match without_commit(pre) {
            "" => core.to_owned(),
            pre => format!("{core}-{pre}"),
        },
        None => release.to_owned(),
    };
    let token = !release.is_empty() && release.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    if token && Version::parse(&release).is_ok() {
        format!("pill-desktop/{release}")
    } else {
        "pill-desktop".to_owned()
    }
}

/// A pre-release up to the first commit it names, and the `.` or `-`
/// before it: `rc.1-1a2b3c4d5e6f.dirty` is `rc.1`.
fn without_commit(pre: &str) -> &str {
    let mut start: usize = 0;
    for part in pre.split(['.', '-']) {
        if looks_like_commit(part) {
            return &pre[..start.saturating_sub(1)];
        }
        start += part.len() + 1;
    }
    pre
}

/// A commit as a build names one (`--short=12`) or longer: 12 or more hex
/// digits, either case, `git describe`'s `g` before them or not.
fn looks_like_commit(part: &str) -> bool {
    let hex = part.strip_prefix('g').unwrap_or(part);
    hex.len() >= 12 && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Every request to the release mirror (manifests, signatures, builds)
/// carries [`release_user_agent`] of [`current`].
fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().user_agent(&release_user_agent(current())).timeout_connect(Duration::from_secs(20)).timeout_read(Duration::from_secs(60)).redirects(5).https_only(true).build()
}

fn get(url: &str, max: u64) -> Result<Vec<u8>, String> {
    if !url.starts_with("https://") {
        return Err(format!("{url} is not https"));
    }
    let resp = agent().get(url).call().map_err(|e| format!("{url}: {e}"))?;
    let mut out = Vec::new();
    resp.into_reader().take(max + 1).read_to_end(&mut out).map_err(|e| format!("{url}: {e}"))?;
    if out.len() as u64 > max {
        return Err(format!("{url} is larger than {max} bytes"));
    }
    Ok(out)
}

fn download(url: &str, to: &Path, size: u64) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err(format!("{url} is not https"));
    }
    let resp = agent().get(url).call().map_err(|e| format!("{url}: {e}"))?;
    let mut file = create_private(to)?;
    std::io::copy(&mut resp.into_reader().take(size + 1), &mut file).map_err(|e| format!("{url}: {e}"))?;
    file.sync_all().map_err(|e| e.to_string())
}

/// A new file of this user's alone (`0600`; on Windows its folder's own access list is the user's alone). One left there
/// by a download cut off is taken away first: never written into, nor through a link.
fn create_private(path: &Path) -> Result<std::fs::File, String> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
        _ => {}
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path).map_err(|e| e.to_string())
}

/// Keeps `bytes` at `path`, whole or not at all, for this user alone.
fn keep_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    write_atomic(path, bytes).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn folder(data: &Path) -> PathBuf {
    data.join("shell-update")
}

/// The env that turns the hub's own release checks off (`0`), which turns
/// the shell's off too: one variable quiets both during a benchmark or an
/// offline run.
pub const RELEASE_CHECK_MS_ENV: &str = "PILL_HUB_RELEASE_CHECK_MS";

/// Whether [`RELEASE_CHECK_MS_ENV`]'s value turns background checks off:
/// a number that is 0, read as `pill-hub` reads it (trimmed, a `u64`), so
/// `0`, ` 0 ` and `00` do and nothing else (unset, empty, another number,
/// a word) does.
pub fn background_checks_disabled(given: Option<&str>) -> bool {
    given.and_then(|value| value.trim().parse::<u64>().ok()) == Some(0)
}

/// Runs a due check in the background; failures go to the log only. With
/// `PILL_HUB_RELEASE_CHECK_MS=0`, none: no thread, nothing fetched.
pub fn check_in_background(data: PathBuf) {
    if background_checks_disabled(std::env::var(RELEASE_CHECK_MS_ENV).ok().as_deref()) {
        return;
    }
    std::thread::spawn(move || {
        let checked = release_channel().and_then(|channel| check(&data, &channel, &channel_url(&channel)));
        if let Err(err) = checked {
            eprintln!("pill-desktop: shell update: {err}");
        }
    });
}

pub fn check(data: &Path, channel: &str, url: &str) -> Result<(), String> {
    let pinned = pill_release::keys::pinned_root_for(channel).map_err(|e| e.to_string())?;
    let dir = folder(data);
    std::fs::create_dir_all(data).map_err(|e| e.to_string())?;
    crate::files_native::ensure_private_dir(&dir)?;
    let now = now_secs();
    // Each channel's own day: a switch of tracks looks at once.
    let last_check = dir.join(last_check_file(channel));
    let last = std::fs::read_to_string(&last_check).ok().and_then(|t| t.trim().parse().ok());
    if !due(last, now) {
        return Ok(());
    }
    // Kept before the fetch: a mirror that fails is not asked again today.
    keep_private(&last_check, format!("{now}\n").as_bytes())?;
    let state_path = dir.join("trust.json");
    // The channel's own root, reconciled with its own pin.
    let mut state = TrustState::load_channel_with(&state_path, channel, &pinned).map_err(|e| e.to_string())?;
    let bytes = get(url, MANIFEST_MAX)?;
    let sig = String::from_utf8(get(&format!("{url}.sig"), MANIFEST_MAX)?).map_err(|_| "the signature is not text")?;
    let (manifest, decision) = decide(&state, channel, &bytes, &sig, now, current(), this_os(), this_arch()).map_err(|e| format!("refused: {e} [{}]", e.code()))?;
    if let Decision::Stage(artifact) = decision {
        stage(&dir, channel, &manifest.version, &artifact, &Signed { manifest: &bytes, signature: &sig })?;
    }
    state.accept(&manifest, &bytes);
    state.save(&state_path).map_err(|e| e.to_string())
}

/// When `channel` was last checked: `last-check` for `stable` (as it
/// always was), `last-check-<channel>` for another.
fn last_check_file(channel: &str) -> String {
    if channel == pill_release::keys::STABLE_CHANNEL {
        "last-check".into()
    } else {
        format!("last-check-{channel}")
    }
}

/// A manifest as it was fetched, and its signature.
struct Signed<'a> {
    manifest: &'a [u8],
    signature: &'a str,
}

/// The signed manifest a staged build came by, kept beside it.
const MANIFEST_FILE: &str = "manifest.json";
const SIGNATURE_FILE: &str = "manifest.json.sig";

fn stage(dir: &Path, channel: &str, version: &str, artifact: &Artifact, signed: &Signed) -> Result<(), String> {
    let at = dir.join(version);
    crate::files_native::ensure_private_dir(&at)?;
    let file = at.join(&artifact.name);
    let ready = at.join("ready.json");
    let keep = || {
        keep_private(&at.join(MANIFEST_FILE), signed.manifest)?;
        keep_private(&at.join(SIGNATURE_FILE), signed.signature.as_bytes())?;
        let said = serde_json::json!({ "version": version, "channel": channel, "name": artifact.name, "sha256": artifact.sha256, "size": artifact.size });
        keep_private(&ready, said.to_string().as_bytes())
    };
    // There already, and still what was signed: only what says so is kept anew (a shell before this one kept no manifest).
    if ready.is_file() && verify_file(&file, artifact).is_ok() {
        return keep();
    }
    let part = at.join(format!("{}.part", artifact.name));
    let mut last_err = String::from("no place to download it from");
    for url in std::iter::once(&artifact.url).chain(artifact.mirrors.iter()) {
        match download(url, &part, artifact.size).and_then(|_| verify_file(&part, artifact).map_err(|e| e.to_string())) {
            Ok(()) => {
                std::fs::rename(&part, &file).map_err(|e| e.to_string())?;
                return keep();
            }
            Err(err) => {
                let _ = std::fs::remove_file(&part);
                last_err = err;
            }
        }
    }
    Err(last_err)
}

/// A staged build, checked and ready to be swapped in.
#[derive(Debug, PartialEq, Eq)]
pub struct Staged {
    pub version: String,
    pub file: PathBuf,
    pub sha256: String,
}

/// A staged build of `channel` newer than this one for this system, checked
/// again before it is used: the manifest kept beside it is signed by the
/// channel's root as `state` holds it now, and the build is the one that
/// manifest names, byte for byte. What `ready.json` says only finds them. A
/// build staged for another channel (before a switch of tracks) is never
/// swapped in, nor is one with no manifest (a shell before this one staged it;
/// the next check keeps one).
pub fn staged(data: &Path, channel: &str, state: &TrustState, os: &str, arch: &str) -> Option<Staged> {
    let mut best: Option<(Version, Staged)> = None;
    for entry in std::fs::read_dir(folder(data)).ok()?.flatten() {
        // A folder itself, never a link to one.
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let at = entry.path();
        let read = |name: &str| std::fs::read(at.join(name)).ok();
        let Some(ready) = read("ready.json").and_then(|text| serde_json::from_slice::<serde_json::Value>(&text).ok()) else { continue };
        if ready["channel"].as_str().unwrap_or(pill_release::keys::STABLE_CHANNEL) != channel {
            continue;
        }
        let (Some(bytes), Some(signature)) = (read(MANIFEST_FILE), read(SIGNATURE_FILE).and_then(|sig| String::from_utf8(sig).ok())) else { continue };
        let Ok(manifest) = state.verify_pinned(channel, &bytes, &[signature]) else { continue };
        let Ok(version) = Version::parse(&manifest.version) else { continue };
        if entry.file_name().to_str() != Some(&manifest.version) || Version::parse(current()).is_ok_and(|now| version <= now) {
            continue;
        }
        let Some(artifact) = pick(&manifest, os, arch) else { continue };
        if artifact.name.contains(['/', '\\']) {
            continue;
        }
        let file = at.join(&artifact.name);
        if best.as_ref().is_some_and(|(b, _)| version <= *b) || verify_file(&file, artifact).is_err() {
            continue;
        }
        best = Some((version, Staged { version: manifest.version.clone(), file, sha256: artifact.sha256.clone() }));
    }
    best.map(|(_, staged)| staged)
}

/// What the swap replaces on this system, if the shell can replace itself.
pub fn swap_target() -> Option<PathBuf> {
    match this_os() {
        "macos" => {
            // …/Pill.app/Contents/MacOS/pill-desktop
            let exe = std::env::current_exe().ok()?;
            let app = exe.parent()?.parent()?.parent()?.to_path_buf();
            app.extension().is_some_and(|e| e == "app").then_some(app)
        }
        "linux" => std::env::var_os("APPIMAGE").map(PathBuf::from),
        _ => None,
    }
}

/// The helper that swaps after this process exits: `sh -c <script> pill-swap <pid> <tarball> <target> <stage dir> <sha-256> <requirement>`.
/// The old app is kept as `.<name>.pill-old` beside the new one, for
/// [`settle`] to drop once the new one has come up, or to put back.
///
/// The tarball is checked again as it is unpacked (the wait for the exit may
/// be long), and the new app, in the place it is renamed from, against the
/// code requirement when there is one ([`requirement_for`]). A build that
/// fails either is dropped, the app left as it is; the next check stages anew.
/// The requirement is an argument of its own: it starts with the `=` that says
/// it is one and not a file, and `-R=` would add another, which `codesign`
/// cannot read, so no signed app would ever be swapped in.
pub const SWAP_SCRIPT: &str = r#"set -eu
pid="$1" tarball="$2" target="$3" stage="$4" sum="$5" requirement="$6"
while kill -0 "$pid" 2>/dev/null; do sleep 0.2; done
got="$({ shasum -a 256 "$tarball" 2>/dev/null || sha256sum "$tarball"; } | cut -d ' ' -f 1)"
[ -n "$sum" ] && [ "$got" = "$sum" ] || { rm -rf "$stage"; exit 1; }
rm -rf "$stage/unpacked" && mkdir -p "$stage/unpacked"
tar -xzf "$tarball" -C "$stage/unpacked"
new="$stage/unpacked/$(basename "$target")"
[ -e "$new" ] || new="$(find "$stage/unpacked" -maxdepth 2 \( -name '*.app' -o -name '*.AppImage' \) | head -n 1)"
[ -n "$new" ] && [ -e "$new" ] || exit 1
dir="$(dirname "$target")"
old="$dir/.$(basename "$target").pill-old"
swap="$dir/.pill-swap.$$"
rm -rf "$swap" "$old" && cp -R "$new" "$swap"
if [ -n "$requirement" ] && ! /usr/bin/codesign --verify --deep --strict -R "$requirement" "$swap" 2>/dev/null; then
  rm -rf "$swap" "$stage"
  exit 1
fi
mv "$target" "$old"
mv "$swap" "$target"
rm -rf "$stage"
"#;

/// The bundle's identifier (`tauri.conf.json`), as its signature names it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const IDENTIFIER: &str = "dev.pill.app";

/// The code requirement a new app must meet to replace one `codesign -dvv`
/// describes as `said`: this app, signed by the same Apple team. None for one
/// signed by no team (a build made here, ad hoc or not signed): its signature
/// names nobody to hold the next one to.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn requirement_from(said: &str) -> Option<String> {
    let team = said.lines().find_map(|line| line.strip_prefix("TeamIdentifier="))?.trim();
    let real = team.len() == 10 && team.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    real.then(|| format!("=identifier \"{IDENTIFIER}\" and anchor apple generic and certificate leaf[subject.OU] = \"{team}\""))
}

/// [`requirement_from`] of the app at `target`, empty when it has none. An
/// error when its signature cannot be read: nothing is swapped in then.
#[cfg(target_os = "macos")]
fn requirement_for(target: &Path) -> Result<String, String> {
    let out = std::process::Command::new("/usr/bin/codesign").arg("-dvv").arg(target).output().map_err(|e| format!("codesign: {e}"))?;
    // `codesign -d` says it all on stderr.
    let said = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() && !said.contains("not signed at all") {
        return Err("this app's own signature could not be read".to_owned());
    }
    Ok(requirement_from(&said).unwrap_or_default())
}

#[cfg(not(target_os = "macos"))]
fn requirement_for(_target: &Path) -> Result<String, String> {
    Ok(String::new())
}

/// Where the old app waits while the new one is on probation.
pub fn old_of(target: &Path) -> PathBuf {
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    target.with_file_name(format!(".{name}.pill-old"))
}

/// The old app, when this is the first launch of a new one.
pub fn on_probation(target: &Path) -> Option<PathBuf> {
    let old = old_of(target);
    (old.exists() || old.is_symlink()).then_some(old)
}

/// Ends the probation: the old app is dropped when the new one came up,
/// else put back in its place (the new one kept nowhere).
pub fn settle(target: &Path, came_up: bool) -> Result<(), String> {
    let Some(old) = on_probation(target) else { return Ok(()) };
    let remove = |path: &Path| {
        if path.is_dir() && !path.is_symlink() {
            std::fs::remove_dir_all(path)
        } else if path.exists() || path.is_symlink() {
            std::fs::remove_file(path)
        } else {
            Ok(())
        }
    };
    if came_up {
        return remove(&old).map_err(|e| format!("{}: {e}", old.display()));
    }
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let failed = target.with_file_name(format!(".{name}.pill-failed"));
    remove(&failed).map_err(|e| e.to_string())?;
    std::fs::rename(target, &failed).map_err(|e| format!("{}: {e}", target.display()))?;
    if let Err(err) = std::fs::rename(&old, target) {
        let _ = std::fs::rename(&failed, target);
        return Err(format!("{}: {err}", old.display()));
    }
    let _ = remove(&failed);
    Ok(())
}

/// Starts the app at `target` again, apart from this process.
pub fn relaunch(target: &Path) -> Result<(), String> {
    let mut command = if this_os() == "macos" {
        let mut c = std::process::Command::new("open");
        c.arg("-n").arg(target);
        c
    } else {
        std::process::Command::new(target)
    };
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("{}: {e}", target.display()))
}

/// On quit: hands a staged build to the swap helper.
pub fn apply_on_quit(data: &Path) {
    let channel = match release_channel() {
        Ok(channel) => channel,
        Err(err) => {
            eprintln!("pill-desktop: no staged build is applied: {err}");
            return;
        }
    };
    let state = pill_release::keys::pinned_root_for(&channel).and_then(|pinned| TrustState::load_channel_with(&folder(data).join("trust.json"), &channel, &pinned));
    let state = match state {
        Ok(state) => state,
        Err(err) => {
            eprintln!("pill-desktop: no staged build is applied: {err}");
            return;
        }
    };
    let Some(Staged { version, file: tarball, sha256 }) = staged(data, &channel, &state, this_os(), this_arch()) else { return };
    let Some(target) = swap_target() else {
        eprintln!("pill-desktop: {version} is staged; this install is updated by its package manager");
        return;
    };
    let Some(stage) = tarball.parent() else { return };
    let requirement = match requirement_for(&target) {
        Ok(requirement) => requirement,
        Err(err) => {
            eprintln!("pill-desktop: {version} is not applied: {err}");
            return;
        }
    };
    let spawned = std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(SWAP_SCRIPT)
        .arg("pill-swap")
        .arg(std::process::id().to_string())
        .arg(&tarball)
        .arg(&target)
        .arg(stage)
        .arg(sha256)
        .arg(requirement)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Err(err) = spawned {
        eprintln!("pill-desktop: could not start the swap to {version}: {err}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_release::keys::test;
    use pill_release::manifest::ProtocolRange;
    use pill_release::sshsig::sign_ed25519;

    /// The shell names its release and nothing else to the mirror: no
    /// build metadata, no commit, no `.dirty`.
    #[test]
    fn user_agent_names_the_release_alone() {
        for (version, agent) in [
            ("1.0.0", "pill-desktop/1.0.0"),
            ("v1.0.0", "pill-desktop/1.0.0"),
            ("V1.0.0", "pill-desktop/1.0.0"),
            (" 1.0.0\n", "pill-desktop/1.0.0"),
            ("0.1.0", "pill-desktop/0.1.0"),
            ("1.0.1-redpill.2", "pill-desktop/1.0.1-redpill.2"),
            ("0.3.0-rc.1", "pill-desktop/0.3.0-rc.1"),
            ("1.0.0+abc.123", "pill-desktop/1.0.0"),
            ("1.0.1-redpill.2+1a2b3c4d5e6f", "pill-desktop/1.0.1-redpill.2"),
            ("1.0.0-rc.1-1a2b3c4d5e6f.dirty", "pill-desktop/1.0.0-rc.1"),
            ("1.0.0-g1a2b3c4d5e6f", "pill-desktop/1.0.0"),
            ("1.0.0-1a2b3c4d5e6f", "pill-desktop/1.0.0"),
            ("1.0.0-1A2B3C4D5E6F", "pill-desktop/1.0.0"),
            ("1.0.0-1a2b3c4d5e6f.dirty", "pill-desktop/1.0.0"),
            ("1.0.0-redpill.2.g1a2b3c4d5e6f0", "pill-desktop/1.0.0-redpill.2"),
            ("1.0.0-dirty", "pill-desktop/1.0.0-dirty"),
            ("1.0.0-abc1234", "pill-desktop/1.0.0-abc1234"),
            ("", "pill-desktop"),
            ("   ", "pill-desktop"),
            ("v", "pill-desktop"),
            ("not-a-version", "pill-desktop"),
            ("1.0", "pill-desktop"),
            ("1.0.0/bad", "pill-desktop"),
            ("1.0.0 bad", "pill-desktop"),
            ("1.0.0-rc.1\r\nX-Evil: 1", "pill-desktop"),
        ] {
            assert_eq!(release_user_agent(version), agent, "{version:?}");
        }
    }

    /// This build's own version makes a good agent, and the agent the
    /// mirror is reached with builds with it.
    #[test]
    fn this_build_sends_its_release() {
        let agent = release_user_agent(current());
        assert!(agent.starts_with("pill-desktop/"), "{agent}");
        assert!(Version::parse(agent.trim_start_matches("pill-desktop/")).is_ok(), "{agent}");
        let _ = super::agent();
    }

    /// Only a value `pill-hub` reads as 0 turns the shell's checks off.
    #[test]
    fn background_checks_are_off_only_when_the_hub_reads_zero() {
        assert_eq!(RELEASE_CHECK_MS_ENV, "PILL_HUB_RELEASE_CHECK_MS");
        for (given, off) in [
            (None, false),
            (Some(""), false),
            (Some("   "), false),
            (Some("60000"), false),
            (Some("1"), false),
            (Some("-0"), false),
            (Some("off"), false),
            (Some("0"), true),
            (Some(" 0 "), true),
            (Some("00"), true),
            (Some("0\n"), true),
        ] {
            assert_eq!(background_checks_disabled(given), off, "{given:?}");
        }
    }

    fn artifact(name: &str, os: &str, arch: &str, kind: &str) -> Artifact {
        Artifact { name: name.into(), os: os.into(), arch: arch.into(), kind: kind.into(), sha256: "0".repeat(64), size: 3, url: format!("https://releases.pill.dev/v0.3.0/{name}"), mirrors: vec![] }
    }

    fn manifest(version: &str, seq: u64, artifacts: Vec<Artifact>) -> Manifest {
        Manifest {
            schema: 1,
            channel: "stable".into(),
            version: version.into(),
            manifest_seq: seq,
            published_at: 1_800_000_000,
            expires_at: 1_800_000_000 + 30 * 86_400,
            root_version: 1,
            commit: String::new(),
            protocol_range: ProtocolRange { min: 1, max: 1 },
            min_node_version: "0.1.0".into(),
            min_native_version: None,
            interrupts_threads: None,
            node_version: String::new(),
            schema_version: 0,
            notes: String::new(),
            artifacts,
        }
    }

    fn all() -> Vec<Artifact> {
        vec![
            artifact("pill-v0.3.0-macos-universal.tar.gz", "macos", "universal", "cli"),
            artifact("pill-desktop-v0.3.0-macos-universal.tar.gz", "macos", "universal", "desktop"),
            artifact("pill-desktop-v0.3.0-linux-x86_64.tar.gz", "linux", "x86_64", "desktop"),
            artifact("Pill-v0.3.0-linux-x86_64.AppImage", "linux", "x86_64", "installer"),
        ]
    }

    fn signed(m: &Manifest, key: &str) -> (Vec<u8>, String) {
        let bytes = m.render().into_bytes();
        let sig = sign_ed25519(&test::by_name(key).unwrap(), &bytes, "pill-release");
        (bytes, sig)
    }

    #[test]
    fn the_desktop_build_for_this_system_is_picked() {
        let m = manifest("0.3.0", 1, all());
        assert_eq!(pick(&m, "macos", "aarch64").unwrap().name, "pill-desktop-v0.3.0-macos-universal.tar.gz");
        assert_eq!(pick(&m, "linux", "x86_64").unwrap().name, "pill-desktop-v0.3.0-linux-x86_64.tar.gz");
        assert!(pick(&m, "linux", "aarch64").is_none());
        assert!(pick(&m, "windows", "x86_64").is_none());
    }

    #[test]
    fn a_check_is_due_once_a_day() {
        assert!(due(None, 100));
        assert!(!due(Some(100), 100 + EVERY - 1));
        assert!(due(Some(100), 100 + EVERY));
        assert!(due(Some(500), 100), "a clock that went back");
    }

    #[test]
    fn a_newer_signed_release_is_staged_and_an_older_or_equal_one_is_not() {
        let state = TrustState::with_root(test::root());
        let now = 1_800_000_100;
        let (bytes, sig) = signed(&manifest("0.3.0", 2, all()), "primary");
        let (_, d) = decide(&state, "stable", &bytes, &sig, now, "0.2.0", "linux", "x86_64").unwrap();
        assert_eq!(d, Decision::Stage(all()[2].clone()));
        let (_, d) = decide(&state, "stable", &bytes, &sig, now, "0.3.0", "linux", "x86_64").unwrap();
        assert_eq!(d, Decision::UpToDate);
        // Older than the shell: refused as a downgrade, never staged.
        let err = decide(&state, "stable", &bytes, &sig, now, "0.4.0", "linux", "x86_64").unwrap_err();
        assert_eq!(err.code(), "downgrade");
        // Newer, but no build for this system.
        assert!(decide(&state, "stable", &bytes, &sig, now, "0.2.0", "linux", "aarch64").is_err());
    }

    #[test]
    fn every_install_check_holds_for_the_shell_too() {
        let mut state = TrustState::with_root(test::root());
        let now = 1_800_000_100;
        let m = manifest("0.3.0", 5, all());
        let (bytes, _) = signed(&m, "primary");
        let (_, stranger) = signed(&m, "stranger");
        assert_eq!(decide(&state, "stable", &bytes, &stranger, now, "0.2.0", "linux", "x86_64").unwrap_err().code(), "unknown_key");
        let (_, good) = signed(&m, "primary");
        let mut edited = bytes.clone();
        let at = edited.len() - 5;
        edited[at] ^= 1;
        assert!(decide(&state, "stable", &edited, &good, now, "0.2.0", "linux", "x86_64").is_err());
        assert_eq!(decide(&state, "stable", &bytes, &good, m.expires_at, "0.2.0", "linux", "x86_64").unwrap_err().code(), "expired");
        state.accept(&m, &bytes);
        let (older, older_sig) = signed(&manifest("0.3.1", 4, all()), "primary");
        assert_eq!(decide(&state, "stable", &older, &older_sig, now, "0.2.0", "linux", "x86_64").unwrap_err().code(), "stale_seq");
        let mut beta = manifest("0.3.0", 6, all());
        beta.channel = "beta".into();
        let (b, bs) = signed(&beta, "primary");
        assert_eq!(decide(&state, "stable", &b, &bs, now, "0.2.0", "linux", "x86_64").unwrap_err().code(), "wrong_channel");
    }

    #[test]
    fn the_channel_is_the_shells_own_setting_and_never_an_unknown_one() {
        assert_eq!(channel_from(None).unwrap(), "stable");
        assert_eq!(channel_from(Some("  ")).unwrap(), "stable");
        assert_eq!(channel_from(Some(" redpill ")).unwrap(), "redpill");
        for bad in ["beta", "Stable", "red pill"] {
            assert!(channel_from(Some(bad)).unwrap_err().contains("not one of"), "{bad}");
        }
        assert_eq!(channel_url("stable"), "https://releases.pill.dev/channels/stable.json");
        assert_eq!(channel_url("redpill"), "https://releases.pill.dev/channels/redpill.json");
    }

    #[test]
    fn a_shell_on_one_channel_never_takes_the_others_release() {
        // Stable on its test keys, Redpill on its own stand-ins: never one
        // of the other's.
        let mut state = TrustState::with_root(test::root());
        let mut redpill_root = test::root();
        redpill_root.keys = vec![pill_release::RootKey { id: "test-redpill-primary".into(), key: test::openssh(&test::redpill_primary()), require_uv: false }];
        state.set_channel_root("redpill", redpill_root).unwrap();
        let now = 1_800_000_100;
        let mut red = manifest("0.3.0-redpill.1", 3, all());
        red.channel = "redpill".into();
        let stable = manifest("0.3.0", 3, all());
        // Each by its own channel's key: taken on its own channel.
        let (rb, rs) = signed(&red, "redpill-primary");
        let (_, d) = decide(&state, "redpill", &rb, &rs, now, "0.2.0", "linux", "x86_64").unwrap();
        assert_eq!(d, Decision::Stage(all()[2].clone()));
        let (sb, ss) = signed(&stable, "primary");
        assert!(matches!(decide(&state, "stable", &sb, &ss, now, "0.2.0", "linux", "x86_64").unwrap().1, Decision::Stage(_)));
        // A Redpill release on a stable shell: not stable's key, nor its channel.
        assert_eq!(decide(&state, "stable", &rb, &rs, now, "0.2.0", "linux", "x86_64").unwrap_err().code(), "unknown_key");
        let (rb2, rs2) = signed(&red, "primary");
        assert_eq!(decide(&state, "stable", &rb2, &rs2, now, "0.2.0", "linux", "x86_64").unwrap_err().code(), "wrong_channel");
        // A stable release on a Redpill shell: likewise.
        assert_eq!(decide(&state, "redpill", &sb, &ss, now, "0.2.0", "linux", "x86_64").unwrap_err().code(), "unknown_key");
        let (sb2, ss2) = signed(&stable, "redpill-primary");
        assert_eq!(decide(&state, "redpill", &sb2, &ss2, now, "0.2.0", "linux", "x86_64").unwrap_err().code(), "wrong_channel");
        // A channel with no root: refused, never given another's.
        assert_eq!(decide(&state, "beta", &sb, &ss, now, "0.2.0", "linux", "x86_64").unwrap_err().code(), "unknown_channel");
    }

    #[test]
    fn the_old_app_is_kept_until_the_new_one_comes_up() {
        let dir = std::env::temp_dir().join(format!("pill-desktop-settle-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("Pill.app");
        let lay = |old: &str, new: &str| {
            std::fs::create_dir_all(&target).unwrap();
            std::fs::write(target.join("v"), new).unwrap();
            std::fs::create_dir_all(old_of(&target)).unwrap();
            std::fs::write(old_of(&target).join("v"), old).unwrap();
        };
        assert_eq!(old_of(&target), dir.join(".Pill.app.pill-old"));
        assert!(on_probation(&target).is_none());
        lay("0.1.0", "0.2.0");
        assert!(on_probation(&target).is_some());
        settle(&target, true).unwrap();
        assert_eq!(std::fs::read_to_string(target.join("v")).unwrap(), "0.2.0");
        assert!(on_probation(&target).is_none());
        // It did not come up: the old one is back in its place.
        lay("0.1.0", "0.2.0");
        settle(&target, false).unwrap();
        assert_eq!(std::fs::read_to_string(target.join("v")).unwrap(), "0.1.0");
        assert!(on_probation(&target).is_none());
        assert!(!dir.join(".Pill.app.pill-failed").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_swap_helper_keeps_the_old_app_beside_the_new() {
        let dir = std::env::temp_dir().join(format!("pill-desktop-swap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (apps, stage, pack) = (dir.join("Applications"), dir.join("stage"), dir.join("pack"));
        for d in [&apps, &stage, &pack] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::create_dir_all(apps.join("Pill.app")).unwrap();
        std::fs::write(apps.join("Pill.app/v"), "0.1.0").unwrap();
        std::fs::create_dir_all(pack.join("Pill.app")).unwrap();
        std::fs::write(pack.join("Pill.app/v"), "0.2.0").unwrap();
        let tarball = stage.join("pill-desktop.tar.gz");
        assert!(std::process::Command::new("tar").arg("-czf").arg(&tarball).arg("-C").arg(&pack).arg("Pill.app").status().unwrap().success());
        // A pid that is gone: the helper does not wait.
        let mut gone = std::process::Command::new("true").spawn().unwrap();
        let pid = gone.id();
        gone.wait().unwrap();
        let swap = |sum: &str| std::process::Command::new("/bin/sh").arg("-c").arg(SWAP_SCRIPT).arg("pill-swap").arg(pid.to_string()).arg(&tarball).arg(apps.join("Pill.app")).arg(&stage).arg(sum).arg("").status().unwrap();
        // Not the build that was checked: the app is left as it is, and the staged one dropped.
        let (whole, sum) = (std::fs::read(&tarball).unwrap(), pill_release::trust::sha256_file(&tarball).unwrap());
        for wrong in ["", &"0".repeat(64)] {
            assert!(!swap(wrong).success());
            assert_eq!(std::fs::read_to_string(apps.join("Pill.app/v")).unwrap(), "0.1.0");
            assert!(!stage.exists() && !apps.join(".Pill.app.pill-old").exists());
            std::fs::create_dir_all(&stage).unwrap();
            std::fs::write(&tarball, &whole).unwrap();
        }
        assert!(swap(&sum).success());
        assert_eq!(std::fs::read_to_string(apps.join("Pill.app/v")).unwrap(), "0.2.0");
        assert_eq!(std::fs::read_to_string(apps.join(".Pill.app.pill-old/v")).unwrap(), "0.1.0");
        assert!(!stage.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// What [`swap_held_to`] left: whether the helper took the build, and the app now in place.
    #[cfg(unix)]
    struct Swapped {
        took: bool,
        now: PathBuf,
        dir: PathBuf,
    }

    /// Runs `script` as [`apply_on_quit`] does, with the app at `from` packed as the staged build and an app of an
    /// `old` file in place, the new one held to `requirement`.
    #[cfg(unix)]
    fn swap_held_to(script: &str, tag: &str, from: &Path, requirement: &str) -> Swapped {
        let dir = std::env::temp_dir().join(format!("pill-desktop-held-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (now, stage) = (dir.join("Applications/Pill.app"), dir.join("stage"));
        std::fs::create_dir_all(&now).unwrap();
        std::fs::create_dir_all(&stage).unwrap();
        std::fs::write(now.join("old"), "0.1.0").unwrap();
        let tarball = stage.join("pill-desktop.tar.gz");
        assert!(std::process::Command::new("tar").arg("-czf").arg(&tarball).arg("-C").arg(from.parent().unwrap()).arg(from.file_name().unwrap()).status().unwrap().success());
        let sum = pill_release::trust::sha256_file(&tarball).unwrap();
        let mut gone = std::process::Command::new("true").spawn().unwrap();
        let pid = gone.id();
        gone.wait().unwrap();
        let took = std::process::Command::new("/bin/sh").arg("-c").arg(script).arg("pill-swap").arg(pid.to_string()).arg(&tarball).arg(&now).arg(&stage).arg(sum).arg(requirement).status().unwrap().success();
        // Taken or not, nothing half done is left: no stage, and no copy beside the app.
        assert!(!stage.exists());
        assert!(!std::fs::read_dir(now.parent().unwrap()).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with(".pill-swap.")));
        assert_eq!(now.join("old").exists(), !took);
        assert_eq!(old_of(&now).exists(), took);
        Swapped { took, now, dir }
    }

    /// `codesign` reads `-R <requirement>`, the requirement starting with `=`. `-R=<requirement>` it reads as
    /// `==…`, an error for every app there is.
    #[cfg(unix)]
    #[test]
    fn the_swap_helper_hands_codesign_the_requirement_as_an_argument_of_its_own() {
        use std::os::unix::fs::PermissionsExt;
        assert!(SWAP_SCRIPT.contains(r#"/usr/bin/codesign --verify --deep --strict -R "$requirement" "$swap""#) && !SWAP_SCRIPT.contains("-R="));
        let dir = std::env::temp_dir().join(format!("pill-desktop-codesign-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let new = dir.join("pack/Pill.app");
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(new.join("new"), "0.2.0").unwrap();
        let requirement = requirement_from("TeamIdentifier=AB12CD34EF\n").unwrap();
        assert!(requirement.starts_with("=identifier "));
        // In codesign's place: writes down each argument it is given, and answers as told.
        let (stand_in, given) = (dir.join("codesign"), dir.join("given"));
        for (tag, status) in [("yes", 0), ("no", 3)] {
            std::fs::write(&stand_in, format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\nexit {status}\n", given.display())).unwrap();
            std::fs::set_permissions(&stand_in, std::fs::Permissions::from_mode(0o700)).unwrap();
            let script = SWAP_SCRIPT.replace("/usr/bin/codesign", &format!("'{}'", stand_in.display()));
            let swapped = swap_held_to(&script, tag, &new, &requirement);
            assert_eq!((swapped.took, swapped.now.join("new").exists()), (status == 0, status == 0), "{tag}");
            let said = std::fs::read_to_string(&given).unwrap();
            let args: Vec<&str> = said.lines().collect();
            assert_eq!(args[..5], ["--verify", "--deep", "--strict", "-R", requirement.as_str()], "{tag}");
            assert!(args.len() == 6 && args[5].contains("/Applications/.pill-swap."), "{args:?}");
            std::fs::remove_dir_all(&swapped.dir).unwrap();
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The real `codesign`, over an app signed here (ad hoc, so by no team): one that meets the requirement is swapped
    /// in; another app, or one no such team signed, is not. A system app would not do: a copy of one is no longer valid.
    #[cfg(target_os = "macos")]
    #[test]
    fn codesign_itself_holds_the_new_app_to_its_requirement() {
        let dir = std::env::temp_dir().join(format!("pill-desktop-signed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let app = dir.join("Pill.app");
        std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::copy("/usr/bin/true", app.join("Contents/MacOS/pill-desktop")).unwrap();
        let plist = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>{IDENTIFIER}</string><key>CFBundleExecutable</key><string>pill-desktop</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>");
        std::fs::write(app.join("Contents/Info.plist"), plist).unwrap();
        assert!(std::process::Command::new("/usr/bin/codesign").args(["--force", "--sign", "-"]).arg(&app).status().unwrap().success());
        for (tag, requirement, takes) in [
            ("meets", format!("=identifier \"{IDENTIFIER}\""), true),
            ("another-app", "=identifier \"com.example.other\"".to_owned(), false),
            ("no-such-team", requirement_from("TeamIdentifier=AB12CD34EF").unwrap(), false),
        ] {
            let swapped = swap_held_to(SWAP_SCRIPT, tag, &app, &requirement);
            assert_eq!((swapped.took, swapped.now.join("Contents/Info.plist").exists()), (takes, takes), "{tag}");
            std::fs::remove_dir_all(&swapped.dir).unwrap();
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A build staged as [`stage`] leaves it: `body` under a manifest of `channel` signed by `key`.
    fn put(data: &Path, version: &str, channel: &str, key: &str, body: &[u8]) -> PathBuf {
        let at = folder(data).join(version);
        std::fs::create_dir_all(&at).unwrap();
        let name = format!("pill-desktop-v{version}-linux-x86_64.tar.gz");
        std::fs::write(at.join(&name), body).unwrap();
        let mut build = artifact(&name, "linux", "x86_64", "desktop");
        build.sha256 = pill_release::trust::sha256_file(&at.join(&name)).unwrap();
        build.size = body.len() as u64;
        let mut m = manifest(version, 1, vec![build.clone()]);
        m.channel = channel.into();
        let (bytes, sig) = signed(&m, key);
        // Downloaded already: nothing is fetched.
        std::fs::write(at.join("ready.json"), "{}").unwrap();
        stage(&folder(data), channel, version, &build, &Signed { manifest: &bytes, signature: &sig }).unwrap();
        at.join(name)
    }

    #[test]
    fn only_a_newer_build_its_signed_manifest_names_is_used() {
        let data = std::env::temp_dir().join(format!("pill-desktop-staged-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let mut state = TrustState::with_root(test::root());
        let mut redpill_root = test::root();
        redpill_root.keys = vec![pill_release::RootKey { id: "test-redpill-primary".into(), key: test::openssh(&test::redpill_primary()), require_uv: false }];
        state.set_channel_root("redpill", redpill_root).unwrap();
        let on = |channel: &str| staged(&data, channel, &state, "linux", "x86_64");
        assert_eq!(on("stable"), None, "nothing staged");

        let good = put(&data, "99.0.0", "stable", "primary", b"good");
        put(&data, "0.0.1", "stable", "primary", b"old");
        // Swapped after staging, and the note beside it made to match: the manifest still says otherwise.
        let swapped = put(&data, "99.1.0", "stable", "primary", b"signed");
        std::fs::write(&swapped, b"swapped").unwrap();
        let sum = pill_release::trust::sha256_file(&swapped).unwrap();
        std::fs::write(swapped.with_file_name("ready.json"), serde_json::json!({ "version": "99.1.0", "channel": "stable", "name": swapped.file_name().unwrap().to_str(), "sha256": sum, "size": 7 }).to_string()).unwrap();
        // The manifest made to match too, which only its signer could: a stranger's, or edited under the good signature.
        put(&data, "99.2.0", "stable", "stranger", b"stranger's");
        let edited = put(&data, "99.3.0", "stable", "primary", b"edited").with_file_name(MANIFEST_FILE);
        let text = std::fs::read_to_string(&edited).unwrap();
        std::fs::write(&edited, text.replace("99.3.0", "99.3.1")).unwrap();
        // No manifest (a shell before this one), or a good release's under another version's name.
        std::fs::remove_file(put(&data, "99.4.0", "stable", "primary", b"none").with_file_name(MANIFEST_FILE)).unwrap();
        std::fs::remove_file(put(&data, "99.5.0", "stable", "primary", b"no sig").with_file_name(SIGNATURE_FILE)).unwrap();
        put(&data, "99.6.0", "stable", "primary", b"moved");
        std::fs::rename(folder(&data).join("99.6.0"), folder(&data).join("99.7.0")).unwrap();

        let best = on("stable").unwrap();
        assert_eq!((best.version.as_str(), &best.file), ("99.0.0", &good));
        assert_eq!(best.sha256, pill_release::trust::sha256_file(&good).unwrap());
        assert_eq!(staged(&data, "stable", &state, "linux", "aarch64"), None, "another system's");
        #[cfg(unix)]
        {
            // A link in a version's place is not looked through.
            let elsewhere = data.join("elsewhere");
            std::fs::rename(folder(&data).join("99.0.0"), &elsewhere).unwrap();
            std::os::unix::fs::symlink(&elsewhere, folder(&data).join("99.0.0")).unwrap();
            assert_eq!(on("stable"), None);
            std::fs::remove_file(folder(&data).join("99.0.0")).unwrap();
            std::fs::rename(&elsewhere, folder(&data).join("99.0.0")).unwrap();
        }

        // A Redpill build staged before a switch back to stable is left alone, and stable's before a switch to it.
        assert!(on("redpill").is_none());
        put(&data, "99.8.0-redpill.1", "redpill", "redpill-primary", b"red");
        assert_eq!(on("stable").unwrap().version, "99.0.0");
        assert_eq!(on("redpill").unwrap().version, "99.8.0-redpill.1");
        // Said to be stable's by its note alone: its manifest is not.
        let note = folder(&data).join("99.8.0-redpill.1/ready.json");
        let text = std::fs::read_to_string(&note).unwrap();
        std::fs::write(&note, text.replace("\"channel\":\"redpill\"", "\"channel\":\"stable\"")).unwrap();
        assert_eq!(on("stable").unwrap().version, "99.0.0");
        assert_eq!((last_check_file("stable").as_str(), last_check_file("redpill").as_str()), ("last-check", "last-check-redpill"));
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn what_is_staged_is_this_users_alone() {
        use std::os::unix::fs::PermissionsExt;
        let data = std::env::temp_dir().join(format!("pill-desktop-stage-modes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        // The folder an earlier shell made, open to others.
        std::fs::create_dir_all(folder(&data).join("99.0.0")).unwrap();
        for dir in [folder(&data), folder(&data).join("99.0.0")] {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o777)).unwrap();
        }
        crate::files_native::ensure_private_dir(&folder(&data)).unwrap();
        let build = put(&data, "99.0.0", "stable", "primary", b"good");
        for dir in [folder(&data), folder(&data).join("99.0.0")] {
            assert_eq!(mode(&dir), 0o700, "{}", dir.display());
        }
        for name in ["ready.json", MANIFEST_FILE, SIGNATURE_FILE] {
            assert_eq!(mode(&build.with_file_name(name)), 0o600, "{name}");
        }
        // The download's own file, over one left there and never through a link.
        let part = build.with_extension("part");
        let elsewhere = data.join("elsewhere");
        std::fs::write(&elsewhere, b"mine").unwrap();
        std::os::unix::fs::symlink(&elsewhere, &part).unwrap();
        std::io::Write::write_all(&mut create_private(&part).unwrap(), b"new").unwrap();
        assert_eq!((mode(&part), std::fs::read(&part).unwrap(), std::fs::read(&elsewhere).unwrap()), (0o600, b"new".to_vec(), b"mine".to_vec()));
        // A link in the folder's place is refused.
        std::os::unix::fs::symlink(&data, folder(&data).join("99.1.0")).unwrap();
        assert!(crate::files_native::ensure_private_dir(&folder(&data).join("99.1.0")).is_err());
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn a_new_app_is_held_to_the_team_that_signed_this_one() {
        let said = "Executable=/Applications/Pill.app/Contents/MacOS/pill-desktop\nIdentifier=dev.pill.app\nAuthority=Developer ID Application: Example (AB12CD34EF)\nTeamIdentifier=AB12CD34EF\n";
        assert_eq!(requirement_from(said).unwrap(), "=identifier \"dev.pill.app\" and anchor apple generic and certificate leaf[subject.OU] = \"AB12CD34EF\"");
        for none in ["Signature=adhoc\nTeamIdentifier=not set\n", "/Applications/Pill.app: code object is not signed at all\n", "TeamIdentifier=\n", "TeamIdentifier=AB12CD34E\"\n", ""] {
            assert_eq!(requirement_from(none), None, "{none:?}");
        }
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(conf["identifier"], IDENTIFIER);
    }
}
