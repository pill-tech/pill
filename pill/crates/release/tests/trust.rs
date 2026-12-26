//! The checks every install and update runs before it executes a byte.

use pill_release::keys::test;
use pill_release::manifest::{tarball_name, Artifact, Manifest, ProtocolRange};
use pill_release::root::{Root, RootKey, ROOT_NAMESPACE};
use pill_release::sshsig::{sign_ed25519, sign_sk_for_tests, PublicKey, FLAG_USER_PRESENT, FLAG_USER_VERIFIED};
use pill_release::trust::{hex, verify_bytes, verify_file, write_atomic, Check, TrustState};
use pill_release::{Error, MANIFEST_NAMESPACE};
use sha2::{Digest, Sha256};

const NOW: u64 = 1_800_000_000;
const BODY: &[u8] = b"the tarball's bytes";

fn manifest(version: &str, seq: u64) -> Manifest {
    Manifest {
        schema: 1,
        channel: "stable".into(),
        version: version.into(),
        manifest_seq: seq,
        published_at: NOW - 10,
        expires_at: NOW + 86_400,
        root_version: 1,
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
            sha256: hex(&Sha256::digest(BODY)),
            size: BODY.len() as u64,
            url: "https://releases.pill.dev/x".into(),
            mirrors: vec![],
        }],
    }
}

fn signed(m: &Manifest, key: &ed25519_dalek::SigningKey) -> (Vec<u8>, String) {
    let bytes = m.render().into_bytes();
    let sig = sign_ed25519(key, &bytes, MANIFEST_NAMESPACE);
    (bytes, sig)
}

fn check(current: Option<&str>) -> Check<'_> {
    Check { channel: "stable", now: NOW, current, allow_downgrade: false }
}

/// A signed manifest whose `min_native_version` is no version is refused
/// whole; one that is a version is taken, and says it.
#[test]
fn a_signed_min_native_version_is_read_and_a_bad_one_refused() {
    let state = TrustState::with_root(test::root());
    let of = |min: &str| {
        let mut m = manifest("0.2.0", 1);
        m.min_native_version = Some(min.into());
        let (bytes, sig) = signed(&m, &test::primary());
        state.verify(&bytes, &[sig], &check(None))
    };
    assert_eq!(of("1.0.1").unwrap().min_native_version.as_deref(), Some("1.0.1"));
    assert_eq!(of("1.0").unwrap_err().code(), "malformed");
}

#[test]
fn a_release_signed_by_either_yubikey_is_taken() {
    let state = TrustState::with_root(test::root());
    for key in [test::primary(), test::backup()] {
        let (bytes, sig) = signed(&manifest("0.2.0", 1), &key);
        let m = state.verify(&bytes, &[sig], &check(Some("0.1.0"))).unwrap();
        verify_bytes(BODY, &m.artifacts[0]).unwrap();
    }
}

#[test]
fn a_tampered_manifest_or_tarball_is_refused() {
    let state = TrustState::with_root(test::root());
    let (mut bytes, sig) = signed(&manifest("0.2.0", 1), &test::primary());
    let m = state.verify(&bytes, std::slice::from_ref(&sig), &check(None)).unwrap();
    assert!(matches!(verify_bytes(b"the tarball's byteZ", &m.artifacts[0]), Err(Error::HashMismatch { .. })));
    assert!(matches!(verify_bytes(b"short", &m.artifacts[0]), Err(Error::SizeMismatch { .. })));
    // One byte of the manifest changed: its signature no longer holds.
    let at = bytes.iter().position(|b| *b == b'5').unwrap_or(10);
    bytes[at] ^= 1;
    assert!(matches!(state.verify(&bytes, &[sig], &check(None)), Err(Error::BadSignature(_)) | Err(Error::Malformed(_))));
}

#[test]
fn a_key_the_root_does_not_name_is_refused() {
    let state = TrustState::with_root(test::root());
    let (bytes, sig) = signed(&manifest("0.2.0", 1), &test::stranger());
    let err = state.verify(&bytes, &[sig], &check(None)).unwrap_err();
    assert_eq!(err.code(), "unknown_key", "{err}");
}

