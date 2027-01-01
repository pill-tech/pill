//! Accounts, sign-ins and harnesses.
//!
//! A secret is never in a row. An account holds the name its credential is
//! kept under in the hub's store, and what a person pastes or a helper
//! catches to finish a sign-in goes to the provider and is written nowhere:
//! not in a row, not in an event.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use pill_proto::command::*;
use pill_proto::*;
use serde_json::json;

use pill_proto::api::PILL_ROUTER_NOT_CONNECTED;

use super::{created, named};
use crate::ctx::{self, conflict, invalid, no, not_allowed, Ctx, Stop, R};
use crate::hub;

/// How long a sign-in waits for the person before it lapses.
pub(crate) const SIGN_IN_LASTS: Millis = 10 * 60 * 1000;
/// How long what was handed in may be with the provider. The hub says how
/// it ended at once; one it never says of (it went down meanwhile) ends as
/// failed after this, and the member signs in again.
pub(crate) const CHECKING_LASTS: Millis = 5 * 60 * 1000;

fn skipped(reason: &str) -> R<Output> {
    Ok(Output::Skipped {
        reason: reason.into(),
    })
}

fn listed(names: &[String]) -> String {
    names
        .iter()
        .map(|name| format!("`{name}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

// ----------------------------------------------------- accounts and models

/// What an account calls a model: the name given, or else what the model's
/// names say the account's provider calls it, or else the model's own name.
fn name_there(model: &Model, provider: &str, given: &str) -> String {
    if !given.trim().is_empty() {
        return given.to_owned();
    }
    model
        .names
        .providers
        .iter()
        .find(|name| name.provider == provider)
        .map_or_else(|| model.name.clone(), |name| name.name.clone())
}

pub(crate) fn serves_model(ctx: &mut Ctx, model: &str, account: &str) -> R<()> {
    serves(ctx, model, account)
}

pub(crate) fn serves_model_no_longer(ctx: &mut Ctx, model: &str, account: &str) -> R<()> {
    serves_no_longer(ctx, model, account)
}

/// An account now serves a model: the model lists it, and a model that no
/// account served is up until the hub finds otherwise, no longer held off
/// by a member (`member_off`).
fn serves(ctx: &mut Ctx, model: &str, account: &str) -> R<()> {
    let Some(mut row) = ctx.get::<Model>(model)? else {
        return Ok(());
    };
    if row.accounts.iter().any(|name| name == account) {
        return Ok(());
    }
    row.accounts.push(account.to_owned());
    row.member_off = false;
    if row.state == ModelState::Off {
        row.state = ModelState::Up;
        row.off_since = None;
    }
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::ModelUpdated,
        ctx::row_ref(&row),
        json!({ "state": row.state, "accounts": row.accounts }),
    );
    Ok(())
}

/// An account no longer serves a model. A model no account serves is off,
/// unless pill-router carries it to a harness on it
/// ([`crate::derive::pill_router_carries`]): then it stays as it was, even
/// while pill-router is out for a while (`status` not ok) or says it cannot
/// serve it this minute (`available: false`). Those only hold back a row
/// that is off from coming back up ([`crate::derive::pill_router_raises`]),
/// never put one that is up off.
fn serves_no_longer(ctx: &mut Ctx, model: &str, account: &str) -> R<()> {
    let Some(mut row) = ctx.get::<Model>(model)? else {
        return Ok(());
    };
    if !row.accounts.iter().any(|name| name == account) {
        return Ok(());
    }
    row.accounts.retain(|name| name != account);
    if row.accounts.is_empty() {
        let (pr, on_pr, routing) = pill_router_support(ctx)?;
        if !crate::derive::pill_router_carries(&row, pr.as_ref(), &on_pr, &routing) {
            // No account serves it: off for good, never a blip to wait out.
            // One that was up has no `off_since` already (it is only ever
            // kept while off); one off inside its window loses it here. A
            // row pill-router keeps as it was keeps its state and its
            // window alike.
            row.state = ModelState::Off;
            row.off_since = None;
        }
    }
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::ModelUpdated,
        ctx::row_ref(&row),
        json!({ "state": row.state, "accounts": row.accounts }),
    );
    Ok(())
}

/// A model names the accounts that serve it. Each is an account that has
/// been added.
pub(crate) fn accounts_exist(ctx: &Ctx, accounts: &[String]) -> R<()> {
    let mut unknown: Vec<String> = Vec::new();
    for account in accounts {
        if !ctx.exists(RowKind::Account, account)? {
            unknown.push(account.clone());
        }
    }
    if unknown.is_empty() {
        return Ok(());
    }
    invalid(format!(
        "no account is named {}; add an account before a model names it",
        listed(&unknown)
    ))
}

/// The accounts a model names changed: each account says the same of the
/// model, so the two never disagree.
pub(crate) fn model_accounts_set(ctx: &mut Ctx, model: &Model, before: &[String]) -> R<()> {
    for name in before {
        if model.accounts.contains(name) {
            continue;
        }
        if let Some(mut account) = ctx.get::<Account>(name)? {
            if account.models.remove(&model.name).is_some() {
                ctx.put(&mut account)?;
            }
        }
    }
    for name in &model.accounts {
        let Some(mut account) = ctx.get::<Account>(name)? else {
            continue;
        };
        if account.models.contains_key(&model.name) {
            continue;
        }
        let there = name_there(model, &account.provider, "");
        account.models.insert(model.name.clone(), there);
        ctx.put(&mut account)?;
    }
    Ok(())
}

/// The accounts a member named for a model changed (`model.update`, from
/// `served_by`): each says the same of it ([`model_accounts_set`]), and its
/// catalog too, where it has one, as with a change of the account's own
/// models: off where it is taken away, on where it is given (added, as named
/// by hand, where the account may have such a model). The row then lets go
/// of what an account taken away offered ([`let_go_of_models`]), and has
/// what one given offers where it names none ([`seed_efforts`]).
pub(crate) fn model_accounts_changed(ctx: &mut Ctx, model: &Model, served_by: &[String]) -> R<()> {
    let changed = served_by.iter().filter(|name| !model.accounts.contains(name)).chain(model.accounts.iter().filter(|name| !served_by.contains(name)));
    let mut were: Vec<Account> = Vec::new();
    for name in changed {
        were.extend(ctx.get::<Account>(name)?);
    }
    model_accounts_set(ctx, model, served_by)?;
    let name = model.name.as_str();
    for before in were.iter().filter(|before| !before.catalog.models.is_empty()) {
        let mut row: Account = ctx.need(&before.name)?;
        let given = row.models.contains_key(name);
        let named = name_there(model, &row.provider, "");
        // One more than a provider may serve is never turned on: its next
        // listing would be refused.
        let full = row.api.is_some() && !row.catalog.models.get(name).is_some_and(|entry| entry.enabled) && row.catalog.enabled().len() >= pill_proto::api::API_MODELS_MOST;
        // Nor one more named by hand than there may be, one kept only for
        // its refusal made the member's among them.
        let custom_full = row.catalog.custom_count() >= pill_proto::catalog::CATALOG_MOST;
        match row.catalog.models.get_mut(name) {
            Some(entry) if given && (full || (entry.source == ModelSource::Custom && entry.learned_hidden && custom_full)) => continue,
            Some(entry) if given => {
                entry.enabled = true;
                entry.refused = None;
                entry.refused_off = false;
                entry.learned_hidden = false;
                // Its id there stays, unless the model has a name of its own
                // for this provider.
                if named != name {
                    entry.rename_id(named);
                }
                row.models.insert(name.to_owned(), entry.id.clone());
            }
            Some(entry) => entry.enabled = false,
            None if given => {
                if full || custom_full || no_hand_added(before, [name]).is_err() {
                    continue;
                }
                let by_hand: BTreeMap<String, String> = [(name.to_owned(), named)].into();
                row.catalog.models.extend(Catalog::seeded(&by_hand, ModelSource::Custom, &row.format).models);
            }
            None => {}
        }
        if row.catalog != before.catalog {
            ctx.put(&mut row)?;
            ctx.emit(EventKind::AccountUpdated, ctx::row_ref(&row), json!({ "models": row.models.keys().collect::<Vec<_>>() }));
        }
    }
    for before in &were {
        let_go_of_models(ctx, before)?;
        seed_efforts(ctx, &before.name, Some(before), true)?;
    }
    Ok(())
}

/// The state of an account that is on: it needs signing in until it has a
/// credential, and is `ok` otherwise, until the hub learns otherwise.
fn when_on(account: &Account) -> AccountState {
    if account.kind == AccountKind::SignIn && account.credential.trim().is_empty() && !account.leased {
        AccountState::SignIn
    } else {
        AccountState::Ok
    }
}

pub(crate) fn add(ctx: &mut Ctx, a: &AccountAdd) -> R<Output> {
    named(&a.name, "an account's name")?;
    if pill_proto::api::provider_retired(&a.provider) {
        return invalid("Gemini CLI's sign-in is no longer supported: sign in on Antigravity (google-antigravity)");
    }
    named(&a.format, "the format an account speaks")?;
    named(&a.address, "an account's address")?;
    // Sending no key at all is pill-router's views' alone, which the hub
    // makes from the workspace's pill-router: never an account's. Nor does
    // an account take one of their names or their provider, so none is
    // ever mistaken for one.
    if a.key_in == Some(KeyIn::None) {
        return invalid("an account always sends its key: `key_in: none` is only for the hub's own views of pill-router");
    }
    if pill_proto::api::pill_router_view_name(&a.name) {
        return invalid("names that begin `pill-router:` are the hub's views of pill-router: name the account otherwise");
    }
    if pill_proto::api::provider_is(&a.provider, pill_proto::api::PILL_ROUTER_PROVIDER) {
        return invalid("`pill-router` is connected in Settings → Harnesses, never added as an account");
    }
    // A key account may name its own address (a provider reached through a
    // proxy or a compatible server): a base URL. The hub has the gateway
    // try the key there before it sends this.
    let base = a.address.trim();
    if !(base.starts_with("https://") || base.starts_with("http://"))
        || base.contains(char::is_whitespace)
    {
        return invalid("an account's address is a base URL, such as https://models.example/v1");
    }
    if ctx.exists(RowKind::Account, &a.name)? {
        return no(Rejected::Exists {
            row: RowRef::new(RowKind::Account, a.name.as_str()),
        });
    }
    if a.kind == AccountKind::Key && a.credential.trim().is_empty() {
        return invalid(
            "a key account names the credential its key is kept under; the key itself goes to the hub's store",
        );
    }
    // Every account goes through the hub: none is held by a node.
    if a.serves.own_turns() {
        return invalid("every account goes through the hub: an account is never held by a node; add it without `serves`");
    }
    // One sign-in per provider: a harness has one account, never a pool.
    // The one there is signed in again to change whose it is.
    if a.kind == AccountKind::SignIn && !a.provider.trim().is_empty() {
        let accounts = ctx::list::<Account>(ctx.conn, "1", &[])?;
        if let Some(there) = pill_proto::api::sign_in_of(&accounts, &a.provider) {
            if there.leased {
                return conflict(format!("`{}` is leased from pill-router's grant broker: this provider's turns run on it while the hub is told of the broker", there.name));
            }
            return conflict(format!(
                "`{}` is already this provider's account: a harness has one account, so sign `{}` in again to change it",
                there.name, there.name
            ));
        }
    }
    // A model the record does not have yet (a custom one, or one newer than
    // the list) is added with the account, in the same step.
    super::upkeep::add_missing_models(ctx, a.models.keys())?;
    let mut models: BTreeMap<String, String> = BTreeMap::new();
    for (model, there) in &a.models {
        let model = model.trim();
        let row: Model = ctx.need(model)?;
        models.insert(model.to_owned(), name_there(&row, &a.provider, there));
    }
    let mut row = Account {
        name: a.name.clone(),
        provider: a.provider.clone(),
        kind: a.kind,
        plan: a.plan.clone(),
        format: pill_proto::request_format(&a.format),
        address: a.address.clone(),
        credential: a.credential.trim().to_owned(),
        key_in: a.key_in.clone(),
        models,
        state: AccountState::Ok,
        cause: None,
        until: None,
        locks: Vec::new(),
        windows: Vec::new(),
        billed_by_use: a.billed_by_use,
        saved_resets: Vec::new(),
        warm_up: false,
        serves: a.serves.clone(),
        reach: Reach::everywhere(),
        api: None,
        catalog: Default::default(),
        leased: false,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    super::upkeep::may_name(ctx, &row, &row.credential)?;
    row.state = when_on(&row);
    // Antigravity's models go by base name, the effort beside it: its
    // catalog and its models' rows have their efforts at once, their
    // family's until the hub has asked Cloud Code for its own.
    let antigravity = antigravity_sign_in(&row);
    if antigravity {
        row.catalog = catalog_of(&row);
        for entry in row.catalog.models.values_mut() {
            entry.efforts = pill_proto::catalog::family_efforts(&entry.id);
        }
    }
    ctx.put(&mut row)?;
    let serving: Vec<String> = row.models.keys().cloned().collect();
    for model in &serving {
        serves(ctx, model, &row.name)?;
    }
    ctx.emit(
        EventKind::AccountAdded,
        ctx::row_ref(&row),
        json!({ "provider": row.provider, "kind": row.kind, "state": row.state, "models": serving }),
    );
    seed_efforts(ctx, &row.name, None, antigravity)?;
    if antigravity {
        migrate_direct_antigravity(ctx, &row.name, &row)?;
    }
    Ok(created(&row))
}

pub(crate) fn turn_off(ctx: &mut Ctx, a: &OnAccount) -> R<Output> {
    let mut row: Account = ctx.need(&a.account)?;
    if row.state == AccountState::Off {
        return skipped("it is already off");
    }
    let before = row.clone();
    row.state = AccountState::Off;
    row.cause = None;
    row.until = None;
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::AccountUpdated,
        ctx::row_ref(&row),
        json!({ "state": row.state }),
    );
    let_go_of_models(ctx, &before)?;
    // Nobody is asked to sign in to an account that is switched off.
    withdraw_connect_ask(ctx, &row.name, "the account was switched off")?;
    Ok(Output::Done)
}

pub(crate) fn turn_on(ctx: &mut Ctx, a: &OnAccount) -> R<Output> {
    let mut row: Account = ctx.need(&a.account)?;
    if row.state != AccountState::Off {
        return skipped("it is already on");
    }
    let before = row.clone();
    row.state = when_on(&row);
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::AccountUpdated,
        ctx::row_ref(&row),
        json!({ "state": row.state }),
    );
    // Its word on the models it shares counts again, as at a listing.
    seed_efforts(ctx, &row.name, Some(&before), false)?;
    discovered_efforts(ctx, &row.name, &row.catalog)?;
    discovered_speeds(ctx, &row.name, &row.catalog)?;
    Ok(Output::Done)
}

pub(crate) fn warm_up(ctx: &mut Ctx, a: &AccountWarmUp) -> R<Output> {
    let mut row: Account = ctx.need(&a.account)?;
    if row.warm_up == a.on {
        return skipped("it is already so");
    }
    row.warm_up = a.on;
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::AccountUpdated,
        ctx::row_ref(&row),
        json!({ "warm_up": row.warm_up }),
    );
    Ok(Output::Done)
}

/// The saved reset of an account named by its id or, for one with none, by
/// the window it clears.
fn saved_reset<'a>(row: &'a mut Account, id: Option<&str>, clears: &str) -> R<&'a mut SavedReset> {
    let name = row.name.clone();
    if id.is_none_or(str::is_empty) && clears.trim().is_empty() {
        return invalid("name the saved reset: `reset_id`, or the window it clears (`clears`)");
    }
    match row.saved_resets.iter_mut().find(|r| r.named(id, clears)) {
        Some(reset) => Ok(reset),
        None => match id.filter(|id| !id.is_empty()) {
            Some(id) => invalid(format!("`{name}` has no saved reset `{id}`")),
            None => invalid(format!("`{name}` has no saved reset that clears `{clears}`")),
        },
    }
}

/// Spends one saved reset. The hub acts on the event: it claims the reset
/// at the provider, under one request id however often that is retried,
/// and reads the account again, which writes what the provider says. A
/// repeat of the same command is answered from the first and spends
/// nothing more: the store keeps what each command did by its id.
pub(crate) fn spend_reset(ctx: &mut Ctx, a: &AccountSpendReset) -> R<Output> {
    spend(ctx, a, false)
}

/// The hub spends a reset the member armed, at the time its plan says.
pub(crate) fn hub_reset_spend(ctx: &mut Ctx, a: &AccountSpendReset) -> R<Output> {
    let row: Account = ctx.need(&a.account)?;
    // The member armed it.
    let armed = row.saved_resets.iter().any(|r| r.named(a.reset_id.as_deref(), &a.clears) && r.when_best);
    if !armed {
        return conflict("the member did not let the hub spend that saved reset");
    }
    spend(ctx, a, true)
}

fn spend(ctx: &mut Ctx, a: &AccountSpendReset, by_hub: bool) -> R<Output> {
    let mut row: Account = ctx.need(&a.account)?;
    // The hub never claims at the provider for a sign-in it keeps up for
    // no harness ([`crate::derive::SignInUse`]): the member's spend would
    // wait for good.
    if !by_hub && !sign_in_in_use(ctx, &row)? {
        return conflict(format!("no added harness runs on `{}`: put a harness back on it before using a saved reset", row.name));
    }
    let now = ctx.now;
    let reset = saved_reset(&mut row, a.reset_id.as_deref(), &a.clears)?;
    if reset.left == 0 {
        return conflict("none of that saved reset is left");
    }
    if reset.expired(now) {
        return conflict("that saved reset has expired");
    }
    if !reset.usable {
        return conflict(match &reset.ineligible_reason {
            Some(ResetIneligibleReason::UsageBelowThreshold) => "that saved reset is below its claim threshold: more use unlocks it".to_owned(),
            Some(ResetIneligibleReason::Cooldown) => "resets are cooling down on that account".to_owned(),
            _ => "that saved reset cannot be spent now".to_owned(),
        });
    }
    reset.left -= 1;
    if reset.left == 0 {
        reset.usable = false;
        reset.when_best = false;
    }
    reset.advice = None;
    let (left, restarts_week, id, clears) = (reset.left, reset.restarts_week, reset.id.clone(), reset.clears.clone());
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::AccountResetSpent,
        ctx::row_ref(&row),
        json!({ "reset_id": id, "clears": clears, "left": left, "restarts_week": restarts_week, "by_hub": by_hub }),
    );
    Ok(Output::Done)
}

pub(crate) fn spend_when_best(ctx: &mut Ctx, a: &AccountSpendWhenBest) -> R<Output> {
    let mut row: Account = ctx.need(&a.account)?;
    // Arming one is refused where the hub reads nothing to plan it by; one
    // armed already may still be disarmed.
    if a.on && !sign_in_in_use(ctx, &row)? {
        return conflict(format!("no added harness runs on `{}`: put a harness back on it before arming a saved reset", row.name));
    }
    let now = ctx.now;
    let reset = saved_reset(&mut row, a.reset_id.as_deref(), &a.clears)?;
    if a.on && reset.left == 0 {
        return conflict("none of that saved reset is left");
    }
    if a.on && reset.expired(now) {
        return conflict("that saved reset has expired");
    }
    if reset.when_best == a.on {
        return skipped("it is already so");
    }
    reset.when_best = a.on;
    let (id, clears) = (reset.id.clone(), reset.clears.clone());
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::AccountUpdated,
        ctx::row_ref(&row),
        json!({ "reset_id": id, "clears": clears, "when_best": a.on }),
    );
    Ok(Output::Done)
}

pub(crate) fn remove(ctx: &mut Ctx, a: &OnAccount) -> R<Output> {
    let row: Account = ctx.need(&a.account)?;
    not_leased(&row)?;
    // Another sign-in of its provider takes its harnesses: asked to be
    // signed in again where it needs it.
    let was_in_use = sign_ins_in_use(ctx)?;
    let out = remove_row(ctx, row, true)?;
    sync_sign_in_connect_asks(ctx, Some(&was_in_use))?;
    Ok(out)
}

/// Refused for an account leased from the grant broker: the hub alone
/// makes and takes it away, and it holds no sign-in to start or change.
pub(crate) fn not_leased(row: &Account) -> R<()> {
    if row.leased {
        return invalid(format!(
            "`{}` is leased from pill-router's grant broker: it has no sign-in of its own, and goes once the hub is no longer told of the broker (PILL_HUB_ANTIGRAVITY_GRANT_BROKER_URL)",
            row.name
        ));
    }
    Ok(())
}

/// Removes an account: its sign-in, its ask to sign in, its place in each
/// model's accounts (a model no account serves is off) and in the routing.
/// `prune`: a model only it served goes too, with what named it (roles,
/// defaults); without, such a model stays, off, to come back when an
/// account serves it again.
fn remove_row(ctx: &mut Ctx, row: Account, prune: bool) -> R<Output> {
    let a = OnAccount { account: row.name.clone() };
    let needs = Needs::Account {
        account: a.account.clone(),
    };
    super::wait::not_needed(ctx, &needs, &row.name)?;
    super::wait::forget(ctx, &needs)?;
    ctx.remove(RowKind::Account, &a.account)?;
    ctx.remove(RowKind::SignIn, &a.account)?;
    withdraw_connect_ask(ctx, &a.account, "the account was removed")?;
    for model in row.models.keys() {
        serves_no_longer(ctx, model, &a.account)?;
    }
    ctx.emit(
        EventKind::AccountRemoved,
        RowRef::new(RowKind::Account, a.account.as_str()),
        json!({}),
    );
    let_go_of_models(ctx, &row)?;
    unroute(ctx, &a.account)?;
    // A thread's sign-in naming it no longer says whose it was, so no
    // thread sees it (`setting::NamedTarget`): one raised to a Hive (or
    // with a `via`) is the member's now, pruned or not.
    super::ask::reroute_unseen(ctx)?;
    if !prune {
        return Ok(Output::Done);
    }
    // A model only it served goes with it: no provider is left for it.
    let served: Vec<String> = row.models.keys().cloned().collect();
    for model in super::setup::unsupported_models(ctx, &served)? {
        super::setup::prune_model(ctx, &model, &format!("the account {} was removed", row.name))?;
    }
    Ok(Output::Done)
}

// ------------------------------------------------------ the grant broker

/// The name Antigravity's leased account is made under, or the next free
/// one after it.
pub const LEASED_ANTIGRAVITY: &str = "pill-router-antigravity";

/// Why work waiting on a leased account is let go of once the hub is no
/// longer told of the broker it was leased from.
const NO_LONGER_TOLD: &str = "which the hub is no longer told of";

/// Whether the hub is told of pill-router's grant broker, said at each
/// start. With one, Antigravity's account is the one leased from it: a
/// sign-in row with no credential, `leased`, made where there is none,
/// serving Antigravity's models (its catalog keeps what a member turned
/// off; models the list no longer has go). Its models are up as any an
/// account serves. A sign-in the hub held before stays, and is
/// Antigravity's again once the broker is gone. Without one, the leased row
/// goes as an account removed does, but the models only it served stay,
/// off ([`take_leased_away`]). While the workspace's pill-router leases
/// Antigravity's account itself, with Antigravity put on it
/// ([`pill_proto::api::pill_router_supersedes_leased`]), none is made, and
/// one made before goes ([`retire_superseded_leased`]); the hub tells the
/// record of the broker again once pill-router lets Antigravity go.
pub(crate) fn antigravity_broker(ctx: &mut Ctx, a: &AntigravityBroker) -> R<Output> {
    let leased: Vec<Account> = ctx.list::<Account>("1", &[])?.into_iter().filter(|row| row.leased).collect();
    // Antigravity runs on the leased account while there is one, and on
    // its direct sign-in again once there is none: that sign-in's ask to
    // sign in again follows.
    let was_in_use = sign_ins_in_use(ctx)?;
    if !a.on {
        if leased.is_empty() {
            return skipped("no account is leased from a grant broker");
        }
        for row in leased {
            take_leased_away(ctx, row, NO_LONGER_TOLD)?;
        }
        sync_sign_in_connect_asks(ctx, Some(&was_in_use))?;
        return Ok(Output::Done);
    }
    // The workspace's pill-router leases Antigravity's account itself and
    // Antigravity is put on it: no second account is made beside it, and
    // one made before goes ([`retire_superseded_leased`]).
    if superseded(ctx)? {
        if retire_superseded_leased(ctx)? {
            pill_router_model_rows(ctx)?;
            return Ok(Output::Done);
        }
        return skipped("workspace pill-router supersedes the legacy grant broker");
    }
    let mut extra = leased.into_iter();
    let found = extra.next();
    // Only one is ever made: any other is a leftover, and goes.
    for row in extra {
        take_leased_away(ctx, row, "and only one account is ever leased from it")?;
    }
    let source = pill_proto::catalog::provider_model_source(ANTIGRAVITY_PROVIDER);
    let listed: BTreeMap<String, String> = a
        .models
        .iter()
        .map(|(model, there)| (model.trim().to_owned(), there.trim().to_owned()))
        .filter(|(model, _)| !model.is_empty())
        .collect();
    let (mut row, made) = match found {
        Some(row) => (row, false),
        None => {
            let taken = |name: &str| ctx.exists(RowKind::Account, name);
            let mut name = LEASED_ANTIGRAVITY.to_owned();
            let mut n = 2;
            while taken(&name)? {
                name = format!("{LEASED_ANTIGRAVITY}-{n}");
                n += 1;
            }
            let mut row = Account {
                name,
                provider: ANTIGRAVITY_PROVIDER.to_owned(),
                kind: AccountKind::SignIn,
                plan: String::new(),
                format: "gemini".to_owned(),
                address: ANTIGRAVITY_ADDRESS.to_owned(),
                credential: String::new(),
                key_in: None,
                models: BTreeMap::new(),
                state: AccountState::Ok,
                cause: None,
                until: None,
                locks: Vec::new(),
                windows: Vec::new(),
                billed_by_use: false,
                saved_resets: Vec::new(),
                warm_up: false,
                serves: Serves::Any,
                reach: Reach::everywhere(),
                api: None,
                catalog: Default::default(),
                leased: true,
                rev: Revision::ZERO,
                created_rev: Revision::ZERO,
            };
            ctx.put(&mut row)?;
            ctx.emit(
                EventKind::AccountAdded,
                ctx::row_ref(&row),
                json!({ "provider": row.provider, "kind": row.kind, "state": row.state, "leased": true }),
            );
            (row, true)
        }
    };
    // Its catalog: the list as it is now, each model as a member left it,
    // and those a member added by hand kept.
    let before = row.clone();
    let mut catalog = row.catalog.clone();
    catalog.models.retain(|model, m| listed.contains_key(model) || m.source == ModelSource::Custom);
    let new: BTreeMap<String, String> = listed.iter().filter(|(model, _)| !catalog.models.contains_key(*model)).map(|(m, t)| (m.clone(), t.clone())).collect();
    catalog.models.extend(pill_proto::catalog::Catalog::seeded(&new, source, &row.format).models);
    // A model's id there is the list's only where none is kept: one a
    // member gave it (`account.set_model`) stays.
    for (model, there) in &listed {
        if let Some(entry) = catalog.models.get_mut(model) {
            if entry.id.trim().is_empty() && !there.is_empty() {
                entry.id = there.clone();
            }
        }
    }
    // The efforts the broker says are its provider's word on each, as a
    // listing's are, so they count beside another account serving the model
    // ([`efforts_said`]); one it names none for keeps what it had.
    for (model, offered) in &a.efforts {
        let offered = pill_proto::api::known_efforts(offered.iter().map(String::as_str));
        if let Some(entry) = catalog.models.get_mut(model.trim()).filter(|_| !offered.is_empty()) {
            entry.efforts = offered;
            entry.no_efforts = false;
        }
    }
    let serving: BTreeMap<String, String> = catalog.models.iter().filter(|(_, m)| m.enabled).map(|(name, m)| (name.clone(), m.id.clone())).collect();
    // Needing no sign-in, it is never left needing one.
    let state_fixed = row.state == AccountState::SignIn;
    if state_fixed {
        row.state = AccountState::Ok;
        row.cause = None;
        row.until = None;
    }
    let catalog_changed = catalog != before.catalog;
    row.catalog = catalog;
    // Before what each harness wants is read: by base name, as its catalog is.
    let listed: BTreeMap<String, String> = row.catalog.models.iter().map(|(name, m)| (name.clone(), m.id.clone())).collect();
    let toggles_moved = fold_legacy_harness_models(ctx, &row.name, &listed, &before.catalog, &row.catalog)?;
    let mut models = serving.clone();
    models.extend(harness_wanted_models(ctx, &row, &row.catalog)?);
    let models_changed = super::upkeep::sync_account_models(ctx, &mut row, &models)?;
    let_go_of_models(ctx, &before)?;
    seed_efforts(ctx, &row.name, Some(&before), false)?;
    let efforts_changed = broker_efforts(ctx, &row, &before, &serving, &a.efforts)?;
    let migrated = migrate_legacy_antigravity(ctx, &models, &Default::default())?;
    if !made && !models_changed && !catalog_changed && !state_fixed && !efforts_changed && !toggles_moved && !migrated {
        return skipped("Antigravity's leased account is as it was");
    }
    if catalog_changed || state_fixed {
        ctx.emit(EventKind::AccountUpdated, ctx::row_ref(&row), json!({ "leased": true, "state": row.state, "catalog": row.catalog.models.len() }));
    }
    sync_sign_in_connect_asks(ctx, Some(&was_in_use))?;
    Ok(Output::Done)
}

/// What a name Antigravity's models went by before they went by base name
/// is now: its base name (one the broker serves) and the effort it named,
/// in [`pill_proto::catalog::EFFORT_ORDER`]'s spelling; `gemini-pro-agent`
/// (the wire id `gemini-3.1-pro-high` ran as) is `gemini-3.1-pro` at
/// `high`. None for any other name.
fn legacy_antigravity(name: &str, serving: &BTreeMap<String, String>) -> Option<(String, String)> {
    let name = name.trim();
    if name == "gemini-pro-agent" && serving.contains_key("gemini-3.1-pro") {
        return Some(("gemini-3.1-pro".to_owned(), "high".to_owned()));
    }
    let (base, effort) = pill_proto::catalog::split_effort(name);
    let rank = pill_proto::catalog::effort_rank(effort?)?;
    if !name.starts_with("gemini-") || !serving.contains_key(base) {
        return None;
    }
    Some((base.to_owned(), pill_proto::catalog::EFFORT_ORDER[rank].to_owned()))
}

/// Why work naming one of Antigravity's models goes on another name.
const BY_BASE_NAME: &str = "Antigravity's models go by base name, with the effort beside it";

