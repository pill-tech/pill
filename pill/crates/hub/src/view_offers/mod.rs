//! View offers (Foundations F4-A): whether a reviewed stock View has been
//! earned for a member's scope, at one of two moments, shown as at most one
//! card and answered privately.
//!
//! - **Host-only.** `view_offer.*` are the member's app's reads
//!   (`pill_proto::reads::VIEW_OFFER_READS`, inside `APP_ONLY_READS`):
//!   never a tool, never in a thread's list, refused to any caller but a
//!   member (a thread, a contact's or the assistant's conversation, a
//!   routine, a View's bridge), and refused by name to a View's generic
//!   bridge (`sidebar_page_bridge::BLOCKED_READS`).
//! - **Private.** Each member's answers live in the hub's private
//!   `view_offers.db` ([`store`]), keyed by member: never the record's,
//!   never synced, never another member's, never in a frame or a URL. Only
//!   a fingerprint of coarse signal classes and bucketed counts is kept
//!   ([`arbiter::fingerprint`]).
//! - **Deterministic.** The arbiter ([`arbiter`]) scores the reviewed
//!   catalog ([`catalog`]) and earns at most one candidate for one reason,
//!   or stays quiet; every veto beats any score.
//! - **Non-executable.** A card is a reference to a catalog entry and its
//!   stock template; previewing it reads the stock bundle and its sample,
//!   read-only. No offer pins, connects, binds a slot or makes a View.
//! - **Updates.** A built-in View whose template the hub now ships newer, in
//!   a kit it offers, is said by `view_offer.updates` and brought to it by
//!   `view_offer.update`, when the member asks. Where the hub offers it
//!   (`stock_view_edits`) an edited one is said too, looked at first with
//!   `view_offer.update_check`, and brought to it with its edits
//!   (`keep_edits`) where none clashes and the result passes what every
//!   publish does; and `view_offer.reset` puts any back as shipped. The ways
//!   here that publish: each compare-and-set on the View's live version, and
//!   none ever sets an edit aside unasked.
//! - **One lease.** At most one card per member and scope, and at most one
//!   unsolicited impression per scope every seven days, shared with every
//!   other proactive path ([`ViewOffers::try_claim_proactive_lease`]).
//! - **Checked again.** The card shown is checked again whenever it is read
//!   (`view_offer.current`): the member, the scope, a pending
//!   `outcome_propose`, work already there, the template still shipped in a
//!   kit the hub offers and the family not quieted; a stale card is let go.

pub mod arbiter;
pub mod catalog;
pub mod store;

use std::sync::{Arc, Mutex};

use pill_proto::view_offers::{
    ViewOfferAnswer, ViewOfferCard, ViewOfferCurrentArgs, ViewOfferErrorCode, ViewOfferEvaluateArgs, ViewOfferPreviewArgs, ViewOfferRespondArgs, ViewOfferScope, ViewOfferSignals, ViewOfferUpdateArgs,
    StockViewMerge, StockViewUpdate, StockViewUpdateCheck, ViewOfferResetArgs, ViewOfferUpdateCheckArgs, ViewOfferUpdatesArgs,
};
use pill_proto::{Actor, Ask, AskState, ChangeOf, Member, MemberId, PartSpec, Project, ProjectState, Rejected, SidebarPage, Thread, ThreadState};
use serde_json::{json, Value};

use crate::record::Record;
use crate::registry::ReadWith;
use crate::stock_views::StockViewSpec;
use arbiter::{Live, Moment, PresentView, Verdict};
use catalog::WorkflowFit;
use store::{Admit, FamilyKey, OfferRow, Responded, Store};

/// The hub's side of View offers.
pub struct ViewOffers {
    store: Store,
    /// The catalog read in place of the built-in one (tests alone).
    catalog_override: Mutex<Option<Arc<Vec<WorkflowFit>>>>,
    /// The stock registry read in place of the release's (tests alone).
    registry_override: Mutex<Option<&'static [StockViewSpec]>>,
}

impl ViewOffers {
    pub fn open(dir: &std::path::Path) -> ViewOffers {
        ViewOffers { store: Store::at(dir), catalog_override: Mutex::default(), registry_override: Mutex::default() }
    }

