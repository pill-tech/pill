//! `release-manifest.json`: what one release is, signed whole.
//!
//! The signature is over the file's exact bytes, so nothing is
//! canonicalised: a verifier checks the bytes it was given, then reads them.
//! The file is always written in one fixed layout ([`Manifest::render`]):
//! one top-level field a line, and each artifact on a line of its own. So
//! `install.sh` reads it with `sed` and `grep`, after `ssh-keygen -Y
//! verify` has checked those same bytes, with no JSON parser of its own.

use serde::{Deserialize, Serialize};

use crate::Error;

/// The manifest's own shape. A newer shape is refused, never guessed at.
pub const MANIFEST_SCHEMA: u32 = 1;

/// The namespace a release manifest is signed under: a signature made for
/// anything else (a commit, a root) never passes for one.
pub const MANIFEST_NAMESPACE: &str = "pill-release";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub schema: u32,
    /// `stable` at launch. The fleet's channel, a hub setting.
    pub channel: String,
    pub version: String,
    /// Goes up by at least one with every manifest of a channel, never
    /// down: a verifier refuses one below the highest it has taken, so an
    /// old manifest replayed is never taken again.
    pub manifest_seq: u64,
    /// Unix seconds.
    pub published_at: u64,
    /// Unix seconds. A manifest past it is refused: a mirror that stops
    /// updating can keep nobody on an old release for long.
    pub expires_at: u64,
    /// The root (`root.json`) whose keys signed it.
    pub root_version: u64,
    /// The commit the artifacts were built from.
    #[serde(default)]
    pub commit: String,
    /// The node-line frames this release speaks.
    pub protocol_range: ProtocolRange,
    /// The oldest node the release's hub still takes.
    pub min_node_version: String,
    /// The oldest iOS or Android app whose native shell this release's web
    /// UI (its `web-ui` artifact) runs in: an older one leaves the bundle
    /// alone. `MAJOR.MINOR.PATCH` alone ([`is_native_version`]). Left out (`None`), any app takes it, and the manifest is byte
    /// for byte what it was before the field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_native_version: Option<String>,
    /// The record's schema version its hub writes.
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub notes: String,
    /// Whether taking this release restarts the machines' engines, and so
    /// interrupts the threads running on them. `None` (a manifest from
    /// before the field) is read as `true`: an old release is assumed to
    /// update the nodes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interrupts_threads: Option<bool>,
    /// The newest release whose node, gateway or engine binaries changed.
    /// A hub-only release carries the previous one forward. Empty: unknown.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub node_version: String,
    pub artifacts: Vec<Artifact>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolRange {
    pub min: u32,
    pub max: u32,
}

impl ProtocolRange {
    /// The range a commit's programs speak, from the text of its
    /// `pill/crates/proto/src/wire.rs`: `WIRE_MIN_VERSION..WIRE_VERSION`,
    /// each said once.
    pub fn from_wire_source(source: &str) -> Result<ProtocolRange, Error> {
        let of = |name: &str| -> Result<u32, Error> {
            let start = format!("pub const {name}: u32 = ");
            let mut said = source.lines().filter_map(|l| l.trim().strip_prefix(start.as_str()));
            match (said.next().and_then(|v| v.split(';').next()).and_then(|v| v.trim().parse().ok()), said.next()) {
                (Some(value), None) => Ok(value),
                _ => Err(Error::Malformed(format!("wire.rs does not say one `pub const {name}: u32`"))),
            }
        };
        let range = ProtocolRange { min: of("WIRE_MIN_VERSION")?, max: of("WIRE_VERSION")? };
        if range.min == 0 || range.min > range.max {
            return Err(Error::Malformed(format!("wire.rs says the protocol range {}..{}", range.min, range.max)));
        }
        Ok(range)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    /// The file's name: `pill-v1.2.3-linux-x86_64.tar.gz`.
    pub name: String,
    /// `linux`, `macos`, `windows`; `any` for the web UI.
    pub os: String,
    /// `x86_64`, `aarch64`, `universal`; `any` for the web UI.
    pub arch: String,
    /// `cli` (the binaries), `desktop` (the desktop app's shell) or
    /// [`WEB_UI_KIND`], among others.
    pub kind: String,
    /// Lowercase hex.
    pub sha256: String,
    pub size: u64,
    /// The first place to fetch it (`releases.pill.dev`).
    pub url: String,
    /// Where else it is: the GitHub Release.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mirrors: Vec<String>,
}

impl Manifest {
    /// Reads a manifest's bytes. Only after its signature is checked.
    pub fn parse(bytes: &[u8]) -> Result<Manifest, Error> {
        let manifest: Manifest = serde_json::from_slice(bytes).map_err(|err| Error::Malformed(format!("the manifest: {err}")))?;
        if manifest.schema != MANIFEST_SCHEMA {
            return Err(Error::Malformed(format!("a manifest of shape {}; this build reads shape {MANIFEST_SCHEMA}", manifest.schema)));
        }
        crate::version::Version::parse(&manifest.version)?;
        if let Some(min) = &manifest.min_native_version {
            if !is_native_version(min) {
                return Err(Error::Malformed(format!("min_native_version: `{min}` is not an app's version (MAJOR.MINOR.PATCH alone)")));
            }
        }
        for artifact in &manifest.artifacts {
            if artifact.sha256.len() != 64 || !artifact.sha256.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) {
                return Err(Error::Malformed(format!("{}: its SHA-256 is not 64 lowercase hex digits", artifact.name)));
            }
            if artifact.name.is_empty() || artifact.name.contains(['/', '\\', '"']) || artifact.name.starts_with('.') {
                return Err(Error::Malformed(format!("`{}` is not a file's name", artifact.name)));
            }
        }
        Ok(manifest)
    }

