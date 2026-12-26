//! A harness's own sign-in on the node, against a stand-in hub and a
//! stand-in for Google Antigravity's ACP server (`tests/fixtures/
//! stand-in-agy.sh`), which the engine runs as it would run the real one.
//! The node passes on the address to open and how the sign-in ended, and
//! nothing of what the harness keeps.

mod common;

use std::path::PathBuf;
use std::time::Duration;

use common::*;
use pill_proto::wire::{HarnessSettings, HubFrame, Settings, SignInOrder};

const SOON: Duration = Duration::from_secs(60);
const HARNESS: &str = "antigravity";

fn stand_in() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/stand-in-agy.sh")
}

fn order(id: &str) -> HubFrame {
    HubFrame::SignIn(SignInOrder { id: id.into(), account: "my plan".into(), harness: HARNESS.into() })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_harness_signs_in_its_own_way_and_the_node_passes_on_only_the_address_and_how_it_ended() {
    let scratch = Scratch::new("sign-in");
    let gemini = scratch.dir.join("gemini");
    std::fs::create_dir_all(&gemini).unwrap();
    let go = scratch.dir.join("browser-done");
    let hub = Hub::start().await;
    let stand_in = stand_in();
    let env = [
        ("ANTIGRAVITY_ACP_EXECUTABLE", stand_in.to_str().unwrap()),
        ("GEMINI_HOME", gemini.to_str().unwrap()),
        ("STAND_IN_AGY_GO", go.to_str().unwrap()),
    ];
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &env);
    hub.hellos(1, SOON).await;

    // No settings yet name Antigravity's home: it is not signed in at all,
    // rather than in the person's own (`GEMINI_HOME` of the node's process).
    assert!(hub.send(&order("sign-in:my plan:0")));
    let refused = hub.wait("the refusal with no home", SOON, |seen| seen.sign_ins_ended.iter().find(|ended| ended.id == "sign-in:my plan:0").cloned()).await;
    assert!(refused.failed.as_deref().is_some_and(|why| why.contains("own home folder")), "{refused:?}");
    hub.seen(|seen| assert!(seen.sign_in_links.is_empty()));

    // Its settings arrive: it signs in at once, in its own folder inside
    // the node's, with no restart.
    let text = std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../harnesses/antigravity.json")).unwrap();
    let table: HarnessSettings = serde_json::from_str(&text).unwrap();
    let settings = Settings { id: "settings-1".into(), harnesses: vec![table], ..Settings::default() };
    assert!(hub.order("settings-1", &HubFrame::Settings(settings)).await.ok);
    let home = node.data.join("homes/antigravity/.gemini");

    // The address the harness asks to be opened comes back, once; the same
    // order again while it goes is told it again and starts nothing new.
    assert!(hub.send(&order("sign-in:my plan:1")));
    let link = hub.wait("the address", SOON, |seen| seen.sign_in_links.first().cloned()).await;
    assert_eq!((link.id.as_str(), link.account.as_str()), ("sign-in:my plan:1", "my plan"));
    assert!(link.link.starts_with("https://accounts.google.com/o/oauth2/auth?client_id=stand-in"), "{link:?}");
    assert!(hub.send(&order("sign-in:my plan:1")));
    hub.wait("the address again", SOON, |seen| (seen.sign_in_links.len() == 2).then_some(())).await;
    hub.seen(|seen| assert!(!seen.sign_ins_ended.iter().any(|ended| ended.id == "sign-in:my plan:1"), "it waits for the browser"));

    // The browser part is done: signed in. What the harness keeps stays
    // where it keeps it.
    std::fs::write(&go, "").unwrap();
    let ended = hub.wait("how it ended", SOON, |seen| seen.sign_ins_ended.iter().find(|ended| ended.id == "sign-in:my plan:1").cloned()).await;
    assert_eq!((ended.id.as_str(), ended.failed.as_deref()), ("sign-in:my plan:1", None), "{}", node.log_tail());
    assert!(home.join("antigravity-acp/acp_token.json").is_file(), "kept in its home inside the node's folder");
    assert_eq!(std::fs::read_dir(&gemini).unwrap().count(), 0, "nothing in the GEMINI_HOME of the node's own process");
    hub.seen(|seen| assert_eq!(seen.sign_in_links.len(), 2));

    // A sign-in the harness refuses ends with its reason.
    std::fs::remove_file(&go).unwrap();
    node.stop();
    let refusing = [env[0], env[1], env[2], ("STAND_IN_AGY_REFUSE", "1")];
    node.start_again(&refusing);
    hub.hellos(2, SOON).await;
    assert!(hub.send(&order("sign-in:my plan:2")));
    hub.wait("the second address", SOON, |seen| seen.sign_in_links.iter().any(|link| link.id == "sign-in:my plan:2").then_some(())).await;
    std::fs::write(&go, "").unwrap();
    let refused = hub.wait("the refusal", SOON, |seen| seen.sign_ins_ended.iter().find(|ended| ended.id == "sign-in:my plan:2").cloned()).await;
    assert!(refused.failed.as_deref().is_some_and(|why| why.contains("no plan")), "{refused:?}");

    // Nothing of what the harness keeps left the node or reached its log.
    let said = hub.seen(|seen| format!("{:?} {:?}", seen.sign_in_links, seen.sign_ins_ended));
    assert!(!said.contains("stand-in-secret-token") && !node.log().contains("stand-in-secret-token"));
    node.stop();
}