/// Every thread, message waiting in one's queue, role, workspace default and
/// routine that names one of Antigravity's models as it went before models
/// went by base name
/// (`gemini-4-neon-high`) goes on the base name the broker serves now, with
/// that effort as its own where it had none (one it had stays). Else each
/// waits on a model no longer served, held there for good. Run on every
/// start of the broker, and as a direct sign-in's models are added or listed
/// ([`migrate_direct_antigravity`]), it changes nothing once done. A name in
/// `elsewhere` is still another source's model of its own: only work that
/// names Antigravity itself leaves it, where `elsewhere` says that may.
/// Whether anything changed.
fn migrate_legacy_antigravity(ctx: &mut Ctx, serving: &BTreeMap<String, String>, elsewhere: &ServedElsewhere) -> R<bool> {
    const WHY: &str = BY_BASE_NAME;
    let legacy_antigravity = |name: &str, harness: Option<&str>| legacy_antigravity(name, serving).filter(|_| elsewhere.lets_go(name, harness));
    let offered_by = |ctx: &Ctx, base: &str, effort: String| -> R<Option<String>> {
        let efforts = ctx.get::<Model>(base)?.map(|m| m.efforts).unwrap_or_default();
        Ok(if efforts.is_empty() { Some(effort) } else { efforts.into_iter().find(|e| e.eq_ignore_ascii_case(&effort)) })
    };
    let blank = |effort: &Option<String>| effort.as_deref().is_none_or(|e| e.trim().is_empty());
    let mut changed = false;
    for mut row in ctx.list::<Thread>("1", &[])? {
        let mut from = None;
        if let Some((base, effort)) = row.model.as_deref().and_then(|m| legacy_antigravity(m, row.harness.as_deref())) {
            from = Some(json!({ "model": row.model, "harness": row.harness, "effort": row.effort }));
            row.model = Some(base.clone());
            if blank(&row.effort) {
                row.effort = offered_by(ctx, &base, effort)?;
            }
        }
        // What waits in its queue to run elsewhere, in the harness it names,
        // else the thread's: refused as its turn came, it would hold the
        // queue there for good.
        let mut requeued = Vec::new();
        let (harness, waits) = (row.harness.clone(), row.state == ThreadState::Queued);
        for (at, message) in row.queued.iter_mut().enumerate() {
            let Some(target) = message.execution_target.as_mut() else { continue };
            let runs_in = target.harness.as_deref().map(str::trim).filter(|h| !h.is_empty()).or(harness.as_deref());
            let Some((base, effort)) = target.model.as_deref().and_then(|m| legacy_antigravity(m, runs_in)) else { continue };
            if blank(&target.effort) {
                target.effort = offered_by(ctx, &base, effort)?;
            }
            target.model = Some(base);
            requeued.push((at, message.id.clone()));
        }
        if from.is_none() && requeued.is_empty() {
            continue;
        }
        ctx.put(&mut row)?;
        if let Some(from) = from {
            ctx.emit(
                EventKind::ThreadHandedOff,
                ctx::row_ref(&row),
                json!({ "from": from, "to": { "model": row.model, "harness": row.harness, "effort": row.effort, "place": row.pinned_place }, "by": ctx.actor, "why": WHY }),
            );
        }
        for (at, message) in requeued {
            ctx.emit(EventKind::ThreadQueuedEdited, ctx::row_ref(&row), json!({ "message": message, "why": WHY }));
            // Weighed again now, as one a member aimed elsewhere is.
            ctx.room |= at == 0 && waits;
        }
        changed = true;
    }
    for mut row in ctx.list::<Role>("1", &[])? {
        let mut moved = false;
        if let Some((base, effort)) = row.model.as_deref().and_then(|m| legacy_antigravity(m, row.harness.as_deref())) {
            row.model = Some(base.clone());
            if blank(&row.effort) {
                row.effort = offered_by(ctx, &base, effort)?;
            }
            moved = true;
        }
        for fallback in &mut row.fallbacks {
            if let Some((base, effort)) = legacy_antigravity(&fallback.model, fallback.harness.as_deref()) {
                if blank(&fallback.effort) {
                    fallback.effort = offered_by(ctx, &base, effort)?;
                }
                fallback.model = base;
                moved = true;
            }
        }
        if moved {
            ctx.put(&mut row)?;
            ctx.emit(EventKind::RoleUpdated, ctx::row_ref(&row), json!({ "model": row.model, "effort": row.effort, "fallbacks": row.fallbacks, "why": WHY }));
            changed = true;
        }
    }
    if let Some(mut workspace) = ctx.get::<Workspace>(WORKSPACE_KEY)? {
        let mut moved = (false, false);
        for (slot, flag) in [(&mut workspace.default_model, &mut moved.0), (&mut workspace.assistant_model, &mut moved.1)] {
            let Some(chosen) = slot.as_mut() else { continue };
            let Some((base, effort)) = legacy_antigravity(&chosen.model, chosen.harness.as_deref()) else { continue };
            chosen.model = base.clone();
            if blank(&chosen.effort) {
                chosen.effort = offered_by(ctx, &base, effort)?;
            }
            *flag = true;
        }
        if moved.0 || moved.1 {
            ctx.put(&mut workspace)?;
            if moved.0 {
                let d = workspace.default_model.as_ref();
                ctx.emit(EventKind::WorkspaceDefaultModelSet, ctx::row_ref(&workspace), json!({ "model": d.map(|m| &m.model), "harness": d.and_then(|m| m.harness.clone()), "effort": d.and_then(|m| m.effort.clone()), "why": WHY }));
            }
            if moved.1 {
                let a = workspace.assistant_model.as_ref();
                ctx.emit(EventKind::WorkspaceAssistantModelSet, ctx::row_ref(&workspace), json!({ "model": a.map(|m| &m.model), "harness": a.and_then(|m| m.harness.clone()), "effort": a.and_then(|m| m.effort.clone()), "threads": [], "why": WHY }));
            }
            changed = true;
        }
    }
    for mut row in ctx.list::<Routine>("1", &[])? {
        let RoutineDoes::Turn { model, harness, effort, .. } = &mut row.does else { continue };
        let Some((base, legacy)) = model.as_deref().and_then(|m| legacy_antigravity(m, harness.as_deref())) else { continue };
        *model = Some(base.clone());
        if blank(effort) {
            *effort = offered_by(ctx, &base, legacy)?;
        }
        ctx.put(&mut row)?;
        ctx.emit(EventKind::RoutineUpdated, ctx::row_ref(&row), json!({ "does": row.does, "why": WHY }));
        changed = true;
    }
    Ok(changed)
}

/// Each harness's own choice of models on `account`, Antigravity's sign-in
/// ([`Routing::harness_models`], its `account` source), by the base names it
/// lists (`listed`), as its catalog's are ([`fold_legacy_antigravity`]): each
/// slug its catalog has no more (`now`) goes. No choice kept is the catalog's
/// own switch, so what the harness had is read of the catalog as it was
/// (`before`): a base name is on where it or any slug of it was turned on; it
/// has no choice kept where any was on by that switch alone; and it is off
/// where the harness had none of them. Whatever the harness runs on now, as
/// the choice is of this account; what it chose on pill-router or an API
/// provider is by that source's own names, and stays. Whether anything changed.
fn fold_legacy_harness_models(ctx: &mut Ctx, account: &str, listed: &BTreeMap<String, String>, before: &Catalog, now: &Catalog) -> R<bool> {
    use pill_proto::api::{harness_id, SOURCE_ACCOUNT};
    // The base name `name` goes by now, itself for one that is it already;
    // none for a slug the catalog still has (named by hand): its choice is its own.
    let base_of = |name: &str| -> Option<String> {
        let name = name.trim();
        match legacy_antigravity(name, listed) {
            Some((base, _)) => (!now.models.contains_key(name)).then_some(base),
            None => listed.contains_key(name).then(|| name.to_owned()),
        }
    };
    let (_, accounts, _) = toggle_auth(ctx)?;
    let Some(mut ws) = ctx.get::<Workspace>(WORKSPACE_KEY)? else { return Ok(false) };
    let mut changed = false;
    for (harness, sources) in ws.routing.harness_models.iter_mut() {
        if source_account(&harness_id(harness), SOURCE_ACCOUNT, &accounts).is_none_or(|own| own.name != account) {
            continue;
        }
        let Some(models) = sources.get_mut(SOURCE_ACCOUNT) else { continue };
        let mut folded: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for name in models.keys() {
            if let Some(base) = base_of(name).filter(|base| base != name.trim()) {
                folded.entry(base).or_default().push(name.clone());
            }
        }
        for (base, slugs) in folded {
            let is_it = |name: &str| base_of(name).as_ref() == Some(&base);
            // New to the account, the base name is as its catalog has it now.
            let had = if before.models.keys().any(|name| is_it(name)) { before } else { now };
            // One off because its provider refused it is not switched off.
            let left_on = had.models.iter().any(|(name, m)| is_it(name) && !models.contains_key(name) && (m.enabled || m.refused.is_some()));
            let turned_on = slugs.iter().chain([&base]).any(|name| models.get(name) == Some(&true));
            models.retain(|name, _| !slugs.contains(name) && *name != base);
            if turned_on || !left_on {
                models.insert(base, turned_on);
            }
            changed = true;
        }
    }
    if !changed {
        return Ok(false);
    }
    prune_harness_models(&mut ws.routing, |_, _| false);
    ctx.put(&mut ws)?;
    let mut said = routing_said(&ws.routing, true);
    said["why"] = json!(BY_BASE_NAME);
    ctx.emit(EventKind::WorkspaceRoutingSet, ctx::row_ref(&ws), said);
    Ok(true)
}

/// The names Antigravity's models went by ([`legacy_antigravity`]) that are
/// still models of another source: another account serves them, or
/// pill-router carries them.
#[derive(Default)]
struct ServedElsewhere {
    names: BTreeSet<String>,
    /// Antigravity runs on the direct sign-in itself, so work that names
    /// Antigravity runs its models, never the other source's.
    antigravity_here: bool,
}

impl ServedElsewhere {
    /// Whether work naming `name`, in `harness` where it says one, is
    /// Antigravity's to move to the base name. Never work that says another
    /// harness (Pi, OpenCode): what serves it there may only be switched off
    /// for now (pill-router), and serves it by this very name once back.
    fn lets_go(&self, name: &str, harness: Option<&str>) -> bool {
        let here = !self.names.contains(name.trim());
        match harness.map(str::trim).filter(|h| !h.is_empty()) {
            None => here,
            Some(harness) => pill_proto::api::harness_id(harness) == "antigravity" && (here || self.antigravity_here),
        }
    }
}

/// Whether an account is Antigravity's own Google sign-in, held by the hub:
/// not the one leased from the grant broker, which the hub alone keeps
/// ([`antigravity_broker`]).
fn antigravity_sign_in(row: &Account) -> bool {
    row.kind == AccountKind::SignIn && !row.leased && row.api.is_none() && pill_proto::api::provider_is(&row.provider, ANTIGRAVITY_PROVIDER)
}

/// [`migrate_legacy_antigravity`] for the direct sign-in `account`, by the
/// base names it serves now, and what each harness chose of its models with it
/// ([`fold_legacy_harness_models`]). A name another source still serves as a
/// model of its own (an API provider's `gemini-4-neon-high`) keeps the work
/// that runs it there. Nor does anything go on a base name that still runs as
/// one of its slugs (`gemini-4-carbon` as `gemini-4-carbon-medium(medium)`,
/// from before Cloud Code was asked), at that slug's effort whatever was
/// asked: it goes once the list has given the base name its own. `before`:
/// the account as it was, its catalog not folded yet. Whether anything changed.
pub(crate) fn migrate_direct_antigravity(ctx: &mut Ctx, account: &str, before: &Account) -> R<bool> {
    let Some(mut row) = ctx.get::<Account>(account)?.filter(antigravity_sign_in) else { return Ok(false) };
    let by_own_name = |(name, there): &(String, String)| there.trim().is_empty() || there == name;
    let serves = |row: &Account| -> BTreeMap<String, String> { row.models.clone().into_iter().filter(by_own_name).collect() };
    // Those it lists too, though off: a harness may have one on for itself.
    let catalog = catalog_of(&row);
    let mut listed: BTreeMap<String, String> = catalog.models.iter().map(|(name, m)| (name.clone(), m.id.clone())).filter(by_own_name).collect();
    listed.extend(serves(&row));
    let (routing, accounts, _) = toggle_auth(ctx)?;
    let (pr, on_pr, pr_routing) = pill_router_support(ctx)?;
    let names = ctx
        .list::<Model>("1", &[])?
        .into_iter()
        .filter(|model| legacy_antigravity(&model.name, &listed).is_some())
        .filter(|model| model.accounts.iter().any(|by| by != account) || crate::derive::pill_router_carries(model, pr.as_ref(), &on_pr, &pr_routing))
        .map(|model| model.name)
        .collect();
    let antigravity_here = pill_proto::api::harness_auth("antigravity", &routing, &accounts).account() == Some(account);
    let elsewhere = ServedElsewhere { names, antigravity_here };
    let toggles_moved = fold_legacy_harness_models(ctx, account, &listed, &catalog_of(before), &catalog)?;
    if toggles_moved {
        // One off for everyone and on for a harness is served from now on.
        resync_harness_models(ctx, account)?;
        row = ctx.need(account)?;
    }
    Ok(migrate_legacy_antigravity(ctx, &serves(&row), &elsewhere)? || toggles_moved)
}

/// Takes what an Antigravity catalog held from before its models went by
/// base name out of it, as its list (`found`) comes in by base name: each
/// slug of a model listed (`gemini-4-neon-high`, `gemini-pro-agent`), and
/// every other maker's model (Claude, GPT, GPT-OSS), one that draws and an
/// internal one (`tab_...`), whoever named it. A base name is on where it or
/// any slug of it was on (new to the catalog, off where every slug was off),
/// and has what a member said it or one of them can do.
fn fold_legacy_antigravity(catalog: &mut Catalog, found: &[FoundModel]) {
    let bases: BTreeMap<String, String> = found.iter().map(|f| (f.name.clone(), String::new())).collect();
    let mut folded: BTreeMap<String, CatalogModel> = BTreeMap::new();
    let foreign = |name: &str| {
        let name = name.to_ascii_lowercase();
        name.starts_with("claude-") || name.starts_with("gpt-") || name.starts_with("tab_") || ["-image", "imagen", "banana"].iter().any(|draws| name.contains(draws))
    };
    catalog.models.retain(|name, entry| {
        if bases.contains_key(name) {
            return true;
        }
        let Some((base, _)) = legacy_antigravity(name, &bases) else { return !foreign(name) };
        match folded.get_mut(&base) {
            Some(one) => {
                let on = one.enabled || entry.enabled;
                if entry.caps_set && !one.caps_set {
                    *one = entry.clone();
                }
                one.enabled = on;
            }
            None => {
                folded.insert(base, entry.clone());
            }
        }
        false
    });
    for (base, mut entry) in folded {
        // The list names the rest of it as it is merged.
        entry.id = base.clone();
        entry.source = ModelSource::Discovered;
        entry.display_name = None;
        let Some(there) = catalog.models.get_mut(&base) else {
            catalog.models.insert(base, entry);
            continue;
        };
        // Listed by both forms before (Carbon, 3.8 Flash): the base may be
        // off with a slug of it on, which the member runs.
        entry.enabled |= there.enabled;
        if entry.caps_set && !there.caps_set {
            (entry.id, entry.source, entry.display_name) = (there.id.clone(), there.source, there.display_name.take());
            *there = entry;
        } else {
            there.enabled = entry.enabled;
        }
    }
}

/// The efforts the broker says each model it serves offers, put on the
/// model's row where they differ from what it has: known efforts alone, in
/// [`pill_proto::catalog::EFFORT_ORDER`], each once. A model the broker
/// names no efforts for keeps its own, and so does one another account
/// serves while the leased one (`row`) is switched off ([`unheard`]). A
/// member's own are never changed ([`members_own`]). Where it is not known
/// whose a row's are, they may be a member's from before that was kept: only
/// none, or just what the leased account had it at (`before`, the account as
/// it was), its family's, what the broker says now, or what an account
/// serving it that is switched off offers ([`switched_off_offers`]) are
/// taken for a source's, as at a listing ([`discovered_efforts`]). Whether
/// any row changed.
fn broker_efforts(ctx: &mut Ctx, row: &Account, before: &Account, serving: &BTreeMap<String, String>, efforts: &BTreeMap<String, Vec<String>>) -> R<bool> {
    let mut changed = false;
    let others = other_accounts(ctx, &row.name)?;
    for (name, offered) in efforts {
        let name = name.trim();
        if !serving.contains_key(name) {
            continue;
        }
        let offered = pill_proto::api::known_efforts(offered.iter().map(String::as_str));
        if offered.is_empty() {
            continue;
        }
        let Some(mut model) = ctx.get::<Model>(name)? else { continue };
        let theirs = with_a_say(&others, &model);
        if members_own(&model) || unheard(row, &theirs) {
            continue;
        }
        let known = source_of(&model, model.efforts_by).is_some()
            || model.efforts.is_empty()
            || model.efforts == offered
            || model.efforts == pill_proto::catalog::family_efforts(id_there(row, name))
            || offer_of(before, name).is_some_and(|was| was.efforts == model.efforts)
            || (switched_off_offers(&others, &model).any(|offer| offer.efforts == model.efforts) && !theirs.iter().any(|on| efforts_there(on, name) == model.efforts));
        if !known {
            continue;
        }
        changed |= put_levels(ctx, &mut model, Some(Word { levels: offered, by: ModelLevelsBy::Account }), None, |_| "as Antigravity's grant broker serves it".to_owned())?;
    }
    Ok(changed)
}

/// The leased account goes, as one removed does, but its models stay: a
/// hub started once without the broker (by mistake, or for a while) leaves
/// them off, and every role, default and thread naming one as it was, so
/// the broker set again brings them straight back up. Taken away because
/// the workspace's pill-router leases Antigravity's account in its place
/// ([`retire_superseded_leased`]), those pill-router carries stay up, and
/// those it makes its own go with any other row of its own once it no
/// longer routes them. Work that waited on the account is let go of first,
/// saying why (`why`, after the account's name), rather than the removal
/// refused.
fn take_leased_away(ctx: &mut Ctx, row: Account, why: &str) -> R<()> {
    let needs = Needs::Account { account: row.name.clone() };
    let why = format!("the account {} was leased from pill-router's grant broker, {why}", row.name);
    super::wait::drop_waits_on(ctx, &needs, &why)?;
    remove_row(ctx, row, false)?;
    Ok(())
}

/// Whether the workspace's pill-router takes the place of the account
/// leased from the grant broker the hub is told of
/// ([`pill_proto::api::pill_router_supersedes_leased`]).
fn superseded(ctx: &Ctx) -> R<bool> {
    let Some(ws) = ctx.get::<Workspace>(WORKSPACE_KEY)? else { return Ok(false) };
    Ok(pill_proto::api::pill_router_supersedes_leased(ws.pill_router.as_ref(), &ws.routing))
}

/// Whether `model` is one the leased account `account` alone brought and no
/// member has touched since: it serves it alone, and it has no names,
/// efforts, input, window or output limit of a member's, nor a member's word
/// that it is off, nor a harness's listing of it.
fn leased_only_untouched(model: &Model, account: &str) -> bool {
    model.accounts.len() == 1
        && model.accounts[0] == account
        && !model.member_off
        && !members_own(model)
        && model.from_harness.is_none()
        && model.names.providers.is_empty()
        && model.names.harnesses.is_empty()
        && model.input.is_none()
        && model.context_window.is_none()
        && model.max_output_tokens.is_none()
}

/// Where the workspace's pill-router takes the place of the grant broker
/// the hub is told of ([`superseded`]), every account leased from that
/// broker (`pill-router-antigravity`) goes, so Antigravity shows one
/// account, pill-router's, and never a second provider beside it. Each
/// goes as [`take_leased_away`] takes one: its models stay, those
/// pill-router carries up as they were
/// ([`crate::derive::pill_router_carries`]), every role, default and
/// thread naming one untouched. A model only the leased account brought,
/// that no member changed ([`leased_only_untouched`]) and that pill-router
/// now carries, is pill-router's own from here (`from_pill_router`), so it
/// takes the efforts pill-router offers it ([`pill_router_efforts`]) and
/// goes once pill-router no longer routes it, as one it brought would.
/// Whether any account went.
fn retire_superseded_leased(ctx: &mut Ctx) -> R<bool> {
    if !superseded(ctx)? {
        return Ok(false);
    }
    let leased: Vec<Account> = ctx.list::<Account>("1", &[])?.into_iter().filter(|row| row.leased).collect();
    if leased.is_empty() {
        return Ok(false);
    }
    let was_in_use = sign_ins_in_use(ctx)?;
    let mut handed: Vec<String> = Vec::new();
    for row in leased {
        for name in row.models.keys() {
            if handed.contains(name) {
                continue;
            }
            if ctx.get::<Model>(name)?.is_some_and(|model| leased_only_untouched(&model, &row.name)) {
                handed.push(name.clone());
            }
        }
        take_leased_away(ctx, row, "whose place the workspace's pill-router takes: it leases Antigravity's account itself")?;
    }
    let (pr, on_pr, routing) = pill_router_support(ctx)?;
    for name in handed {
        let Some(mut model) = ctx.get::<Model>(&name)? else { continue };
        if !model.accounts.is_empty() || model.member_off || model.from_pill_router || !crate::derive::pill_router_carries(&model, pr.as_ref(), &on_pr, &routing) {
            continue;
        }
        model.from_pill_router = true;
        ctx.put(&mut model)?;
        ctx.emit(EventKind::ModelUpdated, ctx::row_ref(&model), json!({ "from_pill_router": true, "why": "the workspace's pill-router serves it in place of the leased account" }));
    }
    sync_sign_in_connect_asks(ctx, Some(&was_in_use))?;
    Ok(true)
}

// ----------------------------------------------------------------- sign-ins

/// Starts a sign-in. It lets one device start and another finish: the row
/// is the sign-in, and any member's device sees it.
pub(crate) fn sign_in(ctx: &mut Ctx, a: &AccountSignIn) -> R<Output> {
    let account: Account = ctx.need(&a.account)?;
    not_leased(&account)?;
    if account.kind == AccountKind::Key {
        return invalid("a key account has no sign-in; it is added with the name of its key");
    }
    // A sign-in its node's harness holds is carried out there.
    let on_node = account.serves.own_turns();
    let shape = match a.shape {
        _ if on_node && a.helper.is_some() => {
            return invalid("the harness on its node signs in itself; it needs no helper");
        }
        None | Some(SignInShape::OnNode) if on_node => SignInShape::OnNode,
        Some(_) if on_node => {
            return invalid("the harness on its node signs in itself: the shape is `on_node`");
        }
        Some(SignInShape::OnNode) => {
            return invalid("only an account held on its node signs in there");
        }
        shape => shape.unwrap_or(SignInShape::Paste),
    };
    if a.helper.is_some() && shape != SignInShape::LocalReturn {
        return invalid(
            "a helper catches a local return; a sign-in of another shape is finished by a member",
        );
    }
    // A sign-in started again takes the place of the one before.
    let mut row = match ctx.get::<SignIn>(&a.account)? {
        Some(row) => row,
        None => SignIn {
            account: a.account.clone(),
            shape,
            state: SignInState::Waiting,
            lapses_at: 0,
            helper: None,
            cause: None,
            started: ctx.stamp(),
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        },
    };
    row.shape = shape;
    row.state = SignInState::Waiting;
    row.lapses_at = ctx.now + SIGN_IN_LASTS;
    row.helper = a.helper.clone();
    row.cause = None;
    row.started = ctx.stamp();
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::SignInStarted,
        ctx::row_ref(&row),
        json!({ "shape": row.shape, "helper": row.helper, "lapses_at": row.lapses_at }),
    );
    Ok(Output::Done)
}

/// Hands in what the person pasted, or what a helper caught. A member
/// sends it, or the hub for the helper named in the sign-in: a helper is
/// not a caller of its own. What is handed in is not kept: the hub passes
/// it to the provider and says how that ended.
pub(crate) fn finish_sign_in(ctx: &mut Ctx, a: &AccountFinishSignIn) -> R<Output> {
    not_leased(&ctx.need::<Account>(&a.account)?)?;
    let Some(mut row) = ctx.get::<SignIn>(&a.account)? else {
        return conflict("no sign-in was started for this account");
    };
    let given = |value: &Option<String>| value.as_deref().is_some_and(|v| !v.trim().is_empty());
    if row.shape == SignInShape::OnNode {
        return invalid(
            "the harness on its node finishes this sign-in itself; nothing is handed in through the hub",
        );
    }
    match &ctx.actor {
        Actor::Member { .. } => {}
        // A sign-in with a code is approved at the provider: the hub, which
        // polls for it, hands in that it was.
        Actor::Hub if row.shape == SignInShape::DeviceCode => {
            if !given(&a.caught) {
                return invalid("the hub hands in that the code was approved");
            }
        }
        Actor::Hub => {
            if row.helper.is_none() {
                return not_allowed(
                    "no helper was named in this sign-in, so only a member finishes it",
                );
            }
            if !given(&a.caught) {
                return invalid("the hub hands in what the helper caught");
            }
        }
        _ => {
            return no(Rejected::MembersOnly {
                command: "account.finish_sign_in".into(),
            })
        }
    }
    if given(&a.pasted) == given(&a.caught) {
        return invalid("hand in what was pasted, or what a helper caught: one of the two");
    }
    match row.state {
        SignInState::Waiting if ctx.now >= row.lapses_at => {
            return conflict("the sign-in has lapsed; start it again");
        }
        SignInState::Waiting => {}
        SignInState::Checking => {
            return conflict("what was handed in is already with the provider");
        }
        SignInState::Done => return conflict("the sign-in is already done"),
        SignInState::Failed | SignInState::Lapsed => {
            return conflict("the sign-in has ended; start it again");
        }
    }
    row.state = SignInState::Checking;
    row.lapses_at = ctx.now + CHECKING_LASTS;
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::SignInHandedIn,
        ctx::row_ref(&row),
        json!({ "what": if given(&a.pasted) { "pasted" } else { "caught" } }),
    );
    Ok(Output::Done)
}

/// How a sign-in ended, once the provider had what was handed in.
pub(crate) fn sign_in_result(ctx: &mut Ctx, a: &SignInResult) -> R<Output> {
    let mut account: Account = ctx.need(&a.account)?;
    let mut row: SignIn = ctx.need(&a.account)?;
    // A node's harness says how its own sign-in ended, straight from
    // waiting: nothing was handed in, and it keeps no credential here.
    let on_node = row.shape == SignInShape::OnNode;
    if on_node {
        if row.state != SignInState::Waiting {
            return skipped("no sign-in of this account is waiting on its node");
        }
        if a.credential
            .as_deref()
            .is_some_and(|c| !c.trim().is_empty())
        {
            return invalid(
                "the harness on its node holds this sign-in; the hub is given no credential for it",
            );
        }
    } else if row.state != SignInState::Checking && !(row.shape == SignInShape::DeviceCode && row.state == SignInState::Waiting && a.failed.is_some()) {
        // A sign-in with a code ends straight from waiting when the
        // provider turns it down or it expires there.
        return skipped("no sign-in of this account is with the provider");
    }
    if let Some(cause) = &a.failed {
        row.state = SignInState::Failed;
        row.cause = Some(cause.clone());
        ctx.put(&mut row)?;
        ctx.emit(
            EventKind::SignInEnded,
            ctx::row_ref(&row),
            json!({ "state": row.state, "cause": cause }),
        );
        return Ok(Output::Done);
    }
    let credential = a.credential.as_deref().map(str::trim).unwrap_or_default();
    if credential.is_empty() && account.credential.is_empty() && !on_node {
        return invalid("a sign-in that worked names the credential it is kept under");
    }
    row.state = SignInState::Done;
    row.cause = None;
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::SignInEnded,
        ctx::row_ref(&row),
        json!({ "state": row.state }),
    );
    if !credential.is_empty() {
        account.credential = credential.to_owned();
    }
    if let Some(plan) = &a.plan {
        account.plan = plan.clone();
    }
    // An account that is switched off stays off, signed in or not.
    if account.state != AccountState::Off {
        account.state = AccountState::Ok;
        account.cause = None;
        account.until = None;
    }
    ctx.put(&mut account)?;
    ctx.emit(
        EventKind::AccountStateSet,
        ctx::row_ref(&account),
        json!({ "state": account.state, "why": "signed in" }),
    );
    // Signed in again, maybe as another account or on another plan: what
    // its provider refused it is tried again ([`learn_refused_model`]).
    // Best-effort: the sign-in stands whatever this does.
    let mut catalog = catalog_of(&account);
    if catalog.forget_refusals() {
        best_effort(ctx, |ctx| put_catalog(ctx, &account.name, catalog, json!({ "refusals": "forgotten", "why": "signed in" })).map(|_| ()))?;
    }
    // The account is back: the ask to sign in to it withdraws itself.
    withdraw_connect_ask(ctx, &account.name, "the account is signed in again")?;
    Ok(Output::Done)
}

// ---------------------------------------------------------- the connect ask

/// The open ask to sign in to an account again, if there is one.
fn connect_ask(ctx: &Ctx, account: &str) -> R<Option<Ask>> {
    let asks = ctx.list::<Ask>("state = 'open' AND thread IS NULL AND item IS NULL", &[])?;
    Ok(asks.into_iter().find(|ask| {
        ask.parts.iter().any(|part| {
            matches!(&part.spec, PartSpec::Connect { account: Some(name), .. } if name == account)
        })
    }))
}

/// An account that needs signing in again raises one ask, not one for each
/// thread on it.
fn raise_connect_ask(ctx: &mut Ctx, account: &Account) -> R<()> {
    if connect_ask(ctx, &account.name)?.is_some() {
        return Ok(());
    }
    let title = match account.kind {
        AccountKind::SignIn => format!("Sign in to `{}` again", account.name),
        AccountKind::Key => format!("The key of `{}` was refused", account.name),
    };
    let id: AskId = ctx.id();
    let mut ask = Ask {
        retention_sources: Default::default(),
        id,
        item: None,
        thread: None,
        to: None,
        for_hive: None,
        for_hive_sandbox: None,
        via: None,
        title,
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        state: AskState::Open,
        parts: vec![Part {
            id: "p1".into(),
            spec: PartSpec::Connect {
                connection: None,
                account: Some(account.name.clone()),
                integration_id: None,
                integration_profile: None,
            },
            required: true,
            recommended: None,
            on: None,
            answer: None,
            asked_again: None,
            blocks: super::native_ask_blocks::account(&account.name, account.kind),
            when: None,
            updated_rev: Revision::ZERO,
            edited_by_member: false,
            edited_rev: None,
        }],
        together: false,
        raised: ctx.stamp(),
        withdrawn: None,
        held: None,
        surfaced_at: None,
        surfaced_rev: None,
        proved: Vec::new(),
        turn: None,
        project: None,
        behind: 0,
        own_rev: None,
        pinned_deliverables_count: 0,
        pins_rev: Revision::ZERO,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
        brief: Default::default(),
        merged: Vec::new(),
        combined: None,
        on_channel: None,
        channel_prompt: None,
        from: AskFrom::Pill,
        blocks: Vec::new(),
        updates: Vec::new(),
        retired_parts: Vec::new(),
        record_raised: false,
        always_scope: None,
        from_routine: None,
    };
    let raised = ask.raised.at;
    super::ask::mark_surfaced(&mut ask, raised, ctx.rev);
    ctx.put(&mut ask)?;
    ctx.emit(
        EventKind::AskRaised,
        ctx::row_ref(&ask),
        json!({ "item": ask.item, "to": ask.to, "blocking": ask.blocking, "parts": ["connect"], "account": account.name }),
    );
    Ok(())
}

fn withdraw_connect_ask(ctx: &mut Ctx, account: &str, note: &str) -> R<()> {
    if let Some(mut ask) = connect_ask(ctx, account)? {
        hub::withdraw_ask(ctx, &mut ask, note, None)?;
    }
    Ok(())
}

/// A direct sign-in whose use follows the harnesses on it: one the hub
/// holds (not leased), of a provider pill ships a harness of, that the
/// gateway is told of (not one serving the member's own turns alone).
fn harness_managed_sign_in(account: &Account) -> bool {
    account.kind == AccountKind::SignIn && !account.leased && !account.serves.own_turns() && pill_proto::api::has_account_harness(&account.provider)
}

/// What tells whether a direct sign-in is in use
/// ([`crate::derive::SignInUse`]), with every account it was worked out
/// from: the record read once.
fn sign_in_use(ctx: &Ctx) -> R<(crate::derive::SignInUse, Vec<Account>)> {
    let harnesses = ctx.list::<Harness>("1", &[])?;
    let routing = ctx.get::<Workspace>(WORKSPACE_KEY)?.map(|ws| ws.routing).unwrap_or_default();
    let accounts = ctx.list::<Account>("1", &[])?;
    Ok((crate::derive::SignInUse::new(&harnesses, routing, &accounts), accounts))
}

/// Whether an added harness runs on the direct sign-in `account` now; true
/// for any other account, without reading anything.
fn sign_in_in_use(ctx: &Ctx, account: &Account) -> R<bool> {
    if !harness_managed_sign_in(account) {
        return Ok(true);
    }
    Ok(sign_in_use(ctx)?.0.in_use(account))
}

/// The harness-managed direct sign-ins ([`harness_managed_sign_in`]) an
/// added harness runs on now, by name.
fn sign_ins_in_use(ctx: &Ctx) -> R<HashSet<String>> {
    let (use_, accounts) = sign_in_use(ctx)?;
    Ok(accounts.iter().filter(|a| harness_managed_sign_in(a) && use_.in_use(a)).map(|a| a.name.clone()).collect())
}

/// The accounts an open ask to sign in again ([`connect_ask`]) names.
fn connect_asked(ctx: &Ctx) -> R<HashSet<String>> {
    let asks = ctx.list::<Ask>("state = 'open' AND thread IS NULL AND item IS NULL", &[])?;
    Ok(asks
        .iter()
        .flat_map(|ask| ask.parts.iter())
        .filter_map(|part| match &part.spec {
            PartSpec::Connect { account: Some(name), .. } => Some(name.clone()),
            _ => None,
        })
        .collect())
}

/// The asks to sign in to a direct sign-in again follow whether an added
/// harness runs on it: one no added harness uses has its open ask
/// withdrawn; one that came into use (in `was_in_use`, taken before the
/// change, it was not) while it needs signing in is asked again. With no
/// `was_in_use` (time passing, a harness only made available or removed)
/// asks are only withdrawn, so one a member dismissed is never raised
/// again unasked, and with no open ask nothing more is read.
fn sync_sign_in_connect_asks(ctx: &mut Ctx, was_in_use: Option<&HashSet<String>>) -> R<()> {
    let asked = connect_asked(ctx)?;
    if was_in_use.is_none() && asked.is_empty() {
        return Ok(());
    }
    let (use_, accounts) = sign_in_use(ctx)?;
    for account in accounts.iter().filter(|a| harness_managed_sign_in(a)) {
        if !use_.in_use(account) {
            if asked.contains(&account.name) {
                withdraw_connect_ask(ctx, &account.name, "no added harness uses this sign-in")?;
            }
        } else if account.state == AccountState::SignIn && !asked.contains(&account.name) && was_in_use.is_some_and(|prev| !prev.contains(&account.name)) {
            raise_connect_ask(ctx, account)?;
        }
    }
    Ok(())
}

