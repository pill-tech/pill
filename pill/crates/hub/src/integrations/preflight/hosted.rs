//! The hosted finance and signature servers the gate holds beside DocuSign
//! and Xero: Stripe, PandaDoc, PayPal, Mercury, Ramp and Brex.
//!
//! What passes unheld, and nothing else:
//! - a read, by its exact name in the server's own published list
//!   ([`reads`]);
//! - a draft the server itself keeps unsent (a PandaDoc document, a PayPal
//!   invoice, a Ramp draft bill), when nothing anywhere in the call sends,
//!   submits or schedules it;
//! - paperwork: a receipt or a memo put on a record that is already there,
//!   changing no amount, payee, approval, limit or access, and taking
//!   nothing off another record.
//!
//! **Every other tool is held**, one Pill has never seen included. What a
//! server says of its own tools (`readOnlyHint`) lets none through: a server
//! can change it.
//!
//! What an approval of a held call says, all checked here:
//! - the operation: its `action` begins with this operation's own verb and
//!   names no other ([`Act`]); a tool Pill has no words for is named whole;
//! - every value the call carries, as a fact under the call's own name for it
//!   ([`bind`]); an amount is its total instead;
//! - what the call leaves to the server's record (a bill approved by its id),
//!   read there first ([`provider`]).
//!
//! A call whose amount or payee neither says plainly is refused whatever the
//! approval says ([`Hosted::refused`]).

use std::collections::BTreeMap;

use pill_proto::{DeliverableId, DeliverableRevisionId, PreflightDeliverable};

use super::*;

pub mod bind;
pub mod provider;
mod reads;

use bind::{Fact, Stated};
pub(super) use bind::minor_digits;
use provider::{Kind, Person, Read};

/// How a server writes an amount.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Units {
    /// In the currency's smallest unit as Stripe counts it: `4900` is USD 49.
    Minor,
    /// In whole units (the rest): `49.00` is USD 49.
    Major,
}

/// Whom an amount is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Each {
    One,
    /// Every person the call lists gets it (Ramp's funds).
    Person,
}

/// What an operation does, as an approval's `action` says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Accept,
    Activate,
    Add,
    Approve,
    Assign,
    Cancel,
    Capture,
    Close,
    Confirm,
    Create,
    Edit,
    Finalize,
    Lock,
    Lower,
    Pay,
    Payout,
    Raise,
    Record,
    Refund,
    Reject,
    Remind,
    Reopen,
    Replace,
    Resume,
    Reverse,
    Send,
    Ship,
    Submit,
    Topup,
    Transfer,
    Unlock,
    WriteOff,
}

/// The verbs each is said with.
const VERBS: [(Act, &[&str]); 30] = [
    (Act::Accept, &["accept", "concede"]),
    (Act::Activate, &["activate"]),
    (Act::Approve, &["approve"]),
    (Act::Assign, &["assign", "allocate"]),
    (Act::Cancel, &["cancel", "void", "delete", "remove", "revoke", "stop", "terminate", "discard", "end"]),
    (Act::Capture, &["capture"]),
    (Act::Close, &["close"]),
    (Act::Confirm, &["confirm"]),
    (Act::Create, &["create", "issue", "start", "open", "make"]),
    (Act::Add, &["add"]),
    (Act::Edit, &["edit", "update", "change", "set", "modify", "adjust"]),
    // Never an edit's own words: which way it goes is not known of one.
    (Act::Raise, &["raise", "increase"]),
    (Act::Lower, &["lower", "reduce", "decrease"]),
    (Act::Finalize, &["finalize", "finalise"]),
    (Act::Lock, &["lock", "freeze"]),
    (Act::Pay, &["pay", "charge", "collect", "settle"]),
    (Act::Record, &["record", "mark"]),
    (Act::Refund, &["refund"]),
    (Act::Reject, &["reject", "deny", "decline"]),
    (Act::Remind, &["remind", "nudge"]),
    (Act::Reopen, &["reopen"]),
    (Act::Replace, &["replace", "reissue", "swap"]),
    (Act::Resume, &["resume"]),
    (Act::Reverse, &["reverse"]),
    (Act::Send, &["send", "email"]),
    (Act::Ship, &["ship", "mail"]),
    (Act::Submit, &["submit"]),
    (Act::Transfer, &["transfer", "reassign", "move"]),
    (Act::Unlock, &["unlock", "unfreeze"]),
    (Act::WriteOff, &["uncollectible"]),
];
/// Verbs that are as often a thing or a quality (`the refund`, `an open
/// invoice`): read as verbs only where they begin what is said.
const THINGS_TOO: [&str; 18] = ["charge", "refund", "transfer", "end", "open", "close", "set", "record", "mark", "mail", "email", "issue", "change", "update", "start", "stop", "capture", "move"];

/// Whether a word is a form of a verb (`lock`, `locks`, `locked`, `locking`).
pub(super) fn form_of(word: &str, verb: &str) -> bool {
    let stem = verb.strip_suffix('e').unwrap_or(verb);
    let last = &verb[verb.len() - 1..];
    let endings = [verb.to_owned(), format!("{verb}s"), format!("{verb}es"), format!("{stem}ed"), format!("{stem}ing"), format!("{verb}{last}ed"), format!("{verb}{last}ing")];
    endings.iter().any(|e| e == word) || verb.strip_suffix('y').is_some_and(|s| word == format!("{s}ies") || word == format!("{s}ied")) || (word == "sent" && verb == "send") || (word == "paid" && verb == "pay") || (word == "frozen" && verb == "freeze")
}

/// Every operation an `action` names, first first; none, where it does not
/// begin with one: `Block the transfer` is no transfer, and neither is
/// anything else that begins with a word Pill does not know. After the first,
/// a verb counts in its plain form alone: `the cancelled order`, `as paid` and
/// `the shipping` say what a thing is like.
fn acts_in(action: &str) -> Vec<Act> {
    let words = tokens(action);
    let Some(first) = words.first() else { return Vec::new() };
    // A reminder is sent, and a sending of one is no other sending.
    if words.iter().any(|w| w.starts_with("remind")) && ["remind", "nudge", "send", "email"].iter().any(|v| form_of(first, v)) {
        return vec![Act::Remind];
    }
    let mut out = Vec::new();
    let mut skip = false;
    for (at, w) in words.iter().enumerate() {
        if std::mem::take(&mut skip) {
            continue;
        }
        let pair = match (w.as_str(), words.get(at + 1).map(String::as_str)) {
            ("pay", Some("out")) => Some(Act::Payout),
            ("top", Some("up")) => Some(Act::Topup),
            ("set", Some("up")) => Some(Act::Create),
            ("write", Some("off")) => Some(Act::WriteOff),
            _ => None,
        };
        skip = pair.is_some();
        let found = pair.or_else(|| VERBS.iter().find(|(_, verbs)| verbs.iter().any(|v| if at == 0 { form_of(w, v) } else { w == v && !THINGS_TOO.contains(v) })).map(|(act, _)| *act));
        if at == 0 && found.is_none() {
            return Vec::new();
        }
        out.extend(found);
    }
    out
}

/// The operation a word is a verb of, in any form.
fn act_of(word: &str) -> Option<Act> {
    VERBS.iter().find(|(_, verbs)| verbs.iter().any(|v| form_of(word, v))).map(|(act, _)| *act)
}

/// Whether an `action` says to run this very tool: it begins with `Run`, with
/// the tool's name, or with a word of it. A tool that goes either of two ways
/// (`approve_or_reject_transaction`) has both in its name: there the way must
/// be the one the call sends, and the action names no other.
fn runs(action: &str, op: &str, args: &Value) -> bool {
    // Its words as it is spelled: `approveOrReject` is three, once lowercase one.
    let name = name_words(op);
    let (said, op) = (action.trim().to_lowercase(), op.to_lowercase());
    let words = tokens(&said);
    let Some(first) = words.first() else { return false };
    let plainly = ["run", "call", "use"].contains(&first.as_str()) || said.starts_with(&op);
    let Some(or) = name.iter().position(|w| w == "or") else { return plainly || name.contains(first) };
    let ways: Vec<Act> = [or.checked_sub(1), Some(or + 1)].into_iter().flatten().filter_map(|at| act_of(name.get(at)?)).collect();
    let sent = args.as_object().into_iter().flatten().filter(|(k, _)| folded(k).contains("action")).find_map(|(_, v)| act_of(name_words(v.as_str()?).first()?));
    let other = tokens(&said.replace(&op, " ")).iter().filter_map(|w| act_of(w)).any(|act| ways.contains(&act) && sent != Some(act));
    !other && (plainly || (sent.is_some() && act_of(first) == sent))
}

/// What a server's own record says of a held call, read first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Known {
    pub amount: Option<i128>,
    pub currency: Option<String>,
    /// Who it pays or bills: one name of each group is the approval's too.
    pub who: Vec<Vec<String>>,
    /// A price the call names by id, times its quantity.
    pub price: bool,
}

/// What a held call to one of these servers binds its approval to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hosted {
    /// What it does; none, for a tool Pill has no words for.
    pub acts: &'static [Act],
    /// What it does it to: one of these words is said too (none: any).
    pub nouns: &'static [&'static str],
    pub units: Units,
    pub each: Each,
    /// The keys whose value the operation itself already says.
    decided: Vec<&'static str>,
    /// Where a call that may leave its amount out (a refund, a capture: all
    /// of it, then) really says it. Empty: anywhere.
    pub amount_at: &'static [&'static str],
    /// Where a discount stands as its server reads one, by its path. Under any
    /// other name one lowers no total.
    off: &'static [&'static str],
    /// Where the tool reads the currency of its amounts.
    said_in: SaidIn,
    /// Keys that read as an amount and move none here (a guard its server
    /// checks): named as any other value is.
    apart: &'static [&'static str],
    /// Its server moves US dollars alone, and says so where it documents the
    /// tool. Elsewhere a currency nobody says refuses the call.
    dollars: bool,
    /// Why no approval fits it: what it moves, or to whom, cannot be known.
    pub refused: Option<&'static str>,
    /// Facts the approval names, for a refusal to ask for.
    asked: Vec<Fact>,
    /// The records it names, for its outward action.
    ids: Vec<String>,
    /// Read before the approval is checked: what the server says.
    pub known: Vec<Known>,
    pub must: Vec<Fact>,
    pub people: Vec<Person>,
    /// Whether a Stripe payment or setup intent is told to go ahead as it is
    /// made (its own `parameters.confirm`).
    confirm_now: bool,
    /// Whose recipient a PandaDoc change is about, by email.
    pub resolved: Option<String>,
    /// The PandaDoc document a send is of, as it was read: its id, when its
    /// content last changed, and the hash of its text.
    pub document_id: Option<String>,
    pub content_modified: Option<String>,
    pub content_sha256: Option<String>,
    /// The Deliverables this thread's unused approvals pin, each at its very
    /// revision, as the hub read them ([`resolve_pinned_deliverables`]), or why
    /// it could not.
    pub pinned_deliverables: BTreeMap<(DeliverableId, DeliverableRevisionId), Result<PinnedDeliverable, String>>,
}

