//! `gateway-failover`: four threads' model requests through the real
//! picker (`pill_gateway::pick::pick`, `free`, `verdict`, `untimed_lock`,
//! `spent_lock`, `quota_reads_free`), the real learning of an answer
//! (`pill_gateway::hub::learn`) and the real board of what the gateway
//! remembers between requests (`pill_gateway::server::Board`), over three
//! API-key accounts that serve two models, on a clock only the test moves
//! ([`VirtualClock`]).
//!
//! A thread asks for a model (any account, or only those its reach
//! covers); the account picked answers: fine, "try again" with or without
//! a time (429), out of what it pays with (402), its key refused (401: a
//! sign-in, or limited for a while where no new key could be had now),
//! failed (5xx), unreachable, or a stream that says nothing in its time.
//! The host carries each answer through a simplified relay loop that calls
//! the board as `relay.rs` does, in the same order: `Board::down` before
//! each pick, `Board::admit` for the account picked, `Board::trying` and
//! `Board::epoch` as it is sent, then `Board::answered`, `Board::served`,
//! `Board::failed`, `Board::put_off` and `Board::strike` (429),
//! `Board::spent` (402), `Board::canary_unjudged` and `Board::canary_gone`
//! by its answer. After every action it asks `Board::probes_due`, as the
//! gateway's beat does, and the test delivers each probe's word
//! (`Board::probed`), the latest sent or an older one. Requests that wait
//! out a short lock, or are parked behind a canary, resume later; the
//! member switches accounts off and on; the hub learns an account limited,
//! or signed in again; any request may be cancelled.
//!
//! The loop is not `relay.rs` (private to `pill-gateway`), and differs from
//! it in these ways:
//!
//! - the relay passes over an account that failed a request for the rest
//!   of that request (`failed_accounts`, relay.rs:1108); here a retry may
//!   pick it again;
//! - every request here is held whole and answered whole: a 5xx is sent
//!   again within `Rules::attempts`, and a fine answer is judged at once
//!   (the relay judges a stream only once it says something);
//! - a stream that says nothing in its time (`Silent`) is sent again only
//!   where `cap` was set when it went (relay.rs:1558 `Peeked::Silent if
//!   cap.is_some()`: another healthy account would take the request, held
//!   whole, with attempts left), and is held against no account; otherwise
//!   the address counts as answering and the request is handed back. The
//!   host works `cap` out with the same `pick`, as the relay does;
//! - an address that cannot be reached is counted (`Board::failed`), and
//!   the relay sends the request on once, to another account, while the
//!   address counts as not answering (`unreached`); here it is sent again
//!   within `Rules::attempts` while the address counts as not answering,
//!   and may go back to it;
//! - a 401 renews the credential first, and a renewal that works sends
//!   again; here the renewal never works: `Refused` is a sign-in,
//!   `RefusedLater` is `Limited` for the relay's `RENEWAL_COOLDOWN_MS`;
//! - a request parked behind a trial (`Admit::Wait`) wakes on
//!   `Board::trial_changed` or at its canary's due time; here it asks again
//!   when the test resumes it, and is given up once it has waited
//!   `Rules::short_lock_ms` in all; one bound for an account whose trial
//!   its canary shut (`Admit::Shut`) is refused at once, as the relay's
//!   `Admitted::Shut`, never parked for the next probe;
//! - a probe's word comes when the test delivers it, not within
//!   `Rules::probe_timeout_ms`; the model states are told to no hub, and of
//!   `Core::recheck` only the end of a trial of an account off or signed out
//!   (`Board::drop_trial`) is kept;
//! - `pick::Ask::prefer` is always `&[]`: the order of preferred accounts is
//!   covered by the unit tests of `crates/gateway/src/pick.rs`, not here.
//!
//! What the picker and the learning promise, read against the account
//! copies with everything learned:
//!
//! - a request goes only to an account free now for its model, within the
//!   thread's reach (`gw-cooldown-respected`), and never to one limited
//!   until a time still to come, or with no end known
//!   (`gw-limited-until-respected`);
//! - an address not answering is passed over while another free one
//!   answers, and asked only when none does or the thread may not move
//!   (`gw-down-passed-over`);
//! - a thread stays on its account while it is free and answering, and is
//!   moved only from it, saying so, only while it may move
//!   (`gw-bound-sticky`);
//! - a wait ends after now and within the short-lock budget, counting what
//!   the request already waited; with every account cooling down past it,
//!   the answer is an explicit refusal, never a wait or a send
//!   (`gw-wait-bounded`, `gw-explicit-when-cooling`);
//! - a lock lasts what its verdict earns, never shorter for one more in a
//!   row, never past its most, and holds that model alone; a 402 while an
//!   earlier 402's lock is on is `SpentLock::Held` and never grows it; the
//!   third 429 within `STRIKE_WINDOW_MS` while the quota reads free locks
//!   for `STRIKE_LOCK_MS` at least (`gw-lock-backoff-bounded`).
//!
//! What the board promises, read against what its doc comments say it does
//! (a shadow the host keeps beside it, never the board's own fields):
//!
//! - one probe at a time per address not answering: an address is handed
//!   out again only after its probe's time and the wait after it; that wait
//!   doubles after each probe up to `Rules::probe_down_max_ms` and starts
//!   again only once a real request is served; a probe sent before the
//!   latest, or still out when a real answer came, says nothing, and never
//!   lifts a newer outage nor opens a trial on an address answering
//!   (`gw-reprobe-single-flight`);
//! - an account a probe lifted takes one canary at a time
//!   (`Admit::Canary`) while every other request waits (`Admit::Wait`); a
//!   failed send shuts the trial (`Admit::Shut`: refused at once, never
//!   parked) and passes the account over; a send that
//!   went before the trial opened never ends it; a canary gone with no word
//!   frees its slot; one with no verdict of its address ends the trial
//!   (`gw-trial-canary-no-stampede`);
//! - once a request tries an address not answering, the others pass it
//!   over for `Rules::retry_down_ms` (`gw-down-retry-no-stampede`).
//!
//! The host also keeps its own books ([`ObligationLedger`]): every request
//! it opened is resolved once and none is left open when nothing is in
//! flight (`host-ledger-consistent`). That checks the host's loop, not
//! `pill-gateway`.
//!
//! Not driven here, for they need real sockets and the wall clock: a
//! mid-stream failover never replaying emitted tokens, and usage never
//! counted twice on a retry (`relay`); a cancelled request never leaking
//! in-flight quota (`ledger`, `live`). `pill-gateway`'s own
//! `tests/seam_invariants.rs` proves them over `server::Gateway` and
//! `memory::MemoryHub`.
//!
//! Planted bug `gw-pick-unlearned`: the picker is given the accounts as the
//! hub last copied them, without what the gateway learned since, so a
//! request is sent again to the account that just said "try again".

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use pill_gateway::hub::{learn, AccountView, Learned};
use pill_gateway::pick::{free, pick, quota_reads_free, spent_lock, untimed_lock, verdict, Ask, Free, Pick, Rules, Verdict};
use pill_gateway::server::{Admit, Board, SpentLock, STRIKES, STRIKE_LOCK_MS, STRIKE_WINDOW_MS};
use pill_proto::{AccountKind, AccountState, Millis, Window, WindowKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tear_host::{Choice, CoverRequirement, Failure, Host, HostCtx, Hosts, Sent, Test, TestInfo, World};

use crate::sim::{ObligationLedger, Resolution, Violation, VirtualClock};
use crate::world::START;

pub const BUG: &str = "gw-pick-unlearned";
const HOST: &str = "gateway";
const THREADS: usize = 4;
const ACCOUNTS: [&str; 3] = ["a1", "a2", "a3"];
const MODELS: [&str; 2] = ["m1", "m2"];
const FORMAT: &str = "messages";
/// How long a canary is given before its trial ends: the relay's
/// `failover_first_byte` with the default waits (half of 300 s, at most
/// 60 s).
const CANARY_TTL_MS: Millis = 60_000;
/// How long an account whose key could not be renewed now is limited
/// (relay.rs `RENEWAL_COOLDOWN_MS`).
const RENEWAL_COOLDOWN_MS: Millis = 30_000;

/// How an account answers a request.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Ok,
    /// 429, with a `retry-after` of this many seconds or none.
    TryLater { after_s: Option<u64> },
    /// 402.
    Spent,
    /// 401, and no newer key could be had: a sign-in.
    Refused,
    /// 401, and no key could be had now: limited for a while.
    RefusedLater,
    /// 503.
    Failed,
    /// No connection at all: the address is not answering.
    Unreachable,
    /// A stream that says nothing in its time.
    Silent,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum GwAct {
    /// Thread `t` asks for model `m`; with `reach`, only accounts a1 and a2
    /// cover it; with `new`, it is a new thread, bound to no account yet.
    Ask { t: usize, m: usize, reach: bool, new: bool },
    /// The account thread `t`'s request was sent to answers.
    Answer { t: usize, how: Answer },
    /// Thread `t`'s waiting request asks again.
    Resume { t: usize },
    /// Thread `t`'s caller goes away.
    Cancel { t: usize },
    /// The member switches account `a` off, or back on.
    Toggle { a: usize },
    /// The hub learns account `a` limited as a whole: for `for_s` seconds,
    /// or with no end known.
    Limit { a: usize, for_s: Option<u64> },
    /// Account `a` is signed in again, or its limit is read over.
    Restore { a: usize },
    /// A probe of account `a`'s address comes back: the latest one sent, or
    /// (`stale`) the oldest still out.
    Probe { a: usize, stale: bool, reached: bool },
    Pass { ms: u64 },
}

/// One answer of the picker, with what the accounts as learned said of the
/// request's accounts when it was asked.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PickView {
    pub t: usize,
    pub model: String,
    pub now: Millis,
    pub waited_ms: i64,
    pub may_move: bool,
    pub bound: Option<String>,
    /// `go`, `wait`, `no_room`, `no_such_model`, `out_of_reach`.
    pub outcome: String,
    pub account: Option<String>,
    pub from: Option<String>,
    pub until: Option<Millis>,
    /// Serving, in reach and free now (as learned).
    pub free_now: Vec<String>,
    /// Of those, the ones not passed over as not answering.
    pub free_up: Vec<String>,
    /// The soonest a serving account in reach is free, when none is now.
    pub soonest: Option<Millis>,
    /// Whether the bound account was locked only for a while (`Free::At`).
    pub bound_locked_until: Option<Millis>,
    /// What `Board::down` passed over.
    pub down: Vec<String>,
    /// Serving and in reach, limited as a whole until a time still to come,
    /// or with no end known (as learned).
    pub limited: Vec<String>,
}

