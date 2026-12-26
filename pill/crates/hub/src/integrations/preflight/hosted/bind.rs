//! What a held call says, all of it: every value it carries is an amount
//! checked against the approval's total, or a fact the approval names word for
//! word under the call's own name for it, or one of a few keys that change
//! nothing ([`HARMLESS`]). Nothing is left out in silence: what Pill does not
//! know is named by the approval, or the call is refused.

use std::collections::{BTreeMap, BTreeSet};

use super::super::*;
use super::{Act, Each, Hosted, Known, SaidIn, Units};

/// A decimal in units of 10⁻¹², exact.
pub(in super::super) type Decimal = i128;
pub(in super::super) const ONE: Decimal = 1_000_000_000_000;

/// The most characters of a fact's label and value the approval card draws
/// (`preflightApproval.ts` `readFact`): what it cuts, the member never saw.
const LABEL_SHOWN: usize = 60;
const VALUE_SHOWN: usize = 240;

/// Keys that change nothing the approval is about, wherever they stand: a
/// memo and a record's own notes.
const HARMLESS: [&str; 6] = ["memo", "externalmemo", "note", "notes", "description", "metadata"];
/// Beside them, among a call's own settings alone: why the agent calls, its
/// bookkeeping, and flags that say the person agreed, which the approval
/// itself is. Deeper, the same word is the server's (a Stripe payment's
/// `confirm` charges it at once, a refund's `reason` blocks its card).
const HARMLESS_AT_TOP: [&str; 17] = [
    "rationale",
    "thoughts",
    "reason",
    "userreason",
    "rejectionreason",
    "conversationid",
    "idempotencykey",
    "selectionsurfacecallid",
    "seatselectionsurfacecallid",
    "airlinecreditsurfacecallid",
    "humanconfirmation",
    "confirm",
    "confirmed",
    "userconfirmation",
    "userconfirmedlimitincrease",
    "userconfirmedincreasetype",
    "stripeapioperationid",
];
/// Beside them, what only words a line of an invoice or an order.
const LINE_PROSE: [&str; 5] = ["name", "description", "title", "sku", "unitofmeasure"];
/// The keys that say how many of a price: Stripe's two, and the short form of
/// one, which no server here publishes.
const QUANTITIES: [&str; 3] = ["quantity", "quantitydecimal", "qty"];
/// The keys a call lists its lines under.
const LINE_LISTS: [&str; 5] = ["items", "lineitems", "invoiceitems", "lines", "addinvoiceitems"];

/// A plain amount (`500`, `"49.00"`): never signed, grouped, in scientific
/// notation or with a currency's sign, none of which are read the same way
/// everywhere.
pub(in super::super) fn decimal(value: &Value) -> Option<Decimal> {
    let text = match value {
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.trim().to_owned(),
        _ => return None,
    };
    let (whole, part) = text.split_once('.').unwrap_or((&text, ""));
    if whole.is_empty() || part.len() > 12 || !whole.bytes().chain(part.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let part: Decimal = format!("{part:0<12}").parse().ok()?;
    whole.parse::<Decimal>().ok()?.checked_mul(ONE)?.checked_add(part)
}

/// What a money key's value is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    /// What the call moves.
    Moves,
    /// On top of its items: a fee, a tax, shipping, a tip.
    Extra,
    /// Off them: a discount, under its server's own key alone
    /// ([`Hosted::off`]). Another's name for one lowers nothing.
    Off,
    /// Its items before what is on top.
    Subtotal,
    /// One unit's price, times its quantity.
    Unit,
}

/// What a key says its value is; none is no amount, and is then named by the
/// approval as any other value is, never dropped.
fn class_of(key: &str) -> Option<Class> {
    // Beside an amount (`limit_type`, `tax_percent`), never one.
    const NOT_MONEY: [&str; 21] = ["percent", "percentage", "rate", "rates", "count", "cycles", "cycle", "frequency", "interval", "id", "ids", "uuid", "uuids", "type", "currency", "date", "name", "mode", "at", "url", "status"];
    // Amounts beside the one that moves: a guard, a floor, a member's share.
    const APART: [&str; 6] = ["expectedcurrentlimit", "minimumpartialpaymentamount", "defaultmemberlimitamount", "outstandingbalance", "amountthreshold", "thresholdamount"];
    let (words, whole) = (name_words(key), folded(key));
    let has = |list: &[&str]| words.iter().any(|w| list.contains(&w.as_str()));
    if has(&NOT_MONEY) || APART.contains(&whole.as_str()) {
        return None;
    }
    if ["unitamount", "unitamountdecimal", "unitprice", "itemcost", "price"].contains(&whole.as_str()) {
        return Some(Class::Unit);
    }
    if whole == "subtotal" {
        return Some(Class::Subtotal);
    }
    if has(&["fee", "tax", "taxes", "shipping", "tip", "handling", "insurance"]) {
        return Some(Class::Extra);
    }
    has(&["amount", "limit", "total", "cost", "price"]).then_some(Class::Moves)
}

