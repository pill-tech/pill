//! ImageMagick's strict policy for a call from elsewhere (`#51068`,
//! Review 1 N1): a proxied run of ImageMagick (`dev.pill.imagemagick`, or
//! any of its programs, by the name its manifest gives, the file that leads
//! to, what that file's `#!` line runs or a helper program:
//! [`is_imagemagick`]) reads the node's own `policy.xml`
//! ([`POLICY_SOURCE`], `imagemagick-policy.xml`), which denies `@file`
//! paths, the coders that read or render any file, run a script, delete
//! what they read or reach the network (`TEXT`, `MSL`, `EPHEMERAL`,
//! `8BIM*`, `URL`, `HTTP(S)`, `FTP`, `MVG`, `MSVG`, `VID`, `SHOW`, `WIN`,
//! `X`) and every external delegate, and holds what one run may take
//! (`domain="resource"`: an image's sides, frames, pixels in memory and in
//! temporary files, and the time each image may take; `domain="system"`:
//! `max-memory-request`, one allocation's size). The word check
//! (`runtime.block_coder_paths`) never sees a coder chain a file read
//! inside the run names (an SVG's `href`, an MVG script); this policy does.
//!
//! - **The node's own variable.** `MAGICK_CONFIGURE_PATH` is set to the
//!   policy's folder on a proxied run alone, after every other variable;
//!   a manifest, profile or secret never names it, nor `MAGICK_HOME`,
//!   `MAGICK_CODER_MODULE_PATH` or `MAGICK_CODER_FILTER_PATH`
//!   (`DANGEROUS_ENV`).
//! - **No configure folder a caller could write.** ImageMagick also reads
//!   `policy.xml` from `$XDG_CONFIG_HOME/ImageMagick`,
//!   `$HOME/.config/ImageMagick` and `$HOME/.magick`, where a later rule
//!   may grant what this policy denies. Where the run's `HOME` or
//!   `XDG_CONFIG_HOME` is a folder it writes (the profile's own), a run
//!   finding any of those (a folder, a file or a link) does not start
//!   ([`writable_configure_dirs`]; on Windows the application data folders
//!   too). `$HOME/.magick` is ImageMagick 6's, looked in all the same. It
//!   reads them from the folder it starts in too, which is empty but for the
//!   files a caller gave the run (`input_files`, off for ImageMagick): one
//!   that holds any configure file does not start ([`configure_file_in`]).
//! - **No program that is a script.** ImageMagick started under a name
//!   ending in `script` runs its first word as a script, past the
//!   manifest's blocked `-script`: refused, as the program, what its `#!`
//!   line runs or a helper ([`script_started`]).
//! - **Temporary files in the run's own folder.** ImageMagick keeps large
//!   images in files (up to the policy's `disk`) and removes them as it
//!   ends, but a run the node stops (its time limit) is killed first. So
//!   its temporary folder is the run's own (`<data>/integrations/runs/<id>`),
//!   never the profile's `tmp`: the node removes it however the run ends,
//!   and sweeps what a crash left as it starts ([`keep_temporary_files_in`]).
//!   The policy says so too (`temporary-path`, `.`: a run starts in that
//!   folder), since a call's own `-set registry:temporary-path` is read
//!   before the variables, and the policy's after both.
//! - **A folder of its own.** The policy is written once per version to
//!   `<data>/integrations/runtime/imagemagick-policy-<sha>/policy.xml`
//!   ([`super::uber_guard::materialize_source_in`]: `0700` folders that are
//!   no links, the file `0444`, this user's, one link, exactly these bytes,
//!   renamed into place), and only that folder is added to what the run's
//!   OS sandbox reads, never the runtime folder above it nor anything it
//!   writes. Anything else found in it is removed: ImageMagick reads more
//!   than `policy.xml` from a configure folder (`delegates.xml`).
//! - **Fails closed.** A proxied ImageMagick run whose policy cannot be
//!   made as shipped, or whose folder would be split as a configure path
//!   (`:`; `;` on Windows), does not start. A run on the member's own machine
//!   keeps the policy the member's ImageMagick has.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use pill_proto::integrations_exec::IntegrationRunSpec;
use sha2::{Digest, Sha256};

use super::uber_guard::tried;

/// The policy, as the node ships it.
pub(crate) const POLICY_SOURCE: &str = include_str!("imagemagick-policy.xml");
/// The variable ImageMagick reads its configure folders from.
pub(crate) const CONFIGURE_ENV: &str = "MAGICK_CONFIGURE_PATH";
/// The variables a program looks up its temporary folder in: ImageMagick's
/// own first (`GetPathTemplate`, `MagickCore/utility.c`), then the one every
/// system's programs read.
const TEMPORARY_ENV: [&str; 2] = ["MAGICK_TEMPORARY_PATH", "TMPDIR"];
/// The ones Windows' programs read too.
const WINDOWS_TEMPORARY_ENV: [&str; 2] = ["TMP", "TEMP"];
/// The file ImageMagick reads its policy from, in a configure folder.
const FILE: &str = "policy.xml";
/// ImageMagick's ids: the catalog's and the manifest's.
const IDS: [&str; 2] = ["imagemagick", "dev.pill.imagemagick"];
/// ImageMagick's programs: `magick` and the commands it is also run as.
const PROGRAMS: [&str; 10] = ["magick", "convert", "mogrify", "identify", "composite", "montage", "conjure", "compare", "stream", "magick-script"];

/// The programs a run starts, or may start, that are looked at by name.
#[derive(Clone, Copy)]
pub(crate) struct Programs<'a> {
    /// The file the run starts, links followed (`Runner::locate`).
    pub program: &'a Path,
    /// What its `#!` line runs (`ExecAllow::program_chain`).
    pub chain: &'a [PathBuf],
    /// Its helper programs (`runtime.exec_helpers`) and what their `#!`
    /// lines run (`ExecAllow::helper_chains`).
    pub helpers: &'a [PathBuf],
}

#[cfg(test)]
impl<'a> Programs<'a> {
    /// A program that is no script and has no helper.
    pub(crate) fn alone(program: &'a Path) -> Self {
        Self { program, chain: &[], helpers: &[] }
    }
}

/// Whether a run is ImageMagick's: itself ([`is_itself`]), or by the name of
/// what its `#!` line runs or of a helper program: a wrapper with
/// `exec_helpers: ["magick"]` starts ImageMagick too, and hands it the
/// variables it was given. One that starts ImageMagick some other way (from
/// a package's own folder, or a copy under another name) is not seen here:
/// the OS's sandbox alone holds it.
pub(crate) fn is_imagemagick(run: &IntegrationRunSpec, programs: Programs) -> bool {
    is_itself(run, programs.program) || programs.chain.iter().chain(programs.helpers).any(|file| both_names(file).iter().any(|name| is_a_program(name)))
}

/// Whether the run's own program is ImageMagick: by its integration's id (the
/// spaces around it left off, as its folder is found: `integration_ok`), or
/// by the program's file name, as its manifest names it or as the file that
/// leads to: a custom manifest's `im` that links to `magick` is ImageMagick.
fn is_itself(run: &IntegrationRunSpec, program: &Path) -> bool {
    IDS.iter().any(|id| run.integration_id.trim().eq_ignore_ascii_case(id)) || names_of(run, program).iter().any(|name| is_a_program(name))
}

/// Whether a file's name is one of ImageMagick's [`PROGRAMS`]: any case,
/// `.exe` left off (`/opt/im/bin/Magick.EXE`) and a Debian build's
/// `-im6`/`-im7` suffix too (`convert-im6.q16`, `identify-im6.q16hdri`).
fn is_a_program(name: &str) -> bool {
    PROGRAMS.contains(&debian_base(&bare_name(name)))
}

