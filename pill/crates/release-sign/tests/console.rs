//! The console as a browser uses it: a security key made here (a P-256 test
//! key and the bytes a YubiKey and Safari would answer), stand-ins for `gh`,
//! `curl` and `aws`, and the real `pill-release`.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use axum::body::{to_bytes, Body};
use axum::http::{HeaderMap, Request, StatusCode};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use p256::ecdsa::SigningKey;
use pill_release::keys::test;
use pill_release::root::{Root, RootKey};
use pill_release::trust::{Check, TrustState};
use pill_release::webauthn::{authenticator_data_for_tests, client_data_for_tests, sign_parts_for_tests, WebAuthnKey};
use pill_release_sign::{check_bind, check_releases_url, router, App, Config, TTL};
use serde_json::{json, Value};
use tower::ServiceExt as _;

const RP: &str = "release-sign.pill.dev";
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const CREDENTIAL: &[u8] = b"credential-of-the-ipad-yubikey";
const UP_UV: u8 = 0x05;

fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// `pill-release`, built as this test is.
fn pill_release() -> &'static str {
    static BIN: OnceLock<String> = OnceLock::new();
    BIN.get_or_init(|| {
        let out = Command::new(env!("CARGO")).args(["build", "--locked", "-q", "-p", "pill-release", "--bin", "pill-release", "--message-format=json"]).current_dir(env!("CARGO_MANIFEST_DIR")).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        said.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).find_map(|v| v["executable"].as_str().map(str::to_owned)).expect("pill-release was built")
    })
}

struct Site {
    dir: PathBuf,
    app: Arc<App>,
}

impl Drop for Site {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn root_with(key: &SigningKey) -> Root {
    let mut line = test::webauthn_line(key, RP);
    line.push_str(&format!(" {}", b64(CREDENTIAL)));
    let plain = RootKey { id: "yubikey-primary".into(), key: test::openssh(&test::primary()), require_uv: false };
    Root { schema: 1, root_version: 1, threshold: 1, keys: vec![plain, RootKey { id: "yubikey-ipad".into(), key: line, require_uv: true }], revoked: vec![], test: false }
}

fn script(path: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A site whose GitHub holds a draft of v1.2.3 with two files. What its
/// stand-ins answer is in files of `<dir>/gh`, for a test to change.
fn site(name: &str) -> Site {
    let dir = std::env::temp_dir().join(format!("pill-release-sign-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for sub in ["gh/dist", "work", "bin", "up"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
    }
    let (gh, d) = (dir.join("gh"), dir.display());
    std::fs::write(gh.join("view"), json!({ "tagName": "v1.2.3", "isDraft": true, "isPrerelease": false, "targetCommitish": COMMIT }).to_string()).unwrap();
    // Of the default branch, and of release/v1.2.3, which there is none of.
    std::fs::write(gh.join("compare"), "ahead\n").unwrap();
    std::fs::write(gh.join("compare-release"), "HTTP 404\n").unwrap();
    std::fs::write(gh.join("releases"), "v1.2.4\nv1.2.3\nv1.2.2\n").unwrap();
    std::fs::write(gh.join("wire.rs"), "pub const WIRE_VERSION: u32 = 1;\npub const WIRE_MIN_VERSION: u32 = 1;\n").unwrap();
    let feed = json!({ "schema": 1, "channel": "stable", "releases": [{ "version": "1.2.3", "released_at": "2026-12-23", "title": "Smoother updates", "summary": "Updates arrive on their own.",
        "highlights": [{ "id": "auto", "title": "Updates on their own", "description": "No more checking by hand." }], "sections": [] }] });
    std::fs::write(gh.join("stable.json"), feed.to_string()).unwrap();
    for file in ["pill-v1.2.3-linux-x86_64.tar.gz", "Pill-v1.2.3-macos-universal.dmg"] {
        std::fs::write(gh.join("dist").join(file), file).unwrap();
    }
    assert!(Command::new(pill_release()).args(["sums", "--dist"]).arg(gh.join("dist")).status().unwrap().success());
    script(
        &dir.join("bin/gh"),
        &format!(
            r#"#!/bin/sh
echo "$*" >>'{d}/calls'
compared() {{ case "$(cat "$1")" in HTTP*) echo "gh: $(cat "$1")" >&2; exit 1 ;; *) cat "$1" ;; esac; }}
case "$1 $2" in
  "release view") cat '{d}/gh/view' ;;
  "release download") cp '{d}/gh/dist/'* "$7" ;;
  "release upload") cp "$4" "$5" '{d}/up/' ;;
  "release edit") while [ -e '{d}/gh/edit-waits' ]; do sleep 0.05; done; [ ! -e '{d}/gh/edit-fails' ] || {{ echo "HTTP 500" >&2; exit 1; }} ;;
  "attestation verify") [ ! -e '{d}/gh/unattested' ] || {{ echo "no attestation" >&2; exit 1; }} ;;
  "api repos/pill-tech/pill") echo main ;;
  "api repos/pill-tech/pill/commits/tags/v1.2.3")
    if [ -e '{d}/gh/tag' ]; then cat '{d}/gh/tag'; else echo "gh: No commit found (HTTP 422)" >&2; exit 1; fi ;;
  "api repos/pill-tech/pill/compare/{COMMIT}...refs%2Fheads%2Fmain") compared '{d}/gh/compare' ;;
  "api repos/pill-tech/pill/compare/{COMMIT}...refs%2Fheads%2Frelease%2Fv1.2.3") compared '{d}/gh/compare-release' ;;
  "api --paginate") cat '{d}/gh/releases' ;;
  "api -H") case "$4" in
    *"/contents/pill/changelog/stable.json?ref={COMMIT}") cat '{d}/gh/stable.json' ;;
    *"/contents/pill/crates/proto/src/wire.rs?ref={COMMIT}") cat '{d}/gh/wire.rs' ;;
    *) echo "unexpected: $*" >&2; exit 9 ;;
  esac ;;
  *) echo "unexpected: $*" >&2; exit 9 ;;
