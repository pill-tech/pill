//! What a project's memory tells a turn of its own accord, read on the
//! hub with no model and no network: the per-turn relevance block of
//! Wave HM-6 ([`relevance`]). And Memory's curated tier read for a thread,
//! each answered ask held to what it sees ([`ask_sight`]).

pub(crate) mod ask_sight;
pub mod relevance;

pub use crate::runner::prompt::RELEVANCE_HEAD;
pub use relevance::{build_turn_relevance_block, RelevanceTold, TurnRelevance, RELEVANCE_BYTES, RELEVANCE_HITS_MOST};