    /// Reads `catalog` in place of the built-in one: Rust's alone (tests),
    /// never reachable from the wire. Refused where it is malformed.
    #[doc(hidden)]
    pub fn register_catalog(&self, catalog: Vec<WorkflowFit>) -> Result<(), String> {
        catalog::validate(&catalog)?;
        *self.catalog_override.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::new(catalog));
        Ok(())
    }

    /// Reads `registry` in place of the release's stock Views: Rust's
    /// alone (tests), never reachable from the wire.
    #[doc(hidden)]
    pub fn register_stock_registry(&self, registry: &'static [StockViewSpec]) {
        *self.registry_override.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(registry);
    }

    fn catalog(&self) -> Arc<Vec<WorkflowFit>> {
        if let Some(catalog) = self.catalog_override.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
            return catalog;
        }
        static BUILT_IN: std::sync::OnceLock<Arc<Vec<WorkflowFit>>> = std::sync::OnceLock::new();
        BUILT_IN.get_or_init(|| Arc::new(catalog::built_in().to_vec())).clone()
    }

    fn registry(&self) -> &'static [StockViewSpec] {
        self.registry_override.lock().unwrap_or_else(std::sync::PoisonError::into_inner).unwrap_or(crate::stock_views::STOCK_VIEWS)
    }

    /// Takes a member's scope's unsolicited-impression lease for `source`
    /// (`integration_suggest`, `setup`, `discussion`, `proactive`) when it
    /// is open: no card shown there and no impression in the last seven
    /// days. The same lease `view_offer.evaluate` takes.
    pub fn try_claim_proactive_lease(&self, member: &MemberId, scope_key: &str, source: &str, now: i64) -> Result<bool, String> {
        self.store.try_claim_proactive_lease(member.as_str(), scope_key, source, now)
    }

    /// Records an unsolicited impression another path made in a member's
    /// scope.
    pub fn record_proactive_impression(&self, member: &MemberId, scope_key: &str, source: &str, now: i64) -> Result<(), String> {
        self.store.record_proactive_impression(member.as_str(), scope_key, source, now)
    }

    /// Whether a member's scope's lease is open now (nothing taken).
    pub fn proactive_lease_open(&self, member: &MemberId, scope_key: &str, now: i64) -> Result<bool, String> {
        Ok(self.store.lease(member.as_str(), scope_key)?.open_at(now))
    }
}

/// What the record says of a member's scope now.
struct Scope {
    key: String,
    home: bool,
    live: Live,
}

fn shaped(name: &str) -> impl Fn(serde_json::Error) -> String + '_ {
    move |err| format!("the arguments of `{name}`: {err}")
}

/// A member's scope as the record has it now: refused where the member is
/// gone or the project is not there; `None` where the scope is unresolved.
async fn scope_now(record: &Record, member: &MemberId, scope: &ViewOfferScope, thread: Option<&pill_proto::ThreadId>) -> Result<Option<Scope>, String> {
    let Some(key) = scope.key() else { return Ok(None) };
    let (who, project, thread) = (member.clone(), scope.project.clone(), thread.cloned());
    let found = record
        .read(move |store| {
            let Some(row) = store.find::<Member>(who.as_str())? else { return Ok(Err("you are not a member here")) };
            if row.revoked {
                return Ok(Err("you are not a member here"));
            }
            let mut live = Live::default();
            if let Some(project) = &project {
                let Some(row) = store.find::<Project>(project.as_str())? else { return Ok(Err("there is no such project")) };
                live.archived = row.state == ProjectState::Archived;
            }
            if let Some(thread) = &thread {
                let Some(row) = store.find::<Thread>(thread.as_str())? else { return Ok(Err("there is no such thread")) };
                if row.project != project {
                    return Ok(Err("that thread is not in this scope"));
                }
                live.archived |= row.state == ThreadState::Archived;
            }
            // An outcome Hive proposed, waiting on its answer here, goes first.
            live.pending_outcome_propose = store
                .all::<Ask>()?
                .iter()
                .any(|ask| ask.state == AskState::Open && ask.project == project && ask.parts.iter().any(|part| matches!(&part.spec, PartSpec::Change { of: Some(ChangeOf::Outcome { .. }), .. })));
            // Every View on the sidebar, pinned, drafted or archived: work
            // already there, or once there and put away.
            live.views = store
                .all::<SidebarPage>()?
                .into_iter()
                .filter(|page| page.project == project && !page.is_pin())
                .map(|page| PresentView { template_id: page.origin.map(|o| o.template_id), contracts: page.contracts.into_iter().map(|c| c.contract).collect() })
                .collect();
            Ok(Ok(live))
        })
        .await
        .map_err(|err| err.to_string())?;
    let live = found.map_err(str::to_owned)?;
    Ok(Some(Scope { key, home: scope.home, live }))
}

