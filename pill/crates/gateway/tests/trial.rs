//! A key tried at its address before its account is added: listed, or
//! where the address has no list, one smallest request; refused with the
//! reason, and never the key in it.
//!
//! The provider is a stand-in and the keys are made up.

mod common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::*;
use pill_gateway::error::Origin;
use pill_gateway::hub::{KeyIn, Secret};
use pill_gateway::trial::{Refused, Trial, Tried, Trier};
use serde_json::Value;

const KEY: &str = "made-up-key-0123456789abcdef";

fn trier() -> Trier {
    Trier::new(&[], Duration::from_secs(2), Duration::from_secs(5)).unwrap()
}

fn trial(format: &str, address: String, models: &[&str]) -> Trial {
    Trial {
        format: format.into(),
        address,
        key: Secret::new(KEY),
        key_in: None,
        models: models.iter().map(|m| (*m).to_owned()).collect(),
        list_path: None,
    }
}

fn at(provider: &Standin) -> String {
    format!("http://{}", provider.addr)
}

fn list(ids: &[&str]) -> Vec<u8> {
    let data: Vec<Value> = ids
        .iter()
        .map(|id| serde_json::json!({"id": id, "object": "model"}))
        .collect();
    serde_json::to_vec(&serde_json::json!({"object": "list", "data": data})).unwrap()
}

fn error(message: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({"error": {"message": message, "type": "x"}})).unwrap()
}

/// The key, where the stand-in found it.
fn key_seen(seen: &Seen, header: &str) -> Option<String> {
    let value = seen.header(header)?;
    Some(value.strip_prefix("Bearer ").unwrap_or(value).to_owned())
}

#[test]
fn a_key_that_lists_its_models_is_taken_and_says_what_is_missing() {
    let provider = Standin::start(|seen, _| {
        if key_seen(seen, "authorization").as_deref() == Some(KEY) {
            vec![Step::Whole(200, json(), list(&["small-one", "large-one"]))]
        } else {
            vec![Step::Whole(401, json(), error("no key"))]
        }
    });
    let tried = run(trier().try_key(&trial(
        "responses",
        at(&provider),
        &["small-one", "other-one"],
    )));
    let Ok(Tried::Listed { models, missing, found }) = tried else { panic!("{tried:?}") };
    assert_eq!(models, ["small-one", "large-one"]);
    assert_eq!(missing, ["other-one"]);
    assert_eq!(found.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["small-one", "large-one"]);
    let seen = provider.seen();
    assert_eq!(seen.len(), 1, "one request, the list");
    assert_eq!(seen[0].method, "GET");
    assert_eq!(seen[0].path, "/v1/models");
}

/// Meta's API is tried at `/muse-code/models` (its `/v1/models` never
/// answers): listed, with the models it hides left out, and nothing else
/// sent. A list path that is not a path sends nothing.
#[test]
fn a_meta_key_is_tried_at_its_own_list_path() {
    let provider = Standin::start(|seen, _| {
        if seen.path != "/muse-code/models" {
            return vec![Step::Whole(404, json(), error("not here"))];
        }
        if key_seen(seen, "authorization").as_deref() != Some(KEY) {
            return vec![Step::Whole(401, json(), error("Invalid or expired API key"))];
        }
        let body = serde_json::json!({"object": "list", "data": [
            {"id": "muse-wonder-1.0", "metadata": {"muse-code": {"name": "Muse Wonder 1.0", "is_hidden": false, "reasoning": true, "tool_call": true, "limit": {"context": 1_007_997, "output": 128_000}}}},
            {"id": "assetgen-image-2", "metadata": {"muse-code": {"is_hidden": true}}},
        ]});
        vec![Step::Whole(200, json(), serde_json::to_vec(&body).unwrap())]
    });
    let mut meta = trial("responses", at(&provider), &["muse-wonder-1.0", "muse-spark-1.3"]);
    meta.list_path = Some(pill_gateway::trial::META_LIST_PATH.into());
    let tried = run(trier().try_key(&meta));
    let Ok(Tried::Listed { models, missing, found }) = tried else { panic!("{tried:?}") };
    assert_eq!(models, ["muse-wonder-1.0"]);
    assert_eq!(missing, ["muse-spark-1.3"]);
    assert_eq!((found[0].context_window, found[0].max_output_tokens), (Some(1_007_997), Some(128_000)));
    let seen = provider.seen();
    assert_eq!(seen.len(), 1, "one request, the list");
    assert_eq!((seen[0].method.as_str(), seen[0].path.as_str()), ("GET", "/muse-code/models"));

    // A base URL given with `/v1` (a custom provider at `https://api.meta.ai/v1`): the list is still asked at the
    // origin's root, never under `/v1`, where Meta's catch-all never answers.
    let mut under_v1 = meta.clone();
    under_v1.address = format!("{}/v1", at(&provider));
    let Ok(Tried::Listed { models, .. }) = run(trier().try_key(&under_v1)) else { panic!("not listed under /v1") };
    assert_eq!(models, ["muse-wonder-1.0"]);
    let seen = provider.seen();
    assert_eq!((seen.len(), seen[1].method.as_str(), seen[1].path.as_str()), (2, "GET", "/muse-code/models"));

    // A wrong key: refused as the key's fault.
    let mut wrong = meta.clone();
    wrong.key = Secret::new("another-made-up-key-9876543210");
    let Err(refused) = run(trier().try_key(&wrong)) else { panic!("taken") };
    assert_eq!(refused.status, Some(401));
    assert!(refused.reason.contains("Invalid or expired API key"), "{refused:?}");

    // Not a path: nothing sent.
    let before = provider.seen().len();
    let mut odd = meta.clone();
    odd.list_path = Some("https://elsewhere.example/models".into());
    let Err(refused) = run(trier().try_key(&odd)) else { panic!("taken") };
    assert_eq!(refused.origin, Origin::Gateway);
    assert_eq!(provider.seen().len(), before, "nothing was sent");
}