/// One thing the approval names: its label, as the call calls it, and every
/// value the call gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fact {
    pub label: String,
    pub values: BTreeSet<String>,
    /// A bank account's number: a refusal says its last four alone.
    secret: bool,
}

impl Fact {
    pub(super) fn new(label: &str, value: &str) -> Fact {
        Fact { label: label.to_owned(), values: BTreeSet::from([value.to_owned()]), secret: false }
    }

    pub(super) fn many(label: &str, values: BTreeSet<String>) -> Fact {
        Fact { label: label.to_owned(), values, secret: false }
    }

    /// Whether the approval's facts say exactly this, where the member saw it:
    /// under this label, these values and no other. A value may stand after
    /// its name (`Acme checking (acc-1)`), and a long text go on over several
    /// facts of the same label.
    pub(super) fn said_by(&self, facts: &[pill_proto::PreflightFact]) -> bool {
        let label = folded(&self.label);
        let given: Vec<String> = facts.iter().filter(|f| !label.is_empty() && folded(&f.label) == label && drawn(&f.label, LABEL_SHOWN) && drawn(&f.value, VALUE_SHOWN)).map(|f| spaced(&f.value)).collect();
        let wanted: Vec<String> = self.values.iter().map(|v| spaced(v)).collect();
        // A figure or a setting has no name to stand after (`10 (900)`).
        let nameable = |want: &str| !["true", "false", "none"].contains(&want) && want.contains(char::is_alphabetic);
        let is = |said: &str, want: &str| same(said, want) || said.strip_suffix(')').filter(|_| nameable(want)).and_then(|s| s.rsplit_once(" (")).is_some_and(|(_, inner)| same(inner, want));
        let covers = |items: &[&str]| !items.is_empty() && items.iter().all(|i| wanted.iter().any(|w| is(i, w))) && wanted.iter().all(|w| items.iter().any(|i| is(i, w)));
        let whole: Vec<&str> = given.iter().map(String::as_str).collect();
        let split: Vec<&str> = given.iter().flat_map(|g| g.split(", ")).collect();
        (wanted.len() == 1 && !given.is_empty() && same(&given.join(" "), &wanted[0])) || covers(&whole) || covers(&split)
    }

    /// As a refusal asks for it.
    pub(super) fn asked(&self) -> String {
        let value = self.values.iter().map(|v| if self.secret { format!("the number ending {}, in full", last_four(v)) } else { cut(v, 80) }).collect::<Vec<_>>().join(", ");
        format!("`{}`: `{value}`", self.label)
    }
}

fn drawn(text: &str, most: usize) -> bool {
    text.trim().chars().count() <= most
}

fn spaced(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The same value: to the letter, but an email address in any case.
fn same(a: &str, b: &str) -> bool {
    a == b || (an_email(a) && a.eq_ignore_ascii_case(b))
}

fn last_four(number: &str) -> &str {
    let from = number.char_indices().rev().nth(3).map_or(0, |(at, _)| at);
    &number[from..]
}

pub(super) fn an_email(text: &str) -> bool {
    !text.contains(char::is_whitespace) && text.split_once('@').is_some_and(|(who, at)| !who.is_empty() && at.contains('.') && !at.contains('@'))
}

/// A key as a person reads it (`sourceAccountId` is `Source account ID`).
fn worded(path: &[String]) -> String {
    let mut out = path.iter().flat_map(|p| name_words(p)).map(|w| if ["id", "ids", "uuid", "uuids", "url", "cc"].contains(&w.as_str()) { w.to_uppercase() } else { w }).collect::<Vec<_>>().join(" ");
    if let Some(first) = out.get(..1).map(str::to_uppercase) {
        out.replace_range(..1, &first);
    }
    out
}

const TOO_LARGE: &str = "the call's amounts are larger than Pill checks";

/// Everything a call says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stated {
    /// What it moves, summed over a list by the key it is under: two cards
    /// of 500 are 1,000.
    moves: BTreeMap<String, Decimal>,
    /// Its items' prices × quantities (in units of 10⁻²⁴), and their own
    /// totals.
    units: Option<Decimal>,
    lines: BTreeMap<String, Decimal>,
    extras: Vec<Decimal>,
    off: Vec<Decimal>,
    subtotals: Vec<Decimal>,
    currencies: BTreeSet<String>,
    /// The currencies a price has other amounts in (Stripe's
    /// `currency_options`): any but the approved one refuses the call, and none
    /// says which currency the call's own amount is in.
    options: BTreeSet<String>,
    /// An amount whose own key says it is in US dollars (`amount_usd`), and
    /// one whose key says nothing of it.
    in_usd: bool,
    unsaid: bool,
    /// The Stripe prices it names by id, each with how many of it: what they
    /// come to is read from Stripe ([`super::provider`]).
    pub(super) prices: Vec<(String, Decimal)>,
    /// A percentage that is not zero (a tax's, a discount's).
    percent: bool,
    /// Every other value, by where it stands.
    named: BTreeMap<Vec<String>, BTreeSet<String>>,
}

