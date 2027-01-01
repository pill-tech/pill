//! Links libkrun from `LIBKRUN_LIB_DIR` (what `libkrun.sh` built) and has
//! the helper find it beside itself when installed: `lib/` next to the
//! helper (the CLI tarball), `../lib/pill` (the .deb and the AppImage put it
//! in /usr/lib/pill, clear of a distribution's own libkrun), `../lib` and, on
//! macOS, `../Frameworks` (the desktop app).
//!
//! Windows links libkrun 2.0's import library (`krun.lib`, which
//! build-windows.sh puts in `LIBKRUN_LIB_DIR`) and delay-loads `krun.dll`,
//! which Windows finds beside the helper the first time it is called. The
//! helper carries its name, maker and version there
//! (`pill/crates/win_versioninfo.rs`).

include!("../../../build_version.rs");
include!("../../../win_versioninfo.rs");

fn main() {
    embed_windows_version(&["pill-vm-krun"]);
    println!("cargo:rerun-if-env-changed=LIBKRUN_LIB_DIR");
    if let Some(dir) = std::env::var_os("LIBKRUN_LIB_DIR") {
        println!("cargo:rustc-link-search=native={}", std::path::Path::new(&dir).display());
    }
    println!("cargo:rustc-link-lib=dylib=krun");
    match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("linux") => {
            for path in ["$ORIGIN/lib", "$ORIGIN/../lib/pill", "$ORIGIN/../lib"] {
                println!("cargo:rustc-link-arg=-Wl,-rpath,{path}");
            }
            // The rpath above is searched before LD_LIBRARY_PATH (DT_RPATH,
            // not DT_RUNPATH): the helper takes the libkrun it shipped with.
            println!("cargo:rustc-link-arg=-Wl,--disable-new-dtags");
        }
        Ok("windows") => {
            // krun.dll imports WinHvPlatform.dll, which is there only once
            // the optional feature is on: loaded when first called (never by
            // `probe`), the helper still starts without it and says so.
            println!("cargo:rustc-link-arg=/DELAYLOAD:krun.dll");
            // Only the supervisor calls userenv.dll (the profiles, the user's
            // folders), but the worker is this same program: with a restricted
            // token (`confine::Mode::Restricted`) it may not open the file,
            // which is no KnownDLL, and would end before `main` (0xC0000135).
            println!("cargo:rustc-link-arg=/DELAYLOAD:userenv.dll");
            println!("cargo:rustc-link-lib=delayimp");
        }
        Ok("macos") => {
            for path in ["@executable_path/lib", "@executable_path/../lib", "@executable_path/../Frameworks"] {
                println!("cargo:rustc-link-arg=-Wl,-rpath,{path}");
            }
            println!("cargo:rustc-link-lib=framework=Hypervisor");
        }
        _ => {}
    }
}
