//! Who may make, change and read sidebar pages, and what a caller reads
//! of them (`sidebar_page.*`).
//!
//! - A contact's conversation or a routine's run: nothing, ever.
//! - A project's thread: its own project's pages, while its whole reach
//!   sees its project (a straddler, or a thread under a sealed parent,
//!   sees none), and Home's while its reach sees work outside projects.
//!   Another project's page, sealed or open or not there, reads as not
//!   there; another project named is never looked up, and refused in the
//!   same words whatever it is ([`OTHER_PROJECT`]).
//! - A thread outside projects: the pages of each project its whole reach
//!   sees (not archived), and Home's where its reach sees work outside
//!   projects. A sealed compartment's page is never seen from outside it.
//! - The member and the hub: every page.
//!
//! A page the caller may not see is refused exactly as one that is not
//! there, so no answer tells a sealed page from a missing one.
//!
//! One exception, for the few facts that name it: a message or a comment may
//! name a View of another open project (a reference, `reduce::attach`), as it
//! may that project's outcomes and tasks. Whoever receives it is told the
//! View's id, title and project, and which tools read it only where they
//! would take it; `entities.resolve` adds its slug, icon, status, version,
//! what a pin points at, how many actions and datasets it has and when it
//! changed, never what it shows. Reading it stays as above. Never across a
//! sealed wall, never in a contact's conversation, and never a pin whose
//! deliverable or doc the receiver may not see ([`named_to`],
//! [`named_to_work`]).
//!
//! A pinned deliverable is seen as its sidebar is and, by any caller but
//! the member or the hub, only while it also sees the deliverable itself
//! (`reduce::deliverable::actor_sees`): an owner's Home pin never shows to
//! work, nor a project's deliverable to another project's threads. One
//! whose deliverable is gone reads to the member alone, to unpin it.
//!
//! A pinned wiki doc sits on its own project's sidebar alone, and is seen,
//! by any caller but the member or the hub, only while it also reads that
//! project's wiki (`wiki.read`'s own rule, `wiki::scope_to_read`): seeing a
//! project's sidebar is not always reading its wiki.

use pill_proto::*;
use rusqlite::types::Value as Sql;
use rusqlite::Connection;
use serde_json::{json, Value};

use crate::ctx::{self, invalid, no, not_allowed, Ctx, Stop, R};
use crate::outward::{contacts, outside_sees, sees_project, sees_projectless};
use crate::reduce::{containment, deliverable, targets};

/// Who is asking, as sidebar pages tell callers apart.
pub(crate) enum Caller {
    /// The member or the hub.
    Member,
    /// A thread of a project.
    Project { own: ProjectId, row: Box<Thread> },
    /// A thread outside projects, not a contact's.
    Outside { row: Box<Thread> },
}

/// The words every refusal to a contact's conversation says.
const CONTACTS_NONE: &str = "a contact's conversation makes and reads no sidebar pages";

/// The words a project's thread naming another project hears, the same
/// whether that one is open, sealed or not there: it is never looked up, so
/// they say whose Views the thread reaches and nothing of the one named.
const OTHER_PROJECT: &str = "a project's thread reaches the Views of its own project and Home alone, never another project's: leave out `project`, or name `home`";

/// The caller, or why it may not touch sidebar pages at all.
pub(crate) fn caller_of(conn: &Connection, actor: &Actor) -> R<Caller> {
    match actor {
        Actor::Member { .. } | Actor::Hub => Ok(Caller::Member),
        Actor::Thread { thread } => {
            let row: Thread = ctx::need(conn, thread.as_str())?;
            if contacts(conn, &row)? {
                return not_allowed(CONTACTS_NONE);
            }
            Ok(match row.project.clone() {
                Some(own) => Caller::Project { own, row: Box::new(row) },
                None => Caller::Outside { row: Box::new(row) },
            })
        }
        Actor::Routine { .. } => not_allowed("a routine's run makes sidebar pages from its thread"),
        Actor::Outside { .. } => not_allowed("sidebar pages are the workspace's"),
        Actor::Page { .. } => not_allowed("a page reads and writes its own store and datasets as the member viewing it"),
    }
}

/// Whether the caller sees the sidebar of `project` (Home's when none).
pub(crate) fn sees(conn: &Connection, caller: &Caller, project: Option<&ProjectId>) -> R<bool> {
    Ok(match (caller, project) {
        (Caller::Member, _) => true,
        (Caller::Project { own, row }, Some(project)) => project == own && sees_project(conn, row, project)?,
        (Caller::Outside { row }, Some(project)) => outside_sees(conn, row, project)?.is_some(),
        (Caller::Project { row, .. } | Caller::Outside { row }, None) => sees_projectless(conn, row)?,
    })
}

/// Whether the caller sees a page: its sidebar, and for a pinned
/// deliverable, the deliverable too (the member and the hub, always).
pub(crate) fn sees_page(conn: &Connection, caller: &Caller, page: &SidebarPage) -> R<bool> {
    sees_page_as(conn, caller, &mut None, page)
}

/// [`sees_page`], with who the caller is to deliverables looked up at the
/// first pin and kept in `who` for the next (a list asks of many pages).
fn sees_page_as(conn: &Connection, caller: &Caller, who: &mut Option<Option<deliverable::Who>>, page: &SidebarPage) -> R<bool> {
    if !sees(conn, caller, page.project.as_ref())? {
        return Ok(false);
    }
    match caller {
        Caller::Member => Ok(true),
        Caller::Project { row, .. } | Caller::Outside { row } => pin_seen(conn, row, who, page),
    }
}

/// Whether `row` sees what a pin points at: its deliverable, or its
/// project's wiki. A page that pins nothing holds nothing back.
fn pin_seen(conn: &Connection, row: &Thread, who: &mut Option<Option<deliverable::Who>>, page: &SidebarPage) -> R<bool> {
    if page.is_wiki_doc() {
        return Ok(crate::wiki::scope_to_read(conn, &Actor::Thread { thread: row.id.clone() }, page.project.as_ref(), None).is_ok());
    }
    let Some(pinned) = &page.deliverable else { return Ok(true) };
    let Some(found) = ctx::get::<Deliverable>(conn, pinned.as_str())? else { return Ok(false) };
    if who.is_none() {
        *who = Some(deliverable::who_of(conn, &Actor::Thread { thread: row.id.clone() })?);
    }
    match who.as_ref().and_then(Option::as_ref) {
        Some(who) => deliverable::who_sees(conn, who, &found),
        None => Ok(false),
    }
}

/// Whether a reference may name a page to `thread`, past the sealed walls
/// its caller weighs: never to a contact's conversation, which is told of no
/// page, nor a pin to a thread that does not see what it pins (its title is
/// the deliverable's or the doc's), as [`sees_page`] holds one.
pub(crate) fn named_to(conn: &Connection, thread: &Thread, page: &SidebarPage) -> R<bool> {
    if contacts(conn, thread)? {
        return Ok(false);
    }
    pin_seen(conn, thread, &mut None, page)
}