esac
"#
        ),
    );
    // curl's -o is its 8th argument, the address its last.
    script(&dir.join("bin/curl"), &format!("#!/bin/sh\nfor url; do :; done\nf='{d}/gh/'\"$(basename \"$url\" | sed 's/stable/live/')\"\nif [ -e \"$f\" ]; then cp \"$f\" \"$8\"; printf 200; else printf 404; fi\n"));
    script(&dir.join("bin/aws"), &format!("#!/bin/sh\necho \"aws $*\" >>'{d}/calls'\n"));
    // pill-release finds gh and aws as it does on a server: on PATH.
    script(&dir.join("bin/pill-release"), &format!("#!/bin/sh\nPATH='{d}/bin':\"$PATH\" exec '{}' \"$@\"\n", pill_release()));
    let root = root_with(&test::webauthn_primary());
    std::fs::write(dir.join("root.json"), root.to_json()).unwrap();
    let config = Config {
        rp_id: RP.into(),
        repo: "pill-tech/pill".into(),
        root,
        root_file: Some(dir.join("root.json")),
        releases_url: "https://releases.example".into(),
        work: dir.join("work"),
        gh: dir.join("bin/gh"),
        curl: dir.join("bin/curl"),
        pill_release: dir.join("bin/pill-release"),
        can_publish: true,
    };
    Site { app: App::new(config), dir }
}

impl Site {
    async fn send(&self, request: Request<Body>) -> (StatusCode, HeaderMap, String) {
        let answer = router(self.app.clone()).oneshot(request).await.unwrap();
        let (parts, body) = answer.into_parts();
        (parts.status, parts.headers, String::from_utf8(to_bytes(body, 1 << 20).await.unwrap().to_vec()).unwrap())
    }

    async fn get(&self, path: &str) -> (StatusCode, HeaderMap, String) {
        self.send(Request::get(path).header("host", RP).body(Body::empty()).unwrap()).await
    }

    /// A POST as this site's own page sends it.
    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        let request = Request::post(path).header("host", RP).header("origin", format!("https://{RP}")).header("sec-fetch-site", "same-origin").header("content-type", "application/json");
        let (status, _, text) = self.send(request.body(Body::from(body.to_string())).unwrap()).await;
        (status, serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }

    async fn release(&self, what: &str, body: Value) -> (StatusCode, Value) {
        self.post(&format!("/api/release/1.2.3/{what}"), body).await
    }

    /// A release's checks, to their end.
    async fn prepare(&self, manifest: Value) -> Value {
        let (status, said) = self.release("prepare", json!({ "manifest": manifest })).await;
        assert_eq!((status, &said["stage"]), (StatusCode::OK, &json!("checking")), "{said}");
        self.wait(&said["session"], "checking").await
    }