// ------------------------------------------------------- what the hub finds

/// What an answer showed about an account.
pub(crate) fn learned(ctx: &mut Ctx, a: &AccountLearned) -> R<Output> {
    let mut row: Account = ctx.need(&a.account)?;
    let now = ctx.now;
    match &a.learned {
        Learned::Locked {
            model,
            until,
            cause,
        } => {
            // One lock for each model, and none that has ended.
            row.locks
                .retain(|lock| lock.model != *model && lock.until > now);
            row.locks.push(ModelLock {
                model: model.clone(),
                until: *until,
            });
            ctx.put(&mut row)?;
            ctx.emit(
                EventKind::AccountStateSet,
                ctx::row_ref(&row),
                json!({ "state": row.state, "locked": model, "until": until, "cause": cause }),
            );
        }
        Learned::Limited { until, cause } => {
            if matches!(row.state, AccountState::Off | AccountState::SignIn) {
                return skipped("it is not in use");
            }
            row.state = AccountState::Limited;
            row.cause = Some(cause.clone());
            row.until = *until;
            ctx.put(&mut row)?;
            ctx.emit(
                EventKind::AccountStateSet,
                ctx::row_ref(&row),
                json!({ "state": row.state, "until": until, "cause": cause }),
            );
        }
        Learned::SignIn { cause } => {
            if row.state == AccountState::Off {
                return skipped("it is not in use");
            }
            if row.state == AccountState::SignIn {
                return skipped("it already needs signing in");
            }
            row.state = AccountState::SignIn;
            row.cause = Some(cause.clone());
            row.until = None;
            ctx.put(&mut row)?;
            ctx.emit(
                EventKind::AccountStateSet,
                ctx::row_ref(&row),
                json!({ "state": row.state, "cause": cause }),
            );
            // Its state is said as it is; the member is asked to sign in
            // again only while an added harness runs on it (one on
            // pill-router or an API provider never does).
            if sign_in_in_use(ctx, &row)? {
                raise_connect_ask(ctx, &row)?;
            }
        }
    }
    Ok(Output::Done)
}

/// What an account's provider reported when the hub read its usage.
pub(crate) fn read(ctx: &mut Ctx, a: &AccountRead) -> R<Output> {
    let mut row: Account = ctx.need(&a.account)?;
    let before = row.clone();
    if let Some(plan) = &a.plan {
        row.plan = plan.clone();
    }
    if let Some(windows) = &a.windows {
        row.windows = windows.clone();
    }
    if let Some(saved) = &a.saved_resets {
        // Whether each is to be spent at the best time is the member's
        // choice: a read does not undo it.
        let mut saved = saved.clone();
        for reset in &mut saved {
            let was = row.saved_resets.iter().find(|was| if reset.id.is_empty() || was.id.is_empty() { was.clears == reset.clears } else { was.id == reset.id });
            reset.when_best = reset.left > 0 && was.is_some_and(|was| was.when_best);
        }
        row.saved_resets = saved;
    }
    if a.back && row.state == AccountState::Limited {
        row.state = AccountState::Ok;
        row.cause = None;
        row.until = None;
    }
    if row == before {
        return skipped("nothing changed");
    }
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::AccountRead,
        ctx::row_ref(&row),
        // `was`: its state before the read, so a read that ended a limit
        // (limited, now ok) can be told from one that only refreshed it.
        json!({ "state": row.state, "was": before.state, "windows": row.windows.len(), "saved_resets": row.saved_resets.len() }),
    );
    Ok(Output::Done)
}

/// A thread was put on an account, or moved to another.
pub(crate) fn thread_bound(ctx: &mut Ctx, a: &ThreadBound) -> R<Output> {
    let mut thread: Thread = ctx.need(a.thread.as_str())?;
    // One of the gateway's views of the workspace's pill-router: no account
    // row, so the thread's row says the view, and no stale account it was
    // on before is left there to be locked or seated again.
    let view = pill_proto::api::pill_router_view_name(&a.account);
    if view {
        if !pill_proto::api::PILL_ROUTER_GATEWAY_ACCOUNTS.contains(&a.account.as_str()) {
            return invalid("names that begin `pill-router:` are the hub's views of pill-router, and this is none of them");
        }
        if pill_proto::api::pill_router_refusal(ctx.get::<Workspace>(WORKSPACE_KEY)?.and_then(|ws| ws.pill_router).as_ref()).is_some() {
            return invalid("pill-router is not connected and on: no thread is put on it");
        }
    } else {
        let account: Account = ctx.need(&a.account)?;
        if account.serves.own_turns() {
            return invalid(
                "an account that serves only the member's own turns is held on its node; the gateway binds no thread to it",
            );
        }
    }
    if thread
        .account
        .as_ref()
        .is_some_and(|bound| bound.name == a.account)
    {
        return skipped("it is already on that account");
    }
    // A gateway's seat may be a moment behind a narrowed reach or a seal:
    // an account that no longer reaches the thread is never bound to it;
    // nor is pill-router, which no sealed compartment reaches.
    if view {
        if super::reach::reaching(ctx, &thread)?.sealed() {
            return invalid("this thread's work is in a sealed compartment, which pill-router never reaches");
        }
    } else {
        super::reach::used_by(
            ctx,
            &ReachTarget::Account {
                account: a.account.clone(),
            },
            &thread,
        )?;
    }
    let from = thread.account.as_ref().map(|bound| bound.name.clone());
    thread.account = Some(BoundAccount {
        name: a.account.clone(),
        since: ctx.now,
    });
    ctx.put(&mut thread)?;
    ctx.emit(
        EventKind::ThreadBound,
        ctx::row_ref(&thread),
        json!({ "account": a.account, "from": a.from.clone().or(from), "why": a.why }),
    );
    Ok(Output::Done)
}

/// What time does to accounts and sign-ins: a limit with an end is over
/// when its end has passed, a lock likewise, and a sign-in nobody finished
/// lapses. A limit with no end at all on an account whose limits nothing
/// reads (an API key or provider, or a leased account) is over at once:
/// only an older gateway set one (a single 402, before B73), and nothing
/// would ever say it is over, so it would hold for good. One still out of
/// credits is limited again on its next request, for a while (B73). A
/// subscription's limit with no end stays: reading its usage says when it
/// is over.
pub(crate) fn age(ctx: &mut Ctx) -> R<()> {
    let now = ctx.now;
    for mut row in ctx.list::<Account>("1", &[])? {
        let locks = row.locks.len();
        row.locks.retain(|lock| lock.until > now);
        let limited = row.state == AccountState::Limited;
        let ended = limited && row.until.is_some_and(|until| until <= now);
        let unread = row.api.is_some() || row.kind == AccountKind::Key || row.leased;
        let endless = limited && row.until.is_none() && unread;
        if ended || endless {
            row.state = AccountState::Ok;
            row.cause = None;
            row.until = None;
        }
        if ended || endless || row.locks.len() != locks {
            let why = if endless {
                "a limit with no end, left by an older gateway on an account whose limits are not read, was lifted"
            } else {
                "a limit of its ended"
            };
            ctx.put(&mut row)?;
            ctx.emit(
                EventKind::AccountStateSet,
                ctx::row_ref(&row),
                json!({ "state": row.state, "why": why }),
            );
        }
    }
    // A model held limited until a time is up again once that time has
    // passed: the hub said when the limit ends, and nothing else may say it
    // is over.
    for mut row in ctx.list::<Model>("1", &[])? {
        if matches!(row.state, ModelState::Limited { until: Some(until) } if until <= now) {
            let from = std::mem::replace(&mut row.state, ModelState::Up);
            row.off_since = None;
            ctx.put(&mut row)?;
            ctx.emit(
                EventKind::ModelStateSet,
                ctx::row_ref(&row),
                json!({ "from": from, "to": row.state, "why": "its limit ended" }),
            );
        } else if row.state == ModelState::Off
            && row
                .off_since
                .is_some_and(|since| !crate::hub::is_off_debouncing(since, now))
        {
            // Off past its debounce (or the clock stepped back): no longer a
            // blip its queued turns wait out. Said once, with an event, so
            // what waited for it is weighed again in a change of its own.
            row.off_since = None;
            ctx.put(&mut row)?;
            ctx.emit(
                EventKind::ModelUpdated,
                ctx::row_ref(&row),
                json!({ "off_since": null, "why": "its debounce ended" }),
            );
        }
    }
    for mut row in ctx.list::<SignIn>("1", &[])? {
        if row.state == SignInState::Waiting && row.lapses_at <= now {
            row.state = SignInState::Lapsed;
            ctx.put(&mut row)?;
            ctx.emit(
                EventKind::SignInEnded,
                ctx::row_ref(&row),
                json!({ "state": row.state }),
            );
        }
        // Handed in, and never answered: it does not wait for good.
        if row.state == SignInState::Checking && row.lapses_at <= now {
            let cause = "no answer came for what was handed in: sign in again".to_owned();
            row.state = SignInState::Failed;
            row.cause = Some(cause.clone());
            ctx.put(&mut row)?;
            ctx.emit(
                EventKind::SignInEnded,
                ctx::row_ref(&row),
                json!({ "state": row.state, "cause": cause }),
            );
        }
    }
    // An ask to sign in again left open on a sign-in no added harness uses
    // (an earlier hub raised it whatever ran on it) is withdrawn; none is
    // raised.
    sync_sign_in_connect_asks(ctx, None)?;
    Ok(())
}

// ----------------------------------------------------------------- harnesses

/// A harness that is named has been added: one only available runs nothing.
pub(crate) fn harness_added(ctx: &Ctx, harness: &str) -> R<()> {
    match ctx.get::<Harness>(harness)? {
        Some(row) if row.state == HarnessStatus::Added => Ok(()),
        Some(_) => invalid(format!(
            "`{harness}` is available but not added: a member adds it first"
        )),
        None => invalid(format!("`{harness}` is not a harness that has been added")),
    }
}

/// A harness that is named is in the record, added or only available.
pub(crate) fn harness_known(ctx: &Ctx, harness: &str) -> R<()> {
    if ctx.exists(RowKind::Harness, harness)? {
        return Ok(());
    }
    invalid(format!("`{harness}` is not a harness the record knows"))
}

/// A new harness is added, or only available when it is shipped as a
/// default. Adding one that is available makes it added: its settings are
/// kept beneath those given, and its picture and source where none is given.
pub(crate) fn harness_add(ctx: &mut Ctx, a: &HarnessAdd) -> R<Output> {
    named(&a.name, "a harness's name")?;
    if pill_proto::api::harness_retired(&a.name) {
        return invalid(format!("`{}` is no longer supported: Google's models run on Antigravity", a.name.trim()));
    }
    named(&a.version, "the version every node should have")?;
    let icon = a.icon.clone().filter(|at| !at.trim().is_empty());
    // Which direct sign-ins an added harness runs on, before: one it comes
    // to run on is asked to be signed in again where it needs it.
    let was_in_use = sign_ins_in_use(ctx)?;
    if let Some(mut row) = ctx.get::<Harness>(&a.name)? {
        if row.state == HarnessStatus::Added || a.available {
            return no(Rejected::Exists {
                row: RowRef::new(RowKind::Harness, a.name.as_str()),
            });
        }
        row.state = HarnessStatus::Added;
        row.icon = icon.or(row.icon);
        row.version = a.version.clone();
        if !a.from.trim().is_empty() {
            row.from = a.from.clone();
        }
        row.settings.extend(a.settings.clone());
        ctx.put(&mut row)?;
        ctx.emit(
            EventKind::HarnessAdded,
            ctx::row_ref(&row),
            json!({ "version": row.version, "was": "available" }),
        );
        sync_sign_in_connect_asks(ctx, Some(&was_in_use))?;
        return Ok(created(&row));
    }
    let state = match a.available {
        true => HarnessStatus::Available,
        false => HarnessStatus::Added,
    };
    let mut row = Harness {
        name: a.name.clone(),
        state,
        icon,
        version: a.version.clone(),
        from: a.from.clone(),
        settings: a.settings.clone(),
        retire_failed: None,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::HarnessAdded,
        ctx::row_ref(&row),
        json!({ "version": row.version, "state": row.state }),
    );
    // One only made available runs nothing: no ask is raised for it.
    sync_sign_in_connect_asks(ctx, (!a.available).then_some(&was_in_use))?;
    Ok(created(&row))
}

/// The picture is a file the hub keeps: the row holds where.
/// A harness's settings, merged: a key given an empty value is removed.
pub(crate) fn harness_set(ctx: &mut Ctx, a: &HarnessSet) -> R<Output> {
    let mut row: Harness = ctx.need(&a.harness)?;
    let mut set = Vec::new();
    let mut removed = Vec::new();
    for (key, value) in &a.settings {
        if key.trim().is_empty() {
            return invalid("a setting needs a name");
        }
        if value.is_empty() {
            if row.settings.remove(key).is_some() {
                removed.push(key.clone());
            }
        } else if row.settings.get(key) != Some(value) {
            row.settings.insert(key.clone(), value.clone());
            set.push(key.clone());
        }
    }
    if set.is_empty() && removed.is_empty() {
        return skipped("it is already so");
    }
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::HarnessSettingsSet,
        ctx::row_ref(&row),
        json!({ "set": set, "removed": removed }),
    );
    Ok(Output::Done)
}

pub(crate) fn harness_set_icon(ctx: &mut Ctx, a: &HarnessSetIcon) -> R<Output> {
    let mut row: Harness = ctx.need(&a.harness)?;
    let icon = a.icon.clone().filter(|at| !at.trim().is_empty());
    if row.icon == icon {
        return skipped("it is already so");
    }
    row.icon = icon;
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::HarnessUpdated,
        ctx::row_ref(&row),
        json!({ "icon": row.icon }),
    );
    Ok(Output::Done)
}

pub(crate) fn harness_set_version(ctx: &mut Ctx, a: &HarnessSetVersion) -> R<Output> {
    named(&a.version, "the version every node should have")?;
    let mut row: Harness = ctx.need(&a.harness)?;
    if row.version == a.version {
        return skipped("it is already so");
    }
    row.version = a.version.clone();
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::HarnessUpdated,
        ctx::row_ref(&row),
        json!({ "version": row.version }),
    );
    Ok(Output::Done)
}

/// Every account an older record kept as held by a node, taken over by
/// the hub ([`Account::retire_node_held`]), and every legacy Antigravity
/// sign-in taken onto its provider ([`Account::adopt_legacy_antigravity`]),
/// with an event each. How many.
pub(crate) fn retire_node_held(ctx: &mut Ctx) -> R<usize> {
    let mut retired = 0;
    for mut account in ctx.list::<Account>("1", &[])? {
        let held = account.retire_node_held();
        // A legacy Antigravity sign-in is taken onto its real provider.
        let adopted = account.adopt_legacy_antigravity();
        if !held && !adopted {
            continue;
        }
        ctx.put(&mut account)?;
        let was = if held { "held by a node" } else { "a legacy Antigravity sign-in" };
        ctx.emit(
            EventKind::AccountUpdated,
            ctx::row_ref(&account),
            json!({ "serves": account.serves, "state": account.state, "cause": account.cause, "provider": account.provider, "was": was }),
        );
        retired += 1;
    }
    Ok(retired)
}

/// What an earlier hub kept of Gemini CLI, which pill no longer runs
/// (Google's models run on Antigravity), dropped each time the hub starts:
/// - the `acp.gemini` harness (and a plain `gemini-cli` of older hubs): a
///   role that ran in it is left to pick its harness again; a fallback in
///   it, its names for models, a thread running in it, the workspace's
///   default and Assistant models and dictation's cleanup naming it go as
///   when a member removes a harness;
/// - its entry in the workspace's routing, and in API providers' harnesses;
/// - the accounts signed in on Gemini CLI's own provider: a wait on one is
///   taken off the work that waits, saying why (it would never be met).
///
/// Each row is dropped on its own: one that cannot be leaves nothing half
/// done, says why on its row, and is tried again at the next start; the
/// rest go on, and so does the start. How many rows changed.
pub(crate) fn retire_gemini_cli(ctx: &mut Ctx) -> R<usize> {
    let mut changed = 0;
    for harness in ctx.list::<Harness>("1", &[])? {
        if !pill_proto::api::harness_retired(&harness.name) {
            continue;
        }
        let name = harness.name.clone();
        match isolated(ctx, |ctx| retire_harness(ctx, &name))? {
            Ok(done) => changed += done,
            Err(why) => retire_failed_harness(ctx, &name, why)?,
        }
    }
    if let Some(mut ws) = ctx.get::<Workspace>(WORKSPACE_KEY)? {
        let before = ws.routing.harnesses.len();
        ws.routing.harnesses.retain(|harness, _| !pill_proto::api::harness_retired(harness));
        let pruned = prune_harness_models(&mut ws.routing, |harness, _| pill_proto::api::harness_retired(harness));
        if ws.routing.harnesses.len() != before || pruned {
            let words = pill_router_words(ctx)?;
            ctx.put(&mut ws)?;
            ctx.emit(EventKind::WorkspaceRoutingSet, ctx::row_ref(&ws), json!(ws.routing));
            pill_router_words_moved(ctx, words)?;
            changed += 1;
            resync_all_catalog_accounts(ctx)?;
        }
    }
    for account in ctx.list::<Account>("1", &[])? {
        if pill_proto::api::provider_retired(&account.provider) {
            let name = account.name.clone();
            match isolated(ctx, |ctx| retire_account(ctx, &name))? {
                Ok(done) => changed += done,
                Err(why) => retire_failed_account(ctx, &name, why)?,
            }
            continue;
        }
        // An API provider that serves a retired harness serves it no more.
        let mut account = account;
        let Some(api) = account.api.as_mut() else { continue };
        let before = api.harnesses.len();
        api.harnesses.retain(|harness| !pill_proto::api::harness_retired(harness));
        if api.harnesses.len() != before {
            let harnesses = api.harnesses.clone();
            ctx.put(&mut account)?;
            ctx.emit(EventKind::AccountUpdated, ctx::row_ref(&account), json!({ "harnesses": harnesses, "harness_retired": true }));
            changed += 1;
        }
    }
    Ok(changed)
}

/// A retired harness that could not be taken out says why on its row (once:
/// the same reason again at a later start changes nothing).
fn retire_failed_harness(ctx: &mut Ctx, name: &str, why: String) -> R<()> {
    let Some(mut row) = ctx.get::<Harness>(name)? else { return Ok(()) };
    if row.retire_failed.as_deref() == Some(why.as_str()) {
        return Ok(());
    }
    row.retire_failed = Some(why.clone());
    ctx.put(&mut row)?;
    ctx.emit(EventKind::HarnessUpdated, ctx::row_ref(&row), json!({ "retire_failed": why }));
    Ok(())
}

/// A retired provider's sign-in that could not be taken out says why on its
/// row, as its cause (once, as for a harness).
fn retire_failed_account(ctx: &mut Ctx, name: &str, why: String) -> R<()> {
    let Some(mut row) = ctx.get::<Account>(name)? else { return Ok(()) };
    let cause = format!("{RETIRE_FAILED}{why}");
    if row.cause.as_deref() == Some(cause.as_str()) {
        return Ok(());
    }
    row.cause = Some(cause);
    ctx.put(&mut row)?;
    ctx.emit(EventKind::AccountUpdated, ctx::row_ref(&row), json!({ "retire_failed": why }));
    Ok(())
}

/// How an account's cause begins when its retirement failed.
pub(crate) const RETIRE_FAILED: &str = "Gemini CLI is no longer run, and this sign-in could not be taken out (tried again at the hub's next start): ";

/// A retired harness's row and what names it, dropped.
fn retire_harness(ctx: &mut Ctx, name: &str) -> R<usize> {
    let mut changed = 0;
    for mut role in ctx.list::<Role>("1", &[])? {
        if role.harness.as_deref() != Some(name) {
            continue;
        }
        role.harness = None;
        ctx.put(&mut role)?;
        ctx.emit(EventKind::RoleUpdated, ctx::row_ref(&role), json!({ "harness": null, "harness_retired": name }));
        changed += 1;
    }
    harness_remove(ctx, &OnHarness { harness: name.to_owned() })?;
    Ok(changed + 1)
}

/// A retired provider's sign-in dropped, after the waits on it.
fn retire_account(ctx: &mut Ctx, name: &str) -> R<usize> {
    let needs = Needs::Account { account: name.to_owned() };
    let why = format!(
        "the account {name} was signed in on Gemini CLI, which pill no longer runs (Google's models run on Antigravity): sign in on Antigravity and wait on that account instead"
    );
    let dropped = super::wait::drop_waits_on(ctx, &needs, &why)?;
    remove(ctx, &OnAccount { account: name.to_owned() })?;
    Ok(dropped + 1)
}

/// Runs `f` so that whatever stops it leaves nothing it wrote: why comes
/// back as words, and the change goes on.
fn isolated<T>(ctx: &mut Ctx, f: impl FnOnce(&mut Ctx) -> R<T>) -> R<Result<T, String>> {
    ctx.conn.execute_batch("SAVEPOINT retire_row")?;
    let (events, seq, room) = (ctx.events.len(), ctx.next_seq, ctx.room);
    let moved: Vec<String> = ctx.behind_moves.keys().cloned().collect();
    match f(ctx) {
        Ok(done) => {
            ctx.conn.execute_batch("RELEASE retire_row")?;
            Ok(Ok(done))
        }
        Err(stop) => {
            ctx.conn.execute_batch("ROLLBACK TO retire_row; RELEASE retire_row")?;
            ctx.events.truncate(events);
            ctx.next_seq = seq;
            ctx.room = room;
            ctx.behind_moves.retain(|key, _| moved.contains(key));
            Ok(Err(match stop {
                crate::ctx::Stop::No(refused) => refused.to_string(),
                crate::ctx::Stop::Sql(err) => err.to_string(),
                crate::ctx::Stop::Json(err) => err.to_string(),
            }))
        }
    }
}

/// Removing a harness a role runs in, or a model has a name for, is
/// refused, with what names it.
pub(crate) fn harness_remove(ctx: &mut Ctx, a: &OnHarness) -> R<Output> {
    ctx.need::<Harness>(&a.harness)?;
    // A role that names it to run its model in is told to pick another
    // first: what it runs in is the member's choice.
    let mut named_by: Vec<String> = Vec::new();
    for role in ctx.list::<Role>("1", &[])? {
        if role.harness.as_deref() == Some(a.harness.as_str()) {
            named_by.push(format!("the role `{}`", role.name));
        }
    }
    if !named_by.is_empty() {
        return conflict(format!(
            "{} names this harness; take it out of there first",
            named_by.join(", ")
        ));
    }
    ctx.remove(RowKind::Harness, &a.harness)?;
    ctx.emit(
        EventKind::HarnessRemoved,
        RowRef::new(RowKind::Harness, a.harness.as_str()),
        json!({}),
    );
    // Its names go from every model; a fallback in it goes from every role.
    let mut touched: Vec<String> = Vec::new();
    for mut model in ctx.list::<Model>("1", &[])? {
        if !model.harnesses().contains(&a.harness) {
            continue;
        }
        touched.push(model.name.clone());
        model.names.harnesses.retain(|name| name.harness != a.harness);
        ctx.put(&mut model)?;
        ctx.emit(EventKind::ModelUpdated, ctx::row_ref(&model), json!({ "names": model.names, "harness_removed": a.harness }));
    }
    for mut role in ctx.list::<Role>("1", &[])? {
        let before = role.fallbacks.len();
        role.fallbacks.retain(|fallback| fallback.harness.as_deref() != Some(a.harness.as_str()));
        if role.fallbacks.len() != before {
            ctx.put(&mut role)?;
            ctx.emit(EventKind::RoleUpdated, ctx::row_ref(&role), json!({ "fallbacks": role.fallbacks, "harness_removed": a.harness }));
        }
    }
    // A model no harness that is left runs goes too: one the member named
    // for some harnesses alone is never widened to every other.
    let why = format!("the harness {} was removed", a.harness);
    for model in touched {
        if ctx.get::<Model>(&model)?.is_some_and(|row| row.names.harnesses.is_empty()) {
            super::setup::prune_model(ctx, &model, &why)?;
        }
    }
    // The models it listed on a node's machine (`from_harness`) that no
    // account or pill-router keeps go with it. One pill-router still
    // supplies ([`pill_router_supports_model`]) stays, with what names it,
    // and is no longer the harness's own: a listing by it once it is added
    // again takes it as any bare row. Supplied is wider than carried: a
    // model the member left on at pill-router is supplied with no harness
    // left on pill-router at all, not only to a harness other than this
    // one. Kept up only where pill-router carries it to a harness left on
    // it ([`crate::derive::pill_router_carries`]); else off, as
    // [`serves_no_longer`] leaves a row, until pill-router raises it.
    // The harness going is no harness on pill-router any more: its row in
    // the routing and its own choice of models go below.
    let (pr, mut on_pr, routing) = pill_router_support(ctx)?;
    let removed_id = pill_proto::api::harness_id(&a.harness);
    on_pr.retain(|harness| harness != &removed_id);
    // It lists no model any more, whoever made the row: none is held for its
    // list ([`held_for_a_harness`]).
    for mut row in ctx.list::<Model>("1", &[])? {
        let lists = row.listed_by.len();
        row.listed_by.retain(|harness| pill_proto::api::harness_id(harness) != removed_id);
        if row.listed_by.len() != lists {
            ctx.put(&mut row)?;
        }
    }
    let listed_by_it: Vec<Model> = ctx
        .list::<Model>("1", &[])?
        .into_iter()
        .filter(|row| row.from_harness.as_deref().is_some_and(|harness| pill_proto::api::harness_id(harness) == removed_id) && row.accounts.is_empty() && !row.from_pill_router)
        .collect();
    for mut row in listed_by_it {
        if !pill_router_supports_model(&row, pr.as_ref(), &on_pr, &routing) {
            super::setup::prune_model(ctx, &row.name, &why)?;
            continue;
        }
        row.from_harness = None;
        if !crate::derive::pill_router_carries(&row, pr.as_ref(), &on_pr, &routing) {
            row.state = ModelState::Off;
            row.off_since = None;
        }
        ctx.put(&mut row)?;
        ctx.emit(EventKind::ModelUpdated, ctx::row_ref(&row), json!({ "from_harness": null, "state": row.state, "harness_removed": a.harness, "why": "pill-router supplies it" }));
    }
    // Nothing is left naming it to run in: dictation's cleanup, threads,
    // the tags that let a turn start threads in it, the workspace's models.
    super::setup::prune_dictation(ctx, None, Some(&a.harness), &why)?;
    super::setup::prune_threads(ctx, None, Some(&a.harness), &why)?;
    super::setup::prune_workspace_harness(ctx, &a.harness, &why)?;
    // Its own choice of models goes with it, and what it alone turned on
    // on the account it ran on.
    // Its row in the routing goes too: kept, it would still put the
    // harness on pill-router ([`pill_router_support`] counts every harness
    // pill ships, added or not), and the next look would raise again a model
    // only it was carried by.
    let id = pill_proto::api::harness_id(&a.harness);
    let ran_on = auth_accounts_of(ctx, &id)?;
    if let Some(mut ws) = ctx.get::<Workspace>(WORKSPACE_KEY)? {
        let chosen = ws.routing.harnesses.len() + ws.routing.harness_sources.len();
        ws.routing.harnesses.retain(|harness, _| pill_proto::api::harness_id(harness) != id);
        ws.routing.harness_sources.retain(|harness, _| pill_proto::api::harness_id(harness) != id);
        let dropped_auth = ws.routing.harnesses.len() + ws.routing.harness_sources.len() != chosen;
        let pruned_models = prune_harness_models(&mut ws.routing, |harness, _| pill_proto::api::harness_id(harness) == id);
        if dropped_auth || pruned_models {
            let words = pill_router_words(ctx)?;
            ctx.put(&mut ws)?;
            ctx.emit(EventKind::WorkspaceRoutingSet, ctx::row_ref(&ws), json!(ws.routing));
            pill_router_words_moved(ctx, words)?;
            for account in ran_on {
                resync_harness_models(ctx, &account)?;
            }
            if ws.pill_router.is_some() {
                pill_router_model_rows(ctx)?;
            }
        }
    }
    resync_all_catalog_accounts(ctx)?;
    // A sign-in it was the last added harness on is asked of no more.
    // Withdrawn only: removing a harness brings no sign-in into use (were
    // it the last row, the record would read every account harness as
    // added again, which no member did).
    sync_sign_in_connect_asks(ctx, None)?;
    Ok(Output::Done)
}

// ------------------------------------------------------------ API providers

/// An API provider by name: a key account that carries its `api`.
fn api_provider(ctx: &Ctx, name: &str) -> R<(Account, ApiProvider)> {
    let row: Account = ctx.need(name)?;
    match row.api.clone() {
        Some(api) if row.kind == AccountKind::Key => Ok((row, api)),
        _ => invalid(format!("`{name}` is not an API provider")),
    }
}

/// The models a provider serves, each id checked.
pub(crate) fn api_models(models: &BTreeMap<String, String>) -> R<BTreeMap<String, String>> {
    api_models_beside(models, &|_| false)
}

/// [`api_models`] for a provider's whole list as a member gives it, where
/// it may hold models served for a harness alone (`harness_only`: a list
/// read back from what the provider serves): those count toward nothing,
/// as the provider's own switch never serves them to every harness.
pub(crate) fn api_models_beside(models: &BTreeMap<String, String>, harness_only: &dyn Fn(&str) -> bool) -> R<BTreeMap<String, String>> {
    if models.keys().filter(|m| !harness_only(m.trim())).count() > pill_proto::api::API_MODELS_MOST {
        return invalid(format!("a provider serves at most {} models", pill_proto::api::API_MODELS_MOST));
    }
    let mut out = BTreeMap::new();
    for (model, id) in models {
        named(model, "a model's name")?;
        let id = if id.trim().is_empty() { model.trim().to_owned() } else { id.clone() };
        let id = pill_proto::api::check_model_id(&id).or_else(invalid)?;
        out.insert(model.trim().to_owned(), id);
    }
    Ok(out)
}

/// A provider's label as given. Given none, its preset's; a custom one's is
/// the `name` it is added under, cut to what a label takes, as its preset
/// says nothing of it.
fn api_label(label: Option<&str>, preset: ApiPreset, name: &str) -> R<String> {
    let given = label.map(str::trim).filter(|l| !l.is_empty());
    if let (None, ApiPreset::Custom) = (given, preset) {
        let own: String = name.trim().chars().map(|c| if c.is_control() { ' ' } else { c }).take(pill_proto::api::API_LABEL_MOST).collect();
        return Ok(own.trim().to_owned());
    }
    let label = given.unwrap_or(pill_proto::api::preset(preset).label);
    if label.chars().count() > pill_proto::api::API_LABEL_MOST || label.chars().any(char::is_control) {
        return invalid(format!("a provider's label is at most {} characters, on one line", pill_proto::api::API_LABEL_MOST));
    }
    Ok(label.to_owned())
}

/// An API provider: a key account, billed by use, that carries its preset,
/// label, wire and harnesses. Its key is the hub's, kept under `credential`.
pub(crate) fn api_provider_add(ctx: &mut Ctx, a: &ApiProviderAdd) -> R<Output> {
    named(&a.name, "an API provider's name")?;
    if a.credential.trim().is_empty() {
        return invalid("an API provider's key is pasted in Settings: the hub keeps it and names it here");
    }
    let (base, wire) = pill_proto::api::resolve(a.preset, a.base_url.as_deref(), a.wire).or_else(invalid)?;
    let label = api_label(a.label.as_deref(), a.preset, &a.name)?;
    let harnesses = match &a.harnesses {
        Some(given) => pill_proto::api::check_harnesses(given).or_else(invalid)?,
        None => pill_proto::api::preset(a.preset).harnesses.iter().map(|h| (*h).to_owned()).collect(),
    };
    let models = api_models(&a.models)?;
    for (model, caps) in &a.caps {
        if !models.contains_key(model.trim()) {
            return invalid(format!("caps are given for `{}`, a model it does not serve", model.trim()));
        }
        caps_checked(caps)?;
    }
    let add = AccountAdd {
        name: a.name.trim().to_owned(),
        provider: pill_proto::api::provider_of(a.preset).to_owned(),
        kind: AccountKind::Key,
        plan: String::new(),
        format: wire.format().to_owned(),
        address: base,
        credential: a.credential.trim().to_owned(),
        key_in: None,
        models,
        billed_by_use: true,
        serves: Serves::Any,
        key: None,
    };
    let output = add_account(ctx, &add)?;
    let mut row: Account = ctx.need(&add.name)?;
    row.api = Some(ApiProvider { preset: a.preset, label, wire, harnesses, tested: None });
    // Its models, named by hand, with what each can do.
    let mut catalog = pill_proto::catalog::Catalog::seeded(&row.models, ModelSource::Custom, &row.format);
    for (model, caps) in &a.caps {
        let Some(entry) = catalog.models.get_mut(model.trim()) else { continue };
        if !caps.is_empty() {
            entry.apply_patch(caps);
        }
    }
    row.catalog = catalog;
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::AccountUpdated,
        ctx::row_ref(&row),
        json!({ "api": { "preset": a.preset, "wire": wire, "label": row.api.as_ref().map(|p| p.label.clone()) } }),
    );
    seed_efforts(ctx, &row.name, None, true)?;
    Ok(output)
}

