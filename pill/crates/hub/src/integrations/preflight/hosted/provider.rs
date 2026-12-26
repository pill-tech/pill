//! What a held call leaves to its server's own record, read there just before
//! the approval is checked: the amount and payee of a bill approved by its id,
//! the currency of a charge refunded, who a document goes to and when it last
//! changed. A record that cannot be read, or does not say, refuses the call.

use super::super::*;
use super::bind::{an_email, decimal, Decimal, Fact, ONE};
use super::{a_group, Hosted, Known, Units, GROUP};

/// What a read is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    PayPalOrder,
    PayPalInvoice,
    PayPalDispute,
    RampBill,
    RampDraftBill,
    /// One of the reimbursements a list gives, by its id: waiting for this
    /// person's approval, or their own.
    RampReimbursement(String),
    RampOwnReimbursement(String),
    RampRequest,
    RampBooking,
    /// The fund whose limit is changed: the currency its limit is in.
    RampFund(String),
    /// One waiting to be approved.
    MercuryReimbursement,
    /// A Stripe record whose currency alone the call takes.
    StripeCurrency,
    /// A Stripe record's own amount, under this key.
    StripeAmount(&'static str),
    /// A Stripe price, times this many (in 10⁻¹²).
    StripePrice(Decimal),
    /// A PandaDoc document about to be sent.
    Document,
    /// The text of that document, held to the pinned Deliverable's.
    DocumentContent,
    /// One recipient of a PandaDoc document, by id.
    Recipient(String),
    /// The PandaDoc contact with this id, looked for by a signer's email.
    Contact { id: String, email: String },
}

/// One read of a server, made by the hub before the approval is checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    pub tool: &'static str,
    pub args: Value,
    pub kind: Kind,
}

/// Who a PandaDoc document goes to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    pub email: String,
    /// Gets a copy, and signs nothing.
    pub copied: bool,
    pub order: Option<i64>,
    /// The number it is texted to as well.
    pub texted: Option<String>,
}

/// A record out of an answer, past the wrappers a server may put round it.
fn record(answer: &Value) -> &Value {
    let mut at = answer;
    for _ in 0..3 {
        match at.as_object() {
            Some(map) if map.len() == 1 => match map.values().next() {
                Some(inner @ Value::Object(_)) => at = inner,
                _ => break,
            },
            _ => break,
        }
    }
    at
}

fn text<'a>(value: &'a Value, at: &str) -> Option<&'a str> {
    value.pointer(at).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

fn amount_of(value: Option<&Value>) -> Result<Decimal, String> {
    value.and_then(decimal).ok_or_else(|| "its record does not say its amount plainly".to_owned())
}

/// A quote as Ramp words it (`$1,234.56 USD`).
fn quoted(text: &str) -> Option<(Decimal, String)> {
    let (figure, code) = text.trim().rsplit_once(' ')?;
    if code.len() != 3 || !code.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    let figure: String = figure.trim_start_matches(|c: char| !c.is_ascii_digit() && c != '-').chars().filter(|c| *c != ',').collect();
    Some((decimal(&Value::String(figure))?, code.to_owned()))
}

/// The groups of names a record gives a payee, one of each to be named by the
/// approval.
fn names(of: &[Option<&str>]) -> Vec<Vec<String>> {
    let names: Vec<String> = of.iter().flatten().map(|s| (*s).to_owned()).collect();
    if names.is_empty() { Vec::new() } else { vec![names] }
}

/// Whose a Stripe record is: its customer, by any name the record gives; the
/// account a transfer went to; and for a dispute, which has no customer of its
/// own, the payment it takes back.
fn stripe_who(said: &Value) -> Result<Vec<Vec<String>>, String> {
    let of: &[&str] = match text(said, "/object") {
        Some("transfer") => &["/destination", "/destination/id"],
        Some("dispute") => &["/evidence/customer_name", "/evidence/customer_email_address", "/charge", "/charge/id", "/payment_intent", "/payment_intent/id"],
        _ => &["/customer", "/customer/id", "/customer/email", "/customer/name", "/customer_email", "/customer_name", "/receipt_email", "/billing_details/email", "/billing_details/name"],
    };
    let who = names(&of.iter().map(|at| text(said, at)).collect::<Vec<_>>());
    if who.is_empty() {
        return Err("its record does not say whose it is (no customer, email or name)".into());
    }
    Ok(who)
}

