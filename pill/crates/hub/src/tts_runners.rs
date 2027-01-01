//! Runners the hub installs itself for read aloud's local models.
//!
//! A local voice model is run by a program on the hub's machine: `ptts` for
//! Phonon, `sherpa-onnx-offline-tts` for Kokoro and Supertonic, each pinned
//! in [`pill_proto::tts::tts_runner_catalog`]. The hub installs one into
//! `<hub_data>/tts/runners/<runtime>/` exactly as it installs dictation's
//! ([`crate::dictation_runners`], whose code does it: fetched, its SHA-256
//! and size checked before the archive is opened, only the plain files named
//! taken out, checked to start here, renamed into place), and never touches
//! dictation's own.
//!
//! A pin also says what its program needs of the machine: a glibc, a macOS,
//! an x86-64 level. Where the machine has less ([`unsupported`]), nothing is
//! fetched, and the model says why it has no runner.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::OnceLock;

use pill_proto::tts::{tts_runner_catalog, TtsRunnerArchive, TtsRuntime};

use crate::decisions::Https;
use crate::dictation_runners::{self as shared, Check, Pin};

/// Where tests point the pinned runners elsewhere: a JSON list of runners
/// that replaces the pinned list whole (`[]`: none is installed).
pub const RUNNERS_ENV: &str = "PILL_HUB_TTS_RUNNERS";

/// The folder read aloud's runners are kept in.
pub fn runners_dir(data: &Path) -> PathBuf {
    data.join("tts").join("runners")
}

/// The folder a runtime's runner is kept in.
pub fn runner_dir(data: &Path, runtime: TtsRuntime) -> PathBuf {
    runners_dir(data).join(runtime.key())
}

/// The pinned runners, or those [`RUNNERS_ENV`] names in their place. A
/// file that cannot be read pins none: never the internet's in a test that
/// meant a stand-in.
pub fn runners_of_env() -> Vec<TtsRunnerArchive> {
    let Some(path) = std::env::var_os(RUNNERS_ENV) else { return tts_runner_catalog() };
    match std::fs::read(&path).map_err(|err| err.to_string()).and_then(|text| serde_json::from_slice(&text).map_err(|err| err.to_string())) {
        Ok(given) => given,
        Err(why) => {
            eprintln!("pill-hub: {RUNNERS_ENV}: {why}");
            Vec::new()
        }
    }
}

/// The runner the hub installed for a runtime, if it is whole and made for
/// this platform: its path.
pub fn installed_runner(data: &Path, runtime: TtsRuntime) -> Option<PathBuf> {
    let dir = runner_dir(data, runtime);
    let manifest = shared::whole_manifest(&dir, None).filter(|manifest| manifest.id == runtime.key())?;
    let binary = dir.join(&manifest.binary);
    shared::executable(&binary).then_some(binary)
}

fn pin_of(pin: &TtsRunnerArchive) -> Pin<'_> {
    Pin {
        runtime: None,
        label: format!("the {} runner", pin.runtime.key()),
        version: &pin.version,
        os: &pin.os,
        arch: &pin.arch,
        url: &pin.url,
        sha256: &pin.sha256,
        bytes: pin.bytes,
        format: pin.format,
        root: &pin.root,
        binary: &pin.binary,
        extra_binaries: &pin.extra_binaries,
        files: pin.files(),
    }
}

/// Whether a pin may be installed: its paths plain, its sum a SHA-256.
pub fn pin_ok(pin: &TtsRunnerArchive) -> Result<(), String> {
    shared::pin_view_ok(&pin_of(pin))
}

/// Installs a runner ([`crate::dictation_runners::install`]) into read
/// aloud's own folder: its path. On any failure, or `stop`, nothing of it
/// is left.
pub async fn install(client: &Https, data: &Path, pin: &TtsRunnerArchive, generation: u64, stop: &AtomicBool, progress: impl FnMut(u64)) -> Result<PathBuf, String> {
    shared::install_as(client, &runners_dir(data), &pin_of(pin), pin.runtime.key(), Check::Starts, generation, stop, progress).await
}

/// What an install cut short left behind, removed before anything is served.
pub fn sweep(data: &Path) {
    shared::sweep_installs(&runners_dir(data));
}

/// What a runner may need of the machine it runs on. What could not be told
/// is `None`, and stops nothing: a runner is checked to start as it is
/// installed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Host {
    /// The system's glibc; `(0, 0)` where its C library is another (musl).
    pub glibc: Option<(u32, u32)>,
    pub macos: Option<(u32, u32)>,
    /// Whether the CPU is x86-64-v3 (AVX2, FMA, F16C, BMI1, BMI2, LZCNT,
    /// MOVBE).
    pub x86_64_v3: bool,
}