/// A lock the gateway learned from an answer.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LockView {
    pub account: String,
    pub model: String,
    /// `untimed`, `timed`, `strike`, `spent` or `spent_held`.
    pub kind: String,
    pub in_a_row: u32,
    pub ms: i64,
    /// The same kind's lock one fewer in a row (0 for the first).
    pub prev_ms: i64,
    pub most_ms: i64,
    pub until: Millis,
    pub now: Millis,
    /// Whether it was learned into the account's copy (a held 402 lock is
    /// learned again only where the copy lost it).
    pub learned: bool,
    /// The account is not fine as a whole (limited, signed out, off): its
    /// state, not its locks, says when it is free.
    pub whole: bool,
    /// `free` for the model after it was learned: `at:<ms>`, `now`, ….
    pub free_after: String,
    /// `free` for the other model, before and after.
    pub other_before: String,
    pub other_after: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GwReply {
    pub now: Millis,
    pub picks: Vec<PickView>,
    pub lock: Option<LockView>,
    /// How the request ended on this action: `completed` or `voided`.
    pub resolved: Option<String>,
    /// A ledger violation, said as the assertion it fails.
    pub ledger: Option<(String, String)>,
    /// A promise of the board broken, said as the assertion it fails.
    pub broken: Option<(String, String)>,
    /// The board's paths this action went down, as cover labels.
    pub marks: Vec<String>,
    pub in_flight: Vec<usize>,
    /// The account each request sent is on: thread and account index.
    pub on: Vec<(usize, usize)>,
    pub waiting: Vec<usize>,
    pub open: Vec<u64>,
    /// Probes out, by account: its index and how many.
    pub probes: Vec<(usize, usize)>,
    /// Accounts signed out or limited (as learned), by index.
    pub held: Vec<usize>,
    /// Accounts on trial, by index.
    pub trials: Vec<usize>,
    /// The answer sent the request again.
    pub retried: bool,
}

#[derive(Clone, Debug, Serialize)]
struct Req {
    id: u64,
    model: usize,
    reach: bool,
    /// The account it was sent to, while it waits for the answer.
    account: Option<String>,
    /// When it began to wait (for a lock or a trial), and until when.
    waiting: Option<(Millis, Millis)>,
    /// It waits on this account's trial.
    parked: Option<String>,
    waited_ms: i64,
    attempts: u32,
    moves: u32,
    /// The trial epoch it was sent in (`Board::epoch`).
    sent_epoch: u64,
    /// Its canary ticket, where it is one.
    canary: Option<u64>,
    /// Another healthy account would take it, when it was sent (the
    /// relay's `cap`).
    cap: bool,
}

/// One account's probes, as `Board::probes_due` and `Board::probed` say
/// they go.
#[derive(Clone, Debug, Serialize)]
struct ProbeShadow {
    due: Millis,
    wait: Millis,
    lifted: bool,
    /// The generation whose word counts: the latest sent, 0 once taken.
    live: u64,
}

/// One account's trial, as `Board::admit` and the rest say it goes.
#[derive(Clone, Debug, Serialize)]
struct TrialShadow {
    epoch: u64,
    open: bool,
    /// The canary out: its ticket and due time.
    canary: Option<(u64, Millis)>,
}

/// What the board's doc comments say it holds, kept beside it to read its
/// answers against. Never its fields: only what each call promises.
#[derive(Default)]
struct Shadow {
    /// When an address not answering is tried again, and whether a request
    /// trying it (`Board::trying`) set that, not a failure.
    next_try: BTreeMap<String, (Millis, bool)>,
    probes: BTreeMap<String, ProbeShadow>,
    trials: BTreeMap<String, TrialShadow>,
    /// 402s in a row and the lock's end, by account and model.
    spent: BTreeMap<(String, String), (u32, Millis)>,
    /// When recent 429s came, by account and model.
    strikes: BTreeMap<(String, String), Vec<Millis>>,
}

pub struct GwApp {
    /// The gateway's copy of the accounts, with all it learned.
    accounts: Vec<AccountView>,
    /// The hub's last copy: the member's switches and the hub's own
    /// learning alone (the planted bug's).
    copied: Vec<AccountView>,
    rules: Rules,
    clock: VirtualClock,
    board: Board,
    shadow: Shadow,
    /// Probes sent and not yet back, by account: their generations, oldest
    /// first.
    probes_out: BTreeMap<String, Vec<u64>>,
    bound: BTreeMap<usize, String>,
    reqs: BTreeMap<usize, Req>,
    next_id: u64,
    ledger: ObligationLedger<u64>,
    bug: bool,
}

fn account(name: &str, models: &[&str], quota_read: bool) -> AccountView {
    // A limit read with room left: the strike breaker trusts its quota
    // figures no longer after three 429s.
    let windows = if quota_read {
        vec![Window { name: "five_hour".into(), kind: WindowKind::Short, used: 0.25, resets_at: None, read_at: Some(START), error: None, allowance: None }]
    } else {
        vec![]
    };
    AccountView {
        name: name.into(),
        provider: "north".into(),
        kind: AccountKind::Key,
        format: FORMAT.into(),
        address: format!("http://{name}.north.example"),
        credential: name.into(),
        key_in: None,
        models: models.iter().map(|m| ((*m).to_owned(), (*m).to_owned())).collect(),
        state: AccountState::Ok,
        cause: None,
        until: None,
        locks: vec![],
        windows,
        billed_by_use: true,
        threads: 0,
        created_rev: Default::default(),
        renew_lead_ms: None,
        harnesses: vec![],
        only_harnesses: false,
        withheld: BTreeMap::new(),
        leased: false,
        model_caps: BTreeMap::new(),
    }
}