    /// The manifest in its one layout, as signed.
    pub fn render(&self) -> String {
        let s = |v: &str| serde_json::to_string(v).unwrap_or_default();
        let mut out = String::from("{\n");
        out.push_str(&format!("  \"schema\": {},\n", self.schema));
        out.push_str(&format!("  \"channel\": {},\n", s(&self.channel)));
        out.push_str(&format!("  \"version\": {},\n", s(&self.version)));
        out.push_str(&format!("  \"manifest_seq\": {},\n", self.manifest_seq));
        out.push_str(&format!("  \"published_at\": {},\n", self.published_at));
        out.push_str(&format!("  \"expires_at\": {},\n", self.expires_at));
        out.push_str(&format!("  \"root_version\": {},\n", self.root_version));
        out.push_str(&format!("  \"commit\": {},\n", s(&self.commit)));
        out.push_str(&format!("  \"protocol_range\": {{\"min\": {}, \"max\": {}}},\n", self.protocol_range.min, self.protocol_range.max));
        out.push_str(&format!("  \"min_node_version\": {},\n", s(&self.min_node_version)));
        if let Some(min) = &self.min_native_version {
            out.push_str(&format!("  \"min_native_version\": {},\n", s(min)));
        }
        out.push_str(&format!("  \"schema_version\": {},\n", self.schema_version));
        out.push_str(&format!("  \"notes\": {},\n", s(&self.notes)));
        if let Some(interrupts) = self.interrupts_threads {
            out.push_str(&format!("  \"interrupts_threads\": {interrupts},\n"));
        }
        if !self.node_version.is_empty() {
            out.push_str(&format!("  \"node_version\": {},\n", s(&self.node_version)));
        }
        out.push_str("  \"artifacts\": [\n");
        for (i, artifact) in self.artifacts.iter().enumerate() {
            let line = serde_json::to_string(artifact).unwrap_or_default();
            out.push_str("    ");
            out.push_str(&line);
            if i + 1 < self.artifacts.len() {
                out.push(',');
            }
            out.push('\n');
        }
        out.push_str("  ]\n}\n");
        out
    }

    /// Whether taking it interrupts running threads: `true` unless the
    /// manifest says outright it does not.
    pub fn interrupts(&self) -> bool {
        self.interrupts_threads.unwrap_or(true)
    }

    /// Whether this is a hub-only release (it says outright it does not
    /// interrupt threads) naming an older node build than itself
    /// (`node_version`): its machines take that build, not its own. Such a
    /// release carries that build's manifest, re-signed (`pill-release sign
    /// --node-manifest`), and a hub looks for it there: one rule for both.
    pub fn names_older_node_build(&self) -> bool {
        use crate::version::Version;
        let older = matches!((Version::parse(&self.node_version), Version::parse(&self.version)), (Ok(node), Ok(own)) if node < own);
        self.interrupts_threads == Some(false) && !self.node_version.is_empty() && older
    }

    /// The artifact for one system, of one kind.
    pub fn artifact(&self, os: &str, arch: &str, kind: &str) -> Option<&Artifact> {
        self.artifacts.iter().find(|a| a.os == os && a.arch == arch && a.kind == kind)
    }
}

/// The system this build runs on, as artifacts name it.
pub fn this_os() -> &'static str {
    match std::env::consts::OS {
        "macos" => "macos",
        "windows" => "windows",
        _ => "linux",
    }
}

pub fn this_arch() -> &'static str {
    std::env::consts::ARCH
}

/// The name of a release's CLI tarball for a system.
pub fn tarball_name(version: &str, os: &str, arch: &str) -> String {
    format!("pill-v{}-{os}-{arch}.tar.gz", version.trim_start_matches('v'))
}

