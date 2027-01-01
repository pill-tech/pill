//! The node's own standard output and error, kept bounded when they are
//! files: `pill-stdio-log`, with the node's variable and its logging.
//!
//! What starts the node often points its standard output and error at a
//! file and never looks at it again: launchd's `StandardOutPath` /
//! `StandardErrorPath` (`~/.pill/node.log`, `~/.pill/node.err.log`), the
//! hub's own node (`local-node/node.log`), an agent-managed node
//! (`pill-node.log`). The engine's logging writes every line both there and
//! to its own `zeron-node.log`, which it moves to `.old` past 64 MiB; the
//! file the node was started with had nothing doing the same, and grew for
//! as long as the node ran (458 MB seen). So past [`LIMIT`] the node moves
//! it to `.old` (then `.old.2`) itself, as the hub does its own
//! (`PILL_HUB_STDIO_LOG_MAX_MB`): the moving is shared, in
//! `pill/crates/stdio-log`.

pub use pill_stdio_log::{KEEP, LIMIT, Rotated, Said, previous, warn_due};
#[cfg(unix)]
pub use pill_stdio_log::Watch;

/// The variable that sets [`LIMIT`] in MiB; `0` turns the moving off.
pub const LIMIT_VAR: &str = "PILL_NODE_STDIO_LOG_MAX_MB";
/// What heads the line that begins each fresh file.
const WHO: &str = "pill-node";

/// [`LIMIT`], or what `get(LIMIT_VAR)` says; none when that is `0` (off).
pub fn limit_from(get: impl Fn(&str) -> Option<String>) -> Option<u64> {
    pill_stdio_log::limit_from(LIMIT_VAR, get)
}

/// Moves the node's standard output and error aside whenever they pass the
/// limit: once now, then every minute, on a thread of its own. Said through
/// the node's logging.
pub fn keep_bounded() {
    pill_stdio_log::keep_bounded(WHO, LIMIT_VAR, |said| match &said {
        Said::Off { .. } => tracing::info!("the node's {said}"),
        Said::Moved(moved) => {
            tracing::info!(path = %moved.path.display(), bytes = moved.bytes, fds = ?moved.fds, "the node's log file passed its limit: moved to .old, a fresh one opened in its place")
        }
        Said::Recovered { path, failures } => tracing::info!(path = %path.display(), failures, "the node's log file moves aside again"),
        Said::Failing { path, error, failures } => {
            tracing::warn!(path = %path.display(), error = %error, failures, "the node's log file could not be moved aside; said again less often while it keeps failing")
        }
        Said::NoThread { error } => tracing::warn!(error = %error, "the node's log files are not kept bounded: no thread for it"),
    });
}

/// Moves this process's standard output and error aside once, now, if
/// they are past the limit: no thread, no logging set up, nothing left
/// running. For a process that must stay single-threaded (a coalition
/// worker forks agents) and whose output nothing else bounds: every one
/// shares one file (`coalition-workers.log`), so each start keeps it
/// bounded. What fails is said on standard error, once.
pub fn rotate_once() -> Vec<Rotated> {
    pill_stdio_log::rotate_once(WHO, LIMIT_VAR)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The node's own variable, with the shared default; the moving itself
    /// is tested where it lives (`pill-stdio-log`).
    #[test]
    fn the_nodes_limit_comes_from_its_own_variable() {
        assert_eq!(LIMIT_VAR, "PILL_NODE_STDIO_LOG_MAX_MB");
        assert_eq!(limit_from(|_| None), Some(64 * 1024 * 1024));
        assert_eq!(limit_from(|name| (name == LIMIT_VAR).then(|| "8".into())), Some(8 * 1024 * 1024));
        assert_eq!(limit_from(|name| (name == LIMIT_VAR).then(|| "0".into())), None);
        assert_eq!(limit_from(|name| (name == "PILL_HUB_STDIO_LOG_MAX_MB").then(|| "0".into())), Some(LIMIT), "the hub's variable is the hub's");
    }
}