/// A pinned Deliverable's revision, read by the hub from the bytes it keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PinnedDeliverable {
    /// The hash of its text, as [`provider::normalize_doc_text`] has it.
    pub norm_sha256: String,
    /// When the record last changed its Deliverable: its name, its newest
    /// revision ([`pins_unmoved`]).
    pub changed: pill_proto::Revision,
    /// Where it is a provider's own document: whose, its id there, and the
    /// version of it this revision holds.
    pub provider: Option<String>,
    pub external_id: Option<String>,
    pub external_version: Option<String>,
}

/// Whether a media type is plain text's, which the app shows as it is.
pub(super) fn plain_text(media_type: &str) -> bool {
    media_type.split(';').next().unwrap_or_default().trim().eq_ignore_ascii_case("text/plain")
}

/// Whether the app opens a plain text of this name (or path) as plain text. It
/// goes by an extension before the type (`officeFormats.ts` `deliverableExt`,
/// `routing.ts` `kindFor`): `NDA.md` is drawn as Markdown and `NDA.html` as a
/// page. What is no extension there (`NDA v1.2`, `Acme Inc. NDA`) is none here.
pub(super) fn opens_as_text(name: &str) -> bool {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    // An address's own end is read both ways there.
    [base, base.split(['?', '#']).next().unwrap_or_default()].into_iter().all(|base| {
        let Some((_, ext)) = base.rsplit_once('.') else { return true };
        let ext = ext.to_lowercase();
        ext == "txt" || !((1..=10).contains(&ext.len()) && ext.bytes().all(|b| b.is_ascii_alphanumeric()) && ext.bytes().any(|b| b.is_ascii_alphabetic()))
    })
}

/// Where a tool reads the currency of its amounts. The same word anywhere else
/// is one its server ignores, going by a currency of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaidIn {
    /// Under one of these keys, spelled so, wherever its amount stands: a
    /// server that refuses keys it does not know (Stripe), or a tool whose
    /// arguments are not published.
    Keys(&'static [&'static str]),
    /// At these places alone, as its server publishes the tool. One that ends
    /// in `_usd` is an amount in dollars.
    Paths(&'static [&'static str]),
    /// Under one of these keys, spelled so, anywhere inside this one alone: a
    /// Stripe operation's own `parameters`, beside which its tool takes none.
    Under { root: &'static str, keys: &'static [&'static str] },
    /// Not in the call: in the record it is read from first.
    Record,
    /// Nowhere: an amount in such a call is refused.
    Nowhere,
}

/// Where each tool reads its currency, by its published arguments: PayPal's
/// toolkit (<https://github.com/paypal/agent-toolkit>), Mercury's API
/// reference and Ramp's spec
/// (<https://api.ramp.com/v1/public/agent-tools/spec>). Brex publishes none.
fn said_in(integration: &str, name: &str) -> SaidIn {
    use SaidIn::{Keys, Nowhere, Paths, Record};
    match (integration, name) {
        (PAYPAL, "create_refund" | "record_payment_for_invoice" | "record_refund_for_invoice") => Paths(&["amount.currency_code"]),
        (PAYPAL, "create_order") => Paths(&["currencyCode"]),
        (PAYPAL, "create_invoice" | "create_recurring_series") => Paths(&["currency_code", "items.unit_amount.currency_code", "items.discount.amount.currency_code"]),
        (PAYPAL, "update_invoicing") => Paths(&[
            "invoice_update.currency_code",
            "invoice_update.items.unit_amount.currency_code",
            "invoice_update.items.discount.amount.currency_code",
            "recurring_series_update.currency_code",
            "recurring_series_update.items.unit_amount.currency_code",
            "recurring_series_update.items.discount.amount.currency_code",
        ]),
        (PAYPAL, "create_subscription") => Paths(&["shipping_amount.currency_code"]),
        (PAYPAL, "create_subscription_plan") => Paths(&["billing_cycles.pricing_scheme.fixed_price.currency_code", "payment_preferences.setup_fee.currency_code"]),
        (PAYPAL, "update_subscription") => Paths(&["currency_code"]),
        (PAYPAL, "update_plan") => Paths(&["setup_fee.currency_code"]),
        (PAYPAL, "pay_order" | "send_invoice" | "activate_recurring_series" | "accept_dispute_claim") => Record,
        (PAYPAL, _) => Keys(&["currency_code"]),
        (MERCURY, "create_reimbursement" | "update_reimbursement") => Paths(&["currency"]),
        (MERCURY, "approve_reimbursement") => Record,
        (MERCURY, _) => Nowhere,
        (RAMP, "issue_purchase_order" | "issue_purchase_order_copy" | "submit_fund_request" | "redeem_statement_credit" | "create_accounts_receivable_customer" | "create_accounts_receivable_draft_invoice" | "create_financial_plan" | "create_vendor_agreement_from_document" | "update_contract_details" | "set_rfx_pricing_sheet" | "update_submitted_procurement_request") => Paths(&["currency"]),
        (RAMP, "get_agent_card_creds" | "create_reimbursement_from_receipt") => Paths(&["currency_code"]),
        (RAMP, "issue_from_spend_program") => Paths(&["spend_currency"]),
        (RAMP, "edit_reimbursement") => Paths(&["currency_code", "accounting_split_request.currency_code"]),
        (RAMP, "edit_financial_plan_spend") => Paths(&["spend_items.overrides.currency"]),
        (RAMP, "procurement_draft") => Paths(&["currency", "answers.currency", "change_request_answers.currency"]),
        (RAMP, "update_procurement_request_form_answers") => Paths(&["answers.currency"]),
        (RAMP, "create_draft_bill") => Paths(&["draft_bill.invoice_currency", "draft_bill.payment_details.payment_currency"]),
        (RAMP, "update_draft_bill") => Paths(&["provisional_bill.invoice_currency", "provisional_bill.payment_details.payment_currency", "vendor_payments.payment_details.destination_currency"]),
        (RAMP, "set_router_api_key_limit" | "update_router_spend_limit") => Paths(&["amount_usd"]),
        (RAMP, "approve_or_reject_bill" | "approve_or_reject_reimbursement" | "approve_or_reject_request" | "travel_request_action" | "submit_draft_bill" | "submit_reimbursement" | "limit_increase" | "update_transaction_amount_limit") => Record,
        (RAMP, "approve_or_reject_transaction" | "edit_financial_plan" | "update_client_financing_application" | "create_accounts_receivable_product" | "reporting_create_report") => Nowhere,
        // One Pill has never seen, by Ramp's two words for it.
        (RAMP, _) => Keys(&["currency", "currency_code"]),
        _ => Keys(&["currency"]),
    }
}

const NOWHERE: &str = "this tool takes no currency, and nothing Pill can read says which one its amount is in, so no approval can say what it comes to. Adding a currency to the call changes nothing: make the change with the provider itself";

/// The server's own id, where it is one of these.
pub(super) fn server(integration: &str) -> Option<&'static str> {
    [STRIPE, PANDADOC, PAYPAL, MERCURY, RAMP, BREX].into_iter().find(|id| *id == integration)
}

/// What a tool does, as the tables below say it.
#[derive(Clone, Copy)]
struct Rule {
    acts: &'static [Act],
    nouns: &'static [&'static str],
    effect: Effect,
    amount: bool,
    each: Each,
    refused: Option<&'static str>,
}

const fn rule(acts: &'static [Act], nouns: &'static [&'static str], effect: Effect, amount: bool) -> Rule {
    Rule { acts, nouns, effect, amount, each: Each::One, refused: None }
}

const fn refused(why: &'static str) -> Rule {
    Rule { acts: &[], nouns: &[], effect: DONE, amount: false, each: Each::One, refused: Some(why) }
}

const DONE: Effect = Effect::Resolved;
const OFF: Effect = Effect::Cancelled;
const WAITS: Effect = Effect::Open;

const REFUND: &[&str] = &["refund"];
const PAYMENT: &[&str] = &["payment", "charge", "capture", "intent"];
const INVOICE: &[&str] = &["invoice", "serie"];
const ITEM: &[&str] = &["item"];
const BILL: &[&str] = &["bill", "invoice"];
const SUBSCRIPTION: &[&str] = &["subscription"];
const REIMBURSEMENT: &[&str] = &["reimbursement"];
const EXPENSE: &[&str] = &["expense", "transaction", "charge"];
const CARD: &[&str] = &["card"];
const LIMIT: &[&str] = &["limit", "fund", "budget"];
const PEOPLE: &[&str] = &["recipient", "signer", "cc", "copy"];
const REQUEST: &[&str] = &["request"];

/// A tool's name as matched: its words, lowercase, joined by `_`
/// (`requestSendMoney` is `request_send_money`), its server's own name
/// before it dropped (`ramp_lock_or_unlock_card`).
fn matched(integration: &str, tool: &str) -> String {
    let name = name_words(tool).join("_");
    // Stripe's `stripe_api_write` is its whole name.
    if integration == STRIPE {
        return name;
    }
    match name.strip_prefix(integration).and_then(|rest| rest.strip_prefix('_')) {
        Some(rest) if !rest.is_empty() => rest.to_owned(),
        _ => name,
    }
}

/// A call's arguments with every text that is JSON opened: some servers take
/// an object given as its text, so what such a text says is checked too.
pub(super) fn opened(value: &Value) -> Value {
    fn open(value: &Value, depth: usize) -> Value {
        // Past what the gate reads, left as it is: [`too_deep`] holds it.
        if depth > DEPTH_MOST {
            return value.clone();
        }
        match value {
            Value::Object(map) => Value::Object(map.iter().map(|(k, v)| (k.clone(), open(v, depth + 1))).collect()),
            Value::Array(items) => Value::Array(items.iter().map(|v| open(v, depth + 1)).collect()),
            Value::String(text) if text.trim_start().starts_with(['{', '[']) => match serde_json::from_str::<Value>(text.trim()) {
                Ok(inner) => open(&inner, depth + 1),
                Err(_) => value.clone(),
            },
            _ => value.clone(),
        }
    }
    open(value, 0)
}

/// A name the call gives twice in one object, in two spellings
/// (`document_id` and `documentId`): the server acts on one, and Pill cannot
/// tell which, so no approval fits such a call.
fn said_twice(value: &Value) -> Option<String> {
    match value {
        Value::Object(map) => {
            let mut had = std::collections::HashSet::new();
            map.keys().find(|k| !had.insert(folded(k))).cloned().or_else(|| map.values().find_map(said_twice))
        }
        Value::Array(items) => items.iter().find_map(said_twice),
        _ => None,
    }
}

/// Whether a value says something: not null, `false` or empty.
fn says(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => false,
        Value::String(s) => !s.trim().is_empty() && !s.trim().eq_ignore_ascii_case("false"),
        Value::Array(items) => !items.is_empty(),
        _ => true,
    }
}

/// What a document or a record holds, under names of the member's own (a
/// variable called `Send date`): its content, never a setting of the call.
const CONTENT: [&str; 10] = ["metadata", "fields", "tokens", "texts", "tables", "images", "pricingtables", "tags", "answers", "changerequestanswers"];
/// What wraps the record a call writes: an object, or its text.
const WRAPPERS: [&str; 6] = ["request", "parameters", "draftbill", "provisionalbill", "invoice", "body"];

/// Whether every setting anywhere in a call passes `fits` (the key it stands
/// under, its own and its value), its content left out; a wrapper that could
/// not be read passes nothing.
fn every_setting(value: &Value, within: &str, fits: &dyn Fn(&str, &str, &Value) -> bool) -> bool {
    match value {
        Value::Object(map) => map.iter().filter(|(k, v)| says(v) && !CONTENT.contains(&folded(k).as_str())).all(|(k, v)| !(WRAPPERS.contains(&folded(k).as_str()) && v.is_string()) && fits(within, k, v) && every_setting(v, &folded(k), fits)),
        Value::Array(items) => items.iter().all(|v| every_setting(v, within, fits)),
        _ => true,
    }
}

