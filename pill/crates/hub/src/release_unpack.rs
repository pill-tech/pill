//! A release file unpacked for the hub's own update, in this process: never
//! by whichever `tar` is first on `PATH`, and nothing taken from the archive
//! but plain files and folders under its own, and the links inside the
//! node's app that stay inside it.
//!
//! It is checked against the signed manifest before it gets here
//! (`pill_release::verify_file`); this is what holds if that ever does not.
//! The node's own (`crates/node/src/update.rs`) keeps to the same rules.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use pill_watchdog::NODE_APP;

/// The most a release unpacks to.
const UNPACKED_MOST: u64 = 4 << 30;
/// The most files and folders it holds.
const ENTRIES_MOST: usize = 100_000;

/// Unpacks `tarball` into `staging`, made here and its owner's alone, and
/// answers the folder holding `pill-hub`: the one folder in it
/// (`pill-v<version>-<os>-<arch>/`), or `staging`. What an unpack cut short
/// left goes with the next one of that version.
///
/// The node's app ([`NODE_APP`], macOS) is unpacked with the rest only for a
/// hub whose update puts it in place (`node_app`), else left in the archive:
/// whole, its links as they are, since its signature seals them too. Each is
/// relative and leads to something inside the app, by its words and once all
/// is unpacked; nothing is written through one.
///
/// Refused: any other link of either kind, a device or a pipe, a path that is
/// absolute or has `..` in it, the same file twice, a release whose one folder
/// is that app, and more than [`UNPACKED_MOST`] bytes or [`ENTRIES_MOST`]
/// entries in all. A file is `0755` where the archive says it is a program
/// and `0644` otherwise, whatever else its mode says.
pub fn unpack(tarball: &Path, staging: &Path, node_app: bool) -> Result<PathBuf, String> {
    unpack_within(tarball, staging, node_app, UNPACKED_MOST, ENTRIES_MOST)
}