/// Whether the registry ships a template for a sidebar, in a kit the hub
/// offers (`kit`, [`crate::sidebar_pages::SidebarPages::kit`]): one made with
/// a newer kit could not be published here, so it is never offered.
fn ships(registry: &[StockViewSpec], template: &str, home: bool, kit: u32) -> bool {
    crate::stock_views::find(registry, template).is_some_and(|spec| crate::stock_views::scope_refusal(spec, home).is_none() && crate::stock_views::kit_refusal(spec, kit).is_none())
}

fn quiet(reason: &str) -> Value {
    json!(ViewOfferAnswer { offer: None, suppressed_reason: Some(reason.to_owned()) })
}

fn new_offer_id() -> Result<String, String> {
    let mut id = [0u8; 16];
    getrandom::fill(&mut id).map_err(|err| format!("no offer: {err}"))?;
    Ok(format!("vof_{}", id.iter().map(|b| format!("{b:02x}")).collect::<String>()))
}

/// Why the card shown now is stale, if it is.
fn stale(offers: &ViewOffers, kit: u32, scope: &Scope, row: &OfferRow, rows: &[OfferRow], now: i64) -> Option<&'static str> {
    let card = row.active.as_ref()?;
    if scope.live.archived {
        return Some("archived");
    }
    if scope.live.pending_outcome_propose {
        return Some("outcome_propose_pending");
    }
    if !ships(offers.registry(), &card.template_id, scope.home, kit) {
        return Some("template_gone");
    }
    let catalog = offers.catalog();
    let Some(fit) = catalog.iter().find(|f| f.workflow_family == card.workflow_family && f.candidate_family == card.candidate_family && f.templates.contains(&card.template_id)) else {
        return Some("catalog_gone");
    };
    if !fit.scope.fits(scope.home) {
        return Some("scope_changed");
    }
    let there = scope.live.views.iter().any(|v| v.template_id.as_ref().is_some_and(|t| fit.templates.contains(t)) || v.contracts.iter().any(|c| fit.contracts.contains(c)));
    if there {
        return Some("already_there");
    }
    store::quieted(rows, &card.workflow_family, &card.candidate_family, "", now)
}

