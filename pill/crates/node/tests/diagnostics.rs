//! The node's own look at its disk, logs and stores
//! (`NodeFrame::Diagnostics`), sent to a stand-in hub that takes it as the
//! node is welcomed; never to a hub that does not. Sizes and counts alone,
//! each file named from the node's folder.

mod common;

use std::time::Duration;

use common::*;

const SOON: Duration = Duration::from_secs(60);
/// Long enough for a look the node would have sent on its welcome.
const QUIET: Duration = Duration::from_secs(4);

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hub_that_takes_looks_is_sent_one_on_its_welcome() {
    let scratch = Scratch::new("diagnostics");
    let hub = Hub::start().await;
    hub.takes_diagnostics(true);
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    hub.wait("a look on the welcome", SOON, |seen| (!seen.diagnostics.is_empty()).then_some(())).await;
    let look = hub.seen(|seen| seen.diagnostics[0].clone());

    // Its own file of pieces, read for its pages on a connection of its
    // own while the node holds it open.
    let store = look.stores.iter().find(|s| s.name == "node").unwrap_or_else(|| panic!("{look:?}\n{}", node.log_tail()));
    assert!(store.bytes > 0 && store.page_size.is_some() && store.page_count.is_some() && store.freelist_pages.is_some(), "{store:?}");
    // Its output goes to one file here: said once, by size.
    assert!(look.logs.iter().any(|log| log.name == "stdout+stderr" && log.bytes > 0), "{:?}", look.logs);
    // No path outside the node's folder, no file's contents.
    let text = serde_json::to_string(&look).unwrap();
    assert!(!text.contains(scratch.dir.to_str().unwrap()), "{text}");
    assert!(look.logs.iter().all(|log| !log.name.starts_with('/')), "{:?}", look.logs);
    assert!(look.disk.is_some_and(|d| d.total_bytes > 0 && d.free_bytes <= d.total_bytes), "{look:?}");
    assert!(look.at > 0);

    node.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hub_that_does_not_take_looks_is_sent_none() {
    let scratch = Scratch::new("diagnostics-off");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[]);
    hub.hellos(1, SOON).await;
    tokio::time::sleep(QUIET).await;
    assert!(hub.seen(|seen| seen.diagnostics.is_empty()), "{}", node.log_tail());
    node.stop();
}