fn free_name(f: Free) -> String {
    match f {
        Free::Now => "now".into(),
        Free::At(at) => format!("at:{at}"),
        Free::Limited => "limited".into(),
        Free::SignIn => "sign_in".into(),
        Free::Off => "off".into(),
    }
}

fn reach_of(reach: bool) -> Option<Vec<String>> {
    reach.then(|| vec!["a1".to_owned(), "a2".to_owned()])
}

/// Time since the trial began, for messages.
fn at(now: Millis) -> i64 {
    now - START
}

fn broke(reply: &mut GwReply, name: &str, message: String) {
    reply.broken.get_or_insert((name.to_owned(), message));
}

fn mark(reply: &mut GwReply, label: &str) {
    if !reply.marks.iter().any(|m| m == label) {
        reply.marks.push(label.to_owned());
    }
}

impl GwApp {
    fn now(&self) -> Millis {
        self.clock.wall_ms() as Millis
    }

    fn row(&self, name: &str) -> Option<&AccountView> {
        self.accounts.iter().find(|a| a.name == name)
    }

    /// Where `name` is asked: no account moves here.
    fn address(&self, name: &str) -> &str {
        self.row(name).map_or("", |a| a.address.as_str())
    }

    fn is_down(&self, name: &str) -> bool {
        self.board.is_down(name, self.rules.down_after)
    }

    fn close(&mut self, t: usize, how: Resolution, reply: &mut GwReply) {
        if let Some(req) = self.reqs.remove(&t) {
            if let Err(v) = self.ledger.resolve(req.id, how) {
                reply.ledger.get_or_insert((v.assertion().to_owned(), v.to_string()));
            }
            reply.resolved = Some(if how == Resolution::Completed { "completed" } else { "voided" }.into());
        }
    }

    // ------------------------------------------------------------ the board

    /// Whether the board's trial of `account` stands as its shadow says.
    fn trial_holds(&self, account: &str, after: &str, reply: &mut GwReply) {
        let on = self.board.on_trial(account);
        let shadow = self.shadow.trials.get(account);
        if on != shadow.is_some() {
            let should = match shadow {
                Some(trial) => format!("its trial of epoch {} should stand", trial.epoch),
                None => "it should be on none".to_owned(),
            };
            broke(reply, "gw-trial-canary-no-stampede", format!("{account} at +{}ms, after {after}: on trial {on}, where {should}", at(self.now())));
        }
    }

    /// What `Board::down` passes over now, read against when each address
    /// not answering is next tried and which trials are shut.
    fn down(&self, now: Millis, reply: &mut GwReply) -> Vec<String> {
        let mut down = self.board.down(now, self.rules.down_after);
        down.sort();
        let mut want = BTreeSet::new();
        for name in ACCOUNTS {
            let waiting = self.is_down(name) && self.shadow.next_try.get(name).is_some_and(|(next, _)| now < *next);
            let shut = self.shadow.trials.get(name).is_some_and(|trial| !trial.open);
            if waiting || shut {
                want.insert(name.to_owned());
            }
            if waiting && self.shadow.next_try.get(name).is_some_and(|(_, by_trying)| *by_trying) {
                mark(reply, "gw-down-retry-suppressed");
            }
        }
        let got: BTreeSet<String> = down.iter().cloned().collect();
        if got != want {
            let tries: Vec<String> = self.shadow.next_try.iter().map(|(name, (next, by))| format!("{name} until +{}ms{}", at(*next), if *by { " (tried)" } else { "" })).collect();
            broke(reply, "gw-down-retry-no-stampede", format!("at +{}ms the board passes over {got:?}, where {want:?} (not tried again: {tries:?})", at(now)));
        }
        down
    }

    fn failed(&mut self, account: &str, now: Millis, sent: u64, reply: &mut GwReply) {
        self.board.failed(account, self.address(account), now, &self.rules, sent);
        self.shadow.next_try.insert(account.to_owned(), (now + self.rules.retry_down_ms, false));
        // As the board: a send from before the trial opened shuts nothing.
        if let Some(trial) = self.shadow.trials.get_mut(account).filter(|trial| trial.epoch <= sent) {
            trial.open = false;
            trial.canary = None;
            let mut down = self.board.down(now, self.rules.down_after);
            down.sort();
            if !self.board.on_trial(account) || !self.is_down(account) || !down.iter().any(|d| d == account) {
                broke(reply, "gw-trial-canary-no-stampede", format!("{account} at +{}ms: a send on its trial failed, yet the trial is not shut (on trial {}, not answering {}, passed over: {down:?})", at(now), self.board.on_trial(account), self.is_down(account)));
            }
        }
        self.trial_holds(account, &format!("a failed send of epoch {sent}"), reply);
    }

    fn answered(&mut self, account: &str, sent: u64, reply: &mut GwReply) {
        self.board.answered(account, self.rules.down_after, sent);
        let before = self.shadow.trials.get(account).is_some_and(|trial| trial.epoch > sent);
        if !before {
            self.shadow.trials.remove(account);
            // A probe still out says nothing now: its word would open a
            // trial on an address already answering. Its wait stays.
            if let Some(probe) = self.shadow.probes.get_mut(account) {
                probe.live = 0;
            }
        }
        self.trial_holds(account, &format!("an answer to a send of epoch {sent}"), reply);
    }

    fn served(&mut self, account: &str, model: &str, sent: u64, reply: &mut GwReply) {
        self.board.served(account, model, sent);
        let pair = (account.to_owned(), model.to_owned());
        self.shadow.spent.remove(&pair);
        self.shadow.strikes.remove(&pair);
        let before = self.shadow.trials.get(account).is_some_and(|trial| trial.epoch > sent);
        if !before {
            self.shadow.probes.remove(account);
            self.shadow.trials.remove(account);
        }
        self.trial_holds(account, &format!("a send of epoch {sent} served"), reply);
    }

    fn trying(&mut self, account: &str, now: Millis) {
        let down = self.is_down(account);
        self.board.trying(account, now, &self.rules);
        if down {
            self.shadow.next_try.insert(account.to_owned(), (now + self.rules.retry_down_ms, true));
        }
    }

    /// `Board::admit`, read against the trial's shadow.
    fn admit(&mut self, account: &str, now: Millis, reply: &mut GwReply) -> Admit {
        let got = self.board.admit(account, now, CANARY_TTL_MS);
        let (want, why) = match self.shadow.trials.get(account).cloned() {
            None => ("go", "it is on no trial".to_owned()),
            Some(trial) if !trial.open => ("shut", format!("its trial of epoch {} is shut", trial.epoch)),
            Some(TrialShadow { canary: Some((ticket, due)), .. }) if now < due => ("wait:due", format!("canary {ticket} is out until +{}ms", at(due))),
            Some(TrialShadow { canary: Some((ticket, _)), .. }) => {
                self.shadow.trials.remove(account);
                ("go", format!("canary {ticket} is past its time, which ends the trial"))
            }
            Some(trial) => ("canary", format!("its trial of epoch {} is open with no canary out", trial.epoch)),
        };
        let ok = match (want, got) {
            ("go", Admit::Go) | ("shut", Admit::Shut) | ("canary", Admit::Canary(_)) => true,
            ("wait:due", Admit::Wait(due)) => self.shadow.trials.get(account).and_then(|trial| trial.canary).is_some_and(|(_, d)| d == due),
            _ => false,
        };
        if !ok {
            broke(reply, "gw-trial-canary-no-stampede", format!("{account} at +{}ms: admit said {got:?}, where {why} ({want})", at(now)));
        }
        match got {
            Admit::Canary(ticket) => {
                mark(reply, "gw-canary-admitted");
                if let Some(trial) = self.shadow.trials.get_mut(account) {
                    trial.canary = Some((ticket, now.saturating_add(CANARY_TTL_MS.max(1))));
                    let epoch = trial.epoch;
                    // One canary at a time per trial: no other request out
                    // on this account as a canary of this trial.
                    let others: Vec<usize> = self.reqs.iter().filter(|(_, r)| r.account.as_deref() == Some(account) && r.canary.is_some() && r.sent_epoch >= epoch).map(|(t, _)| *t).collect();
                    if !others.is_empty() {
                        broke(reply, "gw-trial-canary-no-stampede", format!("{account} at +{}ms: canary {ticket} let go while threads {others:?} are out as canaries of the same trial (epoch {epoch})", at(now)));
                    }
                }
            }
            Admit::Wait(_) => mark(reply, "gw-canary-waited"),
            Admit::Shut | Admit::Go => {}
        }
        self.trial_holds(account, "an admit", reply);
        got
    }