/// What a read answered, kept on the call it was made for.
pub(super) fn learn(hosted: &mut Hosted, read: &Read, answer: &Value) -> Result<(), String> {
    let said = record(answer);
    let asked = read.args.as_object().and_then(|map| map.iter().find(|(k, _)| ["documentid", "invoiceid", "billid", "bookingrequestid", "unifiedrequestid", "reimbursementid"].contains(&folded(k).as_str()) || *k == "id")).and_then(|(_, v)| v.as_str()).or_else(|| read.args.get("parameters").and_then(Value::as_object).and_then(|map| map.values().next()).and_then(Value::as_str));
    if read.kind == Kind::DocumentContent {
        return content(hosted, asked, answer);
    }
    // A record that says its id says this one's; a list's are looked through.
    if let (Some(asked), Some(id)) = (asked, text(said, "/id")) {
        if asked != id {
            return Err(ANOTHER.into());
        }
    }
    let mut known = Known::default();
    match &read.kind {
        Kind::PayPalOrder => {
            let units = said.get("purchase_units").and_then(Value::as_array).filter(|u| !u.is_empty()).ok_or("the order does not say what it is for")?;
            let mut all: Decimal = 0;
            for unit in units {
                all = all.checked_add(amount_of(unit.pointer("/amount/value"))?).ok_or("the order's amount is too large")?;
                let code = text(unit, "/amount/currency_code").ok_or("the order does not say its currency")?;
                if known.currency.as_deref().is_some_and(|c| c != code) {
                    return Err("the order is in more than one currency".into());
                }
                known.currency = Some(code.to_owned());
            }
            known.amount = Some(all);
            known.who = names(&[text(said, "/payer/email_address"), text(said, "/payer/payer_id")]);
            if known.who.is_empty() {
                return Err("the order does not say who pays it".into());
            }
        }
        Kind::PayPalInvoice => {
            let held = if said.get("amount").is_some() { said } else { said.get("template").unwrap_or(said) };
            known.amount = Some(amount_of(held.pointer("/amount/value"))?);
            known.currency = text(held, "/amount/currency_code").or_else(|| text(held, "/detail/currency_code")).map(str::to_owned);
            for to in held.get("primary_recipients").and_then(Value::as_array).into_iter().flatten() {
                known.who.extend(names(&[text(to, "/billing_info/email_address"), text(to, "/billing_info/business_name")]));
            }
            if known.who.is_empty() {
                return Err("the invoice does not say whom it bills".into());
            }
        }
        Kind::PayPalDispute => {
            known.amount = Some(amount_of(said.pointer("/dispute_amount/value"))?);
            known.currency = text(said, "/dispute_amount/currency_code").map(str::to_owned);
        }
        Kind::RampBill | Kind::RampDraftBill => {
            known.amount = Some(amount_of(said.get("amount"))?);
            known.currency = text(said, "/currency").map(str::to_owned);
            known.who = names(&[text(said, "/vendor_name")]);
            if known.who.is_empty() {
                return Err("the bill does not say its vendor".into());
            }
            if read.kind == Kind::RampDraftBill {
                hosted.must.push(Fact::new("Version", text(said, "/version").ok_or("the draft does not say its version")?));
            }
        }
        Kind::RampReimbursement(id) | Kind::RampOwnReimbursement(id) => {
            let own = matches!(read.kind, Kind::RampOwnReimbursement(_));
            let list = said.get("reimbursements").or_else(|| answer.get("reimbursements")).and_then(Value::as_array).ok_or("the reimbursements could not be listed")?;
            let one = list.iter().find(|r| text(r, "/id") == Some(id)).ok_or("Ramp does not list this reimbursement")?;
            known.amount = Some(amount_of(one.get(if own { "amount_decimal" } else { "amount" }))?);
            known.currency = text(one, "/currency").map(str::to_owned);
            known.who = names(&[text(one, if own { "/merchant_name" } else { "/user_name" })]);
            if known.who.is_empty() && !own {
                return Err("the reimbursement does not say whom it pays".into());
            }
        }
        Kind::MercuryReimbursement => {
            known.amount = Some(amount_of(said.get("amount"))?);
            known.currency = text(said, "/currency").map(str::to_owned);
            // Whom it pays back, by the id its record gives; the merchant is
            // whom they had paid.
            known.who = names(&[text(said, "/submitterUserId")]);
            if known.who.is_empty() {
                return Err("the reimbursement does not say whom it pays".into());
            }
        }
        Kind::RampFund(id) => {
            let funds = said.get("funds").or_else(|| answer.get("funds")).and_then(Value::as_array).ok_or("the fund could not be read")?;
            let fund = funds.iter().find(|f| text(f, "/id") == Some(id)).ok_or("Ramp gives no such fund")?;
            let (now, set) = (text(fund, "/balance_data/currency"), text(fund, "/restrictions_data/currency"));
            if now.is_some() && set.is_some() && now != set {
                return Err("the fund says two currencies".into());
            }
            known.currency = now.or(set).map(str::to_owned);
        }
        Kind::RampRequest => {
            // Its amount comes as a text, with its currency only sometimes; a
            // change of a fund's limit says both beside it.
            let quote = text(said, "/amount").and_then(quoted);
            let change = said.get("pending_fund_limit_request").filter(|c| c.is_object());
            let (amount, code) = match (quote, change) {
                (Some(quote), None) => quote,
                (quote, Some(change)) => {
                    let said = (amount_of(change.get("requested_amount"))?, text(change, "/currency").ok_or("the request does not say its currency")?.to_owned());
                    if quote.is_some_and(|quote| quote != said) {
                        return Err("the request says two amounts".into());
                    }
                    said
                }
                (None, None) => return Err("the request does not say its amount and currency plainly".into()),
            };
            (known.amount, known.currency) = (Some(amount), Some(code));
            known.who = names(&[text(said, "/request_name"), text(said, "/requester_name")]);
        }
        Kind::RampBooking => {
            let (amount, code) = text(said, "/total_amount").and_then(quoted).ok_or("the booking request does not say its total")?;
            (known.amount, known.currency) = (Some(amount), Some(code));
        }
        Kind::StripeCurrency => known.who = stripe_who(said)?,
        Kind::StripeAmount(key) => {
            known.amount = Some(amount_of(said.get(*key))?);
            known.who = stripe_who(said)?;
        }
        Kind::StripePrice(quantity) => {
            // Billed by use, or by the pack: not its price times a quantity.
            if text(said, "/recurring/usage_type") == Some("metered") || said.get("transform_quantity").is_some_and(|v| !v.is_null()) {
                return Err("a price is billed by use or by the pack, so what it comes to is not known".into());
            }
            let unit = amount_of(said.get("unit_amount").filter(|v| !v.is_null()).or_else(|| said.get("unit_amount_decimal")))?;
            known.amount = Some(unit.checked_mul(*quantity / ONE).filter(|_| *quantity % ONE == 0).ok_or("a price's quantity is not a whole number")?);
            known.price = true;
            if let Some(interval) = text(said, "/recurring/interval") {
                let many = said.pointer("/recurring/interval_count").and_then(Value::as_u64).unwrap_or(1);
                let fact = Fact::new("Billed every", &if many == 1 { interval.to_owned() } else { format!("{many} {interval}s") });
                if !hosted.must.contains(&fact) {
                    hosted.must.push(fact);
                }
            }
        }
        Kind::Document => return document(hosted, asked, said),
        Kind::DocumentContent => return content(hosted, asked, answer),
        Kind::Recipient(id) => {
            let person = said.get("recipients").and_then(Value::as_array).into_iter().flatten().find(|r| text(r, "/id") == Some(id)).ok_or("the document has no such recipient")?;
            hosted.resolved = Some(text(person, "/email").ok_or("the recipient has no email, and cannot be checked against the approval")?.to_owned());
            return Ok(());
        }
        Kind::Contact { id, email } => {
            if holds_contact(answer, id, email) {
                hosted.resolved = Some(email.clone());
            }
            return Ok(());
        }
    }
    if matches!(read.kind, Kind::StripeCurrency | Kind::StripeAmount(_) | Kind::StripePrice(_)) {
        known.currency = text(said, "/currency").map(str::to_ascii_uppercase);
    }
    if known.currency.is_none() {
        return Err("its record does not say its currency".into());
    }
    hosted.known.push(known);
    Ok(())
}

