//! What happens before anything of an answer reaches the caller, and how a
//! stream that cannot be finished is ended.
//!
//! - A provider's failure (5xx) goes to another healthy account where one
//!   can serve; with none, it passes through as it came. Never sent again
//!   to the account that failed, unless it is at another address by then,
//!   and never learned against it.
//! - What an address an account has left says or does, late, is not held
//!   against the account where it is now, and lifts nothing held against it
//!   there.
//! - A large request passed on as it arrived cannot be sent again: its 5xx
//!   passes through.
//! - A streamed request's answer head is waited for a shorter while where
//!   another account could serve it; the last account is waited for in full.
//!   Neither that nor a silence is held against the account.
//! - A stream that ends, or is cut, before it says anything is asked of
//!   another account (or once more of the same one), in every format; one
//!   that says nothing twice is a `provider_cut`. An opening that says
//!   nothing for longer than is held back is passed on, byte for byte.
//! - A refusal, or any stop that is not a normal one (the token limit, the
//!   context window), is something said: passed on whole, never sent again.
//! - A cut inside an event before anything was said is never passed off as
//!   an answer.
//! - A chat stream that closes after its finish reason without `[DONE]`
//!   ended whole.
//! - A stream that ends without its terminal event is ended as cut, in every
//!   format, and counted against the account's address where it is still
//!   there.

mod common;

use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use common::*;
use pill_gateway::hub::{AccountView, Credential, CredentialError, Credentials, Ended, Fut, ModelState, Why};
use pill_gateway::memory::MemoryHub;
use pill_gateway::Config;
use pill_proto::AccountState;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// Every byte a script sends in its pieces.
fn sent(steps: &[Step]) -> Vec<u8> {
    steps
        .iter()
        .flat_map(|step| match step {
            Step::Piece(bytes) => bytes.clone(),
            _ => Vec::new(),
        })
        .collect()
}

fn streamed(pieces: Vec<Vec<u8>>) -> Vec<Step> {
    let mut steps = vec![Step::Head(200, event_stream())];
    steps.extend(pieces.into_iter().map(Step::Piece));
    steps.push(Step::End);
    steps
}

fn data(json: &str) -> Vec<u8> {
    format!("data: {json}\n\n").into_bytes()
}

// ------------------------------------------------------------- each format

/// A streamed Chat Completions request.
async fn ask_chat(addr: SocketAddr, token: &str) -> Reply {
    let body = format!(
        r#"{{"model":"{MODEL}","stream":true,"stream_options":{{"include_usage":true}},"messages":[{{"role":"user","content":"a question"}}]}}"#
    );
    let bearer = format!("Bearer {token}");
    let headers = [("authorization", bearer.as_str()), ("content-type", "application/json")];
    ask(addr, "POST", "/v1/chat/completions", &headers, body.as_bytes()).await
}

