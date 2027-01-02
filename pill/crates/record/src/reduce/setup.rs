//! Workspace, members, roles, models and places.

use std::collections::BTreeMap;

use pill_proto::command::*;
use pill_proto::*;
use serde_json::json;

use super::{created, named};
use crate::ctx::{self, conflict, invalid, no, not_allowed, Ctx, R};

// --------------------------------------------------------------- workspace

pub(crate) fn workspace_rename(ctx: &mut Ctx, a: &Named) -> R<Output> {
    named(&a.name, "the workspace's name")?;
    let mut row: Workspace = ctx.need(WORKSPACE_KEY)?;
    row.name = a.name.clone();
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::WorkspaceRenamed,
        ctx::row_ref(&row),
        json!({ "name": a.name }),
    );
    Ok(Output::Done)
}

pub(crate) fn name_assistant(ctx: &mut Ctx, a: &Named) -> R<Output> {
    let mut row: Workspace = ctx.need(WORKSPACE_KEY)?;
    // One name for the assistant everywhere, trimmed; none is `Pill-E`.
    row.assistant_name = pill_proto::settings::assistant_name_or_default(&a.name);
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::AssistantNamed,
        ctx::row_ref(&row),
        json!({ "name": row.assistant_name }),
    );
    Ok(Output::Done)
}

/// The assistant's picture, or none. Only where the hub keeps a picture
/// (`sha256:<64 lowercase hex>`): the hub checks it keeps that one before
/// the record is asked (`keep_picture`). The same picture again changes
/// nothing and tells no one.
pub(crate) fn set_assistant_picture(ctx: &mut Ctx, a: &SetAssistantPicture) -> R<Output> {
    if let Some(at) = &a.picture {
        if !pill_proto::is_picture_at(at) {
            return invalid("a picture is where the hub keeps it: `sha256:` and 64 lowercase hex digits, as `picture.upload` answered");
        }
    }
    let mut row: Workspace = ctx.need(WORKSPACE_KEY)?;
    if row.assistant_picture == a.picture {
        return Ok(Output::Done);
    }
    row.assistant_picture = a.picture.clone();
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::AssistantPictureSet,
        ctx::row_ref(&row),
        json!({ "picture": row.assistant_picture }),
    );
    Ok(Output::Done)
}

/// The usage settings are kept by the hub's usage store, not in a row: the
/// record checks who may change them and what the change is, and the hub
/// makes it in its store once the record took it (as `Done`). The owner's
/// alone; a thread's goes through `setting::by_thread`, so it is made as
/// the owner who asked or said yes.
pub(crate) fn usage_set_settings(ctx: &mut Ctx, a: &UsageSetSettings) -> R<Output> {
    let member = ctx.member("usage.set_settings")?;
    if ctx.need::<Member>(member.as_str())?.role != MemberRole::Owner {
        return ctx::not_allowed("only the workspace's owner changes the usage settings");
    }
    use pill_proto::usage::UsageChange as U;
    let day = |text: &str| {
        let t = text.trim();
        t.len() == 10 && t.as_bytes()[4] == b'-' && t.as_bytes()[7] == b'-' && t.chars().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
    };
    let money = |v: f64| v.is_finite() && v >= 0.0;
    match &a.change {
        U::Tz { tz } if !tz.trim().is_empty() && !crate::zone::known(tz.trim()) => {
            invalid(format!("`{}` is not a time zone the time zone database knows; use a name such as `Europe/Paris`, or empty for the hub machine's own", tz.trim()))
        }
        U::Price { .. } => match pill_proto::usage::check_price(&a.change, &crate::zone::known) {
            Ok(()) => Ok(Output::Done),
            Err(why) => invalid(why),
        },
        U::DropPrice { model, from, .. } if model.trim().is_empty() || !day(from) => invalid("name the price's model and its day, YYYY-MM-DD"),
        U::Plan { name, usd_month, .. } if name.trim().is_empty() || !money(*usd_month) => {
            invalid("a plan has a name and what it costs a month, in dollars, zero or more")
        }
        _ => Ok(Output::Done),
    }
}

/// The days and clock times in a rule's limits and a routine's schedule are
/// read in this zone.
pub(crate) fn set_timezone(ctx: &mut Ctx, a: &SetTimezone) -> R<Output> {
    if !crate::zone::known(&a.timezone) {
        return invalid(format!(
            "`{}` is not a time zone the time zone database knows; use a name such as `Europe/Paris`, or `auto` for this hub's machine's",
            a.timezone
        ));
    }
    // None, or any spelling of auto, is `auto`: the hub's machine's.
    let to = if pill_proto::settings::is_auto_timezone(&a.timezone) { pill_proto::settings::AUTO_TIMEZONE.to_owned() } else { a.timezone.trim().to_owned() };
    let mut row: Workspace = ctx.need(WORKSPACE_KEY)?;
    if row.timezone == to {
        return Ok(Output::Skipped {
            reason: "it is already so".into(),
        });
    }
    let from = std::mem::replace(&mut row.timezone, to.clone());
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::WorkspaceTimezoneSet,
        ctx::row_ref(&row),
        json!({ "from": from, "to": to }),
    );
    // A routine's set times are read in it too: each one's next run moves
    // now, not after a run at the old zone's time.
    super::routine::reschedule_at_routines(ctx)?;
    Ok(Output::Done)
}

/// How long a quiet discussion or thread waits before the hub settles it
/// by itself: a minute to 365 days, or none (off, the default). The hub's
/// tick does the settling (`reduce::auto_settle`).
pub(crate) fn set_auto_settle(ctx: &mut Ctx, a: &SetAutoSettle) -> R<Output> {
    if let Some(ms) = a.after_ms {
        if !(AUTO_SETTLE_LEAST_MS..=AUTO_SETTLE_MOST_MS).contains(&ms) {
            return invalid(format!(
                "auto-settle waits from a minute ({AUTO_SETTLE_LEAST_MS} ms) to 365 days ({AUTO_SETTLE_MOST_MS} ms) of inactivity, not {ms} ms; null turns it off"
            ));
        }
    }
    let mut row: Workspace = ctx.need(WORKSPACE_KEY)?;
    if row.auto_settle_after_ms == a.after_ms {
        return Ok(Output::Skipped {
            reason: "it is already so".into(),
        });
    }
    row.auto_settle_after_ms = a.after_ms;
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::WorkspaceAutoSettleSet,
        ctx::row_ref(&row),
        json!({ "after_ms": row.auto_settle_after_ms }),
    );
    Ok(Output::Done)
}

/// Whether idle threads not settled are compacted shortly before their
/// prompt cache expires, for every harness alike: `off` (the default),
/// `waiting` or `idle`, a lead of 10 to 180 seconds and a floor of 10,000
/// tokens or more. The hub's runner does the compacting
/// (`runner::compaction`).
pub(crate) fn set_idle_compact(ctx: &mut Ctx, a: &SetIdleCompact) -> R<Output> {
    if let Some(ms) = a.lead_ms {
        if !(IdleCompact::LEAST_LEAD_MS..=IdleCompact::MOST_LEAD_MS).contains(&ms) {
            return invalid(format!(
                "idle compaction comes from 10 seconds ({} ms) to 3 minutes ({} ms) before the cache expires, not {ms} ms; leave `lead_ms` out for 30 seconds",
                IdleCompact::LEAST_LEAD_MS,
                IdleCompact::MOST_LEAD_MS
            ));
        }
    }
    if let Some(tokens) = a.min_tokens {
        if tokens < IdleCompact::LEAST_MIN_TOKENS {
            return invalid(format!(
                "idle compaction's `min_tokens` is at least {} tokens, not {tokens}; leave it out for {}",
                IdleCompact::LEAST_MIN_TOKENS,
                IdleCompact::DEFAULT_MIN_TOKENS
            ));
        }
    }
    let mut row: Workspace = ctx.need(WORKSPACE_KEY)?;
    let will = IdleCompact { mode: a.mode, lead_ms: a.lead_ms, min_tokens: a.min_tokens };
    if row.idle_compact == will {
        return Ok(Output::Skipped {
            reason: "it is already so".into(),
        });
    }
    row.idle_compact = will;
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::WorkspaceIdleCompactSet,
        ctx::row_ref(&row),
        json!({ "mode": will.mode, "lead_ms": will.lead_ms, "min_tokens": will.min_tokens }),
    );
    Ok(Output::Done)
}

/// How replies and asks are read aloud on Play.
pub(crate) fn set_read_aloud(ctx: &mut Ctx, a: &SetReadAloud) -> R<Output> {
    if let Some(rate) = a.rate {
        if !(0.5..=2.0).contains(&rate) || rate.is_nan() {
            return invalid(format!("a speed is from 0.5 to 2, not {rate}"));
        }
    }
    let voice = a.voice.as_deref().map(str::trim).filter(|v| !v.is_empty());
    if voice.is_some_and(|v| v.chars().count() > 200) {
        return invalid("a voice's name is at most 200 characters");
    }
    let mut row: Workspace = ctx.need(WORKSPACE_KEY)?;
    let want = ReadAloud {
        voice: match &a.voice {
            Some(_) => voice.map(str::to_owned),
            None => row.read_aloud.voice.clone(),
        },
        rate: a.rate.unwrap_or(row.read_aloud.rate),
        listen_after: a.listen_after.unwrap_or(row.read_aloud.listen_after),
    };
    if want == row.read_aloud {
        return Ok(Output::Skipped { reason: "it is already so".into() });
    }
    row.read_aloud = want.clone();
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::WorkspaceReadAloudSet,
        ctx::row_ref(&row),
        json!({ "voice": want.voice, "rate": want.rate, "listen_after": want.listen_after }),
    );
    Ok(Output::Done)
}

/// A provider added by its address. Only decisions providers are added so;
/// a plugin is installed. Its key is the secret the member kept, by name.
pub(crate) fn provider_add(ctx: &mut Ctx, a: &ProviderAdd) -> R<Output> {
    named(&a.name, "a provider's name")?;
    if a.kind != ProviderKind::Decisions {
        return invalid(
            "a plugin is installed (`provider.install`); `provider.add` adds a decisions provider",
        );
    }
    let url = a.base_url.trim().trim_end_matches('/');
    if !url.starts_with("https://") || url.len() <= "https://".len() {
        return invalid("a provider's `base_url` is an https address");
    }
    if a.key_ref.trim().is_empty() {
        return invalid("name the secret its key is kept under (`key_ref`), from the secret form");
    }
    if ctx.exists(RowKind::Provider, a.name.trim())? {
        return no(Rejected::Exists {
            row: RowRef::new(RowKind::Provider, a.name.trim()),
        });
    }
    let mut row = Provider {
        name: a.name.trim().to_owned(),
        kind: a.kind,
        settings: serde_json::Value::Null,
        base_url: url.to_owned(),
        key_ref: a.key_ref.trim().to_owned(),
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::ProviderAdded,
        ctx::row_ref(&row),
        json!({ "kind": row.kind, "base_url": row.base_url }),
    );
    Ok(created(&row))
}

/// Remove a provider: the member's to do, and asked of him when a thread
/// would. Refused while it is still named as the workspace's decision
/// model provider, so the setting never dangles, or while something owed
/// waits on it; what is kept of its health goes with it.
pub(crate) fn provider_remove(ctx: &mut Ctx, a: &OnProvider) -> R<Output> {
    ctx.member("provider.remove")?;
    named(&a.name, "a provider's name")?;
    let name = a.name.trim();
    let row: Provider = ctx.need(name)?;
    let ws: Workspace = ctx.need(WORKSPACE_KEY)?;
    if ws
        .decision_model
        .as_ref()
        .is_some_and(|dm| dm.provider == row.name)
    {
        return conflict(format!(
            "`{}` is the workspace's decision model provider; clear the decision model before removing it",
            row.name
        ));
    }
    let needs = Needs::Provider { provider: row.name.clone() };
    super::wait::not_needed(ctx, &needs, &row.name)?;
    super::wait::forget(ctx, &needs)?;
    ctx.remove(RowKind::Provider, &row.name)?;
    ctx.emit(
        EventKind::ProviderRemoved,
        ctx::row_ref(&row),
        json!({ "kind": row.kind }),
    );
    Ok(Output::Done)
}

/// The decision model the hub asks. An empty model clears it.
pub(crate) fn set_decision_model(ctx: &mut Ctx, a: &SetDecisionModel) -> R<Output> {
    let mut row: Workspace = ctx.need(WORKSPACE_KEY)?;
    let to = if a.model.trim().is_empty() {
        None
    } else {
        let provider: Provider = ctx.need(a.provider.trim())?;
        if provider.kind != ProviderKind::Decisions {
            return invalid(format!("`{}` is not a decisions provider", provider.name));
        }
        Some(DecisionModel {
            model: a.model.trim().to_owned(),
            provider: provider.name,
        })
    };
    if row.decision_model == to {
        return Ok(Output::Skipped {
            reason: "it is already so".into(),
        });
    }
    row.decision_model = to;
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::WorkspaceDecisionModelSet,
        ctx::row_ref(&row),
        json!({ "decision_model": row.decision_model }),
    );
    Ok(Output::Done)
}

/// A model the member chose for the workspace: it exists and its harness
/// runs it. An empty model is none. With no harness named, no more than one
/// added harness runs it: where two or more do, the member names one
/// (`HarnessNeeded`, naming them), unless it is the model `kept` already
/// names with no harness (one set while a single harness ran it, before a
/// second did): that one is taken as it is, its effort changed or not, and
/// read as [`crate::hub::default_harness`] reads it.
fn chosen_model(ctx: &Ctx, a: &SetDefaultModel, kept: Option<&DefaultModel>) -> R<Option<DefaultModel>> {
    Ok(if a.model.trim().is_empty() {
        None
    } else {
        let model: Model = ctx.need(a.model.trim())?;
        if let Some(harness) = &a.harness {
            super::account::harness_known(ctx, harness)?;
            if !could_run(ctx, &model)?.allows(harness) {
                return invalid(format!(
                    "the harness `{harness}` does not run `{}`",
                    model.name
                ));
            }
        } else if !kept.is_some_and(|k| k.model == model.name && k.harness.is_none()) {
            let mut harnesses = added_running(ctx, &model)?;
            if harnesses.len() > 1 {
                harnesses.sort();
                return no(Rejected::HarnessNeeded {
                    model: model.name,
                    harnesses,
                });
            }
        }
        // Its speed: one the model offers, faster than `standard` only
        // as the member's own choice; empty or left out is `standard`.
        let speed = match a.speed.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(given) => {
                super::run::may_choose_speed(ctx, Some(given), "workspace.set_default_model")?;
                Some(super::run::given_speed(ctx, Some(&model.name), a.harness.as_deref(), given)?)
            }
            None => None,
        };
        Some(DefaultModel {
            model: model.name,
            harness: a.harness.clone(),
            effort: a.effort.clone().filter(|e| !e.trim().is_empty()),
            speed,
        })
    })
}

/// The model a project made with none is given. An empty model clears it.
/// The Assistant goes on with it when it has no model of its own.
pub(crate) fn set_default_model(ctx: &mut Ctx, a: &SetDefaultModel) -> R<Output> {
    let mut row: Workspace = ctx.need(WORKSPACE_KEY)?;
    let to = chosen_model(ctx, a, row.default_model.as_ref())?;
    if row.default_model == to {
        return Ok(Output::Skipped {
            reason: "it is already so".into(),
        });
    }
    let before = super::channel::assistant_runs(ctx)?;
    row.default_model = to;
    ctx.put(&mut row)?;
    super::channel::move_assistant(ctx, before.as_ref())?;
    ctx.emit(
        EventKind::WorkspaceDefaultModelSet,
        ctx::row_ref(&row),
        json!({ "model": row.default_model.as_ref().map(|m| &m.model), "harness": a.harness, "effort": a.effort, "speed": row.default_model.as_ref().and_then(|m| m.speed.clone()) }),
    );
    Ok(Output::Done)
}

/// The model the Assistant runs on: its own thread and every contact's
/// conversation, from their next turn. An empty model clears it, back to
/// the default model. Its harness is named as the default model's is
/// ([`chosen_model`]); the one it runs on now (its own, else the default
/// model, as its Settings picker shows it) may be sent again with no
/// harness, to change only its effort.
pub(crate) fn set_assistant_model(ctx: &mut Ctx, a: &SetDefaultModel) -> R<Output> {
    let mut row: Workspace = ctx.need(WORKSPACE_KEY)?;
    let to = chosen_model(ctx, a, row.assistant_model.as_ref().or(row.default_model.as_ref()))?;
    if row.assistant_model == to {
        return Ok(Output::Skipped {
            reason: "it is already so".into(),
        });
    }
    let before = super::channel::assistant_runs(ctx)?;
    row.assistant_model = to;
    ctx.put(&mut row)?;
    let moved = super::channel::move_assistant(ctx, before.as_ref())?;
    ctx.emit(
        EventKind::WorkspaceAssistantModelSet,
        ctx::row_ref(&row),
        json!({
            "model": row.assistant_model.as_ref().map(|m| &m.model),
            "harness": row.assistant_model.as_ref().and_then(|m| m.harness.clone()),
            "effort": row.assistant_model.as_ref().and_then(|m| m.effort.clone()),
            "speed": row.assistant_model.as_ref().and_then(|m| m.speed.clone()),
            "threads": moved,
        }),
    );
    Ok(Output::Done)
}

pub(crate) fn set_asks_first(ctx: &mut Ctx, a: &SetAsksFirst) -> R<Output> {
    let mut row: Workspace = ctx.need(WORKSPACE_KEY)?;
    row.asks_first = a.asks_first;
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::WorkspaceAsksFirstSet,
        ctx::row_ref(&row),
        json!({ "asks_first": a.asks_first }),
    );
    Ok(Output::Done)
}

