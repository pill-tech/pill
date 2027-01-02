//! What one pass over the queue has read and worked out so far.
//!
//! Each time room appears, every waiting thread is weighed
//! (`hub::admit_in`), and each asks the same things of the record: the
//! workspace, its projects, places, roles and models, what a thread that
//! names no model runs on, how many run at a place. Asked afresh for each,
//! a few hundred waiting threads held the record for seconds. A [`Pass`]
//! keeps the answers from one thread to the next, for that pass alone.
//!
//! An answer never outlives what it was read from. Every row is written by
//! `Ctx::put` or `Ctx::remove`, which say so ([`Pass::wrote`]): the rows of
//! that kind are forgotten, and so is everything worked out from rows. Only
//! a queue entry's own write (why it waits) forgets nothing worked out: no
//! answer kept here reads the queue. A savepoint undone forgets everything
//! ([`Pass::undone`]). In a build with debug assertions (every test) an
//! answer given again is also read afresh, and must be the same.

use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use pill_proto::{PlaceId, RoleId, RowKind};

use crate::ctx::{Stored, R};

/// The model, harness and effort `hub::default_run` gives.
type Run = Option<(String, String, Option<String>)>;

#[derive(Default)]
pub(crate) struct Pass(RefCell<Option<Kept>>);

#[derive(Default)]
struct Kept {
    /// Each an `Option<T>` of the row's type: none for no such row.
    rows: HashMap<RowKind, HashMap<String, Rc<dyn Any>>>,
    /// Each a `Vec<T>`: every row of its kind.
    all: HashMap<RowKind, Rc<dyn Any>>,
    worked_out: WorkedOut,
}

/// What is worked out from rows of several kinds.
#[derive(Default)]
struct WorkedOut {
    default_run: Option<Run>,
    running_at: HashMap<PlaceId, i64>,
    running_as: HashMap<RoleId, i64>,
}

/// The kinds kept: settings, few and read for every waiting thread. Never
/// one there are many of (threads, items, queue entries).
fn kept_kind(kind: RowKind) -> bool {
    matches!(
        kind,
        RowKind::Workspace
            | RowKind::Project
            | RowKind::Place
            | RowKind::Node
            | RowKind::Role
            | RowKind::Model
            | RowKind::Account
            | RowKind::Harness
            | RowKind::Compartment
    )
}

impl Pass {
    /// Starts keeping answers. False where a pass is under way already: it
    /// is that one's to end.
    pub fn begin(&self) -> bool {
        let mut kept = self.0.borrow_mut();
        if kept.is_some() {
            return false;
        }
        *kept = Some(Kept::default());
        true
    }

    pub fn end(&self) {
        *self.0.borrow_mut() = None;
    }

    /// A row of `kind` was written or removed.
    pub fn wrote(&self, kind: RowKind) {
        if let Some(kept) = self.0.borrow_mut().as_mut() {
            kept.rows.remove(&kind);
            kept.all.remove(&kind);
            if kind != RowKind::QueueEntry {
                kept.worked_out = WorkedOut::default();
            }
        }
    }

    /// What was written may have been taken back.
    pub fn undone(&self) {
        if let Some(kept) = self.0.borrow_mut().as_mut() {
            *kept = Kept::default();
        }
    }

    /// The row of `T`'s kind at `key`.
    pub fn row<T: Stored>(&self, key: &str, read: impl Fn() -> R<Option<T>>) -> R<Option<T>> {
        if !kept_kind(T::KIND) {
            return read();
        }
        let same = |a: &Option<T>, b: &Option<T>| same_json(a, b);
        self.answer(
            |kept| kept.rows.get(&T::KIND)?.get(key)?.downcast_ref::<Option<T>>().cloned(),
            |kept, row| {
                kept.rows.entry(T::KIND).or_default().insert(key.to_owned(), Rc::new(row));
            },
            read,
            same,
        )
    }

    /// Every row of `T`'s kind.
    pub fn all<T: Stored>(&self, read: impl Fn() -> R<Vec<T>>) -> R<Vec<T>> {
        if !kept_kind(T::KIND) {
            return read();
        }
        let same = |a: &Vec<T>, b: &Vec<T>| same_json(a, b);
        self.answer(
            |kept| kept.all.get(&T::KIND)?.downcast_ref::<Vec<T>>().cloned(),
            |kept, rows| {
                kept.all.insert(T::KIND, Rc::new(rows));
            },
            read,
            same,
        )
    }

    /// What a thread that names no model and no harness runs on.
    pub fn default_run(&self, find: impl Fn() -> R<Run>) -> R<Run> {
        self.answer(|kept| kept.worked_out.default_run.clone(), |kept, run| kept.worked_out.default_run = Some(run), find, PartialEq::eq)
    }

    /// How many threads run at `place`.
    pub fn running_at(&self, place: &PlaceId, count: impl Fn() -> R<i64>) -> R<i64> {
        self.answer(
            |kept| kept.worked_out.running_at.get(place).copied(),
            |kept, n| {
                kept.worked_out.running_at.insert(place.clone(), n);
            },
            count,
            PartialEq::eq,
        )
    }

