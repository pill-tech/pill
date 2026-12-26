//! Release manifests, taken only when signed.
//!
//! A feed is an address: whoever holds it, or stands between it and this
//! machine, can answer anything. So a manifest counts only with a detached
//! signature beside it (`manifest.json.sig`) made over its exact bytes by the
//! keys pill.dev's releases are signed with (`pill_release::keys::pinned_root`,
//! as many of them as that root asks for), under a namespace of its own
//! ([`NAMESPACE`]): a pill.dev manifest is none of this app's, nor the other
//! way around. It names each artifact's SHA-256, and nothing of a release is
//! unpacked or run before its bytes match. With no signature, or another's,
//! there is no release: never a fallback.
//!
//! What is signed says more than which release ([`Terms`], named as in a
//! pill.dev manifest), so that one signed manifest never passes for another:
//!
//! ```json
//! {
//!   "channel": "stable",
//!   "manifest_seq": 12,
//!   "expires_at": 1802592000,
//!   "version": "0.3.8",
//!   "files": { "zeron-0.3.8-linux-x86_64.tar.gz": { "sha256": "...", "size": 1 } }
//! }
//! ```
//!
//! All three are needed. `channel` is the feed it is on (a stable release on
//! the beta feed says `beta` there); `manifest_seq` goes up with every
//! manifest of a channel; `expires_at` is in Unix seconds, and a feed signs a
//! new manifest before it.
//!
//! To sign one: `ssh-keygen -Y sign -n zeron-release -f <key> manifest.json`.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context as _, bail, ensure};
use pill_release::root::Root;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::{Channel, Manifest, fetch_release_metadata, parse_version};

/// What a signature of a manifest is made for (`ssh-keygen -Y sign -n`).
pub const NAMESPACE: &str = "zeron-release";

/// The keys a manifest is signed by: those pinned in this build. Never a
/// test's, which anyone can read.
#[cfg(not(test))]
fn trusted() -> anyhow::Result<Root> {
    let root = pill_release::keys::pinned_root();
    ensure!(
        !root.test && !pill_release::keys::test::names_a_published_key(&root),
        "this build pins no release key: it takes no updates"
    );
    Ok(root)
}

#[cfg(test)]
fn trusted() -> anyhow::Result<Root> {
    Ok(pill_release::keys::test::root())
}

/// What a manifest says of itself, beside its release.
#[derive(Deserialize)]
struct Terms {
    channel: Channel,
    manifest_seq: u64,
    expires_at: u64,
}

/// Which manifest is asked for.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Asked<'a> {
    /// The feed's newest: not expired, nor from before one already taken.
    Newest,
    /// The one of this very version, however old: what it installs is no
    /// other release than the one asked for.
    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    Version(&'a str),
}

/// In the data dir: the newest manifest taken of each channel.
const SEEN: &str = "update-seen.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Seen {
    manifest_seq: u64,
    /// Of the manifest's bytes.
    sha256: String,
}

/// Takes `bytes`, `channel`'s manifest number `seq`, unless a later one, or
/// another of that number, was taken before in `data_dir`.
fn take(data_dir: &Path, channel: Channel, seq: u64, bytes: &[u8]) -> anyhow::Result<()> {
    let path = data_dir.join(SEEN);
    let mut seen: BTreeMap<String, Seen> = std::fs::read(&path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    let this = Seen { manifest_seq: seq, sha256: format!("{:x}", Sha256::digest(bytes)) };
    if let Some(last) = seen.get(channel.as_str()) {
        ensure!(seq >= last.manifest_seq, "it is an old one: number {seq}, after number {} was taken", last.manifest_seq);
        ensure!(seq > last.manifest_seq || *last == this, "it is another manifest with the number of one already taken ({seq})");
        if *last == this {
            return Ok(());
        }
    }
    seen.insert(channel.as_str().to_owned(), this);
    std::fs::create_dir_all(data_dir)?;
    let temp = data_dir.join(format!(".{SEEN}.{}", std::process::id()));
    std::fs::write(&temp, serde_json::to_vec_pretty(&seen)?)
        .and_then(|()| std::fs::rename(&temp, &path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&temp);
        })
        .with_context(|| format!("keeping its number in {}", path.display()))
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_secs()).unwrap_or(u64::MAX)
}