/// What an account's catalog says of a model it serves, under the id it
/// serves it by.
fn served_entry<'a>(row: &'a Account, name: &str) -> Option<&'a CatalogModel> {
    let there = row.models.get(name)?.trim();
    let id = if there.is_empty() { name } else { there };
    row.catalog.models.get(name).filter(|entry| entry.id == id)
}

/// Every account but `account`, by name, so what is taken from the first of
/// them is the same at every run: whose word on a model they serve too
/// counts beside its own ([`with_a_say`]).
fn other_accounts(ctx: &Ctx, account: &str) -> R<Vec<Account>> {
    let mut others: Vec<Account> = ctx.list::<Account>("1", &[])?.into_iter().filter(|other| other.name != account).collect();
    others.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(others)
}

/// Those of the `others` whose word on `model` counts: the ones serving it
/// that are not switched off.
fn with_a_say<'a>(others: &'a [Account], model: &Model) -> Vec<&'a Account> {
    others.iter().filter(|other| other.state != AccountState::Off && model.accounts.contains(&other.name)).collect()
}

/// Whether nothing `row` says of a model counts: it is switched off, and
/// another account that is on (`theirs`, [`with_a_say`]) serves the model.
fn unheard(row: &Account, theirs: &[&Account]) -> bool {
    row.state == AccountState::Off && !theirs.is_empty()
}

/// The id `row` serves the model `name` by: its name, where it gives none.
fn id_there<'a>(row: &'a Account, name: &'a str) -> &'a str {
    row.models.get(name).map(|there| there.trim()).filter(|id| !id.is_empty()).unwrap_or(name)
}

/// Efforts, or speeds, for a model's row, and whose word they are.
struct Word {
    levels: Vec<String>,
    by: ModelLevelsBy,
}

/// Whether `model` has efforts a member named: nothing but a member changes
/// them. A member's row that names none may still be filled in.
fn members_own(model: &Model) -> bool {
    model.efforts_by == Some(ModelLevelsBy::Member) && !model.efforts.is_empty()
}

/// Whose word a row's levels are (`by`, its own `efforts_by` or `speeds_by`),
/// where that is a source's and not a member's: such levels are worked out
/// again as what has a say in the model changes. None where a member's, or
/// not known (a row from before it was kept): those are changed only where
/// they are just what the source that changed offered. A row of pill-router's
/// own from before is known all the same: a member's change ends that.
fn source_of(model: &Model, by: Option<ModelLevelsBy>) -> Option<ModelLevelsBy> {
    by.or(model.from_pill_router.then_some(ModelLevelsBy::PillRouter)).filter(|by| *by != ModelLevelsBy::Member)
}

/// Puts `efforts` and `speeds`, where given, on `model`'s row, with whose
/// word they are; what changed is said, with `why` (asked whether the efforts
/// did). Whether the row was written.
fn put_levels(ctx: &mut Ctx, model: &mut Model, efforts: Option<Word>, speeds: Option<Word>, why: impl FnOnce(bool) -> String) -> R<bool> {
    let mut said = serde_json::Map::new();
    let mut written = false;
    if let Some(Word { levels, by }) = efforts {
        written |= model.efforts_by != Some(by);
        model.efforts_by = Some(by);
        if model.efforts != levels {
            said.insert("efforts".into(), json!(levels));
            model.efforts = levels;
        }
    }
    if let Some(Word { levels, by }) = speeds {
        written |= model.speeds_by != Some(by);
        model.speeds_by = Some(by);
        if model.speeds != levels {
            said.insert("speeds".into(), json!(levels));
            model.speeds = levels;
        }
    }
    if !written && said.is_empty() {
        return Ok(false);
    }
    ctx.put(model)?;
    if !said.is_empty() {
        said.insert("why".into(), json!(why(said.contains_key("efforts"))));
        ctx.emit(EventKind::ModelUpdated, ctx::row_ref(model), serde_json::Value::Object(said));
    }
    Ok(true)
}

/// What the accounts serving a model say its efforts are.
struct EffortsSaid {
    efforts: Vec<String>,
    /// The account whose word it is. None: no account said, and `efforts`
    /// are the family's (empty where that is not known either).
    by: Option<String>,
}

impl EffortsSaid {
    fn word(self) -> Word {
        Word { levels: self.efforts, by: if self.by.is_some() { ModelLevelsBy::Account } else { ModelLevelsBy::Family } }
    }
}

/// Whether `entry` names efforts of its own.
fn lists_efforts(entry: &CatalogModel) -> bool {
    !entry.no_efforts && !entry.efforts.is_empty()
}

/// Whether the efforts `model` has are another account's of `theirs`, so what
/// one more says never takes their place: one of them lists just those or,
/// where nothing any account `said` stands against it, has them by family.
fn efforts_held(theirs: &[&Account], model: &Model, said: &EffortsSaid) -> bool {
    !model.efforts.is_empty()
        && theirs.iter().any(|other| match said.by {
            Some(_) => served_entry(other, &model.name).is_some_and(|entry| lists_efforts(entry) && entry.efforts == model.efforts),
            None => efforts_there(other, &model.name) == model.efforts,
        })
}

/// Whether the speeds `model` has are what one of `theirs` offers.
fn speeds_held(theirs: &[&Account], model: &Model) -> bool {
    !model.speeds.is_empty() && theirs.iter().any(|other| speeds_there(other, &model.name) == model.speeds)
}

/// The efforts of `model` as `account` serves it, by its `entry` there and
/// its `id`. A model's row is shared by every account serving it, so what
/// `account` leaves unsaid never stands over what one of `theirs` (the
/// other accounts [`with_a_say`]) said:
/// the levels `account` lists, else those another lists (the ones the row
/// has already, where one lists them), else none where any said it takes
/// none, else its family's ([`pill_proto::catalog::family_efforts`]).
fn efforts_said(theirs: &[&Account], model: &Model, account: &str, entry: Option<&CatalogModel>, id: &str) -> EffortsSaid {
    if let Some(entry) = entry.filter(|entry| lists_efforts(entry)) {
        return EffortsSaid { efforts: entry.efforts.clone(), by: Some(account.to_owned()) };
    }
    let theirs: Vec<(&str, &CatalogModel)> = theirs.iter().filter_map(|other| Some((other.name.as_str(), served_entry(other, &model.name)?))).collect();
    let listed = || theirs.iter().filter(|(_, entry)| lists_efforts(entry));
    if let Some((by, entry)) = listed().find(|(_, entry)| entry.efforts == model.efforts).or_else(|| listed().next()) {
        return EffortsSaid { efforts: entry.efforts.clone(), by: Some((*by).to_owned()) };
    }
    let none_by = entry.filter(|entry| entry.no_efforts).map(|_| account).or_else(|| theirs.iter().find(|(_, entry)| entry.no_efforts).map(|(by, _)| *by));
    match none_by {
        Some(by) => EffortsSaid { efforts: Vec::new(), by: Some(by.to_owned()) },
        None => EffortsSaid { efforts: entry.map_or_else(|| pill_proto::catalog::family_efforts(id), CatalogModel::offered_efforts), by: None },
    }
}

/// [`efforts_said`], by `here` where the account asked about has a say. Where
/// none of them said anything, what the row has already while another of
/// `theirs` offers just that, else the first family known: `here`'s, then
/// theirs in order, whichever of them has an id no family is known for.
fn efforts_of(theirs: &[&Account], model: &Model, account: &str, here: Option<&Account>) -> EffortsSaid {
    let name = model.name.as_str();
    let mut said = efforts_said(theirs, model, account, here.and_then(|here| served_entry(here, name)), here.map_or("", |here| id_there(here, name)));
    if said.by.is_none() {
        let offered: Vec<Vec<String>> = theirs.iter().map(|other| efforts_there(other, name)).collect();
        if !model.efforts.is_empty() && offered.contains(&model.efforts) {
            said.efforts = model.efforts.clone();
        } else if said.efforts.is_empty() {
            said.efforts = offered.into_iter().find(|efforts| !efforts.is_empty()).unwrap_or_default();
        }
    }
    said
}

/// The speeds of `model`, as [`efforts_of`]: what the row has while another
/// of `theirs` offers just that ([`speeds_held`]; none is nothing to keep),
/// else the first any of them offers. An account's word where one of them
/// names those, else its family's.
fn speeds_of(theirs: &[&Account], model: &Model, here: Option<&Account>) -> Word {
    let voices = || here.into_iter().chain(theirs.iter().copied());
    let levels = if speeds_held(theirs, model) {
        model.speeds.clone()
    } else {
        voices().map(|account| speeds_there(account, &model.name)).find(|speeds| !speeds.is_empty()).unwrap_or_default()
    };
    let named = !levels.is_empty() && voices().any(|account| served_entry(account, &model.name).is_some_and(|entry| entry.speeds == levels));
    Word { levels, by: if named { ModelLevelsBy::Account } else { ModelLevelsBy::Family } }
}

/// The efforts and speeds of each model an account serves that it did not
/// before (`before`, the account as it was; none, one just made), put on the
/// model's row: as the provider listed them where it did, else as another
/// account serving the model says, else its family's ([`efforts_of`],
/// [`speeds_of`]).
///
/// A member's own are kept ([`members_own`]). A source's ([`source_of`]) give
/// way, whatever is left of it, unless they are what another account serving
/// the model has it at ([`efforts_held`]). Where no account says any, a
/// harness's own list stands over a family, and so does pill-router's word on
/// a row of its own until the account's provider lists the model
/// ([`discovered_efforts`]). Where it is not known whose they are, only what
/// was left there by something that has no say in the model any more
/// ([`left_over`]) gives way. A row that has none is filled in with `fill`.
pub(crate) fn seed_efforts(ctx: &mut Ctx, provider: &str, before: Option<&Account>, fill: bool) -> R<()> {
    let row: Account = ctx.need(provider)?;
    let on = |row: &Account| row.state != AccountState::Off;
    let begun: Vec<&String> =
        row.models.keys().filter(|name| !before.is_some_and(|before| before.models.contains_key(*name) && (on(before) || !on(&row)))).collect();
    if begun.is_empty() {
        return Ok(());
    }
    let others = other_accounts(ctx, provider)?;
    let support = pill_router_support(ctx)?;
    for name in begun {
        let Some(mut model) = ctx.get::<Model>(name)? else { continue };
        let theirs = with_a_say(&others, &model);
        if unheard(&row, &theirs) {
            continue;
        }
        let (stale_efforts, stale_speeds) = left_over(&model, &others, &theirs, &support);
        let said = efforts_of(&theirs, &model, provider, Some(&row));
        let speeds = speeds_of(&theirs, &model, Some(&row));
        // Whether the provider has listed it, though it named nothing.
        let listed = served_entry(&row, name).is_some_and(|entry| entry.source == ModelSource::Discovered);
        // Served by it before too: only switched on again.
        let again = before.is_some_and(|before| before.models.contains_key(name));
        // Whether what `source` left gives way to `word`, where no account
        // says that itself (`silent`); `stale`, where it is left over
        // ([`left_over`]).
        let gives_way = |source: ModelLevelsBy, word: &[String], silent: bool, stale: bool| {
            !silent
                || match source {
                    ModelLevelsBy::Harness => false,
                    ModelLevelsBy::PillRouter => !model.from_pill_router || (listed && !word.is_empty()),
                    // Nothing known at all: what an account left on the row
                    // stays while another serves the model still, and so does
                    // what this one did before it was switched off.
                    _ => !word.is_empty() || (theirs.is_empty() && (!again || stale)),
                }
        };
        let efforts_take = !members_own(&model)
            && match source_of(&model, model.efforts_by) {
                Some(source) => gives_way(source, &said.efforts, said.by.is_none(), stale_efforts) && !efforts_held(&theirs, &model, &said),
                None if model.efforts.is_empty() => said.by.is_some() && said.efforts.is_empty() || (fill && !said.efforts.is_empty()),
                None => stale_efforts,
            };
        let speeds_take = match source_of(&model, model.speeds_by) {
            // pill-router's never stand for an account that names none.
            Some(source) => ((listed && source == ModelLevelsBy::PillRouter) || gives_way(source, &speeds.levels, speeds.by == ModelLevelsBy::Family, stale_speeds)) && !speeds_held(&theirs, &model),
            None if model.speeds.is_empty() => fill && !speeds.levels.is_empty(),
            None => stale_speeds,
        };
        let listed_speeds = served_entry(&row, name).is_some_and(|entry| !entry.speeds.is_empty());
        let by = said.by.clone();
        let why = |efforts_changed: bool| match by {
            Some(by) if efforts_changed => format!("as {by} lists it"),
            None if efforts_changed => format!("its family's, as {provider} serves it"),
            _ if listed_speeds => format!("as {provider} lists it"),
            _ => format!("its family's, as {provider} serves it"),
        };
        let (efforts, speeds) = (efforts_take.then(|| said.word()), speeds_take.then_some(speeds));
        put_levels(ctx, &mut model, efforts, speeds, why)?;
    }
    Ok(())
}

/// What an account offers of a model, served there or only in its catalog.
struct Offer {
    id: String,
    efforts: Vec<String>,
    speeds: Vec<String>,
}

fn offer_of(account: &Account, name: &str) -> Option<Offer> {
    match account.catalog.models.get(name) {
        Some(entry) => Some(Offer { id: entry.id.clone(), efforts: entry.offered_efforts(), speeds: offered_speeds(account, entry) }),
        None if account.models.contains_key(name) => Some(Offer { id: id_there(account, name).to_owned(), efforts: efforts_there(account, name), speeds: speeds_there(account, name) }),
        None => None,
    }
}

/// Whether the efforts, and the speeds, `model` has as an account starts to
/// serve it, whose word is not known ([`source_of`]), were left there: just
/// what one of the `others` with no say in it offers (off there, or the
/// account switched off), or pill-router's word given it when its last
/// account let it go ([`let_go_of_models`]), and nothing any of `theirs`, who
/// do have a say, offers. Asked only then, never at a listing of a model
/// served already, so a member's own from before that was kept, that happen to
/// be the same, are never changed by one.
fn left_over(model: &Model, others: &[Account], theirs: &[&Account], (pr, on_pr, routing): &(Option<PillRouter>, Vec<String>, Routing)) -> (bool, bool) {
    let name = model.name.as_str();
    let mut stale: Vec<Levels> =
        others.iter().filter(|other| !theirs.iter().any(|on| on.name == other.name)).filter_map(|other| offer_of(other, name)).map(|offer| (offer.efforts, offer.speeds)).collect();
    if pill_router_supports_model(model, pr.as_ref(), on_pr, routing) {
        stale.extend(routed_word(pr.as_ref(), name).map(|word| (word.efforts, word.speeds)));
    }
    (
        !model.efforts.is_empty() && stale.iter().any(|(efforts, _)| *efforts == model.efforts) && !theirs.iter().any(|on| efforts_there(on, name) == model.efforts),
        !model.speeds.is_empty() && stale.iter().any(|(_, speeds)| *speeds == model.speeds) && !theirs.iter().any(|on| speeds_there(on, name) == model.speeds),
    )
}

pub(crate) fn add_account(ctx: &mut Ctx, a: &AccountAdd) -> R<Output> {
    add(ctx, a)
}

/// Changes an API provider. A new base URL, wire or key forgets how the
/// key fared before.
pub(crate) fn api_provider_update(ctx: &mut Ctx, a: &ApiProviderUpdate) -> R<Output> {
    let (row, mut api) = api_provider(ctx, &a.name)?;
    let mut update = AccountUpdate { account: row.name.clone(), plan: None, format: None, address: None, credential: None, models: None, billed_by_use: None };
    let mut changed = false;
    let mut retest = false;
    if a.base_url.is_some() || a.wire.is_some() {
        let base = a.base_url.as_deref().or(if api.preset == ApiPreset::Custom { Some(row.address.as_str()) } else { None });
        let (base, wire) = pill_proto::api::resolve(api.preset, base, a.wire.or(Some(api.wire))).or_else(invalid)?;
        if base != row.address || wire != api.wire {
            update.address = Some(base);
            update.format = Some(wire.format().to_owned());
            api.wire = wire;
            changed = true;
            retest = true;
        }
    }
    if let Some(label) = &a.label {
        let label = api_label(Some(label), api.preset, &row.name)?;
        if label != api.label {
            api.label = label;
            changed = true;
        }
    }
    if let Some(harnesses) = &a.harnesses {
        let harnesses = pill_proto::api::check_harnesses(harnesses).or_else(invalid)?;
        if harnesses != api.harnesses {
            api.harnesses = harnesses;
            changed = true;
        }
    }
    if let Some(models) = &a.models {
        let only = harness_only_models(ctx, &row)?;
        update.models = Some(api_models_beside(models, &|m| only.contains(m))?);
    }
    if let Some(credential) = a.credential.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        // The hub kept a new key under this name: tried again from now.
        update.credential = Some(credential.to_owned());
        retest = true;
        changed = true;
    }
    let touched = update.address.is_some() || update.models.is_some() || update.credential.is_some();
    if touched {
        match super::upkeep::apply_account_update(ctx, &update)? {
            Output::Skipped { .. } => {}
            _ => changed = true,
        }
    }
    if !changed {
        return skipped("it is that already");
    }
    let mut row: Account = ctx.need(&a.name)?;
    if retest {
        api.tested = None;
    }
    row.api = Some(api);
    ctx.put(&mut row)?;
    ctx.emit(EventKind::AccountUpdated, ctx::row_ref(&row), json!({ "api": row.api }));
    Ok(Output::Done)
}

pub(crate) fn api_provider_set_model(ctx: &mut Ctx, a: &ApiProviderSetModel) -> R<Output> {
    let (row, _) = api_provider(ctx, &a.name)?;
    let id = Some(a.id.trim().to_owned()).filter(|id| !id.is_empty());
    set_model(ctx, &row, a.model.trim(), id.or_else(|| Some(a.model.trim().to_owned())), Some(true), a.caps.as_ref(), None)
}

// ------------------------------------------------------ catalog of models

/// An account's catalog: its own, or, for one of old, its models as one
/// (a subscription's as found there, so the first look replaces them).
fn catalog_of(row: &Account) -> Catalog {
    if !row.catalog.models.is_empty() {
        return row.catalog.clone();
    }
    let source = if row.api.is_some() || row.kind == AccountKind::Key { ModelSource::Custom } else { pill_proto::catalog::provider_model_source(&row.provider) };
    let mut catalog = Catalog::seeded(&row.models, source, &row.format);
    catalog.discovery = row.catalog.discovery.clone();
    catalog
}

fn caps_checked(caps: &ModelCapsPatch) -> R<()> {
    if caps.context_window.is_some_and(|w| w > pill_proto::catalog::CONTEXT_WINDOW_MOST) {
        return invalid(format!("a context window is at most {} tokens", pill_proto::catalog::CONTEXT_WINDOW_MOST));
    }
    if caps.max_output_tokens.is_some_and(|w| w > pill_proto::catalog::CONTEXT_WINDOW_MOST) {
        return invalid(format!("a model's output is at most {} tokens", pill_proto::catalog::CONTEXT_WINDOW_MOST));
    }
    if let (Some(window), Some(most)) = (caps.context_window.filter(|w| *w > 0), caps.max_output_tokens.filter(|m| *m > 0)) {
        if most > window {
            return invalid(format!("a model's output ({most} tokens) is at most its context window ({window} tokens)"));
        }
    }
    Ok(())
}

/// Writes an account's catalog, and what of it is on as its `models`.
///
/// `models` is what is on for every harness (the catalog's own switch),
/// with each model a harness routed to it turned on for itself alone
/// ([`harness_wanted_models`]): a listing found again, or a member's change
/// of the catalog, keeps each harness's choice. A model it turns on has its
/// efforts and speeds at once ([`seed_efforts`]).
fn put_catalog(ctx: &mut Ctx, account: &str, catalog: Catalog, said: serde_json::Value) -> R<Output> {
    let before: Account = ctx.need(account)?;
    let out = change_catalog(ctx, account, catalog, said)?;
    seed_efforts(ctx, account, Some(&before), true)?;
    Ok(out)
}

/// [`put_catalog`], the rows of the models it turns on left to the caller.
fn change_catalog(ctx: &mut Ctx, account: &str, catalog: Catalog, said: serde_json::Value) -> R<Output> {
    let mut row: Account = ctx.need(account)?;
    // What the catalog has on is the provider's own to keep within what it
    // may serve; what a harness turned on for itself never counts here, so
    // no harness's choice ever wedges the member's or the hub's change
    // (`harness.set_models` keeps those within it as they are made).
    let mut enabled = catalog.enabled();
    if row.api.is_some() && enabled.len() > pill_proto::api::API_MODELS_MOST {
        return invalid(format!("a provider serves at most {} models", pill_proto::api::API_MODELS_MOST));
    }
    enabled.extend(harness_wanted_models(ctx, &row, &catalog)?);
    let models_change = enabled != row.models;
    if !models_change && catalog == row.catalog {
        return skipped("it is that already");
    }
    let before = row.clone();
    // The catalog as given, and `models` what of it is on. The catalog is
    // not made to follow `models` here: a model named by hand and turned
    // off stays in it, with what it can do, until it is removed.
    row.catalog = catalog;
    super::upkeep::sync_account_models(ctx, &mut row, &enabled)?;
    ctx.emit(EventKind::AccountUpdated, ctx::row_ref(&row), json!({ "catalog": said }));
    let_go_of_models(ctx, &before)?;
    Ok(Output::Done)
}

/// One model of an account set: on or off, its id, what it can do. One
/// the catalog does not have is added by hand.
fn set_model(ctx: &mut Ctx, row: &Account, model: &str, id: Option<String>, enabled: Option<bool>, caps: Option<&ModelCapsPatch>, display_name: Option<&str>) -> R<Output> {
    named(model, "a model's name")?;
    let id = match id.as_deref().map(str::trim).filter(|id| !id.is_empty()) {
        Some(id) => Some(pill_proto::api::check_model_id(id).or_else(invalid)?),
        None => None,
    };
    if let Some(caps) = caps {
        caps_checked(caps)?;
    }
    let display = match display_name.map(str::trim) {
        Some(d) if d.chars().count() > pill_proto::catalog::DISPLAY_NAME_MOST || d.chars().any(char::is_control) => {
            return invalid(format!("a model's display name is at most {} characters, on one line", pill_proto::catalog::DISPLAY_NAME_MOST))
        }
        Some("") => Some(None),
        Some(d) => Some(Some(d.to_owned())),
        None => None,
    };
    let mut catalog = catalog_of(row);
    // What its provider lists never counts: only the models named by hand.
    let full = catalog.custom_count() >= pill_proto::catalog::CATALOG_MOST;
    let too_many = || invalid(format!("an account has at most {} custom models", pill_proto::catalog::CATALOG_MOST));
    match catalog.models.get_mut(model) {
        Some(entry) => {
            if entry.learned_hidden && full {
                return too_many();
            }
            // A member's change makes one kept only for its provider's
            // refusal of a hidden model theirs: kept on a sign-in again.
            entry.learned_hidden = false;
            if let Some(id) = id {
                entry.rename_id(id);
            }
            if let Some(on) = enabled {
                entry.enabled = on;
                // A member's word over the provider's refusal: on again, it
                // is tried again; off, it is off for the member's choice.
                entry.refused = None;
                entry.refused_off = false;
            }
            if let Some(caps) = caps.filter(|c| !c.is_empty()) {
                entry.apply_patch(caps);
            }
            if let Some(display) = display {
                entry.display_name = display;
            }
        }
        None => {
            no_hand_added(row, [model])?;
            if full {
                return too_many();
            }
            let id = match id {
                Some(id) => id,
                None => pill_proto::api::check_model_id(model).or_else(invalid)?,
            };
            let (caps_of_id, tier) = pill_proto::catalog::default_caps(&row.format, &id);
            let mut entry = CatalogModel {
                id,
                source: ModelSource::Custom,
                enabled: enabled.unwrap_or(true),
                display_name: display.flatten(),
                caps: caps_of_id,
                tier,
                caps_set: false,
                small_by_provider: false,
                reasoning_known: false,
                vision_known: false,
                pdf_known: false,
                audio_known: false,
                video_known: false,
                tools_known: false,
                refused: None,
                learned_hidden: false,
                efforts: Vec::new(),
                no_efforts: false,
                refused_off: false,
                speeds: Vec::new(),
            };
            if let Some(caps) = caps.filter(|c| !c.is_empty()) {
                entry.apply_patch(caps);
            }
            catalog.models.insert(model.to_owned(), entry);
        }
    }
    let said = json!({ "model": model, "entry": catalog.models.get(model) });
    put_catalog(ctx, &row.name, catalog, said)
}

/// The rows of the models an account no longer has as it did (`before`, the
/// account as it was) let go of what it offered there, listed or its
/// family's ([`offer_of`]). A member's own are kept ([`members_own`]). Where
/// it is not known whose a row's are ([`source_of`]), only just what this
/// account offered goes, and any other efforts or speeds are kept.
///
/// While accounts serve the model, that is one this account has under
/// another id now, or no longer serves (turned off, refused, no longer
/// listed, or the account itself switched off or removed): the row takes
/// what those with a say offer ([`efforts_of`]), this one by the new id
/// among them; where each is switched off, what they offer all the same.
/// Where none of them says any, a harness's own list stands, and so does
/// pill-router's word; what an account named once stays unless this one still
/// offered just that, or a family is known.
///
/// One no account serves is left as it was when it is only turned off, or
/// its account only switched off: a harness on its own sign-in may run it
/// still. Where it has none then, it takes what pill-router has it at, while
/// pill-router carries it ([`pill_router_word`]). From then it follows
/// pill-router as its word changes ([`pill_router_words_moved`]), and where
/// pill-router does not carry it, what the account lists for it, off as it
/// is. A row pill-router made has pill-router's word at once: it is
/// pill-router's own again.
///
/// Under another id, or no longer the account's at all, nothing would know
/// the row's by it: it has pill-router's word where pill-router carries it,
/// else what another account that has it off offers just so
/// ([`still_offered`]), else none, so it takes the next word on it, an
/// account's as it is turned on, a harness's own next list or pill-router's.
/// One gone from its account that pill-router will supply once a harness is
/// on it ([`pill_router_supports_model`]) is never left with none. A row that
/// is pill-router's or up for a harness that lists it is not touched by a
/// change where the account did not serve it.
pub(crate) fn let_go_of_models(ctx: &mut Ctx, before: &Account) -> R<()> {
    let account = before.name.as_str();
    let now = ctx.get::<Account>(account)?;
    let on = |row: &Account| row.state != AccountState::Off;
    let has = |row: Option<&Account>, name: &str| row.is_some_and(|row| row.models.contains_key(name));
    struct Moved {
        name: String,
        was: Offer,
        is: Option<Offer>,
        /// Under another id, or not there at all.
        unknown: bool,
        /// No longer served here, or by an account switched off.
        left: bool,
    }
    let names: std::collections::BTreeSet<&String> = before.catalog.models.keys().chain(before.models.keys()).collect();
    let mut moved: Vec<Moved> = Vec::new();
    for name in names {
        let Some(was) = offer_of(before, name) else { continue };
        let is = now.as_ref().and_then(|now| offer_of(now, name));
        let unknown = is.as_ref().is_none_or(|is| is.id != was.id);
        let left = has(Some(before), name) && (!has(now.as_ref(), name) || (on(before) && !now.as_ref().is_some_and(on)));
        let relisted = !has(now.as_ref(), name) && is.as_ref().is_some_and(|is| is.efforts != was.efforts || is.speeds != was.speeds);
        if unknown || left || relisted {
            moved.push(Moved { name: name.clone(), was, is, unknown, left });
        }
    }
    if moved.is_empty() {
        return Ok(());
    }
    let others = other_accounts(ctx, account)?;
    let (pr, on_pr, routing) = pill_router_support(ctx)?;
    for Moved { name, was, is, unknown, left } in moved {
        let Some(mut model) = ctx.get::<Model>(&name)? else { continue };
        let own = now.as_ref().filter(|now| now.models.contains_key(&name));
        let mut theirs = with_a_say(&others, &model);
        let here = own.filter(|own| !unheard(own, &theirs));
        if theirs.is_empty() && own.is_none() {
            theirs = others.iter().filter(|other| model.accounts.contains(&other.name)).collect();
        }
        let renamed = is.as_ref().filter(|_| unknown).map(|is| is.id.clone());
        let (efforts_source, speeds_source) = (source_of(&model, model.efforts_by), source_of(&model, model.speeds_by));
        // Whether the row has what this account offered there.
        let its_efforts = model.efforts == was.efforts;
        let its_speeds = !model.speeds.is_empty() && model.speeds == was.speeds;
        let served = has(Some(before), &name);
        let (efforts, speeds) = if !theirs.is_empty() || here.is_some() {
            // Switched off with no other to serve it: as it was.
            if !unknown && (!left || theirs.is_empty()) {
                continue;
            }
            let said = efforts_of(&theirs, &model, account, here);
            let speeds = speeds_of(&theirs, &model, here);
            // Whether what `source` left gives way to `word`, where no account
            // left says any itself (`silent`). The row does not say which
            // account named its levels, so none known never takes their place
            // but where they are just what this one offered.
            let gives_way = |source: Option<ModelLevelsBy>, its: bool, word: &[String], silent: bool| match source {
                None => its,
                Some(ModelLevelsBy::Harness | ModelLevelsBy::PillRouter) if silent => false,
                Some(_) => its || (served && (!silent || !word.is_empty())),
            };
            let efforts_go = gives_way(efforts_source, its_efforts, &said.efforts, said.by.is_none()) && (efforts_source.is_none() || !efforts_held(&theirs, &model, &said));
            let speeds_go = gives_way(speeds_source, its_speeds, &speeds.levels, speeds.by == ModelLevelsBy::Family) && (speeds_source.is_none() || !speeds_held(&theirs, &model));
            (efforts_go.then(|| said.word()), speeds_go.then_some(speeds))
        } else {
            let word = pill_router_word(&model, pr.as_ref(), &on_pr, &routing);
            let routers_own = model.from_pill_router && word.is_some();
            if !served && routers_own {
                continue;
            }
            // Each for itself: never a harness's own, nor any on a row of its
            // own that this account never served.
            let shut = |by: Option<ModelLevelsBy>| held_for_a_harness(&model, by) && (!served || by == Some(ModelLevelsBy::Harness));
            let shut = (shut(model.efforts_by), shut(model.speeds_by));
            let (efforts, speeds) = match is.filter(|_| !unknown) {
                Some(is) => {
                    let names = word.as_ref().map(|word| (word.names_efforts, !word.speeds.is_empty())).unwrap_or_default();
                    let (word_efforts, word_speeds) = word.map(RoutedWord::levels).unzip();
                    (
                        still_there(&model.efforts, efforts_source, is.efforts, word_efforts.map(|word| (word, names.0)), its_efforts, left && !routers_own),
                        still_there(&model.speeds, speeds_source, is.speeds, word_speeds.map(|word| (word, names.1)), its_speeds, left && !routers_own),
                    )
                }
                None => {
                    // Gone from its account before a harness is put on
                    // pill-router, which keeps the row for one that will be:
                    // what pill-router has it at, or as it was before its
                    // first look.
                    let will = renamed.is_none() && pill_router_supports_model(&model, pr.as_ref(), &on_pr, &routing);
                    let (efforts, speeds) = match word.or_else(|| if will { routed_word(pr.as_ref(), &name) } else { None }) {
                        Some(word) => word.levels(),
                        None if will => continue,
                        None => {
                            let (efforts, speeds) = still_offered(&others, &model);
                            (Word { levels: efforts, by: ModelLevelsBy::Account }, Word { levels: speeds, by: ModelLevelsBy::Account })
                        }
                    };
                    // A harness's own list is no account's to take away, nor
                    // what another offers still by one that never served it.
                    let goes = |source: Option<ModelLevelsBy>, its: bool, to: &Word| match source {
                        Some(ModelLevelsBy::Harness) => to.by == ModelLevelsBy::PillRouter,
                        Some(_) => served || its || to.by == ModelLevelsBy::Account,
                        None => its,
                    };
                    // No speeds are never a member's word: pill-router's fill
                    // them in.
                    let fills = |to: &Word| model.speeds.is_empty() && speeds_source.is_none() && to.by == ModelLevelsBy::PillRouter && !to.levels.is_empty() && !held_for_a_harness(&model, model.speeds_by);
                    (Some(efforts).filter(|to| goes(efforts_source, its_efforts, to)), Some(speeds).filter(|to| fills(to) || goes(speeds_source, its_speeds, to)))
                }
            };
            (efforts.filter(|_| !shut.0), speeds.filter(|_| !shut.1))
        };
        // A member's stay, and one naming none is never pill-router's to fill.
        let members = model.efforts_by == Some(ModelLevelsBy::Member);
        let efforts = efforts.filter(|to| !members || (model.efforts.is_empty() && to.by != ModelLevelsBy::PillRouter));
        let why = |_: bool| match renamed {
            Some(id) => format!("{account} has it as {id} now"),
            None if left || unknown => format!("{account} no longer serves it"),
            None => format!("as {account} lists it"),
        };
        put_levels(ctx, &mut model, efforts, speeds, why)?;
    }
    Ok(())
}