/// One of `pill_proto::reads::VIEW_OFFER_READS`, for the member's app.
pub async fn read(record: &Record, with: &ReadWith<'_>, actor: &Actor, name: &str, args: Value) -> Result<Value, String> {
    let Actor::Member { member } = actor else {
        return Err(format!("`{name}` is the member's app's alone"));
    };
    let way = with.way.ok_or("a View offer is weighed on the hub")?;
    let offers = way.view_offers.clone();
    let kit = way.sidebar_pages.kit();
    let args = if args.is_null() { json!({}) } else { args };
    let now = with.now;
    match name {
        "view_offer.evaluate" => {
            let asked: ViewOfferEvaluateArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            asked.signals.check()?;
            let Some(scope) = scope_now(record, member, &asked.scope, asked.thread.as_ref()).await? else { return Ok(quiet("unresolved_scope")) };
            evaluate(&offers, kit, member, &scope, &asked, now)
        }
        "view_offer.current" => {
            let asked: ViewOfferCurrentArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            let Some(scope) = scope_now(record, member, &asked.scope, None).await? else { return Ok(quiet("unresolved_scope")) };
            let Some(row) = offers.store.current(member.as_str(), &scope.key)? else { return Ok(json!(ViewOfferAnswer::default())) };
            let rows = offers.store.rows(member.as_str(), &scope.key)?;
            if let Some(why) = stale(&offers, kit, &scope, &row, &rows, now) {
                let key = FamilyKey { member: member.to_string(), scope_key: scope.key.clone(), workflow_family: row.workflow_family.clone(), candidate_family: row.candidate_family.clone() };
                offers.store.cancel_active(&key, row.cas_rev, now)?;
                return Ok(quiet(why));
            }
            Ok(json!(ViewOfferAnswer { offer: row.active, suppressed_reason: None }))
        }
        "view_offer.respond" => {
            let asked: ViewOfferRespondArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            let Some(scope) = scope_now(record, member, &asked.scope, None).await? else { return Err("name one project's sidebar, or Home's".into()) };
            let key = FamilyKey { member: member.to_string(), scope_key: scope.key.clone(), workflow_family: asked.workflow_family.clone(), candidate_family: asked.candidate_family.clone() };
            let answered = offers.store.respond(&key, asked.action, asked.offer_id.as_deref(), asked.expected_rev, asked.whole_workflow, now)?;
            Ok(match answered {
                Responded::Done { state, cas_rev, card } => json!({ "ok": true, "action": asked.action, "state": state.as_str(), "cas_rev": cas_rev, "offer": card }),
                Responded::Conflict { cas_rev } => json!({ "ok": false, "code": ViewOfferErrorCode::Conflict, "cas_rev": cas_rev, "message": "another device answered first: read the card again" }),
                Responded::NotFound => json!({ "ok": false, "code": ViewOfferErrorCode::NotFound, "message": "no such card here" }),
                Responded::Invalid(why) => json!({ "ok": false, "code": ViewOfferErrorCode::Invalid, "message": why }),
            })
        }
        "view_offer.preview_bundle" => {
            let asked: ViewOfferPreviewArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            // A stock template's own bundle and sample, read-only: never a
            // View made, pinned or bound, and no offer's state touched (a
            // browse of All views resets nothing).
            let spec = crate::stock_views::find(offers.registry(), &asked.template_id).ok_or_else(|| format!("no stock View `{}` ships with this hub", asked.template_id))?;
            Ok(json!({
                "template_id": spec.template_id,
                "template_version": spec.template_version,
                "kit": spec.kit,
                "title": spec.title,
                "icon": spec.icon,
                "layout": spec.layout,
                "html": spec.html,
                "sample_json": spec.sample_json,
            }))
        }
        "view_offer.updates" => {
            let _: ViewOfferUpdatesArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            let (registry, edits) = (offers.registry(), way.sidebar_pages.updates_edited());
            let updates: Vec<_> = views_of(record, member).await?.iter().filter_map(|page| crate::stock_views::update_of(page, registry, kit, edits)).collect();
            Ok(json!({ "updates": updates }))
        }
        "view_offer.update" => {
            let asked: ViewOfferUpdateArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            if asked.keep_edits && !way.sidebar_pages.updates_edited() {
                return Err(crate::sidebar_pages::STOCK_VIEW_EDITS_NOT_OFFERED.into());
            }
            let page = match live(record, member, &asked.page, asked.expected_version).await? {
                Ok(page) => page,
                Err(refused) => return Ok(refused),
            };
            let Some((update, spec)) = update_for(&offers, &way.sidebar_pages, &page) else {
                return Ok(refused(ViewOfferErrorCode::Invalid, "this View has no update to take"));
            };
            let to = update.to.clone();
            let publish = if !update.edited {
                spec.upgrade(page.id.clone())
            } else if !asked.keep_edits {
                return Ok(refused(ViewOfferErrorCode::Invalid, "this View was edited: keep its edits (`keep_edits`), or reset it"));
            } else {
                let (check, carried) = checked(&way.sidebar_pages, &page, spec, update).await?;
                let Some((html, slots)) = carried else { return Ok(needs_agent(check)) };
                if html == spec.html && slots == spec.contracts() && page.actions.is_empty() {
                    // The newer version has every edit already: nothing of
                    // the member's own is left in it.
                    spec.upgrade(page.id.clone())
                } else {
                    let publish = pill_proto::SidebarPageUpsert { expected_version: Some(page.version), ..spec.carry(page.id.clone(), html, slots) };
                    return Ok(match way.publish_stock_view(publish).await {
                        // Nobody has seen this page yet: said, where it was
                        // not run either.
                        Ok((_, checked)) => json!({ "ok": true, "to": to, "checked": checked }),
                        // It did not run, or a rule the check does not hold it
                        // to refused it.
                        Err(Rejected::Invalid { reason }) => needs_agent(StockViewUpdateCheck { merge: StockViewMerge::Refused, why: Some(reason), ..check }),
                        Err(why) => refusal(why)?,
                    });
                }
            };
            // The record compares the version again as it publishes: an edit
            // made since the read above is kept, never set aside.
            let publish = pill_proto::SidebarPageUpsert { expected_version: Some(page.version), ..publish };
            match way.publish_stock_view(publish).await {
                Ok(_) => Ok(json!({ "ok": true, "to": to })),
                Err(why) => refusal(why),
            }
        }
        "view_offer.update_check" => {
            let asked: ViewOfferUpdateCheckArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            if !way.sidebar_pages.updates_edited() {
                return Err(crate::sidebar_pages::STOCK_VIEW_EDITS_NOT_OFFERED.into());
            }
            let page = match live(record, member, &asked.page, asked.expected_version).await? {
                Ok(page) => page,
                Err(refused) => return Ok(refused),
            };
            let Some((update, spec)) = update_for(&offers, &way.sidebar_pages, &page) else {
                return Ok(refused(ViewOfferErrorCode::Invalid, "this View has no update to take"));
            };
            let (check, _) = checked(&way.sidebar_pages, &page, spec, update).await?;
            Ok(json!({ "ok": true, "check": check }))
        }
        "view_offer.reset" => {
            let asked: ViewOfferResetArgs = crate::tool_args::from_args(args).map_err(shaped(name))?;
            if !way.sidebar_pages.updates_edited() {
                return Err(crate::sidebar_pages::STOCK_VIEW_EDITS_NOT_OFFERED.into());
            }
            let page = match live(record, member, &asked.page, asked.expected_version).await? {
                Ok(page) => page,
                Err(refused) => return Ok(refused),
            };
            let (reset, to) = match crate::stock_views::reset_of(&page, offers.registry(), kit) {
                Ok(reset) => reset,
                Err(why) => return Ok(refused(ViewOfferErrorCode::Invalid, &why)),
            };
            let publish = pill_proto::SidebarPageUpsert { expected_version: Some(page.version), ..reset };
            match way.publish_stock_view(publish).await {
                Ok(_) => Ok(json!({ "ok": true, "to": to })),
                Err(why) => refusal(why),
            }
        }
        _ => Err(format!("`{name}` is no View offer read")),
    }
}

