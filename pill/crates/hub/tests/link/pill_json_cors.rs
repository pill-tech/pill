//! A real hub's CORS: any origin may read its token-free `/pill.json` and
//! `/healthz` (app.pill.link's page, and a screen probing its ways to the
//! hub, ask a hub's address for them from their own origin), with no
//! credentials ever allowed; no other answer says anything of CORS, neither
//! the clients' address's other answers nor the node line's authenticated
//! `/fleet/artifact/`.

use crate::common;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use common::{free_port, wait, HubProcess, Scratch};

/// What `address` answers `request`: its head (lower case) and its body.
fn asked(address: &str, request: &str) -> Option<(String, String)> {
    let mut stream = TcpStream::connect_timeout(&address.parse().ok()?, Duration::from_secs(2)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    stream.write_all(request.as_bytes()).ok()?;
    let mut all = Vec::new();
    let _ = stream.read_to_end(&mut all);
    let text = String::from_utf8_lossy(&all).into_owned();
    let (head, body) = text.split_once("\r\n\r\n")?;
    Some((head.to_ascii_lowercase(), body.to_owned()))
}

/// Whether a head holds `line`, whole.
fn has(head: &str, line: &str) -> bool {
    head.split("\r\n").any(|l| l == line)
}

fn request(method: &str, path: &str, extra: &str) -> String {
    format!("{method} {path} HTTP/1.1\r\nhost: hub\r\norigin: https://app.pill.link\r\n{extra}connection: close\r\n\r\n")
}

#[test]
fn only_pill_json_is_readable_from_another_origin_and_never_with_credentials() {
    let scratch = Scratch::new("pill-json-cors");
    let app = scratch.dir.join("app");
    std::fs::create_dir_all(app.join("assets")).unwrap();
    std::fs::write(app.join("index.html"), "<html>").unwrap();
    std::fs::write(app.join("assets/a.js"), "x").unwrap();
    let clients = format!("127.0.0.1:{}", free_port());
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", clients.as_str()), ("PILL_HUB_APP", app.to_str().unwrap())]);
    wait("the clients' address", Duration::from_secs(30), || asked(&clients, &request("GET", "/healthz", "")));

    let (head, body) = asked(&clients, &request("GET", "/pill.json", "")).expect("an answer");
    assert!(head.starts_with("http/1.1 200 "), "{head}");
    assert!(has(&head, "access-control-allow-origin: *"), "{head}");
    assert!(!head.contains("access-control-allow-credentials"), "{head}");
    assert!(!head.contains("set-cookie"), "{head}");
    // Where the feed is and which hub this is (its public `hpk_` key; the
    // relay key only while the relay is on), that it offers the app's
    // languages, and never a token.
    let said: serde_json::Value = serde_json::from_str(&body).expect("JSON");
    let keys: Vec<&str> = said.as_object().expect("an object").keys().map(String::as_str).collect();
    assert_eq!(keys, ["hub_key", "i18n_chinese", "url"], "{body}");
    assert_eq!(said["i18n_chinese"], true, "{body}");
    assert_eq!(said["url"], "/", "{body}");
    assert!(said["hub_key"].as_str().is_some_and(|k| k.starts_with("hpk_") && k.len() == 24), "{body}");

    let (head, _) = asked(&clients, &request("OPTIONS", "/pill.json", "access-control-request-method: GET\r\naccess-control-request-headers: x-probe\r\n")).expect("an answer");
    assert!(head.starts_with("http/1.1 204 "), "{head}");
    assert!(has(&head, "access-control-allow-origin: *"), "{head}");
    assert!(has(&head, "access-control-allow-headers: *"), "{head}");
    assert!(!head.contains("access-control-allow-credentials"), "{head}");
    assert!(!head.split("\r\n").any(|l| l.starts_with("content-type:") || l.starts_with("content-length:")), "a 204 says nothing of content: {head}");

    let (head, _) = asked(&clients, &request("POST", "/pill.json", "")).expect("an answer");
    assert!(head.starts_with("http/1.1 405 ") && has(&head, "allow: get, head, options"), "{head}");

    // A path like it is not it.
    for (method, path, status) in [("GET", "//pill.json", 404), ("GET", "/pill.json/", 404), ("OPTIONS", "//pill.json", 405), ("OPTIONS", "/pill.json/", 405)] {
        let (head, _) = asked(&clients, &request(method, path, "")).expect("an answer");
        assert!(head.starts_with(&format!("http/1.1 {status} ")), "{method} {path} -> {head}");
        assert!(!head.contains("access-control-"), "{method} {path} -> {head}");
    }

    // `/healthz` is read from any origin too, preflight and all.
    let (head, _) = asked(&clients, &request("GET", "/healthz", "")).expect("an answer");
    assert!(has(&head, "access-control-allow-origin: *") && !head.contains("access-control-allow-credentials"), "{head}");
    let (head, _) = asked(&clients, &request("OPTIONS", "/healthz", "access-control-request-method: GET\r\n")).expect("an answer");
    assert!(head.starts_with("http/1.1 204 ") && has(&head, "access-control-allow-origin: *"), "{head}");

    // The clients' address's other answers.
    for (method, path) in [("GET", "/"), ("GET", "/projects/p1"), ("GET", "/assets/a.js"), ("GET", "/missing.js"), ("POST", "/pill.json"), ("OPTIONS", "/")] {
        let (head, _) = asked(&clients, &request(method, path, "")).expect("an answer");
        assert!(!head.contains("access-control-"), "{method} {path} -> {head}");
    }

    // The node line's authenticated release files: refused without a
    // paired node's key, and nothing of CORS either way.
    let nodes = format!("127.0.0.1:{}", hub.port);
    for auth in ["", "authorization: Pill-Node nod_nobody not-a-key\r\n"] {
        let (head, _) = asked(&nodes, &request("GET", "/fleet/artifact/pill-hub.tar.gz", auth)).expect("an answer");
        assert!(head.starts_with("http/1.1 401 "), "{head}");
        assert!(!head.contains("access-control-"), "{auth:?} -> {head}");
    }
}

/// A screen not paired yet speaks its device's language where the hub offers
/// it: the hub says so beside its key, as every build told nothing does, and
/// one told to leave it out says nothing of it.
#[test]
fn a_hub_that_offers_the_apps_languages_says_so_before_any_pairing() {
    for (told, offers) in [("", true), ("none,i18n_chinese", true), ("-i18n_chinese", false), ("redpill,-i18n_chinese", false)] {
        let scratch = Scratch::new("pill-json-languages");
        let clients = format!("127.0.0.1:{}", free_port());
        let _hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_CLIENTS", clients.as_str()), ("PILL_HUB_FEATURES", told)]);
        wait("the clients' address", Duration::from_secs(30), || asked(&clients, &request("GET", "/healthz", "")));
        let (_, body) = asked(&clients, &request("GET", "/pill.json", "")).expect("an answer");
        let said: serde_json::Value = serde_json::from_str(&body).expect("JSON");
        assert_eq!(said.get("i18n_chinese"), offers.then_some(&serde_json::Value::Bool(true)), "{told}: {body}");
    }
}