/// Every role whose own `asks_first` is `escalated` from before a role's
/// setting was optional follows the workspace's instead: roles then always
/// wrote one, `escalated` unless set, and nothing let a member set it, so it
/// was never chosen. Done once per record (`roles_asks_first_settled`, set
/// on a new workspace): a role set to `escalated` since keeps it.
pub(crate) fn legacy_asks_first(ctx: &mut Ctx) -> R<Output> {
    let Some(mut workspace) = ctx.get::<Workspace>(WORKSPACE_KEY)? else {
        return Ok(Output::Skipped { reason: "there is no workspace yet".into() });
    };
    if workspace.roles_asks_first_settled {
        return Ok(Output::Skipped { reason: "the roles' old approvals were already cleared".into() });
    }
    for mut role in ctx.list::<Role>("1", &[])? {
        if role.asks_first != Some(AsksFirst::Escalated) {
            continue;
        }
        role.asks_first = None;
        ctx.put(&mut role)?;
        ctx.emit(
            EventKind::RoleUpdated,
            ctx::row_ref(&role),
            json!({ "asks_first": null, "why": "a role's approvals follow System > Approvals unless a member sets its own" }),
        );
    }
    workspace.roles_asks_first_settled = true;
    ctx.put(&mut workspace)?;
    Ok(Output::Done)
}

/// The discussions an agent or the hub opened (`ThreadOrigin::Thread`,
/// `ThreadOrigin::Hub`) whose last turn a member's message took and that
/// have no `joined_at`: rows from before G15 kept when a person first wrote
/// in a thread. The hub reads them as the member's by `turn_by`
/// ([`Thread::members_discussion`]); a list reads the row cut to what it
/// draws, where `turn_by` is gone at rest, so it read them as agents'.
const LEGACY_UNJOINED: &str = "COALESCE(json_extract(body, '$.origin.kind'), '') IN ('thread', 'hub') \
    AND COALESCE(json_extract(body, '$.turn_by.kind'), '') = 'member' \
    AND json_extract(body, '$.joined_at') IS NULL";

/// Gives every discussion an agent or the hub opened that a member's message
/// took the last turn of, and that has no `joined_at` (from before it was
/// kept), the time a person wrote in it: when its last turn ended, else its
/// last activity, else now. So every list reads it among the member's
/// Discussions, as the hub already does, before the member next writes in
/// it. Done once per record (`threads_joined_at_settled`, set on a new
/// workspace): a row a member's turn takes since without a `joined_at` (a
/// member's agent-to-agent send) is not from before and keeps none.
pub(crate) fn legacy_joined_at(ctx: &mut Ctx) -> R<Output> {
    let Some(mut workspace) = ctx.get::<Workspace>(WORKSPACE_KEY)? else {
        return Ok(Output::Skipped { reason: "there is no workspace yet".into() });
    };
    if workspace.threads_joined_at_settled {
        return Ok(Output::Skipped { reason: "the discussions from before `joined_at` was kept were already marked".into() });
    }
    for mut row in ctx.list::<Thread>(LEGACY_UNJOINED, &[])? {
        // Read back from the row itself, never from the query alone.
        if !matches!(row.origin, ThreadOrigin::Thread { .. } | ThreadOrigin::Hub { .. }) || !matches!(row.turn_by, Some(Actor::Member { .. })) {
            continue;
        }
        let at = row.last_turn.as_ref().map(|over| over.at).or(row.last_at).unwrap_or(ctx.now);
        if row.note_joined(at) {
            ctx.put(&mut row)?;
        }
    }
    workspace.threads_joined_at_settled = true;
    ctx.put(&mut workspace)?;
    Ok(Output::Done)
}

/// Marks the threads whose last line the hub read again as changed, so a
/// client that has their rows is sent them once more: the line itself is
/// kept with a thread's transcript and laid over its row as it is sent.
/// Nothing on a row changes, a thread that is gone is passed over, and no
/// event is written; said again, it only marks them again.
pub(crate) fn threads_relined(ctx: &mut Ctx, a: &ThreadsRelined) -> R<Output> {
    let mut any = false;
    for thread in &a.threads {
        if ctx.get::<Thread>(thread.as_str())?.is_some() {
            ctx.touch::<Thread>(thread.as_str())?;
            any = true;
        }
    }
    if !any {
        return Ok(Output::Skipped { reason: "none of the threads is there".into() });
    }
    Ok(Output::Done)
}

pub(crate) fn set_rules_budget(ctx: &mut Ctx, a: &SetRulesBudget) -> R<Output> {
    let mut row: Workspace = ctx.need(WORKSPACE_KEY)?;
    row.rules_budget = a.words;
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::WorkspaceRulesBudgetSet,
        ctx::row_ref(&row),
        json!({ "words": a.words }),
    );
    Ok(Output::Done)
}

// ------------------------------------------------------------------ members

// A workspace has one member, its owner, made with it. No command adds a
// second or takes the one away.

pub(crate) fn member_rename(ctx: &mut Ctx, a: &MemberRename) -> R<Output> {
    named(&a.name, "a member's name")?;
    let mut row: Member = ctx.need(a.member.as_str())?;
    row.name = a.name.clone();
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::MemberRenamed,
        ctx::row_ref(&row),
        json!({ "name": a.name }),
    );
    Ok(Output::Done)
}

// -------------------------------------------------------------------- roles

pub(crate) fn scope_exists(ctx: &Ctx, scope: &Scope) -> R<()> {
    match scope {
        Scope::Workspace => Ok(()),
        Scope::Project { project } => ctx.need::<Project>(project.as_str()).map(|_| ()),
    }
}

/// A role's model, how many of its threads run at once, and what the role
/// may do are a member's alone to set. An agent that could widen its own
/// role would not be held by it.
fn members_alone(ctx: &Ctx, command: &str, sets: bool) -> R<()> {
    if sets && ctx.actor.member().is_none() {
        return no(Rejected::MembersOnly {
            command: command.to_owned(),
        });
    }
    Ok(())
}

/// A model is run by a harness that has a name for it. Where only one
/// does, a role may leave the harness empty and it is that one. Where more
/// than one does, the role names one of them. A model the record does not
/// know is not checked. A model its accounts serve in no added harness is
/// refused whatever is named, with the harnesses that would run it once
/// added: none where adding one would not help ([`would_run`]), as when what
/// serves it is switched off.
pub(crate) fn harness_runs(ctx: &Ctx, model: &str, harness: Option<&String>) -> R<()> {
    if let Some(harness) = harness {
        super::account::harness_added(ctx, harness)?;
    }
    let Some(row) = ctx.get::<Model>(model)? else {
        // A model the record does not know is not checked; but a harness on
        // the workspace's pill-router runs only what pill-router serves it
        // (one it stopped routing has no row any more).
        if let Some(harness) = harness {
            let (routing, accounts, pill_router) = auth_of(ctx)?;
            let auth = pill_proto::api::resolve_turn_auth(harness, Some(model), None, &routing, &accounts, pill_router.as_ref());
            if auth == pill_proto::api::EffectiveAuth::PillRouter && pill_proto::api::pill_router_refuses_for(harness, model, pill_router.as_ref(), &routing) {
                return invalid(format!("pill-router does not serve `{}` to {harness} now: choose a model it routes, or another way to sign in", model.chars().take(120).collect::<String>()));
            }
            // An AI lab's harness off its own account runs only what the
            // harness itself lists.
            if pill_proto::api::native_bound_applies(harness, &auth) {
                let models = ctx.list::<Model>("1", &[])?;
                let id = auth.api().and_then(|p| accounts.iter().find(|a| a.name == p)).and_then(|a| a.models.get(model.trim()).cloned());
                if !pill_proto::api::harness_native_allows(harness, model, id.as_deref(), &models, &accounts) {
                    return invalid(format!("{harness} does not list `{}` among its own models: choose one it lists", model.chars().take(120).collect::<String>()));
                }
            }
        }
        return Ok(());
    };
    let harnesses = match fits(&could_run(ctx, &row)?, harness.map(String::as_str)) {
        Ok(()) => return Ok(()),
        Err(Misfit::NoneAdded { family }) => would_add(ctx, &row, family)?,
        Err(Misfit::Could(could)) if could.is_empty() => would_run(ctx, &row)?,
        Err(Misfit::Could(could)) => could,
    };
    no(Rejected::HarnessNeeded {
        model: model.to_owned(),
        harnesses,
    })
}