/// Whether a draft stays one: nothing anywhere in the call sends, submits,
/// publishes, finalizes or schedules it, or gives it a live status.
fn stays_draft(args: &Value) -> bool {
    const LIVE: [&str; 19] = ["send", "sent", "autosend", "schedule", "scheduled", "publish", "published", "submit", "submitted", "activate", "activated", "finalize", "finalise", "finalized", "dispatch", "dispatched", "advance", "autoadvance", "deliver"];
    const DRAFTS: [&str; 4] = ["draft", "created", "unsubmitted", "document.draft"];
    (args.is_object() || args.is_null())
        && every_setting(args, "", &|within, key, v| {
            // Where a person lives (`California`), no state of the draft.
            if folded(key) == "state" && (within == "recipients" || within.ends_with("address")) {
                return true;
            }
            if ["status", "state"].contains(&folded(key).as_str()) {
                return v.as_str().is_some_and(|s| DRAFTS.contains(&s.trim().to_ascii_lowercase().as_str()));
            }
            !name_words(key).iter().any(|w| LIVE.contains(&w.as_str()))
        })
}

/// Whether paperwork is only that: nothing anywhere in the call replaces or
/// removes something, or touches an amount, a limit, a fund or a status.
fn only_paperwork(args: &Value) -> bool {
    const MORE: [&str; 9] = ["replace", "remove", "delete", "detach", "amount", "limit", "fund", "status", "move"];
    (args.is_object() || args.is_null()) && every_setting(args, "", &|_, key, _| !name_words(key).iter().any(|w| MORE.contains(&w.as_str())))
}

/// Whether the call says nothing beyond these settings (an empty one says
/// something: it may clear what was there).
fn only_says(args: &Value, keys: &[&str]) -> bool {
    args.as_object().is_some_and(|map| map.iter().filter(|(_, v)| !v.is_null()).all(|(k, _)| keys.contains(&folded(k).as_str())))
}

/// What the call gives under one of its own keys, at its top.
fn at<'a>(args: &'a Value, key: &str) -> Option<&'a Value> {
    args.as_object().and_then(|map| map.iter().find(|(k, _)| folded(k) == key)).map(|(_, v)| v)
}

/// Whether anything anywhere in the call is said under a key with this word.
fn at_all(value: &Value, word: &str) -> bool {
    match value {
        Value::Object(map) => map.iter().any(|(k, v)| (!v.is_null() && name_words(k).iter().any(|w| w == word)) || at_all(v, word)),
        Value::Array(items) => items.iter().any(|v| at_all(v, word)),
        _ => false,
    }
}

fn given<'a>(args: &'a Value, key: &str) -> &'a str {
    at(args, key).and_then(Value::as_str).map(str::trim).unwrap_or_default()
}

/// The hosted servers' classifier: `args` as [`opened`].
pub(super) fn classify(integration: &'static str, tool: &str, args: &Value) -> Gate {
    let name = matched(integration, tool);
    if too_deep(args) || said_twice(args).is_some() {
        return held(integration, tool, args, unknown(&name));
    }
    let reads: &[&str] = match integration {
        STRIPE => &reads::STRIPE,
        PANDADOC => &reads::PANDADOC,
        PAYPAL => &reads::PAYPAL,
        MERCURY => &reads::MERCURY,
        RAMP => &reads::RAMP,
        _ => &reads::BREX,
    };
    if reads.contains(&name.as_str()) {
        return Gate::Pass;
    }
    match integration {
        STRIPE => stripe(tool, &name, args),
        PANDADOC => pandadoc(tool, &name, args),
        PAYPAL => paypal(tool, &name, args),
        MERCURY => mercury(tool, &name, args),
        RAMP => ramp(tool, &name, args),
        _ => brex(tool, &name, args),
    }
}

/// A tool no table knows: held, its approval naming it whole.
fn unknown(name: &str) -> Rule {
    let off = ["cancel", "void", "delete", "remove", "revoke"].iter().any(|w| name.split('_').next() == Some(w));
    rule(&[], &[], if off { OFF } else { DONE }, false)
}

fn held(integration: &'static str, op: &str, args: &Value, rule: Rule) -> Gate {
    let mut need = if integration == PANDADOC { Need::signature(op, false, false, rule.effect, false, None) } else { Need::finance(integration, op.to_owned(), false, rule.effect, None).with_amount(rule.amount) };
    need.integration = integration;
    let mut hosted = Hosted {
        acts: rule.acts,
        nouns: rule.nouns,
        units: provider::units(integration),
        each: rule.each,
        decided: Vec::new(),
        amount_at: &[],
        off: &[],
        said_in: said_in(integration, &matched(integration, op)),
        apart: &[],
        dollars: false,
        refused: rule.refused,
        asked: Vec::new(),
        ids: Vec::new(),
        known: Vec::new(),
        must: Vec::new(),
        people: Vec::new(),
        confirm_now: false,
        resolved: None,
        document_id: None,
        content_modified: None,
        content_sha256: None,
        pinned_deliverables: BTreeMap::new(),
    };
    hosted.settle(integration, args);
    need.hosted = Some(Box::new(hosted));
    Gate::Held(need)
}

impl Hosted {
    /// What it asks of its approval, once what it does is known.
    fn settle(&mut self, integration: &str, args: &Value) {
        let stated = Stated::of(args, integration, self).ok();
        if self.refused.is_none() && self.said_in == SaidIn::Nowhere && !self.dollars && stated.as_ref().is_some_and(Stated::says_an_amount) {
            self.refused = Some(NOWHERE);
        }
        let facts = stated.map(|s| s.facts()).unwrap_or_default();
        self.ids = facts.iter().filter(|f| ["id", "ids", "uuid", "uuids"].iter().any(|w| name_words(&f.label).last().is_some_and(|l| l == w)) || integration == STRIPE).flat_map(|f| f.values.iter().filter(|v| v.len() >= 3 && *v != "true" && *v != "false" && *v != "none").cloned()).collect();
        self.asked = facts;
    }
}

/// A held call with what its rule says changed.
fn with(gate: Gate, integration: &str, args: &Value, change: impl FnOnce(&mut Need, &mut Hosted)) -> Gate {
    match gate {
        Gate::Held(mut need) => {
            if let Some(mut hosted) = need.hosted.take() {
                change(&mut need, &mut hosted);
                hosted.settle(integration, args);
                need.hosted = Some(hosted);
            }
            Gate::Held(need)
        }
        pass => pass,
    }
}

/// A held call with what decides whether it is refused changed: looked at
/// anew, so nothing found before the change stands.
fn settled(gate: Gate, integration: &str, args: &Value, change: impl FnOnce(&mut Hosted)) -> Gate {
    with(gate, integration, args, |_, hosted| {
        if hosted.refused == Some(NOWHERE) {
            hosted.refused = None;
        }
        change(hosted);
    })
}

/// A tool that goes more than one way by what it is told under `key`: the
/// one its server reads, each way with its own rule. A way Pill does not
/// know is a fact the approval names, on a tool named whole.
fn by_way(integration: &'static str, tool: &str, args: &Value, key: &'static str, ways: &[(&str, Rule)]) -> Gate {
    let said = given(args, key).to_ascii_lowercase();
    match ways.iter().find(|(way, _)| *way == said) {
        Some((_, rule)) => with(held(integration, tool, args, *rule), integration, args, |_, hosted| hosted.decided = vec![key]),
        None => held(integration, tool, args, unknown("")),
    }
}

// ---------------------------------------------------------------- Stripe

const TREASURY: &str = "Stripe does not publish what this tool's amount, currency and direction are written as, so what it would move cannot be checked: make it in the Stripe Dashboard";

const RESUMES: &str = "resuming a subscription can bill its customer at once, and neither the call nor the subscription says how much: resume it in the Stripe Dashboard";
const ADVANCES: &str = "an invoice Stripe advances by itself is billed for whatever its customer has waiting, which the call does not say: create it with `auto_advance: false`, add its items, then finalize it";
const ADVANCES_TOO: &str = "it lets Stripe advance the invoice while it changes something else in it, so what it would then bill cannot be read first: change the invoice in one call and set `auto_advance` in another";

/// Stripe's operations Pill has words for, by the ids its API gives them;
/// any other is named whole.
#[rustfmt::skip]
const STRIPE_OPS: [(&str, Rule); 39] = [
    ("PostRefunds", rule(&[Act::Refund, Act::Create], REFUND, DONE, true)),
    ("PostRefundsRefund", rule(&[Act::Edit], REFUND, DONE, false)),
    ("PostRefundsRefundCancel", rule(&[Act::Cancel], REFUND, OFF, false)),
    ("PostChargesChargeRefund", rule(&[Act::Refund, Act::Create], REFUND, DONE, true)),
    ("PostChargesChargeRefunds", rule(&[Act::Refund, Act::Create], REFUND, DONE, true)),
    ("PostCharges", rule(&[Act::Pay], PAYMENT, DONE, true)),
    ("PostChargesChargeCapture", rule(&[Act::Capture], PAYMENT, DONE, true)),
    // Made ready, and charged to nobody yet: [`stripe_write`] tells one that is.
    ("PostPaymentIntents", rule(&[Act::Create], &["intent"], DONE, true)),
    ("PostPaymentIntentsIntent", rule(&[Act::Edit], PAYMENT, DONE, false)),
    ("PostPaymentIntentsIntentConfirm", rule(&[Act::Confirm, Act::Pay], PAYMENT, DONE, true)),
    ("PostPaymentIntentsIntentCapture", rule(&[Act::Capture], PAYMENT, DONE, true)),
    ("PostPaymentIntentsIntentCancel", rule(&[Act::Cancel], PAYMENT, OFF, false)),
    ("PostPayouts", rule(&[Act::Payout, Act::Create], &["payout", "pay"], DONE, true)),
    ("PostPayoutsPayoutCancel", rule(&[Act::Cancel], &["payout"], OFF, false)),
    ("PostTransfers", rule(&[Act::Transfer, Act::Create], &["transfer"], DONE, true)),
    ("PostTransfersIdReversals", rule(&[Act::Reverse], &["transfer"], DONE, true)),
    ("PostTopups", rule(&[Act::Topup, Act::Create], &["top", "topup"], DONE, true)),
    ("PostTopupsTopupCancel", rule(&[Act::Cancel], &["top", "topup"], OFF, false)),
    ("PostInvoices", rule(&[Act::Create], INVOICE, DONE, false)),
    ("PostInvoicesInvoice", rule(&[Act::Edit], INVOICE, DONE, false)),
    ("PostInvoicesInvoiceFinalize", rule(&[Act::Finalize], INVOICE, DONE, true)),
    ("PostInvoicesInvoiceSend", rule(&[Act::Send], INVOICE, DONE, true)),
    ("PostInvoicesInvoicePay", rule(&[Act::Pay], INVOICE, DONE, true)),
    ("PostInvoicesInvoiceVoid", rule(&[Act::Cancel], INVOICE, OFF, false)),
    ("PostInvoicesInvoiceMarkUncollectible", rule(&[Act::WriteOff, Act::Record], INVOICE, OFF, false)),
    ("DeleteInvoicesInvoice", rule(&[Act::Cancel], INVOICE, OFF, false)),
    ("PostInvoiceitems", rule(&[Act::Create], ITEM, DONE, true)),
    ("PostInvoiceitemsInvoiceitem", rule(&[Act::Edit], ITEM, DONE, false)),
    ("DeleteInvoiceitemsInvoiceitem", rule(&[Act::Cancel], ITEM, OFF, false)),
    ("PostCreditNotes", rule(&[Act::Create], &["credit"], DONE, true)),
    ("PostCreditNotesIdVoid", rule(&[Act::Cancel], &["credit"], OFF, false)),
    ("PostSubscriptions", rule(&[Act::Create], SUBSCRIPTION, DONE, true)),
    ("PostSubscriptionsSubscriptionExposedId", rule(&[Act::Edit], SUBSCRIPTION, DONE, false)),
    ("PostSubscriptionsSubscriptionResume", refused(RESUMES)),
    ("DeleteSubscriptionsSubscriptionExposedId", rule(&[Act::Cancel], SUBSCRIPTION, OFF, false)),
    ("PostDisputesDispute", rule(&[Act::Edit], &["dispute"], DONE, false)),
    ("PostDisputesDisputeClose", rule(&[Act::Close, Act::Accept], &["dispute"], DONE, true)),
    ("PostCheckoutSessions", rule(&[Act::Create], &["checkout"], DONE, false)),
    ("PostPaymentLinks", rule(&[Act::Create], &["link"], DONE, false)),
];