/// Everyone a document goes to, and when its content last changed: the
/// approval names both, so a draft changed after its yes is not sent on it.
fn document(hosted: &mut Hosted, asked: Option<&str>, said: &Value) -> Result<(), String> {
    let asked = asked.ok_or("the call names no document")?;
    if text(said, "/document_id").is_some_and(|id| id != asked) {
        return Err(ANOTHER.into());
    }
    hosted.document_id = Some(asked.to_owned());
    let to = said.get("recipients").and_then(Value::as_array).filter(|r| !r.is_empty()).ok_or("the document lists no recipients")?;
    let mut texts = std::collections::BTreeSet::new();
    for one in to {
        if a_group(one) {
            return Err(GROUP.into());
        }
        let email = text(one, "/email").filter(|e| an_email(e)).ok_or("a recipient of the document has no email and cannot be checked against the approval")?.to_lowercase();
        let copied = match text(one, "/recipient_type").map(str::to_ascii_lowercase).as_deref() {
            Some("signer") => false,
            Some("cc") => true,
            Some(other) => return Err(format!("{email} is a `{}` of the document, which an approval cannot say: it names who signs and who gets a copy", cut(other, 40))),
            None => return Err("the document does not say who signs and who gets a copy".into()),
        };
        let texted = texted(one, &email)?;
        // Which number is whose is said, not the numbers alone.
        texts.extend(texted.iter().map(|phone| format!("{email} at {phone}")));
        hosted.people.push(Person { email, copied, order: one.get("signing_order").and_then(Value::as_i64), texted });
    }
    if !texts.is_empty() {
        hosted.must.push(Fact::many("Texted too", texts));
    }
    let changed = text(said, "/content_date_modified").ok_or("the document does not say when its content last changed")?;
    hosted.must.push(Fact::new("Content date modified", changed));
    hosted.content_modified = Some(changed.to_owned());
    Ok(())
}