/// Why a harness named, or none, does not run a model ([`fits`]).
enum Misfit {
    /// Nothing narrows it, but no harness that may run it has been added:
    /// those of its maker's `family` that would, once added ([`would_add`]).
    NoneAdded { family: Option<&'static str> },
    /// Only these run it (none, where none added does: [`would_run`]), and
    /// the one named is not of them, or none is named and more than one is.
    Could(Vec<String>),
}

/// Whether `harness` (or, with none named, the one that would be picked)
/// runs a model that [`could_run`] gave `could` for, as
/// [`harness_runs`] decides it, its refusal's payload left unbuilt: what a
/// member would be told to add is read only for a refusal.
fn fits(could: &Could, harness: Option<&str>) -> Result<(), Misfit> {
    let could = match could {
        Could::Only(could) => could,
        // Nothing says which: any harness that has been added runs it, but
        // one on an API provider. Left unnamed, one of them is picked for
        // it, or one not ready yet (signed out, no provider) will be once it
        // is; but where every harness added is another maker's
        // ([`pill_proto::api::runs_family`]), none ever will.
        Could::Any { added, barred, family, granted } => {
            let fits = match harness {
                Some(named) => fits_by_kind(named, *family, granted) && !barred.iter().any(|h| pill_proto::api::harness_id(h) == pill_proto::api::harness_id(named)),
                None => !added.is_empty() || barred.is_empty() || barred.iter().any(|h| pill_proto::api::runs_family(h, *family)),
            };
            if fits {
                return Ok(());
            }
            if added.is_empty() {
                return Err(Misfit::NoneAdded { family: *family });
            }
            added
        }
    };
    let fits = match harness {
        Some(named) => could.iter().any(|h| pill_proto::api::harness_id(h) == pill_proto::api::harness_id(named)),
        None => could.len() == 1,
    };
    if fits {
        return Ok(());
    }
    Err(Misfit::Could(could.clone()))
}

/// [`harness_runs`]'s verdict for a model [`could_run`] gave `could` for,
/// with no refusal built: `harness`, where named, added, and fitting it.
pub(crate) fn runs_in(ctx: &Ctx, could: &Could, harness: Option<&str>) -> bool {
    harness.is_none_or(|h| super::account::harness_added(ctx, h).is_ok()) && fits(could, harness).is_ok()
}

/// Whether `model` runs now as a default would be given it (the
/// workspace's default model, the Assistant's, a new project's roles), in
/// `harness` where one is named: as `project.create` takes a role's model
/// ([`super::project::create`]): where it does not run with no harness
/// named, in the one a thread falling back on it would run in
/// ([`crate::hub::default_harness`]). Reads only. `auth` is the
/// workspace's ([`auth_of`]), and `natives` its AI lab harnesses' own
/// lists ([`Natives`]), read once for every model a pick weighs; the
/// model's harnesses ([`could_run`]) are read once for every harness
/// tried, and a refusal's payload is never built.
pub(crate) fn default_runs(ctx: &Ctx, auth: &Auth, natives: &Natives, model: &str, harness: Option<&str>) -> R<bool> {
    let Some(row) = ctx.get::<Model>(model)? else {
        // Not known to the record: as `harness_runs` checks it, which reads
        // no model's harnesses.
        return Ok(harness_runs(ctx, model, harness.map(str::to_owned).as_ref()).is_ok());
    };
    let could = could_run_with(ctx, &row, auth, natives)?;
    if harness.is_some() {
        return Ok(runs_in(ctx, &could, harness));
    }
    if runs_in(ctx, &could, None) {
        return Ok(true);
    }
    // The harness a thread falling back on it would run in
    // ([`crate::hub::default_harness`]).
    let harness = default_harness_of(ctx, auth, model, &could)?;
    Ok(harness.is_some_and(|harness| runs_in(ctx, &could, Some(&harness))))
}

/// How many of the member's threads, the newest first, are looked through
/// for the model last used: past them it is no longer what he uses.
const LAST_USED_LOOKED: i64 = 64;

/// The threads with a model a person last wrote in, the newest first: read
/// down the index ([`crate::schema::THREAD_LAST_MEMBER_AT`]), never sorted.
/// Written `>= 0`, not `IS NOT NULL`: with no statistics (the record never
/// runs `ANALYZE`) only a range stops at the threads no one wrote in, and
/// `IS NOT NULL` opens every one of them wherever fewer than the limit
/// match. This is asked each time the queue is weighed, and again in that
/// pass after each thread it lets in ([`crate::pass::Pass`]).
pub(crate) const LAST_WRITTEN_IN: &str = "id IN (SELECT id FROM r_thread WHERE gone = 0 \
     AND json_extract(body, '$.last_member_at') >= 0 AND json_extract(body, '$.model') IS NOT NULL \
     ORDER BY json_extract(body, '$.last_member_at') DESC, id DESC LIMIT ?)";

/// Those threads, the newest first: each its id, its model and its harness.
fn last_written_in(ctx: &Ctx) -> R<Vec<(String, String, Option<String>)>> {
    let mut stmt = ctx.conn.prepare_cached(&format!(
        "SELECT id, json_extract(body, '$.model'), json_extract(body, '$.harness') FROM r_thread WHERE gone = 0 AND ({LAST_WRITTEN_IN}) \
         ORDER BY json_extract(body, '$.last_member_at') DESC, id DESC"
    ))?;
    let rows = stmt.query_map([LAST_USED_LOOKED], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The models the member's threads last ran on, the newest first, each
/// once with its harness and the effort it still offers: what stands in
/// for a default model nobody chose. Only a thread a person wrote in
/// counts, by when they last did: never one agents talk in alone, a
/// contact's conversation, or sealed work (its choice of model stays
/// inside its compartment). Whether each runs now is the caller's to ask.
fn last_used(ctx: &Ctx) -> R<Vec<RoleModel>> {
    let mut used: Vec<RoleModel> = Vec::new();
    for (id, model, harness) in last_written_in(ctx)? {
        // Nearly every thread runs on a model one before it does: told by
        // these two alone, its row is not read.
        if used.iter().any(|u| u.model == model && u.harness == harness) {
            continue;
        }
        let Some(thread) = ctx.get::<Thread>(&id)? else { continue };
        if thread.contact_conversation() || super::reach::reaching(ctx, &thread)?.sealed() {
            continue;
        }
        used.extend(ran_on(ctx, &thread)?);
    }
    Ok(used)
}

/// What a thread runs on, as a role's model is said; none with no model, or
/// one the record no longer has: a model removed stays on the threads it
/// ran, and [`default_runs`] takes one it does not know at its word.
fn ran_on(ctx: &Ctx, thread: &Thread) -> R<Option<RoleModel>> {
    let Some(model) = thread.model.clone().filter(|m| !m.trim().is_empty()) else { return Ok(None) };
    if !ctx.exists(RowKind::Model, &model)? {
        return Ok(None);
    }
    let effort = match thread.effort.as_deref().filter(|e| !e.trim().is_empty()) {
        Some(effort) => super::run::offered_effort(ctx, Some(&model), effort)?,
        None => None,
    };
    Ok(Some(RoleModel { model, harness: thread.harness.clone(), effort, speed: None, source: None }))
}

/// Whether a turn on `model` would only wait: every account that serves it
/// needs signing in again, or is off. Not one a harness runs on its own
/// sign-in, whose row (made by pill-router alone) says nothing of it.
fn needs_the_member(ctx: &Ctx, model: &str) -> R<bool> {
    Ok(ctx.get::<Model>(model)?.is_some_and(|row| matches!(row.state, ModelState::SignIn | ModelState::Off) && !(row.from_pill_router && row.accounts.is_empty())))
}

/// `pick` made of what runs now ([`default_runs`]). A model nobody chose
/// (`inferred`) runs only in a harness a member added
/// ([`crate::hub::added_harness_for`], as a thread is started on it): one
/// pill-router serves runs nowhere while none is. Of those, first of those that need nothing of the member
/// ([`needs_the_member`]; `keeps` is taken as it is), then of any that run:
/// one signed out never goes before another that is up, but is still
/// better than none.
fn pick_running(ctx: &Ctx, inferred: bool, keeps: Option<&str>, pick: impl Fn(&mut dyn FnMut(&str, Option<&str>) -> bool) -> Option<RoleModel>) -> R<Option<RoleModel>> {
    let auth = auth_of(ctx)?;
    let natives = Natives::of_auth(ctx, &auth)?;
    let runs = |model: &str, harness: Option<&str>| {
        default_runs(ctx, &auth, &natives, model, harness).unwrap_or(false)
            && (!inferred || crate::hub::added_harness_for(ctx, model, harness.map(str::to_owned).as_ref()).ok().flatten().is_some())
    };
    if inferred {
        let ready = pick(&mut |model, harness| (keeps == Some(model) || !needs_the_member(ctx, model).unwrap_or(false)) && runs(model, harness));
        if ready.is_some() {
            return Ok(ready);
        }
    }
    Ok(pick(&mut |model, harness| runs(model, harness)))
}

/// What the Assistant runs on ([`RoleModel::assistant_default_with`]). Where
/// the member chose no model for it, nor a default: what its own thread
/// runs on first, once he has written in it, so a model used in another
/// thread never moves the Assistant off the one it talks on.
pub(crate) fn assistant_model(ctx: &Ctx, workspace: Option<&Workspace>) -> R<Option<RoleModel>> {
    let inferred = workspace.is_none_or(|w| w.assistant_model.is_none() && w.default_model.is_none());
    let mut used = Vec::new();
    let mut own = None;
    if inferred {
        if let Some(thread) = workspace.and_then(|w| w.assistant_thread.as_ref()) {
            if let Some(row) = ctx.get::<Thread>(thread.as_str())?.filter(|t| t.last_member_at.is_some()) {
                own = ran_on(ctx, &row)?;
            }
        }
        used.extend(own.clone());
        used.extend(last_used(ctx)?);
    }
    let harnesses = ctx.list::<Harness>("1", &[])?;
    let models = ctx.list::<Model>("1", &[])?;
    pick_running(ctx, inferred, own.as_ref().map(|o| o.model.as_str()), |runs| RoleModel::assistant_default_with(workspace, &harnesses, &models, &used, runs))
}

/// What new work that names no model runs on, of the models that run now
/// ([`default_runs`]): the workspace's default model, where it was chosen
/// (one that does not run gives none, never another in its place); else
/// what `asker` runs on, the thread proposing the work; else the model last
/// used ([`last_used`]); else the hub's own pick
/// ([`RoleModel::workspace_default_with`]).
pub(crate) fn new_work_model(ctx: &Ctx, asker: Option<&Thread>) -> R<Option<RoleModel>> {
    let workspace: Option<Workspace> = ctx.get(WORKSPACE_KEY)?;
    let inferred = workspace.as_ref().is_none_or(|w| w.default_model.is_none());
    let mut used = Vec::new();
    if inferred {
        if let Some(asker) = asker {
            if !super::reach::reaching(ctx, asker)?.sealed() {
                used.extend(ran_on(ctx, asker)?);
            }
        }
        used.extend(last_used(ctx)?);
    }
    let harnesses = ctx.list::<Harness>("1", &[])?;
    let models = ctx.list::<Model>("1", &[])?;
    pick_running(ctx, inferred, None, |runs| RoleModel::workspace_default_with(workspace.as_ref(), &harnesses, &models, &used, runs))
}

/// The only harness that runs `model` named with no harness, of what
/// [`could_run`] gave (`could`): the only one, off pill-router for it where
/// any is ([`crate::hub::off_pill_router_first`], on the workspace's
/// `auth`: [`auth_of`]).
/// None where two or more do, or none.
pub(crate) fn only_harness_of(auth: &Auth, model: &str, could: &Could) -> Option<String> {
    let mut only = could.harnesses().to_vec();
    crate::hub::off_pill_router_first(auth, model, &mut only);
    if only.len() == 1 {
        only.pop()
    } else {
        None
    }
}

/// The harness `model` named with no harness runs in as a default
/// (the workspace's default model, the Assistant's, a new project's roles):
/// the only one ([`only_harness_of`]), else the oldest added that runs it
/// ([`added_running_of`]), off pill-router first. The one rule
/// [`crate::hub::default_harness`], [`default_runs`] and the Assistant's
/// pick ([`super::channel`]) read, so they never drift apart.
pub(crate) fn default_harness_of(ctx: &Ctx, auth: &Auth, model: &str, could: &Could) -> R<Option<String>> {
    if let Some(only) = only_harness_of(auth, model, could) {
        return Ok(Some(only));
    }
    Ok(running_harnesses_of(ctx, auth, model, could)?.into_iter().next())
}

/// The added harnesses that run `model` named with no harness, oldest row
/// first ([`added_running_of`]), off pill-router for it where any is
/// ([`crate::hub::off_pill_router_first`], on the workspace's `auth`):
/// what [`default_harness_of`] takes the first of, and the Assistant's
/// pick ([`super::channel`]) moves its threads among.
pub(crate) fn running_harnesses_of(ctx: &Ctx, auth: &Auth, model: &str, could: &Could) -> R<Vec<String>> {
    let mut running = added_running_of(ctx, could)?;
    crate::hub::off_pill_router_first(auth, model, &mut running);
    Ok(running)
}

/// Which harnesses can run a model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Could {
    /// These alone, by their names in the record: the harnesses that have a
    /// name for it, or else the added harnesses its accounts serve. Empty
    /// where accounts serve it but in no added harness: none runs it.
    Only(Vec<String>),
    /// Nothing narrows it (no harness has a name for it, and no account
    /// serves it): any harness that has been added (`added`), but one that
    /// runs on an API provider (`barred`): a provider runs only the models
    /// it serves; and never another maker's harness than its `family`'s
    /// ([`pill_proto::api::runs_family`]), but those `granted`, by id: the
    /// source each is on gives it the model whatever maker's
    /// ([`pill_proto::api::source_grants`]), added or not.
    Any { added: Vec<String>, barred: Vec<String>, family: Option<&'static str>, granted: Vec<&'static str> },
}

impl Could {
    /// The harnesses it names: those alone, or every added one that may.
    pub(crate) fn harnesses(&self) -> &[String] {
        match self {
            Could::Only(could) | Could::Any { added: could, .. } => could,
        }
    }

    /// Whether `harness` may run it.
    pub(crate) fn allows(&self, harness: &str) -> bool {
        match self {
            Could::Only(could) => could.iter().any(|h| pill_proto::api::harness_id(h) == pill_proto::api::harness_id(harness)),
            Could::Any { barred, family, granted, .. } => {
                let id = pill_proto::api::harness_id(harness);
                fits_by_kind(harness, *family, granted) && !barred.iter().any(|h| pill_proto::api::harness_id(h) == id)
            }
        }
    }
}

/// Whether `harness` may run a model of `family` by what it is: never
/// another maker's harness ([`pill_proto::api::runs_family`]), but one its
/// source gives the model (`granted`, by id: [`Could::Any`]).
fn fits_by_kind(harness: &str, family: Option<&'static str>, granted: &[&str]) -> bool {
    pill_proto::api::runs_family(harness, family) || granted.contains(&pill_proto::api::harness_id(harness).as_str())
}

/// Which harnesses can run `row`. Names a harness gives the model decide
/// it. A model found at an account's subscription or an API provider's list
/// has none: there the accounts that serve it decide, as the gateway does,
/// by each harness's auth ([`pill_proto::api::harness_auth`]). A sign-in
/// runs the harnesses whose auth it is (its provider's own: Claude in Claude
/// Code, Codex in Codex, Google Antigravity in Antigravity, while that
/// harness is not switched to an API provider);
/// an API provider the harnesses routed to it or linked to it, where no
/// sign-in or other choice comes first. An API provider no harness runs on
/// serves none.
///
/// A harness that runs on an API provider runs only what that provider
/// serves, whatever names it has for a model: the gateway sends its turns
/// to that provider alone. A harness with nothing to run on
/// ([`pill_proto::api::auth_ready`]: no provider, nothing set up, or its
/// account or provider switched off) runs nothing. A switched-off account
/// serves nothing, and a model switched off where accounts know it
/// ([`switched_off`]) runs on no account: only in a harness it names that
/// keeps its own sign-in on the node (Muse Code, one a member added), which
/// no account of the hub's serves anyway. A model no account knows (one a
/// member added by hand) runs as its names say.
///
/// A harness on a sign-in whose plan decides what it may run (Codex on its
/// ChatGPT account: [`pill_proto::api::sign_in_scopes_models`]) runs only
/// what that sign-in serves, whatever names the model has for the harness,
/// once it is known not to ([`pill_proto::api::off_own_sign_in`]): its provider refused it
/// there, or its subscription listed its models (those it hides among them)
/// without it while another account serves it. Any harness on a sign-in of
/// its own at the hub never runs a model that sign-in does not serve where
/// only pill-router carries it (its own row, or one it routes that no
/// account serves), or where the sign-in listed its models and no harness
/// names it: Muse Code on Meta's sign-in runs Muse's models, never GLM.
///
/// Where no harness has a name for it, what it is narrows it too: a model of
/// a maker that ships its own harness (Claude, GPT, Gemini, Muse) never runs
/// in another maker's harness ([`pill_proto::api::runs_family`]), so a
/// shared router serving every family to Codex, OpenCode and Pi offers
/// Claude to OpenCode and Pi, never to Codex. Spared that are Antigravity on
/// pill-router for a model its grant broker leases it, Muse Code there for
/// one pill-router names it for, and Muse Code on an API provider
/// ([`pill_proto::api::source_grants`]): each runs that one whatever maker's
/// it is.
pub(crate) fn could_run(ctx: &Ctx, row: &Model) -> R<Could> {
    let auth = auth_of(ctx)?;
    let natives = Natives::of_auth(ctx, &auth)?;
    could_run_with(ctx, row, &auth, &natives)
}

/// [`could_run`], on the workspace's auth already read ([`auth_of`]) and
/// each AI lab harness's own list already worked out ([`Natives`]): a look
/// at many models reads and works them out once.
pub(crate) fn could_run_with(ctx: &Ctx, row: &Model, auth: &Auth, natives: &Natives) -> R<Could> {
    let (routing, accounts, pill_router) = auth;
    let pr = pill_router.as_ref();
    let on_other_provider = |h: &str, row: &Model, routing: &Routing, accounts: &[Account], pr: Option<&PillRouter>| on_other_provider(h, row, routing, accounts, pr, natives);
    let runs_on_serving = |h: &str, row: &Model, routing: &Routing, accounts: &[Account], serving: &[Account], pr: Option<&PillRouter>| runs_on_serving(h, row, routing, accounts, serving, pr, natives);
    if switched_off(row, accounts) {
        let linked = |a: &str| row.accounts.iter().any(|n| n == a);
        let own = |h: &String| pill_proto::api::keeps_own_sign_in(h, routing, accounts) && pill_proto::api::harness_allows_model_linked(h, &row.name, &linked, routing, accounts, pr);
        return Ok(Could::Only(row.harnesses().into_iter().filter(own).collect()));
    }
    let ready = |h: &str| pill_proto::api::auth_ready_with(h, routing, accounts, pr);
    let on: Vec<Account> = accounts.iter().filter(|a| a.state != AccountState::Off).cloned().collect();
    let named = row.harnesses();
    if !named.is_empty() {
        return Ok(Could::Only(
            named
                .into_iter()
                .filter(|h| ready(h) && !on_other_provider(h, row, routing, accounts, pr) && !pill_proto::api::off_own_sign_in(h, row, routing, accounts, pr))
                .collect(),
        ));
    }
    let added: Vec<String> = ctx
        .list::<Harness>("1", &[])?
        .into_iter()
        .filter(|h| h.state == HarnessStatus::Added)
        .map(|h| h.name)
        .collect();
    let family = family_of(row, accounts);
    let fits = |h: &str| fits_family(h, row, family, routing, accounts, pr);
    // Served by no account (pill-router's models among them): any harness
    // ready that may run it, but one on an API provider or on pill-router
    // that does not serve it. pill-router narrows the harnesses on it alone:
    // one on its own sign-in, or on another provider, is as it would be with
    // no pill-router at all. One on a sign-in whose provider refused it
    // ([`pill_proto::api::off_own_sign_in`]) is barred: the rest run it as before.
    if !accounts.iter().any(|a| serves_model(a, row)) {
        let granted = pill_proto::api::SOURCE_GRANTED_HARNESSES
            .iter()
            .copied()
            .filter(|h| pill_proto::api::source_grants(h, &row.name, routing, accounts, pr) && !on_other_provider(h, row, routing, accounts, pr))
            .collect();
        let (added, barred) = added
            .into_iter()
            .partition(|h| ready(h) && fits(h) && !on_other_provider(h, row, routing, accounts, pr) && !pill_proto::api::off_own_sign_in(h, row, routing, accounts, pr));
        return Ok(Could::Any { added, barred, family, granted });
    }
    // Served by switched-off accounts alone: by none. Routed by pill-router
    // besides: in the harnesses on it that it serves the model to too.
    let mut could: Vec<String> = added.into_iter().filter(|h| fits(h) && runs_on_serving(h, row, routing, accounts, &on, pr)).collect();
    could.sort();
    could.dedup();
    Ok(Could::Only(could))
}

/// The harnesses a member added that run `row` with none named, by their
/// rows' names: those [`could_run`] gives, the oldest row the record has
/// first (shipped harnesses in the order they ship, by name: the hub makes
/// their rows, only available, before any is added, and adding one keeps
/// its row), then by name. Two or more, and a new default model must name
/// one ([`chosen_model`]); one stored naming none (set while a single
/// harness ran it, before a second did) runs in the first
/// ([`crate::hub::default_harness`]).
pub(crate) fn added_running(ctx: &Ctx, row: &Model) -> R<Vec<String>> {
    added_running_of(ctx, &could_run(ctx, row)?)
}

/// [`added_running`], of what [`could_run`] gave already.
pub(crate) fn added_running_of(ctx: &Ctx, could: &Could) -> R<Vec<String>> {
    use pill_proto::api::harness_id;
    let could = could.harnesses();
    let mut added: Vec<Harness> = ctx
        .list::<Harness>("1", &[])?
        .into_iter()
        .filter(|h| h.state == HarnessStatus::Added && could.iter().any(|c| harness_id(c) == harness_id(&h.name)))
        .collect();
    added.sort_by(|a, b| a.created_rev.cmp(&b.created_rev).then_with(|| a.name.cmp(&b.name)));
    Ok(added.into_iter().map(|h| h.name).collect())
}

/// The harnesses a member is told of: those with a row (added, or shipped
/// and available) and every account harness with none yet, but Codex
/// Security not added, which is never suggested for a model (an OpenAI
/// model is Codex's; Codex Security is chosen for a security review, by
/// name), though one added is told of as any other.
fn known_harnesses(ctx: &Ctx) -> R<Vec<String>> {
    use pill_proto::api::{harness_id, is_codex_security, ACCOUNT_HARNESSES};
    let mut known: Vec<String> = ctx
        .list::<Harness>("1", &[])?
        .into_iter()
        .filter(|h| !is_codex_security(&h.name) || h.state == HarnessStatus::Added)
        .map(|h| h.name)
        .collect();
    for kind in ACCOUNT_HARNESSES.iter().filter(|k| !is_codex_security(k.harness)) {
        if !known.iter().any(|h| harness_id(h) == kind.harness) {
            known.push(kind.harness.to_owned());
        }
    }
    Ok(known)
}

/// The harnesses, added or not, that would run `row` on the accounts that
/// serve it and are on: what a member is told to add when no added one does
/// ([`could_run`] gave none).
///
/// None where adding one would not help: a model with harness names runs in
/// those alone, and [`could_run_with`] weighed each of them, added or not;
/// one that is switched off ([`switched_off`]) runs on no account, nor on
/// pill-router.
fn would_run(ctx: &Ctx, row: &Model) -> R<Vec<String>> {
    if !row.harnesses().is_empty() {
        return Ok(Vec::new());
    }
    let (routing, accounts, pill_router) = auth_of(ctx)?;
    if switched_off(row, &accounts) {
        return Ok(Vec::new());
    }
    let known = known_harnesses(ctx)?;
    let natives = Natives::of(ctx, &routing, &accounts)?;
    let on: Vec<Account> = accounts.iter().filter(|a| a.state != AccountState::Off).cloned().collect();
    let family = family_of(row, &accounts);
    let mut would: Vec<String> = known
        .into_iter()
        .filter(|h| fits_family(h, row, family, &routing, &accounts, pill_router.as_ref()) && runs_on_serving(h, row, &routing, &accounts, &on, pill_router.as_ref(), &natives))
        .collect();
    would.sort();
    would.dedup();
    Ok(would)
}

/// The harnesses, added or not, that would run `row`, which no account
/// serves and no harness has a name for, once added: any but another
/// maker's than its `family`'s (one its source gives the model aside:
/// [`fits_family`]), one on an API provider (which runs
/// only what it serves), one on a sign-in known not to serve it
/// ([`pill_proto::api::off_own_sign_in`]), and one left on what a member
/// switched off ([`on_switched_off`]).
fn would_add(ctx: &Ctx, row: &Model, family: Option<&'static str>) -> R<Vec<String>> {
    let known = known_harnesses(ctx)?;
    let (routing, accounts, pill_router) = auth_of(ctx)?;
    let natives = Natives::of(ctx, &routing, &accounts)?;
    let mut would: Vec<String> = known
        .into_iter()
        .filter(|h| fits_family(h, row, family, &routing, &accounts, pill_router.as_ref()) && !on_other_provider(h, row, &routing, &accounts, pill_router.as_ref(), &natives) && !pill_proto::api::off_own_sign_in(h, row, &routing, &accounts, pill_router.as_ref()) && !on_switched_off(h, &routing, &accounts))
        .collect();
    would.sort();
    would.dedup();
    Ok(would)
}

/// Whether everything `harness` runs on is switched off: adding it would run
/// nothing until a member turns one back on. One merely not set up yet (no
/// account, signed out, no provider) is not: adding it is how it gets set
/// up, so this is narrower than [`pill_proto::api::auth_ready_with`].
fn on_switched_off(harness: &str, routing: &Routing, accounts: &[Account]) -> bool {
    let sources = pill_proto::api::effective_sources(harness, routing, accounts);
    !sources.is_empty() && sources.iter().all(|auth| is_switched_off(auth, accounts))
}

/// Whether `auth` names an account or API provider a member switched off:
/// never one not set up yet, which names none, nor pill-router.
fn is_switched_off(auth: &pill_proto::api::EffectiveAuth, accounts: &[Account]) -> bool {
    auth.account().or(auth.api()).is_some_and(|name| accounts.iter().any(|a| a.name == name && a.state == AccountState::Off))
}

/// Whether `harness` may run `row`, of the maker's `family`, by what it is:
/// never another maker's harness ([`pill_proto::api::runs_family`]), but one
/// its source gives the model ([`pill_proto::api::source_grants`]).
fn fits_family(harness: &str, row: &Model, family: Option<&'static str>, routing: &Routing, accounts: &[Account], pill_router: Option<&PillRouter>) -> bool {
    pill_proto::api::runs_family(harness, family) || pill_proto::api::source_grants(harness, &row.name, routing, accounts, pill_router)
}

/// The workspace's routing, every account the gateway can use and its
/// pill-router ([`auth_of`]).
pub(crate) type Auth = (Routing, Vec<Account>, Option<PillRouter>);

/// The workspace's routing, every account the gateway can use (not one
/// held for a member's own turns) and its pill-router, as
/// [`pill_proto::api::harness_auth`] and
/// [`pill_proto::api::auth_ready_with`] read them.
pub(crate) fn auth_of(ctx: &Ctx) -> R<Auth> {
    let workspace = ctx.get::<Workspace>(WORKSPACE_KEY)?;
    let pill_router = workspace.as_ref().and_then(|w| w.pill_router.clone());
    let routing = workspace.map(|w| w.routing).unwrap_or_default();
    let accounts = ctx.list::<Account>("1", &[])?.into_iter().filter(|a| !a.serves.own_turns()).collect();
    Ok((routing, accounts, pill_router))
}

/// Whether `row` is switched off where accounts know it: an account lists
/// it (serves it, or has it in its catalog turned off), and no account that
/// is on serves it. The Settings switch of a model, or of the accounts that
/// serve it. pill-router's switches are no part of it: a model pill-router
/// stops serving (switched off, the member's switch of it off) is refused to
/// the harnesses on pill-router alone ([`on_other_provider`]), never to one
/// on its own sign-in or another provider. Nor is a provider's refusal
/// ([`pill_proto::catalog::CatalogModel::refused`]): that is the account's
/// alone, and keeps only the harnesses on it from the model
/// ([`pill_proto::api::off_own_sign_in`]), never every other.
fn switched_off(row: &Model, accounts: &[Account]) -> bool {
    let listed = |a: &Account| serves_model(a, row) || a.catalog.models.get(&row.name).is_some_and(|m| m.refused.is_none());
    accounts.iter().any(listed) && !accounts.iter().any(|a| a.state != AccountState::Off && serves_model(a, row))
}

/// The maker's family of `row`, as everything reads it
/// ([`pill_proto::api::family_of`]): by its own names, else the id an
/// account that serves or lists it knows it by.
pub(crate) fn family_of(row: &Model, accounts: &[Account]) -> Option<&'static str> {
    pill_proto::api::family_of(row, accounts)
}

/// Whether `account` serves the model `row`.
fn serves_model(account: &Account, row: &Model) -> bool {
    row.accounts.contains(&account.name) || account.models.contains_key(&row.name)
}

/// Whether `harness` runs on an API provider that does not serve `row`, or
/// on pill-router where it does not serve `row` to it
/// ([`pill_proto::api::pill_router_serves_for`]): those run only what they
/// serve. Antigravity on a pill-router that has synced no models yet runs on
/// its leased account as it would on its own: nothing narrows it.
///
/// Or the harness turned `row` off for itself on the source it runs on
/// ([`pill_proto::api::harness_allows_model_on_source`]): on a provider it
/// shares with other harnesses, it runs only what it has on there, whatever
/// the provider serves the rest.
///
/// A multi-source harness on several sources ([`pill_proto::api::effective_sources`])
/// is off only where none of them serves `row` with it on for the harness. One
/// a member switched off serves nothing: counted, a turn would resolve to it
/// ([`pill_proto::api::resolve_turn_auth`]) whatever else is on. Its own
/// account not set up yet still counts, as it may serve `row` once it is;
/// signed in, it counts unless it is known not to serve `row`
/// ([`pill_proto::api::own_sign_in_bars`]).
/// An AI lab's harness on an API provider or pill-router is off a model the
/// harness itself does not list ([`Natives`]).
fn on_other_provider(harness: &str, row: &Model, routing: &Routing, accounts: &[Account], pill_router: Option<&PillRouter>, natives: &Natives) -> bool {
    use pill_proto::api::EffectiveAuth;
    let linked = |a: &str| row.accounts.iter().any(|n| n == a);
    if pill_proto::api::chosen_sources(harness, routing).is_some() {
        let serves_on = |auth: &EffectiveAuth| {
            if is_switched_off(auth, accounts) {
                return false;
            }
            let Some(key) = pill_proto::api::source_key_for_auth(harness, auth) else { return false };
            let serves = match auth {
                EffectiveAuth::Api { provider: Some(provider) } => accounts.iter().any(|a| &a.name == provider && serves_model(a, row)),
                EffectiveAuth::Api { provider: None } => false,
                EffectiveAuth::PillRouter => !pill_proto::api::pill_router_refuses_for(harness, &row.name, pill_router, routing),
                EffectiveAuth::Account { .. } | EffectiveAuth::NotSetUp => !pill_proto::api::own_sign_in_bars(harness, row, routing, accounts, pill_router),
            };
            serves && pill_proto::api::harness_model_enabled_linked(harness, &key, &row.name, &linked, routing, accounts, pill_router)
        };
        return !pill_proto::api::effective_sources(harness, routing, accounts).iter().any(serves_on);
    }
    let off = match pill_proto::api::harness_auth(harness, routing, accounts) {
        EffectiveAuth::Api { provider: Some(provider) } => !accounts.iter().any(|a| a.name == provider && serves_model(a, row)),
        EffectiveAuth::PillRouter => pill_proto::api::pill_router_refuses_for(harness, &row.name, pill_router, routing),
        _ => false,
    };
    off || natives.off(harness, row, routing, accounts) || !pill_proto::api::harness_allows_model_linked(harness, &row.name, &linked, routing, accounts, pill_router)
}

/// The models each AI lab's harness on an API provider or pill-router lists
/// itself ([`pill_proto::api::harness_native_models`]), worked out once for
/// a look at what may run: none where no such harness is off its own
/// account, so nothing is read then.
pub(crate) struct Natives {
    sets: BTreeMap<String, Option<std::collections::BTreeSet<String>>>,
}

impl Natives {
    /// The workspace's, on its auth already read ([`auth_of`]).
    pub(crate) fn of_auth(ctx: &Ctx, auth: &Auth) -> R<Natives> {
        Natives::of(ctx, &auth.0, &auth.1)
    }