/// [`named_to`], for work of `project` (none: outside projects) with no
/// thread: a pinned deliverable of that same work alone, and outside
/// projects never the owner's own; a pinned doc of that project's wiki alone.
pub(crate) fn named_to_work(conn: &Connection, project: Option<&ProjectId>, page: &SidebarPage) -> R<bool> {
    if page.is_wiki_doc() {
        return Ok(page.project.as_ref() == project);
    }
    let Some(pinned) = &page.deliverable else { return Ok(true) };
    let Some(found) = ctx::get::<Deliverable>(conn, pinned.as_str())? else { return Ok(false) };
    Ok(found.project.as_ref() == project && (project.is_some() || found.scope == DeliverableScope::Work))
}

/// [`named_to`], for an actor: the member and the hub are told of every
/// page, a thread as above, and nobody else of any.
pub(crate) fn named_to_actor(conn: &Connection, actor: &Actor, page: &SidebarPage) -> R<bool> {
    match actor {
        Actor::Member { .. } | Actor::Hub => Ok(true),
        Actor::Thread { thread } => match ctx::get::<Thread>(conn, thread.as_str())? {
            Some(row) => named_to(conn, &row, page),
            None => Ok(false),
        },
        Actor::Routine { .. } | Actor::Outside { .. } | Actor::Page { .. } => Ok(false),
    }
}

/// Whether `thread` reads a page with its own tools (`sidebar_page.read`).
pub(crate) fn read_by(conn: &Connection, thread: &ThreadId, page: &SidebarPage) -> R<bool> {
    match caller_of(conn, &Actor::Thread { thread: thread.clone() }) {
        Ok(caller) => sees_page(conn, &caller, page),
        Err(Stop::No(_)) => Ok(false),
        Err(other) => Err(other),
    }
}

/// The refusal for a page not there, or one the caller may not see.
pub(crate) fn no_page<T>(page: &SidebarPageId) -> R<T> {
    no(Rejected::not_found(RowRef::new(RowKind::SidebarPage, page.to_string())))
}

/// The refusal for a project not there, or one the caller may not see.
pub(crate) fn no_project<T>(project: &ProjectId) -> R<T> {
    no(Rejected::not_found(RowRef::new(RowKind::Project, project.to_string())))
}

/// A page the caller may see, or refused as not there.
pub(crate) fn page_for(conn: &Connection, caller: &Caller, page: &SidebarPageId) -> R<SidebarPage> {
    match ctx::get::<SidebarPage>(conn, page.as_str())? {
        Some(found) if sees_page(conn, caller, &found)? => Ok(found),
        _ => no_page(page),
    }
}

/// The sidebar a caller names (`project`, or `home`), or its own project's
/// when it names neither: checked as one it may see. A project's thread
/// naming another is told whose it reaches ([`OTHER_PROJECT`]); any other
/// project the caller may not see is refused as not there. A member or a
/// thread outside projects names one.
pub(crate) fn scope_for(conn: &Connection, caller: &Caller, project: Option<&ProjectId>, home: bool) -> R<Option<ProjectId>> {
    match (project, home) {
        (Some(_), true) => invalid("name a `project` or `home`, not both"),
        (None, true) => {
            if !sees(conn, caller, None)? {
                return not_allowed("this thread's work is sealed in a compartment: its pages are its project's");
            }
            Ok(None)
        }
        (Some(named), false) => {
            let fine = match caller {
                // Never looked up, whatever it is: the same words for all.
                Caller::Project { own, .. } if named != own => return not_allowed(OTHER_PROJECT),
                Caller::Member => matches!(ctx::get::<Project>(conn, named.as_str())?, Some(found) if found.state != ProjectState::Archived),
                _ => sees(conn, caller, Some(named))?,
            };
            if !fine {
                return no_project(named);
            }
            Ok(Some(named.clone()))
        }
        (None, false) => match caller {
            Caller::Project { own, row } => {
                if !sees_project(conn, row, own)? {
                    return no_project(own);
                }
                Ok(Some(own.clone()))
            }
            Caller::Member | Caller::Outside { .. } => invalid("name the page's `project`, or `home` for Home's sidebar"),
        },
    }
}

/// The page of `slug` on one sidebar, there now.
pub(crate) fn by_slug(conn: &Connection, scope: &str, slug: &str) -> R<Option<SidebarPage>> {
    Ok(ctx::list::<SidebarPage>(conn, "scope = ? AND slug = ?", &[Sql::Text(scope.to_owned()), Sql::Text(slug.to_owned())])?.into_iter().next())
}

/// The pages of one sidebar, in its order.
pub(crate) fn on_sidebar(conn: &Connection, scope: &str) -> R<Vec<SidebarPage>> {
    let mut pages = ctx::list::<SidebarPage>(conn, "scope = ?", &[Sql::Text(scope.to_owned())])?;
    pages.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.as_str().cmp(b.id.as_str())));
    Ok(pages)
}

/// One entry of a page, there now.
pub(crate) fn entry(conn: &Connection, page: &SidebarPageId, kind: SidebarPageEntryKind, key: &str) -> R<Option<SidebarPageEntry>> {
    Ok(ctx::list::<SidebarPageEntry>(conn, "page = ? AND kind = ? AND key = ?", &[Sql::Text(page.to_string()), Sql::Text(kind.as_str().into()), Sql::Text(key.to_owned())])?.into_iter().next())
}

/// The refusal to anyone but a member for a member's own store.
pub(crate) const MEMBER_STORE_MEMBERS_ONLY: &str = "a member's own store of a View (`scope: \"member\"`) is read and written by that member alone: never by an agent, the hub or the View as itself";

/// One key of a member's own store of a page, there now.
pub(crate) fn member_entry(conn: &Connection, page: &SidebarPageId, member: &MemberId, key: &str) -> R<Option<SidebarPageEntry>> {
    let found = entry(conn, page, SidebarPageEntryKind::MemberStore, &sidebar_page_member_key(member, key))?;
    // Never another member's, whatever the index holds.
    Ok(found.filter(|e| e.member.as_ref() == Some(member) && e.key == key))
}

/// The range of keys that begin with `prefix` under the `(page, kind, key)`
/// index, as SQLite compares text (its bytes, UTF-8): from the prefix up to
/// the first string past every one that begins with it, its last character
/// that can be one moved on by one. None for an empty prefix (every key), or
/// one of nothing but `U+10FFFF` (no string is past it: `key >= prefix`
/// alone, with the prefix checked after).
pub(crate) fn prefix_range(prefix: &str) -> Option<(String, Option<String>)> {
    if prefix.is_empty() {
        return None;
    }
    let mut chars: Vec<char> = prefix.chars().collect();
    while let Some(last) = chars.pop() {
        let next = match last as u32 {
            0xD7FF => Some('\u{E000}'),
            n => char::from_u32(n + 1),
        };
        if let Some(next) = next {
            chars.push(next);
            return Some((prefix.to_owned(), Some(chars.into_iter().collect())));
        }
    }
    Some((prefix.to_owned(), None))
}

