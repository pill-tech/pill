//! NI-W6: the hub's pre-flight gate for live signatures and financial
//! mutations (`docusign`, `xero`, `stripe`, `bigcapital`, `pandadoc`,
//! `paypal`, `mercury`, `ramp`, `brex`).
//!
//! A call that sends an envelope, posts to the books or moves money is held
//! here, before it leaves the hub, until the calling thread holds a member's
//! yes to a `preflight_approval` part that says what this very call does:
//! the same integration (and profile, when the approval names one), the
//! right category, an `action` that names the operation, the amount and
//! currency the call carries, the recipients an envelope goes to, and a
//! journal's debits and credits balanced, checked here again whatever the
//! card showed. That yes is used once, told to the record as used before
//! the provider hears anything, so no second call (nor a concurrent one)
//! rides on it. Safe reads, `--dry-run` and verified unpublished drafts
//! pass unheld; anything else a classifier does not know is held (fail
//! closed).
//!
//! Hosted servers' tools are told by [`classify_remote`]: DocuSign and Xero
//! here, and Stripe, PandaDoc, PayPal, Mercury, Ramp and Brex in [`hosted`],
//! where an approval says every value the call carries, and a PandaDoc send
//! the very text of the document that goes out
//! ([`resolve_pinned_deliverables`]). Stripe is held
//! both ways: its own hosted server (the built-in), and its CLI
//! ([`classify_stripe`]) for a profile that still runs it.
//!
//! However the call ends (answered, refused, timed out, its future dropped),
//! the outward action the yes recorded (NI-P3-C stamps it on the part) says
//! so ([`Guard`]): done with the provider's ids and the amount, not sent
//! where the provider provably never acted, or still open as "outcome
//! unknown" where it may have.

use std::collections::BTreeSet;

use pill_proto::command::AnswerUse;
use pill_proto::{Actor, AnswerValue, Ask, AskId, AskState, Command, Deliverable, DeliverableId, DeliverableRevision, DeliverableRevisionId, DeliverableSource, IntegrationProfileId, OutwardActionId, OutwardActionStatus, OutwardRecord, Output, PartSpec, PreflightKind, PreflightLineItem, PreflightTotals, ProjectId, RevisionContentRef, RevisionState, Thread, ThreadId};
use serde_json::Value;

use crate::record::Record;

pub mod hosted;

pub const DOCUSIGN: &str = "docusign";
pub const XERO: &str = "xero";
pub const STRIPE: &str = "stripe";
pub const BIGCAPITAL: &str = "bigcapital";
pub const PANDADOC: &str = "pandadoc";
pub const PAYPAL: &str = "paypal";
pub const MERCURY: &str = "mercury";
pub const RAMP: &str = "ramp";
pub const BREX: &str = "brex";

/// The integrations this gate holds.
pub const GATED: [&str; 9] = [DOCUSIGN, XERO, STRIPE, BIGCAPITAL, PANDADOC, PAYPAL, MERCURY, RAMP, BREX];

/// The most levels of a call's JSON walked.
const DEPTH_MOST: usize = 12;

/// How the outward action stands once a held call went through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Out, and something still comes back (an envelope waiting on signers).
    Open,
    /// Done.
    Resolved,
    /// Called off (a void, a cancel, a delete).
    Cancelled,
}

impl Effect {
    pub fn status(self) -> OutwardActionStatus {
        match self {
            Effect::Open => OutwardActionStatus::Open,
            Effect::Resolved => OutwardActionStatus::Resolved,
            Effect::Cancelled => OutwardActionStatus::Cancelled,
        }
    }
}

/// What a held call needs its approval to say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Need {
    pub integration: &'static str,
    pub category: PreflightKind,
    /// The tool or command, as said back (`createEnvelope`, `refunds create`).
    pub op: String,
    /// An envelope sent for signing: pinned Deliverables and signers needed.
    pub dispatch: bool,
    /// Signers needed (a dispatch, or a change of recipients).
    pub signers: bool,
    /// A journal: balanced debits and credits needed.
    pub journal: bool,
    pub effect: Effect,
    /// An envelope whose status the hub then follows ([`super::docusign_envelopes`]).
    pub track_envelope: bool,
    /// A money movement that always names its amount (a payout, a transfer,
    /// a charge): refused when the call names none.
    pub amount_required: bool,
    /// The operation's family (`refund`, `payout`, `invoice`, `send`): the
    /// one the approval's `action` names ([`family_of`]) must be it.
    pub family: Option<&'static str>,
    /// For a tool held by default (one no family covers): the nouns of its
    /// name (`contact`, `workflow`, `token`), one of which the approval says
    /// as a whole word (or the tool's name itself).
    pub nouns: Vec<String>,
    /// For a call to one of the servers in [`hosted`]: all that its approval
    /// says, in place of `family` and `nouns`.
    pub hosted: Option<Box<hosted::Hosted>>,
}

impl Need {
    fn signature(op: &str, dispatch: bool, signers: bool, effect: Effect, track: bool, family: Option<&'static str>) -> Need {
        Need { integration: DOCUSIGN, category: PreflightKind::Signature, op: op.to_owned(), dispatch, signers: signers || dispatch, journal: false, effect, track_envelope: track, amount_required: false, family, nouns: Vec::new(), hosted: None }
    }

    fn finance(integration: &'static str, op: String, journal: bool, effect: Effect, family: Option<&'static str>) -> Need {
        Need { integration, category: PreflightKind::Finance, op, dispatch: false, signers: false, journal, effect, track_envelope: false, amount_required: false, family, nouns: Vec::new(), hosted: None }
    }

    fn with_amount(mut self, required: bool) -> Need {
        self.amount_required = required;
        self
    }

    /// A tool no family covers names its own nouns.
    fn with_nouns(mut self, tool: &str) -> Need {
        if self.family.is_none() {
            self.nouns = nouns_of(tool);
        }
        self
    }
}

/// The words of a tool's or a key's name, lowercase (`completeClmTask`,
/// `update_contact`).
fn name_words(tool: &str) -> Vec<String> {
    // Split at `_`/`-`, before an uppercase after a lowercase (`clmTask`),
    // and before the last uppercase of a run followed by a lowercase
    // (`DVApps` is `DV` `Apps`).
    let chars: Vec<char> = tool.chars().collect();
    let mut words: Vec<String> = Vec::new();
    let mut current = String::new();
    for (at, &c) in chars.iter().enumerate() {
        if !c.is_ascii_alphanumeric() {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
            continue;
        }
        let prev = at.checked_sub(1).map(|p| chars[p]);
        let next = chars.get(at + 1).copied();
        let boundary = c.is_ascii_uppercase()
            && !current.is_empty()
            && (prev.is_some_and(|p| p.is_ascii_lowercase() || p.is_ascii_digit()) || (prev.is_some_and(|p| p.is_ascii_uppercase()) && next.is_some_and(|n| n.is_ascii_lowercase())));
        if boundary {
            words.push(std::mem::take(&mut current));
        }
        current.push(c.to_ascii_lowercase());
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

/// The words of a tool's name past its leading verb, singular: what an
/// approval of it names.
pub fn nouns_of(tool: &str) -> Vec<String> {
    let words = name_words(tool);
    const VERBS: [&str; 26] = [
        "create", "update", "delete", "get", "trigger", "start", "complete", "install", "generate", "send", "email", "void", "authorise", "authorize", "remove", "add", "set", "approve", "cancel", "clone", "run", "post", "publish", "put", "patch", "resend",
    ];
    let start = words.iter().take_while(|w| VERBS.contains(&w.as_str())).count();
    let nouns: Vec<String> = words[start.min(words.len())..].iter().map(|w| singular(w)).filter(|w| !w.is_empty()).collect();
    if nouns.is_empty() {
        words.iter().map(|w| singular(w)).collect()
    } else {
        nouns
    }
}

/// A word without a plain plural's `s`.
fn singular(word: &str) -> String {
    match word.strip_suffix('s') {
        Some(stem) if stem.len() >= 3 && !stem.ends_with('s') => stem.to_owned(),
        _ => word.to_owned(),
    }
}

/// A text's words, lowercase, whole.
fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

/// The operation family the word at `at` names, with the one after it
/// (`pay out`), if it names one.
fn family_at(words: &[String], at: usize) -> Option<&'static str> {
    let next = words.get(at + 1).map(String::as_str);
    let w = words.get(at)?.as_str();
    match (w, next) {
        ("pay", Some("out")) => Some("payout"),
        ("top", Some("up")) => Some("topup"),
        ("purchase", Some("order")) | ("purchase", Some("orders")) => Some("purchase_order"),
        _ if w.starts_with("refund") => Some("refund"),
        _ if w.starts_with("payout") => Some("payout"),
        _ if w.starts_with("transfer") => Some("transfer"),
        _ if w.starts_with("subscri") => Some("subscription"),
        _ if w == "topup" || w == "topups" => Some("topup"),
        _ if w.starts_with("invoice") || w == "bill" || w == "bills" || w == "billed" => Some("invoice"),
        _ if w.starts_with("credit") => Some("credit"),
        _ if w.starts_with("journal") => Some("journal"),
        _ if w.starts_with("dispute") => Some("dispute"),
        _ if w.starts_with("quote") => Some("quote"),
        _ if w == "balance" || w == "balances" => Some("balance"),
        _ if ["charge", "charges", "charged", "payment", "payments", "pay", "paid", "capture", "captured", "captures"].contains(&w) => Some("payment"),
        _ if ["bank", "deposit", "deposits", "spend"].contains(&w) => Some("bank"),
        _ if w.starts_with("remind") || w.starts_with("resend") || w.starts_with("nudge") => Some("remind"),
        _ if w.starts_with("recipient") || w.starts_with("signer") || w.starts_with("correct") => Some("recipients"),
        _ if ["send", "sends", "sent", "sign", "signs", "signature", "signing"].contains(&w) => Some("send"),
        _ => None,
    }
}

/// The verbs an `action` may begin with that say a thing is done, whatever it
/// is done to. One that is not here (`hold`, `block`, `reject`, any word Pill
/// does not know) begins no approval.
const DOES: [&str; 82] = [
    "accept", "activate", "add", "adjust", "allocate", "amend", "apply", "approve", "assign", "attach", "authorise", "authorize", "begin", "book", "capture", "change", "charge", "collect", "complete", "concede", "confirm", "copy", "correct",
    "create", "credit", "deliver", "edit", "email", "enable", "enter", "execute", "extend", "finalise", "finalize", "finish", "generate", "grant", "import", "increase", "increment", "install", "invite", "invoice", "issue", "launch", "link",
    "make", "mark", "modify", "move", "nudge", "open", "pay", "post", "prepare", "process", "publish", "raise", "reassign", "record", "refund", "register", "remind", "renew", "replace", "resend", "resume", "run", "schedule", "send", "set",
    "settle", "share", "sign", "start", "submit", "sync", "transfer", "trigger", "update", "upload", "use",
];

/// The verbs that say a thing is not to go ahead, or is taken back.
const REFUSES: [&str; 40] = [
    "abandon", "abort", "annul", "avoid", "block", "cease", "contest", "decline", "defer", "delay", "deny", "disallow", "disapprove", "dismiss", "end", "forbid", "freeze", "halt", "hold", "invalidate", "keep", "nullify", "oppose", "overturn", "pause",
    "postpone", "prevent", "refuse", "reject", "repeal", "rescind", "retract", "skip", "stall", "suspend", "terminate", "unapprove", "undo", "withdraw", "withhold",
];

/// Whether a word is a form of one of these verbs (`hold`, `holds`, `holding`,
/// `held`), or the noun of one (`cancellation`, `rejection`).
fn any_form(word: &str, verbs: &[&str]) -> bool {
    const IRREGULAR: [(&str, &str); 30] = [
        ("held", "hold"), ("kept", "keep"), ("froze", "freeze"), ("frozen", "freeze"), ("withheld", "withhold"), ("withdrawn", "withdraw"), ("withdrew", "withdraw"), ("forbidden", "forbid"), ("undone", "undo"), ("undid", "undo"),
        ("cancellation", "cancel"), ("cancelation", "cancel"), ("deletion", "delete"), ("removal", "remove"), ("revocation", "revoke"), ("stoppage", "stop"), ("annulment", "annul"), ("blockage", "block"), ("denial", "deny"), ("disapproval", "disapprove"),
        ("dismissal", "dismiss"), ("invalidation", "invalidate"), ("postponement", "postpone"), ("prevention", "prevent"), ("refusal", "refuse"), ("rejection", "reject"), ("rescission", "rescind"), ("retraction", "retract"), ("suspension", "suspend"), ("termination", "terminate"),
    ];
    let one = |word: &str| verbs.iter().any(|v| hosted::form_of(word, v)) || IRREGULAR.iter().any(|(form, verb)| *form == word && verbs.contains(verb));
    one(word) || (word == "withdrawal" && verbs.contains(&"withdraw")) || word.strip_suffix('s').is_some_and(|noun| noun.ends_with("ion") && one(noun))
}

/// Whether a word says the thing is taken back (`reverse`, `reversal`).
fn reverses(word: &str) -> bool {
    word.starts_with("revers")
}

/// Whether the word at `at` says a thing is called off, or not to go ahead.
fn opposes(words: &[String], at: usize) -> bool {
    let word = words[at].as_str();
    // The books' own: `the year end`, `the quarter ending 31 March`,
    // `deferred revenue`.
    let of_a_period = hosted::form_of(word, "end") && at.checked_sub(1).is_some_and(|before| ["year", "month", "quarter", "period", "week", "day", "term", "half"].contains(&words[before].as_str()));
    let of_the_books = word == "deferred" && words.get(at + 1).is_some_and(|next| ["revenue", "income", "tax", "expense", "expenses", "cost", "costs"].contains(&next.as_str()));
    !of_a_period && !of_the_books && (any_form(word, &REFUSES) || any_form(word, &CANCEL_WORDS))
}

/// Whether the word at `at` only says what the thing after it is like (`the
/// cancelled order`, `cancelled order 1042`), and nothing of what is done:
/// never one that says how a thing stands (`the refund is a declined one`,
/// `refund declined for order 1042`).
fn described(words: &[String], at: usize) -> bool {
    const BEFORE: [&str; 13] = ["the", "a", "an", "this", "that", "its", "their", "our", "his", "her", "all", "each", "s"];
    const STANDS: [&str; 13] = ["is", "are", "was", "were", "be", "been", "being", "as", "stays", "remains", "becomes", "gets", "got"];
    const AFTER: [&str; 21] = ["and", "as", "at", "because", "but", "by", "due", "for", "from", "if", "in", "of", "on", "one", "or", "per", "pending", "to", "until", "while", "with"];
    const THINGS: [&str; 16] = ["booking", "bookings", "charge", "cheque", "delivery", "event", "invoice", "item", "items", "order", "orders", "payment", "purchase", "shipment", "subscription", "trip"];
    let word = words[at].as_str();
    let participle = word.ends_with("ed") || ["held", "kept", "frozen", "withheld", "withdrawn", "forbidden", "undone"].contains(&word);
    let Some(next) = words.get(at + 1).map(String::as_str) else { return false };
    let before = at.checked_sub(1).map(|b| words[b].as_str()).unwrap_or_default();
    let stands = at.checked_sub(2).is_some_and(|b| STANDS.contains(&words[b].as_str()));
    participle && !AFTER.contains(&next) && ((BEFORE.contains(&before) && !stands) || (at == 1 && THINGS.contains(&next)))
}

/// The first word after an action's own that turns it round: `Approve the hold
/// on the refund`, `Refund request denied`. A word for what some thing is like
/// ([`described`]) turns nothing round, but for the thing itself that is done
/// (`named`, where a verb such as `Create` leaves it to be said: `Create a
/// cancelled invoice`).
fn turned_round(words: &[String], named: Option<usize>) -> Option<&str> {
    (1..words.len()).find(|at| opposes(words, *at) && !(described(words, *at) && named.is_none_or(|named| *at > named))).map(|at| words[at].as_str())
}

/// Whether an action begins by calling something off: a cancel's verb, `write
/// off`, or marking it uncollectible. `Voided` says how a thing is, and calls
/// nothing off.
fn calls_off(words: &[String]) -> bool {
    let Some(first) = words.first() else { return false };
    let off = !first.ends_with("ed") && any_form(first, &CANCEL_WORDS);
    off || writes_off(words)
}

fn writes_off(words: &[String]) -> bool {
    let Some(first) = words.first() else { return false };
    (any_form(first, &["write"]) && words.get(1).is_some_and(|w| w == "off")) || (any_form(first, &["mark"]) && words.iter().any(|w| w == "uncollectible"))
}

/// What, after an action that calls something off, takes that back: `Stop the
/// cancellation`, `Remove void from invoice 12`, `Cancel the hold`. Calling off
/// a copy of what was called off (`Cancel the voided invoice's copy`) does not.
fn takes_back(words: &[String]) -> Option<&str> {
    let written = writes_off(words);
    (1..words.len()).find(|at| opposes(words, *at) && !described(words, *at) && !(written && words[*at] == "uncollectible")).map(|at| words[at].as_str())
}

/// How many words the family named at `at` takes: `credit note` is one thing.
fn family_words(words: &[String], at: usize) -> usize {
    let next = words.get(at + 1).map(String::as_str);
    match (words[at].as_str(), next) {
        ("pay", Some("out")) | ("top", Some("up")) | ("purchase", Some("order" | "orders")) => 2,
        (w, Some("note" | "notes")) if w.starts_with("credit") => 2,
        _ => 1,
    }
}

/// The family a run of nouns at `at` names: the last is the thing (`a bank
/// transfer`, `a subscription invoice`), and a refund among them makes it one
/// (`a payment refund`, `a refund payment`).
fn family_run(words: &[String], at: usize) -> Option<&'static str> {
    let mut at = at;
    let mut last = None;
    while let Some(family) = family_at(words, at) {
        if family == "refund" {
            return Some(family);
        }
        last = Some(family);
        at += family_words(words, at);
    }
    last
}

/// The family an action's first word names, as a verb (`Refund payment for
/// order 1042` is a refund) or as the thing (`Payment refund` is one too);
/// none, where the words after it make it unclear which way it goes.
fn first_family(words: &[String]) -> Option<&'static str> {
    // Things alone, never what is done.
    const THINGS: [&str; 18] = ["payment", "payments", "payout", "payouts", "subscription", "subscriptions", "journal", "journals", "balance", "balances", "topup", "topups", "bank", "deposit", "deposits", "purchase", "signature", "quote"];
    // The families money moves by, whose refund goes the other way.
    const MONEY: [&str; 9] = ["payment", "payout", "invoice", "credit", "transfer", "topup", "bank", "balance", "subscription"];
    let family = family_at(words, 0)?;
    if !MONEY.contains(&family) {
        return if THINGS.contains(&words[0].as_str()) { family_run(words, 0) } else { Some(family) };
    }
    let after = family_words(words, 0);
    let object = after + words[after.min(words.len())..].iter().take_while(|w| ["the", "a", "an", "this", "that", "its", "their", "our"].contains(&w.as_str())).count();
    if family_at(words, object) == Some("refund") {
        // `Pay a refund` makes one; `Invoice the refund` is anybody's guess.
        return (object == after || family == "payment" || family == "payout").then_some("refund");
    }
    if THINGS.contains(&words[0].as_str()) {
        return family_run(words, 0);
    }
    let moved = words.get(after).is_some_and(|w| ["payment", "payments", "payout", "payouts", "transfer", "transfers"].contains(&w.as_str()));
    Some(family).filter(|family| !(moved && ["invoice", "credit"].contains(family)))
}

/// The operation family an approval's `action` names, its first word deciding
/// whether it names any: that word is the operation itself (`Refund payment
/// for order 1042` is a refund, never a payment), or says that one is done or
/// called off (`Authorise invoice 9`, `Void invoice 12`), the first family
/// named after it being the one. Anything else (`Hold the refund`, `Block the
/// transfer`), and one that says what is not to happen, names none.
pub fn family_of(text: &str) -> Option<&'static str> {
    family_in(text, "")
}

/// [`family_of`] an `action`; the `target` names the family where the action
/// says what is done and leaves out to what (`Authorise`, of `Invoice 12`).
fn family_in(action: &str, target: &str) -> Option<&'static str> {
    if hosted::denies(action) || hosted::denies(target) {
        return None;
    }
    let words = tokens(action);
    let first = words.first()?;
    if family_at(&words, 0).is_some() {
        return first_family(&words).filter(|_| turned_round(&words, None).is_none());
    }
    let off = calls_off(&words);
    let (closes, takes) = (any_form(first, &["close"]), any_form(first, &["reverse"]));
    if !(off || closes || takes || any_form(first, &DOES)) {
        return None;
    }
    let against = |words: &[String], named: usize| if off { takes_back(words).is_some() } else { turned_round(words, Some(named)).is_some() };
    // Said by the action, or else by the target, after an empty first word.
    let target = std::iter::once(String::new()).chain(tokens(target)).collect::<Vec<_>>();
    let named = |words: &[String]| (1..words.len()).find(|at| family_at(words, *at).is_some());
    let (said, at) = match (named(&words), named(&target)) {
        (Some(at), _) => (&words, at),
        (None, Some(at)) if !against(&words, words.len()) => (&target, at),
        _ => return None,
    };
    if against(said, at) {
        return None;
    }
    match family_run(said, at)? {
        "dispute" => Some("dispute"),
        _ if closes => None,
        family @ ("transfer" | "refund") => Some(family),
        _ if takes => None,
        family => Some(family),
    }
}

/// Whether an action authorises a reversal itself: it begins by reversing the
/// thing (`Reverse the transfer`), or what it does or names is the reversal
/// (`Issue the reversal of transfer tr_1`, `Transfer reversal for tr_1`). One
/// that only mentions one (`Transfer the reversed funds`, `Transfer USD 49,
/// reversal to follow`) moves money the other way.
fn authorises_reversal(words: &[String]) -> bool {
    let Some(first) = words.first() else { return false };
    if words.iter().filter(|w| reverses(w)).count() != 1 {
        return false;
    }
    if ["reverse", "reverses", "reversing"].contains(&first.as_str()) {
        return !words.windows(2).any(|w| w[0] == "to" && family_at(w, 1).is_some());
    }
    let noun = |at: usize| words.get(at).is_some_and(|w| w == "reversal" || w == "reversals");
    let named = |at: usize| noun(at) || (at < words.len() && family_at(words, at).is_some() && noun(at + family_words(words, at)));
    if family_at(words, 0).is_some() {
        return named(0);
    }
    let object = 1 + words[1..].iter().take_while(|w| ["the", "a", "an", "this", "that", "its", "their", "our"].contains(&w.as_str())).count();
    any_form(first, &DOES) && named(object)
}