    pub(crate) fn of(ctx: &Ctx, routing: &Routing, accounts: &[Account]) -> R<Natives> {
        let bound: Vec<&str> = pill_proto::api::AI_LAB_HARNESSES
            .iter()
            .copied()
            .filter(|h| pill_proto::api::native_bound_applies(h, &pill_proto::api::harness_auth(h, routing, accounts)))
            .collect();
        let mut sets = BTreeMap::new();
        if bound.is_empty() {
            return Ok(Natives { sets });
        }
        let models = ctx.list::<Model>("1", &[])?;
        for harness in bound {
            sets.insert(harness.to_owned(), pill_proto::api::harness_native_models(harness, &models, accounts));
        }
        Ok(Natives { sets })
    }

    /// Whether `harness` is an AI lab's off its own account whose own list
    /// leaves `row` out.
    pub(crate) fn off(&self, harness: &str, row: &Model, routing: &Routing, accounts: &[Account]) -> bool {
        let Some(Some(native)) = self.sets.get(&pill_proto::api::harness_id(harness)) else { return false };
        let auth = pill_proto::api::harness_auth(harness, routing, accounts);
        if !pill_proto::api::native_bound_applies(harness, &auth) {
            return false;
        }
        let id = auth.api().and_then(|p| accounts.iter().find(|a| a.name == p)).and_then(|a| a.models.get(&row.name).cloned());
        !pill_proto::api::native_allows_in(harness, native, &row.name, id.as_deref(), Some(row))
    }
}

/// Whether the harness `harness` runs on an account, of `serving`, that
/// serves `row`: its auth (read from all of `accounts`) is that sign-in, or
/// that API provider; or it is on pill-router, which serves `row` to it.
///
/// Never one the harness turned off for itself there
/// ([`pill_proto::api::harness_allows_model_on_source`]).
fn runs_on_serving(harness: &str, row: &Model, routing: &Routing, accounts: &[Account], serving: &[Account], pill_router: Option<&PillRouter>, natives: &Natives) -> bool {
    let linked = |a: &str| row.accounts.iter().any(|n| n == a);
    let on_serving = |auth: &pill_proto::api::EffectiveAuth| {
        serving.iter().filter(|a| serves_model(a, row)).any(|account| match account.kind {
            AccountKind::SignIn => auth.account() == Some(account.name.as_str()),
            AccountKind::Key => auth.api() == Some(account.name.as_str()),
        })
    };
    if pill_proto::api::chosen_sources(harness, routing).is_some() {
        // Several sources: any of them that serves it, with it on there for
        // the harness.
        return pill_proto::api::effective_sources(harness, routing, accounts).iter().any(|auth| {
            let Some(key) = pill_proto::api::source_key_for_auth(harness, auth) else { return false };
            if !pill_proto::api::harness_model_enabled_linked(harness, &key, &row.name, &linked, routing, accounts, pill_router) {
                return false;
            }
            match auth {
                pill_proto::api::EffectiveAuth::PillRouter => pill_proto::api::pill_router_serves_for(pill_router, &row.name, harness, routing),
                _ => on_serving(auth),
            }
        });
    }
    if natives.off(harness, row, routing, accounts) {
        return false;
    }
    let auth = pill_proto::api::harness_auth(harness, routing, accounts);
    if auth == pill_proto::api::EffectiveAuth::PillRouter {
        return pill_proto::api::pill_router_serves_for(pill_router, &row.name, harness, routing);
    }
    if !pill_proto::api::harness_allows_model_linked(harness, &row.name, &linked, routing, accounts, pill_router) {
        return false;
    }
    on_serving(&auth)
}

/// The role's model and each of its fallbacks has a harness that runs it.
pub(crate) fn harnesses_run(ctx: &Ctx, role: &Role) -> R<()> {
    runs_on(ctx, role.harness.as_ref(), role.model.as_ref(), &role.fallbacks)
}

/// A role's harness, model and fallbacks each run: the harness added, and
/// the model and each fallback with a harness that runs it. What a role
/// not yet made (`role_create_checked`) is checked by, as one made is.
fn runs_on(ctx: &Ctx, harness: Option<&String>, model: Option<&String>, fallbacks: &[Fallback]) -> R<()> {
    // A role names only a harness that has been added.
    if let Some(harness) = harness {
        super::account::harness_added(ctx, harness)?;
    }
    if let Some(model) = model {
        harness_runs(ctx, model, harness)?;
    }
    for fallback in fallbacks {
        harness_runs(ctx, &fallback.model, fallback.harness.as_ref())?;
    }
    Ok(())
}

/// A role's fallbacks as kept: each effort one its model offers, in the
/// model's own spelling (as a thread's is, `run::given_effort`); an empty
/// one is none. One a fallback already had (`kept`, the role's fallbacks
/// before) stays as it was even where its model no longer offers it, so
/// an effort gone stale never blocks a change to the others: on a turn it
/// gives way to the thread's own or the role's where the model names it,
/// else (after a thread's own, clamped) is clamped to the nearest the
/// model offers, and is passed over only where it cannot be clamped
/// (`runner::turn_effort`).
pub(crate) fn fallbacks_ok(ctx: &Ctx, fallbacks: &[Fallback], kept: &[Fallback]) -> R<Vec<Fallback>> {
    fallbacks
        .iter()
        .map(|fallback| {
            let effort = match fallback.effort.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
                Some(given) => match kept.iter().find(|k| k.model == fallback.model).and_then(|k| k.effort.as_deref()) {
                    Some(had) if had.eq_ignore_ascii_case(given) => Some(had.to_owned()),
                    _ => Some(super::run::given_effort(ctx, Some(&fallback.model), given)?),
                },
                None => None,
            };
            // Its speed the same way: one its model offers (canonical) and
            // its harness can send. One already had on the same model in
            // the same harness is kept as it was, or none where that
            // harness cannot send it; named with another harness, it is a
            // new pick. Faster than `standard` only the member's own choice.
            let speed = match fallback.speed.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(given) => match kept.iter().find(|k| {
                    super::run::same_speed_pick((Some(&k.model), k.harness.as_deref(), k.speed.as_deref()), (Some(&fallback.model), fallback.harness.as_deref(), Some(given)))
                }) {
                    Some(had) => super::run::kept_speed(fallback.harness.as_deref(), had.speed.clone()),
                    None => {
                        super::run::may_choose_speed(ctx, Some(given), "role.update")?;
                        Some(super::run::given_speed(ctx, Some(&fallback.model), fallback.harness.as_deref(), given)?)
                    }
                },
                None => None,
            };
            Ok(Fallback { effort, speed, ..fallback.clone() })
        })
        .collect()
}

/// The outcomes a role works in exist, and a project's role works in that
/// project's outcomes.
fn picks_up_exists(ctx: &Ctx, scope: &Scope, picks_up: &PicksUp) -> R<()> {
    for outcome in &picks_up.outcomes {
        let row: Outcome = ctx.need(outcome.as_str())?;
        if let Scope::Project { project } = scope {
            if row.project != *project {
                return invalid(format!("the outcome `{}` is in another project", row.title));
            }
        }
    }
    Ok(())
}

/// What a role may use exists.
fn may_use_exists(ctx: &Ctx, may_use: &MayUse) -> R<()> {
    for place in &may_use.places {
        ctx.need::<Place>(place.as_str())?;
    }
    for connection in &may_use.connections {
        ctx.need::<Connection>(connection.as_str())?;
    }
    Ok(())
}

/// A gate a project hands to a role: its name, and its project's, only where
/// the reader may be told that project's name (`setting::reader_sees_project`).
struct Handed {
    gate: String,
    by: Option<String>,
}

/// The gates that projects hand to a role. One a project a thread may not
/// see (one in a sealed compartment it is outside) hands it is never said by
/// name, nor is that project. They stay in the role's `may_decide` for as
/// long as they are handed to it.
fn handed_to(ctx: &Ctx, role: &RoleId) -> R<Vec<Handed>> {
    let mut handed = Vec::new();
    for project in ctx.list::<Project>("1", &[])? {
        for gate in &project.settings.gates {
            if matches!(&gate.decides, Decides::Role { role: decider } if decider == role) {
                let by = super::setting::reader_sees_project(ctx, &project.id)?.then(|| project.name.clone());
                handed.push(Handed { gate: gate.name.clone(), by });
            }
        }
    }
    Ok(handed)
}

/// What a thread is told of a gate handed to a role by a project it is not
/// told of, where the role would no longer decide it.
const GATE_UNTOLD: &str = "Another project hands this role a gate it would no longer decide: the member can change who decides it there first";

/// The five roles that do the system's own work, made with the workspace.
pub(crate) fn built_in_roles(ctx: &mut Ctx) -> R<()> {
    for job in SystemJob::ALL {
        let mut row = Role {
            id: ctx.id(),
            scope: Scope::Workspace,
            name: job.as_str().to_owned(),
            built_in: Some(job),
            project_role: None,
            model: None,
            harness: None,
            effort: None,
            fallbacks: Vec::new(),
            picks_up: PicksUp::default(),
            may_decide: Vec::new(),
            may_use: MayUse::default(),
            drafts_outward: false,
            auto_dispatch: true,
            reads_only: false,
            asks_first: None,
            at_once: None,
            compact: Compact::default(),
            text: String::new(),
            stuck_if_silent: None,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
            target: None,
            context_window: None,
            auto_compact_cold_over: None,
            auto_rotate_over: None,
            prompt_cache_ttl: None,
            speed: None,
            source: None,
        };
        ctx.put(&mut row)?;
        ctx.emit(
            EventKind::RoleCreated,
            ctx::row_ref(&row),
            json!({ "name": row.name, "built_in": job }),
        );
    }
    Ok(())
}

/// A project's `hive` and `workhorse` are the ones it started with: no
/// other role of the project takes either name.
fn started_with(ctx: &Ctx, scope: &Scope, name: &str) -> R<()> {
    let Scope::Project { project } = scope else {
        return Ok(());
    };
    for kind in ProjectRole::BOTH {
        if name == kind.as_str() && crate::may::project_role(ctx, project, kind)?.is_some() {
            return conflict(format!("the project has its `{name}` already"));
        }
    }
    Ok(())
}

pub(crate) fn role_create(ctx: &mut Ctx, a: &RoleCreate) -> R<Output> {
    named(&a.name, "a role's name")?;
    // Roles are a project's: the workspace has only the five that do the
    // system's own work. Only the hub itself (an older record brought
    // over) writes another workspace role.
    let hub = matches!(ctx.actor, Actor::Hub);
    if matches!(a.scope, Scope::Workspace) && !hub {
        return not_allowed("roles belong to a project: add it in the project's settings");
    }
    scope_exists(ctx, &a.scope)?;
    started_with(ctx, &a.scope, &a.name)?;
    members_alone(ctx, "role.create", !hub && role_create_members_alone(a))?;
    let fallbacks = role_create_fields(ctx, a)?;
    let id = ctx.new_id(RowKind::Role, &a.id)?;
    let mut row = role_made(a, id, fallbacks);
    harnesses_run(ctx, &row)?;
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::RoleCreated,
        ctx::row_ref(&row),
        json!({ "name": a.name }),
    );
    Ok(created(&row))
}

/// Whether a new role sets what is a member's alone: what its threads run
/// on and where (its model, harness, effort, fallbacks, target), how many
/// run at once, what it may do, and how much its harness asks first.
pub(crate) fn role_create_members_alone(a: &RoleCreate) -> bool {
    a.model.is_some()
        || a.harness.is_some()
        || a.at_once.is_some()
        || !a.picks_up.is_empty()
        || !a.may_decide.is_empty()
        || a.may_use != MayUse::default()
        || a.drafts_outward
        || a.reads_only
        || a.asks_first.is_some()
        || a.effort.is_some()
        || a.speed.is_some()
        || !a.fallbacks.is_empty()
        || a.target.is_some()
        || a.context_window.is_some()
        // A paid cost setting (1h cache writes bill at twice the input
        // rate): the owner's, as its context window and speed are.
        || a.prompt_cache_ttl.is_some()
}

