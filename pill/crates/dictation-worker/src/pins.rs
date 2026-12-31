//! The very libraries `pill-dictation-worker` may load on macOS, by their
//! SHA-256, compiled in.
//!
//! macOS lets this one program load a library signed by nobody it knows
//! (`com.apple.security.cs.disable-library-validation`): sherpa-onnx's are
//! signed ad hoc, by no team. Without a check of its own, anyone who can run
//! a program here could have this one, signed as Pill's, load any library.
//! So it takes the two files of the pinned release and no other, whatever
//! folder it is pointed at, and nothing (no argument, no variable) turns
//! that off.
//!
//! The loader looks for the ONNX Runtime beside the C library's real path,
//! whatever link led there. So one real path is worked out first, and the
//! files checked are those in its folder, none of them a link; that path,
//! and no other, is then loaded.
//!
//! They are read, then loaded, by that path: a program of the same user's
//! that swaps a file in between is not kept out.
//!
//! Elsewhere there are no pins here: a program has no such right to abuse,
//! and the hub has checked the archive the libraries came in
//! (`pill_proto::dictation::resident_runner_catalog`).

use std::path::{Path, PathBuf};

/// The libraries of one release archive.
#[derive(Debug)]
pub struct Pinned {
    /// As Rust names it: `x86_64` or `aarch64`.
    pub arch: &'static str,
    /// The archive they are in: the catalog's own pin (pill-hub's tests hold
    /// the two together, so one never moves without the other).
    pub archive_sha256: &'static str,
    /// Each file's name and SHA-256, in the order they are loaded: the C
    /// library last.
    pub files: [(&'static str, &'static str); 2],
}

/// `k2-fsa/sherpa-onnx` v2.0.3's `osx-*-shared-no-tts-lib` archives.
pub const MACOS: [Pinned; 2] = [
    Pinned {
        arch: "x86_64",
        archive_sha256: "cd652ba19061af79af4c475681ae2a204e413f529d1e696c1d9517ac23214c07",
        files: [
            ("libonnxruntime.dylib", "2bf27180c09e6fd3f407c9ab25205ebf1ff95f2d53bfa35e35409b5849e0ac70"),
            ("libsherpa-onnx-c-api.dylib", "9fd1c6b0ef0d6612b4e713a98e3d3da29de1083bb8d3f6c8b1937e5ac058395e"),
        ],
    },
    Pinned {
        arch: "aarch64",
        archive_sha256: "fb8854a17d2abd0704217da577a555a6b4b949f509f54f6e5386ded7c74b8818",
        files: [
            ("libonnxruntime.dylib", "3567d114f7299d559993e536d605a6f46d7bc9d2542004accc80ee9bf5457f0b"),
            ("libsherpa-onnx-c-api.dylib", "84d44a412dcbdbb9868f1253b6ef7f0e954e3e444d04d8be67c5e5ddc04e7636"),
        ],
    },
];

/// The C library at `lib`, by its real, absolute path, once it and what it
/// loads from its own folder are `pinned`'s: each a file and no link, with the
/// SHA-256 `sha256` reads. Only the path returned may be loaded, never `lib`.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // macOS's alone, tested everywhere
pub(crate) fn check(lib: &Path, pinned: &Pinned, sha256: impl Fn(&Path) -> std::io::Result<String>) -> Result<PathBuf, String> {
    let [_, (c_api, _)] = pinned.files;
    let named = |path: &Path| match path.file_name() {
        Some(name) if name == c_api => Ok(()),
        _ => Err(format!("{} is not a `{c_api}`", path.display())),
    };
    named(lib)?;
    plain_file(lib)?;
    let real = std::fs::canonicalize(lib).map_err(|err| format!("{} could not be read: {err}", lib.display()))?;
    named(&real)?;
    for (name, want) in pinned.files {
        let file = real.with_file_name(name);
        plain_file(&file)?;
        let got = sha256(&file).map_err(|err| format!("{} could not be read: {err}", file.display()))?;
        if got != want {
            return Err(format!("{} is not the file this program is pinned to (its SHA-256 is {got}): it is not loaded", file.display()));
        }
    }
    Ok(real)
}

/// Whether `path` itself is a file: not a link to one, a folder or a pipe.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // as `check`
fn plain_file(path: &Path) -> Result<(), String> {
    let kind = std::fs::symlink_metadata(path).map_err(|err| format!("{} could not be read: {err}", path.display()))?.file_type();
    if kind.is_file() {
        return Ok(());
    }
    Err(format!("{} is {}: it is not loaded", path.display(), if kind.is_symlink() { "a link, not the file itself" } else { "not a file" }))
}