const ANOTHER: &str = "another record came back than the one asked for";

/// The format PandaDoc is asked for a document's text in (its
/// `content_format`, which it requires).
const FORMAT: &str = "markdown";

/// A text as it is compared: its line ends as `\n`, and none after its last
/// line. Nothing else of it is let differ.
pub(in super::super) fn normalize_doc_text(text: &str) -> String {
    text.replace("\r\n", "\n").trim_end_matches('\n').to_owned()
}

/// The most records a text is unwrapped from: a server that puts more round
/// one is not read.
const WRAPS_MOST: usize = 4;

/// The one name a server is known to put round an answer whole: what the MCP
/// SDKs put a tool's bare text or record under, to make structured content of it.
const WRAPPER: &str = "result";

const TWO_TEXTS: &str = "the document's content came back as two different texts";

/// What a document says, kept as the hash of its text. All of the answer is
/// looked at (`answer`: the tool's result whole), what stands beside a text
/// before the text itself: a block that is no text, two texts that differ, or
/// anything Pill does not know (a `truncated`, a next page) refuses the call,
/// so nothing the document says goes unseen.
fn content(hosted: &mut Hosted, asked: Option<&str>, answer: &Value) -> Result<(), String> {
    let mut said: Vec<String> = Vec::new();
    match answer.as_object().filter(|map| map.get("structuredContent").is_some_and(|v| !v.is_null()) || map.get("content").is_some_and(Value::is_array)) {
        Some(result) => {
            for (key, v) in result.iter().filter(|(_, v)| !v.is_null()) {
                match key.as_str() {
                    "structuredContent" if v.is_object() => said.push(text_in(hosted, asked, v, 0)?),
                    "structuredContent" => return Err("the document's content came back in a shape Pill does not know".into()),
                    "content" => said.extend(text_of_blocks(hosted, asked, v)?),
                    "isError" if *v == Value::Bool(false) => {}
                    _ => beside_text(hosted, asked, key, v)?,
                }
            }
        }
        // The record itself, or the text alone.
        None => said.push(text_in(hosted, asked, answer, 0)?),
    }
    let mut said = said.iter().map(|text| normalize_doc_text(text));
    let text = said.next().filter(|text| !text.trim().is_empty()).ok_or("PandaDoc gives no text for the document (an uploaded PDF may have none), so it cannot be checked against the pinned Deliverable")?;
    if said.any(|other| other != text) {
        return Err(TWO_TEXTS.into());
    }
    hosted.content_sha256 = Some(pill_proto::sha256_hex(text.as_bytes()));
    Ok(())
}