    async fn wait(&self, session: &Value, over: &str) -> Value {
        for _ in 0..600 {
            let (status, said) = self.release("prepare", json!({ "session": session })).await;
            assert_eq!(status, StatusCode::OK, "{said}");
            if said["stage"] != over {
                return said;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("still {over}");
    }

    fn calls(&self) -> String {
        std::fs::read_to_string(self.dir.join("calls")).unwrap_or_default()
    }

    /// A release checked and signed: its session, ready to publish.
    async fn signed(&self, key: &SigningKey) -> Value {
        let mut said = self.prepare(json!({})).await;
        let session = said["session"].clone();
        for what in ["sign-manifest", "sign-whats-new"] {
            said = self.release(what, json!({ "session": session, "assertion": tap(key, UP_UV, &said["ask"]["challenge"]) })).await.1;
        }
        assert_eq!(said["stage"], "signed", "{said}");
        session
    }

    fn works(&self) -> usize {
        std::fs::read_dir(self.dir.join("work")).unwrap().count()
    }
}

/// What a browser answers `challenge` with.
fn tap(key: &SigningKey, flags: u8, challenge: &Value) -> Value {
    let client = client_data_for_tests("webauthn.get", challenge.as_str().unwrap(), RP);
    let sig = sign_parts_for_tests(key, RP, "x", &authenticator_data_for_tests(RP, flags, 9), &client, true);
    json!({ "credential_id": b64(CREDENTIAL), "authenticator_data": b64(&sig.authenticator_data), "client_data": b64(&client), "signature": b64(&sig.signature) })
}

#[tokio::test]
async fn only_this_sites_own_pages_are_answered() {
    let site = site("guard");
    for (path, status) in [("/", 200), ("/enroll", 200), ("/r/1.2.3", 200), ("/static/app.js", 200), ("/static/app.css", 200), ("/healthz", 200), ("/nope", 404), ("/r/1.2.3-redpill.1", 404), ("/r/..%2f..", 404), ("/r/%3Cscript%3E", 404), ("/api/enroll/begin", 405)] {
        let (got, headers, body) = site.get(path).await;
        assert_eq!(got, status, "{path}: {body}");
        // On every answer, a refusal too.
        let csp = headers["content-security-policy"].to_str().unwrap();
        assert!(csp.starts_with("default-src 'none'; script-src 'self'; style-src 'self';") && csp.contains("frame-ancestors 'none'") && !csp.contains("unsafe"), "{csp}");
        for (name, value) in [("x-frame-options", "DENY"), ("x-content-type-options", "nosniff"), ("referrer-policy", "no-referrer"), ("cache-control", "no-store")] {
            assert_eq!(headers[name], value, "{path}");
        }
        assert!(!body.contains("<script>") && !body.contains("style="), "{path}");
    }
    let (status, headers, _) = site.get("/r?version=v1.2.3").await;
    assert_eq!((status, headers["location"].to_str().unwrap()), (StatusCode::SEE_OTHER, "/r/1.2.3"));

    let get = |path: &str, host: &str| Request::get(path).header("host", host).body(Body::empty()).unwrap();
    for (path, host, status) in [("/", "evil.example", 403), ("/", "127.0.0.1:7440", 403), ("/healthz", "127.0.0.1:7440", 200), ("/healthz", "10.0.0.1:7440", 403), ("/", "release-sign.pill.dev:443", 200), ("/", "release-sign.pill.dev:7440", 403), ("/", "release-sign.pill.dev.evil.example", 403)] {
        assert_eq!(site.send(get(path, host)).await.0, status, "{host}{path}");
    }
    assert_eq!(site.send(Request::get("/").body(Body::empty()).unwrap()).await.0, 403, "no Host");
    assert_eq!(site.send(Request::get("/").header("host", RP).header("host", "evil.example").body(Body::empty()).unwrap()).await.0, 403, "two Hosts");

    let own = format!("https://{RP}");
    let post = |origin: Option<&str>, fetch: Option<&str>, kind: &str| {
        let mut request = Request::post("/api/enroll/begin").header("host", RP).header("content-type", kind);
        for (name, value) in [("origin", origin), ("sec-fetch-site", fetch)] {
            if let Some(value) = value {
                request = request.header(name, value);
            }
        }
        request.body(Body::from("{}")).unwrap()
    };
    let (own, same, json) = (Some(own.as_str()), Some("same-origin"), "application/json");
    assert_eq!(site.send(post(own, same, json)).await.0, 200);
    for (origin, fetch, kind, status) in [
        (None, same, json, 403),
        (Some("null"), same, json, 403),
        (Some("https://evil.example"), same, json, 403),
        (Some("http://release-sign.pill.dev"), same, json, 403),
        (Some("https://release-sign.pill.dev:8443"), same, json, 403),
        (own, None, json, 403),
        (own, Some("same-site"), json, 403),
        (own, Some("cross-site"), json, 403),
        (own, Some("none"), json, 403),
        (own, same, "text/plain", 415),
    ] {
        assert_eq!(site.send(post(origin, fetch, kind)).await.0, status, "{origin:?} {fetch:?} {kind}");
    }
}

#[test]
fn it_listens_on_this_machine_alone() {
    for good in ["127.0.0.1:7440", "127.8.8.8:1", "[::1]:7440"] {
        check_bind(good.parse().unwrap()).unwrap();
    }
    for bad in ["0.0.0.0:7440", "[::]:7440", "100.64.0.1:7440", "192.168.1.2:7440", "[::ffff:10.0.0.1]:7440"] {
        assert!(check_bind(bad.parse().unwrap()).is_err(), "{bad}");
        let out = Command::new(env!("CARGO_BIN_EXE_pill-release-sign")).args(["--bind", bad]).output().unwrap();
        assert!(!out.status.success() && String::from_utf8_lossy(&out.stderr).contains("not a loopback address"), "{bad}: {out:?}");
    }
    for good in ["https://releases.pill.dev", "https://mirror.example:8443/pill", "http://127.0.0.1:9", "http://[::1]:9/x", "http://localhost"] {
        check_releases_url(good).unwrap();
    }
    for bad in ["", "releases.pill.dev", "http://releases.pill.dev", "file:///x", "HTTPS://x", "https://", "https:///x", "https://a b", "https://a@b", "http://127.0.0.1.example", "http://localhost@example.com", "http://localhost.example:80", "http://127.0.0.1:80@x", "-o/x"] {
        assert!(check_releases_url(bad).is_err(), "{bad:?}");
    }
    for bad in [["--releases-url", "http://releases.pill.dev"], ["--bind", "localhost:7440"], ["--rp-id", "https://x"], ["--repo", "a/b/c"], ["--repo", "-a/b"], ["--key", "x"]] {
        assert!(!Command::new(env!("CARGO_BIN_EXE_pill-release-sign")).args(bad).output().unwrap().status.success(), "{bad:?}");
    }
}

// --------------------------------------------------------------- enrollment

/// A new credential's `authenticatorData`: its flags, its id, its key.
fn new_auth(key: &SigningKey, flags: u8, id: &[u8]) -> Vec<u8> {
    let point = key.verifying_key().to_encoded_point(false);
    let mut auth = authenticator_data_for_tests(RP, flags, 0);
    auth.extend_from_slice(&[0; 16]);
    auth.extend_from_slice(&(id.len() as u16).to_be_bytes());
    auth.extend_from_slice(id);
    // {1: 2, 3: -7, -1: 1, -2: x, -3: y}
    auth.extend_from_slice(&[0xa5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21, 0x58, 0x20]);
    auth.extend_from_slice(point.x().unwrap());
    auth.extend_from_slice(&[0x22, 0x58, 0x20]);
    auth.extend_from_slice(point.y().unwrap());
    auth
}

/// `{"fmt": "none", "attStmt": {}, "authData": …}`.
fn attestation(auth: &[u8]) -> Vec<u8> {
    let mut out = b"\xa3\x63fmt\x64none\x67attStmt\xa0\x68authData\x59".to_vec();
    out.extend_from_slice(&(auth.len() as u16).to_be_bytes());
    out.extend_from_slice(auth);
    out
}

async fn begin(site: &Site) -> Value {
    let (status, said) = site.post("/api/enroll/begin", json!({})).await;
    assert_eq!(status, 200, "{said}");
    said
}

fn answer(begun: &Value, id: &str, object: &[u8]) -> Value {
    let client = client_data_for_tests("webauthn.create", begun["challenge"].as_str().unwrap(), RP);
    json!({ "session": begun["session"], "id": id, "attestation_object": b64(object), "client_data": b64(&client) })
}

#[tokio::test]
async fn a_yubikey_is_read_tried_and_shown_and_each_step_is_used_once() {
    let site = site("enroll");
    let key = test::webauthn_stranger();
    let object = attestation(&new_auth(&key, UP_UV | 0x40, b"new-credential"));
    let begun = begin(&site).await;
    assert_eq!(begun["known"], json!([b64(CREDENTIAL)]), "the keys there are, not to be registered again");
    let body = answer(&begun, "yubikey-web", &object);
    let (status, trial) = site.post("/api/enroll/finish", body.clone()).await;
    assert_eq!(status, 200, "{trial}");
    assert_eq!(trial["ask"]["credentials"], json!([b64(b"new-credential")]));
    assert_eq!(site.post("/api/enroll/finish", body).await.0, StatusCode::GONE, "answered twice");

    let mut assertion = tap(&key, UP_UV, &trial["ask"]["challenge"]);
    assertion["credential_id"] = json!(b64(b"new-credential"));
    let body = json!({ "session": trial["session"], "assertion": assertion });
    let (status, done) = site.post("/api/enroll/selftest-finish", body.clone()).await;
    assert_eq!(status, 200, "{done}");
    let entry: RootKey = serde_json::from_value(done["key"].clone()).unwrap();
    assert_eq!((entry.id.as_str(), entry.require_uv), ("yubikey-web", true));
    assert_eq!(entry.key, format!("{} {}", test::webauthn_line(&key, RP), b64(b"new-credential")));
    assert_eq!(done["fingerprint"], WebAuthnKey::parse(&entry.key).unwrap().fingerprint());
    assert_eq!(site.post("/api/enroll/selftest-finish", body).await.0, StatusCode::GONE, "tried twice");
    // Nothing of it is trusted here.
    assert_eq!(site.app.keys().len(), 1);
}

#[tokio::test]
async fn an_enrollment_that_is_not_a_yubikeys_is_refused() {
    let site = site("enroll-bad");
    let key = test::webauthn_stranger();
    let good = new_auth(&key, UP_UV | 0x40, b"new");
    let with = |change: &dyn Fn(&mut Vec<u8>)| {
        let mut auth = good.clone();
        change(&mut auth);
        attestation(&auth)
    };
    let at = good.len();
    let cases: Vec<(&str, Vec<u8>, &str)> = vec![
        ("not touched", attestation(&new_auth(&key, 0x44, b"new")), "not touched"),
        ("no PIN", attestation(&new_auth(&key, 0x41, b"new")), "PIN"),
        ("a synced passkey", attestation(&new_auth(&key, UP_UV | 0x40 | 0x08 | 0x10, b"new")), "passkey"),
        ("one that could sync", attestation(&new_auth(&key, UP_UV | 0x40 | 0x08, b"new")), "passkey"),
        ("one synced that says it could not", attestation(&new_auth(&key, UP_UV | 0x40 | 0x10, b"new")), "passkey"),
        ("no new key", attestation(&authenticator_data_for_tests(RP, UP_UV, 0)), "no new key"),
        ("another site", with(&|a| a[0] ^= 1), "not release-sign.pill.dev's"),
        ("bytes after the key", with(&|a| a.push(0)), "after"),
        ("the key cut short", with(&|a| a.truncate(at - 1)), "cut short"),
        ("RS256", with(&|a| a[at - 77 + 4] = 0x27), "ES256"),
        ("a point off the curve", with(&|a| a[at - 1] ^= 1), "P-256"),
        ("extensions said and not there", attestation(&new_auth(&key, UP_UV | 0xc0, b"new")), "cut short"),
        ("bytes after it all", [attestation(&good), vec![0]].concat(), "after"),
        ("not CBOR", b"\xff".to_vec(), "CBOR"),
        ("nothing", vec![], "CBOR"),
    ];
    for (name, object, why) in cases {
        let (status, said) = site.post("/api/enroll/finish", answer(&begin(&site).await, "k", &object)).await;
        assert!(status == 400 && said["error"].as_str().unwrap().contains(why), "{name}: {status} {said}");
    }
    let object = attestation(&good);
    // Another enrollment's challenge, a name taken, a name that is no word.
    let (one, other) = (begin(&site).await, begin(&site).await);
    let mut crossed = answer(&one, "k", &object);
    crossed["session"] = other["session"].clone();
    assert_eq!(site.post("/api/enroll/finish", crossed).await.0, 400);
    assert_eq!(site.post("/api/enroll/finish", answer(&begin(&site).await, "yubikey-ipad", &object)).await.0, 409);
    assert_eq!(site.post("/api/enroll/finish", answer(&begin(&site).await, "a b", &object)).await.0, 400);

    // A key that is enrolled already, and one whose try is another key's, has
    // no PIN, or signs a release instead.
    let begun = begin(&site).await;
    let old = attestation(&new_auth(&test::webauthn_primary(), UP_UV | 0x40, CREDENTIAL));
    let (_, trial) = site.post("/api/enroll/finish", answer(&begun, "again", &old)).await;
    let body = json!({ "session": trial["session"], "assertion": tap(&test::webauthn_primary(), UP_UV, &trial["ask"]["challenge"]) });
    assert_eq!(site.post("/api/enroll/selftest-finish", body).await.0, 409);
    for (by, flags) in [(test::webauthn_primary(), UP_UV), (key.clone(), 0x01), (key.clone(), UP_UV | 0x08), (key.clone(), UP_UV | 0x10)] {
        let (_, trial) = site.post("/api/enroll/finish", answer(&begin(&site).await, "k", &attestation(&new_auth(&key, UP_UV | 0x40, CREDENTIAL)))).await;
        let body = json!({ "session": trial["session"], "assertion": tap(&by, flags, &trial["ask"]["challenge"]) });
        assert_eq!(site.post("/api/enroll/selftest-finish", body).await.0, 400);
    }
}

// ---------------------------------------------------------------- a release

#[tokio::test]
async fn a_draft_is_checked_signed_with_two_taps_and_published_once() {
    let site = site("release");
    let key = test::webauthn_primary();
    let said = site.prepare(json!({})).await;
    assert_eq!(said["stage"], "sign_manifest", "{said}");
    assert_eq!(said["summary"]["commit"], COMMIT);
    assert_eq!((&said["summary"]["seq"], said["summary"]["files"].as_array().unwrap().len()), (&json!(1), 2));
    assert!(said["summary"]["notes"].as_str().unwrap().contains("Smoother updates"));
    let calls = site.calls();
    assert_eq!(calls.lines().filter(|l| l.starts_with("attestation verify") && l.contains("--signer-workflow pill-tech/pill/.github/workflows/release.yml") && l.ends_with(&format!("--source-digest {COMMIT} --deny-self-hosted-runners"))).count(), 3, "each file and the sums: {calls}");
    // Its folder is this user's alone.
    let dir = std::fs::read_dir(site.dir.join("work")).unwrap().next().unwrap().unwrap().path();
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&dir).unwrap().permissions()) & 0o777, 0o700);

    let session = &said["session"];
    let body = |assertion: Value| json!({ "session": session, "assertion": assertion });
    let ask = said["ask"]["challenge"].clone();
    assert_eq!(said["ask"]["credentials"], json!([b64(CREDENTIAL)]));
    // Out of turn, by another key, with no PIN, for something else, for
    // another session or version: none is taken.
    assert_eq!(site.release("sign-whats-new", body(tap(&key, UP_UV, &ask))).await.0, 409);
    assert_eq!(site.release("publish", json!({ "session": session, "dry_run": false })).await.0, 409);
    assert_eq!(site.release("sign-manifest", body(tap(&test::webauthn_stranger(), UP_UV, &ask))).await.0, 400);
    assert_eq!(site.release("sign-manifest", body(tap(&key, 0x01, &ask))).await.0, 400);
    assert_eq!(site.release("sign-manifest", body(tap(&key, UP_UV, &json!("A".repeat(43))))).await.0, 400);
    assert_eq!(site.release("sign-manifest", json!({ "session": "0".repeat(64), "assertion": tap(&key, UP_UV, &ask) })).await.0, 410);
    assert_eq!(site.post("/api/release/1.2.4/sign-manifest", body(tap(&key, UP_UV, &ask))).await.0, 410);

    let first = body(tap(&key, UP_UV, &ask));
    let (status, said) = site.release("sign-manifest", first.clone()).await;
    assert_eq!((status, &said["stage"], &said["signed_by"]["manifest"]), (StatusCode::OK, &json!("sign_whats_new"), &json!("yubikey-ipad")), "{said}");
    assert_eq!(site.release("sign-manifest", first).await.0, 409, "a signature taken twice");
    let second = said["ask"]["challenge"].clone();
    assert_ne!(second, ask);
    let (status, said) = site.release("sign-whats-new", body(tap(&key, UP_UV, &second))).await;
    assert_eq!((status, &said["stage"]), (StatusCode::OK, &json!("signed")), "{said}");
    assert!(said.get("ask").is_none());

    // A dry run says what publishing would do, does none of it, and may be
    // asked for again.
    for _ in 0..2 {
        let (status, said) = site.release("publish", json!({ "session": session, "dry_run": true })).await;
        let plan = said["dry_run"].as_str().unwrap_or_default();
        assert!(status == 200 && plan.contains("gh release edit v1.2.3") && plan.contains("channels/stable.json"), "{status} {said}");
    }
    assert!(!site.calls().contains("release edit") && !site.calls().contains("aws "));

    let (status, said) = site.release("publish", json!({ "session": session, "dry_run": false })).await;
    assert_eq!((status, &said["stage"]), (StatusCode::OK, &json!("publishing")), "{said}");
    assert_ne!(site.release("publish", json!({ "session": session, "dry_run": false })).await.0, 200, "published twice");
    let said = site.wait(session, "publishing").await;
    assert_eq!(said["stage"], "published", "{said}");
    let calls = site.calls();
    assert_eq!(calls.lines().filter(|l| l.starts_with("release edit")).count(), 1, "{calls}");
    assert!(calls.contains("channels/stable.json.sig"), "{calls}");
    // Asked by `sign`, then again by `publish`: a hosted runner's each time.
    let asked: Vec<&str> = calls.lines().filter(|l| l.starts_with("attestation verify")).collect();
    assert_eq!(asked.len(), 6, "each file and the sums, twice: {calls}");
    assert!(asked.iter().all(|l| l.contains(" --deny-self-hosted-runners")), "{calls}");
    assert_eq!(site.works(), 0, "its folder is gone");
    // What went up is what every install checks.
    let (bytes, sig) = (std::fs::read(site.dir.join("up/manifest.json")).unwrap(), std::fs::read_to_string(site.dir.join("up/manifest.json.sig")).unwrap());
    let state = TrustState::with_channel_root("stable", root_with(&key)).unwrap();
    let manifest = state.verify(&bytes, &[sig], &Check { channel: "stable", now: 0, current: None, allow_downgrade: false }).unwrap();
    assert_eq!((manifest.version.as_str(), manifest.commit.as_str()), ("1.2.3", COMMIT));
}