    fn canary_gone(&mut self, account: &str, ticket: u64, reply: &mut GwReply) {
        self.board.canary_gone(account, ticket);
        if let Some(trial) = self.shadow.trials.get_mut(account) {
            if trial.canary.is_some_and(|(t, _)| t == ticket) {
                trial.canary = None;
            }
        }
        self.trial_holds(account, &format!("canary {ticket} gone"), reply);
    }

    fn canary_unjudged(&mut self, account: &str, ticket: u64, reply: &mut GwReply) {
        self.board.canary_unjudged(account, ticket);
        if self.shadow.trials.get(account).is_some_and(|trial| trial.canary.is_some_and(|(t, _)| t == ticket)) {
            self.shadow.trials.remove(account);
        }
        self.trial_holds(account, &format!("canary {ticket} unjudged"), reply);
    }

    fn drop_trial(&mut self, account: &str, reply: &mut GwReply) {
        self.board.drop_trial(account);
        self.shadow.trials.remove(account);
        self.trial_holds(account, "its trial dropped", reply);
    }

    /// `Board::spent`, read against the 402s in a row since the last served.
    fn spent(&mut self, account: &str, model: &str, now: Millis, reply: &mut GwReply) -> (SpentLock, u32) {
        let got = self.board.spent(account, model, now, &self.rules);
        let entry = self.shadow.spent.entry((account.to_owned(), model.to_owned())).or_insert((0, 0));
        let want = if entry.1 > now {
            SpentLock::Held(entry.1)
        } else {
            entry.0 = entry.0.saturating_add(1);
            entry.1 = now.saturating_add(spent_lock(&self.rules, entry.0));
            SpentLock::New(entry.1)
        };
        let n = entry.0;
        if got != want {
            broke(reply, "gw-lock-backoff-bounded", format!("{account} {model} at +{}ms: a 402 made {got:?}, where {n} in a row since served make {want:?}", at(now)));
        }
        (got, n)
    }

    /// `Board::strike`, read against the 429s of the last minute.
    fn strike(&mut self, account: &str, model: &str, now: Millis, reply: &mut GwReply) -> usize {
        let got = self.board.strike(account, model, now);
        self.shadow.strikes.retain(|_, times| times.iter().any(|t| now - t < STRIKE_WINDOW_MS));
        let times = self.shadow.strikes.entry((account.to_owned(), model.to_owned())).or_default();
        times.retain(|t| now - t < STRIKE_WINDOW_MS);
        times.push(now);
        let want = times.len();
        if want >= STRIKES {
            times.clear();
        }
        if got != want {
            broke(reply, "gw-lock-backoff-bounded", format!("{account} {model} at +{}ms: {got} strikes counted, where {want} 429s came within {STRIKE_WINDOW_MS}ms", at(now)));
        }
        got
    }

    /// The gateway's beat: `Board::probes_due`, read against each account's
    /// probe wait.
    fn probes_due(&mut self, now: Millis, reply: &mut GwReply) {
        let mut want = BTreeSet::new();
        if self.rules.probe_down_ms > 0 {
            for name in ACCOUNTS {
                if !self.is_down(name) {
                    continue;
                }
                let rules = &self.rules;
                let probe = self.shadow.probes.entry(name.to_owned()).or_insert(ProbeShadow { due: now + rules.probe_down_ms, wait: rules.probe_down_ms, lifted: false, live: 0 });
                if probe.lifted {
                    probe.lifted = false;
                    probe.due = now + probe.wait;
                }
                if probe.due <= now {
                    probe.due = now + rules.probe_timeout_ms.max(0) + probe.wait;
                    want.insert(name.to_owned());
                }
            }
        }
        let mut due = self.board.probes_due(now, &self.rules);
        due.sort();
        let got: Vec<String> = due.iter().map(|(name, _)| name.clone()).collect();
        let set: BTreeSet<String> = got.iter().cloned().collect();
        if set.len() != got.len() || set != want {
            let waits: Vec<String> = self.shadow.probes.iter().map(|(name, p)| format!("{name}: due +{}ms, wait {}ms", at(p.due), p.wait)).collect();
            broke(reply, "gw-reprobe-single-flight", format!("at +{}ms the probes sent were {got:?}, where {want:?} were due ({waits:?})", at(now)));
        }
        for (name, generation) in due {
            if let Some(probe) = self.shadow.probes.get_mut(&name) {
                probe.live = generation;
            }
            self.probes_out.entry(name).or_default().push(generation);
        }
    }

    /// A probe of `name` comes back, as `reprobe::probe` takes its word.
    fn probed(&mut self, name: &str, stale: bool, reached: bool, reply: &mut GwReply) {
        let now = self.now();
        let Some(out) = self.probes_out.get_mut(name) else { return };
        let generation = if stale { out.remove(0) } else { out.pop().unwrap_or(0) };
        if out.is_empty() {
            self.probes_out.remove(name);
        }
        // Not one to send to now: its trial ends, and it is looked at again
        // after the longest wait.
        if self.row(name).is_some_and(|a| matches!(a.state, AccountState::Off | AccountState::SignIn)) {
            self.drop_trial(name, reply);
            self.board.probe_later(name, now, &self.rules);
            let longest = self.rules.probe_down_max_ms.max(self.rules.probe_down_ms);
            if let Some(probe) = self.shadow.probes.get_mut(name) {
                probe.due = now + longest;
            }
            return;
        }
        let taken = generation != 0 && self.shadow.probes.get(name).is_some_and(|p| p.live == generation);
        let (was_down, was_trial) = (self.is_down(name), self.board.on_trial(name));
        let changed = self.board.probed(name, self.address(name), generation, reached, now, &self.rules);
        if !taken {
            mark(reply, "gw-reprobe-stale");
            if changed || self.is_down(name) != was_down || self.board.on_trial(name) != was_trial {
                broke(reply, "gw-reprobe-single-flight", format!("{name} at +{}ms: a probe sent before the latest (reached {reached}) changed it: not answering {was_down} -> {}, on trial {was_trial} -> {}", at(now), self.is_down(name), self.board.on_trial(name)));
            }
            return;
        }
        let rules = &self.rules;
        let most = rules.probe_down_max_ms.max(rules.probe_down_ms);
        let Some(probe) = self.shadow.probes.get_mut(name) else { return };
        probe.wait = probe.wait.saturating_mul(2).min(most).max(1);
        if reached {
            probe.lifted = true;
            probe.live = 0;
            let epoch = self.board.epoch();
            self.shadow.trials.insert(name.to_owned(), TrialShadow { epoch, open: true, canary: None });
            mark(reply, "gw-reprobe-lifted");
            if changed != was_down || self.is_down(name) {
                broke(reply, "gw-reprobe-single-flight", format!("{name} at +{}ms: a probe found it answering, yet not answering {was_down} -> {} (said changed {changed})", at(now), self.is_down(name)));
            }
        } else {
            probe.due = now + probe.wait;
            self.shadow.trials.remove(name);
        }
        self.trial_holds(name, &format!("a probe (reached {reached})"), reply);
    }

