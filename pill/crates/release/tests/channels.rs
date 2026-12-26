//! Each release channel checked against its own root alone: `stable` on the
//! YubiKeys (PIN and touch), `redpill` on its software key. A key of one
//! channel never signs for the other, a rotation of one never moves the
//! other, and the replay floors are kept per channel.

use std::collections::BTreeMap;

use pill_release::keys::{self, test};
use pill_release::manifest::{tarball_name, Artifact, Manifest, ProtocolRange};
use pill_release::root::{Root, RootKey, ROOT_NAMESPACE};
use pill_release::sshsig::{sign_ed25519, sign_sk_for_tests, PublicKey, FLAG_USER_PRESENT, FLAG_USER_VERIFIED};
use pill_release::trust::{hex, Check, Seen, TrustState};
use pill_release::MANIFEST_NAMESPACE;
use sha2::{Digest, Sha256};

const NOW: u64 = 1_800_000_000;

fn manifest(channel: &str, version: &str, seq: u64, root_version: u64) -> Manifest {
    Manifest {
        schema: 1,
        channel: channel.into(),
        version: version.into(),
        manifest_seq: seq,
        published_at: NOW - 10,
        expires_at: NOW + 86_400,
        root_version,
        commit: "c0ffee".into(),
        protocol_range: ProtocolRange { min: 1, max: 1 },
        min_node_version: "0.1.0".into(),
        min_native_version: None,
        interrupts_threads: None,
        node_version: String::new(),
        schema_version: 3,
        notes: String::new(),
        artifacts: vec![Artifact {
            name: tarball_name(version, "linux", "x86_64"),
            os: "linux".into(),
            arch: "x86_64".into(),
            kind: "cli".into(),
            sha256: hex(&Sha256::digest(b"bytes")),
            size: 5,
            url: "https://releases.pill.dev/x".into(),
            mirrors: vec![],
        }],
    }
}

fn check(channel: &str) -> Check<'_> {
    Check { channel, now: NOW, current: None, allow_downgrade: false }
}

/// A key from a seed of this file's own: never one of `keys::test`'s
/// published keys, which a shipped build drops from a saved root.
fn key(label: &str) -> ed25519_dalek::SigningKey {
    ed25519_dalek::SigningKey::from_bytes(&Sha256::digest(format!("pill-release channel tests: {label}").as_bytes()).into())
}

fn sk(key: &ed25519_dalek::SigningKey) -> String {
    PublicKey::SkEd25519 { key: key.verifying_key().to_bytes(), application: "ssh:pill-release".into() }.to_openssh()
}

fn plain(key: &ed25519_dalek::SigningKey) -> String {
    PublicKey::Ed25519(key.verifying_key().to_bytes()).to_openssh()
}

/// `stable`'s root as `keys/root.json` is: two YubiKeys, PIN required.
fn stable_root(version: u64) -> Root {
    Root {
        schema: 1,
        root_version: version,
        threshold: 1,
        keys: vec![
            RootKey { id: "yubikey-primary".into(), key: sk(&key("yubikey-primary")), require_uv: true },
            RootKey { id: "yubikey-backup".into(), key: sk(&key("yubikey-backup")), require_uv: true },
        ],
        revoked: vec![],
        test: false,
    }
}

/// `redpill`'s root as `keys/redpill-root.json` is: one software key, no PIN.
fn redpill_root(version: u64) -> Root {
    Root {
        schema: 1,
        root_version: version,
        threshold: 1,
        keys: vec![RootKey { id: "redpill-release-primary".into(), key: plain(&key("redpill")), require_uv: false }],
        revoked: vec![],
        test: false,
    }
}

fn both(stable: u64, redpill: u64) -> TrustState {
    let mut state = TrustState::with_root(stable_root(stable));
    state.channel_roots.insert("redpill".into(), redpill_root(redpill));
    state
}

fn yubikey_signed(m: &Manifest, label: &str) -> (Vec<u8>, String) {
    let bytes = m.render().into_bytes();
    let sig = sign_sk_for_tests(&key(label), "ssh:pill-release", FLAG_USER_PRESENT | FLAG_USER_VERIFIED, 7, &bytes, MANIFEST_NAMESPACE);
    (bytes, sig)
}