#[test]
fn each_format_puts_the_key_where_its_addresses_look_and_an_account_may_say_otherwise() {
    let provider = Standin::start(|_, _| vec![Step::Whole(200, json(), list(&["small-one"]))]);
    let trier = trier();
    run(async {
        assert!(trier
            .try_key(&trial("messages", at(&provider), &[]))
            .await
            .is_ok());
        let mut own = trial("responses", at(&provider), &[]);
        own.key_in = Some(KeyIn::Header("x-made-up-key".into()));
        assert!(trier.try_key(&own).await.is_ok());
    });
    let seen = provider.seen();
    // The messages format: its own header, its version, one long page.
    assert_eq!(seen[0].path, "/v1/models?limit=1000");
    assert_eq!(key_seen(&seen[0], "x-api-key").as_deref(), Some(KEY));
    assert_eq!(seen[0].header("authorization"), None);
    assert!(seen[0].header("anthropic-version").is_some());
    // An account's own header, and nothing else holds the key.
    assert_eq!(key_seen(&seen[1], "x-made-up-key").as_deref(), Some(KEY));
    assert_eq!(seen[1].header("authorization"), None);
    assert_eq!(seen[1].header("anthropic-version"), None);
}

#[test]
fn an_address_with_a_path_of_its_own_is_called_under_it() {
    let provider = Standin::start(|_, _| vec![Step::Whole(200, json(), list(&["small-one"]))]);
    let address = format!("{}/through/a-proxy/", at(&provider));
    let tried = run(trier().try_key(&trial("responses", address, &["small-one"])));
    assert!(tried.is_ok(), "{tried:?}");
    assert_eq!(provider.seen()[0].path, "/through/a-proxy/v1/models");
}

#[test]
fn a_refused_key_gives_the_providers_reason_and_never_the_key() {
    let provider = Standin::start(|_, _| {
        vec![Step::Whole(
            401,
            json(),
            error(&format!("Incorrect key provided: {KEY}. Check it.")),
        )]
    });
    let refused =
        run(trier().try_key(&trial("responses", at(&provider), &["small-one"]))).unwrap_err();
    assert_eq!(refused.status, Some(401));
    assert_eq!(refused.origin, Origin::Provider);
    assert!(!refused.later);
    assert!(refused
        .reason
        .starts_with("the key was refused (401): Incorrect key provided"));
    assert!(!refused.reason.contains(KEY), "{}", refused.reason);
    assert!(!format!("{refused:?}").contains(KEY));
    assert!(!serde_json::to_string(&refused).unwrap().contains(KEY));
    // A refused list is the answer: no request to a model follows.
    assert_eq!(provider.seen().len(), 1);
}