    /// `Core::recheck`, as far as the board goes: a trial of an account off
    /// or signed out ends.
    fn recheck(&mut self, reply: &mut GwReply) {
        for name in ACCOUNTS {
            let out = self.row(name).is_some_and(|a| matches!(a.state, AccountState::Off | AccountState::SignIn));
            if out && self.shadow.trials.contains_key(name) {
                self.drop_trial(name, reply);
            }
        }
    }

    // ---------------------------------------------------------- the loop

    /// Asks the picker for thread `t`'s request and acts on its answer.
    fn route(&mut self, t: usize, reply: &mut GwReply) {
        let Some(req) = self.reqs.get(&t).cloned() else { return };
        let model = MODELS[req.model];
        let now = self.now();
        let down = self.down(now, reply);
        let eligible = reach_of(req.reach);
        let bound = self.bound.get(&t).cloned();
        let may_move = req.moves < self.rules.moves;
        let ask = Ask { format: FORMAT, model, bound: bound.as_deref(), waited_ms: req.waited_ms, may_move, down: &down, now, harness: None, eligible: eligible.as_deref(), prefer: &[] };
        let seen = if self.bug { &self.copied } else { &self.accounts };
        let answer = pick(seen, &ask, &self.rules);

        // What the accounts as learned say of this request.
        let serving: Vec<&AccountView> = self
            .accounts
            .iter()
            .filter(|a| a.models.contains_key(model) && eligible.as_ref().is_none_or(|e| e.contains(&a.name)))
            .collect();
        let free_now: Vec<String> = serving.iter().filter(|a| free(a, model, now) == Free::Now).map(|a| a.name.clone()).collect();
        let free_up: Vec<String> = free_now.iter().filter(|a| !down.contains(a)).cloned().collect();
        let soonest = serving.iter().filter_map(|a| if let Free::At(at) = free(a, model, now) { Some(at) } else { None }).min();
        let bound_locked_until = bound.as_deref().and_then(|b| self.row(b)).and_then(|a| if let Free::At(at) = free(a, model, now) { Some(at) } else { None });
        let limited: Vec<String> = serving.iter().filter(|a| a.state == AccountState::Limited && a.until.is_none_or(|u| u > now)).map(|a| a.name.clone()).collect();
        let mut view = PickView { t, model: model.into(), now, waited_ms: req.waited_ms, may_move, bound: bound.clone(), free_now, free_up, soonest, bound_locked_until, down: down.clone(), limited, ..PickView::default() };

        match answer {
            Pick::Go { account, from, .. } => {
                view.outcome = "go".into();
                view.account = Some(account.clone());
                view.from = from.clone();
                reply.picks.push(view);
                // An account on trial takes one request first, its canary.
                let canary = match self.admit(&account, now, reply) {
                    Admit::Go => None,
                    Admit::Canary(ticket) => Some(ticket),
                    // Its trial shut by a failed canary: refused at once,
                    // never parked for the next probe (relay `Admitted::Shut`).
                    Admit::Shut => {
                        self.close(t, Resolution::Voided, reply);
                        return;
                    }
                    Admit::Wait(due) => {
                        if req.waited_ms >= self.rules.short_lock_ms {
                            self.close(t, Resolution::Voided, reply);
                        } else if let Some(r) = self.reqs.get_mut(&t) {
                            r.account = None;
                            r.waiting = Some((now, due));
                            r.parked = Some(account);
                        }
                        return;
                    }
                };
                if from.is_some() || bound.as_deref() != Some(account.as_str()) {
                    if bound.is_some() {
                        if let Some(r) = self.reqs.get_mut(&t) {
                            r.moves += 1;
                        }
                    }
                    self.bound.insert(t, account.clone());
                }
                let attempts = req.attempts + 1;
                self.trying(&account, now);
                let sent_epoch = self.board.epoch();
                // Another healthy account would take it: the relay's `cap`.
                let cap = attempts < self.rules.attempts && {
                    let mut passed_over = down.clone();
                    passed_over.push(account.clone());
                    let moves = self.reqs.get(&t).map_or(0, |r| r.moves);
                    let ask = Ask { bound: Some(account.as_str()), may_move: moves < self.rules.moves, down: &passed_over, ..ask };
                    let seen = if self.bug { &self.copied } else { &self.accounts };
                    matches!(pick(seen, &ask, &self.rules), Pick::Go { account: other, .. } if !passed_over.contains(&other))
                };
                if let Some(r) = self.reqs.get_mut(&t) {
                    r.account = Some(account);
                    r.waiting = None;
                    r.parked = None;
                    r.attempts = attempts;
                    r.sent_epoch = sent_epoch;
                    r.canary = canary;
                    r.cap = cap;
                }
            }
            Pick::Wait { account, until } => {
                view.outcome = "wait".into();
                view.account = Some(account);
                view.until = Some(until);
                if let Some(r) = self.reqs.get_mut(&t) {
                    r.account = None;
                    r.waiting = Some((now, until));
                    r.parked = None;
                }
                reply.picks.push(view);
            }
            other => {
                view.outcome = match other {
                    Pick::NoRoom { .. } => "no_room",
                    Pick::NoSuchModel => "no_such_model",
                    _ => "out_of_reach",
                }
                .into();
                reply.picks.push(view);
                self.close(t, Resolution::Voided, reply);
            }
        }
    }

    /// A lock an answer earns, learned into the gateway's copy where
    /// `learned`.
    #[allow(clippy::too_many_arguments)]
    fn lock(&mut self, account: &str, model: &str, kind: &str, in_a_row: u32, (ms, prev_ms, most_ms): (i64, i64, i64), learned: bool, reply: &mut GwReply) {
        let now = self.now();
        let until = now + ms;
        let other = MODELS.iter().find(|m| **m != model).copied().unwrap_or(model);
        let other_before = self.row(account).map(|a| free_name(free(a, other, now))).unwrap_or_default();
        if learned {
            if let Some(row) = self.accounts.iter_mut().find(|a| a.name == account) {
                learn(row, &Learned::Locked { model: model.to_owned(), until, cause: kind.to_owned() }, now);
            }
        }
        let (free_after, other_after) = self.row(account).map(|a| (free_name(free(a, model, now)), free_name(free(a, other, now)))).unwrap_or_default();
        let whole = self.row(account).is_some_and(|a| a.state != AccountState::Ok);
        reply.lock = Some(LockView { account: account.into(), model: model.into(), kind: kind.into(), in_a_row, ms, prev_ms, most_ms, until, now, learned, whole, free_after, other_before, other_after });
    }

