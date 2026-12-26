fn main() {
    println!("cargo:rustc-env=OPT_LEVEL={}", std::env::var("OPT_LEVEL").unwrap());
    // Cargo tells a build script nothing of LTO: this is how README.md sets it.
    let lto = "CARGO_PROFILE_RELEASE_LTO";
    println!("cargo:rerun-if-env-changed={lto}");
    println!("cargo:rustc-env=LTO={}", std::env::var(lto).unwrap_or("false".into()));
}