struct Walk<'a> {
    out: Stated,
    stripe: bool,
    /// Its approval has a total to check amounts against; one with none (a
    /// document's) names them as it does the rest.
    money: bool,
    /// An edit says what it clears: nothing given is something said.
    clears: bool,
    decided: &'a [&'static str],
    off: &'a [&'static str],
    said_in: SaidIn,
    apart: &'a [&'static str],
    /// Whether the quantity in force went into the total.
    counted: bool,
}

/// How many of a price: none said, or what is said, where it is a figure.
type Count<'a> = Option<(&'a str, Option<Decimal>)>;

fn how_many(count: Count<'_>) -> Result<Decimal, String> {
    match count {
        None => Ok(ONE),
        Some((key, None)) => Err(format!("the call's `{key}` is not a plain number")),
        // A server that reads no such spelling takes one, not a part of one.
        Some((key, Some(n))) if n < ONE && !["quantity", "quantity_decimal"].contains(&key) => Err(format!("the call's `{key}` is not how its server spells a quantity")),
        Some((_, Some(n))) => Ok(n),
    }
}

impl Stated {
    /// `args` as [`super::opened`].
    pub(super) fn of(args: &Value, integration: &str, hosted: &Hosted) -> Result<Stated, String> {
        let acts = hosted.acts;
        let mut walk = Walk { out: Stated::default(), stripe: integration == STRIPE, money: integration != PANDADOC, clears: acts.is_empty() || acts.contains(&Act::Edit), decided: &hosted.decided, off: hosted.off, said_in: hosted.said_in, apart: hosted.apart, counted: false };
        match args {
            Value::Null => {}
            Value::Object(_) => walk.object(args, &[], None, false, None)?,
            _ => return Err("the call's arguments are not an object".into()),
        }
        Ok(walk.out)
    }

    /// The values it names, each under the shortest name no other shares.
    pub(super) fn facts(&self) -> Vec<Fact> {
        // Alone, these words name nothing.
        const BARE: [&str; 9] = ["id", "ids", "uuid", "value", "type", "name", "enabled", "key", "kind"];
        self.named
            .iter()
            .map(|(path, values)| {
                let ends = |by: usize| path[path.len() - by..].iter().map(|p| folded(p)).collect::<String>();
                let mut by = 1;
                while by < path.len() && ((by == 1 && BARE.contains(&ends(1).as_str())) || self.named.keys().any(|other| other != path && other.iter().map(|p| folded(p)).collect::<String>().ends_with(&ends(by)))) {
                    by += 1;
                }
                let last = folded(&path[path.len() - 1]);
                let secret = ["accountnumber", "iban", "clabe", "bban"].iter().any(|k| last.ends_with(k));
                Fact { label: worded(&path[path.len() - by..]), values: values.clone(), secret }
            })
            .collect()
    }

    /// Whether it says any amount at all, one on top of another included.
    pub(super) fn says_an_amount(&self) -> bool {
        !(self.moves_nothing() && self.extras.is_empty() && self.off.is_empty() && self.subtotals.is_empty())
    }

    fn moves_nothing(&self) -> bool {
        self.moves.is_empty() && self.lines.is_empty() && self.units.is_none() && self.prices.is_empty()
    }
}

/// Whether a value stands where its server reads one: `own` is its path, a
/// list's place in it left out.
fn stands_at(at: &[String], own: &str) -> bool {
    at.iter().map(|p| p.split(' ').next().unwrap_or_default()).eq(own.split('.'))
}

