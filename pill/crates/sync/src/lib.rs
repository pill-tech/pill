//! The feed to clients.
//!
//! A client draws only from its own copy; the network only keeps that copy
//! current. This crate is the hub's side of that: one WebSocket for each
//! client, on which the hub sends the rows the client always holds (the
//! changes since the revision it has, then every later change in batches),
//! the last pieces of the threads it has on screen or is likely to open,
//! and the answers to the commands it sends. `docs/sync.md` is the
//! protocol, written so a client can be made from it alone.
//!
//! The crate opens neither the record nor the transcripts. It names what it
//! needs as four traits ([`Rows`], [`Pieces`], [`Devices`], [`Commands`])
//! which the hub implements, and gives the hub one object to start
//! ([`Feed::start`]) and one function to call for each connection a client
//! makes ([`Feed::serve`]; [`Feed::serve_channel`] for one whose messages
//! come whole already, end-to-end encrypted, with no WebSocket of the feed's).
//!
//! How it is built:
//!
//! - [`mirror`]: the feed's own copy of the rows clients hold, read once
//!   and then kept current by one read each time the record moves. Every
//!   client is served from it.
//! - [`conn`]: one client's line, a queue with a bound. A client that does
//!   not keep up has what waits for it dropped and is caught up again when
//!   it reads; nobody else waits for it.
//! - [`tails`]: the last screenful of each thread some client holds, read
//!   once and kept current from the pieces as they arrive.
//! - [`warm`]: which threads are kept warm for a client without its asking.
//! - [`feed`]: the feed itself: the pump that follows the record, a
//!   client's hello and catch-up, its commands.
//! - [`gate`]: how much is read of a connection before it is known.
//! - [`codec`]: a frame as bytes.
//! - [`raw`]: a read's file bytes, sent as they are to a line that takes them.
//!
//! Nothing here is specific to one person, one kind of work or one tool.

pub mod codec;
mod conn;
mod feed;
pub mod gate;
mod mirror;
pub mod needs;
pub mod raw;
mod screens;
mod tails;
mod warm;

pub use codec::Packing;
pub use conn::{TERMINAL_BYTES_MOST, TERMINAL_FRAMES_MOST};
pub use feed::{Config, DirectHear, DirectLine, DirectMessage, DirectSay, Feed, FromFeed, Held, LineEnded, LinePush, Stats, ToFeed, WeakFeed, BOARD_FRAME_MOST, DELIVERABLES_PLACES_MOST, SECRET_INTAKE_FRAME_MOST, SECRET_INTAKE_IDLE, SECRET_INTAKE_LINES};
pub use mirror::notice_listed;
pub use needs::{BoardChangedRead, Commands, DeviceNotice, Devices, Fut, Listening, Needs, PageText, PairWaits, PictureData, Pieces, Read, Rewrites, Rows, Since, Who, Whole};
pub use warm::Warmth;
pub use mirror::search_kind_of;
