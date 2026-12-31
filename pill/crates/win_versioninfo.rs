// The version resource (`RT_VERSION`) of the programs Pill ships for Windows:
// who made each one, what it is and its version, as Explorer's Details and
// Microsoft Defender read it. Shared by the build script of every crate with
// such a program (each `include!`s this file, after `build_version.rs`), and
// written here so that it takes no crate and no resource compiler.
//
// It is a `.res` file, which both lld-link and MSVC's link.exe take as an
// input. Its bytes are the version's and the program's name's alone: no time,
// no path. `pill-vm-net`, which is Go, gets the same from
// `node/vm/net/internal/tools/winres`; `scripts/check-windows-crt.py
// --check-versioninfo` reads both back out of what was built.

/// Each program and what Windows calls it: its `FileDescription`.
const WINDOWS_PROGRAMS: &[(&str, &str)] = &[
    ("pill", "Pill CLI"),
    ("pill-hub", "Pill Hub"),
    ("pill-node", "Pill Node"),
    ("pill-dictation-worker", "Pill Dictation Worker"),
    ("pill-gateway", "Pill Gateway"),
    ("pill-watchdog", "Pill Watchdog"),
    ("pill-shim", "Pill Process Shim"),
    ("pill-printenv", "Pill Environment Reader"),
    ("pill-vm-krun", "Pill MicroVM Runtime"),
    ("pill-sendblue", "Pill Sendblue Plugin"),
    ("pill-linq", "Pill Linq Plugin"),
    ("pill-photon", "Pill Photon Plugin"),
    ("pill-whatsapp", "Pill WhatsApp Plugin"),
    ("pill-telegram", "Pill Telegram Plugin"),
    ("pill-zoho-cliq", "Pill Zoho Cliq Plugin"),
    ("pill-dropbox-sign", "Pill Dropbox Sign Plugin"),
    ("pill-quickbooks", "Pill QuickBooks Plugin"),
    ("pill-sandbox-boat", "Pill boat.dev Sandbox Plugin"),
    ("pill-sandbox-instabox", "Pill instabox.sh Sandbox Plugin"),
    ("pill-sandbox-daytona", "Pill Daytona Sandbox Plugin"),
    ("pill-sandbox-e2b", "Pill E2B Sandbox Plugin"),
    ("pill-sandbox-boxd", "Pill boxd Sandbox Plugin"),
    ("pill-sandbox-sprites", "Pill Sprites Sandbox Plugin"),
    ("pill-sandbox-modal", "Pill Modal Sandbox Plugin"),
    ("pill-sandbox-blaxel", "Pill Blaxel Sandbox Plugin"),
    ("pill-sandbox-morph", "Pill Morph Sandbox Plugin"),
];

/// Links its version resource into each of `programs`, this crate's own, when
/// they are built for Windows (MSVC: MinGW's ld takes no `.res`). Elsewhere it
/// does nothing.
fn embed_windows_version(programs: &[&str]) {
    println!("cargo:rerun-if-changed=build.rs");
    let target = |key: &str| std::env::var(key).unwrap_or_default();
    if target("CARGO_CFG_TARGET_OS") != "windows" || target("CARGO_CFG_TARGET_ENV") != "msvc" {
        return;
    }
    let version = build_version();
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    for program in programs {
        let path = out.join(format!("{program}.res"));
        let res = version_res(&version, program);
        std::fs::write(&path, res).unwrap_or_else(|err| panic!("{} does not write: {err}", path.display()));
        println!("cargo:rustc-link-arg-bin={program}={}", path.display());
    }
}