/// What the gate makes of a call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gate {
    /// A read, a dry run, a verified draft, or an integration not held here.
    Pass,
    /// Held until an approval fits.
    Held(Need),
}

/// A call, as the gate checks an approval against it.
#[derive(Clone, Copy, Debug)]
pub enum Call<'a> {
    /// A hosted server's `tools/call` arguments.
    Remote(&'a Value),
    /// A program's words.
    Cli(&'a [String]),
}

impl Call<'_> {
    fn to_value(self) -> Value {
        match self {
            Call::Remote(args) => args.clone(),
            Call::Cli(argv) => Value::Array(argv.iter().map(|a| Value::String(a.clone())).collect()),
        }
    }
}

// ------------------------------------------------------------- JSON walks

/// A tool's name or a key folded for matching: lowercase, `_`, `-` and
/// spaces gone (`create_envelope` and `createEnvelope` alike).
fn folded(name: &str) -> String {
    name.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase()).collect()
}

/// Every value under a key whose folded name is one of `keys`, anywhere in
/// `value` (to [`DEPTH_MOST`] levels).
fn values_under<'a>(value: &'a Value, keys: &[&str], out: &mut Vec<&'a Value>, depth: usize) {
    if depth > DEPTH_MOST {
        return;
    }
    match value {
        Value::Object(map) => {
            for (key, v) in map {
                if keys.contains(&folded(key).as_str()) {
                    out.push(v);
                }
                values_under(v, keys, out, depth + 1);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| values_under(item, keys, out, depth + 1)),
        _ => {}
    }
}

/// Whether any `status` anywhere in the call is one of `words` (any case).
fn any_status_in(args: &Value, words: &[&str]) -> bool {
    let mut found = Vec::new();
    values_under(args, &["status", "envelopestatus"], &mut found, 0);
    found.iter().filter_map(|v| v.as_str()).any(|s| words.iter().any(|w| s.trim().eq_ignore_ascii_case(w)))
}

/// A record's own status: its `status`, else the status of the record it
/// wraps (`envelopeDefinition`, `Invoice`...), never a party's (`Contact`).
fn record_status<'a>(record: &'a Value, wrappers: &[&str], depth: usize) -> Option<&'a str> {
    let map = record.as_object()?;
    if let Some(s) = map.iter().find(|(k, _)| folded(k) == "status").and_then(|(_, v)| v.as_str()) {
        return Some(s);
    }
    if depth >= 3 {
        return None;
    }
    map.iter().filter(|(k, _)| wrappers.contains(&folded(k).as_str())).find_map(|(_, v)| record_status(v, wrappers, depth + 1))
}

/// Whether every record a call writes says `want` as its own status, and
/// nothing in it anywhere says a live one. `collections`: the keys a batch
/// lists its records under (`Invoices`): there, every record says it.
fn all_drafts(args: &Value, want: &str, collections: &[&str], wrappers: &[&str], live: &[&str]) -> bool {
    if any_status_in(args, live) {
        return false;
    }
    let Some(map) = args.as_object() else { return false };
    let batches: Vec<&Value> = map.iter().filter(|(k, _)| collections.contains(&folded(k).as_str())).map(|(_, v)| v).collect();
    let records: Vec<&Value> = if batches.is_empty() {
        vec![args]
    } else {
        let mut all = Vec::new();
        for batch in batches {
            match batch {
                Value::Array(items) if !items.is_empty() => all.extend(items.iter()),
                Value::Object(_) => all.push(batch),
                _ => return false,
            }
        }
        all
    };
    records.iter().all(|r| record_status(r, wrappers, 0).is_some_and(|s| s.trim().eq_ignore_ascii_case(want)))
}

// ------------------------------------------------------------- classifiers

/// Whether a value nests deeper than the walks above read
/// ([`DEPTH_MOST`]): such a call is held, and no approval fits it.
pub fn too_deep(value: &Value) -> bool {
    fn depth(value: &Value, at: usize) -> bool {
        if at > DEPTH_MOST {
            return true;
        }
        match value {
            Value::Object(map) => map.values().any(|v| depth(v, at + 1)),
            Value::Array(items) => items.iter().any(|v| depth(v, at + 1)),
            _ => false,
        }
    }
    depth(value, 0)
}

/// A hosted server's `tools/call`. One nesting deeper than Pill reads is
/// held whatever it says.
pub fn classify_remote(integration: &str, tool: &str, args: &Value) -> Gate {
    if let Some(server) = hosted::server(integration) {
        return hosted::classify(server, tool, &hosted::opened(args));
    }
    if too_deep(args) {
        return match integration {
            DOCUSIGN => Gate::Held(Need::signature(tool, false, false, Effect::Open, false, None).with_nouns(tool)),
            XERO => Gate::Held(Need::finance(XERO, tool.to_owned(), false, Effect::Resolved, None).with_nouns(tool)),
            _ => Gate::Pass,
        };
    }
    match integration {
        DOCUSIGN => classify_docusign(tool, args),
        XERO => classify_xero(tool, args),
        _ => Gate::Pass,
    }
}

const DOCUSIGN_LIVE: [&str; 6] = ["sent", "voided", "completed", "delivered", "signed", "correct"];
const DOCUSIGN_WRAPPERS: [&str; 4] = ["envelopedefinition", "envelope", "body", "request"];
const SEND: Option<&str> = Some("send");
const REMIND: Option<&str> = Some("remind");
const RECIPIENTS: Option<&str> = Some("recipients");

/// Whether a held DocuSign send names no recipient by email: a draft sent
/// (`updateEnvelope`, `sendEnvelope`) is checked against the envelope's own
/// recipients, read before the yes is spent; a new envelope (a template's)
/// must name them (`templateRoles[].email`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recipients {
    /// It names them (or is no send): checked as it is.
    Named,
    /// A draft sent: its recipients are read first, from this envelope.
    ReadFrom(String),
    /// A new envelope naming none: refused, nothing spent.
    Missing,
    /// A recipient with no email (an SMS or phone delivery): refused,
    /// nothing spent, as it cannot be checked against the approval.
    Incomplete,
}

/// The keys a recipient's email is under.
const EMAIL_KEYS: [&str; 5] = ["email", "signeremail", "recipientemail", "emailaddress", "hostemail"];

/// Every recipient object a DocuSign envelope (or call) names: each one of
/// every list under any `recipients` (signers, carbon copies, certified
/// deliveries, editors, agents, in-person signers, witnesses, notaries...)
/// and of `templateRoles`.
fn recipient_objects(value: &Value) -> Vec<&Value> {
    let mut out = Vec::new();
    let mut groups = Vec::new();
    values_under(value, &["recipients"], &mut groups, 0);
    for group in groups {
        match group {
            Value::Object(map) => out.extend(map.values().filter_map(Value::as_array).flatten().filter(|r| r.is_object())),
            Value::Array(items) => out.extend(items.iter().filter(|r| r.is_object())),
            _ => {}
        }
    }
    let mut roles = Vec::new();
    values_under(value, &["templateroles"], &mut roles, 0);
    out.extend(roles.into_iter().filter_map(Value::as_array).flatten().filter(|r| r.is_object()));
    out
}

/// Every address an envelope as DocuSign read it would reach: **every**
/// email of every recipient, at any depth (an in-person signer's `hostEmail`
/// and `signerEmail`, a notary's `notaryHost.email`), and every one its
/// `emailSettings` copies (`bccEmailAddresses`). None, or a recipient with
/// no email at all, is an error (it could not be checked).
pub fn read_recipients(envelope: &Value) -> Result<Vec<String>, String> {
    let objects = recipient_objects(envelope);
    if objects.is_empty() {
        return Err("the envelope lists no recipients".into());
    }
    let mut emails = Vec::new();
    for recipient in objects {
        let its = call_emails(recipient);
        if its.is_empty() {
            return Err("a recipient of the envelope has no email (an SMS or phone delivery) and cannot be checked against the approval".into());
        }
        emails.extend(its);
    }
    let mut settings = Vec::new();
    values_under(envelope, &["emailsettings"], &mut settings, 0);
    for copied in settings {
        emails.extend(call_emails(copied));
    }
    emails.sort();
    emails.dedup();
    Ok(emails)
}

/// What a held call's recipients need before it can be checked: a send of
/// an existing envelope is always checked against the recipients DocuSign
/// holds for it (whatever emails the call itself carries); a new one names
/// every recipient by email.
pub fn recipients_of(need: &Need, tool: &str, args: &Value) -> Recipients {
    if need.integration != DOCUSIGN || !need.dispatch {
        return Recipients::Named;
    }
    if folded(tool).starts_with("createenvelope") {
        if recipient_objects(args).iter().any(|r| call_emails(r).is_empty()) {
            return Recipients::Incomplete;
        }
        return if call_emails(args).is_empty() { Recipients::Missing } else { Recipients::Named };
    }
    let mut ids = Vec::new();
    values_under(args, &["envelopeid"], &mut ids, 0);
    match ids.iter().filter_map(|v| v.as_str()).map(str::trim).find(|s| !s.is_empty()) {
        Some(id) => Recipients::ReadFrom(id.to_owned()),
        None if call_emails(args).is_empty() => Recipients::Missing,
        None => Recipients::Named,
    }
}

/// The emails of every signer the thread's unused approvals for this
/// integration name: where a call gives a contact by its id alone, whose it is
/// is looked for among them.
pub async fn candidate_signers(record: &Record, thread: &ThreadId, need: &Need) -> Vec<String> {
    let id = thread.clone();
    let Ok(asks) = record.read(move |store| store.all_asks_of_thread(&id)).await else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    for (_, part) in candidates(&asks, thread) {
        let PartSpec::PreflightApproval { integration_id: Some(id), signers, .. } = &part.spec else { continue };
        if id.trim().to_ascii_lowercase().trim_start_matches("dev.pill.") != need.integration {
            continue;
        }
        for email in signers.iter().filter_map(|s| s.email.as_deref()).map(|e| e.trim().to_lowercase()) {
            if !email.is_empty() && !out.contains(&email) {
                out.push(email);
            }
        }
    }
    out
}

/// The Deliverables this thread's unused approvals pin at a revision of their
/// own, each read from the bytes the hub keeps and kept on the call beside what
/// its server said ([`hosted::Hosted::pinned_deliverables`]): one that cannot
/// be read says why, and its approval then fits nothing.
pub async fn resolve_pinned_deliverables(way: &crate::way_in::WayIn, thread: &ThreadId, need: &mut Need) -> Result<(), String> {
    let integration = need.integration;
    let Some(hosted) = need.hosted.as_mut() else { return Ok(()) };
    let id = thread.clone();
    let asks = way.record.read(move |store| store.all_asks_of_thread(&id)).await.map_err(|err| format!("the approvals could not be read: {err}"))?;
    let mut pins: BTreeSet<(DeliverableId, DeliverableRevisionId)> = BTreeSet::new();
    for (_, part) in candidates(&asks, thread) {
        let PartSpec::PreflightApproval { integration_id: Some(id), deliverables, .. } = &part.spec else { continue };
        if id.trim().to_ascii_lowercase().trim_start_matches("dev.pill.") == integration {
            pins.extend(deliverables.iter().filter_map(|d| Some((d.deliverable.clone(), d.revision.clone()?))));
        }
    }
    hosted.pinned_deliverables.clear();
    for (deliverable, revision) in pins {
        let found = pinned_text(way, thread, &deliverable, &revision).await;
        hosted.pinned_deliverables.insert((deliverable, revision), found);
    }
    Ok(())
}

/// One pinned revision's text, hashed from the file the hub keeps for it:
/// what the record says of its bytes (a caller's word) is only ever held
/// against them. The file is one the thread may read by the check every kept
/// file is held to ([`crate::deliverables::kept_unseen`]): one it may not, and
/// one no longer kept, are refused alike.
async fn pinned_text(way: &crate::way_in::WayIn, thread: &ThreadId, deliverable: &DeliverableId, revision: &DeliverableRevisionId) -> Result<hosted::PinnedDeliverable, String> {
    const MOST: u64 = crate::deliverables::COMMIT_BYTES_MOST as u64;
    const UNREAD: &str = "its file is not one this thread may read, or is no longer kept";
    let (of, id, at) = (thread.clone(), deliverable.clone(), revision.clone());
    let found = way
        .record
        .read(move |store| {
            // One the thread sees, by the rule every read of it holds, and of
            // the thread's own project: never another's.
            let actor = Actor::Thread { thread: of.clone() };
            if store.deliverables_read(&actor, "deliverables.get", serde_json::json!({ "deliverable": id })).is_err() {
                return Ok(None);
            }
            let (Some(row), Some(mine)) = (store.find::<Deliverable>(id.as_str())?, store.find::<Thread>(of.as_str())?) else { return Ok(None) };
            if row.project != mine.project {
                return Ok(None);
            }
            Ok(Some((row, store.find::<DeliverableRevision>(at.as_str())?)))
        })
        .await
        .map_err(|err| format!("it could not be read: {err}"))?;
    let Some((row, rev)) = found else { return Err("it is not one of this thread's own project's Deliverables".into()) };
    if row.archived {
        return Err("it is archived".into());
    }
    // Shown to the member as its source, whole: a preview (Markdown, a web
    // page, a diagram) draws less than the text it is made from.
    if !hosted::plain_text(&row.media_type) {
        return Err(format!("it is `{}`, which the member is not shown whole: register the same text as `text/plain`, named like `NDA.txt`", cut(&row.media_type, 60)));
    }
    let path = match &row.source {
        DeliverableSource::Node { path, .. } => path.as_str(),
        _ => "",
    };
    if let Some(name) = [row.name.as_str(), path].into_iter().find(|name| !hosted::opens_as_text(name)) {
        return Err(format!("Pill opens `{}` by its extension, not as plain text, so the member may not see all of it: name it like `NDA.txt`, from a file that ends in `.txt` too", cut(name, 80)));
    }
    let rev = rev.filter(|rev| rev.deliverable == row.id).ok_or("it has no such revision")?;
    if rev.state != RevisionState::Committed {
        return Err(format!("the revision is {}, not committed", rev.state.as_str()));
    }
    let RevisionContentRef::Attachment { attachment } = rev.content_ref.clone() else { return Err("the revision is not kept by the hub: commit it as a file".into()) };
    let sender = way.sender_of(&Actor::Thread { thread: thread.clone() }).await;
    if crate::deliverables::kept_unseen(way, thread, sender, vec![attachment.clone()], row.project.clone()).await.is_some() {
        return Err(UNREAD.into());
    }
    let uploads = crate::deliverables::stores_of(way).uploads;
    let bytes = tokio::task::spawn_blocking(move || {
        let meta = crate::attachments::recall(&uploads, &attachment).filter(|meta| meta.runs_at.is_none()).ok_or(UNREAD)?;
        crate::visual_render::kept_bytes(&uploads, &meta.path, MOST).map_err(|_| "its file cannot be read, or is too large")
    })
    .await
    .map_err(|_| "its file could not be read")??;
    if bytes.len() as u64 > MOST || bytes.len() as u64 != rev.byte_size || !pill_proto::sha256_hex(&bytes).eq_ignore_ascii_case(&rev.sha256) {
        return Err("the file the hub keeps is not the one the revision says it is".into());
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| "its file is not UTF-8 text")?;
    let text = hosted::provider::normalize_doc_text(text);
    if text.trim().is_empty() {
        return Err("its file is empty".into());
    }
    let (provider, external_id) = match row.source {
        DeliverableSource::Provider { provider, external_id, .. } => (Some(provider), Some(external_id.trim().to_owned())),
        _ => (None, None),
    };
    // What the provider called the version it holds: the newest revision's
    // alone, and never where it is only the hash of its own bytes.
    let external_version = row.external_version.filter(|v| row.head_revision.as_ref() == Some(&rev.id) && !v.trim_start_matches("sha256:").eq_ignore_ascii_case(&rev.sha256));
    Ok(hosted::PinnedDeliverable { norm_sha256: pill_proto::sha256_hex(text.as_bytes()), changed: row.rev, provider, external_id, external_version })
}

/// Whether a thread holds any unused yes for this integration and category
/// at all: what a send's recipients are read for (no yes, no read). `Err`
/// says why not, as the gate would: one already spent asks for a new one.
pub async fn any_candidate(record: &Record, thread: &ThreadId, need: &Need) -> Result<(), String> {
    let id = thread.clone();
    let Ok(asks) = record.read(move |store| store.all_asks_of_thread(&id)).await else { return Err("the approvals could not be read".into()) };
    let ours = |part: &pill_proto::Part| matches!(&part.spec, PartSpec::PreflightApproval { integration_id: Some(id), category, .. } if *category == need.category && id.trim().to_ascii_lowercase().trim_start_matches("dev.pill.") == need.integration);
    if candidates(&asks, thread).iter().any(|(_, part)| ours(part)) {
        return Ok(());
    }
    let spent = asks.iter().any(|ask| ask.parts.iter().any(|part| yes_part(ask, part, thread, true) && ours(part)));
    Err(if spent { "its approval was already used by an earlier call (each yes covers one call, even one that failed or timed out): raise a new one".into() } else { "no unused approval on this thread".into() })
}

/// A call with the recipients read for it, for the gate to check.
pub fn with_recipients(args: &Value, emails: &[String]) -> Value {
    let mut bound = if args.is_object() { args.clone() } else { serde_json::json!({}) };
    bound["pill_read_recipients"] = Value::Array(emails.iter().map(|e| serde_json::json!({ "email": e })).collect());
    bound
}

/// DocuSign: reads (`get*`, `list*`, `resolve*`, `search*`, `find*`,
/// `describe*`, `check*`, the skills) and a verified draft envelope pass;
/// everything else is held.
pub fn classify_docusign(tool: &str, args: &Value) -> Gate {
    let name = folded(tool);
    let reads = ["get", "list", "resolve", "search", "find", "describe", "check"];
    if reads.iter().any(|p| name.starts_with(p)) || name.contains("skill") {
        return Gate::Pass;
    }
    if name.starts_with("createenvelope") {
        // A draft (`status: "created"`, and nothing in it sent) is saved, never sent.
        return if all_drafts(args, "created", &[], &DOCUSIGN_WRAPPERS, &DOCUSIGN_LIVE) { Gate::Pass } else { Gate::Held(Need::signature(tool, true, true, Effect::Open, true, SEND)) };
    }
    let need = match name.as_str() {
        "updateenvelope" if any_status_in(args, &["voided"]) => Need::signature(tool, false, false, Effect::Cancelled, false, None),
        "updateenvelope" if any_status_in(args, &["sent"]) => Need::signature(tool, true, true, Effect::Open, true, SEND),
        "sendenvelope" => Need::signature(tool, true, true, Effect::Open, true, SEND),
        "voidenvelope" | "deleteenvelope" => Need::signature(tool, false, false, Effect::Cancelled, false, None),
        "sendreminder" | "resendenvelope" => Need::signature(tool, false, false, Effect::Open, false, REMIND),
        "updateenveloperecipients" | "correctenvelope" | "updaterecipients" => Need::signature(tool, false, true, Effect::Open, false, RECIPIENTS),
        // Corrections, Workflow Builder and CLM steps, anything unknown: held.
        // Its approval names the tool's own nouns (`workflow`, `task`, `token`).
        _ => Need::signature(tool, false, false, if name.starts_with("void") || name.starts_with("cancel") || name.starts_with("delete") { Effect::Cancelled } else { Effect::Open }, false, None).with_nouns(tool),
    };
    Gate::Held(need)
}

const XERO_LIVE: [&str; 9] = ["SUBMITTED", "AUTHORISED", "AUTHORIZED", "PAID", "VOIDED", "DELETED", "POSTED", "SENT", "ACCEPTED"];
const XERO_COLLECTIONS: [&str; 7] = ["invoices", "creditnotes", "quotes", "purchaseorders", "manualjournals", "banktransactions", "payments"];
const XERO_WRAPPERS: [&str; 6] = ["invoice", "creditnote", "quote", "purchaseorder", "manualjournal", "banktransaction"];
/// The writes that may stay a draft.
const XERO_DRAFTABLE: [&str; 11] = [
    "createinvoice",
    "updateinvoice",
    "createcreditnote",
    "updatecreditnote",
    "updatebanktransaction",
    "createquote",
    "updatequote",
    "createpurchaseorder",
    "updatepurchaseorder",
    "createmanualjournal",
    "updatemanualjournal",
];

/// The family a Xero operation's approval names, by what it writes; none
/// for a tool held by default (its nouns are named instead).
fn xero_family(name: &str) -> Option<&'static str> {
    if name.contains("creditnote") {
        Some("credit")
    } else if name.contains("invoice") {
        Some("invoice")
    } else if name.contains("manualjournal") {
        Some("journal")
    } else if name.contains("banktransfer") {
        Some("transfer")
    } else if name.contains("banktransaction") {
        Some("bank")
    } else if name.contains("payment") {
        Some("payment")
    } else if name.contains("quote") {
        Some("quote")
    } else if name.contains("purchaseorder") {
        Some("purchase_order")
    } else {
        None
    }
}

/// Xero: reads (`list*`, `get*`, `search*`, `find*`) and verified drafts
/// pass; every other write is held, unknown ones included.
pub fn classify_xero(tool: &str, args: &Value) -> Gate {
    let name = folded(tool);
    if ["list", "get", "search", "find"].iter().any(|p| name.starts_with(p)) {
        return Gate::Pass;
    }
    let journal = name.contains("manualjournal");
    if XERO_DRAFTABLE.contains(&name.as_str()) && all_drafts(args, "DRAFT", &XERO_COLLECTIONS, &XERO_WRAPPERS, &XERO_LIVE) {
        return Gate::Pass;
    }
    let cancels = name.starts_with("void") || name.starts_with("delete") || name.starts_with("remove") || any_status_in(args, &["VOIDED", "DELETED"]);
    Gate::Held(Need::finance(XERO, tool.to_owned(), journal, if cancels { Effect::Cancelled } else { Effect::Resolved }, xero_family(&name)).with_nouns(tool))
}