/// The kind of the web UI the iOS and Android apps update themselves to: one
/// zip for every system (`os` and `arch` are `any`).
pub const WEB_UI_KIND: &str = "web-ui";

/// Whether `text` is an iOS or Android app's version as a manifest names one:
/// `MAJOR.MINOR.PATCH`, digits alone, each part within u64. No `v`, `-pre`,
/// `+build` or space, which [`crate::version::Version::parse`] takes and the
/// apps do not.
pub fn is_native_version(text: &str) -> bool {
    text.bytes().all(|b| b.is_ascii_digit() || b == b'.') && crate::version::Version::parse(text).is_ok()
}

/// The name of a release's web UI bundle (`pill/scripts/pack-web-ui.py`).
pub fn web_ui_name(version: &str) -> String {
    format!("pill-web-ui-v{}.zip", version.trim_start_matches('v'))
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn sample() -> Manifest {
        Manifest {
            schema: 1,
            channel: "stable".into(),
            version: "0.2.0".into(),
            manifest_seq: 3,
            published_at: 1_800_000_000,
            expires_at: 1_802_592_000,
            root_version: 1,
            commit: "abc".into(),
            protocol_range: ProtocolRange { min: 1, max: 1 },
            min_node_version: "0.1.0".into(),
            min_native_version: None,
            schema_version: 3,
            notes: "Line \"one\"\nline two".into(),
            interrupts_threads: None,
            node_version: String::new(),
            artifacts: vec![Artifact {
                name: tarball_name("0.2.0", "linux", "x86_64"),
                os: "linux".into(),
                arch: "x86_64".into(),
                kind: "cli".into(),
                sha256: "0".repeat(64),
                size: 9,
                url: "https://releases.pill.dev/v0.2.0/pill-v0.2.0-linux-x86_64.tar.gz".into(),
                mirrors: vec![],
            }],
        }
    }

    #[test]
    fn the_layout_reads_back_and_puts_each_artifact_on_one_line() {
        let m = sample();
        let text = m.render();
        assert_eq!(Manifest::parse(text.as_bytes()).unwrap(), m);
        let line = text.lines().find(|l| l.contains("\"name\":\"pill-v0.2.0-linux-x86_64.tar.gz\"")).unwrap();
        assert!(line.contains(&format!("\"sha256\":\"{}\"", "0".repeat(64))));
        assert!(text.lines().any(|l| l == "  \"version\": \"0.2.0\","));
        assert!(text.lines().any(|l| l == "  \"manifest_seq\": 3,"));
        assert!(text.lines().any(|l| l == "  \"expires_at\": 1802592000,"));
    }

    #[test]
    fn a_bad_digest_or_name_is_refused() {
        let mut m = sample();
        m.artifacts[0].sha256 = "Z".repeat(64);
        assert!(Manifest::parse(m.render().as_bytes()).is_err());
        let mut m = sample();
        m.artifacts[0].name = "../x".into();
        assert!(Manifest::parse(m.render().as_bytes()).is_err());
        for name in ["..\\x.exe", "dir\\pill.zip", ""] {
            let mut m = sample();
            m.artifacts[0].name = name.into();
            assert!(Manifest::parse(m.render().as_bytes()).is_err(), "{name:?}");
        }
        let mut m = sample();
        m.schema = 2;
        assert!(Manifest::parse(m.render().as_bytes()).is_err());
    }

    #[test]
    fn interrupts_threads_and_node_version_round_trip_and_stay_out_when_unset() {
        // A legacy manifest: neither field, and none written back.
        let legacy = sample();
        let text = legacy.render();
        assert!(!text.contains("\"interrupts_threads\""));
        assert!(!text.contains("\"node_version\""));
        let back = Manifest::parse(text.as_bytes()).unwrap();
        assert_eq!(back.interrupts_threads, None);
        assert!(back.interrupts(), "a legacy manifest is read as interrupting");
        assert_eq!(back.node_version, "");

        for flag in [true, false] {
            let mut m = sample();
            m.interrupts_threads = Some(flag);
            m.node_version = "0.1.9".into();
            let text = m.render();
            assert_eq!(Manifest::parse(text.as_bytes()).unwrap(), m);
            assert_eq!(m.interrupts(), flag);
            assert!(text.lines().any(|l| l == format!("  \"interrupts_threads\": {flag},")));
            assert!(text.lines().any(|l| l == "  \"node_version\": \"0.1.9\","));
            // Both sit before the artifacts, one field a line.
            let at = |needle: &str| text.find(needle).unwrap();
            assert!(at("\"interrupts_threads\"") < at("\"artifacts\""));
            assert!(at("\"node_version\"") < at("\"artifacts\""));
        }
    }

    #[test]
    fn min_native_version_round_trips_and_stays_out_when_unset() {
        let text = sample().render();
        assert!(!text.contains("min_native_version"));
        assert_eq!(Manifest::parse(text.as_bytes()).unwrap().min_native_version, None);

        let mut m = sample();
        m.min_native_version = Some("1.0.1".into());
        let with = m.render();
        assert_eq!(Manifest::parse(with.as_bytes()).unwrap(), m);
        // One line of its own, right after min_node_version, and nothing else moved.
        assert_eq!(with, text.replace("  \"min_node_version\": \"0.1.0\",\n", "  \"min_node_version\": \"0.1.0\",\n  \"min_native_version\": \"1.0.1\",\n"));
        assert_eq!(install_sh_field(&with, "min_native_version").as_deref(), Some("\"1.0.1\""));
    }

    #[test]
    fn a_min_native_version_that_is_no_version_is_refused() {
        for bad in ["", "1", "1.0", "1.0.x", "1.0.1-", "latest", "1.0.1.2", "1..1", ".1.0", " 1.0.1", "1.0.1 ", "1.0.1\n", "v1.0.1", "1.0.1-rc.1", "1.0.1+abc", "1.0.18446744073709551616", "1.0.\u{661}"] {
            let mut m = sample();
            m.min_native_version = Some(bad.into());
            let err = Manifest::parse(m.render().as_bytes()).unwrap_err();
            assert!(err.to_string().contains("min_native_version"), "{bad:?}: {err}");
        }
    }

    #[test]
    fn the_web_ui_is_found_beside_the_tarballs_and_never_taken_for_one() {
        assert_eq!(web_ui_name("v1.2.3-redpill.4"), "pill-web-ui-v1.2.3-redpill.4.zip");
        let mut m = sample();
        let name = web_ui_name(&m.version);
        m.artifacts.push(Artifact { name: name.clone(), os: "any".into(), arch: "any".into(), kind: WEB_UI_KIND.into(), url: format!("https://releases.pill.dev/v0.2.0/{name}"), ..m.artifacts[0].clone() });
        let back = Manifest::parse(m.render().as_bytes()).unwrap();
        assert_eq!(back, m);
        assert_eq!(back.artifact("any", "any", WEB_UI_KIND).unwrap().name, name);
        assert_eq!(back.artifact("linux", "x86_64", "cli").unwrap().name, tarball_name("0.2.0", "linux", "x86_64"));
        assert!(back.artifact("linux", "x86_64", WEB_UI_KIND).is_none());
    }

    /// `install.sh`'s `field()`: `sed -n 's/^  "NAME": \(.*\),$/\1/p'`.
    fn install_sh_field(text: &str, name: &str) -> Option<String> {
        let prefix = format!("  \"{name}\": ");
        text.lines().find_map(|l| l.strip_prefix(prefix.as_str()).and_then(|rest| rest.strip_suffix(',')).map(str::to_owned))
    }

    #[test]
    fn install_sh_still_reads_every_field_it_needs_with_the_new_ones_present() {
        let mut m = sample();
        m.interrupts_threads = Some(false);
        m.node_version = "0.1.9".into();
        for text in [sample().render(), m.render()] {
            assert_eq!(install_sh_field(&text, "channel").as_deref(), Some("\"stable\""));
            assert_eq!(install_sh_field(&text, "version").as_deref(), Some("\"0.2.0\""));
            assert_eq!(install_sh_field(&text, "manifest_seq").as_deref(), Some("3"));
            assert_eq!(install_sh_field(&text, "expires_at").as_deref(), Some("1802592000"));
            // The artifact's line, as `grep -F` finds it.
            assert!(text.lines().any(|l| l.contains("\"os\":\"linux\",\"arch\":\"x86_64\",\"kind\":\"cli\"")));
        }
        assert_eq!(install_sh_field(&m.render(), "interrupts_threads").as_deref(), Some("false"));
        assert_eq!(install_sh_field(&m.render(), "node_version").as_deref(), Some("\"0.1.9\""));
    }

    #[test]
    fn a_manifest_written_before_the_fields_still_parses() {
        let old = r#"{
  "schema": 1,
  "channel": "redpill",
  "version": "0.1.1-redpill.1",
  "manifest_seq": 4,
  "published_at": 1,
  "expires_at": 2,
  "root_version": 1,
  "commit": "abc",
  "protocol_range": {"min": 1, "max": 1},
  "min_node_version": "0.1.0",
  "schema_version": 3,
  "notes": "",
  "artifacts": [
  ]
}
"#;
        let m = Manifest::parse(old.as_bytes()).unwrap();
        assert_eq!(m.interrupts_threads, None);
        assert!(m.interrupts());
        assert!(m.node_version.is_empty());
        assert_eq!(m.render(), old);
    }
}
