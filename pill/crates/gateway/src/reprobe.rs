//! An address that stopped answering, asked on its own.
//!
//! Once every account that could serve a model has stopped answering, the
//! model is down ([`crate::hub::ModelState::Down`]) and the hub starts no
//! turn on it: no request comes to try the address again, and with no
//! thread left whose request would (each one that failed archived), the
//! model would stay down for good. So while an address is not answering,
//! the gateway asks it itself: one `GET` of its list of models (or its
//! address, where no list can be named), with its key, no tokens spent.
//! Any answer over HTTP below 500 (a 404 or 405 from a proxy that serves
//! only its `POST`, a 401 too: the address answered) lifts what was held
//! against it, as a real answer does ([`crate::relay`]), and the model's
//! state is worked out again: the hub is told it is up, and the turns it
//! held start. A connection that cannot be made or a 5xx leaves it down.
//! A probe back from an address the account has left meanwhile says nothing
//! of where it is now: that is probed next, at once
//! ([`crate::server::Board::probe_left`]).
//!
//! A probe asks only whether the address answers a `GET`. So the account it
//! lifted is on trial ([`crate::server::Board::admit`]): one real request
//! goes first, its canary, and every other waits for its word, at most as
//! long as a short lock ([`crate::pick::Rules::short_lock_ms`]): past that,
//! a waiter is refused (503) with nothing sent, and may send again. An
//! answer lets them all go at once, unless the account has left the address
//! it came from: the trial then stays open for where it is now. A failure
//! puts the address down again on that one send, and the others go to
//! another account that serves, or are refused at once where none can (told
//! not to send the same request again before the next probe), never parked
//! for it nor all woken to fail on it together. A canary still out past its
//! due time, or one that ended with no verdict of its address (slow,
//! silent, out of time), ends the trial: the rest go together. A failure of
//! a send from before the trial opened counts against the address but never
//! shuts that trial.
//!
//! Nothing is sent while every address answers. The wait between probes
//! doubles after each, up to its most, and starts again only once a real
//! request is answered ([`crate::server::Board::probed`]): an address
//! that lists its models while its sends still fail is not asked again
//! and again.

use std::sync::Arc;
use std::time::Duration;

use http_body_util::Full;
use hyper::body::Bytes;
use hyper::http::header::{HeaderName, HeaderValue, ACCEPT, ACCEPT_ENCODING};
use hyper::{Method, Request, Uri};
use hyper_rustls::HttpsConnector;
use hyper_util::rt::TokioExecutor;
use pill_proto::AccountState;

use crate::connect::{tcp, Tcp};
use crate::hub::AccountView;
use crate::relay::has_left;
use crate::server::{wall_now, Core};
use crate::subscription::{self, Via};
use crate::upstream;

/// The client probes go out on. It keeps no connection: a probe is rare.
pub(crate) type Client = hyper_util::client::legacy::Client<HttpsConnector<Tcp>, Full<Bytes>>;

pub(crate) fn client(tls: &upstream::Tls, connect: Duration) -> Client {
    let connector = HttpsConnector::from((tcp(connect, None), tls.clone()));
    hyper_util::client::legacy::Client::builder(TokioExecutor::new())
        .pool_max_idle_per_host(0)
        .build(connector)
}

/// Probes one account whose address is not answering, and tells the hub
/// where that changes a model's state.
pub(crate) async fn probe(core: Arc<Core>, name: String, generation: u64) {
    let rules = &core.config.rules;
    let accounts = core.hub.accounts.copy().await;
    let Some(account) = accounts.iter().find(|account| account.name == name) else {
        // Gone: nothing of it is held, and no model counts it.
        core.board.forget(&name);
        return;
    };
    if !Via::of(account).sendable() || matches!(account.state, AccountState::Off | AccountState::SignIn) {
        // Not one to send to now: a trial of it ends, and what waits on it
        // looks again, to find it so.
        core.board.drop_trial(&name);
        core.board.probe_later(&name, wall_now(), rules);
        return;
    }
    let timeout = Duration::from_millis(rules.probe_timeout_ms.max(1) as u64);
    let status = tokio::time::timeout(timeout, reach(&core, account)).await.unwrap_or_default();
    if has_left(&core, &name, &account.address).await {
        core.board.probe_left(&name, generation, wall_now());
        return;
    }
    let reached = status.is_some_and(answered);
    if core.board.probed(&name, &account.address, generation, reached, wall_now(), rules) {
        let status = status.unwrap_or_default();
        eprintln!("pill-gateway: account `{name}` answers again (a probe of its address got HTTP {status}); its models' states are worked out again");
        core.recheck().await;
    }
}