/// A new role's own fields, checked as `role.create` checks them once its
/// caller may set them: its model named, at least one thread at once, what
/// it may use and pick up there, a silence of at least a minute, and its
/// fallbacks with their efforts as the record keeps them.
fn role_create_fields(ctx: &Ctx, a: &RoleCreate) -> R<Vec<Fallback>> {
    if let Some(model) = &a.model {
        named(model, "a role's model")?;
    }
    if a.at_once == Some(0) {
        return invalid(
            "a role runs at least one thread at once; leave `at_once` out for no limit",
        );
    }
    may_use_exists(ctx, &a.may_use)?;
    picks_up_exists(ctx, &a.scope, &a.picks_up)?;
    silence_ok(a.stuck_if_silent)?;
    cold_over_ok(a.auto_compact_cold_over)?;
    rotate_over_ok(a.auto_rotate_over)?;
    if let Some(target) = &a.target {
        super::targets::check_role_target(ctx, &a.scope, target)?;
    }
    super::account::chosen_source(ctx, a.harness.as_deref(), a.model.as_deref(), a.source.as_deref())?;
    // Its speed: one its model offers, faster than `standard` only the
    // member's own choice.
    if let Some(speed) = a.speed.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        super::run::may_choose_speed(ctx, Some(speed), "role.create")?;
        super::run::given_speed(ctx, a.model.as_deref(), a.harness.as_deref(), speed)?;
    }
    fallbacks_ok(ctx, &a.fallbacks, &[])
}

/// The role `role.create` makes, under `id`.
pub(crate) fn role_made(a: &RoleCreate, id: RoleId, fallbacks: Vec<Fallback>) -> Role {
    Role {
        id,
        scope: a.scope.clone(),
        name: a.name.clone(),
        built_in: None,
        project_role: None,
        model: a.model.clone(),
        harness: a.harness.clone(),
        effort: a.effort.clone(),
        speed: a.speed.as_deref().and_then(pill_proto::catalog::normalize_speed).map(str::to_owned),
        fallbacks,
        picks_up: a.picks_up.clone(),
        may_decide: a.may_decide.clone(),
        may_use: a.may_use.clone(),
        drafts_outward: a.drafts_outward,
        auto_dispatch: a.auto_dispatch.unwrap_or(true),
        reads_only: a.reads_only,
        asks_first: a.asks_first,
        at_once: a.at_once,
        compact: a.compact,
        text: a.text.clone(),
        stuck_if_silent: a.stuck_if_silent,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
        target: a.target.clone(),
        context_window: a.context_window,
        auto_compact_cold_over: a.auto_compact_cold_over,
        auto_rotate_over: a.auto_rotate_over,
        prompt_cache_ttl: a.prompt_cache_ttl,
        source: a.source.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned),
    }
}

/// A cold-boundary compaction threshold of at least
/// [`pill_proto::AUTO_COMPACT_COLD_OVER_MIN`] tokens: under it a thread
/// would compact on nearly every cold resume.
fn cold_over_ok(tokens: Option<u64>) -> R<()> {
    match tokens {
        Some(tokens) if tokens < pill_proto::AUTO_COMPACT_COLD_OVER_MIN => invalid(format!(
            "`auto_compact_cold_over` is at least {} tokens; empty it with `clear` to never compact at a cold boundary",
            pill_proto::AUTO_COMPACT_COLD_OVER_MIN
        )),
        _ => Ok(()),
    }
}

/// A quiet rotation threshold of at least
/// [`pill_proto::AUTO_ROTATE_OVER_MIN`] tokens: under it a thread would
/// start a fresh session after nearly every turn.
fn rotate_over_ok(tokens: Option<u64>) -> R<()> {
    match tokens {
        Some(tokens) if tokens < pill_proto::AUTO_ROTATE_OVER_MIN => {
            invalid(format!("`auto_rotate_over` is at least {} tokens; empty it with `clear` to never rotate by context", pill_proto::AUTO_ROTATE_OVER_MIN))
        }
        _ => Ok(()),
    }
}

/// What the member's yes to a thread's proposed `role.create` would
/// refuse, refused before it is asked: every check of the command but who
/// may set its fields (the member, whose yes it is) and minting its id.
/// No row is written.
pub(crate) fn role_create_checked(ctx: &Ctx, a: &RoleCreate) -> R<()> {
    named(&a.name, "a role's name")?;
    scope_exists(ctx, &a.scope)?;
    started_with(ctx, &a.scope, &a.name)?;
    let fallbacks = role_create_fields(ctx, a)?;
    runs_on(ctx, a.harness.as_ref(), a.model.as_ref(), &fallbacks)
}

/// Whether a role's change sets or empties what is a member's alone: its
/// model, harness, effort or fallbacks (what its threads run on), where its
/// threads run (its target), how many of its threads run at once, what it
/// may do, how much its harness asks first, or letting the hub start its
/// items by itself again
/// (`auto_dispatch: true`; turning it off is anyone's who may change the
/// role, as it only hands its items back to Hive).
pub(crate) fn role_update_members_alone(a: &RoleUpdate) -> bool {
    let empties = |field: RoleField| a.clear.contains(&field);
    a.model.is_some()
            || a.harness.is_some()
            || a.effort.is_some()
            || a.speed.is_some()
            || a.fallbacks.is_some()
            || a.at_once.is_some()
            || a.picks_up.is_some()
            || a.may_decide.is_some()
            || a.may_use.is_some()
            || a.drafts_outward.is_some()
            || a.reads_only.is_some()
            || a.auto_dispatch == Some(true)
            || a.asks_first.is_some()
            || a.target.is_some()
            || a.context_window.is_some()
            || a.source.is_some()
            || empties(RoleField::Model)
            || empties(RoleField::Harness)
            || empties(RoleField::Source)
            || empties(RoleField::Effort)
            || empties(RoleField::Fallbacks)
            || empties(RoleField::AtOnce)
            || empties(RoleField::PicksUp)
            || empties(RoleField::MayDecide)
            || empties(RoleField::MayUse)
            || empties(RoleField::AsksFirst)
            || empties(RoleField::Target)
            || empties(RoleField::ContextWindow)
            // A paid cost setting, set or cleared: the owner's.
            || a.prompt_cache_ttl.is_some()
            || empties(RoleField::PromptCacheTtl)
}

pub(crate) fn role_update(ctx: &mut Ctx, a: &RoleUpdate) -> R<Output> {
    let row: Role = ctx.need(a.role.as_str())?;
    let was_at_once = row.at_once;
    let was_auto_dispatch = row.auto_dispatch;
    let was_target = row.target.clone();
    let (was_context_window, was_cold_over, was_ttl) = (row.context_window, row.auto_compact_cold_over, row.prompt_cache_ttl);
    let was_rotate_over = row.auto_rotate_over;
    let was_source = row.source.clone();
    members_alone(ctx, "role.update", role_update_members_alone(a))?;
    let mut row = role_updated(ctx, row, a)?;
    // Its threads that name no target of their own run where it says.
    let held = if row.target != was_target { super::direct::held_where(ctx, "role = ? AND state != 'archived'", &[rusqlite::types::Value::Text(row.id.to_string())])? } else { Vec::new() };
    ctx.put(&mut row)?;
    super::direct::retargeted(ctx, held)?;
    let mut said = json!({ "model": row.model, "at_once": row.at_once, "was_at_once": was_at_once, "auto_dispatch": row.auto_dispatch, "was_auto_dispatch": was_auto_dispatch });
    if row.target != was_target {
        said["target"] = json!(row.target);
        said["was_target"] = json!(was_target);
    }
    if row.context_window != was_context_window {
        said["context_window"] = json!(row.context_window);
        said["was_context_window"] = json!(was_context_window);
    }
    if row.auto_compact_cold_over != was_cold_over {
        said["auto_compact_cold_over"] = json!(row.auto_compact_cold_over);
        said["was_auto_compact_cold_over"] = json!(was_cold_over);
    }
    if row.auto_rotate_over != was_rotate_over {
        said["auto_rotate_over"] = json!(row.auto_rotate_over);
        said["was_auto_rotate_over"] = json!(was_rotate_over);
    }
    if row.prompt_cache_ttl != was_ttl {
        said["prompt_cache_ttl"] = json!(row.prompt_cache_ttl);
        said["was_prompt_cache_ttl"] = json!(was_ttl);
    }
    if row.source != was_source {
        said["source"] = json!(row.source);
        said["was_source"] = json!(was_source);
    }
    ctx.emit(EventKind::RoleUpdated, ctx::row_ref(&row), said);
    Ok(Output::Done)
}

/// A thread's `role.update` checked before it is asked of the member:
/// the role as it is and as the change would leave it, refused now for
/// whatever the member's yes would be refused for (a field both set and
/// emptied, a model no harness runs, an effort its model does not offer,
/// a gate a project hands it). Nothing is written.
pub(crate) fn role_update_checked(ctx: &Ctx, a: &RoleUpdate) -> R<(Role, Role)> {
    let was: Role = ctx.need(a.role.as_str())?;
    let will = role_updated(ctx, was.clone(), a)?;
    Ok((was, will))
}

/// The change that takes a role from `was` to `will`, and nothing more:
/// each field that differs set, each emptied named in `clear`. What a
/// thread restated as it already was is left out, so a yes given later
/// never puts back what the member changed since. A source goes with
/// the model and the harness it was chosen for ([`role_updated`] empties
/// it), so one kept across a change of either is named again with it.
pub(crate) fn role_update_between(was: &Role, will: &Role) -> RoleUpdate {
    let mut clear = Vec::new();
    let mut opt = |changed: bool, empty: bool, field: RoleField| -> bool {
        if changed && empty {
            clear.push(field);
        }
        changed && !empty
    };
    let model = opt(was.model != will.model, will.model.is_none(), RoleField::Model).then(|| will.model.clone()).flatten();
    let harness = opt(was.harness != will.harness, will.harness.is_none(), RoleField::Harness).then(|| will.harness.clone()).flatten();
    let runs_in = |role: &Role| role.harness.as_deref().map(pill_proto::api::harness_id);
    let source_kept = will.source.is_some() && (was.model != will.model || runs_in(was) != runs_in(will));
    let source = opt(was.source != will.source || source_kept, will.source.is_none(), RoleField::Source).then(|| will.source.clone()).flatten();
    let effort = opt(was.effort != will.effort, will.effort.is_none(), RoleField::Effort).then(|| will.effort.clone()).flatten();
    // A speed emptied is said as an empty one: `standard` again.
    let speed = (was.speed != will.speed).then(|| will.speed.clone().unwrap_or_default());
    let fallbacks = opt(was.fallbacks != will.fallbacks, will.fallbacks.is_empty(), RoleField::Fallbacks).then(|| will.fallbacks.clone());
    let picks_up = opt(was.picks_up != will.picks_up, will.picks_up.is_empty(), RoleField::PicksUp).then(|| will.picks_up.clone());
    let may_decide = opt(was.may_decide != will.may_decide, will.may_decide.is_empty(), RoleField::MayDecide).then(|| will.may_decide.clone());
    let may_use = opt(was.may_use != will.may_use, will.may_use == MayUse::default(), RoleField::MayUse).then(|| will.may_use.clone());
    let at_once = opt(was.at_once != will.at_once, will.at_once.is_none(), RoleField::AtOnce).then_some(will.at_once).flatten();
    let text = opt(was.text != will.text, will.text.is_empty(), RoleField::Text).then(|| will.text.clone());
    let stuck_if_silent = opt(was.stuck_if_silent != will.stuck_if_silent, will.stuck_if_silent.is_none(), RoleField::StuckIfSilent)
        .then_some(will.stuck_if_silent)
        .flatten();
    let asks_first = opt(was.asks_first != will.asks_first, will.asks_first.is_none(), RoleField::AsksFirst).then_some(will.asks_first).flatten();
    let target = opt(was.target != will.target, will.target.is_none(), RoleField::Target).then(|| will.target.clone()).flatten();
    let context_window = opt(was.context_window != will.context_window, will.context_window.is_none(), RoleField::ContextWindow).then_some(will.context_window).flatten();
    let auto_compact_cold_over = opt(was.auto_compact_cold_over != will.auto_compact_cold_over, will.auto_compact_cold_over.is_none(), RoleField::AutoCompactColdOver)
        .then_some(will.auto_compact_cold_over)
        .flatten();
    let auto_rotate_over = opt(was.auto_rotate_over != will.auto_rotate_over, will.auto_rotate_over.is_none(), RoleField::AutoRotateOver).then_some(will.auto_rotate_over).flatten();
    let prompt_cache_ttl = opt(was.prompt_cache_ttl != will.prompt_cache_ttl, will.prompt_cache_ttl.is_none(), RoleField::PromptCacheTtl).then_some(will.prompt_cache_ttl).flatten();
    RoleUpdate {
        role: will.id.clone(),
        name: (was.name != will.name).then(|| will.name.clone()),
        model,
        harness,
        effort,
        speed,
        fallbacks,
        picks_up,
        may_decide,
        may_use,
        drafts_outward: (was.drafts_outward != will.drafts_outward).then_some(will.drafts_outward),
        auto_dispatch: (was.auto_dispatch != will.auto_dispatch).then_some(will.auto_dispatch),
        reads_only: (was.reads_only != will.reads_only).then_some(will.reads_only),
        asks_first,
        at_once,
        compact: (was.compact != will.compact).then_some(will.compact),
        text,
        stuck_if_silent,
        clear,
        target,
        context_window,
        auto_compact_cold_over,
        auto_rotate_over,
        prompt_cache_ttl,
        source,
    }
}

/// What a change to a role says once those before it in its ask are made:
/// what it changes of them ([`role_update_between`] `so_far` and `will`),
/// and what it named itself (`named`) that the role as it is (`was`) is
/// not, though one before it does that too. So a no to that one never
/// takes out of this one what it asked.
pub(crate) fn role_update_after(was: &Role, so_far: &Role, will: &Role, named: &RoleUpdate) -> RoleUpdate {
    let mut only = role_update_between(so_far, will);
    let alone = role_update_between(was, will);
    macro_rules! keep {
        ($($field:ident),+ $(,)?) => {
            $(if only.$field.is_none() && named.$field.is_some() {
                only.$field = alone.$field;
            })+
        };
    }
    keep!(
        name, model, harness, source, effort, speed, fallbacks, picks_up, may_decide, may_use, drafts_outward, auto_dispatch, reads_only, asks_first, at_once, compact, text, stuck_if_silent, target,
        context_window, auto_compact_cold_over, auto_rotate_over, prompt_cache_ttl,
    );
    // Set to nothing reads as emptied.
    let emptied = |field: &RoleField| match field {
        RoleField::Source => named.source.is_some(),
        RoleField::Fallbacks => named.fallbacks.is_some(),
        RoleField::PicksUp => named.picks_up.is_some(),
        RoleField::MayDecide => named.may_decide.is_some(),
        RoleField::MayUse => named.may_use.is_some(),
        RoleField::Text => named.text.is_some(),
        _ => false,
    };
    for field in alone.clear {
        if !only.clear.contains(&field) && (named.clear.contains(&field) || emptied(&field)) {
            only.clear.push(field);
        }
    }
    only
}

