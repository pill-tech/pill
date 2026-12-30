//! What every pill sandbox provider plugin shares.
//!
//! A provider plugin (`pill-sandbox-<name>`) speaks the Pill Sandbox Plugin
//! API (`docs/pill-sandbox-plugin-spec.md`): one command per call, one JSON
//! object on stdout, and `{"error": {"code", "message"}}` with a non-zero
//! exit for anything that did not work. This crate holds the parts that
//! are the same for every provider, so each plugin is its API alone:
//!
//! - [`fail`]: [`Fail`], [`Done`], the spec's error [`codes`] and exits, and
//!   [`finish`], which prints an answer with every secret hidden.
//! - [`args`]: the `--` barrier before a sandbox's id, options each known
//!   and given once, flags, and values checked before anything is asked.
//! - [`mod@redact`]: keys, header values and `_token=` URLs never printed.
//! - [`deadline`]: `PILL_SANDBOX_TIMEOUT_S` budgets and per-call deadlines.
//! - [`untar`]: a work tree unpacked under one folder and nowhere else.
//! - [`http`]: a provider's REST API over rustls (`ring`) and hyper.
//! - [`protocol`]: `describe`'s, `endpoint`'s and the screens' answers as
//!   types, v1.2 resources and header-authenticated endpoints included.
//! - [`util`]: environment, times, names and idempotency keys.
//! - `testing` (feature `testing`): a stand-in API with faults on demand,
//!   a runner that fails on any printed secret, and conformance checks.

pub mod args;
pub mod deadline;
pub mod fail;
pub mod http;
pub mod protocol;
pub mod redact;
pub mod untar;
pub mod util;

#[cfg(any(test, feature = "testing"))]
pub mod testing;

pub use args::{after_dashes, exit_code, flag, no_more, one_of, option, options, port, sandbox_id, shell_line};
pub use deadline::{answer_deadline, call_timeout, within_call, Deadline, ANSWER_MARGIN, TIMEOUT_VAR};
pub use fail::{codes, finish, json_panics, Done, Fail};
pub use http::{segment, Api, ApiError, Auth, Method, Provider};
pub use protocol::{Capabilities, Describe, DescribeAndroid, DescribeMacos, DescribeResources, DescribeWindows, EndpointAnswer, EndpointRevokeAnswer, Fields, RamGb, SizeTier};
pub use protocol::{ScreenActionAnswer, ScreenActionRequest, ScreenStartAnswer, ScreenStopAnswer, ScreenStreamAnswer, ScreenStreamRevokeAnswer, ScreenTakeoverAnswer, ScreenVncAnswer};
pub use redact::{has_url_token, redact, redact_bytes, redact_secrets, redact_url_tokens};
pub use util::epoch_s;

/// The name pill always gives a provider's key, besides its own.
pub const CREDENTIAL_VAR: &str = "PILL_SANDBOX_CREDENTIAL";

/// The name pill gives `resume` an optional keep-alive time in: a positive
/// number of seconds the sandbox's auto-stop is moved to at least, from
/// now, once it runs (never earlier). A plugin that sets no auto-stop, or
/// cannot move one, ignores it.
pub const TTL_VAR: &str = "PILL_SANDBOX_TTL_S";