/// Stripe's writes that move no money and that Pill has no words for (each is
/// named whole), by the record each gives back and how that says it went.
#[rustfmt::skip]
const STRIPE_PLAIN: [(&str, &str, Says); 35] = [
    ("PostCustomers", "customer", Says::Made),
    ("PostCustomersCustomer", "customer", Says::Made),
    ("DeleteCustomersCustomer", "customer", Says::Deleted),
    ("PostCustomersCustomerTaxIds", "tax_id", Says::Made),
    ("DeleteCustomersCustomerTaxIdsId", "tax_id", Says::Deleted),
    ("PostProducts", "product", Says::Made),
    ("PostProductsId", "product", Says::Made),
    ("DeleteProductsId", "product", Says::Deleted),
    ("PostPrices", "price", Says::Made),
    ("PostPricesPrice", "price", Says::Made),
    ("PostCoupons", "coupon", Says::Made),
    ("PostCouponsCoupon", "coupon", Says::Made),
    ("DeleteCouponsCoupon", "coupon", Says::Deleted),
    ("PostPromotionCodes", "promotion_code", Says::Made),
    ("PostPromotionCodesPromotionCode", "promotion_code", Says::Made),
    ("PostTaxRates", "tax_rate", Says::Made),
    ("PostTaxRatesTaxRate", "tax_rate", Says::Made),
    ("PostPaymentMethods", "payment_method", Says::Made),
    ("PostPaymentMethodsPaymentMethod", "payment_method", Says::Made),
    ("PostPaymentMethodsPaymentMethodAttach", "payment_method", Says::Made),
    ("PostPaymentMethodsPaymentMethodDetach", "payment_method", Says::Made),
    // Made ready; one confirmed as it is made is told by [`gives_back`].
    ("PostSetupIntents", "setup_intent", Says::Status { done: &["requires_payment_method", "requires_confirmation"], failed: &[], going: &[] }),
    ("PostSetupIntentsIntent", "setup_intent", Says::Status { done: &["requires_payment_method", "requires_confirmation", "requires_action", "processing", "canceled", "succeeded"], failed: &[], going: &[] }),
    ("PostSetupIntentsIntentConfirm", "setup_intent", SETUP_CONFIRMED),
    ("PostSetupIntentsIntentCancel", "setup_intent", Says::Status { done: &["canceled"], failed: &[], going: &[] }),
    ("PostWebhookEndpoints", "webhook_endpoint", Says::Made),
    ("PostWebhookEndpointsWebhookEndpoint", "webhook_endpoint", Says::Made),
    ("DeleteWebhookEndpointsWebhookEndpoint", "webhook_endpoint", Says::Deleted),
    ("PostBillingPortalSessions", "billing_portal.session", Says::Made),
    ("PostBillingPortalConfigurations", "billing_portal.configuration", Says::Made),
    ("PostBillingPortalConfigurationsConfiguration", "billing_portal.configuration", Says::Made),
    ("PostShippingRates", "shipping_rate", Says::Made),
    ("PostShippingRatesShippingRateToken", "shipping_rate", Says::Made),
    ("PostPaymentLinksPaymentLink", "payment_link", Says::Made),
    ("PostCheckoutSessionsSessionExpire", "checkout.session", Says::Status { done: &["expired"], failed: &[], going: &[] }),
];

/// How a setup intent told to go ahead stands.
const SETUP_CONFIRMED: Says = Says::Status { done: &["succeeded"], failed: &["canceled"], going: &["processing", "requires_action"] };

/// An operation of Stripe's in the letters the tables have it, however the
/// call writes it; one in neither, as it is.
fn canonical(operation: &str) -> &str {
    STRIPE_OPS.iter().map(|(op, _)| *op).chain(STRIPE_PLAIN.iter().map(|(op, ..)| *op)).find(|op| op.eq_ignore_ascii_case(operation)).unwrap_or(operation)
}

/// Where Stripe's API reads a currency.
const IN_PARAMETERS: SaidIn = SaidIn::Under { root: "parameters", keys: &["currency"] };

/// A held call to Stripe's API, its currency read where the API takes it.
fn stripe_held(op: &str, args: &Value, rule: Rule) -> Gate {
    settled(held(STRIPE, op, args, rule), STRIPE, args, |hosted| hosted.said_in = IN_PARAMETERS)
}

/// Stripe's own server (<https://docs.stripe.com/mcp>): its API is behind
/// one read tool and one write tool, so a write is told by the operation it
/// names (`PostRefunds`).
fn stripe(tool: &str, name: &str, args: &Value) -> Gate {
    let operation = canonical(given(args, "stripeapioperationid"));
    match name {
        "stripe_api_write" if operation.is_empty() => stripe_held(tool, args, unknown(name)),
        "stripe_api_write" => stripe_write(operation, args),
        // A read by its name alone, which is a text: a list, or none, is none.
        "stripe_api_read" if operation.starts_with("Get") => Gate::Pass,
        "stripe_api_read" => stripe_held(if operation.is_empty() { tool } else { operation }, args, unknown(name)),
        "atlas_company_formation" if ["list", "retrieve"].contains(&given(args, "action").to_ascii_lowercase().as_str()) => Gate::Pass,
        "send_money" | "transfer_money" | "convert_currency" => held(STRIPE, tool, args, refused(TREASURY)),
        "setup_recipient" => held(STRIPE, tool, args, rule(&[Act::Create], &["recipient", "payee"], DONE, false)),
        _ => held(STRIPE, tool, args, unknown(name)),
    }
}

/// Whether an invoice is told to go on by itself: finalized, then collected.
fn advances(parameters: &Value) -> bool {
    at(parameters, "autoadvance").is_some_and(says)
}

/// An operation of Stripe's API: only a preview, a tax calculation and an
/// invoice that is told to stay a draft pass.
fn stripe_write(operation: &str, args: &Value) -> Gate {
    if ["PostInvoicesCreatePreview", "PostTaxCalculations"].contains(&operation) {
        return Gate::Pass;
    }
    let parameters = at(args, "parameters").unwrap_or(&Value::Null);
    if operation == "PostInvoices" {
        // Stripe finalizes and collects one left to advance by itself, and
        // older API versions do so by default: only one told not to, in
        // Stripe's own words for it, is a draft.
        let kept = match args.get("parameters").and_then(|p| p.get("auto_advance")) {
            Some(Value::Bool(advances)) => !advances,
            Some(Value::String(s)) => s.trim().eq_ignore_ascii_case("false"),
            _ => false,
        };
        if kept && stays_draft(args) {
            return Gate::Pass;
        }
    }
    let mut rule = STRIPE_OPS.iter().find(|(op, _)| *op == operation).map_or_else(|| unknown(if operation.get(..6).is_some_and(|verb| verb.eq_ignore_ascii_case("delete")) { "delete" } else { "" }), |(_, rule)| *rule);
    // Told to end at its period's end, or on a day: a cancellation too.
    if operation == "PostSubscriptionsSubscriptionExposedId" && ["cancelatperiodend", "cancelat"].iter().any(|k| at(parameters, k).is_some_and(says)) {
        rule = Rule { acts: &[Act::Cancel], effect: OFF, ..rule };
    }
    match operation {
        // Confirmed as it is made, it charges at once: another operation than
        // making one ready.
        "PostPaymentIntents" if at(parameters, "confirm").is_some_and(says) => rule = Rule { acts: &[Act::Pay], nouns: PAYMENT, ..rule },
        "PostInvoices" if !at(parameters, "autoadvance").is_some_and(|v| !v.is_null() && !says(v)) => rule = refused(ADVANCES),
        "PostInvoicesInvoice" if advances(parameters) && !only_says(parameters, &["invoice", "autoadvance"]) => rule = refused(ADVANCES_TOO),
        "PostInvoicesInvoice" if advances(parameters) => rule = Rule { acts: &[Act::Edit, Act::Finalize], amount: true, ..rule },
        _ => {}
    }
    with(stripe_held(operation, args, rule), STRIPE, args, |need, hosted| {
        if need.amount_required && ["PostRefunds", "PostChargesChargeRefund", "PostChargesChargeRefunds", "PostChargesChargeCapture", "PostTransfersIdReversals"].contains(&operation) {
            hosted.amount_at = &["parameters.amount"];
        } else if operation == "PostPaymentIntentsIntentCapture" {
            hosted.amount_at = &["parameters.amount_to_capture"];
        }
        hosted.confirm_now = ["PostPaymentIntents", "PostSetupIntents"].contains(&operation) && at(parameters, "confirm").is_some_and(says);
    })
}

// -------------------------------------------------------------- PandaDoc

const GROUP: &str = "a contact group's people cannot be checked against the approval's signers: name one contact";

/// Whether a recipient is a group, whatever email it gives for itself.
fn a_group(one: &Value) -> bool {
    one.as_object().is_some_and(|map| map.iter().any(|(k, v)| match folded(k).as_str() {
        "members" => !v.is_null(),
        "type" | "kind" => v.as_str().is_none_or(|t| !["recipient", "contact"].contains(&t.trim().to_ascii_lowercase().as_str())) && !v.is_null(),
        _ => false,
    }))
}

