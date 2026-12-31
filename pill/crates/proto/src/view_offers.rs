//! View offers (Foundations F4-A): the wire of the host-only `view_offer.*`
//! reads, by which the member's app asks whether a reviewed stock View has
//! been earned for a scope at one of two moments, shows at most one card,
//! and answers it.
//!
//! - **Host-only.** `view_offer.*` are the member's app's reads
//!   ([`crate::reads::VIEW_OFFER_READS`], inside
//!   [`crate::reads::APP_ONLY_READS`]): never a tool, never in a thread's
//!   list, refused to any caller but a member and refused by name to a
//!   View's generic bridge.
//! - **Private.** What a member answered is kept in the hub's private
//!   `view_offers.db`, never in the record, never synced across members:
//!   only coarse signal classes and bucketed counts reach it (its evidence
//!   fingerprint), never a message, a filename or a provider's record.
//! - **Two moments.** [`ViewOfferMoment::CreationOrIdeation`] evaluates a
//!   submitted project description or a committed framing turn;
//!   [`ViewOfferMoment::LaterPause`] re-evaluates on a later trigger
//!   ([`ViewOfferTrigger`]). Neither ever creates a View: a card is a
//!   non-executable reference to a reviewed catalog entry
//!   ([`ViewOfferCard`]).
//! - **Updates.** The same app is told which built-in Views have a newer
//!   version ([`StockViewUpdate`]), takes one, with a member's edits carried
//!   over or not ([`StockViewUpdateCheck`]), and puts one back as shipped.
//! - **Earned, once.** One card at most per member and scope, and at most
//!   one unsolicited impression per scope every
//!   [`VIEW_OFFER_IMPRESSION_WINDOW_MS`] (a lease shared with every other
//!   proactive suggestion). `Not now` waits [`VIEW_OFFER_NOT_NOW_COOLDOWN_MS`]
//!   and then still wants materially new evidence; `Dismiss` is for good,
//!   until a deliberate reset.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::{ProjectId, SidebarPageId, ThreadId};

/// One day, in milliseconds.
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// At most one unsolicited impression per member and scope in this window:
/// seven days, shared across setup, discussion, `integration_suggest` and
/// proactive suggestions.
pub const VIEW_OFFER_IMPRESSION_WINDOW_MS: i64 = 7 * DAY_MS;
/// How long `Not now` quiets a family: thirty days, and then only fresh,
/// materially different evidence brings it back.
pub const VIEW_OFFER_NOT_NOW_COOLDOWN_MS: i64 = 30 * DAY_MS;
/// The window distinct episodes of one need are counted in: thirty days.
pub const VIEW_OFFER_EPISODE_WINDOW_MS: i64 = 30 * DAY_MS;
/// Distinct actionable records that count as volume, unless a catalog
/// entry says otherwise.
pub const VIEW_OFFER_VOLUME_THRESHOLD_DEFAULT: u32 = 25;
/// The least score that earns a card.
pub const VIEW_OFFER_QUALIFY_SCORE: u32 = 6;
/// The least independent facts that earn a card.
pub const VIEW_OFFER_QUALIFY_FACTS: u32 = 2;
/// The least lead the top candidate holds over the runner-up: a tie or a
/// narrower lead stays quiet.
pub const VIEW_OFFER_MARGIN: u32 = 2;

/// The weight of each signal class, each counted at most once.
pub const VIEW_OFFER_WEIGHT_INTENT: u32 = 4;
pub const VIEW_OFFER_WEIGHT_OUTCOME: u32 = 3;
pub const VIEW_OFFER_WEIGHT_CONTRACT: u32 = 3;
pub const VIEW_OFFER_WEIGHT_MARKER: u32 = 2;
pub const VIEW_OFFER_WEIGHT_RECURRING: u32 = 2;
pub const VIEW_OFFER_WEIGHT_VOLUME: u32 = 2;
pub const VIEW_OFFER_WEIGHT_EXTENSIONS: u32 = 1;

/// The most bytes of one text field of an evaluation's signals.
pub const VIEW_OFFER_TEXT_MOST: usize = 4096;
/// The most entries of one list field of an evaluation's signals.
pub const VIEW_OFFER_LIST_MOST: usize = 64;

/// The moment an offer is evaluated at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ViewOfferMoment {
    /// A submitted project description or a committed framing turn.
    CreationOrIdeation,
    /// A later natural pause, on one of [`ViewOfferTrigger`].
    LaterPause,
}

