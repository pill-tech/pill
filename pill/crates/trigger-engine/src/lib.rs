//! Integrations' triggers, polled: one engine for wherever a trigger runs.
//!
//! A trigger that polls a program or a `stdio_mcp` server runs on the node
//! that keeps the integration's profile; one that polls a hosted
//! (`remote_mcp`) server runs in the hub, which holds that sign-in. What a
//! poll came back with is read, told apart, kept and passed on here, the same
//! at both:
//!
//! - **Each event once** ([`TriggerStore`], [`take_items`]). The cursor and
//!   the ids seen are kept, in one transaction, before an event is passed on:
//!   a crash or a restart never passes one on twice. The first poll only
//!   takes note of what is there.
//! - **A change of state** ([`take_state`]). With `diff_fields`, the watched
//!   fields read last are kept, and an event is one of them changing.
//! - **A failure is never a page** ([`read_poll`], [`read_state`],
//!   [`read_tool_result`]). A poll that failed, however it said so, moves no
//!   cursor and changes no baseline.
//! - **Asked at a pace** ([`poll_until`]). Backed off as it fails, held back
//!   as it is told (`429`, `Retry-After`), parked after
//!   [`POLL_CRASH_CONSECUTIVE`] failures in a row.
//!
//! Nothing here runs a program, opens a connection or holds a secret: each
//! side makes its own calls ([`Poller::poll`]) and scrubs what they said
//! before it is read.

mod read;
mod run;
mod store;
mod take;

pub use read::*;
pub use run::*;
pub use store::*;
pub use take::*;

#[cfg(test)]
mod tests;