    /// How many threads run in `role`.
    pub fn running_as(&self, role: &RoleId, count: impl Fn() -> R<i64>) -> R<i64> {
        self.answer(
            |kept| kept.worked_out.running_as.get(role).copied(),
            |kept, n| {
                kept.worked_out.running_as.insert(role.clone(), n);
            },
            count,
            PartialEq::eq,
        )
    }

    /// The answer kept, else the one `read` gives, kept from now on. Nothing
    /// is borrowed while `read` runs: it asks the pass in turn.
    fn answer<A: Clone>(&self, kept: impl Fn(&Kept) -> Option<A>, keep: impl FnOnce(&mut Kept, A), read: impl Fn() -> R<A>, same: impl Fn(&A, &A) -> bool) -> R<A> {
        let found = match self.0.borrow().as_ref() {
            None => return read(),
            Some(now) => kept(now),
        };
        if let Some(found) = found {
            if cfg!(debug_assertions) {
                // Read past the pass altogether, whatever `read` asks of it.
                let aside = self.0.take();
                let fresh = read();
                self.0.replace(aside);
                assert!(same(&found, &fresh?), "a pass over the queue kept an answer that no longer holds");
            }
            return Ok(found);
        }
        let fresh = read()?;
        if let Some(now) = self.0.borrow_mut().as_mut() {
            keep(now, fresh.clone());
        }
        Ok(fresh)
    }
}

/// As the record writes them: rows need not be comparable themselves.
fn same_json<T: serde::Serialize>(a: &T, b: &T) -> bool {
    matches!((serde_json::to_value(a), serde_json::to_value(b)), (Ok(a), Ok(b)) if a == b)
}

#[cfg(test)]
mod tests {
    use pill_proto::{Actor, Model, ModelState, Place, Thread, Workspace, WORKSPACE_KEY};

    use super::*;

    fn keeps_run(pass: &Pass) -> bool {
        pass.0.borrow().as_ref().is_some_and(|kept| kept.worked_out.default_run.is_some())
    }

    fn rows(pass: &Pass) -> usize {
        pass.0.borrow().as_ref().map_or(0, |kept| kept.rows.values().map(HashMap::len).sum::<usize>() + kept.all.len())
    }

    /// Outside a pass nothing is kept; within one settings are, and what is
    /// worked out from them, and never a thread's own row.
    #[test]
    fn only_a_pass_keeps_and_only_settings() {
        let mut store = crate::SqliteStore::in_memory().unwrap();
        store.init("A workspace", "The owner", 1_000).unwrap();
        store
            .with_ctx(Actor::Hub, 1_000, |ctx| {
                ctx.get::<Workspace>(WORKSPACE_KEY)?;
                assert_eq!(rows(&ctx.pass), 0, "no pass is under way");
                assert!(ctx.pass.begin());
                assert!(!ctx.pass.begin(), "one within it is part of it");
                ctx.get::<Workspace>(WORKSPACE_KEY)?;
                ctx.list::<Model>("1", &[])?;
                ctx.get::<Thread>("thr_none")?;
                ctx.list::<Place>("id = 'plc_none'", &[])?;
                assert_eq!(rows(&ctx.pass), 2, "the workspace and the models");
                crate::hub::default_run(ctx, None)?;
                assert!(keeps_run(&ctx.pass));
                ctx.pass.end();
                assert_eq!(rows(&ctx.pass), 0);
                assert!(!keeps_run(&ctx.pass));
                Ok(())
            })
            .unwrap();
    }

    /// A row written is read as written, one removed is gone, and what was
    /// worked out from rows is worked out again; why an entry waits changes
    /// none of it.
    #[test]
    fn a_write_forgets_what_it_may_have_changed() {
        let mut store = crate::SqliteStore::in_memory().unwrap();
        store.init("A workspace", "The owner", 1_000).unwrap();
        store
            .with_ctx(Actor::Hub, 1_000, |ctx| {
                ctx.pass.begin();
                let model: Model = serde_json::from_value(serde_json::json!({ "name": "opus", "state": { "state": "up" }, "rev": 0, "created_rev": 0 })).unwrap();
                assert!(ctx.get::<Model>("opus")?.is_none());
                assert!(ctx.list::<Model>("1", &[])?.is_empty());
                ctx.put(&mut model.clone())?;
                assert_eq!(ctx.list::<Model>("1", &[])?.len(), 1, "a row that came is listed");
                let mut row = ctx.need::<Model>("opus")?;
                row.state = ModelState::Off;
                ctx.put(&mut row)?;
                assert_eq!(ctx.need::<Model>("opus")?.state, ModelState::Off);
                crate::hub::default_run(ctx, None)?;
                ctx.pass.wrote(RowKind::QueueEntry);
                assert!(keeps_run(&ctx.pass), "no answer reads the queue");
                ctx.pass.wrote(RowKind::Thread);
                assert!(!keeps_run(&ctx.pass), "a thread's write may change which model was last used");
                ctx.need::<Workspace>(WORKSPACE_KEY)?;
                ctx.remove(RowKind::Model, "opus")?;
                assert!(ctx.get::<Model>("opus")?.is_none());
                assert!(rows(&ctx.pass) > 0);
                ctx.pass.undone();
                assert_eq!(rows(&ctx.pass), 0, "what was written may have been taken back");
                Ok(())
            })
            .unwrap();
    }
}