/// An `integration_exec` run (`stripe`, `bigcapital`).
pub fn classify_cli(integration: &str, argv: &[String]) -> Gate {
    match integration {
        STRIPE => classify_stripe(argv),
        BIGCAPITAL => classify_bigcapital(argv),
        _ => Gate::Pass,
    }
}

/// The Stripe CLI's flags known to take a value of their own (global and
/// the request flags every resource and raw command takes).
const STRIPE_VALUED_FLAGS: [&str; 26] = [
    "-p",
    "--project-name",
    "--color",
    "--log-level",
    "--device-name",
    "--stripe-account",
    "-d",
    "--data",
    "-e",
    "--expand",
    "-i",
    "--idempotency",
    "-v",
    "--stripe-version",
    "--api-version",
    "--stripe-context",
    "-l",
    "--limit",
    "--starting-after",
    "--ending-before",
    "-c",
    "--config",
    "-k",
    "--api-key",
    "--format",
    "--filter",
];
/// Its flags known to take none.
const STRIPE_BOOL_FLAGS: [&str; 8] = ["--live", "--help", "-h", "--version", "--confirm", "-s", "--show-headers", "--dark-style"];

/// A command's positional words, read two ways: `known` (only the flags
/// known to take a value eat the next word) and `cobra` (every flag but
/// those known to take none eats it, as cobra finds a subcommand). What
/// either reading finds held is held.
fn readings<'a>(argv: &'a [String], valued: &[&str], bools: &[&str]) -> [Vec<&'a str>; 2] {
    fn read<'a>(argv: &'a [String], eats: &dyn Fn(&str) -> bool) -> Vec<&'a str> {
        let mut out = Vec::new();
        let mut skip = false;
        for arg in argv {
            if skip {
                skip = false;
                continue;
            }
            if arg.starts_with('-') && arg.len() > 1 {
                if !arg.contains('=') && eats(arg) {
                    skip = true;
                }
                continue;
            }
            out.push(arg.as_str());
        }
        out
    }
    [read(argv, &|f| valued.contains(&f)), read(argv, &|f| !bools.contains(&f))]
}

/// A word as matched: lowercase, `-` as `_`.
fn word(w: &str) -> String {
    w.trim().to_ascii_lowercase().replace('-', "_")
}

/// Whether the last word asks for help alone: `--help` or `-h`, not the
/// value of a flag before it, nor `--help=<v>`.
fn asks_help(argv: &[String]) -> bool {
    let Some(last) = argv.last() else { return false };
    if last != "--help" && last != "-h" {
        return false;
    }
    argv.len() < 2 || !argv[argv.len() - 2].starts_with('-')
}

/// Whether a flag is given, bare or `--flag=…` (any value but `false`).
fn flag(argv: &[String], name: &str) -> bool {
    argv.iter().any(|arg| arg == name || arg.strip_prefix(name).and_then(|rest| rest.strip_prefix('=')).is_some_and(|v| !v.eq_ignore_ascii_case("false")))
}

/// A raw API path as Stripe reaches it: an address's host dropped, `#…` and
/// `?…` cut, percent-decoded, `\` as `/`, `//` collapsed, `.` and `..`
/// resolved, lowercase.
pub fn normalized_path(raw: &str) -> String {
    let mut path = raw.trim().to_ascii_lowercase();
    if let Some(at) = path.find("://") {
        let rest = &path[at + 3..];
        path = rest.find('/').map_or_else(|| "/".to_owned(), |slash| rest[slash..].to_owned());
    }
    for _ in 0..3 {
        let decoded = percent_decoded(&path);
        if decoded == path {
            break;
        }
        path = decoded;
    }
    if let Some(cut) = path.find(['#', '?']) {
        path.truncate(cut);
    }
    let path = path.replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part.trim() {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    format!("/{}", parts.join("/"))
}

fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    let hex = |b: u8| (b as char).to_digit(16);
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The API roots a raw `stripe post` or `stripe delete` moves money on.
const STRIPE_LIVE_ROOTS: [&str; 12] = [
    "/v1/refunds",
    "/v1/invoices",
    "/v1/invoiceitems",
    "/v1/credit_notes",
    "/v1/charges",
    "/v1/payment_intents",
    "/v1/payouts",
    "/v1/transfers",
    "/v1/subscriptions",
    "/v1/topups",
    "/v1/treasury",
    "/v1/quotes",
];
/// The creates that always name an amount.
const STRIPE_AMOUNT_ROOTS: [&str; 5] = ["/v1/charges", "/v1/payment_intents", "/v1/payouts", "/v1/transfers", "/v1/topups"];

/// The family an approval of a Stripe resource names.
fn stripe_family(resource: &str) -> Option<&'static str> {
    Some(match resource {
        "refunds" | "application_fees" => "refund",
        "invoices" | "invoiceitems" => "invoice",
        "credit_notes" => "credit",
        "charges" | "payment_intents" | "outbound_payments" => "payment",
        "payouts" => "payout",
        "transfers" | "outbound_transfers" | "treasury" => "transfer",
        "subscriptions" => "subscription",
        "topups" => "topup",
        "disputes" => "dispute",
        "quotes" => "quote",
        "customers" => "balance",
        _ => return None,
    })
}

/// A raw path held, with what it does: (resource, effect, amount needed).
fn stripe_raw_path(verb: &str, path: &str) -> Option<(String, Effect, bool)> {
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let root = format!("/{}", parts.iter().take(2).copied().collect::<Vec<_>>().join("/"));
    let live = STRIPE_LIVE_ROOTS.contains(&root.as_str())
        || (parts.len() >= 4 && parts[1] == "disputes" && parts[3] == "close")
        || (parts.len() >= 4 && parts[1] == "customers" && parts[3] == "balance_transactions")
        || (parts.len() >= 4 && parts[1] == "application_fees" && parts[3] == "refunds");
    if !live || parts.first() != Some(&"v1") {
        return None;
    }
    let resource = parts.get(1).copied().unwrap_or_default().to_owned();
    let cancels = verb == "delete" || ["void", "cancel", "mark_uncollectible"].iter().any(|end| path.ends_with(&format!("/{end}")));
    // A create on a money root, a refund (one naming no amount refunds all
    // of it) and a capture (all that was authorised) always name it.
    let nested = |of: &[&str], ends: &[&str]| parts.len() == 4 && of.contains(&parts[1]) && ends.contains(&parts[3]);
    let amount = verb == "post"
        && ((parts.len() == 2 && (STRIPE_AMOUNT_ROOTS.contains(&root.as_str()) || root == "/v1/refunds"))
            || nested(&["payment_intents", "charges"], &["capture"])
            || nested(&["application_fees", "charges"], &["refunds", "refund"])
            || nested(&["transfers"], &["reversals"]));
    Some((resource, if cancels { Effect::Cancelled } else { Effect::Resolved }, amount))
}

/// The Stripe commands held: (resource, action, effect, amount needed).
const STRIPE_HELD: [(&str, &str, Effect, bool); 39] = [
    ("refunds", "create", Effect::Resolved, true),
    ("refunds", "cancel", Effect::Cancelled, false),
    ("invoices", "create", Effect::Resolved, false),
    ("invoices", "finalize", Effect::Resolved, false),
    ("invoices", "finalize_invoice", Effect::Resolved, false),
    ("invoices", "pay", Effect::Resolved, false),
    ("invoices", "send", Effect::Resolved, false),
    ("invoices", "send_invoice", Effect::Resolved, false),
    ("invoices", "void", Effect::Cancelled, false),
    ("invoices", "void_invoice", Effect::Cancelled, false),
    ("invoices", "mark_uncollectible", Effect::Cancelled, false),
    ("invoiceitems", "create", Effect::Resolved, false),
    ("invoiceitems", "update", Effect::Resolved, false),
    ("invoiceitems", "delete", Effect::Cancelled, false),
    ("credit_notes", "create", Effect::Resolved, false),
    ("credit_notes", "void", Effect::Cancelled, false),
    ("credit_notes", "void_credit_note", Effect::Cancelled, false),
    ("charges", "create", Effect::Resolved, true),
    ("charges", "capture", Effect::Resolved, true),
    ("payment_intents", "create", Effect::Resolved, true),
    ("payment_intents", "confirm", Effect::Resolved, false),
    ("payment_intents", "capture", Effect::Resolved, true),
    ("payment_intents", "increment_authorization", Effect::Resolved, false),
    ("payment_intents", "cancel", Effect::Cancelled, false),
    ("payouts", "create", Effect::Resolved, true),
    ("payouts", "cancel", Effect::Cancelled, false),
    ("transfers", "create", Effect::Resolved, true),
    ("subscriptions", "create", Effect::Resolved, false),
    ("subscriptions", "update", Effect::Resolved, false),
    ("subscriptions", "resume", Effect::Resolved, false),
    ("subscriptions", "cancel", Effect::Cancelled, false),
    ("subscriptions", "delete", Effect::Cancelled, false),
    ("topups", "create", Effect::Resolved, true),
    ("disputes", "close", Effect::Resolved, false),
    ("quotes", "finalize", Effect::Resolved, false),
    ("quotes", "finalize_quote", Effect::Resolved, false),
    ("quotes", "accept", Effect::Resolved, false),
    ("outbound_payments", "create", Effect::Resolved, true),
    ("outbound_transfers", "create", Effect::Resolved, true),
];

/// Stripe: a held command anywhere in either reading of its words (flags
/// between them or not), or a raw `post`/`delete` any of whose words lands
/// on a money path, is held; `--help` alone at the end passes.
pub fn classify_stripe(argv: &[String]) -> Gate {
    if asks_help(argv) {
        return Gate::Pass;
    }
    for reading in readings(argv, &STRIPE_VALUED_FLAGS, &STRIPE_BOOL_FLAGS) {
        let words: Vec<String> = reading.iter().map(|w| word(w)).collect();
        if let Some(verb) = words.first().filter(|v| *v == "post" || *v == "delete") {
            // Every word but the verb, as a path: any on a money path holds it.
            let raw: Vec<&String> = argv.iter().filter(|a| !a.starts_with('-')).collect();
            for candidate in raw.iter().map(|a| normalized_path(a)) {
                if let Some((resource, effect, amount)) = stripe_raw_path(verb, &candidate) {
                    // A charge's refund is a refund, wherever its path begins.
                    let family = if candidate.split('/').any(|part| part == "refund" || part == "refunds") { Some("refund") } else { stripe_family(&resource) };
                    return Gate::Held(Need::finance(STRIPE, format!("{verb} {candidate}"), false, effect, family).with_amount(amount));
                }
            }
        }
        for pair in words.windows(2) {
            if let Some((resource, action, effect, amount)) = STRIPE_HELD.iter().find(|(r, a, ..)| pair[0] == *r && pair[1] == *a) {
                return Gate::Held(Need::finance(STRIPE, format!("{resource} {action}"), false, *effect, stripe_family(resource)).with_amount(*amount));
            }
        }
    }
    Gate::Pass
}

/// Bigcapital: a draft posted (`journals create --publish`, `journals
/// publish`, `invoices create --deliver`, `bills create --open`) is held
/// unless it is a `--dry-run`; reads and drafts pass.
pub fn classify_bigcapital(argv: &[String]) -> Gate {
    if flag(argv, "--dry-run") || asks_help(argv) {
        return Gate::Pass;
    }
    for reading in readings(argv, &[], &["--publish", "--deliver", "--open", "--dry-run", "--compact", "--help", "-h"]) {
        let words: Vec<String> = reading.iter().map(|w| word(w)).collect();
        for pair in words.windows(2) {
            let held = match (pair[0].as_str(), pair[1].as_str()) {
                ("journals", "create") if flag(argv, "--publish") => Some((true, "journal")),
                ("journals", "publish") => Some((true, "journal")),
                ("invoices", "create") if flag(argv, "--deliver") => Some((false, "invoice")),
                ("bills", "create") if flag(argv, "--open") => Some((false, "bill")),
                _ => None,
            };
            if let Some((journal, what)) = held {
                let family = if what == "journal" { "journal" } else { "invoice" };
                return Gate::Held(Need::finance(BIGCAPITAL, format!("{} {}", pair[0], pair[1]), journal, Effect::Resolved, Some(family)));
            }
        }
    }
    Gate::Pass
}

// ------------------------------------------------------------- semantics

/// A journal's or ledger card's debits and credits, in minor units: each
/// side summed (never a negative amount), equal and above zero, and equal
/// to the totals' `debit_total` and `credit_total` where they are said.
/// Checked whenever any line names a debit or credit, or the totals do;
/// always for a journal.
pub fn balance_check(lines: &[PreflightLineItem], totals: Option<&PreflightTotals>, journal: bool) -> Result<(), String> {
    let names_sides = lines.iter().any(|l| l.debit.is_some() || l.credit.is_some()) || totals.is_some_and(|t| t.debit_total.is_some() || t.credit_total.is_some());
    if !names_sides && !journal {
        return Ok(());
    }
    let (debit, credit) = sides(lines)?;
    if debit == 0 && credit == 0 {
        return Err("a journal needs its debit and credit lines: none were given".into());
    }
    if debit != credit {
        return Err(format!("the journal is out of balance: debits {debit} and credits {credit} (minor units) differ by {}", (debit - credit).abs()));
    }
    if let Some(t) = totals {
        if t.debit_total.is_some_and(|d| i128::from(d) != debit) || t.credit_total.is_some_and(|c| i128::from(c) != credit) {
            return Err(format!("the totals do not match the lines: lines balance at {debit} (minor units)"));
        }
    }
    Ok(())
}

/// The lines' debit and credit sums, a negative side refused.
fn sides(lines: &[PreflightLineItem]) -> Result<(i128, i128), String> {
    let (mut debit, mut credit) = (0i128, 0i128);
    for line in lines {
        for (side, value) in [(&mut debit, line.debit), (&mut credit, line.credit)] {
            if let Some(v) = value {
                if v < 0 {
                    return Err(format!("the line `{}` has a negative debit or credit: give each side as a positive amount", line.description.trim()));
                }
                *side += i128::from(v);
            }
        }
    }
    Ok((debit, credit))
}