    fn answer(&mut self, t: usize, how: Answer, reply: &mut GwReply) {
        let Some(req) = self.reqs.get(&t).cloned() else { return };
        let Some(account) = req.account.clone() else { return };
        let model = MODELS[req.model];
        let now = self.now();
        let sent = req.sent_epoch;
        let status = match how {
            Answer::Ok => 200,
            Answer::TryLater { .. } => 429,
            Answer::Spent => 402,
            Answer::Refused | Answer::RefusedLater => 401,
            Answer::Failed => 503,
            Answer::Unreachable | Answer::Silent => 0,
        };
        let after = match how {
            Answer::TryLater { after_s } => after_s.map(Duration::from_secs),
            _ => None,
        };
        let retry = match how {
            Answer::Unreachable => {
                self.failed(&account, now, sent, reply);
                // Sent on only while the address counts as not answering.
                self.is_down(&account)
            }
            Answer::Silent if req.cap => {
                // Held against no account; a canary's trial ends.
                if let Some(ticket) = req.canary {
                    self.canary_unjudged(&account, ticket, reply);
                }
                true
            }
            Answer::Silent => {
                self.answered(&account, sent, reply);
                false
            }
            _ => match verdict(status, after) {
                Verdict::Fine => {
                    self.answered(&account, sent, reply);
                    self.served(&account, model, sent, reply);
                    if let Some(ticket) = req.canary {
                        self.canary_gone(&account, ticket, reply);
                    }
                    self.close(t, Resolution::Completed, reply);
                    return;
                }
                Verdict::Failed => {
                    self.failed(&account, now, sent, reply);
                    true
                }
                Verdict::TryLater { after } => {
                    self.answered(&account, sent, reply);
                    let n = self.board.put_off(&account, model);
                    let rules = &self.rules;
                    let (mut ms, prev, mut most, mut kind) = match after {
                        Some(after) => ((after.as_millis() as i64).max(1), 0, i64::MAX, "timed"),
                        None => (untimed_lock(rules, n).max(1), if n > 1 { untimed_lock(rules, n - 1) } else { 0 }, rules.untimed_lock_max_ms, "untimed"),
                    };
                    let strikes = self.strike(&account, model, now, reply);
                    if strikes >= STRIKES && self.row(&account).is_some_and(|a| quota_reads_free(a, model)) {
                        ms = ms.max(STRIKE_LOCK_MS);
                        most = most.max(STRIKE_LOCK_MS);
                        kind = "strike";
                        mark(reply, "gw-strike-locked");
                    }
                    self.lock(&account, model, kind, n, (ms, prev, most), true, reply);
                    true
                }
                Verdict::Spent => {
                    self.answered(&account, sent, reply);
                    match self.spent(&account, model, now, reply) {
                        (SpentLock::New(until), n) => {
                            let rules = &self.rules;
                            let prev = if n > 1 { spent_lock(rules, n - 1) } else { 0 };
                            let most = rules.spent_lock_max_ms;
                            self.lock(&account, model, "spent", n, (until - now, prev, most), true, reply);
                        }
                        (SpentLock::Held(until), n) => {
                            // Learned again only where the copy lost it.
                            let held = self.row(&account).is_some_and(|a| a.locks.iter().any(|l| l.model == model && l.until > now));
                            let ms = until - now;
                            let most = self.rules.spent_lock_max_ms;
                            mark(reply, "gw-spent-held");
                            self.lock(&account, model, "spent_held", n, (ms, ms, most), !held, reply);
                        }
                    }
                    true
                }
                Verdict::Refused => {
                    self.answered(&account, sent, reply);
                    let learned = if how == Answer::RefusedLater {
                        Learned::Limited { until: Some(now + RENEWAL_COOLDOWN_MS), cause: "refused, no key now".into() }
                    } else {
                        Learned::SignIn { cause: "refused".into() }
                    };
                    if let Some(row) = self.accounts.iter_mut().find(|a| a.name == account) {
                        learn(row, &learned, now);
                    }
                    self.recheck(reply);
                    true
                }
            },
        };
        // The canary has gone, whatever came of it.
        if let Some(ticket) = req.canary {
            self.canary_gone(&account, ticket, reply);
        }
        if let Some(r) = self.reqs.get_mut(&t) {
            r.account = None;
            r.canary = None;
        }
        if retry && req.attempts < self.rules.attempts {
            reply.retried = true;
            self.route(t, reply);
        } else {
            self.close(t, Resolution::Voided, reply);
        }
    }

    fn apply(&mut self, action: GwAct) -> GwReply {
        let mut reply = GwReply::default();
        match action {
            GwAct::Ask { t, m, reach, new } => {
                if !self.reqs.contains_key(&t) {
                    if new {
                        self.bound.remove(&t);
                    }
                    self.next_id += 1;
                    let id = self.next_id;
                    if let Err(v) = self.ledger.open(id, "in-flight") {
                        reply.ledger = Some((v.assertion().to_owned(), v.to_string()));
                    }
                    let req = Req { id, model: m, reach, account: None, waiting: None, parked: None, waited_ms: 0, attempts: 0, moves: 0, sent_epoch: 0, canary: None, cap: false };
                    self.reqs.insert(t, req);
                    self.route(t, &mut reply);
                }
            }
            GwAct::Answer { t, how } => self.answer(t, how, &mut reply),
            GwAct::Resume { t } => {
                let now = self.now();
                let short = self.rules.short_lock_ms;
                if let Some(r) = self.reqs.get_mut(&t) {
                    if let Some((since, _)) = r.waiting.take() {
                        r.waited_ms += now - since;
                        // Parked behind a trial past what it may wait.
                        if r.parked.take().is_some() && r.waited_ms >= short {
                            self.close(t, Resolution::Voided, &mut reply);
                        } else {
                            self.route(t, &mut reply);
                        }
                    }
                }
            }
            GwAct::Cancel { t } => {
                let canary = self.reqs.get(&t).and_then(|r| r.account.clone().zip(r.canary));
                if let Some((account, ticket)) = canary {
                    self.canary_gone(&account, ticket, &mut reply);
                }
                self.close(t, Resolution::Voided, &mut reply);
            }
            GwAct::Toggle { a } => {
                // Only a switch: never over a sign-in or a limit learned.
                let name = ACCOUNTS[a];
                for list in [&mut self.accounts, &mut self.copied] {
                    if let Some(row) = list.iter_mut().find(|r| r.name == name) {
                        row.state = match row.state {
                            AccountState::Ok => AccountState::Off,
                            AccountState::Off => AccountState::Ok,
                            held => held,
                        };
                    }
                }
            }
            GwAct::Limit { a, for_s } => {
                let now = self.now();
                let until = for_s.map(|s| now + s as Millis * 1000);
                let learned = Learned::Limited { until, cause: "its limits read used up".into() };
                for list in [&mut self.accounts, &mut self.copied] {
                    if let Some(row) = list.iter_mut().find(|r| r.name == ACCOUNTS[a] && r.state != AccountState::Off) {
                        learn(row, &learned, now);
                    }
                }
            }
            GwAct::Restore { a } => {
                for list in [&mut self.accounts, &mut self.copied] {
                    if let Some(row) = list.iter_mut().find(|r| r.name == ACCOUNTS[a] && matches!(r.state, AccountState::SignIn | AccountState::Limited)) {
                        row.state = AccountState::Ok;
                        row.until = None;
                        row.cause = None;
                    }
                }
            }
            GwAct::Probe { a, stale, reached } => self.probed(ACCOUNTS[a], stale, reached, &mut reply),
            GwAct::Pass { ms } => self.clock.advance(ms),
        }
        // The gateway's beat.
        self.recheck(&mut reply);
        let now = self.now();
        self.probes_due(now, &mut reply);
        reply.now = now;
        reply.in_flight = self.reqs.iter().filter(|(_, r)| r.account.is_some()).map(|(t, _)| *t).collect();
        reply.on = self.reqs.iter().filter_map(|(t, r)| r.account.as_deref().and_then(|a| ACCOUNTS.iter().position(|n| *n == a)).map(|a| (*t, a))).collect();
        reply.waiting = self.reqs.iter().filter(|(_, r)| r.waiting.is_some()).map(|(t, _)| *t).collect();
        reply.open = self.ledger.open_keys();
        reply.probes = ACCOUNTS.iter().enumerate().filter_map(|(i, name)| self.probes_out.get(*name).map(|out| (i, out.len()))).collect();
        reply.trials = ACCOUNTS.iter().enumerate().filter(|(_, name)| self.board.on_trial(name)).map(|(i, _)| i).collect();
        reply.held = ACCOUNTS.iter().enumerate().filter(|(_, name)| self.row(name).is_some_and(|a| matches!(a.state, AccountState::SignIn | AccountState::Limited))).map(|(i, _)| i).collect();
        if self.reqs.is_empty() {
            if let Err(v) = self.ledger.assert_quiescent() {
                reply.ledger.get_or_insert((v.assertion().to_owned(), v.to_string()));
            }
        }
        reply
    }
}