/// The text of a result's blocks, none for a list of none; a block that is
/// not text alone refuses the call.
fn text_of_blocks(hosted: &Hosted, asked: Option<&str>, blocks: &Value) -> Result<Option<String>, String> {
    let blocks = blocks.as_array().ok_or("the document's content came back in a shape Pill does not know")?;
    let mut texts = Vec::new();
    for block in blocks {
        let text = block.get("text").and_then(Value::as_str).filter(|_| block.get("type").and_then(Value::as_str) == Some("text"));
        texts.push(text.ok_or("the document's content is not text alone, and cannot be checked against the pinned Deliverable")?);
        for (key, v) in block.as_object().into_iter().flatten().filter(|(key, v)| !v.is_null() && !["type", "text", "annotations"].contains(&key.as_str())) {
            beside_text(hosted, asked, key, v)?;
        }
    }
    Ok(match texts.as_slice() {
        [] => None,
        [one] => Some(opened_text(hosted, asked, one, 0)?),
        all => Some(all.join("\n")),
    })
}

/// What stands beside a text, wherever in the answer: which document it is of
/// and its version, held to what was read before it. Anything else, whatever
/// it says, is not known to leave the text whole.
fn beside_text(hosted: &Hosted, asked: Option<&str>, key: &str, value: &Value) -> Result<(), String> {
    let said = value.as_str().map(str::trim);
    match folded(key).as_str() {
        "id" | "documentid" if asked.is_some() && said == asked => Ok(()),
        "id" | "documentid" => Err(ANOTHER.into()),
        "contentdatemodified" if hosted.content_modified.is_some() && said == hosted.content_modified.as_deref() => Ok(()),
        "contentdatemodified" => Err("the document changed while it was read: call again".into()),
        _ => Err(format!("the document's content came back with `{}`, which Pill does not know, so whether that is all of it cannot be told", cut(key, 40))),
    }
}

/// A text of the answer: the document's own, or the record it is given in.
fn opened_text(hosted: &Hosted, asked: Option<&str>, text: &str, depth: usize) -> Result<String, String> {
    match serde_json::from_str::<Value>(text.trim()) {
        Ok(inner @ Value::Object(_)) => text_in(hosted, asked, &inner, depth + 1),
        _ => Ok(text.to_owned()),
    }
}

/// The text a record of a document's content gives
/// (<https://developers.pandadoc.com/reference/get-document-content>:
/// `format` and `content`), of the very document and version read before it.
fn text_in(hosted: &Hosted, asked: Option<&str>, value: &Value, depth: usize) -> Result<String, String> {
    if depth > WRAPS_MOST {
        return Err("the document's content came back inside more records than Pill opens".into());
    }
    let map = match value {
        Value::String(text) => return Ok(text.clone()),
        Value::Object(map) => map,
        _ => return Err("the document's content came back in a shape Pill does not know".into()),
    };
    // Opened by name and one at a time, each counted, never as [`record`]
    // does: under a name Pill does not know, what is inside may be a part of
    // the document, or another's.
    let mut said = map.iter().filter(|(_, v)| !v.is_null());
    if let (Some((key, inner)), None) = (said.next(), said.next()) {
        match inner {
            Value::String(text) if key == WRAPPER => return opened_text(hosted, asked, text, depth),
            Value::Object(_) if key == WRAPPER => return text_in(hosted, asked, inner, depth + 1),
            _ => {}
        }
    }
    let mut found: Option<&str> = None;
    for (key, v) in map.iter().filter(|(_, v)| !v.is_null()) {
        match folded(key).as_str() {
            "content" | "markdown" | "text" | "body" => {
                let text = v.as_str().ok_or("the document's content is not a text")?;
                if found.is_some_and(|had| normalize_doc_text(had) != normalize_doc_text(text)) {
                    return Err(TWO_TEXTS.into());
                }
                found = Some(text);
            }
            "format" | "contentformat" if v.as_str().map(str::trim) == Some(FORMAT) => {}
            "format" | "contentformat" => return Err(format!("the document's content did not come back as {FORMAT}")),
            _ => beside_text(hosted, asked, key, v)?,
        }
    }
    found.map(str::to_owned).ok_or_else(|| "the document's content was not in the answer".to_owned())
}

