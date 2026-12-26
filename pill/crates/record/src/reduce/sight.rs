//! What a caller may see of items: the one sight every command, merge and
//! reaction that names an item, acts on one, or is reached through one goes
//! by.
//!
//! A caller reaches as a thread (itself, its parents and its root), as a
//! routine's work, or (the member, an outside caller with its own grant,
//! the hub) as everything. A [`Viewer`] sees an item by its project and by
//! the thread that owes it, across no sealed compartment either way
//! (`sees_thread`, strict), and never one owed by a conversation the
//! assistant holds from it (`assistant::holds_from`, L3). The `item.*`
//! guard (`setting`), `item.file`'s merge on the things it names, `thing.*`
//! and the hub's reactions to a thing's report (`hub::reported`) all read
//! items through it, so none of them names, merges into, closes, reopens or
//! resolves an item another of them would keep from the same caller.
//!
//! Things are kept per wall (`security/thing-walls`): [`item_wall`] is
//! where an item is, and [`Sight::reaches_wall`] which walls a caller's
//! things are on. A report acts on its thing's own wall only, and there
//! only on what the reporter sees.
//!
//! What follows for a reporter (`hub::reported`, by `event.actor`):
//! - a work thread's report never closes, reopens or resolves an item one
//!   of the assistant's conversations owes, nor fires a wake on one: the
//!   assistant may act on work, work may not act on his. Project news
//!   reaches him by an explicit message, his own routines, or a member's
//!   or the hub's report;
//! - a routine reports as its scope's work: the owner's conversations only
//!   when it is his assistant's own (or proposed in one of his), and a
//!   contact's conversations never;
//! - a thread or routine whose row is gone reaches nothing;
//! - a thread that straddles a sealed wall keeps and reports no things, so
//!   its own items and wakes answer only to the member and the hub.

use std::collections::BTreeSet;

use pill_proto::*;

use crate::ctx::{no, Ctx, R};

/// Who sees items, as a reach reads it. `asker` is the thread it stands
/// for: the calling thread, or (for the place a new item is filed,
/// `item.file`'s merge) the thread that will owe the item; either way held
/// to what the assistant holds from that thread. With no `asker` it is a
/// routine's work or a project's work with no thread (`owners`: whether it
/// reaches the owner's conversations, which only his assistant's routine
/// does).
///
/// The core sight is here; the guard's checks on every other row a command
/// names (asks, routines, holds, roles, notes, what a filing names) are
/// `setting`'s half of `impl Viewer`.
pub(crate) struct Viewer {
    pub(crate) mine: Reaching,
    pub(crate) asker: Option<Thread>,
    pub(crate) owners: bool,
}

impl Viewer {
    /// A thread, as itself.
    pub(crate) fn thread(ctx: &Ctx, row: &Thread) -> R<Viewer> {
        Ok(Viewer { mine: super::reach::reaching(ctx, row)?, asker: Some(row.clone()), owners: false })
    }

    /// A routine's run: its project's work, or work outside projects. One
    /// of the owner's assistant (his own, or proposed in a conversation of
    /// his) reaches his conversations; no routine reaches a contact's.
    pub(crate) fn routine(ctx: &Ctx, routine: &Routine) -> R<Viewer> {
        let project = match &routine.scope {
            Scope::Project { project } => Some(project),
            Scope::Workspace => None,
        };
        // As `Owners::step` sorts its runs: an assistant routine is the
        // owner's only when it names no contact (one whose contact was
        // removed, or is owner-tier, is still not his).
        let owners = if let Some(owner) = &routine.assistant {
            owner.contact.is_none()
        } else {
            // Read removed or not: a routine proposed in a thread of his
            // removed since is his still, as its runs are.
            match &routine.proposed_in {
                Some(thread) => match super::registry::any_thread(ctx.conn, thread.as_str())? {
                    Some(proposed) => super::assistant::Owners::through_removed(ctx.conn)?.whose(&proposed)?.owners(),
                    None => false,
                },
                None => false,
            }
        };
        Ok(Viewer { mine: super::reach::of_work(ctx, project)?, asker: None, owners })
    }