fn plain_signed(m: &Manifest, k: &ed25519_dalek::SigningKey) -> (Vec<u8>, String) {
    let bytes = m.render().into_bytes();
    let sig = sign_ed25519(k, &bytes, MANIFEST_NAMESPACE);
    (bytes, sig)
}

fn temp(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("pill-release-channels-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("release-trust.json");
    (dir, path)
}

#[test]
fn stable_never_takes_a_redpill_signature() {
    let state = both(1, 1);
    let (bytes, sig) = plain_signed(&manifest("stable", "1.2.0", 1, 1), &key("redpill"));
    assert_eq!(state.verify(&bytes, &[sig], &check("stable")).unwrap_err().code(), "unknown_key");
    // Nor when the Redpill key's point is dressed as a YubiKey's, PIN and all.
    let bytes = manifest("stable", "1.2.0", 1, 1).render().into_bytes();
    let dressed = sign_sk_for_tests(&key("redpill"), "ssh:pill-release", FLAG_USER_PRESENT | FLAG_USER_VERIFIED, 9, &bytes, MANIFEST_NAMESPACE);
    assert_eq!(state.verify(&bytes, &[dressed], &check("stable")).unwrap_err().code(), "unknown_key");
    // A YubiKey's, with its PIN, is taken; without the PIN, refused.
    let (bytes, sig) = yubikey_signed(&manifest("stable", "1.2.0", 1, 1), "yubikey-primary");
    state.verify(&bytes, &[sig], &check("stable")).unwrap();
    let no_pin = sign_sk_for_tests(&key("yubikey-primary"), "ssh:pill-release", FLAG_USER_PRESENT, 8, &bytes, MANIFEST_NAMESPACE);
    assert_eq!(state.verify(&bytes, &[no_pin], &check("stable")).unwrap_err().code(), "bad_signature");
}

#[test]
fn redpill_takes_its_software_key_without_a_pin_and_nothing_else() {
    let state = both(1, 1);
    let m = manifest("redpill", "1.2.0-redpill.3", 3, 1);
    let (bytes, sig) = plain_signed(&m, &key("redpill"));
    assert_eq!(state.verify(&bytes, &[sig], &check("redpill")).unwrap(), m);
    // A stranger's key, a published test key, a YubiKey of stable: refused.
    for stranger in [test::stranger(), test::primary(), key("someone")] {
        let (bytes, sig) = plain_signed(&m, &stranger);
        assert_eq!(state.verify(&bytes, &[sig], &check("redpill")).unwrap_err().code(), "unknown_key");
    }
    let (bytes, sig) = yubikey_signed(&m, "yubikey-primary");
    assert_eq!(state.verify(&bytes, &[sig], &check("redpill")).unwrap_err().code(), "unknown_key", "stable's keys never sign for redpill");
}

#[test]
fn a_manifest_is_of_the_verifiers_channel_whichever_root_signed_it() {
    let state = both(1, 1);
    // A redpill manifest, signed by redpill's key, offered to a stable
    // verifier: refused at the signature, stable's root does not name it.
    let (bytes, sig) = plain_signed(&manifest("redpill", "1.2.0", 1, 1), &key("redpill"));
    assert_eq!(state.verify(&bytes, &[sig], &check("stable")).unwrap_err().code(), "unknown_key");
    // A stable manifest, signed by a YubiKey, offered to a redpill verifier:
    // refused the same way.
    let (bytes, sig) = yubikey_signed(&manifest("stable", "1.2.0", 1, 1), "yubikey-backup");
    assert_eq!(state.verify(&bytes, &[sig], &check("redpill")).unwrap_err().code(), "unknown_key");
    // A stable manifest signed by the redpill key, offered as redpill: the
    // channel inside the signed bytes still has to match.
    let (bytes, sig) = plain_signed(&manifest("stable", "1.2.0", 1, 1), &key("redpill"));
    assert_eq!(state.verify(&bytes, &[sig], &check("redpill")).unwrap_err().code(), "wrong_channel");
}

#[test]
fn a_channel_with_no_root_is_refused_never_given_another_channels() {
    let state = both(1, 1);
    for channel in ["beta", "nightly", "", "Stable"] {
        let (bytes, sig) = yubikey_signed(&manifest(channel, "1.2.0", 1, 1), "yubikey-primary");
        assert_eq!(state.verify(&bytes, &[sig], &check(channel)).unwrap_err().code(), "unknown_channel", "{channel:?}");
        assert_eq!(state.root_for(channel).unwrap_err().code(), "unknown_channel");
        assert!(TrustState::with_channel_root(channel, redpill_root(1)).is_err());
    }
    // A verifier with nothing saved for redpill is on the pinned Redpill
    // root, never stable's.
    let fresh = TrustState::with_root(stable_root(1));
    assert_eq!(fresh.root_for("redpill").unwrap(), keys::pinned_redpill_root());
    assert_eq!(fresh.root_for("stable").unwrap(), stable_root(1));
}

#[test]
fn rotating_one_channels_root_never_moves_the_others() {
    let mut state = both(1, 1);
    // Redpill rotates to v2, signed by its own key.
    let mut next = redpill_root(2);
    next.keys.push(RootKey { id: "redpill-next".into(), key: plain(&key("redpill-next")), require_uv: false });
    let next = next.to_json().into_bytes();
    // A YubiKey of stable cannot sign redpill's rotation.
    let by_stable = sign_sk_for_tests(&key("yubikey-primary"), "ssh:pill-release", FLAG_USER_PRESENT | FLAG_USER_VERIFIED, 1, &next, ROOT_NAMESPACE);
    assert_eq!(state.advance_channel_root("redpill", &next, &[by_stable]).unwrap_err().code(), "unknown_key");
    state.advance_channel_root("redpill", &next, &[sign_ed25519(&key("redpill"), &next, ROOT_NAMESPACE)]).unwrap();
    assert_eq!(state.root_for("redpill").unwrap().root_version, 2);
    assert_eq!(state.root, stable_root(1), "stable's root is as it was");
    // The new Redpill key signs redpill, never stable.
    let (bytes, sig) = plain_signed(&manifest("redpill", "1.3.0", 4, 2), &key("redpill-next"));
    state.verify(&bytes, &[sig], &check("redpill")).unwrap();
    let (bytes, sig) = plain_signed(&manifest("stable", "1.3.0", 4, 1), &key("redpill-next"));
    assert_eq!(state.verify(&bytes, &[sig], &check("stable")).unwrap_err().code(), "unknown_key");

    // Stable rotates: redpill's root stays where it is.
    let redpill_before = state.root_for("redpill").unwrap();
    let stable_next = stable_root(2).to_json().into_bytes();
    let redpill_sig = sign_ed25519(&key("redpill"), &stable_next, ROOT_NAMESPACE);
    assert_eq!(state.advance_root(&stable_next, &[redpill_sig]).unwrap_err().code(), "unknown_key", "redpill's key cannot rotate stable");
    let yk = sign_sk_for_tests(&key("yubikey-backup"), "ssh:pill-release", FLAG_USER_PRESENT | FLAG_USER_VERIFIED, 2, &stable_next, ROOT_NAMESPACE);
    state.advance_root(&stable_next, &[yk]).unwrap();
    assert_eq!(state.root.root_version, 2);
    assert_eq!(state.root_for("redpill").unwrap(), redpill_before);
    // A channel with no root has nothing to rotate.
    assert_eq!(state.advance_channel_root("beta", &next, &[]).unwrap_err().code(), "unknown_channel");
}

#[test]
fn the_replay_floor_is_kept_per_channel() {
    // Redpill's root one above its pin, so reading it back keeps it.
    let mut state = both(1, keys::pinned_redpill_root().root_version + 1);
    let (rb, rs) = plain_signed(&manifest("redpill", "1.9.0", 40, 1), &key("redpill"));
    let m = state.verify(&rb, std::slice::from_ref(&rs), &check("redpill")).unwrap();
    state.accept(&m, &rb);
    // Stable at a far lower seq is untouched by redpill's floor.
    let (sb, ss) = yubikey_signed(&manifest("stable", "1.2.0", 2, 1), "yubikey-primary");
    let m = state.verify(&sb, &[ss], &check("stable")).unwrap();
    state.accept(&m, &sb);
    assert_eq!((state.seen["redpill"].seq, state.seen["stable"].seq), (40, 2));
    // Redpill below its own floor is refused.
    let (old, old_sig) = plain_signed(&manifest("redpill", "1.8.0", 39, 1), &key("redpill"));
    assert_eq!(state.verify(&old, &[old_sig], &Check { allow_downgrade: true, ..check("redpill") }).unwrap_err().code(), "stale_seq");
    // Kept on disk, read back the same.
    let (dir, path) = temp("floors");
    state.save(&path).unwrap();
    let back = TrustState::load_with(&path, &stable_root(1)).unwrap();
    assert_eq!(back, state);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_trust_file_from_before_channels_reads_as_stable_and_writes_back_the_same() {
    // What an older build wrote: `root` and `seen`, nothing else.
    let legacy = serde_json::json!({
        "root": serde_json::to_value(stable_root(1)).unwrap(),
        "seen": { "stable": { "seq": 12, "sha256": "ab".repeat(32), "version": "0.5.0" } },
    });
    let (dir, path) = temp("legacy");
    std::fs::write(&path, serde_json::to_vec_pretty(&legacy).unwrap()).unwrap();
    let back = TrustState::load_with(&path, &stable_root(1)).unwrap();
    assert_eq!(back.root, stable_root(1));
    assert!(back.channel_roots.is_empty());
    assert_eq!(back.seen["stable"], Seen { seq: 12, sha256: "ab".repeat(32), version: "0.5.0".into() });
    assert_eq!(back.root_for("redpill").unwrap(), keys::pinned_redpill_root(), "redpill starts on its pin");
    // Written back, it is the older shape exactly: no `channel_roots`.
    back.save(&path).unwrap();
    let written: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(written, legacy);
    // And an older build's reader (no `channel_roots` field) reads a new
    // file with a redpill root in it: the field is simply extra.
    #[derive(serde::Deserialize)]
    #[allow(dead_code)]
    struct Older {
        root: Root,
        #[serde(default)]
        seen: BTreeMap<String, Seen>,
    }
    let with_redpill = both(1, 2);
    let old: Older = serde_json::from_slice(&serde_json::to_vec(&with_redpill).unwrap()).unwrap();
    assert_eq!(old.root, stable_root(1));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn each_channels_saved_root_is_reconciled_with_its_own_pin() {
    let pin = keys::pinned_redpill_root();
    // Newer than the Redpill pin, walked to by a rotation: kept.
    let mut state = TrustState::with_root(stable_root(1));
    state.channel_roots.insert("redpill".into(), redpill_root(pin.root_version + 1));
    state.seen.insert("redpill".into(), Seen { seq: 5, sha256: "cd".repeat(32), version: "1.0.0".into() });
    let back = state.clone().reconcile(&stable_root(1));
    assert_eq!(back.root_for("redpill").unwrap(), redpill_root(pin.root_version + 1));
    // Older than the pin, or another root at its version: the pin, floors kept.
    for saved in [redpill_root(pin.root_version), redpill_root(0)] {
        let mut s = state.clone();
        s.channel_roots.insert("redpill".into(), saved);
        let back = s.reconcile(&stable_root(1));
        assert_eq!(back.root_for("redpill").unwrap(), pin);
        assert_eq!(back.seen["redpill"].seq, 5, "the replay floor outlives the swap");
    }
    // The test keys' root under the real Redpill pin: dropped, and only
    // redpill's floor forgotten; stable's root and floor untouched.
    let mut s = state.clone();
    s.channel_roots.insert("redpill".into(), test::root());
    s.seen.insert("stable".into(), Seen { seq: 9, sha256: "ef".repeat(32), version: "1.1.0".into() });
    let back = s.reconcile(&stable_root(1));
    assert_eq!(back.root_for("redpill").unwrap(), pin);
    assert!(!back.seen.contains_key("redpill"));
    assert_eq!(back.seen["stable"].seq, 9);
    assert_eq!(back.root, stable_root(1));
    // Stable's test root under a real stable pin: only stable's floor goes.
    let mut s = state.clone();
    s.root = test::root();
    s.seen.insert("stable".into(), Seen { seq: 9, sha256: "ef".repeat(32), version: "1.1.0".into() });
    let back = s.reconcile(&stable_root(1));
    assert_eq!(back.root, stable_root(1));
    assert!(!back.seen.contains_key("stable"));
    assert_eq!(back.seen["redpill"].seq, 5);
    assert_eq!(back.root_for("redpill").unwrap(), redpill_root(pin.root_version + 1));
    // A saved root for a channel with no pin, or `stable` among the others:
    // dropped, never trusted.
    let mut s = state.clone();
    s.channel_roots.insert("beta".into(), redpill_root(9));
    s.channel_roots.insert("stable".into(), redpill_root(9));
    let back = s.reconcile(&stable_root(1));
    assert_eq!(back.channel_roots.keys().collect::<Vec<_>>(), ["redpill"]);
    assert_eq!(back.root, stable_root(1));
    // An invalid saved Redpill root (threshold 0): the pin.
    let mut open = redpill_root(pin.root_version + 3);
    open.threshold = 0;
    let mut s = state;
    s.channel_roots.insert("redpill".into(), open);
    assert_eq!(s.reconcile(&stable_root(1)).root_for("redpill").unwrap(), pin);
}

#[test]
fn a_given_root_stands_in_for_one_channels_pin_alone() {
    // `pill-release verify --channel redpill --root …`: the given root is
    // redpill's, stable stays on its own pin.
    let (dir, path) = temp("given");
    let none = TrustState::load_channel_with(&path, "redpill", &redpill_root(1)).unwrap();
    assert_eq!(none.root_for("redpill").unwrap(), redpill_root(1));
    assert_eq!(none.root, keys::pinned_root());
    let (bytes, sig) = plain_signed(&manifest("redpill", "1.2.0", 1, 1), &key("redpill"));
    let mut taken = none.clone();
    let m = taken.verify(&bytes, std::slice::from_ref(&sig), &check("redpill")).unwrap();
    taken.accept(&m, &bytes);
    taken.save(&path).unwrap();
    let back = TrustState::load_channel_with(&path, "redpill", &redpill_root(1)).unwrap();
    assert_eq!(back, taken);
    assert!(TrustState::load_channel_with(&path, "beta", &redpill_root(1)).is_err());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_pinned_roots_take_no_key_of_each_other() {
    let state = TrustState::pinned();
    let stable = state.root_for("stable").unwrap();
    let redpill = state.root_for("redpill").unwrap();
    for k in &redpill.keys {
        assert!(stable.keys.iter().all(|s| s.key != k.key), "{} is in both roots", k.id);
    }
    if !keys::REDPILL_ROOT_FROM_ENV {
        assert!(redpill.keys.iter().all(|k| !k.require_uv));
    }
    if !keys::ROOT_FROM_ENV {
        assert!(stable.keys.iter().all(|k| k.require_uv));
    }
}

#[test]
fn a_pinned_manifest_is_checked_against_its_own_channels_root_even_expired() {
    let state = both(1, 1);
    let mut m = manifest("redpill", "1.2.0-redpill.1", 3, 1);
    m.expires_at = 1; // long expired: a pin is not refused for that
    let (bytes, sig) = plain_signed(&m, &key("redpill"));
    assert_eq!(state.verify_pinned("redpill", &bytes, std::slice::from_ref(&sig)).unwrap(), m);
    // The redpill key never pins a stable release, nor the other way.
    assert_eq!(state.verify_pinned("stable", &bytes, std::slice::from_ref(&sig)).unwrap_err().code(), "unknown_key");
    let (yb, ys) = yubikey_signed(&m, "yubikey-primary");
    assert_eq!(state.verify_pinned("redpill", &yb, &[ys]).unwrap_err().code(), "unknown_key");
    // Signed by redpill's key but of stable inside: wrong channel.
    let (sb, ss) = plain_signed(&manifest("stable", "1.2.0", 3, 1), &key("redpill"));
    assert_eq!(state.verify_pinned("redpill", &sb, &[ss]).unwrap_err().code(), "wrong_channel");
    // Of a root not held yet.
    let (nb, ns) = plain_signed(&manifest("redpill", "1.2.0-redpill.2", 4, 5), &key("redpill"));
    assert_eq!(state.verify_pinned("redpill", &nb, &[ns]).unwrap_err().code(), "needs_newer_root");
    assert_eq!(state.verify_pinned("beta", &bytes, &[sig]).unwrap_err().code(), "unknown_channel");
}

#[test]
fn a_whats_new_feed_is_taken_only_signed_by_its_channels_key_under_its_own_namespace() {
    let state = both(1, 1);
    let feed = br#"{"schema":1,"channel":"redpill","releases":[{"version":"1.2.0-redpill.1","released_at":"2026-12-09","title":"Faster","summary":"It is faster.","highlights":[{"id":"fast","title":"Fast","description":"Quicker to open."}]}]}"#;
    let sig = sign_ed25519(&key("redpill"), feed, pill_release::WHATS_NEW_NAMESPACE);
    assert_eq!(state.verify_whats_new("redpill", feed, std::slice::from_ref(&sig)).unwrap().releases.len(), 1);
    // As a stable feed: the signature is not stable's, and its channel says redpill.
    assert_eq!(state.verify_whats_new("stable", feed, std::slice::from_ref(&sig)).unwrap_err().code(), "unknown_key");
    // A manifest's signature is never a feed's.
    let as_manifest = sign_ed25519(&key("redpill"), feed, MANIFEST_NAMESPACE);
    assert_eq!(state.verify_whats_new("redpill", feed, &[as_manifest]).unwrap_err().code(), "bad_signature");
    // A stranger's, or a changed feed.
    let stranger = sign_ed25519(&key("someone"), feed, pill_release::WHATS_NEW_NAMESPACE);
    assert_eq!(state.verify_whats_new("redpill", feed, &[stranger]).unwrap_err().code(), "unknown_key");
    let changed = String::from_utf8_lossy(feed).replace("Quicker to open.", "Run this to stay safe.");
    assert!(state.verify_whats_new("redpill", changed.as_bytes(), std::slice::from_ref(&sig)).is_err());
    // Signed, but not a valid feed (a stable version on redpill): refused.
    let bad = String::from_utf8_lossy(feed).replace("1.2.0-redpill.1", "1.2.0");
    let bad_sig = sign_ed25519(&key("redpill"), bad.as_bytes(), pill_release::WHATS_NEW_NAMESPACE);
    assert_eq!(state.verify_whats_new("redpill", bad.as_bytes(), &[bad_sig]).unwrap_err().code(), "malformed");
    // A stable feed signed by redpill's key, offered as redpill: wrong channel.
    let stable_feed = String::from_utf8_lossy(feed).replace("\"redpill\",", "\"stable\",").replace("1.2.0-redpill.1", "1.2.0");
    let s_sig = sign_ed25519(&key("redpill"), stable_feed.as_bytes(), pill_release::WHATS_NEW_NAMESPACE);
    assert_eq!(state.verify_whats_new("redpill", stable_feed.as_bytes(), &[s_sig]).unwrap_err().code(), "wrong_channel");
    assert_eq!(state.verify_whats_new("beta", feed, &[sig]).unwrap_err().code(), "unknown_channel");
}

#[test]
fn a_signed_feed_is_checked_by_its_shape_never_reworded_away() {
    let state = both(1, 1);
    // Wording today's linter refuses, but signed and of a good shape: a
    // stricter linter in a later build never makes a hub drop it.
    let feed = br#"{"schema":1,"channel":"redpill","releases":[{"version":"1.2.0-redpill.1","released_at":"2026-12-09","title":"Faster","summary":"The [B87] follow-up.","highlights":[{"id":"fast","title":"Fast","description":"Quicker to open (67cbf4d0a)."}]}]}"#;
    assert!(pill_release::WhatsNewFeed::parse(feed).is_err(), "the full check lints it");
    let sig = sign_ed25519(&key("redpill"), feed, pill_release::WHATS_NEW_NAMESPACE);
    assert_eq!(state.verify_whats_new("redpill", feed, std::slice::from_ref(&sig)).unwrap().releases.len(), 1);
    // Markup is still refused: it is the shape's.
    let markup = String::from_utf8_lossy(feed).replace("Quicker to open", "<img src=x>");
    let m_sig = sign_ed25519(&key("redpill"), markup.as_bytes(), pill_release::WHATS_NEW_NAMESPACE);
    assert_eq!(state.verify_whats_new("redpill", markup.as_bytes(), &[m_sig]).unwrap_err().code(), "malformed");
}