/// The manifest at `url`, signed at `<url>.sig`, of `channel`'s feed.
pub(crate) async fn manifest(client: &reqwest::Client, url: &str, channel: Channel, asked: Asked<'_>) -> anyhow::Result<Manifest> {
    let read = async |url: String| -> anyhow::Result<Vec<u8>> {
        let response = fetch_release_metadata(client, &url).await?;
        ensure!(response.status.is_success(), "fetching {url}: HTTP {}", response.status);
        Ok(response.body)
    };
    let bytes = read(url.to_owned()).await?;
    let signature = read(format!("{url}.sig")).await.context("the release feed's manifest has no signature: no update is taken from it")?;
    let taken = || {
        let (manifest, seq) = checked(&trusted()?, &bytes, &signature, channel, asked, now())?;
        if let (Asked::Newest, Some(data_dir)) = (asked, crate::channel::data_dir()) {
            take(data_dir, channel, seq, &bytes)?;
        }
        Ok::<_, anyhow::Error>(manifest)
    };
    taken().with_context(|| format!("{url} is refused"))
}

/// The manifest `bytes` hold and its number, once `signature` is seen to be
/// `root`'s over them and it is the one `asked` for on `channel`'s feed.
fn checked(root: &Root, bytes: &[u8], signature: &[u8], channel: Channel, asked: Asked<'_>, now: u64) -> anyhow::Result<(Manifest, u64)> {
    let signature = std::str::from_utf8(signature).context("its signature is not text")?;
    let signatures: Vec<String> = pill_release::split_signatures(signature).into_iter().map(str::to_owned).collect();
    root.check(bytes, NAMESPACE, &signatures).map_err(|err| anyhow::anyhow!("its signature does not hold: {err}"))?;
    let mut manifest: Manifest = serde_json::from_slice(bytes).context("parsing manifest.json")?;
    let terms: Terms = serde_json::from_slice(bytes).context("it does not say its channel, its number and when it expires")?;
    // (It names files and folders.)
    if parse_version(&manifest.version).is_none() || !crate::plain_name(&manifest.version) {
        bail!("it names no release version ({:?})", manifest.version);
    }
    ensure!(terms.channel == channel, "it is the {} feed's, on the {} one", terms.channel.as_str(), channel.as_str());
    // A beta's, signed for its testers, is never everyone's.
    ensure!(
        channel == Channel::Beta || Channel::of_version(&manifest.version) == Channel::Stable,
        "it is a beta's or another prerelease ({}), on the stable feed",
        manifest.version
    );
    match asked {
        Asked::Newest => ensure!(now < terms.expires_at, "it has expired: the feed is no longer kept up, or this device's clock is wrong"),
        Asked::Version(version) => ensure!(manifest.version == version, "it is {}'s, not {version}'s", manifest.version),
    }
    manifest.channel = channel;
    Ok((manifest, terms.manifest_seq))
}