/// An answer that nothing was done, and why.
fn refused(code: ViewOfferErrorCode, message: &str) -> Value {
    json!({ "ok": false, "code": code, "message": message })
}

/// What the member is told of a publish the hub or the record refused.
fn refusal(why: Rejected) -> Result<Value, String> {
    Ok(match why {
        Rejected::Conflict { .. } => refused(ViewOfferErrorCode::Conflict, MOVED_ON),
        // Deleted, or moved to a sidebar its template is not for, since it
        // was read.
        Rejected::NotFound { .. } => refused(ViewOfferErrorCode::NotFound, NOT_HERE),
        Rejected::Invalid { reason } => refused(ViewOfferErrorCode::Invalid, &reason),
        why => return Err(why.to_string()),
    })
}

const MOVED_ON: &str = "the View changed since: read it again";
const NOT_HERE: &str = "no such View here";

/// The answer to an update whose edits did not go onto it by themselves:
/// nothing was published, and what an agent needs to carry them.
fn needs_agent(check: StockViewUpdateCheck) -> Value {
    let mut said = refused(ViewOfferErrorCode::NeedsAgent, "its edits do not go onto the new version by themselves");
    said["check"] = json!(check);
    said
}

/// A View the member sees, live at the version it was read at, or the answer
/// that it is not.
async fn live(record: &Record, member: &MemberId, page: &pill_proto::SidebarPageId, version: u32) -> Result<Result<SidebarPage, Value>, String> {
    let Some(found) = views_of(record, member).await?.into_iter().find(|found| found.id == *page) else {
        return Ok(Err(refused(ViewOfferErrorCode::NotFound, NOT_HERE)));
    };
    if found.version != version {
        return Ok(Err(refused(ViewOfferErrorCode::Conflict, MOVED_ON)));
    }
    Ok(Ok(found))
}