/// Changes what GitHub says of the draft.
fn set_view(gh: &Path, key: &str, value: Value) {
    let mut view: Value = serde_json::from_slice(&std::fs::read(gh.join("view")).unwrap()).unwrap();
    view[key] = value;
    std::fs::write(gh.join("view"), view.to_string()).unwrap();
}

/// The provenance bundle CI attaches is in no `SHA256SUMS`, and is no
/// stranger: checked against the sums, then every file against it.
#[tokio::test]
async fn a_drafts_provenance_bundle_is_checked_and_published_with_it() {
    let site = site("bundle");
    let key = test::webauthn_primary();
    std::fs::write(site.dir.join("gh/dist/slsa-provenance.sigstore.json"), "{}").unwrap();
    let session = &site.signed(&key).await;
    let bundled = |calls: &str| calls.lines().filter(|l| l.starts_with("attestation verify") && l.contains(&format!("--source-digest {COMMIT} --deny-self-hosted-runners --bundle ")) && l.ends_with("/dist/slsa-provenance.sigstore.json")).count();
    assert_eq!(bundled(&site.calls()), 1, "the sums: {}", site.calls());
    assert_eq!(site.release("publish", json!({ "session": session, "dry_run": false })).await.0, 200);
    assert_eq!(site.wait(session, "publishing").await["stage"], "published");
    let calls = site.calls();
    assert_eq!(bundled(&calls), 4, "and, to publish, the sums again and each file: {calls}");
    for file in ["slsa-provenance.sigstore.json", "SHA256SUMS"] {
        assert!(calls.contains(&format!("/v1.2.3/{file} ")), "{file}: {calls}");
    }
}