/// What reopens the question at a later pause.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ViewOfferTrigger {
    /// A second distinct episode of the same need (never a retry).
    SecondEpisode,
    /// Actionable records crossed the entry's volume threshold.
    VolumeCrossed,
    /// An integration became usable here.
    IntegrationUsable,
    /// An authorized repository or folder marker changed.
    MarkerChanged,
    /// A substantive sub-workflow change.
    SubWorkflowChanged,
}

/// Where Pill's own answer already suffices: a View would add nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ViewOfferNativeSufficiency {
    OneOffLookup,
    StaticDoc,
    AdequateInlineResult,
}

/// The sidebar an offer is for: one project's, or Home's. Exactly one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ViewOfferScope {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    #[serde(default)]
    pub home: bool,
}

impl ViewOfferScope {
    /// The scope's key, as `sidebar_page_scope` names a sidebar; none
    /// where the scope is unresolved (neither, or both).
    pub fn key(&self) -> Option<String> {
        match (&self.project, self.home) {
            (Some(project), false) => Some(crate::sidebar_page::sidebar_page_scope(Some(project))),
            (None, true) => Some(crate::sidebar_page::sidebar_page_scope(None)),
            _ => None,
        }
    }
}

/// The coarse evidence an evaluation weighs: signal classes and counts,
/// never a raw record. Texts are read for intent terms and exclusions on
/// the hub and never kept; only their classes reach the fingerprint.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ViewOfferSignals {
    /// Moment 1: the description was submitted or the framing turn
    /// committed (never a draft, an unsent message or a canceled setup).
    #[serde(default)]
    pub committed: bool,
    /// The user's concrete intent, in their words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intent: Option<String>,
    /// The title and statement of the scope's active Outcome.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    /// Contracts (`<domain>.<resource>@<major>`) a connection the member
    /// may use here provides, as local authorized metadata says.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub usable_contracts: Vec<String>,
    /// Authorized repository or folder markers (`cargo`, `package_json`,
    /// `ledger_csv`, ...).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<String>,
    /// Distinct episodes of the need in the last thirty days (retries not
    /// counted).
    #[serde(default)]
    pub episodes_30d: u32,
    /// An explicit future cadence or a continuing watch was said.
    #[serde(default)]
    pub explicit_cadence: bool,
    /// Distinct actionable records (never raw lines).
    #[serde(default)]
    pub actionable_records: u32,
    /// File extensions clustered in the scope (`csv`, `ofx`, ...).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extensions: Vec<String>,
    /// Where Pill's own answer already suffices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_sufficiency: Option<ViewOfferNativeSufficiency>,
}

impl ViewOfferSignals {
    /// Refused where a field is over its cap.
    pub fn check(&self) -> Result<(), String> {
        for (name, text) in [("intent", &self.intent), ("outcome", &self.outcome)] {
            if text.as_ref().is_some_and(|t| t.len() > VIEW_OFFER_TEXT_MOST) {
                return Err(format!("`{name}` holds at most {VIEW_OFFER_TEXT_MOST} bytes"));
            }
        }
        for (name, list) in [("usable_contracts", &self.usable_contracts), ("markers", &self.markers), ("extensions", &self.extensions)] {
            if list.len() > VIEW_OFFER_LIST_MOST {
                return Err(format!("`{name}` holds at most {VIEW_OFFER_LIST_MOST} entries"));
            }
            if list.iter().any(|entry| entry.len() > 128) {
                return Err(format!("an entry of `{name}` holds at most 128 bytes"));
            }
        }
        Ok(())
    }
}

/// `view_offer.evaluate`: one moment's evidence for the calling member and
/// scope.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ViewOfferEvaluateArgs {
    pub scope: ViewOfferScope,
    pub moment: ViewOfferMoment,
    /// Moment 2's reason to look again; required then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<ViewOfferTrigger>,
    /// The thread the moment happened in, when one did: an archived one
    /// earns nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    #[serde(default)]
    pub signals: ViewOfferSignals,
}

/// A card the host may show: a non-executable reference to one reviewed
/// catalog entry and its stock template, never a View row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ViewOfferCard {
    pub offer_id: String,
    pub template_id: String,
    pub template_version: String,
    pub workflow_family: String,
    pub candidate_family: String,
    pub title: String,
    pub icon: String,
    /// The one reason it was earned, in plain words.
    pub reason: String,
    /// What the sample shows, in a few words.
    pub sample_summary: String,
    /// The card's compare-and-set revision: answer with it.
    pub cas_rev: u64,
}

/// What an evaluation, or a look at the current card, answers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ViewOfferAnswer {
    pub offer: Option<ViewOfferCard>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suppressed_reason: Option<String>,
}