/// Whether `model`'s efforts, or its speeds (`by`, whose word those are), are
/// held for a harness that lists it on a node's machine and has it up: both
/// on the harness's own row, on any other only what its list filled in. They
/// are the harness's until its next list, whatever pill-router or an account
/// that never served it does.
fn held_for_a_harness(model: &Model, by: Option<ModelLevelsBy>) -> bool {
    let filled_in = by == Some(ModelLevelsBy::Harness) && !model.listed_by.is_empty();
    model.state != ModelState::Off && (model.from_harness.is_some() || filled_in)
}

/// What the row of a model its account still has, off there, and no account
/// serves, takes as the account changed ([`let_go_of_models`]): `has`, by
/// `source` ([`source_of`]), against what the account has it at now (`is`)
/// and pill-router's `word`, where that carries it, with whether it names
/// those levels itself. `its`: the row has what the account offered before;
/// `left`: the account only now serves it no more, and the row is not
/// pill-router's own. None: as it was, and so is always a harness's own list,
/// though pill-router has it at just the same.
fn still_there(has: &[String], source: Option<ModelLevelsBy>, is: Vec<String>, word: Option<(Word, bool)>, its: bool, left: bool) -> Option<Word> {
    if source == Some(ModelLevelsBy::Harness) {
        return None;
    }
    let known = source.is_some();
    match word {
        // pill-router's already, or just the same: it follows it from here.
        Some((word, _)) if source == Some(ModelLevelsBy::PillRouter) || (word.levels == has && (known || !has.is_empty())) => Some(word),
        // Only turned off: as it was, unless it has none, or what the account
        // named once and no longer does.
        Some((word, names)) if left => (has.is_empty() || (names && !its && known)).then_some(word),
        Some((word, true)) if known => Some(word),
        None if left => None,
        // What the account lists for it, off as it is.
        _ => its.then_some(Word { levels: is, by: ModelLevelsBy::Account }),
    }
}

/// A turn of `harness` on `model` failed with `reason`: where that is the
/// provider refusing the model to the account the harness runs on, for good
/// ([`pill_proto::catalog::refused_by_account`]: a Codex model a ChatGPT
/// plan does not serve), the model is turned off on that account, said to
/// be off for [`pill_proto::catalog::refusal_words`] (a sign-in's plan or an
/// API provider; never the failure's own text, which may hold what an agent
/// wrote). Then no harness on it is
/// given it again, and the picker no longer offers it there
/// ([`super::setup::could_run`]), until a member turns it on or the account
/// is signed in again ([`sign_in_result`]).
///
/// Only an account such a refusal can come from learns it: a Codex sign-in
/// ([`pill_proto::api::sign_in_scopes_models`]) or an API provider (a key,
/// or a router in front of ChatGPT accounts), never another provider's
/// sign-in. A refusal of another model than the turn's, a harness on
/// pill-router (whose accounts are not the hub's), and an account that does
/// not serve the model change nothing. A model the account's plan hides
/// from its pickers ([`pill_proto::catalog::Discovery::hidden`], by its name
/// or the harness's name for it), which `models` does not hold, is served
/// all the same: refused, it is kept off in the catalog too
/// ([`pill_proto::catalog::Catalog::refuse_hidden`]). Only a slug the
/// hub's own listing hid is taken so, never one a turn names alone.
///
/// Best-effort: what the turn's end says stands whatever this does, so a
/// change the record refuses ([`put_catalog`]'s checks) is let go, with
/// whatever it wrote before ([`best_effort`]'s savepoint). A store that
/// fails still fails the command.
pub(crate) fn learn_refused_model(ctx: &mut Ctx, harness: Option<&str>, model: Option<&str>, reason: &str) -> R<()> {
    best_effort(ctx, |ctx| learn_refused(ctx, harness, model, reason))
}

fn learn_refused(ctx: &mut Ctx, harness: Option<&str>, model: Option<&str>, reason: &str) -> R<()> {
    let (Some(harness), Some(model)) = (harness.map(str::trim).filter(|h| !h.is_empty()), model.map(str::trim).filter(|m| !m.is_empty())) else {
        return Ok(());
    };
    let routing = ctx.get::<Workspace>(WORKSPACE_KEY)?.map(|w| w.routing).unwrap_or_default();
    let accounts: Vec<Account> = ctx.list::<Account>("1", &[])?.into_iter().filter(|a| !a.serves.own_turns()).collect();
    let auth = pill_proto::api::harness_auth(harness, &routing, &accounts);
    let Some(name) = auth.account().or(auth.api()) else { return Ok(()) };
    let Some(row) = accounts.iter().find(|a| a.name == name) else { return Ok(()) };
    if row.kind == AccountKind::SignIn && !pill_proto::api::sign_in_scopes_models(row) {
        return Ok(());
    }
    let (id, hidden) = match row.models.get(model) {
        Some(there) => {
            let id = if there.trim().is_empty() { model.to_owned() } else { there.trim().to_owned() };
            if !pill_proto::catalog::refused_by_account(reason, &[model, &id]) {
                return Ok(());
            }
            (id, false)
        }
        None => {
            let Some(slug) = hidden_slug(ctx, row, harness, model, reason)? else { return Ok(()) };
            (slug, true)
        }
    };
    let words = pill_proto::catalog::refusal_words(row.kind == AccountKind::SignIn);
    let mut catalog = catalog_of(row);
    // One the catalog has off that the account serves anyway is there for a
    // harness alone (`harness.set_model`): refused, it is served no more.
    let refused = if hidden { catalog.refuse_hidden(model, &id, words, &row.format) } else { catalog.refuse(model, words) || catalog.refuse_served_off(model, words) };
    if !refused {
        return Ok(());
    }
    put_catalog(ctx, &row.name, catalog, json!({ "model": model, "refused": words }))?;
    Ok(())
}

/// The name the plan of `row` hides `model` under from its pickers
/// ([`pill_proto::catalog::Discovery::hidden`]) that `reason` refuses: its
/// own, or a name a member gave it for `harness`. Of those the plan hides,
/// the one the refusal quotes; where it quotes the model's own name, or
/// none (a refusal by code), the first. None where the plan hides none, or
/// `reason` refuses none of them.
fn hidden_slug(ctx: &Ctx, row: &Account, harness: &str, model: &str, reason: &str) -> R<Option<String>> {
    let hidden: &[String] = row.catalog.discovery.as_ref().map(|d| d.hidden.as_slice()).unwrap_or_default();
    if hidden.is_empty() {
        return Ok(None);
    }
    let id = pill_proto::api::harness_id(harness);
    let named: Vec<String> = ctx
        .get::<Model>(model)?
        .map(|m| m.names.harnesses.into_iter().filter(|n| pill_proto::api::harness_id(&n.harness) == id).map(|n| n.name.trim().to_owned()).filter(|n| !n.is_empty()).collect())
        .unwrap_or_default();
    let mut candidates: Vec<String> = Vec::new();
    for n in std::iter::once(model.to_owned()).chain(named) {
        if hidden.contains(&n) && !candidates.contains(&n) {
            candidates.push(n);
        }
    }
    let refused = |names: &[&str]| pill_proto::catalog::refused_by_account(reason, names);
    if let Some(quoted) = candidates.iter().find(|n| refused(&[n.as_str()])) {
        return Ok(Some(quoted.clone()));
    }
    Ok(candidates.into_iter().find(|n| refused(&[model, n.as_str()])))
}

/// A change made beside a command's own, that the command does not hang on:
/// `change` runs under a savepoint, so what it wrote is kept only when it
/// works. One the record refuses is let go, whatever it wrote before it was
/// refused undone with the events it told; one the store fails is undone
/// the same and still fails the command.
fn best_effort(ctx: &mut Ctx, change: impl FnOnce(&mut Ctx) -> R<()>) -> R<()> {
    ctx.conn.execute_batch("SAVEPOINT best_effort")?;
    let (events, seq, room) = (ctx.events.len(), ctx.next_seq, ctx.room);
    let moved: Vec<String> = ctx.behind_moves.keys().cloned().collect();
    match change(ctx) {
        Ok(()) => {
            ctx.conn.execute_batch("RELEASE best_effort")?;
            Ok(())
        }
        Err(stop) => {
            // A store that failed may have rolled back past the savepoint by
            // itself: undoing it may fail too, and never hides why the
            // change failed. A change only refused is undone for sure.
            let undone = ctx.conn.execute_batch("ROLLBACK TO best_effort; RELEASE best_effort");
            if matches!(stop, ctx::Stop::No(_)) {
                undone?;
            }
            ctx.events.truncate(events);
            ctx.next_seq = seq;
            ctx.room = room;
            ctx.behind_moves.retain(|key, _| moved.contains(key));
            match stop {
                ctx::Stop::No(_) => Ok(()),
                other => Err(other),
            }
        }
    }
}

pub(crate) fn account_set_model(ctx: &mut Ctx, a: &AccountSetModel) -> R<Output> {
    let row: Account = ctx.need(&a.account)?;
    set_model(ctx, &row, a.model.trim(), a.id.clone(), a.enabled, a.caps.as_ref(), a.display_name.as_deref())
}

pub(crate) fn account_remove_model(ctx: &mut Ctx, a: &AccountRemoveModel) -> R<Output> {
    let row: Account = ctx.need(&a.account)?;
    let model = a.model.trim();
    let mut catalog = catalog_of(&row);
    match catalog.models.get(model) {
        None => return skipped("it has no such model"),
        // A provider's offer can be taken away (it comes back, off, when
        // it is listed again); a subscription's model only turned off.
        Some(entry) if entry.source == ModelSource::Discovered && row.api.is_none() => {
            return invalid(format!("`{model}` is listed by its provider: turn it off instead (account.set_model with enabled: false)"));
        }
        Some(_) => {}
    }
    catalog.models.remove(model);
    put_catalog(ctx, &row.name, catalog, json!({ "removed": model }))
}

/// Whether an account's models can be asked for: a subscription the hub
/// signs in to, or an API provider, with a credential.
pub(crate) fn account_discover_models(ctx: &mut Ctx, a: &OnAccount) -> R<Output> {
    let row: Account = ctx.need(&a.account)?;
    not_leased(&row)?;
    let lists = row.api.is_some() || (row.kind == AccountKind::SignIn && pill_proto::catalog::provider_model_source(&row.provider) == ModelSource::Discovered);
    if !lists {
        return invalid(format!("`{}`'s provider does not list its models: add them by hand (account.set_model)", row.name));
    }
    if row.serves.own_turns() {
        return invalid("the harness on its node holds this sign-in: the hub cannot ask for its models");
    }
    if row.credential.trim().is_empty() {
        return invalid(if row.kind == AccountKind::SignIn { "it is not signed in yet" } else { "it has no key yet: paste one in Settings" });
    }
    // The hub asks nothing of a sign-in it keeps up for no harness.
    if row.kind == AccountKind::SignIn && !sign_in_in_use(ctx, &row)? {
        return invalid(format!("no added harness runs on `{}`: put a harness back on it before refreshing its models", row.name));
    }
    Ok(Output::Done)
}

/// A harness's own sign-in on one machine started, called off or signed
/// out (`harness.sign_in`): the hub does it on the machine once the record
/// took it (`pill_proto::hub_finishes`). The record keeps nothing of the
/// account; it checks only that the harness is named and the machine is
/// one still paired, and that it is the workspace's owner's doing.
pub(crate) fn harness_sign_in(ctx: &mut Ctx, a: &HarnessSignInChange) -> R<Output> {
    ctx.owner("harness.sign_in", "signs a harness in on a machine")?;
    named(&a.harness, "the harness")?;
    paired_node(ctx, &a.node)?;
    Ok(Output::Done)
}

/// A harness's CLI on one machine updated or its update called off
/// (`harness.update`): the hub does it on the machine once the record took
/// it, for the workspace's owner alone (`pill_hub::sign_in_tools`).
pub(crate) fn harness_update(ctx: &mut Ctx, a: &HarnessUpdateChange) -> R<Output> {
    named(&a.harness, "the harness")?;
    paired_node(ctx, &a.node)?;
    Ok(Output::Done)
}

/// A machine still paired, as a harness's sign-in or update names it.
fn paired_node(ctx: &Ctx, node: &NodeId) -> R<()> {
    if ctx.get::<Node>(node.as_str())?.is_none_or(|row| row.revoked) {
        return invalid(format!("no machine is paired as {node}"));
    }
    Ok(())
}

/// A harness's models as a node listed them, made plain: each id checked
/// and trimmed, the first of a repeat kept, at most
/// [`pill_proto::catalog::CATALOG_MOST`]; efforts known ones alone, in
/// order; a window or an output ceiling from 1 to
/// [`pill_proto::catalog::CONTEXT_WINDOW_MOST`], an output ceiling above
/// its window dropped.
fn harness_models_plain(models: &[pill_proto::wire::DiscoveredHarnessModel]) -> Vec<pill_proto::wire::DiscoveredHarnessModel> {
    use pill_proto::catalog::{CATALOG_MOST, CONTEXT_WINDOW_MOST};
    let bounded = |n: Option<u64>| n.filter(|n| (1..=CONTEXT_WINDOW_MOST).contains(n));
    let mut out: Vec<pill_proto::wire::DiscoveredHarnessModel> = Vec::new();
    for m in models {
        if out.len() >= CATALOG_MOST {
            break;
        }
        let Ok(id) = pill_proto::api::check_model_id(&m.id) else { continue };
        if out.iter().any(|kept| kept.id == id) {
            continue;
        }
        let context_window = bounded(m.context_window);
        let max_output_tokens = bounded(m.max_output_tokens).filter(|most| context_window.is_none_or(|window| *most <= window));
        let default_effort = m.default_effort.as_deref().and_then(|e| pill_proto::api::known_efforts([e]).into_iter().next());
        out.push(pill_proto::wire::DiscoveredHarnessModel {
            id,
            efforts: pill_proto::api::known_efforts(m.efforts.iter().map(String::as_str)),
            speeds: pill_proto::api::known_speeds(m.speeds.iter().map(String::as_str)),
            is_default: m.is_default,
            default_effort,
            context_window,
            max_output_tokens,
        });
    }
    out
}

/// `hub.harness_models_discovered`: the models a harness signed in on a
/// node's own machine lists, kept as model rows. Only for a harness that
/// lists its models from a node's machine
/// ([`pill_proto::api::NODE_MODEL_DISCOVERY_HARNESSES`]: Muse Code, Codex
/// and Claude Code) and that the workspace has added.
///
/// A model new to the record is added up, marked as the harness's own
/// (`from_harness`), with no account: named for no harness where it is of
/// the harness's maker's family (Muse runs Muse's models by their own
/// ids), else for that harness alone. One of its own has its efforts and
/// limits follow the list, and comes back up from off. One it did not add
/// (a member's, an account's, pill-router's, or one from before) is never
/// taken over: its names, accounts and `from_harness` stay, and a bare one
/// (no account, not pill-router's, not turned off by a member) only has
/// what it lacks filled in (efforts, window, output ceiling), and comes up
/// from off where it fits the harness (a model a member added by hand with
/// no account, now listed): never one a member turned off, nor one named
/// for another harness alone. One of its own it no
/// longer lists, that no account serves, goes, unless the hub asks to keep
/// them (`keep_unlisted`: not every node is back since it started). An
/// output ceiling left above a smaller window goes. An empty list changes
/// nothing: the harness may only have failed to answer. Unless the hub says
/// that no node lists any now (`none_listed`): then its own go as any it no
/// longer lists does, and its list bounds nothing
/// ([`pill_proto::api::harness_native_models`]). One pill-router still
/// supplies ([`pill_router_supports_model`]) stays then, pill-router's own
/// from here (`from_pill_router`): it follows pill-router, and goes once
/// that does not route it ([`pill_router_model_rows`]). Its `names` are kept
/// on purpose, where a row pill-router makes starts with none: a turn still
/// running in the harness may go by them. Up or off as it was, never put
/// off: the harness is still added and may run it yet, and a turn waits on
/// a row that is off.
pub(crate) fn hub_harness_models_discovered(ctx: &mut Ctx, a: &HarnessModelsDiscovered) -> R<Output> {
    let harness = pill_proto::api::harness_id(&a.harness);
    if !pill_proto::api::discovers_models_on_nodes(&harness) {
        return skipped("only a harness that lists its models on a node's machine does so");
    }
    match ctx.get::<Harness>(&harness)? {
        Some(row) if row.state != HarnessStatus::Available => {}
        _ => return skipped("the workspace has not added that harness"),
    }
    let models = if a.none_listed { Vec::new() } else { harness_models_plain(&a.models) };
    if models.is_empty() && !a.none_listed {
        return skipped("it listed no models");
    }
    let own_family = pill_proto::catalog::vendor_of_harness(&harness);
    let mut changed = false;
    for m in &models {
        let Some(mut row) = ctx.get::<Model>(&m.id)? else {
            let names = if own_family.is_some() && pill_proto::catalog::model_family(&m.id) == own_family {
                ModelNames::default()
            } else {
                ModelNames { harnesses: vec![HarnessName { harness: harness.clone(), name: m.id.clone() }], providers: Vec::new() }
            };
            let mut row = Model {
                name: m.id.clone(),
                names,
                efforts: m.efforts.clone(),
                efforts_by: (!m.efforts.is_empty()).then_some(ModelLevelsBy::Harness),
                speeds: m.speeds.clone(),
                speeds_by: (!m.speeds.is_empty()).then_some(ModelLevelsBy::Harness),
                accounts: Vec::new(),
                state: ModelState::Up,
                input: None,
                from_pill_router: false,
                member_off: false,
                off_since: None,
                from_harness: Some(harness.clone()),
                listed_by: vec![harness.clone()],
                context_window: m.context_window,
                max_output_tokens: m.max_output_tokens,
                rev: Revision::ZERO,
                created_rev: Revision::ZERO,
            };
            ctx.put(&mut row)?;
            ctx.emit(EventKind::ModelAdded, ctx::row_ref(&row), json!({ "state": row.state, "from_harness": harness }));
            changed = true;
            continue;
        };
        let owned = row.from_harness.as_deref() == Some(harness.as_str()) && row.accounts.is_empty() && !row.from_pill_router;
        let bare = row.accounts.is_empty() && !row.from_pill_router && !row.member_off;
        // What the row has once the list is merged in: for its own, what the
        // list says where it says it; for a bare one, only what it lacks.
        let (mut efforts, mut window, mut most) = (row.efforts.clone(), row.context_window, row.max_output_tokens);
        // Its speeds by the same rule as its efforts.
        let mut speeds = row.speeds.clone();
        if owned {
            if !m.efforts.is_empty() {
                efforts = m.efforts.clone();
            }
            if !m.speeds.is_empty() {
                speeds = m.speeds.clone();
            }
            window = m.context_window.or(window);
            most = m.max_output_tokens.or(most);
        } else if bare {
            if efforts.is_empty() {
                efforts = m.efforts.clone();
            }
            if speeds.is_empty() {
                speeds = m.speeds.clone();
            }
            window = window.or(m.context_window);
            most = most.or(m.max_output_tokens);
        }
        // A ceiling kept from before that a new, smaller window leaves above
        // it goes: a list may say one without the other.
        if most.is_some_and(|most| window.is_some_and(|window| most > window)) {
            most = None;
        }
        let updated = (owned || bare) && (efforts != row.efforts || speeds != row.speeds || window != row.context_window || most != row.max_output_tokens);
        // What it took from the list is the harness's word, and so is what its
        // own row had already that the list says too.
        let mut told = false;
        for (says, had, now, by) in [(&m.efforts, &row.efforts, &efforts, &mut row.efforts_by), (&m.speeds, &row.speeds, &speeds, &mut row.speeds_by)] {
            if !says.is_empty() && says == now && (owned || (bare && had.is_empty())) && *by != Some(ModelLevelsBy::Harness) {
                *by = Some(ModelLevelsBy::Harness);
                told = true;
            }
        }
        if updated {
            (row.efforts, row.speeds, row.context_window, row.max_output_tokens) = (efforts, speeds, window, most);
        }
        let raised = (owned || (bare && row.fits_harness(&harness))) && !row.member_off && row.state == ModelState::Off;
        // Whoever made it, the harness lists it: one of its own models
        // ([`Model::listed_by`]).
        let newly_listed = !row.listed_by.iter().any(|h| pill_proto::api::harness_id(h) == harness);
        if newly_listed {
            row.listed_by.push(harness.clone());
        }
        if !updated && !told && !raised && !newly_listed {
            continue;
        }
        let from = raised.then(|| std::mem::replace(&mut row.state, ModelState::Up));
        if raised {
            row.off_since = None;
        }
        ctx.put(&mut row)?;
        if updated {
            ctx.emit(
                EventKind::ModelUpdated,
                ctx::row_ref(&row),
                json!({ "efforts": row.efforts, "speeds": row.speeds, "context_window": row.context_window, "max_output_tokens": row.max_output_tokens, "why": format!("as {harness} lists it") }),
            );
        }
        if let Some(from) = from {
            ctx.emit(EventKind::ModelStateSet, ctx::row_ref(&row), json!({ "from": from, "to": row.state, "why": format!("{harness} lists it") }));
        }
        changed = true;
    }
    let support = if a.none_listed { Some(pill_router_support(ctx)?) } else { None };
    for mut row in ctx.list::<Model>("1", &[])? {
        if a.keep_unlisted {
            break;
        }
        let unlisted = !models.iter().any(|m| m.id == row.name);
        let gone = row.from_harness.as_deref() == Some(harness.as_str()) && row.accounts.is_empty() && !row.from_pill_router && unlisted;
        if !gone {
            // One it no longer lists that stays (another's row) is no
            // longer one of its own. Nor is one it brought, that an account
            // keeps, once no node lists the harness at all.
            let brought = a.none_listed && row.from_harness.as_deref() == Some(harness.as_str());
            if brought || unlisted && row.listed_by.iter().any(|h| pill_proto::api::harness_id(h) == harness) {
                row.listed_by.retain(|h| pill_proto::api::harness_id(h) != harness);
                if brought {
                    row.from_harness = None;
                }
                ctx.put(&mut row)?;
                changed = true;
            }
            continue;
        }
        if support.as_ref().is_some_and(|(pr, on_pr, routing)| pill_router_supports_model(&row, pr.as_ref(), on_pr, routing)) {
            row.listed_by.retain(|h| pill_proto::api::harness_id(h) != harness);
            row.from_harness = None;
            row.from_pill_router = true;
            ctx.put(&mut row)?;
            ctx.emit(EventKind::ModelUpdated, ctx::row_ref(&row), json!({ "from_harness": null, "from_pill_router": true, "state": row.state, "why": "pill-router supplies it" }));
            changed = true;
            continue;
        }
        ctx.remove(RowKind::Model, &row.name)?;
        ctx.emit(EventKind::ModelRemoved, RowRef::new(RowKind::Model, row.name.as_str()), json!({ "from_harness": harness }));
        changed = true;
    }
    if !changed {
        return skipped("harness models unchanged");
    }
    Ok(Output::Done)
}

/// What an account's subscription or provider listed, merged into its
/// catalog: a subscription's on, a provider's offered off, and how many it
/// listed said where the catalog holds no more
/// ([`pill_proto::catalog::DISCOVERED_MOST`]). A failure keeps the models it
/// has, and says why.
pub(crate) fn hub_models_discovered(ctx: &mut Ctx, a: &ModelsDiscovered) -> R<Output> {
    let Some(row) = ctx.get::<Account>(&a.account)? else {
        return skipped("it is gone");
    };
    let mut catalog = catalog_of(&row);
    let found: Vec<FoundModel> = a
        .models
        .iter()
        .filter(|f| !f.name.trim().is_empty() && f.name.trim() == f.name && f.name.chars().count() <= 200 && !f.name.chars().any(char::is_control))
        .filter(|f| f.id.trim().is_empty() || pill_proto::api::check_model_id(&f.id).is_ok())
        .cloned()
        .collect();
    let error = match (&a.error, found.is_empty()) {
        (Some(error), _) => Some(error.chars().take(300).collect::<String>()),
        (None, true) => Some("it listed no models".to_owned()),
        (None, false) => None,
    };
    let now = ctx.now;
    match error {
        Some(cause) => {
            // The models stay as they were.
            let mut row = row;
            // What was hidden before is kept with the models: still served.
            let hidden = row.catalog.discovery.as_ref().map(|d| d.hidden.clone()).unwrap_or_default();
            row.catalog.discovery = Some(Discovery { at: now, ok: false, cause: Some(cause.clone()), found: 0, total: None, hidden });
            ctx.put(&mut row)?;
            ctx.emit(EventKind::AccountUpdated, ctx::row_ref(&row), json!({ "discovery": row.catalog.discovery }));
            Ok(Output::Done)
        }
        None => {
            let format = row.format.clone();
            let antigravity = antigravity_sign_in(&row);
            if antigravity {
                fold_legacy_antigravity(&mut catalog, &found);
            }
            // A sign-in's subscription lists what it serves (on); an API
            // provider or key account only offers (off).
            let subscription = row.kind == AccountKind::SignIn && row.api.is_none();
            let keep = harness_selected_models(ctx, &row)?;
            let stats = catalog.merge_counted_keeping(&found, subscription, &format, &keep);
            let mut hidden: Vec<String> = a
                .hidden
                .iter()
                .map(|h| h.trim().to_owned())
                .filter(|h| !h.is_empty() && h.chars().count() <= 200 && !h.chars().any(char::is_control))
                .collect();
            hidden.sort();
            hidden.dedup();
            hidden.truncate(pill_proto::catalog::CATALOG_MOST);
            catalog.discovery = Some(Discovery { at: now, ok: true, cause: None, found: stats.kept as u32, total: (stats.listed > stats.kept).then_some(stats.listed as u32), hidden });
            let said = json!({ "found": stats.kept, "on": catalog.enabled().len() });
            let before = catalog_of(&row);
            let out = match change_catalog(ctx, &row.name, catalog, said)? {
                Output::Skipped { .. } => Output::Done,
                out => out,
            };
            seed_efforts(ctx, &row.name, Some(&row), false)?;
            discovered_efforts(ctx, &row.name, &before)?;
            discovered_speeds(ctx, &row.name, &before)?;
            if antigravity {
                migrate_direct_antigravity(ctx, &row.name, &row)?;
            }
            Ok(out)
        }
    }
}

/// The efforts each model an account serves offers, as its provider just
/// listed them ([`CatalogModel::efforts`]: Codex's
/// `supported_reasoning_levels`), else its family's
/// ([`pill_proto::catalog::family_efforts`]), put on the model's row; none
/// where it said the model takes none ([`CatalogModel::no_efforts`]), which
/// clears what the listing or the family gave the row before. What another
/// account serving the model says stands over what this one leaves unsaid,
/// and levels it lists over this one's none ([`efforts_said`]).
///
/// A member's own are never changed ([`members_own`]). A source's
/// ([`source_of`]) are, unless another account serving the model has it at
/// just those ([`efforts_held`]) and this one did not before, or a harness
/// listed them and no account says any. Where it is not known whose they are,
/// only a row the catalog keeps: one naming none, or still naming what the
/// listing or the family gave it before (`before`, the catalog as it was,
/// by the id it had then, which a listing may just have put back to the
/// provider's own; or for a GPT-6.3 model the GPT family's `low` to `xhigh`
/// it was seeded with before GPT-6.3 had a family of its own; or what an
/// account serving it that is switched off offers, [`switched_off_offers`]);
/// from then its row is known for the account's. An account that is itself
/// switched off changes no row another serves ([`unheard`]).
fn discovered_efforts(ctx: &mut Ctx, account: &str, before: &Catalog) -> R<()> {
    const GPT_FAMILY_BEFORE: [&str; 4] = ["low", "medium", "high", "xhigh"];
    let row: Account = ctx.need(account)?;
    let others = other_accounts(ctx, account)?;
    for (name, entry) in &row.catalog.models {
        if !row.models.contains_key(name) {
            continue;
        }
        let Some(mut model) = ctx.get::<Model>(name)? else { continue };
        let theirs = with_a_say(&others, &model);
        if members_own(&model) || unheard(&row, &theirs) {
            continue;
        }
        let family = pill_proto::catalog::family_efforts(&entry.id);
        let said = efforts_said(&theirs, &model, account, Some(entry), &entry.id);
        let offered_before = before.models.get(name).map(CatalogModel::offered_efforts).unwrap_or_default();
        let its = !offered_before.is_empty() && model.efforts == offered_before;
        // None known says nothing; none said to be taken clears the row's.
        if said.efforts.is_empty() && said.by.is_none() {
            if its && model.efforts_by.is_none() {
                put_levels(ctx, &mut model, Some(Word { levels: offered_before, by: ModelLevelsBy::Account }), None, |_| String::new())?;
            }
            continue;
        }
        let bare = entry.id.trim().to_ascii_lowercase();
        let gpt_6_3 = bare.rsplit('/').next().unwrap_or_default().starts_with("gpt-6.3");
        let takes = match source_of(&model, model.efforts_by) {
            Some(source) => its || !(efforts_held(&theirs, &model, &said) || (said.by.is_none() && source == ModelLevelsBy::Harness)),
            None => {
                model.efforts.is_empty()
                    || model.efforts == family
                    || its
                    || (gpt_6_3 && model.efforts == GPT_FAMILY_BEFORE)
                    || (switched_off_offers(&others, &model).any(|offer| offer.efforts == model.efforts) && !theirs.iter().any(|on| efforts_there(on, name) == model.efforts))
            }
        };
        if !takes {
            continue;
        }
        let why = said.by.as_ref().map_or_else(|| "its family's".to_owned(), |by| format!("as {by}'s provider lists it"));
        put_levels(ctx, &mut model, Some(said.word()), None, |_| why)?;
    }
    Ok(())
}

/// What the `others` serving `model` that are switched off offer of it.
fn switched_off_offers<'a>(others: &'a [Account], model: &'a Model) -> impl Iterator<Item = Offer> + 'a {
    others.iter().filter(|other| other.state == AccountState::Off && model.accounts.contains(&other.name)).filter_map(|other| offer_of(other, &model.name))
}

/// Whether an account is Anthropic's own, a Claude sign-in or an Anthropic
/// API key at Anthropic's own address: the only accounts Claude's fast
/// mode is known by family for ([`pill_proto::catalog::family_speeds`]).
/// Never OpenRouter, Bedrock, Vertex or another proxy, whatever it calls
/// the model.
pub(crate) fn first_party_claude(row: &Account) -> bool {
    let address = row.address.trim().to_ascii_lowercase();
    let host = address.split("://").nth(1).unwrap_or(&address).split(['/', ':']).next().unwrap_or_default().to_owned();
    let anthropic = pill_proto::api::provider_is(&row.provider, "claude") || row.provider.trim().eq_ignore_ascii_case(pill_proto::api::provider_of(pill_proto::api::ApiPreset::Anthropic));
    anthropic && (host.is_empty() || ["anthropic.com", "claude.ai", "claude.com"].iter().any(|own| host == *own || host.ends_with(&format!(".{own}"))))
}

/// The speeds a model of `account` offers by its `entry` there: the ones its
/// provider listed, else its family's on Anthropic's own accounts alone
/// ([`first_party_claude`]).
fn offered_speeds(account: &Account, entry: &CatalogModel) -> Vec<String> {
    if !entry.speeds.is_empty() {
        entry.speeds.clone()
    } else if first_party_claude(account) {
        pill_proto::catalog::family_speeds(&entry.id)
    } else {
        Vec::new()
    }
}

/// The speeds the model `name` has at `account`, which serves it
/// ([`offered_speeds`]); by its id there where its catalog says nothing.
fn speeds_there(account: &Account, name: &str) -> Vec<String> {
    match served_entry(account, name) {
        Some(entry) => offered_speeds(account, entry),
        None if first_party_claude(account) => pill_proto::catalog::family_speeds(id_there(account, name)),
        None => Vec::new(),
    }
}

/// The efforts the model `name` has at `account`, as [`speeds_there`].
fn efforts_there(account: &Account, name: &str) -> Vec<String> {
    served_entry(account, name).map_or_else(|| pill_proto::catalog::family_efforts(id_there(account, name)), CatalogModel::offered_efforts)
}

/// A model's efforts, and its speeds.
type Levels = (Vec<String>, Vec<String>);