#[test]
fn a_signature_for_another_namespace_is_refused() {
    let state = TrustState::with_root(test::root());
    let bytes = manifest("0.2.0", 1).render().into_bytes();
    let sig = sign_ed25519(&test::primary(), &bytes, "git");
    assert_eq!(state.verify(&bytes, &[sig], &check(None)).unwrap_err().code(), "bad_signature");
}

#[test]
fn an_expired_manifest_is_refused() {
    let state = TrustState::with_root(test::root());
    let mut m = manifest("0.2.0", 1);
    m.expires_at = NOW;
    let (bytes, sig) = signed(&m, &test::primary());
    assert_eq!(state.verify(&bytes, &[sig], &check(None)).unwrap_err().code(), "expired");
}

#[test]
fn a_downgrade_is_refused_unless_asked_for() {
    let state = TrustState::with_root(test::root());
    let (bytes, sig) = signed(&manifest("0.1.0", 2), &test::primary());
    assert_eq!(state.verify(&bytes, std::slice::from_ref(&sig), &check(Some("0.2.0"))).unwrap_err().code(), "downgrade");
    let asked = Check { allow_downgrade: true, ..check(Some("0.2.0")) };
    state.verify(&bytes, &[sig], &asked).unwrap();
}

#[test]
fn an_older_or_a_different_manifest_at_a_seq_taken_is_refused() {
    let mut state = TrustState::with_root(test::root());
    let (bytes, sig) = signed(&manifest("0.3.0", 5), &test::primary());
    let m = state.verify(&bytes, std::slice::from_ref(&sig), &check(None)).unwrap();
    state.accept(&m, &bytes);
    // The same manifest again: taken (a re-check, a reinstall).
    state.verify(&bytes, &[sig], &check(None)).unwrap();
    // An older one replayed.
    let (old, old_sig) = signed(&manifest("0.2.0", 4), &test::primary());
    assert_eq!(state.verify(&old, &[old_sig], &Check { allow_downgrade: true, ..check(None) }).unwrap_err().code(), "stale_seq");
    // Another manifest under the same seq.
    let mut twin = manifest("0.3.0", 5);
    twin.notes = "a different build".into();
    let (twin, twin_sig) = signed(&twin, &test::primary());
    assert_eq!(state.verify(&twin, &[twin_sig], &check(None)).unwrap_err().code(), "stale_seq");
    // Kept on disk and read back, the floor holds.
    let dir = std::env::temp_dir().join(format!("pill-release-trust-{}", std::process::id()));
    let path = dir.join("state.json");
    state.save(&path).unwrap();
    let back = TrustState::load_with(&path, &test::root()).unwrap();
    assert_eq!(back, state);
    let _ = std::fs::remove_dir_all(dir);
}

