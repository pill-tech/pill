//! Memory's curated tier read for a thread, each answered ask in it held to
//! what that thread sees.
//!
//! The tier holds a document to its caller in SQL by what the document
//! names of itself (`CuratedReach`: its project, its audience). An ask names
//! more than its document does: the thread that raised it on another's,
//! each draft merged into it, the items it is about or closes, and what a
//! sign-in or a setting of it is for. So each ask found is weighed again,
//! by the rule the record's own commands name one by
//! (`SqliteStore::asks_unseen_by`, `Viewer::sees_ask`): one the thread does
//! not see is left out, and is never named as what replaced another
//! document. A removed thread an ask of a project names is judged by its row
//! as it was kept, so what an open one left there is still remembered; one
//! an ask in no project names fails closed, and only the member and the hub
//! are told of that ask from then on, never the owner's assistant.
//!
//! Every read of the tier for a caller goes through here
//! ([`search`], [`by_ids`], [`superseded_for`], [`catalogue`]), but for a
//! turn's own relevance, which holds every kind to a stricter sight of its
//! own (`relevance::hold_to_sight`). What is left out never takes a place: a
//! read goes on for more, a page at a time, until it has as many as it was
//! asked for or there are no more, through `CURATED_READ_MOST` documents at
//! most (`pill_record::curated_filled`). The member and the hub, who see
//! every ask, are given what the tier gives.

use std::collections::{HashMap, HashSet};

use pill_proto::{Ask, Millis, ProjectId, Thread};
use pill_record::{curated_filled, CatalogueEntry, CatalogueOf, CuratedHit, CuratedReach, SqliteStore, StoreError, Superseded, CURATED_READ_MOST};

/// The asks a thread sees among the curated tier's documents, each weighed
/// once.
struct AskSight<'a> {
    store: &'a SqliteStore,
    /// The thread that reads. One that is gone sees none.
    reader: Option<Thread>,
    /// Each ask weighed, by its document's id (`ask:<id>`).
    seen: HashMap<String, bool>,
}

impl<'a> AskSight<'a> {
    /// The sight of the thread `reach` is for; none for the member and the
    /// hub, from whom no ask is kept.
    fn of(store: &'a SqliteStore, reach: &CuratedReach) -> Result<Option<AskSight<'a>>, StoreError> {
        let Some(thread) = &reach.viewer_thread else { return Ok(None) };
        Ok(Some(AskSight { store, reader: store.find::<Thread>(thread.as_str())?, seen: HashMap::new() }))
    }

    /// Weighs those of `docs` (documents' ids) that are asks not weighed
    /// yet, in one read. One that is not there is not seen.
    fn weigh<'d>(&mut self, docs: impl IntoIterator<Item = &'d str>) -> Result<(), StoreError> {
        let mut asks: Vec<Ask> = Vec::new();
        for doc in docs {
            let Some(id) = doc.strip_prefix("ask:") else { continue };
            if self.seen.contains_key(doc) {
                continue;
            }
            self.seen.insert(doc.to_owned(), false);
            asks.extend(self.store.find::<Ask>(id)?);
        }
        let Some(reader) = self.reader.as_ref().filter(|_| !asks.is_empty()) else { return Ok(()) };
        let unseen = self.store.asks_unseen_by(reader, &asks)?;
        for ask in asks.iter().filter(|ask| !unseen.contains(&ask.id)) {
            self.seen.insert(format!("ask:{}", ask.id), true);
        }
        Ok(())
    }

    /// Whether the thread is told of a document, weighed before
    /// ([`Self::weigh`]) where it is an ask: any other kind is.
    fn tells(&self, doc: &str) -> bool {
        !doc.starts_with("ask:") || self.seen.get(doc).copied().unwrap_or(false)
    }

    /// Leaves in `found` what the thread is told of, none of it saying it
    /// was replaced by an ask the thread does not see.
    fn hold<T: Found>(&mut self, mut found: Vec<T>) -> Result<Vec<T>, StoreError> {
        let docs: Vec<String> = found.iter().flat_map(|one| std::iter::once(one.doc()).chain(one.replaced_by().map(str::to_owned))).collect();
        self.weigh(docs.iter().map(String::as_str))?;
        found.retain(|one| self.tells(&one.doc()));
        for one in &mut found {
            if one.replaced_by().is_some_and(|by| !self.tells(by)) {
                one.replaced_by_none();
            }
        }
        Ok(found)
    }
}