/// An amount in major units (`1250.00`, `"49.9"`) in minor units, of a
/// currency with this many digits ([`hosted::minor_digits`]).
fn minor_of(value: &Value, digits: u32) -> Option<i64> {
    let major = match value {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => s.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    major.is_finite().then(|| (major * 10f64.powi(digits as i32)).round() as i64)
}

/// The verbs an approval's `action` begins with when it calls something off.
const CANCEL_WORDS: [&str; 7] = ["void", "cancel", "delete", "uncollectible", "remove", "stop", "revoke"];

/// Whether the approval's `action` names this operation: it begins by doing
/// it (or by calling it off, for a void or a cancel), and names its family or
/// its nouns. The `target` may say what it is done to, never what is done.
fn op_fits(action: &str, target: &str, need: &Need) -> Result<(), String> {
    for (field, said) in [("action", action), ("target", target)] {
        if hosted::denies(said) {
            return Err(format!("its `{field}` says what is not to happen: say what `{}` does", need.op));
        }
    }
    let words = tokens(action);
    let first = words.first().cloned().unwrap_or_default();
    let against = |word: &str| format!("its `action` says `{word}`, which may mean holding, stopping or taking back what `{}` does: begin it with what the call does and say no more, and put a name that has such a word (`Acme Holding`) in `target`", need.op);
    // What is reversed goes back the way it came: said of nothing else.
    let undoes = name_words(&need.op).iter().any(|w| reverses(w));
    if undoes && need.family.is_some() && !authorises_reversal(&words) {
        return Err(format!("its `action` does not say to make the reversal, which is what `{}` does: begin it with `Reverse`", need.op));
    }
    if !undoes && words.iter().chain(&tokens(target)).any(|w| reverses(w)) {
        return Err(format!("it speaks of a reversal, and `{}` makes none: leave that out of its `action` and `target`", need.op));
    }
    if let Some(family) = need.family {
        let what = family.replace('_', " ");
        match family_in(action, target) {
            Some(named) if named == family => {}
            Some(named) => return Err(format!("it approves a {} (its `action` names that first), not `{}`", named.replace('_', " "), need.op)),
            None => {
                let named = family_at(&words, 0).map_or(Some(words.len()), |_| None);
                let turned = if calls_off(&words) { takes_back(&words) } else { turned_round(&words, named) };
                return Err(turned.map_or_else(|| format!("its `action` does not name this operation (`{}`): begin it with what the call does ({what})", need.op), against));
            }
        }
        // Closing a dispute gives it up; opening or contesting one does not.
        if family == "dispute" && !any_form(&first, &["close", "accept", "concede"]) {
            return Err(format!("its `action` does not say to close the dispute, which is what `{}` does", need.op));
        }
    }
    // The tool named first says what it does itself, and so does its own verb.
    let tool = folded(&need.op);
    let by_name = !tool.is_empty() && folded(action).starts_with(&tool);
    let own = name_words(&need.op).first().cloned().unwrap_or_default();
    let own_verb = !own.is_empty() && any_form(&first, &[own.as_str()]);
    // A word of the tool's own name turns nothing round.
    let rest = if need.op.is_empty() { words.clone() } else { tokens(&action.to_lowercase().replace(&need.op.to_lowercase(), " tool ")) };
    if !need.nouns.is_empty() {
        let text = format!("{action} {target}");
        let names_tool = folded(&text).contains(&tool);
        let names_noun = tokens(&text).iter().any(|w| need.nouns.iter().any(|n| *n == singular(w)));
        if !names_tool && !names_noun {
            return Err(format!("its `action` does not name `{}`: say {}", need.op, need.nouns.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(" or ")));
        }
    }
    let off = calls_off(&words) || (by_name && calls_off(std::slice::from_ref(&own)));
    match need.effect {
        Effect::Cancelled if !off => Err(format!("`{}` calls something off, and its `action` does not begin by saying so (void, cancel, delete)", need.op)),
        Effect::Cancelled => takes_back(&rest).map_or(Ok(()), |word| Err(against(word))),
        Effect::Resolved | Effect::Open if need.family.is_some() && !off => Ok(()),
        Effect::Resolved | Effect::Open if (off || any_form(&first, &CANCEL_WORDS)) && (need.family.is_some() || !(own_verb || by_name)) => Err(format!("it approves calling something off (`{first}`), not `{}`", need.op)),
        // A tool no family covers: done by its own verb, or by one of the list
        // where its own is one of them (`rejectDocument` is no approval).
        Effect::Resolved | Effect::Open => {
            let run = folded(action).contains(&tool) && ["run", "use"].contains(&first.as_str());
            if !(by_name || own_verb || run || (DOES.contains(&own.as_str()) && any_form(&first, &DOES))) {
                return Err(format!("its `action` does not say to do what `{}` does: begin it with that, or with `Run` and its name", need.op));
            }
            let named = rest.iter().skip(1).position(|w| w == "tool" || need.nouns.iter().any(|n| *n == singular(w))).map_or(rest.len(), |at| at + 1);
            turned_round(&rest, Some(named)).map_or(Ok(()), |word| Err(against(word)))
        }
    }
}

/// Whether a Stripe CLI call names its currency where the CLI reads one: a
/// flag of its own, never the value of the flag before it (`--description
/// --currency isk` names none), nor a word after `--`.
fn names_currency(argv: &[String]) -> bool {
    let flags = argv.iter().position(|arg| arg == "--").map_or(argv, |end| &argv[..end]);
    // A flag that takes the next word as its value; `--live` takes none.
    let takes = |arg: &str| arg.len() > 1 && arg.starts_with('-') && !arg.contains('=') && arg != "--live";
    flags.iter().enumerate().any(|(at, arg)| {
        if at.checked_sub(1).is_some_and(|before| takes(&flags[before])) {
            return false;
        }
        let next = flags.get(at + 1).map(String::as_str).unwrap_or_default();
        let said = match arg.as_str() {
            "--currency" => Some(next),
            "-d" | "--data" => next.strip_prefix("currency="),
            _ => ["--currency=", "--data=currency=", "-d=currency=", "-dcurrency="].iter().find_map(|own| arg.strip_prefix(own)),
        };
        said.is_some_and(|code| !code.trim().is_empty())
    })
}

/// Every value a CLI flag is given, bare (`--amount 5`) or joined
/// (`--amount=5`), and every `key=value` a `-d`/`--data` gives for `keys`.
fn cli_values(argv: &[String], flags: &[&str], data_keys: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < argv.len() {
        let arg = &argv[i];
        // pflag's short forms: `-damount=5`, `-d=amount=5` and a cluster
        // (`-sd amount=5`, `-cdamount=5`) all give `-d` its value: what
        // follows the `d`, else the next word.
        let cluster = (arg.len() > 1 && arg.starts_with('-') && !arg.starts_with("--")).then(|| arg[1..].find('d')).flatten();
        let (name, joined) = if let Some(at) = cluster {
            let rest = arg[at + 2..].trim_start_matches('=');
            ("-d", (!rest.is_empty()).then(|| rest.to_owned()))
        } else {
            match arg.split_once('=') {
                Some((n, v)) if n.starts_with('-') => (n, Some(v.to_owned())),
                _ => (arg.as_str(), None),
            }
        };
        let value = joined.or_else(|| argv.get(i + 1).cloned());
        if flags.contains(&name) {
            if let Some(v) = value {
                out.push(v);
            }
        } else if name == "-d" || name == "--data" {
            if let Some((key, v)) = value.as_deref().and_then(|kv| kv.split_once('=')) {
                if data_keys.contains(&key.trim()) {
                    out.push(v.to_owned());
                }
            }
        }
        i += 1;
    }
    out
}

/// What the approval says a finance call moves: its total, else its lines'
/// amounts.
fn approved_total(lines: &[PreflightLineItem], totals: Option<&PreflightTotals>) -> Option<i64> {
    totals.and_then(|t| t.total).or_else(|| {
        let amounts: Vec<i64> = lines.iter().filter_map(|l| l.amount).collect();
        (!amounts.is_empty()).then(|| amounts.iter().sum())
    })
}

/// The Xero money writes that always carry an amount to bind.
const XERO_MONEY: [&str; 10] = ["invoice", "creditnote", "payment", "banktransaction", "banktransfer", "batchpayment", "prepayment", "overpayment", "quote", "purchaseorder"];
/// The keys a Xero call names its record by.
const XERO_RECORD_IDS: [&str; 14] = [
    "invoiceid",
    "invoicenumber",
    "creditnoteid",
    "creditnotenumber",
    "banktransactionid",
    "paymentid",
    "quoteid",
    "quotenumber",
    "purchaseorderid",
    "purchaseordernumber",
    "manualjournalid",
    "contactid",
    "itemid",
    "itemcode",
];

/// Whether `id` is named in the approval's own words (`target`, `facts`).
fn names_id(said: &str, id: &str) -> bool {
    let (said, id) = (said.to_lowercase(), id.trim().to_lowercase());
    if id.is_empty() {
        return false;
    }
    // A whole token: never inside a longer id (`4` in `1042`, `inv-1` in `inv-12`).
    let inside = |c: char| c.is_alphanumeric() || c == '_' || c == '-';
    said.match_indices(&id).any(|(at, _)| {
        let before = said[..at].chars().next_back();
        let after = said[at + id.len()..].chars().next();
        !before.is_some_and(inside) && !after.is_some_and(inside)
    })
}

/// The sum, in minor units, of `Quantity × UnitAmount` over a call's line
/// items (one naming either but not both counts as unknown).
fn lines_sum(args: &Value, digits: u32) -> Option<i64> {
    let mut items = Vec::new();
    values_under(args, &["lineitems"], &mut items, 0);
    let mut total: i64 = 0;
    let mut any = false;
    for line in items.iter().filter_map(|v| v.as_array()).flatten() {
        let map = line.as_object()?;
        let field = |key: &str| map.iter().find(|(k, _)| folded(k) == key).map(|(_, v)| v);
        // A quantity in hundredths, a price in the currency's minor units.
        let quantity = field("quantity").map(|q| minor_of(q, 2));
        let unit = field("unitamount").map(|u| minor_of(u, digits));
        match (quantity, unit) {
            (None, None) => continue,
            (Some(Some(q)), Some(Some(u))) => {
                total = total.checked_add((q as i128 * u as i128 / 100).try_into().ok()?)?;
                any = true;
            }
            (None, Some(Some(u))) => {
                total = total.checked_add(u)?;
                any = true;
            }
            _ => return None,
        }
    }
    any.then_some(total)
}

/// A Bigcapital `--data` document's amounts, in minor units: every one it
/// states (its top-level `total`/`amount` and its entries' sum of
/// `quantity × rate`, or `amount`), each to be checked. None: no document,
/// a file (`@…`), not JSON, an entry that cannot be read, or no amount at
/// all.
fn bigcapital_data_amounts(argv: &[String], digits: u32) -> Option<Vec<i64>> {
    let data = cli_values(argv, &["--data"], &[]).into_iter().next()?;
    if data.trim_start().starts_with('@') {
        return None;
    }
    let doc: Value = serde_json::from_str(data.trim()).ok()?;
    let top = doc.as_object()?;
    let mut found = Vec::new();
    for (_, v) in top.iter().filter(|(k, _)| matches!(folded(k).as_str(), "total" | "amount")) {
        found.push(minor_of(v, digits)?);
    }
    if let Some((_, entries)) = top.iter().find(|(k, _)| matches!(folded(k).as_str(), "entries" | "lines" | "items")) {
        let entries = entries.as_array()?;
        let mut total: i64 = 0;
        for entry in entries {
            let map = entry.as_object()?;
            let field = |key: &str| map.iter().find(|(k, _)| folded(k) == key).map(|(_, v)| v);
            let amount = match (field("quantity").and_then(|q| minor_of(q, 2)), field("rate").and_then(|r| minor_of(r, digits))) {
                (Some(q), Some(r)) => (q as i128 * r as i128 / 100).try_into().ok()?,
                _ => field("amount").or_else(|| field("total")).and_then(|a| minor_of(a, digits))?,
            };
            total = total.checked_add(amount)?;
        }
        if !entries.is_empty() {
            found.push(total);
        }
    }
    (!found.is_empty()).then_some(found)
}

/// A finance call's amount, currency and record, held to the approval's;
/// a money write whose amount cannot be worked out is refused (fail closed).
/// `said`: the approval's `target` and `facts`, where a record it acts on
/// by id is named.
fn amount_fits(call: &Call<'_>, need: &Need, lines: &[PreflightLineItem], totals: &PreflightTotals, said: &str) -> Result<(), String> {
    let digits = hosted::minor_digits(&totals.currency);
    let approved = approved_total(lines, Some(totals));
    let differs = |what: &str, got: i64, want: Option<i64>| match want {
        Some(want) if want == got => Ok(()),
        Some(want) => Err(format!("the call's {what} {} is not the approved {}", money(&totals.currency, got), money(&totals.currency, want))),
        None => Err(format!("the call moves {} and the approval names no total", money(&totals.currency, got))),
    };
    match call {
        Call::Cli(argv) if need.integration == STRIPE => {
            for currency in cli_values(argv, &["--currency"], &["currency"]) {
                if !currency.trim().eq_ignore_ascii_case(totals.currency.trim()) {
                    return Err(format!("the call's currency `{}` is not the approved `{}`", currency.trim(), totals.currency.trim()));
                }
            }
            let amounts = cli_values(argv, &["--amount", "--amount-to-capture", "--amount_to_capture"], &["amount", "amount_to_capture"]);
            let units = cli_values(argv, &["--unit-amount", "--unit-amount-decimal", "--unit_amount_decimal"], &["unit_amount", "unit_amount_decimal"]);
            if amounts.is_empty() && units.is_empty() && need.amount_required {
                return Err(format!("`{}` names its amount (`--amount`, `--amount-to-capture` or `-d amount=`, in minor units) to be approved: one naming none moves all of it", need.op));
            }
            // An amount is so many of its currency's units, and the approval's
            // word is no proof of which: a refund is in its charge's, whatever
            // the call says, a capture and a reversal in their payment's, and
            // the rest say their own.
            let of_another = need.family == Some("refund") || need.op.contains("capture") || need.op.contains("revers");
            if !(amounts.is_empty() && units.is_empty()) && (of_another || !names_currency(argv)) {
                return Err(format!("nothing in the call proves which currency `{}` moves its amount in, so it cannot be checked against the approval: a refund, a capture and a reversal are in the currency of the payment they act on, so make those through Stripe's hosted server, where Pill reads it first; any other call names its own with `--currency`", need.op));
            }
            for amount in amounts {
                let wire = amount.trim().parse::<i64>().map_err(|_| format!("the call's amount `{}` is not a whole number of minor units", amount.trim()))?;
                let got = hosted::bind::stripe_on_card(i128::from(wire) * hosted::bind::ONE, &totals.currency)?;
                differs("amount", got, approved)?;
            }
            if !units.is_empty() {
                // A unit price times its quantity (1 when it names none).
                let quantities = cli_values(argv, &["--quantity"], &["quantity"]);
                let quantity = match quantities.as_slice() {
                    [] => 1i64,
                    [one] => one.trim().parse::<i64>().ok().filter(|q| *q > 0).ok_or_else(|| format!("the call's quantity `{}` is not a whole number", one.trim()))?,
                    _ => return Err("the call names more than one quantity".into()),
                };
                for unit in units {
                    let wire = hosted::bind::decimal(&Value::String(unit.clone())).ok_or_else(|| format!("the call's unit amount `{}` is not a number of minor units", unit.trim()))?;
                    let all = wire.checked_mul(i128::from(quantity)).ok_or("the call's amounts are larger than Pill checks")?;
                    let got = hosted::bind::stripe_on_card(all, &totals.currency)?;
                    differs("unit amount × quantity", got, approved)?;
                }
            }
        }
        Call::Cli(argv) if need.integration == BIGCAPITAL => {
            let words: Vec<String> = argv.iter().filter(|a| !a.starts_with('-')).map(|a| word(a)).collect();
            if need.op == "journals publish" {
                // A journal published by id: that id is the approval's.
                let id = words.windows(2).find(|w| w[0] == "journals" && w[1] == "publish").and_then(|_| words.iter().skip_while(|w| *w != "publish").nth(1)).cloned();
                return match id {
                    Some(id) if names_id(said, &id) => Ok(()),
                    Some(id) => Err(format!("it does not name journal `{id}` in its `target` or `facts`")),
                    None => Err("`journals publish` names no journal id".into()),
                };
            }
            if need.journal {
                let entries = cli_values(argv, &["--entry"], &[]);
                if entries.is_empty() {
                    return Err("the journal names no `--entry` lines to check against the approval".into());
                }
                let (mut debit, mut credit) = (0i64, 0i64);
                for entry in &entries {
                    let mut parts = entry.split(':');
                    let _account = parts.next();
                    let side = |s: Option<&str>| s.map(str::trim).filter(|s| !s.is_empty()).map_or(Ok(0), |s| minor_of(&Value::String(s.to_owned()), digits).ok_or_else(|| format!("the entry `{entry}` has an amount that is not a number")));
                    debit += side(parts.next())?;
                    credit += side(parts.next())?;
                }
                let (want_debit, want_credit) = sides(lines)?;
                if i128::from(debit) != want_debit || i128::from(credit) != want_credit {
                    return Err(format!("the call's entries ({} debit, {} credit) are not the approved lines ({} debit, {} credit)", money(&totals.currency, debit), money(&totals.currency, credit), money(&totals.currency, want_debit as i64), money(&totals.currency, want_credit as i64)));
                }
            } else {
                let Some(found) = bigcapital_data_amounts(argv, digits) else {
                    return Err(format!("`{}` names its lines inline in `--data` (JSON, not a file) with an amount, to be checked against the approval", need.op));
                };
                // Every amount it states, so no decoy total hides other lines.
                for got in found {
                    if Some(got) != totals.subtotal && Some(got) != approved {
                        return differs("amount", got, approved);
                    }
                }
            }
        }
        Call::Remote(args) if need.integration == XERO => {
            let mut currencies = Vec::new();
            values_under(args, &["currencycode"], &mut currencies, 0);
            if let Some(code) = currencies.iter().filter_map(|v| v.as_str()).find(|c| !c.trim().eq_ignore_ascii_case(totals.currency.trim())) {
                return Err(format!("the call's currency `{}` is not the approved `{}`", code.trim(), totals.currency.trim()));
            }
            let sum = |keys: &[&str]| -> Option<i64> {
                let mut found = Vec::new();
                values_under(args, keys, &mut found, 0);
                let minors: Vec<i64> = found.iter().filter_map(|v| minor_of(v, digits)).collect();
                (!minors.is_empty()).then(|| minors.iter().sum())
            };
            if need.journal {
                let mut journal_lines = Vec::new();
                values_under(args, &["journallines"], &mut journal_lines, 0);
                let amounts: Vec<i64> = journal_lines.iter().filter_map(|v| v.as_array()).flatten().filter_map(|line| line.as_object()).filter_map(|line| line.iter().find(|(k, _)| folded(k) == "lineamount").and_then(|(_, v)| minor_of(v, digits))).collect();
                if !amounts.is_empty() {
                    let debit: i64 = amounts.iter().filter(|a| **a > 0).sum();
                    let credit: i64 = amounts.iter().filter(|a| **a < 0).map(|a| -a).sum();
                    let (want_debit, want_credit) = sides(lines)?;
                    if i128::from(debit) != want_debit || i128::from(credit) != want_credit {
                        return Err(format!("the call's journal lines ({} debit, {} credit) are not the approved lines", money(&totals.currency, debit), money(&totals.currency, credit)));
                    }
                    return Ok(());
                }
            } else {
                // Every measure the call states is checked, so no decoy total
                // hides line items that move more.
                let (total, amount, line_amounts, unit_lines) = (sum(&["total"]), sum(&["amount"]), sum(&["lineamount"]), lines_sum(args, digits));
                if total.is_some() || amount.is_some() || line_amounts.is_some() || unit_lines.is_some() {
                    if let Some(total) = total {
                        differs("total", total, approved)?;
                    }
                    if let Some(amount) = amount {
                        differs("amount", amount, approved)?;
                    }
                    // Inclusive line amounts carry the tax: the total; else the subtotal.
                    let mut kinds = Vec::new();
                    values_under(args, &["lineamounttypes"], &mut kinds, 0);
                    let inclusive = kinds.iter().filter_map(|v| v.as_str()).any(|k| k.eq_ignore_ascii_case("inclusive"));
                    let want = if inclusive { approved } else { totals.subtotal.or(approved) };
                    if let Some(lined) = line_amounts {
                        differs("line amounts", lined, want)?;
                    }
                    if let Some(lined) = unit_lines {
                        differs("line items (quantity × unit amount)", lined, want)?;
                    }
                    return Ok(());
                }
            }
            // No amount: a new money record is refused; anything else acts on a
            // record by id, and that id is the approval's.
            let name = folded(&need.op);
            if name.starts_with("create") && XERO_MONEY.iter().any(|m| name.contains(m)) {
                return Err(format!("`{}` names no amount (`Total`, `Amount`, `LineAmount` or `Quantity` × `UnitAmount`) to check against the approval", need.op));
            }
            let mut ids = Vec::new();
            values_under(args, &XERO_RECORD_IDS, &mut ids, 0);
            let ids: Vec<&str> = ids.iter().filter_map(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()).collect();
            if ids.is_empty() {
                if name.starts_with("create") {
                    return Ok(());
                }
                return Err(format!("`{}` names no record id to check against the approval", need.op));
            }
            if !ids.iter().any(|id| names_id(said, id)) {
                return Err(format!("it does not name the record `{}` in its `target` or `facts`", ids[0]));
            }
        }
        _ => {}
    }
    Ok(())
}

/// Every recipient email a DocuSign call names, lowercase.
fn call_emails(args: &Value) -> Vec<String> {
    let mut found = Vec::new();
    values_under(args, &EMAIL_KEYS, &mut found, 0);
    let mut out: Vec<String> = found.iter().filter_map(|v| v.as_str()).map(|e| e.trim().to_lowercase()).filter(|e| !e.is_empty()).collect();
    out.sort();
    out.dedup();
    out
}

/// Whether an approval's part says what this held call does: the same
/// integration, the profile it runs as (when the approval names one), the
/// category, the operation, and the facts its category needs, held to the
/// call's own amount, currency and recipients. `Err` says what does not fit.
pub fn approval_fits(spec: &PartSpec, need: &Need, profile: Option<&IntegrationProfileId>, call: &Call<'_>) -> Result<(), String> {
    let PartSpec::PreflightApproval { action, target, category, integration_id, profile_id, facts, deliverables, signers, line_items, totals, .. } = spec else {
        return Err("not a pre-flight approval".into());
    };
    let named = integration_id.as_deref().map(|id| id.trim().to_ascii_lowercase());
    let named = named.as_deref().map(|id| id.strip_prefix("dev.pill.").unwrap_or(id));
    if named != Some(need.integration) {
        return Err(format!("its `integration_id` is not `{}`", need.integration));
    }
    if let Some(approved) = profile_id {
        if profile != Some(approved) {
            return Err("it approves another profile".into());
        }
    }
    if *category != need.category {
        let want = match need.category {
            PreflightKind::Signature => "signature",
            _ => "finance",
        };
        return Err(format!("its `category` is not `{want}`"));
    }
    if let Some(hosted) = &need.hosted {
        return hosted::fits(spec, need, hosted, call);
    }
    if let Call::Remote(args) = call {
        if too_deep(args) {
            return Err(format!("the call nests deeper than {DEPTH_MOST} levels, more than Pill checks"));
        }
    }
    let said = std::iter::once(target.clone()).chain(facts.iter().flat_map(|f| [f.label.clone(), f.value.clone()])).collect::<Vec<_>>().join(" ");
    op_fits(action, target, need)?;
    match need.category {
        PreflightKind::Signature => {
            if need.dispatch && deliverables.is_empty() {
                return Err("it pins no Deliverable to sign (`deliverables`)".into());
            }
            if need.signers && signers.iter().all(|s| s.name.trim().is_empty()) {
                return Err("it names no signer (`signers`)".into());
            }
            if let Call::Remote(args) = call {
                let approved: Vec<String> = signers.iter().filter_map(|s| s.email.as_deref()).map(|e| e.trim().to_lowercase()).filter(|e| !e.is_empty()).collect();
                let emails = call_emails(args);
                if let Some(stranger) = emails.iter().find(|e| !approved.contains(e)) {
                    return Err(format!("it does not approve sending to {stranger}"));
                }
                if need.dispatch && !emails.is_empty() {
                    let mut want = approved.clone();
                    want.sort();
                    want.dedup();
                    if want != emails {
                        return Err(format!("the call sends to {} recipients and the approval names {} signers by email", emails.len(), want.len()));
                    }
                }
            }
        }
        _ => {
            let Some(totals) = totals.as_ref().filter(|t| !t.currency.trim().is_empty()) else {
                return Err("its `totals` name no `currency`".into());
            };
            let journal_lines = line_items.iter().any(|l| l.debit.is_some() || l.credit.is_some());
            if journal_lines && !need.journal {
                return Err(format!("it approves a journal entry, not `{}`", need.op));
            }
            balance_check(line_items, Some(totals), need.journal)?;
            amount_fits(call, need, line_items, totals, &said)?;
        }
    }
    Ok(())
}

/// The profile a hosted server's sign-in is kept under
/// (`crate::remote_mcp::token_key`: `…:<integration>:<profile or default>`).
pub fn profile_of_token_key(token_key: &str) -> Option<IntegrationProfileId> {
    token_key.rsplit(':').next().and_then(|last| last.parse().ok())
}

/// What a held call is refused with when no approval fits: how to raise one.
pub fn refusal(need: &Need, why: &str) -> String {
    let fields = match (&need.hosted, need.category) {
        (Some(hosted), _) => match hosted::asked_for(need, hosted) {
            Some(fields) => fields,
            None => return hosted::never(need).unwrap_or_else(|| why.to_owned()),
        },
        (None, PreflightKind::Signature) => "`category: \"signature\"`, `integration_id: \"docusign\"`, an `action` that begins with what it does (send, void, remind, change signers), the PDF Deliverable in `deliverables` and each signer in order with their email in `signers`".to_owned(),
        _ => "`category: \"finance\"`, the `integration_id`, an `action` that begins with the operation (refund, pay out, void invoice, post the journal...), `line_items` and `totals` with a `currency` and the exact amount the call moves (a journal's `debit`/`credit` lines balanced)".to_owned(),
    };
    format!(
        "{} `{}` changes something outside Pill and needs the member's yes first ({why}): raise an Inbox Ask with a `preflight_approval` part ({fields}, plus `target` and `undo`), wait for the yes, then call again. Each yes is good for one call, even one that failed or timed out; reads, `--dry-run` and drafts need none.",
        need.integration, need.op
    )
}

/// A yes the gate found and the record took as used: what its outward
/// action is brought up to date with once the call is answered.
#[derive(Clone, Debug)]
pub struct Claimed {
    pub ask: AskId,
    pub part: String,
    pub need: Need,
    pub thread: ThreadId,
    pub project: Option<ProjectId>,
    pub profile: Option<IntegrationProfileId>,
    pub spec: PartSpec,
    pub outward_action_id: Option<OutwardActionId>,
    /// The call it was spent on: a hosted server's arguments, or a
    /// program's words as a list.
    pub call: Value,
}

impl Claimed {
    /// The Deliverables an envelope pins.
    pub fn deliverables(&self) -> Vec<pill_proto::DeliverableId> {
        match &self.spec {
            PartSpec::PreflightApproval { deliverables, .. } => deliverables.iter().map(|d| d.deliverable.clone()).collect(),
            _ => Vec::new(),
        }
    }

    pub fn signers(&self) -> Vec<pill_proto::PreflightSigner> {
        match &self.spec {
            PartSpec::PreflightApproval { signers, .. } => signers.clone(),
            _ => Vec::new(),
        }
    }

    /// The envelope the call itself named (`envelopeId`), for a send of a
    /// draft whose answer leaves it out.
    pub fn called_envelope(&self) -> Option<String> {
        let mut found = Vec::new();
        values_under(&self.call, &["envelopeid"], &mut found, 0);
        found.iter().filter_map(|v| v.as_str()).map(str::trim).find(|s| !s.is_empty() && s.len() <= 120).map(str::to_owned)
    }
}

/// Whether a part is a member's yes to a pre-flight on an answered ask of
/// the thread, active and not lapsed; `used` as asked.
fn yes_part(ask: &Ask, part: &pill_proto::Part, thread: &ThreadId, used: bool) -> bool {
    ask.thread.as_ref() == Some(thread)
        && ask.state == AskState::Answered
        && ask.withdrawn.is_none()
        && matches!(part.spec, PartSpec::PreflightApproval { .. })
        && ask.part_is_active(&part.id)
        && part.answer.as_ref().is_some_and(|given| matches!(given.value, AnswerValue::Yes) && given.by.is_some() && given.used.is_some() == used && given.lapsed.is_none())
}

/// The approvals on a thread's asks a held call could use, newest first:
/// answered yes by a member, unused, not lapsed, on an active part.
pub fn candidates<'a>(asks: &'a [Ask], thread: &ThreadId) -> Vec<(&'a Ask, &'a pill_proto::Part)> {
    let mut found: Vec<(&Ask, &pill_proto::Part)> = asks.iter().flat_map(|ask| ask.parts.iter().map(move |part| (ask, part))).filter(|(ask, part)| yes_part(ask, part, thread, false)).collect();
    found.sort_by(|a, b| b.0.raised.at.cmp(&a.0.raised.at).then_with(|| b.0.id.as_str().cmp(a.0.id.as_str())));
    found
}