/// A run's program by both its names: the one its manifest gives, and the
/// file that leads to, which is what starts.
fn names_of<'a>(run: &'a IntegrationRunSpec, program: &'a Path) -> [Cow<'a, str>; 2] {
    [Cow::Borrowed(run.program.as_str()), program.to_string_lossy()]
}

/// A `#!` line's program or a helper by both its names: as it is named,
/// which is the name it is started under, and with links followed (as named
/// where it cannot be).
fn both_names(file: &Path) -> [String; 2] {
    let named = file.to_string_lossy().into_owned();
    let real = std::fs::canonicalize(file).map_or_else(|_| named.clone(), |real| real.to_string_lossy().into_owned());
    [named, real]
}

/// A program's file name, lower case, `.exe` left off.
fn bare_name(program: &str) -> String {
    let name = program.rsplit(['/', '\\']).next().unwrap_or_default().to_ascii_lowercase();
    name.strip_suffix(".exe").map(str::to_owned).unwrap_or(name)
}

/// A Debian alternative's base name (`convert-im6.q16` is `convert`): what
/// comes before `-im6` or `-im7` where that ends the name or a `.` follows
/// it; any other name as it is.
fn debian_base(name: &str) -> &str {
    for suffix in ["-im6", "-im7"] {
        if let Some(at) = name.find(suffix)
            && matches!(name.as_bytes().get(at + suffix.len()), None | Some(b'.'))
        {
            return &name[..at];
        }
    }
    name
}

/// Whether ImageMagick started under this name reads its first word as a
/// script of its own arguments: `MagickImageCommand` takes a program whose
/// name ends in `script`, any case, as run with `-script` (`magick-script -`
/// runs its standard input; `MagickWand/magick-cli.c:1329-1336` at
/// 7.1.2-37), a switch no blocked flag sees. By the file name, `.exe` left
/// off, as it is and as a Debian alternative's base name
/// (`magick-script-im7.q16`).
fn runs_a_script(program: &str) -> bool {
    let name = bare_name(program);
    name.ends_with("script") || debian_base(&name).ends_with("script")
}

/// The name of an ImageMagick this run starts, or may start, that would run
/// its first word as a script ([`runs_a_script`]).
///
/// - Where the run's own program is ImageMagick ([`is_itself`]): any name
///   that ends in `script`, the program's or one its `#!` line runs (a
///   `magick` that is `#!/usr/bin/env magick-script`).
/// - Anywhere else, a helper always: only a file that is ImageMagick by
///   either of its names. Another tool's own script (`tool-script`,
///   `Rscript`) or a helper such as `ghostscript` is none of this policy's.
fn script_started(run: &IntegrationRunSpec, programs: Programs) -> Option<String> {
    let itself = is_itself(run, programs.program);
    let scripted = |names: [String; 2], any: bool| if any || names.iter().any(|name| is_a_program(name)) { names.into_iter().find(|name| runs_a_script(name)) } else { None };
    scripted(names_of(run, programs.program).map(Cow::into_owned), itself)
        .or_else(|| programs.chain.iter().find_map(|file| scripted(both_names(file), itself)))
        .or_else(|| programs.helpers.iter().find_map(|file| scripted(both_names(file), false)))
}

/// Whether `folder` would be split into more than one configure folder:
/// ImageMagick splits `MAGICK_CONFIGURE_PATH` at `;` on Windows and at `:`
/// elsewhere, so `C:\…\imagemagick-policy-…` is one folder there.
fn splits_configure_path(folder: &str, windows: bool) -> bool {
    folder.contains(if windows { ';' } else { ':' })
}

/// The configure folders ImageMagick reads beside `MAGICK_CONFIGURE_PATH`
/// that this run could have written, on this system
/// ([`writable_configure_dirs_for`]).
fn writable_configure_dirs(env: &BTreeMap<String, String>, write: &[PathBuf]) -> Vec<PathBuf> {
    writable_configure_dirs_for(env, write, cfg!(windows))
}

/// `$XDG_CONFIG_HOME/ImageMagick`, `$HOME/.config/ImageMagick` and
/// ImageMagick 6's `$HOME/.magick`, each only where the run's own
/// `XDG_CONFIG_HOME` or `HOME` (as `env` sets it) is an absolute folder
/// inside one it writes (the profile's). A `HOME` it never writes (the
/// member's own, where it is not moved) is never one: what is there is the
/// member's to say.
///
/// On Windows ImageMagick 7 also reads `ImageMagick` in the first of
/// `LOCALAPPDATA`, `APPDATA` and `USERPROFILE` that is set, where
/// `XDG_CONFIG_HOME` is not (`MagickCore/configure.c:954-974` at 7.1.2-37).
/// Every one is looked in, whatever else is set, and `USERPROFILE`'s
/// `.config\ImageMagick` and `.magick` as `HOME`'s are. One the run does not
/// set is its `HOME` there, as the confined program is given it
/// (`integration_egress::w0::launch_env`).
fn writable_configure_dirs_for(env: &BTreeMap<String, String>, write: &[PathBuf], windows: bool) -> Vec<PathBuf> {
    // Windows tells no variable apart by its case, so every one that names
    // it is read: which one a program would see is not ours to say.
    let values = |name: &str| -> Vec<&str> { env.iter().filter(|(key, value)| !value.is_empty() && if windows { key.eq_ignore_ascii_case(name) } else { key.as_str() == name }).map(|(_, value)| value.as_str()).collect() };
    let written = |folder: &str| if windows { windows_inside(folder, write) } else { folder.starts_with('/') && write.iter().any(|dir| Path::new(folder).starts_with(dir)) };
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut add = |folders: &[&str], below: &[&[&str]]| {
        for folder in folders.iter().filter(|folder| written(folder)) {
            for names in below {
                // Joined by Windows' own separator whatever system this is
                // tested on.
                let dir = if windows { PathBuf::from(format!("{}\\{}", folder.trim_end_matches(['/', '\\']), names.join("\\"))) } else { names.iter().fold(PathBuf::from(folder), |dir, name| dir.join(name)) };
                if !dirs.contains(&dir) {
                    dirs.push(dir);
                }
            }
        }
    };
    let home = values("HOME");
    add(&values("XDG_CONFIG_HOME"), &[&["ImageMagick"]]);
    add(&home, &[&[".config", "ImageMagick"], &[".magick"]]);
    if windows {
        let or_home = |name: &str| Some(values(name)).filter(|values| !values.is_empty()).unwrap_or_else(|| home.clone());
        add(&or_home("LOCALAPPDATA"), &[&["ImageMagick"]]);
        add(&or_home("APPDATA"), &[&["ImageMagick"]]);
        add(&or_home("USERPROFILE"), &[&["ImageMagick"], &[".config", "ImageMagick"], &[".magick"]]);
    }
    dirs
}

/// Whether `folder` is an absolute Windows path (a drive's or a share's) at
/// or below one of `write`, as Windows tells names apart: any case, either
/// separator, the verbatim prefix left off ([`super::windows_name`]).
fn windows_inside(folder: &str, write: &[PathBuf]) -> bool {
    let name = |text: &str| super::windows_name(text).trim_end_matches('/').to_owned();
    let folder = name(folder);
    let absolute = folder.starts_with("//") || matches!(folder.as_bytes(), [drive, b':', b'/', ..] if drive.is_ascii_alphabetic());
    absolute
        && write.iter().any(|dir| {
            let dir = name(&dir.to_string_lossy());
            !dir.is_empty() && folder.strip_prefix(&dir).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        })
}

