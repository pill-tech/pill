//! Outward drafts approved in Inbox (NI-P3): what an integration sends is
//! read from the hub's own record of the part as the member approved it
//! (edited or not), never from what the asking thread holds, with the
//! outward action the record stamped on the yes, which the integration
//! then updates with the provider's ids.

use pill_proto::*;

use crate::way_in::WayIn;

/// An outward draft the member said yes to, as the record keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct ApprovedOutwardDraft {
    pub ask: AskId,
    pub part: String,
    pub project: Option<ProjectId>,
    pub thread: Option<ThreadId>,
    pub channel: OutwardDraftChannel,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
    pub body: String,
    pub from_label: Option<String>,
    pub integration_id: Option<String>,
    pub profile: Option<String>,
    pub profile_id: Option<IntegrationProfileId>,
    pub attachments: Vec<OutwardAttachment>,
    pub event_meta: Vec<PreflightFact>,
    pub outward_action_id: OutwardActionId,
    /// The member changed it in Inbox before his yes.
    pub edited_by_member: bool,
    /// When the member said yes: a Deliverable it carries changed after
    /// this is not what was approved, and is never sent
    /// (`integrations::outward_email_cal`).
    pub approved_at: Millis,
}

/// Why no approved draft is given ([`approved_from_record`]).
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum DraftRefused {
    /// The record could not be read, and what that left unchecked: the draft
    /// may be approved all the same, so the call is to be tried again, never
    /// the member asked again. It speaks of this call alone: an earlier one
    /// may have sent the draft.
    #[error("the hub could not check {0}, so this call sent nothing and used no approval: retry this same call in a moment")]
    Unread(String),
    /// It is not one to send, and why.
    #[error("{0}")]
    Refused(String),
}

impl From<String> for DraftRefused {
    fn from(why: String) -> DraftRefused {
        DraftRefused::Refused(why)
    }
}

impl From<DraftRefused> for String {
    fn from(why: DraftRefused) -> String {
        why.to_string()
    }
}

/// The approved draft of `ask`'s `part`: refused unless it is an outward
/// draft the member said yes to himself (not in words, not lapsed, never a
/// Hive's yes nor the owner's assistant's for him, which the record refuses
/// now but may have kept from before), on an ask not withdrawn, whose yes
/// recorded its outward action.
pub fn approved_outward_draft(ask: &Ask, part: &str) -> Result<ApprovedOutwardDraft, String> {
    if ask.state == AskState::Withdrawn {
        return Err("the ask was withdrawn".into());
    }
    let slot = ask.part(part).ok_or_else(|| format!("{} has no part `{part}`", ask.id))?;
    let PartSpec::OutwardDraft { to, subject, body, channel, cc, from_label, integration_id, profile, profile_id, attachments, event_meta, outward_action_id, .. } = &slot.spec else {
        return Err(format!("part `{part}` is not an outward draft"));
    };
    let given = slot.answer.as_ref().ok_or("the draft is not answered")?;
    if !matches!(given.value, AnswerValue::Yes) || given.lapsed.is_some() {
        return Err("the draft was not approved".into());
    }
    if pill_record::ask_answer_members_own(given).is_none() {
        return Err("the draft was not approved by the member: only a yes the member gives in Inbox sends it, never one given for them. Ask again".into());
    }
    if given.used.is_some() {
        return Err("the draft was used already: its yes is good once".into());
    }
    let outward_action_id = outward_action_id.clone().ok_or("the draft's yes recorded no outward action")?;
    Ok(ApprovedOutwardDraft {
        ask: ask.id.clone(),
        part: slot.id.clone(),
        project: ask.project.clone(),
        thread: ask.thread.clone(),
        channel: *channel,
        to: to.clone(),
        cc: cc.clone(),
        subject: subject.clone(),
        body: body.clone(),
        from_label: from_label.clone(),
        integration_id: integration_id.clone(),
        profile: profile.clone(),
        profile_id: profile_id.clone(),
        attachments: attachments.clone(),
        event_meta: event_meta.clone(),
        outward_action_id,
        edited_by_member: slot.edited_by_member,
        approved_at: given.at,
    })
}

/// [`approved_outward_draft`] of the ask the hub's record keeps now, its
/// outward action still open: one settled went already, or never will, though
/// its yes reads unused. The thread that asked sends it itself on a hub that
/// sends none (`integrations::outward_email_cal`), and nothing marks the yes
/// used there; the member may settle one by hand on any. A record that could
/// not be read is [`DraftRefused::Unread`], never a draft not approved.
pub async fn approved_from_record(way: &WayIn, ask: &AskId, part: &str) -> Result<ApprovedOutwardDraft, DraftRefused> {
    let id = ask.clone();
    let row = way.record.read(move |store| store.find::<Ask>(id.as_str())).await.map_err(|err| {
        eprintln!("pill-hub: whether the draft of ask {ask} is approved could not be read: {err}");
        DraftRefused::Unread("the member's approval of this draft".to_owned())
    })?;
    let row = row.ok_or_else(|| DraftRefused::Refused(format!("no ask {ask}")))?;
    let used = row.part(part).is_some_and(|slot| slot.answer.as_ref().is_some_and(|given| given.used.is_some()));
    let action = row.part(part).and_then(|slot| match &slot.spec {
        PartSpec::OutwardDraft { outward_action_id, .. } => outward_action_id.clone(),
        _ => None,
    });
    let said = approved_outward_draft(&row, part);
    let Some(action) = action.filter(|_| used || said.is_ok()) else { return said.map_err(DraftRefused::Refused) };
    let action = way.record.read(move |store| store.find::<OutwardAction>(action.as_str())).await.map_err(|err| {
        eprintln!("pill-hub: the outward action of ask {ask}'s draft could not be read: {err}");
        DraftRefused::Unread("whether this draft was sent already".to_owned())
    })?;
    let went = action.map(|action| (action.status, action.summary));
    let said = match said {
        Ok(approved) => match went {
            None | Some((OutwardActionStatus::Open, _)) => Ok(approved),
            Some((OutwardActionStatus::Resolved, _)) => Err("the draft's outward action is settled already, as done: it is never sent again. Ask again to send another".into()),
            Some((OutwardActionStatus::Cancelled, summary)) => Err(format!("the draft's outward action is settled already, as canceled ({summary}): it is never sent. Ask again to send it")),
        },
        // One used already says how it went, so it is not asked again blind.
        Err(why) => Err(match went {
            Some((OutwardActionStatus::Resolved, _)) => format!("{why} (it was sent)"),
            Some((OutwardActionStatus::Cancelled, summary)) => format!("{why} ({summary})"),
            Some((OutwardActionStatus::Open, _)) => format!("{why} (it is being sent)"),
            None => why,
        }),
    };
    said.map_err(DraftRefused::Refused)
}