/// `row` as `a` would leave it, every field checked as `role.update`
/// checks it. Writes nothing: [`role_update`] keeps it, and a thread's
/// change is checked by it before it is asked ([`role_update_checked`]),
/// one of several to the same role after those before it too
/// (`setting::settings_propose`).
pub(crate) fn role_updated(ctx: &Ctx, mut row: Role, a: &RoleUpdate) -> R<Role> {
    let empties = |field: RoleField| a.clear.contains(&field);
    let (was_model, was_harness) = (row.model.clone(), row.harness.clone());
    let both = [
        (a.model.is_some(), RoleField::Model, "model"),
        (a.harness.is_some(), RoleField::Harness, "harness"),
        (a.source.is_some(), RoleField::Source, "source"),
        (a.effort.is_some(), RoleField::Effort, "effort"),
        (a.fallbacks.is_some(), RoleField::Fallbacks, "fallbacks"),
        (a.picks_up.is_some(), RoleField::PicksUp, "picks_up"),
        (a.may_decide.is_some(), RoleField::MayDecide, "may_decide"),
        (a.may_use.is_some(), RoleField::MayUse, "may_use"),
        (a.at_once.is_some(), RoleField::AtOnce, "at_once"),
        (a.text.is_some(), RoleField::Text, "text"),
        (
            a.stuck_if_silent.is_some(),
            RoleField::StuckIfSilent,
            "stuck_if_silent",
        ),
        (a.asks_first.is_some(), RoleField::AsksFirst, "asks_first"),
        (a.target.is_some(), RoleField::Target, "target"),
        (a.context_window.is_some(), RoleField::ContextWindow, "context_window"),
        (a.auto_compact_cold_over.is_some(), RoleField::AutoCompactColdOver, "auto_compact_cold_over"),
        (a.auto_rotate_over.is_some(), RoleField::AutoRotateOver, "auto_rotate_over"),
        (a.prompt_cache_ttl.is_some(), RoleField::PromptCacheTtl, "prompt_cache_ttl"),
    ];
    for (given, field, name) in both {
        if given && empties(field) {
            return invalid(format!("`{name}` is both set and emptied"));
        }
    }
    for field in &a.clear {
        match field {
            RoleField::Model => row.model = None,
            RoleField::Harness => row.harness = None,
            RoleField::Source => row.source = None,
            RoleField::Effort => row.effort = None,
            RoleField::Fallbacks => row.fallbacks.clear(),
            RoleField::PicksUp => row.picks_up = PicksUp::default(),
            RoleField::MayDecide => row.may_decide.clear(),
            RoleField::MayUse => row.may_use = MayUse::default(),
            RoleField::AtOnce => row.at_once = None,
            RoleField::Text => row.text.clear(),
            RoleField::StuckIfSilent => row.stuck_if_silent = None,
            RoleField::AsksFirst => row.asks_first = None,
            RoleField::Target => row.target = None,
            RoleField::ContextWindow => row.context_window = None,
            RoleField::AutoCompactColdOver => row.auto_compact_cold_over = None,
            RoleField::AutoRotateOver => row.auto_rotate_over = None,
            RoleField::PromptCacheTtl => row.prompt_cache_ttl = None,
        }
    }
    silence_ok(a.stuck_if_silent)?;
    if let Some(minutes) = a.stuck_if_silent {
        row.stuck_if_silent = Some(minutes);
    }
    if let Some(name) = &a.name {
        named(name, "a role's name")?;
        if row.built_in.is_some() && *name != row.name {
            return conflict("a built-in role keeps its name");
        }
        if row.project_role.is_some() && *name != row.name {
            return conflict("a project's hive and workhorse keep their names");
        }
        if *name != row.name {
            started_with(ctx, &row.scope, name)?;
        }
        row.name = name.clone();
    }
    if let Some(model) = &a.model {
        named(model, "a role's model")?;
        row.model = Some(model.clone());
    }
    if let Some(harness) = &a.harness {
        named(harness, "a role's harness")?;
        // Another harness: the source chosen for the one before goes,
        // unless one is named with it.
        if row.harness.as_deref().map(pill_proto::api::harness_id) != Some(pill_proto::api::harness_id(harness)) {
            row.source = None;
        }
        row.harness = Some(harness.clone());
    }
    // Another model, or none: its source was chosen for the one before.
    if empties(RoleField::Harness) || empties(RoleField::Model) || a.model.as_ref().is_some_and(|model| was_model.as_ref() != Some(model)) {
        row.source = None;
    }
    if let Some(source) = &a.source {
        row.source = super::account::chosen_source(ctx, row.harness.as_deref(), row.model.as_deref(), Some(source))?;
    }
    // An effort is one its model offers, kept in the model's own spelling
    // (one of the known efforts where the model lists none), whoever sends
    // it. A built-in role's job runs in the harness the member chose for
    // its model, with this effort passed on verbatim (`hub/src/asker.rs`):
    // run as set, or refused there with why, never dropped. So a built-in
    // role's effort is kept as given.
    if let Some(effort) = &a.effort {
        named(effort, "a role's effort")?;
        row.effort = Some(if row.built_in.is_some() {
            effort.trim().to_owned()
        } else {
            super::run::given_effort(ctx, row.model.as_deref(), effort)?
        });
    }
    // Its speed (service tier): one its model offers, canonical; empty
    // goes back to `standard`. A built-in role's system jobs run at
    // `standard` alone, and any other speed is ever only the member's own
    // pick. A speed goes with the model it was picked for: the model
    // changed or emptied with no speed named in the same change, the role
    // runs at `standard` again (a Codex fast pick never carries over to
    // another provider's fast mode, nor, with no model, to every model).
    // Another harness for the same model keeps it only where that harness
    // can send it. The speed it had, said again on the same model and
    // harness (the role's sheet sends every field), is kept the same way:
    // one saved that its harness cannot send is cleared, and never refuses
    // a change to the role's other fields.
    match &a.speed {
        Some(speed) => {
            row.speed = match speed.trim() {
                "" => None,
                given => {
                    if row.built_in.is_some() && super::run::non_standard_speed(given) {
                        return invalid("a built-in role's jobs run at the standard speed");
                    }
                    super::run::may_choose_speed(ctx, Some(given), "role.update")?;
                    let was = (was_model.as_deref(), was_harness.as_deref(), row.speed.as_deref());
                    if super::run::same_speed_pick(was, (row.model.as_deref(), row.harness.as_deref(), Some(given))) {
                        super::run::kept_speed(row.harness.as_deref(), row.speed.take())
                    } else {
                        Some(super::run::given_speed(ctx, row.model.as_deref(), row.harness.as_deref(), given)?)
                    }
                }
            };
        }
        None if row.model != was_model => row.speed = None,
        None if a.harness.is_some() => row.speed = super::run::kept_speed(row.harness.as_deref(), row.speed.take()),
        None => {}
    }
    if let Some(fallbacks) = &a.fallbacks {
        if row.built_in.is_some() && fallbacks.iter().any(|f| f.speed.as_deref().is_some_and(super::run::non_standard_speed)) {
            return invalid("a built-in role's jobs run at the standard speed, on its fallbacks too");
        }
        row.fallbacks = fallbacks_ok(ctx, fallbacks, &row.fallbacks)?;
    }
    if let Some(picks_up) = &a.picks_up {
        picks_up_exists(ctx, &row.scope, picks_up)?;
        row.picks_up = picks_up.clone();
    }
    if let Some(may_decide) = &a.may_decide {
        row.may_decide = may_decide.clone();
    }
    if let Some(may_use) = &a.may_use {
        may_use_exists(ctx, may_use)?;
        row.may_use = may_use.clone();
    }
    if a.may_decide.is_some() || empties(RoleField::MayDecide) {
        for Handed { gate, by } in handed_to(ctx, &row.id)? {
            if !row.may_decide.contains(&gate) {
                return match by {
                    Some(project) => conflict(format!("{project} hands `{gate}` to this role; change who decides it there first")),
                    None => conflict(GATE_UNTOLD),
                };
            }
        }
    }
    if let Some(asks_first) = a.asks_first {
        row.asks_first = Some(asks_first);
    }
    if let Some(drafts_outward) = a.drafts_outward {
        row.drafts_outward = drafts_outward;
    }
    if let Some(reads_only) = a.reads_only {
        row.reads_only = reads_only;
    }
    if let Some(auto_dispatch) = a.auto_dispatch {
        row.auto_dispatch = auto_dispatch;
    }
    if let Some(at_once) = a.at_once {
        if at_once == 0 {
            return invalid(
                "a role runs at least one thread at once; empty `at_once` with `clear` for no limit",
            );
        }
        row.at_once = Some(at_once);
    }
    if let Some(compact) = a.compact {
        row.compact = compact;
    }
    if let Some(window) = a.context_window {
        row.context_window = Some(window);
    }
    cold_over_ok(a.auto_compact_cold_over)?;
    if let Some(tokens) = a.auto_compact_cold_over {
        row.auto_compact_cold_over = Some(tokens);
    }
    rotate_over_ok(a.auto_rotate_over)?;
    if let Some(tokens) = a.auto_rotate_over {
        row.auto_rotate_over = Some(tokens);
    }
    if let Some(ttl) = a.prompt_cache_ttl {
        row.prompt_cache_ttl = Some(ttl);
    }
    if let Some(text) = &a.text {
        row.text = text.clone();
    }
    // Where its threads run: one that exists and reaches the work of the
    // role's scope, as a project's own target is checked.
    if let Some(target) = &a.target {
        if row.built_in.is_some() {
            return invalid("a built-in role's job runs where the hub runs it: it takes no target");
        }
        super::targets::check_role_target(ctx, &row.scope, target)?;
        row.target = Some(target.clone());
    }
    // Checked when the change is to what the role runs on, so that a role
    // can still be renamed after a model gained a second harness. A
    // built-in role's job (Naming, Memory, Summary) runs in a harness too
    // (`hub/src/asker.rs`): one the member names is checked here to run
    // its model; with none named, the hub picks an added harness that runs
    // it when the job runs, and one that none runs fails there with why.
    if a.model.is_some()
        || a.harness.is_some()
        || a.fallbacks.is_some()
        || empties(RoleField::Model)
        || empties(RoleField::Harness)
        || empties(RoleField::Fallbacks)
    {
        if row.built_in.is_none() {
            harnesses_run(ctx, &row)?;
        } else {
            built_in_runs(ctx, &row)?;
        }
    }
    Ok(row)
}

/// A built-in role's model, and each of its fallbacks, in the harness the
/// member names for it, where one is named: never a model that harness may
/// not run ([`pill_proto::api::model_runs_in_on`]: another maker's model in
/// a maker's harness its source does not give it to, or one whose names
/// leave that harness out). The hub runs a job in a named harness as
/// named, so this is where it is held. Left unnamed, the hub picks a
/// harness that runs it. A model the record does not know is not checked.
fn built_in_runs(ctx: &Ctx, role: &Role) -> R<()> {
    let (routing, accounts, pill_router) = auth_of(ctx)?;
    let runs = |row: &Model, harness: &str| pill_proto::api::model_runs_in_on(row, harness, &routing, &accounts, pill_router.as_ref());
    let pairs = std::iter::once((role.model.as_ref(), role.harness.as_ref())).chain(role.fallbacks.iter().map(|f| (Some(&f.model), f.harness.as_ref())));
    for (model, harness) in pairs {
        let (Some(model), Some(harness)) = (model, harness) else { continue };
        let Some(row) = ctx.get::<Model>(model)? else { continue };
        if runs(&row, harness) {
            continue;
        }
        let mut harnesses: Vec<String> = ctx
            .list::<Harness>("1", &[])?
            .into_iter()
            .filter(|h| h.state == HarnessStatus::Added && runs(&row, &h.name))
            .map(|h| h.name)
            .collect();
        harnesses.sort();
        harnesses.dedup();
        return no(Rejected::HarnessNeeded { model: model.clone(), harnesses });
    }
    Ok(())
}

/// What `role.remove` refuses, refused with nothing written: a built-in
/// role, a project's hive or workhorse, a role with threads that are not
/// archived, one a project hands a gate to, or one holding open items (to a
/// thread by no name nor number once it does not see all of them). A
/// thread's proposal to remove a role is checked by it before the member
/// is asked (`setting::proposal_checked`), so his yes can apply it.
pub(crate) fn role_remove_checked(ctx: &Ctx, a: &OnRole) -> R<()> {
    let row: Role = ctx.need(a.role.as_str())?;
    if row.built_in.is_some() {
        return conflict("a built-in role stays; empty its model to turn the job off");
    }
    if row.project_role.is_some() {
        return conflict("a project keeps its hive and its workhorse for as long as it lasts");
    }
    // Counted across every wall for the member; to a thread only where it
    // sees each one counted, else as `setting::USES_UNTOLD`.
    let sight = super::routine::reading_sight(ctx)?;
    let of_role = [rusqlite::types::Value::Text(a.role.to_string())];
    let threads = ctx.list::<Thread>("role = ? AND state != 'archived'", &of_role)?;
    for thread in &threads {
        if !sight.sees_thread_row(ctx, thread)? {
            return conflict(super::setting::USES_UNTOLD);
        }
    }
    let handed = handed_to(ctx, &row.id)?;
    if handed.iter().any(|handed| handed.by.is_none()) {
        return conflict(super::setting::USES_UNTOLD);
    }
    let held = ctx.list::<Item>("holder_kind = 'agent' AND holder_ref = ? AND state IN ('open', 'later')", &of_role)?;
    for item in &held {
        if !sight.sees_item(ctx, item)? {
            return conflict(super::setting::USES_UNTOLD);
        }
    }
    if !threads.is_empty() {
        return conflict(format!("{} threads are in this role", threads.len()));
    }
    if let Some((gate, project)) = handed.iter().find_map(|handed| Some((&handed.gate, handed.by.as_ref()?))) {
        return conflict(format!(
            "{project} hands `{gate}` to this role; change who decides it there first"
        ));
    }
    if !held.is_empty() {
        return conflict(format!(
            "{} items are held for this role; hand them to another holder first",
            held.len()
        ));
    }
    Ok(())
}

pub(crate) fn role_remove(ctx: &mut Ctx, a: &OnRole) -> R<Output> {
    role_remove_checked(ctx, a)?;
    let scope = ctx.get::<Role>(a.role.as_str())?.map(|row| row.scope);
    if !ctx.remove(RowKind::Role, a.role.as_str())? {
        return no(Rejected::not_found(RowRef::new(
            RowKind::Role,
            a.role.as_str(),
        )));
    }
    ctx.emit(
        EventKind::RoleRemoved,
        RowRef::new(RowKind::Role, a.role.as_str()),
        json!({}),
    );
    if let Some(scope) = scope {
        forget_exempt_role(ctx, &a.role, &scope)?;
    }
    Ok(Output::Done)
}

/// A removed role taken out of the check-in policies that exempt it from
/// path overlaps (`CheckInPolicy::path_conflict_exempt_roles`): its own
/// project's, or every project's for a workspace role. Said as any change
/// of a policy is (`project.check_in_policy_set`).
fn forget_exempt_role(ctx: &mut Ctx, role: &RoleId, scope: &Scope) -> R<()> {
    let projects = match scope {
        Scope::Project { project } => ctx.get::<Project>(project.as_str())?.into_iter().collect::<Vec<_>>(),
        Scope::Workspace => ctx.list::<Project>("1", &[])?,
    };
    for mut project in projects {
        let roles = &mut project.check_in_policy.path_conflict_exempt_roles;
        if !roles.contains(role) {
            continue;
        }
        roles.retain(|kept| kept != role);
        ctx.put(&mut project)?;
        ctx.emit(
            EventKind::ProjectCheckInPolicySet,
            ctx::row_ref(&project),
            json!({ "changed": ["path_conflict_exempt_roles"], "policy": project.check_in_policy, "by": ctx.actor, "removed_role": role }),
        );
    }
    Ok(())
}

// ------------------------------------------------------------------- models

/// `model.add`: a member's, its efforts theirs, named or none
/// ([`ModelLevelsBy::Member`]).
pub(crate) fn model_add(ctx: &mut Ctx, a: &ModelAdd) -> R<Output> {
    model_add_by(ctx, a, Some(ModelLevelsBy::Member))
}

/// [`model_add`], its efforts `by` whoever names them: none, where the record
/// adds the model itself and nothing has said any yet.
pub(crate) fn model_add_by(ctx: &mut Ctx, a: &ModelAdd, by: Option<ModelLevelsBy>) -> R<Output> {
    named(&a.name, "a model's name")?;
    if ctx.exists(RowKind::Model, &a.name)? {
        return no(Rejected::Exists {
            row: RowRef::new(RowKind::Model, a.name.as_str()),
        });
    }
    harnesses_added(ctx, &a.names)?;
    super::account::accounts_exist(ctx, &a.accounts)?;
    let mut row = Model {
        name: a.name.clone(),
        names: a.names.clone(),
        efforts: a.efforts.clone(),
        efforts_by: by,
        accounts: a.accounts.clone(),
        // No account serves it yet: it is off until one does.
        state: if a.accounts.is_empty() {
            ModelState::Off
        } else {
            ModelState::Up
        },
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
        input: None,
        from_pill_router: false,
        member_off: false,
        off_since: None,
        from_harness: None,
        listed_by: Vec::new(),
        context_window: None,
        max_output_tokens: None,
        speeds: Vec::new(),
        speeds_by: None,
    };
    ctx.put(&mut row)?;
    super::account::model_accounts_set(ctx, &row, &[])?;
    ctx.emit(
        EventKind::ModelAdded,
        ctx::row_ref(&row),
        json!({ "state": row.state }),
    );
    Ok(created(&row))
}

/// A harness that has a name for a model is one the record knows; it may
/// be only available, since naming a model runs nothing.
fn harnesses_added(ctx: &Ctx, names: &ModelNames) -> R<()> {
    for name in &names.harnesses {
        super::account::harness_known(ctx, &name.harness)?;
    }
    Ok(())
}

/// A model gains a second harness: the one harness it had is first written
/// into every role on that model that names none, and into every fallback
/// on it, so no thread changes harness by surprise.
fn keep_the_harness(ctx: &mut Ctx, model: &str, harness: &str) -> R<()> {
    for mut role in ctx.list::<Role>("1", &[])? {
        let mut changed = false;
        if role.model.as_deref() == Some(model) && role.harness.is_none() {
            role.harness = Some(harness.to_owned());
            changed = true;
        }
        for fallback in &mut role.fallbacks {
            if fallback.model == model && fallback.harness.is_none() {
                fallback.harness = Some(harness.to_owned());
                changed = true;
            }
        }
        if changed {
            ctx.put(&mut role)?;
            ctx.emit(
                EventKind::RoleUpdated,
                ctx::row_ref(&role),
                json!({ "model": role.model, "at_once": role.at_once, "harness": harness, "why": "its model gained a second harness" }),
            );
        }
    }
    Ok(())
}

pub(crate) fn model_update(ctx: &mut Ctx, a: &ModelUpdate) -> R<Output> {
    let mut row: Model = ctx.need(&a.model)?;
    let served_by = row.accounts.clone();
    // Changed by a member: theirs from now on, never removed, or its
    // efforts and limits set, by the harness that listed it on a node
    // (`hub.harness_models_discovered`). Nor removed by pill-router, below.
    row.from_harness = None;
    if let Some(names) = &a.names {
        harnesses_added(ctx, names)?;
        let had = row.harnesses();
        row.names = names.clone();
        if let ([only], true) = (had.as_slice(), row.harnesses().len() > 1) {
            keep_the_harness(ctx, &a.model, only)?;
        }
    }
    if let Some(accounts) = &a.accounts {
        super::account::accounts_exist(ctx, accounts)?;
        row.accounts = accounts.clone();
        // With no account it is off, and the member's to turn on again
        // (`member_off`); with its first it is up until the hub finds
        // otherwise, and no longer held off.
        // Neither is a brief blip a report would debounce: one with no
        // account is off for good, one turned up is no longer off.
        row.member_off = accounts.is_empty();
        if accounts.is_empty() {
            row.state = ModelState::Off;
            row.off_since = None;
        } else if row.state == ModelState::Off {
            row.state = ModelState::Up;
            row.off_since = None;
        }
    }
    ctx.put(&mut row)?;
    super::account::model_accounts_changed(ctx, &row, &served_by)?;
    row = ctx.need(&a.model)?;
    // Never removed by pill-router either as it stops routing the model. Its
    // efforts and speeds stay whose they were (`efforts_by`, `speeds_by`):
    // where the member names none here, pill-router's or an account's follow
    // that source still, so a change of its names alone never leaves them
    // behind. Left off by the member (no account, `member_off`), pill-router
    // never turns it up; otherwise an off row comes back up once a harness on
    // pill-router runs it there (`derive::pill_router_raises`). Only now,
    // past its accounts: one given to pill-router's own row that says nothing
    // of its efforts leaves those pill-router put there.
    row.from_pill_router = false;
    // The efforts the member gave last, over what its accounts say of it, and
    // theirs from now on.
    if let Some(efforts) = &a.efforts {
        row.efforts = efforts.clone();
        row.efforts_by = Some(ModelLevelsBy::Member);
    }
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::ModelUpdated,
        ctx::row_ref(&row),
        json!({ "state": row.state }),
    );
    Ok(Output::Done)
}