/// The configure files ImageMagick looks for by name in each configure
/// folder and in the folder it starts in (`MagickCore/configure.c`; the
/// fonts' own, `type-*.xml`, are named by `type.xml`).
const CONFIGURE_FILES: [&str; 15] = [
    FILE, "delegates.xml", "type.xml", "coder.xml", "colors.xml", "configure.xml", "english.xml", "francais.xml", "locale.xml", "log.xml", "magic.xml", "mime.xml", "quantization-table.xml", "thresholds.xml", "type.mgk",
];

/// A configure file ImageMagick would read in `folder`, where its run
/// starts, by any spelling its disk takes for one: a file, a folder or a
/// link. None in one that is not there; one that cannot be looked in is an
/// error.
fn configure_file_in(folder: &Path) -> Result<Option<String>, String> {
    let unread = |err: std::io::Error| format!("the run's own folder could not be looked in for ImageMagick's configuration: {err} (the run was not started)");
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(unread(err)),
    };
    for entry in entries {
        let name = entry.map_err(unread)?.file_name().to_string_lossy().into_owned();
        if pill_proto::integrations_exec::input_name_is(&name, &CONFIGURE_FILES) {
            return Ok(Some(name));
        }
    }
    Ok(None)
}

/// Whether `dir` is a real folder: one, and no link.
fn real_folder(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir).is_ok_and(|meta| meta.file_type().is_dir())
}

/// Whether a run starts under the strict policy: ImageMagick's, held as a
/// call from elsewhere (`proxied`).
pub(crate) fn applies(run: &IntegrationRunSpec, programs: Programs, proxied: bool) -> bool {
    proxied && is_imagemagick(run, programs)
}

/// The policy's folder name, by what it holds.
fn folder_name() -> String {
    let digest = Sha256::digest(POLICY_SOURCE.as_bytes());
    let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("imagemagick-policy-{hex}")
}

/// The policy on disk, made or checked: the folder that holds it alone,
/// for `MAGICK_CONFIGURE_PATH` and the OS sandbox's reads.
pub(crate) fn materialize(data: &Path) -> Result<PathBuf, String> {
    const WHAT: &str = "ImageMagick's strict policy";
    let root = data.join(super::DIR);
    let runtime = root.join(super::uber_guard::RUNTIME);
    let dir = runtime.join(folder_name());
    // Two first runs at once: the other may make a folder between this
    // one's look and its own `mkdir`, or on Windows have the file open as
    // this one replaces it: tried again after a pause, and at the last what
    // is there is taken only as shipped, in real folders.
    let file = match tried(|| super::uber_guard::materialize_source_in(data, &[&folder_name()], FILE, POLICY_SOURCE, WHAT)) {
        Ok(file) => file,
        Err(_) if [root.as_path(), runtime.as_path(), dir.as_path()].into_iter().all(real_folder) && super::uber_guard::kept_as_shipped(&dir.join(FILE), POLICY_SOURCE) => dir.join(FILE),
        Err(err) => return Err(err),
    };
    // Nothing but the policy: ImageMagick reads any configure file it
    // finds in the folder (`delegates.xml`, `type.xml`).
    tried(|| super::uber_guard::remove_strays(&dir, &[FILE], WHAT))?;
    // Looked at again after a pause too: another first run may be renaming
    // its own copy, the same bytes, over this one as it is read.
    tried(|| if super::uber_guard::kept_as_shipped(&file, POLICY_SOURCE) { Ok(()) } else { Err(format!("{WHAT} could not be kept as shipped: the run was not started")) })?;
    Ok(dir)
}

/// Points a run's temporary files at `folder`: every variable a program
/// finds its temporary folder by ([`TEMPORARY_ENV`]; on Windows
/// [`WINDOWS_TEMPORARY_ENV`] too), one already there under any case taken
/// out first, so none is left to win.
fn keep_temporary_files_in(env: &mut BTreeMap<String, String>, folder: &str, windows: bool) {
    let names = TEMPORARY_ENV.iter().chain(if windows { &WINDOWS_TEMPORARY_ENV[..] } else { &[] });
    for name in names {
        env.retain(|key, _| !key.eq_ignore_ascii_case(name));
        env.insert((*name).to_owned(), folder.to_owned());
    }
}

