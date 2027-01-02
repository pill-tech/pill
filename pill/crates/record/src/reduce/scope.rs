//! Which of several integrations of one kind a thread uses (BRIEF-E9
//! section 7). Who may use a connection or a Git account is its reach
//! (`reach.rs`): work out of reach never uses it, and a wait on it from
//! outside, or a project's repository through it, is refused when it is
//! set. The hub offers its tools only to threads it reaches
//! (`pill_proto::offered`). Of several of one kind still level for a
//! thread, all are offered until the member says which it uses
//! (`thread.integration_choose`), and the thread keeps it
//! (`thread.integration_choices`). The hub no longer asks him by itself;
//! `hub.integration_ask` stays for a hub that does.

use pill_proto::command::*;
use pill_proto::*;
use serde_json::json;

use crate::ctx::{self, conflict, invalid, Ctx, R};
use crate::hub;

// ------------------------------------------------- which one, of a kind

/// An integration this thread may use: its reach covers the thread, as
/// itself and as its root.
fn covers_thread(ctx: &Ctx, integration: &Integration, thread: &Thread) -> R<String> {
    super::reach::used_by(ctx, &ReachTarget::from(integration), thread)
}

/// The part of the record's ask that says which.
pub(crate) const WHICH: &str = "which";

/// Which integration a thread uses is the member's to say: the record's
/// ask about it reaches him, not the Hive above the thread.
pub(crate) fn asks_member(ctx: &Ctx, part: &NewPart) -> bool {
    matches!(ctx.actor, Actor::Hub)
        && part.id.as_deref() == Some(WHICH)
        && matches!(part.spec, PartSpec::Choice { .. })
}

/// Withdraws a choice's ask while it is open.
fn withdraw_open(ctx: &mut Ctx, ask: Option<&AskId>, note: &str) -> R<()> {
    if let Some(ask) = ask {
        if let Some(mut open) = ctx.get::<Ask>(ask.as_str())? {
            if open.state == AskState::Open {
                hub::withdraw_ask(ctx, &mut open, note, None)?;
            }
        }
    }
    Ok(())
}

/// Several of one kind, level for a thread: the member is asked once, on
/// the thread, which it uses. Asked about these already, or answered,
/// nothing more; a new one among them asks again, and an earlier ask
/// still open is withdrawn.
pub(crate) fn integration_ask(ctx: &mut Ctx, a: &IntegrationAsk) -> R<Output> {
    let row: Thread = ctx.need(a.thread.as_str())?;
    if row.state == ThreadState::Archived {
        return conflict("the thread is archived");
    }
    let kind = a.kind.trim();
    if kind.is_empty() {
        return invalid("say the kind the integrations are of");
    }
    let mut among = a.among.clone();
    among.sort();
    among.dedup();
    if among.len() < 2 {
        return invalid("there is nothing to choose among fewer than two");
    }
    let mut options = Vec::with_capacity(among.len());
    for integration in &among {
        let name = covers_thread(ctx, integration, &row)?;
        // What each is, on its option: how it works and when to use it.
        let blocks = match integration {
            Integration::Connection { connection } => match ctx.get::<Connection>(connection.as_str())? {
                Some(row) => super::native_ask_blocks::integration_option(
                    row.kind.as_deref().unwrap_or(kind),
                    &super::native_ask_blocks::backend_words(&row.backend),
                    row.use_when.as_deref().unwrap_or(""),
                    row.summary.as_deref().unwrap_or(""),
                ),
                None => Vec::new(),
            },
            Integration::GitAccount { git_account } => match ctx.get::<GitAccount>(git_account.as_str())? {
                Some(row) => super::native_ask_blocks::integration_option(kind, &format!("{} as {}", row.host, row.login), "", ""),
                None => Vec::new(),
            },
        };
        options.push(ChoiceOption {
            id: integration.id().to_owned(),
            label: name.clone(),
            consequence: format!(
                "The thread uses {name}; the others of the kind are not offered to it."
            ),
            blocks,
        });
    }
    // What each says fitted to what one ask holds in all.
    super::native_ask_blocks::fit_options(&mut options);
    if let Some(before) = row.integration_choices.iter().find(|c| c.kind == kind) {
        if before.among == among {
            return Ok(Output::Skipped {
                reason: "the member was asked about these already".into(),
            });
        }
        withdraw_open(ctx, before.ask.as_ref(), "another of the kind came")?;
    }
    let raise = AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(row.id.clone()),
        to: None,
        title: format!("Which {kind} does {} use?", super::assistant::title_for(ctx.conn, &Actor::Hub, &row)?),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![NewPart {
            id: Some(WHICH.into()),
            spec: PartSpec::Choice {
                question: format!(
                    "Several of the kind {kind} could serve this thread. Which does it use?"
                ),
                options,
                several: false,
            },
            required: true,
            recommended: None,
            on: None,
            blocks: Vec::new(),
            when: None,
        }],
        together: false,
        brief: Default::default(),
        blocks: Vec::new(),
    };
    let ask = match super::ask::raise_checked(ctx, &raise)? {
        Output::Raised { ask } => Some(ask.id),
        _ => None,
    };
    let choice = IntegrationChoice {
        kind: kind.to_owned(),
        among,
        ask,
        chosen: None,
    };
    let mut row: Thread = ctx.need(a.thread.as_str())?;
    match row.integration_choices.iter().position(|c| c.kind == kind) {
        Some(at) => row.integration_choices[at] = choice,
        None => row.integration_choices.push(choice),
    }
    ctx.put(&mut row)?;
    Ok(Output::Done)
}

