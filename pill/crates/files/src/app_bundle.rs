//! The macOS app a program is inside, and the name System Settings lists it
//! under: plain reads of its `Info.plist`, the same on every system. Shared
//! with `pill-node` (computer use, permission alerts), so one node is never
//! named two ways.

use std::path::{Path, PathBuf};

/// A value of an app's `Info.plist` (its XML form): the `<string>` right
/// after `<key>{key}</key>`, nothing between. None for a blank one.
pub fn plist_string(text: &str, key: &str) -> Option<String> {
    let tag = format!("<key>{key}</key>");
    let at = text.find(&tag)?;
    let rest = text[at + tag.len()..].trim_start().strip_prefix("<string>")?;
    let value = rest[..rest.find("</string>")?].trim();
    (!value.is_empty()).then(|| value.replace("&amp;", "&"))
}

/// The `.app` a program is inside, if any.
pub fn app_of(exe: &Path) -> Option<PathBuf> {
    exe.ancestors().find(|dir| dir.extension().is_some_and(|ext| ext == "app")).map(Path::to_path_buf)
}

/// The name System Settings lists the app `exe` runs in under: its
/// `CFBundleName` (`Pill`, `Pill Node`), else its `CFBundleDisplayName`,
/// else the app's own name. The display name comes second: `PillNode.app`'s
/// is its file name, which macOS needs to show its localized one. None for a
/// program in no app: its caller names it (a drive's or a folder's permission
/// by [`crate::volumes::permission_subject`]; in `pill-node`, computer use by
/// `os_permissions::host_name` and alerts by `os_alerts::HOST_APP`).
pub fn host_app_name(exe: &Path) -> Option<String> {
    let app = app_of(exe)?;
    let plist = std::fs::read_to_string(app.join("Contents").join("Info.plist")).unwrap_or_default();
    plist_string(&plist, "CFBundleName")
        .or_else(|| plist_string(&plist, "CFBundleDisplayName"))
        .or_else(|| app.file_stem().map(|stem| stem.to_string_lossy().into_owned()).filter(|stem| !stem.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plist_value_is_its_keys_own_string() {
        let plist = "<dict><key>CFBundleName</key>\n  <string>Pill Node</string><key>CFBundleIdentifier</key><string>dev.pill.node</string><key>Blank</key><string>  </string><key>And</key><string>A &amp; B</string></dict>";
        assert_eq!(plist_string(plist, "CFBundleName").as_deref(), Some("Pill Node"));
        assert_eq!(plist_string(plist, "CFBundleIdentifier").as_deref(), Some("dev.pill.node"));
        assert_eq!(plist_string(plist, "And").as_deref(), Some("A & B"));
        assert_eq!(plist_string(plist, "CFBundleDisplayName"), None);
        assert_eq!(plist_string(plist, "Blank"), None);
        assert_eq!(plist_string("<key>CFBundleName</key><true/><string>x</string>", "CFBundleName"), None, "only the key's own value");
    }

    #[test]
    fn a_program_is_named_by_the_app_it_is_in() {
        let root = std::env::temp_dir().join(format!("pill-app-bundle-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let contents = root.join("PillNode.app/Contents");
        std::fs::create_dir_all(contents.join("MacOS")).unwrap();
        let exe = contents.join("MacOS/pill-node");
        assert_eq!(app_of(&exe), Some(root.join("PillNode.app")));
        assert_eq!(host_app_name(&exe).as_deref(), Some("PillNode"), "an app with no plist: its own name");
        std::fs::write(contents.join("Info.plist"), "<dict><key>CFBundleDisplayName</key><string>Pill</string></dict>").unwrap();
        assert_eq!(host_app_name(&exe).as_deref(), Some("Pill"), "no bundle name: the display name");
        std::fs::write(contents.join("Info.plist"), "<dict><key>CFBundleDisplayName</key><string>PillNode</string><key>CFBundleName</key><string>Pill Node</string></dict>").unwrap();
        assert_eq!(host_app_name(&exe).as_deref(), Some("Pill Node"), "the bundle name first");
        let _ = std::fs::remove_dir_all(&root);
        let bare = Path::new("/Users/someone/.pill/bin/pill-node");
        assert_eq!((app_of(bare), host_app_name(bare)), (None, None), "a program in no app");
    }
}