    /// A project's work with no thread (none: work outside projects): what
    /// a new item filed there, owed by no thread, is matched as. It sees
    /// work's threads only, never a conversation of the assistant's.
    pub(crate) fn work(ctx: &Ctx, project: Option<&ProjectId>) -> R<Viewer> {
        Ok(Viewer { mine: super::reach::of_work(ctx, project)?, asker: None, owners: false })
    }

    pub(crate) fn is(&self, thread: &ThreadId) -> bool {
        self.asker.as_ref().is_some_and(|a| &a.id == thread)
    }

    /// Whether the viewer sees a project's work: across no sealed wall
    /// either way (`sees_thread`, strict: a sealed thread sees no open
    /// project, and a straddler, with sides on both, sees no project's
    /// work at all, not even its own project's, as the hub's sight has it).
    pub(crate) fn sees_project(&self, ctx: &Ctx, project: &ProjectId) -> R<bool> {
        Ok(sees_thread(&self.mine, &super::reach::of_work(ctx, Some(project))?))
    }

    /// Whether the viewer sees a thread: itself always; any other across no
    /// sealed wall, and not one of the assistant's conversations held from
    /// it (`assistant::holds_from` for an `asker`; for a routine or a
    /// project's work, every conversation but the owner's, and his too
    /// unless it is his assistant's routine).
    pub(crate) fn sees_other(&self, ctx: &Ctx, other: &Thread) -> R<bool> {
        if self.is(&other.id) {
            return Ok(true);
        }
        if !sees_thread(&self.mine, &super::reach::reaching(ctx, other)?) {
            return Ok(false);
        }
        match &self.asker {
            Some(asker) => Ok(!super::assistant::holds_from(ctx.conn, &asker.id, other)?),
            // A routine's run: work's threads, and the owner's
            // conversations only for his assistant's own routine.
            None => Ok(match super::assistant::Owners::of(ctx.conn)?.whose(other)? {
                super::assistant::Whose::Work => true,
                whose => self.owners && whose.owners(),
            }),
        }
    }

    /// Whether the viewer sees an item: by its project, and by the thread
    /// that owes it. One owed by a thread that is gone and in no project
    /// is seen by nobody but the member (it fails closed); one in no
    /// project owed by nobody is the workspace's, seen from open work only.
    pub(crate) fn sees_item(&self, ctx: &Ctx, item: &Item) -> R<bool> {
        self.sees_place(ctx, item.project.as_ref(), item.thread.as_ref())
    }

    /// Whether the viewer sees where an item is or would be: its project
    /// and the thread that owes it, as [`Viewer::sees_item`] reads an item
    /// there (`item.file` asks it of a filing before its item is made).
    pub(crate) fn sees_place(&self, ctx: &Ctx, project: Option<&ProjectId>, thread: Option<&ThreadId>) -> R<bool> {
        if let Some(project) = project {
            if !self.sees_project(ctx, project)? {
                return Ok(false);
            }
        }
        if let Some(owner) = thread {
            match ctx.get::<Thread>(owner.as_str())? {
                Some(owner) => {
                    if !self.sees_other(ctx, &owner)? {
                        return Ok(false);
                    }
                }
                None if project.is_none() => return Ok(false),
                None => {}
            }
        }
        if project.is_none() && thread.is_none() {
            return self.sees_unowned(ctx);
        }
        Ok(true)
    }

    /// Whether the viewer sees what no project or thread holds: from work
    /// with no side in a sealed compartment only, as an item in no project
    /// owed by nobody.
    pub(crate) fn sees_unowned(&self, ctx: &Ctx) -> R<bool> {
        Ok(sees_thread(&self.mine, &super::reach::of_work(ctx, None)?))
    }

    /// An item named by its id: refused as no item when it is not there
    /// or not seen, the same either way.
    pub(crate) fn item_seen(&self, ctx: &Ctx, id: &ItemId) -> R<()> {
        let seen = match ctx.get::<Item>(id.as_str())? {
            Some(item) => self.sees_item(ctx, &item)?,
            None => false,
        };
        if !seen {
            return no(Rejected::NotFound { row: RowRef::new(RowKind::Item, id.as_str()) });
        }
        Ok(())
    }