/// [`check`] for the Mac this is built for.
#[cfg(target_os = "macos")]
pub(crate) fn check_here(lib: &Path) -> Result<PathBuf, String> {
    let pinned = MACOS.iter().find(|pinned| pinned.arch == std::env::consts::ARCH).ok_or("no library is pinned for this Mac")?;
    check(lib, pinned, common_crypto::sha256)
}

/// The system's own SHA-256 (`CommonCrypto/CommonDigest.h`, in libSystem):
/// no crypto code of this program's.
#[cfg(target_os = "macos")]
mod common_crypto {
    use std::ffi::{c_int, c_void};
    use std::io::{Error, ErrorKind, Read as _};
    use std::path::Path;

    /// `CC_SHA256_CTX`.
    #[repr(C)]
    struct Context {
        count: [u32; 2],
        hash: [u32; 8],
        wbuf: [u32; 16],
    }

    extern "C" {
        fn CC_SHA256_Init(context: *mut Context) -> c_int;
        fn CC_SHA256_Update(context: *mut Context, data: *const c_void, len: u32) -> c_int;
        fn CC_SHA256_Final(digest: *mut u8, context: *mut Context) -> c_int;
    }

    /// Each answers 1, always, by its manual page: anything else is no digest.
    fn done(answer: c_int) -> std::io::Result<()> {
        if answer == 0 {
            return Err(Error::other("macOS could not work out its SHA-256"));
        }
        Ok(())
    }