/// The `.res` file: the empty entry every one starts with, then the version.
fn version_res(version: &str, program: &str) -> Vec<u8> {
    let info = version_info(version, program);
    let mut out = Vec::new();
    // DataSize, HeaderSize, type, name (each 0xFFFF and a number), DataVersion,
    // MemoryFlags, LanguageId, Version, Characteristics.
    let mut entry = |size: usize, kind: u16, name: u16, flags: u16, language: u16| {
        out.extend(u32::try_from(size).expect("a small resource").to_le_bytes());
        out.extend(32u32.to_le_bytes());
        for word in [0xFFFF, kind, 0xFFFF, name, 0, 0, flags, language, 0, 0, 0, 0] {
            out.extend(word.to_le_bytes());
        }
    };
    entry(0, 0, 0, 0, 0);
    entry(info.len(), 16, 1, 0x0030, 0x0409); // RT_VERSION, 1, MOVEABLE | PURE, en-US
    out.extend(info);
    pad4(&mut out);
    out
}

/// The `VS_VERSIONINFO` of a program at a version (`MAJOR.MINOR.PATCH[-pre]`).
fn version_info(version: &str, program: &str) -> Vec<u8> {
    let description = WINDOWS_PROGRAMS.iter().find(|(name, _)| *name == program).unwrap_or_else(|| panic!("`{program}` has no description in win_versioninfo.rs")).1;
    // Windows has 16 bits for each part.
    let core = version.split_once('-').map_or(version, |(core, _)| core);
    let parts: Vec<u16> = core.split('.').map(|part| part.parse().unwrap_or_else(|_| panic!("version `{version}`: a Windows program's has parts of 0 to 65535"))).collect();
    let [major, minor, patch] = parts[..] else { panic!("version `{version}` is not MAJOR.MINOR.PATCH") };
    let (high, low) = (u32::from(major) << 16 | u32::from(minor), u32::from(patch) << 16);

    // VS_FIXEDFILEINFO: signature, structure version, file version, product
    // version, flags' mask, flags, VOS_NT_WINDOWS32, VFT_APP, subtype, date.
    let fixed: Vec<u8> = [0xFEEF_04BD, 0x0001_0000, high, low, high, low, 0x3F, 0, 0x0004_0004, 1, 0, 0, 0].iter().flat_map(|word: &u32| word.to_le_bytes()).collect();
    let (file_version, file_name) = (format!("{major}.{minor}.{patch}.0"), format!("{program}.exe"));
    let strings: Vec<Vec<u8>> = [
        ("CompanyName", "Pill Technologies OÜ"),
        ("FileDescription", description),
        ("FileVersion", file_version.as_str()),
        ("InternalName", program),
        ("LegalCopyright", "Copyright © 2026 Pill Technologies OÜ"),
        ("OriginalFilename", file_name.as_str()),
        ("ProductName", "Pill"),
        ("ProductVersion", version),
    ]
    .iter()
    .map(|(key, value)| version_block(key, true, &utf16z(value), &[]))
    .collect();
    let table = version_block("040904B0", true, &[], &strings); // en-US, UTF-16
    let translation: Vec<u8> = [0x0409u16, 0x04B0].iter().flat_map(|word| word.to_le_bytes()).collect();
    version_block(
        "VS_VERSION_INFO",
        false,
        &fixed,
        &[version_block("StringFileInfo", true, &[], &[table]), version_block("VarFileInfo", true, &[], &[version_block("Translation", false, &translation, &[])])],
    )
}

/// One block of it: its length, its value's (in characters when `text`), its
/// key, its value and the blocks in it, each of those starting on 4 bytes. The
/// length leaves out what pads the next one.
fn version_block(key: &str, text: bool, value: &[u8], inner: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0; 2];
    let size = if text { value.len() / 2 } else { value.len() };
    out.extend(u16::try_from(size).expect("a short value").to_le_bytes());
    out.extend(u16::from(text).to_le_bytes());
    out.extend(utf16z(key));
    pad4(&mut out);
    out.extend(value);
    for block in inner {
        pad4(&mut out);
        out.extend(block);
    }
    let length = u16::try_from(out.len()).expect("a short block");
    out[..2].copy_from_slice(&length.to_le_bytes());
    out
}

fn utf16z(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn pad4(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(4), 0);
}