/// PandaDoc (<https://developers.pandadoc.com/docs/mcp-tools>).
fn pandadoc(tool: &str, name: &str, args: &Value) -> Gate {
    match name {
        // PandaDoc makes each of these a draft, and sends it by
        // `documents_send` alone; the fields of a draft are its own too.
        "documents_create" | "documents_create_from_html_design" | "documents_duplicate" | "documents_fields_assign" | "files_request_upload_url" if stays_draft(args) => return Gate::Pass,
        // Its recipients are who it goes to, and its expiry reaches a
        // document already sent: neither is a draft's own. A draft changed
        // after its yes is caught when it is sent ([`provider`]).
        "documents_update" if only_says(args, &["documentid", "name", "fields", "tokens", "texts", "tables", "images", "pricingtables", "tags", "metadata", "language", "confirmcurrencychange"]) => return Gate::Pass,
        _ => {}
    }
    let edits_people = at(args, "recipients").is_some_and(|v| !v.is_null());
    let (rule, dispatch, signers) = match name {
        "documents_send" => (rule(&[Act::Send], &[], WAITS, false), true, true),
        "documents_reminder_send" => (rule(&[Act::Remind], &[], WAITS, false), false, false),
        "recipients_add_cc" => (rule(&[Act::Create], PEOPLE, WAITS, false), false, true),
        "recipients_edit" => (rule(&[Act::Edit], PEOPLE, WAITS, false), false, true),
        "recipients_reassign" => (rule(&[Act::Transfer, Act::Replace, Act::Edit], PEOPLE, WAITS, false), false, true),
        "recipients_delete" => (rule(&[Act::Cancel], PEOPLE, OFF, false), false, true),
        "documents_update" if edits_people => (rule(&[Act::Edit, Act::Create], PEOPLE, WAITS, false), false, true),
        _ => (unknown(if name.ends_with("_delete") { "delete" } else { "" }), false, false),
    };
    with(held(PANDADOC, tool, args, rule), PANDADOC, args, |need, hosted| {
        (need.dispatch, need.signers) = (dispatch, signers);
        if signers && !dispatch && given(args, "kind").eq_ignore_ascii_case("contact_group") {
            hosted.refused = Some(GROUP);
        }
    })
}

/// The key a recipient change gives its contact's id under.
fn contact_key(need: &Need) -> Option<&'static str> {
    match folded(&need.op).as_str() {
        "recipientsaddcc" => Some("contactid"),
        "recipientsreassign" => Some("newcontactid"),
        _ => None,
    }
}

/// The contact it gives by id alone.
fn contact(need: &Need, args: &Value) -> Option<String> {
    contact_key(need).map(|key| given(args, key).to_owned())
}

// ---------------------------------------------------------------- PayPal

/// PayPal (its open toolkit names the same tools:
/// <https://github.com/paypal/agent-toolkit>). An invoice or a recurring
/// series is made a draft, sent by `send_invoice` or
/// `activate_recurring_series` alone.
fn paypal(tool: &str, name: &str, args: &Value) -> Gate {
    if ["create_invoice", "create_recurring_series"].contains(&name) && stays_draft(args) {
        return Gate::Pass;
    }
    const REMINDER: &[&str] = &["remind", "reminder"];
    let rule = match name {
        "create_refund" => rule(&[Act::Refund, Act::Create], REFUND, DONE, true),
        "record_refund_for_invoice" => rule(&[Act::Record], REFUND, DONE, false),
        "record_payment_for_invoice" => rule(&[Act::Record], &["payment"], DONE, false),
        "create_invoice" | "create_recurring_series" => rule(&[Act::Create], INVOICE, DONE, false),
        "update_invoicing" => rule(&[Act::Edit], INVOICE, DONE, false),
        "send_invoice" => rule(&[Act::Send], INVOICE, DONE, true),
        "activate_recurring_series" => rule(&[Act::Activate], INVOICE, DONE, true),
        "cancel_sent_invoice" | "delete_invoice" | "cancel_recurring_series" | "delete_recurring_series" => rule(&[Act::Cancel], INVOICE, OFF, false),
        "send_invoice_reminder" => rule(&[Act::Remind], REMINDER, DONE, false),
        "cancel_invoice_auto_reminder" => rule(&[Act::Cancel], REMINDER, OFF, false),
        "pay_order" => rule(&[Act::Pay, Act::Capture], &["order", "payment"], DONE, true),
        "create_order" => rule(&[Act::Create], &["order"], WAITS, true),
        "create_subscription" => rule(&[Act::Create], SUBSCRIPTION, DONE, false),
        "update_subscription" => rule(&[Act::Edit], SUBSCRIPTION, DONE, false),
        "cancel_subscription" => rule(&[Act::Cancel], SUBSCRIPTION, OFF, false),
        "accept_dispute_claim" => rule(&[Act::Accept], &["dispute", "claim"], DONE, true),
        _ => unknown(name),
    };
    with(held(PAYPAL, tool, args, rule), PAYPAL, args, |_, hosted| match name {
        "create_refund" => hosted.amount_at = &["amount.value"],
        "create_order" => hosted.off = &["discount"],
        "create_invoice" | "create_recurring_series" => hosted.off = &["items.discount"],
        "update_invoicing" => hosted.off = &["invoice_update.items.discount", "recurring_series_update.items.discount"],
        _ => {}
    })
}

// --------------------------------------------------------------- Mercury

/// Mercury (<https://docs.mercury.com/docs/supported-tools-on-mercury-mcp>):
/// a payment, a transfer, a recipient and a reimbursement's approval are
/// requests, still to be approved in Mercury, so their outward action stays
/// open.
fn mercury(tool: &str, name: &str, args: &Value) -> Gate {
    match name {
        // A budget is made a draft, published in Mercury's dashboard alone.
        "create_budget" if stays_draft(args) => return Gate::Pass,
        "create_receipt_upload_url" | "match_receipt" | "create_attachment_upload_url" | "attach_upload_to_transaction" if only_paperwork(args) => return Gate::Pass,
        _ => {}
    }
    let rule = match name {
        "request_send_money" => rule(&[Act::Pay, Act::Send], &[], WAITS, true),
        "request_transfer_money" => rule(&[Act::Transfer], &[], WAITS, true),
        "create_recipient" => rule(&[Act::Create], &["recipient", "payee"], WAITS, false),
        "cancel_approval_request" => rule(&[Act::Cancel], REQUEST, OFF, false),
        "create_reimbursement" => rule(&[Act::Submit, Act::Create], REIMBURSEMENT, WAITS, true),
        "update_reimbursement" => rule(&[Act::Edit], REIMBURSEMENT, DONE, false),
        "mark_reimbursement_paid" => rule(&[Act::Record], REIMBURSEMENT, DONE, false),
        "cancel_reimbursement" => rule(&[Act::Cancel], REIMBURSEMENT, OFF, false),
        "approve_reimbursement" => rule(&[Act::Approve], REIMBURSEMENT, WAITS, true),
        "deny_reimbursement" => rule(&[Act::Reject], REIMBURSEMENT, DONE, false),
        _ => unknown(name),
    };
    // Mercury documents each of these amounts as dollars.
    let dollars = ["request_send_money", "request_transfer_money", "create_spend_request", "update_spend_request", "create_budget", "update_budget"].contains(&name);
    settled(held(MERCURY, tool, args, rule), MERCURY, args, |hosted| hosted.dollars = dollars)
}

// ------------------------------------------------------------------ Ramp

const X402: &str = "its amount is in the asset's own smallest units and its payee an address, so what it would pay cannot be said on an approval: pay it another way";

const ISSUED_IN: &str = "Ramp issues these funds in their entity's own currency, which neither the call nor anything Pill can read says: issue them from a spend program, which names its currency, or in Ramp";
const BOOKS: &str = "a booking's price has no currency in the call, and none Pill can read before it is booked, so no approval can say what it costs. Adding a currency to the call changes nothing: book in Ramp";
const WALLET: &str = "a transfer to or from this wallet has no currency in the call, so no approval can say what it moves. Adding a currency to the call changes nothing: do it in Ramp";
const PRODUCT: &str = "a product's price has no currency in the call: leave `unit_price` out and give the price on each invoice, or set it in Ramp. Adding a currency to the call changes nothing";
const ALL_POINTS: &str = "without `points_to_redeem` it redeems every point there is, for an amount nobody says: say how many";

/// Ramp (<https://agents.ramp.com/docs/reference/agent-tools>, whose public
/// spec says which tools read and which move money).
fn ramp(tool: &str, name: &str, args: &Value) -> Gate {
    match name {
        "create_draft_bill" | "update_draft_bill" | "create_accounts_receivable_draft_invoice" | "procurement_draft" | "create_reimbursement_from_receipt" | "create_mileage_reimbursement" if stays_draft(args) => return Gate::Pass,
        // Not `attach_receipt_to_transaction`: it takes a receipt off the
        // transaction it was on. Nor a contract's upload: its terms follow.
        "attach_receipt_to_reimbursement" | "upload_receipt_file" | "request_receipt_upload_link" | "request_bill_invoice_upload_link" | "request_procurement_file_upload_link" | "request_issue_purchase_order_document_upload_link" | "provide_no_receipt_reason" if only_paperwork(args) => return Gate::Pass,
        // Its memo alone: the same tool moves a charge to another fund.
        "edit_transaction" if only_says(args, &["transactionuuid", "memo", "usersubmittedfields", "rationale", "thoughts", "conversationid"]) => return Gate::Pass,
        "approve_or_reject_bill" => return by_way(RAMP, tool, args, "actiontype", &[("approve", rule(&[Act::Approve], BILL, DONE, true)), ("reject", rule(&[Act::Reject], BILL, DONE, false))]),
        "approve_or_reject_reimbursement" => return by_way(RAMP, tool, args, "action", &[("approve", rule(&[Act::Approve], REIMBURSEMENT, DONE, true)), ("reject", rule(&[Act::Reject], REIMBURSEMENT, DONE, false))]),
        "approve_or_reject_request" => return by_way(RAMP, tool, args, "action", &[("approve", rule(&[Act::Approve], REQUEST, DONE, true)), ("reject", rule(&[Act::Reject], REQUEST, DONE, false))]),
        // Its `expected_amount` is a guard Ramp checks against the charge.
        "approve_or_reject_transaction" => return settled(by_way(RAMP, tool, args, "action", &[("approve", rule(&[Act::Approve], EXPENSE, DONE, false))]), RAMP, args, |hosted| hosted.apart = &["expectedamount"]),
        // How many rows, no money.
        "reporting_create_report" => return settled(held(RAMP, tool, args, unknown(name)), RAMP, args, |hosted| hosted.apart = &["limit"]),
        "travel_request_action" => return by_way(RAMP, tool, args, "action", &[("approve", rule(&[Act::Approve], REQUEST, DONE, true)), ("reject", rule(&[Act::Reject], REQUEST, DONE, false)), ("cancel", rule(&[Act::Cancel], REQUEST, OFF, false))]),
        "lock_or_unlock_card" => return by_way(RAMP, tool, args, "action", &[("lock", rule(&[Act::Lock], CARD, DONE, false)), ("unlock", rule(&[Act::Unlock], CARD, DONE, false))]),
        "lock_or_unlock_spend_allocation" | "lock_or_unlock_spend_allocation_member" => return by_way(RAMP, tool, args, "action", &[("lock", rule(&[Act::Lock], LIMIT, DONE, false)), ("unlock", rule(&[Act::Unlock], LIMIT, DONE, false))]),
        _ => {}
    }
    let rule = match name {
        // A one-time token to pay with, whatever its name says.
        "get_agent_card_creds" => rule(&[Act::Pay], &[], DONE, true),
        "pay_with_x402" => refused(X402),
        "submit_draft_bill" => rule(&[Act::Submit], BILL, WAITS, true),
        "submit_reimbursement" => rule(&[Act::Submit], REIMBURSEMENT, WAITS, true),
        "cancel_reimbursement_payment" => rule(&[Act::Cancel], REIMBURSEMENT, OFF, false),
        "issue_one_off_funds" => refused(ISSUED_IN),
        "redeem_statement_credit" if !at(args, "pointstoredeem").is_some_and(says) => refused(ALL_POINTS),
        "issue_from_spend_program" => Rule { each: Each::Person, ..rule(&[Act::Create], LIMIT, DONE, true) },
        // Ramp refuses one at or under the limit there is: it only ever raises.
        "limit_increase" => match given(args, "action").to_ascii_lowercase().as_str() {
            "add" => rule(&[Act::Raise, Act::Add], LIMIT, DONE, true),
            "set" => rule(&[Act::Raise, Act::Edit], LIMIT, DONE, true),
            _ => rule(&[Act::Raise], LIMIT, DONE, true),
        },
        "update_transaction_amount_limit" => rule(&[Act::Edit], LIMIT, DONE, true),
        "submit_flight_booking" | "submit_hotel_booking" | "submit_car_rental_booking" | "accept_booking_price_update" | "submit_flight_modification" => refused(BOOKS),
        "fund_x402_wallet" | "withdraw_x402_wallet" => refused(WALLET),
        "create_accounts_receivable_product" if at_all(args, "price") => refused(PRODUCT),
        "submit_fund_request" => rule(&[Act::Submit], LIMIT, WAITS, true),
        "issue_purchase_order" => rule(&[Act::Create], &["purchase"], DONE, true),
        "transfer_spend_allocation_ownership" => rule(&[Act::Transfer], LIMIT, DONE, false),
        _ => unknown(name),
    };
    held(RAMP, tool, args, rule)
}