impl Walk<'_> {
    /// Whether this is where the tool reads its currency. Under any other key
    /// or in any other place it is a value as the rest, and the server goes by
    /// another currency than the one it says.
    fn says_currency(&self, at: &[String]) -> bool {
        match self.said_in {
            SaidIn::Keys(keys) => at.last().is_some_and(|key| keys.contains(&key.as_str())),
            SaidIn::Paths(paths) => paths.iter().any(|own| stands_at(at, own)),
            SaidIn::Under { root, keys } => at.len() >= 2 && at[0] == root && at.last().is_some_and(|key| keys.contains(&key.as_str())),
            SaidIn::Record | SaidIn::Nowhere => false,
        }
    }

    /// Whether an amount's own key says US dollars, as its tool reads it.
    fn says_usd(&self, at: &[String]) -> bool {
        let usd = at.iter().any(|p| name_words(p).iter().any(|w| w == "usd"));
        usd && match self.said_in {
            SaidIn::Keys(_) => true,
            SaidIn::Paths(paths) => paths.iter().any(|own| stands_at(at, own)),
            SaidIn::Under { .. } | SaidIn::Record | SaidIn::Nowhere => false,
        }
    }

    fn name(&mut self, path: &[String], value: String) {
        self.out.named.entry(path.to_vec()).or_default().insert(value);
    }

    fn object(&mut self, value: &Value, path: &[String], within: Option<Class>, items: bool, outer: Count<'_>) -> Result<(), String> {
        let Some(map) = value.as_object() else { return Ok(()) };
        let mut counts = map.iter().filter(|(k, v)| QUANTITIES.contains(&folded(k).as_str()) && !v.is_null());
        let own = counts.next();
        if let (Some((one, _)), Some((other, _))) = (own, counts.next()) {
            return Err(format!("the call gives two quantities for one thing (`{one}` and `{other}`), and only one of them is what its server reads"));
        }
        if let (Some((key, _)), Some((above, _))) = (own, outer) {
            return Err(format!("the call gives a quantity inside another (`{key}` in `{above}`), and what they come to cannot be told"));
        }
        let quantity = own.map(|(k, v)| (k.as_str(), decimal(v))).or(outer);
        let before = std::mem::take(&mut self.counted);
        let has_currency = map.iter().any(|(k, v)| folded(k).contains("currency") && v.is_string());
        for (key, v) in map {
            let k = folded(key);
            let mut at = path.to_vec();
            at.push(key.clone());
            // Stripe's form encoding (`items[0][price]`) says a whole path in
            // one name, which nothing here reads as one.
            if self.stripe && key.contains('[') {
                return Err(format!("the call writes `{}` as form fields: give `parameters` as an object", cut(key, 40)));
            }
            // Its price is read under `price` alone.
            if self.stripe && k == "plan" && v.is_string() {
                return Err("the call names a price by the old `plan`, which Pill does not read: give it as `price`".into());
            }
            // Where a discount or a currency is known by its path, no key may pass for one.
            if (!self.off.is_empty() || matches!(self.said_in, SaidIn::Paths(_))) && key.contains(' ') {
                return Err(format!("the call names `{}`, which is no setting its server reads", cut(key, 40)));
            }
            if HARMLESS.contains(&k.as_str()) || (path.is_empty() && HARMLESS_AT_TOP.contains(&k.as_str())) || (items && LINE_PROSE.contains(&k.as_str())) || (path.is_empty() && self.decided.contains(&k.as_str())) {
                continue;
            }
            if own.is_some_and(|(own, _)| own == key) {
                continue;
            }
            if let Some(code) = v.as_str().filter(|c| self.money && !c.trim().is_empty() && self.says_currency(&at) && !self.says_usd(&at)) {
                self.out.currencies.insert(code.trim().to_ascii_uppercase());
                continue;
            }
            // Stripe names the currency of a price's other amounts by the key
            // they stand under, among an operation's own parameters.
            if let SaidIn::Under { root, .. } = self.said_in {
                if v.is_object() && path.len() >= 2 && path[0] == root && path.last().is_some_and(|p| p == "currency_options") {
                    self.out.options.insert(key.trim().to_ascii_uppercase());
                }
            }
            // Its server's own discount, spelled and placed as it reads one.
            let off = self.off.iter().any(|own| stands_at(&at, own));
            // An amount object's own `value` is what its key says it is, and
            // everything under a tax, a fee or a discount is that.
            let class = match (within, if off { Some(Class::Off) } else { class_of(key).filter(|_| !self.apart.contains(&k.as_str())) }) {
                (Some(outer @ (Class::Extra | Class::Off)), Some(_)) => Some(outer),
                (Some(outer), _) if k == "value" => Some(outer),
                (None, None) if k == "value" && has_currency => Some(Class::Moves),
                (_, class) => class,
            }
            .filter(|_| self.money);
            self.value(v, &at, class, items, quantity)?;
        }
        match own {
            // Multiplied into the total, or named as any other value is.
            Some((key, v)) if !self.counted => {
                let mut at = path.to_vec();
                at.push(key.clone());
                self.name(&at, v.as_str().map_or_else(|| v.to_string(), |s| s.trim().to_owned()));
                self.counted = before;
            }
            Some(_) => self.counted = before,
            None => self.counted |= before,
        }
        Ok(())
    }

    fn value(&mut self, v: &Value, at: &[String], class: Option<Class>, items: bool, quantity: Count<'_>) -> Result<(), String> {
        match v {
            Value::Object(map) if !map.is_empty() => self.object(v, at, class, items, quantity),
            Value::Array(list) if !list.is_empty() => {
                let key = at.last().map(|k| folded(k)).unwrap_or_default();
                let items = items || LINE_LISTS.contains(&key.as_str());
                let apart = paired(list, items)?;
                // What a list holds is counted by its own quantities, and says
                // nothing of one that stands beside the list.
                let before = self.counted;
                for (n, one) in list.iter().enumerate() {
                    let mut at = at.to_vec();
                    if apart {
                        if let Some(last) = at.last_mut() {
                            *last = format!("{last} {}", n + 1);
                        }
                    }
                    self.value(one, &at, class, items, None)?;
                }
                self.counted = before;
                Ok(())
            }
            Value::Null | Value::Object(_) | Value::Array(_) => {
                self.cleared(at);
                Ok(())
            }
            Value::String(s) if s.trim().is_empty() => {
                self.cleared(at);
                Ok(())
            }
            Value::Bool(said) => {
                self.name(at, said.to_string());
                Ok(())
            }
            Value::Number(_) | Value::String(_) => self.scalar(v, at, class, items, quantity),
        }
    }

    fn cleared(&mut self, at: &[String]) {
        if self.clears {
            self.name(at, "none".into());
        }
    }

    fn scalar(&mut self, v: &Value, at: &[String], class: Option<Class>, items: bool, quantity: Count<'_>) -> Result<(), String> {
        let text = v.as_str().map_or_else(|| v.to_string(), |s| s.trim().to_owned());
        let key = at.last().map(String::as_str).unwrap_or_default();
        let Some(class) = class else {
            if name_words(key).iter().any(|w| w == "percent" || w == "percentage") && decimal(v) != Some(0) {
                self.out.percent = true;
            }
            self.name(at, text);
            return Ok(());
        };
        let Some(amount) = decimal(v) else {
            if self.stripe && class == Class::Unit && folded(key) == "price" {
                self.counted = true;
                self.out.prices.push((text.clone(), how_many(quantity)?));
                self.name(at, text);
                return Ok(());
            }
            // No figure at all (`cost_center`): a word, named as one.
            if !text.contains(|c: char| c.is_numeric()) {
                self.name(at, text);
                return Ok(());
            }
            return Err(format!("the call's `{key}` `{}` is not a plain amount", shown(v)));
        };
        let add = |to: &mut Decimal, more: Decimal| -> Result<(), String> {
            *to = to.checked_add(more).ok_or(TOO_LARGE)?;
            Ok(())
        };
        if class == Class::Unit {
            self.counted = true;
        }
        if self.says_usd(at) {
            self.out.in_usd = true;
        } else {
            self.out.unsaid = true;
        }
        let out = &mut self.out;
        match class {
            Class::Extra => out.extras.push(amount),
            Class::Off => out.off.push(amount),
            Class::Subtotal => out.subtotals.push(amount),
            Class::Unit => add(out.units.get_or_insert(0), amount.checked_mul(how_many(quantity)?).ok_or(TOO_LARGE)?)?,
            Class::Moves => add(if items { &mut out.lines } else { &mut out.moves }.entry(at.join(".")).or_insert(0), amount)?,
        }
        Ok(())
    }
}