/// `view_offer.current`: the card shown now for the calling member and
/// scope, checked again first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ViewOfferCurrentArgs {
    pub scope: ViewOfferScope,
}

/// How a member answers a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ViewOfferAction {
    /// Look at the sample: never pins, connects, binds or creates a View.
    Preview,
    /// Quiet for thirty days, then only on materially new evidence.
    NotNow,
    /// Quiet for good (the whole workflow, with `whole_workflow`), until a
    /// deliberate reset.
    Dismiss,
    /// The member's deliberate reset of a family's (or workflow's) state.
    Reset,
}

/// `view_offer.respond`: one answer, compare-and-set on the card's
/// revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ViewOfferRespondArgs {
    pub scope: ViewOfferScope,
    pub workflow_family: String,
    pub candidate_family: String,
    /// The card answered: required but for `reset`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offer_id: Option<String>,
    pub action: ViewOfferAction,
    /// The revision the device last read.
    pub expected_rev: u64,
    /// `dismiss`: the whole workflow family, every candidate in it.
    /// `reset`: the workflow family's whole-workflow dismissal too.
    #[serde(default)]
    pub whole_workflow: bool,
}

/// `view_offer.preview_bundle`: a stock template's read-only sample. The
/// answer's `kit` is the one its `html` is made with, which may be newer than
/// the hub offers; a hub from before it was said leaves it out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ViewOfferPreviewArgs {
    pub template_id: String,
}

/// `view_offer.updates`: every built-in View the hub ships a newer version
/// of; on a hub that offers it (`stock_view_edits`), the edited ones too. One
/// made with a newer kit than the hub offers is not listed. It takes nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ViewOfferUpdatesArgs {}

/// The kit an update says when the hub that sent it says none: one from
/// before kit 3 could be an update.
fn least_kit() -> u32 {
    crate::sidebar_page::SIDEBAR_PAGE_KIT_LEAST
}

/// A built-in View whose template the hub ships at a newer version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StockViewUpdate {
    pub page: SidebarPageId,
    /// The View's live version the update was read at: what
    /// `view_offer.update` compares.
    pub version: u32,
    /// The template's version it was made of.
    pub from: String,
    /// The template's version the hub ships.
    pub to: String,
    /// The kit `to` is made with, never newer than the hub offers. An app
    /// that draws only an older one takes no such update.
    #[serde(default = "least_kit")]
    pub kit: u32,
    /// It was edited since: taken only with `keep_edits`, or set aside by a
    /// reset. Left out for one with nothing to lose, as it shipped or
    /// brought back to an earlier stock version.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub edited: bool,
}

/// `view_offer.update`: bring one built-in View to the version the hub
/// ships, compare-and-set on its live version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ViewOfferUpdateArgs {
    pub page: SidebarPageId,
    pub expected_version: u32,
    /// Of an edited View: carry its edits over. Published only where none
    /// clashes with the new version and the result passes what every publish
    /// does; else nothing is, and the answer's `check` says what is left.
    /// Published, the answer's `checked` says how it was
    /// ([`StockViewChecked`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_edits: bool,
}

/// `view_offer.update_check`: what `view_offer.update` with `keep_edits`
/// would find. Nothing is published.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ViewOfferUpdateCheckArgs {
    pub page: SidebarPageId,
    pub expected_version: u32,
}

/// `view_offer.reset`: put one built-in View back as shipped, at the newest
/// version the hub ships (else the one it was made of), compare-and-set on
/// its live version. Its settings go too, kept with the version it replaces:
/// a revert to that brings back both.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ViewOfferResetArgs {
    pub page: SidebarPageId,
    pub expected_version: u32,
}

/// Whether an edited View's edits go onto a newer stock version by
/// themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StockViewMerge {
    /// They do, and the result passes what is told of a page without running
    /// it. It is run as it is published, where the hub has a sandbox to run
    /// it in: the answer to that says which ([`StockViewChecked`]).
    Clean,
    /// Both changed the same parts ([`StockViewUpdateCheck::clashes`]).
    Conflict,
    /// They fit, and the result is no View a publish takes
    /// ([`StockViewUpdateCheck::why`]).
    Refused,
    /// Not known: the version it was made of is not kept here.
    Unknown,
}

/// How a page was checked before it was published: `checked` in the answer to
/// a `view_offer.update` that kept a View's edits, a page nobody has seen yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StockViewChecked {
    /// Run in a sandboxed browser, at a phone's width and a computer's: it
    /// threw nothing and said it was ready.
    Ran,
    /// Never run, as nothing here could: only what its text tells was checked.
    Static,
}