/// What the hub found when it probed a model or looked at its accounts.
pub(crate) fn model_state(ctx: &mut Ctx, a: &ModelStateSet) -> R<Output> {
    let mut row: Model = ctx.need(&a.model)?;
    if row.state == a.state {
        return Ok(Output::Skipped {
            reason: "it is already so".into(),
        });
    }
    let from = row.state.clone();
    row.state = a.state.clone();
    // Only a model reported off straight from up may be a brief blip, which
    // its queued turns wait out in their own harness for a moment
    // (`hub::MODEL_OFF_DEBOUNCE_MS`). Any other state, or off from limited,
    // down or signed out, is none.
    row.off_since = (from == ModelState::Up && row.state == ModelState::Off).then_some(ctx.now);
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::ModelStateSet,
        ctx::row_ref(&row),
        json!({ "from": from, "to": row.state }),
    );
    Ok(Output::Done)
}

pub(crate) fn model_remove(ctx: &mut Ctx, a: &OnModel) -> R<Output> {
    let Some(mut row) = ctx.get::<Model>(&a.model)? else {
        return no(Rejected::not_found(RowRef::new(
            RowKind::Model,
            a.model.as_str(),
        )));
    };
    // No account serves a model that is gone.
    let served_by = std::mem::take(&mut row.accounts);
    super::account::model_accounts_set(ctx, &row, &served_by)?;
    ctx.remove(RowKind::Model, &a.model)?;
    ctx.emit(
        EventKind::ModelRemoved,
        RowRef::new(RowKind::Model, a.model.as_str()),
        json!({}),
    );
    Ok(Output::Done)
}

/// A model no harness or provider that is still there supports is taken
/// out of the record, and nothing is left naming it: a role's model or
/// fallback, the workspace's default, Assistant or decision model, a
/// thread waiting on it. Whatever named it falls back to its own way (a
/// role with no model runs on the default; the workspace on what the hub
/// picks). `why` says what went: the harness or the account.
pub(crate) fn prune_model(ctx: &mut Ctx, model: &str, why: &str) -> R<()> {
    let Some(mut row) = ctx.get::<Model>(model)? else { return Ok(()) };
    let served_by = std::mem::take(&mut row.accounts);
    super::account::model_accounts_set(ctx, &row, &served_by)?;
    ctx.remove(RowKind::Model, model)?;
    ctx.emit(EventKind::ModelRemoved, RowRef::new(RowKind::Model, model), json!({ "pruned": true, "why": why }));
    for mut role in ctx.list::<Role>("1", &[])? {
        let had_model = role.model.as_deref() == Some(model);
        let fallbacks = role.fallbacks.len();
        role.fallbacks.retain(|fallback| fallback.model != model);
        if !had_model && role.fallbacks.len() == fallbacks {
            continue;
        }
        if had_model {
            role.model = None;
        }
        ctx.put(&mut role)?;
        ctx.emit(EventKind::RoleUpdated, ctx::row_ref(&role), json!({ "model": role.model, "fallbacks": role.fallbacks, "pruned": model, "why": why }));
    }
    if let Some(mut workspace) = ctx.get::<Workspace>(WORKSPACE_KEY)? {
        let mut said = Vec::new();
        if workspace.default_model.as_ref().is_some_and(|m| m.model == model) {
            workspace.default_model = None;
            said.push(EventKind::WorkspaceDefaultModelSet);
        }
        if workspace.assistant_model.as_ref().is_some_and(|m| m.model == model) {
            workspace.assistant_model = None;
            said.push(EventKind::WorkspaceAssistantModelSet);
        }
        // The decision model is never one of these: it is asked through a
        // decisions provider of its own, and stays.
        if !said.is_empty() {
            ctx.put(&mut workspace)?;
            for kind in said {
                ctx.emit(kind, ctx::row_ref(&workspace), json!({ "model": null, "pruned": model, "why": why }));
            }
        }
    }
    // Dictation's cleanup on it is off until another is chosen.
    prune_dictation(ctx, Some(model), None, why)?;
    // A thread on it starts its next turn on its role's model or the
    // default, as if none had been chosen; a turn running on it now cannot
    // be served by anything left either. A tag that let a turn start
    // threads on it lets it no more.
    prune_threads(ctx, Some(model), None, why)?;
    Ok(())
}

/// Dictation's cleanup that names a gone model or harness: switched off,
/// naming neither, until the member chooses again.
pub(crate) fn prune_dictation(ctx: &mut Ctx, model: Option<&str>, harness: Option<&str>, why: &str) -> R<()> {
    let Some(mut row) = ctx.get::<Dictation>(DICTATION_KEY)? else { return Ok(()) };
    let named_model = model.is_some_and(|model| row.cleanup.model == model);
    let named_harness = harness.is_some_and(|harness| row.cleanup.harness == harness);
    if !named_model && !named_harness {
        return Ok(());
    }
    if named_model {
        row.cleanup.model.clear();
    }
    if named_harness {
        row.cleanup.harness.clear();
        row.cleanup.model.clear();
    }
    // An effort is its model's: it goes with it.
    row.cleanup.effort = None;
    row.cleanup.enabled = false;
    ctx.put(&mut row)?;
    let c = &row.cleanup;
    ctx.emit(
        EventKind::DictationCleanupSet,
        ctx::row_ref(&row),
        json!({ "enabled": c.enabled, "harness": c.harness, "model": c.model, "effort": c.effort, "prompt_default": c.prompt.is_empty(), "skip_short": c.skip_short, "short_max_words": c.short_max_words, "pruned": model.or(harness), "why": why }),
    );
    Ok(())
}

/// Every thread that names a gone model or harness, or was let start
/// threads on one (`granted_models`, or `cut_for` kept for a cut turn's
/// carry-on), names it no more, and says so.
pub(crate) fn prune_threads(ctx: &mut Ctx, model: Option<&str>, harness: Option<&str>, why: &str) -> R<()> {
    for mut thread in ctx.list::<Thread>("1", &[])? {
        let mut changed = false;
        if model.is_some_and(|model| thread.model.as_deref() == Some(model)) {
            thread.model = None;
            thread.chosen = false;
            changed = true;
        }
        if harness.is_some_and(|harness| thread.harness.as_deref() == Some(harness)) {
            thread.harness = None;
            thread.chosen = false;
            changed = true;
        }
        let names_gone = |tag: &pill_proto::TurnMention| match tag {
            pill_proto::TurnMention::Model { model: tagged, harness: on, .. } => {
                model.is_some_and(|model| tagged == model) || harness.is_some_and(|harness| on.as_deref() == Some(harness))
            }
            _ => false,
        };
        let granted = thread.granted_models.len();
        thread.granted_models.retain(|tag| !names_gone(tag));
        changed |= thread.granted_models.len() != granted;
        // And what a cut turn kept for the turn that carries it on.
        if let Some(cut) = thread.cut_for.as_mut() {
            let kept = cut.granted_models.len();
            cut.granted_models.retain(|tag| !names_gone(tag));
            changed |= cut.granted_models.len() != kept;
        }
        if !changed {
            continue;
        }
        // What it runs on now, worked out again from its role or the
        // default, as a new thread's would be.
        if thread.model.is_none() && thread.harness.is_some() {
            // Kept harness: nothing to work out.
        } else if let Some(name) = &thread.model {
            thread.harness = crate::hub::harness_for(ctx, name, thread.harness.as_ref())?;
        }
        ctx.put(&mut thread)?;
        ctx.emit(
            EventKind::ThreadModelCleared,
            ctx::row_ref(&thread),
            json!({
                "model": thread.model,
                "harness": thread.harness,
                "granted_models": thread.granted_models,
                "pruned": model.or(harness),
                "why": why,
                "running": matches!(thread.state, ThreadState::Running),
            }),
        );
    }
    Ok(())
}

/// The workspace's default and Assistant models that name a gone harness
/// to run in: they run in whichever harness runs the model now.
pub(crate) fn prune_workspace_harness(ctx: &mut Ctx, harness: &str, why: &str) -> R<()> {
    let Some(mut workspace) = ctx.get::<Workspace>(WORKSPACE_KEY)? else { return Ok(()) };
    let mut said = Vec::new();
    if let Some(default) = workspace.default_model.as_mut().filter(|m| m.harness.as_deref() == Some(harness)) {
        default.harness = None;
        said.push(EventKind::WorkspaceDefaultModelSet);
    }
    if let Some(assistant) = workspace.assistant_model.as_mut().filter(|m| m.harness.as_deref() == Some(harness)) {
        assistant.harness = None;
        said.push(EventKind::WorkspaceAssistantModelSet);
    }
    if said.is_empty() {
        return Ok(());
    }
    ctx.put(&mut workspace)?;
    for kind in said {
        let model = if kind == EventKind::WorkspaceDefaultModelSet { json!(workspace.default_model) } else { json!(workspace.assistant_model) };
        ctx.emit(kind, ctx::row_ref(&workspace), json!({ "model": model, "harness_removed": harness, "why": why }));
    }
    Ok(())
}

/// The models nothing that is still there supports: none of the accounts
/// it names is there, pill-router does not supply it
/// ([`super::account::pill_router_supports_model`]) and no harness the
/// workspace added lists it as its own (`from_harness`); or it names
/// harnesses and none of them is. A model pill-router routes is never
/// pruned for its last account going (incident `bugs/triage #36185`): it
/// stays, as pill-router keeps it, and every role, default and thread
/// naming it with it.
pub(crate) fn unsupported_models(ctx: &Ctx, candidates: &[String]) -> R<Vec<String>> {
    let (pr, on_pr, routing) = super::account::pill_router_support(ctx)?;
    let mut out = Vec::new();
    for name in candidates {
        let Some(model) = ctx.get::<Model>(name)? else { continue };
        let mut accounts = 0;
        for account in &model.accounts {
            if ctx.exists(RowKind::Account, account)? {
                accounts += 1;
            }
        }
        let harnesses = model.harnesses();
        let mut runs = harnesses.is_empty();
        for harness in &harnesses {
            if ctx.exists(RowKind::Harness, harness)? {
                runs = true;
            }
        }
        let supplied = accounts > 0 || super::account::pill_router_supports_model(&model, pr.as_ref(), &on_pr, &routing) || listed_by_harness(ctx, &model)?;
        if !supplied || !runs {
            out.push(name.clone());
        }
    }
    Ok(out)
}

/// Whether a harness the workspace added lists `model` as its own on a
/// node's machine (`from_harness`), one a member did not turn off.
fn listed_by_harness(ctx: &Ctx, model: &Model) -> R<bool> {
    if model.member_off {
        return Ok(false);
    }
    let Some(harness) = model.from_harness.as_deref() else { return Ok(false) };
    Ok(ctx.get::<Harness>(harness)?.is_some_and(|row| row.state != HarnessStatus::Available))
}

/// Stuck if silent for is at least a minute; empty, someone else's holds.
pub(crate) fn silence_ok(minutes: Option<u32>) -> R<()> {
    if minutes == Some(0) {
        return invalid(
            "stuck if silent for at least a minute; leave it out for the project's or the hub's own",
        );
    }
    Ok(())
}

// ------------------------------------------------------------------- places

/// There is one hub at most.
fn one_hub(ctx: &Ctx, kind: PlaceKind, not: Option<&PlaceId>) -> R<()> {
    if kind != PlaceKind::Hub {
        return Ok(());
    }
    let other = ctx
        .list::<Place>("1", &[])?
        .into_iter()
        .find(|place| place.kind == PlaceKind::Hub && Some(&place.id) != not);
    match other {
        Some(other) => conflict(format!("{} is the hub already", other.name)),
        None => Ok(()),
    }
}

/// A provider's region as given: trimmed, and none when empty.
fn region_of(given: Option<&str>) -> Option<String> {
    given.map(str::trim).filter(|r| !r.is_empty()).map(str::to_owned)
}

/// The node a new place on the hub's own machine runs on: a node place
/// that is here is the hub's machine, so once the hub's own node is paired
/// (not revoked, no provider's sandbox) the place names it, and its reach
/// is that machine's. Only for the first such place
/// ([`super::upkeep::hub_node`], the one the hub names its node by each
/// time it starts), and only while no other place names that node: a node
/// is one place.
fn here_node(ctx: &Ctx, a: &PlaceAdd) -> R<Option<NodeId>> {
    if a.kind != PlaceKind::Node || a.location != Where::Here || super::upkeep::hub_node(ctx)?.is_some() {
        return Ok(None);
    }
    let Some(local) = ctx.get::<Workspace>(WORKSPACE_KEY)?.and_then(|w| w.local_node) else {
        return Ok(None);
    };
    if !ctx.get::<Node>(local.as_str())?.is_some_and(|n| !n.revoked && n.sandbox.is_none()) {
        return Ok(None);
    }
    if ctx.list::<Place>("1", &[])?.iter().any(|p| p.node.as_ref() == Some(&local)) {
        return Ok(None);
    }
    Ok(Some(local))
}

pub(crate) fn place_add(ctx: &mut Ctx, a: &PlaceAdd) -> R<Output> {
    named(&a.name, "a place's name")?;
    if a.keeps_idle == Some(0) {
        return invalid(
            "a place keeps an idle thread for some time; leave `keeps_idle` out for its own way",
        );
    }
    if a.at_once == 0 {
        return invalid("a place runs at least one thing at once; switch it off instead");
    }
    one_hub(ctx, a.kind, None)?;
    if let Some(reach) = &a.reach {
        if !a.kind.takes_threads() && !reach.is_everywhere() {
            return invalid(format!("{} {}", a.name, a.kind.takes_no_threads()));
        }
        // What it names must be there, and a list names at least one.
        super::reach::check_reach(ctx, reach)?;
    }
    let node = here_node(ctx, a)?;
    let id = ctx.new_id(RowKind::Place, &a.id)?;
    let mut row = Place {
        id,
        provider: a.provider.clone(),
        name: a.name.clone(),
        kind: a.kind,
        location: a.location,
        at_once: a.at_once,
        when_full: a.when_full.clone(),
        state: PlaceState::On,
        keeps_idle: a.keeps_idle,
        updates: a.updates.unwrap_or_default(),
        skills: Vec::new(),
        mcp_servers: Vec::new(),
        node,
        region: region_of(a.region.as_deref()),
        reach: a.reach.clone().map(Reach::tidy).unwrap_or_default(),
        auto_node: false,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::PlaceAdded,
        ctx::row_ref(&row),
        json!({ "at_once": a.at_once, "kind": a.kind, "region": row.region }),
    );
    Ok(created(&row))
}

pub(crate) fn place_update(ctx: &mut Ctx, a: &PlaceUpdate) -> R<Output> {
    let mut row: Place = ctx.need(a.place.as_str())?;
    if let Some(name) = &a.name {
        named(name, "a place's name")?;
        row.name = name.clone();
    }
    if let Some(kind) = a.kind {
        one_hub(ctx, kind, Some(&row.id))?;
        // The hub takes no thread: none may run or be pinned there.
        if !kind.takes_threads() {
            let place = rusqlite::types::Value::Text(row.id.to_string());
            let running =
                ctx.count(RowKind::Thread, "place = ? AND state = 'running'", &[place])?;
            if running > 0 {
                return conflict(format!(
                    "{running} threads are running there; the hub runs no thread"
                ));
            }
            let pinned = ctx
                .list::<Thread>("state != 'archived'", &[])?
                .into_iter()
                .filter(|thread| thread.pinned_place.as_ref() == Some(&row.id))
                .count();
            if pinned > 0 {
                return conflict(format!(
                    "{pinned} threads are pinned there; the hub runs no thread"
                ));
            }
            let mut listing: Vec<String> = ctx
                .list::<Project>("1", &[])?
                .into_iter()
                .filter(|p| p.settings.task_places.iter().any(|s| s.place == row.id))
                .map(|p| p.name)
                .collect();
            if !listing.is_empty() {
                listing.sort();
                return conflict(format!(
                    "{} run threads there; take it out of their places for threads first",
                    listing.join(", ")
                ));
            }
        }
        row.kind = kind;
    }
    if let Some(at_once) = a.at_once {
        if at_once == 0 {
            return invalid("a place runs at least one thing at once; switch it off instead");
        }
        row.at_once = at_once;
    }
    if let Some(when_full) = &a.when_full {
        row.when_full = when_full.clone();
    }
    if let Some(state) = a.state {
        row.state = state;
    }
    if a.clear_keeps_idle && a.keeps_idle.is_some() {
        return invalid("`keeps_idle` is both set and emptied");
    }
    if a.keeps_idle == Some(0) {
        return invalid(
            "a place keeps an idle thread for some time; empty `keeps_idle` for its own way",
        );
    }
    if a.clear_keeps_idle {
        row.keeps_idle = None;
    }
    if let Some(keeps_idle) = a.keeps_idle {
        row.keeps_idle = Some(keeps_idle);
    }
    if let Some(updates) = a.updates {
        row.updates = updates;
    }
    if let Some(region) = &a.region {
        row.region = region_of(Some(region));
    }
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::PlaceUpdated,
        ctx::row_ref(&row),
        json!({ "at_once": row.at_once, "state": row.state, "kind": row.kind }),
    );
    Ok(Output::Done)
}