/// The number a recipient is texted at, where the document is; an error for a
/// way of delivery that cannot be read, or that has no address.
fn texted(one: &Value, email: &str) -> Result<Option<String>, String> {
    let ways = match one.get("delivery_methods") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Object(ways)) => ways,
        Some(_) => return Err(format!("how the document reaches {email} cannot be read")),
    };
    let mut phone = None;
    for (way, on) in ways {
        match (way.as_str(), on) {
            (_, Value::Null | Value::Bool(false)) | ("email", Value::Bool(true)) => {}
            ("sms", Value::Bool(true)) => phone = Some(text(one, "/phone").filter(|p| p.chars().any(|c| c.is_ascii_digit())).ok_or_else(|| format!("{email} is texted the document too, and it does not say at what number"))?.to_owned()),
            _ => return Err(format!("how the document reaches {email} (`{}`) cannot be checked against the approval", cut(way, 40))),
        }
    }
    Ok(phone)
}

/// Whether a list of contacts holds the one with this id and this very email.
fn holds_contact(answer: &Value, id: &str, email: &str) -> bool {
    let list = answer.as_array().or_else(|| ["results", "contacts", "result", "data", "items"].iter().find_map(|key| answer.get(key)?.as_array()));
    list.into_iter().flatten().any(|one| text(one, "/id") == Some(id) && text(one, "/email").is_some_and(|e| e.eq_ignore_ascii_case(email)))
}

const WHY: &str = "Checking the amount and payee against the member's approval";

fn ramp(tool: &'static str, key: &str, id: &str, kind: Kind) -> Read {
    Read { tool, args: serde_json::json!({ key: id, "rationale": WHY }), kind }
}

/// What is read before a held call, by its tool (or Stripe's operation).
/// `prices`: the Stripe prices the call names ([`super::bind::Stated`]).
pub(super) fn reads(integration: &str, op: &str, args: &Value, prices: &[(String, Decimal)]) -> Result<Vec<Read>, String> {
    let at = |key: &str| text(args, &format!("/{key}")).map(str::to_owned);
    let need = |key: &str| at(key).ok_or_else(|| format!("the call names no `{key}`"));
    let one = |tool, key: &str, kind| -> Result<Vec<Read>, String> { Ok(vec![Read { tool, args: serde_json::json!({ key: need(key)? }), kind }]) };
    match (integration, op) {
        (PAYPAL, "pay_order") => one("get_order", "id", Kind::PayPalOrder),
        (PAYPAL, "send_invoice") => one("get_invoice", "invoice_id", Kind::PayPalInvoice),
        (PAYPAL, "activate_recurring_series") => one("get_recurring_series", "recurring_series_id", Kind::PayPalInvoice),
        (PAYPAL, "accept_dispute_claim") => one("get_dispute", "dispute_id", Kind::PayPalDispute),
        (RAMP, "approve_or_reject_bill") => Ok(vec![ramp("ramp_get_bill_details", "bill_id", &need("bill_id")?, Kind::RampBill)]),
        (RAMP, "submit_draft_bill") => Ok(vec![ramp("ramp_get_draft_bill_details", "bill_id", &need("draft_bill_id")?, Kind::RampDraftBill)]),
        (RAMP, "approve_or_reject_reimbursement") => Ok(vec![Read { tool: "ramp_get_reimbursements_for_approval", args: serde_json::json!({ "limit": 100, "rationale": WHY }), kind: Kind::RampReimbursement(need("reimbursement_id")?) }]),
        (RAMP, "submit_reimbursement") => Ok(vec![Read { tool: "ramp_get_user_recent_reimbursements", args: serde_json::json!({ "include_drafts": true, "limit": 100, "rationale": WHY }), kind: Kind::RampOwnReimbursement(need("reimbursement_uuid")?) }]),
        (RAMP, "approve_or_reject_request") => Ok(vec![ramp("ramp_get_unified_request_details", "unified_request_id", &need("unified_request_id")?, Kind::RampRequest)]),
        (RAMP, "travel_request_action") => Ok(vec![ramp("ramp_get_booking_request", "booking_request_id", &need("booking_request_id")?, Kind::RampBooking)]),
        (RAMP, "limit_increase" | "update_transaction_amount_limit") => {
            let fund = at("spend_allocation_id").ok_or("the limit is in the fund's own currency: name the fund by its `spend_allocation_id`, not by a card")?;
            Ok(vec![Read { tool: "ramp_get_funds", args: serde_json::json!({ "fund_uuid": fund, "include_restrictions": true, "rationale": WHY }), kind: Kind::RampFund(fund) }])
        }
        (MERCURY, "approve_reimbursement") => one("getReimbursement", "reimbursementId", Kind::MercuryReimbursement),
        (PANDADOC, "documents_send") => {
            let id = need("document_id")?;
            // Its text last: a change between the two is caught by it.
            Ok(vec![
                Read { tool: "documents_details_get", args: serde_json::json!({ "document_id": id }), kind: Kind::Document },
                Read { tool: "documents_content_get", args: serde_json::json!({ "document_id": id, "content_format": FORMAT }), kind: Kind::DocumentContent },
            ])
        }
        (PANDADOC, "recipients_delete") => Ok(vec![Read { tool: "documents_details_get", args: serde_json::json!({ "document_id": need("document_id")? }), kind: Kind::Recipient(need("recipient_id")?) }]),
        // An edit that gives no email: whose it is, as it stands.
        (PANDADOC, "recipients_edit") if at("email").is_none() => Ok(vec![Read { tool: "documents_details_get", args: serde_json::json!({ "document_id": need("document_id")? }), kind: Kind::Recipient(need("recipient_id")?) }]),
        (STRIPE, _) => stripe(op, args, prices),
        _ => Ok(Vec::new()),
    }
}