/// Whether a list's records are told apart by which one they stand in: two
/// or more of their values differ (this person, that action), so which goes
/// with which is the approval's to say. Amounts that differ so cannot be,
/// but for a list of `items`, whose prices and quantities come to a total.
fn paired(list: &[Value], items: bool) -> Result<bool, String> {
    fn flat(value: &Value, path: &str, out: &mut BTreeMap<String, String>) {
        match value {
            Value::Object(map) => map.iter().filter(|(k, _)| !HARMLESS.contains(&folded(k).as_str())).for_each(|(k, v)| flat(v, &format!("{path}.{k}"), out)),
            Value::Array(items) => items.iter().enumerate().for_each(|(n, v)| flat(v, &format!("{path}.{n}"), out)),
            other => {
                out.insert(path.to_owned(), other.to_string());
            }
        }
    }
    if list.len() < 2 || !list.iter().all(Value::is_object) {
        return Ok(false);
    }
    let records: Vec<BTreeMap<String, String>> = list
        .iter()
        .map(|v| {
            let mut out = BTreeMap::new();
            flat(v, "", &mut out);
            out
        })
        .collect();
    let keys: BTreeSet<&String> = records.iter().flat_map(BTreeMap::keys).collect();
    let counted = |k: &str| k.split('.').any(|part| class_of(part).is_some() || QUANTITIES.contains(&folded(part).as_str()) || folded(part) == "currency" || LINE_PROSE.contains(&folded(part).as_str()));
    let differ: Vec<&String> = keys.into_iter().filter(|k| !(items && counted(k))).filter(|k| records.iter().any(|r| r.get(*k) != records[0].get(*k))).collect();
    if differ.len() < 2 {
        return Ok(false);
    }
    if differ.iter().any(|k| k.split('.').any(|part| class_of(part).is_some())) {
        return Err("the call gives several records different amounts, which one total cannot say: make one call for each".into());
    }
    Ok(true)
}