/// A hub-only release carries the older node build it names re-signed,
/// under a seq of its own between the copy's and the release's
/// (`pill-release sign --node-seq`): a node that took one copy and rolled
/// back (its trust state keeps the seq taken) takes the later copy, and a
/// verifier that took the release refuses the copy served in its place.
#[test]
fn a_carried_node_build_is_a_later_seq_than_its_copy_and_never_the_release_naming_it() {
    let key = test::primary();
    let mut own = manifest("0.2.0", 15);
    own.expires_at = NOW + 60;
    let (own_bytes, own_sig) = signed(&own, &key);
    let mut carried = own.clone();
    carried.manifest_seq = 16;
    carried.expires_at = NOW + 30 * 86_400;
    let (carried_bytes, carried_sig) = signed(&carried, &key);
    let mut release = manifest("0.3.0", 17);
    release.interrupts_threads = Some(false);
    release.node_version = "0.2.0".into();
    release.expires_at = carried.expires_at;
    let (release_bytes, release_sig) = signed(&release, &key);
    assert!(release.names_older_node_build());

    // (a) A node on 0.1.0 took the build's own copy (seq 15) and rolled
    // back: the seq stays taken. The carried copy, ordered at the retry, is
    // taken; the own copy again is too (the very same bytes).
    let mut node = TrustState::with_root(test::root());
    let took = node.verify(&own_bytes, std::slice::from_ref(&own_sig), &check(Some("0.1.0"))).unwrap();
    node.accept(&took, &own_bytes);
    assert_eq!(node.verify(&carried_bytes, std::slice::from_ref(&carried_sig), &check(Some("0.1.0"))).unwrap().manifest_seq, 16);
    node.verify(&own_bytes, std::slice::from_ref(&own_sig), &check(Some("0.1.0"))).unwrap();
    // Re-signed under the copy's seq instead, it would be refused.
    let mut same_seq = carried.clone();
    same_seq.manifest_seq = 15;
    let (same_bytes, same_sig) = signed(&same_seq, &key);
    assert!(matches!(node.verify(&same_bytes, &[same_sig], &check(Some("0.1.0"))), Err(Error::StaleSeq { got: 15, highest: 15 })));
    // And once it took the carried copy, a later carried copy (the next
    // hub-only release naming it) is taken again.
    node.accept(&carried, &carried_bytes);
    let mut next = carried.clone();
    next.manifest_seq = 18;
    let (next_bytes, next_sig) = signed(&next, &key);
    node.verify(&next_bytes, &[next_sig], &check(Some("0.1.0"))).unwrap();

    // (b) A hub that took the release naming it (seq 17) refuses the
    // carried copy (seq 16) served as the channel's newest.
    let mut hub = TrustState::with_root(test::root());
    let took = hub.verify(&release_bytes, &[release_sig], &check(None)).unwrap();
    hub.accept(&took, &release_bytes);
    assert!(matches!(hub.verify(&carried_bytes, &[carried_sig], &check(None)), Err(Error::StaleSeq { got: 16, highest: 17 })));
}

#[test]
fn another_channel_is_refused() {
    let state = TrustState::with_root(test::root());
    let mut m = manifest("0.2.0", 1);
    m.channel = "beta".into();
    let (bytes, sig) = signed(&m, &test::primary());
    assert_eq!(state.verify(&bytes, &[sig], &check(None)).unwrap_err().code(), "wrong_channel");
}

fn rotated_root(revoke_backup: bool) -> Root {
    let mut root = test::root();
    root.root_version = 2;
    root.keys.retain(|k| k.id == "test-primary");
    root.keys.push(RootKey { id: "rotated".into(), key: test::openssh(&test::rotated()), require_uv: false });
    if revoke_backup {
        root.revoked.push(PublicKey::Ed25519(test::backup().verifying_key().to_bytes()).fingerprint());
    }
    root
}

#[test]
fn a_root_rotates_only_when_signed_by_the_root_before_it_and_revocations_hold() {
    let mut state = TrustState::with_root(test::root());
    let next = rotated_root(true).to_json().into_bytes();
    // Signed by a key the old root does not name: refused.
    let forged = sign_ed25519(&test::rotated(), &next, ROOT_NAMESPACE);
    assert_eq!(state.advance_root(&next, &[forged]).unwrap_err().code(), "unknown_key");
    // Signed for the manifest's namespace instead of the root's: refused.
    let wrong_ns = sign_ed25519(&test::primary(), &next, MANIFEST_NAMESPACE);
    assert!(state.advance_root(&next, &[wrong_ns]).is_err());
    // Signed by the old root's backup key: taken.
    state.advance_root(&next, &[sign_ed25519(&test::backup(), &next, ROOT_NAMESPACE)]).unwrap();
    assert_eq!(state.root.root_version, 2);
    // A release by the new key is taken; by the revoked backup, refused.
    let mut m = manifest("0.4.0", 9);
    m.root_version = 2;
    let (bytes, sig) = signed(&m, &test::rotated());
    state.verify(&bytes, &[sig], &check(None)).unwrap();
    let (bytes, sig) = signed(&m, &test::backup());
    assert_eq!(state.verify(&bytes, &[sig], &check(None)).unwrap_err().code(), "revoked_key");
    // A root that skips a version is refused.
    let mut skip = rotated_root(false);
    skip.root_version = 4;
    let skip = skip.to_json().into_bytes();
    assert!(state.advance_root(&skip, &[sign_ed25519(&test::primary(), &skip, ROOT_NAMESPACE)]).is_err());
}