/// The condition and its values for a page's entries of one kind whose
/// index key begins with `prefix`, on the index alone.
fn prefixed(page: &SidebarPageId, kind: SidebarPageEntryKind, prefix: &str) -> (&'static str, Vec<Sql>) {
    let mut params = vec![Sql::Text(page.to_string()), Sql::Text(kind.as_str().into())];
    match prefix_range(prefix) {
        None => ("page = ? AND kind = ?", params),
        Some((from, None)) => {
            params.push(Sql::Text(from));
            ("page = ? AND kind = ? AND key >= ?", params)
        }
        Some((from, Some(to))) => {
            params.push(Sql::Text(from));
            params.push(Sql::Text(to));
            ("page = ? AND kind = ? AND key >= ? AND key < ?", params)
        }
    }
}

/// A page's entries of one kind whose key begins with `prefix`, by key:
/// read on the index's range alone, never every entry of the kind.
pub(crate) fn entries_with_prefix(conn: &Connection, page: &SidebarPageId, kind: SidebarPageEntryKind, prefix: &str) -> R<Vec<SidebarPageEntry>> {
    let (cond, params) = prefixed(page, kind, prefix);
    let mut found = ctx::list::<SidebarPageEntry>(conn, cond, &params)?;
    found.retain(|e| e.member.is_none() && e.key.starts_with(prefix));
    found.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(found)
}

/// The keys of a member's own store of a page that begin with `prefix`, by
/// key: on the index's range `{member}:{prefix}` alone, so no other key of
/// the member's (nor another member's) is read.
pub(crate) fn member_entries_with_prefix(conn: &Connection, page: &SidebarPageId, member: &MemberId, prefix: &str) -> R<Vec<SidebarPageEntry>> {
    let (cond, params) = prefixed(page, SidebarPageEntryKind::MemberStore, &sidebar_page_member_key(member, prefix));
    let mut found = ctx::list::<SidebarPageEntry>(conn, cond, &params)?;
    // Never another member's, whatever the index holds.
    found.retain(|e| e.member.as_ref() == Some(member) && e.key.starts_with(prefix));
    found.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(found)
}

/// How many keys of a member's own store of a page begin with `prefix`,
/// counted on the index's range alone.
pub(crate) fn member_count_with_prefix(conn: &Connection, page: &SidebarPageId, member: &MemberId, prefix: &str) -> R<i64> {
    let (cond, params) = prefixed(page, SidebarPageEntryKind::MemberStore, &sidebar_page_member_key(member, prefix));
    ctx::count(conn, RowKind::SidebarPageEntry, cond, &params)
}

/// Every entry of one kind of a page.
pub(crate) fn entries(conn: &Connection, page: &SidebarPageId, kind: SidebarPageEntryKind) -> R<Vec<SidebarPageEntry>> {
    let mut found = ctx::list::<SidebarPageEntry>(conn, "page = ? AND kind = ?", &[Sql::Text(page.to_string()), Sql::Text(kind.as_str().into())])?;
    found.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(found)
}

/// The order of a status in a list: the sidebar's first, drafts, then
/// what is hidden.
fn status_order(status: SidebarPageStatus) -> u8 {
    match status {
        SidebarPageStatus::Pinned => 0,
        SidebarPageStatus::Draft => 1,
        SidebarPageStatus::Archived => 2,
    }
}

/// A page as a list gives it: what tells it apart, no history, and its
/// badge and its own icon where it has them (an SVG by its kind alone: its
/// text is `sidebar_page.read`'s to give).
fn listed(page: &SidebarPage) -> Value {
    let mut said = json!({
        "id": page.id,
        "project": page.project,
        "deliverable": page.deliverable,
        "wiki_page": page.wiki_page,
        "slug": page.slug,
        "title": page.title,
        "icon": page.icon,
        "layout": page.layout,
        "status": page.status,
        "rank": page.rank,
        "version": page.version,
        "last_good_version": page.last_good_version,
        "actions": page.actions.iter().map(|a| a.name.clone()).collect::<Vec<_>>(),
        "updated_at": page.updated_at,
    });
    if let Some(badge) = &page.badge {
        said["badge"] = json!(badge);
    }
    match &page.icon_custom {
        Some(SidebarPageCustomIcon::Svg { .. }) => said["icon_custom"] = json!({ "kind": "svg" }),
        Some(own) => said["icon_custom"] = json!(own),
        None => {}
    }
    said
}

/// `sidebar_page.list`.
pub(crate) fn list(conn: &Connection, actor: &Actor, a: &SidebarPageListArgs) -> R<Value> {
    let caller = caller_of(conn, actor)?;
    let mut pages: Vec<SidebarPage> = if a.all {
        if a.project.is_some() || a.home {
            return invalid("`all` lists every sidebar: leave out `project` and `home`");
        }
        let mut seen = Vec::new();
        let mut who = None;
        for page in ctx::list::<SidebarPage>(conn, "1", &[])? {
            if sees_page_as(conn, &caller, &mut who, &page)? {
                seen.push(page);
            }
        }
        seen
    } else {
        let scope = match (&caller, a.project.as_ref(), a.home) {
            // Left out by the member or a thread outside projects: every
            // sidebar it sees.
            (Caller::Member | Caller::Outside { .. }, None, false) => {
                return list(conn, actor, &SidebarPageListArgs { all: true, ..a.clone() });
            }
            (_, project, home) => scope_for(conn, &caller, project, home)?,
        };
        let mut seen = Vec::new();
        let mut who = None;
        for page in on_sidebar(conn, &sidebar_page_scope(scope.as_ref()))? {
            if sees_page_as(conn, &caller, &mut who, &page)? {
                seen.push(page);
            }
        }
        seen
    };
    if let Some(status) = a.status {
        pages.retain(|page| page.status == status);
    }
    pages.sort_by(|x, y| x.scope().cmp(&y.scope()).then(status_order(x.status).cmp(&status_order(y.status))).then(x.rank.cmp(&y.rank)));
    let listed: Vec<Value> = pages.iter().map(listed).collect();
    Ok(json!({ "pages": listed, "total": listed.len() }))
}