    /// Whether the viewer sees a hold, as the hub's sight has it
    /// (`reads.rs`, `C::Holds`): it sees every item the hold holds (each
    /// that waits or waited on it, and the one that releases it), not just
    /// one, since a hold parking work on both sides of a wall tells each
    /// side of the other, and releasing it lets them all go on. One holding
    /// none and released by no item is the workspace's, from open work
    /// only; one released by an item that is gone is no thread's (it fails
    /// closed). The thread that set a hold has no shortcut: once what it
    /// held is moved behind a wall, or the thread straddles one, the hold
    /// is kept from it, to wait on as to release, so neither side of a
    /// wall attaches work to a hold the other then cannot release.
    pub(crate) fn sees_hold(&self, ctx: &Ctx, hold: &Hold) -> R<bool> {
        let (items, releasing_gone) = Self::hold_items(ctx, hold)?;
        if releasing_gone {
            return Ok(false);
        }
        if items.is_empty() {
            return self.sees_unowned(ctx);
        }
        for item in &items {
            if !self.sees_item(ctx, item)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The work a hold holds: every item that waits or waited on it (its
    /// open and resolved waits alike, so a hold released, or one whose
    /// waits were cleared, keeps the items it held), and the item that
    /// releases it; and whether that releasing item is gone.
    pub(crate) fn hold_items(ctx: &Ctx, hold: &Hold) -> R<(Vec<Item>, bool)> {
        let mut items = ctx.list::<Item>(
            "EXISTS (SELECT 1 FROM json_each(body, '$.waits_on') w \
             WHERE json_extract(w.value, '$.on.kind') = 'hold' AND json_extract(w.value, '$.on.hold') = ?)",
            &[rusqlite::types::Value::Text(hold.id.to_string())],
        )?;
        let releasing_gone = match &hold.releases {
            Releases::Item { item } => match ctx.get::<Item>(item.as_str())? {
                Some(row) => {
                    items.push(row);
                    false
                }
                None => true,
            },
            _ => false,
        };
        Ok((items, releasing_gone))
    }
}

/// Where an item is, as the item sight reads it: the thread that owes it
/// (as itself, held to what the assistant holds from it) and its project's
/// work, as `item.file` reads where a new item is (`new_place`). An item
/// may name another as overlapping only where every side of it sees that
/// other item: one of work never names one the assistant's conversation
/// owes, though that conversation sees work. An item owed by a thread that
/// is gone, in no project, is nowhere and sees nothing (it fails closed);
/// one in a project whose owing thread is gone is its project's work.
pub(crate) struct ItemPlace(Option<Vec<Viewer>>);

impl ItemPlace {
    pub(crate) fn of(ctx: &Ctx, item: &Item) -> R<ItemPlace> {
        let mut sides = Vec::with_capacity(2);
        if let Some(thread) = &item.thread {
            match ctx.get::<Thread>(thread.as_str())? {
                Some(owner) => sides.push(Viewer::thread(ctx, &owner)?),
                None if item.project.is_none() => return Ok(ItemPlace(None)),
                None => {}
            }
        }
        if item.project.is_some() || item.thread.is_none() {
            sides.push(Viewer::work(ctx, item.project.as_ref())?);
        }
        Ok(ItemPlace(Some(sides)))
    }

    /// Where a filing puts its new item, before it is made: the thread
    /// that will owe it and its project's work (`item.file`'s
    /// `new_place`), the sides [`ItemPlace::of`] reads once it is filed.
    pub(crate) fn from_viewers(sides: Vec<Viewer>) -> ItemPlace {
        ItemPlace(Some(sides))
    }

    /// The wall the place is on: its sides' walls taken together, as
    /// [`item_wall`] reads a filed item's; nowhere straddles (it fails
    /// closed).
    pub(crate) fn wall(&self) -> Wall {
        match &self.0 {
            Some(sides) => Wall::joined(sides.iter().map(|side| wall_of(&side.mine))),
            None => Wall::Straddle,
        }
    }

    /// Whether every side of the place sees `other`.
    pub(crate) fn sees_item(&self, ctx: &Ctx, other: &Item) -> R<bool> {
        self.every(|side| side.sees_item(ctx, other))
    }

    /// Whether every side of the place sees where a filing would put its
    /// item ([`Viewer::sees_place`]): `item.file` merges a report into an
    /// existing item only when that item's place sees the filing's.
    pub(crate) fn sees_place(&self, ctx: &Ctx, project: Option<&ProjectId>, thread: Option<&ThreadId>) -> R<bool> {
        self.every(|side| side.sees_place(ctx, project, thread))
    }

    /// Whether every side of the place sees what reports an item
    /// ([`Viewer::sees_source`]): a source one side does not see (one of
    /// the assistant's conversations, a thread behind a sealed wall, a row
    /// that is gone) is never written onto the item nor named for it.
    pub(crate) fn sees_source(&self, ctx: &Ctx, source: &SourceOf) -> R<bool> {
        self.every(|side| side.sees_source(ctx, source))
    }

    /// Whether every side of the place sees an ask ([`Viewer::sees_ask`]):
    /// what `ask.answered:<ask>` reaches of an item's work, so only an ask
    /// seen so may close the item (`closes_on: answer`, [`answer_reaches`]).
    /// An ask across a sealed wall from a side, one a straddler did not
    /// raise on its own thread, one whose asking thread or item is gone (in
    /// no project), and one raised in a conversation the assistant holds
    /// from the item's owing thread (`assistant::holds_from`), or from work
    /// (a routine's or a project's), is not seen.
    pub(crate) fn sees_ask(&self, ctx: &Ctx, ask: &Ask) -> R<bool> {
        self.every(|side| side.sees_ask(ctx, ask))
    }

    /// Whether `seen` holds for every side; a place that is nowhere sees
    /// nothing (it fails closed).
    fn every(&self, mut seen: impl FnMut(&Viewer) -> R<bool>) -> R<bool> {
        let Some(sides) = &self.0 else { return Ok(false) };
        for side in sides {
            if !seen(side)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// What a caller sees of items, worked out once: a thread or a routine as
/// a [`Viewer`]. A thread or routine whose row is gone sees nothing. A
/// member, an outside caller with its own grant and the hub see every item.
pub(crate) enum Sight {
    /// Every item.
    All,
    /// No item.
    None,
    /// The items this viewer sees.
    Only(Box<Viewer>),
}

impl Sight {
    /// The sight of `actor`.
    pub(crate) fn of(ctx: &Ctx, actor: &Actor) -> R<Sight> {
        Ok(match actor {
            Actor::Thread { thread } => match ctx.get::<Thread>(thread.as_str())? {
                Some(by) => Sight::Only(Box::new(Viewer::thread(ctx, &by)?)),
                None => Sight::None,
            },
            Actor::Routine { routine } => match ctx.get::<Routine>(routine.as_str())? {
                Some(row) => Sight::Only(Box::new(Viewer::routine(ctx, &row)?)),
                None => Sight::None,
            },
            // A page's own few commands are held to its project before any
            // reducer reads a row (`sidebar_page::page_may`).
            Actor::Member { .. } | Actor::Hub | Actor::Outside { .. } | Actor::Page { .. } => Sight::All,
        })
    }

    /// `actor`'s sight, worked out on first use only and kept in `cached`.
    pub(crate) fn cached<'c>(cached: &'c mut Option<Sight>, ctx: &Ctx, actor: &Actor) -> R<&'c Sight> {
        let sight = match cached.take() {
            Some(sight) => sight,
            None => Sight::of(ctx, actor)?,
        };
        Ok(cached.insert(sight))
    }

    /// The sight of the thread that asked something, for reading what it
    /// was asked on: none when that thread is gone, every wall when no
    /// thread asked (the member, the hub).
    pub(crate) fn asker(ctx: &Ctx, asker: Option<&ThreadId>) -> R<Sight> {
        Ok(match asker {
            Some(thread) => match ctx.get::<Thread>(thread.as_str())? {
                Some(row) => Sight::Only(Box::new(Viewer::thread(ctx, &row)?)),
                None => Sight::None,
            },
            None => Sight::All,
        })
    }

    /// Whether this sight takes in `item`.
    pub(crate) fn sees_item(&self, ctx: &Ctx, item: &Item) -> R<bool> {
        match self {
            Self::All => Ok(true),
            Self::None => Ok(false),
            Self::Only(viewer) => viewer.sees_item(ctx, item),
        }
    }

    /// Whether this sight takes in a hold (`Viewer::sees_hold`).
    pub(crate) fn sees_hold(&self, ctx: &Ctx, hold: &Hold) -> R<bool> {
        match self {
            Self::All => Ok(true),
            Self::None => Ok(false),
            Self::Only(viewer) => viewer.sees_hold(ctx, hold),
        }
    }

    /// Whether this sight takes in an ask (`Viewer::sees_ask`).
    pub(crate) fn sees_ask(&self, ctx: &Ctx, ask: &Ask) -> R<bool> {
        match self {
            Self::All => Ok(true),
            Self::None => Ok(false),
            Self::Only(viewer) => viewer.sees_ask(ctx, ask),
        }
    }

    /// Whether this sight takes in a thread (`Viewer::sees_other`).
    pub(crate) fn sees_thread_row(&self, ctx: &Ctx, row: &Thread) -> R<bool> {
        match self {
            Self::All => Ok(true),
            Self::None => Ok(false),
            Self::Only(viewer) => viewer.sees_other(ctx, row),
        }
    }

    /// Whether this sight takes in things on `wall`: the caller's own wall
    /// alone for a thread or routine (none when it straddles), every wall
    /// for a member, an outside caller or the hub, none for a caller whose
    /// row is gone. Things have no owner, so no assistant hold applies.
    pub(crate) fn reaches_wall(&self, wall: &Wall) -> bool {
        match self {
            Self::All => true,
            Self::None => false,
            Self::Only(viewer) => {
                let mine = wall_of(&viewer.mine);
                mine != Wall::Straddle && mine == *wall
            }
        }
    }
}

/// Whether the caller (`ctx.actor`) may see an item.
pub(crate) fn actor_sees_item(ctx: &Ctx, item: &Item) -> R<bool> {
    Sight::of(ctx, &ctx.actor)?.sees_item(ctx, item)
}

/// The wall an item is on: that of its project's work and that of the
/// thread that owes it, the sides [`Viewer::sees_item`] reads, taken
/// together. A sealed helper's item, in no project, is on its owner's
/// compartment's wall. Sides on two walls straddle, as does an item owed by
/// a straddler, so no reader of a thing acts on it. A thread row that is
/// gone, with no project left to say where the item is, straddles too
/// (fail closed). An item with neither is open.
pub(crate) fn item_wall(ctx: &Ctx, item: &Item) -> R<Wall> {
    let mut walls = Vec::new();
    if let Some(project) = &item.project {
        walls.push(wall_of(&super::reach::of_work(ctx, Some(project))?));
    }
    if let Some(thread) = &item.thread {
        match ctx.get::<Thread>(thread.as_str())? {
            Some(owner) => walls.push(wall_of(&super::reach::reaching(ctx, &owner)?)),
            None if item.project.is_none() => return Ok(Wall::Straddle),
            None => {}
        }
    }
    Ok(Wall::joined(walls))
}

/// Whether an answer to `ask` may close an item at `place` (`closes_on:
/// answer`), as `ask.answered:<ask>` reaches work: every side of the place
/// sees the ask ([`ItemPlace::sees_ask`]), and the ask is seen from one
/// wall alone ([`ask_on_one_wall`]). So neither the answerer's id
/// (`proof.by`) lands in an item across a wall from the ask, nor that
/// item's id in the ask's `proved`, read from the ask's side. `one_wall`
/// is [`ask_on_one_wall`] of the ask, read once by a caller that pairs it
/// with many items (`hub::answered`).
pub(crate) fn answer_reaches(ctx: &Ctx, place: &ItemPlace, ask: &Ask, one_wall: bool) -> R<bool> {
    Ok(one_wall && place.sees_ask(ctx, ask)?)
}

/// [`answer_reaches`] for an item where it is ([`ItemPlace::of`]).
pub(crate) fn answer_reaches_item(ctx: &Ctx, ask: &Ask, item: &Item) -> R<bool> {
    answer_reaches(ctx, &ItemPlace::of(ctx, item)?, ask, ask_on_one_wall(ctx, ask)?)
}

/// Whether an ask is seen from one sealed compartment's wall at most, so
/// an item's id written to its `proved` never reaches work on another.
///
/// A live side of its own pins it to that side's wall, as
/// [`Viewer::sees_ask`] holds every side strictly (`sees_thread`): its
/// project, its asking, merged or raising thread, an item it is about, or
/// a project or thread a setting it changes names (`setting::parts_named`).
/// A side that is gone pins nothing: the sight itself fails closed on it
/// where it must. One pinned by none is placed by the resources its
/// setting and sign-in parts name alone (an account, a place, a
/// connection, ...), and is seen by the work every one of them is told
/// to ([`resource_walls`]): one kept for work on two walls (a key `only
/// [launch, client_a]`, or for compartments `[A, C]`) is seen from both,
/// and fails closed. One naming none is the workspace's, open work's alone.
pub(crate) fn ask_on_one_wall(ctx: &Ctx, ask: &Ask) -> R<bool> {
    let live_thread = |thread: &ThreadId| -> R<bool> { Ok(ctx.get::<Thread>(thread.as_str())?.is_some()) };
    let live_project = |project: &ProjectId| -> R<bool> { Ok(ctx.get::<Project>(project.as_str())?.is_some()) };
    let named = super::setting::parts_named(ctx, ask)?;
    let raising = match &ask.raised.by {
        Actor::Thread { thread } => Some(thread),
        _ => None,
    };
    for project in ask.project.iter().chain(named.projects.iter()) {
        if live_project(project)? {
            return Ok(true);
        }
    }
    let threads = ask.thread.iter().chain(ask.merged.iter().filter_map(|m| m.thread.as_ref())).chain(raising).chain(named.threads.iter());
    for thread in threads {
        if live_thread(thread)? {
            return Ok(true);
        }
    }
    for item in super::setting::ask_items(ask) {
        if ctx.get::<Item>(item.as_str())?.is_some() {
            return Ok(true);
        }
    }
    // Placed by its resources alone: the walls each is told to, taken
    // together (every one must be seen, `setting::named_sealed_for`).
    let mut seen: Option<BTreeSet<Wall>> = None;
    let mut told = |walls: BTreeSet<Wall>| {
        seen = Some(match seen.take() {
            Some(before) => before.intersection(&walls).cloned().collect(),
            None => walls,
        });
    };
    for super::setting::NamedTarget { target, .. } in &named.targets {
        if let Some(reach) = super::reach::reach_if_there(ctx, target)? {
            told(resource_walls(ctx, &reach)?);
        }
    }
    for super::setting::NamedConnection { connection, .. } in &named.connections {
        if let Some(row) = ctx.get::<Connection>(connection.as_str())? {
            told(resource_walls(ctx, &row.reach)?);
        }
    }
    Ok(seen.is_none_or(|walls| walls.len() <= 1))
}

/// The walls whose work a resource kept for `reach` is told of
/// (`setting::reach_seen`), as many as it may be, never fewer: one naming
/// nothing sealed, open work's alone; one that does, the wall of each
/// project it names (`only`) and of each compartment (the open wall for
/// one not sealed), and the open wall too when it reaches past them (every
/// project, threads outside projects or by their root, lines), which
/// never reach into a sealed compartment (`Reach::covers`).
fn resource_walls(ctx: &Ctx, reach: &Reach) -> R<BTreeSet<Wall>> {
    let mut walls = BTreeSet::new();
    if !super::setting::names_sealed(ctx, reach)? {
        walls.insert(Wall::Open);
        return Ok(walls);
    }
    match &reach.projects {
        ProjectReach::Only { projects } => {
            for project in projects {
                if reach.except.contains(project) || ctx.get::<Project>(project.as_str())?.is_none() {
                    continue;
                }
                walls.insert(wall_of(&super::reach::of_work(ctx, Some(project))?));
            }
        }
        ProjectReach::Compartments { compartments } => {
            for compartment in compartments {
                if let Some(row) = ctx.get::<Compartment>(compartment.as_str())? {
                    walls.insert(if row.sealed { Wall::Sealed(compartment.clone()) } else { Wall::Open });
                }
            }
        }
        ProjectReach::All => {
            walls.insert(Wall::Open);
        }
        ProjectReach::None => {}
    }
    let threads = match &reach.threads {
        ThreadReach::None => false,
        ThreadReach::AllOutside => true,
        ThreadReach::Only { threads } => !threads.is_empty(),
    };
    if threads || !reach.lines.is_empty() {
        walls.insert(Wall::Open);
    }
    Ok(walls)
}