/// What pill-router has a model at: the efforts it names, else the family's,
/// and the speeds it names.
struct RoutedWord {
    efforts: Vec<String>,
    /// Whether it names those efforts itself.
    names_efforts: bool,
    speeds: Vec<String>,
}

impl RoutedWord {
    fn levels(self) -> (Word, Word) {
        (Word { levels: self.efforts, by: ModelLevelsBy::PillRouter }, Word { levels: self.speeds, by: ModelLevelsBy::PillRouter })
    }
}

/// The efforts and speeds pill-router has `model` at, while it carries it
/// ([`crate::derive::pill_router_carries`]).
fn pill_router_word(model: &Model, pr: Option<&PillRouter>, on_pr: &[String], routing: &Routing) -> Option<RoutedWord> {
    if !crate::derive::pill_router_carries(model, pr, on_pr, routing) {
        return None;
    }
    routed_word(pr, &model.name)
}

/// The efforts and speeds pill-router has the model `name` at, whether or not
/// a harness on it runs the model yet. None where it does not route it.
fn routed_word(pr: Option<&PillRouter>, name: &str) -> Option<RoutedWord> {
    let m = pill_proto::api::pill_router_model(pr?, name)?;
    let names_efforts = !m.efforts.is_empty();
    let efforts = if names_efforts { m.efforts.clone() } else { pill_proto::catalog::family_efforts(&m.id) };
    Some(RoutedWord { efforts, names_efforts, speeds: m.speeds.clone() })
}

/// What `model` has that one of `accounts` offers just so, though none
/// serves it: none for the efforts, or the speeds, that none of them offers.
fn still_offered(accounts: &[Account], model: &Model) -> Levels {
    let offers: Vec<Offer> = accounts.iter().filter_map(|account| offer_of(account, &model.name)).collect();
    (
        if offers.iter().any(|offer| offer.efforts == model.efforts) { model.efforts.clone() } else { Vec::new() },
        if offers.iter().any(|offer| offer.speeds == model.speeds) { model.speeds.clone() } else { Vec::new() },
    )
}

/// pill-router's word on a model no account serves, and whether it carries
/// the model ([`crate::derive::pill_router_carries`]) or only will, once a
/// harness that runs it is on it ([`pill_router_supports_model`]).
struct RouterWord {
    word: RoutedWord,
    carried: bool,
}

/// pill-router's word on each model no account serves whose levels are for it
/// to say: a source's ([`source_of`]), or, where it is not known whose they
/// are, one an account has still, off. Never on pill-router's own row
/// ([`pill_router_efforts`]), nor where both are held for a harness that
/// lists it ([`held_for_a_harness`]), nor on a member's that no account ever
/// served.
/// Read before a change of pill-router or of what runs on it, for
/// [`pill_router_words_moved`] after.
fn pill_router_words(ctx: &Ctx) -> R<BTreeMap<String, RouterWord>> {
    let (pr, on_pr, routing) = pill_router_support(ctx)?;
    if pr.is_none() {
        return Ok(BTreeMap::new());
    }
    let accounts = ctx.list::<Account>("1", &[])?;
    let models = ctx.list::<Model>("1", &[])?.into_iter();
    Ok(models
        .filter(|model| model.accounts.is_empty() && !model.from_pill_router)
        .filter(|model| !held_for_a_harness(model, model.efforts_by) || !held_for_a_harness(model, model.speeds_by))
        .filter(|model| {
            source_of(model, model.efforts_by).or(source_of(model, model.speeds_by)).is_some() || accounts.iter().any(|account| account.catalog.models.contains_key(&model.name))
        })
        .filter(|model| pill_router_supports_model(model, pr.as_ref(), &on_pr, &routing))
        .filter_map(|model| {
            let carried = crate::derive::pill_router_carries(&model, pr.as_ref(), &on_pr, &routing);
            Some((model.name.clone(), RouterWord { word: routed_word(pr.as_ref(), &model.name)?, carried }))
        })
        .collect())
}

/// The rows no account serves follow pill-router's word on them, as it was
/// (`before`, [`pill_router_words`]) and as it is now. Those that have it
/// take the new one. Where pill-router carries the model no more, or will not
/// once a harness is on it, they keep what an account that has it off offers
/// just so ([`still_offered`]), else have none.
///
/// Where it carries one it did not before, or names other levels for it, a
/// row that has none takes its word, and so does one another source left its
/// own on: levels pill-router names itself, never a family's in their place.
/// Its efforts and its speeds each go by their own source: what is held for a
/// harness that lists it ([`held_for_a_harness`]) stays.
///
/// A member's efforts, named or none, are kept, and so are any whose source is
/// not known on a model no account has in its catalog, whoever's its speeds
/// are: they may be a member's from before that was kept.
fn pill_router_words_moved(ctx: &mut Ctx, before: BTreeMap<String, RouterWord>) -> R<()> {
    let mut now = pill_router_words(ctx)?;
    if before.is_empty() && now.is_empty() {
        return Ok(());
    }
    let accounts = ctx.list::<Account>("1", &[])?;
    let names: std::collections::BTreeSet<String> = before.keys().chain(now.keys()).cloned().collect();
    for name in names {
        let Some(mut model) = ctx.get::<Model>(&name)? else { continue };
        let (was, is) = (before.get(&name), now.remove(&name));
        let was_carried = was.is_some_and(|was| was.carried);
        let carried = is.as_ref().is_some_and(|is| is.carried);
        let begins = carried && !was_carried;
        let word = is.filter(|is| is.carried || !was_carried).map(|is| is.word);
        let why = if word.is_some() { "as pill-router serves it" } else { "pill-router no longer serves it" };
        // Whether the row takes it: `has`, by `by`, where pill-router had it
        // at `were` and now `names` levels itself, others than before or not.
        let takes = |has: &[String], by: Option<ModelLevelsBy>, were: Option<&Vec<String>>, names: bool, moved: bool| match by {
            Some(ModelLevelsBy::Member) => false,
            Some(ModelLevelsBy::PillRouter) => true,
            Some(_) => carried && (begins || moved) && (names || has.is_empty()),
            None if has.is_empty() => carried && (begins || moved),
            None => were.is_some_and(|were| were == has),
        };
        let (were_efforts, were_speeds) = (was.map(|was| &was.word.efforts), was.map(|was| &was.word.speeds));
        let names = word.as_ref().map(|word| (word.names_efforts, !word.speeds.is_empty())).unwrap_or_default();
        let moved = (word.as_ref().map(|word| &word.efforts) != were_efforts, word.as_ref().map(|word| &word.speeds) != were_speeds);
        let may_be_a_members = model.efforts_by.is_none() && !accounts.iter().any(|account| account.catalog.models.contains_key(&name));
        let held = (held_for_a_harness(&model, model.efforts_by), held_for_a_harness(&model, model.speeds_by));
        let efforts_move = !may_be_a_members && !held.0 && takes(&model.efforts, model.efforts_by, were_efforts, names.0, moved.0);
        let speeds_move = !held.1 && takes(&model.speeds, model.speeds_by, were_speeds, names.1, moved.1);
        let (efforts, speeds) = match word {
            Some(word) => word.levels(),
            None => {
                let (efforts, speeds) = still_offered(&accounts, &model);
                (Word { levels: efforts, by: ModelLevelsBy::Account }, Word { levels: speeds, by: ModelLevelsBy::Account })
            }
        };
        put_levels(ctx, &mut model, efforts_move.then_some(efforts), speeds_move.then_some(speeds), |_| why.to_owned())?;
    }
    Ok(())
}

/// The speeds (service tiers) each model an account serves offers, by the
/// rule its efforts follow ([`discovered_efforts`]): as its provider just
/// listed them ([`CatalogModel::speeds`]: Codex's `service_tiers`), else
/// its family's ([`pill_proto::catalog::family_speeds`]: Claude's fast
/// mode on a direct account), put on the model's row where they are a
/// source's no other account holds it to or, where it is not known whose,
/// where it names none or still names what the listing or the family gave it
/// before, by the id it had then. A listing that narrows (a plan that no longer serves
/// `fast`) narrows the row. Never a speed applied to any pick: only what
/// may be picked.
fn discovered_speeds(ctx: &mut Ctx, account: &str, before: &Catalog) -> R<()> {
    let row: Account = ctx.need(account)?;
    let others = other_accounts(ctx, account)?;
    for (name, entry) in &row.catalog.models {
        if !row.models.contains_key(name) {
            continue;
        }
        let Some(mut model) = ctx.get::<Model>(name)? else { continue };
        let theirs = with_a_say(&others, &model);
        if unheard(&row, &theirs) {
            continue;
        }
        // The family's on Anthropic's own accounts alone ([`first_party_claude`]).
        let family = if first_party_claude(&row) { pill_proto::catalog::family_speeds(&entry.id) } else { Vec::new() };
        // What another account serving it names stands over what this one
        // leaves unsaid: what the row has already, where one names that.
        let theirs_named = || theirs.iter().filter_map(|other| Some((other.name.as_str(), &served_entry(other, name)?.speeds))).filter(|(_, speeds)| !speeds.is_empty());
        let named = if entry.speeds.is_empty() { theirs_named().find(|(_, speeds)| **speeds == model.speeds).or_else(|| theirs_named().next()) } else { Some((account, &entry.speeds)) };
        let word = match named {
            Some((_, speeds)) => Word { levels: speeds.clone(), by: ModelLevelsBy::Account },
            None => Word { levels: family.clone(), by: ModelLevelsBy::Family },
        };
        let offered_before = before.models.get(name).map(|was| offered_speeds(&row, was)).unwrap_or_default();
        let its = !offered_before.is_empty() && model.speeds == offered_before;
        // Said none any more: what it said before stays, the account's still,
        // so the next it names take its place. pill-router's go.
        if word.levels.is_empty() {
            if source_of(&model, model.speeds_by) == Some(ModelLevelsBy::PillRouter) {
                put_levels(ctx, &mut model, None, Some(word), |_| format!("{account} names none"))?;
                continue;
            }
            if its && model.speeds_by.is_none() {
                put_levels(ctx, &mut model, None, Some(Word { levels: offered_before, by: ModelLevelsBy::Account }), |_| String::new())?;
            }
            continue;
        }
        let takes = match source_of(&model, model.speeds_by) {
            Some(source) => its || !(speeds_held(&theirs, &model) || (named.is_none() && source == ModelLevelsBy::Harness)),
            None => {
                model.speeds.is_empty()
                    || model.speeds == family
                    || its
                    || (switched_off_offers(&others, &model).any(|offer| offer.speeds == model.speeds) && !theirs.iter().any(|on| speeds_there(on, name) == model.speeds))
            }
        };
        if !takes {
            continue;
        }
        let why = named.map_or_else(|| "its family's".to_owned(), |(by, _)| format!("as {by}'s provider lists it"));
        put_levels(ctx, &mut model, None, Some(word), |_| why)?;
    }
    Ok(())
}

/// A model an API provider serves, taken away, as `account.remove_model`
/// takes one: from its catalog, so what each harness turned on there for
/// itself, and the provider's own switch of every other model, are left as
/// they are. A harness's choice of the model goes with it.
pub(crate) fn api_provider_remove_model(ctx: &mut Ctx, a: &ApiProviderRemoveModel) -> R<Output> {
    let (row, _) = api_provider(ctx, &a.name)?;
    let model = a.model.trim();
    let mut catalog = catalog_of(&row);
    if catalog.models.remove(model).is_none() && !row.models.contains_key(model) {
        return skipped("it does not serve that model");
    }
    let source = pill_proto::api::api_source_key(&row.name);
    if let Some(mut ws) = ctx.get::<Workspace>(WORKSPACE_KEY)? {
        let before = ws.routing.harness_models.clone();
        for sources in ws.routing.harness_models.values_mut() {
            if let Some(models) = sources.get_mut(&source) {
                models.remove(model);
            }
        }
        prune_harness_models(&mut ws.routing, |_, _| false);
        if ws.routing.harness_models != before {
            ctx.put(&mut ws)?;
            ctx.emit(EventKind::WorkspaceRoutingSet, ctx::row_ref(&ws), routing_said(&ws.routing, true));
        }
    }
    put_catalog(ctx, &row.name, catalog, json!({ "removed": model }))
}

/// A test of a provider's key: the hub tries it once the record took this,
/// and says how it fared (`hub.api_provider_tested`).
pub(crate) fn api_provider_test(ctx: &mut Ctx, a: &OnApiProvider) -> R<Output> {
    let (row, _) = api_provider(ctx, &a.name)?;
    if row.credential.trim().is_empty() {
        return invalid("it has no key yet: paste one in Settings");
    }
    Ok(Output::Done)
}

pub(crate) fn hub_api_provider_tested(ctx: &mut Ctx, a: &ApiProviderTested) -> R<Output> {
    let Ok((mut row, mut api)) = api_provider(ctx, &a.name) else {
        return skipped("it is gone");
    };
    let cause = a.cause.as_deref().map(|c| c.chars().take(300).collect::<String>());
    api.tested = Some(pill_proto::api::ApiTested { at: ctx.now, ok: a.ok, cause, missing: a.missing.iter().take(pill_proto::api::API_MODELS_MOST).cloned().collect() });
    row.api = Some(api);
    // A key that passes its test is back (B73): nothing reads an API key's
    // limits, so a passing test is how the member says the limit is over
    // (credits topped up, a plan changed). Whatever a provider's refusal
    // held against it lifts, the account's limit and its models' locks;
    // a refusal that still holds is learned again on the next request.
    let back = a.ok && (row.state == AccountState::Limited || !row.locks.is_empty());
    if back {
        if row.state == AccountState::Limited {
            row.state = AccountState::Ok;
            row.cause = None;
            row.until = None;
        }
        row.locks.clear();
    }
    ctx.put(&mut row)?;
    ctx.emit(EventKind::AccountUpdated, ctx::row_ref(&row), json!({ "tested": row.api.as_ref().and_then(|a| a.tested.clone()) }));
    if back {
        ctx.emit(EventKind::AccountStateSet, ctx::row_ref(&row), json!({ "state": row.state, "why": "its key passed a test" }));
    }
    Ok(Output::Done)
}

pub(crate) fn api_provider_remove(ctx: &mut Ctx, a: &OnApiProvider) -> R<Output> {
    api_provider(ctx, &a.name)?;
    remove(ctx, &OnAccount { account: a.name.clone() })
}

/// No harness's auth names an API provider that is gone. Such a harness
/// stays in API mode with no provider chosen: its turns are refused until
/// the member chooses another provider or its account, never moved to its
/// account (or another provider) behind their back.
///
/// A harness that never reaches the gateway ([`pill_proto::api::gateway_unreachable`];
/// none shipped now) is never left there: no API provider can serve it, so it
/// goes back to its own sign-in.
fn unroute(ctx: &mut Ctx, account: &str) -> R<()> {
    let Some(mut ws) = ctx.get::<Workspace>(WORKSPACE_KEY)? else { return Ok(()) };
    let before = ws.routing.harnesses.clone();
    ws.routing.harnesses.retain(|h, auth| !(auth.provider.as_deref() == Some(account) && pill_proto::api::gateway_unreachable(h)));
    for auth in ws.routing.harnesses.values_mut() {
        if auth.provider.as_deref() == Some(account) {
            *auth = pill_proto::api::HarnessAuth { mode: pill_proto::api::AuthMode::Api, provider: None };
        }
    }
    // A multi-source harness keeps its other sources; one left with none
    // stays on API with none chosen, as a harness on one provider does.
    let sources_before = ws.routing.harness_sources.clone();
    for sources in ws.routing.harness_sources.values_mut() {
        sources.providers.retain(|p| p != account);
    }
    sync_primary_sources(&mut ws.routing);
    // Each harness's choice of its models goes with it.
    let pruned = prune_harness_models(&mut ws.routing, |_, source| source == pill_proto::api::api_source_key(account));
    let changed = ws.routing.harnesses != before || ws.routing.harness_sources != sources_before || pruned;
    if changed {
        let words = pill_router_words(ctx)?;
        ctx.put(&mut ws)?;
        ctx.emit(EventKind::WorkspaceRoutingSet, ctx::row_ref(&ws), json!(ws.routing));
        pill_router_words_moved(ctx, words)?;
    }
    resync_all_catalog_accounts(ctx)?;
    Ok(())
}

/// How one harness is signed in: its own account, or one API provider.
pub(crate) fn harness_set_auth(ctx: &mut Ctx, a: &HarnessSetAuth) -> R<Output> {
    use pill_proto::api::{harness_id, harness_kind, provider_fits, AuthMode, HarnessAuth};
    named(&a.harness, "a harness")?;
    let id = harness_id(&a.harness);
    let kind = harness_kind(&id);
    let auth = match a.mode {
        AuthMode::Account => {
            if pill_proto::api::harness_retired(&id) {
                return invalid(format!("`{id}` is no longer supported: Google's models run on Antigravity"));
            }
            if pill_proto::api::api_only(&id) {
                return invalid(format!("`{id}` has no account of its own: choose an API provider for it"));
            }
            if a.provider.as_deref().is_some_and(|p| !p.trim().is_empty()) {
                return invalid("an account names no API provider");
            }
            // One with no account at the hub, and one that never reaches the
            // gateway (none shipped now): back on its own, with no entry kept
            // for it. An account harness (Muse Code among them) keeps the
            // member's choice of its account, as Codex does.
            if kind.account.is_none() || pill_proto::api::gateway_unreachable(&id) {
                return own_sign_in(ctx, &id);
            }
            HarnessAuth { mode: AuthMode::Account, provider: None }
        }
        AuthMode::PillRouter => {
            if a.provider.as_deref().is_some_and(|p| !p.trim().is_empty()) {
                return invalid("pill-router names no API provider: leave `provider` out");
            }
            if pill_proto::api::harness_retired(&id) {
                return invalid(format!("`{id}` is no longer supported: Google's models run on Antigravity"));
            }
            if ctx.get::<Workspace>(WORKSPACE_KEY)?.and_then(|ws| ws.pill_router).is_none() {
                return invalid(PILL_ROUTER_NOT_CONNECTED);
            }
            // pill-router serves a harness through the gateway (Antigravity
            // on a leased account): never one whose settings never point it
            // there, which would only run on its own sign-in in its stead.
            if let Some(why) = pill_router_unreachable_here(ctx, &id)? {
                return invalid(why);
            }
            HarnessAuth { mode: AuthMode::PillRouter, provider: None }
        }
        AuthMode::Api => {
            if kind.wires.is_empty() && (kind.account.is_none() || pill_proto::api::gateway_unreachable(&id)) {
                return invalid(format!("`{id}` runs on its own sign-in and never reaches the gateway: no API provider can serve it"));
            }
            if kind.wires.is_empty() {
                return invalid(format!("`{id}` runs on its own account alone: no API provider can serve it"));
            }
            if let Some(why) = api_unreachable_here(ctx, &id, kind)? {
                return invalid(why);
            }
            let Some(name) = a.provider.as_deref().map(str::trim).filter(|p| !p.is_empty()) else {
                return invalid("name the API provider the harness runs on");
            };
            let Some(row) = ctx.get::<Account>(name)? else {
                return invalid(format!("no API provider is named `{name}`"));
            };
            if row.kind != AccountKind::Key {
                return invalid(format!("`{name}` is a sign-in, not an API provider"));
            }
            if pill_proto::api::is_codex_security(&id) && pill_proto::api::account_blocked_for_codex_security(&row) {
                return invalid("Codex Security cannot use Antigravity, Google or Gemini providers. Choose an OpenAI provider or pill-router for it.");
            }
            if !provider_fits(&row, &id) {
                return invalid(format!("`{name}` does not speak a wire `{id}` speaks"));
            }
            HarnessAuth { mode: AuthMode::Api, provider: Some(name.to_owned()) }
        }
    };
    let was_in_use = sign_ins_in_use(ctx)?;
    let mut ws: Workspace = ctx.need(WORKSPACE_KEY)?;
    let was_on = auth_accounts_of(ctx, &id)?;
    // One entry per harness, however it was written before. One auth
    // chosen for a multi-source harness replaces its several sources (its
    // choices of models on each are kept).
    let before = ws.routing.clone();
    ws.routing.harnesses.retain(|h, _| harness_id(h) != id);
    ws.routing.harness_sources.retain(|h, _| harness_id(h) != id);
    ws.routing.harnesses.insert(id.clone(), auth);
    if ws.routing == before {
        return skipped("it is that already");
    }
    let words = pill_router_words(ctx)?;
    ctx.put(&mut ws)?;
    ctx.emit(EventKind::WorkspaceRoutingSet, ctx::row_ref(&ws), json!(ws.routing));
    pill_router_words_moved(ctx, words)?;
    // The models it turned on for itself alone go with it: off on the
    // account it leaves, on on the one it comes to.
    let now_on = auth_accounts_of(ctx, &id)?;
    for account in was_on.into_iter().chain(now_on) {
        resync_harness_models(ctx, &account)?;
    }
    // Another harness's default may have moved with it (`harness_auth`).
    resync_all_catalog_accounts(ctx)?;
    // A harness put on pill-router (or taken off it) changes which rows it
    // brings back up: one left off comes up now if it serves it.
    if ws.pill_router.is_some() {
        pill_router_model_rows(ctx)?;
    }
    // The ask to sign in to the sign-in it leaves goes, where no other
    // added harness runs on it; the sign-in it comes back to is asked of
    // again, where it needs it.
    sync_sign_in_connect_asks(ctx, Some(&was_in_use))?;
    Ok(Output::Done)
}

/// An AI lab's sign-in (Claude, Codex, Muse, Antigravity) runs only the
/// models its harness lists: once it has listed them (`discovery.ok`), none
/// of `models` is a new one named by hand (`account.set_model`,
/// `account.update { models }`). One its catalog lists, one it serves
/// already (an account from before catalogs), or one its subscription lists
/// but hides from pickers, is still its own, and may be switched or brought
/// out; one that has listed nothing yet is never left with no way to name
/// its models.
pub(crate) fn no_hand_added<'m>(row: &Account, models: impl IntoIterator<Item = &'m str>) -> R<()> {
    if !pill_proto::api::is_ai_lab_sign_in(row) || !row.catalog.discovery.as_ref().is_some_and(|d| d.ok) {
        return Ok(());
    }
    let hidden = |model: &str| row.catalog.discovery.as_ref().is_some_and(|d| d.hidden.iter().any(|h| h.trim() == model));
    for model in models.into_iter().map(str::trim) {
        if !row.catalog.models.contains_key(model) && !row.models.contains_key(model) && !hidden(model) {
            return invalid(format!(
                "`{}` runs only the models its harness lists: none is added by hand (`{}`). Turn one it lists on or off, or refresh its models (account.discover_models)",
                row.name.chars().take(120).collect::<String>(),
                model.chars().take(120).collect::<String>()
            ));
        }
    }
    Ok(())
}

/// The source a thread or role chose for its model in `harness`
/// (`thread.create`, `thread.handoff`, `role.create`, `role.update`):
/// `account`, `pill_router` or `api:<provider>`, one the harness runs on
/// now ([`pill_proto::api::active_source_keys`]) that runs `model` for it
/// ([`pill_proto::api::source_runs_model`]). Only a multi-source harness
/// (OpenCode, Pi) takes one; none given, none. A thread never names an API
/// provider out of its reach: it is told as no source the harness runs on,
/// word for word, so the name says nothing of whether it exists.
pub(crate) fn chosen_source(ctx: &Ctx, harness: Option<&str>, model: Option<&str>, source: Option<&str>) -> R<Option<String>> {
    chosen_source_by(ctx, &ctx.actor, harness, model, source)
}

/// A source a thread asked for, where it still runs the model and harness
/// the member picked instead in his edit: weighed as that thread would be
/// if it named it now ([`chosen_source`]), so one it may not name is none,
/// as one that does not serve the new pick is. Never refused.
pub(crate) fn source_still_runs(ctx: &Ctx, asker: Option<&ThreadId>, harness: Option<&str>, model: Option<&str>, source: &str) -> R<Option<String>> {
    let Some(asker) = asker else { return Ok(None) };
    match chosen_source_by(ctx, &Actor::Thread { thread: asker.clone() }, harness, model, Some(source)) {
        Err(Stop::No(_)) => Ok(None),
        kept => kept,
    }
}

/// Refused when `source` is an API provider out of `row`'s reach, or one no
/// longer there, as no source `harness` runs on: what a thread names is
/// held to ([`chosen_source`]), and again as the member says yes to what it
/// asked (`setting::asked_rows_seen`).
pub(crate) fn source_reached(ctx: &Ctx, row: &Thread, harness: Option<&str>, source: Option<&str>) -> R<()> {
    let Some(source) = source.map(str::trim) else { return Ok(()) };
    let Some(provider) = pill_proto::api::api_source_provider(source) else { return Ok(()) };
    match ctx.get::<Account>(provider)? {
        Some(account) if super::reach::reaching(ctx, row)?.covers(&account.reach) => Ok(()),
        _ => invalid(source_not_there(harness, source)),
    }
}

/// The words for a source `harness` does not run on, the same whether it is
/// there or not.
fn source_not_there(harness: Option<&str>, source: &str) -> String {
    let shown = source.chars().take(120).collect::<String>();
    let harness = harness.map_or_else(|| "Its harness".to_owned(), |h| pill_proto::api::harness_display_name(h).to_string());
    format!("{harness} does not run on `{shown}` now: choose one of its sources (harness.set_sources)")
}

/// [`chosen_source`], weighed as `by`.
fn chosen_source_by(ctx: &Ctx, by: &Actor, harness: Option<&str>, model: Option<&str>, source: Option<&str>) -> R<Option<String>> {
    let Some(source) = source.map(str::trim).filter(|s| !s.is_empty()) else { return Ok(None) };
    let shown = source.chars().take(120).collect::<String>();
    if !pill_proto::api::source_key_valid(source) {
        return invalid("a source is `account`, `pill_router` or `api:<provider>`");
    }
    let Some(harness) = harness.filter(|h| pill_proto::api::is_multi_source_harness(h)) else {
        return invalid(format!("only OpenCode and Pi run a model on a source chosen for it (`{shown}`): leave `source` out"));
    };
    let (routing, accounts, pill_router) = toggle_auth(ctx)?;
    if let (Some(_), Actor::Thread { thread }) = (pill_proto::api::api_source_provider(source), by) {
        match ctx.get::<Thread>(thread.as_str())? {
            Some(row) => source_reached(ctx, &row, Some(harness), Some(source))?,
            None => return invalid(source_not_there(Some(harness), source)),
        }
    }
    if !pill_proto::api::active_source_keys(harness, &routing, &accounts).iter().any(|key| key == source) {
        return invalid(source_not_there(Some(harness), source));
    }
    if let Some(model) = model.map(str::trim).filter(|m| !m.is_empty()) {
        if !pill_proto::api::source_runs_model(harness, source, model, &routing, &accounts, pill_router.as_ref()) {
            return invalid(format!(
                "`{shown}` does not run `{}` for {}: choose a source that serves it, or turn it on there (harness.set_model)",
                model.chars().take(120).collect::<String>(),
                pill_proto::api::harness_display_name(harness)
            ));
        }
    }
    Ok(Some(source.to_owned()))
}

/// `harness.set_sources`: a multi-source harness ([`pill_proto::api::MULTI_SOURCE_HARNESSES`]:
/// OpenCode, Pi) put on several sources at once: its own account (never
/// Pi's: it has none), pill-router, and any of the API providers, each
/// checked as `harness.set_auth` checks it, providers each once in the
/// order named. Every AI lab's harness is refused: it runs on one source
/// at a time. Its choices of models on each source
/// ([`Routing::harness_models`]) are kept whatever is switched, so a source
/// taken off and put back has them as they were. Its one auth in
/// `routing.harnesses` follows its first source, for readers that know one.
pub(crate) fn harness_set_sources(ctx: &mut Ctx, a: &HarnessSetSources) -> R<Output> {
    use pill_proto::api::{api_only, harness_display_name, harness_id, harness_kind, provider_fits, MultiHarnessSources, HARNESS_SOURCES_PROVIDERS_MOST};
    named(&a.harness, "a harness")?;
    let id = harness_id(&a.harness);
    if let Some(why) = pill_proto::api::several_sources_refusal(&id) {
        return invalid(why);
    }
    let name = harness_display_name(&id);
    if a.account && api_only(&id) {
        return invalid(format!("{name} has no account of its own: choose API providers or pill-router for it"));
    }
    let mut providers: Vec<String> = Vec::new();
    for given in &a.providers {
        let provider = given.trim();
        if provider.is_empty() {
            return invalid("an API provider is named by its account's name");
        }
        if providers.iter().any(|p| p == provider) {
            continue;
        }
        if providers.len() >= HARNESS_SOURCES_PROVIDERS_MOST {
            return invalid(format!("at most {HARNESS_SOURCES_PROVIDERS_MOST} API providers per harness"));
        }
        let shown = provider.chars().take(120).collect::<String>();
        let Some(row) = ctx.get::<Account>(provider)? else {
            return invalid(format!("no API provider is named `{shown}`"));
        };
        if row.kind != AccountKind::Key {
            return invalid(format!("`{shown}` is a sign-in, not an API provider"));
        }
        if !provider_fits(&row, &id) {
            return invalid(format!("`{shown}` does not speak a wire {name} speaks"));
        }
        providers.push(provider.to_owned());
    }
    if !providers.is_empty() {
        if let Some(why) = api_unreachable_here(ctx, &id, harness_kind(&id))? {
            return invalid(why);
        }
    }
    if a.pill_router {
        if ctx.get::<Workspace>(WORKSPACE_KEY)?.and_then(|ws| ws.pill_router).is_none() {
            return invalid(PILL_ROUTER_NOT_CONNECTED);
        }
        if let Some(why) = pill_router_unreachable_here(ctx, &id)? {
            return invalid(why);
        }
    }
    let sources = MultiHarnessSources { account: a.account, pill_router: a.pill_router, providers };
    if sources.is_empty() {
        return invalid(format!("choose at least one source for {name}: {}", if api_only(&id) { "an API provider or pill-router" } else { "its account, an API provider or pill-router" }));
    }
    let was_in_use = sign_ins_in_use(ctx)?;
    let was_on = auth_accounts_of(ctx, &id)?;
    let mut ws: Workspace = ctx.need(WORKSPACE_KEY)?;
    let before = ws.routing.clone();
    // One entry per harness, however it was written before.
    ws.routing.harness_sources.retain(|h, _| harness_id(h) != id);
    ws.routing.harness_sources.insert(id.clone(), sources);
    sync_primary_sources(&mut ws.routing);
    if ws.routing == before {
        return skipped("it is that already");
    }
    let words = pill_router_words(ctx)?;
    ctx.put(&mut ws)?;
    ctx.emit(EventKind::WorkspaceRoutingSet, ctx::row_ref(&ws), json!(ws.routing));
    pill_router_words_moved(ctx, words)?;
    // The models it turned on for itself alone follow it onto each source
    // it now runs on, and off each it left.
    let now_on = auth_accounts_of(ctx, &id)?;
    for account in was_on.into_iter().chain(now_on) {
        resync_harness_models(ctx, &account)?;
    }
    resync_all_catalog_accounts(ctx)?;
    if ws.pill_router.is_some() {
        pill_router_model_rows(ctx)?;
    }
    sync_sign_in_connect_asks(ctx, Some(&was_in_use))?;
    Ok(Output::Done)
}

/// A harness with no account of its own at the hub that is not on API
/// providers alone (one a member added) put back on the sign-in
/// its node keeps: its entry in the workspace's routing goes, unless an API
/// provider names it among its harnesses and would serve it in its stead,
/// where the member's choice of its own sign-in is kept as `account`.
fn own_sign_in(ctx: &mut Ctx, id: &str) -> R<Output> {
    use pill_proto::api::{harness_id, provider_fits, AuthMode, HarnessAuth};
    let mut ws: Workspace = ctx.need(WORKSPACE_KEY)?;
    let before = ws.routing.clone();
    ws.routing.harnesses.retain(|h, _| harness_id(h) != id);
    ws.routing.harness_sources.retain(|h, _| harness_id(h) != id);
    let named = ctx
        .list::<Account>("1", &[])?
        .iter()
        .any(|a| a.api.as_ref().is_some_and(|api| api.harnesses.iter().any(|h| harness_id(h) == id)) && provider_fits(a, id));
    if named {
        ws.routing.harnesses.insert(id.to_owned(), HarnessAuth { mode: AuthMode::Account, provider: None });
    }
    if ws.routing == before {
        return skipped("it is that already");
    }
    let words = pill_router_words(ctx)?;
    ctx.put(&mut ws)?;
    ctx.emit(EventKind::WorkspaceRoutingSet, ctx::row_ref(&ws), json!(ws.routing));
    pill_router_words_moved(ctx, words)?;
    Ok(Output::Done)
}

