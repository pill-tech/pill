//! WebAuthn release signatures, by one set of vectors for the three programs
//! that check one: `pill-release` (every hub, node and app), `install.sh`
//! (under each awk found here) and `install.ps1` (where there is a `pwsh`).
//! What one refuses, all do.
//!
//! No YubiKey signs here: the assertions are made from test seeds
//! ([`sign_parts_for_tests`]), with `s` low or high as asked, since a
//! YubiKey makes either.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use pill_release::keys::test;
use pill_release::root::{Root, RootKey};
use pill_release::trust::TrustState;
use pill_release::webauthn::{authenticator_data_for_tests, challenge_text, client_data_for_tests, sign_parts_for_tests, sign_webauthn_for_tests, WebAuthnKey, WebAuthnSig};
use pill_release::{MANIFEST_NAMESPACE, ROOT_NAMESPACE, WHATS_NEW_NAMESPACE};

const PILL_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const RP: &str = "release-sign.pill.dev";
const UP: u8 = 0x01;
const UV: u8 = 0x04;
const M: &[u8] = b"{\n  \"channel\": \"stable\"\n}\n";

fn webauthn_root(require_uv: bool) -> Root {
    Root {
        schema: 1,
        root_version: 1,
        threshold: 1,
        keys: vec![RootKey { id: "yubikey-ipad".into(), key: test::webauthn_line(&test::webauthn_primary(), RP), require_uv }],
        revoked: vec![],
        test: false,
    }
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pill-release-webauthn-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn said(out: &Output) -> String {
    format!("exit {:?}\nstdout: {}\nstderr: {}", out.status.code(), String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn good(high_s: bool) -> WebAuthnSig {
    sign_webauthn_for_tests(&test::webauthn_primary(), RP, UP | UV, M, MANIFEST_NAMESPACE, high_s)
}

/// Signed by the root's key, over whatever the browser is said to have
/// written.
fn over_client(client: &[u8]) -> String {
    sign_parts_for_tests(&test::webauthn_primary(), RP, MANIFEST_NAMESPACE, &authenticator_data_for_tests(RP, UP | UV, 7), client, false).to_armored()
}

fn over_auth(auth: &[u8]) -> String {
    let client = client_data_for_tests("webauthn.get", &challenge_text(MANIFEST_NAMESPACE, M).unwrap(), RP);
    sign_parts_for_tests(&test::webauthn_primary(), RP, MANIFEST_NAMESPACE, auth, &client, false).to_armored()
}

fn with_der(change: impl Fn(&[u8]) -> Vec<u8>) -> String {
    let mut sig = good(false);
    sig.signature = change(&sig.signature);
    sig.to_armored()
}

/// Every case: its name, the signature, and whether it is taken.
fn cases() -> Vec<(String, String, bool)> {
    let mut out: Vec<(String, String, bool)> = Vec::new();
    let mut add = |name: &str, sig: String, taken: bool| out.push((name.to_owned(), sig, taken));
    let c = challenge_text(MANIFEST_NAMESPACE, M).unwrap();
    let o = format!("https://{RP}");
    let all = format!(r#""type":"webauthn.get","challenge":"{c}","origin":"{o}""#);

    add("low s", good(false).to_armored(), true);
    add("high s", good(true).to_armored(), true);
    // Flags and extensions beside the ones read.
    let mut auth = authenticator_data_for_tests(RP, UP | UV | 0x80, u32::MAX);
    auth.extend_from_slice(b"\xa1\x63abc\xf5");
    add("an extension after the counter", over_auth(&auth), true);
    add("touched, no PIN", over_auth(&authenticator_data_for_tests(RP, UP, 1)), false);
    add("PIN, no touch", over_auth(&authenticator_data_for_tests(RP, UV, 1)), false);
    add("no flags", over_auth(&authenticator_data_for_tests(RP, 0, 1)), false);
    add("another site's authenticatorData", over_auth(&authenticator_data_for_tests("pill.dev", UP | UV, 1)), false);
    add("authenticatorData cut short", over_auth(&authenticator_data_for_tests(RP, UP | UV, 1)[..36]), false);

    // clientDataJSON, signed as it stands.
    let taken = [
        ("no crossOrigin", format!("{{{all}}}")),
        ("another order, spaced", format!(" {{\n\t\"origin\" : \"{o}\" , \"challenge\":\"{c}\",\r\n\"type\":\"webauthn.get\"}} ")),
        ("members of its own", format!(r#"{{{all},"crossOrigin":false,"other_keys_can_be_added_here":"do not compare clientDataJSON against a template","x":{{"type":[1,-2.5e+3,0,true,null,{{}},[]]}},"y":"é\ud83d\ude00\/"}}"#)),
        ("a name written with an escape", format!(r#"{{"\u0074ype":"webauthn.get","challenge":"{c}","origin":"{o}"}}"#)),
        ("another case beside it", format!(r#"{{{all},"Type":"x","ORIGIN":1}}"#)),
    ];
    for (name, client) in taken {
        add(name, over_client(client.as_bytes()), true);
    }
    let refused = [
        ("webauthn.create", format!(r#"{{"type":"webauthn.create","challenge":"{c}","origin":"{o}"}}"#)),
        ("another case of webauthn.get", format!(r#"{{"type":"WebAuthn.Get","challenge":"{c}","origin":"{o}"}}"#)),
        ("Type for type", format!(r#"{{"Type":"webauthn.get","challenge":"{c}","origin":"{o}"}}"#)),
        ("another challenge", format!(r#"{{"type":"webauthn.get","challenge":"{}","origin":"{o}"}}"#, "A".repeat(43))),
        ("the challenge padded", format!(r#"{{"type":"webauthn.get","challenge":"{c}=","origin":"{o}"}}"#)),
        ("http", format!(r#"{{"type":"webauthn.get","challenge":"{c}","origin":"http://{RP}"}}"#)),
        ("a port", format!(r#"{{"type":"webauthn.get","challenge":"{c}","origin":"{o}:8443"}}"#)),
        ("a longer origin", format!(r#"{{"type":"webauthn.get","challenge":"{c}","origin":"{o}.example"}}"#)),
        ("an origin with a weightless character", format!(r#"{{"type":"webauthn.get","challenge":"{c}","origin":"https://release\u00adsign.pill.dev","x":0}}"#).replace("release\\u00adsign", "release-\\u00adsign")),
        ("a NUL in the type", format!(r#"{{"type":"webauthn.get\u0000","challenge":"{c}","origin":"{o}"}}"#)),
        ("no type", format!(r#"{{"challenge":"{c}","origin":"{o}"}}"#)),
        ("no challenge", format!(r#"{{"type":"webauthn.get","origin":"{o}"}}"#)),
        ("no origin", format!(r#"{{"type":"webauthn.get","challenge":"{c}"}}"#)),
        ("the type in an array", format!(r#"{{"type":["webauthn.get"],"challenge":"{c}","origin":"{o}"}}"#)),
        ("type twice", format!(r#"{{{all},"type":"webauthn.get"}}"#)),
        ("type twice, another first", format!(r#"{{"type":"webauthn.create",{all}}}"#)),
        ("type twice, once an escape", format!(r#"{{{all},"\u0074ype":"webauthn.get"}}"#)),
        ("challenge twice", format!(r#"{{"challenge":"x",{all}}}"#)),
        ("origin twice", format!(r#"{{{all},"origin":"{o}"}}"#)),
        ("crossOrigin twice", format!(r#"{{{all},"crossOrigin":false,"crossOrigin":false}}"#)),
        ("crossOrigin true", format!(r#"{{{all},"crossOrigin":true}}"#)),
        ("crossOrigin null", format!(r#"{{{all},"crossOrigin":null}}"#)),
        ("crossOrigin \"false\"", format!(r#"{{{all},"crossOrigin":"false"}}"#)),
        ("crossOrigin 0", format!(r#"{{{all},"crossOrigin":0}}"#)),
        ("the right words in a string", format!(r#"{{"x":"{{{}}}","type":"webauthn.get","challenge":"x","origin":"{o}"}}"#, all.replace('"', "\\\""))),
        ("the right words one object down", format!(r#"{{"x":{{{all}}}}}"#)),
        ("an array around it", format!("[{{{all}}}]")),
        ("a second object", format!("{{{all}}}{{}}")),
        ("a byte after it", format!("{{{all}}}x")),
        ("a NUL after it", format!("{{{all}}}\0")),
        ("a last comma", format!("{{{all},}}")),
        ("cut short", format!("{{{all}")),
        ("a comment", format!("{{{all}/**/}}")),
        ("a bare name", format!("{{{all},a:1}}")),
        ("a single-quoted string", format!("{{{all},'a':1}}")),
        ("a leading zero", format!(r#"{{{all},"a":01}}"#)),
        ("a number with no digits", format!(r#"{{{all},"a":-}}"#)),
        ("a newline in a string", format!("{{{all},\"a\":\"\n\"}}")),
        ("an unknown escape", format!(r#"{{{all},"a":"\x41"}}"#)),
        ("half a surrogate pair", format!(r#"{{{all},"a":"\ud83d"}}"#)),
        ("a byte order mark", format!("\u{feff}{{{all}}}")),
        ("nested past any browser's", format!(r#"{{{all},"a":{}{}}}"#, "[".repeat(200), "]".repeat(200))),
        ("not JSON", "webauthn.get".to_owned()),
        ("an empty object", "{}".to_owned()),
    ];
    for (name, client) in refused {
        add(name, over_client(client.as_bytes()), false);
    }
    for (name, bytes) in [("not UTF-8", &b"\xff"[..]), ("an overlong encoding", b"\xc0\xaf"), ("a surrogate's encoding", b"\xed\xa0\x80"), ("a character cut short", b"\xe2\x82")] {
        let mut client = format!(r#"{{{all},"a":""#).into_bytes();
        client.extend_from_slice(bytes);
        client.extend_from_slice(b"\"}");
        add(name, over_client(&client), false);
    }

    // The DER signature.
    for more in [1, 2, 9, 64] {
        // Past 72 bytes openssl's own reader stops, and says nothing.
        add(&format!("{more} bytes after the DER"), with_der(|der| [der, &vec![0; more]].concat()), false);
        add(&format!("{more} bytes inside the DER's sequence"), with_der(|der| {
            let mut der = [der, &vec![0; more]].concat();
            der[1] += more as u8;
            der
        }), false);
    }
    add("the DER cut short", with_der(|der| der[..der.len() - 1].to_vec()), false);
    add("a long-form length", with_der(|der| [&[0x30, 0x81][..], &der[1..]].concat()), false);
    add("a padded r", with_der(|der| {
        // One more zero in front of r than its encoding has.
        let mut der = der.to_vec();
        der[1] += 1;
        der[3] += 1;
        der.insert(4, 0);
        der
    }), false);
    add("r of 0", with_der(|_| vec![0x30, 6, 2, 1, 0, 2, 1, 1]), false);
    add("r and s of 1", with_der(|_| vec![0x30, 6, 2, 1, 1, 2, 1, 1]), false);
    add("a bit flipped", with_der(|der| {
        let mut der = der.to_vec();
        *der.last_mut().unwrap() ^= 1;
        der
    }), false);
    add("r || s, not DER", with_der(|_| vec![0x11; 64]), false);

    // Who, and for what.
    add("another key", sign_webauthn_for_tests(&test::webauthn_stranger(), RP, UP | UV, M, MANIFEST_NAMESPACE, false).to_armored(), false);
    let mut forged = sign_webauthn_for_tests(&test::webauthn_stranger(), RP, UP | UV, M, MANIFEST_NAMESPACE, false);
    forged.spki = good(false).spki;
    add("another key said to be ours", forged.to_armored(), false);
    add("our key for another site", sign_webauthn_for_tests(&test::webauthn_primary(), "pill.dev", UP | UV, M, MANIFEST_NAMESPACE, false).to_armored(), false);
    add("another message", sign_webauthn_for_tests(&test::webauthn_primary(), RP, UP | UV, b"another", MANIFEST_NAMESPACE, false).to_armored(), false);
    let mut elsewhere = sign_webauthn_for_tests(&test::webauthn_primary(), RP, UP | UV, M, WHATS_NEW_NAMESPACE, false);
    add("another namespace", elsewhere.to_armored(), false);
    elsewhere.namespace = MANIFEST_NAMESPACE.into();
    add("another namespace said to be ours", elsewhere.to_armored(), false);

    // The armor: its one layout.
    let text = good(false).to_armored();
    let line = |name: &str| text.lines().find(|l| l.starts_with(name)).unwrap().to_owned();
    add("no last newline", text.trim_end().to_owned(), false);
    add("CRLF", text.replace('\n', "\r\n"), false);
    add("a line after it", format!("{text}x\n"), false);
    add("an empty line after it", format!("{text}\n"), false);
    add("a second signature", format!("{text}{text}"), false);
    add("a space before it", format!(" {text}"), false);
    add("v=2", text.replace("v=1\n", "v=2\n"), false);
    add("alg=RS256", text.replace("ES256", "RS256"), false);
    add("an unknown line", text.replace("v=1\n", "v=1\nx=1\n"), false);
    add("a line twice", text.replace("v=1\n", "v=1\nv=1\n"), false);
    add("a line left out", text.replace("alg=ES256\n", ""), false);
    add("two lines swapped", text.replace(&format!("{}\n{}", line("ns="), line("rp=")), &format!("{}\n{}", line("rp="), line("ns="))), false);
    add("base64url padded", text.replace(&line("auth="), &format!("{}==", line("auth="))), false);
    add("base64url with its other bits set", {
        // 37 bytes leave 4 bits over in the last letter: `A` with one set.
        let auth = line("auth=");
        let last = auth.chars().last().unwrap();
        let abc = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let next = abc.chars().nth(abc.find(last).unwrap() + 1).unwrap();
        text.replace(&auth, &format!("{}{next}", &auth[..auth.len() - 1]))
    }, false);
    add("base64url with an escape awk reads", text.replacen("client=e", "client=\\145", 1), false);
    add("base64 for base64url", text.replace(&line("auth="), &line("auth=").replacen('A', "+", 1)), false);
    add("an empty part", text.replace(&line("sig="), "sig="), false);
    add("a part too long", over_client(format!("{{{all},\"a\":\"{}\"}}", "a".repeat(5000)).as_bytes()), false);
    add("another BEGIN", text.replace("BEGIN PILL", "BEGIN  PILL"), false);
    add("nothing", String::new(), false);
    out
}

#[test]
fn pill_release_takes_and_refuses_each_vector() {
    let root = webauthn_root(true);
    for (name, sig, taken) in cases() {
        let got = root.check(M, MANIFEST_NAMESPACE, std::slice::from_ref(&sig));
        assert_eq!(got.is_ok(), taken, "{name}: {got:?}\n{sig}");
        if taken {
            assert_eq!(got.unwrap(), ["yubikey-ipad"], "{name}");
            assert_eq!(WebAuthnSig::parse_armored(&sig).unwrap().to_armored(), sig);
        }
    }
    // Without the PIN asked for, a touch is enough, and still needed.
    let root = webauthn_root(false);
    root.check(M, MANIFEST_NAMESPACE, &[over_auth(&authenticator_data_for_tests(RP, UP, 1))]).unwrap();
    assert!(root.check(M, MANIFEST_NAMESPACE, &[over_auth(&authenticator_data_for_tests(RP, UV, 1))]).is_err());
}

#[test]
fn a_high_s_and_a_low_s_are_the_same_signature_and_are_both_made_here() {
    let half = |sig: &WebAuthnSig| {
        // s: the last number; its first byte says which half it is in.
        let der = &sig.signature;
        let r = der[3] as usize;
        let s = &der[4 + r + 2..];
        s.len() == 33 || (s.len() == 32 && s[0] >= 0x80)
    };
    let (low, high) = (good(false), good(true));
    assert!(!half(&low) && half(&high), "{low:?}\n{high:?}");
    // Many messages, so r and s of every length come by.
    for i in 0..200u32 {
        let m = i.to_be_bytes();
        for high_s in [false, true] {
            let sig = sign_webauthn_for_tests(&test::webauthn_primary(), RP, UP | UV, &m, MANIFEST_NAMESPACE, high_s);
            sig.verify(&m, MANIFEST_NAMESPACE, true).unwrap();
            assert!(sig.verify(b"x", MANIFEST_NAMESPACE, true).is_err());
        }
    }
}

/// The cases as files `<n>.sig` in `dir`, the manifest `m` and the keys as
/// the installers bake them in, `keys` (the PIN required) and `keys0` (not).
fn write_cases(dir: &Path) -> Vec<(String, String, bool)> {
    let cases = cases();
    for (i, (_, sig, _)) in cases.iter().enumerate() {
        std::fs::write(dir.join(format!("{i}.sig")), sig).unwrap();
    }
    std::fs::write(dir.join("m"), M).unwrap();
    for (name, uv) in [("keys", true), ("keys0", false)] {
        let keys = webauthn_root(uv).webauthn_keys().unwrap();
        std::fs::write(dir.join(name), format!("# BEGIN PILL WEBAUTHN KEYS\n{keys}# END PILL WEBAUTHN KEYS\n")).unwrap();
    }
    cases
}

/// What an installer answered of each case, as `<n> <answer>` lines, against
/// what it should: `ok`, or anything else for a refusal, which says `no-pin`
/// for the flags alone.
fn held(who: &str, cases: &[(String, String, bool)], out: &Output) {
    assert!(out.status.success(), "{who}: {}", said(out));
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let answers: Vec<&str> = text.lines().map(|l| l.split_once(' ').unwrap().1).collect();
    assert_eq!(answers.len(), cases.len() + 2, "{who}: {}", said(out));
    let wrong: Vec<String> = cases
        .iter()
        .zip(&answers)
        .filter(|((name, _, taken), answer)| {
            let flags = ["touched, no PIN", "PIN, no touch", "no flags"].contains(&name.as_str());
            **answer != if *taken { "ok" } else if flags { "no-pin" } else { "bad" }
        })
        .map(|((name, _, taken), answer)| format!("{name}: {answer} (taken: {taken})"))
        .collect();
    assert!(wrong.is_empty(), "{who}:\n{}\n{}", wrong.join("\n"), String::from_utf8_lossy(&out.stderr));
    // The last two: a key that asks for no PIN, touched and not.
    assert_eq!(answers[cases.len()..], ["ok", "no-pin"], "{who}: a key that asks for no PIN");
}

fn index_of(cases: &[(String, String, bool)], name: &str) -> usize {
    cases.iter().position(|(n, _, _)| n == name).unwrap()
}

fn cut<'a>(script: &'a str, from: &str, to: &str) -> &'a str {
    let start = script.find(from).unwrap_or_else(|| panic!("no {from:?}")) + 1;
    &script[start..start + script[start..].find(to).unwrap_or_else(|| panic!("no {to:?}"))]
}

#[cfg(unix)]
#[test]
fn install_sh_takes_and_refuses_each_vector_under_every_awk() {
    use std::os::unix::fs::PermissionsExt;
    let have = |program: &str| Command::new("sh").args(["-c", &format!("command -v {program}")]).output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned());
    if have("bash").is_none() || have("openssl").is_none() {
        eprintln!("skipped: no bash or openssl on PATH");
        return;
    }
    let script = std::fs::read_to_string(format!("{PILL_DIR}/scripts/install.sh")).unwrap();
    let functions = cut(&script, "\nwebauthn_bytes() {", "\ncat >\"$tmp/allowed_signers\"");
    let dir = scratch("sh");
    let cases = write_cases(&dir);
    let (one, none) = (index_of(&cases, "touched, no PIN"), index_of(&cases, "PIN, no touch"));
    let program = format!(
        "set -euo pipefail\n{functions}\nanswer() {{ local rc=0; webauthn_ok m \"$1.sig\" \"$2\" \"$work\" || rc=$?; case $rc in 0) echo \"$1 ok\" ;; 2) echo \"$1 no-pin\" ;; *) echo \"$1 bad\" ;; esac; }}\nwork=\"$1\"\nfor i in $(seq 0 {}); do answer $i keys; done\nanswer {one} keys0\nanswer {none} keys0\n",
        cases.len() - 1
    );
    std::fs::write(dir.join("run.sh"), program).unwrap();
    let mut ran = Vec::new();
    for awk in ["awk", "gawk", "mawk", "original-awk", "busybox"] {
        let Some(path) = have(awk) else { continue };
        let bin = dir.join(format!("bin-{awk}"));
        std::fs::create_dir_all(&bin).unwrap();
        let shim = bin.join("awk");
        std::fs::write(&shim, format!("#!/bin/sh\nexec '{path}' {}\"$@\"\n", if awk == "busybox" { "awk " } else { "" })).unwrap();
        std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).unwrap();
        if !Command::new(&shim).arg("BEGIN { exit 0 }").stdin(Stdio::null()).output().is_ok_and(|o| o.status.success()) {
            continue;
        }
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
        let child = Command::new("bash").arg("run.sh").arg(format!("work-{awk}")).current_dir(&dir).env("PATH", path).env_remove("BASH_ENV").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        ran.push((awk, child));
    }
    assert!(!ran.is_empty(), "no awk at all");
    for (awk, child) in ran {
        held(&format!("install.sh with {awk}"), &cases, &child.wait_with_output().unwrap());
        eprintln!("install.sh with {awk}: {} vectors", cases.len());
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn install_ps1_takes_and_refuses_each_vector() {
    if !Command::new("pwsh").arg("-Version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success()) {
        eprintln!("skipped: no pwsh on PATH");
        return;
    }
    let script = std::fs::read_to_string(format!("{PILL_DIR}/scripts/install.ps1")).unwrap();
    let functions = cut(&script, "\nfunction Test-Same(", "\n# Is $a older than $b?");
    // What Windows PowerShell 5.1 does not have is not used.
    for newer in ["ImportSubjectPublicKeyInfo", "DSASignatureFormat", "SequenceEqual", "HashData"] {
        let code: String = functions.lines().filter(|l| !l.trim_start().starts_with('#')).collect::<Vec<_>>().join("\n");
        assert!(!code.contains(newer), "install.ps1 uses {newer}, which .NET Framework has not");
    }
    let dir = scratch("ps1");
    let cases = write_cases(&dir);
    let (one, none) = (index_of(&cases, "touched, no PIN"), index_of(&cases, "PIN, no touch"));
    let program = format!(
        "$ErrorActionPreference = 'Stop'\nSet-StrictMode -Version 3.0\n{functions}\n$d = $PSScriptRoot\nfunction Answer($i, $keys) {{ \"$i \" + (Test-WebAuthn \"$d/m\" \"$d/$i.sig\" ([IO.File]::ReadAllText(\"$d/$keys\"))) }}\nforeach ($i in 0..{}) {{ Answer $i 'keys' }}\nAnswer {one} 'keys0'\nAnswer {none} 'keys0'\n",
        cases.len() - 1
    );
    std::fs::write(dir.join("run.ps1"), program).unwrap();
    let out = Command::new("pwsh").args(["-NoProfile", "-NonInteractive", "-File"]).arg(dir.join("run.ps1")).stdin(Stdio::null()).output().unwrap();
    held("install.ps1", &cases, &out);
    eprintln!("install.ps1: {} vectors", cases.len());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_sig_file_is_split_into_its_signatures_byte_for_byte() {
    use pill_release::split_signatures as split;
    let web = good(true).to_armored();
    let ssh = pill_release::sshsig::sign_ed25519(&test::primary(), M, MANIFEST_NAMESPACE);
    for one in [&web, &ssh] {
        assert_eq!(split(one), [one.as_str()]);
        assert_eq!(split(&format!("{one}{one}")), [one.as_str(), one]);
        // As it is there, whatever its lines end in, and refused so.
        let crlf = one.replace('\n', "\r\n");
        assert_eq!(split(&crlf), [crlf.as_str()]);
        assert_eq!(split(one.trim_end()), [one.trim_end()]);
        // Not closed, closed as the other kind, or closed and not begun.
        let (head, tail) = one.split_at(one.find("-----END").unwrap());
        assert!(split(head).is_empty() && split(tail).is_empty());
        assert_eq!(split(&format!("{head}{one}")), [one.as_str()], "begun again");
    }
    assert_eq!(split(&format!("a note\n{web}\n{ssh}more\n")), [web.as_str(), &ssh]);
    let crossed = format!("{}{}", &web[..web.find("-----END").unwrap()], &ssh[ssh.find("-----END").unwrap()..]);
    assert!(split(&crossed).is_empty() && split("nothing").is_empty() && split("").is_empty());
    let root = webauthn_root(true);
    let check = |text: &str| root.check(M, MANIFEST_NAMESPACE, &split(text).into_iter().map(str::to_owned).collect::<Vec<_>>());
    check(&format!("{ssh}{web}")).unwrap();
    assert!(check(&web.replace('\n', "\r\n")).is_err());
    assert!(check(web.trim_end()).is_err());
}

#[test]
fn a_challenge_and_a_fingerprint_are_what_the_spec_says() {
    use sha2::{Digest, Sha256};
    let inner = Sha256::digest(b"m");
    let raw = Sha256::digest([&b"pill-webauthn-v1\0pill-release\0"[..], &inner[..]].concat());
    let text = challenge_text("pill-release", b"m").unwrap();
    assert_eq!(text, URL_SAFE_NO_PAD.encode(raw));
    assert_eq!(text.len(), 43);
    for bad in ["", "a\0b", "a b", "a\n", "é"] {
        assert!(challenge_text(bad, b"m").is_err(), "{bad:?}");
    }
    let line = test::webauthn_line(&test::webauthn_primary(), RP);
    let key = WebAuthnKey::parse(&line).unwrap();
    let print = Sha256::digest([&b"webauthn-es256\0release-sign.pill.dev\0"[..], &key.spki[..]].concat());
    assert_eq!(key.fingerprint(), format!("SHA256:{}", base64::engine::general_purpose::STANDARD_NO_PAD.encode(print)));
    // The credential id is no part of the key, and the site is.
    let with_id = WebAuthnKey::parse(&format!("{line} AQID")).unwrap();
    assert_eq!((with_id.credential_id.as_deref(), with_id.fingerprint()), (Some(&[1u8, 2, 3][..]), key.fingerprint()));
    assert_ne!(WebAuthnKey::parse(&line.replace(RP, "pill.dev")).unwrap().fingerprint(), key.fingerprint());
}

#[test]
fn a_key_line_is_read_in_its_one_form() {
    let line = test::webauthn_line(&test::webauthn_primary(), RP);
    assert_eq!(WebAuthnKey::parse(&line).unwrap().to_line(), line);
    let spki = line.rsplit(' ').next().unwrap().to_owned();
    let mut off_curve = WebAuthnKey::parse(&line).unwrap().spki;
    off_curve[90] ^= 1;
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let good = WebAuthnKey::parse(&line).unwrap().spki;
    let mut compressed = good[..59].to_vec();
    compressed[26] = 2;
    let mut p384 = good;
    p384[19] ^= 1;
    for bad in [
        format!("webauthn-es256 {RP}"),
        format!("webauthn-es256  {RP} {spki}"),
        format!(" {line}"),
        format!("{line} "),
        format!("{line}\n"),
        format!("{line} AQID extra"),
        format!("{line} AQI="),
        format!("{line} AQJ"),
        format!("{line} {}", URL_SAFE_NO_PAD.encode([7u8; 1025])),
        format!("webauthn-es384 {RP} {spki}"),
        format!("webauthn-es256 {RP} {}", spki.trim_end_matches('=')),
        format!("webauthn-es256 {RP} {}", b64(&off_curve)),
        format!("webauthn-es256 {RP} {}", b64(&compressed)),
        format!("webauthn-es256 {RP} {}", b64(&p384)),
        format!("webauthn-es256 {RP} {}", b64(&[&good[..], &[0]].concat())),
        format!("webauthn-es256 Release-Sign.pill.dev {spki}"),
        format!("webauthn-es256 https://{RP} {spki}"),
        format!("webauthn-es256 {RP}:443 {spki}"),
        format!("webauthn-es256 -{RP} {spki}"),
        format!("webauthn-es256 {RP}. {spki}"),
        format!("webauthn-es256 {} {spki}", "a".repeat(254)),
    ] {
        assert!(WebAuthnKey::parse(&bad).is_err(), "{bad:?}");
        let mut root = webauthn_root(true);
        root.keys[0].key = bad.clone();
        assert!(root.validate().is_err(), "{bad:?}");
    }
    WebAuthnKey::parse(&format!("{line} {}", URL_SAFE_NO_PAD.encode([7u8; 1024]))).unwrap();
}

#[test]
fn a_root_holds_both_kinds_of_key_and_each_signs_alone() {
    let mut root = test::root();
    root.test = false;
    root.keys.push(webauthn_root(true).keys.remove(0));
    root.validate().unwrap();
    assert_eq!(Root::parse(root.to_json().as_bytes()).unwrap(), root);
    let ssh = pill_release::sshsig::sign_ed25519(&test::primary(), M, MANIFEST_NAMESPACE);
    let web = good(true).to_armored();
    assert_eq!(root.check(M, MANIFEST_NAMESPACE, std::slice::from_ref(&ssh)).unwrap(), ["test-primary"]);
    assert_eq!(root.check(M, MANIFEST_NAMESPACE, std::slice::from_ref(&web)).unwrap(), ["yubikey-ipad"]);
    // Two of them, for a threshold of two; one twice is one.
    root.threshold = 2;
    assert_eq!(root.check(M, MANIFEST_NAMESPACE, &[ssh, web.clone()]).unwrap().len(), 2);
    assert!(root.check(M, MANIFEST_NAMESPACE, &[web, good(false).to_armored()]).is_err());
    // What each installer's block is given: its own kind alone.
    let signers = root.allowed_signers("pill-release");
    assert_eq!(signers.lines().count(), 2);
    assert!(!signers.contains("webauthn"));
    let spki = root.keys[2].key.rsplit(' ').next().unwrap().to_owned();
    assert_eq!(root.webauthn_keys().unwrap(), format!("yubikey-ipad {RP} 1 {spki}\n"));
    // Revoked by fingerprint: in neither, and refused.
    let print = WebAuthnKey::parse(&root.keys[2].key).unwrap().fingerprint();
    root.threshold = 1;
    root.revoked.push(print);
    assert_eq!(root.webauthn_keys().unwrap(), "");
    assert_eq!(root.check(M, MANIFEST_NAMESPACE, &[good(false).to_armored()]).unwrap_err().code(), "revoked_key");
    // An id that would make another line of the installers' block.
    root.revoked.clear();
    root.keys[2].id = "a b".into();
    assert!(root.webauthn_keys().is_err());
}

#[test]
fn a_root_names_no_id_and_no_key_twice() {
    let mut root = webauthn_root(true);
    let again = root.keys[0].clone();
    root.keys.push(RootKey { id: "another".into(), ..again.clone() });
    assert!(root.validate().is_err(), "one key under two ids");
    // Its credential id makes it no other key.
    root.keys[1].key.push_str(" AQID");
    assert!(root.validate().is_err(), "one key under two ids, once with its credential");
    root.keys[1] = RootKey { id: again.id, key: test::webauthn_line(&test::webauthn_stranger(), RP), require_uv: true };
    assert!(root.validate().is_err(), "two keys under one id");
    root.keys[1].id = "another".into();
    root.validate().unwrap();
    let mut root = test::root();
    root.keys[1].key = root.keys[0].key.clone();
    assert!(root.validate().is_err(), "an OpenSSH key twice");
}

#[test]
fn a_root_and_a_whats_new_are_signed_with_it_too_each_under_its_own_name() {
    let root = webauthn_root(true);
    let mut next = root.clone();
    next.root_version = 2;
    next.keys.push(RootKey { id: "test".into(), key: test::openssh(&test::rotated()), require_uv: false });
    let bytes = next.to_json().into_bytes();
    let sign = |namespace: &str| sign_webauthn_for_tests(&test::webauthn_primary(), RP, UP | UV, &bytes, namespace, true).to_armored();
    assert_eq!(root.advance(&bytes, &[sign(ROOT_NAMESPACE)]).unwrap(), next);
    assert!(root.advance(&bytes, &[sign(MANIFEST_NAMESPACE)]).is_err());

    let state = TrustState::with_channel_root("stable", root).unwrap();
    let feed = b"{\"schema\":1,\"channel\":\"stable\",\"releases\":[]}\n";
    let sign = |namespace: &str| sign_webauthn_for_tests(&test::webauthn_primary(), RP, UP | UV, feed, namespace, false).to_armored();
    state.verify_whats_new("stable", feed, &[sign(WHATS_NEW_NAMESPACE)]).unwrap();
    assert!(state.verify_whats_new("stable", feed, &[sign(MANIFEST_NAMESPACE)]).is_err());
}

// ------------------------------------------------------------- pill-release

fn pr(dir: &Path, path: Option<&Path>, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pill-release"));
    command.args(args).current_dir(dir);
    if let Some(bin) = path {
        command.env("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
    }
    command.output().unwrap()
}

#[test]
fn webauthn_keys_and_no_test_keys_say_what_a_root_names() {
    let dir = scratch("cli");
    let out = pr(&dir, None, &["webauthn-keys"]);
    assert!(out.status.success(), "{}", said(&out));
    assert_eq!(String::from_utf8_lossy(&out.stdout), pill_release::keys::pinned_root().webauthn_keys().unwrap());
    let out = pr(&dir, None, &["root", "no-test-keys"]);
    assert!(out.status.success(), "the root this build pins: {}", said(&out));
    std::fs::write(dir.join("web.json"), webauthn_root(true).to_json()).unwrap();
    let out = pr(&dir, None, &["webauthn-keys", "--root", "web.json"]);
    assert_eq!(String::from_utf8_lossy(&out.stdout), webauthn_root(true).webauthn_keys().unwrap());
    let out = pr(&dir, None, &["allowed-signers", "--root", "web.json"]);
    assert!(out.status.success() && out.stdout.is_empty(), "{}", said(&out));
    std::fs::write(dir.join("test.json"), test::root().to_json()).unwrap();
    let mut unmarked = test::root();
    unmarked.test = false;
    std::fs::write(dir.join("unmarked.json"), unmarked.to_json()).unwrap();
    for root in ["web.json", "test.json", "unmarked.json", "missing.json"] {
        assert!(!pr(&dir, None, &["root", "no-test-keys", "--root", root]).status.success(), "{root}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// `sign --unsigned`: `sign`'s checks and manifest, for a browser to sign.
#[cfg(unix)]
#[test]
fn an_unsigned_manifest_is_checked_as_a_signed_one_and_then_verifies() {
    use pill_release::trust::Check;
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("unsigned");
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(dir.join("dist")).unwrap();
    std::fs::write(bin.join("gh"), format!("#!/bin/sh\necho \"$*\" >>'{0}/calls'\necho noise\n[ ! -e '{0}/refuse' ]\n", dir.display())).unwrap();
    std::fs::set_permissions(bin.join("gh"), std::fs::Permissions::from_mode(0o755)).unwrap();
    for name in ["pill-v1.2.3-linux-x86_64.tar.gz", "Pill-v1.2.3-macos-universal.dmg", "notes.txt"] {
        std::fs::write(dir.join("dist").join(name), name).unwrap();
    }
    assert!(pr(&dir, None, &["sums", "--dist", "dist"]).status.success());
    std::fs::write(dir.join("root.json"), webauthn_root(true).to_json()).unwrap();
    let commit = "0123456789abcdef0123456789abcdef01234567";
    let base = ["sign", "v1.2.3", "--dist", "dist", "--seq", "4", "--root", "root.json", "--unsigned"];
    let run = |more: &[&str]| pr(&dir, Some(&bin), &[&base[..], more].concat());
    for refused in [&[][..], &["--commit", "0123456"], &["--commit", "0123456789ABCDEF0123456789abcdef01234567"], &["--commit", commit, "--test-key", "primary"], &["--commit", commit, "--key", "k"], &["--commit", commit, "--no-attestation"]] {
        let out = run(refused);
        assert!(!out.status.success(), "{refused:?}: {}", said(&out));
    }
    assert!(!dir.join("calls").exists() && !dir.join("dist/manifest.json").exists(), "refused before anything is asked or written");
    let out = run(&["--commit", commit]);
    assert!(out.status.success(), "{}", said(&out));
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&out.stdout).expect("one JSON answer")["signed"], false);
    // The provenance of every file, the sums and the one the manifest does
    // not name too, and that it is of this commit.
    let calls = std::fs::read_to_string(dir.join("calls")).unwrap();
    assert_eq!(calls.lines().count(), 4, "{calls}");
    for name in ["SHA256SUMS", "notes.txt"] {
        assert!(calls.contains(&format!("attestation verify dist/{name} ")), "{calls}");
    }
    for call in calls.lines() {
        assert!(call.starts_with("attestation verify dist/") && call.ends_with(&format!("--repo pill-tech/pill --signer-workflow pill-tech/pill/.github/workflows/release.yml --source-digest {commit}")), "{call}");
    }
    let bytes = std::fs::read(dir.join("dist/manifest.json")).unwrap();
    assert!(!dir.join("dist/manifest.json.sig").exists());
    let state = TrustState::with_channel_root("stable", webauthn_root(true)).unwrap();
    let sig = sign_webauthn_for_tests(&test::webauthn_primary(), RP, UP | UV, &bytes, MANIFEST_NAMESPACE, true).to_armored();
    let manifest = state.verify(&bytes, std::slice::from_ref(&sig), &Check { channel: "stable", now: 0, current: None, allow_downgrade: false }).unwrap();
    assert_eq!((manifest.commit.as_str(), manifest.artifacts.len(), manifest.manifest_seq), (commit, 2, 4));
    // And by the program every workflow checks it with.
    std::fs::write(dir.join("dist/manifest.json.sig"), sig).unwrap();
    let out = pr(&dir, None, &["verify", "--root", "root.json", "--manifest", "dist/manifest.json", "--artifact", "dist/Pill-v1.2.3-macos-universal.dmg"]);
    assert!(out.status.success(), "{}", said(&out));
    // The bundle the draft carries must be of these very sums.
    std::fs::write(dir.join("dist/slsa-provenance.sigstore.json"), "{}").unwrap();
    std::fs::remove_file(dir.join("calls")).unwrap();
    assert!(run(&["--commit", commit]).status.success());
    let calls = std::fs::read_to_string(dir.join("calls")).unwrap();
    assert_eq!(calls.lines().count(), 5, "{calls}");
    assert!(calls.lines().any(|c| c.starts_with("attestation verify dist/SHA256SUMS ") && c.ends_with(&format!("--source-digest {commit} --bundle dist/slsa-provenance.sigstore.json"))), "{calls}");
    // One artifact with no provenance stops it.
    std::fs::write(dir.join("refuse"), "").unwrap();
    std::fs::remove_file(dir.join("dist/manifest.json")).unwrap();
    assert!(!run(&["--commit", commit]).status.success());
    assert!(!dir.join("dist/manifest.json").exists());
    let _ = std::fs::remove_dir_all(dir);
}