fn unpack_within(tarball: &Path, staging: &Path, node_app: bool, bytes_most: u64, entries_most: usize) -> Result<PathBuf, String> {
    let failed = |err: io::Error| format!("the release file did not unpack: {err}");
    clear(staging).map_err(|err| format!("{}: {err}", staging.display()))?;
    pill_watchdog::make_private_dir(staging).map_err(|err| format!("{}: {err}", staging.display()))?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(fs::File::open(tarball).map_err(failed)?));
    let mut made: HashSet<PathBuf> = HashSet::new();
    let mut total = 0u64;
    let mut entries = 0usize;
    // The app's links: the app each is in, and where it is.
    let mut links: Vec<(PathBuf, PathBuf)> = Vec::new();
    for entry in archive.entries().map_err(failed)? {
        let mut entry = entry.map_err(failed)?;
        entries += 1;
        if entries > entries_most {
            return Err(format!("the release file holds more than {entries_most} files"));
        }
        let path = entry.path().map_err(failed)?.into_owned();
        let refused = |why: &str| format!("the release file holds {}: {why}", path.display());
        let mut inside = PathBuf::new();
        for part in path.components() {
            match part {
                Component::Normal(part) => inside.push(part),
                Component::CurDir => {}
                _ => return Err(refused("a path outside its own folder")),
            }
        }
        // How deep the node's app is, for what is in it: at the top, or in
        // the release's one folder.
        let app = inside.components().take(2).position(|part| part.as_os_str() == NODE_APP).map(|above| above + 1);
        if app.is_some() && !node_app {
            continue;
        }
        let kind = entry.header().entry_type();
        let at = staging.join(&inside);
        if kind.is_dir() {
            make_folders(staging, &inside, &mut made).map_err(failed)?;
        } else if kind.is_file() {
            if inside.as_os_str().is_empty() {
                return Err(refused("a file with no name"));
            }
            total = total.saturating_add(entry.size());
            if total > bytes_most {
                return Err(format!("the release file unpacks to more than {bytes_most} bytes"));
            }
            make_folders(staging, inside.parent().unwrap_or(Path::new("")), &mut made).map_err(failed)?;
            let mode = if entry.header().mode().map_err(failed)? & 0o100 != 0 { 0o755 } else { 0o644 };
            let mut file = new_file(&at, mode).map_err(|err| if err.kind() == io::ErrorKind::AlreadyExists { refused("it is there already") } else { failed(err) })?;
            io::copy(&mut entry, &mut file).map_err(failed)?;
            file.sync_all().map_err(failed)?;
        } else if let (true, Some(app)) = (kind.is_symlink(), app) {
            let target = entry.link_name().map_err(failed)?.ok_or_else(|| refused("a link to nothing"))?.into_owned();
            let depth = inside.components().count() - app;
            if depth == 0 || !stays_inside(depth - 1, &target) {
                return Err(refused("a link out of the app"));
            }
            make_folders(staging, inside.parent().unwrap_or(Path::new("")), &mut made).map_err(failed)?;
            link(&target, &at).map_err(|err| if err.kind() == io::ErrorKind::AlreadyExists { refused("it is there already") } else { failed(err) })?;
            links.push((staging.join(inside.components().take(app).collect::<PathBuf>()), at));
        } else if kind.is_symlink() || kind.is_hard_link() {
            return Err(refused("a link"));
        } else if !kind.is_pax_global_extensions() {
            return Err(refused("neither a file nor a folder"));
        }
    }
    // Each link followed to its end, through others too: one that leads
    // nowhere may lead out of the app once it is put in place.
    for (app, at) in &links {
        let inside = app.canonicalize().and_then(|app| Ok(at.canonicalize()?.starts_with(app)));
        if !inside.as_ref().is_ok_and(|inside| *inside) {
            return Err(format!("the release file holds {}: a link that leads to nothing in the app", at.strip_prefix(staging).unwrap_or(at).display()));
        }
    }
    let hub = pill_watchdog::hub_file_name();
    let is_file = |path: PathBuf| fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file());
    if is_file(staging.join(&hub)) {
        return Ok(staging.to_path_buf());
    }
    let folders: Vec<PathBuf> = fs::read_dir(staging).map_err(failed)?.flatten().map(|entry| entry.path()).filter(|path| path.is_dir()).collect();
    match folders.as_slice() {
        // The node's app goes in the release's folder; it is never that folder.
        [only] if only.file_name().is_some_and(|name| name == NODE_APP) => {
            Err(format!("the release file holds no folder but {NODE_APP}"))
        }
        [only] if is_file(only.join(&hub)) => Ok(only.clone()),
        _ => Err("the release file holds no pill-hub".into()),
    }
}

/// Whether a link to `target`, in a folder `depth` deep in the app, stays in
/// the app by its words: relative, and never above the app on the way.
fn stays_inside(depth: usize, target: &Path) -> bool {
    let mut depth = depth;
    !target.as_os_str().is_empty()
        && target.components().all(|part| match part {
            Component::Normal(_) => {
                depth += 1;
                true
            }
            Component::CurDir => true,
            Component::ParentDir => {
                let up = depth.checked_sub(1);
                depth = up.unwrap_or(0);
                up.is_some()
            }
            Component::RootDir | Component::Prefix(_) => false,
        })
}

/// A link at `at` to `target`, where an app's links are made.
fn link(target: &Path, at: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, at)
    }
    #[cfg(not(unix))]
    {
        let _ = (target, at);
        Err(io::Error::new(io::ErrorKind::Unsupported, "no app is unpacked here"))
    }
}

/// Takes away what is at `staging`: a folder and all in it, or a link or a
/// file by its own name.
fn clear(staging: &Path) -> io::Result<()> {
    match fs::symlink_metadata(staging) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(staging),
        Ok(_) => fs::remove_file(staging),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

/// Makes the folders of `inside` in `staging`, each one new or one of
/// `made`: never through something else that is there.
fn make_folders(staging: &Path, inside: &Path, made: &mut HashSet<PathBuf>) -> io::Result<()> {
    let mut at = staging.to_path_buf();
    for part in inside.components() {
        at.push(part);
        if made.contains(&at) {
            continue;
        }
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o755);
        builder.create(&at)?;
        made.insert(at.clone());
    }
    Ok(())
}

