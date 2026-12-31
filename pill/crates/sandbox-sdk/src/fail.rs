//! A command's end: one JSON object on stdout and an exit code.
//!
//! Anything that did not work is `{"error": {"code", "message"}}` with a
//! non-zero exit: 2 for arguments pill should not have sent (`bad_args`,
//! `invalid_input`, `unknown_command`), 3 for what the provider cannot do
//! (`unsupported`), 1 for the rest.

use crate::http::ApiError;
use crate::redact::{redact_bytes, redact_secrets, redact_url_tokens};
use serde_json::{json, Value};
use std::io::Write;

/// The error codes the spec names, for every provider to say alike.
pub mod codes {
    pub const BAD_ARGS: &str = "bad_args";
    pub const INVALID_INPUT: &str = "invalid_input";
    pub const UNKNOWN_COMMAND: &str = "unknown_command";
    pub const UNSUPPORTED: &str = "unsupported";
    pub const NO_CREDENTIAL: &str = "no_credential";
    pub const INTERNAL: &str = "internal";
    pub const NETWORK: &str = "network";
    pub const TIMEOUT: &str = "timeout";
    pub const UNAUTHORIZED: &str = "unauthorized";
    pub const PAYMENT_REQUIRED: &str = "payment_required";
    pub const RATE_LIMITED: &str = "rate_limited";
    /// Busy for now, and nothing was done: the hub asks again later.
    pub const OVERLOADED: &str = "overloaded";
    pub const CAPACITY_EXHAUSTED: &str = "capacity_exhausted";
    pub const NOT_FOUND: &str = "not_found";
    pub const NOT_PRIVATE: &str = "not_private";
    pub const INBOUND_CLOSED: &str = "inbound_closed";
    pub const BAD_ANSWER: &str = "bad_answer";
    pub const BAD_STDIN: &str = "bad_stdin";
    /// A size `create` cannot give, refused before anything was made: the
    /// hub tries the next provider and counts nothing against this one.
    pub const SIZE_REFUSED: &str = "size_refused";
    pub const CREATE_FAILED: &str = "create_failed";
    pub const RESUME_FAILED: &str = "resume_failed";
    pub const SANDBOX_STOPPING: &str = "sandbox_stopping";
    pub const SNAPSHOT_EXPIRED: &str = "snapshot_expired";
    pub const SAVE_FAILED: &str = "save_failed";
    pub const SYNC_FAILED: &str = "sync_failed";
    /// v1.6: a sandbox's screen could not be made or started.
    pub const SCREEN_FAILED: &str = "screen_failed";
    /// v1.6: an action asked of a screen that does not run: `screen-start`
    /// comes first.
    pub const SCREEN_NOT_RUNNING: &str = "screen_not_running";
    /// v1.6: an action that reached the sandbox and whose end is not known:
    /// it may or may not have been done. Never asked again as it is.
    pub const ACTION_UNCERTAIN: &str = "action_uncertain";
    /// v1.7: a daemon's request the hub cancelled before it was done.
    pub const CANCELLED: &str = "cancelled";
    /// v1.7: an archive with an entry that would land, or lead, outside
    /// `dest`, or that is a device or a FIFO: nothing of it is unpacked.
    pub const UNSAFE_ARCHIVE: &str = "unsafe_archive";
}

/// The exit code of arguments pill should not have sent.
pub const EXIT_ARGS: i32 = 2;
/// The exit code of what the provider cannot do.
pub const EXIT_UNSUPPORTED: i32 = 3;

/// A command's end that is not a success: what it prints, and the code it
/// exits with.
#[derive(Debug, Clone, PartialEq)]
pub struct Fail {
    pub exit: i32,
    pub code: String,
    pub message: String,
}

impl Fail {
    pub fn new(exit: i32, code: &str, message: impl Into<String>) -> Fail {
        Fail { exit, code: code.into(), message: message.into() }
    }

    /// Arguments that do not parse: exit 2, `bad_args`.
    pub fn usage(message: impl Into<String>) -> Fail {
        Fail::new(EXIT_ARGS, codes::BAD_ARGS, message)
    }