/// What a change is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StockViewPart {
    /// Lines of its page.
    Page,
    /// One of its Data Contract slots.
    Slot,
    /// An action of its own: a stock View has none, so it never clashes.
    Action,
}

/// One change a member (or an agent for him) made to a stock View.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StockViewEdit {
    pub part: StockViewPart,
    /// The slot, the action, or the marked section of the page
    /// (`/*logic:begin*/`) it is in, when it is in one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Its first line in the View's page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    /// As it shipped; empty for what was added.
    pub was: String,
    /// As it is; empty for what was taken out.
    pub now: String,
}

/// One part both a member and the newer stock version changed, otherwise.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StockViewClash {
    pub part: StockViewPart,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Its first line in the View's page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    pub base: String,
    pub yours: String,
    pub theirs: String,
}

/// The most bytes the clashes and edits of one [`StockViewUpdateCheck`] take in
/// all, as JSON: what an agent is given to carry the edits by hand, never
/// whole pages.
pub const STOCK_VIEW_CHECK_MOST: usize = 24 * 1024;
/// The most bytes of one text of it.
pub const STOCK_VIEW_TEXT_MOST: usize = 2 * 1024;

/// How an edited View stands to the update it is offered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StockViewUpdateCheck {
    #[serde(flatten)]
    pub update: StockViewUpdate,
    /// How many parts were changed since `from`, all counted.
    pub yours: u32,
    pub merge: StockViewMerge,
    /// Why, where it is refused or not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clashes: Vec<StockViewClash>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edits: Vec<StockViewEdit>,
    /// Some clash or edit is left out, or cut short.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
}

/// The closed refusals of `view_offer.respond`, `view_offer.update` and
/// `view_offer.reset`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ViewOfferErrorCode {
    /// Another device answered first: read again.
    Conflict,
    /// No such card or family here.
    NotFound,
    /// Not answerable this way now.
    Invalid,
    /// The edits do not go onto the newer version by themselves: nothing was
    /// published, and `check` says why.
    NeedsAgent,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scope_is_one_project_or_home() {
        let project: ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
        assert_eq!(ViewOfferScope { project: Some(project.clone()), home: false }.key().as_deref(), Some("prj_01JD0000000000000000000001"));
        assert_eq!(ViewOfferScope { project: None, home: true }.key().as_deref(), Some("home"));
        assert_eq!(ViewOfferScope { project: Some(project), home: true }.key(), None);
        assert_eq!(ViewOfferScope::default().key(), None);
    }

    #[test]
    fn the_windows_and_gates_are_the_spec_s() {
        assert_eq!(VIEW_OFFER_IMPRESSION_WINDOW_MS, 7 * 24 * 60 * 60 * 1000);
        assert_eq!(VIEW_OFFER_NOT_NOW_COOLDOWN_MS, 30 * 24 * 60 * 60 * 1000);
        assert_eq!((VIEW_OFFER_QUALIFY_SCORE, VIEW_OFFER_QUALIFY_FACTS, VIEW_OFFER_MARGIN, VIEW_OFFER_VOLUME_THRESHOLD_DEFAULT), (6, 2, 2, 25));
        assert_eq!(
            [VIEW_OFFER_WEIGHT_INTENT, VIEW_OFFER_WEIGHT_OUTCOME, VIEW_OFFER_WEIGHT_CONTRACT, VIEW_OFFER_WEIGHT_MARKER, VIEW_OFFER_WEIGHT_RECURRING, VIEW_OFFER_WEIGHT_VOLUME, VIEW_OFFER_WEIGHT_EXTENSIONS],
            [4, 3, 3, 2, 2, 2, 1]
        );
    }

    #[test]
    fn signals_are_capped() {
        let mut signals = ViewOfferSignals { intent: Some("x".repeat(VIEW_OFFER_TEXT_MOST)), ..Default::default() };
        assert!(signals.check().is_ok());
        signals.intent = Some("x".repeat(VIEW_OFFER_TEXT_MOST + 1));
        assert!(signals.check().is_err());
        let signals = ViewOfferSignals { markers: vec!["m".into(); VIEW_OFFER_LIST_MOST + 1], ..Default::default() };
        assert!(signals.check().is_err());
        let args: ViewOfferEvaluateArgs = serde_json::from_value(serde_json::json!({ "scope": { "home": true }, "moment": "later_pause", "trigger": "volume_crossed" })).unwrap();
        assert_eq!((args.moment, args.trigger, args.signals), (ViewOfferMoment::LaterPause, Some(ViewOfferTrigger::VolumeCrossed), ViewOfferSignals::default()));
    }
}