#[test]
fn where_the_address_has_no_list_one_smallest_request_is_made() {
    let provider = Standin::start(|seen, _| match seen.path.as_str() {
        "/v1/models" | "/v1/models?limit=1000" => {
            vec![Step::Whole(404, json(), error("no such path"))]
        }
        _ => vec![Step::Whole(
            200,
            json(),
            br#"{"id":"r1","output":[]}"#.to_vec(),
        )],
    });
    let trier = trier();
    let (responses, messages) = run(async {
        (
            trier
                .try_key(&trial(
                    "responses",
                    at(&provider),
                    &["small-one", "large-one"],
                ))
                .await,
            trier
                .try_key(&trial("messages", at(&provider), &["small-one"]))
                .await,
        )
    });
    let answered = Ok(Tried::Answered {
        model: "small-one".into(),
    });
    assert_eq!(responses, answered);
    assert_eq!(messages, answered);
    let seen = provider.seen();
    assert_eq!(seen.len(), 4, "a list and one request, for each");
    assert_eq!(
        (seen[1].method.as_str(), seen[1].path.as_str()),
        ("POST", "/v1/responses")
    );
    let body: Value = serde_json::from_slice(&seen[1].body).unwrap();
    assert_eq!(body["model"], "small-one");
    assert_eq!(body["max_output_tokens"], 16);
    assert!(body.get("stream").is_none());
    assert_eq!(key_seen(&seen[1], "authorization").as_deref(), Some(KEY));
    assert_eq!(seen[3].path, "/v1/messages");
    let body: Value = serde_json::from_slice(&seen[3].body).unwrap();
    assert_eq!(body["max_tokens"], 1);
    assert_eq!(key_seen(&seen[3], "x-api-key").as_deref(), Some(KEY));
}

#[test]
fn an_answer_to_the_list_that_is_not_a_list_is_tried_with_one_request() {
    let provider = Standin::start(|seen, _| match seen.method.as_str() {
        "GET" => vec![Step::Whole(
            200,
            vec![("content-type", "text/html".into())],
            b"<html>welcome</html>".to_vec(),
        )],
        _ => vec![Step::Whole(
            400,
            json(),
            error("model `small-one` does not exist"),
        )],
    });
    let refused =
        run(trier().try_key(&trial("responses", at(&provider), &["small-one"]))).unwrap_err();
    assert_eq!(refused.status, Some(400));
    assert_eq!(refused.origin, Origin::Provider);
    assert!(!refused.later && !refused.wants_model() && refused.model);
    assert_eq!(
        refused.reason,
        "the address refused the request (400): model `small-one` does not exist"
    );
    assert_eq!(provider.seen().len(), 2);
}