#[tokio::test]
async fn a_draft_changed_after_it_was_checked_is_not_published() {
    let other = "f".repeat(40);
    type Change = Box<dyn Fn(&Path)>;
    let view = |key: &'static str, value: Value| -> Change { Box::new(move |gh| set_view(gh, key, value.clone())) };
    let write = |file: &'static str, text: String| -> Change { Box::new(move |gh| std::fs::write(gh.join(file), &text).unwrap()) };
    let cases: Vec<(&str, Change, &str)> = vec![
        ("retargeted", view("targetCommitish", json!(other)), "is now of ffff"),
        ("made-a-prerelease", view("isPrerelease", json!(true)), "prerelease"),
        ("published", view("isDraft", json!(false)), "not a draft"),
        ("renamed", view("tagName", json!("v1.2.4")), "another release"),
        ("tagged-elsewhere", write("tag", format!("{other}\n")), "but v1.2.3 is ffff"),
        ("another-draft", write("releases", "v1.2.3\nv1.2.3\n".into()), "2 releases"),
    ];
    let mut all = Vec::new();
    for (name, change, why) in cases {
        let site = site(&format!("changed-{name}"));
        all.push(async move {
            let session = site.signed(&test::webauthn_primary()).await;
            change(&site.dir.join("gh"));
            // Said by the publication itself; a dry run publishes nothing.
            assert_eq!(site.release("publish", json!({ "session": session, "dry_run": true })).await.0, 200, "{name}");
            assert_eq!(site.release("publish", json!({ "session": session, "dry_run": false })).await.0, 200, "{name}");
            let said = site.wait(&session, "publishing").await;
            let error = said["error"].as_str().unwrap_or_default();
            assert!(said["stage"] == "failed" && error.starts_with("nothing was published") && error.contains(why), "{name}: {said}");
            let calls = site.calls();
            assert!(!calls.contains("release edit") && !calls.contains("release upload") && !calls.contains("aws "), "{name}: {calls}");
            assert_eq!((site.works(), &said["kept"]), (0, &Value::Null), "{name}");
        });
    }
    for one in all {
        one.await;
    }
    // Tagged since, at the commit it was checked at: the same release.
    let site = site("changed-tagged");
    let session = site.signed(&test::webauthn_primary()).await;
    std::fs::write(site.dir.join("gh/tag"), format!("{COMMIT}\n")).unwrap();
    set_view(&site.dir.join("gh"), "targetCommitish", json!("main"));
    site.release("publish", json!({ "session": session, "dry_run": false })).await;
    assert_eq!(site.wait(&session, "publishing").await["stage"], "published");
}