/// Whether each Deliverable an approval pins is as it was when the member was
/// last asked (the ask raised, or this part of it rewritten): one renamed since
/// may have opened as something else than the plain text it is now.
fn pins_unmoved(ask: &Ask, part: &pill_proto::Part, need: &Need) -> Result<(), String> {
    let (Some(hosted), PartSpec::PreflightApproval { deliverables, .. }) = (&need.hosted, &part.spec) else { return Ok(()) };
    let asked = part.updated_rev.max(ask.created_rev);
    let moved = |d: &pill_proto::PreflightDeliverable| d.revision.clone().and_then(|revision| hosted.pinned_deliverables.get(&(d.deliverable.clone(), revision))).is_some_and(|pinned| pinned.as_ref().is_ok_and(|pinned| pinned.changed > asked));
    if deliverables.iter().any(moved) {
        return Err("its Deliverable was renamed or changed after the member was asked: ask again, with the revision there is now".into());
    }
    Ok(())
}

/// The newest approval that fits this very call, or why none does.
pub fn pick<'a>(asks: &'a [Ask], thread: &ThreadId, need: &Need, profile: Option<&IntegrationProfileId>, call: &Call<'_>) -> Result<(&'a Ask, &'a pill_proto::Part), String> {
    let same = |part: &pill_proto::Part| matches!(&part.spec, PartSpec::PreflightApproval { integration_id: Some(id), .. } if id.trim().to_ascii_lowercase().trim_start_matches("dev.pill.") == need.integration);
    // The nearest miss: the newest approval of this very integration, else
    // the newest of any.
    let mut nearest: Option<(bool, String)> = None;
    for (ask, part) in candidates(asks, thread) {
        match approval_fits(&part.spec, need, profile, call).and_then(|()| pins_unmoved(ask, part, need)) {
            Ok(()) => return Ok((ask, part)),
            Err(why) => {
                let ours = same(part);
                if nearest.as_ref().is_none_or(|(theirs, _)| ours && !theirs) {
                    nearest = Some((ours, format!("the newest approval does not fit this call: {why}")));
                }
            }
        }
    }
    let nearest = nearest.map(|(_, why)| why);
    if let Some(why) = nearest {
        return Err(why);
    }
    // One of this integration's yeses already spent (a call before, even
    // one that failed or timed out): a new one is needed.
    let spent = asks.iter().any(|ask| ask.parts.iter().any(|part| yes_part(ask, part, thread, true) && same(part)));
    Err(if spent { "its approval was already used by an earlier call (each yes covers one call, even one that failed or timed out): raise a new one".into() } else { "no unused approval on this thread".into() })
}

/// A fresh, never-repeated part of a command id: the record answers the
/// same id again with its first result, so a claim's id is never reused.
fn nonce() -> String {
    let mut bytes = [0u8; 12];
    if getrandom::fill(&mut bytes).is_err() {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
        return format!("{now:x}");
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The gate itself: the newest approval that fits this very call is
/// claimed (told to the record as used, before anything is sent) and
/// handed back; none, or one the record will not let be used, refuses the
/// call (fail closed) with how to ask.
pub async fn claim(record: &Record, thread: &ThreadId, need: Need, profile: Option<&IntegrationProfileId>, call: Call<'_>) -> Result<Claimed, String> {
    let id = thread.clone();
    let asks = record.read(move |store| store.all_asks_of_thread(&id)).await.map_err(|err| refusal(&need, &format!("the approvals could not be read: {err}")))?;
    let (ask, part) = pick(&asks, thread, &need, profile, &call).map_err(|why| refusal(&need, &why))?;
    let (ask_id, part_id) = (ask.id.clone(), part.id.clone());
    let used = Command::HubAnswerUsed(AnswerUse { ask: ask_id.clone(), part: part_id.clone(), draft: None, spend: None, last_message: None, unapplied: None });
    match record.hub(format!("preflight-used:{ask_id}:{part_id}:{}", nonce()), used).await.map(|applied| applied.output) {
        Ok(Output::AnswerUsed) => {}
        Ok(Output::AnswerNotUsed { reason, .. }) => return Err(refusal(&need, &format!("the approval could not be used: {reason}"))),
        Ok(_) => return Err(refusal(&need, "the approval could not be used")),
        Err(rejected) => return Err(refusal(&need, &format!("the approval could not be used: {rejected:?}"))),
    }
    let outward_action_id = match &part.spec {
        PartSpec::PreflightApproval { outward_action_id, .. } => outward_action_id.clone(),
        _ => None,
    };
    Ok(Claimed { ask: ask_id, part: part_id, need, thread: thread.clone(), project: ask.project.clone(), profile: profile.cloned(), spec: part.spec.clone(), outward_action_id, call: call.to_value() })
}

/// How a held call ended, as its outward action says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The provider did it.
    Done,
    /// The provider answered that it did not (an error answer, a failed run).
    Failed,
    /// The provider holds it until a person approves it there: nothing has
    /// moved, and calling again after that needs a new yes.
    Waiting,
    /// The provider took it and has not finished it (a refund still
    /// `pending`): nothing to retry, and not done yet.
    Pending,
    /// It never reached the provider (refused before it was sent, signed
    /// out, the machine refused it).
    NotSent,
    /// Its session with the server ended before it was sent: not sent, and
    /// a retry needs a new yes.
    SessionGone,
    /// It may have reached the provider (a timeout, a transport failure
    /// after it left, no answer): checked at the provider before any retry.
    Unknown,
}

/// How a call the provider answered with an error ended: a timeout or an
/// upstream outage may follow a request that went through (unknown, kept
/// open); any other error is not completed.
pub fn failure_ended(said: &str) -> Ended {
    let said = said.to_lowercase();
    const MAYBE: [&str; 9] = ["timeout", "timed out", "time out", "deadline", "etimedout", "econnreset", "gateway", "temporarily unavailable", "try again"];
    // A status code as a word of its own, never digits inside an id or amount.
    let status = tokens(&said).iter().any(|w| matches!(w.as_str(), "502" | "503" | "504"));
    if status || MAYBE.iter().any(|m| said.contains(m)) {
        Ended::Unknown
    } else {
        Ended::Failed
    }
}

/// A claimed call's outward action, always brought up to date however the
/// call ends: [`Guard::finish`] with its answer, or (dropped on any other
/// way out, a timeout's included) with what [`Guard::ends`] last said,
/// `Unknown` by default.
pub struct Guard {
    record: Record,
    claimed: Option<Claimed>,
    ended: Ended,
}

impl Guard {
    pub fn new(record: &Record, claimed: Claimed) -> Guard {
        Guard { record: record.clone(), claimed: Some(claimed), ended: Ended::Unknown }
    }

    pub fn claimed(&self) -> Option<&Claimed> {
        self.claimed.as_ref()
    }

    /// How the call ends if the guard is dropped from here on.
    pub fn ends(&mut self, ended: Ended) {
        self.ended = ended;
    }

    /// The call answered: its outward action brought up to date now.
    pub async fn finish(mut self, extracted: &Extracted, ended: Ended) -> Option<OutwardActionId> {
        let claimed = self.claimed.take()?;
        enrich(&self.record, &claimed, extracted, ended).await
    }
}

/// What a guarded call is refused with before it left the hub (`said`),
/// handed on with its outward action to say it was not sent.
pub fn refused_unsent<T>(guard: &mut Option<Guard>, said: T) -> T {
    mark(guard, Ended::NotSent);
    said
}

/// How a guarded call ends if dropped from here on (none: nothing guarded).
pub fn mark(guard: &mut Option<Guard>, ended: Ended) {
    if let Some(guard) = guard.as_mut() {
        guard.ends(ended);
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let Some(claimed) = self.claimed.take() else { return };
        let (record, ended) = (self.record.clone(), self.ended);
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                runtime.spawn(async move {
                    enrich(&record, &claimed, &Extracted::default(), ended).await;
                });
            }
            Err(_) => eprintln!("pill-hub: a pre-flight's outward action was left as recorded: ask={} (no runtime)", claimed.ask),
        }
    }
}

// ------------------------------------------------------------- after the call

/// What a provider's answer said, as the outward action keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Extracted {
    /// Provider ids, first seen first, at most [`pill_proto::OUTWARD_REFERENCES_MOST`].
    pub ids: Vec<String>,
    /// A DocuSign envelope's id.
    pub envelope_id: Option<String>,
    /// The status the provider said (`sent`, `AUTHORISED`, `succeeded`).
    pub status: Option<String>,
}

/// The keys whose values are provider ids.
const ID_KEYS: [&str; 16] = [
    "envelopeid",
    "invoiceid",
    "manualjournalid",
    "paymentid",
    "creditnoteid",
    "banktransactionid",
    "quoteid",
    "purchaseorderid",
    "invoicenumber",
    "creditnotenumber",
    "journalnumber",
    "invoiceno",
    "billnumber",
    "billno",
    "referenceno",
    "id",
];

/// The id prefixes Stripe's objects carry.
const STRIPE_PREFIXES: [&str; 10] = ["re_", "in_", "ch_", "pi_", "cn_", "po_", "tr_", "ii_", "sub_", "pyr_"];

/// Ids, an envelope's id and a status out of a provider's answer: its JSON
/// walked (an MCP result's text parsed again where it is JSON), and Stripe
/// ids picked out of plain text too.
pub fn extract(text: &str) -> Extracted {
    let mut out = Extracted::default();
    let mut seen = std::collections::HashSet::new();
    fn walk(value: &Value, out: &mut Extracted, seen: &mut std::collections::HashSet<String>, depth: usize) {
        if depth > 12 {
            return;
        }
        match value {
            Value::Object(map) => {
                for (key, v) in map {
                    let k = folded(key);
                    if let Some(s) = v.as_str().map(str::trim).filter(|s| !s.is_empty() && s.len() <= 120) {
                        if k == "envelopeid" && out.envelope_id.is_none() {
                            out.envelope_id = Some(s.to_owned());
                        }
                        if (k == "status" || k == "envelopestatus") && out.status.is_none() {
                            out.status = Some(s.to_owned());
                        }
                        // A bare `id` only where it is a provider's own (a
                        // Stripe object's, a number-like ledger id).
                        let keep = if k == "id" { STRIPE_PREFIXES.iter().any(|p| s.starts_with(p)) || s.chars().all(|c| c.is_ascii_digit()) } else { ID_KEYS.contains(&k.as_str()) };
                        if keep && seen.insert(s.to_owned()) {
                            out.ids.push(s.to_owned());
                        }
                    } else if let Some(n) = v.as_u64().filter(|_| k == "id" || ID_KEYS.contains(&k.as_str())) {
                        let s = n.to_string();
                        if seen.insert(s.clone()) {
                            out.ids.push(s);
                        }
                    }
                    if let Some(inner) = v.as_str().filter(|s| s.trim_start().starts_with(['{', '['])).and_then(|s| serde_json::from_str::<Value>(s).ok()) {
                        walk(&inner, out, seen, depth + 1);
                    } else {
                        walk(v, out, seen, depth + 1);
                    }
                }
            }
            Value::Array(items) => items.iter().for_each(|item| walk(item, out, seen, depth + 1)),
            _ => {}
        }
    }
    match serde_json::from_str::<Value>(text.trim()) {
        Ok(value) => walk(&value, &mut out, &mut seen, 0),
        Err(_) => {
            // JSON somewhere in the text (a CLI's output after a line of its own).
            if let Some(start) = text.find(['{', '[']) {
                if let Ok(value) = serde_json::from_str::<Value>(&text[start..]) {
                    walk(&value, &mut out, &mut seen, 0);
                }
            }
        }
    }
    for word in text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
        if STRIPE_PREFIXES.iter().any(|p| word.starts_with(p) && word.len() >= p.len() + 8) && seen.insert(word.to_owned()) {
            out.ids.push(word.to_owned());
        }
    }
    out.ids.truncate(pill_proto::OUTWARD_REFERENCES_MOST);
    out
}

/// [`extract`] for the call that was held: a server in [`hosted`] also gives
/// its records under a bare `id`, and the records the call named stand in
/// where its answer names none.
pub fn extract_for(need: &Need, text: &str) -> Extracted {
    hosted::with_ids(extract(text), need, text)
}

/// How a held call the provider answered ended.
pub fn answered(need: &Need, text: &str, failed: bool) -> Ended {
    if need.integration == STRIPE && need.hosted.is_some() {
        hosted::stripe_ended(need, text, failed)
    } else if failed {
        failure_ended(text)
    } else {
        Ended::Done
    }
}

/// The text of a hosted server's answer: its result whole (its content's
/// texts are parsed again by [`extract`]), and whether it failed.
pub fn mcp_answer_text(answer: &Value) -> (String, bool) {
    let failed = answer.get("error").is_some() || answer.pointer("/result/isError").and_then(Value::as_bool).unwrap_or(false);
    let result = answer.get("result").cloned().unwrap_or(Value::Null);
    (result.to_string(), failed)
}

fn cut(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().take(most).collect::<String>().trim_end().to_owned()
}

/// An amount in minor units said as a decimal (`USD 1250.00`, `JPY 4900`).
pub fn money(currency: &str, minor: i64) -> String {
    let sign = if minor < 0 { "-" } else { "" };
    let abs = minor.unsigned_abs();
    let code = currency.trim().to_ascii_uppercase();
    match hosted::minor_digits(&code) {
        0 => format!("{code} {sign}{abs}"),
        digits => {
            let unit = 10u64.pow(digits);
            format!("{code} {sign}{}.{:0width$}", abs / unit, abs % unit, width = digits as usize)
        }
    }
}

/// The provider as a person names it.
fn provider_word(integration: &str) -> &'static str {
    match integration {
        DOCUSIGN => "DocuSign",
        XERO => "Xero",
        STRIPE => "Stripe",
        BIGCAPITAL => "Bigcapital",
        PANDADOC => "PandaDoc",
        PAYPAL => "PayPal",
        MERCURY => "Mercury",
        RAMP => "Ramp",
        BREX => "Brex",
        _ => "the provider",
    }
}

/// The outward action's fields after the call: references (provider ids,
/// the amount), counterparty, and how it ended.
pub fn outward_update(claimed: &Claimed, extracted: &Extracted, ended: Ended) -> OutwardRecord {
    let (action, target, signers, totals) = match &claimed.spec {
        PartSpec::PreflightApproval { action, target, signers, totals, .. } => (action.clone(), target.clone(), signers.clone(), totals.clone()),
        _ => (String::new(), String::new(), Vec::new(), None),
    };
    let mut references: Vec<String> = Vec::new();
    references.push(cut(&format!("{} {}", claimed.need.integration, claimed.need.op), pill_proto::OUTWARD_REFERENCE_MOST));
    for id in &extracted.ids {
        references.push(cut(id, pill_proto::OUTWARD_REFERENCE_MOST));
    }
    if let Some(t) = &totals {
        if let Some(amount) = t.total.or(t.debit_total).or(t.subtotal) {
            references.push(money(&t.currency, amount));
        }
    }
    if let Some(status) = &extracted.status {
        references.push(cut(&format!("status {status}"), pill_proto::OUTWARD_REFERENCE_MOST));
    }
    references.retain(|r| !r.is_empty());
    references.dedup();
    references.truncate(pill_proto::OUTWARD_REFERENCES_MOST);
    let named: Vec<String> = signers.iter().map(|s| s.name.trim().to_owned()).filter(|n| !n.is_empty()).collect();
    let counterparty = if claimed.need.category == PreflightKind::Signature && !named.is_empty() { named.join(", ") } else if !target.trim().is_empty() { target.clone() } else { claimed.need.integration.to_owned() };
    let what = if action.trim().is_empty() { format!("{} {}", claimed.need.integration, claimed.need.op) } else { action };
    let provider = provider_word(claimed.need.integration);
    let (summary, status) = match ended {
        Ended::Done => (what, claimed.need.effect.status()),
        Ended::Failed => (format!("Not completed: {what}"), OutwardActionStatus::Cancelled),
        Ended::Waiting => (format!("Waiting for approval in {provider}: {what}"), OutwardActionStatus::Open),
        Ended::Pending => (format!("Accepted by {provider}, not finished there yet: {what}"), OutwardActionStatus::Open),
        Ended::NotSent => (format!("Not sent: {what}"), OutwardActionStatus::Cancelled),
        Ended::SessionGone => (format!("Not sent, its session ended (a retry needs a new yes): {what}"), OutwardActionStatus::Cancelled),
        Ended::Unknown => (format!("Outcome unknown, check {provider} before retrying: {what}"), OutwardActionStatus::Open),
    };
    OutwardRecord {
        id: claimed.outward_action_id.clone(),
        project: if claimed.outward_action_id.is_some() { None } else { claimed.project.clone() },
        kind: if claimed.outward_action_id.is_some() { None } else { Some(if claimed.need.category == PreflightKind::Signature { "signature" } else { "payment" }.to_owned()) },
        counterparty: Some(cut(&counterparty, pill_proto::OUTWARD_COUNTERPARTY_MOST)),
        references: Some(references),
        summary: Some(cut(&summary, pill_proto::OUTWARD_SUMMARY_MOST)),
        status: Some(status),
        item: None,
        thread_settles_draft: false,
    }
}