    /// A value out of range: exit 2, `invalid_input`.
    pub fn invalid_input(message: impl Into<String>) -> Fail {
        Fail::new(EXIT_ARGS, codes::INVALID_INPUT, message)
    }

    /// A command or option the provider cannot do: exit 3, `unsupported`.
    pub fn unsupported(message: impl Into<String>) -> Fail {
        Fail::new(EXIT_UNSUPPORTED, codes::UNSUPPORTED, message)
    }

    /// A command this plugin does not know: exit 2, `unknown_command`.
    pub fn unknown_command(what: &str) -> Fail {
        Fail::new(EXIT_ARGS, codes::UNKNOWN_COMMAND, format!("`{}` is not a command of this plugin", what.chars().take(80).collect::<String>()))
    }

    /// Not done in time: exit 1, `timeout`.
    pub fn timeout(message: impl Into<String>) -> Fail {
        Fail::new(1, codes::TIMEOUT, message)
    }

    /// An action that may or may not have been done, and why that is not
    /// known: exit 1, `action_uncertain`.
    pub fn uncertain(why: &str) -> Fail {
        Fail::new(1, codes::ACTION_UNCERTAIN, format!("the action may or may not have been done, so look at the screen before asking for it again: {why}"))
    }

    /// The provider answered what cannot be used: exit 1, `bad_answer`.
    pub fn bad_answer(message: impl Into<String>) -> Fail {
        Fail::new(1, codes::BAD_ANSWER, message)
    }

    pub fn json(&self) -> Value {
        json!({ "error": { "code": self.code, "message": self.message } })
    }

    /// The same failure with every `_token=` in its message hidden.
    pub fn scrubbed(self) -> Fail {
        Fail { message: redact_url_tokens(&self.message), ..self }
    }

    /// Hides `secrets` in this failure's message: values that may be shown
    /// on success alone, as a private endpoint's header values
    /// ([`crate::EndpointAnswer::secrets`]), which [`finish`] must print
    /// when the command works and so is never given. A provider scrubs
    /// every failure that may hold one before returning it.
    pub fn scrub(&mut self, secrets: &[&str]) {
        self.message = redact_secrets(&self.message, secrets);
    }
}

/// `create`'s end for a sandbox that was made and then failed (`why`), by
/// how its delete ended (`deleted`: one already gone is `Ok`). Deleted, it
/// is `why`. Not deleted, it is still there and may be billed, so it is
/// answered as `starting` (its id, `state: "starting"`) for pill to keep on
/// its books and destroy: a failure would leave nothing knowing of it. Both
/// reasons are then said on stderr, in one line, `secrets` hidden.
pub fn failed_create<T>(starting: Value, why: Fail, deleted: Result<T, Fail>, secrets: &[&str]) -> Result<Value, Fail> {
    let Err(undeleted) = deleted else { return Err(why) };
    let brief = |text: &str| -> String {
        let hidden = redact_url_tokens(&redact_secrets(text, secrets));
        hidden.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect()
    };
    let id = starting.get("id").and_then(Value::as_str).unwrap_or("");
    let said = format!("warning: sandbox {id} failed and could not be deleted, and is said to be starting: {}; its delete: {}\n", brief(&why.message), brief(&undeleted.message));
    // A stderr nobody reads any more is no reason to fail.
    let _ = std::io::stderr().write_all(said.as_bytes());
    Ok(starting)
}

/// An API's refusal as the spec says it. A credential refused (401, 403)
/// is `unauthorized` unless the provider's own code is one it passes on
/// ([`crate::http::Provider::passed_on`]); a thing not there (404, 410) is
/// `not_found`. With [`crate::http::Provider::v12_codes`], 402 is
/// `payment_required` and 429 `rate_limited`; otherwise, and for every
/// other status, the provider's own code. No answer at all is `network`;
/// a request the client refused to send is `internal`, and one let go of
/// `cancelled`.
impl From<ApiError> for Fail {
    fn from(err: ApiError) -> Fail {
        let provider = err.provider();
        let code = match err.status() {
            Some(_) if provider.passed_on.contains(&err.code()) => err.code().to_owned(),
            Some(401 | 403) => codes::UNAUTHORIZED.to_owned(),
            Some(404 | 410) => codes::NOT_FOUND.to_owned(),
            Some(402) if provider.v12_codes => codes::PAYMENT_REQUIRED.to_owned(),
            Some(429) if provider.v12_codes => codes::RATE_LIMITED.to_owned(),
            Some(_) => err.code().to_owned(),
            None if err.is_network() => codes::NETWORK.to_owned(),
            None if err.is_cancelled() => codes::CANCELLED.to_owned(),
            // A request the client refused to send: the plugin's own mistake.
            None => codes::INTERNAL.to_owned(),
        };
        Fail::new(1, &code, err.to_string())
    }
}