pub(crate) fn place_remove(ctx: &mut Ctx, a: &OnPlace) -> R<Output> {
    let needs = Needs::Place {
        place: a.place.clone(),
    };
    let name = ctx
        .get::<Place>(a.place.as_str())?
        .map_or_else(|| a.place.to_string(), |p| p.name);
    super::wait::not_needed(ctx, &needs, &name)?;
    super::wait::forget(ctx, &needs)?;
    let running = ctx.count(
        RowKind::Thread,
        "place = ? AND state = 'running'",
        &[rusqlite::types::Value::Text(a.place.to_string())],
    )?;
    if running > 0 {
        return conflict(format!("{running} threads are running there"));
    }
    // A place a role names, queued work waits for, a contact's assistant
    // runs at or a waiting preapproval sends work to stays until each has
    // somewhere else.
    let blocked = super::place_refs::blocked(ctx, &a.place)?;
    if !blocked.is_empty() {
        return conflict(format!(
            "{} use this place; give each somewhere else first",
            blocked.join(", ")
        ));
    }
    // Anything else that names it lets go of it: nothing names a place
    // that is gone.
    if ctx.exists(RowKind::Place, a.place.as_str())? {
        super::place_refs::release(ctx, &a.place)?;
    }
    if !ctx.remove(RowKind::Place, a.place.as_str())? {
        return no(Rejected::not_found(RowRef::new(
            RowKind::Place,
            a.place.as_str(),
        )));
    }
    ctx.emit(
        EventKind::PlaceRemoved,
        RowRef::new(RowKind::Place, a.place.as_str()),
        json!({}),
    );
    Ok(Output::Done)
}

// ------------------------------------------------------------------ sources

pub(crate) fn source_key(node: &NodeId, path: &str) -> String {
    format!("{node}:{path}")
}

/// Whether the folder `a` adds is a source already with its path written
/// another way (`~/.codex/sessions` for `/Users/ana/.codex/sessions`), read
/// as the same thing. Told by the home that node itself said: never for a
/// node that said none, whose sources are told by their path alone.
fn source_same_folder(ctx: &Ctx, a: &SourceAdd) -> R<bool> {
    let Some(home) = ctx.get::<Node>(a.node.as_str())?.and_then(|node| node.home) else { return Ok(false) };
    let sources = ctx.list::<SessionSource>("1", &[])?;
    Ok(sources.iter().any(|row| row.node == a.node && row.format == a.format && pill_proto::same_folder(&row.path, &a.path, &home)))
}

/// What a folder of past sessions is added with, checked before a thread's
/// is asked of the member and again as it is added: its path named, and the
/// harness it is read as known to the record.
pub(crate) fn source_add_checked(ctx: &Ctx, a: &SourceAdd) -> R<()> {
    named(&a.path, "the folder's path")?;
    if let SourceFormat::Harness { harness } = &a.format {
        // A tool read for its usage alone (Hermes) is no harness of the
        // record: never run, and only a source.
        if !pill_proto::wire::USAGE_ONLY_SOURCES.iter().any(|(name, _)| name == harness) {
            super::account::harness_known(ctx, harness)?;
        }
    }
    Ok(())
}

/// A folder of past sessions on a node, read in place. It starts out
/// indexing; the hub says how reading it goes. One there already is
/// refused, however its path is written ([`source_same_folder`]), and by
/// the path it was asked with, whoever asks: the one it is kept under may
/// write out the machine's home, or be a sealed project's. What is kept
/// under two spellings from before stays, each under its own.
pub(crate) fn source_add(ctx: &mut Ctx, a: &SourceAdd) -> R<Output> {
    source_add_checked(ctx, a)?;
    if let Some(project) = &a.project {
        ctx.need::<Project>(project.as_str())?;
    }
    let key = source_key(&a.node, &a.path);
    if ctx.exists(RowKind::SessionSource, &key)? || source_same_folder(ctx, a)? {
        return no(Rejected::Exists {
            row: RowRef::new(RowKind::SessionSource, key),
        });
    }
    let mut row = SessionSource {
        node: a.node.clone(),
        path: a.path.clone(),
        name: a.name.clone(),
        format: a.format.clone(),
        project: a.project.clone(),
        sessions: 0,
        indexed: 0,
        ingested: 0,
        unreadable: 0,
        unreadable_folders: 0,
        state: SourceState::Indexing,
        last_read: None,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::SourceAdded,
        ctx::row_ref(&row),
        json!({ "format": a.format }),
    );
    Ok(created(&row))
}

pub(crate) fn source_read(ctx: &mut Ctx, a: &SourceRead) -> R<Output> {
    let key = source_key(&a.node, &a.path);
    let mut row: SessionSource = ctx.need(&key)?;
    if a.indexed > a.sessions {
        return invalid("a source cannot have more sessions indexed than it holds");
    }
    if matches!(&a.state, SourceState::Failed { reason } if reason.trim().is_empty()) {
        return invalid("a failed source says why");
    }
    row.sessions = a.sessions;
    row.indexed = a.indexed;
    if let Some(ingested) = a.ingested {
        row.ingested = ingested;
    }
    if let Some(unreadable) = a.unreadable {
        row.unreadable = unreadable;
    }
    if let Some(folders) = a.unreadable_folders {
        row.unreadable_folders = folders;
    }
    row.state = a.state.clone();
    row.last_read = Some(ctx.now);
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::SourceRead,
        ctx::row_ref(&row),
        json!({ "sessions": a.sessions, "indexed": a.indexed, "ingested": row.ingested, "unreadable": row.unreadable, "unreadable_folders": row.unreadable_folders, "state": a.state }),
    );
    Ok(Output::Done)
}

/// A folder read again: its node walks it as it is now (every file read
/// again, `full`). How that goes comes back as every read does.
pub(crate) fn source_rescan(ctx: &mut Ctx, a: &SourceRescan) -> R<Output> {
    let key = source_key(&a.node, &a.path);
    let row: SessionSource = ctx.need(&key)?;
    ctx.emit(EventKind::SourceRescanned, ctx::row_ref(&row), json!({ "full": a.full }));
    Ok(Output::Done)
}

/// The sessions stay where they are; only the record forgets the folder.
pub(crate) fn source_remove(ctx: &mut Ctx, a: &SourceRemove) -> R<Output> {
    let key = source_key(&a.node, &a.path);
    if !ctx.remove(RowKind::SessionSource, &key)? {
        return no(Rejected::not_found(RowRef::new(
            RowKind::SessionSource,
            key,
        )));
    }
    ctx.emit(
        EventKind::SourceRemoved,
        RowRef::new(RowKind::SessionSource, key),
        json!({}),
    );
    Ok(Output::Done)
}

// ------------------------------------------------------ channels, contacts

pub(crate) fn channel_settings(settings: &ChannelSettings) -> R<()> {
    // A channel's own `assistant_name` (an older client's) is ignored: the
    // assistant has the workspace's one name.
    if settings.fresh_after == Some(0) {
        return invalid("leave `fresh_after` out for a conversation that never starts fresh");
    }
    Ok(())
}

/// Who a channel answers and where their messages go. There is one rule
/// for each channel and whom it matches; setting it again replaces it,
/// however the number, address or name is written this time
/// (`same_handle_text`, `same_rule_name`), as it is found by any of them:
/// one switched off is switched on again by any spelling of it.
pub(crate) fn channel_rule_set(ctx: &mut Ctx, a: &ChannelRuleSet) -> R<Output> {
    ctx.need::<Channel>(&a.channel)?;
    named(&a.matches, "whom the rule matches")?;
    if let Some(project) = &a.project {
        ctx.need::<Project>(project.as_str())?;
    }
    if let Some(place) = &a.place {
        ctx.need::<Place>(place.as_str())?;
    }
    for rule in ctx.list::<ChannelRule>("1", &[])? {
        if rule.channel == a.channel && rule.matches != a.matches && (same_handle_text(&rule.matches, &a.matches) || same_rule_name(&rule.matches, &a.matches)) {
            ctx.remove(RowKind::ChannelRule, &AnyRow::ChannelRule(rule).key())?;
        }
    }
    let mut row = ChannelRule {
        channel: a.channel.clone(),
        matches: a.matches.clone(),
        project: a.project.clone(),
        place: a.place.clone(),
        on: a.on,
        reply: a.reply.clone(),
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::ChannelRuleSet,
        ctx::row_ref(&row),
        json!({ "project": a.project, "on": a.on }),
    );
    Ok(Output::Done)
}

/// Each address is on a channel the record has, and the projects and the
/// place named exist.
fn contact_parts(
    ctx: &Ctx,
    addresses: &[Address],
    place: Option<&PlaceId>,
    projects: &[ProjectId],
) -> R<()> {
    for address in addresses {
        super::channel::contact_address(ctx, address)?;
    }
    if let Some(place) = place {
        ctx.need::<Place>(place.as_str())?;
    }
    for project in projects {
        ctx.need::<Project>(project.as_str())?;
    }
    Ok(())
}

pub(crate) fn contact_add(ctx: &mut Ctx, a: &ContactAdd) -> R<Output> {
    named(&a.name, "a contact's name")?;
    contact_parts(ctx, &a.addresses, a.place.as_ref(), &a.projects)?;
    for address in &a.addresses {
        super::assistant::refuse_taken(ctx, address, None)?;
    }
    let id = ctx.new_id(RowKind::Contact, &a.id)?;
    let mut row = Contact {
        id,
        name: a.name.clone(),
        addresses: a.addresses.clone(),
        place: a.place.clone(),
        projects: a.projects.clone(),
        channels: Vec::new(),
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
        access: None,
        members: Vec::new(),
        cards_public_links: None,
    };
    ctx.put(&mut row)?;
    super::assistant::address_book_changed(ctx, &row, None, &row.addresses, "contact.add")?;
    ctx.emit(
        EventKind::ContactAdded,
        ctx::row_ref(&row),
        json!({ "addresses": row.addresses.len() }),
    );
    Ok(created(&row))
}

pub(crate) fn contact_update(ctx: &mut Ctx, a: &ContactUpdate) -> R<Output> {
    let mut row: Contact = ctx.need(a.contact.as_str())?;
    let before = row.clone();
    if let Some(name) = &a.name {
        named(name, "a contact's name")?;
        row.name = name.clone();
    }
    if let Some(addresses) = &a.addresses {
        row.addresses = addresses.clone();
    }
    if let Some(place) = &a.place {
        row.place = Some(place.clone());
    }
    if let Some(projects) = &a.projects {
        row.projects = projects.clone();
    }
    // Their own permission to publish public cards (PC-4): on is the
    // default, so it is kept only when turned off.
    if let Some(on) = a.cards_public_links {
        row.cards_public_links = (!on).then_some(false);
    }
    // Only what this change gives them is checked: one kept from before is
    // theirs already, whatever kind the Assistant kept it as on its line.
    let added: Vec<Address> = row.addresses.iter().filter(|at| !before.addresses.contains(at)).cloned().collect();
    contact_parts(ctx, &added, row.place.as_ref(), &row.projects)?;
    for address in &added {
        super::assistant::refuse_taken(ctx, address, Some(&row.id))?;
    }
    ctx.put(&mut row)?;
    // Their conversations are told their new name, and titled by it where
    // they still were by the old one.
    if row.name != before.name {
        super::assistant::retag_threads(ctx, &row)?;
    }
    let audited = super::assistant::address_book_changed(ctx, &row, Some(&before), &added, "contact.update")?;
    ctx.emit(EventKind::ContactUpdated, ctx::row_ref(&row), json!({}));
    // The entry it is undone by, as `assistant.contact.update` answers.
    Ok(audited.map_or(Output::Done, |audit_id| Output::Audited { audit_id, row: None }))
}

pub(crate) fn contact_remove(ctx: &mut Ctx, a: &OnContact) -> R<Output> {
    if !ctx.remove(RowKind::Contact, a.contact.as_str())? {
        return no(Rejected::not_found(RowRef::new(
            RowKind::Contact,
            a.contact.as_str(),
        )));
    }
    // The helpers their conversations started stop with them: queues
    // cleared, turns interrupted, and no wait, wake-on-blocked or deadline
    // left on those conversations, as `set_tier` and `audit_undo` do. So
    // does any turn of theirs not known to run isolated.
    super::assistant::stop_exposed_contact(ctx, &a.contact)?;
    // Their wiki goes with them: nothing of it is counted, searched or
    // recalled after.
    let pages = super::wiki::forget_contact_wiki(ctx, &a.contact)?;
    ctx.emit(
        EventKind::ContactRemoved,
        RowRef::new(RowKind::Contact, a.contact.as_str()),
        if pages > 0 { json!({ "wiki_pages": pages }) } else { json!({}) },
    );
    // Their routines stay, still theirs (never the owner's), but stop
    // running: a run of one would act nowhere (`routine::may_act`), and
    // turning it on again is the member's to do.
    let why = "its contact was removed";
    for mut routine in ctx.list::<Routine>("1", &[])? {
        let theirs = routine.assistant.as_ref().and_then(|owner| owner.contact.as_ref()) == Some(&a.contact);
        if theirs && matches!(routine.state, RoutineState::On | RoutineState::Test) {
            routine.next_at = None;
            routine.pending = None;
            super::cascade::routine_off(ctx, &mut routine, why)?;
        }
    }
    Ok(Output::Done)
}

// ------------------------------------------------------------------- recall

/// Memory answered a question; the hub writes it down. Who asked is the
/// member or a thread.
pub(crate) fn recalled(ctx: &mut Ctx, a: &Recalled) -> R<Output> {
    named(&a.question, "the question")?;
    match &a.by {
        Actor::Member { member } => {
            ctx.need::<Member>(member.as_str())?;
        }
        Actor::Thread { thread } => {
            ctx.need::<Thread>(thread.as_str())?;
            if !super::memory::thread_remembers(ctx, thread)? {
                return invalid(
                    "memory is off for the thread's project: its threads have no memory",
                );
            }
        }
        _ => return invalid("a question of Memory is asked by the member or by a thread"),
    }
    // A project whose memory is off is not found by a question from anywhere.
    for from in &a.from {
        if let RecalledFrom::Thread { thread, .. } = from {
            if !super::memory::thread_remembers(ctx, thread)? {
                return invalid(format!(
                    "memory is off for the project of {thread}: its sessions are not found"
                ));
            }
        }
    }
    // Every source the answer came from is attributed, and an answer that
    // leans on a message-assistant session says whose: a label it does not
    // carry is put before it, so no contact's memory reaches another
    // unattributed.
    let mut attributions: Vec<Attribution> = Vec::new();
    for from in &a.from {
        let source = match from {
            RecalledFrom::Thread { thread, .. } => {
                let row: Thread = ctx.need(thread.as_str())?;
                super::assistant::attribution(ctx.conn, &a.by, &row)?
            }
            RecalledFrom::Session { .. } => Attribution::project(SessionContext::Direct, None),
            RecalledFrom::Page { .. } | RecalledFrom::Rule { .. } => Attribution::project(SessionContext::Direct, None),
        };
        attributions.push(source);
    }
    // A contact's assistant asked: only its own contact's sessions. Any
    // other thread but the owner's assistant: none of theirs.
    if let Actor::Thread { .. } = &a.by {
        let held = super::assistant::held_filter(ctx.conn, &a.by, &RecallFilter::default())?;
        if !held.is_empty() {
            for (from, source) in a.from.iter().zip(&attributions) {
                // A thread drawn on, held as Memory holds it whose it is
                // (`assistant::passes`, as `recall_passes` reads it, S2
                // Review 1 M4): untagged threads of the owner's too.
                let passes = match from {
                    RecalledFrom::Thread { thread, .. } => match ctx.get::<Thread>(thread.as_str())? {
                        Some(row) => super::assistant::passes(&held, ctx.conn, &row)?,
                        None => false,
                    },
                    _ => held.passes(source.context, None),
                };
                if !passes {
                    return not_allowed(format!("that answer draws on a conversation this thread may not read: {}", source.label));
                }
            }
        }
    }
    let mut answer = a.answer.clone();
    let missing: Vec<&str> = attributions
        .iter()
        .filter(|s| s.context == SessionContext::MessageAssistant && !answer.contains(&s.label))
        .map(|s| s.label.as_str())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    if !missing.is_empty() {
        answer = format!("Sources: {}\n{answer}", missing.join(" "));
    }
    let id = ctx.new_id(RowKind::Recall, &a.id)?;
    let mut row = Recall {
        id,
        question: a.question.clone(),
        by: a.by.clone(),
        at: ctx.now,
        answer,
        from: a.from.clone(),
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
        attributions,
    };
    ctx.put(&mut row)?;
    ctx.emit(
        EventKind::Recalled,
        ctx::row_ref(&row),
        json!({ "by": a.by, "from": a.from.len() }),
    );
    // The one this pushes out of the newest the devices hold is written
    // again, so a device catching up is told it is gone.
    let out = format!(
        "id = (SELECT id FROM r_recall WHERE gone = 0 ORDER BY at DESC, id DESC LIMIT 1 OFFSET {})",
        crate::feed::RECALLS_HELD
    );
    for mut older in ctx.list::<Recall>(&out, &[])? {
        ctx.put(&mut older)?;
    }
    Ok(created(&row))
}