#[tokio::test]
async fn a_release_being_published_is_never_let_go_of_for_its_age() {
    let site = site("age");
    let waits = site.dir.join("gh/edit-waits");
    std::fs::write(&waits, "").unwrap();
    let old = TTL + Duration::from_secs(1);
    let session = site.signed(&test::webauthn_primary()).await;
    let publish = json!({ "session": session, "dry_run": false });
    assert_eq!(site.release("publish", publish.clone()).await.1["stage"], "publishing");
    site.app.age_release_for_tests(old);
    for what in ["publish", "sign-manifest"] {
        let body = if what == "publish" { publish.clone() } else { json!({ "session": session, "assertion": tap(&test::webauthn_primary(), UP_UV, &json!("x")) }) };
        assert_eq!(site.release(what, body).await.0, 409, "{what}");
        assert!(site.app.is_publishing(), "{what}");
    }
    assert_eq!(site.release("prepare", json!({})).await.0, 409, "no other is begun beside it");
    std::fs::remove_file(&waits).unwrap();
    assert_eq!(site.wait(&session, "publishing").await["stage"], "published");
    // Nor is how it ended.
    assert_eq!(site.release("publish", publish).await.0, 409);
    assert_eq!(site.release("prepare", json!({ "session": session })).await.1["stage"], "published");

    // One waiting to be signed is.
    let session = site.signed(&test::webauthn_primary()).await;
    site.app.age_release_for_tests(old);
    assert_eq!(site.release("publish", json!({ "session": session, "dry_run": false })).await.0, 410);
    assert_eq!(site.works(), 0);
}

#[tokio::test]
async fn the_protocol_signed_for_is_the_releases_own() {
    let site = site("protocol");
    // Not what this build speaks, nor any build yet.
    std::fs::write(site.dir.join("gh/wire.rs"), "//! Frames.\npub const WIRE_VERSION: u32 = 907;\npub const WIRE_MIN_VERSION: u32 = 905;\n").unwrap();
    let said = site.prepare(json!({})).await;
    assert_eq!(said["summary"]["protocol_range"], json!({ "min": 905, "max": 907 }), "{said}");
    let work = std::fs::read_dir(site.dir.join("work")).unwrap().next().unwrap().unwrap().path();
    let manifest = pill_release::Manifest::parse(&std::fs::read(work.join("dist/manifest.json")).unwrap()).unwrap();
    assert_eq!((manifest.protocol_range.min, manifest.protocol_range.max), (905, 907));
}

/// Has the stand-in name another default branch.
fn default_branch(gh: &Path, name: &str) {
    let path = gh.join("../bin/gh");
    let text = std::fs::read_to_string(&path).unwrap().replace("echo main ;;", &format!("echo '{name}' ;;"));
    std::fs::write(path, text.replace("refs%2Fheads%2Fmain", &format!("refs%2Fheads%2F{}", name.replace('/', "%2F")))).unwrap();
}

/// What GitHub was asked to compare the commit with.
fn compared(site: &Site) -> Vec<String> {
    let asked = format!("api repos/pill-tech/pill/compare/{COMMIT}...");
    site.calls().lines().filter_map(|l| l.strip_prefix(&asked)).map(str::to_owned).collect()
}

#[tokio::test]
async fn a_draft_is_of_the_default_branch_or_of_its_own_release_branch() {
    let (main, release) = ("refs%2Fheads%2Fmain --jq .status", "refs%2Fheads%2Frelease%2Fv1.2.3 --jq .status");
    for (n, (on_main, on_release, asked)) in [
        ("ahead", "HTTP 503", vec![main]),
        ("identical", "HTTP 503", vec![main]),
        ("diverged", "identical", vec![main, release]),
        ("behind", "identical", vec![main, release]),
        ("diverged", "ahead", vec![main, release]),
        ("behind", "ahead", vec![main, release]),
    ].into_iter().enumerate() {
        let site = site(&format!("line-{n}"));
        std::fs::write(site.dir.join("gh/compare"), on_main).unwrap();
        std::fs::write(site.dir.join("gh/compare-release"), on_release).unwrap();
        let said = site.prepare(json!({})).await;
        assert_eq!((&said["stage"], &said["summary"]["commit"]), (&json!("sign_manifest"), &json!(COMMIT)), "{on_main}, {on_release}: {said}");
        assert_eq!(compared(&site), asked, "{on_main}, {on_release}");
    }
    // A commit with none of main's history is asked about no further.
    let orphan = site("line-orphan");
    std::fs::write(orphan.dir.join("gh/compare"), "HTTP 404").unwrap();
    std::fs::write(orphan.dir.join("gh/compare-release"), "identical").unwrap();
    assert_eq!(orphan.prepare(json!({})).await["stage"], "failed");
    assert_eq!(compared(&orphan), [main]);
    // A default branch with a slash is still one name.
    let slash = site("line-slash");
    default_branch(&slash.dir.join("gh"), "team/main");
    let said = slash.prepare(json!({})).await;
    assert_eq!(said["stage"], "sign_manifest", "{said}");
    assert_eq!(compared(&slash), ["refs%2Fheads%2Fteam%2Fmain --jq .status"]);
}