/// The update a View has, and the stock View it is to.
fn update_for(offers: &ViewOffers, pages: &crate::sidebar_pages::SidebarPages, page: &SidebarPage) -> Option<(StockViewUpdate, &'static StockViewSpec)> {
    let registry = offers.registry();
    let update = crate::stock_views::update_of(page, registry, pages.kit(), pages.updates_edited())?;
    Some((update, crate::stock_views::find(registry, &page.origin.as_ref()?.template_id)?))
}

/// [`crate::stock_views::check`], off the async runtime.
async fn checked(pages: &crate::sidebar_pages::SidebarPages, page: &SidebarPage, spec: &'static StockViewSpec, update: StockViewUpdate) -> Result<(StockViewUpdateCheck, Option<(String, Vec<pill_proto::ViewContractSlot>)>), String> {
    let (pages, page) = (pages.clone(), page.clone());
    tokio::task::spawn_blocking(move || crate::stock_views::check(&pages, &page, spec, update)).await.map_err(|err| err.to_string())
}

/// Every View (never a pin) a member sees, on Home's sidebar or a live
/// project's (an archived project's Views are left as they are): refused
/// where the member is gone.
async fn views_of(record: &Record, member: &MemberId) -> Result<Vec<SidebarPage>, String> {
    let who = member.clone();
    let found = record
        .read(move |store| {
            if store.find::<Member>(who.as_str())?.is_none_or(|row| row.revoked) {
                return Ok(None);
            }
            let archived: std::collections::HashSet<_> = store.all::<Project>()?.into_iter().filter(|project| project.state == ProjectState::Archived).map(|project| project.id).collect();
            Ok(Some(store.all::<SidebarPage>()?.into_iter().filter(|page| !page.is_pin() && page.project.as_ref().is_none_or(|project| !archived.contains(project))).collect()))
        })
        .await
        .map_err(|err| err.to_string())?;
    found.ok_or_else(|| "you are not a member here".to_owned())
}

/// `view_offer.evaluate`, past its scope.
fn evaluate(offers: &ViewOffers, kit: u32, member: &MemberId, scope: &Scope, asked: &ViewOfferEvaluateArgs, now: i64) -> Result<Value, String> {
    let rows = offers.store.rows(member.as_str(), &scope.key)?;
    let catalog = offers.catalog();
    let registry = offers.registry();
    let signals: &ViewOfferSignals = &asked.signals;
    let moment = Moment { moment: asked.moment, trigger: asked.trigger, home: Some(scope.home), signals };
    let verdict = arbiter::arbitrate(&catalog, &moment, &scope.live, &|template, home| ships(registry, template, home, kit), &|fit, print| {
        store::quieted(&rows, &fit.workflow_family, &fit.candidate_family, print, now).is_some()
    });
    let (fit, template_id, fingerprint) = match verdict {
        Verdict::Earned { fit, template_id, fingerprint, .. } => (fit, template_id, fingerprint),
        Verdict::Quiet(why) => return Ok(quiet(why)),
    };
    let spec = crate::stock_views::find(registry, &template_id).ok_or("the template is gone")?;
    let card = ViewOfferCard {
        offer_id: new_offer_id()?,
        template_id: spec.template_id.to_owned(),
        template_version: spec.template_version.to_owned(),
        workflow_family: fit.workflow_family.clone(),
        candidate_family: fit.candidate_family.clone(),
        title: spec.title.to_owned(),
        icon: spec.icon.to_owned(),
        reason: fit.reason.clone(),
        sample_summary: if fit.sample_summary.is_empty() { "Sample data until you connect a source".to_owned() } else { fit.sample_summary.clone() },
        cas_rev: 0,
    };
    let key = FamilyKey { member: member.to_string(), scope_key: scope.key.clone(), workflow_family: fit.workflow_family.clone(), candidate_family: fit.candidate_family.clone() };
    Ok(match offers.store.admit(&key, &fingerprint, &card, now)? {
        Admit::Shown(card) => json!(ViewOfferAnswer { offer: Some(card), suppressed_reason: None }),
        Admit::Quiet(why) => quiet(why),
    })
}