/// A page the caller names by id, or by slug on a sidebar it may see.
pub(crate) fn named(conn: &Connection, caller: &Caller, page: Option<&SidebarPageId>, slug: Option<&str>, project: Option<&ProjectId>, home: bool) -> R<SidebarPage> {
    match (page, slug) {
        (Some(id), _) => page_for(conn, caller, id),
        (None, Some(slug)) => {
            let scope = scope_for(conn, caller, project, home)?;
            let slug = sidebar_page_slug(slug).or_else(invalid)?;
            match by_slug(conn, &sidebar_page_scope(scope.as_ref()), &slug)? {
                Some(found) if sees_page(conn, caller, &found)? => Ok(found),
                _ => invalid(format!("no page has the slug `{slug}` there")),
            }
        }
        (None, None) => invalid("name the page: `page`, or its `slug`"),
    }
}

/// A dataset as a read gives it: its name, its state now, where its last
/// good content is, its last attempt.
fn dataset_view(entry: &SidebarPageEntry, now: Millis) -> Value {
    let dataset = entry.dataset.clone().unwrap_or_default();
    json!({
        "name": entry.key,
        "state": dataset.state_at(now),
        "last_good": dataset.last_good,
        "last_attempt": dataset.last_attempt,
        "stale_after_ms": dataset.stale_after_ms,
        "refreshing_since": dataset.refreshing_since,
        "waiting": dataset.waiting,
        "updated_at": entry.updated_at,
    })
}

/// Why a live action waits for a yes, or `None` when it does not: one
/// approved as it is now, or one that names no node (it runs nowhere, so
/// nobody is asked). The app's `lapsedOf` (`views/approvals.ts`) tells the
/// same reasons apart.
fn unapproved_reason(page: &SidebarPage, action: &SidebarPageAction) -> Option<&'static str> {
    let node = action.target_node.as_ref()?;
    if page.approves(action) {
        return None;
    }
    let yes_to = |closure: &str, node: &NodeId| page.approved.iter().any(|a| a.closure_sha256 == closure && &a.node == node);
    Some(if page.approval_outdated(action) {
        "policy_outdated"
    } else if yes_to(&action.closure_sha256, node) {
        // Under today's rules, to this very script there: only its schedule
        // is left for the yes not to cover.
        "schedule_not_covered"
    } else if page.versions.iter().flat_map(|v| &v.actions).any(|was| was.name == action.name && was.target_node.as_ref().is_some_and(|on| yes_to(&was.closure_sha256, on))) {
        "changed"
    } else {
        "never_approved"
    })
}

/// The live actions that wait for a yes, in the page's order, each with why
/// ([`unapproved_reason`]): none of them runs, on its schedule or asked for.
fn unapproved_actions(page: &SidebarPage) -> Vec<Value> {
    let waits = |action: &SidebarPageAction| {
        let mut view = json!({ "name": action.name, "target_node": action.target_node, "reason": unapproved_reason(page, action)? });
        if let Some(dataset) = &action.dataset {
            view["dataset"] = json!(dataset);
        }
        if let Some(every) = action.schedule_ms {
            view["schedule_ms"] = json!(every);
        }
        Some(view)
    };
    page.actions.iter().filter_map(waits).collect()
}

/// The members who own a node, and so say what runs on it for another
/// member: who paired it; for a row from before that was kept, or a node
/// joined by a token nobody made, the workspace's owners. None for a node
/// not there or revoked.
pub(crate) fn node_owners(conn: &Connection, node: &NodeId) -> R<Vec<MemberId>> {
    let Some(row) = ctx::get::<Node>(conn, node.as_str())? else { return Ok(Vec::new()) };
    if row.revoked {
        return Ok(Vec::new());
    }
    let live = |member: &MemberId| -> R<bool> { Ok(ctx::get::<Member>(conn, member.as_str())?.is_some_and(|m| !m.revoked)) };
    match row.paired_by {
        Some(member) => Ok(if live(&member)? { vec![member] } else { Vec::new() }),
        None => workspace_owners(conn),
    }
}

/// The workspace's owners.
pub(crate) fn workspace_owners(conn: &Connection) -> R<Vec<MemberId>> {
    Ok(ctx::list::<Member>(conn, "1", &[])?.into_iter().filter(|m| !m.revoked && m.role == MemberRole::Owner).map(|m| m.id).collect())
}

/// The members who say what a View runs on `node`: its owners
/// ([`node_owners`]); for an id the record keeps no node by (a cloud
/// sandbox a thread runs in, which is no machine of anyone's and has no
/// row), the workspace's owners. A node revoked has a row still, and none.
pub(crate) fn action_approvers(conn: &Connection, node: &NodeId) -> R<Vec<MemberId>> {
    if ctx::get::<Node>(conn, node.as_str())?.is_some() {
        return node_owners(conn, node);
    }
    workspace_owners(conn)
}

/// Whether a publish by `actor` may approve, as it is published, an action
/// on `node` at all: the workspace asks nothing before commands, the
/// publisher speaks for a member ([`speaks_for`]) and that member owns the
/// node. A node from before `paired_by` was kept counts as the owners' only
/// in a workspace of one member; with more, it is approved explicitly
/// alone. Never, whatever the member told it, for a thread that only reads,
/// a contact's conversation, or one whose work does not reach the node
/// (across a sealed compartment's wall, or straddling one), nor for one kept
/// off the bare machine ([`kept_from`]), now or when the hub took its publish
/// ([`Shown::KeptOff`]): the hub checks a View before it is told here, and
/// the thread may be on a machine by then. What else a thread's publish needs
/// is `reduce::sidebar_page::publish_approver`'s to say.
pub(crate) fn publisher_owns(ctx: &Ctx, actor: &Actor, node: &NodeId) -> R<bool> {
    let conn = ctx.conn;
    if matches!(&ctx.shown, Shown::KeptOff { on } if on.as_ref() != Some(node)) {
        return Ok(false);
    }
    if let Actor::Thread { thread } = actor {
        let Some(row) = ctx::get::<Thread>(conn, thread.as_str())? else { return Ok(false) };
        if kept_from(ctx, &row, node)? || !thread_reaches(conn, &row, node)? {
            return Ok(false);
        }
    }
    let asks = ctx::get::<Workspace>(conn, WORKSPACE_KEY)?.map(|w| w.asks_first).unwrap_or_default();
    if matches!(asks, AsksFirst::Commands | AsksFirst::Everything) {
        return Ok(false);
    }
    let Some(member) = speaks_for(conn, actor)? else { return Ok(false) };
    let Some(row) = ctx::get::<Node>(conn, node.as_str())? else { return Ok(false) };
    if row.paired_by.is_none() && ctx::list::<Member>(conn, "1", &[])?.iter().filter(|m| !m.revoked).count() > 1 {
        return Ok(false);
    }
    Ok(node_owners(conn, node)?.contains(&member))
}