pub struct GwHost;

impl Host for GwHost {
    type App = GwApp;
    type Action = GwAct;
    type Reply = GwReply;
    type Snap = Value;

    fn open(&self, ctx: &HostCtx) -> Result<GwApp, Failure> {
        let accounts = vec![account("a1", &MODELS, true), account("a2", &MODELS, true), account("a3", &["m1"], false)];
        Ok(GwApp {
            copied: accounts.clone(),
            accounts,
            rules: Rules::default(),
            clock: VirtualClock::from_millis(START),
            board: Board::default(),
            shadow: Shadow::default(),
            probes_out: BTreeMap::new(),
            bound: BTreeMap::new(),
            reqs: BTreeMap::new(),
            next_id: 0,
            ledger: ObligationLedger::new(),
            bug: ctx.bug.as_deref() == Some(BUG),
        })
    }

    fn act(&self, app: &mut GwApp, action: GwAct, _ctx: &HostCtx) -> Result<GwReply, Failure> {
        Ok(app.apply(action))
    }

    fn observe(&self, app: &GwApp, _ctx: &HostCtx) -> Option<Value> {
        let now = app.now();
        let free: Vec<Value> = app
            .accounts
            .iter()
            .map(|a| serde_json::json!({ "a": a.name, "state": a.state, "m1": free_name(free(a, "m1", now)), "m2": free_name(free(a, "m2", now)) }))
            .collect();
        let mut down = app.board.down(now, app.rules.down_after);
        down.sort();
        let trials: Vec<&str> = ACCOUNTS.iter().copied().filter(|a| app.board.on_trial(a)).collect();
        let probes: BTreeMap<&String, usize> = app.probes_out.iter().map(|(a, out)| (a, out.len())).collect();
        Some(serde_json::json!({ "now": now - START, "free": free, "bound": app.bound, "reqs": app.reqs, "down": down, "trials": trials, "probes": probes }))
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct GwState {
    /// Threads with a request sent, or waiting, as the last reply said.
    in_flight: Vec<usize>,
    waiting: Vec<usize>,
    open: usize,
    /// Probes out, by account index: how many.
    probes: Vec<(usize, usize)>,
    /// Accounts signed out or limited, by index.
    held: Vec<usize>,
    /// Accounts on trial, by index.
    trials: Vec<usize>,
    /// Requests sent: thread and account index.
    on: Vec<(usize, usize)>,
    /// The last answer given, and the account that gave it.
    echo: Option<(usize, Answer)>,
    reached: Vec<(usize, &'static str)>,
}

/// Each label, with the share of trials (in %) it must reach: the
/// 12-seed floors `tear-cover-calibrate.mjs` recommends (lowest share less
/// three binomial SDs), held on seeds 13..24. A floor of 0 asks for one trial:
/// the lift, stale-probe, canary and strike paths reach 2.5-6% of trials
/// on their thinnest seed (up to 18.5% on others), too few for a floor
/// above 0 at 200 runs, and each was reached on every seed.
const REACHED: [(&str, f64); 14] = [
    ("gw-moved", 94.0),
    ("gw-waited-out", 81.0),
    ("gw-down-asked", 14.0),
    ("gw-no-room-explicit", 75.0),
    ("gw-lock-doubled", 24.0),
    ("gw-retried", 91.0),
    ("gw-reprobe-lifted", 0.0),
    ("gw-reprobe-stale", 0.0),
    ("gw-canary-admitted", 0.0),
    ("gw-canary-waited", 0.0),
    ("gw-down-retry-suppressed", 3.0),
    ("gw-spent-held", 4.0),
    ("gw-strike-locked", 0.0),
    ("gw-limited-respected", 74.0),
];

fn fail(name: &str, message: String) -> Result<(), Failure> {
    Err(Failure::assert(name, message))
}

/// A label of [`REACHED`] by its name.
fn label(name: &str) -> Option<&'static str> {
    REACHED.iter().find(|(label, _)| *label == name).map(|(label, _)| *label)
}

fn check_pick(p: &PickView, rules: &Rules, step: usize, reached: &mut Vec<(usize, &'static str)>) -> Result<(), Failure> {
    let who = format!("t{} {} at +{}ms", p.t + 1, p.model, p.now - START);
    match p.outcome.as_str() {
        "go" => {
            let account = p.account.clone().unwrap_or_default();
            if !p.free_now.contains(&account) {
                return fail("gw-cooldown-respected", format!("{who}: sent to {account}, which is not free now for it (free: {:?})", p.free_now));
            }
            if p.limited.contains(&account) {
                return fail("gw-limited-until-respected", format!("{who}: sent to {account}, limited until a time still to come or with no end known"));
            }
            if !p.limited.is_empty() {
                reached.push((step, "gw-limited-respected"));
            }
            if p.down.contains(&account) {
                let stuck = p.bound.as_deref() == Some(account.as_str()) && !p.may_move;
                if !p.free_up.is_empty() && !stuck {
                    return fail("gw-down-passed-over", format!("{who}: sent to {account}, not answering, while {:?} answer", p.free_up));
                }
                reached.push((step, "gw-down-asked"));
            }
            if let Some(bound) = &p.bound {
                if p.free_up.contains(bound) && account != *bound {
                    return fail("gw-bound-sticky", format!("{who}: moved off {bound}, free and answering, to {account}"));
                }
                // A move off the bound account says so: `from` names it.
                if account != *bound && p.from.as_ref() != Some(bound) {
                    return fail("gw-bound-sticky", format!("{who}: went to {account} off {bound} saying it came from {:?}", p.from));
                }
            }
            if let Some(from) = &p.from {
                if p.bound.as_ref() != Some(from) || !p.may_move {
                    return fail("gw-bound-sticky", format!("{who}: moved from {from}, bound to {:?}, may move {}", p.bound, p.may_move));
                }
                reached.push((step, "gw-moved"));
            }
        }
        "wait" => {
            let until = p.until.unwrap_or(0);
            if until <= p.now || p.waited_ms + (until - p.now) > rules.short_lock_ms {
                return fail("gw-wait-bounded", format!("{who}: waits until +{}ms having waited {}ms, past the {}ms a request waits", until - START, p.waited_ms, rules.short_lock_ms));
            }
            let on_bound = p.bound.is_some() && p.account == p.bound && p.bound_locked_until == Some(until);
            if !p.free_now.is_empty() && !on_bound {
                return fail("gw-explicit-when-cooling", format!("{who}: waits on {:?} while {:?} are free and its own account is not locked", p.account, p.free_now));
            }
        }
        "no_room" => {
            if !p.free_now.is_empty() && p.may_move {
                return fail("gw-explicit-when-cooling", format!("{who}: refused while {:?} are free and it may move", p.free_now));
            }
            if p.free_now.is_empty() {
                if let Some(soonest) = p.soonest {
                    if p.waited_ms + (soonest - p.now) <= rules.short_lock_ms && p.may_move {
                        return fail("gw-explicit-when-cooling", format!("{who}: refused though an account is free at +{}ms, within the wait", soonest - START));
                    }
                }
                reached.push((step, "gw-no-room-explicit"));
            }
            if !p.limited.is_empty() {
                reached.push((step, "gw-limited-respected"));
            }
        }
        _ => {}
    }
    Ok(())
}

pub struct GwTest;

impl Test for GwTest {
    type State = GwState;
    type Action = GwAct;

    fn info(&self) -> TestInfo {
        TestInfo {
            id: "gateway-failover".to_owned(),
            description: Some("Model requests through the real gateway picker, learning and board: cooldowns and limits respected, unanswering addresses passed over and probed one at a time, one canary per trial, threads sticky, waits bounded, locks backed off, every request resolved once".to_owned()),
            max_steps: Some(64),
            bug: Some(BUG.to_owned()),
            services: None,
            hosts: vec![HOST.to_owned()],
            concurrency: None,
            allow_pending: None,
            processes: None,
            cover: Some(REACHED.iter().map(|(label, floor)| CoverRequirement { label: (*label).to_owned(), min_percent: *floor }).collect()),
        }
    }

    fn hosts(&self) -> Hosts {
        Hosts::new().host(HOST, GwHost)
    }

    fn state(&self) -> GwState {
        GwState::default()
    }

    fn choices(&self, w: &World<'_, GwState>) -> Vec<Choice<GwAct>> {
        let s = &w.state;
        let mut choices = Vec::new();
        for t in 0..THREADS {
            if s.in_flight.contains(&t) {
                choices.push(Choice::exact(GwAct::Answer { t, how: Answer::Ok }).weight(3));
                choices.push(Choice::exact(GwAct::Answer { t, how: Answer::TryLater { after_s: None } }).weight(2));
                choices.push(Choice::exact(GwAct::Answer { t, how: Answer::TryLater { after_s: Some(5) } }).weight(4));
                choices.push(Choice::exact(GwAct::Answer { t, how: Answer::TryLater { after_s: Some(600) } }));
                choices.push(Choice::exact(GwAct::Answer { t, how: Answer::Spent }).weight(3));
                choices.push(Choice::exact(GwAct::Answer { t, how: Answer::Refused }));
                choices.push(Choice::exact(GwAct::Answer { t, how: Answer::RefusedLater }));
                choices.push(Choice::exact(GwAct::Answer { t, how: Answer::Failed }).weight(6));
                choices.push(Choice::exact(GwAct::Answer { t, how: Answer::Unreachable }).weight(5));
                choices.push(Choice::exact(GwAct::Answer { t, how: Answer::Silent }).weight(2));
                // A provider that just refused one request (429, 402) tends
                // to refuse the others in flight to it alike.
                if let Some((a, how)) = s.echo.filter(|(_, how)| matches!(how, Answer::TryLater { .. } | Answer::Spent)) {
                    if s.on.contains(&(t, a)) {
                        choices.push(Choice::exact(GwAct::Answer { t, how }).weight(16));
                    }
                }
                choices.push(Choice::exact(GwAct::Cancel { t }));
            } else if s.waiting.contains(&t) {
                choices.push(Choice::exact(GwAct::Resume { t }).weight(4));
                choices.push(Choice::exact(GwAct::Cancel { t }));
            } else {
                // m1 more often: threads meet on one account and model. An
                // account back on trial draws the turns held while it was
                // down, all at once, as the hub starts them.
                // New threads go to the first account that serves them.
                let back = if s.trials.is_empty() { 1 } else { 40 };
                // Bound threads, sticky, come back to the account they were
                // on: one on trial while its canary is out is waited behind.
                choices.push(Choice::exact(GwAct::Ask { t, m: 0, reach: false, new: false }).weight(if s.trials.is_empty() { 4 } else { 20 }));
                choices.push(Choice::exact(GwAct::Ask { t, m: 0, reach: true, new: false }));
                choices.push(Choice::exact(GwAct::Ask { t, m: 0, reach: false, new: true }).weight(back));
                choices.push(Choice::exact(GwAct::Ask { t, m: 1, reach: false, new: false }));
                choices.push(Choice::exact(GwAct::Ask { t, m: 1, reach: true, new: false }));
            }
        }
        // A probe's word comes back soon, and mostly finds the address
        // answering: the lift, its canary and the waits behind it (and a
        // stale probe's word, said nothing of) run often enough to hold a
        // floor.
        for &(a, out) in &s.probes {
            choices.push(Choice::exact(GwAct::Probe { a, stale: false, reached: true }).weight(16));
            choices.push(Choice::exact(GwAct::Probe { a, stale: false, reached: false }).weight(2));
            if out > 1 {
                choices.push(Choice::exact(GwAct::Probe { a, stale: true, reached: true }).weight(8));
                choices.push(Choice::exact(GwAct::Probe { a, stale: true, reached: false }).weight(2));
            }
        }
        for a in 0..ACCOUNTS.len() {
            choices.push(Choice::exact(GwAct::Toggle { a }));
            choices.push(Choice::exact(GwAct::Limit { a, for_s: Some(90) }));
            if s.held.contains(&a) {
                choices.push(Choice::exact(GwAct::Restore { a }).weight(2));
            }
        }
        choices.push(Choice::exact(GwAct::Limit { a: 0, for_s: None }));
        for (ms, weight) in [(1_000, 2), (5_000, 2), (15_000, 3), (30_000, 1), (65_000, 1), (125_000, 1), (700_000, 1)] {
            choices.push(Choice::exact(GwAct::Pass { ms }).weight(weight));
        }
        choices
    }

    fn act(&self, w: &mut World<'_, GwState>, action: GwAct) -> Result<(), Failure> {
        if let GwAct::Answer { t, how } = action {
            w.state.echo = w.state.on.iter().find(|(on, _)| *on == t).map(|(_, a)| (*a, how));
        }
        w.send(HOST, action);
        Ok(())
    }

    fn reply(&self, w: &mut World<'_, GwState>, _sent: &Sent, reply: Value) -> Result<(), Failure> {
        let r: GwReply = serde_json::from_value(reply).map_err(|e| Failure::assert("decode", format!("the reply: {e}")))?;
        let step = w.step;
        let rules = Rules::default();
        let s = &mut w.state;
        s.reached.retain(|(at, _)| *at == step);
        if let Some((name, message)) = r.ledger {
            return fail("host-ledger-consistent", format!("{name}: {message}"));
        }
        for p in &r.picks {
            check_pick(p, &rules, step, &mut s.reached)?;
            if r.retried && p.outcome == "go" {
                s.reached.push((step, "gw-retried"));
            }
            if p.outcome == "go" && p.waited_ms > 0 {
                s.reached.push((step, "gw-waited-out"));
            }
        }
        if let Some(lock) = &r.lock {
            let who = format!("{} {} ({} lock, {} in a row)", lock.account, lock.model, lock.kind, lock.in_a_row);
            if lock.ms < 1 || lock.ms > lock.most_ms || lock.ms < lock.prev_ms {
                return fail("gw-lock-backoff-bounded", format!("{who}: {}ms, after {}ms, at most {}ms", lock.ms, lock.prev_ms, lock.most_ms));
            }
            if lock.kind == "strike" && lock.ms < STRIKE_LOCK_MS {
                return fail("gw-lock-backoff-bounded", format!("{who}: {}ms, though the strikes lock for {STRIKE_LOCK_MS}ms", lock.ms));
            }
            if lock.learned && !lock.whole && lock.free_after != format!("at:{}", lock.until) {
                return fail("gw-lock-backoff-bounded", format!("{who}: learned until +{}ms, yet the account reads {}", lock.until - START, lock.free_after));
            }
            if lock.other_before != lock.other_after {
                return fail("gw-lock-backoff-bounded", format!("{who}: the other model went from {} to {}", lock.other_before, lock.other_after));
            }
            if lock.in_a_row > 1 && lock.kind != "timed" {
                s.reached.push((step, "gw-lock-doubled"));
            }
        }
        if let Some((name, message)) = r.broken {
            return fail(&name, message);
        }
        for m in &r.marks {
            if let Some(label) = label(m) {
                s.reached.push((step, label));
            }
        }
        if r.open.len() != r.in_flight.len() + r.waiting.len() {
            return fail("host-ledger-consistent", format!("{} requests open in the ledger, {} sent and {} waiting", r.open.len(), r.in_flight.len(), r.waiting.len()));
        }
        s.in_flight = r.in_flight;
        s.waiting = r.waiting;
        s.open = r.open.len();
        s.probes = r.probes;
        s.held = r.held;
        s.trials = r.trials;
        s.on = r.on;
        Ok(())
    }

    fn check(&self, w: &World<'_, GwState>) -> Result<(), Failure> {
        for (_, label) in w.state.reached.iter().filter(|(step, _)| *step == w.step) {
            w.collect(*label);
        }
        Ok(())
    }
}