/// Whether a probe's answer says the address answers: anything over HTTP
/// below 500, as a real answer is judged ([`crate::pick::verdict`]: only
/// a 5xx counts against an address).
pub(crate) fn answered(status: u16) -> bool {
    status < 500
}

/// Where an account's address is probed: its list of models, where its
/// address or its format names one, else the address itself.
pub(crate) fn probe_url(account: &AccountView, list_path: Option<&str>) -> String {
    let base = account.address.trim().trim_end_matches('/');
    if let Some(path) = crate::trial::list_path_for(base) {
        return format!("{}{path}", crate::trial::origin_of(base));
    }
    match list_path {
        Some(path) => subscription::join(base, path),
        None => base.to_owned(),
    }
}

/// Sends one probe to the account's address: the status it answered with,
/// or None where it was not reached. The key goes on as on a real request,
/// and only over a connection the gateway trusts; it is never said.
async fn reach(core: &Core, account: &AccountView) -> Option<u16> {
    let format = core.formats.iter().find(|format| format.name() == account.format);
    let url = probe_url(account, format.map(|format| format.list_path()));
    let uri: Uri = url
        .parse()
        .or_else(|_| account.address.trim().parse())
        .ok()?;
    let mut request = Request::new(Full::new(Bytes::new()));
    *request.method_mut() = Method::GET;
    *request.uri_mut() = uri;
    let headers = request.headers_mut();
    headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
    headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("identity"));
    if let Some(format) = format {
        for (name, value) in format.own_headers() {
            headers.insert(HeaderName::from_static(name), HeaderValue::from_static(value));
        }
        // Without a key the address may still answer (a 401 is an answer).
        if let Ok(credential) = core.keeper.get(account, wall_now()).await {
            let how = account.key_in.clone().unwrap_or_else(|| format.key_in());
            let _ = Via::of(account).put(headers, &how, &credential);
        }
    }
    let answer = core.prober.request(request).await.ok()?;
    Some(answer.status().as_u16())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pick::Rules;
    use crate::server::{Admit, Board};

    fn account(address: &str) -> AccountView {
        AccountView {
            name: "a".into(),
            provider: "north".into(),
            kind: pill_proto::AccountKind::Key,
            format: "messages".into(),
            address: address.into(),
            credential: "c".into(),
            key_in: None,
            models: Default::default(),
            state: AccountState::Ok,
            cause: None,
            until: None,
            locks: vec![],
            windows: vec![],
            billed_by_use: false,
            threads: 0,
            created_rev: Default::default(),
            renew_lead_ms: None,
            harnesses: Vec::new(),
            only_harnesses: false,
            withheld: Default::default(),
            leased: false,
            model_caps: Default::default(),
        }
    }

    fn rules() -> Rules {
        Rules { probe_down_ms: 100, probe_down_max_ms: 400, probe_timeout_ms: 50, ..Rules::default() }
    }

    /// Where the account is, for the board.
    const AT: &str = "http://127.0.0.1:9";

    /// Down: `down_after` failures in a row.
    fn down(board: &Board, rules: &Rules, now: i64) {
        for _ in 0..rules.down_after {
            board.failed("a", AT, now, rules, board.epoch());
        }
    }

    #[test]
    fn any_answer_below_500_is_an_answer() {
        for status in [200, 204, 301, 400, 401, 403, 404, 405, 429] {
            assert!(answered(status), "{status}");
        }
        for status in [500, 502, 503, 504] {
            assert!(!answered(status), "{status}");
        }
    }

    #[test]
    fn the_list_of_models_is_probed_where_one_can_be_named() {
        assert_eq!(probe_url(&account("http://127.0.0.1:9/"), Some("/v1/models")), "http://127.0.0.1:9/v1/models");
        assert_eq!(probe_url(&account("https://api.example.com/v1"), Some("/v1/models")), "https://api.example.com/v1/models");
        assert_eq!(probe_url(&account("https://api.meta.ai/v1"), Some("/v1/models")), "https://api.meta.ai/muse-code/models");
        assert_eq!(probe_url(&account("https://proxy.example.com/base"), None), "https://proxy.example.com/base");
    }

    #[test]
    fn an_address_an_account_left_lifts_only_what_was_held_against_it_there() {
        const NEW: &str = "http://127.0.0.1:10";
        const TTL: i64 = 60_000;
        let rules = rules();

        // Failures at the old address alone: its answer lifts them.
        let board = Board::default();
        down(&board, &rules, 0);
        assert!(board.answered_before_move("a", AT, rules.down_after), "it had counted as not answering");
        assert!(!board.is_down("a", rules.down_after));
        assert!(!board.answered_before_move("a", AT, rules.down_after), "nothing is held now");

        // The last of them where the account is now: they stand, until an
        // answer from there.
        down(&board, &rules, 0);
        board.failed("a", NEW, 10, &rules, board.epoch());
        assert!(!board.answered_before_move("a", AT, rules.down_after));
        assert!(board.is_down("a", rules.down_after));
        assert!(board.answered("a", rules.down_after, board.epoch()));

        // An open trial is for a request sent where it is now.
        let board = Board::default();
        down(&board, &rules, 0);
        board.probes_due(0, &rules);
        assert!(board.probed("a", AT, sent(&board, &rules, 100), true, 110, &rules));
        assert!(!board.answered_before_move("a", AT, rules.down_after));
        assert!(matches!(board.admit("a", 115, TTL), Admit::Canary(_)), "the trial is still open");

        // One that a failure at the old address shut goes with the failure.
        assert!(board.failed("a", AT, 120, &rules, board.epoch()));
        assert_eq!(board.admit("a", 125, TTL), Admit::Shut);
        assert!(board.answered_before_move("a", AT, rules.down_after));
        assert_eq!(board.admit("a", 130, TTL), Admit::Go);
        assert!(board.down(130, rules.down_after).is_empty());
    }

    /// A probe that does not reach where the account is now moves what is
    /// held against it there: a late answer from the address it left lifts
    /// nothing any more.
    #[test]
    fn a_probe_that_fails_where_an_account_moved_holds_its_failures_there() {
        const NEW: &str = "http://127.0.0.1:10";
        let (board, rules) = (Board::default(), rules());
        down(&board, &rules, 0);
        board.probes_due(0, &rules);
        let probe = sent(&board, &rules, 100);
        assert!(!board.probed("a", NEW, probe, false, 110, &rules));
        assert!(!board.answered_before_move("a", AT, rules.down_after), "held at the new address");
        assert!(board.is_down("a", rules.down_after));
        // The new address's own word still lifts it.
        let probe = sent(&board, &rules, 310);
        assert!(board.probed("a", NEW, probe, true, 320, &rules));
    }

    /// A probe back from an address the account has left lifts nothing,
    /// opens no trial and ends none. Its next, of where the account is now,
    /// goes at once, and the wait after it is as it was.
    #[test]
    fn a_probe_of_an_address_an_account_left_says_nothing_and_the_next_goes_at_once() {
        let (board, rules) = (Board::default(), rules());
        down(&board, &rules, 0);
        board.probes_due(0, &rules);
        let left = sent(&board, &rules, 100);
        board.probe_left("a", left, 110);
        assert!(board.is_down("a", rules.down_after));
        assert!(!board.on_trial("a"));
        assert_eq!(board.next_probe(110, &rules), Some(Duration::ZERO));
        let next = sent(&board, &rules, 110);
        // Only the latest probe's word counts, here too.
        board.probe_left("a", left, 120);
        assert!(board.probes_due(120, &rules).is_empty(), "the next is still out");
        assert!(!board.probed("a", AT, next, false, 130, &rules));
        assert!(board.probes_due(329, &rules).is_empty(), "the wait doubled once: 200");

        // A trial its canary shut stays shut.
        let probe = sent(&board, &rules, 330);
        assert!(board.probed("a", AT, probe, true, 340, &rules));
        assert!(board.failed("a", AT, 350, &rules, board.epoch()));
        board.probes_due(350, &rules);
        let left = sent(&board, &rules, 750);
        board.probe_left("a", left, 760);
        assert_eq!(board.admit("a", 765, TTL), Admit::Shut);
    }

    /// The accounts handed out, without their generations.
    fn names(due: Vec<(String, u64)>) -> Vec<String> {
        due.into_iter().map(|(name, _)| name).collect()
    }

    /// The one probe handed out at `now`: its generation.
    fn sent(board: &Board, rules: &Rules, now: i64) -> u64 {
        let due = board.probes_due(now, rules);
        assert_eq!(names(due.clone()), ["a"], "a probe is due at {now}");
        due[0].1
    }

    #[test]
    fn nothing_is_probed_while_every_address_answers() {
        let (board, rules) = (Board::default(), rules());
        assert!(board.probes_due(0, &rules).is_empty());
        board.failed("a", AT, 0, &rules, board.epoch());
        assert!(board.probes_due(10_000, &rules).is_empty(), "one failure is not down");
        let off = Rules { probe_down_ms: 0, ..rules.clone() };
        down(&board, &off, 0);
        assert!(board.probes_due(10_000, &off).is_empty(), "0 probes never");
    }

    #[test]
    fn a_down_address_is_probed_after_its_wait_and_backs_off_while_it_stays_down() {
        let (board, rules) = (Board::default(), rules());
        down(&board, &rules, 0);
        assert!(board.probes_due(0, &rules).is_empty(), "first noticed: waits");
        assert!(board.probes_due(99, &rules).is_empty());
        let first = sent(&board, &rules, 100);
        // Handed out: not again while it is under way.
        assert!(board.probes_due(120, &rules).is_empty());
        assert!(!board.probed("a", AT, first, false, 120, &rules), "still down");
        assert!(board.is_down("a", rules.down_after));
        // The wait doubled (200), then doubles again, up to the most (400).
        assert!(board.probes_due(319, &rules).is_empty());
        let second = sent(&board, &rules, 320);
        assert!(second > first, "every probe sent has a later generation");
        board.probed("a", AT, second, false, 320, &rules);
        let third = sent(&board, &rules, 720);
        board.probed("a", AT, third, false, 720, &rules);
        assert!(board.probes_due(1_119, &rules).is_empty());
        assert_eq!(names(board.probes_due(1_120, &rules)), ["a"], "capped at the most");
    }

    /// The worker that sends probes sleeps until the next is due, and is
    /// woken when that moves nearer: at an address going down, and at a
    /// probe back with no answer.
    #[test]
    fn the_next_probe_is_said_and_told_when_it_moves() {
        let told = |board: &Board| {
            let waker = std::task::Waker::noop();
            std::future::Future::poll(std::pin::pin!(board.probes_moved.notified()), &mut std::task::Context::from_waker(waker)).is_ready()
        };
        let ms = |n| Some(Duration::from_millis(n));
        let (board, rules) = (Board::default(), rules());
        assert_eq!(board.next_probe(0, &rules), None, "every address answers");
        board.failed("a", AT, 0, &rules, board.epoch());
        assert_eq!(board.next_probe(0, &rules), None, "one failure is not down");
        assert!(!told(&board));
        down(&board, &rules, 0);
        assert!(told(&board), "it went down");
        assert!(board.probes_due(0, &rules).is_empty());
        assert_eq!(board.next_probe(0, &rules), ms(100));
        assert_eq!(board.next_probe(60, &rules), ms(40));
        let probe = sent(&board, &rules, 100);
        assert_eq!(board.next_probe(100, &rules), ms(150), "its time, and the wait after it");
        assert!(!told(&board));
        board.probed("a", AT, probe, false, 120, &rules);
        assert!(told(&board), "no answer: the next is due sooner than it was");
        assert_eq!(board.next_probe(120, &rules), ms(200));
        let second = sent(&board, &rules, 320);
        board.probed("a", AT, second, true, 330, &rules);
        assert_eq!(board.next_probe(330, &rules), None, "it answers again");
        let off = Rules { probe_down_ms: 0, ..rules };
        down(&board, &off, 400);
        assert_eq!(board.next_probe(400, &off), None, "0 probes never");
    }

    #[test]
    fn a_probe_answered_lifts_the_address_and_only_a_request_served_starts_the_wait_again() {
        let (board, rules) = (Board::default(), rules());
        down(&board, &rules, 0);
        board.probes_due(0, &rules);
        let probe = sent(&board, &rules, 100);
        assert!(board.probed("a", AT, probe, true, 110, &rules), "the address answers again");
        assert!(!board.is_down("a", rules.down_after));
        assert!(board.probes_due(10_000, &rules).is_empty(), "nothing down, nothing probed");

        // Its sends still fail: down again. The next probe waits the
        // longer wait (200), not the first (100): no thrash.
        down(&board, &rules, 1_000);
        assert!(board.probes_due(1_000, &rules).is_empty());
        assert!(board.probes_due(1_199, &rules).is_empty());
        let probe = sent(&board, &rules, 1_200);
        assert!(board.probed("a", AT, probe, true, 1_210, &rules));
        down(&board, &rules, 2_000);
        board.probes_due(2_000, &rules);
        assert!(board.probes_due(2_399, &rules).is_empty(), "the wait grew to its most");
        let probe = sent(&board, &rules, 2_400);
        assert!(board.probed("a", AT, probe, true, 2_410, &rules));

        // An answer that serves nothing (a 429, a 404 on its send) lifts the
        // address but leaves the wait as it grew.
        down(&board, &rules, 3_000);
        assert!(board.answered("a", rules.down_after, board.epoch()), "an answer lifts it");
        down(&board, &rules, 3_100);
        board.probes_due(3_100, &rules);
        assert!(board.probes_due(3_499, &rules).is_empty(), "the wait is still its most");
        let probe = sent(&board, &rules, 3_500);
        assert!(board.probed("a", AT, probe, true, 3_510, &rules));

        // A real request served: the wait starts again from the first.
        board.served("a", "m", board.epoch());
        down(&board, &rules, 5_000);
        board.probes_due(5_000, &rules);
        assert_eq!(names(board.probes_due(5_100, &rules)), ["a"]);
    }

    #[test]
    fn a_probe_sent_before_the_latest_never_lifts_a_later_outage() {
        let (board, rules) = (Board::default(), rules());
        down(&board, &rules, 0);
        board.probes_due(0, &rules);
        let stale = sent(&board, &rules, 100);
        // No word of it: after its own time and the wait, it is sent again.
        let latest = sent(&board, &rules, 100 + 50 + 100);
        assert_ne!(stale, latest);
        // The first one's worker comes back late: its word counts for nothing.
        assert!(!board.probed("a", AT, stale, true, 300, &rules));
        assert!(board.is_down("a", rules.down_after));
        assert!(board.probed("a", AT, latest, true, 310, &rules));
        assert!(!board.is_down("a", rules.down_after));

        // Down again later: a probe of the earlier outage lifts nothing.
        down(&board, &rules, 1_000);
        board.probes_due(1_000, &rules);
        assert!(!board.probed("a", AT, latest, true, 1_010, &rules), "an earlier outage's probe");
        assert!(board.is_down("a", rules.down_after));
        let now = sent(&board, &rules, 1_200);
        assert!(board.probed("a", AT, now, true, 1_210, &rules));
    }

    /// A real answer that serves nothing (a 429, a 4xx) while a probe is
    /// out: the probe's word coming back says nothing, opening no trial on
    /// an address already answering, and the wait it grew stays.
    #[test]
    fn a_probe_out_when_a_real_answer_comes_says_nothing_and_keeps_its_wait() {
        let (board, rules) = (Board::default(), rules());
        down(&board, &rules, 0);
        board.probes_due(0, &rules);
        let first = sent(&board, &rules, 100);
        board.probed("a", AT, first, false, 120, &rules);
        // The wait is 200 now; the next probe goes out at 320.
        let out = sent(&board, &rules, 320);
        assert!(board.answered("a", rules.down_after, board.epoch()), "the answer lifts it");
        assert!(!board.probed("a", AT, out, true, 330, &rules), "the probe out says nothing");
        assert!(!board.on_trial("a"), "no trial on an address already answering");
        assert_eq!(board.admit("a", 330, TTL), Admit::Go);
        assert!(!board.is_down("a", rules.down_after));
        // Down again: the wait its probes grew (200) stays, neither doubled
        // by the word said nothing of nor reset as a request served resets
        // it. The probe the answer left due goes at once; not reached, the
        // wait doubles from 200 to 400, not from the first wait (100).
        down(&board, &rules, 1_000);
        let next = sent(&board, &rules, 1_000);
        assert!(!board.probed("a", AT, next, false, 1_010, &rules));
        assert!(board.probes_due(1_409, &rules).is_empty(), "the grown wait doubled: 400");
        let last = sent(&board, &rules, 1_410);
        assert!(board.probed("a", AT, last, true, 1_420, &rules), "the latest probe's word counts");
        assert!(board.on_trial("a"));
    }

    /// How long a canary may be out with no word, in these tests.
    const TTL: i64 = 1_000;

    /// Lifted by a probe: on trial ([`Board::admit`]). One canary at a
    /// time; one that went with no word lets another go in its place; an
    /// answer ends the trial and every request goes.
    #[test]
    fn a_probe_lifted_address_takes_one_canary_and_its_answer_lets_the_others_go() {
        let (board, rules) = (Board::default(), rules());
        assert_eq!(board.admit("a", 0, TTL), Admit::Go, "no trial: as any request");
        down(&board, &rules, 0);
        board.probes_due(0, &rules);
        assert_eq!(board.admit("a", 0, TTL), Admit::Go, "down, never lifted by a probe: no trial");
        let probe = sent(&board, &rules, 100);
        assert!(board.probed("a", AT, probe, true, 110, &rules));
        assert!(board.on_trial("a"));
        let Admit::Canary(first) = board.admit("a", 120, TTL) else { panic!("the first request is its canary") };
        assert_eq!(board.admit("a", 130, TTL), Admit::Wait(120 + TTL), "one canary at a time, until its due time");
        assert_eq!(board.admit("b", 130, TTL), Admit::Go, "another account is not on trial");
        // Its canary went with no word of the address (its caller gone):
        // another goes in its place.
        board.canary_gone("a", first);
        let Admit::Canary(next) = board.admit("a", 140, TTL) else { panic!("another canary") };
        assert_ne!(next, first);
        board.canary_gone("a", first);
        assert!(matches!(board.admit("a", 150, TTL), Admit::Wait(_)), "an earlier canary's word changes nothing");
        // Served: over, and every request goes.
        board.served("a", "m", board.epoch());
        assert!(!board.on_trial("a"));
        assert_eq!(board.admit("a", 160, TTL), Admit::Go);
        board.canary_gone("a", next);
        assert_eq!(board.admit("a", 170, TTL), Admit::Go);

        // An answer that serves nothing (a 429) answers too: over.
        down(&board, &rules, 1_000);
        board.probes_due(1_000, &rules);
        let probe = sent(&board, &rules, 1_200);
        assert!(board.probed("a", AT, probe, true, 1_210, &rules));
        assert!(matches!(board.admit("a", 1_220, TTL), Admit::Canary(_)));
        board.answered("a", rules.down_after, board.epoch());
        assert_eq!(board.admit("a", 1_230, TTL), Admit::Go);

        // An account gone takes its trial along.
        down(&board, &rules, 2_000);
        board.probes_due(2_000, &rules);
        let probe = sent(&board, &rules, 2_400);
        assert!(board.probed("a", AT, probe, true, 2_410, &rules));
        board.forget("a");
        assert!(!board.on_trial("a"));

        // As does one not to send to now (off, a sign-in).
        down(&board, &rules, 3_000);
        board.probes_due(3_000, &rules);
        let probe = sent(&board, &rules, 3_100);
        assert!(board.probed("a", AT, probe, true, 3_110, &rules));
        assert!(board.on_trial("a"));
        board.drop_trial("a");
        assert!(!board.on_trial("a"));
        assert_eq!(board.admit("a", 3_120, TTL), Admit::Go);
    }

    /// The canary's send fails: the address is down again at once, on one
    /// failure, and its trial is shut: every other request bound only for
    /// it is refused at once, none sent and none parked, until the next
    /// probe finds it answering and lets one more canary go. Shut, it is
    /// passed over wherever another account can serve, its time to be tried
    /// again come or not. A probe that reaches nothing ends the trial, the
    /// address passed over as at any address not answering.
    #[test]
    fn a_canary_that_fails_puts_its_address_down_at_once_and_shuts_its_trial_until_the_next_probe() {
        let (board, rules) = (Board::default(), rules());
        down(&board, &rules, 0);
        board.probes_due(0, &rules);
        let probe = sent(&board, &rules, 100);
        assert!(board.probed("a", AT, probe, true, 110, &rules));
        assert!(board.down(110, rules.down_after).is_empty(), "lifted: not passed over");
        let Admit::Canary(ticket) = board.admit("a", 115, TTL) else { panic!("a canary") };
        assert!(board.failed("a", AT, 120, &rules, board.epoch()), "down at once: one failure, not {}", rules.down_after);
        assert!(board.is_down("a", rules.down_after));
        board.canary_gone("a", ticket);
        assert_eq!(board.admit("a", 125, TTL), Admit::Shut, "shut: refused at once, and no second canary");
        // Passed over, long after its time to be tried again.
        let later = 120 + rules.retry_down_ms * 10;
        assert_eq!(board.down(later, rules.down_after), ["a"], "shut: passed over, due or not");
        assert!(!board.failed("a", AT, 130, &rules, board.epoch()), "down already");
        // The next probe waits the doubled wait, and lets one more go.
        board.probes_due(130, &rules);
        assert!(board.probes_due(329, &rules).is_empty());
        let probe = sent(&board, &rules, 330);
        assert!(board.probed("a", AT, probe, true, 340, &rules));
        assert!(!board.is_down("a", rules.down_after));
        assert!(board.down(later, rules.down_after).is_empty(), "open again: not passed over");
        assert!(matches!(board.admit("a", 345, TTL), Admit::Canary(_)));
        assert!(matches!(board.admit("a", 346, TTL), Admit::Wait(_)));
        // Shut again; the next probe reaches nothing: the trial ends.
        assert!(board.failed("a", AT, 350, &rules, board.epoch()));
        board.probes_due(350, &rules);
        assert!(board.probes_due(749, &rules).is_empty(), "the wait at its most");
        let probe = sent(&board, &rules, 750);
        assert!(!board.probed("a", AT, probe, false, 760, &rules));
        assert!(!board.on_trial("a"));
        assert!(board.is_down("a", rules.down_after));
        assert_eq!(board.admit("a", 770, TTL), Admit::Go, "passed over as for any address not answering");
    }

    /// A canary still out past its due time, with no word, ends its trial:
    /// the request that finds it so goes, and every other with it. One that
    /// ended with no verdict (slow, silent, out of time) ends it at once.
    #[test]
    fn a_canary_out_past_its_time_or_ended_with_no_verdict_ends_the_trial() {
        let (board, rules) = (Board::default(), rules());
        down(&board, &rules, 0);
        board.probes_due(0, &rules);
        let probe = sent(&board, &rules, 100);
        assert!(board.probed("a", AT, probe, true, 110, &rules));
        let Admit::Canary(held) = board.admit("a", 200, TTL) else { panic!("a canary") };
        assert_eq!(board.admit("a", 200 + TTL - 1, TTL), Admit::Wait(200 + TTL));
        assert_eq!(board.admit("a", 200 + TTL, TTL), Admit::Go, "its time is up: the trial ends");
        assert!(!board.on_trial("a"));
        assert_eq!(board.admit("a", 200 + TTL, TTL), Admit::Go);
        // Its word, late, changes nothing.
        board.canary_gone("a", held);
        board.canary_unjudged("a", held);
        assert_eq!(board.admit("a", 200 + TTL, TTL), Admit::Go);

        // Ended with no verdict: over at once, before its time.
        down(&board, &rules, 2_000);
        board.probes_due(2_000, &rules);
        let probe = sent(&board, &rules, 2_200);
        assert!(board.probed("a", AT, probe, true, 2_210, &rules));
        let Admit::Canary(slow) = board.admit("a", 2_220, TTL) else { panic!("a canary") };
        board.canary_unjudged("a", slow - 1);
        assert!(board.on_trial("a"), "another canary's word changes nothing");
        board.canary_unjudged("a", slow);
        assert!(!board.on_trial("a"));
        assert_eq!(board.admit("a", 2_230, TTL), Admit::Go);
    }

    /// A send that went before the account's trial opened (a stream
    /// committed before its outage, ending only after a probe lifted it)
    /// ends no trial: only a send of its epoch or later does.
    #[test]
    fn an_answer_to_a_send_from_before_the_trial_ends_nothing_of_it() {
        let (board, rules) = (Board::default(), rules());
        let before = board.epoch();
        down(&board, &rules, 0);
        board.probes_due(0, &rules);
        let probe = sent(&board, &rules, 100);
        assert!(board.probed("a", AT, probe, true, 110, &rules));
        assert!(board.epoch() > before);
        assert!(!board.answered("a", rules.down_after, before));
        board.served("a", "m", before);
        assert!(board.on_trial("a"), "a send from before it ended it");
        assert!(matches!(board.admit("a", 120, TTL), Admit::Canary(_)));
        // The canary's own answer, of its epoch, ends it.
        board.answered("a", rules.down_after, board.epoch());
        assert!(!board.on_trial("a"));

        // Shut by its canary, a late answer from before keeps it so.
        down(&board, &rules, 1_000);
        board.probes_due(1_000, &rules);
        let probe = sent(&board, &rules, 1_200);
        assert!(board.probed("a", AT, probe, true, 1_210, &rules));
        let stale = board.epoch() - 1;
        assert!(board.failed("a", AT, 1_220, &rules, board.epoch()));
        assert!(!board.answered("a", rules.down_after, stale), "lifts nothing");
        assert!(board.is_down("a", rules.down_after));
        assert_eq!(board.admit("a", 1_230, TTL), Admit::Shut);
    }

    /// A send from before the trial opened (under way when its probe lifted
    /// the account) that fails only now counts against the address, and
    /// nothing more: the newer trial stays open, its canary still out. A
    /// failure of a send of the trial's epoch or later shuts it at once
    /// (Track C FU R2 m4).
    #[test]
    fn a_failure_of_a_send_from_before_the_trial_never_shuts_it() {
        let (board, rules) = (Board::default(), rules());
        let before = board.epoch();
        down(&board, &rules, 0);
        board.probes_due(0, &rules);
        let probe = sent(&board, &rules, 100);
        assert!(board.probed("a", AT, probe, true, 110, &rules));
        let epoch = board.epoch();
        assert!(epoch > before);
        let Admit::Canary(_) = board.admit("a", 115, TTL) else { panic!("a canary") };

        // Stale: counted, the trial left open with its canary out.
        assert!(!board.failed("a", AT, 120, &rules, before), "one failure is not down");
        assert!(board.on_trial("a"));
        assert!(!board.is_down("a", rules.down_after));
        assert_eq!(board.admit("a", 125, TTL), Admit::Wait(115 + TTL), "its canary still out");
        assert!(board.down(125, rules.down_after).is_empty(), "open: not passed over");
        // Counted all the same: enough of them in a row put it down, the
        // trial still left open.
        for n in 1..rules.down_after {
            let now = 130 + i64::from(n);
            assert_eq!(board.failed("a", AT, now, &rules, before), n + 1 == rules.down_after, "failure {}", n + 1);
        }
        assert!(board.is_down("a", rules.down_after));
        assert!(board.on_trial("a"));
        assert!(matches!(board.admit("a", 140, TTL), Admit::Wait(_)), "the trial is still open");
        // Down by those stale failures, it is passed over where another can
        // serve until its retry is due, its open trial notwithstanding; and
        // no probe goes while its canary is out: the lifted probe's wait
        // starts again from now (Track C FU Residuals 2 Mi-2).
        assert_eq!(board.down(140, rules.down_after), ["a"], "down: passed over");
        assert!(board.probes_due(140, &rules).is_empty(), "no probe yet: its wait starts again");

        // Of its epoch: shut at once, its canary dropped.
        assert!(!board.failed("a", AT, 150, &rules, epoch), "down already");
        assert_eq!(board.admit("a", 155, TTL), Admit::Shut);
        assert_eq!(board.down(155, rules.down_after), ["a"]);

        // A fresh trial, a send of its epoch: down at once on one failure.
        board.probes_due(155, &rules);
        let probe = sent(&board, &rules, 1_000);
        assert!(board.probed("a", AT, probe, true, 1_010, &rules));
        assert!(!board.is_down("a", rules.down_after));
        let Admit::Canary(_) = board.admit("a", 1_015, TTL) else { panic!("a canary") };
        assert!(!board.failed("a", AT, 1_020, &rules, epoch), "an earlier trial's send: counted only");
        assert!(board.on_trial("a"));
        assert!(matches!(board.admit("a", 1_025, TTL), Admit::Wait(_)));
        assert!(board.failed("a", AT, 1_030, &rules, board.epoch()), "down at once");
        assert_eq!(board.admit("a", 1_035, TTL), Admit::Shut);
    }

    /// A caller refused for a shut trial is told when the next probe of its
    /// address is due, in whole seconds between 1 and 60; nothing where no
    /// probe is ahead.
    #[test]
    fn the_wait_until_the_next_probe_is_told_in_whole_seconds() {
        let (board, rules) = (Board::default(), rules());
        assert_eq!(board.probe_wait_secs("a", 0), None, "never down: no probe");
        down(&board, &rules, 0);
        board.probes_due(0, &rules);
        // First due at `probe_down_ms` (100 ms): rounded up to a second.
        assert_eq!(board.probe_wait_secs("a", 0), Some(1));
        assert_eq!(board.probe_wait_secs("a", 100), None, "due now: none ahead");
        // Lifted by a probe, then shut by its canary: the next goes the
        // wait after the probe loop looks again.
        let probe = sent(&board, &rules, 100);
        assert!(board.probed("a", AT, probe, true, 110, &rules));
        let Admit::Canary(_) = board.admit("a", 115, TTL) else { panic!("a canary") };
        assert!(board.failed("a", AT, 120, &rules, board.epoch()));
        assert_eq!(board.admit("a", 125, TTL), Admit::Shut);
        assert_eq!(board.probe_wait_secs("a", 125), Some(1));
        // Far off: told at most a minute.
        let far = Board::default();
        let slow = Rules { probe_down_ms: 600_000, probe_down_max_ms: 600_000, ..rules.clone() };
        down(&far, &slow, 0);
        far.probes_due(0, &slow);
        assert_eq!(far.probe_wait_secs("a", 0), Some(60));
        assert_eq!(far.probe_wait_secs("a", 598_500), Some(2));
    }

    #[test]
    fn a_gone_account_is_forgotten_and_a_request_served_meanwhile_wins() {
        let (board, rules) = (Board::default(), rules());
        down(&board, &rules, 0);
        board.probes_due(0, &rules);
        sent(&board, &rules, 100);
        board.forget("a");
        assert!(!board.is_down("a", rules.down_after));
        assert!(board.probes_due(10_000, &rules).is_empty());
        // A real request served meanwhile: the probe's word changes nothing.
        down(&board, &rules, 20_000);
        board.probes_due(20_000, &rules);
        let probe = sent(&board, &rules, 20_100);
        board.answered("a", rules.down_after, board.epoch());
        board.served("a", "m", board.epoch());
        assert!(!board.probed("a", AT, probe, true, 20_110, &rules));
    }
}