#[test]
fn a_manifest_of_a_root_not_yet_held_asks_for_it_first() {
    let state = TrustState::with_root(test::root());
    let mut m = manifest("0.4.0", 9);
    m.root_version = 2;
    let (bytes, sig) = signed(&m, &test::primary());
    assert_eq!(state.verify(&bytes, &[sig], &check(None)).unwrap_err().code(), "needs_newer_root");
}

#[test]
fn a_yubikey_root_takes_only_touched_signatures_with_the_pin() {
    let yk = test::primary();
    let root = Root {
        schema: 1,
        root_version: 1,
        threshold: 1,
        keys: vec![RootKey {
            id: "yubikey-primary".into(),
            key: PublicKey::SkEd25519 { key: yk.verifying_key().to_bytes(), application: "ssh:pill-release".into() }.to_openssh(),
            require_uv: true,
        }],
        revoked: vec![],
        test: false,
    };
    let state = TrustState::with_root(root);
    let bytes = manifest("0.2.0", 1).render().into_bytes();
    let good = sign_sk_for_tests(&yk, "ssh:pill-release", FLAG_USER_PRESENT | FLAG_USER_VERIFIED, 42, &bytes, MANIFEST_NAMESPACE);
    state.verify(&bytes, &[good], &check(None)).unwrap();
    let no_pin = sign_sk_for_tests(&yk, "ssh:pill-release", FLAG_USER_PRESENT, 43, &bytes, MANIFEST_NAMESPACE);
    assert_eq!(state.verify(&bytes, &[no_pin], &check(None)).unwrap_err().code(), "bad_signature");
    // A plain key with the same Ed25519 point is not the YubiKey.
    let plain = sign_ed25519(&yk, &bytes, MANIFEST_NAMESPACE);
    assert_eq!(state.verify(&bytes, &[plain], &check(None)).unwrap_err().code(), "unknown_key");
}