/// A streamed Gemini API request.
async fn ask_gemini(addr: SocketAddr, token: &str) -> Reply {
    let path = format!("/v1beta/models/{MODEL}:streamGenerateContent?alt=sse");
    let headers = [("x-goog-api-key", token), ("content-type", "application/json")];
    ask(addr, "POST", &path, &headers, br#"{"contents":[{"role":"user","parts":[{"text":"a question"}]}]}"#).await
}

#[derive(Clone, Copy, Debug)]
enum Wire {
    Messages,
    Responses,
    Chat,
    Gemini,
}

impl Wire {
    const ALL: [Wire; 4] = [Wire::Messages, Wire::Responses, Wire::Chat, Wire::Gemini];

    /// The format of an account that serves it.
    fn account_format(self) -> &'static str {
        match self {
            Wire::Messages => "messages",
            Wire::Responses | Wire::Chat => "responses",
            Wire::Gemini => "gemini",
        }
    }

    async fn ask(self, addr: SocketAddr, token: &str) -> Reply {
        match self {
            Wire::Messages => ask_messages(addr, token, true).await,
            Wire::Responses => ask_responses(addr, token, true).await,
            Wire::Chat => ask_chat(addr, token).await,
            Wire::Gemini => ask_gemini(addr, token).await,
        }
    }

    /// A good stream: it says something and ends with its terminal event.
    fn good(self) -> Vec<Step> {
        match self {
            Wire::Messages => messages_stream(),
            Wire::Responses => responses_stream(),
            Wire::Chat => streamed(vec![
                data(r#"{"id":"c1","choices":[{"index":0,"delta":{"role":"assistant","content":""}}]}"#),
                data(r#"{"id":"c1","choices":[{"index":0,"delta":{"content":"an answer that is nobody's business"}}]}"#),
                data(r#"{"id":"c1","choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#),
                data(r#"{"id":"c1","choices":[],"usage":{"prompt_tokens":3,"completion_tokens":5}}"#),
                b"data: [DONE]\n\n".to_vec(),
            ]),
            Wire::Gemini => streamed(vec![
                data(r#"{"candidates":[{"content":{"role":"model","parts":[{"text":"an answer that is nobody's business"}]}}]}"#),
                data(r#"{"candidates":[{"content":{"role":"model","parts":[{"text":"."}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":3,"candidatesTokenCount":5}}"#),
            ]),
        }
    }

    /// Streams that end having said nothing, as providers send them.
    fn empty(self) -> Vec<Vec<Step>> {
        let zero = vec![Step::Head(200, event_stream()), Step::End];
        let comments = streamed(vec![b": ping\n\n".to_vec(), b": keep-alive\n\n".to_vec()]);
        match self {
            Wire::Messages => vec![
                zero,
                comments,
                streamed(vec![
                    event("message_start", r#"{"type":"message_start","message":{"id":"m0","content":[],"usage":{"input_tokens":3,"output_tokens":0}}}"#),
                    event("ping", r#"{"type":"ping"}"#),
                    event("message_stop", r#"{"type":"message_stop"}"#),
                ]),
            ],
            Wire::Responses => vec![
                zero,
                streamed(vec![
                    event("response.created", r#"{"type":"response.created","response":{"id":"r0","output":[]}}"#),
                    event("response.completed", r#"{"type":"response.completed","response":{"id":"r0","output":[],"usage":{"input_tokens":3,"output_tokens":0}}}"#),
                ]),
                // As Codex-size requests are answered: the opening echoes
                // instructions far longer than the head of an event held.
                streamed(vec![
                    event(
                        "response.created",
                        &format!(r#"{{"type":"response.created","response":{{"id":"r0","instructions":"{}","tools":[],"output":[]}}}}"#, "i".repeat(20 * 1024)),
                    ),
                    event("response.completed", r#"{"type":"response.completed","response":{"id":"r0","output":[],"usage":{"input_tokens":3,"output_tokens":0}}}"#),
                ]),
            ],
            Wire::Chat => vec![
                zero,
                streamed(vec![
                    data(r#"{"id":"c0","choices":[{"index":0,"delta":{"role":"assistant"}}]}"#),
                    b"data: [DONE]\n\n".to_vec(),
                ]),
            ],
            Wire::Gemini => vec![
                zero,
                streamed(vec![data(r#"{"candidates":[],"usageMetadata":{"promptTokenCount":3}}"#)]),
            ],
        }
    }

    /// A refusal that says nothing else: passed on whole.
    fn refusal(self) -> Vec<Step> {
        match self {
            Wire::Messages => streamed(vec![
                event("message_start", r#"{"type":"message_start","message":{"id":"m9","content":[],"usage":{"input_tokens":3,"output_tokens":0}}}"#),
                event("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":"refusal"},"usage":{"output_tokens":0}}"#),
                event("message_stop", r#"{"type":"message_stop"}"#),
            ]),
            Wire::Responses => streamed(vec![
                event("response.created", r#"{"type":"response.created","response":{"id":"r9","output":[]}}"#),
                event("response.refusal.delta", r#"{"type":"response.refusal.delta","delta":"I can't help with that."}"#),
                event("response.refusal.done", r#"{"type":"response.refusal.done","refusal":"I can't help with that."}"#),
                event("response.completed", r#"{"type":"response.completed","response":{"id":"r9","output":[{"type":"message","content":[{"type":"refusal","refusal":"I can't help with that."}]}]}}"#),
            ]),
            Wire::Chat => streamed(vec![
                data(r#"{"id":"c9","choices":[{"index":0,"delta":{"role":"assistant"},"finish_reason":"content_filter"}]}"#),
                b"data: [DONE]\n\n".to_vec(),
            ]),
            Wire::Gemini => streamed(vec![data(r#"{"promptFeedback":{"blockReason":"SAFETY"},"usageMetadata":{"promptTokenCount":3}}"#)]),
        }
    }

    /// A stop that says nothing else and is not a normal one: the provider's
    /// last word, passed on whole.
    fn stopped(self) -> Vec<Step> {
        match self {
            Wire::Messages => streamed(vec![
                event("message_start", r#"{"type":"message_start","message":{"id":"m8","content":[],"usage":{"input_tokens":3,"output_tokens":0}}}"#),
                event("message_delta", r#"{"type":"message_delta","delta":{"stop_reason":"model_context_window_exceeded"},"usage":{"output_tokens":0}}"#),
                event("message_stop", r#"{"type":"message_stop"}"#),
            ]),
            Wire::Responses => streamed(vec![
                event("response.created", r#"{"type":"response.created","response":{"id":"r8","output":[]}}"#),
                event("response.incomplete", r#"{"type":"response.incomplete","response":{"id":"r8","output":[],"incomplete_details":{"reason":"max_output_tokens"}}}"#),
            ]),
            Wire::Chat => streamed(vec![
                data(r#"{"id":"c8","choices":[{"index":0,"delta":{"role":"assistant","content":""},"finish_reason":"length"}]}"#),
                b"data: [DONE]\n\n".to_vec(),
            ]),
            // A thinking model whose thoughts used up its output limit.
            Wire::Gemini => streamed(vec![data(
                r#"{"candidates":[{"content":{"role":"model"},"finishReason":"MAX_TOKENS"}],"usageMetadata":{"promptTokenCount":3,"thoughtsTokenCount":1000}}"#,
            )]),
        }
    }

    /// A stream that says something and ends cleanly short of its terminal
    /// event.
    fn short(self) -> Vec<Step> {
        match self {
            Wire::Messages => streamed(vec![
                event("message_start", r#"{"type":"message_start","message":{"id":"m1","content":[]}}"#),
                event("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"half an ans"}}"#),
            ]),
            Wire::Responses => streamed(vec![
                event("response.created", r#"{"type":"response.created","response":{"id":"r1"}}"#),
                event("response.output_text.delta", r#"{"type":"response.output_text.delta","delta":"half an ans"}"#),
            ]),
            Wire::Chat => streamed(vec![data(r#"{"id":"c1","choices":[{"index":0,"delta":{"content":"half an ans"},"finish_reason":null}]}"#)]),
            Wire::Gemini => streamed(vec![data(r#"{"candidates":[{"content":{"parts":[{"text":"half an ans"}]},"finishReason":null}]}"#)]),
        }
    }
}

/// Two accounts that serve `wire`: "a" first, then "b".
fn two(wire: Wire, a: &Standin, b: &Standin, tweak: impl FnOnce(&mut Config)) -> World {
    World::start(
        vec![account("a", wire.account_format(), a.addr), account("b", wire.account_format(), b.addr)],
        tweak,
    )
}

fn nothing_learned(world: &World) {
    world.gateway.flush();
    assert!(world.hub.accounts.learnings().is_empty(), "{:?}", world.hub.accounts.learnings());
    for name in ["a", "b"] {
        if let Some(account) = world.hub.accounts.get(name) {
            assert_eq!(account.state, AccountState::Ok, "{name}");
            assert!(account.locks.is_empty(), "{name}");
        }
    }
}

// ---------------------------------------------------------------- 5xx

#[test]
fn a_server_error_goes_to_another_healthy_account_and_nothing_is_learned() {
    for status in [500u16, 502, 503, 529] {
        let theirs = format!(r#"{{"type":"error","error":{{"type":"api_error","message":"{status} on our side"}}}}"#);
        let a = Standin::start(move |_, _| vec![Step::Whole(status, json(), theirs.clone().into_bytes())]);
        let b = Standin::start(|_, _| messages_whole());
        let world = two(Wire::Messages, &a, &b, |_| {});
        let token = world.thread(1);
        let reply = run(ask_messages(world.addr, &token, false));
        assert_eq!(reply.status, 200, "{status}: {}", reply.text());
        assert!(reply.text().contains("an answer that is nobody's business"), "{status}");
        assert_eq!((a.seen().len(), b.seen().len()), (1, 1), "{status}: each asked once");
        let record = &world.records(1)[0];
        assert_eq!(record.attempts, 2, "{status}");
        assert_eq!(record.account.as_deref(), Some("b"), "{status}");
        assert_eq!(record.moved_from.as_deref(), Some("a"), "{status}");
        assert_eq!(record.ended, Ended::Done, "{status}");
        let moved = world.hub.accounts.bindings().into_iter().last().unwrap();
        assert_eq!((moved.account.as_str(), moved.from.as_deref(), moved.why), ("b", Some("a"), Why::Unreachable), "{status}");
        nothing_learned(&world);
    }
}

/// One name, a model that takes adaptive thinking alone at the first account
/// and one that takes a budget at the second: each is asked its own way, the
/// second as the caller asked.
#[test]
fn a_thinking_budget_changed_for_one_account_goes_to_the_next_as_it_came() {
    let a = Standin::start(|_, _| vec![Step::Whole(503, json(), br#"{"error":"overloaded"}"#.to_vec())]);
    let b = Standin::start(|_, _| messages_whole());
    let named = |name: &str, at: &Standin, there: &str| {
        let mut account = account(name, "messages", at.addr);
        account.models = [("house-large".to_string(), there.to_string())].into();
        account
    };
    let world = World::start(vec![named("a", &a, "anthropic/claude-opus-5.6"), named("b", &b, "claude-sonnet-4-5")], |_| {});
    let bearer = format!("Bearer {}", world.thread(1));
    let body = r#"{"model":"house-large","max_tokens":32000,"thinking":{"type":"enabled","budget_tokens":2048},"messages":[]}"#;
    let headers = [("authorization", bearer.as_str()), ("anthropic-beta", "interleaved-thinking-2025-05-14")];
    let reply = run(ask(world.addr, "POST", "/v1/messages", &headers, body.as_bytes()));
    assert_eq!(reply.status, 200, "{}", reply.text());
    let (first, second) = (&a.seen()[0], &b.seen()[0]);
    assert_eq!(
        String::from_utf8_lossy(&first.body),
        r#"{"model":"anthropic/claude-opus-5.6","max_tokens":32000,"thinking":{"type":"adaptive"},"output_config":{"effort":"low"},"messages":[]}"#
    );
    assert_eq!(first.header("anthropic-beta"), None);
    assert_eq!(String::from_utf8_lossy(&second.body), body.replace("house-large", "claude-sonnet-4-5"));
    assert_eq!(second.header("anthropic-beta"), Some("interleaved-thinking-2025-05-14"));
}

#[test]
fn a_streamed_request_whose_provider_fails_goes_to_another_account_too() {
    let a = Standin::start(|_, _| vec![Step::Whole(503, json(), br#"{"error":"overloaded"}"#.to_vec())]);
    let b = Standin::start(|_, _| messages_stream());
    let world = two(Wire::Messages, &a, &b, |_| {});
    let token = world.thread(1);
    let reply = run(ask_messages(world.addr, &token, true));
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(reply.body(), sent(&messages_stream()));
    assert!(!reply.broken);
    assert_eq!((a.seen().len(), b.seen().len()), (1, 1));
    assert_eq!(world.records(1)[0].ended, Ended::Done);
    nothing_learned(&world);
}

#[test]
fn when_every_account_fails_each_is_asked_once_and_the_last_failure_passes_through() {
    let theirs_a = br#"{"error":{"message":"a broke"}}"#;
    let theirs_b = br#"{"error":{"message":"b is overloaded"}}"#;
    let a = Standin::start(move |_, _| vec![Step::Whole(500, json(), theirs_a.to_vec())]);
    let b = Standin::start(move |_, _| vec![Step::Whole(503, json(), theirs_b.to_vec())]);
    let world = two(Wire::Messages, &a, &b, |_| {});
    let token = world.thread(1);
    let reply = run(ask_messages(world.addr, &token, false));
    assert_eq!(reply.status, 503, "{}", reply.text());
    assert_eq!(reply.body(), theirs_b, "as it came");
    assert_eq!(reply.header("x-pill-origin"), Some("provider"));
    assert_eq!((a.seen().len(), b.seen().len()), (1, 1), "neither was asked twice");
    let record = &world.records(1)[0];
    assert_eq!((record.status, record.attempts), (503, 2));
    nothing_learned(&world);
}

/// pill-router's 502 for a request whose upstream gave an empty completion
/// on every target it tried: the same each time it is sent.
const ROUTER_EMPTY: &[u8] = br#"{"type":"error","error":{"type":"api_error","message":"upstream returned an empty completion on 2 targets; not trying further targets (last: empty completion from upstream (stop_reason=end_turn, output_tokens=4))."}}"#;

/// A 5xx the upstream says is final (`x-should-retry: false`) is its
/// answer to this request, not the account failing: passed on as it came,
/// `x-should-retry: false` with it, never asked of another account, and
/// never held against the account however often it comes.
#[test]
fn a_server_error_the_upstream_says_is_final_is_passed_on_and_never_held_against_the_account() {
    for said in ["false", "False", " FALSE "] {
        let a = Standin::start(move |_, _| {
            let mut head = json();
            head.push(("x-should-retry", said.to_owned()));
            vec![Step::Whole(502, head, ROUTER_EMPTY.to_vec())]
        });
        let b = Standin::start(|_, _| messages_whole());
        let world = two(Wire::Messages, &a, &b, |_| {});
        let token = world.thread(1);
        let rules = pill_gateway::Config::default().rules;
        let times = rules.down_after as usize + 1;
        run(async {
            for n in 0..times {
                let reply = ask_messages(world.addr, &token, false).await;
                assert_eq!(reply.status, 502, "{said:?} #{n}: {}", reply.text());
                assert_eq!(reply.body(), ROUTER_EMPTY, "{said:?} #{n}: as it came");
                assert_eq!(
                    reply.header("x-should-retry").map(str::trim).map(str::to_ascii_lowercase).as_deref(),
                    Some("false"),
                    "{said:?} #{n}"
                );
                assert_eq!(reply.header("x-pill-origin"), Some("provider"), "{said:?} #{n}");
            }
        });
        assert_eq!((a.seen().len(), b.seen().len()), (times, 0), "{said:?}: never failed over");
        for record in world.records(times) {
            assert_eq!((record.status, record.attempts), (502, 1), "{said:?}");
            assert_eq!(record.account.as_deref(), Some("a"), "{said:?}");
            assert!(record.moved_from.is_none(), "{said:?}");
        }
        world.gateway.flush();
        assert_ne!(
            world.hub.reports.state_of(MODEL).map(|state| matches!(state, ModelState::Down { .. })),
            Some(true),
            "{said:?}: held against the account"
        );
        nothing_learned(&world);
    }
}

/// The only account, answering its final 5xx `down_after` times and more,
/// still counts as answering: the model is never down for it. The same
/// failure without the header is held against it as before.
#[test]
fn a_final_server_error_never_takes_the_only_account_down_and_a_plain_one_still_does() {
    for final_word in [true, false] {
        let a = Standin::start(move |_, _| {
            let mut head = json();
            if final_word {
                head.push(("x-should-retry", "false".to_owned()));
            }
            vec![Step::Whole(502, head, ROUTER_EMPTY.to_vec())]
        });
        let world = World::start(vec![account("a", "messages", a.addr)], |_| {});
        let token = world.thread(1);
        let down_after = pill_gateway::Config::default().rules.down_after as usize;
        run(async {
            for n in 0..down_after + 1 {
                let reply = ask_messages(world.addr, &token, false).await;
                assert_eq!(reply.status, 502, "{final_word} #{n}: {}", reply.text());
                if final_word {
                    assert_eq!(reply.body(), ROUTER_EMPTY, "{final_word} #{n}: as it came");
                }
            }
        });
        world.gateway.flush();
        let down = matches!(world.hub.reports.state_of(MODEL), Some(ModelState::Down { .. }));
        assert_eq!(down, !final_word, "{final_word}: {:?}", world.hub.reports.state_of(MODEL));
    }
}

/// A 5xx the upstream says is final that is not pill-router's empty
/// completion (its credit-reservation 503): another healthy account may
/// serve it, so it goes there, and the account that answered it is never
/// held against, however often it does (each thread asks it first). With
/// no other account, it is the answer, `x-should-retry: false` with it.
#[test]
fn a_final_server_error_of_anything_else_goes_to_another_account_and_is_never_held_against_the_first() {
    const RESERVATION: &[u8] = br#"{"type":"error","error":{"type":"api_error","message":"upstream_credit_reservation: could not reserve credits"}}"#;
    let refusing = || {
        Standin::start(|_, _| {
            let mut head = json();
            head.push(("x-should-retry", "false".to_owned()));
            vec![Step::Whole(503, head, RESERVATION.to_vec())]
        })
    };
    let a = refusing();
    let b = Standin::start(|_, _| messages_whole());
    let world = two(Wire::Messages, &a, &b, |_| {});
    let times = pill_gateway::Config::default().rules.down_after + 1;
    run(async {
        for n in 1..=times {
            let token = world.thread(n);
            let reply = ask_messages(world.addr, &token, false).await;
            assert_eq!(reply.status, 200, "#{n}: {}", reply.text());
            assert!(reply.text().contains("an answer that is nobody's business"), "#{n}");
        }
    });
    let times = times as usize;
    assert_eq!((a.seen().len(), b.seen().len()), (times, times), "a asked first every time: never held against");
    for record in world.records(times) {
        assert_eq!((record.attempts, record.account.as_deref(), record.moved_from.as_deref()), (2, Some("b"), Some("a")));
    }
    world.gateway.flush();
    assert_ne!(
        world.hub.reports.state_of(MODEL).map(|state| matches!(state, ModelState::Down { .. })),
        Some(true)
    );
    nothing_learned(&world);

    // The only account: its answer, as it came.
    let only = refusing();
    let world = World::start(vec![account("a", "messages", only.addr)], |_| {});
    let token = world.thread(1);
    let reply = run(ask_messages(world.addr, &token, false));
    assert_eq!(reply.status, 503, "{}", reply.text());
    assert_eq!(reply.body(), RESERVATION);
    assert_eq!(reply.header("x-should-retry"), Some("false"));
    assert_eq!(only.seen().len(), 1);
}

/// A 5xx with `x-should-retry: true`, or none, still goes to another
/// healthy account as before.
#[test]
fn a_server_error_the_upstream_may_retry_still_goes_to_another_account() {
    for said in [Some("true"), None] {
        let a = Standin::start(move |_, _| {
            let mut head = json();
            if let Some(said) = said {
                head.push(("x-should-retry", said.to_owned()));
            }
            vec![Step::Whole(502, head, ROUTER_EMPTY.to_vec())]
        });
        let b = Standin::start(|_, _| messages_whole());
        let world = two(Wire::Messages, &a, &b, |_| {});
        let token = world.thread(1);
        let reply = run(ask_messages(world.addr, &token, false));
        assert_eq!(reply.status, 200, "{said:?}: {}", reply.text());
        assert!(reply.text().contains("an answer that is nobody's business"), "{said:?}");
        assert_eq!((a.seen().len(), b.seen().len()), (1, 1), "{said:?}");
        let record = &world.records(1)[0];
        assert_eq!((record.attempts, record.account.as_deref(), record.moved_from.as_deref()), (2, Some("b"), Some("a")), "{said:?}");
        nothing_learned(&world);
    }
}

/// The sibling an account serving [`MODEL`] serves too, answering while
/// [`MODEL`]'s pool is dry.
const SIBLING: &str = "healthy-one";

/// pill-router's dry-pool 503 for [`MODEL`], its reset within five
/// minutes: no `x-should-retry: false`, a `retry-after`.
const ROUTER_DRY: &[u8] = br#"{"type":"error","error":{"type":"api_error","message":"no capacity for `small-one`: every tier is exhausted or ineligible"}}"#;

/// pill-router's 503s for one model it has no room for while it serves the
/// others (a dry pool, its credit run out, every target failed, every
/// target busy), none with `x-should-retry: false`: in its own words, and
/// with only its `x-pill-router-error` to say what it is.
fn router_model_refusals() -> Vec<(&'static str, Option<&'static str>, &'static [u8])> {
    vec![
        ("dry pool", None, ROUTER_DRY),
        (
            "credit run out",
            Some("upstream_credit_exhausted"),
            br#"{"type":"error","error":{"type":"api_error","message":"upstream credit exhausted"}}"#,
        ),
        (
            "every target failed",
            None,
            br#"{"type":"error","error":{"type":"api_error","message":"every target failed; last error: upstream 529 overloaded"}}"#,
        ),
        (
            "every target busy",
            None,
            br#"{"type":"error","error":{"type":"api_error","message":"every target for `small-one` is at its concurrent session limit; retry shortly"}}"#,
        ),
    ]
}

/// A stand-in that answers [`SIBLING`] and refuses [`MODEL`] with `body`
/// (`retry-after: 120`, `x-pill-router-error` if given).
fn router_dry_for_model(error: Option<&'static str>, body: &'static [u8]) -> Standin {
    Standin::start(move |seen, _| {
        if String::from_utf8_lossy(&seen.body).contains(SIBLING) {
            return messages_whole();
        }
        let mut head = json();
        head.push(("retry-after", "120".to_owned()));
        if let Some(error) = error {
            head.push(("x-pill-router-error", error.to_owned()));
        }
        vec![Step::Whole(503, head, body.to_vec())]
    })
}

async fn ask_sibling(addr: SocketAddr, token: &str) -> Reply {
    let body = messages_body(SIBLING, false);
    let bearer = format!("Bearer {token}");
    let headers = [("authorization", bearer.as_str()), ("content-type", "application/json")];
    ask(addr, "POST", "/v1/messages", &headers, body.as_bytes()).await
}

fn is_down(world: &World, model: &str) -> bool {
    world.gateway.flush();
    matches!(world.hub.reports.state_of(model), Some(ModelState::Down { .. }))
}

/// pill-router's 503 for one model it has no room for is its answer, not
/// its account failing: the only account that serves the model is never
/// counted down however often it comes, the caller is given the router's
/// own 503 (its `retry-after` with it, never the gateway's "not
/// answering"), and the model's sibling on the same account is served
/// throughout.
#[test]
fn a_router_503_for_one_model_never_takes_its_account_down_for_it_or_its_sibling() {
    for (what, error, body) in router_model_refusals() {
        let a = router_dry_for_model(error, body);
        let mut only = account("a", "messages", a.addr);
        only.models.insert(SIBLING.to_owned(), format!("{SIBLING}-at-a"));
        let world = World::start(vec![only], |_| {});
        let token = world.thread(1);
        let times = pill_gateway::Config::default().rules.down_after as usize + 2;
        run(async {
            // Back to back, nothing served between: each refusal in a row
            // would count towards `down_after` were it held against the
            // account.
            for n in 0..times {
                let reply = ask_messages(world.addr, &token, false).await;
                assert_eq!(reply.status, 503, "{what} #{n}: {}", reply.text());
                assert_eq!(reply.body(), body, "{what} #{n}: as it came");
                assert!(!reply.text().contains("is not answering right now"), "{what} #{n}: {}", reply.text());
                assert_eq!(reply.header("retry-after"), Some("120"), "{what} #{n}");
                assert_eq!(reply.header("x-pill-origin"), Some("provider"), "{what} #{n}");
            }
        });
        assert_eq!(a.seen().len(), times, "{what}: every request sent, none refused by the gateway");
        world.gateway.flush();
        let told: Vec<(String, ModelState)> = world.hub.reports.states.lock().unwrap().clone();
        assert!(
            !told.iter().any(|(model, state)| (model == MODEL || model == SIBLING) && matches!(state, ModelState::Down { .. })),
            "{what}: a model was told down: {told:?}"
        );
        assert!(!is_down(&world, MODEL), "{what}: {:?}", world.hub.reports.state_of(MODEL));
        assert!(!is_down(&world, SIBLING), "{what}: {:?}", world.hub.reports.state_of(SIBLING));

        // The sibling on the same account is served after them.
        let sibling = run(ask_sibling(world.addr, &token));
        assert_eq!(sibling.status, 200, "{what}: {}", sibling.text());
        assert!(sibling.text().contains("an answer that is nobody's business"), "{what}");
        assert_eq!(a.seen().len(), times + 1, "{what}");
        nothing_learned(&world);
    }
}

/// The same 503 where another healthy account serves the model: the
/// request goes there, and the router's account is never held against
/// (each thread asks it first).
#[test]
fn a_router_503_for_one_model_goes_to_another_account_and_the_first_stays_asked_first() {
    for (what, error, body) in router_model_refusals() {
        let a = router_dry_for_model(error, body);
        let b = Standin::start(|_, _| messages_whole());
        let world = two(Wire::Messages, &a, &b, |_| {});
        let times = pill_gateway::Config::default().rules.down_after + 1;
        run(async {
            for n in 1..=times {
                let token = world.thread(n);
                let reply = ask_messages(world.addr, &token, false).await;
                assert_eq!(reply.status, 200, "{what} #{n}: {}", reply.text());
                assert!(reply.text().contains("an answer that is nobody's business"), "{what} #{n}");
            }
        });
        let times = times as usize;
        assert_eq!((a.seen().len(), b.seen().len()), (times, times), "{what}: a asked first every time");
        for record in world.records(times) {
            assert_eq!((record.attempts, record.account.as_deref(), record.moved_from.as_deref()), (2, Some("b"), Some("a")), "{what}");
        }
        nothing_learned(&world);
    }
}

/// A plain 503 (an overload, not pill-router's word for one model), with no
/// `x-should-retry: false`, a `retry-after` or not, is still the account
/// failing: `down_after` of them take the only account down.
#[test]
fn a_plain_503_still_takes_the_only_account_down() {
    for retry_after in [None, Some("120")] {
        let a = Standin::start(move |_, _| {
            let mut head = json();
            if let Some(after) = retry_after {
                head.push(("retry-after", after.to_owned()));
            }
            vec![Step::Whole(503, head, br#"{"error":{"message":"overloaded"}}"#.to_vec())]
        });
        let world = World::start(vec![account("a", "messages", a.addr)], |_| {});
        let token = world.thread(1);
        let down_after = pill_gateway::Config::default().rules.down_after as usize;
        run(async {
            for n in 0..down_after {
                let reply = ask_messages(world.addr, &token, false).await;
                assert_eq!(reply.status, 503, "{retry_after:?} #{n}: {}", reply.text());
            }
        });
        assert!(is_down(&world, MODEL), "{retry_after:?}: {:?}", world.hub.reports.state_of(MODEL));
    }
}

// ------------------------------------------ an account moved as it is asked

/// A world whose one account, "a", is at a stand-in that answers each
/// request as `script` says, by its number. On the `leaves`th it moves "a"
/// to `new` before it answers: what it says then is of an address the
/// account has left.
fn leaving(new: &Standin, leaves: usize, tweak: impl FnOnce(&mut Config), script: impl Fn(usize) -> Vec<Step> + Send + Sync + 'static) -> (World, Standin) {
    let hub = MemoryHub::default();
    let (at_old, to) = (hub.accounts.clone(), account("a", "messages", new.addr).address);
    let old = Standin::start(move |_, n| {
        if n == leaves {
            at_old.change("a", |row| row.address = to.clone());
        }
        script(n)
    });
    let world = World::start_with(hub, vec![account("a", "messages", old.addr)], tweak, |hub| hub.hub());
    (world, old)
}

fn refuses(status: u16) -> Vec<Step> {
    vec![Step::Whole(status, json(), br#"{"error":{"message":"not here"}}"#.to_vec())]
}

/// A single failure takes the account down, and no probe brings it back.
fn down_at_once(attempts: u32) -> impl FnOnce(&mut Config) {
    move |c| {
        c.rules.down_after = 1;
        c.rules.attempts = attempts;
        c.rules.probe_down_ms = 0;
    }
}

/// No model was ever said to be down.
fn never_down(world: &World, what: &str) {
    world.gateway.flush();
    let told = world.hub.reports.states.lock().unwrap().clone();
    assert!(!told.iter().any(|(_, state)| matches!(state, ModelState::Down { .. })), "{what}: {told:?}");
}

/// A refusal from the address an account left locks nothing, counts for
/// nothing and asks for no reading of its limits: the request is served
/// where the account is now. Each status has a test of its own, as each is
/// held against an account in its own way.
fn a_late_refusal_is_not_held_against_it(status: u16) {
    let new = Standin::start(|_, _| messages_whole());
    let (world, old) = leaving(&new, 0, |_| {}, move |_| refuses(status));
    let token = world.thread(1);
    let reply = run(ask_messages(world.addr, &token, false));
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!((old.seen().len(), new.seen().len()), (1, 1));
    nothing_learned(&world);
    let stale = world.hub.reports.stale.lock().unwrap().clone();
    assert!(stale.is_empty(), "{stale:?}");
}

#[test]
fn a_late_429_from_the_address_an_account_left_is_not_held_against_it() {
    a_late_refusal_is_not_held_against_it(429);
}

#[test]
fn a_late_402_from_the_address_an_account_left_is_not_held_against_it() {
    a_late_refusal_is_not_held_against_it(402);
}

#[test]
fn a_late_401_from_the_address_an_account_left_is_not_held_against_it() {
    a_late_refusal_is_not_held_against_it(401);
}

/// A 5xx from the address an account left is not counted against its new
/// one, here where a single failure would take it down, and the request is
/// served there. With no send left, the 5xx is the answer, as it came.
#[test]
fn a_late_server_error_from_the_address_an_account_left_is_not_counted_against_it() {
    for (attempts, status) in [(3, 200), (1, 500)] {
        let new = Standin::start(|_, _| messages_whole());
        let tweak = move |c: &mut Config| {
            c.rules.down_after = 1;
            c.rules.attempts = attempts;
        };
        let (world, old) = leaving(&new, 0, tweak, |_| refuses(500));
        let token = world.thread(1);
        let reply = run(ask_messages(world.addr, &token, false));
        assert_eq!(reply.status, status, "{attempts}: {}", reply.text());
        assert_eq!((old.seen().len(), new.seen().len()), (1, attempts.min(2) as usize - 1), "{attempts}");
        nothing_learned(&world);
        let told = world.hub.reports.states.lock().unwrap().clone();
        assert!(!told.iter().any(|(_, state)| matches!(state, ModelState::Down { .. })), "{attempts}: {told:?}");
    }
}

/// An account counted as not answering is refused by the address it is
/// leaving: that address answered, so its model is told up again there and
/// then, with no later request to do it.
#[test]
fn a_refusal_as_an_account_moves_still_tells_its_model_is_up_again() {
    for status in [401u16, 402, 429] {
        let new = Standin::start(|_, _| messages_whole());
        let tweak = |c: &mut Config| {
            c.rules.down_after = 1;
            c.rules.attempts = 1;
            c.rules.probe_down_ms = 0;
        };
        let (world, old) = leaving(&new, 1, tweak, move |n| refuses(if n == 0 { 500 } else { status }));
        let token = world.thread(1);
        assert_eq!(run(ask_messages(world.addr, &token, false)).status, 500, "{status}");
        assert!(is_down(&world, MODEL), "{status}: {:?}", world.hub.reports.state_of(MODEL));
        assert_eq!(run(ask_messages(world.addr, &token, false)).status, status);
        assert_eq!((old.seen().len(), new.seen().len()), (2, 0), "{status}");
        world.gateway.flush();
        assert_eq!(world.hub.reports.state_of(MODEL), Some(ModelState::Up), "{status}");
        nothing_learned(&world);
    }
}

/// A connection cut by the address an account left, before its answer or
/// partway through a stream, ends the request as ever, and is not counted
/// against the account where it is now: the next request is served there.
#[test]
fn a_connection_cut_by_the_address_an_account_left_is_not_counted_against_it() {
    let cases = [("before an answer", vec![Step::Cut], false, 502), ("partway", Wire::Messages.short(), true, 200)];
    for (what, steps, stream, status) in cases {
        let new = Standin::start(|_, _| messages_whole());
        let (world, old) = leaving(&new, 0, down_at_once(3), move |_| steps.clone());
        let token = world.thread(1);
        let reply = run(ask_messages(world.addr, &token, stream));
        assert_eq!((reply.status, reply.broken), (status, stream), "{what}: {}", reply.text());
        assert_eq!((old.seen().len(), new.seen().len()), (1, 0), "{what}: never sent again");
        never_down(&world, what);
        assert_eq!(run(ask_messages(world.addr, &token, false)).status, 200, "{what}");
        assert_eq!((old.seen().len(), new.seen().len()), (1, 1), "{what}");
        nothing_learned(&world);
    }
}

/// A stream from the address an account left that said nothing is not
/// counted against the account, and the request is served where it is now.
/// With no send left, the caller is told it was cut.
#[test]
fn a_stream_that_says_nothing_from_the_address_an_account_left_is_not_counted_against_it() {
    for (attempts, status) in [(3, 200), (1, 502)] {
        for last in [Step::End, Step::Cut] {
            let what = format!("{attempts} {last:?}");
            let new = Standin::start(|_, _| messages_stream());
            let (world, old) = leaving(&new, 0, down_at_once(attempts), move |_| vec![Step::Head(200, event_stream()), last.clone()]);
            let token = world.thread(1);
            let reply = run(ask_messages(world.addr, &token, true));
            assert_eq!((reply.status, reply.broken), (status, false), "{what}: {}", reply.text());
            assert_eq!((old.seen().len(), new.seen().len()), (1, attempts.min(2) as usize - 1), "{what}");
            never_down(&world, &what);
            nothing_learned(&world);
        }
    }
}

/// Gives each account its key, and moves "a" as the first is asked for:
/// what is sent with it goes to an address the account has left.
struct MovesAsKeyed {
    hub: MemoryHub,
    keys: Arc<dyn Credentials>,
    to: Mutex<Option<String>>,
}

impl Credentials for MovesAsKeyed {
    fn current<'a>(&'a self, account: &'a AccountView) -> Fut<'a, Result<Credential, CredentialError>> {
        if let Some(to) = self.to.lock().unwrap().take() {
            self.hub.accounts.change("a", |row| row.address = to);
        }
        self.keys.current(account)
    }

    fn refresh<'a>(&'a self, account: &'a AccountView, stale: &'a Credential) -> Fut<'a, Result<Credential, CredentialError>> {
        self.keys.refresh(account, stale)
    }
}

/// The address an account left cannot be reached: that is not counted
/// against the account, and the request, which reached nobody, is served
/// where it is now. With no send left, the caller is told.
#[test]
fn an_address_an_account_left_that_is_not_reached_is_not_counted_against_it() {
    for (attempts, status) in [(3, 200), (1, 502)] {
        let (gone, new) = (Held::port(), Standin::start(|_, _| messages_whole()));
        let to = account("a", "messages", new.addr).address;
        let world = World::start_with(MemoryHub::default(), vec![account("a", "messages", gone.addr())], down_at_once(attempts), |hub| {
            let mut wired = hub.hub();
            wired.credentials = Arc::new(MovesAsKeyed { hub: hub.clone(), keys: wired.credentials.clone(), to: Mutex::new(Some(to)) });
            wired
        });
        let token = world.thread(1);
        let reply = run(ask_messages(world.addr, &token, false));
        assert_eq!(reply.status, status, "{attempts}: {}", reply.text());
        assert_eq!(new.seen().len(), attempts.min(2) as usize - 1, "{attempts}");
        assert_eq!(world.records(1)[0].attempts, attempts.min(2), "{attempts}");
        never_down(&world, &attempts.to_string());
        nothing_learned(&world);
    }
}

/// An account given another credential is still at its address: a failure
/// there counts, and the request is not sent there again. What the old
/// credential was refused is not held against the new one, which is asked.
#[test]
fn an_account_given_another_credential_is_still_judged_by_its_address() {
    for (what, steps, status, sends) in [("500", refuses(500), 500, 1), ("cut", vec![Step::Cut], 502, 1), ("429", refuses(429), 200, 2)] {
        let hub = MemoryHub::default();
        hub.secrets.put("another", "another-key");
        let accounts = hub.accounts.clone();
        let a = Standin::start(move |_, n| {
            if n > 0 {
                return messages_whole();
            }
            accounts.change("a", |row| row.credential = "another".into());
            steps.clone()
        });
        let world = World::start_with(hub, vec![account("a", "messages", a.addr)], down_at_once(3), |hub| hub.hub());
        let token = world.thread(1);
        let reply = run(ask_messages(world.addr, &token, false));
        assert_eq!(reply.status, status, "{what}: {}", reply.text());
        assert_eq!(a.seen().len(), sends, "{what}");
        assert_eq!(is_down(&world, MODEL), sends == 1, "{what}: {:?}", world.hub.reports.state_of(MODEL));
        nothing_learned(&world);
    }
}

/// An account's new address fails while its old one is still to answer.
/// Whatever the old one then says, a refusal or a whole answer, the new one
/// still counts as not answering, until it answers itself.
#[test]
fn a_late_answer_from_the_address_an_account_left_lifts_nothing_held_against_the_new_one() {
    let mut last = json();
    last.push(("x-should-retry", "false".to_owned()));
    let cases = [
        ("401", refuses(401), false, 401),
        ("402", refuses(402), false, 402),
        ("429", refuses(429), false, 429),
        ("a final 503", vec![Step::Whole(503, last, b"{}".to_vec())], false, 503),
        ("whole", messages_whole(), false, 200),
        ("streamed", messages_stream(), true, 200),
    ];
    for (what, steps, stream, status) in cases {
        let new = Standin::start(|_, n| if n == 0 { refuses(500) } else { messages_whole() });
        let (answers, held) = mpsc::channel::<()>();
        let held = Mutex::new(held);
        let (world, old) = leaving(&new, 0, down_at_once(1), move |_| {
            // The move is made: nothing is said until the test says so.
            let _ = held.lock().unwrap().recv_timeout(ms(10_000));
            steps.clone()
        });
        let (first, second, addr) = (world.thread(1), world.thread(2), world.addr);
        let to = account("a", "messages", new.addr).address;
        run(async {
            let late = tokio::spawn(async move { ask_messages(addr, &first, stream).await });
            assert!(within(5_000, || world.hub.accounts.get("a").unwrap().address == to).await, "{what}: never sent");
            assert_eq!(ask_messages(addr, &second, false).await.status, 500, "{what}");
            assert!(is_down(&world, MODEL), "{what}: {:?}", world.hub.reports.state_of(MODEL));

            answers.send(()).unwrap();
            let reply = late.await.unwrap();
            assert_eq!((reply.status, reply.broken), (status, false), "{what}: {}", reply.text());
            assert!(is_down(&world, MODEL), "{what}: {:?}", world.hub.reports.state_of(MODEL));

            assert_eq!(ask_messages(addr, &second, false).await.status, 200, "{what}");
            world.gateway.flush();
            assert_eq!(world.hub.reports.state_of(MODEL), Some(ModelState::Up), "{what}");
        });
        assert_eq!((old.seen().len(), new.seen().len()), (1, 2), "{what}");
        nothing_learned(&world);
    }
}

/// An account a probe lifted moves as its trial's one request (the canary)
/// is asked: whatever its old address says, its new one is still to be
/// tried. The canary's place is free and the trial still open, so of the
/// next two requests one goes there first, and the other once it is served.
#[test]
fn a_canary_answered_by_the_address_its_account_left_leaves_the_trial_open_for_the_new_one() {
    let cases = [("500", refuses(500), false, 500), ("429", refuses(429), false, 429), ("whole", messages_whole(), false, 200), ("streamed", messages_stream(), true, 200)];
    for (what, steps, stream, status) in cases {
        let new = Standin::start(|_, _| {
            let mut slow = vec![Step::Sleep(300)];
            slow.extend(messages_whole());
            slow
        });
        let hub = MemoryHub::default();
        let (accounts, to) = (hub.accounts.clone(), account("a", "messages", new.addr).address);
        let posts = AtomicUsize::new(0);
        let old = Standin::start(move |seen, _| {
            if seen.method == "GET" {
                return vec![Step::Whole(200, json(), br#"{"data":[]}"#.to_vec())];
            }
            if posts.fetch_add(1, Ordering::SeqCst) == 0 {
                return refuses(500);
            }
            accounts.change("a", |row| row.address = to.clone());
            steps.clone()
        });
        let tweak = |c: &mut Config| {
            down_at_once(1)(c);
            c.rules.probe_down_ms = 40;
        };
        let world = World::start_with(hub, vec![account("a", "messages", old.addr)], tweak, |hub| hub.hub());
        let (tokens, addr) = ([world.thread(1), world.thread(2)], world.addr);
        let up = || {
            world.gateway.flush();
            world.hub.reports.state_of(MODEL) == Some(ModelState::Up)
        };
        run(async {
            assert_eq!(ask_messages(addr, &tokens[0], false).await.status, 500, "{what}");
            assert!(is_down(&world, MODEL), "{what}: {:?}", world.hub.reports.state_of(MODEL));
            assert!(within(5_000, up).await, "{what}: no probe lifted it");

            let canary = ask_messages(addr, &tokens[0], stream).await;
            assert_eq!(canary.status, status, "{what}: {}", canary.text());
            assert!(up(), "{what}: {:?}", world.hub.reports.state_of(MODEL));
            assert!(new.seen().is_empty(), "{what}");

            let asks = tokens.map(|token| tokio::spawn(async move { ask_messages(addr, &token, false).await }));
            for ask in asks {
                let reply = ask.await.unwrap();
                assert_eq!(reply.status, 200, "{what}: {}", reply.text());
            }
        });
        let sent = new.seen();
        assert_eq!(sent.len(), 2, "{what}");
        let apart = sent[1].at.duration_since(sent[0].at);
        assert!(apart >= ms(250), "{what}: sent while the canary was out: {apart:?}");
        nothing_learned(&world);
    }
}

/// What a stand-in streams once `go` is set: the head goes at once, and the
/// gateway has looked at the account by the time the rest comes.
fn after_its_head(go: &Arc<AtomicBool>, mut steps: Vec<Step>) -> Vec<Step> {
    steps.insert(1, Step::Until(go.clone()));
    steps
}

/// The POSTs a stand-in was sent.
fn posts(provider: &Standin) -> usize {
    provider.seen().iter().filter(|seen| seen.method == "POST").count()
}

/// Moves "a" to `new` between the head of the answer `old` is giving its
/// `posted`th request and the first event of its stream.
async fn moves_after_the_head(world: &World, old: &Standin, posted: usize, new: &Standin) {
    assert!(within(5_000, || posts(old) == posted).await, "never sent");
    // Long enough for the head to be read, and the account looked at then.
    // On a machine too slow for that it is as if it moved before the head.
    tokio::time::sleep(ms(150)).await;
    let to = account("a", "messages", new.addr).address;
    world.hub.accounts.change("a", |row| row.address = to);
}

/// An account moves between the head of a stream and its first event, and
/// the stream ends with nothing said: that is not counted against the
/// account, and the request is served where it is now.
#[test]
fn a_stream_that_says_nothing_after_its_account_moved_past_its_head_is_not_counted_against_it() {
    for last in [Step::End, Step::Cut] {
        let what = format!("{last:?}");
        let new = Standin::start(|_, _| messages_stream());
        let go = Arc::new(AtomicBool::new(false));
        let told = go.clone();
        let old = Standin::start(move |_, _| after_its_head(&told, vec![Step::Head(200, event_stream()), last.clone()]));
        let world = World::start(vec![account("a", "messages", old.addr)], down_at_once(3));
        let (token, addr) = (world.thread(1), world.addr);
        run(async {
            let asked = tokio::spawn(async move { ask_messages(addr, &token, true).await });
            moves_after_the_head(&world, &old, 1, &new).await;
            go.store(true, Ordering::SeqCst);
            let reply = asked.await.unwrap();
            assert_eq!((reply.status, reply.broken), (200, false), "{what}: {}", reply.text());
        });
        assert_eq!((old.seen().len(), new.seen().len()), (1, 1), "{what}");
        never_down(&world, &what);
        nothing_learned(&world);
    }
}

/// An account moves between the head of a stream and its first event, and
/// its new address fails meanwhile. The stream, begun and ended whole, lifts
/// nothing held against the new address.
#[test]
fn a_stream_begun_after_its_account_moved_past_its_head_lifts_nothing_held_against_the_new_address() {
    let new = Standin::start(|_, n| if n == 0 { refuses(500) } else { messages_whole() });
    let go = Arc::new(AtomicBool::new(false));
    let told = go.clone();
    let old = Standin::start(move |_, _| after_its_head(&told, messages_stream()));
    let world = World::start(vec![account("a", "messages", old.addr)], down_at_once(1));
    let (first, second, addr) = (world.thread(1), world.thread(2), world.addr);
    run(async {
        let late = tokio::spawn(async move { ask_messages(addr, &first, true).await });
        moves_after_the_head(&world, &old, 1, &new).await;
        assert_eq!(ask_messages(addr, &second, false).await.status, 500);
        assert!(is_down(&world, MODEL), "{:?}", world.hub.reports.state_of(MODEL));

        go.store(true, Ordering::SeqCst);
        let reply = late.await.unwrap();
        assert_eq!((reply.status, reply.broken), (200, false), "{}", reply.text());
        assert!(is_down(&world, MODEL), "{:?}", world.hub.reports.state_of(MODEL));

        assert_eq!(ask_messages(addr, &second, false).await.status, 200);
        world.gateway.flush();
        assert_eq!(world.hub.reports.state_of(MODEL), Some(ModelState::Up));
    });
    nothing_learned(&world);
}

/// An account a probe lifted moves between the head of its canary's stream
/// and its first event. The stream is served, and the trial is still open
/// for the new address: of the next two requests one goes there first, and
/// the other once it is served.
#[test]
fn a_canary_whose_account_moved_past_its_head_leaves_the_trial_open_for_the_new_address() {
    let new = Standin::start(|_, _| {
        let mut slow = vec![Step::Sleep(300)];
        slow.extend(messages_whole());
        slow
    });
    let go = Arc::new(AtomicBool::new(false));
    let (told, asked) = (go.clone(), AtomicUsize::new(0));
    let old = Standin::start(move |seen, _| {
        if seen.method == "GET" {
            return vec![Step::Whole(200, json(), br#"{"data":[]}"#.to_vec())];
        }
        if asked.fetch_add(1, Ordering::SeqCst) == 0 {
            return refuses(500);
        }
        after_its_head(&told, messages_stream())
    });
    let tweak = |c: &mut Config| {
        down_at_once(1)(c);
        c.rules.probe_down_ms = 40;
    };
    let world = World::start(vec![account("a", "messages", old.addr)], tweak);
    let (tokens, addr) = ([world.thread(1), world.thread(2)], world.addr);
    run(async {
        assert_eq!(ask_messages(addr, &tokens[0], false).await.status, 500);
        assert!(is_down(&world, MODEL), "{:?}", world.hub.reports.state_of(MODEL));
        let up = || {
            world.gateway.flush();
            world.hub.reports.state_of(MODEL) == Some(ModelState::Up)
        };
        assert!(within(5_000, up).await, "no probe lifted it");

        let token = tokens[0].clone();
        let canary = tokio::spawn(async move { ask_messages(addr, &token, true).await });
        moves_after_the_head(&world, &old, 2, &new).await;
        go.store(true, Ordering::SeqCst);
        let reply = canary.await.unwrap();
        assert_eq!((reply.status, reply.broken), (200, false), "{}", reply.text());
        assert!(new.seen().is_empty());

        let asks = tokens.map(|token| tokio::spawn(async move { ask_messages(addr, &token, false).await }));
        for ask in asks {
            let reply = ask.await.unwrap();
            assert_eq!(reply.status, 200, "{}", reply.text());
        }
    });
    let sent = new.seen();
    assert_eq!(sent.len(), 2);
    let apart = sent[1].at.duration_since(sent[0].at);
    assert!(apart >= ms(250), "sent while the canary was out: {apart:?}");
    nothing_learned(&world);
}

/// A large request is passed on as it arrives and cannot be sent again:
/// its provider's failure is the answer, never "send it again".
#[test]
fn a_large_request_whose_provider_fails_passes_the_failure_through() {
    let theirs = br#"{"type":"error","error":{"type":"api_error","message":"broke"}}"#;
    let a = Standin::start(move |_, _| vec![Step::Whole(500, json(), theirs.to_vec())]);
    let b = Standin::start(|_, _| messages_stream());
    let world = two(Wire::Messages, &a, &b, |config| config.hold_request_bytes = 16 * 1024);
    let token = world.thread(1);
    let body = format!(
        r#"{{"model":"{MODEL}","max_tokens":64,"messages":[{{"role":"user","content":"{}"}}],"stream":true}}"#,
        "a question that is nobody's business. ".repeat(200 * 1024 / 38)
    );
    let slowly = Slowly::new(body.as_bytes(), 50 * 1024, 5, true);
    let reply = run(ask_with(world.addr, "/v1/messages", &token, slowly));
    assert_eq!(reply.status, 500, "{}", reply.text());
    assert_eq!(reply.body(), theirs);
    assert_eq!(reply.header("x-pill-origin"), Some("provider"));
    assert_eq!((a.seen().len(), b.seen().len()), (1, 0));
    assert_eq!(world.records(1)[0].attempts, 1);
    nothing_learned(&world);
}

// ------------------------------------------------------ a slow first byte

#[test]
fn a_hung_account_is_left_for_a_healthy_one_before_the_whole_first_byte_wait() {
    // The first byte is waited for 3 s in full; with another account to go
    // to, half that.
    let a = Standin::start(|_, _| vec![Step::Hang]);
    let b = Standin::start(|_, _| messages_stream());
    let world = two(Wire::Messages, &a, &b, |c| short_waits(c, 4_000));
    let token = world.thread(1);
    let reply = run(ask_messages(world.addr, &token, true));
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(reply.body(), sent(&messages_stream()));
    // Served at all proves it: the whole wait (3 s) on "a" would have
    // ended the request as slow.
    assert!(reply.ended_after >= ms(1_400) && reply.ended_after < ms(3_900), "{:?}", reply.ended_after);
    assert_eq!((a.seen().len(), b.seen().len()), (1, 1));
    let record = &world.records(1)[0];
    assert_eq!((record.attempts, record.account.as_deref(), record.moved_from.as_deref()), (2, Some("b"), Some("a")));
    nothing_learned(&world);
    // Slowness is held against no account.
    assert_ne!(world.hub.reports.state_of(MODEL).map(|s| matches!(s, ModelState::Down { .. })), Some(true));
}

#[test]
fn the_only_account_is_waited_for_in_full() {
    // Its first byte comes after 2 s: past half the wait, within the whole.
    let a = Standin::start(|_, number| {
        let mut steps = if number == 0 { vec![Step::Sleep(2_000)] } else { vec![] };
        steps.extend(messages_stream());
        steps
    });
    let world = World::start(vec![account("a", "messages", a.addr)], |c| short_waits(c, 4_000));
    let token = world.thread(1);
    let reply = run(ask_messages(world.addr, &token, true));
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert!(reply.ended_after >= ms(2_000), "{:?}", reply.ended_after);
    assert_eq!(a.seen().len(), 1);
    assert_eq!(world.records(1)[0].attempts, 1);
}

// ------------------------------------------------- a stream that says nothing

#[test]
fn a_stream_that_says_nothing_goes_to_another_account_in_every_format() {
    for wire in Wire::ALL {
        for (n, empty) in wire.empty().into_iter().enumerate() {
            let what = format!("{wire:?} #{n}");
            let a = Standin::start(move |_, _| empty.clone());
            let b = Standin::start(move |_, _| wire.good());
            let world = two(wire, &a, &b, |_| {});
            let token = world.thread(1);
            let reply = run(wire.ask(world.addr, &token));
            assert_eq!(reply.status, 200, "{what}: {}", reply.text());
            let good = sent(&wire.good());
            match wire {
                // The usage the caller asked for is passed on with the rest.
                Wire::Chat => assert_eq!(reply.text(), String::from_utf8_lossy(&good), "{what}"),
                _ => assert_eq!(reply.body(), good, "{what}: nothing of the empty stream reached the caller"),
            }
            assert!(!reply.broken, "{what}");
            assert_eq!((a.seen().len(), b.seen().len()), (1, 1), "{what}");
            let record = &world.records(1)[0];
            assert_eq!((record.ended, record.attempts, record.account.as_deref()), (Ended::Done, 2, Some("b")), "{what}");
            nothing_learned(&world);
        }
    }
}

#[test]
fn a_stream_that_says_nothing_twice_is_a_cut_and_never_an_empty_answer() {
    let a = Standin::start(|_, _| vec![Step::Head(200, event_stream()), Step::Piece(b": ping\n\n".to_vec()), Step::End]);
    let world = World::start(vec![account("a", "messages", a.addr)], |_| {});
    let token = world.thread(1);
    let reply = run(ask_messages(world.addr, &token, true));
    assert_eq!(reply.status, 502, "{}", reply.text());
    assert_eq!(reply.header("x-pill-origin"), Some("provider"));
    assert_eq!(reply.json()["error"]["code"], "provider_cut", "{}", reply.text());
    assert!(reply.text().contains("before it said anything"), "{}", reply.text());
    assert_eq!(a.seen().len(), 2, "asked once more, and no more");
    let record = &world.records(1)[0];
    assert_eq!((record.ended, record.attempts, record.status), (Ended::Cut, 2, 502));
    nothing_learned(&world);
}

#[test]
fn a_stream_cut_before_it_says_anything_is_asked_again() {
    let a = Standin::start(|_, number| match number {
        0 => vec![
            Step::Head(200, event_stream()),
            Step::Piece(event("message_start", r#"{"type":"message_start","message":{"id":"m0","content":[]}}"#)),
            Step::Cut,
        ],
        _ => messages_stream(),
    });
    let world = World::start(vec![account("a", "messages", a.addr)], |_| {});
    let token = world.thread(1);
    let reply = run(ask_messages(world.addr, &token, true));
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(reply.body(), sent(&messages_stream()), "nothing of the cut stream reached the caller");
    assert!(!reply.broken);
    assert_eq!(a.seen().len(), 2);
    assert_eq!(world.records(1)[0].attempts, 2);
}

/// Claude 5.6 thinking with its thinking withheld, for a caller that did
/// not ask for it to be counted: empty `thinking_delta`s, about one a
/// second. Two are still an opening: cut, the answer is asked again. Three
/// mean the (paid) thinking began: the answer is passed on at once and a cut
/// reaches the caller, never asked again.
#[test]
fn a_run_of_empty_thinking_is_passed_on_and_never_asked_again() {
    let opening = |pulses: usize| {
        let mut body = event("message_start", r#"{"type":"message_start","message":{"id":"m0","content":[]}}"#);
        body.extend(event("content_block_start", r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}"#));
        for _ in 0..pulses {
            body.extend(event("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":""}}"#));
        }
        body
    };
    // Two: cut, asked again; nothing of the first reaches the caller.
    let a = Standin::start(move |_, number| match number {
        0 => vec![Step::Head(200, event_stream()), Step::Piece(opening(2)), Step::Sleep(50), Step::Cut],
        _ => messages_stream(),
    });
    let world = World::start(vec![account("a", "messages", a.addr)], |_| {});
    let token = world.thread(1);
    let reply = run(ask_messages(world.addr, &token, true));
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(reply.body(), sent(&messages_stream()), "nothing of the cut opening reached the caller");
    assert!(!reply.broken);
    assert_eq!(a.seen().len(), 2);
    assert_eq!(world.records(1)[0].attempts, 2);

    // Three: passed on as they came, before the provider says more.
    let a = Standin::start(move |_, _| {
        vec![Step::Head(200, event_stream()), Step::Piece(opening(3)), Step::Sleep(1_500), Step::Cut]
    });
    let world = World::start(vec![account("a", "messages", a.addr)], |_| {});
    let token = world.thread(1);
    let reply = run(ask_messages(world.addr, &token, true));
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert!(reply.head_after < ms(1_400), "held back until the cut: {:?}", reply.head_after);
    assert!(reply.body().starts_with(&opening(3)), "{}", reply.text());
    assert!(reply.broken, "a cut answer ended as if it were whole");
    assert_eq!(a.seen().len(), 1, "never asked again");
    let record = &world.records(1)[0];
    assert_eq!((record.ended, record.attempts), (Ended::Cut, 1));
}

/// More of an opening that says nothing than is held back: passed on as it
/// came, byte for byte, by count of events and by size.
#[test]
fn an_opening_longer_than_is_held_back_is_passed_on_byte_for_byte() {
    let pings: Vec<u8> = (0..250).flat_map(|_| event("ping", r#"{"type":"ping"}"#)).collect();
    let padded = event("ping", &format!(r#"{{"type":"ping","pad":"{}"}}"#, "p".repeat(300 * 1024)));
    for opening in [pings, padded] {
        let mut body = event("message_start", r#"{"type":"message_start","message":{"id":"m1","content":[]}}"#);
        body.extend(&opening);
        body.extend(event("content_block_delta", r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"at last"}}"#));
        body.extend(event("message_stop", r#"{"type":"message_stop"}"#));
        let script = body.clone();
        let a = Standin::start(move |_, _| {
            let mut steps = vec![Step::Head(200, event_stream())];
            steps.extend(script.chunks(16 * 1024).map(|piece| Step::Piece(piece.to_vec())));
            steps.push(Step::End);
            steps
        });
        let world = World::start(vec![account("a", "messages", a.addr)], |_| {});
        let token = world.thread(1);
        let reply = run(ask_messages(world.addr, &token, true));
        assert_eq!(reply.status, 200);
        assert!(reply.body() == body, "changed on the way: {} of {} bytes", reply.body().len(), body.len());
        assert!(!reply.broken);
        assert_eq!(a.seen().len(), 1);
        assert_eq!(world.records(1)[0].ended, Ended::Done);
    }
}

#[test]
fn a_refusal_is_passed_on_whole_in_every_format_and_never_sent_again() {
    for wire in Wire::ALL {
        let a = Standin::start(move |_, _| wire.refusal());
        let world = World::start(vec![account("a", wire.account_format(), a.addr)], |_| {});
        let token = world.thread(1);
        let reply = run(wire.ask(world.addr, &token));
        assert_eq!(reply.status, 200, "{wire:?}: {}", reply.text());
        assert_eq!(reply.body(), sent(&wire.refusal()), "{wire:?}: byte for byte");
        assert!(!reply.broken, "{wire:?}");
        assert_eq!(a.seen().len(), 1, "{wire:?}");
        let record = &world.records(1)[0];
        assert_eq!((record.ended, record.attempts), (Ended::Done, 1), "{wire:?}");
        nothing_learned(&world);
    }
}

#[test]
fn a_keepalive_only_zombie_goes_to_a_healthy_account_once_its_silence_runs_out() {
    let a = Standin::start(|_, _| vec![Step::Head(200, event_stream()), Step::Forever(b": ping\n\n".to_vec(), 50)]);
    let b = Standin::start(|_, _| messages_stream());
    let world = two(Wire::Messages, &a, &b, |c| {
        short_waits(c, 6_000);
        c.waits.silence_ms = 1_000;
        c.waits.keep_alive_ms = 100;
    });
    let token = world.thread(1);
    let reply = run(ask_messages(world.addr, &token, true));
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(reply.body(), sent(&messages_stream()));
    // Its comments do not count as life: the silence (1 s) ends it, not the
    // whole (6 s).
    assert!(reply.ended_after >= ms(900) && reply.ended_after < ms(4_500), "{:?}", reply.ended_after);
    assert_eq!((a.seen().len(), b.seen().len()), (1, 1));
    assert_eq!(world.records(1)[0].attempts, 2);
    nothing_learned(&world);
    // A silence is held against no account.
    assert_ne!(world.hub.reports.state_of(MODEL).map(|s| matches!(s, ModelState::Down { .. })), Some(true));
}

#[test]
fn a_stop_that_is_not_a_normal_one_is_passed_on_whole_in_every_format_and_never_sent_again() {
    for wire in Wire::ALL {
        let a = Standin::start(move |_, _| wire.stopped());
        let b = Standin::start(move |_, _| wire.good());
        let world = two(wire, &a, &b, |_| {});
        let token = world.thread(1);
        let reply = run(wire.ask(world.addr, &token));
        assert_eq!(reply.status, 200, "{wire:?}: {}", reply.text());
        assert_eq!(reply.body(), sent(&wire.stopped()), "{wire:?}: byte for byte");
        assert!(!reply.broken, "{wire:?}");
        assert_eq!((a.seen().len(), b.seen().len()), (1, 0), "{wire:?}: asked once, never of another");
        let record = &world.records(1)[0];
        assert_eq!((record.ended, record.attempts), (Ended::Done, 1), "{wire:?}");
        nothing_learned(&world);
    }
}

/// A cut inside an event before anything was said, or a clean end in the
/// middle of one: a fragment, never passed off as an answer.
#[test]
fn a_stream_broken_off_inside_its_opening_event_is_asked_again_and_never_passed_on() {
    let fragment = br#"event: message_start
data: {"type":"message_start","message":{"id":"m0","content":[],"usa"#.to_vec();
    for how in [Step::Cut, Step::End] {
        let what = format!("{how:?}");
        let (piece, end) = (fragment.clone(), how.clone());
        let a = Standin::start(move |_, number| match number {
            0 => vec![Step::Head(200, event_stream()), Step::Piece(piece.clone()), end.clone()],
            _ => messages_stream(),
        });
        let world = World::start(vec![account("a", "messages", a.addr)], |_| {});
        let token = world.thread(1);
        let reply = run(ask_messages(world.addr, &token, true));
        assert_eq!(reply.status, 200, "{what}: {}", reply.text());
        assert_eq!(reply.body(), sent(&messages_stream()), "{what}: nothing of the fragment reached the caller");
        assert!(!reply.broken, "{what}");
        assert_eq!(a.seen().len(), 2, "{what}");
        assert_eq!((world.records(1)[0].ended, world.records(1)[0].attempts), (Ended::Done, 2), "{what}");
    }
    // Twice: a cut, never a broken 200.
    let piece = fragment.clone();
    let a = Standin::start(move |_, _| vec![Step::Head(200, event_stream()), Step::Piece(piece.clone()), Step::Cut]);
    let world = World::start(vec![account("a", "messages", a.addr)], |_| {});
    let token = world.thread(1);
    let reply = run(ask_messages(world.addr, &token, true));
    assert_eq!(reply.status, 502, "{}", reply.text());
    assert_eq!(reply.json()["error"]["code"], "provider_cut");
    assert_eq!(a.seen().len(), 2);
    assert_eq!(world.records(1)[0].ended, Ended::Cut);
}

/// Some compatible providers close a chat stream after its finish reason
/// without `[DONE]`, or end `[DONE]` without the blank line after it.
#[test]
fn a_chat_stream_that_closes_after_its_finish_reason_ended_whole() {
    let answers = [
        streamed(vec![
            data(r#"{"id":"c1","choices":[{"index":0,"delta":{"content":"an answer"}}]}"#),
            data(r#"{"id":"c1","choices":[{"index":0,"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":3,"completion_tokens":2}}"#),
        ]),
        streamed(vec![
            data(r#"{"id":"c1","choices":[{"index":0,"delta":{"content":"an answer"}}]}"#),
            b"data: [DONE]\n".to_vec(),
        ]),
    ];
    for (n, answer) in answers.into_iter().enumerate() {
        let script = answer.clone();
        let a = Standin::start(move |_, _| script.clone());
        let world = World::start(vec![account("a", "responses", a.addr)], |_| {});
        let token = world.thread(1);
        let reply = run(ask_chat(world.addr, &token));
        assert_eq!(reply.status, 200, "#{n}");
        assert_eq!(reply.body(), sent(&answer), "#{n}: as it came, nothing of the gateway's own");
        assert!(!reply.broken, "#{n}");
        assert_eq!(world.records(1)[0].ended, Ended::Done, "#{n}");
    }
}

// ------------------------------------------- a stream cut short of its end

#[test]
fn a_stream_without_its_terminal_event_is_ended_as_cut_in_every_format() {
    for wire in Wire::ALL {
        let a = Standin::start(move |_, _| wire.short());
        let world = World::start(vec![account("a", wire.account_format(), a.addr)], |_| {});
        let token = world.thread(1);
        let reply = run(wire.ask(world.addr, &token));
        assert_eq!(reply.status, 200, "{wire:?}");
        let theirs = sent(&wire.short());
        assert!(reply.body().starts_with(&theirs), "{wire:?}: {}", reply.text());
        let ours = String::from_utf8_lossy(&reply.body()[theirs.len()..]).into_owned();
        assert!(ours.contains("provider_cut"), "{wire:?}: {ours}");
        assert!(ours.contains("terminal event"), "{wire:?}: {ours}");
        assert!(reply.broken, "{wire:?}: half an answer ended as if it were whole");
        assert_eq!(a.seen().len(), 1, "{wire:?}: never sent again once begun");
        assert_eq!(world.records(1)[0].ended, Ended::Cut, "{wire:?}");
        nothing_learned(&world);
    }
}

#[test]
fn three_streams_cut_short_in_a_row_mark_the_model_down_and_a_whole_one_up() {
    let a = Standin::start(|_, number| if number < 3 { Wire::Messages.short() } else { messages_stream() });
    let world = World::start(vec![account("a", "messages", a.addr)], |_| {});
    let token = world.thread(1);
    run(async {
        for n in 0..3 {
            let reply = ask_messages(world.addr, &token, true).await;
            assert!(reply.broken, "#{n}");
            world.gateway.flush();
            if n < 2 {
                assert_ne!(
                    world.hub.reports.state_of(MODEL).map(|s| matches!(s, ModelState::Down { .. })),
                    Some(true),
                    "#{n}"
                );
            }
        }
        world.gateway.flush();
        assert!(
            matches!(world.hub.reports.state_of(MODEL), Some(ModelState::Down { .. })),
            "{:?}",
            world.hub.reports.state_of(MODEL)
        );
        let reply = ask_messages(world.addr, &token, true).await;
        assert_eq!(reply.status, 200);
        assert!(!reply.broken);
        world.gateway.flush();
        assert_eq!(world.hub.reports.state_of(MODEL), Some(ModelState::Up));
    });
    assert_eq!(a.seen().len(), 4);
    nothing_learned(&world);
}
