//! What the crate's own tests hear of what is logged.

use std::sync::OnceLock;

use tracing::subscriber::{DefaultGuard, NoSubscriber};
use tracing::{Dispatch, Subscriber};

/// Has `heard` hear what this thread logs until the guard is dropped,
/// wherever another test's thread came first.
///
/// `tracing` keeps, for each place that logs, whether anyone listens. With
/// one listener in the process, it asks only the thread that first comes to
/// the place: another test's, where nobody listens, and what is logged there
/// is then heard nowhere. With a second one, silent and kept for good, it
/// asks them all.
pub(crate) fn listen(heard: impl Subscriber + Send + Sync + 'static) -> DefaultGuard {
    static SECOND: OnceLock<Dispatch> = OnceLock::new();
    SECOND.get_or_init(|| Dispatch::new(NoSubscriber::default()));
    tracing::subscriber::set_default(heard)
}
