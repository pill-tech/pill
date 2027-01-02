//! A machine's live telemetry against a stand-in hub: a machine of the
//! owner's says `machine_telemetry` in its hello and answers a read under
//! its id with a sample; a cloud sandbox says none, and refuses a read that
//! comes anyway with nothing sampled.
//!
//! What a sample says, and how it is read from each OS, is `telemetry`'s own
//! tests.

mod common;

use std::time::Duration;

use common::*;
use pill_proto::telemetry::TELEMETRY_INTERVAL_MS;
use pill_proto::wire::{HubFrame, MachineTelemetryFrame, ReadMachineTelemetry, MACHINE_TELEMETRY_FEATURE};

const SOON: Duration = Duration::from_secs(60);

/// Starts a node with `env`, asks it for its telemetry, and gives what it
/// said: whether its hello has the feature, and its answer.
async fn asked(name: &str, env: &[(&str, &str)]) -> (bool, MachineTelemetryFrame) {
    let scratch = Scratch::new(name);
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), env);
    hub.hellos(1, SOON).await;
    let features = hub.wait("the hello", SOON, |seen| seen.hellos.first().map(|hello| hello.features.clone())).await;
    assert!(hub.send(&HubFrame::ReadMachineTelemetry(ReadMachineTelemetry { id: "mt-1".into() })));
    let said = hub.wait("the telemetry", SOON, |seen| seen.telemetry.iter().find(|said| said.id == "mt-1").cloned()).await;
    node.stop();
    (features.iter().any(|f| f == MACHINE_TELEMETRY_FEATURE), said)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_owners_machine_says_it_and_answers_with_a_sample() {
    let (says, said) = asked("telemetry-host", &[]).await;
    assert!(says, "a machine of the owner's says it");
    assert_eq!(said.error, None);
    let telemetry = said.telemetry.expect("a sample");
    assert_eq!(telemetry.interval_ms, TELEMETRY_INTERVAL_MS);
    assert!(telemetry.sampled_at_ms > 0 && telemetry.memory.is_some(), "{telemetry:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cloud_sandbox_says_none_and_refuses_the_read() {
    let (says, said) = asked("telemetry-sandbox", &[("PILL_SANDBOX_PROVIDER", "test")]).await;
    assert!(!says, "a cloud sandbox never says it");
    assert_eq!((said.telemetry, said.error.as_deref()), (None, Some("a cloud sandbox says no telemetry")));
}