/// Why `id` (a harness's id, of no account of its own) cannot be put on an
/// API provider, where it cannot: one a member added whose settings name
/// neither the gateway's `{address}` nor the thread's `{token}`, so it
/// would run on its own sign-in whatever provider were chosen. One with no
/// settings at all is taken at its word.
fn api_unreachable_here(ctx: &Ctx, id: &str, kind: pill_proto::api::HarnessKind) -> R<Option<String>> {
    if kind.account.is_some() || PILL_ROUTER_SHIPPED.contains(&id) {
        return Ok(None);
    }
    let rows = ctx.list::<Harness>("1", &[])?;
    let never = rows
        .iter()
        .filter(|h| pill_proto::api::harness_id(&h.name) == id && !h.settings.is_empty())
        .any(|h| !h.settings.values().any(|v| v.contains("{address}") || v.contains("{token}")));
    Ok(never.then(|| format!("`{id}`'s settings never point it at the gateway (no `{{address}}` or `{{token}}`), so no API provider can serve it: keep it on its own sign-in")))
}

/// What an earlier hub left of a harness that never reaches the gateway
/// ([`pill_proto::api::gateway_unreachable`]; none shipped now: Muse Code
/// reaches it) on an API provider or pill-router, dropped each time the hub
/// starts: its entry in the workspace's routing (it goes back to its own
/// sign-in) and in API providers' harnesses. How many rows changed.
pub(crate) fn clean_non_gateway_routing(ctx: &mut Ctx) -> R<usize> {
    use pill_proto::api::gateway_unreachable;
    let mut changed = 0;
    if let Some(mut ws) = ctx.get::<Workspace>(WORKSPACE_KEY)? {
        let before = ws.routing.harnesses.len();
        ws.routing.harnesses.retain(|harness, _| !gateway_unreachable(harness));
        if ws.routing.harnesses.len() != before {
            let words = pill_router_words(ctx)?;
            ctx.put(&mut ws)?;
            ctx.emit(EventKind::WorkspaceRoutingSet, ctx::row_ref(&ws), json!(ws.routing));
            pill_router_words_moved(ctx, words)?;
            changed += 1;
        }
    }
    for mut account in ctx.list::<Account>("1", &[])? {
        let Some(api) = account.api.as_mut() else { continue };
        let before = api.harnesses.len();
        api.harnesses.retain(|harness| !gateway_unreachable(harness));
        if api.harnesses.len() != before {
            let harnesses = api.harnesses.clone();
            ctx.put(&mut account)?;
            ctx.emit(EventKind::AccountUpdated, ctx::row_ref(&account), json!({ "harnesses": harnesses }));
            changed += 1;
        }
    }
    Ok(changed)
}

// ------------------------------------------------ per-harness model toggles

/// Drops each of a harness's choices of models whose harness and source
/// `gone` names ([`Routing::harness_models`]), and any harness or source
/// left with none. Whether anything went.
fn prune_harness_models(routing: &mut Routing, gone: impl Fn(&str, &str) -> bool) -> bool {
    let before = routing.harness_models.clone();
    for (harness, sources) in routing.harness_models.iter_mut() {
        sources.retain(|source, models| !gone(harness, source) && !models.is_empty());
    }
    routing.harness_models.retain(|_, sources| !sources.is_empty());
    routing.harness_models != before
}

/// The accounts `harness` runs on now: its sign-in, or its API provider;
/// a multi-source harness's each of them ([`pill_proto::api::effective_sources`]).
/// None on pill-router, or with nothing to run on.
fn auth_accounts_of(ctx: &Ctx, harness: &str) -> R<Vec<String>> {
    let (routing, accounts, _) = toggle_auth(ctx)?;
    Ok(pill_proto::api::effective_sources(harness, &routing, &accounts).iter().filter_map(|auth| auth.account().or(auth.api()).map(str::to_owned)).collect())
}

/// What a `workspace.routing_set` event says: the routing; `models_only`
/// where only a harness's choices of models changed (`harness.set_model(s)`,
/// a provider's model removed, pill-router moved to another address), which
/// moves no thread's seat.
pub(crate) fn routing_said(routing: &Routing, models_only: bool) -> serde_json::Value {
    let mut said = json!(routing);
    if models_only {
        said["models_only"] = json!(true);
    }
    said
}

/// Each multi-source harness's one auth in `routing.harnesses` put in line
/// with its several sources ([`Routing::harness_sources`]): the first of
/// them (its own account, pill-router, then its first provider), or on API
/// with none where none is left. What older readers of the record, which
/// know one auth per harness, go by.
pub(crate) fn sync_primary_sources(routing: &mut Routing) {
    use pill_proto::api::{harness_id, AuthMode, HarnessAuth};
    let chosen: Vec<(String, pill_proto::api::MultiHarnessSources)> = routing.harness_sources.iter().map(|(h, s)| (harness_id(h), s.clone())).collect();
    for (id, sources) in chosen {
        routing.harnesses.retain(|h, _| harness_id(h) != id);
        routing.harnesses.insert(id, primary_of(&sources));
    }
    fn primary_of(sources: &pill_proto::api::MultiHarnessSources) -> HarnessAuth {
        if sources.account {
            HarnessAuth { mode: AuthMode::Account, provider: None }
        } else if sources.pill_router {
            HarnessAuth { mode: AuthMode::PillRouter, provider: None }
        } else {
            HarnessAuth { mode: AuthMode::Api, provider: sources.providers.first().cloned() }
        }
    }
}

/// The workspace's routing, the accounts the gateway may use (not one held
/// for a member's own turns) and its pill-router.
fn toggle_auth(ctx: &Ctx) -> R<(Routing, Vec<Account>, Option<PillRouter>)> {
    let ws = ctx.get::<Workspace>(WORKSPACE_KEY)?;
    let pill_router = ws.as_ref().and_then(|ws| ws.pill_router.clone());
    let routing = ws.map(|ws| ws.routing).unwrap_or_default();
    let accounts = ctx.list::<Account>("1", &[])?.into_iter().filter(|a| !a.serves.own_turns()).collect();
    Ok((routing, accounts, pill_router))
}

/// The models of `catalog`, the catalog of `row`, that a harness routed to
/// `row` now turned on for itself alone ([`Routing::harness_models`]), by
/// name, with their ids there: never one its provider refused (turning it
/// on clears that first). What `models` holds besides what the catalog has
/// on, so the gateway and the record serve each of them to that harness;
/// every other harness on the account is kept from them
/// ([`pill_proto::api::harness_allows_model_on_source`]).
pub(crate) fn harness_wanted_models(ctx: &Ctx, row: &Account, catalog: &Catalog) -> R<BTreeMap<String, String>> {
    let (routing, accounts, _) = toggle_auth(ctx)?;
    Ok(wanted_by_harnesses(&routing, &accounts, row, catalog))
}

/// [`harness_wanted_models`] for `routing` and `accounts` as given: what a
/// change not yet written would leave the account serving.
fn wanted_by_harnesses(routing: &Routing, accounts: &[Account], row: &Account, catalog: &Catalog) -> BTreeMap<String, String> {
    if routing.harness_models.is_empty() || catalog.models.is_empty() {
        return BTreeMap::new();
    }
    let source = match row.kind {
        AccountKind::SignIn => pill_proto::api::SOURCE_ACCOUNT.to_owned(),
        AccountKind::Key => pill_proto::api::api_source_key(&row.name),
    };
    let mut wanted = BTreeMap::new();
    for (harness, sources) in &routing.harness_models {
        let runs_on_row = pill_proto::api::effective_sources(harness, routing, accounts).iter().any(|auth| auth.account().or(auth.api()) == Some(row.name.as_str()));
        if !runs_on_row {
            continue;
        }
        let Some(models) = sources.get(&source) else { continue };
        for (model, _) in models.iter().filter(|(_, on)| **on) {
            if let Some(entry) = catalog.models.get(model).filter(|m| m.refused.is_none()) {
                wanted.insert(model.clone(), entry.id.clone());
            }
        }
    }
    wanted
}

/// The models any harness turned on for itself at `row`
/// ([`Routing::harness_models`]), whether it runs on `row` now or not: its
/// choice is kept while it is elsewhere, so a listing keeps what it names.
/// No account is read while no harness has a choice kept.
fn harness_selected_models(ctx: &Ctx, row: &Account) -> R<BTreeSet<String>> {
    if row.serves.own_turns() {
        return Ok(BTreeSet::new());
    }
    let chosen = ctx.get::<Workspace>(WORKSPACE_KEY)?.map(|ws| ws.routing.harness_models).unwrap_or_default();
    if chosen.is_empty() {
        return Ok(BTreeSet::new());
    }
    let (source, accounts) = match row.kind {
        AccountKind::Key => (pill_proto::api::api_source_key(&row.name), Vec::new()),
        AccountKind::SignIn => (pill_proto::api::SOURCE_ACCOUNT.to_owned(), ctx.list::<Account>("1", &[])?.into_iter().filter(|a| !a.serves.own_turns()).collect()),
    };
    // A sign-in's source is named the same for every harness: only those
    // whose own sign-in this is chose of its models.
    let of_row = |harness: &str| row.kind == AccountKind::Key || source_account(harness, &source, &accounts).is_some_and(|a| a.name == row.name);
    Ok(chosen
        .into_iter()
        .filter(|(harness, _)| of_row(harness))
        .filter_map(|(_, mut sources)| sources.remove(&source))
        .flatten()
        .filter(|(_, on)| *on)
        .map(|(model, _)| model)
        .collect())
}

/// Runs `change`, then puts every account's models back in line with what
/// each harness wants ([`resync_all_catalog_accounts`]) where it changed
/// something: adding, removing, switching or changing an account or a
/// provider can move a harness's auth without the member choosing it
/// (`harness_auth`'s defaults), and what it turned on for itself must
/// follow it. Nothing is read while no harness has a choice kept, nor after
/// a change that was skipped.
pub(crate) fn auth_may_move(ctx: &mut Ctx, change: impl FnOnce(&mut Ctx) -> R<Output>) -> R<Output> {
    let out = change(ctx)?;
    if !matches!(out, Output::Skipped { .. }) {
        resync_all_catalog_accounts(ctx)?;
    }
    Ok(out)
}

/// The models `row` serves for a harness alone: on for a harness routed to
/// it ([`harness_wanted_models`]) and off in its catalog.
pub(crate) fn harness_only_models(ctx: &Ctx, row: &Account) -> R<std::collections::BTreeSet<String>> {
    let wanted = harness_wanted_models(ctx, row, &row.catalog)?;
    Ok(wanted.into_keys().filter(|m| row.catalog.models.get(m).is_some_and(|e| !e.enabled)).collect())
}

/// [`resync_harness_models`] for every account with a catalog: what a
/// harness wants goes with it wherever its auth moved, whether a member
/// chose that (`harness.set_auth`) or it followed from a provider or a
/// sign-in being added, removed or switched (`harness_auth`'s defaults).
/// An account already in line is left as it is.
pub(crate) fn resync_all_catalog_accounts(ctx: &mut Ctx) -> R<()> {
    for account in ctx.list::<Account>("1", &[])? {
        if !account.catalog.models.is_empty() && !account.serves.own_turns() {
            resync_harness_models(ctx, &account.name)?;
        }
    }
    Ok(())
}

/// Puts `account`'s `models` back in line with what each harness routed to
/// it wants ([`harness_wanted_models`]): a model the catalog has off that no
/// harness wants now goes, one a harness wants comes. Nothing else moves:
/// one the catalog has on is never added back here (a member may have taken
/// it off the account by hand, `model.update`), and one the catalog does
/// not list (an account of old) stays.
fn resync_harness_models(ctx: &mut Ctx, account: &str) -> R<()> {
    let Some(mut row) = ctx.get::<Account>(account)? else { return Ok(()) };
    if row.catalog.models.is_empty() {
        return Ok(());
    }
    let wanted = harness_wanted_models(ctx, &row, &row.catalog)?;
    let mut models: BTreeMap<String, String> = row
        .models
        .iter()
        .filter(|(model, _)| row.catalog.models.get(*model).is_none_or(|m| m.enabled) || wanted.contains_key(*model))
        .map(|(model, id)| (model.clone(), id.clone()))
        .collect();
    models.extend(wanted);
    if models == row.models {
        return Ok(());
    }
    let before = row.clone();
    super::upkeep::sync_account_models(ctx, &mut row, &models)?;
    let_go_of_models(ctx, &before)?;
    seed_efforts(ctx, account, Some(&before), true)
}

/// The harness a `harness.set_model(s)` names, by id: one pill ships, or
/// one the workspace has a row of; never one pill no longer runs.
fn toggled_harness(ctx: &Ctx, harness: &str) -> R<String> {
    use pill_proto::api::{harness_id, harness_retired, ACCOUNT_HARNESSES, API_ONLY_HARNESSES, PILL_ROUTER_UNREACHABLE};
    named(harness, "a harness")?;
    let id = harness_id(harness);
    if id.is_empty() {
        return invalid("name a harness");
    }
    if harness_retired(&id) {
        return invalid(format!("`{id}` is no longer supported: Google's models run on Antigravity"));
    }
    let shipped = ACCOUNT_HARNESSES.iter().any(|k| k.harness == id) || API_ONLY_HARNESSES.contains(&id.as_str()) || PILL_ROUTER_UNREACHABLE.contains(&id.as_str());
    if !shipped && !ctx.list::<Harness>("1", &[])?.iter().any(|h| harness_id(&h.name) == id) {
        return invalid(format!("no harness is called `{}`", id.chars().take(120).collect::<String>()));
    }
    Ok(id)
}

/// The source a `harness.set_model(s)` is for, checked: the one named, or
/// the one the harness runs on now.
fn toggled_source(ctx: &Ctx, id: &str, source: Option<&str>, routing: &Routing, accounts: &[Account], pill_router: Option<&PillRouter>) -> R<String> {
    use pill_proto::api::{api_only, api_source_provider, harness_kind, provider_fits, SOURCE_ACCOUNT, SOURCE_PILL_ROUTER};
    let Some(source) = source.map(str::trim).filter(|s| !s.is_empty()) else {
        return match pill_proto::api::harness_source_key(id, routing, accounts) {
            Some(source) => Ok(source),
            None => invalid(format!("`{id}` runs on nothing yet: choose how it signs in first, or name the source (`account`, `pill_router` or `api:<provider>`)")),
        };
    };
    if source == SOURCE_ACCOUNT {
        if api_only(id) {
            return invalid(format!("`{id}` has no account of its own: name its API provider (`api:<provider>`) or `pill_router`"));
        }
        return Ok(SOURCE_ACCOUNT.to_owned());
    }
    if source == SOURCE_PILL_ROUTER {
        if pill_router.is_none() {
            return invalid(PILL_ROUTER_NOT_CONNECTED);
        }
        if let Some(why) = pill_router_unreachable_here(ctx, id)? {
            return invalid(why);
        }
        return Ok(SOURCE_PILL_ROUTER.to_owned());
    }
    let Some(name) = api_source_provider(source).map(str::trim).filter(|p| !p.is_empty()) else {
        return invalid("a source is `account`, `pill_router` or `api:<provider>`");
    };
    let kind = harness_kind(id);
    if kind.wires.is_empty() {
        return invalid(format!("`{id}` never reaches the gateway: no API provider can serve it"));
    }
    if let Some(why) = api_unreachable_here(ctx, id, kind)? {
        return invalid(why);
    }
    let Some(row) = accounts.iter().find(|a| a.name == name) else {
        return invalid(format!("no API provider is named `{}`", name.chars().take(120).collect::<String>()));
    };
    if row.kind != AccountKind::Key {
        return invalid(format!("`{name}` is a sign-in, not an API provider"));
    }
    if !provider_fits(row, id) {
        return invalid(format!("`{name}` does not speak a wire `{id}` speaks"));
    }
    Ok(pill_proto::api::api_source_key(name))
}

/// The account a choice on `source` is about: the API provider it names,
/// or the harness's own sign-in at the hub. None on pill-router, or for a
/// harness whose sign-in its node keeps.
fn source_account<'a>(id: &str, source: &str, accounts: &'a [Account]) -> Option<&'a Account> {
    if let Some(name) = pill_proto::api::api_source_provider(source) {
        return accounts.iter().find(|a| a.name == name);
    }
    if source == pill_proto::api::SOURCE_ACCOUNT {
        return pill_proto::api::harness_kind(id).account.and_then(|provider| pill_proto::api::sign_in_of(accounts, provider));
    }
    None
}

/// `model` checked for `harness.set_model(s)`: one `source` has, and, to be
/// turned on, one the harness can run there (its family, its names, the
/// wire it speaks). Its name, trimmed.
#[allow(clippy::too_many_arguments)]
fn toggled_model(id: &str, source: &str, model: &str, enabled: bool, accounts: &[Account], pill_router: Option<&PillRouter>, rows: &[Model]) -> R<String> {
    named(model, "a model's name")?;
    let model = model.trim();
    let shown = || model.chars().take(120).collect::<String>();
    if source == pill_proto::api::SOURCE_PILL_ROUTER {
        let Some(m) = pill_router.and_then(|pr| pill_proto::api::pill_router_model(pr, model)) else {
            return invalid(format!("pill-router routes no model `{}`: sync it first", shown()));
        };
        if enabled && !(pill_proto::api::pill_router_model_runs_in(id, m) && (id == "antigravity" || m.speaks_with(id))) {
            return invalid(format!("`{id}` cannot run `{}` on pill-router (another maker's model, or a wire it does not speak)", shown()));
        }
        // An AI lab's harness runs on pill-router only what it lists itself.
        let native = pill_proto::api::native_bound_applies(id, &pill_proto::api::EffectiveAuth::PillRouter).then(|| pill_proto::api::harness_native_models(id, rows, accounts)).flatten();
        if enabled && native.is_some_and(|native| !pill_proto::api::pill_router_native_allows(id, &native, m, rows)) {
            return invalid(format!("`{id}` does not list `{}` among its own models", shown()));
        }
        return Ok(model.to_owned());
    }
    let row = rows.iter().find(|r| r.name == model);
    match source_account(id, source, accounts) {
        Some(account) => {
            let there = account.catalog.models.get(model).map(|m| m.id.clone()).or_else(|| account.models.get(model).cloned());
            let api = account.kind == AccountKind::Key;
            let Some(there) = there.or_else(|| (!api).then(|| row.map(|r| r.name.clone())).flatten()) else {
                return invalid(format!("`{}` has no model `{}`", account.name, shown()));
            };
            let there = if there.trim().is_empty() { model.to_owned() } else { there };
            if enabled {
                // On its own sign-in it is held to its names or its family,
                // a row or none: what a provider may give it is an API
                // provider's alone.
                let runs = if api {
                    pill_proto::api::provider_model_runs_in(id, model, &there, rows, accounts)
                } else {
                    match row {
                        Some(row) => pill_proto::api::model_runs_in(row, id, accounts),
                        None => pill_proto::api::runs_family(id, pill_proto::catalog::model_family(model).or_else(|| pill_proto::catalog::model_family(&there))),
                    }
                };
                if !runs {
                    return invalid(format!("`{id}` cannot run `{}` (another maker's model, or one its names leave out)", shown()));
                }
            }
        }
        None => {
            let Some(row) = row else {
                return invalid(format!("no model is called `{}`", shown()));
            };
            if enabled && !pill_proto::api::model_runs_in(row, id, accounts) {
                return invalid(format!("`{id}` cannot run `{}` (another maker's model, or one its names leave out)", shown()));
            }
        }
    }
    Ok(model.to_owned())
}

/// `harness.set_model`.
pub(crate) fn harness_set_model(ctx: &mut Ctx, a: &HarnessSetModel) -> R<Output> {
    let models = BTreeMap::from([(a.model.clone(), a.enabled)]);
    set_harness_models(ctx, &a.harness, a.source.as_deref(), &models)
}

/// `harness.set_models`.
pub(crate) fn harness_set_models(ctx: &mut Ctx, a: &HarnessSetModels) -> R<Output> {
    if a.models.is_empty() {
        return invalid("name at least one model");
    }
    if a.models.len() > pill_proto::api::HARNESS_MODELS_BATCH_MOST {
        return invalid(format!("at most {} models at once", pill_proto::api::HARNESS_MODELS_BATCH_MOST));
    }
    set_harness_models(ctx, &a.harness, a.source.as_deref(), &a.models)
}

/// Each of `models` on or off for the harness `harness` alone on `source`
/// ([`Routing::harness_models`]): every one checked before any is set. The
/// source's own switch is never touched, but a model its provider refused
/// to the account is tried again once a harness turns it on (`refused`
/// cleared, as `account.set_model` does). The account's `models` then holds
/// what each harness on it wants ([`harness_wanted_models`]), and
/// pill-router's rows what each harness on it is served.
///
/// `None` for a model clears the harness's word on it: it goes by the
/// source's own switch again. A model so cleared need not be one the source
/// still has (a choice left over from a model it no longer lists).
fn set_harness_models(ctx: &mut Ctx, harness: &str, source: Option<&str>, models: &BTreeMap<String, Option<bool>>) -> R<Output> {
    let id = toggled_harness(ctx, harness)?;
    let (routing, accounts, pill_router) = toggle_auth(ctx)?;
    let source = toggled_source(ctx, &id, source, &routing, &accounts, pill_router.as_ref())?;
    let rows = ctx.list::<Model>("1", &[])?;
    let mut checked: BTreeMap<String, Option<bool>> = BTreeMap::new();
    for (model, on) in models {
        let model = match on {
            None => {
                named(model, "a model's name")?;
                let trimmed = model.trim();
                match pill_proto::api::harness_model_override(&routing, &id, &source, trimmed) {
                    Some(_) => trimmed.to_owned(),
                    None => toggled_model(&id, &source, model, false, &accounts, pill_router.as_ref(), &rows)?,
                }
            }
            Some(on) => toggled_model(&id, &source, model, *on, &accounts, pill_router.as_ref(), &rows)?,
        };
        if checked.insert(model.clone(), *on).is_some_and(|was| was != *on) {
            return invalid(format!("`{}` is named twice, set differently", model.chars().take(120).collect::<String>()));
        }
    }
    let mut ws: Workspace = ctx.need(WORKSPACE_KEY)?;
    let before = ws.routing.harness_models.clone();
    // One entry per harness, however it was written before.
    let mut kept: BTreeMap<String, BTreeMap<String, bool>> = BTreeMap::new();
    let others: Vec<String> = ws.routing.harness_models.keys().filter(|h| pill_proto::api::harness_id(h) == id).cloned().collect();
    for other in others {
        for (src, ms) in ws.routing.harness_models.remove(&other).unwrap_or_default() {
            kept.entry(src).or_default().extend(ms);
        }
    }
    let on_source = kept.entry(source.clone()).or_default();
    for (model, on) in &checked {
        match on {
            Some(on) => {
                on_source.insert(model.clone(), *on);
            }
            None => {
                on_source.remove(model);
            }
        }
    }
    if on_source.len() > pill_proto::api::HARNESS_MODELS_PER_SOURCE_MOST {
        return invalid(format!("a harness keeps a choice of at most {} models on one source", pill_proto::api::HARNESS_MODELS_PER_SOURCE_MOST));
    }
    // A source, or a harness, left with no choice at all is dropped.
    kept.retain(|_, models| !models.is_empty());
    if !kept.is_empty() {
        ws.routing.harness_models.insert(id.clone(), kept);
    }
    // A model its provider refused to the account, turned on by a member
    // for this harness: tried again.
    let account = source_account(&id, &source, &accounts).map(|a| a.name.clone());
    let mut row = match &account {
        Some(name) => Some(ctx.need::<Account>(name)?),
        None => None,
    };
    let mut tried_again: Vec<String> = Vec::new();
    if let Some(row) = row.as_mut() {
        let mut custom = row.catalog.custom_count();
        for (model, _) in checked.iter().filter(|(_, on)| **on == Some(true)) {
            if let Some(entry) = row.catalog.models.get_mut(model).filter(|m| m.refused.is_some()) {
                // One kept only for its refusal is the member's from then,
                // so it counts among those named by hand.
                if entry.source == ModelSource::Custom && entry.learned_hidden {
                    if custom >= pill_proto::catalog::CATALOG_MOST {
                        return invalid(format!("an account has at most {} custom models", pill_proto::catalog::CATALOG_MOST));
                    }
                    custom += 1;
                }
                entry.refused = None;
                entry.refused_off = false;
                entry.learned_hidden = false;
                tried_again.push(model.clone());
            }
        }
    }
    // What the account would serve then stays within what a provider may
    // serve ([`pill_proto::api::API_MODELS_MOST`]), checked before anything
    // is written. A soft limit only: a later change to its catalog counts
    // the catalog's own on-models alone (`put_catalog`, `api_models_beside`),
    // so models a harness turned on for itself never get it refused.
    if let Some(row) = row.as_ref().filter(|r| r.api.is_some()) {
        let mut served = row.catalog.enabled();
        let mut now = served.clone();
        served.extend(wanted_by_harnesses(&ws.routing, &accounts, row, &row.catalog));
        now.extend(wanted_by_harnesses(&routing, &accounts, row, &row.catalog));
        let grows = served.len() > now.len();
        if grows && served.len() > pill_proto::api::API_MODELS_MOST {
            return invalid(format!(
                "`{}` would serve {} models with these on, and a provider serves at most {}: turn others off first",
                row.name,
                served.len(),
                pill_proto::api::API_MODELS_MOST
            ));
        }
    }
    let cleared = !tried_again.is_empty();
    if let Some(row) = row.as_mut().filter(|_| cleared) {
        ctx.put(row)?;
        ctx.emit(EventKind::AccountUpdated, ctx::row_ref(row), json!({ "catalog": { "tried_again": tried_again, "harness": id } }));
    }
    if ws.routing.harness_models == before && !cleared {
        return skipped("it is that already");
    }
    if ws.routing.harness_models != before {
        let words = pill_router_words(ctx)?;
        ctx.put(&mut ws)?;
        ctx.emit(EventKind::WorkspaceRoutingSet, ctx::row_ref(&ws), routing_said(&ws.routing, true));
        pill_router_words_moved(ctx, words)?;
    }
    if let Some(name) = &account {
        resync_harness_models(ctx, name)?;
    }
    if source == pill_proto::api::SOURCE_PILL_ROUTER {
        pill_router_model_rows(ctx)?;
    }
    Ok(Output::Done)
}

// ------------------------------------------------------------- pill-router

/// The harnesses shipped that reach the gateway (their settings point them
/// at `{address}` with the thread's `{token}`: Muse Code over OpenAI's
/// Responses API), or Antigravity, which runs on a lease of pill-router's.
const PILL_ROUTER_SHIPPED: &[&str] = &["claude-code", "codex", "opencode", "pi", "antigravity", "muse", "codex-security"];

/// Why `id` (a harness's id) cannot be put on pill-router, where it
/// cannot: one pill never points at the gateway (none shipped now), or one a
/// member added whose settings name neither the gateway's `{address}` nor
/// the thread's `{token}`.
fn pill_router_unreachable_here(ctx: &Ctx, id: &str) -> R<Option<String>> {
    if let Some(why) = pill_proto::api::pill_router_unreachable(id) {
        return Ok(Some(why));
    }
    if PILL_ROUTER_SHIPPED.contains(&id) {
        return Ok(None);
    }
    let rows = ctx.list::<Harness>("1", &[])?;
    let reaches = rows
        .iter()
        .filter(|h| pill_proto::api::harness_id(&h.name) == id)
        .any(|h| h.settings.values().any(|v| v.contains("{address}") || v.contains("{token}")));
    Ok((!reaches).then(|| format!("`{id}`'s settings never point it at the gateway (no `{{address}}` or `{{token}}`), so pill-router cannot serve it: keep it on its own account")))
}


/// What `workspace.pill_router_set` says of pill-router: never its key.
fn pill_router_said(pr: Option<&PillRouter>) -> serde_json::Value {
    match pr {
        Some(pr) => json!({ "url": pr.url, "enabled": pr.enabled, "has_key": pr.has_key }),
        None => serde_json::Value::Null,
    }
}

/// The workspace and its pill-router, or why there is none.
fn connected(ctx: &Ctx) -> R<(Workspace, PillRouter)> {
    let ws: Workspace = ctx.need(WORKSPACE_KEY)?;
    match ws.pill_router.clone() {
        Some(pr) => Ok((ws, pr)),
        None => invalid(PILL_ROUTER_NOT_CONNECTED),
    }
}

/// `pill_router.connect`. At the address it is connected at already, what
/// the hub synced of it (its models and a member's choice of each) stays;
/// at another, it starts again with none. Whether the hub holds its key is
/// the hub's to say (`has_key`): the key itself never reaches the record.
pub(crate) fn pill_router_connect(ctx: &mut Ctx, a: &PillRouterConnect) -> R<Output> {
    let url = match pill_proto::api::check_pill_router_url(&a.url) {
        Ok(url) => url,
        Err(why) => return invalid(why),
    };
    let mut ws: Workspace = ctx.need(WORKSPACE_KEY)?;
    let enabled = a.enabled.unwrap_or(true);
    let next = match ws.pill_router.clone() {
        Some(mut was) if was.url == url => {
            was.enabled = enabled;
            was.has_key = a.has_key;
            was
        }
        _ => PillRouter { url, enabled, has_key: a.has_key, status: None, models: BTreeMap::new() },
    };
    // Never skipped: a connect told again may carry a new key, which the
    // hub takes up as it hears of it (`workspace.pill_router_set`).
    ws.pill_router = Some(next);
    let words = pill_router_words(ctx)?;
    ctx.put(&mut ws)?;
    ctx.emit(EventKind::PillRouterSet, ctx::row_ref(&ws), pill_router_said(ws.pill_router.as_ref()));
    pill_router_words_moved(ctx, words)?;
    if a.verify && enabled {
        ctx.emit(EventKind::PillRouterSyncWanted, ctx::row_ref(&ws), json!({}));
    }
    pill_router_model_rows(ctx)?;
    Ok(Output::Done)
}

/// `pill_router.update`. A new address forgets how the old one answered and
/// what it routed: nothing of the old router's is served at the new one
/// before the hub has looked at it.
pub(crate) fn pill_router_update(ctx: &mut Ctx, a: &PillRouterUpdate) -> R<Output> {
    let (mut ws, before) = connected(ctx)?;
    if a.clear_key && a.has_key == Some(true) {
        return invalid("a new key and `clear_key` do not go together");
    }
    let mut pr = before.clone();
    let mut pruned = false;
    if let Some(url) = &a.url {
        let url = match pill_proto::api::check_pill_router_url(url) {
            Ok(url) => url,
            Err(why) => return invalid(why),
        };
        if url != pr.url {
            pr.url = url;
            pr.status = None;
            pr.models = BTreeMap::new();
            // What each harness chose of the old router's models goes too.
            pruned = prune_harness_models(&mut ws.routing, |_, source| source == pill_proto::api::SOURCE_PILL_ROUTER);
        }
    }
    if let Some(enabled) = a.enabled {
        pr.enabled = enabled;
    }
    if a.clear_key {
        pr.has_key = false;
    } else if let Some(has_key) = a.has_key {
        pr.has_key = has_key;
    }
    // A key pasted is a change whatever the row says: the hub takes the
    // new one up, and lets the leases of the old go.
    let changed = pr != before || a.has_key == Some(true);
    if !changed && !a.verify {
        return skipped("it is that already");
    }
    let on = pr.enabled;
    ws.pill_router = Some(pr);
    if changed {
        let words = pill_router_words(ctx)?;
        ctx.put(&mut ws)?;
        ctx.emit(EventKind::PillRouterSet, ctx::row_ref(&ws), pill_router_said(ws.pill_router.as_ref()));
        if pruned {
            // The harnesses' choices of the old router's models alone.
            ctx.emit(EventKind::WorkspaceRoutingSet, ctx::row_ref(&ws), routing_said(&ws.routing, true));
        }
        pill_router_words_moved(ctx, words)?;
        pill_router_model_rows(ctx)?;
    }
    if a.verify && on {
        ctx.emit(EventKind::PillRouterSyncWanted, ctx::row_ref(&ws), json!({}));
    }
    Ok(Output::Done)
}

/// `pill_router.sync`: nothing changes here; the hub looks at pill-router
/// and says what it found (`hub.pill_router_synced`).
pub(crate) fn pill_router_sync(ctx: &mut Ctx, _a: &PillRouterSync) -> R<Output> {
    let (ws, _) = connected(ctx)?;
    ctx.emit(EventKind::PillRouterSyncWanted, ctx::row_ref(&ws), json!({}));
    Ok(Output::Done)
}

/// `pill_router.set_model`: the member's choice, kept across syncs.
pub(crate) fn pill_router_set_model(ctx: &mut Ctx, a: &PillRouterSetModel) -> R<Output> {
    let (mut ws, mut pr) = connected(ctx)?;
    let id = a.model.trim();
    let Some(model) = pr.models.get_mut(id) else {
        return invalid(format!("pill-router routes no model `{}`: sync it first", id.chars().take(120).collect::<String>()));
    };
    if model.enabled == a.enabled {
        return skipped("it is that already");
    }
    model.enabled = a.enabled;
    let id = model.id.clone();
    let detail = json!({ "model": id, "enabled": a.enabled });
    ws.pill_router = Some(pr);
    let words = pill_router_words(ctx)?;
    ctx.put(&mut ws)?;
    ctx.emit(EventKind::PillRouterModelSet, ctx::row_ref(&ws), detail);
    pill_router_words_moved(ctx, words)?;
    pill_router_model_rows(ctx)?;
    Ok(Output::Done)
}