/// A run's environment and OS sandbox held to the strict policy where it
/// applies ([`applies`]): a program that would run a script refused
/// ([`script_started`]), the policy made ([`materialize`]),
/// `MAGICK_CONFIGURE_PATH` set to its folder alone, and that folder (never
/// the runtime folder above it) read, never written, in the run's sandbox;
/// and its temporary files kept in the run's own folder, the first it writes
/// (`Runner::prepare`; [`keep_temporary_files_in`]).
/// A proxied ImageMagick run with no sandbox or no folder of its own, whose
/// policy cannot be made,
/// or that finds a configure folder it could have written
/// ([`writable_configure_dirs`]) or a configure file in the folder it starts
/// in ([`configure_file_in`]), does not start; any other run is left as
/// it is. Called once `env` is the run's own (`HOME`, the XDG folders).
pub(crate) fn hold(data: &Path, run: &IntegrationRunSpec, programs: Programs, proxied: bool, env: &mut BTreeMap<String, String>, confine: Option<&mut super::Confine>) -> Result<(), String> {
    if !applies(run, programs, proxied) {
        return Ok(());
    }
    let confine = confine.ok_or("a call from elsewhere to ImageMagick runs in the OS's sandbox alone: the run was not started")?;
    // A program named `…script` runs its first word as a script, past every
    // flag the manifest blocks. Read on the name the manifest gives and on
    // the file it leads to: links are followed before it starts
    // (`Runner::find`), so that file's name is the one ImageMagick sees.
    if let Some(name) = script_started(run, programs) {
        let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
        return Err(format!(
            "ImageMagick started as `{}` runs its first word as a script (a program whose name ends in `script` does): a call from elsewhere may not, use `magick` (the run was not started)",
            name
        ));
    }
    let temporary = confine.write.first().ok_or("a call from elsewhere to ImageMagick has no folder of its own to keep temporary files in: the run was not started")?;
    let temporary = temporary.to_str().ok_or("the run's own folder is not UTF-8, and ImageMagick keeps its temporary files there: the run was not started")?.to_owned();
    // So would one in the folder it starts in, its own: what a caller put
    // there (`input_files`) is the caller's word.
    if let Some(found) = configure_file_in(Path::new(&temporary))? {
        return Err(format!("{found} is in the run's own folder, and ImageMagick would read its configuration there: a call from elsewhere may not give it one (the run was not started)"));
    }
    // A `policy.xml` in a configure folder a call could have written would
    // be read after this one's, and may grant what it denies.
    for found in writable_configure_dirs(env, &confine.write) {
        if std::fs::symlink_metadata(&found).is_ok() {
            return Err(format!(
                "{} is in a folder a call from elsewhere may write, and ImageMagick would read its configuration there: remove it from this profile's folder, then retry (the run was not started)",
                found.display()
            ));
        }
    }
    let dir = materialize(data)?;
    let text = dir.to_str().ok_or("ImageMagick's strict policy's folder is not UTF-8: the run was not started")?;
    if splits_configure_path(text, cfg!(windows)) {
        return Err("ImageMagick's strict policy's folder holds the character that splits a configure path (`:`; `;` on Windows): the run was not started".into());
    }
    if confine.write.iter().any(|write| dir.starts_with(write) || write.starts_with(&dir)) {
        return Err("ImageMagick's strict policy's folder overlaps a folder its run writes: the run was not started".into());
    }
    if !confine.read.contains(&dir) {
        confine.read.push(dir.clone());
    }
    env.insert(CONFIGURE_ENV.to_owned(), text.to_owned());
    keep_temporary_files_in(env, &temporary, cfg!(windows));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(integration: &str, program: &str) -> IntegrationRunSpec {
        IntegrationRunSpec { integration_id: integration.into(), profile: "default".into(), program: program.into(), ..IntegrationRunSpec::default() }
    }

    /// A run whose program is no link: the file it starts has its name.
    fn plain(run: &IntegrationRunSpec) -> Programs<'_> {
        Programs::alone(Path::new(&run.program))
    }

    #[test]
    fn imagemagick_is_known_by_its_ids_or_any_of_its_programs() {
        let is_imagemagick = |run: &IntegrationRunSpec| super::is_imagemagick(run, plain(run));
        let applies = |run: &IntegrationRunSpec, proxied: bool| super::applies(run, plain(run), proxied);
        assert!(is_imagemagick(&run("imagemagick", "magick")));
        assert!(is_imagemagick(&run("dev.pill.imagemagick", "anything")));
        assert!(is_imagemagick(&run("DEV.PILL.IMAGEMAGICK", "anything")));
        assert!(is_imagemagick(&run(" imagemagick ", "anything")), "its folder is found without the spaces");
        for program in [
            "magick",
            "convert",
            "mogrify",
            "identify",
            "composite",
            "montage",
            "conjure",
            "compare",
            "stream",
            "magick-script",
            "Magick",
            "CONVERT.EXE",
            "magick.exe",
            "/opt/im/bin/magick",
            "C:\\im\\Convert.exe",
            "./bin/identify",
            // Debian's alternatives.
            "convert-im6.q16",
            "/usr/bin/identify-im6.q16hdri",
            "mogrify-im7",
            "Compare-IM7.Q16HDRI",
            "stream-im6",
        ] {
            assert!(is_imagemagick(&run("custom", program)), "{program}");
        }
        for program in ["ffmpeg", "magick2", "xconvert", "magick.sh", "/opt/magick/bin/ffmpeg", "convert.exe.bak", "", "exe", "convert-im6x", "convert-im8.q16", "ffmpeg-im6.q16", "-im6", "streamer", "compare2"] {
            assert!(!is_imagemagick(&run("custom", program)), "{program}");
        }
        assert_eq!(debian_base("convert-im6.q16"), "convert");
        assert_eq!(debian_base("convert-im6"), "convert");
        assert_eq!(debian_base("convert-im6x"), "convert-im6x");
        assert!(applies(&run("dev.pill.imagemagick", "magick"), true));
        assert!(!applies(&run("dev.pill.imagemagick", "magick"), false), "a run on the member's own machine keeps its own policy");
        assert!(!applies(&run("ffmpeg", "ffmpeg"), true));
    }

    /// Review 1 Minor 6 (#54533): a custom manifest's `im` that links to
    /// ImageMagick is ImageMagick, and a link of its name to another tool
    /// still is by the name its manifest gives.
    #[test]
    fn imagemagick_is_known_by_the_file_its_program_links_to() {
        for file in ["/opt/homebrew/Cellar/imagemagick/7.1.2-37/bin/magick", "/usr/bin/convert-im6.q16", "/usr/bin/magick-im7.q16hdri", "/opt/im/bin/Magick.EXE", "\\\\?\\C:\\im\\magick.exe"] {
            let programs = Programs::alone(Path::new(file));
            assert!(is_imagemagick(&run("custom", "im"), programs), "{file}");
            assert!(applies(&run("custom", "im"), programs, true) && !applies(&run("custom", "im"), programs, false), "{file}");
        }
        assert!(is_imagemagick(&run("custom", "magick"), Programs::alone(Path::new("/opt/im/libexec/im-7.1"))), "the manifest's own name still counts");
        assert!(is_imagemagick(&run("dev.pill.imagemagick", "im"), Programs::alone(Path::new("/opt/im/libexec/im-7.1"))));
        // By the file alone, never a folder on its path.
        for file in ["/opt/magick/bin/ffmpeg", "/usr/bin/gs", "/opt/im/bin/magick.sh"] {
            assert!(!is_imagemagick(&run("custom", "im"), Programs::alone(Path::new(file))), "{file}");
        }
    }

    #[test]
    fn a_configure_path_is_split_at_semicolon_on_windows_and_colon_elsewhere() {
        assert!(!splits_configure_path("C:\\Users\\a\\AppData\\pill\\integrations\\runtime\\imagemagick-policy-0011", true));
        assert!(splits_configure_path("C:\\a;b", true));
        assert!(splits_configure_path("/data/a:b/imagemagick-policy-0011", false));
        assert!(!splits_configure_path("/data/a;b/imagemagick-policy-0011", false));
        assert!(!splits_configure_path("/Users/a/Library/Application Support/pill/integrations/runtime/imagemagick-policy-0011", false));
    }

    #[test]
    fn only_a_home_or_xdg_folder_the_run_writes_is_looked_in() {
        // Unix's rule, on any system (Windows' own has a test below).
        let writable_configure_dirs = |env: &BTreeMap<String, String>, write: &[PathBuf]| writable_configure_dirs_for(env, write, false);
        let profile = PathBuf::from("/data/integrations/profiles/imagemagick/default");
        let write = vec![PathBuf::from("/data/integrations/runs/r1"), profile.clone()];
        let env = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect::<BTreeMap<_, _>>();
        // The profile's own HOME and XDG_CONFIG_HOME.
        let isolated = env(&[("HOME", "/data/integrations/profiles/imagemagick/default/home"), ("XDG_CONFIG_HOME", "/data/integrations/profiles/imagemagick/default/config")]);
        assert_eq!(
            writable_configure_dirs(&isolated, &write),
            [profile.join("config").join("ImageMagick"), profile.join("home").join(".config").join("ImageMagick"), profile.join("home").join(".magick")]
        );
        // The member's own HOME, never moved: never one.
        let host = env(&[("HOME", "/Users/member"), ("XDG_CONFIG_HOME", "/data/integrations/profiles/imagemagick/default/config")]);
        assert_eq!(writable_configure_dirs(&host, &write), [profile.join("config").join("ImageMagick")]);
        assert!(writable_configure_dirs(&env(&[("HOME", "/Users/member")]), &write).is_empty());
        // Relative or unset: never one.
        assert!(writable_configure_dirs(&env(&[("HOME", "home"), ("XDG_CONFIG_HOME", "")]), &write).is_empty());
        assert!(writable_configure_dirs(&BTreeMap::new(), &write).is_empty());
    }

    #[test]
    fn the_policy_denies_what_reads_runs_or_fetches_and_keeps_raster_coders() {
        let policy = POLICY_SOURCE;
        assert!(policy.contains(r#"<policy domain="path" rights="none" pattern="@*"/>"#));
        assert!(policy.contains(r#"<policy domain="delegate" rights="none" pattern="*"/>"#));
        let denied: Vec<&str> = policy
            .lines()
            .filter_map(|line| line.trim().strip_prefix(r#"<policy domain="coder" rights="none" pattern=""#))
            .filter_map(|rest| rest.strip_suffix(r#""/>"#))
            .collect();
        assert_eq!(denied, ["TEXT", "MSL", "EPHEMERAL", "8BIM*", "URL", "HTTP", "HTTPS", "FTP", "MVG", "MSVG", "VID", "SHOW", "WIN", "X"]);
        // What one run may take, each limit once, under a name ImageMagick
        // knows (`-list resource`; an unknown one is ignored without a word).
        let limits: Vec<(&str, &str)> = policy
            .lines()
            .filter_map(|line| line.trim().strip_prefix(r#"<policy domain="resource" name=""#))
            .filter_map(|rest| rest.strip_suffix(r#""/>"#))
            .filter_map(|rest| rest.split_once(r#"" value=""#))
            .collect();
        assert_eq!(limits, [("width", "32KP"), ("height", "32KP"), ("list-length", "1024"), ("area", "128MP"), ("memory", "2GiB"), ("map", "4GiB"), ("disk", "4GiB"), ("temporary-path", "."), ("time", "570")]);
        let seconds: u64 = limits.iter().find(|(name, _)| *name == "time").unwrap().1.parse().unwrap();
        assert!(seconds * 1000 < pill_proto::integrations_exec::EXEC_TIMEOUT_MOST_MS, "one image's time is up before a call's longest");
        // One allocation's size, the one system switch set.
        let system: Vec<&str> = policy.lines().map(str::trim).filter(|line| line.starts_with(r#"<policy domain="system""#)).collect();
        assert_eq!(system, [r#"<policy domain="system" name="max-memory-request" value="2GiB"/>"#]);
        // Every other policy line denies: nothing is granted, and no other
        // domain (a module, a cache) is touched.
        let policies: Vec<&str> = policy.lines().map(str::trim).filter(|line| line.starts_with("<policy ")).collect();
        assert_eq!(policies.len(), 16 + limits.len() + system.len());
        assert_eq!(policies.iter().filter(|line| line.contains(r#"rights="none""#)).count(), 16, "{policies:?}");
        assert!(!policy.contains(r#"rights="read"#) && !policy.contains(r#"rights="write"#) && !policy.contains(r#"rights="all"#) && !policy.contains("unlimited"));
        for raster in ["PNG", "JPEG", "WEBP", "HEIC", "GIF", "TIFF", "BMP", "AVIF", "INFO", "LABEL", "CAPTION", "XC"] {
            assert!(!policies.iter().any(|line| line.contains(&format!(r#"pattern="{raster}""#))), "{raster} stays on");
        }
        assert!(policy.starts_with("<?xml") && policy.trim_end().ends_with("</policymap>"));
    }

    /// Review 2 Residual 2: a program whose name ends in `script` runs its
    /// first word as a script, so a call from elsewhere never starts one,
    /// whatever its manifest calls it; the check comes before the policy is
    /// written.
    #[test]
    fn a_program_named_script_is_never_started_from_elsewhere() {
        let data = std::env::temp_dir().join(format!("pill-im-script-{}", uuid::Uuid::new_v4().simple()));
        let base = super::super::Confine { write: vec![PathBuf::from("/data/integrations/runs/r1")], ..super::super::Confine::default() };
        let held = |integration: &str, program: &str, proxied: bool| {
            let run = run(integration, program);
            hold(&data, &run, plain(&run), proxied, &mut BTreeMap::new(), Some(&mut base.clone()))
        };
        for (integration, program) in [
            ("custom", "magick-script"),
            ("custom", "MAGICK-SCRIPT.EXE"),
            ("custom", "/opt/im/bin/magick-script"),
            ("custom", "C:\\im\\Magick-Script.exe"),
            ("custom", "magick-script-im7.q16"),
            ("dev.pill.imagemagick", "magick-script"),
            ("dev.pill.imagemagick", "foo-script"),
            ("dev.pill.imagemagick", "custom-script.exe"),
            ("dev.pill.imagemagick", "SCRIPT"),
            // Its own name ends so, whatever a Debian base would be.
            ("dev.pill.imagemagick", "tool-im7.script"),
        ] {
            let said = held(integration, program, true).unwrap_err();
            let file = program.rsplit(['/', '\\']).next().unwrap();
            assert!(said.contains(&format!("`{file}`")) && said.contains("the run was not started"), "{integration} {program}: {said}");
            assert!(!data.exists(), "{program}: nothing is written first");
            assert_eq!(held(integration, program, false), Ok(()), "{program}: a run on the member's own machine is left as it is");
        }
        for program in ["magick", "convert", "identify", "Magick.exe", "/opt/script/bin/magick", "convert-im6.q16", "scripted", "magick-script.sh"] {
            assert!(!runs_a_script(program), "{program}");
        }
        // One that is a link to a script is started under the file's own
        // name, whatever its manifest calls it.
        let script = Path::new("/data/integrations/installs/im/bin/magick-script");
        for (integration, program) in [("dev.pill.imagemagick", "magick"), ("custom", "im")] {
            let said = hold(&data, &run(integration, program), Programs::alone(script), true, &mut BTreeMap::new(), Some(&mut base.clone())).unwrap_err();
            assert!(said.contains("`magick-script`") && !said.contains("/data/") && !data.exists(), "{said}");
        }
        // Another tool's own script is none of this policy's.
        assert_eq!(held("custom", "foo-script", true), Ok(()));
        assert!(!data.exists());
    }

    #[test]
    fn on_windows_the_app_data_and_profile_folders_are_looked_in_too() {
        let env = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect::<BTreeMap<_, _>>();
        let write = vec![PathBuf::from(r"C:\Users\a\AppData\Local\pill\runs\r1"), PathBuf::from(r"C:\Users\a\AppData\Local\pill\profiles\im\default")];
        let dirs = |pairs: &[(&str, &str)], windows: bool| writable_configure_dirs_for(&env(pairs), &write, windows).into_iter().map(|dir| dir.to_string_lossy().into_owned()).collect::<Vec<_>>();
        let at = |rest: &str| format!(r"C:\Users\a\AppData\Local\pill\profiles\im\default\{rest}");
        let inside = [("LOCALAPPDATA", at("local")), ("APPDATA", at("roaming")), ("USERPROFILE", at("user"))];
        let inside: Vec<(&str, &str)> = inside.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let fallbacks = [at(r"local\ImageMagick"), at(r"roaming\ImageMagick"), at(r"user\ImageMagick"), at(r"user\.config\ImageMagick"), at(r"user\.magick")];
        // `XDG_CONFIG_HOME` unset.
        assert_eq!(dirs(&inside, true), fallbacks);
        // Set: ImageMagick would not fall back, and they are looked in all the same.
        let config = at("config");
        let mut both = inside.clone();
        both.push(("XDG_CONFIG_HOME", &config));
        assert_eq!(dirs(&both, true), [&[at(r"config\ImageMagick")], &fallbacks[..]].concat());
        // Any case and separator, a verbatim prefix, a closing separator, and
        // a variable's name in any case.
        assert_eq!(dirs(&[("LocalAppData", "c:/users/A/appdata/LOCAL/pill/Profiles/im/default/local/")], true), ["c:/users/A/appdata/LOCAL/pill/Profiles/im/default/local\\ImageMagick"]);
        assert_eq!(dirs(&[("APPDATA", &format!(r"\\?\{}", at("roaming")))], true), [format!(r"\\?\{}", at(r"roaming\ImageMagick"))]);
        // One not set is the run's HOME, as the confined program is given it.
        let home = at("home");
        assert_eq!(dirs(&[("HOME", &home)], true), [at(r"home\.config\ImageMagick"), at(r"home\.magick"), at(r"home\ImageMagick")]);
        // Two that differ in case alone: both are looked in, whichever
        // sorts first, and one outside never hides the other.
        let (roaming, other) = (at("roaming"), at("other"));
        assert_eq!(dirs(&[("APPDATA", r"C:\Users\a\AppData\Roaming"), ("AppData", &roaming)], true), [at(r"roaming\ImageMagick")]);
        assert_eq!(dirs(&[("APPDATA", &roaming), ("AppData", &other)], true), [at(r"roaming\ImageMagick"), at(r"other\ImageMagick")]);
        // The member's own, a sibling whose name only starts the same, a
        // relative or empty one: never looked in.
        for (name, folder) in [
            ("LOCALAPPDATA", r"C:\Users\a\AppData\Local"),
            ("APPDATA", r"C:\Users\a\AppData\Roaming"),
            ("USERPROFILE", r"C:\Users\a"),
            ("LOCALAPPDATA", r"C:\Users\a\AppData\Local\pill\profiles\im\default2"),
            ("USERPROFILE", r"D:\Users\a\AppData\Local\pill\profiles\im\default"),
            ("APPDATA", r"pill\profiles\im\default"),
            ("APPDATA", ""),
        ] {
            assert!(dirs(&[(name, folder)], true).is_empty(), "{name}={folder}");
        }
        // Elsewhere none of the three is ImageMagick's.
        let profile = PathBuf::from("/data/profiles/im/default");
        let unix = env(&[("LOCALAPPDATA", "/data/profiles/im/default/local"), ("APPDATA", "/data/profiles/im/default/roaming"), ("USERPROFILE", "/data/profiles/im/default/user")]);
        assert!(writable_configure_dirs_for(&unix, std::slice::from_ref(&profile), false).is_empty());
        let unix = env(&[("XDG_CONFIG_HOME", "/data/profiles/im/default/config"), ("HOME", "/data/profiles/im/default/home")]);
        assert_eq!(
            writable_configure_dirs_for(&unix, std::slice::from_ref(&profile), false),
            [profile.join("config/ImageMagick"), profile.join("home/.config/ImageMagick"), profile.join("home/.magick")]
        );
    }

    /// Review 1 P2-1: a run the node kills leaves no pixel file behind, so
    /// its temporary folder is the run's own, never the profile's `tmp`.
    #[test]
    fn temporary_files_are_kept_in_the_runs_own_folder() {
        let folder = "/data/integrations/runs/r1";
        let env = || BTreeMap::from([("TMPDIR", "/profile/tmp"), ("MAGICK_TEMPORARY_PATH", "/profile/tmp"), ("Magick_Temporary_Path", "/profile/tmp"), ("tmpdir", "/profile/tmp"), ("Temp", "/profile/tmp"), ("LANG", "C")].map(|(k, v)| (k.to_owned(), v.to_owned())));
        let kept = |windows: bool| {
            let mut env = env();
            keep_temporary_files_in(&mut env, folder, windows);
            env.into_iter().collect::<Vec<_>>()
        };
        let pairs = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect::<Vec<_>>();
        assert_eq!(kept(false), pairs(&[("LANG", "C"), ("MAGICK_TEMPORARY_PATH", folder), ("TMPDIR", folder), ("Temp", "/profile/tmp")]));
        assert_eq!(kept(true), pairs(&[("LANG", "C"), ("MAGICK_TEMPORARY_PATH", folder), ("TEMP", folder), ("TMP", folder), ("TMPDIR", folder)]));
    }

    #[cfg(unix)]
    mod on_disk {
        use super::super::*;
        use super::super::super::uber_guard::AGAIN;
        use std::os::unix::fs::{MetadataExt, PermissionsExt};

        fn scratch(name: &str) -> PathBuf {
            let dir = std::env::temp_dir().join(format!("pill-im-policy-{name}-{}", uuid::Uuid::new_v4().simple()));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::canonicalize(dir).unwrap()
        }

        fn runtime(data: &Path) -> PathBuf {
            data.join(super::super::super::DIR).join(super::super::super::uber_guard::RUNTIME)
        }

        #[test]
        fn the_policy_is_written_once_read_only_in_a_folder_of_its_own() {
            let data = scratch("write");
            let dir = materialize(&data).unwrap();
            assert_eq!(dir.parent().unwrap(), runtime(&data), "a folder of its own under the runtime folder");
            assert!(dir.file_name().unwrap().to_string_lossy().starts_with("imagemagick-policy-"));
            let file = dir.join(FILE);
            assert_eq!(std::fs::read_to_string(&file).unwrap(), POLICY_SOURCE);
            let meta = std::fs::symlink_metadata(&file).unwrap();
            assert!(meta.file_type().is_file());
            assert_eq!(meta.permissions().mode() & 0o777, 0o444);
            assert_eq!(meta.nlink(), 1);
            for folder in [&dir, &runtime(&data)] {
                assert_eq!(std::fs::metadata(folder).unwrap().permissions().mode() & 0o777, 0o700, "{}", folder.display());
            }
            let modified = meta.modified().unwrap();
            assert_eq!(materialize(&data).unwrap(), dir);
            assert_eq!(std::fs::metadata(&file).unwrap().modified().unwrap(), modified, "a policy as shipped was rewritten");
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "nothing is left beside it");
        }

        #[test]
        fn a_changed_writable_linked_or_hard_linked_policy_is_replaced() {
            let data = scratch("replace");
            let dir = materialize(&data).unwrap();
            let file = dir.join(FILE);
            // Changed and made writable.
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
            std::fs::write(&file, "<policymap/>").unwrap();
            materialize(&data).unwrap();
            assert_eq!(std::fs::read_to_string(&file).unwrap(), POLICY_SOURCE);
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o444);
            // A link to a looser policy elsewhere is replaced, never followed.
            let elsewhere = data.join("open-policy.xml");
            std::fs::write(&elsewhere, POLICY_SOURCE).unwrap();
            std::fs::set_permissions(&elsewhere, std::fs::Permissions::from_mode(0o444)).unwrap();
            std::fs::remove_file(&file).unwrap();
            std::os::unix::fs::symlink(&elsewhere, &file).unwrap();
            materialize(&data).unwrap();
            assert!(std::fs::symlink_metadata(&file).unwrap().file_type().is_file());
            // A second name for the file (another hard link) is replaced too.
            let twin = data.join("twin.xml");
            std::fs::hard_link(&file, &twin).unwrap();
            assert_eq!(std::fs::metadata(&file).unwrap().nlink(), 2);
            materialize(&data).unwrap();
            assert_eq!(std::fs::metadata(&file).unwrap().nlink(), 1);
            assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), POLICY_SOURCE, "the link's target was never written");
        }

        #[test]
        fn anything_else_in_the_policy_folder_is_removed_and_a_folder_there_refused() {
            let data = scratch("extra");
            let dir = materialize(&data).unwrap();
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
            std::fs::write(dir.join("delegates.xml"), "<delegatemap/>").unwrap();
            std::os::unix::fs::symlink("/etc/passwd", dir.join("type.xml")).unwrap();
            assert_eq!(materialize(&data).unwrap(), dir);
            let names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
            assert_eq!(names, [FILE]);
            std::fs::create_dir(dir.join("nested")).unwrap();
            assert!(materialize(&data).unwrap_err().contains("holds a folder"));
        }

        #[test]
        fn a_policy_folder_or_runtime_folder_that_is_a_link_is_refused() {
            // The policy's own folder a link to elsewhere.
            let data = scratch("link");
            let runtime = runtime(&data);
            std::fs::create_dir_all(&runtime).unwrap();
            let other = scratch("link-target");
            std::os::unix::fs::symlink(&other, runtime.join(folder_name())).unwrap();
            assert!(materialize(&data).is_err());
            assert_eq!(std::fs::read_dir(&other).unwrap().count(), 0, "nothing written through the link");
            // The runtime folder a link to elsewhere.
            let data = scratch("link-runtime");
            let root = data.join(super::super::super::DIR);
            std::fs::create_dir_all(&root).unwrap();
            let other = scratch("link-runtime-target");
            std::os::unix::fs::symlink(&other, root.join(super::super::super::uber_guard::RUNTIME)).unwrap();
            assert!(materialize(&data).is_err());
            assert_eq!(std::fs::read_dir(&other).unwrap().count(), 0);
        }

        /// Each of its two steps is tried four times, a pause between.
        #[test]
        fn a_step_that_fails_is_tried_again_after_a_pause() {
            let waited = |data: &Path, says: &str| {
                let started = std::time::Instant::now();
                let err = materialize(data).unwrap_err();
                assert!(err.contains(says), "{err}");
                assert!(started.elapsed() >= AGAIN * 3, "{says}: tried again with no pause");
            };
            // The policy cannot be written: its folder is a link.
            let data = scratch("again-write");
            std::fs::create_dir_all(runtime(&data)).unwrap();
            std::os::unix::fs::symlink(scratch("again-target"), runtime(&data).join(folder_name())).unwrap();
            waited(&data, "is a link");
            // What is beside it cannot be removed: a folder.
            let data = scratch("again-strays");
            std::fs::create_dir(materialize(&data).unwrap().join("nested")).unwrap();
            waited(&data, "holds a folder");
        }

        #[test]
        fn first_runs_at_once_all_get_the_policy_as_shipped() {
            let data = scratch("race");
            let threads: Vec<_> = (0..8)
                .map(|_| {
                    let data = data.clone();
                    std::thread::spawn(move || materialize(&data))
                })
                .collect();
            let dirs: Vec<PathBuf> = threads.into_iter().map(|thread| thread.join().unwrap().unwrap()).collect();
            assert!(dirs.windows(2).all(|pair| pair[0] == pair[1]), "{dirs:?}");
            assert_eq!(std::fs::read_to_string(dirs[0].join(FILE)).unwrap(), POLICY_SOURCE);
            let names: Vec<String> = std::fs::read_dir(&dirs[0]).unwrap().map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
            assert_eq!(names, [FILE], "no temporary file left beside it");
        }

        #[test]
        fn a_configure_folder_a_call_could_write_holds_the_run() {
            let dir = scratch("configure-dirs");
            let data = dir.join("data");
            std::fs::create_dir_all(&data).unwrap();
            let profile = dir.join("profile");
            let (home, xdg) = (profile.join("home"), profile.join("config"));
            std::fs::create_dir_all(&home).unwrap();
            std::fs::create_dir_all(&xdg).unwrap();
            let run = super::run("dev.pill.imagemagick", "magick");
            let isolated: BTreeMap<String, String> = [("HOME", &home), ("XDG_CONFIG_HOME", &xdg)].into_iter().map(|(k, v)| (k.to_owned(), v.to_string_lossy().into_owned())).collect();
            let base = super::super::super::Confine { write: vec![dir.join("run"), profile.clone()], ..super::super::super::Confine::default() };
            let held = |env: &BTreeMap<String, String>| {
                let mut env = env.clone();
                let mut confine = base.clone();
                hold(&data, &run, super::plain(&run), true, &mut env, Some(&mut confine)).map(|()| env.contains_key(CONFIGURE_ENV))
            };
            assert_eq!(held(&isolated), Ok(true), "nothing planted: the run starts");
            let planted = [xdg.join("ImageMagick"), home.join(".config").join("ImageMagick"), home.join(".magick")];
            for found in &planted {
                std::fs::create_dir_all(found.parent().unwrap()).unwrap();
                // A folder, a file, a link to elsewhere, a dangling link.
                for plant in 0..4 {
                    match plant {
                        0 => std::fs::create_dir(found).unwrap(),
                        1 => std::fs::write(found, "<policymap/>").unwrap(),
                        2 => std::os::unix::fs::symlink(&dir, found).unwrap(),
                        _ => std::os::unix::fs::symlink(dir.join("gone"), found).unwrap(),
                    }
                    let said = held(&isolated).unwrap_err();
                    assert!(said.contains(&found.display().to_string()) && said.contains("the run was not started"), "{plant}: {said}");
                    match plant {
                        0 => std::fs::remove_dir(found).unwrap(),
                        _ => std::fs::remove_file(found).unwrap(),
                    }
                }
            }
            // The member's own HOME, outside every folder the run writes:
            // what is there is the member's, never a reason to refuse.
            let host_home = dir.join("member");
            std::fs::create_dir_all(host_home.join(".config").join("ImageMagick")).unwrap();
            std::fs::create_dir_all(host_home.join(".magick")).unwrap();
            let host: BTreeMap<String, String> = [("HOME".to_owned(), host_home.to_string_lossy().into_owned())].into();
            assert_eq!(held(&host), Ok(true));
            // A run on the member's own machine is never looked at.
            std::fs::create_dir_all(home.join(".magick")).unwrap();
            let mut env = isolated.clone();
            assert_eq!(hold(&data, &run, super::plain(&run), false, &mut env, None), Ok(()));
            assert!(!env.contains_key(CONFIGURE_ENV));
        }

        /// A `policy.xml` a caller gave its run (`input_files`) would be
        /// read from the folder it starts in, after the node's own.
        #[test]
        fn a_configure_file_in_the_folder_it_starts_in_holds_the_run() {
            let dir = scratch("configure-cwd");
            let data = dir.join("data");
            let own = dir.join("run");
            std::fs::create_dir_all(&data).unwrap();
            std::fs::create_dir_all(&own).unwrap();
            let run = super::run("dev.pill.imagemagick", "magick");
            let held = |proxied: bool| {
                let mut confine = super::super::super::Confine { write: vec![own.clone(), dir.join("profile")], ..super::super::super::Confine::default() };
                hold(&data, &run, super::plain(&run), proxied, &mut BTreeMap::new(), Some(&mut confine))
            };
            std::fs::write(own.join("in.svg"), "<svg/>").unwrap();
            std::fs::create_dir(own.join("sub")).unwrap();
            std::fs::write(own.join("sub/policy.xml"), "<policymap/>").unwrap();
            assert_eq!(held(true), Ok(()), "only what ImageMagick reads there");
            for name in ["policy.xml", "Policy.XML", "delegates.xml", "type.xml", "coder.xml", "configure.xml", "log.xml", "magic.xml", "type.mgk"] {
                std::fs::write(own.join(name), "<policymap/>").unwrap();
                let said = held(true).unwrap_err();
                assert!(said.contains(name) && said.contains("the run was not started"), "{said}");
                assert_eq!(held(false), Ok(()), "a run on the member's own machine is never looked at");
                std::fs::remove_file(own.join(name)).unwrap();
            }
            // A link, wherever it leads.
            std::os::unix::fs::symlink(dir.join("gone"), own.join("policy.xml")).unwrap();
            assert!(held(true).unwrap_err().contains("policy.xml"));
        }

        #[test]
        fn a_held_run_keeps_its_temporary_files_in_its_own_folder_or_does_not_start() {
            use std::os::unix::ffi::OsStringExt;
            let dir = scratch("temporary");
            let data = dir.join("data");
            std::fs::create_dir_all(&data).unwrap();
            let (own, profile) = (dir.join("run"), dir.join("profile"));
            let run = super::run("dev.pill.imagemagick", "magick");
            let env: BTreeMap<String, String> = ["TMPDIR", "MAGICK_TEMPORARY_PATH"].into_iter().map(|name| (name.to_owned(), profile.join("tmp").to_string_lossy().into_owned())).collect();
            let held = |write: Vec<PathBuf>| {
                let mut env = env.clone();
                let mut confine = super::super::super::Confine { write, ..super::super::super::Confine::default() };
                hold(&data, &run, super::plain(&run), true, &mut env, Some(&mut confine)).map(|()| env)
            };
            // The first folder it writes is the run's own (`Runner::prepare`).
            let set = held(vec![own.clone(), profile.clone()]).unwrap();
            for name in TEMPORARY_ENV {
                assert_eq!(set[name], own.to_string_lossy(), "{name}");
            }
            std::fs::remove_dir_all(data.join(super::super::super::DIR)).unwrap();
            assert!(held(Vec::new()).unwrap_err().contains("no folder of its own"));
            let unreadable = dir.join(std::ffi::OsString::from_vec(vec![b'r', 0xff]));
            assert!(held(vec![unreadable, profile.clone()]).unwrap_err().contains("not UTF-8"));
            assert!(!data.join(super::super::super::DIR).exists(), "a run that is refused writes nothing");
            // A run on the member's own machine keeps its own.
            let mut local = env.clone();
            hold(&data, &run, super::plain(&run), false, &mut local, None).unwrap();
            assert_eq!(local, env);
        }

        /// A run of `program` (its integration `id`), `chain` what its `#!`
        /// line runs and `helpers` its helpers: whether it starts under the
        /// policy, or why it does not start.
        fn held(id: &str, program: &str, chain: &[&str], helpers: &[&str]) -> Result<bool, String> {
            let data = scratch("programs");
            let files = |names: &[&str]| names.iter().map(PathBuf::from).collect::<Vec<_>>();
            let (chain, helpers) = (files(chain), files(helpers));
            let mut confine = super::super::super::Confine { write: vec![data.join("run")], ..super::super::super::Confine::default() };
            let mut env = BTreeMap::new();
            let run = super::run(id, program);
            let said = hold(&data, &run, Programs { program: Path::new(program), chain: &chain, helpers: &helpers }, true, &mut env, Some(&mut confine)).map(|()| env.contains_key(CONFIGURE_ENV));
            let written = data.join(super::super::super::DIR).exists();
            assert_eq!(written, said == Ok(true), "the policy is written for a run it holds alone: {said:?}");
            let _ = std::fs::remove_dir_all(data);
            said
        }

        /// Step 3 P2-1: what the program's own `#!` line runs is looked at
        /// as the program is, so a wrapper never starts `magick-script`.
        #[test]
        fn a_wrapper_whose_first_line_runs_magick_script_is_refused() {
            let env = "/usr/bin/env";
            for (id, program) in [("dev.pill.imagemagick", "/opt/im/bin/magick"), ("custom", "/opt/im/bin/magick"), ("custom", "/opt/im/bin/wrap")] {
                for script in ["/usr/bin/magick-script", "/usr/bin/magick-script-im7.q16", "/opt/im/bin/Magick-Script"] {
                    let said = held(id, program, &[program, env, script], &[]).unwrap_err();
                    let file = script.rsplit('/').next().unwrap();
                    assert!(said.contains(&format!("`{file}`")) && !said.contains("/bin/"), "{id} {program}: {said}");
                }
                assert_eq!(held(id, program, &[program, env, "/usr/bin/magick"], &[]), Ok(true), "{id} {program}: ImageMagick, and no script");
            }
            // ImageMagick's own under any name that ends so, as before.
            assert!(held("dev.pill.imagemagick", "/opt/im/bin/magick", &["/opt/im/bin/magick", "/opt/im/bin/im-script"], &[]).unwrap_err().contains("`im-script`"));
            // Another tool's interpreter is none of this policy's.
            assert_eq!(held("custom", "/opt/r/bin/plot", &["/opt/r/bin/plot", env, "/usr/bin/Rscript"], &[]), Ok(false));
        }

        /// Review 1 Minor 5 (#54533): a helper (`runtime.exec_helpers`) that
        /// is no ImageMagick never refuses the run, whatever its name ends in.
        #[test]
        fn a_helper_that_is_no_imagemagick_never_refuses_the_run() {
            let helpers = ["/usr/bin/ghostscript", "/usr/bin/tool-script"];
            assert_eq!(held("dev.pill.imagemagick", "/opt/im/bin/magick", &["/opt/im/bin/magick"], &helpers), Ok(true));
            assert!(held("dev.pill.imagemagick", "/opt/im/bin/magick-script", &[], &helpers).unwrap_err().contains("`magick-script`"));
            assert_eq!(held("custom", "/opt/x/bin/wrap", &["/opt/x/bin/wrap"], &helpers), Ok(false), "nor is it held to the policy");
        }

        /// Review 1 Minor 1: a wrapper whose helper is ImageMagick is held
        /// to the policy, and refused where the helper would run a script.
        #[test]
        fn an_imagemagick_helper_holds_the_run_to_the_policy() {
            let wrap = "/opt/x/bin/wrap";
            for helper in ["/usr/bin/magick", "/usr/bin/convert-im6.q16", "/opt/im/bin/Identify"] {
                assert_eq!(held("custom", wrap, &[wrap], &["/usr/bin/ghostscript", helper]), Ok(true), "{helper}");
            }
            for program in [wrap, "/opt/im/bin/magick"] {
                assert!(held("custom", program, &[program], &["/usr/bin/magick-script"]).unwrap_err().contains("`magick-script`"), "{program}");
                // A helper's own `#!` line.
                assert!(held("custom", program, &[program], &["/opt/x/bin/thumb", "/usr/bin/env", "/usr/bin/magick-script"]).is_err(), "{program}");
            }
            // The wrapper's own name, or its interpreter's, is no ImageMagick's.
            assert_eq!(held("custom", "/opt/x/bin/tool-script", &["/opt/x/bin/tool-script", "/usr/bin/Rscript"], &["/usr/bin/magick"]), Ok(true));
        }

        /// A helper by both its names: the one it is started under, and the
        /// file that leads to.
        #[test]
        fn a_linked_helper_is_known_by_either_name() {
            let dir = scratch("linked-helper");
            let magick = dir.join("magick");
            std::fs::write(&magick, "").unwrap();
            for name in ["im", "magick-script", "im-script"] {
                std::os::unix::fs::symlink(&magick, dir.join(name)).unwrap();
            }
            let helped = |name: &str| held("custom", "/opt/x/bin/wrap", &[], &[dir.join(name).to_str().unwrap()]);
            assert_eq!(helped("im"), Ok(true));
            for script in ["magick-script", "im-script"] {
                assert!(helped(script).unwrap_err().contains(&format!("`{script}`")), "{script}");
            }
            let _ = std::fs::remove_dir_all(dir);
        }

        #[test]
        fn a_folder_name_is_one_component() {
            let data = scratch("names");
            for bad in ["", ".", "..", "a/b", "a\\b", "a/", "C:", "C:a", "a:b", "a\0b"] {
                assert!(super::super::super::uber_guard::materialize_source_in(&data, &[bad], FILE, POLICY_SOURCE, "x").is_err(), "{bad:?}");
                assert!(super::super::super::uber_guard::materialize_source_in(&data, &["ok", bad], FILE, POLICY_SOURCE, "x").is_err(), "ok/{bad:?}");
            }
        }
    }
}