/// A new file of `mode`, whatever this process's umask is: set on the file
/// it opened.
fn new_file(path: &Path, mode: u32) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let file = options.mode(0o600).open(path)?;
        file.set_permissions(fs::Permissions::from_mode(mode))?;
        Ok(file)
    }
    #[cfg(not(unix))]
    {
        let _ = mode;
        options.open(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOP: &str = "pill-v0.2.0-linux-x86_64";

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir().join(format!("pill-hub-unpack-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Scratch(dir)
        }

        fn staging(&self) -> PathBuf {
            self.0.join(".staging-0.2.0")
        }

        /// An archive of `entries`: a name as it is written, unchecked, its
        /// kind, its mode, and what it holds or links to.
        fn tarball(&self, entries: &[(&str, tar::EntryType, u32, &str)]) -> PathBuf {
            let at = self.0.join("release.tar.gz");
            let mut out = tar::Builder::new(flate2::write::GzEncoder::new(fs::File::create(&at).unwrap(), flate2::Compression::fast()));
            for (name, kind, mode, body) in entries {
                let mut header = tar::Header::new_gnu();
                header.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name.as_bytes());
                header.set_entry_type(*kind);
                header.set_mode(*mode);
                let links = kind.is_symlink() || kind.is_hard_link();
                if links {
                    header.set_link_name(body).unwrap();
                }
                let body = if links { "" } else { body };
                header.set_size(body.len() as u64);
                header.set_cksum();
                out.append(&header, body.as_bytes()).unwrap();
            }
            out.into_inner().unwrap().finish().unwrap();
            at
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    use tar::EntryType::{Directory, Fifo, Link, Regular, Symlink};

    fn hub() -> String {
        format!("{TOP}/{}", pill_watchdog::hub_file_name())
    }

    #[test]
    fn a_release_is_unpacked_with_its_folders_and_its_programs() {
        let dir = Scratch::new("whole");
        // A staging folder left by one cut short, and one that is a link.
        fs::create_dir_all(dir.staging().join("left")).unwrap();
        let tarball = dir.tarball(&[
            (&format!("{TOP}/"), Directory, 0o777, ""),
            (&hub(), Regular, 0o6777, "hub"),
            (&format!("{TOP}/app/index.html"), Regular, 0o666, "page"),
            (&format!("{TOP}/app/assets/a.js"), Regular, 0o644, "js"),
            (&format!("{TOP}/PillNode.app/Contents/link"), Symlink, 0o777, "../../../../etc"),
        ]);
        let inner = unpack(&tarball, &dir.staging(), false).unwrap();
        assert_eq!(inner, dir.staging().join(TOP));
        assert_eq!(fs::read_to_string(inner.join("app/assets/a.js")).unwrap(), "js");
        assert!(!dir.staging().join("left").exists() && !inner.join("PillNode.app").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o7777;
            assert_eq!((mode(&dir.staging()), mode(&inner), mode(&inner.join("pill-hub")), mode(&inner.join("app/index.html"))), (0o700, 0o755, 0o755, 0o644));
            fs::remove_dir_all(dir.staging()).unwrap();
            fs::create_dir(dir.0.join("elsewhere")).unwrap();
            fs::write(dir.0.join("elsewhere/kept"), "kept").unwrap();
            std::os::unix::fs::symlink(dir.0.join("elsewhere"), dir.staging()).unwrap();
            unpack(&tarball, &dir.staging(), false).unwrap();
            assert_eq!(fs::read_dir(dir.0.join("elsewhere")).unwrap().count(), 1, "the link went, not what it names");
        }
        // The programs at the top.
        let flat = dir.tarball(&[(&pill_watchdog::hub_file_name(), Regular, 0o755, "hub"), ("./app/x", Regular, 0o644, "x")]);
        assert_eq!(unpack(&flat, &dir.staging(), false).unwrap(), dir.staging());
    }

    #[test]
    fn what_is_not_a_plain_file_or_folder_of_its_own_is_refused() {
        let dir = Scratch::new("refused");
        let hub = hub();
        let in_top = |name: &str| format!("{TOP}/{name}");
        let (node, app, up, pipe) = (in_top("pill-node"), in_top("app"), in_top("../../../escaped"), in_top("pipe"));
        let through = in_top("app/x");
        for (why, entries) in [
            ("a link", vec![(node.as_str(), Symlink, 0o777, "/bin/sh")]),
            ("a link", vec![(node.as_str(), Symlink, 0o777, "pill-hub")]),
            ("a link", vec![(node.as_str(), Link, 0o755, "/etc/passwd")]),
            ("a link", vec![(app.as_str(), Symlink, 0o777, "/tmp"), (through.as_str(), Regular, 0o644, "x")]),
            ("outside its own folder", vec![(up.as_str(), Regular, 0o644, "x")]),
            ("outside its own folder", vec![("/tmp/pill-escaped", Regular, 0o644, "x")]),
            ("neither a file nor a folder", vec![(pipe.as_str(), Fifo, 0o644, "")]),
            ("there already", vec![(hub.as_str(), Regular, 0o755, "another")]),
            ("did not unpack", vec![(app.as_str(), Regular, 0o644, "a file"), (through.as_str(), Regular, 0o644, "x")]),
        ] {
            let mut all = vec![(hub.as_str(), Regular, 0o755, "hub")];
            all.extend(entries);
            // Nor where the node's app is taken: a link is let be in it alone.
            for node_app in [false, true] {
                let said = unpack(&dir.tarball(&all), &dir.staging(), node_app).unwrap_err();
                assert!(said.contains(why), "{why}: {said}");
            }
        }
        assert!(!dir.0.join("escaped").exists() && !Path::new("/tmp/pill-escaped").exists());
        for none in [vec![(app.as_str(), Regular, 0o644, "x")], vec![(hub.as_str(), Directory, 0o755, "")]] {
            assert!(unpack(&dir.tarball(&none), &dir.staging(), false).unwrap_err().contains("no pill-hub"));
        }
        fs::write(dir.0.join("release.tar.gz"), "not an archive").unwrap();
        assert!(unpack(&dir.0.join("release.tar.gz"), &dir.staging(), false).is_err());
    }

    /// The node's app, where the hub puts it in place: whole, each link as
    /// it is in the archive, whether what it names comes before or after it.
    #[cfg(unix)]
    #[test]
    fn the_nodes_app_is_unpacked_whole_with_its_links_when_it_is_asked_for() {
        use std::os::unix::fs::PermissionsExt;
        let dir = Scratch::new("app");
        for top in [format!("{TOP}/"), String::new()] {
            let at = |name: &str| format!("{top}{name}");
            let tarball = dir.tarball(&[
                (&at(&pill_watchdog::hub_file_name()), Regular, 0o755, "hub"),
                (&at("PillNode.app/Contents/Frameworks/libkrun.dylib"), Symlink, 0o777, "libkrun.1.dylib"),
                (&at("PillNode.app/Contents/Frameworks/libkrun.1.dylib"), Regular, 0o644, "krun"),
                (&at("PillNode.app/Contents/MacOS/pill-node"), Regular, 0o755, "node"),
                (&at("PillNode.app/Contents/Resources/Current"), Symlink, 0o777, "../Frameworks"),
                (&at("PillNode.app/Contents/Resources/lib"), Symlink, 0o777, "Current/libkrun.dylib"),
            ]);
            let inner = unpack(&tarball, &dir.staging(), true).unwrap();
            let app = inner.join("PillNode.app/Contents");
            assert_eq!(fs::read_link(app.join("Frameworks/libkrun.dylib")).unwrap(), Path::new("libkrun.1.dylib"));
            assert_eq!(fs::read_link(app.join("Resources/Current")).unwrap(), Path::new("../Frameworks"));
            assert_eq!(fs::read_to_string(app.join("Resources/lib")).unwrap(), "krun", "through both");
            assert_eq!(fs::metadata(app.join("MacOS/pill-node")).unwrap().permissions().mode() & 0o7777, 0o755);
            let inner = unpack(&tarball, &dir.staging(), false).unwrap();
            assert!(!inner.join("PillNode.app").exists(), "left in the archive");
        }
    }

    #[test]
    fn a_release_whose_one_folder_is_the_nodes_app_is_refused() {
        let dir = Scratch::new("app-top");
        let hub = format!("PillNode.app/{}", pill_watchdog::hub_file_name());
        let tarball = dir.tarball(&[
            (&hub, Regular, 0o755, "hub"),
            (
                "PillNode.app/Contents/MacOS/pill-node",
                Regular,
                0o755,
                "node",
            ),
        ]);
        let said = unpack(&tarball, &dir.staging(), true).unwrap_err();
        assert!(said.contains("no folder but PillNode.app"), "{said}");
        // Where the app is left in the archive, nothing is there at all.
        let said = unpack(&tarball, &dir.staging(), false).unwrap_err();
        assert!(said.contains("no pill-hub"), "{said}");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_the_nodes_app_never_leads_or_lets_a_file_out_of_it() {
        let dir = Scratch::new("app-refused");
        let hub = hub();
        let of = |name: &str| format!("{TOP}/PillNode.app{name}");
        let (app, link, through, real, again) = (of(""), of("/Contents/a"), of("/Contents/a/x"), of("/Contents/real/x"), of("/Contents/b"));
        let deep = of("/Contents/d/e/up");
        for (why, entries) in [
            ("a link out of the app", vec![(link.as_str(), Symlink, "/etc/passwd")]),
            ("a link out of the app", vec![(link.as_str(), Symlink, "../../pill-hub")]),
            ("a link out of the app", vec![(link.as_str(), Symlink, "../../PillNode.app/Contents/real/x"), (real.as_str(), Regular, "x")]),
            ("a link out of the app", vec![(real.as_str(), Regular, "x"), (link.as_str(), Symlink, "real"), (again.as_str(), Symlink, "a/../../../pill-hub")]),
            ("a link out of the app", vec![(app.as_str(), Symlink, "app")]),
            // Inside by its words, out through another link, or nowhere.
            ("leads to nothing in the app", vec![(deep.as_str(), Symlink, "../.."), (again.as_str(), Symlink, "d/e/up/../../pill-hub")]),
            ("leads to nothing in the app", vec![(link.as_str(), Symlink, "gone")]),
            ("leads to nothing in the app", vec![(link.as_str(), Symlink, "a")]),
            ("a link", vec![(link.as_str(), Link, "pill-hub")]),
            ("neither a file nor a folder", vec![(link.as_str(), Fifo, "")]),
            ("there already", vec![(link.as_str(), Regular, "x"), (link.as_str(), Symlink, "x")]),
            ("there already", vec![(real.as_str(), Regular, "x"), (link.as_str(), Symlink, "real"), (link.as_str(), Regular, "x")]),
            ("did not unpack", vec![(real.as_str(), Regular, "x"), (link.as_str(), Symlink, "real"), (through.as_str(), Regular, "x")]),
        ] {
            let mut all = vec![(hub.as_str(), Regular, 0o755, "hub")];
            all.extend(entries.iter().map(|(name, kind, body)| (*name, *kind, 0o644, *body)));
            let said = unpack(&dir.tarball(&all), &dir.staging(), true).unwrap_err();
            assert!(said.contains(why), "{entries:?}: {said}");
        }
    }

    #[test]
    fn no_more_is_unpacked_than_a_release_holds() {
        let dir = Scratch::new("bounded");
        let (hub, other) = (hub(), format!("{TOP}/other"));
        let tarball = dir.tarball(&[(&hub, Regular, 0o755, "12345"), (&other, Regular, 0o644, "67890")]);
        assert!(unpack_within(&tarball, &dir.staging(), false, 10, 2).is_ok());
        assert!(unpack_within(&tarball, &dir.staging(), false, 9, 2).unwrap_err().contains("more than 9 bytes"));
        assert!(!dir.staging().join(&other).exists(), "refused before it is written");
        assert!(unpack_within(&tarball, &dir.staging(), false, 10, 1).unwrap_err().contains("more than 1 files"));
    }
}