// ------------------------------------------------------------------ Brex

const BREX_PAYS: &str = "Brex does not publish how its record of a reimbursement writes the amount it pays, so it cannot be checked: do it in Brex";

const BREX_LIMIT: &str = "Brex takes the new limit in the currency the card or the limit already has, which the call does not say and Brex does not publish how to read: change it in Brex";

/// Brex (<https://developer.brex.com/docs/mcp>, which marks each write).
fn brex(tool: &str, name: &str, args: &Value) -> Gate {
    match name {
        "create_reimbursement_draft" if stays_draft(args) => return Gate::Pass,
        "update_expense_memo" | "create_receipt" | "create_file_upload" | "open_file_upload_panel" | "upload_receipt_file" | "attach_receipt_to_card_expense" | "upload_card_expense_receipt_from_urls" | "upload_expense_receipt_from_urls" if only_paperwork(args) => return Gate::Pass,
        _ => {}
    }
    let rule = match name {
        "approve_card_expense" => rule(&[Act::Approve], EXPENSE, DONE, false),
        "reject_card_expense" => rule(&[Act::Reject], EXPENSE, DONE, false),
        "approve_reimbursement" | "submit_reimbursement" => refused(BREX_PAYS),
        "reject_reimbursement" => rule(&[Act::Reject], REIMBURSEMENT, DONE, false),
        "update_reimbursement" => rule(&[Act::Edit], REIMBURSEMENT, DONE, false),
        "cancel_reimbursement" => rule(&[Act::Cancel], REIMBURSEMENT, OFF, false),
        "create_employee_card" | "create_purchasing_card" => rule(&[Act::Create], CARD, DONE, true),
        "create_spend_limit_card" => rule(&[Act::Create], CARD, DONE, false),
        "update_employee_card" => rule(&[Act::Edit], CARD, DONE, true),
        "update_purchasing_card" => rule(&[Act::Edit], CARD, DONE, false),
        "replace_card" => rule(&[Act::Replace], CARD, DONE, false),
        "ship_physical_card" => rule(&[Act::Ship], CARD, DONE, false),
        "transfer_card" => rule(&[Act::Transfer], CARD, DONE, false),
        "cancel_card" => rule(&[Act::Cancel], CARD, OFF, false),
        "lock_card" => rule(&[Act::Lock], CARD, DONE, false),
        "unlock_card" => rule(&[Act::Unlock], CARD, DONE, false),
        "create_spend_limit" => rule(&[Act::Create], LIMIT, DONE, true),
        "update_spend_limit" => rule(&[Act::Edit], LIMIT, DONE, false),
        "reopen_spend_limit" => rule(&[Act::Reopen], LIMIT, DONE, false),
        "assign_limit_to_card" | "assign_limit_for_card_expenses" => rule(&[Act::Assign], LIMIT, DONE, false),
        _ => unknown(name),
    };
    // A card's or a limit's new amount is in the currency it already has.
    let changes = ["update_employee_card", "update_purchasing_card", "update_spend_limit"].contains(&name) && at_all(args, "amount");
    held(BREX, tool, args, if changes { refused(BREX_LIMIT) } else { rule })
}

// --------------------------------------------------------- what is read first

/// What is read before a held call's approval is checked. `signers`: the
/// emails of every signer an unused approval of this thread names, looked
/// for one by one where the call gives a contact by its id alone. `Err`: no
/// approval could fit the call, whatever is read.
pub fn first_reads(need: &Need, args: &Value, signers: &[String]) -> Result<Vec<Read>, String> {
    let Some(hosted) = &need.hosted else { return Ok(Vec::new()) };
    let args = &opened(args);
    checkable(hosted, args)?;
    if let Some(id) = contact(need, args) {
        if id.is_empty() {
            return Err("the call names no contact".into());
        }
        return Ok(signers.iter().take(8).map(|email| Read { tool: "contacts_list", args: serde_json::json!({ "email": email }), kind: Kind::Contact { id: id.clone(), email: email.clone() } }).collect());
    }
    // A tool is read for by its own name, a Stripe write by its operation.
    let op = if need.integration == STRIPE { need.op.clone() } else { matched(need.integration, &need.op) };
    let stated = Stated::of(args, need.integration, hosted)?;
    provider::reads(need.integration, &op, args, &stated.prices)
}

/// What one of those reads answered.
pub fn learn(need: &mut Need, read: &Read, answer: &Value) -> Result<(), String> {
    match need.hosted.as_mut() {
        Some(hosted) => provider::learn(hosted, read, answer),
        None => Ok(()),
    }
}

/// Whether any approval could fit the call at all.
fn checkable(hosted: &Hosted, args: &Value) -> Result<(), String> {
    if let Some(why) = hosted.refused {
        return Err(why.into());
    }
    if too_deep(args) {
        return Err(format!("the call nests deeper than {DEPTH_MOST} levels, more than Pill checks"));
    }
    if let Some(key) = said_twice(args) {
        return Err(format!("the call says `{key}` twice, in two spellings, and only one of them is what its server reads"));
    }
    Ok(())
}

// ------------------------------------------------------- whether a yes fits

/// Whether the approval names this operation, and no other.
fn op_fits(action: &str, target: &str, facts: &[pill_proto::PreflightFact], need: &Need, hosted: &Hosted, args: &Value) -> Result<(), String> {
    if hosted.acts.is_empty() {
        let said = std::iter::once(action).chain([target]).chain(facts.iter().map(|f| f.value.as_str())).any(|t| names_id(t, &need.op));
        if said && (denies(action) || !runs(action, &need.op, args)) {
            return Err(format!("its `action` does not say to run `{}` the way this call does: begin it with `Run`, and name no other way", need.op));
        }
        return if said { Ok(()) } else { Err(format!("it does not name `{}`, the tool it approves, in its `action`, `target` or `facts`", need.op)) };
    }
    let acts = acts_in(action);
    let says = || format!("say {}", said_as(need, hosted));
    if denies(action) {
        return Err(format!("its `action` says what is not to happen: {}", says()));
    }
    // Adding one is making one; raising or lowering is never just editing.
    let covers = |act: &Act| hosted.acts.contains(act) || (*act == Act::Add && hosted.acts.contains(&Act::Create));
    match acts.iter().find(|act| !covers(act)) {
        Some(other) => return Err(format!("its `action` names another operation ({}), not `{}`: {}", verb_of(*other), need.op, says())),
        None if acts.is_empty() => return Err(format!("its `action` does not begin with this operation (`{}`): {}", need.op, says())),
        None => {}
    }
    let words = tokens(&format!("{action} {target}"));
    if !hosted.nouns.is_empty() && !words.iter().any(|w| hosted.nouns.iter().any(|n| singular(w) == *n)) {
        return Err(format!("its `action` does not say what `{}` acts on: {}", need.op, says()));
    }
    Ok(())
}

/// Whether a text says what is not to happen: `not`, `never`, `no payment`, a
/// verb's `n't` with its apostrophe or without. `Invoice no. 12` and `order no
/// 1042` number a thing, and a `cotton T-shirt` denies nothing.
pub(super) fn denies(text: &str) -> bool {
    const DENIALS: [&str; 26] = [
        "not", "never", "without", "cannot", "neither", "nor", "nothing", "dont", "cant", "wont", "isnt", "doesnt", "didnt", "shouldnt", "wouldnt", "couldnt", "arent", "wasnt", "werent", "havent", "hasnt", "hadnt", "mustnt", "shant", "neednt", "aint",
    ];
    // What is given a number.
    const NUMBERED: [&str; 24] = [
        "account", "bill", "booking", "case", "charge", "cheque", "claim", "contract", "customer", "dispute", "invoice", "item", "journal", "note", "order", "payment", "payout", "po", "quote", "ref", "reference", "refund", "statement", "transfer",
    ];
    // What is typed for one too: a backtick, an acute accent, a prime.
    const APOSTROPHES: [char; 8] = ['\'', '\u{2019}', '\u{2018}', '\u{02BC}', '\u{FF07}', '`', '\u{00B4}', '\u{2032}'];
    let bare = |word: &str| word.chars().filter(|c| !APOSTROPHES.contains(c)).collect::<String>();
    // Each word with its apostrophes, and where it begins and ends.
    let mut words: Vec<(String, usize, usize)> = Vec::new();
    let mut from = None;
    for (at, c) in text.char_indices().chain([(text.len(), ' ')]) {
        match (c.is_alphanumeric() || APOSTROPHES.contains(&c), from) {
            (true, None) => from = Some(at),
            (false, Some(start)) => {
                words.push((text[start..at].to_lowercase(), start, at));
                from = None;
            }
            _ => {}
        }
    }
    words.iter().enumerate().any(|(n, (word, start, end))| {
        let plain = bare(word);
        if plain != *word && word.ends_with('t') && word.trim_end_matches('t').ends_with(APOSTROPHES) && plain.ends_with("nt") {
            return true;
        }
        if plain == "no" {
            let rest = &text[*end..];
            let dotted = rest.starts_with('.');
            let numbers = rest.trim_start_matches(['.', ' ', '#', ':']).split_whitespace().next().is_some_and(|next| next.contains(|c: char| c.is_ascii_digit()));
            let of_a_thing = n.checked_sub(1).is_some_and(|before| NUMBERED.contains(&bare(&words[before].0).as_str()) && text[words[before].2..*start].trim().is_empty());
            return !(numbers && (dotted || of_a_thing));
        }
        DENIALS.contains(&plain.as_str())
    })
}

fn verb_of(act: Act) -> &'static str {
    match act {
        Act::Payout => "pay out",
        Act::Topup => "top up",
        Act::WriteOff => "write off",
        _ => VERBS.iter().find(|(a, _)| *a == act).map_or("", |(_, verbs)| verbs[0]),
    }
}