fn shown(value: &Value) -> String {
    cut(&value.as_str().map_or_else(|| value.to_string(), str::to_owned), 40)
}

/// How many of a currency's digits are its minor unit's (ISO 4217): the one
/// table an approval's amounts are read, compared and drawn by. The app's
/// (`client/app/src/asks/currency.ts`) is the same, and its test holds the
/// two together.
pub(in super::super) fn minor_digits(currency: &str) -> u32 {
    const NONE: [&str; 17] = ["BIF", "CLP", "DJF", "GNF", "ISK", "JPY", "KMF", "KRW", "PYG", "RWF", "UGX", "UYI", "VND", "VUV", "XAF", "XOF", "XPF"];
    const THREE: [&str; 7] = ["BHD", "IQD", "JOD", "KWD", "LYD", "OMR", "TND"];
    const FOUR: [&str; 2] = ["CLF", "UYW"];
    let code = currency.trim().to_ascii_uppercase();
    if NONE.contains(&code.as_str()) {
        0
    } else if THREE.contains(&code.as_str()) {
        3
    } else if FOUR.contains(&code.as_str()) {
        4
    } else {
        2
    }
}

/// The digits Stripe writes a currency's amounts with
/// (<https://docs.stripe.com/currencies>): ISK and UGX keep two, always `00`.
fn stripe_digits(currency: &str) -> u32 {
    match currency.trim().to_ascii_uppercase().as_str() {
        "ISK" | "UGX" => 2,
        code => minor_digits(code),
    }
}

/// Currencies a browser draws with other digits than ISO 4217 gives them. The
/// app draws by the table above now; one from before it (a phone's, not yet
/// updated) shows another amount for these than the approval says.
const DRAWN_OTHERWISE: [&str; 19] = ["AFN", "ALL", "CLF", "COP", "HUF", "IDR", "IQD", "IRR", "KPW", "LAK", "LBP", "MGA", "MMK", "PKR", "SLL", "SOS", "SYP", "UYW", "YER"];

/// An amount as its server writes it, in the approval's minor units.
fn on_card(amount: Decimal, units: Units, currency: &str) -> Result<i64, String> {
    let digits = minor_digits(currency);
    let (up, down) = match units {
        Units::Major => (digits, 0),
        Units::Minor => (digits, stripe_digits(currency)),
    };
    let one = ONE.checked_mul(10i128.pow(down)).ok_or(TOO_LARGE)?;
    let scaled = amount.checked_mul(10i128.pow(up)).ok_or(TOO_LARGE)?;
    if scaled % one != 0 {
        return Err(match units {
            Units::Minor => "the call's amount is not a whole number of minor units".to_owned(),
            Units::Major => format!("the call's amount has more decimals than `{currency}` does"),
        });
    }
    i64::try_from(scaled / one).map_err(|_| TOO_LARGE.to_owned())
}

