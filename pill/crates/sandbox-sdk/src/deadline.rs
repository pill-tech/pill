//! Time budgets: pill gives a long call its time in `PILL_SANDBOX_TIMEOUT_S`
//! and stops waiting then, so a plugin answers [`ANSWER_MARGIN`] before it.

use crate::fail::Fail;
use std::time::{Duration, Instant};

/// The environment variable a long call is told its time in.
pub const TIMEOUT_VAR: &str = "PILL_SANDBOX_TIMEOUT_S";
/// What a call keeps of pill's time to answer in.
pub const ANSWER_MARGIN: Duration = Duration::from_secs(3);
/// The spec's longest waits: `create` for a sandbox to start, `resume` for
/// one to run again, `warm save` for its snapshot to be ready.
pub const CREATE_WAIT: Duration = Duration::from_secs(180);
pub const RESUME_WAIT: Duration = Duration::from_secs(120);
pub const SAVE_WAIT: Duration = Duration::from_secs(600);
/// The most one plain API request may take.
pub const REQUEST: Duration = Duration::from_secs(25);

/// The seconds pill gives the whole call (`PILL_SANDBOX_TIMEOUT_S`), when
/// it gives a number of them.
pub fn call_timeout(raw: Option<&str>) -> Option<u64> {
    raw.and_then(|t| t.trim().parse::<u64>().ok()).filter(|t| *t > 0)
}

/// The time a call has to answer in: pill's, less [`ANSWER_MARGIN`], one
/// second at least. None when pill gives none.
pub fn answer_deadline(call_s: Option<u64>) -> Option<Duration> {
    answer_within(call_s.map(Duration::from_secs))
}

/// [`answer_deadline`] of a time given to the millisecond, as a daemon's
/// request is (`timeout_ms`).
pub fn answer_within(call: Option<Duration>) -> Option<Duration> {
    call.map(|t| t.saturating_sub(ANSWER_MARGIN).max(Duration::from_secs(1)))
}

/// `wait`, cut to end [`ANSWER_MARGIN`] before the time pill gives the
/// whole call, when it gives one.
pub fn within_call(wait: Duration, call_s: Option<u64>) -> Duration {
    within_time(wait, call_s.map(Duration::from_secs))
}

/// [`within_call`] of a time given to the millisecond.
pub fn within_time(wait: Duration, call: Option<Duration>) -> Duration {
    match answer_within(call) {
        Some(answer) => wait.min(answer),
        None => wait,
    }
}

/// The end of a call that may take `overall` in all.
#[derive(Debug, Clone)]
pub struct Deadline {
    at: Instant,
    what: &'static str,
    overall: Duration,
    request: Duration,
}

impl Deadline {
    /// `what` (a command's name, for its `timeout` error) may take `overall`.
    pub fn within(overall: Duration, what: &'static str) -> Deadline {
        Deadline { at: Instant::now() + overall, what, overall, request: REQUEST }
    }

    /// One request may take `most` at most, not [`REQUEST`].
    pub fn with_request(self, most: Duration) -> Deadline {
        Deadline { request: most, ..self }
    }

    pub fn left(&self) -> Duration {
        self.at.saturating_duration_since(Instant::now())
    }

    /// The time one more request may take: the request's most, never past
    /// the end. A `timeout` error once too little is left to ask.
    pub fn request(&self) -> Result<Duration, Fail> {
        let left = self.left();
        if left < Duration::from_millis(200) {
            return Err(Fail::timeout(format!("`{}` did not finish within {} ms", self.what, self.overall.as_millis())));
        }
        Ok(left.min(self.request))
    }

    /// The time the delete of a sandbox that failed may take: what is left,
    /// [`REQUEST`] at most and a second at least, so what became of it is
    /// still answered in pill's time ([`crate::fail::failed_create`]).
    pub fn cleanup(&self) -> Duration {
        self.left().clamp(Duration::from_secs(1), REQUEST)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_s_time_bounds_its_waits() {
        let wait = Duration::from_secs(120);
        assert_eq!(within_call(wait, None), wait);
        assert_eq!(within_call(wait, Some(60)), Duration::from_secs(57));
        assert_eq!(within_call(wait, Some(600)), wait);
        assert_eq!(within_call(wait, Some(2)), Duration::from_secs(1));
        assert_eq!((within_time(wait, Some(Duration::from_millis(4500))), within_time(wait, None)), (Duration::from_millis(1500), wait));
        assert_eq!(answer_deadline(Some(180)), Some(Duration::from_secs(177)));
        assert_eq!((call_timeout(Some(" 60 ")), call_timeout(Some("soon")), call_timeout(Some("0")), call_timeout(None)), (Some(60), None, None, None));
    }

    #[test]
    fn a_deadline_runs_out_as_a_timeout() {
        let d = Deadline::within(Duration::from_secs(60), "count");
        assert_eq!(d.request().unwrap(), REQUEST);
        assert_eq!(d.clone().with_request(Duration::from_secs(5)).request().unwrap(), Duration::from_secs(5));
        assert_eq!((d.cleanup(), Deadline::within(Duration::ZERO, "create").cleanup()), (REQUEST, Duration::from_secs(1)));
        let gone = Deadline::within(Duration::ZERO, "count").request().unwrap_err();
        assert_eq!((gone.code.as_str(), gone.message.as_str()), ("timeout", "`count` did not finish within 0 ms"));
    }
}
