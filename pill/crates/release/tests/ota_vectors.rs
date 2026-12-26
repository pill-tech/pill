//! The mobile apps' in-app update checks, by one file of vectors for the
//! three programs that make them: `pill/mobile/test-vectors/ota-verify-vectors.json`,
//! read by this test, by Swift (`PillCoreTests`) and by Kotlin
//! (`OtaVerifierTest`). What one refuses, all do.
//!
//! Every manifest is really signed, by the test keys (`keys::test`) and by
//! deterministic signatures, so the file is the same bytes on every run. This
//! test makes it, checks each vector as a hub or a node would
//! ([`TrustState::verify`], and the native floor, which only an app reads),
//! and fails when the file kept is another. To write it again:
//!
//! ```text
//! PILL_WRITE_OTA_VECTORS=1 cargo test -p pill-release --test ota_vectors
//! ```

use std::collections::BTreeMap;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use pill_release::keys::{test, REDPILL_CHANNEL, STABLE_CHANNEL};
use pill_release::manifest::{web_ui_name, Artifact, Manifest, ProtocolRange, WEB_UI_KIND};
use pill_release::root::{Root, RootKey};
use pill_release::sshsig::{sign_ed25519, sign_sk_for_tests, PublicKey, SshSig};
use pill_release::trust::{Check, TrustState};
use pill_release::webauthn::{authenticator_data_for_tests, challenge_text, client_data_for_tests, sign_parts_for_tests, sign_webauthn_for_tests};
use pill_release::{split_signatures, Version, MANIFEST_NAMESPACE, ROOT_NAMESPACE};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../mobile/test-vectors/ota-verify-vectors.json");
const NOW: u64 = 1_800_000_000;
const SEQ: u64 = 42;
/// The app every vector is checked in.
const NATIVE: &str = "1.0.1";
const APPLICATION: &str = "ssh:";
const RP: &str = "release-sign.pill.dev";
const UP: u8 = 0x01;
const UV: u8 = 0x04;