/// Sets the thread's choice of a kind, and says so.
fn chosen(ctx: &mut Ctx, row: &mut Thread, at: usize, integration: &Integration) -> R<()> {
    row.integration_choices[at].chosen = Some(integration.clone());
    let kind = row.integration_choices[at].kind.clone();
    ctx.put(row)?;
    ctx.emit(
        EventKind::ThreadIntegrationChosen,
        ctx::row_ref(row),
        json!({ "kind": kind, "integration": integration }),
    );
    Ok(())
}

/// The integrations of a kind level for a thread as the record has them
/// now, sorted: those of the kind it is offered (`pill_proto::offered`),
/// as the hub works them out for its tools. Fewer than two is no choice.
fn level_now(ctx: &Ctx, row: &Thread, kind: &str) -> R<Vec<Integration>> {
    let mut offers: Vec<Offer> = ctx
        .list::<Connection>("1", &[])?
        .into_iter()
        .map(|c| Offer {
            kind: c.integration_kind(),
            integration: Integration::Connection { connection: c.id },
            reach: c.reach,
        })
        .collect();
    offers.extend(ctx.list::<GitAccount>("1", &[])?.into_iter().map(|g| Offer {
        kind: g.integration_kind(),
        integration: Integration::GitAccount { git_account: g.id },
        reach: g.reach,
    }));
    let picked = pill_proto::offered(&offers, &super::reach::reaching(ctx, row)?);
    let mut among: Vec<Integration> = offers
        .into_iter()
        .filter(|offer| offer.kind == kind && picked.contains(&offer.integration))
        .map(|offer| offer.integration)
        .collect();
    among.sort();
    among.dedup();
    Ok(among)
}

/// The member says which integration of a kind the thread uses. Nobody
/// need have asked: of the ones level for it now, he may say so himself,
/// and an earlier choice among others of the kind gives way to it. Of
/// those he was asked about, an ask still open is withdrawn.
pub(crate) fn integration_choose(ctx: &mut Ctx, a: &IntegrationChoose) -> R<Output> {
    let row: Thread = ctx.need(a.thread.as_str())?;
    // Kinds are kept trimmed and in lower case (`Offer.kind`).
    let kind = a.kind.trim().to_lowercase();
    let kind = kind.as_str();
    let level = level_now(ctx, &row, kind)?;
    let before = row.integration_choices.iter().find(|c| c.kind == kind);
    if level.len() >= 2
        && level.contains(&a.integration)
        && before.is_none_or(|c| c.among != level)
    {
        covers_thread(ctx, &a.integration, &row)?;
        withdraw_open(ctx, before.and_then(|c| c.ask.as_ref()), "the member chose")?;
        let mut row: Thread = ctx.need(a.thread.as_str())?;
        let choice = IntegrationChoice {
            kind: kind.to_owned(),
            among: level,
            ask: None,
            chosen: None,
        };
        let at = match row.integration_choices.iter().position(|c| c.kind == kind) {
            Some(at) => {
                row.integration_choices[at] = choice;
                at
            }
            None => {
                row.integration_choices.push(choice);
                row.integration_choices.len() - 1
            }
        };
        chosen(ctx, &mut row, at, &a.integration)?;
        return Ok(Output::Done);
    }
    let Some(choice) = before else {
        return invalid(format!(
            "this thread has nothing of the kind {kind} to choose among"
        ));
    };
    if !choice.among.contains(&a.integration) {
        return invalid(format!(
            "{} is not among those of the kind {kind}",
            a.integration.id()
        ));
    }
    covers_thread(ctx, &a.integration, &row)?;
    if choice.chosen.as_ref() == Some(&a.integration) {
        return Ok(Output::Skipped {
            reason: "it uses that one already".into(),
        });
    }
    withdraw_open(ctx, choice.ask.as_ref(), "the member chose")?;
    let mut row: Thread = ctx.need(a.thread.as_str())?;
    let Some(at) = row.integration_choices.iter().position(|c| c.kind == kind) else {
        return invalid("the choice went");
    };
    chosen(ctx, &mut row, at, &a.integration)?;
    Ok(Output::Done)
}