    /// A file's SHA-256, in lowercase hex.
    pub fn sha256(path: &Path) -> std::io::Result<String> {
        let mut file = std::fs::File::open(path)?;
        let mut context = Context { count: [0; 2], hash: [0; 8], wbuf: [0; 16] };
        let mut buf = vec![0u8; 1 << 20];
        let mut digest = [0u8; 32];
        // SAFETY: a context of the header's own layout, begun before it is
        // used.
        done(unsafe { CC_SHA256_Init(&mut context) })?;
        loop {
            let n = match file.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            };
            // SAFETY: `n` bytes of `buf` were just read, at most 1 MiB.
            done(unsafe { CC_SHA256_Update(&mut context, buf.as_ptr().cast(), n as u32) })?;
        }
        // SAFETY: 32 bytes, as a SHA-256 is.
        done(unsafe { CC_SHA256_Final(digest.as_mut_ptr(), &mut context) })?;
        Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
    }

    #[cfg(test)]
    #[test]
    fn it_is_sha_256() {
        let path = std::env::temp_dir().join(format!("pill-dictation-sha-{}", std::process::id()));
        for len in [0usize, 3, 64, (1 << 20) + 7] {
            let bytes: Vec<u8> = (0..len).map(|i| i as u8).collect();
            std::fs::write(&path, &bytes).unwrap();
            assert_eq!(sha256(&path).unwrap(), super::tests::sum(&bytes), "{len} bytes");
        }
        let _ = std::fs::remove_file(&path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn sum(bytes: &[u8]) -> String {
        use sha2::Digest as _;
        sha2::Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
    }

    const ORT: &str = "libonnxruntime.dylib";
    const C_API: &str = "libsherpa-onnx-c-api.dylib";

    /// A folder of its own (by its real path), and pins that take `ort` and
    /// `api` for its two files.
    fn folder(name: &str) -> (PathBuf, Pinned) {
        let dir = std::env::temp_dir().join(format!("pill-dictation-pins-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sums: [&'static str; 2] = [b"ort", b"api"].map(|bytes| &*sum(bytes).leak());
        (std::fs::canonicalize(dir).unwrap(), Pinned { arch: "any", archive_sha256: "", files: [(ORT, sums[0]), (C_API, sums[1])] })
    }

    fn checked(lib: &Path, pinned: &Pinned) -> Result<PathBuf, String> {
        check(lib, pinned, |path| Ok(sum(&std::fs::read(path)?)))
    }

    /// The two files, as the pins want them, in `dir`: the C library's path.
    #[cfg(unix)] // as the two tests that use it
    fn genuine(dir: &Path) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(ORT), "ort").unwrap();
        std::fs::write(dir.join(C_API), "api").unwrap();
        dir.join(C_API)
    }

    /// Both files must be the pinned ones, the one the C library loads as
    /// much as itself; under another name, or missing, neither is taken.
    #[test]
    fn only_the_two_pinned_files_are_taken() {
        let (dir, pinned) = folder("two");
        let (ort, c_api) = (dir.join(ORT), dir.join(C_API));
        std::fs::write(&c_api, "api").unwrap();
        assert!(checked(&c_api, &pinned).unwrap_err().contains("libonnxruntime.dylib could not be read"));
        std::fs::write(&ort, "ort").unwrap();
        assert_eq!(checked(&c_api, &pinned), Ok(c_api.clone()));
        for (file, was) in [(&ort, "ort"), (&c_api, "api")] {
            std::fs::write(file, "another").unwrap();
            let why = checked(&c_api, &pinned).unwrap_err();
            assert!(why.starts_with(&file.display().to_string()) && why.contains("not the file this program is pinned to"), "{why}");
            std::fs::remove_file(file).unwrap();
            std::fs::create_dir(file).unwrap();
            let why = checked(&c_api, &pinned).unwrap_err();
            assert!(why.starts_with(&file.display().to_string()) && why.contains("is not a file"), "{why}");
            std::fs::remove_dir(file).unwrap();
            std::fs::write(file, was).unwrap();
        }
        let renamed = dir.join("libother.dylib");
        std::fs::write(&renamed, "api").unwrap();
        assert!(checked(&renamed, &pinned).unwrap_err().contains("is not a `libsherpa-onnx-c-api.dylib`"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A link is never followed to a file: the loader would look beside the
    /// file it leads to, where nothing was checked.
    #[cfg(unix)]
    #[test]
    fn a_library_that_is_a_link_is_refused() {
        use std::os::unix::fs::symlink;
        let (dir, pinned) = folder("links");
        let (stage, other) = (dir.join("stage"), dir.join("other"));
        let (c_api, elsewhere) = (genuine(&stage), genuine(&other));
        // Beside where the link leads, an ONNX Runtime that is not the pinned one.
        std::fs::write(other.join(ORT), "hostile").unwrap();
        std::fs::remove_file(&c_api).unwrap();
        symlink(&elsewhere, &c_api).unwrap();
        let why = checked(&c_api, &pinned).unwrap_err();
        assert_eq!(why, format!("{} is a link, not the file itself: it is not loaded", c_api.display()));
        // The ONNX Runtime alone a link, to the very file pinned.
        let c_api = {
            std::fs::remove_file(&c_api).unwrap();
            genuine(&stage)
        };
        std::fs::rename(stage.join(ORT), other.join(ORT)).unwrap();
        symlink(other.join(ORT), stage.join(ORT)).unwrap();
        let why = checked(&c_api, &pinned).unwrap_err();
        assert_eq!(why, format!("{} is a link, not the file itself: it is not loaded", stage.join(ORT).display()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A folder may be reached through a link, or by a path from the current
    /// one, down to the bare file name: what is checked, and handed back to
    /// load, is the real folder's.
    #[cfg(unix)]
    #[test]
    fn what_is_loaded_is_an_absolute_path_with_no_link_in_it() {
        let (dir, pinned) = folder("paths");
        let c_api = genuine(&dir.join("lib"));
        std::os::unix::fs::symlink(dir.join("lib"), dir.join("by-link")).unwrap();
        assert_eq!(checked(&dir.join("by-link").join(C_API), &pinned), Ok(c_api.clone()));
        assert_eq!(checked(&dir.join("by-link/../lib").join(C_API), &pinned), Ok(c_api.clone()));
        // The process's own folder: no other test here goes by it.
        let was = std::env::current_dir().unwrap();
        std::env::set_current_dir(dir.join("lib")).unwrap();
        let bare = [C_API, "./libsherpa-onnx-c-api.dylib", "../lib/libsherpa-onnx-c-api.dylib"].map(|path| checked(Path::new(path), &pinned));
        std::fs::write(ORT, "another").unwrap();
        let changed = checked(Path::new(C_API), &pinned);
        std::env::set_current_dir(was).unwrap();
        assert_eq!(bare, [Ok(c_api.clone()), Ok(c_api.clone()), Ok(c_api)]);
        assert!(changed.unwrap_err().starts_with(&dir.join("lib").join(ORT).display().to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_macs_pins_are_whole() {
        let hex = |sum: &str| sum.len() == 64 && sum.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        assert_eq!(MACOS.each_ref().map(|pinned| pinned.arch), ["x86_64", "aarch64"]);
        for pinned in &MACOS {
            assert!(hex(pinned.archive_sha256) && pinned.files.iter().all(|(_, sum)| hex(sum)), "{pinned:?}");
        }
    }
}