/// What a command printed, and what it exits with.
#[derive(Debug, Clone, PartialEq)]
pub enum Done {
    /// One JSON object on stdout, exit 0.
    Json(Value),
    /// `exec`: the sandbox's own output and exit code, passed through as
    /// bytes, never assumed to be UTF-8.
    Passed { stdout: Vec<u8>, stderr: Vec<u8>, exit: i32 },
}

/// Prints a command's end as the spec has it and gives the code to exit
/// with. Every one of `secrets` is hidden everywhere, success or failure:
/// they are the plugin's own credentials (an API key, a token's id and
/// secret). A failure's message loses its `_token=` values too. What is
/// shown on success alone (a private endpoint's `_token=` URL or its
/// `headers`) is never one of `secrets`: a failure that may hold a header
/// value is scrubbed of it first ([`Fail::scrub`]). A failure never
/// exits 0.
pub fn finish(result: Result<Done, Fail>, secrets: &[&str], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let code = match result {
        Ok(Done::Json(v)) => {
            let _ = writeln!(out, "{}", redact_secrets(&v.to_string(), secrets));
            0
        }
        Ok(Done::Passed { stdout, stderr, exit }) => {
            let _ = out.write_all(&redact_bytes(&stdout, secrets));
            let _ = err.write_all(&redact_bytes(&stderr, secrets));
            exit
        }
        Err(fail) => {
            let fail = fail.scrubbed();
            let _ = writeln!(out, "{}", redact_secrets(&fail.json().to_string(), secrets));
            if fail.exit == 0 {
                1
            } else {
                fail.exit
            }
        }
    };
    let _ = out.flush();
    let _ = err.flush();
    code
}