#[tokio::test]
async fn a_draft_that_is_not_right_is_never_offered_to_sign() {
    type Break = Box<dyn Fn(&Path)>;
    let view = |key: &'static str, value: Value| -> Break { Box::new(move |gh| set_view(gh, key, value.clone())) };
    let write = |file: &'static str, text: String| -> Break { Box::new(move |gh| std::fs::write(gh.join(file), &text).unwrap()) };
    let lines = |main: &'static str, release: &'static str| -> Break {
        Box::new(move |gh| {
            std::fs::write(gh.join("compare"), main).unwrap();
            std::fs::write(gh.join("compare-release"), release).unwrap();
        })
    };
    let other = "f".repeat(40);
    let cases: Vec<(&str, Break, &str)> = vec![
        ("published", view("isDraft", json!(false)), "not a draft"),
        ("a-prerelease", view("isPrerelease", json!(true)), "prerelease"),
        ("maybe-a-prerelease", view("isPrerelease", Value::Null), "prerelease"),
        ("two-drafts", write("releases", "v1.2.3\nv1.2.2\nv1.2.3\n".into()), "2 releases are named v1.2.3"),
        ("not-listed", write("releases", "v1.2.30\n".into()), "lists no release v1.2.3"),
        ("no-protocol", write("wire.rs", "pub const WIRE_VERSION: u32 = 1;\n".into()), "wire.rs"),
        ("another-release", view("tagName", json!("v1.2.4")), "another release"),
        ("no-commit", view("targetCommitish", json!("main")), "no full commit"),
        ("two-commits", write("tag", format!("{other}\n")), "but v1.2.3 is"),
        ("no-answer", Box::new(|gh| {
            let text = std::fs::read_to_string(gh.join("../bin/gh")).unwrap().replace("HTTP 422", "HTTP 503");
            std::fs::write(gh.join("../bin/gh"), text).unwrap();
        }), "could not ask GitHub"),
        ("side-branch", write("compare", "diverged\n".into()), "is not on main or release/v1.2.3"),
        ("off-its-release-branch", lines("diverged", "diverged"), "is not on main or release/v1.2.3"),
        ("past-its-release-branch", lines("behind", "behind"), "is not on main or release/v1.2.3"),
        ("no-such-release-branch", lines("behind", "HTTP 422"), "is not on main or release/v1.2.3"),
        ("no-answer-of-its-release-branch", lines("diverged", "HTTP 503"), "is on release/v1.2.3: gh: HTTP 503"),
        ("no-history-of-mains", lines("HTTP 404", "identical"), "HTTP 404"),
        ("no-answer-of-main", lines("HTTP 503", "identical"), "HTTP 503"),
        ("no-status-of-main", lines("", "identical"), "is not on main or release/v1.2.3"),
        ("a-default-branch-that-climbs", Box::new(|gh| default_branch(gh, "a/../main")), "named no default branch"),
        ("a-file-more", write("dist/extra.sh", "x".into()), "extra.sh"),
        ("a-file-changed", write("dist/Pill-v1.2.3-macos-universal.dmg", "x".into()), "SHA-256"),
        ("unattested", write("unattested", String::new()), "attestation"),
        ("no-notes", write("stable.json", r#"{"schema":1,"channel":"stable","releases":[]}"#.into()), "stable.json"),
        ("live-unsigned", Box::new(|gh| {
            std::fs::write(gh.join("live.json"), "{}").unwrap();
            std::fs::write(gh.join("live.json.sig"), "x").unwrap();
        }), "does not verify"),
        ("live-no-signature", write("live.json", "{}".into()), "answered 404"),
    ];
    // Each a site of its own, all at once.
    let mut all = Vec::new();
    for (name, broken, why) in cases {
        let site = site(&format!("refused-{name}"));
        broken(&site.dir.join("gh"));
        all.push(tokio::spawn(async move {
            let said = site.prepare(json!({})).await;
            assert!(said["stage"] == "failed" && said["error"].as_str().unwrap().contains(why), "{name}: {said}");
            assert!(said.get("ask").is_none(), "{name}");
            assert_eq!(site.works(), 0, "{name}: its folder is gone");
        }));
    }
    for one in all {
        one.await.unwrap();
    }
}

#[tokio::test]
async fn a_sequence_goes_past_the_live_releases_and_a_tagged_draft_is_of_its_tag() {
    let site = site("seq");
    let gh = site.dir.join("gh");
    // The live release: this one, signed at 41 by the root's other key.
    let live = site.dir.join("live");
    std::fs::create_dir_all(&live).unwrap();
    std::fs::write(live.join("pill-v1.2.2-linux-x86_64.tar.gz"), "x").unwrap();
    let (pr, dist, root) = (site.dir.join("bin/pill-release"), live.display().to_string(), site.dir.join("root.json").display().to_string());
    assert!(Command::new(&pr).args(["sums", "--dist", &dist]).status().unwrap().success());
    assert!(Command::new(&pr).args(["sign", "v1.2.2", "--dist", &dist, "--seq", "41", "--test-key", "primary", "--no-attestation", "--root", &root]).status().unwrap().success());
    std::fs::copy(live.join("manifest.json"), gh.join("live.json")).unwrap();
    std::fs::copy(live.join("manifest.json.sig"), gh.join("live.json.sig")).unwrap();
    // A pushed tag's draft names its branch, and the tag its commit.
    std::fs::write(gh.join("view"), json!({ "tagName": "v1.2.3", "isDraft": true, "isPrerelease": false, "targetCommitish": "main" }).to_string()).unwrap();
    std::fs::write(gh.join("tag"), format!("{COMMIT}\n")).unwrap();
    // Signed and published half-way before: made again, not trusted.
    std::fs::write(gh.join("dist/manifest.json"), "{}").unwrap();
    let said = site.prepare(json!({})).await;
    assert_eq!((&said["stage"], &said["summary"]["seq"], &said["summary"]["commit"]), (&json!("sign_manifest"), &json!(42), &json!(COMMIT)), "{said}");
    let old = said["session"].clone();
    let said = site.prepare(json!({ "seq": 50, "expires_days": 7 })).await;
    assert_eq!(said["summary"]["seq"], 50, "{said}");
    assert_eq!(site.release("prepare", json!({ "session": old })).await.0, 410, "the one before gave way");
    assert_eq!(site.works(), 1, "and its folder with it");
    let said = site.prepare(json!({ "seq": 41 })).await;
    assert!(said["error"].as_str().unwrap().contains("not past it"), "{said}");
    assert_eq!(site.release("prepare", json!({ "manifest": { "expires_days": 0 } })).await.0, 400);
    assert_eq!(site.release("prepare", json!({ "manifest": { "channel": "redpill" } })).await.0, 422);
}

#[tokio::test]
async fn the_oldest_app_a_release_runs_in_is_shown_and_signed_for() {
    let site = site("oldest-app");
    let said = site.prepare(json!({})).await;
    assert_eq!((&said["stage"], &said["summary"]["min_native_version"]), (&json!("sign_manifest"), &Value::Null), "{said}");

    let said = site.prepare(json!({ "min_native_version": "1.0.2" })).await;
    assert_eq!((&said["stage"], &said["summary"]["min_native_version"]), (&json!("sign_manifest"), &json!("1.0.2")), "{said}");
    // In the manifest the YubiKey is asked to sign, not in the page alone.
    let work = std::fs::read_dir(site.dir.join("work")).unwrap().map(|e| e.unwrap().path().join("dist/manifest.json")).find(|p| p.is_file()).expect("the release's folder");
    let bytes = std::fs::read(work).unwrap();
    assert_eq!(pill_release::Manifest::parse(&bytes).unwrap().min_native_version.as_deref(), Some("1.0.2"));
    assert_eq!(said["ask"]["challenge"], json!(pill_release::webauthn::challenge_text(pill_release::MANIFEST_NAMESPACE, &bytes).unwrap()));

    for bad in ["", "1.0", "v1.0.2", " 1.0.2", "1.0.2-rc.1", "1.0.2+abc", "--unsigned"] {
        assert_eq!(site.release("prepare", json!({ "manifest": { "min_native_version": bad } })).await.0, 400, "{bad:?}");
    }
}

#[tokio::test]
async fn five_signatures_that_do_not_verify_end_it_and_a_failed_publish_keeps_what_was_signed() {
    let site = site("fails");
    let key = test::webauthn_primary();
    let said = site.prepare(json!({})).await;
    let wrong = json!({ "session": said["session"], "assertion": tap(&test::webauthn_stranger(), UP_UV, &said["ask"]["challenge"]) });
    for _ in 0..5 {
        assert_eq!(site.release("sign-manifest", wrong.clone()).await.0, 400);
    }
    assert_eq!(site.release("sign-manifest", wrong).await.0, 410);
    assert_eq!(site.works(), 0);

    std::fs::write(site.dir.join("gh/edit-fails"), "").unwrap();
    let said = site.prepare(json!({})).await;
    let session = said["session"].clone();
    let (_, said) = site.release("sign-manifest", json!({ "session": session, "assertion": tap(&key, UP_UV, &said["ask"]["challenge"]) })).await;
    let (_, said) = site.release("sign-whats-new", json!({ "session": session, "assertion": tap(&key, UP_UV, &said["ask"]["challenge"]) })).await;
    assert_eq!(said["stage"], "signed", "{said}");
    site.release("publish", json!({ "session": session, "dry_run": false })).await;
    let said = site.wait(&session, "publishing").await;
    assert_eq!(said["stage"], "failed", "{said}");
    let kept = PathBuf::from(said["kept"].as_str().unwrap());
    for file in ["dist/manifest.json", "dist/manifest.json.sig", "stable.json", "stable.json.sig"] {
        assert!(kept.join(file).is_file(), "{file}");
    }
    assert_eq!(site.release("publish", json!({ "session": session, "dry_run": false })).await.0, 409, "not again from here");
}

#[tokio::test]
async fn nothing_is_prepared_with_no_key_nor_published_with_nowhere_to() {
    let mut site = site("without");
    let config = |site: &Site, root: Root, can_publish: bool| Config {
        rp_id: RP.into(),
        repo: "pill-tech/pill".into(),
        root,
        root_file: Some(site.dir.join("root.json")),
        releases_url: "https://releases.example".into(),
        work: site.dir.join("work"),
        gh: site.dir.join("bin/gh"),
        curl: site.dir.join("bin/curl"),
        pill_release: site.dir.join("bin/pill-release"),
        can_publish,
    };
    let key = test::webauthn_primary();
    // A root with no WebAuthn key (OpenSSH only), and one whose WebAuthn key is revoked.
    let mut ssh_only = root_with(&key);
    ssh_only.keys.truncate(1);
    let mut revoked = root_with(&key);
    revoked.revoked.push(WebAuthnKey::parse(&revoked.keys[1].key).unwrap().fingerprint());
    for root in [ssh_only, revoked] {
        site.app = App::new(config(&site, root, true));
        let (status, said) = site.release("prepare", json!({})).await;
        assert_eq!(status, 409, "{said}");
        assert_eq!(site.get("/").await.0, 200);
    }
    site.app = App::new(config(&site, root_with(&key), false));
    let said = site.prepare(json!({})).await;
    let session = said["session"].clone();
    let (_, said) = site.release("sign-manifest", json!({ "session": session, "assertion": tap(&key, UP_UV, &said["ask"]["challenge"]) })).await;
    site.release("sign-whats-new", json!({ "session": session, "assertion": tap(&key, UP_UV, &said["ask"]["challenge"]) })).await;
    let (status, said) = site.release("publish", json!({ "session": session, "dry_run": false })).await;
    assert!(status == 409 && said["error"].as_str().unwrap().contains("nothing was published"), "{said}");
    assert!(!site.calls().contains("release edit"));
    assert_eq!(site.release("publish", json!({ "session": session, "dry_run": true })).await.0, 200, "still signed");
}