/// A signature `ssh-keygen -Y sign` made is read and checked here as well,
/// when the machine has ssh-keygen.
#[test]
fn a_signature_made_by_ssh_keygen_verifies() {
    let Ok(out) = std::process::Command::new("ssh-keygen").arg("-?").output() else { return };
    let _ = out;
    let dir = std::env::temp_dir().join(format!("pill-release-sshkeygen-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let key = dir.join("k");
    let made = std::process::Command::new("ssh-keygen").args(["-q", "-t", "ed25519", "-N", "", "-C", "maintainer", "-f"]).arg(&key).status().unwrap();
    assert!(made.success());
    let file = dir.join("manifest.json");
    std::fs::write(&file, manifest("0.2.0", 1).render()).unwrap();
    let signed = std::process::Command::new("ssh-keygen").args(["-Y", "sign", "-n", MANIFEST_NAMESPACE, "-f"]).arg(&key).arg(&file).output().unwrap();
    assert!(signed.status.success(), "{}", String::from_utf8_lossy(&signed.stderr));
    let public = std::fs::read_to_string(dir.join("k.pub")).unwrap();
    let root = Root {
        schema: 1,
        root_version: 1,
        threshold: 1,
        keys: vec![RootKey { id: "maintainer".into(), key: PublicKey::parse_openssh(&public).unwrap().to_openssh(), require_uv: false }],
        revoked: vec![],
        test: false,
    };
    let sig = std::fs::read_to_string(dir.join("manifest.json.sig")).unwrap();
    TrustState::with_root(root).verify(&std::fs::read(&file).unwrap(), &[sig], &check(None)).unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

/// A stand-in for a YubiKey's key, from a seed of this file's own: not one
/// of `keys::test`'s published keys, which a shipped build never keeps in a
/// saved root under a real pin.
fn yubikey(label: &str) -> ed25519_dalek::SigningKey {
    ed25519_dalek::SigningKey::from_bytes(&Sha256::digest(format!("pill-release trust tests, a YubiKey stand-in: {label}").as_bytes()).into())
}

fn sk(key: &ed25519_dalek::SigningKey) -> String {
    PublicKey::SkEd25519 { key: key.verifying_key().to_bytes(), application: "ssh:pill-release".into() }.to_openssh()
}

/// A root of YubiKey-shaped keys, as a real `keys/root.json` would be: not
/// the test keys.
fn real_root(version: u64) -> Root {
    Root {
        schema: 1,
        root_version: version,
        threshold: 1,
        keys: vec![
            RootKey { id: "yubikey-primary".into(), key: sk(&yubikey("primary")), require_uv: true },
            RootKey { id: "yubikey-backup".into(), key: sk(&yubikey("backup")), require_uv: true },
        ],
        revoked: vec![],
        test: false,
    }
}

/// What a hub or node under test is seeded with (`keys::test::fixture_root`,
/// in a test build alone): the published test keys, not marked `test`, at
/// `version`.
fn fixture_like(version: u64) -> Root {
    let mut root = test::root();
    root.root_version = version;
    root.test = false;
    root
}

#[test]
fn a_saved_root_naming_a_published_test_key_is_dropped_under_a_real_pin_by_a_shipped_build() {
    // The test keys plainly (a fixture root left behind), or as YubiKeys'.
    let mut yubikey_shaped = real_root(2);
    yubikey_shaped.keys[1].key = sk(&test::backup());
    for stray in [fixture_like(2), yubikey_shaped] {
        assert!(test::names_a_published_key(&stray));
        let mut state = TrustState::with_root(stray.clone());
        state.seen.insert("stable".into(), pill_release::trust::Seen { seq: 9, sha256: "cd".repeat(32), version: "0.9.0".into() });
        let (dir, path) = saved("stray-fixture", &state);
        let pinned = real_root(1);
        let back = TrustState::load_with(&path, &pinned).unwrap();
        if pill_release::keys::TEST_FIXTURES {
            // A test build (the `test-fixtures` feature on, as the hub's and
            // node's tests have it): kept, as `seed_trust` needs.
            assert_eq!(back.root, stray);
        } else {
            assert_eq!(back.root, pinned, "a shipped build drops it for the pinned root");
            assert!(back.seen.is_empty(), "and forgets what it took under it: {:?}", back.seen);
            let (bytes, sig) = signed(&manifest("0.9.1", 10), &test::primary());
            assert_eq!(back.verify(&bytes, &[sig], &check(None)).unwrap_err().code(), "unknown_key");
        }
        // Under a test pin the test keys are trusted anyway: the other rules
        // hold (a newer, unmarked root is kept).
        assert_eq!(TrustState::load_with(&path, &test::root()).unwrap().root, stray);
        let _ = std::fs::remove_dir_all(dir);
    }
    // The real root names none; this file's stand-ins none.
    if !pill_release::keys::ROOT_FROM_ENV {
        assert!(!test::names_a_published_key(&pill_release::keys::pinned_root()));
    }
    assert!(!test::names_a_published_key(&real_root(1)));
}

fn fingerprint(key: &ed25519_dalek::SigningKey) -> String {
    PublicKey::Ed25519(key.verifying_key().to_bytes()).fingerprint()
}

/// A trust file as an older build left it.
fn saved(dir_name: &str, state: &TrustState) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("pill-release-{dir_name}-{}", std::process::id()));
    let path = dir.join("release-trust.json");
    state.save(&path).unwrap();
    (dir, path)
}

#[test]
fn a_saved_test_root_gives_way_to_a_real_pinned_root_and_forgets_its_test_releases() {
    let mut state = TrustState::with_root(test::root());
    let (bytes, sig) = signed(&manifest("0.3.0", 7), &test::primary());
    let m = state.verify(&bytes, &[sig], &check(None)).unwrap();
    state.accept(&m, &bytes);
    let (dir, path) = saved("test-to-real", &state);
    let pinned = real_root(1);
    let back = TrustState::load_with(&path, &pinned).unwrap();
    assert_eq!(back.root, pinned);
    assert!(back.seen.is_empty(), "the test releases' floors are forgotten: {:?}", back.seen);
    // A release signed by a test key is no longer taken.
    let (bytes, sig) = signed(&manifest("0.4.0", 8), &test::primary());
    assert_eq!(back.verify(&bytes, &[sig], &check(None)).unwrap_err().code(), "unknown_key");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_saved_root_older_than_the_pinned_one_gives_way_and_keeps_its_floors() {
    let mut state = TrustState::with_root(real_root(1));
    state.seen.insert("stable".into(), pill_release::trust::Seen { seq: 12, sha256: "ab".repeat(32), version: "0.5.0".into() });
    let (dir, path) = saved("v1-to-v2", &state);
    let mut pinned = real_root(2);
    pinned.keys.push(RootKey { id: "rotated".into(), key: test::openssh(&test::rotated()), require_uv: false });
    let back = TrustState::load_with(&path, &pinned).unwrap();
    assert_eq!(back.root, pinned);
    assert_eq!(back.seen, state.seen, "the replay floors outlive a root rotation");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_saved_root_newer_than_the_pinned_one_is_kept() {
    let (dir, path) = saved("v3-kept", &TrustState::with_root(real_root(3)));
    let back = TrustState::load_with(&path, &real_root(2)).unwrap();
    assert_eq!(back.root.root_version, 3);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn another_root_at_the_pinned_version_gives_way() {
    let mut other = real_root(1);
    other.keys.push(RootKey { id: "stranger".into(), key: test::openssh(&test::stranger()), require_uv: false });
    let (dir, path) = saved("same-version", &TrustState::with_root(other));
    let back = TrustState::load_with(&path, &real_root(1)).unwrap();
    assert_eq!(back.root, real_root(1));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_real_saved_root_is_never_swapped_for_the_test_keys() {
    let (dir, path) = saved("real-kept", &TrustState::with_root(real_root(1)));
    let back = TrustState::load_with(&path, &test::root()).unwrap();
    assert_eq!(back.root, real_root(1));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn what_the_pinned_root_revokes_is_revoked_in_a_saved_root_too() {
    // The saved root, at the pinned version and newer, does not revoke the
    // backup; the pinned one does.
    let mut pinned = test::root();
    pinned.revoked.push(fingerprint(&test::backup()));
    for version in [1, 2] {
        let mut held = test::root();
        held.root_version = version;
        held.revoked.push("SHA256:kept-from-before".into());
        let (dir, path) = saved(&format!("revoked-{version}"), &TrustState::with_root(held));
        let back = TrustState::load_with(&path, &pinned).unwrap();
        assert_eq!(back.root.root_version, version);
        assert!(back.root.revoked.contains(&fingerprint(&test::backup())), "{:?}", back.root.revoked);
        assert!(back.root.revoked.contains(&"SHA256:kept-from-before".to_owned()));
        let mut m = manifest("0.2.0", 1);
        m.root_version = version;
        let (bytes, sig) = signed(&m, &test::backup());
        assert_eq!(back.verify(&bytes, &[sig], &check(None)).unwrap_err().code(), "revoked_key");
        let (bytes, sig) = signed(&m, &test::primary());
        back.verify(&bytes, &[sig], &check(None)).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn a_saved_root_that_would_not_parse_as_root_json_is_refused() {
    for (what, edit) in [
        ("threshold 0", Box::new(|r: &mut Root| r.threshold = 0) as Box<dyn Fn(&mut Root)>),
        ("threshold above the keys", Box::new(|r: &mut Root| r.threshold = 3)),
        ("no keys", Box::new(|r: &mut Root| r.keys.clear())),
        ("an unreadable key", Box::new(|r: &mut Root| r.keys[0].key = "ssh-ed25519 AAAA".into())),
        ("another schema", Box::new(|r: &mut Root| r.schema = 9)),
    ] {
        let mut bad = real_root(5);
        edit(&mut bad);
        let (dir, path) = saved("invalid", &TrustState::with_root(bad));
        let pinned = real_root(1);
        let back = TrustState::load_with(&path, &pinned).unwrap();
        assert_eq!(back.root, pinned, "{what}: the saved root is refused for the pinned one");
        let _ = std::fs::remove_dir_all(dir);
    }
    // A threshold of 0 would otherwise take a manifest with no signature.
    let mut open = test::root();
    open.threshold = 0;
    assert!(open.validate().is_err());
    let back = TrustState::with_root(open).reconcile(&test::root());
    let bytes = manifest("0.2.0", 1).render().into_bytes();
    assert!(back.verify(&bytes, &[], &check(None)).is_err());
}

#[test]
fn a_trust_file_written_by_hand_with_threshold_0_is_refused() {
    let dir = std::env::temp_dir().join(format!("pill-release-hand-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("release-trust.json");
    let mut root = serde_json::to_value(test::root()).unwrap();
    root["threshold"] = 0.into();
    std::fs::write(&path, serde_json::to_vec(&serde_json::json!({ "root": root, "seen": {} })).unwrap()).unwrap();
    let back = TrustState::load_with(&path, &test::root()).unwrap();
    assert_eq!(back.root.threshold, 1);
    let bytes = manifest("0.2.0", 1).render().into_bytes();
    assert_eq!(back.verify(&bytes, &[], &check(None)).unwrap_err().code(), "bad_signature");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn no_trust_file_is_the_pinned_root() {
    let path = std::env::temp_dir().join(format!("pill-release-none-{}/release-trust.json", std::process::id()));
    assert_eq!(TrustState::load_with(&path, &real_root(4)).unwrap().root, real_root(4));
    assert_eq!(TrustState::load(&path).unwrap().root, pill_release::keys::pinned_root());
}

/// L-6: a file is checked against its size by the bytes hashed, and written
/// through a temporary nobody could have put a file or a link at first.
#[test]
fn a_file_is_checked_and_written_whole() {
    let dir = std::env::temp_dir().join(format!("pill-release-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let artifact = manifest("0.2.0", 1).artifacts.remove(0);
    let path = dir.join("release.json");
    // What the temporary was once named, a link to someone's file.
    let theirs = dir.join("theirs");
    std::fs::write(&theirs, "theirs").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&theirs, path.with_extension(format!("tmp.{}", std::process::id()))).unwrap();
    write_atomic(&path, BODY).unwrap();
    verify_file(&path, &artifact).unwrap();
    assert_eq!(std::fs::read(&theirs).unwrap(), b"theirs");
    write_atomic(&path, &BODY[1..]).unwrap();
    assert!(matches!(verify_file(&path, &artifact), Err(Error::SizeMismatch { got, .. }) if got == BODY.len() as u64 - 1));
    let mut other = BODY.to_vec();
    other[0] ^= 1;
    write_atomic(&path, &other).unwrap();
    assert!(matches!(verify_file(&path, &artifact), Err(Error::HashMismatch { .. })));
    // One that cannot take its place leaves nothing beside it.
    std::fs::create_dir(dir.join("folder")).unwrap();
    assert!(write_atomic(&dir.join("folder"), BODY).is_err());
    let left: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).filter(|name| name.contains("tmp.") && !name.ends_with(&std::process::id().to_string())).collect();
    assert!(left.is_empty(), "{left:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