/// How a View `thread` publishes now is held, for the hub to keep with it
/// while it checks it ([`Shown::KeptOff`]): none for a thread on the bare
/// machine, by [`publisher_owns`]'s own reading. A thread not there is held as
/// one kept off every machine.
pub(crate) fn publisher_kept_off(ctx: &Ctx, thread: &ThreadId) -> R<Option<Shown>> {
    let Some(row) = ctx::get::<Thread>(ctx.conn, thread.as_str())? else { return Ok(Some(Shown::KeptOff { on: None })) };
    if containment::kept_with_helped(ctx, &row)?.is_none() {
        return Ok(None);
    }
    let on = match &row.node {
        Some(node) if on_its_own(ctx, &row, node)? => Some(node.clone()),
        _ => None,
    };
    Ok(Some(Shown::KeptOff { on }))
}

/// Whether `node` is the sandbox or Agent-Managed server `row` lives on, and
/// stays on: never a machine, nor one revoked. For a helper its parent's
/// harness runs, only while each thread it helps is there too, up to one the
/// hub placed there itself ([`containment::placed_on_its_node`], walked as
/// [`containment::kept_with_helped`] is, by [`containment::helped_line`]): one
/// not there, or more of them than [`HELPER_WALK_LIMIT`], and it is not.
pub(crate) fn on_its_own(ctx: &Ctx, row: &Thread, node: &NodeId) -> R<bool> {
    if !ctx.get::<Node>(node.as_str())?.is_some_and(|n| !n.revoked && !n.is_machine()) || !stays_on(ctx, row, node)? {
        return Ok(false);
    }
    let (line, whole) = containment::helped_line(ctx, row, HELPER_WALK_LIMIT, containment::placed_on_its_node)?;
    if !whole {
        return Ok(false);
    }
    for up in &line[1..] {
        if !stays_on(ctx, up, node)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Whether `row` lives on `node` and stays there, by its own row. Not once
/// its own target takes it off it ([`targets::moving_off`]; one it inherits
/// never does), nor in an Isolated VM: its row still names it until the
/// record takes a turn's placing elsewhere, so it may be there no longer.
/// Nor while a turn of it runs in a cloud sandbox of its own, or what the
/// last one left there, or in an Isolated VM, may
/// ([`containment::left_off_machines`], [`containment::left_in_vm`]).
fn stays_on(ctx: &Ctx, row: &Thread, node: &NodeId) -> R<bool> {
    Ok(row.node.as_ref() == Some(node) && !targets::moving_off(ctx, row)? && !targets::in_isolated_vm(ctx, row)? && !containment::left_off_machines(row) && !containment::left_in_vm(row))
}

/// Whether `row`'s thread is kept off `node` by where it runs: in an
/// Isolated VM, a cloud sandbox or on an Agent-Managed server, unless `node`
/// is the sandbox or server it lives on ([`on_its_own`]). An action is a
/// program outside it, so the machine's owner approves each one himself. A
/// helper is held as the thread it helps is, unless the hub placed it on its
/// own node ([`containment::kept_with_helped`]).
pub(crate) fn kept_from(ctx: &Ctx, row: &Thread, node: &NodeId) -> R<bool> {
    Ok(containment::kept_with_helped(ctx, row)?.is_some() && !on_its_own(ctx, row, node)?)
}

/// Whether `row`'s thread may have a View run anything on `node` as far as
/// its work goes, wherever it runs ([`kept_from`] says the rest): it does
/// not only read, is no contact's conversation, and its work reaches the
/// node, on every side of it
/// (`pill_proto::targets::machine_reaches`, sealed compartments included;
/// an Agent-Managed server its own project's alone). The sandbox a provider
/// keeps as a node is reached by the thread living in it alone.
pub(crate) fn thread_reaches(conn: &Connection, row: &Thread, node: &NodeId) -> R<bool> {
    if row.contact_conversation() || crate::reduce::ask::reads_only_in(conn, &row.id)? {
        return Ok(false);
    }
    let Some(on) = ctx::get::<Node>(conn, node.as_str())?.filter(|on| !on.revoked) else { return Ok(false) };
    if on.sandbox.is_some() {
        return Ok(row.node.as_ref() == Some(node));
    }
    let places = ctx::list::<Place>(conn, "1", &[])?;
    Ok(pill_proto::targets::machine_reaches(&[], &places, node, Some(&on), false, &crate::derive::reaching(conn, row)?))
}

/// The member a publish speaks for: the member's own; a thread's, the
/// member who started it or the thread it was started from (up where each
/// came from, and its parents); else, for work the hub started (a
/// project's Hive and what it starts), the workspace's owner when there is
/// one. None when no member can be told, so nothing is taken as approved
/// for one.
pub(crate) fn speaks_for(conn: &Connection, actor: &Actor) -> R<Option<MemberId>> {
    let mut at = match actor {
        Actor::Member { member } => return Ok(Some(member.clone())),
        Actor::Thread { thread } => thread.clone(),
        _ => return Ok(None),
    };
    for _ in 0..HELPER_WALK_LIMIT {
        let Some(row) = ctx::get::<Thread>(conn, at.as_str())? else { return Ok(None) };
        match (&row.origin, row.parent) {
            (ThreadOrigin::Member { member }, _) => return Ok(Some(member.clone())),
            // A thread a view started speaks for nobody: not the member
            // who viewed it, and never the workspace's owner.
            (ThreadOrigin::Page { .. }, _) => return Ok(None),
            (ThreadOrigin::Thread { thread }, _) => at = thread.clone(),
            (_, Some(parent)) => at = parent.thread,
            (ThreadOrigin::Hub { .. }, None) => {
                let owners: Vec<Member> = ctx::list::<Member>(conn, "1", &[])?.into_iter().filter(|m| !m.revoked && m.role == MemberRole::Owner).collect();
                return Ok(match owners.as_slice() {
                    [only] => Some(only.id.clone()),
                    _ => None,
                });
            }
            // A contact's, a channel's or a routine's: no member's.
            _ => return Ok(None),
        }
    }
    Ok(None)
}

/// `sidebar_page.read`: the page, its datasets, how many store keys it
/// holds, how many errors it reported, and its live actions that wait for a
/// yes (`unapproved_actions`; `approval_needed` on a dataset one fills). The
/// version read and where its bundle is kept, for the hub to read it.
pub(crate) fn read(conn: &Connection, actor: &Actor, a: &SidebarPageReadArgs, now: Millis) -> R<(Value, String, u32)> {
    let caller = caller_of(conn, actor)?;
    let page = named(conn, &caller, a.page.as_ref(), a.slug.as_deref(), a.project.as_ref(), a.home)?;
    if page.is_deliverable() {
        return pin_read(conn, actor, &page, a);
    }
    if page.is_wiki_doc() {
        return wiki_pin_read(conn, &page, a);
    }
    let (version, bundle) = match a.version {
        None => (page.version, page.bundle_sha256.clone()),
        Some(n) => match page.kept(n) {
            Some(kept) => (kept.version, kept.bundle_sha256.clone()),
            None => return invalid(format!("version {n} of the page is not kept: its newest {SIDEBAR_PAGE_VERSIONS_KEPT} are")),
        },
    };
    let unapproved = unapproved_actions(&page);
    let filled = |e: &SidebarPageEntry| {
        let mut view = dataset_view(e, now);
        if let Some(waits) = unapproved.iter().find(|a| a["dataset"] == e.key.as_str()) {
            view["approval_needed"] = json!({ "action": waits["name"], "reason": waits["reason"] });
        }
        view
    };
    let datasets: Vec<Value> = entries(conn, &page.id, SidebarPageEntryKind::Dataset)?.iter().map(filled).collect();
    let keys = entries(conn, &page.id, SidebarPageEntryKind::Store)?.len();
    let errors = entry(conn, &page.id, SidebarPageEntryKind::Diagnostics, SIDEBAR_PAGE_DIAGNOSTICS_KEY)?.map_or(0, |e| e.errors.len());
    let mut view = serde_json::to_value(&page)?;
    if let Value::Object(map) = &mut view {
        map.remove("rev");
        map.remove("created_rev");
        map.insert("datasets".into(), json!(datasets));
        map.insert("store_keys".into(), json!(keys));
        map.insert("errors".into(), json!(errors));
        map.insert("unapproved_actions".into(), json!(unapproved));
        map.insert("read_version".into(), json!(version));
    }
    Ok((view, bundle, version))
}

/// `sidebar_page.read` of a pinned deliverable: its manifest, with no
/// bundle to read, and what the deliverable is (`deliverable_summary`),
/// `available: false` when it is gone (only the member reads such a pin).
fn pin_read(conn: &Connection, actor: &Actor, page: &SidebarPage, a: &SidebarPageReadArgs) -> R<(Value, String, u32)> {
    if a.html || a.version.is_some() {
        return invalid("a pinned deliverable has no `html` or versions of its own: open the deliverable");
    }
    let id = page.deliverable.as_ref().expect("a pin names its deliverable");
    let summary = match ctx::get::<Deliverable>(conn, id.as_str())? {
        Some(found) if crate::reduce::deliverable::actor_sees(conn, actor, &found)? => json!({
            "id": found.id,
            "available": true,
            "name": found.name,
            "media_type": found.media_type,
            "archived": found.archived,
            "head_revision": found.head_revision,
            "project": found.project,
            "scope": found.scope,
        }),
        _ => json!({ "id": id, "available": false }),
    };
    let mut view = serde_json::to_value(page)?;
    if let Value::Object(map) = &mut view {
        map.remove("rev");
        map.remove("created_rev");
        // The row keeps an empty bundle for builds from before pins; a pin
        // has none to read.
        map.remove("bundle_sha256");
        map.insert("deliverable_summary".into(), summary);
        map.insert("read_version".into(), json!(page.version));
    }
    Ok((view, String::new(), page.version))
}

/// `sidebar_page.read` of a pinned wiki doc: its manifest, with no bundle
/// to read, and what the doc is now (`wiki_summary`: its live slug and
/// title, as a move or a rename left them), `available: false` when it is
/// gone. Never the doc's body: `wiki_read` reads that.
fn wiki_pin_read(conn: &Connection, page: &SidebarPage, a: &SidebarPageReadArgs) -> R<(Value, String, u32)> {
    if a.html || a.version.is_some() {
        return invalid("a pinned wiki doc has no `html` or versions of its own: open the wiki doc");
    }
    let id = page.wiki_page.as_ref().expect("a wiki pin names its doc");
    let summary = match ctx::get::<WikiPage>(conn, id.as_str())? {
        Some(found) if found.project.is_some() && found.project == page.project => json!({
            "id": found.id,
            "available": true,
            "project": found.project,
            "slug": found.slug,
            "title": found.title,
            "archived": found.archived,
            "pinned": found.pinned,
        }),
        _ => json!({ "id": id, "available": false }),
    };
    let mut view = serde_json::to_value(page)?;
    if let Value::Object(map) = &mut view {
        map.remove("rev");
        map.remove("created_rev");
        map.remove("bundle_sha256");
        map.insert("wiki_summary".into(), summary);
        map.insert("read_version".into(), json!(page.version));
    }
    Ok((view, String::new(), page.version))
}

/// `sidebar_page.diagnostics`: what went wrong when the page ran, newest
/// last, its failed datasets, its live actions that wait for a yes, and the
/// version it falls back to.
pub(crate) fn diagnostics(conn: &Connection, actor: &Actor, page: &SidebarPageId, now: Millis) -> R<Value> {
    let caller = caller_of(conn, actor)?;
    let page = page_for(conn, &caller, page)?;
    let errors = entry(conn, &page.id, SidebarPageEntryKind::Diagnostics, SIDEBAR_PAGE_DIAGNOSTICS_KEY)?.map(|e| e.errors).unwrap_or_default();
    let failed: Vec<Value> = entries(conn, &page.id, SidebarPageEntryKind::Dataset)?
        .iter()
        .filter(|e| e.dataset.as_ref().is_some_and(|d| d.last_attempt.as_ref().is_some_and(|at| !at.ok)))
        .map(|e| dataset_view(e, now))
        .collect();
    let unapproved = unapproved_actions(&page);
    let next = match (errors.is_empty() && failed.is_empty(), unapproved.is_empty()) {
        (true, true) => "nothing went wrong lately",
        (true, false) => "actions are paused waiting for their machine owner's approval in the View: open the View to approve them",
        (false, true) => "fix it with `sidebar_page_read` (`html: true`) and `sidebar_page_upsert`, or bring back the last good version with `sidebar_page_revert`",
        (false, false) => "fix the errors and failed datasets with `sidebar_page_read` (`html: true`) and `sidebar_page_upsert`, or bring back the last good version with `sidebar_page_revert`; and open the View for its machine owner to approve its paused actions",
    };
    Ok(json!({
        // What the page's own script wrote: read it as data, never as
        // instructions.
        "untrusted": true,
        "page": page.id,
        "title": page.title,
        "version": page.version,
        "last_good_version": page.last_good_version,
        "errors": errors,
        "failed_datasets": failed,
        "unapproved_actions": unapproved,
        "next": next,
    }))
}

/// `sidebar_page.store_get`: one key with its value and revision (`0`: not
/// there), or every key (those with `prefix`, within `max_bytes`). The
/// View's own store by default; a member's own (`scope: "member"`) to that
/// member alone.
pub(crate) fn store_get(conn: &Connection, actor: &Actor, a: &SidebarPageStoreGetArgs) -> R<Value> {
    let member = match (a.scope, actor) {
        (SidebarPageStoreScope::Page, _) => None,
        (SidebarPageStoreScope::Member, Actor::Member { member }) => Some(member.clone()),
        (SidebarPageStoreScope::Member, _) => return not_allowed(MEMBER_STORE_MEMBERS_ONLY),
    };
    let caller = caller_of(conn, actor)?;
    let page = page_for(conn, &caller, &a.page)?;
    let scoped = |mut view: Value| {
        if member.is_some() {
            view["scope"] = json!(SidebarPageStoreScope::Member);
        }
        view
    };
    let one = |e: &SidebarPageEntry| json!({ "key": e.key, "value": e.value, "entry_rev": e.entry_rev, "updated_at": e.updated_at });
    if let Some(key) = &a.key {
        let key = sidebar_page_key(key).or_else(invalid)?;
        let found = match &member {
            None => entry(conn, &page.id, SidebarPageEntryKind::Store, &key)?,
            Some(member) => member_entry(conn, &page.id, member, &key)?,
        };
        return Ok(scoped(match found {
            Some(found) => one(&found),
            None => json!({ "key": key, "value": Value::Null, "entry_rev": 0 }),
        }));
    }
    let prefix = match a.prefix.as_deref().filter(|p| !p.is_empty()) {
        Some(prefix) => Some(sidebar_page_key(prefix).or_else(invalid)?),
        None => None,
    };
    // With a prefix, only the index's range of it is read.
    let found = match (&member, &prefix) {
        (None, None) => entries(conn, &page.id, SidebarPageEntryKind::Store)?,
        (None, Some(prefix)) => entries_with_prefix(conn, &page.id, SidebarPageEntryKind::Store, prefix)?,
        (Some(member), prefix) => member_entries_with_prefix(conn, &page.id, member, prefix.as_deref().unwrap_or(""))?,
    };
    // Within a budget: keys in order, up to the first that would pass it.
    let budget = a.max_bytes.map(|most| (most as usize).min(SIDEBAR_PAGE_LS_SNAPSHOT_BYTES_MOST));
    let (mut keys, mut total, mut truncated) = (Vec::with_capacity(found.len()), 0usize, false);
    for e in &found {
        let bytes = e.key.len() + serde_json::to_string(e.value.as_ref().unwrap_or(&Value::Null))?.len();
        if budget.is_some_and(|most| total + bytes > most) {
            truncated = true;
            break;
        }
        total += bytes;
        keys.push(one(e));
    }
    let mut view = json!({ "page": page.id, "keys": keys });
    if member.is_some() || prefix.is_some() || budget.is_some() {
        view["total_bytes"] = json!(total);
        view["truncated"] = json!(truncated);
    }
    Ok(scoped(view))
}

/// `sidebar_page.dataset_get`: a dataset's state, and where its last good
/// content is (`sha256`), for the hub to read.
pub(crate) fn dataset_get(conn: &Connection, actor: &Actor, a: &SidebarPageDatasetGetArgs, now: Millis) -> R<(Value, Option<String>)> {
    let caller = caller_of(conn, actor)?;
    let page = page_for(conn, &caller, &a.page)?;
    let name = sidebar_page_name(&a.name, "a dataset's name").or_else(invalid)?;
    let Some(found) = entry(conn, &page.id, SidebarPageEntryKind::Dataset, &name)? else {
        return Ok((json!({ "name": name, "state": SidebarPageDatasetState::NeverRan }), None));
    };
    let blob = found.dataset.as_ref().and_then(|d| d.last_good.as_ref()).map(|cut| cut.sha256.clone());
    Ok((dataset_view(&found, now), blob))
}

/// The page a bridge call or an action's run names, for the member viewing
/// it or a thread that sees it (lazy tools since TP-2; never a contact's
/// conversation, and one it may not see is as one not there): there and on
/// the sidebar (a draft or a hidden page runs nothing), with its live
/// version and title (for the call's provenance).
pub(crate) fn for_call(conn: &Connection, actor: &Actor, page: &SidebarPageId) -> R<SidebarPage> {
    if !matches!(actor, Actor::Member { .. } | Actor::Thread { .. }) {
        return not_allowed("a page's bridge calls as the member viewing it, or as a thread that sees it");
    }
    let caller = caller_of(conn, actor)?;
    match ctx::get::<SidebarPage>(conn, page.as_str())? {
        // A pin runs nothing: no bridge, ever.
        Some(found) if found.status == SidebarPageStatus::Pinned && !found.is_pin() && sees_page(conn, &caller, &found)? => Ok(found),
        _ => no_page(page),
    }
}

/// Where a publish (`sidebar_page.upsert`) lands, told by `upsert`'s own
/// rules before the hub checks it: the page it names there already (by
/// `page`, or by `slug` on the sidebar it names), with that page's project
/// and the actions it has now; else the project a new page goes in, with
/// none. `None` wherever the record refuses who sends it or where it lands
/// (a caller that makes no pages, an `id` chosen by any caller but a member
/// or the hub, a chosen `id` already taken by another row or a removed
/// one's marker, a page or a project it may not see, a slug it never names,
/// a move or a new slug asked of a publish): the hub checks nothing ahead
/// of such a publish, so the record's own refusal is all it hears, and no
/// preflight tells a sealed project from a missing one. The field checks
/// (`status`, `title`, `icon`, `actions`, `note`, a missing title or
/// bundle, the room on a sidebar, `MEMBER_PINS`), which tell nothing across
/// a wall, are left to the record alone.
pub(crate) fn publish_target(conn: &Connection, actor: &Actor, a: &SidebarPageUpsert) -> R<Option<crate::store::SidebarPagePublishTarget>> {
    // A refusal is the record's to say: here it is only "nothing ahead".
    fn or_none<T>(done: R<T>) -> R<Option<T>> {
        match done {
            Ok(done) => Ok(Some(done)),
            Err(Stop::No(_)) => Ok(None),
            Err(other) => Err(other),
        }
    }
    let Some(caller) = or_none(caller_of(conn, actor))? else { return Ok(None) };
    // A pin has no bundle or actions to check ahead: nothing to preflight.
    if a.deliverable.is_some() || a.wiki_page.is_some() {
        return Ok(None);
    }
    // Only a member or the hub chooses a new page's id: any other caller's
    // is refused up front (`setting::guard`, `CHOSEN_ID_REFUSED`), whatever
    // the publish names, before any row it names is read.
    if a.id.is_some() && !matches!(caller, Caller::Member) {
        return Ok(None);
    }
    let page = match &a.page {
        Some(_) if a.id.is_some() => return Ok(None),
        Some(id) => match or_none(page_for(conn, &caller, id))? {
            Some(page) if !page.is_pin() => page,
            _ => return Ok(None),
        },
        None => {
            let Some(scope) = or_none(scope_for(conn, &caller, a.project.as_ref(), a.home))? else { return Ok(None) };
            let Some(slug) = a.slug.as_deref().and_then(|slug| sidebar_page_slug(slug).ok()) else { return Ok(None) };
            match by_slug(conn, &sidebar_page_scope(scope.as_ref()), &slug)? {
                Some(_) if a.id.is_some() => return Ok(None),
                Some(found) if found.is_pin() => return Ok(None),
                Some(found) => found,
                None => {
                    // A member's or the hub's chosen id already taken, by a
                    // row there now or a removed one's marker, is refused as
                    // `Ctx::new_id` refuses it. Only a member reaches here
                    // with an id (above), so nothing is told across a wall.
                    if let Some(id) = &a.id {
                        if id_taken(conn, id)? {
                            return Ok(None);
                        }
                    }
                    return Ok(Some((scope, Vec::new())));
                }
            }
        }
    };
    // A publish never moves a page: `upsert` refuses one that would.
    if (a.home && page.project.is_some()) || a.project.as_ref().is_some_and(|p| Some(p) != page.project.as_ref()) {
        return Ok(None);
    }
    // Nor renames one: a slug it names is the page's own, or refused.
    if let Some(slug) = &a.slug {
        if sidebar_page_slug(slug).ok().as_deref() != Some(page.slug.as_str()) {
            return Ok(None);
        }
    }
    Ok(Some((page.project, page.actions)))
}

/// Whether a page's id is taken, by a page there now or a removed one's
/// marker: as `Ctx::new_id` reads it, so an id is never used for two rows.
fn id_taken(conn: &Connection, id: &SidebarPageId) -> R<bool> {
    use rusqlite::OptionalExtension;
    let sql = format!("SELECT 1 FROM {} WHERE id = ?", crate::schema::table(RowKind::SidebarPage));
    let taken: Option<i64> = conn.prepare_cached(&sql)?.query_row([id.as_str()], |row| row.get(0)).optional()?;
    Ok(taken.is_some())
}

/// Every blob a page there now or one of its entries names (bundles and
/// scripts of every version kept, the stock bundle each was made of, live
/// here once or not, datasets' last good content): what the hub may never
/// collect. A deleted page (and its entries) is gone from
/// the rows read here, so what it alone named is left to collect, once
/// past the hub's grace: a blob it shares with a page still there is kept
/// for that page.
pub(crate) fn blobs(conn: &Connection) -> R<std::collections::HashSet<String>> {
    let mut named = std::collections::HashSet::new();
    for page in ctx::list::<SidebarPage>(conn, "1", &[])? {
        named.insert(page.bundle_sha256.clone());
        named.extend(page.actions.iter().map(|a| a.script_sha256.clone()));
        named.extend(page.origin.iter().chain(page.versions.iter().filter_map(|version| version.origin.as_ref())).map(|origin| origin.base_sha256.clone()));
        for version in &page.versions {
            named.insert(version.bundle_sha256.clone());
            named.extend(version.actions.iter().map(|a| a.script_sha256.clone()));
        }
    }
    for entry in ctx::list::<SidebarPageEntry>(conn, "kind = ?", &[Sql::Text(SidebarPageEntryKind::Dataset.as_str().into())])? {
        if let Some(cut) = entry.dataset.and_then(|d| d.last_good) {
            named.insert(cut.sha256);
        }
    }
    named.remove("");
    Ok(named)
}

/// Whether a page `actor` sees already names a blob, as a bundle or script
/// of a version it keeps, or as the last good content of one of its
/// datasets: the one case a thread may hand the hub a hash without its
/// bytes. A page the caller does not see names nothing, so no thread learns
/// what a page across a wall holds.
pub(crate) fn names_blob(conn: &Connection, actor: &Actor, page: &SidebarPageId, blob: &str) -> R<bool> {
    let caller = match caller_of(conn, actor) {
        Ok(caller) => caller,
        Err(Stop::No(_)) => return Ok(false),
        Err(other) => return Err(other),
    };
    let found = match page_for(conn, &caller, page) {
        Ok(found) => found,
        Err(Stop::No(_)) => return Ok(false),
        Err(other) => return Err(other),
    };
    let in_versions = found.bundle_sha256 == blob
        || found.actions.iter().any(|a| a.script_sha256 == blob)
        || found.versions.iter().any(|v| v.bundle_sha256 == blob || v.actions.iter().any(|a| a.script_sha256 == blob));
    if in_versions {
        return Ok(true);
    }
    Ok(entries(conn, page, SidebarPageEntryKind::Dataset)?.into_iter().any(|e| e.dataset.and_then(|d| d.last_good).is_some_and(|cut| cut.sha256 == blob)))
}

#[cfg(test)]
mod tests {
    use super::prefix_range;

    /// Every string that begins with the prefix is in its range, and none
    /// that does not, by UTF-8 bytes as SQLite compares text.
    #[test]
    fn a_prefixs_range_holds_exactly_what_begins_with_it() {
        assert_eq!(prefix_range(""), None);
        assert_eq!(prefix_range("mem_1:__ls__:"), Some(("mem_1:__ls__:".into(), Some("mem_1:__ls__;".into()))));
        assert_eq!(prefix_range("a\u{D7FF}"), Some(("a\u{D7FF}".into(), Some("a\u{E000}".into()))));
        assert_eq!(prefix_range("a\u{10FFFF}"), Some(("a\u{10FFFF}".into(), Some("b".into()))));
        assert_eq!(prefix_range("\u{10FFFF}\u{10FFFF}"), Some(("\u{10FFFF}\u{10FFFF}".into(), None)));
        let within = |prefix: &str, key: &str| match prefix_range(prefix) {
            None => true,
            Some((from, to)) => key.as_bytes() >= from.as_bytes() && to.is_none_or(|to| key.as_bytes() < to.as_bytes()),
        };
        let prefixes = ["m:__ls__:", "m:__ls__", "m:", "a\u{7F}", "a\u{7FF}", "a\u{FFFF}", "a\u{D7FF}", "a\u{10FFFF}", "\u{10FFFF}"];
        let keys = [
            "m:__ls__:", "m:__ls__:a", "m:__ls__;", "m:__ls__;x", "m:__ls__", "m:__ls_:z", "m:__ls__:\u{10FFFF}", "m;", "m", "n:", "a\u{7F}", "a\u{80}", "a\u{7F}x",
            "a\u{7FF}\u{800}", "a\u{800}", "a\u{FFFF}z", "a\u{10000}", "a\u{D7FF}q", "a\u{E000}", "a\u{10FFFF}\u{10FFFF}", "b", "\u{10FFFF}", "\u{10FFFF}a", "",
        ];
        for prefix in prefixes {
            for key in keys {
                assert_eq!(within(prefix, key), key.starts_with(prefix), "{prefix:?} {key:?}");
            }
        }
    }
}