/// A model turned down is told apart from an address that serves none: a
/// page not found, whatever it is written in, is the address's.
#[test]
fn a_model_turned_down_is_not_an_address_that_serves_none() {
    let said = |body: &str| body.as_bytes().to_vec();
    for (status, kind, body, model) in [
        (404, json(), error("The model `small-one` does not exist"), true),
        (404, json(), said(r#"{"error":{"message":"not here","code":"model_not_found"}}"#), true),
        (404, json(), said(r#"{"type":"error","error":{"type":"not_found_error","message":"small-one"}}"#), true),
        (422, json(), error("unknown"), true),
        (400, json(), said(r#"{"detail":"no such deployment"}"#), true),
        (404, json(), said(r#"{"error":"Not Found"}"#), false),
        (404, json(), said("{}"), false),
        (404, vec![("content-type", "text/html".into())], said("<h1>no model here</h1>"), false),
        (400, vec![("content-type", "text/html".into())], said("<h1>Bad Request</h1>"), false),
        (405, json(), error("the model"), false),
        (401, json(), error("the model"), false),
        (500, json(), error("the model"), false),
    ] {
        let (kind, answer) = (kind.clone(), body.clone());
        let provider = Standin::start(move |seen, _| match seen.method.as_str() {
            "GET" => vec![Step::Whole(404, json(), Vec::new())],
            _ => vec![Step::Whole(status, kind.clone(), answer.clone())],
        });
        let refused = run(trier().try_key(&trial("responses", at(&provider), &["small-one"]))).unwrap_err();
        assert_eq!((refused.status, refused.model), (Some(status), model), "{status} {}", String::from_utf8_lossy(&body));
        assert!(!refused.wants_model());
    }
}

#[test]
fn no_list_and_no_model_named_is_refused_with_one_request_made() {
    let provider = Standin::start(|_, _| vec![Step::Whole(405, json(), Vec::new())]);
    let refused = run(trier().try_key(&trial("responses", at(&provider), &[]))).unwrap_err();
    assert_eq!(refused.origin, Origin::Gateway);
    assert!(
        refused.reason.contains("names no model"),
        "{}",
        refused.reason
    );
    assert!(refused.wants_model() && !refused.later);
    assert_eq!(provider.seen().len(), 1);
}

#[test]
fn busy_or_failing_addresses_may_be_tried_later_and_wrong_ones_not() {
    for (status, later) in [
        (429, true),
        (500, true),
        (503, true),
        (403, false),
        (400, false),
    ] {
        let provider = Standin::start(move |_, _| vec![Step::Whole(status, json(), error("said"))]);
        let refused =
            run(trier().try_key(&trial("responses", at(&provider), &["small-one"]))).unwrap_err();
        assert_eq!(refused.status, Some(status));
        assert_eq!(refused.later, later, "{status}");
        assert!(
            refused.reason.ends_with(&format!("({status}): said")),
            "{}",
            refused.reason
        );
    }
}

#[test]
fn an_address_that_does_not_answer_is_given_up_on_in_time() {
    // Nobody listens here: its port held, so no other test can take it.
    let closed = Held::port();
    let address = format!("http://{}", closed.addr());
    let refused = run(trier().try_key(&trial("responses", address, &["small-one"]))).unwrap_err();
    assert_eq!(
        refused,
        Refused {
            reason: "the address could not be reached".into(),
            status: None,
            origin: Origin::Gateway,
            later: true,
            model: false,
        }
    );

    // It takes the connection and says nothing.
    let silent = Standin::start(|_, _| vec![Step::Hang]);
    let short = Trier::new(&[], Duration::from_secs(1), Duration::from_millis(600)).unwrap();
    let began = Instant::now();
    let refused = run(short.try_key(&trial("responses", at(&silent), &["small-one"]))).unwrap_err();
    let took = began.elapsed();
    assert!(refused.later);
    assert!(
        refused.reason.contains("did not answer in 0.6 s"),
        "{}",
        refused.reason
    );
    assert!(took < Duration::from_secs(3), "{took:?}");

    // It answers without end: read only so far, and given up on in time.
    let endless = Standin::start(|_, _| {
        vec![
            Step::Head(200, json()),
            Step::Forever(vec![b' '; 64 * 1024], 1),
        ]
    });
    let began = Instant::now();
    let refused =
        run(short.try_key(&trial("responses", at(&endless), &["small-one"]))).unwrap_err();
    assert!(refused.later, "{refused:?}");
    assert!(began.elapsed() < Duration::from_secs(3));
}

#[test]
fn what_cannot_be_tried_is_refused_with_nothing_sent() {
    let provider = Standin::start(|_, _| vec![Step::Whole(200, json(), list(&[]))]);
    let trier = trier();
    run(async {
        let refused = trier
            .try_key(&trial("unheard-of", at(&provider), &[]))
            .await
            .unwrap_err();
        assert!(refused.reason.contains("no format named `unheard-of`"));
        let refused = trier
            .try_key(&trial("responses", format!("ftp://{}", provider.addr), &[]))
            .await
            .unwrap_err();
        assert!(refused.reason.contains("http:// or https://"));
        let mut bad = trial("responses", at(&provider), &[]);
        bad.key = Secret::new("a key\nwith a line in it");
        let refused = trier.try_key(&bad).await.unwrap_err();
        assert!(
            refused.reason.contains("nothing was sent"),
            "{}",
            refused.reason
        );
        assert!(!refused.later);
    });
    assert!(provider.seen().is_empty());
}

// ----------------------------------------------------------------------- TLS

fn room(name: &str) -> PathBuf {
    let dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("trial-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A certificate for 127.0.0.1 that signs itself, and its key, in PEM, and
/// the file the certificate is in. A server's certificate (`CA:FALSE`):
/// rustls takes no CA's as a server's.
fn certificate(dir: &Path) -> (Vec<u8>, Vec<u8>, PathBuf) {
    let (pem, key) = self_signed("a stand-in provider", &["127.0.0.1"], CertificateFor::Server);
    let file = dir.join("provider.pem");
    std::fs::write(&file, &pem).unwrap();
    (pem.into_bytes(), key.into_bytes(), file)
}

#[test]
fn over_tls_the_key_goes_only_to_a_certificate_that_is_trusted() {
    let dir = room("tls");
    let (pem, key, file) = certificate(&dir);
    let provider = Standin::start_tls(&pem, &key, |_, _| {
        vec![Step::Whole(200, json(), list(&["small-one"]))]
    });
    let address = format!("https://127.0.0.1:{}", provider.addr.port());

    let refused =
        run(trier().try_key(&trial("responses", address.clone(), &["small-one"]))).unwrap_err();
    assert!(
        refused.reason.contains("TLS handshake"),
        "{}",
        refused.reason
    );
    assert!(refused.reason.contains("nothing was sent"));
    assert!(!refused.later);
    assert!(provider.seen().is_empty(), "the key went nowhere");

    let trusting = Trier::new(&[file], Duration::from_secs(2), Duration::from_secs(5)).unwrap();
    let tried = run(trusting.try_key(&trial("responses", address, &["small-one"])));
    assert!(matches!(tried, Ok(Tried::Listed { .. })), "{tried:?}");
    assert_eq!(provider.seen().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}