/// What `expected_reason` may say: [`pill_release::Error::code`]'s words, `ok`,
/// and `native_too_old`, which only an app says.
const REASONS: [(&str, &str); 10] = [
    ("ok", "taken"),
    ("bad_signature", "no `threshold` of good signatures over these exact bytes, under the namespace `pill-release`, with the touch (and the PIN, where the root's key has require_uv)"),
    ("unknown_key", "signed by a key the root does not name (an sk key is its application too, a WebAuthn key its rp_id)"),
    ("revoked_key", "signed by a key whose fingerprint the root's `revoked` lists"),
    ("malformed", "a signature or a manifest that does not read"),
    ("wrong_channel", "good, but of another channel than the app's"),
    ("expired", "good, but `now` is at or past its expires_at"),
    ("needs_newer_root", "good, but its root_version is above the root's"),
    ("stale_seq", "good, but its manifest_seq is below seen_seq, or the same with another SHA-256 than seen_sha256"),
    ("native_too_old", "good, but its min_native_version is above native_version (major.minor.patch alone): left alone without an error"),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct File {
    schema: u32,
    about: String,
    namespace: String,
    reasons: BTreeMap<String, String>,
    vectors: Vec<Vector>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Vector {
    name: String,
    root: Root,
    /// The manifest's exact bytes.
    manifest_b64: String,
    /// The `.sig` file's text.
    sig: String,
    now: u64,
    channel: String,
    native_version: String,
    /// The highest seq taken before, and that manifest's SHA-256; 0 and
    /// empty when none was.
    seen_seq: u64,
    seen_sha256: String,
    expected_ok: bool,
    expected_reason: String,
}

fn manifest(channel: &str) -> Manifest {
    let version = if channel == REDPILL_CHANNEL { "1.0.2-redpill.3" } else { "1.0.2" };
    let name = web_ui_name(version);
    Manifest {
        schema: 1,
        channel: channel.into(),
        version: version.into(),
        manifest_seq: SEQ,
        published_at: NOW - 3_600,
        expires_at: NOW + 30 * 86_400,
        root_version: 1,
        commit: "0123456789abcdef0123456789abcdef01234567".into(),
        protocol_range: ProtocolRange { min: 1, max: 1 },
        min_node_version: "0.1.0".into(),
        min_native_version: None,
        schema_version: 0,
        notes: "Line \"one\"\nline two — ünïcode".into(),
        interrupts_threads: Some(false),
        node_version: String::new(),
        artifacts: vec![Artifact {
            url: format!("https://releases.pill.dev/v{version}/{name}"),
            name,
            os: "any".into(),
            arch: "any".into(),
            kind: WEB_UI_KIND.into(),
            sha256: sha256(b"the web ui"),
            size: 10,
            mirrors: vec![],
        }],
    }
}

fn root(keys: Vec<(&str, String, bool)>) -> Root {
    let keys = keys.into_iter().map(|(id, key, require_uv)| RootKey { id: id.into(), key, require_uv }).collect();
    Root { schema: 1, root_version: 1, threshold: 1, keys, revoked: vec![], test: true }
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// A vector of a verifier that has seen nothing yet.
fn vector(name: &str, reason: &str, root: &Root, channel: &str, bytes: &[u8], sig: String) -> Vector {
    Vector {
        name: name.into(),
        root: root.clone(),
        manifest_b64: STANDARD.encode(bytes),
        sig,
        now: NOW,
        channel: channel.into(),
        native_version: NATIVE.into(),
        seen_seq: 0,
        seen_sha256: String::new(),
        expected_ok: reason == "ok",
        expected_reason: reason.into(),
    }
}

/// An sk signature by the root's own key line, made over another
/// application: the key it names is trusted, what it signed is not this.
fn sk_over_another_application(bytes: &[u8]) -> String {
    let other = "ssh;";
    let made = sign_sk_for_tests(&test::primary(), other, UP | UV, 7, bytes, MANIFEST_NAMESPACE);
    let body: String = made.lines().filter(|l| !l.starts_with("-----")).collect();
    let mut blob = STANDARD.decode(body).unwrap();
    // The application is the last field of the key's own.
    let field = [&(other.len() as u32).to_be_bytes()[..], other.as_bytes()].concat();
    let at: Vec<usize> = (0..=blob.len() - field.len()).filter(|i| blob[*i..].starts_with(&field)).collect();
    assert_eq!(at.len(), 1, "the application is said once");
    blob[at[0] + 4..at[0] + field.len()].copy_from_slice(APPLICATION.as_bytes());
    let text = STANDARD.encode(blob);
    let lines: Vec<&str> = text.as_bytes().chunks(70).map(|l| std::str::from_utf8(l).unwrap()).collect();
    format!("-----BEGIN SSH SIGNATURE-----\n{}\n-----END SSH SIGNATURE-----\n", lines.join("\n"))
}

fn ed25519_vectors(out: &mut Vec<Vector>) {
    let key = test::redpill_primary();
    let by = root(vec![("redpill-software", test::openssh(&key), false)]);
    let of = |name: &str, reason: &str, bytes: &[u8], sig: String| vector(&format!("ed25519-{name}"), reason, &by, REDPILL_CHANNEL, bytes, sig);
    let sign = |bytes: &[u8]| sign_ed25519(&key, bytes, MANIFEST_NAMESPACE);
    let bytes = manifest(REDPILL_CHANNEL).render().into_bytes();
    let changed = |change: &dyn Fn(&mut Manifest)| {
        let mut m = manifest(REDPILL_CHANNEL);
        change(&mut m);
        m.render().into_bytes()
    };

    out.push(of("valid", "ok", &bytes, sign(&bytes)));
    out.push(of("wrong-namespace", "bad_signature", &bytes, sign_ed25519(&key, &bytes, ROOT_NAMESPACE)));
    // One byte of it: the version's last digit.
    let tampered = String::from_utf8(bytes.clone()).unwrap().replacen("redpill.3", "redpill.4", 1).into_bytes();
    assert_eq!(bytes.iter().zip(&tampered).filter(|(a, b)| a != b).count(), 1);
    out.push(of("tampered-manifest", "bad_signature", &tampered, sign(&bytes)));
    out.push(of("unknown-key", "unknown_key", &bytes, sign_ed25519(&test::stranger(), &bytes, MANIFEST_NAMESPACE)));
    let mut revoked = of("revoked-key", "revoked_key", &bytes, sign(&bytes));
    revoked.root.revoked = vec![PublicKey::parse_openssh(&test::openssh(&key)).unwrap().fingerprint()];
    out.push(revoked);

    // One key's signature, given twice, is one signature.
    let mut two = of("threshold-two-one-key-twice", "bad_signature", &bytes, sign(&bytes).repeat(2));
    two.root.keys.push(RootKey { id: "redpill-second".into(), key: test::openssh(&test::redpill_backup()), require_uv: false });
    two.root.threshold = 2;
    out.push(two.clone());
    two.name = "ed25519-threshold-two-both-keys".into();
    two.sig = sign(&bytes) + &sign_ed25519(&test::redpill_backup(), &bytes, MANIFEST_NAMESPACE);
    (two.expected_ok, two.expected_reason) = (true, "ok".into());
    out.push(two);

    let stable = manifest(STABLE_CHANNEL).render().into_bytes();
    out.push(of("wrong-channel", "wrong_channel", &stable, sign(&stable)));
    let mut expired = of("expired", "expired", &bytes, sign(&bytes));
    expired.now = manifest(REDPILL_CHANNEL).expires_at + 1;
    out.push(expired.clone());
    // Refused at its very second, and good in the one before.
    expired.name = "ed25519-expired-at-expires-at".into();
    expired.now -= 1;
    out.push(expired.clone());
    expired.name = "ed25519-last-second".into();
    expired.now -= 1;
    (expired.expected_ok, expired.expected_reason) = (true, "ok".into());
    out.push(expired);
    let newer = changed(&|m| m.root_version = 2);
    out.push(of("newer-root", "needs_newer_root", &newer, sign(&newer)));

    let mut seen = of("seq-above-seen", "ok", &bytes, sign(&bytes));
    (seen.seen_seq, seen.seen_sha256) = (SEQ - 1, sha256(b"the manifest before"));
    out.push(seen);
    let mut seen = of("seq-rollback", "stale_seq", &bytes, sign(&bytes));
    (seen.seen_seq, seen.seen_sha256) = (SEQ + 1, sha256(b"the manifest after"));
    out.push(seen);
    let mut seen = of("same-seq-same-manifest", "ok", &bytes, sign(&bytes));
    (seen.seen_seq, seen.seen_sha256) = (SEQ, sha256(&bytes));
    out.push(seen);
    let mut seen = of("same-seq-another-manifest", "stale_seq", &bytes, sign(&bytes));
    (seen.seen_seq, seen.seen_sha256) = (SEQ, sha256(b"another manifest under this seq"));
    out.push(seen);

    // By number, never as text: 1.0.10 is above 1.0.9.
    for (name, reason, floor, native) in [
        ("min-native-too-high", "native_too_old", "1.0.2", NATIVE),
        ("min-native-satisfied", "ok", NATIVE, NATIVE),
        ("min-native-too-high-by-number", "native_too_old", "1.0.10", "1.0.9"),
        ("min-native-satisfied-by-number", "ok", "1.0.9", "1.0.10"),
    ] {
        let bytes = changed(&|m| m.min_native_version = Some(floor.into()));
        let mut v = of(name, reason, &bytes, sign(&bytes));
        v.native_version = native.into();
        out.push(v);
    }
}

fn sk_vectors(out: &mut Vec<Vector>) {
    let key = test::primary();
    let line = PublicKey::SkEd25519 { key: key.verifying_key().to_bytes(), application: APPLICATION.into() }.to_openssh();
    let by = |require_uv| root(vec![("yubikey-primary", line.clone(), require_uv)]);
    let bytes = manifest(STABLE_CHANNEL).render().into_bytes();
    let sign = |application: &str, flags: u8, namespace: &str| sign_sk_for_tests(&key, application, flags, 7, &bytes, namespace);
    let mut add = |name: &str, reason: &str, uv: bool, sig: String| out.push(vector(&format!("sk-ed25519-{name}"), reason, &by(uv), STABLE_CHANNEL, &bytes, sig));

    add("valid", "ok", true, sign(APPLICATION, UP | UV, MANIFEST_NAMESPACE));
    add("missing-up", "bad_signature", true, sign(APPLICATION, UV, MANIFEST_NAMESPACE));
    add("missing-uv", "bad_signature", true, sign(APPLICATION, UP, MANIFEST_NAMESPACE));
    add("missing-uv-not-required", "ok", false, sign(APPLICATION, UP, MANIFEST_NAMESPACE));
    add("wrong-namespace", "bad_signature", true, sign(APPLICATION, UP | UV, ROOT_NAMESPACE));
    add("wrong-application", "unknown_key", true, sign("ssh:other", UP | UV, MANIFEST_NAMESPACE));
    add("signed-over-another-application", "bad_signature", true, sk_over_another_application(&bytes));
}

fn webauthn_vectors(out: &mut Vec<Vector>) {
    let key = test::webauthn_primary();
    let by = |require_uv| root(vec![("yubikey-browser", test::webauthn_line(&key, RP), require_uv)]);
    let bytes = manifest(STABLE_CHANNEL).render().into_bytes();
    let sign = |flags: u8, high_s: bool| sign_webauthn_for_tests(&key, RP, flags, &bytes, MANIFEST_NAMESPACE, high_s);
    let mut add = |name: &str, reason: &str, uv: bool, sig: String| out.push(vector(&format!("webauthn-{name}"), reason, &by(uv), STABLE_CHANNEL, &bytes, sig));

    let (low, high) = (sign(UP | UV, false), sign(UP | UV, true));
    assert_ne!(low.signature, high.signature);
    add("valid-low-s", "ok", true, low.to_armored());
    add("valid-high-s", "ok", true, high.to_armored());
    add("missing-up", "bad_signature", true, sign(UV, false).to_armored());
    add("missing-uv", "bad_signature", true, sign(UP, false).to_armored());
    add("missing-uv-not-required", "ok", false, sign(UP, false).to_armored());

    let other = "release-sign.example.com";
    add("wrong-rp-id", "unknown_key", true, sign_webauthn_for_tests(&key, other, UP | UV, &bytes, MANIFEST_NAMESPACE, false).to_armored());
    // The root's rp_id is said, but the YubiKey answered another site's.
    let client = client_data_for_tests("webauthn.get", &challenge_text(MANIFEST_NAMESPACE, &bytes).unwrap(), RP);
    add("wrong-rp-id-hash", "bad_signature", true, sign_parts_for_tests(&key, RP, MANIFEST_NAMESPACE, &authenticator_data_for_tests(other, UP | UV, 7), &client, false).to_armored());

    add("wrong-namespace", "bad_signature", true, sign_webauthn_for_tests(&key, RP, UP | UV, &bytes, ROOT_NAMESPACE, false).to_armored());
    // The namespace is said, but the challenge signed is another's.
    for (name, challenge) in [("wrong-challenge-namespace", challenge_text(ROOT_NAMESPACE, &bytes).unwrap()), ("wrong-challenge-manifest", challenge_text(MANIFEST_NAMESPACE, b"another manifest").unwrap())] {
        let client = client_data_for_tests("webauthn.get", &challenge, RP);
        add(name, "bad_signature", true, sign_parts_for_tests(&key, RP, MANIFEST_NAMESPACE, &authenticator_data_for_tests(RP, UP | UV, 7), &client, false).to_armored());
    }
    // Everything it says is still right: only its bytes are not those signed.
    let mut tampered = sign(UP | UV, false);
    tampered.client_data = String::from_utf8(tampered.client_data).unwrap().replacen("\"crossOrigin\":false", "\"crossOrigin\":false ", 1).into_bytes();
    add("tampered-client-data", "bad_signature", true, tampered.to_armored());
}

fn made() -> File {
    let mut vectors = Vec::new();
    ed25519_vectors(&mut vectors);
    sk_vectors(&mut vectors);
    webauthn_vectors(&mut vectors);
    File {
        schema: 1,
        about: "Signed manifests an in-app web UI update takes or refuses, made by pill/crates/release/tests/ota_vectors.rs with published test keys. Do not edit by hand.".into(),
        namespace: MANIFEST_NAMESPACE.into(),
        reasons: REASONS.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
        vectors,
    }
}

/// What a verifier answers, in `expected_reason`'s words: the check a hub
/// and a node make, then the floor only an app has.
fn answer(v: &Vector) -> String {
    let bytes = STANDARD.decode(&v.manifest_b64).unwrap();
    let mut state = TrustState::with_channel_root(&v.channel, v.root.clone()).unwrap();
    if v.seen_seq > 0 {
        state.seen.insert(v.channel.clone(), pill_release::trust::Seen { seq: v.seen_seq, sha256: v.seen_sha256.clone(), version: "1.0.1".into() });
    }
    let sigs: Vec<String> = split_signatures(&v.sig).into_iter().map(str::to_owned).collect();
    let manifest = match state.verify(&bytes, &sigs, &Check { channel: &v.channel, now: v.now, current: None, allow_downgrade: false }) {
        Ok(manifest) => manifest,
        Err(err) => return err.code().into(),
    };
    let core = |v: &str| {
        let v = Version::parse(v).unwrap();
        (v.major, v.minor, v.patch)
    };
    match &manifest.min_native_version {
        Some(min) if core(&v.native_version) < core(min) => "native_too_old".into(),
        _ => "ok".into(),
    }
}

fn check_all(file: &File) {
    let mut names = std::collections::BTreeSet::new();
    for v in &file.vectors {
        assert!(names.insert(&v.name), "{} twice", v.name);
        assert!(file.reasons.contains_key(&v.expected_reason), "{}: {} is not explained", v.name, v.expected_reason);
        assert_eq!(answer(v), v.expected_reason, "{}", v.name);
        assert_eq!(v.expected_ok, v.expected_reason == "ok", "{}", v.name);
    }
}

#[test]
fn the_vectors_kept_are_the_ones_made_and_every_one_answers_as_it_says() {
    let file = made();
    check_all(&file);
    let text = serde_json::to_string_pretty(&file).unwrap() + "\n";
    if std::env::var_os("PILL_WRITE_OTA_VECTORS").is_some() {
        std::fs::write(FILE, &text).unwrap();
    }
    let kept = std::fs::read_to_string(FILE).unwrap_or_else(|err| panic!("{FILE}: {err}"));
    // As it reads back, so what the apps load is what was checked.
    check_all(&serde_json::from_str(&kept).unwrap());
    assert!(kept == text, "{FILE} is not what this test makes: PILL_WRITE_OTA_VECTORS=1 cargo test -p pill-release --test ota_vectors writes it");
}

/// The sk signature whose key was put back reads as the root's own key, so
/// it is refused for what it signed and nothing before that.
#[test]
fn the_other_applications_signature_names_the_trusted_key() {
    let sig = SshSig::parse_armored(&sk_over_another_application(b"m")).unwrap();
    assert_eq!(sig.key, PublicKey::SkEd25519 { key: test::primary().verifying_key().to_bytes(), application: APPLICATION.into() });
    assert!(sig.verify(b"m", MANIFEST_NAMESPACE, true).unwrap_err().to_string().contains("does not match"));
}