/// How an `action` says this operation, for a refusal.
fn said_as(need: &Need, hosted: &Hosted) -> String {
    let verbs = hosted.acts.iter().map(|a| format!("`{}`", verb_of(*a))).collect::<Vec<_>>().join(" or ");
    match (verbs.is_empty(), hosted.nouns.first()) {
        (true, _) => format!("`Run` first, then `{}`", need.op),
        (false, Some(noun)) => format!("{verbs} first, then `{noun}`"),
        (false, None) => format!("{verbs} first"),
    }
}

/// Whether an approval of the right integration, profile and category says
/// what this held call does, all of it.
pub(super) fn fits(spec: &PartSpec, need: &Need, hosted: &Hosted, call: &Call<'_>) -> Result<(), String> {
    let PartSpec::PreflightApproval { action, target, facts, deliverables, signers, line_items, totals, .. } = spec else { return Err("not a pre-flight approval".into()) };
    let Call::Remote(args) = call else { return Err("it approves a hosted server's call".into()) };
    let args = &opened(args);
    checkable(hosted, args)?;
    op_fits(action, target, facts, need, hosted, args)?;
    let stated = Stated::of(args, need.integration, hosted)?;
    let changes_people = need.signers && !need.dispatch;
    let approved: Vec<String> = signers.iter().filter_map(|s| s.email.as_deref()).map(|e| e.trim().to_lowercase()).filter(|e| !e.is_empty()).collect();
    let mut missing: Vec<String> = Vec::new();
    for mut fact in stated.facts().into_iter().chain(hosted.must.iter().cloned()) {
        if changes_people {
            // An address a recipient is given is a signer's on the card.
            for email in fact.values.iter().filter(|v| bind::an_email(v)) {
                if !approved.contains(&email.to_lowercase()) {
                    return Err(format!("it does not approve sending to {email}"));
                }
            }
            fact.values.retain(|v| !bind::an_email(v));
            // The contact is looked up by a signer's own email, and one that
            // is none of theirs refused below.
            if fact.values.is_empty() || contact_key(need) == Some(folded(&fact.label).as_str()) {
                continue;
            }
        }
        if !fact.said_by(facts) {
            missing.push(fact.asked());
        }
    }
    if !missing.is_empty() {
        return Err(format!("its `facts` do not say {}", missing.join("; ")));
    }
    for group in hosted.known.iter().flat_map(|k| &k.who) {
        if !group.iter().any(|name| std::iter::once(target.as_str()).chain(facts.iter().map(|f| f.value.as_str())).any(|t| names_id(t, name))) {
            return Err(format!("it does not name who this is for ({}) in its `target` or `facts`", group.iter().map(|n| format!("`{}`", cut(n, 80))).collect::<Vec<_>>().join(" or ")));
        }
    }
    if need.category == PreflightKind::Signature {
        return signers_fit(need, hosted, args, deliverables, signers, &approved);
    }
    let Some(totals) = totals.as_ref().filter(|t| !t.currency.trim().is_empty()) else {
        return Err("its `totals` name no `currency`".into());
    };
    if line_items.iter().any(|l| l.debit.is_some() || l.credit.is_some()) || totals.debit_total.is_some() || totals.credit_total.is_some() {
        return Err(format!("it approves a journal entry, not `{}`", need.op));
    }
    bind::amounts_fit(&stated, args, need, hosted, line_items, totals)
}

/// Whether the card's signers are who the call reaches: the same people,
/// each signing or copied, in the order they sign.
fn signers_fit(need: &Need, hosted: &Hosted, args: &Value, deliverables: &[PreflightDeliverable], signers: &[pill_proto::PreflightSigner], approved: &[String]) -> Result<(), String> {
    if need.dispatch && deliverables.is_empty() {
        return Err("it pins no Deliverable to sign (`deliverables`)".into());
    }
    if need.signers && approved.is_empty() {
        return Err("it names no signer by email (`signers`)".into());
    }
    let copied = |s: &pill_proto::PreflightSigner| s.role.as_deref().is_some_and(|r| tokens(r).iter().any(|w| ["cc", "copy", "copied"].contains(&w.as_str())));
    let on_card = |email: &str| signers.iter().find(|s| s.email.as_deref().is_some_and(|e| e.trim().eq_ignore_ascii_case(email)));
    if need.dispatch {
        if hosted.people.is_empty() {
            return Err("who the document goes to was not read".into());
        }
        if let Some(stranger) = hosted.people.iter().find(|p| !approved.contains(&p.email)) {
            return Err(format!("it does not approve sending to {}", stranger.email));
        }
        if let Some(extra) = approved.iter().find(|e| !hosted.people.iter().any(|p| p.email == **e)) {
            return Err(format!("it names {extra}, whom the document does not go to"));
        }
        for person in &hosted.people {
            if on_card(&person.email).is_some_and(|s| copied(s) != person.copied) {
                return Err(if person.copied { format!("{} only gets a copy: give them the `role` `CC`", person.email) } else { format!("{} signs, and the approval says they only get a copy", person.email) });
            }
        }
        // Whoever signs before another does so on the card too.
        let signing: Vec<(&Person, Option<u16>)> = hosted.people.iter().filter(|p| !p.copied).filter_map(|p| on_card(&p.email).map(|s| (p, s.order))).collect();
        for (a, a_card) in &signing {
            for (b, b_card) in &signing {
                if a.order.cmp(&b.order) != a_card.cmp(b_card) {
                    return Err(format!("the document's signing order is not the approval's: {}", hosted.people.iter().filter(|p| !p.copied).map(|p| format!("{} {}", p.email, p.order.map_or("in any order".to_owned(), |o| format!("is `order` {o}")))).collect::<Vec<_>>().join(", ")));
                }
            }
        }
        return document_fits(hosted, deliverables);
    }
    if !need.signers {
        return Ok(());
    }
    if recipient_objects(args).iter().any(|r| a_group(r)) {
        return Err(GROUP.into());
    }
    if recipient_objects(args).iter().any(|r| call_emails(r).is_empty()) {
        return Err("a recipient in the call has no email and cannot be checked against the approval: name every one by email".into());
    }
    if contact(need, args).is_some() && hosted.resolved.is_none() {
        return Err("none of its signers is the contact the call names".into());
    }
    let Some(email) = &hosted.resolved else {
        // It says the address itself, checked above.
        return if values_say_email(args) { Ok(()) } else { Err("nothing says by email whom the call changes".into()) };
    };
    let Some(signer) = on_card(email) else { return Err(format!("it does not name {email}, whom the call changes, in its `signers`")) };
    let adds_copy = folded(&need.op) == "recipientsaddcc";
    if adds_copy && !copied(signer) {
        return Err(format!("{email} would only get a copy: give them the `role` `CC`"));
    }
    if folded(&need.op) == "recipientsreassign" && copied(signer) {
        return Err(format!("{email} would sign, and the approval says they only get a copy"));
    }
    Ok(())
}

/// Whether the document says what the approval's one Deliverable does: the
/// text of the very revision it names, as the hub keeps it, is the text
/// PandaDoc gave for the document this call sends.
fn document_fits(hosted: &Hosted, deliverables: &[PreflightDeliverable]) -> Result<(), String> {
    let said = hosted.content_sha256.as_deref().ok_or("what the document says was not read")?;
    let [pin] = deliverables else { return Err(format!("it pins {} Deliverables, and the call sends one document: pin the one that holds its text", deliverables.len())) };
    // Its newest one could change after the yes.
    let revision = pin.revision.clone().ok_or("its Deliverable names no `revision`: pin the committed one the member is shown")?;
    let pinned = match hosted.pinned_deliverables.get(&(pin.deliverable.clone(), revision)) {
        Some(Ok(pinned)) => pinned,
        Some(Err(why)) => return Err(format!("its Deliverable cannot be checked against the document: {why}")),
        None => return Err("its Deliverable was not read to check against the document: call again".into()),
    };
    if let Some(said) = pin.media_type.as_deref().filter(|media| !plain_text(media)).or(pin.title.as_deref().filter(|title| !opens_as_text(title))) {
        return Err(format!("it calls its Deliverable `{}`, and it is plain text: say `text/plain`, titled like `NDA.txt`", cut(said, 80)));
    }
    if let Some(provider) = &pinned.provider {
        if !provider.trim().eq_ignore_ascii_case(PANDADOC) || hosted.document_id.is_none() || pinned.external_id != hosted.document_id {
            return Err("its Deliverable is another document than the one the call sends".into());
        }
        if let (Some(kept), Some(now)) = (&pinned.external_version, &hosted.content_modified) {
            if kept != now {
                return Err("its Deliverable holds another version of the document than the one the call sends".into());
            }
        }
    }
    if pinned.norm_sha256 != said {
        return Err("the document does not say what its pinned Deliverable does: read it again (`documents_content_get`, `content_format: \"markdown\"`), commit that text as the Deliverable's next revision and ask with that one".into());
    }
    Ok(())
}

fn values_say_email(value: &Value) -> bool {
    match value {
        Value::Object(map) => map.values().any(values_say_email),
        Value::Array(items) => items.iter().any(values_say_email),
        Value::String(s) => bind::an_email(s.trim()),
        _ => false,
    }
}

/// The most facts an approval holds.
const FACTS_MOST: usize = pill_proto::ask::PREFLIGHT_FACTS_MOST;

/// What a refusal asks of the approval: enough to raise one that fits the
/// first time; none, where no approval would.
pub(super) fn asked_for(need: &Need, hosted: &Hosted) -> Option<String> {
    if hosted.refused.is_some() || hosted.asked.len() + hosted.must.len() > FACTS_MOST {
        return None;
    }
    let mut fields = match need.category {
        PreflightKind::Signature => format!("`category: \"signature\"`, `integration_id: \"{}\"`, an `action` that says {}", need.integration, said_as(need, hosted)),
        _ => format!("`category: \"finance\"`, `integration_id: \"{}\"`, an `action` that says {}, `totals` with a `currency` and, where the call or its record says an amount, the exact `total` in minor units", need.integration, said_as(need, hosted)),
    };
    if need.dispatch {
        fields.push_str(", in `deliverables` the one Deliverable that holds the document's text (what `documents_content_get` gives with `content_format: \"markdown\"`, committed as a `text/plain` file the hub keeps, named like `NDA.txt`, and not renamed or changed once asked) with its committed `revision`");
    }
    if need.signers {
        fields.push_str(", each person in `signers` with their email, their signing `order`, and the `role` `CC` where they only get a copy");
    }
    // Whom a change of recipients is about is said by the signers.
    let people = need.signers && !need.dispatch;
    let facts: Vec<String> = hosted.asked.iter().chain(&hosted.must).filter(|f| !(people && (f.values.iter().all(|v| bind::an_email(v)) || contact_key(need) == Some(folded(&f.label).as_str())))).map(Fact::asked).collect();
    if !facts.is_empty() {
        fields.push_str(&format!(", and these `facts`, each with this very `label` and `value`: {}", facts.join("; ")));
    }
    if need.dispatch {
        fields.push_str("; and the `Content date modified` that `documents_details_get` gives");
    }
    Some(fields)
}

/// Why no approval would do, for [`refusal`].
pub(super) fn never(need: &Need) -> Option<String> {
    let hosted = need.hosted.as_ref()?;
    if let Some(why) = hosted.refused {
        return Some(format!("{} `{}` is not run from Pill: {why}.", provider_word(need.integration), need.op));
    }
    (hosted.asked.len() + hosted.must.len() > FACTS_MOST).then(|| format!("{} `{}` says {} things an approval would have to name, and one holds {FACTS_MOST}: say less in one call.", provider_word(need.integration), need.op, hosted.asked.len() + hosted.must.len()))
}