/// An amount as Stripe writes it (its API, and so its CLI too), in the
/// approval's minor units: ISK 4900 is `490000` to Stripe.
pub(in super::super) fn stripe_on_card(amount: Decimal, currency: &str) -> Result<i64, String> {
    on_card(amount, Units::Minor, currency)
}

/// How many funds of the same amount the call makes.
fn times(each: Each, args: &Value) -> Result<Decimal, String> {
    let at = |key: &str| args.as_object().and_then(|map| map.iter().find(|(k, _)| folded(k) == key)).map(|(_, v)| v);
    let listed = |key: &str| at(key).and_then(Value::as_array).map_or(0, Vec::len);
    let groups = ["departmentids", "locationids", "dynamicusergroupids", "usercustomfieldids"].iter().any(|k| listed(k) > 0);
    let shared = at("isshareable") == Some(&Value::Bool(true));
    match each {
        Each::One => Ok(1),
        Each::Person if shared => Ok(1),
        Each::Person if groups || at("issuetoallusers") == Some(&Value::Bool(true)) => Err("the amount goes to each person of a group, and Pill cannot count them: name each one in `user_ids`".into()),
        Each::Person => match listed("userids") {
            0 => Err("the amount goes to each person, and the call names none in `user_ids`".into()),
            n => Ok(n as Decimal),
        },
    }
}