/// The outward action brought up to date (or recorded) after the call:
/// its id, where the record kept one.
pub async fn enrich(record: &Record, claimed: &Claimed, extracted: &Extracted, ended: Ended) -> Option<OutwardActionId> {
    let update = outward_update(claimed, extracted, ended);
    let id = format!("preflight-outward:{}:{}:{}", claimed.ask, claimed.part, nonce());
    match record.hub(id, Command::OutwardRecord(update)).await.map(|applied| applied.output) {
        Ok(Output::OutwardAction { id, .. }) => Some(id),
        Ok(_) => claimed.outward_action_id.clone(),
        Err(rejected) => {
            eprintln!("pill-hub: a pre-flight's outward action could not be brought up to date: ask={} {rejected:?}", claimed.ask);
            claimed.outward_action_id.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn argv(words: &str) -> Vec<String> {
        words.split_whitespace().map(str::to_owned).collect()
    }

    fn held(gate: &Gate) -> &Need {
        match gate {
            Gate::Held(need) => need,
            Gate::Pass => panic!("passed"),
        }
    }

    fn stripe(words: &str) -> Gate {
        classify_stripe(&argv(words))
    }

    #[test]
    fn docusign_holds_all_but_reads_and_verified_drafts() {
        for tool in ["createEnvelope", "create_envelope", "createEnvelopeWithDocuments", "create_envelope_with_documents", "createEnvelopeFromTemplate"] {
            let need = held(&classify_docusign(tool, &json!({ "status": "sent" }))).clone();
            assert!(need.dispatch && need.signers && need.track_envelope && need.effect == Effect::Open, "{tool}");
            assert!(matches!(classify_docusign(tool, &json!({})), Gate::Held(_)), "{tool}: no status, held");
            assert_eq!(classify_docusign(tool, &json!({ "status": "Created" })), Gate::Pass, "{tool}");
            assert_eq!(classify_docusign(tool, &json!({ "envelopeDefinition": { "status": "created" } })), Gate::Pass, "{tool}");
            // A draft on top and a send anywhere inside: held.
            assert!(matches!(classify_docusign(tool, &json!({ "status": "created", "body": { "envelopeDefinition": { "status": "sent" } } })), Gate::Held(_)), "{tool}");
        }
        assert_eq!(held(&classify_docusign("updateEnvelope", &json!({ "envelopeId": "e", "status": "voided" }))).effect, Effect::Cancelled);
        assert!(held(&classify_docusign("update_envelope", &json!({ "status": "sent" }))).track_envelope);
        // A correction with no status, workflows and CLM steps: held now.
        for tool in ["updateEnvelope", "triggerWorkflow", "startClmWorkflow", "completeClmTask", "installDVApps", "generateAccessToken"] {
            assert!(matches!(classify_docusign(tool, &json!({ "emailSubject": "x" })), Gate::Held(_)), "{tool}");
        }
        for tool in ["sendReminder", "resendEnvelope"] {
            assert_eq!(held(&classify_docusign(tool, &json!({}))).family, Some("remind"), "{tool}");
        }
        assert!(held(&classify_docusign("updateEnvelopeRecipients", &json!({}))).signers);
        for tool in ["getEnvelope", "getEnvelopes", "listRecipients", "getTemplates", "resolveEnvelopeSendMethod", "getAgreementFilterSkill", "searchAgreements", "findTemplates"] {
            assert_eq!(classify_docusign(tool, &json!({})), Gate::Pass, "{tool}");
        }
        assert_eq!(classify_remote("better-stack", "createEnvelope", &json!({})), Gate::Pass);
    }

    #[test]
    fn xero_holds_every_write_but_verified_drafts() {
        for tool in ["create_invoice", "update_invoice", "create_credit_note", "create_quote", "create_purchase_order", "update_bank_transaction", "createInvoice", "create-invoice"] {
            assert!(matches!(classify_xero(tool, &json!({ "status": "AUTHORISED" })), Gate::Held(_)), "{tool}");
            assert!(matches!(classify_xero(tool, &json!({})), Gate::Held(_)), "{tool}");
            assert_eq!(classify_xero(tool, &json!({ "status": "DRAFT" })), Gate::Pass, "{tool}");
            assert_eq!(classify_xero(tool, &json!({ "Invoices": [{ "Status": "DRAFT" }, { "Status": "draft" }] })), Gate::Pass, "{tool}");
            // One record of a batch says no status: held.
            assert!(matches!(classify_xero(tool, &json!({ "Invoices": [{ "Status": "DRAFT" }, { "Contact": { "Name": "Acme" } }] })), Gate::Held(_)), "{tool}");
            // A party's status is not the record's.
            assert!(matches!(classify_xero(tool, &json!({ "Contact": { "Status": "DRAFT" } })), Gate::Held(_)), "{tool}");
            // A live status anywhere: held.
            assert!(matches!(classify_xero(tool, &json!({ "Status": "DRAFT", "Payments": [{ "Status": "AUTHORISED" }] })), Gate::Held(_)), "{tool}");
        }
        for tool in ["authorise_invoice", "void_invoice", "create_payment", "create_bank_transaction", "email_invoice", "delete_payment", "create_bank_transfer", "create_batch_payment", "create_contact"] {
            assert!(matches!(classify_xero(tool, &json!({ "status": "DRAFT" })), Gate::Held(_)), "{tool}: held");
        }
        assert_eq!(held(&classify_xero("void_invoice", &json!({}))).effect, Effect::Cancelled);
        let journal = held(&classify_xero("create_manual_journal", &json!({ "status": "POSTED" }))).clone();
        assert!(journal.journal && journal.family == Some("journal"));
        for tool in ["list_invoices", "get_connected_tenants", "list_profit_and_loss", "search_contacts", "find_items", "getInvoice"] {
            assert_eq!(classify_xero(tool, &json!({})), Gate::Pass, "{tool}");
        }
    }

    #[test]
    fn stripe_money_moves_are_held_however_their_flags_sit() {
        for (words, effect) in [
            ("refunds create --charge ch_123", Effect::Resolved),
            ("refunds cancel re_1", Effect::Cancelled),
            ("invoices void in_1", Effect::Cancelled),
            ("invoiceitems delete ii_1", Effect::Cancelled),
            ("payment-intents confirm pi_1", Effect::Resolved),
            ("payment_intents increment_authorization pi_1", Effect::Resolved),
            ("subscriptions create --customer cus_1", Effect::Resolved),
            ("subscriptions update sub_1", Effect::Resolved),
            ("subscriptions resume sub_1", Effect::Resolved),
            ("topups create --amount 100", Effect::Resolved),
            ("disputes close dp_1", Effect::Resolved),
            ("quotes finalize_quote qt_1", Effect::Resolved),
            ("quotes accept qt_1", Effect::Resolved),
            ("treasury outbound_payments create --amount 100", Effect::Resolved),
            ("treasury outbound_transfers create --amount 100", Effect::Resolved),
            ("--live refunds create --charge ch_1", Effect::Resolved),
            ("--project-name acme refunds create", Effect::Resolved),
            ("post /v1/refunds -d charge=ch_1", Effect::Resolved),
            ("post /v1/invoices/in_1/void", Effect::Cancelled),
            ("delete /v1/subscriptions/sub_1", Effect::Cancelled),
            ("post /v1/topups", Effect::Resolved),
            ("post /v1/treasury/outbound_payments", Effect::Resolved),
            ("post /v1/disputes/dp_1/close", Effect::Resolved),
            ("post /v1/customers/cus_1/balance_transactions", Effect::Resolved),
            ("post /v1/application_fees/fee_1/refunds", Effect::Resolved),
            ("post /v1/quotes/qt_1/accept", Effect::Resolved),
            // P1-1: the review's vectors.
            ("post -d charge=ch_1 /v1/refunds", Effect::Resolved),
            ("post -e data /v1/refunds", Effect::Resolved),
            ("post -i key1 /v1/refunds", Effect::Resolved),
            ("post --stripe-version 2024-06-20 /v1/refunds", Effect::Resolved),
            ("post --stripe-context ctx /v1/refunds", Effect::Resolved),
            ("refunds create --charge ch_1 -i --help", Effect::Resolved),
            ("refunds create --charge ch_1 --help=0", Effect::Resolved),
            ("refunds create --charge ch_1 --help=f", Effect::Resolved),
            ("-i k refunds create --charge ch_1", Effect::Resolved),
            ("--unknown-flag v refunds create", Effect::Resolved),
            ("refunds --charge ch_1 create", Effect::Resolved),
            ("post /v1/refunds#x", Effect::Resolved),
            ("post //v1/refunds", Effect::Resolved),
            ("post /v1/../v1/refunds", Effect::Resolved),
            ("post /v1/./refunds?expand=x", Effect::Resolved),
            ("post /v1/%72efunds", Effect::Resolved),
            ("post /V1/Refunds", Effect::Resolved),
            ("post https://api.stripe.com/v1/refunds", Effect::Resolved),
        ] {
            let need = held(&stripe(words)).clone();
            assert_eq!((need.effect, need.category, need.integration), (effect, PreflightKind::Finance, STRIPE), "{words}");
        }
        for words in ["payouts create --amount 5", "transfers create --amount 5", "charges create --amount 5", "payment_intents create --amount 5", "topups create --amount 5", "post /v1/payouts"] {
            assert!(held(&stripe(words)).amount_required, "{words}");
        }
        for words in ["refunds create --charge ch_1", "payment_intents capture pi_1", "charges capture ch_1", "post /v1/refunds", "post /v1/payment_intents/pi_1/capture", "post /v1/charges/ch_1/capture"] {
            assert!(held(&stripe(words)).amount_required, "{words}: naming none moves all of it");
        }
        for words in [
            "customers list --limit 10",
            "payment_intents retrieve pi_1",
            "refunds list",
            "refunds retrieve re_1",
            "invoices search --query x",
            "events list --type charge.refunded",
            "get /v1/balance",
            "post /v1/customers -d email=a@b.c",
            "status",
            "version",
            "refunds create --help",
            "refunds create --charge ch_1 --help",
            "refunds create -h",
            "",
        ] {
            assert_eq!(stripe(words), Gate::Pass, "{words}");
        }
        assert_eq!(normalized_path("//v1//./x/../refunds#frag"), "/v1/refunds");
    }

    #[test]
    fn bigcapital_posts_are_held_and_drafts_and_dry_runs_pass() {
        let journal = held(&classify_bigcapital(&argv("journals create --date 2026-12-01 --entry 12:250.00: --entry 45::250.00 --publish"))).clone();
        assert!(journal.journal && journal.integration == BIGCAPITAL);
        assert!(held(&classify_bigcapital(&argv("journals publish 42"))).journal);
        assert!(held(&classify_bigcapital(&argv("--base-url http://x journals publish 42"))).journal);
        assert!(!held(&classify_bigcapital(&argv("invoices create --customer 3 --deliver"))).journal);
        assert!(matches!(classify_bigcapital(&argv("bills create --vendor 2 --open")), Gate::Held(_)));
        assert!(matches!(classify_bigcapital(&argv("journals create --publish=true")), Gate::Held(_)));
        for words in [
            "journals create --date 2026-12-01 --entry 12:250.00: --entry 45::250.00",
            "journals create --publish --dry-run",
            "invoices create --deliver --dry-run",
            "bills create --open --dry-run",
            "journals create --publish=false",
            "invoices create --customer 3",
            "journals list",
            "accounts list --compact",
            "reports trial-balance --from 2026-01-01",
            "whoami",
        ] {
            assert_eq!(classify_bigcapital(&argv(words)), Gate::Pass, "{words}");
        }
        assert_eq!(classify_cli("github", &argv("pr merge 1")), Gate::Pass);
    }

    fn line(description: &str, amount: Option<i64>, debit: Option<i64>, credit: Option<i64>) -> PreflightLineItem {
        PreflightLineItem { description: description.into(), account: None, quantity: None, amount, debit, credit, tax: None }
    }

    fn totals(currency: &str, total: Option<i64>) -> PreflightTotals {
        PreflightTotals { currency: currency.into(), subtotal: None, tax: None, total, debit_total: None, credit_total: None }
    }

    #[test]
    fn a_journal_balances_or_is_refused() {
        let balanced = [line("Cash", None, Some(25_000), None), line("Revenue", None, None, Some(25_000))];
        assert!(balance_check(&balanced, None, true).is_ok());
        let off = [line("Cash", None, Some(25_000), None), line("Revenue", None, None, Some(24_000))];
        assert!(balance_check(&off, None, true).unwrap_err().contains("differ by 1000"));
        let wrong_totals = PreflightTotals { debit_total: Some(30_000), credit_total: Some(30_000), ..totals("USD", None) };
        assert!(balance_check(&balanced, Some(&wrong_totals), true).unwrap_err().contains("totals"));
        assert!(balance_check(&[line("Memo", None, None, None)], None, true).is_err());
        assert!(balance_check(&[line("Cash", None, Some(-5), None), line("Rev", None, None, Some(-5))], None, true).is_err());
        assert!(balance_check(&[line("Consulting", Some(10), None, None)], Some(&totals("USD", None)), false).is_ok());
        assert!(balance_check(&[line("Consulting", None, Some(10), None)], None, false).is_err());
    }

    fn approval(integration: &str, category: PreflightKind, action: &str) -> PartSpec {
        PartSpec::PreflightApproval {
            action: action.into(),
            target: "Acme".into(),
            undo: "Undo it".into(),
            category,
            integration_id: Some(integration.into()),
            profile: None,
            profile_id: None,
            facts: Vec::new(),
            chips: Vec::new(),
            deliverables: Vec::new(),
            signers: Vec::new(),
            line_items: Vec::new(),
            totals: None,
            approve_label: None,
            decline_label: None,
            outward_kind: None,
            outward_action_id: None,
        }
    }

    fn with_totals(mut spec: PartSpec, t: PreflightTotals) -> PartSpec {
        if let PartSpec::PreflightApproval { totals, .. } = &mut spec {
            *totals = Some(t);
        }
        spec
    }

    fn signed(mut spec: PartSpec, emails: &[&str]) -> PartSpec {
        if let PartSpec::PreflightApproval { deliverables, signers, .. } = &mut spec {
            deliverables.push(pill_proto::PreflightDeliverable { deliverable: "del_01JD0000000000000000000001".parse().unwrap(), title: Some("NDA.pdf".into()), revision: None, media_type: Some("application/pdf".into()) });
            for (i, email) in emails.iter().enumerate() {
                signers.push(pill_proto::PreflightSigner { name: format!("Signer {i}"), email: Some((*email).into()), role: None, order: Some(i as u16 + 1), status: None });
            }
        }
        spec
    }

    #[test]
    fn a_yes_fits_only_the_call_it_approves() {
        let cli = |words: &str| argv(words);
        let charge = with_totals(approval("stripe", PreflightKind::Finance, "Charge order 1042"), totals("usd", Some(4_900)));
        let charge_call = cli("charges create --customer cus_1 --amount 4900 --currency usd");
        let need = held(&classify_stripe(&charge_call)).clone();
        assert!(approval_fits(&charge, &need, None, &Call::Cli(&charge_call)).is_ok());
        // One that names no amount: refused (P1-B).
        let full = cli("charges create --customer cus_1 --currency usd");
        assert!(approval_fits(&charge, &need, None, &Call::Cli(&full)).unwrap_err().contains("names its amount"));
        // Another amount, another currency, another operation: refused.
        let more = cli("charges create --customer cus_1 --amount 9900 --currency usd");
        assert!(approval_fits(&charge, &need, None, &Call::Cli(&more)).unwrap_err().contains("not the approved"));
        let data = cli("post /v1/charges -d customer=cus_1 -d amount=9900 -d currency=usd");
        let raw = held(&classify_stripe(&data)).clone();
        assert!(approval_fits(&charge, &raw, None, &Call::Cli(&data)).unwrap_err().contains("not the approved"));
        let eur = cli("charges create --customer cus_1 --amount 4900 --currency eur");
        assert!(approval_fits(&charge, &need, None, &Call::Cli(&eur)).unwrap_err().contains("currency"));
        // The review's case: a charge's yes spent on a $25,000 payout.
        let payout = cli("payouts create --amount 2500000 --currency usd");
        let payout_need = held(&classify_stripe(&payout)).clone();
        assert!(approval_fits(&charge, &payout_need, None, &Call::Cli(&payout)).unwrap_err().contains("payout"));
        // A payout's own yes, with and without an amount.
        let payout_yes = with_totals(approval("stripe", PreflightKind::Finance, "Pay out December revenue"), totals("USD", Some(2_500_000)));
        assert!(approval_fits(&payout_yes, &payout_need, None, &Call::Cli(&payout)).is_ok());
        let bare = cli("payouts create --currency usd");
        assert!(approval_fits(&payout_yes, &payout_need, None, &Call::Cli(&bare)).unwrap_err().contains("names its amount"));
        // A cancel's yes never covers a create, and a create's never a void.
        let void_need = held(&classify_stripe(&cli("invoices void in_1"))).clone();
        let invoice_yes = with_totals(approval("stripe", PreflightKind::Finance, "Invoice Acme for December"), totals("USD", Some(10_000)));
        assert!(approval_fits(&invoice_yes, &void_need, None, &Call::Cli(&cli("invoices void in_1"))).unwrap_err().contains("calls something off"));
        let void_yes = with_totals(approval("stripe", PreflightKind::Finance, "Void invoice INV-12"), totals("USD", Some(10_000)));
        assert!(approval_fits(&void_yes, &void_need, None, &Call::Cli(&cli("invoices void in_1"))).is_ok());
        let create_need = held(&classify_stripe(&cli("invoices create --customer cus_1"))).clone();
        assert!(approval_fits(&void_yes, &create_need, None, &Call::Cli(&cli("invoices create --customer cus_1"))).unwrap_err().contains("calling something off"));
        // Finance needs totals with a currency (m3).
        let mut no_totals = approval("stripe", PreflightKind::Finance, "Charge order 1042");
        if let PartSpec::PreflightApproval { line_items, .. } = &mut no_totals {
            line_items.push(line("Order", Some(4_900), None, None));
        }
        assert!(approval_fits(&no_totals, &need, None, &Call::Cli(&charge_call)).unwrap_err().contains("currency"));
        // `dev.pill.` ids fit.
        let prefixed = with_totals(approval("dev.pill.stripe", PreflightKind::Finance, "Charge order 1042"), totals("usd", Some(4_900)));
        assert!(approval_fits(&prefixed, &need, None, &Call::Cli(&charge_call)).is_ok());
    }

    #[test]
    fn xero_and_bigcapital_amounts_bind_to_the_approval() {
        let invoice_need = held(&classify_xero("create_invoice", &json!({ "Status": "AUTHORISED" }))).clone();
        let yes = with_totals(approval("xero", PreflightKind::Finance, "Invoice Acme for consulting"), PreflightTotals { subtotal: Some(100_000), ..totals("GBP", Some(120_000)) });
        let good = json!({ "Status": "AUTHORISED", "CurrencyCode": "GBP", "Total": "1200.00" });
        assert!(approval_fits(&yes, &invoice_need, None, &Call::Remote(&good)).is_ok());
        let wrong = json!({ "Status": "AUTHORISED", "Total": 1500 });
        assert!(approval_fits(&yes, &invoice_need, None, &Call::Remote(&wrong)).unwrap_err().contains("not the approved"));
        let usd = json!({ "Status": "AUTHORISED", "CurrencyCode": "USD" });
        assert!(approval_fits(&yes, &invoice_need, None, &Call::Remote(&usd)).unwrap_err().contains("currency"));
        let lines = json!({ "Status": "AUTHORISED", "LineItems": [{ "LineAmount": 600 }, { "LineAmount": "400.00" }] });
        assert!(approval_fits(&yes, &invoice_need, None, &Call::Remote(&lines)).is_ok());
        let journal_need = held(&classify_xero("create_manual_journal", &json!({ "Status": "POSTED" }))).clone();
        let mut journal_yes = with_totals(approval("xero", PreflightKind::Finance, "Post the accrual journal"), totals("GBP", None));
        if let PartSpec::PreflightApproval { line_items, .. } = &mut journal_yes {
            line_items.push(line("Accrued", None, Some(25_000), None));
            line_items.push(line("Revenue", None, None, Some(25_000)));
        }
        let posted = json!({ "Status": "POSTED", "JournalLines": [{ "LineAmount": 250 }, { "LineAmount": -250 }] });
        assert!(approval_fits(&journal_yes, &journal_need, None, &Call::Remote(&posted)).is_ok());
        let off = json!({ "Status": "POSTED", "JournalLines": [{ "LineAmount": 300 }, { "LineAmount": -300 }] });
        assert!(approval_fits(&journal_yes, &journal_need, None, &Call::Remote(&off)).unwrap_err().contains("journal lines"));
        // A journal's yes is never spent on an invoice.
        assert!(approval_fits(&journal_yes, &invoice_need, None, &Call::Remote(&good)).is_err());

        let entries = argv("journals create --entry 12:250.00: --entry 45::250.00 --publish");
        let big_need = held(&classify_bigcapital(&entries)).clone();
        let mut big_yes = with_totals(approval("bigcapital", PreflightKind::Finance, "Publish the accrual journal"), totals("USD", None));
        if let PartSpec::PreflightApproval { line_items, .. } = &mut big_yes {
            line_items.push(line("Cash", None, Some(25_000), None));
            line_items.push(line("Revenue", None, None, Some(25_000)));
        }
        assert!(approval_fits(&big_yes, &big_need, None, &Call::Cli(&entries)).is_ok());
        let other = argv("journals create --entry 12:900.00: --entry 45::900.00 --publish");
        assert!(approval_fits(&big_yes, &big_need, None, &Call::Cli(&other)).unwrap_err().contains("entries"));
    }

    /// Amounts in yen and dinars are read with their own decimals, as the
    /// card and the log write them.
    #[test]
    fn step_4_amounts_follow_their_currencys_decimals() {
        for (currency, minor, major) in [("USD", 4_900, "49.00"), ("EUR", 4_900, "49.00"), ("GBP", 4_900, "49.00"), ("JPY", 4_900, "4900"), ("KWD", 1_250, "1.250"), ("IQD", 1_000, "1.000"), ("HUF", 490_000, "4900.00"), ("IDR", 490_000, "4900.00"), ("COP", 490_000, "4900.00"), ("PKR", 490_000, "4900.00"), ("ISK", 4_900, "4900"), ("UGX", 4_900, "4900"), ("CLF", 12_345, "1.2345")] {
            // As the log says it, and the app's `test/ask-currency.test.mjs` draws it.
            assert_eq!(money(currency, minor), format!("{currency} {major}"));
            let yes = with_totals(approval("xero", PreflightKind::Finance, "Invoice Acme"), totals(currency, Some(minor)));
            for args in [json!({ "Status": "AUTHORISED", "CurrencyCode": currency, "Total": major }), json!({ "Status": "AUTHORISED", "CurrencyCode": currency, "LineItems": [{ "Quantity": 1, "UnitAmount": major }] })] {
                let need = held(&classify_xero("create_invoice", &args)).clone();
                assert_eq!(approval_fits(&yes, &need, None, &Call::Remote(&args)), Ok(()), "{args}");
                let more = with_totals(approval("xero", PreflightKind::Finance, "Invoice Acme"), totals(currency, Some(minor * 100)));
                assert!(approval_fits(&more, &need, None, &Call::Remote(&args)).is_err(), "{args}");
            }
            let bill = vec!["bills".to_owned(), "create".to_owned(), "--open".to_owned(), "--data".to_owned(), json!({ "entries": [{ "quantity": 1, "rate": major }] }).to_string()];
            let yes = with_totals(approval("bigcapital", PreflightKind::Finance, "Bill from Northwind"), totals(currency, Some(minor)));
            assert_eq!(approval_fits(&yes, held(&classify_bigcapital(&bill)), None, &Call::Cli(&bill)), Ok(()), "{currency}");
        }
    }

    #[test]
    fn a_signature_yes_binds_its_recipients() {
        let send = held(&classify_docusign("createEnvelope", &json!({ "status": "sent" }))).clone();
        let yes = signed(approval("docusign", PreflightKind::Signature, "Send the NDA for signature"), &["dana@example.com", "sam@example.com"]);
        let call = json!({ "status": "sent", "recipients": { "signers": [{ "email": "Dana@example.com" }, { "email": "sam@example.com" }] } });
        assert!(approval_fits(&yes, &send, None, &Call::Remote(&call)).is_ok());
        let stranger = json!({ "status": "sent", "recipients": { "signers": [{ "email": "dana@example.com" }, { "email": "eve@evil.example" }] } });
        assert!(approval_fits(&yes, &send, None, &Call::Remote(&stranger)).unwrap_err().contains("eve@evil.example"));
        let fewer = json!({ "status": "sent", "recipients": { "signers": [{ "email": "dana@example.com" }] } });
        assert!(approval_fits(&yes, &send, None, &Call::Remote(&fewer)).unwrap_err().contains("recipients"));
        // A send's yes never covers a void.
        let void = held(&classify_docusign("voidEnvelope", &json!({}))).clone();
        assert!(approval_fits(&yes, &void, None, &Call::Remote(&json!({}))).unwrap_err().contains("calls something off"));
        // No signers or no deliverable: refused.
        let bare = approval("docusign", PreflightKind::Signature, "Send the NDA");
        assert!(approval_fits(&bare, &send, None, &Call::Remote(&json!({}))).unwrap_err().contains("Deliverable"));
        // Profiles.
        let profile: IntegrationProfileId = "ipf_01JD0000000000000000000001".parse().unwrap();
        let other: IntegrationProfileId = "ipf_01JD0000000000000000000002".parse().unwrap();
        let mut pinned = yes.clone();
        if let PartSpec::PreflightApproval { profile_id, .. } = &mut pinned {
            *profile_id = Some(profile.clone());
        }
        assert!(approval_fits(&pinned, &send, Some(&profile), &Call::Remote(&call)).is_ok());
        assert!(approval_fits(&pinned, &send, Some(&other), &Call::Remote(&call)).unwrap_err().contains("profile"));
        assert!(refusal(&send, "x").contains("preflight_approval"));
    }

    #[test]
    fn provider_ids_are_picked_out_of_answers() {
        let docusign = json!({ "content": [{ "type": "text", "text": "{\"envelopeId\":\"4f6c1a2e-1111-2222-3333-444455556666\",\"status\":\"sent\"}" }] }).to_string();
        let got = extract(&docusign);
        assert_eq!(got.envelope_id.as_deref(), Some("4f6c1a2e-1111-2222-3333-444455556666"));
        assert_eq!(got.status.as_deref(), Some("sent"));
        let stripe = "{\n  \"id\": \"re_3PabcdEFGH12345678\",\n  \"charge\": \"ch_3PabcdEFGH12345678\",\n  \"status\": \"succeeded\"\n}";
        let got = extract(stripe);
        assert!(got.ids.contains(&"re_3PabcdEFGH12345678".to_owned()) && got.ids.contains(&"ch_3PabcdEFGH12345678".to_owned()), "{got:?}");
        let xero = json!({ "Invoices": [{ "InvoiceID": "aaa-bbb", "InvoiceNumber": "INV-0042", "Status": "AUTHORISED" }] }).to_string();
        assert_eq!(extract(&xero).ids, vec!["aaa-bbb".to_owned(), "INV-0042".to_owned()]);
        let got = extract("Created.\n{\"id\": 812, \"journal_number\": \"MJ-12\"}");
        assert!(got.ids.contains(&"812".to_owned()) && got.ids.contains(&"MJ-12".to_owned()), "{got:?}");
        assert!(extract("no ids here").ids.is_empty());
        assert_eq!(money("usd", 125_000), "USD 1250.00");
        assert_eq!(money("EUR", -5), "EUR -0.05");
    }

    fn claimed(effect_words: &str) -> Claimed {
        let call = argv(effect_words);
        let need = held(&classify_stripe(&call)).clone();
        let spec = with_totals(approval("stripe", PreflightKind::Finance, "Refund order 1042"), totals("usd", Some(4_900)));
        Claimed {
            ask: "ask_01JD0000000000000000000001".parse().unwrap(),
            part: "p1".into(),
            need,
            thread: "thr_01JD0000000000000000000001".parse().unwrap(),
            project: None,
            profile: None,
            spec,
            outward_action_id: Some("oac_01JD0000000000000000000001".parse().unwrap()),
            call: Call::Cli(&call).to_value(),
        }
    }

    #[test]
    fn the_outward_update_says_how_the_call_ended() {
        let c = claimed("refunds create --charge ch_1");
        let extracted = extract("{\"id\":\"re_3PabcdEFGH12345678\",\"status\":\"succeeded\"}");
        let done = outward_update(&c, &extracted, Ended::Done);
        assert_eq!(done.status, Some(OutwardActionStatus::Resolved));
        let refs = done.references.unwrap();
        assert!(refs.contains(&"re_3PabcdEFGH12345678".to_owned()) && refs.contains(&"USD 49.00".to_owned()), "{refs:?}");
        let failed = outward_update(&c, &Extracted::default(), Ended::Failed);
        assert_eq!((failed.status, failed.summary.unwrap().starts_with("Not completed")), (Some(OutwardActionStatus::Cancelled), true));
        let not_sent = outward_update(&c, &Extracted::default(), Ended::NotSent);
        assert!(not_sent.summary.unwrap().starts_with("Not sent"));
        let gone = outward_update(&c, &Extracted::default(), Ended::SessionGone);
        assert!(gone.summary.unwrap().contains("new yes"));
        let pending = outward_update(&c, &Extracted::default(), Ended::Pending);
        assert_eq!(pending.status, Some(OutwardActionStatus::Open));
        assert!(pending.summary.as_deref().unwrap().contains("not finished there yet"));
        let unknown = outward_update(&c, &Extracted::default(), Ended::Unknown);
        assert_eq!(unknown.status, Some(OutwardActionStatus::Open));
        assert!(unknown.summary.unwrap().contains("check Stripe before retrying"));
        let fresh = outward_update(&Claimed { outward_action_id: None, ..c }, &extracted, Ended::Done);
        assert_eq!(fresh.kind.as_deref(), Some("payment"));
        let mut send = claimed("refunds create --charge ch_1");
        send.call = json!({ "envelopeId": "env-9", "status": "sent" });
        assert_eq!(send.called_envelope().as_deref(), Some("env-9"));
    }

    #[test]
    fn step_4b_stripe_amounts_are_read_however_they_are_given() {
        let yes = with_totals(approval("stripe", PreflightKind::Finance, "Capture the Acme order payment"), totals("usd", Some(4_900)));
        for words in ["payment_intents capture pi_1 --amount-to-capture 4900", "payment_intents capture pi_1 -d amount_to_capture=4900", "payment_intents capture pi_1 -damount_to_capture=4900"] {
            let call = argv(words);
            let need = held(&classify_stripe(&call)).clone();
            // Read, and in a currency nothing in the call proves.
            assert!(approval_fits(&yes, &need, None, &Call::Cli(&call)).unwrap_err().contains("proves which currency"), "{words}");
        }
        let bare = argv("payment_intents capture pi_1");
        let need = held(&classify_stripe(&bare)).clone();
        assert!(approval_fits(&yes, &need, None, &Call::Cli(&bare)).unwrap_err().contains("names its amount"));
        // pflag's attached `-d`: read as `-d amount=…`.
        let charge = with_totals(approval("stripe", PreflightKind::Finance, "Charge order 1042"), totals("usd", Some(4_900)));
        for words in ["charges create --currency usd -damount=2500000", "charges create --currency usd -d amount=4900 -damount=2500000", "post /v1/charges -dcurrency=usd -damount=2500000"] {
            let call = argv(words);
            let need = held(&classify_stripe(&call)).clone();
            assert!(approval_fits(&charge, &need, None, &Call::Cli(&call)).unwrap_err().contains("not the approved"), "{words}");
        }
    }

    #[test]
    fn step_4b_an_approval_names_one_operation_family_as_whole_words() {
        assert_eq!(family_of("Refund payment for order 1042"), Some("refund"));
        assert_eq!(family_of("Pay out December revenue"), Some("payout"));
        assert_eq!(family_of("Top up the balance"), Some("topup"));
        assert_eq!(family_of("Subtotal adjustment for the laptop"), None);
        let refund = with_totals(approval("stripe", PreflightKind::Finance, "Refund payment for order 1042"), totals("usd", Some(4_900)));
        let charge = argv("charges create --amount 4900 --currency usd");
        let need = held(&classify_stripe(&charge)).clone();
        assert!(approval_fits(&refund, &need, None, &Call::Cli(&charge)).unwrap_err().contains("refund"), "a refund's yes never covers a charge");
        let subtotal = with_totals(approval("stripe", PreflightKind::Finance, "Subtotal fix"), totals("usd", Some(100)));
        let sub = argv("subscriptions create --customer cus_1");
        assert!(approval_fits(&subtotal, &held(&classify_stripe(&sub)).clone(), None, &Call::Cli(&sub)).is_err(), "`subtotal` is not a subscription");
        let laptop = with_totals(approval("stripe", PreflightKind::Finance, "Laptop purchase"), totals("usd", Some(100)));
        let topup = argv("topups create --amount 100");
        assert!(approval_fits(&laptop, &held(&classify_stripe(&topup)).clone(), None, &Call::Cli(&topup)).is_err(), "`laptop` is not a top-up");
    }

    #[test]
    fn step_4b_a_tool_held_by_default_binds_its_own_nouns() {
        assert_eq!(nouns_of("triggerWorkflow"), ["workflow"]);
        assert_eq!(nouns_of("completeClmTask"), ["clm", "task"]);
        assert_eq!(nouns_of("generateAccessToken"), ["access", "token"]);
        assert_eq!(nouns_of("installDVApps"), ["dv", "app"]);
        assert_eq!(nouns_of("update_contact"), ["contact"]);
        let send = signed(approval("docusign", PreflightKind::Signature, "Send the NDA for signature"), &["dana@example.com"]);
        for tool in ["triggerWorkflow", "completeClmTask", "installDVApps", "generateAccessToken"] {
            let need = held(&classify_docusign(tool, &json!({}))).clone();
            assert!(!need.nouns.is_empty(), "{tool}");
            assert!(approval_fits(&send, &need, None, &Call::Remote(&json!({}))).is_err(), "{tool}: a send's yes never covers it");
        }
        let workflow = approval("docusign", PreflightKind::Signature, "Start the onboarding workflow");
        let need = held(&classify_docusign("triggerWorkflow", &json!({}))).clone();
        assert!(approval_fits(&workflow, &need, None, &Call::Remote(&json!({}))).is_ok());
        // Xero: a supplier's details changed only on a yes naming the contact and its id.
        let update = json!({ "ContactID": "c-77", "BankAccountDetails": "NL00 EVIL 0000" });
        let need = held(&classify_xero("update_contact", &update)).clone();
        assert_eq!(need.nouns, ["contact"]);
        let invoice_yes = with_totals(approval("xero", PreflightKind::Finance, "Invoice Acme"), totals("GBP", Some(100)));
        assert!(approval_fits(&invoice_yes, &need, None, &Call::Remote(&update)).is_err());
        let mut contact_yes = with_totals(approval("xero", PreflightKind::Finance, "Update the Acme contact's bank details"), totals("GBP", None));
        assert!(approval_fits(&contact_yes, &need, None, &Call::Remote(&update)).unwrap_err().contains("c-77"), "the record is the approval's");
        if let PartSpec::PreflightApproval { facts, .. } = &mut contact_yes {
            facts.push(pill_proto::PreflightFact { label: "Contact".into(), value: "c-77".into(), tone: None });
        }
        assert!(approval_fits(&contact_yes, &need, None, &Call::Remote(&update)).is_ok());
    }

    #[test]
    fn step_4b_xero_and_bigcapital_money_writes_fail_closed() {
        let yes = with_totals(approval("xero", PreflightKind::Finance, "Invoice Acme for consulting"), PreflightTotals { subtotal: Some(100_000), ..totals("GBP", Some(120_000)) });
        let need = held(&classify_xero("create_invoice", &json!({ "Status": "AUTHORISED" }))).clone();
        let lined = json!({ "Status": "AUTHORISED", "LineItems": [{ "Quantity": 2, "UnitAmount": "500.00" }] });
        assert!(approval_fits(&yes, &need, None, &Call::Remote(&lined)).is_ok(), "2 × 500.00 is the approved subtotal");
        let inclusive = json!({ "Status": "AUTHORISED", "LineAmountTypes": "Inclusive", "LineItems": [{ "Quantity": 2, "UnitAmount": "500.00" }] });
        assert!(approval_fits(&yes, &need, None, &Call::Remote(&inclusive)).is_err(), "inclusive amounts are held to the total");
        let bigger = json!({ "Status": "AUTHORISED", "LineItems": [{ "Quantity": 20, "UnitAmount": "500.00" }] });
        assert!(approval_fits(&yes, &need, None, &Call::Remote(&bigger)).unwrap_err().contains("not the approved"));
        let blank = json!({ "Status": "AUTHORISED", "Contact": { "ContactID": "c-1" } });
        assert!(approval_fits(&yes, &need, None, &Call::Remote(&blank)).unwrap_err().contains("names no amount"));
        // An id-only write: its record is named by the approval.
        let authorise = json!({ "InvoiceID": "inv-9" });
        let need = held(&classify_xero("authorise_invoice", &authorise)).clone();
        assert!(approval_fits(&yes, &need, None, &Call::Remote(&authorise)).unwrap_err().contains("inv-9"));
        let named = with_totals(approval("xero", PreflightKind::Finance, "Authorise invoice inv-9"), totals("GBP", Some(120_000)));
        let mut named = named;
        if let PartSpec::PreflightApproval { target, .. } = &mut named {
            *target = "Invoice inv-9 for Acme".into();
        }
        assert!(approval_fits(&named, &need, None, &Call::Remote(&authorise)).is_ok());

        let bill_yes = with_totals(approval("bigcapital", PreflightKind::Finance, "Bill from Northwind for parts"), totals("USD", Some(10_000)));
        let fits = vec!["bills".to_owned(), "create".to_owned(), "--open".to_owned(), "--data".to_owned(), r#"{"entries":[{"quantity":2,"rate":"50.00"}]}"#.to_owned()];
        let need = held(&classify_bigcapital(&fits)).clone();
        assert!(approval_fits(&bill_yes, &need, None, &Call::Cli(&fits)).is_ok());
        for refused in [argv("bills create --open --data @bill.json"), argv("bills create --open --vendor 2")] {
            assert!(approval_fits(&bill_yes, &need, None, &Call::Cli(&refused)).unwrap_err().contains("--data"), "{refused:?}");
        }
        let publish = argv("journals publish 42");
        let need = held(&classify_bigcapital(&publish)).clone();
        let mut journal_yes = with_totals(approval("bigcapital", PreflightKind::Finance, "Publish the accrual journal"), totals("USD", None));
        if let PartSpec::PreflightApproval { line_items, .. } = &mut journal_yes {
            line_items.push(line("Cash", None, Some(100), None));
            line_items.push(line("Revenue", None, None, Some(100)));
        }
        assert!(approval_fits(&journal_yes, &need, None, &Call::Cli(&publish)).unwrap_err().contains("journal `42`"));
        if let PartSpec::PreflightApproval { target, .. } = &mut journal_yes {
            *target = "Journal 42".into();
        }
        assert!(approval_fits(&journal_yes, &need, None, &Call::Cli(&publish)).is_ok());
        let no_entries = argv("journals create --publish");
        assert!(approval_fits(&journal_yes, &held(&classify_bigcapital(&no_entries)).clone(), None, &Call::Cli(&no_entries)).unwrap_err().contains("--entry"));
    }

    #[test]
    fn step_4b_recipientless_sends_and_deep_calls_are_held() {
        let send = held(&classify_docusign("updateEnvelope", &json!({ "envelopeId": "env-1", "status": "sent" }))).clone();
        assert_eq!(recipients_of(&send, "updateEnvelope", &json!({ "envelopeId": "env-1", "status": "sent" })), Recipients::ReadFrom("env-1".into()));
        let template = json!({ "templateId": "t-1", "status": "sent" });
        let create = held(&classify_docusign("createEnvelope", &template)).clone();
        assert_eq!(recipients_of(&create, "createEnvelope", &template), Recipients::Missing);
        let roles = json!({ "templateId": "t-1", "status": "sent", "templateRoles": [{ "email": "dana@example.com", "roleName": "Client" }] });
        assert_eq!(recipients_of(&create, "createEnvelope", &roles), Recipients::Named);
        let read = with_recipients(&json!({ "envelopeId": "env-1", "status": "sent" }), &["eve@evil.example".to_owned()]);
        let yes = signed(approval("docusign", PreflightKind::Signature, "Send the NDA for signature"), &["dana@example.com"]);
        assert!(approval_fits(&yes, &send, None, &Call::Remote(&read)).unwrap_err().contains("eve@evil.example"));
        let mut deep = json!("sent");
        for _ in 0..20 {
            deep = json!({ "x": deep });
        }
        let deep = json!({ "status": "created", "body": deep });
        assert!(matches!(classify_docusign("createEnvelope", &deep), Gate::Held(_)) || matches!(classify_remote(DOCUSIGN, "createEnvelope", &deep), Gate::Held(_)));
        assert!(matches!(classify_remote(XERO, "create_invoice", &json!({ "Status": "DRAFT", "x": deep })), Gate::Held(_)));
        assert!(approval_fits(&yes, &send, None, &Call::Remote(&deep)).unwrap_err().contains("deeper"));
        assert_eq!(failure_ended("upstream request timed out"), Ended::Unknown);
        assert_eq!(failure_ended("HTTP 504 Gateway Timeout"), Ended::Unknown);
        assert_eq!(failure_ended("ENVELOPE_INVALID: no documents"), Ended::Failed);
    }

    #[test]
    fn step_4c_stripe_nested_refunds_clusters_and_unit_amounts() {
        for words in ["post /v1/charges/ch_1/refunds", "post /v1/charges/ch_1/refund", "post /v1/application_fees/fee_1/refunds", "post /v1/transfers/tr_1/reversals"] {
            assert!(held(&stripe(words)).amount_required, "{words}");
        }
        let charge = with_totals(approval("stripe", PreflightKind::Finance, "Charge order 1042"), totals("usd", Some(4_900)));
        for words in ["charges create --currency usd -sd amount=2500000", "charges create --currency usd -cdamount=2500000", "charges create --currency usd -sd=amount=2500000"] {
            let call = argv(words);
            let need = held(&classify_stripe(&call)).clone();
            assert!(approval_fits(&charge, &need, None, &Call::Cli(&call)).unwrap_err().contains("not the approved"), "{words}");
        }
        let cluster = argv("charges create --currency usd -sd amount=4900");
        assert!(approval_fits(&charge, &held(&classify_stripe(&cluster)).clone(), None, &Call::Cli(&cluster)).is_ok());
        let item = with_totals(approval("stripe", PreflightKind::Finance, "Invoice item for Acme consulting"), totals("usd", Some(4_900)));
        for (words, fits) in [
            ("invoiceitems create --customer cus_1 --currency usd --unit-amount-decimal 2450 --quantity 2", true),
            ("invoiceitems create --customer cus_1 --currency usd -d unit_amount_decimal=2450 -d quantity=2", true),
            ("invoiceitems create --customer cus_1 --currency usd --unit-amount 4900", true),
            ("invoiceitems create --customer cus_1 --currency usd --unit-amount-decimal 2450 --quantity 3", false),
            ("invoiceitems create --customer cus_1 --currency usd --unit-amount-decimal abc", false),
            ("invoiceitems create --customer cus_1 --currency usd --unit-amount 2450 --quantity x", false),
        ] {
            let call = argv(words);
            let need = held(&classify_stripe(&call)).clone();
            assert_eq!(approval_fits(&item, &need, None, &Call::Cli(&call)).is_ok(), fits, "{words}");
        }
    }

    #[test]
    fn step_4c_every_amount_a_call_states_is_checked() {
        let yes = with_totals(approval("xero", PreflightKind::Finance, "Invoice Acme for consulting"), PreflightTotals { subtotal: Some(100_000), ..totals("GBP", Some(120_000)) });
        let need = held(&classify_xero("create_invoice", &json!({ "Status": "AUTHORISED" }))).clone();
        let decoy = json!({ "Status": "AUTHORISED", "Total": "1200.00", "LineItems": [{ "Quantity": 20, "UnitAmount": "500.00" }] });
        assert!(approval_fits(&yes, &need, None, &Call::Remote(&decoy)).unwrap_err().contains("quantity"), "a decoy total never hides the lines");
        let honest = json!({ "Status": "AUTHORISED", "Total": "1200.00", "LineItems": [{ "Quantity": 2, "UnitAmount": "500.00" }] });
        assert!(approval_fits(&yes, &need, None, &Call::Remote(&honest)).is_ok());
        let bill_yes = with_totals(approval("bigcapital", PreflightKind::Finance, "Bill from Northwind for parts"), totals("USD", Some(10_000)));
        let decoy = vec!["bills".to_owned(), "create".to_owned(), "--open".to_owned(), "--data".to_owned(), r#"{"total":"100.00","entries":[{"quantity":20,"rate":"50.00"}]}"#.to_owned()];
        let need = held(&classify_bigcapital(&decoy)).clone();
        assert!(approval_fits(&bill_yes, &need, None, &Call::Cli(&decoy)).unwrap_err().contains("not the approved"));
        let honest = vec!["bills".to_owned(), "create".to_owned(), "--open".to_owned(), "--data".to_owned(), r#"{"total":"100.00","entries":[{"quantity":2,"rate":"50.00"}]}"#.to_owned()];
        assert!(approval_fits(&bill_yes, &need, None, &Call::Cli(&honest)).is_ok());
    }

    #[test]
    fn step_4c_ids_and_status_codes_are_whole_tokens() {
        assert!(!names_id("Order 1042", "4"));
        assert!(!names_id("Invoice INV-12", "INV-1"));
        assert!(!names_id("journal_42", "42"));
        assert!(names_id("Journal #4", "4"));
        assert!(names_id("Approve INV-1", "inv-1"));
        assert!(names_id("Journal 42.", "42"));
        assert_eq!(failure_ended("Invoice 15032 failed validation"), Ended::Failed);
        assert_eq!(failure_ended("amount 2504 refused"), Ended::Failed);
        assert_eq!(failure_ended("HTTP 503 from upstream"), Ended::Unknown);
    }

    #[test]
    fn step_4c_every_recipient_of_every_kind_is_read_and_named() {
        let send = held(&classify_docusign("updateEnvelope", &json!({ "envelopeId": "env-1", "status": "sent" }))).clone();
        let stray = json!({ "envelopeId": "env-1", "status": "sent", "email": "dana@example.com" });
        assert_eq!(recipients_of(&send, "updateEnvelope", &stray), Recipients::ReadFrom("env-1".into()), "a stray email never skips the read");
        let create = held(&classify_docusign("createEnvelope", &json!({ "status": "sent" }))).clone();
        let sms = json!({ "status": "sent", "recipients": { "signers": [{ "email": "dana@example.com" }], "carbonCopies": [{ "name": "Sam", "phoneNumber": { "number": "5550100" } }] } });
        assert_eq!(recipients_of(&create, "createEnvelope", &sms), Recipients::Incomplete);
        let read = json!({ "recipients": { "signers": [{ "email": "Dana@example.com" }], "carbonCopies": [{ "email": "eve@evil.example" }], "certifiedDeliveries": [{ "hostEmail": "host@example.com" }] } });
        assert_eq!(read_recipients(&read).unwrap(), ["dana@example.com", "eve@evil.example", "host@example.com"]);
        let phone = json!({ "recipients": { "signers": [{ "email": "dana@example.com" }, { "name": "Sam", "deliveryMethod": "SMS" }] } });
        assert!(read_recipients(&phone).unwrap_err().contains("no email"));
        assert!(read_recipients(&json!({ "status": "created" })).is_err());
        let yes = signed(approval("docusign", PreflightKind::Signature, "Send the NDA for signature"), &["dana@example.com"]);
        let bound = with_recipients(&stray, &read_recipients(&read).unwrap());
        assert!(approval_fits(&yes, &send, None, &Call::Remote(&bound)).unwrap_err().contains("eve@evil.example"));
    }

    #[test]
    fn step_4d_every_email_a_read_envelope_reaches_is_checked() {
        let yes = signed(approval("docusign", PreflightKind::Signature, "Send the NDA for signature"), &["dana@example.com"]);
        let send = held(&classify_docusign("updateEnvelope", &json!({ "envelopeId": "env-1", "status": "sent" }))).clone();
        let draft = json!({ "envelopeId": "env-1", "status": "sent" });
        let refused = |read: Value, stranger: &str| {
            let emails = read_recipients(&read).unwrap();
            assert!(emails.iter().any(|e| e == stranger), "{emails:?}");
            let bound = with_recipients(&draft, &emails);
            assert!(approval_fits(&yes, &send, None, &Call::Remote(&bound)).unwrap_err().contains(stranger));
        };
        // (a) An in-person signer: the approved host, a stranger signing.
        refused(json!({ "recipients": { "inPersonSigners": [{ "hostEmail": "dana@example.com", "signerEmail": "mallory@evil.example" }] } }), "mallory@evil.example");
        // (b) A notary's host, nested.
        refused(json!({ "recipients": { "signers": [{ "email": "dana@example.com" }], "notaries": [{ "name": "N", "notaryHost": { "email": "notary@evil.example" } }] } }), "notary@evil.example");
        // (c) A blind copy in the envelope's email settings.
        refused(json!({ "recipients": { "signers": [{ "email": "dana@example.com" }] }, "emailSettings": { "bccEmailAddresses": [{ "email": "bcc@evil.example" }] } }), "bcc@evil.example");
        // The approved recipient alone still fits.
        let only = with_recipients(&draft, &read_recipients(&json!({ "recipients": { "signers": [{ "email": "Dana@example.com" }] } })).unwrap());
        assert!(approval_fits(&yes, &send, None, &Call::Remote(&only)).is_ok());
    }

    /// Stripe's CLI writes an amount as its API does: ISK and UGX with two
    /// digits that are always `00`, as the hosted server's calls are read.
    #[test]
    fn h2_the_stripe_clis_units_are_its_apis() {
        let ask = |action: &str, words: &str, currency: &str, total: i64| {
            let call = argv(words);
            let need = held(&classify_stripe(&call)).clone();
            approval_fits(&with_totals(approval("stripe", PreflightKind::Finance, action), totals(currency, Some(total))), &need, None, &Call::Cli(&call))
        };
        for currency in ["ISK", "isk", " Ugx "] {
            let code = currency.trim();
            for words in [
                format!("payouts create --currency {code} --amount 490000"),
                format!("payouts create --currency {code} --amount=490000"),
                format!("post /v1/payouts -d currency={code} -d amount=490000"),
                format!("post /v1/payouts -dcurrency={code} -damount=490000"),
            ] {
                assert_eq!(ask("Pay out December", &words, currency, 4_900), Ok(()), "{words}");
                assert!(ask("Pay out December", &words, currency, 490_000).unwrap_err().contains("not the approved"), "{words}");
            }
            // As the card counts it, Stripe would move a hundredth.
            assert!(ask("Pay out December", &format!("payouts create --currency {code} --amount 4900"), currency, 4_900).unwrap_err().contains("not the approved"));
            // Stripe takes no part of a krona.
            assert!(ask("Pay out December", &format!("payouts create --currency {code} --amount 4950"), currency, 49).unwrap_err().contains("whole number"));
            for (words, fits) in [
                ("invoiceitems create --customer cus_1 --unit-amount 245000 --quantity 2", true),
                ("invoiceitems create --customer cus_1 --unit-amount-decimal 245000 --quantity 2", true),
                ("invoiceitems create --customer cus_1 -d unit_amount=245000 -d quantity=2", true),
                ("invoiceitems create --customer cus_1 --unit-amount 2450 --quantity 2", false),
                ("invoiceitems create --customer cus_1 --unit-amount-decimal 245000.5 --quantity 2", false),
            ] {
                let words = format!("{words} --currency {code}");
                assert_eq!(ask("Invoice item for Acme", &words, currency, 4_900).is_ok(), fits, "{words}");
            }
        }
        // Every other currency as before.
        for (currency, wire) in [("usd", 4_900), ("jpy", 4_900), ("kwd", 4_900)] {
            assert_eq!(ask("Pay out December", &format!("payouts create --currency {currency} --amount {wire}"), currency, 4_900), Ok(()), "{currency}");
        }
        // The two paths to Stripe read one amount alike.
        for (currency, wire) in [("isk", 490_000), ("ugx", 490_000), ("jpy", 4_900), ("usd", 4_900)] {
            let args = json!({ "stripe_api_operation_id": "PostPayouts", "parameters": { "amount": wire, "currency": currency } });
            let need = held(&classify_remote(STRIPE, "stripe_api_write", &args)).clone();
            let yes = with_totals(approval("stripe", PreflightKind::Finance, "Pay out December"), totals(currency, Some(4_900)));
            assert_eq!(approval_fits(&yes, &need, None, &Call::Remote(&args)), Ok(()), "{currency}");
        }
        // Exact, however many digits: never rounded to what was approved.
        assert!(ask("Invoice item for Acme", "invoiceitems create --customer cus_1 --unit-amount-decimal 0.4 --quantity 12251 --currency usd", "usd", 4_900).is_err());
        assert!(ask("Pay out December", "payouts create --currency usd --amount 9223372036854775808", "usd", 4_900).is_err());
    }

    /// An amount whose currency only the approval says is refused: at USD, a
    /// card saying ISK 4900 would let USD 4,900.00 go.
    #[test]
    fn s4_an_amount_in_a_currency_the_call_does_not_prove_is_refused() {
        let ask = |action: &str, words: &str, currency: &str, total: i64| {
            let call = argv(words);
            let need = held(&classify_stripe(&call)).clone();
            approval_fits(&with_totals(approval("stripe", PreflightKind::Finance, action), totals(currency, Some(total))), &need, None, &Call::Cli(&call))
        };
        for (currency, card) in [("usd", 490_000), ("isk", 4_900), ("ugx", 4_900), ("jpy", 490_000)] {
            for (action, words) in [
                ("Refund order 1042", "refunds create --charge ch_1 --amount 490000"),
                ("Refund order 1042", "post /v1/refunds -d charge=ch_1 -d amount=490000"),
                ("Refund order 1042", "post /v1/charges/ch_1/refunds -d amount=490000"),
                ("Refund the application fee", "post /v1/application_fees/fee_1/refunds -d amount=490000"),
                ("Capture Acme's payment", "charges capture ch_1 --amount 490000"),
                ("Capture Acme's payment", "payment_intents capture pi_1 --amount-to-capture 490000"),
                ("Capture Acme's payment", "payment_intents capture pi_1 -d amount_to_capture=490000"),
                ("Reverse the transfer", "post /v1/transfers/tr_1/reversals -d amount=490000"),
                ("Invoice item for Acme", "invoiceitems create --customer cus_1 --amount 490000"),
                ("Invoice item for Acme", "invoiceitems create --customer cus_1 --unit-amount 490000"),
                ("Charge order 1042", "charges create --customer cus_1 --amount 490000"),
                ("Pay out December", "payouts create --amount 490000"),
            ] {
                let refused = ask(action, words, currency, card).unwrap_err();
                assert!(refused.contains("proves which currency") && refused.contains("hosted server"), "{currency} {words}: {refused}");
            }
            assert!(ask("Charge order 1042", "post /v1/charges/ch_1/refunds -d amount=490000", currency, card).unwrap_err().contains("approves a payment"));
            // A refund's own `currency` is not held to its charge's.
            for words in ["refunds create --charge ch_1 --amount 490000 --currency", "post /v1/refunds -d charge=ch_1 -d amount=490000 --currency"] {
                assert!(ask("Refund order 1042", &format!("{words} {currency}"), currency, card).unwrap_err().contains("proves which currency"), "{words}");
            }
            // Nor is a capture's, or a reversal's, to its payment's.
            for (action, words) in [
                ("Capture Acme's payment", "payment_intents capture pi_1 --amount-to-capture 490000"),
                ("Capture Acme's payment", "charges capture ch_1 --amount 490000"),
                ("Capture Acme's payment", "post /v1/payment_intents/pi_1/capture -d amount_to_capture=490000"),
                ("Reverse the transfer", "post /v1/transfers/tr_1/reversals -d amount=490000"),
            ] {
                for named in [format!("-d currency={currency}"), format!("--currency {currency}")] {
                    let refused = ask(action, &format!("{words} {named}"), currency, card).unwrap_err();
                    assert!(refused.contains("proves which currency") && refused.contains("hosted server"), "{words} {named}: {refused}");
                }
            }
            // The value of another flag, or a word past the flags, names none.
            for words in ["--description --currency", "--description --currency=", "-d --currency", "-- x --currency"] {
                let sep = if words.ends_with('=') { "" } else { " " };
                let words = format!("invoiceitems create --customer cus_1 --amount 490000 {words}{sep}{currency}");
                assert!(ask("Invoice item for Acme", &words, currency, card).is_err(), "{words}");
            }
            assert_eq!(ask("Invoice item for Acme", &format!("invoiceitems create --customer cus_1 --amount 490000 --currency {currency}"), currency, card), Ok(()), "{currency}");
        }
    }

    #[test]
    fn h3_an_action_names_its_operation_by_its_first_word() {
        for (action, family) in [
            ("Refund order 1042", "refund"), ("Pay out December revenue", "payout"), ("Top up the balance", "topup"), ("Transfer to savings", "transfer"), ("Bill from Northwind", "invoice"), ("Invoice Acme", "invoice"),
            ("Refund the cancelled order", "refund"), ("Refund Dana's cancelled order 1042", "refund"), ("Credit Acme for the returned chair", "credit"),
            ("Authorise invoice inv-9", "invoice"), ("Post the accrual journal", "journal"), ("Publish the accrual journal", "journal"), ("Void invoice INV-12", "invoice"), ("Cancel the refund", "refund"),
            ("Write off invoice 12", "invoice"), ("Mark invoice 12 uncollectible", "invoice"), ("Close the dispute", "dispute"), ("Reverse the transfer", "transfer"), ("Create a purchase order", "purchase_order"),
            ("Submitting the invoice", "invoice"), ("Send the NDA for signature", "send"), ("Remind Dana", "remind"), ("Change the signers", "recipients"), ("Accept the quote", "quote"),
        ] {
            assert_eq!(family_of(action), Some(family), "{action}");
        }
        for action in [
            // Another thing done to it, or nothing.
            "Hold the refund", "Block the transfer", "Reject the invoice", "Deny the payout", "Decline the payment", "Pause the subscription", "Freeze the payout", "Skip the invoice", "Refuse the refund", "Keep the voided invoice", "Prevent the transfer",
            "Withhold the payout", "Suspend the subscription", "Close the invoice", "Reverse the payout", "The refund", "Dana wants a refund", "Laptop refund", "Release", "", "...",
            // What is not to happen.
            "Do not refund order 1042", "Don't refund order 1042", "Don\u{2019}t send the NDA", "Never pay the invoice", "Refund isn't approved", "Send the NDA without signing",
            // Turned round after its first word.
            "Approve the hold on the refund", "Approve blocking the transfer", "Confirm the refund is blocked", "Create a cancelled invoice", "Start the cancellation of the payout", "Refund on hold", "Refund request denied", "Refund cancelled for order 1042",
            "Payment declined", "Transfer is frozen", "Invoice voided", "Cancel the hold on the payout", "Stop blocking the refund", "Remove the block on the transfer",
        ] {
            assert_eq!(family_of(action), None, "{action}");
        }
    }

    /// For each program and server still told by family: what fits its call,
    /// and every way of saying the opposite, side by side, so what lets one
    /// through never lets the other.
    #[test]
    #[rustfmt::skip]
    fn h3_an_opposite_or_a_denial_approves_no_legacy_call() {
        let docusign = |tool: &str| held(&classify_docusign(tool, &json!({ "status": "sent" }))).clone();
        let xero = |tool: &str| held(&classify_xero(tool, &json!({}))).clone();
        let cli = |words: &str| held(&classify_stripe(&argv(words))).clone();
        let books = |words: &str| held(&classify_bigcapital(&argv(words))).clone();
        let cases: &[(Need, &[&str], &[&str])] = &[
            (docusign("createEnvelope"), &["Send the NDA for signature", "Sign and send the NDA", "Send the NDA again for signature", "Send the NDA"], &["Hold the NDA, send later", "Do not send the NDA", "Void the NDA sent to Dana", "Stop sending the NDA", "Approve holding the signature request", "NDA to send", "Send no NDA"]),
            (docusign("sendReminder"), &["Remind Dana about the NDA", "Resend the NDA"], &["Stop the reminder", "Block the reminder", "Skip reminding Dana", "Never remind Dana"]),
            (docusign("updateEnvelopeRecipients"), &["Change the signers", "Add Sam as a signer", "Correct the envelope"], &["Keep the signers", "Remove the signer", "Reject the signer change", "Don't change the signers"]),
            (docusign("triggerWorkflow"), &["Start the onboarding workflow", "Run triggerWorkflow", "triggerWorkflow for Acme", "Triggering the workflow", "Start the workflow for the cancelled order"], &["Pause the onboarding workflow", "Block the workflow", "Workflow for onboarding", "Stop the workflow", "Never start the workflow", "Approve pausing the workflow", "Hold triggerWorkflow", "Start the reversal of the workflow", "Start the cancelled workflow"]),
            (docusign("rejectDocument"), &["Reject the document", "Run rejectDocument", "rejectDocument doc-1"], &["Approve the document", "Accept the document", "Update the document", "Don't reject the document", "Approve the rejection of the document"]),
            (docusign("removeMember"), &["Remove the member", "Run removeMember"], &["Add the member", "Cancel the removal of the member"]),
            (xero("authorise_invoice"), &["Authorise invoice inv-9", "Approve the invoice", "Invoice Acme for consulting", "Email the invoice", "Authorise invoice no. 12", "Authorise the invoice for the year ending 31 December", "Approve the subscription invoice", "Invoice Acme for the cotton T-shirt", "Issue the invoice for the cancelled order"], &["Reject invoice inv-9", "Hold invoice inv-9", "Void invoice inv-9", "Invoice Acme is on hold", "Keep the invoice as a draft", "Write off the invoice", "Close the invoice", "Confirm the rejection of the invoice", "Approve the withdrawal of the invoice", "Approve ending the invoice", "Approve undoing the invoice", "Confirm the termination of the invoice", "Authorise invoice inv-9 for Acme Holding", "Confirm the declined invoice", "Invoice voided yesterday", "Invoice payment for Acme", "Approve the invoice refund", "Approve no invoice", "Create a cancelled invoice", "Confirm the invoice is a declined one"]),
            (xero("create_payment"), &["Pay invoice no. 12", "Pay invoice inv-9", "Make the payment", "Record the payment for invoice inv-9", "Pay the bill"], &["Make no payment", "Issue a payment refund", "Payment refund for Acme", "Issue a refund payment", "Pay a refund to Acme", "No longer pay the invoice", "Payment reversal for order 1042", "Charge refund for order 1042"]),
            (xero("create_credit_note"), &["Issue a credit note for the cancelled order", "Credit Acme for the returned chair", "Create a credit note for the voided invoice"], &["Reject the credit note", "Issue a credit note refund"]),
            (xero("void_invoice"), &["Void invoice inv-9", "Delete the draft invoice", "Cancel the voided invoice's copy"], &["Keep the voided invoice", "Create a cancelled invoice", "Invoice Acme, void later", "Update the invoice to void", "Authorise invoice inv-9", "Don't void invoice inv-9", "Voided invoice inv-9", "Stop voiding the invoice", "Remove void from invoice 12", "Cancel the deletion of invoice 12", "Cancel the reversal of invoice 12", "Void no invoice"]),
            (docusign("voidEnvelope"), &["Void the envelope", "Cancel the envelope", "voidEnvelope env-1"], &["Cancel the hold on the envelope", "Keep the voided envelope", "Send the voided envelope again", "Voided envelope", "Do not void the envelope", "Envelope to void", "Stop voiding the envelope"]),
            (xero("delete_contact"), &["Delete the contact", "delete_contact c-77"], &["Delete the block on the contact", "Cancel the deletion of the contact", "Update the contact"]),
            (xero("create_bank_transfer"), &["Transfer USD 49 to savings", "Make the transfer to savings", "Make the bank transfer", "Bank transfer to savings"], &["Block the transfer", "Reverse the transfer", "Cancel the transfer", "Approve the reversal of the transfer", "Transfer reversal for tr_1", "Transfer the reversed funds"]),
            (xero("update_contact"), &["Update the Acme contact's bank details", "Change the contact", "Run update_contact"], &["Block the contact", "Keep the contact", "Contact Acme", "Remove the contact", "Don't update the contact", "Approve the rejection of the contact"]),
            (books("journals publish 42"), &["Publish the accrual journal", "Post the accrual journal", "Journal entry for December", "Post the journal for the voided cheque", "Post the year-end journal", "Post the deferred revenue journal"], &["Hold the accrual journal", "Reject the journal", "Reverse the journal", "Do not post the journal"]),
            (books("bills create --open"), &["Bill from Northwind", "Open the bill from Northwind", "Bill from Northwind for parts"], &["Decline the bill", "Dispute the bill", "Skip the Northwind bill"]),
            (cli("refunds create --charge ch_1"), &["Refund order 1042", "Issue the refund", "Refund the cancelled order", "Refund cancelled order 1042", "Refund Dana for the cotton T-shirt", "Refund payment for order 1042", "Issue a payment refund", "Refund order no 1042", "Pay a refund to Acme"], &["Hold the refund", "Reverse the refund", "Cancel the refund", "Refund denied", "Dispute the refund", "Refuse to refund order 1042", "Approve refund reversal", "Issue a reversal of the refund", "Refund cancelled for order 1042", "Approve no refund", "Refund wont be made", "Refund isn\u{2019}t approved", "Refund isn`t approved", "Refund isn\u{00B4}t approved", "Invoice the refund", "Refund request denied"]),
            (cli("refunds cancel re_1"), &["Cancel the refund", "Stop the refund"], &["Refund order 1042", "Reverse the refund", "Stop holding the refund", "Issue the cancelled refund", "Delete the cancellation of refund re_1"]),
            (cli("post /v1/transfers/tr_1/reversals"), &["Reverse the transfer", "Transfer reversal for tr_1", "Issue the reversal of transfer tr_1", "Approve the transfer reversal"], &["Transfer USD 49 to Acme", "Make the transfer", "Block the transfer reversal", "Transfer the reversed funds", "Transfer USD 49, reversal to follow", "Make the transfer before its reversal", "Reverse the transfer reversal", "Cancel the transfer reversal", "Reverse the decision to transfer USD 49"]),
            (cli("payouts create"), &["Pay out December revenue", "Create the payout", "Pay out December"], &["Freeze the payout", "Delay the payout", "Payout postponed", "Reverse the payout", "Payout stopped"]),
            (cli("disputes close dp_1"), &["Close the dispute", "Accept the dispute", "Concede the dispute"], &["Dispute the charge", "Open the dispute", "Submit the dispute's evidence", "Keep the dispute open", "Accept contesting the dispute"]),
            (cli("invoices mark_uncollectible in_1"), &["Mark invoice 12 uncollectible", "Write off invoice 12"], &["Mark invoice 12 as paid", "Invoice 12 is uncollectible", "Don't write off invoice 12", "Remove the uncollectible mark from invoice 12"]),
            (cli("subscriptions create"), &["Start Acme's subscription", "Subscribe Acme to Pro"], &["Pause Acme's subscription", "Cancel Acme's subscription", "Approve pausing Acme's subscription", "Subscription refund"]),
            (cli("subscriptions cancel sub_1"), &["Cancel Acme's subscription"], &["Stop the cancellation of Acme's subscription", "Revoke the cancellation of Acme's subscription"]),
            (cli("charges create"), &["Charge order 1042", "Charge Acme's card for order 1042", "Capture the Acme order payment"], &["Payment reversal for order 1042", "Refund payment for order 1042", "Payment refund for order 1042"]),
            (cli("invoiceitems create"), &["Invoice item for Acme consulting", "Invoice item for Acme"], &[]),
        ];
        for (need, yes, no) in cases {
            for action in *yes {
                assert_eq!(op_fits(action, "Acme", need), Ok(()), "{}: {action}", need.op);
            }
            for action in *no {
                assert!(op_fits(action, "Acme", need).is_err(), "{}: {action}", need.op);
            }
        }
        // The target says to what, never what is done, and denies nothing.
        for (need, action, target, fits) in [
            (cli("refunds create --charge ch_1"), "Approve", "Refund for order 1042", true),
            (cli("refunds create --charge ch_1"), "Approve", "Hold on the refund", false),
            (cli("refunds create --charge ch_1"), "Approve", "No refund, blocked transfer", false),
            (cli("refunds create --charge ch_1"), "Order 1042", "Refund it", false),
            (cli("refunds create --charge ch_1"), "", "Refund order 1042", false),
            (xero("authorise_invoice"), "Authorise", "Invoice inv-9 for Acme", true),
            (xero("authorise_invoice"), "Authorise invoice inv-9", "Acme Holding", true),
            (xero("authorise_invoice"), "Authorise", "Invoice inv-9: do not pay", false),
            (xero("authorise_invoice"), "Authorise invoice inv-9", "Acme, do not pay", false),
            (xero("authorise_invoice"), "Authorise", "Rejected invoice inv-9", false),
            (xero("create_bank_transfer"), "Approve", "Transfer reversal tr_1", false),
            (xero("create_bank_transfer"), "Approve", "Reverse transfer tr_1", false),
            (xero("void_invoice"), "Void", "Invoice no. 12", true),
            (xero("void_invoice"), "Stop", "Voiding invoice inv-9", false),
            (xero("void_invoice"), "Update invoice inv-9", "Void invoice inv-9", false),
        ] {
            assert_eq!(op_fits(action, target, &need).is_ok(), fits, "{}: {action} / {target}", need.op);
        }
        // A name with such a word is told where to go.
        assert!(op_fits("Authorise invoice inv-9 for Acme Holding", "Invoice inv-9", &xero("authorise_invoice")).unwrap_err().contains("in `target`"));
    }

    /// By the name's extension, as the app reads one (`deliverableExt`).
    #[test]
    fn x1_a_name_the_app_draws_is_no_plain_text() {
        for drawn in ["NDA.md", "nda.MD", "NDA.markdown", "NDA.mmd", "NDA.html", "NDA.svg", "NDA.pdf", "NDA.csv", "NDA.txt.md", "/work/nda.md", "C:\\work\\nda.md", ".md", "NDA.md?v=2", "NDA.md#2", "main.rs", "Acme Inc.Q1", "NDA.mar\u{212A}down"] {
            assert!(!hosted::opens_as_text(drawn), "{drawn}");
        }
        for shown in ["NDA", "NDA.txt", "NDA.TXT", "NDA v1.2", "Acme Inc. NDA", "Plan.(Draft)", "NDA.", "", "/work.md/nda", "/work/nda.txt", "NDA.md.txt"] {
            assert!(hosted::opens_as_text(shown), "{shown}");
        }
    }
}