/// Stripe's reads: the record an operation acts on, and each price it names
/// by id, in the very account and mode the call names.
fn stripe(op: &str, args: &Value, prices: &[(String, Decimal)]) -> Result<Vec<Read>, String> {
    let parameters = super::at(args, "parameters").unwrap_or(&Value::Null);
    let given = |key: &str| text(parameters, &format!("/{key}"));
    let read = |operation: &str, key: &str, id: &str, kind: Kind| {
        let mut call = serde_json::json!({ "stripe_api_operation_id": operation, "parameters": { key: id } });
        for own in ["livemode", "stripe_context"] {
            if let Some(v) = super::at(args, &folded(own)) {
                call[own] = v.clone();
            }
        }
        Read { tool: "stripe_api_read", args: call, kind }
    };
    let of = |key: &str| given(key).ok_or_else(|| format!("the call names no `{key}`"));
    let mut out = match op {
        "PostRefunds" => match (given("charge"), given("payment_intent")) {
            (Some(charge), _) => vec![read("GetChargesCharge", "charge", charge, Kind::StripeCurrency)],
            (None, Some(intent)) => vec![read("GetPaymentIntentsIntent", "intent", intent, Kind::StripeCurrency)],
            (None, None) => return Err("the refund names no `charge` or `payment_intent`".into()),
        },
        "PostChargesChargeRefund" | "PostChargesChargeRefunds" | "PostChargesChargeCapture" => vec![read("GetChargesCharge", "charge", of("charge")?, Kind::StripeCurrency)],
        "PostPaymentIntentsIntentCapture" => vec![read("GetPaymentIntentsIntent", "intent", of("intent")?, Kind::StripeCurrency)],
        "PostPaymentIntentsIntentConfirm" => vec![read("GetPaymentIntentsIntent", "intent", of("intent")?, Kind::StripeAmount("amount"))],
        "PostTransfersIdReversals" => vec![read("GetTransfersTransfer", "transfer", of("id")?, Kind::StripeCurrency)],
        "PostCreditNotes" => vec![read("GetInvoicesInvoice", "invoice", of("invoice")?, Kind::StripeCurrency)],
        "PostInvoicesInvoicePay" => vec![read("GetInvoicesInvoice", "invoice", of("invoice")?, Kind::StripeAmount("amount_remaining"))],
        "PostInvoicesInvoiceSend" | "PostInvoicesInvoiceFinalize" | "PostInvoicesInvoice" if op != "PostInvoicesInvoice" || super::advances(parameters) => vec![read("GetInvoicesInvoice", "invoice", of("invoice")?, Kind::StripeAmount("total"))],
        "PostDisputesDisputeClose" => vec![read("GetDisputesDispute", "dispute", of("dispute")?, Kind::StripeAmount("amount"))],
        _ => Vec::new(),
    };
    out.extend(prices.iter().map(|(id, quantity)| read("GetPricesPrice", "price", id, Kind::StripePrice(*quantity))));
    if out.len() > 8 {
        return Err("the call names more prices than Pill reads for one approval".into());
    }
    Ok(out)
}

/// The units a server's amounts are in.
pub(super) fn units(integration: &str) -> Units {
    if integration == STRIPE { Units::Minor } else { Units::Major }
}