/// A held call's amounts and currency, held to the approval's: every amount
/// it states or its server's record says is checked, so no smaller one hides
/// a larger, and an approval shows no amount that nothing bears out.
pub(super) fn amounts_fit(stated: &Stated, args: &Value, need: &Need, hosted: &Hosted, lines: &[PreflightLineItem], totals: &PreflightTotals) -> Result<(), String> {
    let currency = totals.currency.trim().to_ascii_uppercase();
    let known: Vec<&Known> = hosted.known.iter().filter(|k| k.amount.is_some()).collect();
    let approved = approved_total(lines, Some(totals));
    if hosted.known.iter().filter(|k| k.price).count() != stated.prices.len() {
        return Err("a price the call names was not read, so what it comes to is not known".into());
    }
    let any = !stated.moves_nothing() || !known.is_empty();
    if !any && !(stated.extras.is_empty() && stated.off.is_empty() && stated.subtotals.is_empty()) {
        return Err(format!("the call says only what goes on top of an amount (a fee, a tax, shipping), and neither it nor {} says that amount", provider_word(need.integration)));
    }
    if need.amount_required && !hosted.amount_at.is_empty() && !hosted.amount_at.iter().any(|at| stated.moves.contains_key(*at)) {
        let places = hosted.amount_at.iter().map(|at| format!("`{at}`")).collect::<Vec<_>>().join(" or ");
        return Err(format!("`{}` names no amount in {places}: name it there (one that names none moves all of it)", need.op));
    }
    let currencies: BTreeSet<&str> = stated.currencies.iter().chain(&stated.options).map(String::as_str).chain(hosted.known.iter().filter_map(|k| k.currency.as_deref())).chain((any && (hosted.dollars || stated.in_usd)).then_some("USD")).collect();
    if let Some(other) = currencies.iter().find(|c| **c != currency) {
        return Err(format!("the call's currency `{other}` is not the approved `{currency}`"));
    }
    if !any {
        if need.amount_required {
            return Err(format!("`{}` names no amount to check against the approval: name it (a refund or a capture that names none moves all of it)", need.op));
        }
        return match approved {
            Some(total) => Err(format!("the approval shows {}, and neither the call nor {} says an amount: leave its `total` and line amounts out", money(&currency, total), provider_word(need.integration))),
            None => Ok(()),
        };
    }
    // One amount in dollars by its key says nothing of another beside it.
    let elsewhere = hosted.dollars || !stated.currencies.is_empty() || hosted.known.iter().any(|k| k.currency.is_some());
    if !elsewhere && (stated.unsaid || !stated.in_usd) {
        return Err(match hosted.said_in {
            SaidIn::Paths(paths) => format!("nothing says the call's amount is in `{currency}`: `{}` reads its currency in {}, and nowhere else", need.op, paths.iter().map(|p| format!("`{p}`")).collect::<Vec<_>>().join(" or ")),
            SaidIn::Under { root, keys } => format!("nothing says the call's amount is in `{currency}`: `{}` reads its currency in {} inside `{root}`, and nowhere else", need.op, keys.iter().map(|k| format!("`{k}`")).collect::<Vec<_>>().join(" or ")),
            SaidIn::Keys(keys) => format!("nothing says the call's amount is in `{currency}`: Pill reads it in {}, where the tool's own arguments have it. If they do not, add none, and make the change in {}", keys.iter().map(|k| format!("`{k}`")).collect::<Vec<_>>().join(" or "), provider_word(need.integration)),
            SaidIn::Record | SaidIn::Nowhere => format!("nothing says the call's amount is in `{currency}`, and `{}` takes no currency: add none, and make the change in {}", need.op, provider_word(need.integration)),
        });
    }
    if DRAWN_OTHERWISE.contains(&currency.as_str()) {
        return Err(format!("a Pill app not yet updated draws `{currency}` with different decimals than {} counts, so its amount cannot be approved here", provider_word(need.integration)));
    }
    let minor = |amount: Decimal| on_card(amount, hosted.units, &currency);
    let differs = |what: &str, got: i64| match approved {
        Some(want) if want == got => Ok(()),
        Some(want) => Err(format!("the call's {what} {} is not the approved {}", money(&currency, got), money(&currency, want))),
        None => Err(format!("the call moves {} and the approval names no total", money(&currency, got))),
    };
    let sum = |of: &[Decimal]| of.iter().try_fold(0i128, |all, one| all.checked_add(*one)).ok_or(TOO_LARGE);
    if stated.percent {
        return Err("a percentage (a tax's, a discount's) changes the total by an amount the call does not say: give it as an amount".into());
    }
    let times = times(hosted.each, args)?;
    for moved in stated.moves.values() {
        differs("amount", minor(moved.checked_mul(times).ok_or(TOO_LARGE)?)?)?;
    }
    let (prices, records): (Vec<&Known>, Vec<&Known>) = known.iter().partition(|k| k.price);
    if !records.is_empty() {
        let all: Vec<Decimal> = records.iter().filter_map(|k| k.amount).collect();
        // The record's own amount: what the call says beside it is on the card
        // as what it is, below, and never makes it up.
        let got = minor(sum(&all)?)?;
        if approved.is_some() || need.amount_required {
            differs(&format!("amount at {},", provider_word(need.integration)), got)?;
        }
    }
    // Its items, with what is on top of them and off them, come to the total.
    let mut items: Vec<i64> = stated.lines.values().map(|sum| minor(*sum)).collect::<Result<_, _>>()?;
    if stated.units.is_some() || !prices.is_empty() {
        // Prices × quantities (10⁻²⁴), to 10⁻¹², then exactly; with them the
        // prices named by id, as Stripe says them.
        let units = stated.units.unwrap_or(0);
        let read = sum(&prices.iter().filter_map(|k| k.amount).collect::<Vec<_>>())?;
        items.push(minor((units / ONE + i128::from(units % ONE != 0)).checked_add(read).ok_or(TOO_LARGE)?)?);
    }
    let (extras, off) = (minor(sum(&stated.extras)?)?, minor(sum(&stated.off)?)?);
    for got in &items {
        let all = got.checked_add(extras).and_then(|t| t.checked_sub(off)).ok_or(TOO_LARGE)?;
        differs("items, with what is added to them,", all)?;
        if let Some(subtotal) = totals.subtotal.filter(|s| s != got) {
            return Err(format!("the call's items {} are not the approved subtotal {}", money(&currency, *got), money(&currency, subtotal)));
        }
    }
    for amount in &stated.subtotals {
        let got = minor(*amount)?;
        if !items.contains(&got) && totals.subtotal != Some(got) {
            return Err(format!("the call's subtotal {} is not the approved one", money(&currency, got)));
        }
    }
    if items.is_empty() {
        // Beside an amount that is whole already, each is on the card as what
        // it is: its tax, or a line of its own.
        for amount in stated.extras.iter().chain(&stated.off) {
            let got = minor(*amount)?;
            if got != 0 && totals.tax != Some(got) && !lines.iter().any(|l| [l.amount, l.tax].contains(&Some(got))) {
                return Err(format!("the call names {}, which is nowhere in the approval's `line_items` or `tax`", money(&currency, got)));
            }
        }
    }
    if need.amount_required && stated.moves_nothing() && known.is_empty() {
        return Err(format!("`{}` names no amount to check against the approval", need.op));
    }
    Ok(())
}
