//! What a one-off command of the node's logs, on standard error: its report alone is on
//! standard output, and it opens no log file, as the node itself does.

use tracing::Level;

struct OnStderr {
    /// `pill-node <command>`, as each line begins.
    command: &'static str,
    /// What Pill's own code says down to this; all else warnings and errors alone.
    own: Level,
}

/// Warnings and errors, from now on: what a step could not do is said where it
/// happened, not only counted.
pub fn warnings(command: &'static str) {
    let _ = tracing::subscriber::set_global_default(OnStderr { command, own: Level::WARN });
}

/// As [`warnings`], and what Pill's own code says of what it finds: why it refuses a
/// machine is said so, for whoever runs the machine.
pub fn reasons(command: &'static str) {
    let _ = tracing::subscriber::set_global_default(OnStderr { command, own: Level::INFO });
}

impl OnStderr {
    fn says(&self, level: Level, target: &str) -> bool {
        level <= if target.starts_with("pill_") { self.own } else { Level::WARN }
    }
}

impl tracing::Subscriber for OnStderr {
    fn enabled(&self, meta: &tracing::Metadata<'_>) -> bool {
        self.says(*meta.level(), meta.target())
    }
    fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        struct Said(String, String);
        impl tracing::field::Visit for Said {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                use std::fmt::Write;
                if field.name() == "message" {
                    self.0 = format!("{value:?}");
                } else {
                    let _ = write!(self.1, " {}={value:?}", field.name());
                }
            }
        }
        let mut said = Said(String::new(), String::new());
        event.record(&mut said);
        eprintln!("pill-node {}: {}:{}{}", self.command, event.metadata().level(), if said.0.is_empty() { String::new() } else { format!(" {}", said.0) }, said.1);
    }
    fn enter(&self, _span: &tracing::span::Id) {}
    fn exit(&self, _span: &tracing::span::Id) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_is_said_and_no_librarys_chatter() {
        let (gc, check) = (OnStderr { command: "gc", own: Level::WARN }, OnStderr { command: "vm check", own: Level::INFO });
        assert!(check.says(Level::INFO, "pill_node::vm::linux") && check.says(Level::WARN, "hyper"));
        assert!(!check.says(Level::DEBUG, "pill_node::vm::linux") && !check.says(Level::INFO, "hyper"));
        assert!(gc.says(Level::WARN, "pill_node::retention") && !gc.says(Level::INFO, "pill_node::retention"));
    }
}
