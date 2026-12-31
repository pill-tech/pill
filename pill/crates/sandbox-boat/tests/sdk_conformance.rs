//! v1.2 `create --size`, and the SDK's conformance checks every provider
//! passes, run against `pill-sandbox-boat` and a stand-in boat.dev.

use pill_sandbox_sdk::testing::{conformance, MockApi, Plugin, Reply};
use serde_json::json;

const KEY: &str = "boat_sdk_test_1a2b3c4d";

/// A boat.dev that makes running sandboxes and runs every command.
fn boat() -> (MockApi, Plugin) {
    let mock = MockApi::start(|req| match (req.method.as_str(), req.path()) {
        ("POST", "/sandboxes") => Reply::json(201, json!({ "id": "sbx_new", "state": "running" })),
        ("POST", p) if p.ends_with("/commands") => Reply::json(200, json!({ "exitCode": 0, "stdout": "", "stderr": "" })),
        ("GET", "/sandboxes/sbx_1") => Reply::json(200, json!({ "id": "sbx_1", "state": "running" })),
        _ => Reply::error(404, "sandbox_not_found", "no such sandbox"),
    });
    let plugin = Plugin::new(env!("CARGO_BIN_EXE_pill-sandbox-boat")).env("BOAT_API_URL", &mock.url).env("PILL_SANDBOX_BOAT_POLL_MS", "10").secret("BOAT_API_KEY", KEY);
    (mock, plugin)
}

fn made(mock: &MockApi) -> serde_json::Value {
    mock.seen().into_iter().rev().find(|r| r.method == "POST" && r.path() == "/sandboxes").expect("a create").body
}

#[test]
fn create_takes_a_size_which_wins_over_the_image() {
    let (mock, plugin) = boat();
    for (image, size) in [("pill-rust", "large"), ("small", "xlarge"), ("default", "small"), ("large", "default")] {
        let out = plugin.run(&["create", "--image", image, "--thread", "thr_s", "--size", size]);
        assert_eq!((out.code, out.json["state"].as_str(), out.json["image"].as_str()), (0, Some("running"), Some(size)), "{image} {size}: {}", out.stdout);
        assert_eq!(made(&mock)["type"], size, "{image} {size}");
    }
    // From a warm base, `--size default` is asked as any size is; with no
    // `--size` it is the base's own.
    plugin.run(&["create", "--image", "default", "--thread", "thr_b", "--from", "pill-base", "--size", "default"]);
    assert_eq!((&made(&mock)["type"], &made(&mock)["from"]), (&"default".into(), &"pill-base".into()));
    plugin.run(&["create", "--image", "default", "--thread", "thr_b", "--from", "pill-base"]);
    assert!(made(&mock).get("type").is_none(), "{}", made(&mock));
    plugin.run(&["create", "--image", "default", "--thread", "thr_b", "--from", "pill-base", "--size", "small"]);
    assert_eq!(made(&mock)["type"], "small");
}

#[test]
fn a_size_boat_dev_has_not_is_refused_before_anything_is_asked() {
    let (mock, plugin) = boat();
    for size in ["medium", "LARGE", "", "16c32g", "-x"] {
        let out = plugin.run(&["create", "--image", "default", "--thread", "t", "--size", size]);
        assert_eq!((out.code, out.error_code()), (2, Some("invalid_input")), "{size:?}: {}", out.stdout);
        assert!(out.json["error"]["message"].as_str().unwrap().contains("small, default, large, xlarge"));
    }
    for args in [vec!["create", "--image", "default", "--thread", "t", "--size"], vec!["create", "--image", "default", "--thread", "t", "--size", "small", "--size", "large"]] {
        let out = plugin.run(&args);
        assert_eq!((out.code, out.error_code()), (2, Some("bad_args")), "{args:?}: {}", out.stdout);
    }
    assert!(mock.seen().is_empty(), "{:?}", mock.seen());
}

#[test]
fn describe_says_the_sizes_create_takes() {
    let (_mock, plugin) = boat();
    let out = plugin.run(&["describe"]);
    let sizes: Vec<&str> = out.json["resources"]["sizes"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(sizes, ["small", "default", "large", "xlarge"]);
    assert!(out.json["create"].as_array().unwrap().contains(&json!("size")));
}

#[test]
fn boat_passes_the_sdk_conformance_checks() {
    let (mock, plugin) = boat();
    conformance::ids_are_checked_first(&plugin, &mock, &["status", "stop", "kill", "destroy", "resume", "exec", "sync", "endpoint"]);
    // boat.dev says its own codes for 402 and 429 (`v12_codes: false`).
    conformance::refusals_are_json(&plugin, &mock, &["status", "--", "sbx_1"], false);
    conformance::broken_answers_are_json(&plugin, &mock, &["status", "--", "sbx_1"]);
    conformance::no_secret_is_echoed(&plugin, &mock, &["status", "--", "sbx_1"]);
    conformance::no_secret_is_echoed(&plugin, &mock, &["create", "--image", "default", "--thread", "t"]);
    conformance::answers_within_its_time(&plugin, &mock, &["resume", "--", "sbx_1"], 5);
}