// ------------------------------------------------------------- after the call

/// The records an answer is, each opened: its structured content and each text
/// of its content, or the answer itself. What stands inside one (a refund's
/// charge, an error's words) is not the outcome.
fn outcomes(answer: &str) -> Vec<Value> {
    let answer = opened(&serde_json::from_str::<Value>(answer.trim()).unwrap_or(Value::Null));
    let mut out: Vec<Value> = answer.get("structuredContent").into_iter().cloned().collect();
    out.extend(answer.get("content").and_then(Value::as_array).into_iter().flatten().filter_map(|c| c.get("text")).cloned());
    if answer.get("content").is_none() && out.is_empty() {
        out.push(answer);
    }
    out.retain(Value::is_object);
    out
}

/// How the record an operation gives back says it went.
#[derive(Clone, Copy)]
enum Says {
    /// By its `status`: the ones that finish this operation, the ones that end
    /// it unmade, and the ones it goes on from. Any other, or none, says
    /// nothing sure.
    Status { done: &'static [&'static str], failed: &'static [&'static str], going: &'static [&'static str] },
    /// By being there: Stripe gives this record no status of its own.
    Made,
    /// By `deleted: true`.
    Deleted,
}

/// What each operation gives back (its record's `object`), and how that says it
/// went (<https://docs.stripe.com/api>); none, for one Pill has no words for,
/// whose outcome is checked at Stripe. `now`: a payment or setup intent confirmed
/// as it is made.
fn gives_back(op: &str, now: bool) -> Option<(&'static str, Says)> {
    const fn by(done: &'static [&'static str], failed: &'static [&'static str], going: &'static [&'static str]) -> Says {
        Says::Status { done, failed, going }
    }
    // Every status each record has, for a change that leaves it where it was.
    const REFUND_ANY: &[&str] = &["pending", "requires_action", "succeeded", "failed", "canceled"];
    const INTENT_ANY: &[&str] = &["requires_payment_method", "requires_confirmation", "requires_action", "processing", "requires_capture", "canceled", "succeeded"];
    const INVOICE_ANY: &[&str] = &["draft", "open", "paid", "uncollectible", "void"];
    const SUBSCRIPTION_ANY: &[&str] = &["incomplete", "incomplete_expired", "trialing", "active", "past_due", "canceled", "unpaid", "paused"];
    const DISPUTE_ANY: &[&str] = &["warning_needs_response", "warning_under_review", "warning_closed", "needs_response", "under_review", "won", "lost", "prevented"];
    Some(match canonical(op) {
        "PostRefunds" | "PostChargesChargeRefund" | "PostChargesChargeRefunds" => ("refund", by(&["succeeded"], &["failed", "canceled"], &["pending", "requires_action"])),
        "PostRefundsRefund" => ("refund", by(REFUND_ANY, &[], &[])),
        "PostRefundsRefundCancel" => ("refund", by(&["canceled"], &[], &[])),
        "PostCharges" | "PostChargesChargeCapture" => ("charge", by(&["succeeded"], &["failed"], &["pending"])),
        // Made ready, it waits for a way to pay or to be confirmed.
        "PostPaymentIntents" if !now => ("payment_intent", by(&["requires_payment_method", "requires_confirmation"], &[], &[])),
        "PostPaymentIntents" | "PostPaymentIntentsIntentConfirm" | "PostPaymentIntentsIntentCapture" => ("payment_intent", by(&["succeeded"], &["canceled"], &["processing", "requires_capture", "requires_action"])),
        "PostPaymentIntentsIntent" => ("payment_intent", by(INTENT_ANY, &[], &[])),
        "PostPaymentIntentsIntentCancel" => ("payment_intent", by(&["canceled"], &[], &[])),
        "PostPayouts" => ("payout", by(&["paid"], &["failed", "canceled"], &["pending", "in_transit"])),
        "PostPayoutsPayoutCancel" => ("payout", by(&["canceled"], &[], &[])),
        "PostTransfers" => ("transfer", Says::Made),
        "PostTransfersIdReversals" => ("transfer_reversal", Says::Made),
        "PostTopups" => ("topup", by(&["succeeded"], &["failed", "canceled", "reversed"], &["pending"])),
        "PostTopupsTopupCancel" => ("topup", by(&["canceled"], &[], &[])),
        "PostInvoices" => ("invoice", by(&["draft"], &[], &[])),
        "PostInvoicesInvoice" => ("invoice", by(INVOICE_ANY, &[], &[])),
        "PostInvoicesInvoiceFinalize" | "PostInvoicesInvoiceSend" => ("invoice", by(&["open", "paid"], &[], &[])),
        "PostInvoicesInvoicePay" => ("invoice", by(&["paid"], &[], &[])),
        "PostInvoicesInvoiceVoid" => ("invoice", by(&["void"], &[], &[])),
        "PostInvoicesInvoiceMarkUncollectible" => ("invoice", by(&["uncollectible"], &[], &[])),
        "DeleteInvoicesInvoice" => ("invoice", Says::Deleted),
        "PostInvoiceitems" | "PostInvoiceitemsInvoiceitem" => ("invoiceitem", Says::Made),
        "DeleteInvoiceitemsInvoiceitem" => ("invoiceitem", Says::Deleted),
        "PostCreditNotes" => ("credit_note", by(&["issued"], &[], &[])),
        "PostCreditNotesIdVoid" => ("credit_note", by(&["void"], &[], &[])),
        "PostSubscriptions" => ("subscription", by(&["active", "trialing"], &["incomplete_expired", "canceled"], &["incomplete"])),
        "PostSubscriptionsSubscriptionExposedId" => ("subscription", by(SUBSCRIPTION_ANY, &[], &[])),
        "DeleteSubscriptionsSubscriptionExposedId" => ("subscription", by(&["canceled"], &[], &[])),
        "PostDisputesDispute" => ("dispute", by(DISPUTE_ANY, &[], &[])),
        "PostDisputesDisputeClose" => ("dispute", by(&["lost", "warning_closed"], &[], &[])),
        "PostCheckoutSessions" => ("checkout.session", by(&["open", "complete"], &["expired"], &[])),
        "PostPaymentLinks" => ("payment_link", Says::Made),
        "PostSetupIntents" if now => ("setup_intent", SETUP_CONFIRMED),
        op => return STRIPE_PLAIN.iter().find(|(own, ..)| *own == op).map(|(_, object, says)| (*object, *says)),
    })
}

/// How one of Stripe's own records says an operation went; none, where it is
/// not the record that operation gives back.
fn told_by(need: &Need, record: &Value) -> Option<Ended> {
    let (object, says) = gives_back(&need.op, need.hosted.as_ref().is_some_and(|h| h.confirm_now))?;
    let text = |key: &str| at(record, key).and_then(Value::as_str).map(str::trim).unwrap_or_default();
    if text("object") != object || text("id").is_empty() {
        return None;
    }
    Some(match says {
        Says::Made if at(record, "deleted").is_some_and(self::says) => Ended::Unknown,
        Says::Made => Ended::Done,
        Says::Deleted if at(record, "deleted") == Some(&Value::Bool(true)) => Ended::Done,
        Says::Deleted => Ended::Unknown,
        Says::Status { failed, .. } if failed.contains(&text("status")) => Ended::Failed,
        // A charge only held on the card: its money is not taken.
        Says::Status { .. } if object == "charge" && at(record, "captured") == Some(&Value::Bool(false)) => Ended::Pending,
        Says::Status { done, .. } if done.contains(&text("status")) => Ended::Done,
        Says::Status { going, .. } if going.contains(&text("status")) => Ended::Pending,
        Says::Status { .. } => Ended::Unknown,
    })
}

/// How a call Stripe answered stands. An error is never waiting: whatever it
/// mentions, nothing more comes of it. Otherwise it waits where Stripe gave an
/// approval request that says itself it is pending, with its link in Stripe's
/// Dashboard; the record the operation gives back says the rest
/// ([`gives_back`]). Anything else is not known, and checked at Stripe.
pub(super) fn stripe_ended(need: &Need, answer: &str, failed: bool) -> Ended {
    const PENDING: [&str; 5] = ["pending", "pendingapproval", "requiresapproval", "awaitingapproval", "approvalpending"];
    if failed {
        return failure_ended(answer);
    }
    let word = |v: Option<&Value>| v.and_then(Value::as_str).map(folded).unwrap_or_default();
    let linked = |v: &Value| ["approvalurl", "approvalpageurl", "url"].iter().any(|key| at(v, key).and_then(Value::as_str).is_some_and(|u| u.starts_with("https://dashboard.stripe.com/")));
    let a_request = |v: &Value| word(at(v, "object")).contains("approvalrequest");
    let (mut told, mut asks) = (None, false);
    for outcome in outcomes(answer) {
        // The request itself, or what holds it by its name or id and is no
        // record of another kind, whose status would be its own.
        let request = at(&outcome, "approvalrequest").filter(|v| v.is_object());
        let holds = request.is_some() || at(&outcome, "approvalrequestid").is_some_and(says) || at(&outcome, "approvalrequest").is_some_and(says);
        let bare = at(&outcome, "object").is_none();
        let pending = |v: &Value| PENDING.contains(&word(at(v, "status")).as_str()) || PENDING.contains(&word(at(v, "state")).as_str());
        let waits = (a_request(&outcome) && pending(&outcome) && linked(&outcome))
            || (holds && bare && pending(&outcome) && linked(&outcome))
            || request.is_some_and(|r| pending(r) && (linked(r) || linked(&outcome)));
        if waits {
            return Ended::Waiting;
        }
        asks |= a_request(&outcome) || (holds && bare) || request.is_some();
        if let Some(ended) = told_by(need, &outcome) {
            // Two records that disagree say nothing sure.
            told = Some(if told.is_some_and(|had| had != ended) { Ended::Unknown } else { ended });
        }
    }
    match told {
        // A request beside it that is not pending says nothing sure of it.
        Some(Ended::Done | Ended::Pending) if asks => Ended::Unknown,
        Some(ended) => ended,
        None => Ended::Unknown,
    }
}

/// The provider's ids out of its answer, a record's own bare `id` included;
/// where it says none, the records the call named.
pub(super) fn with_ids(mut out: Extracted, need: &Need, answer: &str) -> Extracted {
    const KEYS: [&str; 16] = ["id", "uuid", "documentid", "refundid", "orderid", "captureid", "subscriptionid", "billid", "reimbursementid", "expenseid", "transactionid", "cardid", "limitid", "requestid", "approvalrequestid", "recipientid"];
    // The amount and the status keep their place among the references.
    const MOST: usize = 8;
    let Some(hosted) = &need.hosted else { return out };
    let mut found = Vec::new();
    let opened = opened(&serde_json::from_str::<Value>(answer.trim()).unwrap_or(Value::Null));
    values_under(&opened, &KEYS, &mut found, 0);
    for id in found.iter().filter_map(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty() && s.len() <= 120) {
        if !out.ids.iter().any(|had| had == id) {
            out.ids.push(id.to_owned());
        }
    }
    if out.ids.is_empty() {
        out.ids.extend(hosted.ids.iter().cloned());
    }
    out.ids.truncate(MOST);
    out
}

#[cfg(test)]
mod tests;