/// Muse Code's own account, asked from the app through the hub: the node
/// says it takes it, and answers each order under its id, off every
/// thread's line, with the settings pill ships before any came from the
/// hub. A look runs nothing; a sign-in says its address and code; a cancel
/// calls it off.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn muses_own_account_is_asked_from_the_app_through_the_hub() {
    use pill_proto::wire::{HarnessSignInAction, HarnessSignInOrder, HARNESS_SIGN_IN_FEATURE};
    let scratch = Scratch::new("harness-sign-in");
    let bin = scratch.dir.join("muse-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let exe = bin.join("muse");
    write_executable(&exe, std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/stand-in-muse.py")).unwrap());
    let path = std::env::join_paths(std::iter::once(bin.clone()).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()))).unwrap();
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("PATH", path.to_str().unwrap())]);
    hub.hellos(1, SOON).await;
    let features = hub.wait("the hello", SOON, |seen| seen.hellos.first().map(|hello| hello.features.clone())).await;
    assert!(features.iter().any(|feature| feature == HARNESS_SIGN_IN_FEATURE), "{features:?}");
    let ask = |id: &str, action: HarnessSignInAction| HubFrame::HarnessSignIn(HarnessSignInOrder { id: id.into(), harness: "muse".into(), action });
    let answer = |id: &'static str| move |seen: &Seen| seen.harness_sign_ins.get(id).cloned();

    assert!(hub.send(&ask("look", HarnessSignInAction::Status)));
    let look = hub.wait("the look", SOON, answer("look")).await;
    assert_eq!(look.state, "signed_out", "{look:?} {}", node.log_tail());
    assert!(!node.data.join("homes/muse/xdg/config/muse/auth.json").exists());

    assert!(hub.send(&ask("start", HarnessSignInAction::Start)));
    let waiting = hub.wait("the sign-in", SOON, answer("start")).await;
    assert_eq!(waiting.state, "waiting", "{waiting:?} {}", node.log_tail());
    assert_eq!((waiting.verification_url.as_deref(), waiting.user_code.as_deref()), (Some("https://muse.invalid/device"), Some("ABCD-1234")));
    assert!(node.data.join("homes/muse/xdg/config/muse").is_dir(), "in its home inside the node's folder");

    assert!(hub.send(&ask("cancel", HarnessSignInAction::Cancel)));
    assert_eq!(hub.wait("the cancel", SOON, answer("cancel")).await.state, "signed_out");
    assert!(hub.send(&ask("again", HarnessSignInAction::Status)));
    assert_eq!(hub.wait("the look after", SOON, answer("again")).await.state, "signed_out");
    let runs = std::fs::read_to_string(bin.join("spawns.log")).unwrap();
    for run in runs.lines() {
        assert!(std::path::Path::new(run).starts_with(node.data.join("homes/muse")), "{run}");
    }
    node.stop();
}