/// The member's answer to the record's ask about which: the thread uses
/// the one he chose.
pub(crate) fn choice_answered(ctx: &mut Ctx, ask: &Ask, part: &str, value: &AnswerValue) -> R<()> {
    let (Some(thread), WHICH, AnswerValue::Chosen { options }) = (&ask.thread, part, value) else {
        return Ok(());
    };
    let Some(mut row) = ctx.get::<Thread>(thread.as_str())? else {
        return Ok(());
    };
    let Some(at) = row
        .integration_choices
        .iter()
        .position(|c| c.ask.as_ref() == Some(&ask.id))
    else {
        return Ok(());
    };
    let picked = options.first().and_then(|id| {
        row.integration_choices[at]
            .among
            .iter()
            .find(|i| i.id() == id)
            .cloned()
    });
    match picked {
        Some(integration) => chosen(ctx, &mut row, at, &integration),
        None => Ok(()),
    }
}

/// An integration goes (`connection.remove`, `git_account.remove`): no
/// thread's choice may still name it. A choice of it is dropped and the
/// thread told (`thread.reach_moved`): the others of the kind are offered
/// to it again until the member chooses again. A choice of another of the
/// kind stands and only forgets this one was among them. One not yet made
/// that was among it is dropped, and its ask, still open, withdrawn. Every
/// thread is seen, archived or not, so none keeps a choice of a row that
/// is gone.
pub(crate) fn integration_gone(ctx: &mut Ctx, gone: &Integration, name: &str) -> R<()> {
    let why = format!("{name} was removed");
    let names_it = |c: &IntegrationChoice| c.chosen.as_ref() == Some(gone) || c.among.contains(gone);
    for mut row in ctx.list::<Thread>("1", &[])? {
        if !row.integration_choices.iter().any(names_it) {
            continue;
        }
        let mut unbound = Vec::new();
        let mut asks = Vec::new();
        row.integration_choices.retain_mut(|choice| {
            let dropped = match &choice.chosen {
                Some(chosen) => chosen == gone,
                None => choice.among.contains(gone),
            };
            if dropped {
                if choice.chosen.is_some() {
                    unbound.push(choice.kind.clone());
                }
                asks.extend(choice.ask.clone());
                return false;
            }
            choice.among.retain(|one| one != gone);
            true
        });
        for ask in &asks {
            withdraw_open(ctx, Some(ask), &why)?;
        }
        ctx.put(&mut row)?;
        if !unbound.is_empty() {
            ctx.emit(
                EventKind::ThreadReachMoved,
                ctx::row_ref(&row),
                json!({
                    "why": why,
                    "account": false,
                    "place": false,
                    "integrations": unbound,
                }),
            );
        }
    }
    Ok(())
}

/// A wait on what a resource gives, from work of this project (none:
/// outside projects): refused unless its reach covers it.
pub(crate) fn needs_in_scope(ctx: &Ctx, needs: &Needs, project: Option<&ProjectId>) -> R<()> {
    match super::reach::target_of(needs) {
        Some(target) => super::reach::used_in(ctx, &target, project),
        None => Ok(()),
    }
}

/// An integration used by work of this project: refused unless its reach
/// covers it.
pub(crate) fn used_in(ctx: &Ctx, integration: &Integration, project: Option<&ProjectId>) -> R<()> {
    super::reach::used_in(ctx, &ReachTarget::from(integration), project)
}