impl Host {
    /// This machine, looked at once.
    pub fn here() -> Host {
        static HERE: OnceLock<Host> = OnceLock::new();
        *HERE.get_or_init(|| Host { glibc: glibc_here(), macos: macos_here(), x86_64_v3: x86_64_v3_here() })
    }
}

/// Why `host` cannot run a pinned runner, in words; `None` where it can.
pub fn unsupported(pin: &TtsRunnerArchive, host: &Host) -> Option<String> {
    let less = |has: Option<(u32, u32)>, least: &str| has.zip(version_of(least)).is_some_and(|(has, least)| has < least);
    if less(host.glibc, &pin.min_glibc) {
        let has = match host.glibc {
            Some((0, 0)) | None => "another C library".to_owned(),
            Some((major, minor)) => format!("{major}.{minor}"),
        };
        return Some(format!("its runner needs glibc {} or later, and the hub's machine has {has}", pin.min_glibc));
    }
    if less(host.macos, &pin.min_macos) {
        let (major, minor) = host.macos.unwrap_or_default();
        return Some(format!("its runner needs macOS {} or later, and the hub's machine has {major}.{minor}", pin.min_macos));
    }
    match pin.cpu_level.as_str() {
        "" => None,
        "x86-64-v3" if host.x86_64_v3 => None,
        "x86-64-v3" => Some("its runner needs an x86-64-v3 CPU (AVX2), and the hub's machine has an older one".into()),
        other => Some(format!("its runner needs a CPU this hub does not know ({other})")),
    }
}