/// A sign-in's return caught by a real node for the hub: refused with
/// another `state`, then caught, its query alone handed on; one called off
/// listens no longer.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sign_ins_return_is_caught_on_the_machines_loopback_for_the_hub() {
    use pill_proto::wire::{OauthCaptureCancel, OauthCaptureDeliver, OauthCaptureOrder};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let scratch = Scratch::new("oauth-capture");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    let order = |id: &str| HubFrame::OauthCapture(OauthCaptureOrder { id: id.into(), host: "127.0.0.1".into(), port: 0, path: "/callback".into(), state: "state-0123456789".into(), ttl_ms: 60_000 });
    let listening = |id: &'static str| move |seen: &Seen| seen.oauth_capture_states.iter().find(|said| said.id == id && said.state == "listening").and_then(|said| said.bound_port);
    let get = |port: u16, state: &'static str| async move {
        let mut line = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.expect("it listens");
        line.write_all(format!("GET /callback?code=the-code&state={state} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes()).await.unwrap();
        let mut answer = String::new();
        line.read_to_string(&mut answer).await.unwrap();
        answer
    };
    assert!(hub.send(&order("one")));
    let port = hub.wait("the listener", SOON, listening("one")).await;
    assert!(get(port, "another").await.starts_with("HTTP/1.1 400 "));
    assert!(hub.seen(|seen| seen.oauth_caught.is_empty()));
    assert!(get(port, "state-0123456789").await.starts_with("HTTP/1.1 200 "));
    let caught = hub.wait("the return", SOON, |seen| seen.oauth_caught.first().cloned()).await;
    assert_eq!((caught.id.as_str(), caught.query.as_str()), ("one", "code=the-code&state=state-0123456789"));
    assert!(tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_err(), "it listens no longer");
    // The hub's line dropped before it read that: it gives the order again,
    // and is given the return again.
    assert!(hub.send(&order("one")));
    hub.wait("the return again", SOON, |seen| (seen.oauth_caught.len() == 2 && seen.oauth_caught[0] == seen.oauth_caught[1]).then_some(())).await;
    assert!(tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_err());
    assert!(!node.log().contains("the-code") && !node.log().contains("state-0123456789"), "neither is logged");

    assert!(hub.send(&order("two")));
    let port = hub.wait("the second listener", SOON, listening("two")).await;
    assert!(hub.send(&HubFrame::OauthCaptureCancel(OauthCaptureCancel { id: "two".into() })));
    hub.wait("its end", SOON, |seen| seen.oauth_capture_states.iter().any(|said| said.id == "two" && said.state == "closed").then_some(())).await;
    assert!(tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_err());

    // A return for a program's sign-in that does not run here: said so.
    let lost = OauthCaptureDeliver { id: "ostep_none".into(), host: "127.0.0.1".into(), port, path: "/callback".into(), query: "code=lost-code&state=state-0123456789".into() };
    assert!(hub.send(&HubFrame::OauthCaptureDeliver(lost)));
    let said = hub.wait("what came of it", SOON, |seen| seen.oauth_delivered.first().cloned()).await;
    assert_eq!((said.id.as_str(), said.ok, said.reason.as_deref()), ("ostep_none", false, Some("not_waiting")));
    assert!(!node.log().contains("lost-code") && !node.log().contains("state-0123456789"), "nor is one not handed on");
    node.stop();
}