/// A document the curated tier found.
trait Found {
    /// Its id, `<kind>:<row id>`.
    fn doc(&self) -> String;
    /// The id of the newer document that replaced it.
    fn replaced_by(&self) -> Option<&str>;
    /// Nothing more said of what replaced it.
    fn replaced_by_none(&mut self);
}

impl Found for CuratedHit {
    fn doc(&self) -> String {
        format!("{}:{}", self.kind, self.row_id)
    }
    fn replaced_by(&self) -> Option<&str> {
        self.superseded_by.as_deref()
    }
    fn replaced_by_none(&mut self) {
        (self.superseded_by, self.superseded_by_title, self.superseded_by_at) = (None, None, None);
    }
}

impl Found for CatalogueEntry {
    fn doc(&self) -> String {
        self.doc_id.clone()
    }
    fn replaced_by(&self) -> Option<&str> {
        self.superseded_by.as_deref()
    }
    fn replaced_by_none(&mut self) {
        self.superseded_by = None;
    }
}

/// `SqliteStore::curated_search`, for whom `reach` is of: at most `limit` of
/// what it is told of.
pub(crate) fn search(store: &SqliteStore, reach: &CuratedReach, words: &str, kinds: &[&str], after: Option<Millis>, before: Option<Millis>, limit: u32) -> Result<Vec<CuratedHit>, StoreError> {
    let Some(mut sight) = AskSight::of(store, reach)? else { return store.curated_search(reach, words, kinds, after, before, limit) };
    curated_filled(limit, CURATED_READ_MOST, |past, most| store.curated_search_page(reach, words, kinds, after, before, past, most), |hits| sight.hold(hits))
}

/// `SqliteStore::curated_get_by_ids`, for whom `reach` is of.
pub(crate) fn by_ids(store: &SqliteStore, reach: &CuratedReach, ids: &[String], kinds: &[&str], after: Option<Millis>, before: Option<Millis>) -> Result<Vec<CuratedHit>, StoreError> {
    let hits = store.curated_get_by_ids(reach, ids, kinds, after, before)?;
    match AskSight::of(store, reach)? {
        Some(mut sight) => sight.hold(hits),
        None => Ok(hits),
    }
}

/// `SqliteStore::curated_superseded_for`, for whom `reach` is of: each chain
/// stops at the last document before an ask it does not see.
pub(crate) fn superseded_for(store: &SqliteStore, reach: &CuratedReach, doc_ids: &[String], pages: &[(ProjectId, String)]) -> Result<Vec<Superseded>, StoreError> {
    match AskSight::of(store, reach)? {
        Some(mut sight) => store.curated_superseded_seen(reach, doc_ids, pages, &mut |doc| {
            sight.weigh([doc])?;
            Ok(sight.tells(doc))
        }),
        None => store.curated_superseded_for(reach, doc_ids, pages),
    }
}

/// `SqliteStore::curated_catalogue`, for whom `reach` is of: the `newest` it
/// is told of, then the `matched` of its others.
pub(crate) fn catalogue(store: &SqliteStore, reach: &CuratedReach, words: &str, kinds: &[&str], newest: u32, matched: u32) -> Result<Vec<CatalogueEntry>, StoreError> {
    let found = store.curated_catalogue(reach, words, kinds, newest, matched)?;
    let Some(mut sight) = AskSight::of(store, reach)? else { return Ok(found) };
    let all = found.len();
    let left = sight.hold(found)?;
    if left.len() == all {
        return Ok(left);
    }
    // Some were left out: each of the two read on for others in their places.
    let page = |of| move |past, most| store.curated_catalogue_page(reach, words, kinds, of, past, most);
    let mut out = curated_filled(newest, CURATED_READ_MOST, page(CatalogueOf::Newest), |entries| sight.hold(entries))?;
    let had: HashSet<String> = out.iter().map(|entry| entry.doc_id.clone()).collect();
    out.extend(curated_filled(matched, CURATED_READ_MOST, page(CatalogueOf::Matched), |entries| {
        let mut left = sight.hold(entries)?;
        left.retain(|entry| !had.contains(&entry.doc_id));
        Ok(left)
    })?);
    Ok(out)
}