/// A manifest of `channel`'s with `rest` (`"version":…`) in it, good for long.
#[cfg(test)]
pub(crate) fn manifest_for_tests(channel: Channel, rest: &str) -> Vec<u8> {
    format!(r#"{{"channel":"{}","manifest_seq":7,"expires_at":{},{rest}}}"#, channel.as_str(), u64::MAX).into_bytes()
}

/// `manifest`'s signature file, by a key `trusted` takes in a test.
#[cfg(test)]
pub(crate) fn sign_for_tests(manifest: &[u8]) -> String {
    pill_release::sshsig::sign_ed25519(&pill_release::keys::test::primary(), manifest, NAMESPACE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_release::keys::test;
    use pill_release::sshsig::sign_ed25519;

    const NOW: u64 = 1_800_000_000;

    fn stable() -> Vec<u8> {
        manifest_for_tests(Channel::Stable, r#""version":"1.2.3","files":{}"#)
    }

    /// Signed as they are, and asked for as the newest of `channel`.
    fn of(bytes: &[u8], channel: Channel) -> anyhow::Result<Manifest> {
        checked(&test::root(), bytes, sign_for_tests(bytes).as_bytes(), channel, Asked::Newest, NOW).map(|(manifest, _)| manifest)
    }

    #[test]
    fn only_the_pinned_keys_signature_over_the_very_bytes_is_taken() {
        let (root, stable) = (test::root(), stable());
        let by = |signature: String| checked(&root, &stable, signature.as_bytes(), Channel::Stable, Asked::Newest, NOW).map(|(manifest, _)| manifest);
        assert_eq!(by(sign_for_tests(&stable)).unwrap().version, "1.2.3");
        assert_eq!(by(sign_ed25519(&test::backup(), &stable, NAMESPACE)).unwrap().version, "1.2.3");
        for (what, signature) in [
            ("none", String::new()),
            ("not one", "-----BEGIN SSH SIGNATURE-----\nAAAA\n-----END SSH SIGNATURE-----\n".into()),
            ("a stranger's", sign_ed25519(&test::stranger(), &stable, NAMESPACE)),
            ("over other bytes", sign_for_tests(&manifest_for_tests(Channel::Stable, r#""version":"1.2.4","files":{}"#))),
            ("a pill.dev release's", sign_ed25519(&test::primary(), &stable, pill_release::manifest::MANIFEST_NAMESPACE)),
        ] {
            assert!(by(signature).is_err(), "{what}");
        }
        assert!(checked(&root, &stable, b"\xff", Channel::Stable, Asked::Newest, NOW).is_err());
    }

    #[test]
    fn what_is_signed_must_still_be_a_release_of_its_channel() {
        for bad in [&b"{}"[..], b"not json"] {
            assert!(of(bad, Channel::Stable).is_err(), "{}", String::from_utf8_lossy(bad));
        }
        for bad in ["", "latest", "../../1", "1.2.3/..", "1.2.3 ", "1.2.3\\n"] {
            let bytes = manifest_for_tests(Channel::Beta, &format!(r#""version":"{bad}""#));
            assert!(of(&bytes, Channel::Beta).unwrap_err().to_string().contains("no release version"), "{bad:?}");
        }
        // No prerelease is everyone's, one of a kind not known here either.
        for pre in ["1.2.4-beta.1", "1.2.4-alpha.1", "1.2.4-rc.1", "1.2.4-1"] {
            let version = format!(r#""version":"{pre}""#);
            assert!(of(&manifest_for_tests(Channel::Stable, &version), Channel::Stable).unwrap_err().to_string().contains("prerelease"), "{pre}");
            assert_eq!(of(&manifest_for_tests(Channel::Beta, &version), Channel::Beta).unwrap().channel, Channel::Beta);
        }
        // The beta feed carries every release, in a manifest of its own.
        let version = r#""version":"1.2.3""#;
        assert_eq!(of(&manifest_for_tests(Channel::Beta, version), Channel::Beta).unwrap().version, "1.2.3");
        for (signed, feed) in [(Channel::Stable, Channel::Beta), (Channel::Beta, Channel::Stable)] {
            assert!(of(&manifest_for_tests(signed, version), feed).unwrap_err().to_string().contains("feed's"));
        }
    }

    #[test]
    fn a_manifest_says_its_channel_number_and_end_or_is_none() {
        let whole = [("channel", r#""stable""#), ("manifest_seq", "7"), ("expires_at", "1800000001")];
        let with = |fields: &[(&str, &str)]| {
            let said: Vec<String> = fields.iter().map(|(name, value)| format!(r#""{name}":{value}"#)).collect();
            format!(r#"{{"version":"1.2.3",{}}}"#, said.join(",")).into_bytes()
        };
        assert!(of(&with(&whole), Channel::Stable).is_ok());
        for left_out in 0..whole.len() {
            let mut fields = whole.to_vec();
            fields.remove(left_out);
            assert!(of(&with(&fields), Channel::Stable).is_err(), "no {}", whole[left_out].0);
        }
        for (at, bad) in [(0, r#""nightly""#), (1, "-1"), (1, r#""7""#), (2, "1800000000"), (2, "0"), (2, "null")] {
            let mut fields = whole.to_vec();
            fields[at].1 = bad;
            assert!(of(&with(&fields), Channel::Stable).is_err(), "{} {bad}", whole[at].0);
        }
        // One version's own is held to that version, not to its age.
        let old = with(&[whole[0], whole[1], ("expires_at", "1")]);
        let signature = sign_for_tests(&old);
        let asked = |version| checked(&test::root(), &old, signature.as_bytes(), Channel::Stable, Asked::Version(version), NOW);
        assert!(asked("1.2.3").is_ok() && asked("1.2.4").is_err());
    }

    /// A signed manifest offered again after a later one is refused, however
    /// good its signature: each channel has its own count.
    #[test]
    fn a_manifest_from_before_the_last_one_taken_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        let take = |channel, seq, bytes: &[u8]| take(&data, channel, seq, bytes);
        take(Channel::Stable, 7, b"seven").unwrap();
        take(Channel::Stable, 7, b"seven").unwrap();
        assert!(take(Channel::Stable, 7, b"another seven").is_err());
        take(Channel::Stable, 9, b"nine").unwrap();
        for (seq, bytes) in [(7, &b"seven"[..]), (8, b"eight"), (0, b"")] {
            assert!(take(Channel::Stable, seq, bytes).unwrap_err().to_string().contains("old one"), "{seq}");
        }
        take(Channel::Stable, 9, b"nine").unwrap();
        take(Channel::Beta, 2, b"two").unwrap();
        assert!(take(Channel::Beta, 1, b"one").is_err());
        assert!(take(Channel::Stable, 8, b"eight").is_err());
        assert_eq!(std::fs::read_dir(&data).unwrap().count(), 1, "nothing left beside it");
    }
}