/// The model rows pill-router keeps, as it stands now. Each model it
/// routes that the member left on, while it is connected and on, has a row:
/// one the record had none of is added, with no account (pill-router is no
/// account row, and no account's name is ever put on it), and marked as
/// pill-router's (`from_pill_router`). Of the rows it added, one no account
/// serves is removed once it stops routing it (a later look drops it, the
/// member turns it or pill-router off, a new address, a disconnect), so the
/// id is unknown to the record again, as it was before. One handed to it
/// ([`retire_superseded_leased`], [`hub_harness_models_discovered`]) counts
/// as added. A row it did not
/// add (a member's, a catalog's, an account's), one a member has since
/// changed (`model.update` clears the mark), or one an account serves now,
/// is never removed. The efforts of one it did add follow it
/// ([`pill_router_efforts`]).
///
/// A row that is off comes back up once pill-router serves it again
/// ([`crate::derive::pill_router_raises`]): answering as it should, routing
/// it on and able to serve it now (`available`); a row of its own whatever
/// harness is on it, a row an account serves (Antigravity's leased account,
/// one a gateway outage left off) where a harness on pill-router runs it.
/// Said as the gateway says a model's state (`ModelStateSet`), so turns
/// waiting on it look again. Never a row a member turned off
/// (`model.update` with no account), one only a harness off pill-router
/// runs, or one pill-router says it cannot serve now; and a row that is up
/// is never put off or limited here, whatever pill-router says of it.
fn pill_router_model_rows(ctx: &mut Ctx) -> R<()> {
    // A leased account pill-router takes the place of goes first, so its
    // models are pill-router's below.
    retire_superseded_leased(ctx)?;
    let (pr, on_pr, routing) = pill_router_support(ctx)?;
    // On for the member, or for a harness on pill-router alone.
    let wanted = |m: &PillRouterModel| crate::derive::pill_router_wanted(m, &on_pr, &routing);
    let routed = |id: &str| pr.as_ref().and_then(|pr| pr.models.get(id)).is_some_and(wanted);
    if let Some(pr) = &pr {
        for model in pr.models.values().filter(|m| wanted(m)) {
            // pill-router's word on its efforts; where it says none (an
            // older pill-router, or a provider that names none), its
            // family's for a row that has none yet. A row with efforts
            // keeps them through a look naming none.
            let family = || if model.efforts.is_empty() { pill_proto::catalog::family_efforts(&model.id) } else { model.efforts.clone() };
            if let Some(row) = ctx.get::<Model>(&model.id)? {
                let efforts = if row.efforts.is_empty() { family() } else { model.efforts.clone() };
                pill_router_efforts(ctx, row, &efforts)?;
                // Its speeds: pill-router's word alone (`["standard"]` too);
                // none said is not known, and clears the row's.
                if let Some(row) = ctx.get::<Model>(&model.id)? {
                    pill_router_speeds(ctx, row, &model.speeds)?;
                }
                continue;
            }
            let efforts = family();
            let by = (!efforts.is_empty()).then_some(ModelLevelsBy::PillRouter);
            super::setup::model_add_by(ctx, &ModelAdd { name: model.id.clone(), names: ModelNames::default(), efforts, accounts: Vec::new() }, by)?;
            let mut row: Model = ctx.need(&model.id)?;
            row.from_pill_router = true;
            row.speeds = model.speeds.clone();
            row.speeds_by = (!row.speeds.is_empty()).then_some(ModelLevelsBy::PillRouter);
            ctx.put(&mut row)?;
        }
    }
    for mut row in ctx.list::<Model>("1", &[])? {
        if row.from_pill_router && row.accounts.is_empty() && !routed(&row.name) {
            // No longer routed: the row goes, as `model.remove` takes one,
            // and the id is one the record does not know again, as before
            // pill-router routed it (taken to be up). A harness off
            // pill-router that runs it on its own sign-in is never left
            // waiting on an `Off` row; a role naming it is left as it is.
            ctx.remove(RowKind::Model, &row.name)?;
            ctx.emit(EventKind::ModelRemoved, RowRef::new(RowKind::Model, row.name.as_str()), json!({ "from_pill_router": true }));
            continue;
        }
        if row.state != ModelState::Off || !crate::derive::pill_router_raises(&row, pr.as_ref(), &on_pr, &routing) {
            continue;
        }
        let from = std::mem::replace(&mut row.state, ModelState::Up);
        row.off_since = None;
        ctx.put(&mut row)?;
        ctx.emit(EventKind::ModelStateSet, ctx::row_ref(&row), json!({ "from": from, "to": row.state, "why": "pill-router serves it" }));
    }
    Ok(())
}

/// Whether pill-router still supplies the model row `model`, so that
/// nothing taken away (an account, an API provider, a harness's name for
/// it or its listing of it) prunes it, and with it every role, fallback,
/// workspace model, dictation cleanup and thread naming it: the row stays
/// (off where nothing serves it this minute) and is the member's choice
/// still. Asked with what [`pill_router_support`] reads: pill-router while
/// connected and on, the harnesses on it, and the workspace's routing.
///
/// Wider than [`crate::derive::pill_router_carries`], which says whether a
/// row stays up: never a row a member turned off (`member_off`); else
/// pill-router routes it and it is on there, for the member or a harness on
/// pill-router alone ([`crate::derive::pill_router_wanted`]), whether or not
/// it answers as it should this minute (`status`), can serve it now
/// (`available`), or any harness is on it yet (an account removed just
/// before its harness is put on pill-router). Before pill-router has listed
/// any model (connected, not looked at yet, or every look so far failed),
/// a model of a family some harness on pill-router runs
/// ([`pill_proto::api::runs_model_id`]) is taken to be its too, so a first
/// look that has not landed yet never wipes the member's choices
/// (incident `bugs/triage #36185`). That errs on the side of keeping: with
/// a harness of any family on pill-router (OpenCode, Pi), no removal
/// prunes until pill-router has listed something, and an id it then never
/// lists stays, off, until the member removes it (but for a row handed to
/// pill-router, below).
///
/// A row kept as its account, its API provider or its harness is removed
/// (`harness.remove`) is the row it was: never made pill-router's own
/// (`from_pill_router` stays false), so it keeps the efforts it had
/// ([`pill_router_efforts`] leaves it) and is never removed by a look that
/// no longer routes it, as with a row whose last account stopped serving
/// it ([`serves_no_longer`]). One kept as no node lists its harness's
/// models any more (`none_listed`, [`hub_harness_models_discovered`]), the
/// harness still added, is handed to pill-router instead
/// (`from_pill_router`), its state as it was: it takes pill-router's
/// efforts from then on, and goes the next time pill-router's rows are
/// looked at ([`pill_router_model_rows`]) with pill-router not routing it.
/// Before pill-router has listed any model that is after a failed look or a
/// change of routing too.
pub(crate) fn pill_router_supports_model(model: &Model, pr: Option<&PillRouter>, on_pr: &[String], routing: &Routing) -> bool {
    if model.member_off {
        return false;
    }
    let Some(pr) = pr.filter(|pr| pr.enabled) else { return false };
    if let Some(m) = pill_proto::api::pill_router_model(pr, &model.name) {
        return crate::derive::pill_router_wanted(m, on_pr, routing);
    }
    pr.models.is_empty() && on_pr.iter().any(|harness| pill_proto::api::runs_model_id(harness, &model.name))
}

/// The workspace's pill-router while it is connected and on, the harnesses
/// put on it ([`crate::derive::pill_router_harnesses`]), and the
/// workspace's routing, from one read of the workspace: all
/// [`pill_router_supports_model`], [`crate::derive::pill_router_carries`]
/// and [`crate::derive::pill_router_raises`] are asked with. None and none
/// (with the routing) while it is not.
pub(crate) fn pill_router_support(ctx: &Ctx) -> R<(Option<PillRouter>, Vec<String>, Routing)> {
    let Some(ws) = ctx.get::<Workspace>(WORKSPACE_KEY)? else { return Ok((None, Vec::new(), Routing::default())) };
    let Some(pr) = ws.pill_router.clone().filter(|pr| pr.enabled) else { return Ok((None, Vec::new(), ws.routing)) };
    let mut harnesses: Vec<String> = ctx.list::<Harness>("1", &[])?.into_iter().map(|h| h.name).collect();
    harnesses.extend(pill_proto::api::ACCOUNT_HARNESSES.iter().map(|k| k.harness.to_owned()));
    let accounts = ctx.list::<Account>("1", &[])?;
    let on_pr = crate::derive::pill_router_harnesses(&harnesses, &ws.routing, &accounts);
    Ok((Some(pr), on_pr, ws.routing))
}

/// The efforts pill-router offers a model at (Antigravity's grant broker's
/// slugs of it, [`PillRouterModel::efforts`]), put on its row where the row
/// is pill-router's own (`from_pill_router`, no account), and never on one an
/// account serves or over efforts a member named ([`members_own`]). Any other
/// row it carries, one whose names alone a member changed among them, follows
/// it by whose word its efforts are ([`pill_router_words_moved`]).
///
/// Where pill-router says none, a row with none yet takes the model's
/// family's ([`pill_proto::catalog::family_efforts`]); none at all leaves the
/// row's as they are. A turn on the base name then names the slug for its
/// effort (`gemini-4-neon` at `high` is leased as `gemini-4-neon-high`), as
/// with Antigravity's own account.
fn pill_router_efforts(ctx: &mut Ctx, mut row: Model, efforts: &[String]) -> R<()> {
    if efforts.is_empty() || members_own(&row) || !row.from_pill_router || !row.accounts.is_empty() {
        return Ok(());
    }
    let word = Word { levels: efforts.to_vec(), by: ModelLevelsBy::PillRouter };
    put_levels(ctx, &mut row, Some(word), None, |_| "as pill-router serves it".to_owned())?;
    Ok(())
}

/// The speeds (service tiers) pill-router offers a model at
/// ([`PillRouterModel::speeds`]), put on its row where the row is
/// pill-router's own, as its efforts are ([`pill_router_efforts`]).
/// `["standard"]` (a route whose known targets serve `standard` alone) is
/// kept as said; none (an older pill-router, or a route that lost its
/// known targets) clears the row's: not known, so a turn asks nothing
/// faster than `standard` ([`pill_proto::api::clamp_speed`]), the picks
/// kept as they are. Its `default_speed` is never put anywhere: a turn
/// naming no speed runs at `standard`.
fn pill_router_speeds(ctx: &mut Ctx, mut row: Model, speeds: &[String]) -> R<()> {
    if (row.speeds.is_empty() && speeds.is_empty()) || !row.from_pill_router || !row.accounts.is_empty() {
        return Ok(());
    }
    let word = Word { levels: speeds.to_vec(), by: ModelLevelsBy::PillRouter };
    put_levels(ctx, &mut row, None, Some(word), |_| "as pill-router serves it".to_owned())?;
    Ok(())
}

/// `pill_router.disconnect`. Every harness on pill-router is left on API
/// with no provider chosen, as one whose API provider is removed is
/// (`unroute`): its turns are refused until the member chooses again, and
/// never moved to its own account, a sign-in leased elsewhere or another
/// provider behind their back, so nothing is run or billed that they did
/// not choose. The hub lets the key go (`pill-router:key`).
pub(crate) fn pill_router_disconnect(ctx: &mut Ctx, _a: &PillRouterDisconnect) -> R<Output> {
    let mut ws: Workspace = ctx.need(WORKSPACE_KEY)?;
    if ws.pill_router.is_none() {
        return skipped("pill-router is not connected");
    }
    let was_in_use = sign_ins_in_use(ctx)?;
    ws.pill_router = None;
    let before = ws.routing.harnesses.clone();
    // One that never reaches the gateway (none shipped now) goes back to its
    // own sign-in: no API provider could ever be chosen for it.
    ws.routing.harnesses.retain(|h, auth| !(auth.mode == pill_proto::api::AuthMode::PillRouter && pill_proto::api::gateway_unreachable(h)));
    for auth in ws.routing.harnesses.values_mut() {
        if auth.mode == pill_proto::api::AuthMode::PillRouter {
            *auth = pill_proto::api::HarnessAuth { mode: pill_proto::api::AuthMode::Api, provider: None };
        }
    }
    let sources_before = ws.routing.harness_sources.clone();
    for sources in ws.routing.harness_sources.values_mut() {
        sources.pill_router = false;
    }
    sync_primary_sources(&mut ws.routing);
    let pruned = prune_harness_models(&mut ws.routing, |_, source| source == pill_proto::api::SOURCE_PILL_ROUTER);
    let unrouted = ws.routing.harnesses != before || ws.routing.harness_sources != sources_before || pruned;
    let words = pill_router_words(ctx)?;
    ctx.put(&mut ws)?;
    ctx.emit(EventKind::PillRouterSet, ctx::row_ref(&ws), serde_json::Value::Null);
    if unrouted {
        ctx.emit(EventKind::WorkspaceRoutingSet, ctx::row_ref(&ws), json!(ws.routing));
    }
    pill_router_words_moved(ctx, words)?;
    pill_router_model_rows(ctx)?;
    sync_sign_in_connect_asks(ctx, Some(&was_in_use))?;
    Ok(Output::Done)
}

/// A model as the hub synced it, made plain: its lists checked, trimmed
/// and without repeats, its input block too
/// ([`pill_proto::PillRouterInput::normalized`]). None where its id is not
/// one.
fn synced_model(m: &PillRouterModel) -> Option<PillRouterModel> {
    use pill_proto::api::{check_model_id, harness_id, PILL_ROUTER_LIST_MOST};
    let id = check_model_id(&m.id).ok()?;
    let mut aliases: Vec<String> = Vec::new();
    for alias in m.aliases.iter().filter_map(|a| check_model_id(a).ok()) {
        if alias != id && !aliases.contains(&alias) && aliases.len() < PILL_ROUTER_LIST_MOST {
            aliases.push(alias);
        }
    }
    let mut wires: Vec<PillRouterWire> = Vec::new();
    for wire in &m.wires {
        if !wires.contains(wire) && wires.len() < PILL_ROUTER_LIST_MOST {
            wires.push(*wire);
        }
    }
    let mut harnesses: Vec<String> = Vec::new();
    for harness in m.harnesses.iter().map(|h| harness_id(h)) {
        let fits = !harness.is_empty() && harness.len() <= 40 && harness.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        if fits && !harnesses.contains(&harness) && harnesses.len() < PILL_ROUTER_LIST_MOST {
            harnesses.push(harness);
        }
    }
    let efforts = pill_proto::api::known_efforts(m.efforts.iter().map(String::as_str));
    let speeds = pill_proto::api::known_speeds(m.speeds.iter().map(String::as_str));
    let default_speed = m.default_speed.as_deref().and_then(pill_proto::catalog::normalize_speed).map(str::to_owned);
    let tier_kinds = pill_proto::api::known_tier_kinds(m.tier_kinds.iter().map(String::as_str));
    Some(PillRouterModel { id, aliases, wires, harnesses, available: m.available, http_tools_supported: m.http_tools_supported, enabled: true, efforts, speeds, default_speed, input: m.input.as_ref().map(pill_proto::PillRouterInput::normalized), tier_kinds })
}

/// The models `next` serves (on and available) that were not served at the
/// last look: pill-router answering ok again after it did not, a model new
/// to it, or one that was unavailable or off. In id order.
fn models_available_again(
    prev: &BTreeMap<String, PillRouterModel>,
    next: &BTreeMap<String, PillRouterModel>,
    was_ok: bool,
) -> Vec<String> {
    next.values()
        .filter(|m| m.enabled && m.available)
        .filter(|m| {
            !was_ok
                || prev
                    .get(&m.id)
                    .is_none_or(|before| !before.available || !before.enabled)
        })
        .map(|m| m.id.clone())
        .collect()
}

/// The models `next` serves (on and available) that were served at the last
/// look too, and are now routed otherwise: to other harnesses, by other
/// aliases, in other wires or on other tiers (a subscription gone or back,
/// which is what has a model on for Muse Code by default). In id order, and
/// whatever order each list came in. One served anew is
/// [`models_available_again`]'s.
fn models_routed_otherwise(prev: &BTreeMap<String, PillRouterModel>, next: &BTreeMap<String, PillRouterModel>) -> Vec<String> {
    fn moved<T: Ord>(before: &[T], now: &[T]) -> bool {
        before.iter().collect::<BTreeSet<_>>() != now.iter().collect::<BTreeSet<_>>()
    }
    let served = |m: &&PillRouterModel| m.enabled && m.available;
    next.values()
        .filter(served)
        .filter(|m| {
            prev.get(&m.id)
                .filter(served)
                .is_some_and(|before| {
                    moved(&before.harnesses, &m.harnesses) || moved(&before.aliases, &m.aliases) || moved(&before.wires, &m.wires) || moved(&before.tier_kinds, &m.tier_kinds)
                })
        })
        .map(|m| m.id.clone())
        .collect()
}

/// What `status` says of pill-router's Sound server: as new turns are given
/// it, and as turns that have it keep it. One that no account could serve
/// and is then gone for good differs in the second alone.
fn sound_said(status: Option<&PillRouterStatus>) -> (Option<PillRouterSound>, Option<PillRouterSound>) {
    (status.and_then(PillRouterStatus::sound_now).cloned(), status.and_then(PillRouterStatus::sound_held).cloned())
}

/// `hub.pill_router_synced`: how pill-router answered, and what it routes.
/// Answered with models, its list takes the place of the one kept: a model
/// it still routes keeps the member's choice of it, a new one is on, and
/// one it no longer routes goes. Answered with none (a router starting up,
/// its accounts not loaded yet), or not answered, the list kept stays as it
/// is, as an account's catalog does when its provider lists nothing
/// (`hub_models_discovered`): a passing gap never wipes the member's
/// choices.
pub(crate) fn hub_pill_router_synced(ctx: &mut Ctx, a: &HubPillRouterSynced) -> R<Output> {
    let mut ws: Workspace = ctx.need(WORKSPACE_KEY)?;
    let now = ctx.now;
    let Some(pr) = ws.pill_router.as_mut() else {
        return skipped("pill-router is not connected");
    };
    // A look at another address, or with a key since put or let go, is of
    // a pill-router no longer there: never kept.
    if a.url.as_deref().is_some_and(|url| url != pr.url) || a.has_key.is_some_and(|has_key| has_key != pr.has_key) {
        return skipped("pill-router was changed while it was looked at");
    }
    let was_ok = pr.status.as_ref().is_some_and(|status| status.ok);
    let had_capabilities = pr.status.as_ref().is_some_and(|status| status.ok && status.capabilities_endpoint);
    let sound_before = sound_said(pr.status.as_ref());
    // A look that failed (pill-router restarting, a passing outage) says
    // nothing of what it takes: the version a look of this very address
    // said is kept. One that answered says it again, 0 included; another
    // address, or none connected, starts with no status at all.
    let feedback_usage = if a.status.ok { a.status.grant_feedback_usage } else { pr.status.as_ref().map_or(0, |status| status.grant_feedback_usage) };
    // Whether it leases Antigravity's account likewise: a failed look never
    // says it stopped, so a passing outage never brings the leased account
    // back beside pill-router.
    let antigravity_broker = if a.status.ok { a.status.antigravity_broker } else { pr.status.as_ref().is_some_and(|status| status.antigravity_broker) };
    // Its Sound server likewise: a failed look never says it went, so a
    // turn that has it goes on with what it rendered. An answer that names
    // none says it did.
    let sound = if a.status.ok { a.status.sound.clone().and_then(PillRouterSound::checked) } else { pr.status.as_ref().and_then(|status| status.sound.clone()) };
    let short = |text: &Option<String>, most: usize| text.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(|t| t.chars().filter(|c| !c.is_control()).take(most).collect::<String>());
    pr.status = Some(PillRouterStatus {
        ok: a.status.ok,
        checked_at: now,
        version: short(&a.status.version, 80),
        data_plane_protected: a.status.data_plane_protected,
        antigravity_broker,
        capabilities_endpoint: a.status.capabilities_endpoint,
        grant_feedback_usage: feedback_usage,
        cause: short(&a.status.cause, 300),
        sound,
    });
    let sound_changed = sound_before != sound_said(pr.status.as_ref());
    // Only beside an answer before that was ok: one that answers again, or
    // for the first time, says all of it as `recovered`.
    let capabilities_gained = was_ok && a.status.ok && a.status.capabilities_endpoint && !had_capabilities;
    let mut available_again: Vec<String> = Vec::new();
    let mut routing_changed: Vec<String> = Vec::new();
    if a.status.ok {
        let mut next: BTreeMap<String, PillRouterModel> = BTreeMap::new();
        for model in a.models.iter().filter_map(synced_model) {
            if next.len() >= pill_proto::api::PILL_ROUTER_MODELS_MOST {
                break;
            }
            let mut model = model;
            model.enabled = pr.models.get(&model.id).is_none_or(|kept| kept.enabled);
            next.insert(model.id.clone(), model);
        }
        if !next.is_empty() {
            available_again = models_available_again(&pr.models, &next, was_ok);
            if was_ok {
                routing_changed = models_routed_otherwise(&pr.models, &next);
            }
            pr.models = next;
        }
    }
    // `recovered`: it answers as it should again after it did not (or for
    // the first time), which may lift turns refused meanwhile; an answer
    // like the last one lifts nothing. `available_again`: the models it
    // serves now that it did not serve at the last look, each of which may
    // lift the turns that wait on it.
    // `sound_changed`, only where so: its Sound server came, went or moved,
    // so what threads are given of it is worked out again.
    // `capabilities_gained`, only where so: it says what it serves now, and
    // did not at its last answer. `routing_changed`, only where any: the
    // models it served then and serves now by other harnesses, aliases,
    // wires or tiers. Either may lift a turn refused for what it said
    // before.
    let mut detail = json!({ "ok": a.status.ok, "was_ok": was_ok, "recovered": a.status.ok && !was_ok, "models": pr.models.len(), "available_again": available_again });
    if sound_changed {
        detail["sound_changed"] = json!(true);
    }
    if capabilities_gained {
        detail["capabilities_gained"] = json!(true);
    }
    if !routing_changed.is_empty() {
        detail["routing_changed"] = json!(routing_changed);
    }
    let words = pill_router_words(ctx)?;
    ctx.put(&mut ws)?;
    ctx.emit(EventKind::PillRouterSynced, ctx::row_ref(&ws), detail);
    pill_router_words_moved(ctx, words)?;
    // Each model it routes is one the workspace can choose, with no account.
    pill_router_model_rows(ctx)?;
    Ok(Output::Done)
}

/// Calls off a sign-in under way. One already with the provider is not.
pub(crate) fn cancel_sign_in(ctx: &mut Ctx, a: &OnAccount) -> R<Output> {
    ctx.need::<Account>(&a.account)?;
    let Some(mut row) = ctx.get::<SignIn>(&a.account)? else {
        return skipped("no sign-in was started for this account");
    };
    match row.state {
        SignInState::Waiting => {}
        SignInState::Checking => return conflict("what was handed in is already with the provider: wait for how it ends"),
        _ => return skipped("the sign-in has ended already"),
    }
    row.state = SignInState::Failed;
    row.cause = Some(SIGN_IN_CALLED_OFF.to_owned());
    ctx.put(&mut row)?;
    ctx.emit(EventKind::SignInEnded, ctx::row_ref(&row), json!({ "state": row.state, "cause": row.cause }));
    Ok(Output::Done)
}

/// Why a sign-in the member called off ended.
pub const SIGN_IN_CALLED_OFF: &str = "the sign-in was called off";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_models_output_is_never_more_than_its_window() {
        let patch = |window: Option<u64>, most: Option<u64>| ModelCapsPatch { context_window: window, max_output_tokens: most, ..Default::default() };
        assert!(caps_checked(&patch(Some(8_000), Some(16_000))).is_err());
        for ok in [patch(Some(8_000), Some(8_000)), patch(Some(200_000), Some(32_000)), patch(Some(0), Some(16_000)), patch(Some(8_000), Some(0)), patch(None, Some(16_000)), patch(Some(8_000), None)] {
            assert!(caps_checked(&ok).is_ok(), "{ok:?}");
        }
        assert!(caps_checked(&patch(Some(pill_proto::catalog::CONTEXT_WINDOW_MOST + 1), None)).is_err());
    }

    /// B133: a model pill-router serves again (unavailable, off or unknown
    /// at the last look, or every model when it answers ok again) is named
    /// in `available_again`; one it still serves, or still does not, is not.
    #[test]
    fn models_available_again_names_only_models_served_anew() {
        let m = |id: &str, available: bool, enabled: bool| {
            (
                id.to_owned(),
                PillRouterModel {
                    id: id.into(),
                    aliases: Vec::new(),
                    wires: Vec::new(),
                    harnesses: Vec::new(),
                    available,
                    http_tools_supported: false,
                    enabled,
                    efforts: Vec::new(),
                    speeds: Vec::new(),
                    default_speed: None,
                    input: None,
                    tier_kinds: Vec::new(),
                },
            )
        };
        let prev = BTreeMap::from([
            m("a", false, true),
            m("b", true, true),
            m("c", true, false),
            m("d", false, true),
        ]);
        let next = BTreeMap::from([
            m("a", true, true),
            m("b", true, true),
            m("c", true, true),
            m("d", false, true),
            m("e", true, true),
            m("f", true, false),
        ]);
        // a: unavailable -> available; c: off -> on; e: new. b steady, d still unavailable, f new but off.
        assert_eq!(
            models_available_again(&prev, &next, true),
            vec!["a", "c", "e"]
        );
        // Not ok at the last look: every model it serves now.
        assert_eq!(
            models_available_again(&prev, &next, false),
            vec!["a", "b", "c", "e"]
        );
        // A steady look names none.
        assert!(models_available_again(&next, &next, true).is_empty());
    }

    /// B133: `hub.pill_router_synced` says which models came back in its
    /// event, and an answer like the last one says none.
    #[test]
    fn pill_router_synced_says_which_models_are_available_again() {
        use crate::store::SqliteStore;
        use crate::RecordStore;
        const AT: Millis = 1_794_873_600_000;
        let mut store = SqliteStore::in_memory().unwrap();
        let owner = store.init("A workspace", "The owner", AT).unwrap();
        store
            .apply(
                &Envelope::new(
                    "connect",
                    Actor::Member { member: owner },
                    Command::PillRouterConnect(PillRouterConnect {
                        url: "http://127.0.0.1:8317".into(),
                        enabled: None,
                        verify: false,
                        has_key: false,
                        key: None,
                        secret_ref: None,
                    }),
                ),
                AT,
            )
            .unwrap();
        let model = |id: &str, available: bool| PillRouterModel {
            id: id.into(),
            aliases: Vec::new(),
            wires: vec![PillRouterWire::Anthropic],
            harnesses: vec!["claude-code".into()],
            available,
            http_tools_supported: false,
            enabled: true,
            efforts: Vec::new(),
            speeds: Vec::new(),
            default_speed: None,
            input: None,
            tier_kinds: Vec::new(),
        };
        let mut n = 0;
        let mut sync = |ok: bool, models: Vec<PillRouterModel>| {
            n += 1;
            let command = Command::HubPillRouterSynced(HubPillRouterSynced {
                url: None,
                has_key: None,
                status: PillRouterStatus {
                    ok,
                    ..Default::default()
                },
                models,
            });
            let applied = store
                .apply(
                    &Envelope::new(format!("sync-{n}"), Actor::Hub, command),
                    AT + n,
                )
                .unwrap();
            let event = applied
                .events
                .iter()
                .find(|e| e.kind == EventKind::PillRouterSynced)
                .expect("a synced event");
            (
                event.detail["recovered"].clone(),
                event.detail["available_again"].clone(),
            )
        };
        // First ok answer: every served model is available again; one not available is not.
        assert_eq!(
            sync(
                true,
                vec![
                    model("claude-fable-5-2", false),
                    model("claude-opus-5-5", true)
                ]
            ),
            (json!(true), json!(["claude-opus-5-5"]))
        );
        // Steady, Fable still unavailable: none.
        assert_eq!(
            sync(
                true,
                vec![
                    model("claude-fable-5-2", false),
                    model("claude-opus-5-5", true)
                ]
            ),
            (json!(false), json!([]))
        );
        // Fable flips available, a new model arrives available.
        assert_eq!(
            sync(
                true,
                vec![
                    model("claude-fable-5-2", true),
                    model("claude-opus-5-5", true),
                    model("claude-sonnet-5-5", true)
                ]
            ),
            (
                json!(false),
                json!(["claude-fable-5-2", "claude-sonnet-5-5"])
            )
        );
        // Not answered: nothing named.
        assert_eq!(sync(false, Vec::new()), (json!(false), json!([])));
        // Ok again after not: every served model.
        assert_eq!(
            sync(
                true,
                vec![
                    model("claude-fable-5-2", true),
                    model("claude-opus-5-5", false)
                ]
            ),
            (json!(true), json!(["claude-fable-5-2"]))
        );
    }

    /// A best-effort change the record refuses after it wrote leaves
    /// nothing: not the model rows it added, not the catalog it put, not the
    /// events it told. One that works keeps all of it.
    #[test]
    fn a_best_effort_change_refused_after_it_wrote_leaves_nothing() {
        use crate::store::SqliteStore;
        use crate::RecordStore;
        const AT: Millis = 1_794_873_600_000;
        let mut store = SqliteStore::in_memory().unwrap();
        let owner = store.init("A workspace", "The owner", AT).unwrap();
        let add = AccountAdd {
            name: "Codex".into(),
            provider: "codex".into(),
            kind: AccountKind::SignIn,
            plan: "Plus".into(),
            format: "responses".into(),
            address: "https://chatgpt.com/backend-api/codex".into(),
            credential: String::new(),
            key_in: None,
            models: BTreeMap::from([("gpt-6-sol".to_owned(), String::new())]),
            billed_by_use: false,
            serves: Serves::Any,
            key: None,
        };
        store.apply(&Envelope::new("c1", Actor::Member { member: owner }, Command::AccountAdd(add)), AT).unwrap();
        // Writes a model row, the catalog with it on, and an event, then is refused.
        let write = |ctx: &mut Ctx| -> R<()> {
            let row: Account = ctx.need("Codex")?;
            let mut catalog = catalog_of(&row);
            catalog.models.insert("gpt-new".into(), catalog.models["gpt-6-sol"].clone());
            put_catalog(ctx, "Codex", catalog, json!({ "added": "gpt-new" }))?;
            Ok(())
        };
        let (kept, model, models, events, seq) = store
            .with_ctx(Actor::Hub, AT, |ctx| {
                let (events, seq) = (ctx.events.len(), ctx.next_seq);
                best_effort(ctx, |ctx| {
                    write(ctx)?;
                    assert!(ctx.get::<Model>("gpt-new")?.is_some() && ctx.need::<Account>("Codex")?.models.contains_key("gpt-new"), "written before it is refused");
                    invalid("refused after it wrote")
                })?;
                let row: Account = ctx.need("Codex")?;
                Ok((row.catalog.models.contains_key("gpt-new"), ctx.get::<Model>("gpt-new")?.is_some(), row.models.contains_key("gpt-new"), ctx.events.len() - events, ctx.next_seq - seq))
            })
            .unwrap();
        assert_eq!((kept, model, models, events, seq), (false, false, false, 0, 0));
        // A store failure is undone the same, and still fails.
        let failed = store.with_ctx(Actor::Hub, AT, |ctx| {
            let out = best_effort(ctx, |ctx| {
                write(ctx)?;
                Err(ctx::Stop::Sql(rusqlite::Error::InvalidQuery))
            });
            Ok((out.is_err(), ctx.get::<Model>("gpt-new")?.is_some(), ctx.events.len()))
        });
        assert_eq!(failed.unwrap(), (true, false, 0));
        // A store failure that took the savepoint with it fails with its own error, not the undoing's.
        let lost = store.with_ctx(Actor::Hub, AT, |ctx| {
            let out = best_effort(ctx, |ctx| {
                ctx.conn.execute_batch("RELEASE best_effort")?;
                Err(ctx::Stop::Sql(rusqlite::Error::InvalidQuery))
            });
            Ok(matches!(out, Err(ctx::Stop::Sql(rusqlite::Error::InvalidQuery))))
        });
        assert!(lost.unwrap(), "the store's own error");
        // One that works keeps what it wrote.
        let done = store.with_ctx(Actor::Hub, AT, |ctx| {
            best_effort(ctx, write)?;
            Ok((ctx.need::<Account>("Codex")?.models.contains_key("gpt-new"), ctx.get::<Model>("gpt-new")?.is_some(), ctx.events.is_empty()))
        });
        assert_eq!(done.unwrap(), (true, true, false));
    }
}
