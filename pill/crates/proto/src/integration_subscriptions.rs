//! A thread's live subscriptions to an integration's trigger
//! (`integration_subscribe`): scoped to what the thread waits on (one chat,
//! one repository, one ride), waking it within seconds of an event, and
//! ending by themselves.
//!
//! Kept by the hub (`integration_subscriptions.sqlite`), never the record's.
//! One needs no yes of the owner's: only what a manifest declares and its
//! audit read ever runs, on a profile the thread's place already holds.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::routine_script::TriggerMatchFilter;
use crate::{Millis, NodeId, PlaceId, ProjectId, ThreadId};

/// The product feature ([`crate::features`]) subscriptions are.
pub const INTEGRATION_SUBSCRIPTIONS_FEATURE: &str = "integration_subscriptions";
/// What a subscription's id begins with, before a ULID.
pub const SUBSCRIPTION_ID_PREFIX: &str = "isb_";

/// How long one lasts when its thread does not say: two hours.
pub const SUBSCRIPTION_TTL_DEFAULT_SECS: u64 = 7_200;
pub const SUBSCRIPTION_TTL_LEAST_SECS: u64 = 60;
/// The longest one lasts: a day.
pub const SUBSCRIPTION_TTL_MOST_SECS: u64 = 86_400;
/// How long events are gathered into one message when its thread does not say.
pub const SUBSCRIPTION_DEBOUNCE_DEFAULT_MS: u32 = 1_500;
pub const SUBSCRIPTION_DEBOUNCE_MOST_MS: u32 = 60_000;
/// The most `max_events` may ask for.
pub const SUBSCRIPTION_EVENTS_MOST: u32 = 10_000;
/// The longest a subscription's note is, in characters.
pub const SUBSCRIPTION_NOTE_MOST: usize = 280;
/// The most subscriptions one thread holds at once.
pub const SUBSCRIPTIONS_PER_THREAD: usize = 16;
/// The most held at once on one integration's profile, over every thread.
pub const SUBSCRIPTIONS_PER_PROFILE: usize = 64;

/// Whether a subscription still listens, or why it no longer does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubscriptionStatus {
    Active,
    /// Its time ran out.
    Expired,
    /// It passed on as many events as it was made for.
    Completed,
    /// Its thread, or its project's Hive, ended it.
    Cancelled,
    /// Its thread was archived or removed.
    ThreadClosed,
    /// Its thread may no longer use the profile: its access taken back, the
    /// profile signed out or removed, the integration turned off.
    AccessLost,
    /// Its trigger cannot run: it failed again and again, or its manifest no
    /// longer declares it.
    Failed,
}

impl SubscriptionStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            SubscriptionStatus::Active => "active",
            SubscriptionStatus::Expired => "expired",
            SubscriptionStatus::Completed => "completed",
            SubscriptionStatus::Cancelled => "cancelled",
            SubscriptionStatus::ThreadClosed => "thread_closed",
            SubscriptionStatus::AccessLost => "access_lost",
            SubscriptionStatus::Failed => "failed",
        }
    }
}

/// One subscription, as the hub keeps it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IntegrationSubscription {
    /// `isb_` and a ULID.
    pub id: String,
    pub thread: ThreadId,
    /// None for a thread outside every project.
    #[serde(default)]
    pub project: Option<ProjectId>,
    /// The place its thread ran at when it was made.
    #[serde(default)]
    pub place: Option<PlaceId>,
    pub integration: String,
    /// The profile's slug (`default` for an integration with none).
    pub profile: String,
    /// The profile's own id, which a renamed slug does not change.
    #[serde(default)]
    pub profile_id: Option<String>,
    /// The machine that keeps the profile.
    pub node: NodeId,
    pub trigger: String,
    #[serde(default)]
    pub params: BTreeMap<String, String>,
    #[serde(default)]
    pub filter: Option<TriggerMatchFilter>,
    pub ttl_secs: u64,
    pub expires_at: Millis,
    #[serde(default)]
    pub max_events: Option<u32>,
    /// The events it took, those still being gathered among them.
    #[serde(default)]
    pub event_count: u32,
    pub debounce_ms: u32,
    #[serde(default)]
    pub note: Option<String>,
    pub created_at: Millis,
    #[serde(default)]
    pub last_event_at: Option<Millis>,
    pub status: SubscriptionStatus,
    /// What it waits for while its trigger does not run (its machine is
    /// away), or what the trigger last failed with.
    #[serde(default)]
    pub waiting: Option<String>,
    /// The messages it has sent its thread: names the next.
    #[serde(default)]
    pub batches: u64,
    /// The last event of the message being sent now, by its place among
    /// those gathered: sent again after a stop, it says no more and no less.
    #[serde(default)]
    pub telling: Option<i64>,
}