/// `2.35` or `15` as a major and a minor number.
fn version_of(text: &str) -> Option<(u32, u32)> {
    let mut parts = text.trim().split('.');
    let major = parts.next()?.parse().ok()?;
    Some((major, parts.next().and_then(|minor| minor.parse().ok()).unwrap_or(0)))
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn glibc_here() -> Option<(u32, u32)> {
    // SAFETY: it answers a static, NUL-ended string, always.
    let version = unsafe { std::ffi::CStr::from_ptr(libc::gnu_get_libc_version()) };
    version_of(version.to_str().ok()?)
}

/// The hub's own C library (a static musl one in releases) is not the
/// system's: the system's own tools say which it has.
#[cfg(all(target_os = "linux", not(target_env = "gnu")))]
fn glibc_here() -> Option<(u32, u32)> {
    let said = |program: &str, arg: &str| {
        let ran = std::process::Command::new(program).arg(arg).stdin(std::process::Stdio::null()).output().ok()?;
        Some(format!("{}\n{}", String::from_utf8_lossy(&ran.stdout), String::from_utf8_lossy(&ran.stderr)))
    };
    glibc_said(said("getconf", "GNU_LIBC_VERSION").as_deref(), said("ldd", "--version").as_deref())
}

#[cfg(not(target_os = "linux"))]
fn glibc_here() -> Option<(u32, u32)> {
    None
}

/// The glibc `getconf GNU_LIBC_VERSION` (`glibc 2.39`) or `ldd --version`
/// (`ldd (Ubuntu GLIBC 2.39-0ubuntu8) 2.39`, `musl libc (x86_64)`) names.
#[cfg(any(test, all(target_os = "linux", not(target_env = "gnu"))))]
fn glibc_said(getconf: Option<&str>, ldd: Option<&str>) -> Option<(u32, u32)> {
    let last = |line: &str| line.split_whitespace().last().and_then(version_of);
    if let Some(version) = getconf.and_then(|said| said.lines().find(|line| line.starts_with("glibc "))).and_then(last) {
        return Some(version);
    }
    let ldd = ldd?;
    if ldd.to_lowercase().contains("musl") {
        return Some((0, 0));
    }
    ldd.lines().find(|line| line.starts_with("ldd ")).and_then(last)
}

#[cfg(target_os = "macos")]
fn macos_here() -> Option<(u32, u32)> {
    let mut text = [0u8; 32];
    let mut len = text.len();
    // SAFETY: a NUL-ended name, and a buffer with its own length, which the
    // call never writes past.
    let read = unsafe { libc::sysctlbyname(c"kern.osproductversion".as_ptr(), text.as_mut_ptr().cast(), &mut len, std::ptr::null_mut(), 0) };
    if read != 0 {
        return None;
    }
    version_of(std::ffi::CStr::from_bytes_until_nul(&text).ok()?.to_str().ok()?)
}

#[cfg(not(target_os = "macos"))]
fn macos_here() -> Option<(u32, u32)> {
    None
}

#[cfg(target_arch = "x86_64")]
fn x86_64_v3_here() -> bool {
    use std::arch::is_x86_feature_detected as has;
    has!("avx2") && has!("fma") && has!("f16c") && has!("bmi1") && has!("bmi2") && has!("lzcnt") && has!("movbe")
}

#[cfg(not(target_arch = "x86_64"))]
fn x86_64_v3_here() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phonon(os: &str, arch: &str) -> TtsRunnerArchive {
        pill_proto::tts::pinned_tts_runner(&tts_runner_catalog(), TtsRuntime::PhononPtts, os, arch).unwrap()
    }

    /// Phonon's runner needs glibc 2.35, macOS 15 and x86-64-v3, each told
    /// apart in words; sherpa-onnx's needs none of them.
    #[test]
    fn a_machine_with_less_than_a_runner_needs_is_told_why() {
        let good = Host { glibc: Some((2, 35)), macos: Some((15, 0)), x86_64_v3: true };
        let linux = phonon("linux", "x86_64");
        assert_eq!(unsupported(&linux, &good), None);
        assert_eq!(unsupported(&linux, &Host { glibc: Some((3, 0)), ..good }), None);
        // Not known: the install's own check of it says.
        assert_eq!(unsupported(&linux, &Host { glibc: None, ..good }), None);
        let why = unsupported(&linux, &Host { glibc: Some((2, 34)), ..good }).unwrap();
        assert!(why.contains("glibc 2.35") && why.contains("2.34"), "{why}");
        let why = unsupported(&linux, &Host { glibc: Some((0, 0)), ..good }).unwrap();
        assert!(why.contains("another C library"), "{why}");
        assert!(unsupported(&linux, &Host { x86_64_v3: false, ..good }).unwrap().contains("x86-64-v3"));
        // aarch64 has no such level.
        assert_eq!(unsupported(&phonon("linux", "aarch64"), &Host { x86_64_v3: false, ..good }), None);
        let mac = phonon("macos", "aarch64");
        assert_eq!(unsupported(&mac, &Host { macos: Some((26, 1)), ..Host::default() }), None);
        assert!(unsupported(&mac, &Host { macos: Some((14, 7)), ..Host::default() }).unwrap().contains("macOS 15"));
        for pin in tts_runner_catalog().iter().filter(|pin| pin.runtime == TtsRuntime::SherpaOnnxTts) {
            assert_eq!(unsupported(pin, &Host { glibc: Some((2, 17)), macos: Some((11, 0)), x86_64_v3: false }), None);
        }
        let mut odd = phonon("linux", "aarch64");
        odd.cpu_level = "x86-64-v9".into();
        assert!(unsupported(&odd, &good).is_some(), "a level not known is never taken as met");
    }

    #[test]
    fn the_systems_glibc_is_read_from_what_its_tools_say() {
        assert_eq!(glibc_said(Some("glibc 2.39\n"), None), Some((2, 39)));
        assert_eq!(glibc_said(Some("getconf: Unrecognized variable"), Some("ldd (Ubuntu GLIBC 2.35-0ubuntu3.8) 2.35\nCopyright")), Some((2, 35)));
        assert_eq!(glibc_said(None, Some("musl libc (x86_64)\nVersion 1.2.5")), Some((0, 0)));
        assert_eq!(glibc_said(None, None), None);
        assert_eq!(glibc_said(None, Some("no such thing")), None);
        assert_eq!(version_of("15"), Some((15, 0)));
        assert_eq!(version_of(""), None);
    }

    /// Every pinned runner may be installed, and into no folder of
    /// dictation's.
    #[test]
    fn every_pin_may_be_installed_in_a_folder_of_its_own() {
        for pin in tts_runner_catalog() {
            pin_ok(&pin).unwrap();
        }
        let data = Path::new("/hub");
        for runtime in [TtsRuntime::PhononPtts, TtsRuntime::SherpaOnnxTts] {
            assert!(!runner_dir(data, runtime).starts_with(shared::runners_dir(data)));
        }
        for path in ["../ptts", "/ptts", "a/../ptts", "a\\ptts", ""] {
            let pin = TtsRunnerArchive { binary: path.into(), ..phonon("linux", "x86_64") };
            assert!(pin_ok(&pin).is_err(), "{path:?}");
        }
    }
}