/// A panic as an answer in JSON, never showing a secret: for `main`,
/// before anything else runs.
pub fn json_panics(plugin: &'static str, secrets: Vec<String>) {
    std::panic::set_hook(Box::new(move |info| {
        let held: Vec<&str> = secrets.iter().map(String::as_str).collect();
        let said = redact_secrets(&info.to_string(), &held);
        let fail = Fail::new(1, codes::INTERNAL, format!("{plugin} failed: {said}"));
        println!("{}", fail.json());
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_create_is_starting_unless_its_sandbox_is_deleted() {
        let starting = json!({ "id": "sb-1", "state": "starting" });
        let why = Fail::new(1, codes::CREATE_FAILED, "it is error");
        assert_eq!(failed_create(starting.clone(), why.clone(), Ok(()), &[]), Err(why.clone()));
        assert_eq!(failed_create(starting.clone(), why, Err::<(), _>(Fail::timeout("late")), &[]), Ok(starting));
    }
    use crate::http::Provider;

    static P: Provider = Provider { name: "acme", passed_on: &["inbound_closed"], v12_codes: true };
    static OLD: Provider = Provider { name: "acme", passed_on: &[], v12_codes: false };

    fn status(provider: &'static Provider, status: u16, code: &str) -> Fail {
        ApiError::Status { provider, status, code: code.into(), message: String::new(), body: Value::Null }.into()
    }

    #[test]
    fn refusals_map_to_the_spec_s_codes() {
        assert_eq!(status(&P, 401, "x").code, "unauthorized");
        assert_eq!(status(&P, 403, "x").code, "unauthorized");
        assert_eq!(status(&P, 403, "inbound_closed").code, "inbound_closed");
        assert_eq!(status(&P, 404, "x").code, "not_found");
        assert_eq!(status(&P, 410, "x").code, "not_found");
        assert_eq!(status(&P, 402, "x").code, "payment_required");
        assert_eq!(status(&P, 429, "x").code, "rate_limited");
        assert_eq!(status(&P, 409, "conflict_x").code, "conflict_x");
        assert_eq!(status(&OLD, 402, "billing").code, "billing");
        assert_eq!(status(&OLD, 429, "slow_down").code, "slow_down");
        let net: Fail = ApiError::Network { provider: &P, why: "down".into() }.into();
        assert_eq!((net.exit, net.code.as_str(), net.message.as_str()), (1, "network", "acme could not be reached: down"));
    }

    #[test]
    fn exits_are_the_spec_s() {
        assert_eq!((Fail::usage("x").exit, Fail::usage("x").code.as_str()), (2, "bad_args"));
        assert_eq!((Fail::invalid_input("x").exit, Fail::invalid_input("x").code.as_str()), (2, "invalid_input"));
        assert_eq!((Fail::unsupported("x").exit, Fail::unsupported("x").code.as_str()), (3, "unsupported"));
        assert_eq!(Fail::unknown_command("zap").json(), json!({ "error": { "code": "unknown_command", "message": "`zap` is not a command of this plugin" } }));
    }

    #[test]
    fn finish_hides_every_secret_and_never_exits_0_on_failure() {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = finish(Err(Fail::new(0, "x", "key s3cr3t-key at https://a?_token=abc")), &["s3cr3t-key"], &mut out, &mut err);
        let out = String::from_utf8(out).unwrap();
        assert_eq!(code, 1);
        assert!(!out.contains("s3cr3t-key") && !out.contains("abc"), "{out}");
        assert!(out.contains("_token=[redacted]"));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = finish(Ok(Done::Passed { stdout: b"o hdr-secret".to_vec(), stderr: b"e s3cr3t-key".to_vec(), exit: 7 }), &["s3cr3t-key", "hdr-secret"], &mut out, &mut err);
        assert_eq!((code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap()), (7, "o [redacted]".into(), "e [redacted]".into()));
        // Binary output passes through byte for byte.
        let binary: Vec<u8> = (0..=255u8).rev().cycle().take(262_144).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(finish(Ok(Done::Passed { stdout: binary.clone(), stderr: vec![0xff, 0xfe], exit: 0 }), &["s3cr3t-key"], &mut out, &mut err), 0);
        assert_eq!((out, err), (binary, vec![0xff, 0xfe]));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        // A private endpoint's URL is its key, shown on success alone.
        assert_eq!(finish(Ok(Done::Json(json!({ "url": "https://a?_token=abc" }))), &[], &mut out, &mut err), 0);
        assert!(String::from_utf8(out).unwrap().contains("_token=abc"));
    }

    #[test]
    fn an_endpoint_s_headers_are_shown_on_success_and_scrubbed_from_a_failure() {
        use crate::EndpointAnswer;
        let answer = EndpointAnswer { url: "https://a".into(), port: Some(80), public: false, headers: [("X-Preview-Token".to_owned(), "hdr-s3cr3t".to_owned())].into(), expires_at: None, lifetime: None };
        let key = ["api-k3y-0001"];
        // Success: the headers reach the hub whole; the key never does.
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(finish(Ok(Done::Json(serde_json::to_value(&answer).unwrap())), &key, &mut out, &mut err), 0);
        let shown: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(shown["headers"], json!({ "X-Preview-Token": "hdr-s3cr3t" }));
        // Failure: scrubbed of the header values, and of the key by `finish`.
        let mut fail = Fail::bad_answer("the provider echoed hdr-s3cr3t with api-k3y-0001");
        fail.scrub(&answer.secrets());
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(finish(Err(fail), &key, &mut out, &mut err), 1);
        let out = String::from_utf8(out).unwrap();
        assert!(!out.contains("hdr-s3cr3t") && !out.contains("api-k3y-0001"), "{out}");
        assert_eq!(out.matches("[redacted]").count(), 2, "{out}");
    }
}
