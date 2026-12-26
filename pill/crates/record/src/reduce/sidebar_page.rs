//! `sidebar_page.*`: a page published (new, or a new version), renamed,
//! moved, reordered, hidden, brought back, deleted or reverted; a version
//! said ready or failed; a key of its store set; a dataset filled; and a
//! command its bridge sent, noted. Who may touch which page is
//! `crate::sidebar_page`'s rule; a page the caller may not see is refused
//! as not there.
//!
//! The hub keeps the bytes: a bundle, a script or a dataset reaches the
//! record only as the hash the hub keeps it under (`sha256:<hex>`), and
//! the record refuses one that still carries its bytes.
//!
//! A pinned deliverable (`deliverable`) is a View with no bundle, actions
//! or versions: pinned once per sidebar, only by a caller that sees the
//! deliverable, never across a sealed compartment's wall, never turned into
//! an HTML View (or back), and never retargeted. Unpinning it (`delete`)
//! removes the pin alone; the deliverable is left as it is.
//!
//! A pinned wiki doc (`wiki_page`) is a pin the same way, of a project's
//! wiki doc (never a contact's) on that project's own sidebar alone, by a
//! caller that reads the doc, never an archived one. It is apart from the
//! doc's prompt pin (`WikiPage::pinned`): pinning or unpinning it on the
//! sidebar never writes the doc, `rules` included.

use pill_proto::command::{AskRaise, OnOutcome, OutcomePark, OutcomeRank, OutcomeRename, OutcomeStatement};
use pill_proto::*;
use rusqlite::types::Value as Sql;
use serde_json::json;

use crate::ctx::{self, invalid, no, not_allowed, Ctx, R};
use crate::sidebar_page::{
    by_slug, caller_of, entries, entry, member_count_with_prefix, member_entries_with_prefix, member_entry, no_page, node_owners, on_sidebar, page_for, publisher_owns, scope_for, sees_page, speaks_for,
    Caller, MEMBER_STORE_MEMBERS_ONLY,
};

/// What a thread that published names: itself.
fn thread_of(actor: &Actor) -> Option<ThreadId> {
    match actor {
        Actor::Thread { thread } => Some(thread.clone()),
        _ => None,
    }
}

/// A rank after the last page of a sidebar.
fn last_rank(ctx: &Ctx, scope: &str) -> R<Rank> {
    let last: Option<String> = ctx.conn.query_row("SELECT MAX(rank) FROM r_sidebar_page WHERE gone = 0 AND scope = ?", [scope], |row| row.get(0))?;
    Ok(match last.and_then(|text| Rank::parse(&text).ok()) {
        Some(last) => Rank::after(&last),
        None => Rank::first(),
    })
}

/// Refused when a sidebar holds its most pages already.
fn room_on(ctx: &Ctx, scope: &str) -> R<()> {
    if ctx.count(RowKind::SidebarPage, "scope = ?", &[Sql::Text(scope.to_owned())])? >= SIDEBAR_PAGES_MOST {
        return invalid(format!("a sidebar holds at most {SIDEBAR_PAGES_MOST} pages, hidden ones too: delete or reuse one"));
    }
    Ok(())
}

/// Refused when another page of the sidebar has the slug.
fn slug_free(ctx: &Ctx, caller: &Caller, scope: &str, slug: &str, but: Option<&SidebarPageId>) -> R<()> {
    if let Some(other) = by_slug(ctx.conn, scope, slug)? {
        if Some(&other.id) != but {
            // A page the caller may not see is a slug taken, nothing more.
            if !sees_page(ctx.conn, caller, &other)? {
                return invalid(format!("another page there has the slug `{slug}`: choose another slug"));
            }
            return invalid(format!("another page there has the slug `{slug}`: publish to it (`page`), or choose another slug"));
        }
    }
    Ok(())
}

/// A bundle the hub keeps, as the command names it.
fn bundle_of(a: &SidebarPageUpsert) -> R<Option<String>> {
    if a.html.is_some() {
        return invalid("a page's `html` is kept by the hub, never the record: send it through the hub");
    }
    if a.bundle_sha256.is_empty() {
        return Ok(None);
    }
    if !sidebar_page_blob(&a.bundle_sha256) {
        return invalid("`bundle_sha256` names no bundle the hub keeps: send the page's `html`");
    }
    Ok(Some(a.bundle_sha256.clone()))
}

/// The status a publish sets: a draft or the sidebar, never hidden.
fn status_of(a: &SidebarPageUpsert) -> R<Option<SidebarPageStatus>> {
    match a.status {
        Some(SidebarPageStatus::Archived) => invalid("a page is hidden with `sidebar_page_archive`, not published hidden"),
        other => Ok(other),
    }
}

/// A version summary, with the oldest dropped past the most kept. The
/// last good version's summary is never dropped: a crashed page falls back
/// to it, and a bare revert brings it back. Nor is a stock View's base
/// version ([`SidebarPage::base_version`]): however many edits follow, the
/// stock View as shipped can be brought back.
fn push_version(page: &mut SidebarPage, version: SidebarPageVersion) {
    page.versions.push(version);
    let base = page.base_version();
    while page.versions.len() > SIDEBAR_PAGE_VERSIONS_KEPT {
        let Some(oldest) = page.versions.iter().position(|v| Some(v.version) != page.last_good_version && Some(v.version) != base) else { break };
        page.versions.remove(oldest);
    }
}

/// The refusal to an `expected_version` with no View's version to compare:
/// a View being made, or a pin.
const EXPECTED_VERSION_NAMES_A_VIEW: &str = "`expected_version` is compared with the View named by `page`: a new View or a pin has none";

/// The refusal to anyone but the hub naming a View's stock origin.
const ORIGIN_HUB_ONLY: &str = "a View's stock origin is the hub's alone to set: publish without `origin`";

/// A stock origin the hub sends, checked against what the View would be:
/// built in, its base the bundle it publishes, its slots said whole (never
/// a member's edited slots left in place under a stock label), and no
/// actions (a stock View never carries a script that runs on a node).
fn stock_origin(ctx: &Ctx, a: &SidebarPageUpsert, origin: &SidebarPageOrigin, bundle: &str, actions: &[SidebarPageAction]) -> R<SidebarPageOrigin> {
    if !matches!(ctx.actor, Actor::Hub) {
        return not_allowed(ORIGIN_HUB_ONLY);
    }
    sidebar_page_origin(origin).or_else(invalid)?;
    if a.contracts.is_none() {
        return invalid("a stock View's publish says its `contracts` whole, empty if it has none");
    }
    if !origin.is_built_in() {
        return invalid("a stock View is published built in: it forks on its first edit");
    }
    if origin.base_sha256 != bundle {
        return invalid("a stock View's `base_sha256` is the bundle it publishes");
    }
    if !actions.is_empty() {
        return invalid("a stock View carries no actions");
    }
    Ok(origin.clone())
}

/// A View's contract slots, as a publish says them (or as they are).
fn contracts_of(a: &SidebarPageUpsert, home: bool, had: &[ViewContractSlot]) -> R<Vec<ViewContractSlot>> {
    match &a.contracts {
        Some(slots) => sidebar_page_contracts(slots, home).or_else(invalid),
        None => Ok(had.to_vec()),
    }
}

/// The refusal to a thread that would pin a page on its own: a page an
/// agent suggested (`draft`) goes on the sidebar when the member says so.
const MEMBER_PINS: &str = "a suggested page goes on the sidebar when the member pins it: leave it a draft";

/// Whether the caller is a thread (an agent), not the member or the hub.
fn by_agent(actor: &Actor) -> bool {
    matches!(actor, Actor::Thread { .. })
}

fn published(ctx: &mut Ctx, page: &SidebarPage, created: bool) -> Output {
    ctx.emit(
        EventKind::SidebarPagePublished,
        ctx::row_ref(page),
        json!({ "page": page.id, "project": page.project, "slug": page.slug, "version": page.version, "status": page.status, "created": created, "by": ctx.actor }),
    );
    output(page, created)
}

fn output(page: &SidebarPage, created: bool) -> Output {
    Output::SidebarPage { id: page.id.clone(), project: page.project.clone(), slug: page.slug.clone(), version: page.version, status: page.status, created }
}

/// Whether the workspace asks the member before commands: then a page
/// sends nothing as itself, as its bridge sends no command then either.
fn asks_before_commands(ctx: &Ctx) -> R<bool> {
    let asks = ctx.get::<Workspace>(WORKSPACE_KEY)?.map(|w| w.asks_first).unwrap_or_default();
    Ok(matches!(asks, AsksFirst::Commands | AsksFirst::Everything))
}

/// The closures a publish approves by itself: each action on a node the
/// publisher owns, as `publisher_owns` holds it (the owner, or a thread of
/// theirs, the workspace asking nothing first). An action for another
/// member's node, or from a thread kept off the machine, waits for that
/// owner's `sidebar_page.action_approve`. So does one the page `had` that was
/// not approved: whoever publishes the page again with it did not write it,
/// and may not have read it.
fn approve_own(ctx: &mut Ctx, page: &mut SidebarPage, had: &[SidebarPageAction], actions: &[SidebarPageAction]) -> R<()> {
    let Some(member) = speaks_for(ctx.conn, &ctx.actor)? else { return Ok(()) };
    for action in actions {
        let Some(node) = &action.target_node else { continue };
        if action.closure_sha256.is_empty() {
            continue;
        }
        if had.iter().any(|was| was.closure_sha256 == action.closure_sha256 && was.target_node.as_ref() == Some(node)) {
            continue;
        }
        if publisher_owns(ctx, &ctx.actor, node)? {
            page.approve(SidebarPageApproval { closure_sha256: action.closure_sha256.clone(), node: node.clone(), by: member.clone(), at: ctx.now });
        }
    }
    Ok(())
}

pub(crate) fn upsert(ctx: &mut Ctx, a: &SidebarPageUpsert) -> R<Output> {
    // A stock origin is the hub's alone: refused before anything else is
    // looked at, whatever the publish names.
    if a.origin.is_some() && !matches!(ctx.actor, Actor::Hub) {
        return not_allowed(ORIGIN_HUB_ONLY);
    }
    // A file's `path` and the hash it must have are the hub's to read and
    // check before the record is told (`WayIn::read_sidebar_page_path`
    // reads the path into `html`, `sidebar_pages::prepare` checks the hash
    // and takes both off); never taken here, so none is kept in the log or
    // silently ignored.
    if a.path.is_some() || a.expected_sha256.is_some() {
        return invalid("a page's `path` and `expected_sha256` are read and checked by the hub, never the record: send it through the hub");
    }
    let caller = caller_of(ctx.conn, &ctx.actor)?;
    // Compared with a View named by `page` alone: said of anything else, it
    // is refused, never passed over.
    if a.expected_version.is_some() && (a.page.is_none() || a.deliverable.is_some() || a.wiki_page.is_some()) {
        return invalid(EXPECTED_VERSION_NAMES_A_VIEW);
    }
    if a.deliverable.is_some() && a.wiki_page.is_some() {
        return invalid("a pin names one target: a `deliverable` or a `wiki_page`, not both");
    }
    if let Some(deliverable) = &a.deliverable {
        return pin(ctx, &caller, a, deliverable);
    }
    if let Some(wiki) = &a.wiki_page {
        return pin_wiki(ctx, &caller, a, wiki);
    }
    let bundle = bundle_of(a)?;
    let status = status_of(a)?;
    let mut page = match &a.page {
        Some(id) => {
            if a.id.is_some() {
                return invalid("name the page to publish to (`page`), or a new page's `id`, not both");
            }
            page_for(ctx.conn, &caller, id)?
        }
        None => {
            let scope = scope_for(ctx.conn, &caller, a.project.as_ref(), a.home)?;
            let Some(slug) = &a.slug else {
                return invalid("a new page needs its `slug`; to publish to one there already, name it (`page`)");
            };
            let slug = sidebar_page_slug(slug).or_else(invalid)?;
            match by_slug(ctx.conn, &sidebar_page_scope(scope.as_ref()), &slug)? {
                Some(_) if a.id.is_some() => return no(Rejected::Exists { row: RowRef::new(RowKind::SidebarPage, slug) }),
                // A pin the caller may not see is a slug taken, nothing more.
                Some(found) if !sees_page(ctx.conn, &caller, &found)? => return invalid(format!("another page there has the slug `{slug}`: choose another slug")),
                // A stock View is never made over a View found by its slug
                // (a member's fork kept the default one): the hub names the
                // View it upgrades or resets by `page`.
                Some(_) if a.origin.is_some() => return invalid(format!("another page there has the slug `{slug}`: a stock View is made under a free slug, or names the View it upgrades (`page`)")),
                Some(found) => found,
                None => return create(ctx, a, scope, slug, bundle, status),
            }
        }
    };
    // Read at a version that is no longer live: whatever was published since
    // stays. A pin has no versions to compare.
    if a.expected_version.is_some() && page.is_pin() {
        return invalid(EXPECTED_VERSION_NAMES_A_VIEW);
    }
    if a.expected_version.is_some_and(|read| read != page.version) {
        return no(Rejected::Conflict { reason: format!("the page is at version {} now: read it again", page.version) });
    }
    // A pin stays a pin: no bundle, actions, contracts or origin on it, ever.
    if page.is_pin() && (bundle.is_some() || a.actions.is_some() || a.contracts.is_some() || a.origin.is_some()) {
        return invalid(if page.is_wiki_doc() { WIKI_PIN_CARRIES_NOTHING } else { PIN_CARRIES_NOTHING });
    }
    // Where it sits and what it is called change elsewhere.
    if (a.home && page.project.is_some()) || a.project.as_ref().is_some_and(|p| Some(p) != page.project.as_ref()) {
        return invalid("move a page to another sidebar with `sidebar_page_update_meta`");
    }
    if let Some(slug) = &a.slug {
        if sidebar_page_slug(slug).or_else(invalid)? != page.slug {
            return invalid("change a page's slug with `sidebar_page_update_meta`");
        }
    }
    let before = page.clone();
    if let Some(title) = &a.title {
        page.title = sidebar_page_title(title).or_else(invalid)?;
    }
    if let Some(icon) = &a.icon {
        page.icon = sidebar_page_icon(icon).or_else(invalid)?;
    }
    if let Some(layout) = a.layout {
        page.layout = layout;
    }
    if let Some(status) = status {
        if status == SidebarPageStatus::Pinned && before.status != SidebarPageStatus::Pinned {
            // An archived wiki doc's pin is never put back, by any path.
            if wiki_doc_archived(ctx, &before)? {
                return invalid(WIKI_ARCHIVED);
            }
            if by_agent(&ctx.actor) && (before.status == SidebarPageStatus::Draft || !before.ever_pinned) {
                return invalid(MEMBER_PINS);
            }
            if !by_agent(&ctx.actor) {
                page.ever_pinned = true;
            }
        }
        page.status = status;
    }
    let actions = match &a.actions {
        Some(actions) => sidebar_page_actions(actions).or_else(invalid)?,
        None => page.actions.clone(),
    };
    let bundle = bundle.unwrap_or_else(|| page.bundle_sha256.clone());
    let contracts = contracts_of(a, page.project.is_none(), &page.contracts)?;
    let note = sidebar_page_note(a.note.as_deref()).or_else(invalid)?;
    let content_changed = bundle != page.bundle_sha256 || actions != page.actions || contracts != page.contracts;
    // A stock View's lineage: the hub alone sends one (a stock upgrade, or
    // the stock View made again), only onto a View of the same template;
    // anyone's first edit of a built-in View forks it (copy on write),
    // its lineage kept; an edit of its title, icon, layout or status alone
    // leaves it built in.
    let origin = match &a.origin {
        Some(sent) => {
            let sent = stock_origin(ctx, a, sent, &bundle, &actions)?;
            match &page.origin {
                Some(had) if had.template_id == sent.template_id => Some(sent),
                Some(_) => return invalid("a stock View's template never changes: make the other template's View as its own"),
                None => return invalid("a custom View never becomes a stock one"),
            }
        }
        None => match &page.origin {
            Some(had) if had.is_built_in() && content_changed => Some(had.forked()),
            other => other.clone(),
        },
    };
    let new_version = content_changed || origin != page.origin;
    page.origin = origin;
    if new_version {
        if actions != page.actions {
            approve_own(ctx, &mut page, &before.actions, &actions)?;
        }
        page.version += 1;
        page.bundle_sha256 = bundle.clone();
        page.actions = actions.clone();
        page.contracts = contracts.clone();
        page.kit_version = SIDEBAR_PAGE_KIT_VERSION;
        let version = SidebarPageVersion {
            version: page.version,
            bundle_sha256: bundle,
            actions,
            at: ctx.now,
            by_thread: thread_of(&ctx.actor),
            note,
            reverted_from: None,
            contracts,
            origin_state: page.origin.as_ref().map(|o| o.state),
        };
        push_version(&mut page, version);
    }
    // Nothing new: nothing written, and nobody told again.
    if page == before {
        return Ok(output(&page, false));
    }
    page.updated_at = ctx.now;
    ctx.put(&mut page)?;
    if new_version {
        return Ok(published(ctx, &page, false));
    }
    ctx.emit(
        EventKind::SidebarPageUpdated,
        ctx::row_ref(&page),
        json!({ "page": page.id, "project": page.project, "from_project": page.project, "slug": page.slug, "by": ctx.actor }),
    );
    Ok(output(&page, false))
}

/// The refusal to a bundle or actions sent with, or onto, a pin.
const PIN_CARRIES_NOTHING: &str = "a pinned deliverable carries no `html` or `actions`: unpin it, and publish a View of its own";

/// The refusal to a bundle or actions sent with, or onto, a wiki doc's pin.
const WIKI_PIN_CARRIES_NOTHING: &str = "a pinned wiki doc carries no `html` or `actions`: unpin it, and publish a View of its own";

/// The refusal to a View's own verb on a pin.
fn pin_refuses<T>(page: &SidebarPage, what: &str) -> R<T> {
    if page.is_wiki_doc() {
        return invalid(format!("a pinned wiki doc does not support {what}: open the wiki doc"));
    }
    invalid(format!("a pinned deliverable does not support {what}: open the deliverable"))
}

/// Whether a project sits in a sealed compartment.
fn sealed(ctx: &Ctx, project: &ProjectId) -> R<bool> {
    let Some(found) = ctx.get::<Project>(project.as_str())? else { return Ok(false) };
    let Some(compartment) = &found.compartment else { return Ok(false) };
    Ok(ctx.get::<Compartment>(compartment.as_str())?.is_some_and(|c| c.sealed))
}

/// Whether a deliverable (of `of`, a project or none) may be pinned on the
/// sidebar of `target`: its own always; across sidebars, never out of a
/// sealed compartment nor into one.
fn may_sit_on(ctx: &Ctx, of: Option<&ProjectId>, target: Option<&ProjectId>) -> R<()> {
    if of == target {
        return Ok(());
    }
    if let Some(own) = of {
        if sealed(ctx, own)? {
            return invalid("a deliverable in a sealed compartment can only be pinned to its own project's sidebar");
        }
    }
    if let Some(target) = target {
        if sealed(ctx, target)? {
            return invalid("cannot pin or move an external deliverable into a sealed compartment's sidebar");
        }
    }
    Ok(())
}

/// The pin of a deliverable on one sidebar, if it has one there.
fn pinned_on(ctx: &Ctx, scope: &str, deliverable: &DeliverableId) -> R<Option<SidebarPage>> {
    Ok(on_sidebar(ctx.conn, scope)?.into_iter().find(|p| p.deliverable.as_ref() == Some(deliverable)))
}

/// A label as its sender may say it: an agent's held to the sidebar's
/// length (as the hub holds it), the member's to the record's.
fn label_of(actor: &Actor, title: &str) -> R<String> {
    if by_agent(actor) {
        sidebar_page_label(title).or_else(invalid)
    } else {
        sidebar_page_title(title).or_else(invalid)
    }
}

/// `sidebar_page.upsert` with `deliverable`: pin it, or say again what its
/// pin there wears (one pin per sidebar: the same deliverable pinned again
/// is that pin).
fn pin(ctx: &mut Ctx, caller: &Caller, a: &SidebarPageUpsert, deliverable: &DeliverableId) -> R<Output> {
    if a.origin.is_some() {
        return invalid(PIN_CARRIES_NOTHING);
    }
    if a.html.is_some() || !a.bundle_sha256.is_empty() || a.actions.as_ref().is_some_and(|actions| !actions.is_empty()) || a.contracts.as_ref().is_some_and(|c| !c.is_empty()) {
        return invalid(PIN_CARRIES_NOTHING);
    }
    let status = status_of(a)?;
    let page = match &a.page {
        Some(id) => {
            if a.id.is_some() {
                return invalid("name the page to publish to (`page`), or a new page's `id`, not both");
            }
            let page = page_for(ctx.conn, caller, id)?;
            if page.deliverable.as_ref() != Some(deliverable) {
                return match page.deliverable {
                    None if page.is_wiki_doc() => invalid("a pinned wiki doc never becomes a pinned deliverable: pin it as its own"),
                    None => invalid("an HTML View never becomes a pinned deliverable: pin it as its own"),
                    Some(_) => invalid("a pin's deliverable never changes: pin the other one as its own"),
                };
            }
            page
        }
        None => {
            let del = crate::reduce::deliverable::visible_to(ctx.conn, &ctx.actor, deliverable)?;
            let scope = scope_for(ctx.conn, caller, a.project.as_ref(), a.home)?;
            let column = sidebar_page_scope(scope.as_ref());
            match pinned_on(ctx, &column, deliverable)? {
                Some(found) if a.id.is_some() => return no(Rejected::Exists { row: RowRef::new(RowKind::SidebarPage, found.id.to_string()) }),
                Some(found) => found,
                None => return pin_create(ctx, caller, a, &del, scope, status),
            }
        }
    };
    if (a.home && page.project.is_some()) || a.project.as_ref().is_some_and(|p| Some(p) != page.project.as_ref()) {
        return invalid("move a page to another sidebar with `sidebar_page_update_meta`");
    }
    if let Some(slug) = &a.slug {
        if sidebar_page_slug(slug).or_else(invalid)? != page.slug {
            return invalid("change a page's slug with `sidebar_page_update_meta`");
        }
    }
    let mut page = page;
    let before = page.clone();
    if let Some(title) = &a.title {
        page.title = label_of(&ctx.actor, title)?;
    }
    if let Some(icon) = &a.icon {
        page.icon = sidebar_page_icon(icon).or_else(invalid)?;
    }
    if let Some(layout) = a.layout {
        page.layout = layout;
    }
    // The member pinning it again puts it back on the sidebar.
    let status = status.or_else(|| (!by_agent(&ctx.actor) && before.status != SidebarPageStatus::Pinned).then_some(SidebarPageStatus::Pinned));
    if let Some(status) = status {
        if status == SidebarPageStatus::Pinned && before.status != SidebarPageStatus::Pinned {
            if by_agent(&ctx.actor) && (before.status == SidebarPageStatus::Draft || !before.ever_pinned) {
                return invalid(MEMBER_PINS);
            }
            if !by_agent(&ctx.actor) {
                page.ever_pinned = true;
            }
        }
        page.status = status;
    }
    if page == before {
        return Ok(output(&page, false));
    }
    page.updated_at = ctx.now;
    ctx.put(&mut page)?;
    ctx.emit(
        EventKind::SidebarPageUpdated,
        ctx::row_ref(&page),
        json!({ "page": page.id, "project": page.project, "from_project": page.project, "slug": page.slug, "deliverable": page.deliverable, "by": ctx.actor }),
    );
    Ok(output(&page, false))
}

/// The refusal to a wiki doc pinned, or moved, off its own project's sidebar.
const WIKI_PIN_STAYS: &str = "a wiki doc is pinned to its own project's sidebar alone";

/// The pin of a wiki doc on one sidebar, if it has one there.
fn wiki_pinned_on(ctx: &Ctx, scope: &str, wiki: &WikiPageId) -> R<Option<SidebarPage>> {
    Ok(on_sidebar(ctx.conn, scope)?.into_iter().find(|p| p.wiki_page.as_ref() == Some(wiki)))
}

/// A project's wiki doc the caller reads, by its id: a contact's doc, one
/// of a project it may not see, or none, refused as not there (the member
/// is told a contact's doc pins nowhere).
fn wiki_doc_for(ctx: &Ctx, caller: &Caller, wiki: &WikiPageId) -> R<(WikiPage, ProjectId)> {
    let missing = || no(Rejected::not_found(RowRef::new(RowKind::WikiPage, wiki.to_string())));
    let Some(found) = ctx.get::<WikiPage>(wiki.as_str())? else { return missing() };
    let project = match (&found.project, &found.contact) {
        (Some(project), None) => project.clone(),
        _ if matches!(caller, Caller::Member) => return invalid("only a project's wiki doc is pinned, to that project's sidebar: a contact's wiki doc pins nowhere"),
        _ => return missing(),
    };
    // Seen as its sidebar is, and read as `wiki.read` reads it.
    if !crate::sidebar_page::sees(ctx.conn, caller, Some(&project))? || crate::wiki::scope_to_read(ctx.conn, &ctx.actor, Some(&project), None).is_err() {
        return missing();
    }
    Ok((found, project))
}

/// `sidebar_page.upsert` with `wiki_page`: pin a project's wiki doc to its
/// own project's sidebar, or say again what its pin there wears (one pin
/// per sidebar: the same doc pinned again is that pin). Never writes the
/// doc: its prompt pin (`WikiPage::pinned`) stays as it is.
fn pin_wiki(ctx: &mut Ctx, caller: &Caller, a: &SidebarPageUpsert, wiki: &WikiPageId) -> R<Output> {
    if a.origin.is_some() || a.html.is_some() || !a.bundle_sha256.is_empty() || a.actions.as_ref().is_some_and(|actions| !actions.is_empty()) || a.contracts.as_ref().is_some_and(|c| !c.is_empty()) {
        return invalid(WIKI_PIN_CARRIES_NOTHING);
    }
    let status = status_of(a)?;
    let page = match &a.page {
        Some(id) => {
            if a.id.is_some() {
                return invalid("name the page to publish to (`page`), or a new page's `id`, not both");
            }
            let page = page_for(ctx.conn, caller, id)?;
            if page.wiki_page.as_ref() != Some(wiki) {
                return match (&page.wiki_page, &page.deliverable) {
                    (None, Some(_)) => invalid("a pinned deliverable never becomes a pinned wiki doc: pin it as its own"),
                    (None, None) => invalid("an HTML View never becomes a pinned wiki doc: pin it as its own"),
                    (Some(_), _) => invalid("a pin's wiki doc never changes: pin the other one as its own"),
                };
            }
            page
        }
        None => {
            let (doc, own) = wiki_doc_for(ctx, caller, wiki)?;
            // Its own project's sidebar: named, or left out for it.
            if a.home || a.project.as_ref().is_some_and(|p| p != &own) {
                return invalid(WIKI_PIN_STAYS);
            }
            let scope = scope_for(ctx.conn, caller, Some(&own), false)?;
            let column = sidebar_page_scope(scope.as_ref());
            match wiki_pinned_on(ctx, &column, wiki)? {
                Some(found) if a.id.is_some() => return no(Rejected::Exists { row: RowRef::new(RowKind::SidebarPage, found.id.to_string()) }),
                Some(found) => found,
                None => return pin_wiki_create(ctx, caller, a, &doc, own, status),
            }
        }
    };
    if a.home || a.project.as_ref().is_some_and(|p| Some(p) != page.project.as_ref()) {
        return invalid(WIKI_PIN_STAYS);
    }
    if let Some(slug) = &a.slug {
        if sidebar_page_slug(slug).or_else(invalid)? != page.slug {
            return invalid("change a page's slug with `sidebar_page_update_meta`");
        }
    }
    let mut page = page;
    let before = page.clone();
    if let Some(title) = &a.title {
        page.title = label_of(&ctx.actor, title)?;
    }
    if let Some(icon) = &a.icon {
        page.icon = sidebar_page_icon(icon).or_else(invalid)?;
    }
    if let Some(layout) = a.layout {
        page.layout = layout;
    }
    // The member pinning it again puts it back on the sidebar; an archived
    // doc is never put back (its pin is still unpinned, by `delete`).
    let status = status.or_else(|| (!by_agent(&ctx.actor) && before.status != SidebarPageStatus::Pinned).then_some(SidebarPageStatus::Pinned));
    if let Some(status) = status {
        if status == SidebarPageStatus::Pinned && before.status != SidebarPageStatus::Pinned {
            if wiki_doc_archived(ctx, &before)? {
                return invalid(WIKI_ARCHIVED);
            }
            if by_agent(&ctx.actor) && (before.status == SidebarPageStatus::Draft || !before.ever_pinned) {
                return invalid(MEMBER_PINS);
            }
            if !by_agent(&ctx.actor) {
                page.ever_pinned = true;
            }
        }
        page.status = status;
    }
    if page == before {
        return Ok(output(&page, false));
    }
    page.updated_at = ctx.now;
    ctx.put(&mut page)?;
    ctx.emit(
        EventKind::SidebarPageUpdated,
        ctx::row_ref(&page),
        json!({ "page": page.id, "project": page.project, "from_project": page.project, "slug": page.slug, "wiki_page": page.wiki_page, "by": ctx.actor }),
    );
    Ok(output(&page, false))
}

/// A wiki doc renamed (`wiki.write`): its pin on its own project's sidebar
/// (pinned, suggested or hidden) wears the new title, when it still wears
/// the one the old title gave it (`sidebar_page_wiki_title`). A label of
/// its own, said on `upsert` (`title`) or `update_meta`, is the member's
/// and kept as it is.
pub(crate) fn sync_wiki_pin_title(ctx: &mut Ctx, project: &ProjectId, wiki: &WikiPageId, old_title: &str, new_title: &str) -> R<()> {
    let old_default = sidebar_page_wiki_title(old_title);
    let new_default = sidebar_page_wiki_title(new_title);
    if old_default == new_default {
        return Ok(());
    }
    let Some(mut pin) = wiki_pinned_on(ctx, &sidebar_page_scope(Some(project)), wiki)? else { return Ok(()) };
    if pin.title != old_default {
        return Ok(());
    }
    pin.title = new_default;
    pin.updated_at = ctx.now;
    ctx.put(&mut pin)?;
    ctx.emit(
        EventKind::SidebarPageUpdated,
        ctx::row_ref(&pin),
        json!({ "page": pin.id, "project": pin.project, "from_project": pin.project, "slug": pin.slug, "wiki_page": pin.wiki_page, "by": ctx.actor }),
    );
    Ok(())
}

/// The refusal to pinning an archived wiki doc.
const WIKI_ARCHIVED: &str = "cannot pin an archived wiki doc: unarchive it first";

/// Whether a page pins a wiki doc that is archived now: its pin is never
/// put back on the sidebar (`pin_wiki`, a plain publish naming it, or
/// `unarchive`), only unpinned.
fn wiki_doc_archived(ctx: &Ctx, page: &SidebarPage) -> R<bool> {
    let Some(wiki) = &page.wiki_page else { return Ok(false) };
    Ok(ctx.get::<WikiPage>(wiki.as_str())?.is_some_and(|doc| doc.archived))
}

/// A new pin of a wiki doc: its title from the doc's, the `book-open` icon
/// and a `wk-` slug of the doc's own, when not said.
fn pin_wiki_create(ctx: &mut Ctx, caller: &Caller, a: &SidebarPageUpsert, doc: &WikiPage, project: ProjectId, status: Option<SidebarPageStatus>) -> R<Output> {
    if doc.archived {
        return invalid(WIKI_ARCHIVED);
    }
    let scope = sidebar_page_scope(Some(&project));
    let title = match &a.title {
        Some(title) => label_of(&ctx.actor, title)?,
        None => sidebar_page_wiki_title(&doc.title),
    };
    let icon = match &a.icon {
        Some(icon) => sidebar_page_icon(icon).or_else(invalid)?,
        None => SIDEBAR_PAGE_WIKI_ICON.to_owned(),
    };
    let slug = match &a.slug {
        Some(slug) => {
            let slug = sidebar_page_slug(slug).or_else(invalid)?;
            slug_free(ctx, caller, &scope, &slug, None)?;
            slug
        }
        None => {
            let base = sidebar_page_slug_of(&format!("wk {}", doc.slug)).unwrap_or_else(|| "wk".to_owned());
            free_slug_from(ctx, &scope, &base)?
        }
    };
    room_on(ctx, &scope)?;
    let id: SidebarPageId = ctx.new_id(RowKind::SidebarPage, &a.id)?;
    let rank = last_rank(ctx, &scope)?;
    let status = status.unwrap_or_default();
    let mut page = SidebarPage {
        id,
        project: Some(project),
        deliverable: None,
        wiki_page: Some(doc.id.clone()),
        slug,
        title,
        icon,
        layout: a.layout.unwrap_or_default(),
        rank,
        status,
        ever_pinned: status != SidebarPageStatus::Draft,
        version: 1,
        last_good_version: None,
        bundle_sha256: String::new(),
        kit_version: 0,
        actions: Vec::new(),
        created_by_thread: thread_of(&ctx.actor),
        created_at: ctx.now,
        updated_at: ctx.now,
        versions: Vec::new(),
        approved: Vec::new(),
        origin: None,
        contracts: Vec::new(),
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut page)?;
    ctx.emit(
        EventKind::SidebarPagePublished,
        ctx::row_ref(&page),
        json!({ "page": page.id, "project": page.project, "slug": page.slug, "version": page.version, "status": page.status, "created": true, "wiki_page": page.wiki_page, "by": ctx.actor }),
    );
    Ok(output(&page, true))
}

/// Whether a pin of a deliverable of `of` (none: outside projects) on the
/// sidebar of `on` (none: Home) is seen there by fewer callers than the
/// sidebar is: on Home always, or on another project's sidebar.
fn pin_narrower(of: Option<&ProjectId>, on: Option<&ProjectId>) -> bool {
    on.is_none() || of != on
}

/// A pin's slug its deliverable's name never shows through, so no guess at
/// a name-made slug tells that the deliverable is there.
fn pin_opaque_slug(deliverable: &DeliverableId) -> String {
    let mut slug = format!("del-{}", deliverable.as_str().trim_start_matches("del_").to_ascii_lowercase());
    slug.truncate(SIDEBAR_PAGE_SLUG_MOST);
    slug
}

/// `base`, or the first of `base-2`, `base-3`... free on `scope`.
fn free_slug_from(ctx: &Ctx, scope: &str, base: &str) -> R<String> {
    let mut n = 1;
    loop {
        let slug = sidebar_page_slug_numbered(base, n);
        if by_slug(ctx.conn, scope, &slug)?.is_none() {
            return Ok(slug);
        }
        n += 1;
    }
}

/// A new pin: its label, slug and icon from the deliverable when not said.
fn pin_create(ctx: &mut Ctx, caller: &Caller, a: &SidebarPageUpsert, del: &Deliverable, project: Option<ProjectId>, status: Option<SidebarPageStatus>) -> R<Output> {
    if del.archived {
        return invalid("cannot pin an archived deliverable: restore it first");
    }
    may_sit_on(ctx, del.project.as_ref(), project.as_ref())?;
    let scope = sidebar_page_scope(project.as_ref());
    let title = match &a.title {
        Some(title) => label_of(&ctx.actor, title)?,
        None => sidebar_page_pin_title(&del.name),
    };
    let icon = match &a.icon {
        Some(icon) => sidebar_page_icon(icon).or_else(invalid)?,
        None => sidebar_page_pin_icon(&del.media_type, &del.name, &del.source).to_owned(),
    };
    let slug = match &a.slug {
        Some(slug) => {
            let slug = sidebar_page_slug(slug).or_else(invalid)?;
            slug_free(ctx, caller, &scope, &slug, None)?;
            slug
        }
        None => {
            // A pin on Home, or one of another project's deliverable, gets a
            // slug its name never shows through, so no guess at a slug from
            // a project thread tells that the deliverable is there.
            let base = if pin_narrower(del.project.as_ref(), project.as_ref()) {
                pin_opaque_slug(&del.id)
            } else {
                sidebar_page_slug_of(&title).or_else(|| sidebar_page_slug_of(&del.name)).unwrap_or_else(|| pin_opaque_slug(&del.id))
            };
            free_slug_from(ctx, &scope, &base)?
        }
    };
    room_on(ctx, &scope)?;
    let id: SidebarPageId = ctx.new_id(RowKind::SidebarPage, &a.id)?;
    let rank = last_rank(ctx, &scope)?;
    let status = status.unwrap_or_default();
    let mut page = SidebarPage {
        id,
        project,
        deliverable: Some(del.id.clone()),
        wiki_page: None,
        slug,
        title,
        icon,
        layout: a.layout.unwrap_or_default(),
        rank,
        status,
        ever_pinned: status != SidebarPageStatus::Draft,
        version: 1,
        last_good_version: None,
        bundle_sha256: String::new(),
        kit_version: 0,
        actions: Vec::new(),
        created_by_thread: thread_of(&ctx.actor),
        created_at: ctx.now,
        updated_at: ctx.now,
        versions: Vec::new(),
        approved: Vec::new(),
        origin: None,
        contracts: Vec::new(),
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    ctx.put(&mut page)?;
    ctx.emit(
        EventKind::SidebarPagePublished,
        ctx::row_ref(&page),
        json!({ "page": page.id, "project": page.project, "slug": page.slug, "version": page.version, "status": page.status, "created": true, "deliverable": page.deliverable, "by": ctx.actor }),
    );
    Ok(output(&page, true))
}

fn create(ctx: &mut Ctx, a: &SidebarPageUpsert, project: Option<ProjectId>, slug: String, bundle: Option<String>, status: Option<SidebarPageStatus>) -> R<Output> {
    let Some(bundle) = bundle else {
        return invalid("a new page needs its `html`: one pre-bundled `index.html`");
    };
    let Some(title) = &a.title else {
        return invalid("a new page needs its `title`: the sidebar label, at most 24 characters");
    };
    let title = sidebar_page_title(title).or_else(invalid)?;
    let icon = match &a.icon {
        Some(icon) => sidebar_page_icon(icon).or_else(invalid)?,
        None => SIDEBAR_PAGE_ICON_DEFAULT.to_owned(),
    };
    let actions = sidebar_page_actions(a.actions.as_deref().unwrap_or_default()).or_else(invalid)?;
    let contracts = contracts_of(a, project.is_none(), &[])?;
    // Built in only as the hub makes it, of the stock bundle it ships.
    let origin = match &a.origin {
        Some(sent) => Some(stock_origin(ctx, a, sent, &bundle, &actions)?),
        None => None,
    };
    let origin_state = origin.as_ref().map(|o| o.state);
    let note = sidebar_page_note(a.note.as_deref()).or_else(invalid)?;
    let scope = sidebar_page_scope(project.as_ref());
    room_on(ctx, &scope)?;
    // A member's or the hub's chosen id alone (`CHOSEN_ID_REFUSED`).
    let id: SidebarPageId = ctx.new_id(RowKind::SidebarPage, &a.id)?;
    let rank = last_rank(ctx, &scope)?;
    let by_thread = thread_of(&ctx.actor);
    let mut page = SidebarPage {
        id,
        project,
        deliverable: None,
        wiki_page: None,
        slug,
        title,
        icon,
        layout: a.layout.unwrap_or_default(),
        rank,
        status: status.unwrap_or_default(),
        ever_pinned: status.unwrap_or_default() != SidebarPageStatus::Draft,
        version: 1,
        last_good_version: None,
        bundle_sha256: bundle.clone(),
        kit_version: SIDEBAR_PAGE_KIT_VERSION,
        actions: actions.clone(),
        created_by_thread: by_thread.clone(),
        created_at: ctx.now,
        updated_at: ctx.now,
        versions: vec![SidebarPageVersion { version: 1, bundle_sha256: bundle, actions: actions.clone(), at: ctx.now, by_thread, note, reverted_from: None, contracts: contracts.clone(), origin_state }],
        approved: Vec::new(),
        origin,
        contracts,
        rev: Revision::ZERO,
        created_rev: Revision::ZERO,
    };
    approve_own(ctx, &mut page, &[], &actions)?;
    ctx.put(&mut page)?;
    Ok(published(ctx, &page, true))
}

pub(crate) fn update_meta(ctx: &mut Ctx, a: &SidebarPageUpdateMeta) -> R<Output> {
    let caller = caller_of(ctx.conn, &ctx.actor)?;
    let mut page = page_for(ctx.conn, &caller, &a.page)?;
    let before = page.clone();
    if let Some(title) = &a.title {
        page.title = sidebar_page_title(title).or_else(invalid)?;
    }
    if let Some(icon) = &a.icon {
        page.icon = sidebar_page_icon(icon).or_else(invalid)?;
    }
    if let Some(layout) = a.layout {
        page.layout = layout;
    }
    if let Some(slug) = &a.slug {
        page.slug = sidebar_page_slug(slug).or_else(invalid)?;
    }
    // Moved to another sidebar: one the caller may see, at its end.
    if a.home || a.project.is_some() {
        let target = scope_for(ctx.conn, &caller, a.project.as_ref(), a.home)?;
        if target != page.project {
            // A wiki doc's pin sits on its own project's sidebar alone.
            if page.is_wiki_doc() {
                return invalid(WIKI_PIN_STAYS);
            }
            let scope = sidebar_page_scope(target.as_ref());
            // A pin moves only where its deliverable may sit, and once a sidebar.
            if let Some(deliverable) = &page.deliverable {
                // One whose deliverable is gone stays where it is sealed in.
                let of = match ctx.get::<Deliverable>(deliverable.as_str())? {
                    Some(found) => found.project,
                    None => page.project.clone(),
                };
                may_sit_on(ctx, of.as_ref(), target.as_ref())?;
                if pinned_on(ctx, &scope, deliverable)?.is_some() {
                    return invalid("that deliverable is already pinned on that sidebar");
                }
                // Moved where fewer see its deliverable than the sidebar: a
                // slug its name never shows through, as if pinned there,
                // unless the call names one.
                if a.slug.is_none() && pin_narrower(of.as_ref(), target.as_ref()) {
                    page.slug = free_slug_from(ctx, &scope, &pin_opaque_slug(deliverable))?;
                }
            }
            // Home has no project store for a slot to fall back to.
            if target.is_none() {
                sidebar_page_contracts(&page.contracts, true).or_else(invalid)?;
            }
            room_on(ctx, &scope)?;
            page.project = target;
            page.rank = last_rank(ctx, &scope)?;
        }
    }
    let scope = page.scope();
    slug_free(ctx, &caller, &scope, &page.slug, Some(&page.id))?;
    // Reordered: just before or after another page of its sidebar.
    if a.before.is_some() || a.after.is_some() {
        if a.before.is_some() && a.after.is_some() {
            return invalid("put the page `before` one page or `after` one, not both");
        }
        // Only the pages the caller sees: one hidden from it is not there.
        let mut others = Vec::new();
        for p in on_sidebar(ctx.conn, &scope)? {
            if p.id != page.id && sees_page(ctx.conn, &caller, &p)? {
                others.push(p);
            }
        }
        let named = a.before.as_ref().or(a.after.as_ref()).expect("one of them, checked above");
        let Some(at) = others.iter().position(|p| &p.id == named) else {
            return no_page(named);
        };
        page.rank = if a.before.is_some() {
            Rank::between(at.checked_sub(1).map(|i| &others[i].rank), Some(&others[at].rank))
        } else {
            Rank::between(Some(&others[at].rank), others.get(at + 1).map(|p| &p.rank))
        };
    }
    if page == before {
        return Ok(output(&page, false));
    }
    page.updated_at = ctx.now;
    ctx.put(&mut page)?;
    // Its entries go with it.
    if page.project != before.project {
        for kind in [SidebarPageEntryKind::Store, SidebarPageEntryKind::MemberStore, SidebarPageEntryKind::Dataset, SidebarPageEntryKind::Diagnostics] {
            for mut moved in entries(ctx.conn, &page.id, kind)? {
                moved.project = page.project.clone();
                ctx.put(&mut moved)?;
            }
        }
    }
    ctx.emit(
        EventKind::SidebarPageUpdated,
        ctx::row_ref(&page),
        json!({ "page": page.id, "project": page.project, "from_project": before.project, "slug": page.slug, "by": ctx.actor }),
    );
    Ok(output(&page, false))
}

pub(crate) fn archive(ctx: &mut Ctx, a: &SidebarPageOn, archived: bool) -> R<Output> {
    let caller = caller_of(ctx.conn, &ctx.actor)?;
    let mut page = page_for(ctx.conn, &caller, &a.page)?;
    let status = if archived { SidebarPageStatus::Archived } else { SidebarPageStatus::Pinned };
    if page.status == status {
        return Ok(output(&page, false));
    }
    if !archived && by_agent(&ctx.actor) && (page.status == SidebarPageStatus::Draft || !page.ever_pinned) {
        return invalid(MEMBER_PINS);
    }
    // An archived wiki doc's pin is never put back on the sidebar.
    if !archived && wiki_doc_archived(ctx, &page)? {
        return invalid(WIKI_ARCHIVED);
    }
    if !archived && !by_agent(&ctx.actor) {
        page.ever_pinned = true;
    }
    page.status = status;
    page.updated_at = ctx.now;
    ctx.put(&mut page)?;
    ctx.emit(EventKind::SidebarPageArchived, ctx::row_ref(&page), json!({ "page": page.id, "project": page.project, "archived": archived, "by": ctx.actor }));
    Ok(output(&page, false))
}

pub(crate) fn delete(ctx: &mut Ctx, a: &SidebarPageOn) -> R<Output> {
    let caller = caller_of(ctx.conn, &ctx.actor)?;
    let page = page_for(ctx.conn, &caller, &a.page)?;
    // Every member's own store of it goes too.
    for kind in [SidebarPageEntryKind::Store, SidebarPageEntryKind::MemberStore, SidebarPageEntryKind::Dataset, SidebarPageEntryKind::Diagnostics] {
        for gone in entries(ctx.conn, &page.id, kind)? {
            ctx.remove(RowKind::SidebarPageEntry, gone.id.as_str())?;
        }
    }
    // Its open asks go with it, every member's: nobody is left to read
    // their answers. Each keeps where it was raised (`derive::ask_place`).
    for mut open in open_asks_of(ctx, &page.id, None)? {
        crate::hub::withdraw_ask(ctx, &mut open, "its view was deleted", None)?;
    }
    ctx.remove(RowKind::SidebarPage, page.id.as_str())?;
    ctx.emit(EventKind::SidebarPageDeleted, ctx::row_ref(&page), json!({ "page": page.id, "project": page.project, "slug": page.slug, "by": ctx.actor }));
    Ok(Output::Done)
}

pub(crate) fn revert(ctx: &mut Ctx, a: &SidebarPageRevert) -> R<Output> {
    let caller = caller_of(ctx.conn, &ctx.actor)?;
    let mut page = page_for(ctx.conn, &caller, &a.page)?;
    if page.is_pin() {
        return pin_refuses(&page, "versions to bring back");
    }
    let Some(to) = a.version.or(page.last_good_version) else {
        return invalid("the page has no last good version yet: name the `version` to bring back");
    };
    if to == page.version {
        return invalid(format!("version {to} is live already"));
    }
    let Some(kept) = page.kept(to).cloned() else {
        return invalid(format!("version {to} of the page is not kept: its newest {SIDEBAR_PAGE_VERSIONS_KEPT} are"));
    };
    // A version brought back to Home keeps no slot that falls back to a
    // project store (it may have been kept while the View sat in one).
    if page.project.is_none() {
        sidebar_page_contracts(&kept.contracts, true).or_else(invalid)?;
    }
    // A stock View brought back to its base as its template now ships it
    // (the base version's bundle and slots, no actions) is built in again;
    // brought back to anything else, even an older template's version of
    // the same bundle, it is (or stays) forked.
    let stock = page.is_stock_base(&kept);
    if let Some(origin) = page.origin.as_mut() {
        origin.state = if stock { SidebarPageOriginState::BuiltIn } else { SidebarPageOriginState::Forked };
    }
    page.version += 1;
    page.bundle_sha256 = kept.bundle_sha256.clone();
    page.actions = kept.actions.clone();
    page.contracts = kept.contracts.clone();
    page.updated_at = ctx.now;
    let version = SidebarPageVersion {
        version: page.version,
        bundle_sha256: kept.bundle_sha256,
        actions: kept.actions,
        at: ctx.now,
        by_thread: thread_of(&ctx.actor),
        note: Some(format!("Brought back version {to}")),
        reverted_from: Some(to),
        contracts: kept.contracts,
        origin_state: page.origin.as_ref().map(|o| o.state),
    };
    push_version(&mut page, version);
    ctx.put(&mut page)?;
    ctx.emit(EventKind::SidebarPageReverted, ctx::row_ref(&page), json!({ "page": page.id, "project": page.project, "version": page.version, "from": to, "by": ctx.actor }));
    Ok(output(&page, false))
}

pub(crate) fn ready_ack(ctx: &mut Ctx, a: &SidebarPageReadyAck) -> R<Output> {
    let caller = caller_of(ctx.conn, &ctx.actor)?;
    let mut page = page_for(ctx.conn, &caller, &a.page)?;
    if page.is_pin() {
        return pin_refuses(&page, "a version said ready");
    }
    // Only a version the page still keeps: the one it falls back to must
    // be there to fall back to.
    if page.kept(a.version).is_none() {
        return invalid(format!("the page keeps no version {}", a.version));
    }
    // Only ever forward: an older version's ready says nothing new.
    if page.last_good_version.is_some_and(|good| good >= a.version) {
        return Ok(output(&page, false));
    }
    page.last_good_version = Some(a.version);
    ctx.put(&mut page)?;
    ctx.emit(EventKind::SidebarPageReady, ctx::row_ref(&page), json!({ "page": page.id, "version": a.version, "last_good_version": page.last_good_version }));
    Ok(output(&page, false))
}

pub(crate) fn report_error(ctx: &mut Ctx, a: &SidebarPageReportError) -> R<Output> {
    let caller = caller_of(ctx.conn, &ctx.actor)?;
    let page = page_for(ctx.conn, &caller, &a.page)?;
    if page.is_pin() {
        return pin_refuses(&page, "errors reported");
    }
    keep_error(ctx, &page, a)
}

/// An error kept in a page's diagnostics, its own or an action's.
fn keep_error(ctx: &mut Ctx, page: &SidebarPage, a: &SidebarPageReportError) -> R<Output> {
    if a.version == 0 || a.version > page.version {
        return invalid(format!("the page has no version {}", a.version));
    }
    let message = sidebar_page_cut(a.message.trim(), SIDEBAR_PAGE_ERROR_MOST);
    if message.is_empty() {
        return invalid("say what went wrong (`message`)");
    }
    let action = a.action.as_deref().map(|name| sidebar_page_name(name, "an action's name")).transpose().or_else(invalid)?;
    let stack = a.stack.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(|s| sidebar_page_cut(s, SIDEBAR_PAGE_ERROR_MOST));
    let tail = a.console.len().saturating_sub(SIDEBAR_PAGE_CONSOLE_MOST);
    let console: Vec<String> = a.console[tail..].iter().map(|line| sidebar_page_cut(line, SIDEBAR_PAGE_CONSOLE_LINE_MOST)).collect();
    let mut kept = match entry(ctx.conn, &page.id, SidebarPageEntryKind::Diagnostics, SIDEBAR_PAGE_DIAGNOSTICS_KEY)? {
        Some(found) => found,
        None => SidebarPageEntry {
            id: ctx.id(),
            page: page.id.clone(),
            project: page.project.clone(),
            kind: SidebarPageEntryKind::Diagnostics,
            key: SIDEBAR_PAGE_DIAGNOSTICS_KEY.to_owned(),
            member: None,
            value: None,
            entry_rev: 0,
            dataset: None,
            errors: Vec::new(),
            updated_at: ctx.now,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        },
    };
    // The same error again, back to back: counted, not kept twice.
    let again = kept.errors.last_mut().filter(|last| last.version == a.version && last.source == a.source && last.message == message && last.action == action);
    match again {
        Some(last) => {
            last.count = last.count.saturating_add(1);
            last.at = ctx.now;
            last.stack = stack;
            last.console = console;
        }
        None => {
            kept.errors.push(SidebarPageError { at: ctx.now, version: a.version, source: a.source, message, stack, console, action: action.clone(), count: 1 });
            let over = kept.errors.len().saturating_sub(SIDEBAR_PAGE_ERRORS_KEPT);
            if over > 0 {
                kept.errors.drain(..over);
            }
        }
    }
    // The whole row held small: it is rewritten on every report.
    while kept.errors.len() > 1 && serde_json::to_string(&kept.errors).map_or(usize::MAX, |text| text.len()) > SIDEBAR_PAGE_DIAGNOSTICS_BYTES_MOST {
        kept.errors.remove(0);
    }
    kept.entry_rev += 1;
    kept.updated_at = ctx.now;
    ctx.put(&mut kept)?;
    ctx.emit(EventKind::SidebarPageErrored, ctx::row_ref(page), json!({ "page": page.id, "version": a.version, "source": a.source, "action": action, "by": ctx.actor }));
    Ok(Output::Done)
}

/// The member whose own store a `scope: "member"` key is: the member
/// sending it, and nobody else ever (no agent, the hub, or a page as itself).
fn own_store_member(actor: &Actor) -> R<MemberId> {
    match actor {
        Actor::Member { member } => Ok(member.clone()),
        _ => not_allowed(MEMBER_STORE_MEMBERS_ONLY),
    }
}

/// The bytes a key of a View's `window.localStorage` takes against its
/// budget: its key (with `__ls__:`) and its value as JSON.
fn ls_bytes(key: &str, value: &serde_json::Value) -> R<usize> {
    Ok(key.len() + serde_json::to_string(value)?.len())
}

pub(crate) fn store_set(ctx: &mut Ctx, a: &SidebarPageStoreSet) -> R<Output> {
    // A member's own store: his alone, checked before anything is looked up.
    let member = match a.scope {
        SidebarPageStoreScope::Page => None,
        SidebarPageStoreScope::Member => Some(own_store_member(&ctx.actor)?),
    };
    let caller = caller_of(ctx.conn, &ctx.actor)?;
    let page = page_for(ctx.conn, &caller, &a.page)?;
    if page.is_pin() {
        return pin_refuses(&page, "a store");
    }
    let key = sidebar_page_key(&a.key).or_else(invalid)?;
    let scope = a.scope;
    // A member's `__ls__:` keys are the View's `window.localStorage`, as the
    // View's frame keeps it: a key of 1 to 120 characters, and text. (One is
    // always removed.)
    let local_storage = member.is_some() && key.starts_with(SIDEBAR_PAGE_LS_PREFIX);
    if local_storage && !a.value.is_null() {
        let named = &key[SIDEBAR_PAGE_LS_PREFIX.len()..];
        if named.is_empty() || named.chars().count() > SIDEBAR_PAGE_LS_KEY_MOST {
            return invalid(format!("a View's localStorage key (after `{SIDEBAR_PAGE_LS_PREFIX}`) is 1 to {SIDEBAR_PAGE_LS_KEY_MOST} characters"));
        }
        if !a.value.is_string() {
            return invalid(format!("a View's localStorage value (a `{SIDEBAR_PAGE_LS_PREFIX}` key) is text"));
        }
    }
    let (kind, found) = match &member {
        None => (SidebarPageEntryKind::Store, entry(ctx.conn, &page.id, SidebarPageEntryKind::Store, &key)?),
        Some(member) => (SidebarPageEntryKind::MemberStore, member_entry(ctx.conn, &page.id, member, &key)?),
    };
    let at = found.as_ref().map_or(0, |e| e.entry_rev);
    if let Some(expected) = a.expected_rev {
        if expected != at {
            return no(Rejected::Conflict {
                reason: format!("the key `{key}` is at revision {at}, not {expected}: read it again (`sidebar_page_store_get`) and set it from what it is now"),
            });
        }
    }
    // What the event log keeps: never the value.
    let said = |entry_rev: u64, removed: bool, by: &Actor| match &member {
        None => json!({ "page": page.id, "scope": scope, "key": key, "entry_rev": entry_rev, "removed": removed, "by": by }),
        Some(member) => json!({ "page": page.id, "scope": scope, "member": member, "key": key, "entry_rev": entry_rev, "removed": removed, "by": by }),
    };
    if a.value.is_null() {
        if let Some(gone) = found {
            ctx.remove(RowKind::SidebarPageEntry, gone.id.as_str())?;
            let detail = said(0, true, &ctx.actor);
            ctx.emit(EventKind::SidebarPageStoreSet, ctx::row_ref(&page), detail);
        }
        return Ok(Output::SidebarPageStore { page: page.id, key, entry_rev: 0, scope });
    }
    if serde_json::to_string(&a.value)?.len() > SIDEBAR_PAGE_VALUE_MOST {
        return invalid(format!("a store key holds at most {} KiB of JSON: keep larger data in a dataset", SIDEBAR_PAGE_VALUE_MOST / 1024));
    }
    // A View's `window.localStorage`, for one member: 256 KiB at most,
    // keys and values together, counted as they would be with this write.
    // Its `__ls__:` keys alone are read, on the index's range.
    if let (Some(member), true) = (&member, local_storage) {
        let mut total = ls_bytes(&key, &a.value)?;
        for other in member_entries_with_prefix(ctx.conn, &page.id, member, SIDEBAR_PAGE_LS_PREFIX)? {
            if other.key != key {
                total += ls_bytes(&other.key, other.value.as_ref().unwrap_or(&serde_json::Value::Null))?;
            }
        }
        if total > SIDEBAR_PAGE_LS_SNAPSHOT_BYTES_MOST {
            return invalid(format!("a View's localStorage holds at most {} KiB for each member, keys and values together", SIDEBAR_PAGE_LS_SNAPSHOT_BYTES_MOST / 1024));
        }
    }
    let mut kept = match found {
        Some(found) => found,
        None => {
            match &member {
                None => {
                    let held = ctx.count(RowKind::SidebarPageEntry, "page = ? AND kind = ?", &[Sql::Text(page.id.to_string()), Sql::Text(SidebarPageEntryKind::Store.as_str().into())])?;
                    if held >= SIDEBAR_PAGE_KEYS_MOST {
                        return invalid(format!("a page's store holds at most {SIDEBAR_PAGE_KEYS_MOST} keys"));
                    }
                }
                // `window.localStorage` and the member's other own keys
                // are counted apart: neither crowds the other out.
                Some(member) => {
                    let local = member_count_with_prefix(ctx.conn, &page.id, member, SIDEBAR_PAGE_LS_PREFIX)?;
                    if local_storage {
                        if local >= SIDEBAR_PAGE_LS_KEYS_MOST {
                            return invalid(format!("a View's localStorage holds at most {SIDEBAR_PAGE_LS_KEYS_MOST} keys for each member"));
                        }
                    } else if member_count_with_prefix(ctx.conn, &page.id, member, "")? - local >= SIDEBAR_PAGE_MEMBER_KEYS_MOST {
                        return invalid(format!("a member's own store of a View holds at most {SIDEBAR_PAGE_MEMBER_KEYS_MOST} keys, apart from its localStorage"));
                    }
                }
            }
            SidebarPageEntry {
                id: ctx.id(),
                page: page.id.clone(),
                project: page.project.clone(),
                kind,
                key: key.clone(),
                member: member.clone(),
                value: None,
                entry_rev: 0,
                dataset: None,
                errors: Vec::new(),
                updated_at: ctx.now,
                rev: Revision::ZERO,
                created_rev: Revision::ZERO,
            }
        }
    };
    // The same value again: nothing written.
    if kept.value.as_ref() == Some(&a.value) {
        return Ok(Output::SidebarPageStore { page: page.id, key, entry_rev: kept.entry_rev, scope });
    }
    kept.value = Some(a.value.clone());
    kept.entry_rev += 1;
    kept.updated_at = ctx.now;
    ctx.put(&mut kept)?;
    let detail = said(kept.entry_rev, false, &ctx.actor);
    ctx.emit(EventKind::SidebarPageStoreSet, ctx::row_ref(&page), detail);
    Ok(Output::SidebarPageStore { page: page.id, key, entry_rev: kept.entry_rev, scope })
}

pub(crate) fn dataset_put(ctx: &mut Ctx, a: &SidebarPageDatasetPut) -> R<Output> {
    let caller = caller_of(ctx.conn, &ctx.actor)?;
    let page = page_for(ctx.conn, &caller, &a.page)?;
    if page.is_pin() {
        return pin_refuses(&page, "datasets");
    }
    let name = sidebar_page_name(&a.name, "a dataset's name").or_else(invalid)?;
    if a.data.is_some() {
        return invalid("a dataset's `data` is kept by the hub, never the record: send it through the hub");
    }
    let error = a.error.as_deref().map(str::trim).filter(|e| !e.is_empty()).map(|e| sidebar_page_cut(e, SIDEBAR_PAGE_ERROR_MOST));
    if error.is_none() && !sidebar_page_blob(&a.data_sha256) {
        return invalid("send the dataset in `data`, or say why the attempt failed in `error`");
    }
    if error.is_some() && !a.data_sha256.is_empty() {
        return invalid("a dataset is filled (`data`) or its attempt failed (`error`), not both");
    }
    let mut kept = match entry(ctx.conn, &page.id, SidebarPageEntryKind::Dataset, &name)? {
        Some(found) => found,
        None => {
            let held = ctx.count(RowKind::SidebarPageEntry, "page = ? AND kind = ?", &[Sql::Text(page.id.to_string()), Sql::Text(SidebarPageEntryKind::Dataset.as_str().into())])?;
            if held >= SIDEBAR_PAGE_DATASETS_MOST {
                return invalid(format!("a page holds at most {SIDEBAR_PAGE_DATASETS_MOST} datasets"));
            }
            SidebarPageEntry {
                id: ctx.id(),
                page: page.id.clone(),
                project: page.project.clone(),
                kind: SidebarPageEntryKind::Dataset,
                key: name.clone(),
                member: None,
                value: None,
                entry_rev: 0,
                dataset: Some(SidebarPageDataset::default()),
                errors: Vec::new(),
                updated_at: ctx.now,
                rev: Revision::ZERO,
                created_rev: Revision::ZERO,
            }
        }
    };
    let mut dataset = kept.dataset.take().unwrap_or_default();
    // An answer ends a refresh under way, or one waiting for its node.
    dataset.refreshing_since = None;
    dataset.waiting = None;
    match error {
        Some(error) => {
            dataset.state = SidebarPageDatasetState::Failed;
            dataset.last_attempt = Some(SidebarPageDatasetAttempt { at: ctx.now, ok: false, error: Some(error) });
        }
        None => {
            dataset.state = SidebarPageDatasetState::Fresh;
            dataset.last_good = Some(SidebarPageDatasetCut { sha256: a.data_sha256.clone(), bytes: a.data_bytes, at: ctx.now });
            dataset.last_attempt = Some(SidebarPageDatasetAttempt { at: ctx.now, ok: true, error: None });
        }
    }
    if let Some(after) = a.stale_after_ms {
        dataset.stale_after_ms = (after > 0).then_some(after);
    }
    let state = dataset.state;
    kept.dataset = Some(dataset);
    kept.entry_rev += 1;
    kept.updated_at = ctx.now;
    ctx.put(&mut kept)?;
    ctx.emit(EventKind::SidebarPageDatasetPut, ctx::row_ref(&page), json!({ "page": page.id, "name": name, "state": state, "bytes": a.data_bytes, "by": ctx.actor }));
    Ok(Output::SidebarPageDataset { page: page.id, name, state })
}

/// The hub's note of a command a page's bridge sent as the member viewing
/// it: an event on the page, with its provenance in words.
pub(crate) fn called(ctx: &mut Ctx, a: &SidebarPageCallNoted) -> R<Output> {
    // A pin runs nothing, so is called by nothing.
    let Some(page) = ctx.get::<SidebarPage>(a.page.as_str())?.filter(|p| !p.is_pin()) else {
        return no_page(&a.page);
    };
    let via = format!("via page \"{}\" v{}", page.title, a.version);
    ctx.emit(
        EventKind::SidebarPageCalled,
        ctx::row_ref(&page),
        json!({ "page": page.id, "version": a.version, "title": page.title, "tool": a.tool, "command": a.command, "via": via, "by": a.member }),
    );
    Ok(Output::Done)
}

/// One of the member's own sign-ins for Views let go
/// (`sidebar_page.auth_disconnect`): the hub drops it from where it keeps
/// it sealed once the record took it (`pill_proto::hub_finishes`). The
/// record keeps nothing of it; it checks only that the provider is named
/// as a sign-in's is, and that a View's own names the View.
pub(crate) fn auth_disconnect(_ctx: &mut Ctx, a: &pill_proto::command::SidebarPageAuthDisconnect) -> R<Output> {
    if let Err(why) = pill_proto::page_auth_provider(&a.provider) {
        return invalid(why);
    }
    if let Err(why) = a.scope.key(a.page.as_ref()) {
        return invalid(why);
    }
    Ok(Output::Done)
}

/// `sidebar_page.action_approve`: the target node's owner approves an
/// action's closure, as it is now, to run on their node. Kept with the
/// page: bringing back a version whose closure was approved asks nothing.
pub(crate) fn action_approve(ctx: &mut Ctx, a: &SidebarPageActionApprove) -> R<Output> {
    let member = ctx.member("sidebar_page.action_approve")?;
    let caller = caller_of(ctx.conn, &ctx.actor)?;
    let mut page = page_for(ctx.conn, &caller, &a.page)?;
    if page.is_pin() {
        return pin_refuses(&page, "actions");
    }
    let name = sidebar_page_name(&a.action, "an action's name").or_else(invalid)?;
    let Some(action) = page.action(&name).cloned() else {
        return invalid(format!("the page has no action `{name}` in its live version"));
    };
    let (Some(node), false) = (action.target_node.clone(), action.closure_sha256.is_empty()) else {
        return invalid(format!("action `{name}` names no node and closure to approve: publish it again"));
    };
    if !node_owners(ctx.conn, &node)?.contains(&member) {
        return not_allowed(format!("only the owner of node {node} approves what runs on it"));
    }
    if !page.approve(SidebarPageApproval { closure_sha256: action.closure_sha256.clone(), node: node.clone(), by: member.clone(), at: ctx.now }) {
        return Ok(output(&page, false));
    }
    ctx.put(&mut page)?;
    ctx.emit(
        EventKind::SidebarPageActionApproved,
        ctx::row_ref(&page),
        json!({ "page": page.id, "action": name, "closure_sha256": action.closure_sha256, "node": node, "by": member }),
    );
    Ok(output(&page, false))
}

/// `hub.sidebar_page_refresh`: a dataset's refresh under way, waiting for
/// its node, or called off. Its last good content stays as it is.
pub(crate) fn refresh(ctx: &mut Ctx, a: &SidebarPageRefreshMark) -> R<Output> {
    let Some(page) = ctx.get::<SidebarPage>(a.page.as_str())? else {
        return no_page(&a.page);
    };
    if page.is_pin() {
        return pin_refuses(&page, "actions");
    }
    // A failed run is kept in the page's diagnostics; its dataset's own
    // failure comes as a `dataset_put`.
    if let Some(failed) = &a.failed {
        let report = SidebarPageReportError {
            page: page.id.clone(),
            version: failed.version.clamp(1, page.version),
            source: SidebarPageErrorSource::Action,
            message: failed.message.clone(),
            stack: None,
            console: failed.stderr.clone(),
            action: Some(failed.action.clone()),
        };
        return keep_error(ctx, &page, &report);
    }
    if let Some(ran) = &a.ran {
        ctx.emit(
            EventKind::SidebarPageActionRan,
            ctx::row_ref(&page),
            json!({ "page": page.id, "action": ran.action, "closure_sha256": ran.closure_sha256, "node": ran.node, "by": ran.by, "thread": ran.thread }),
        );
        return Ok(Output::Done);
    }
    if a.name.is_empty() {
        return Ok(Output::Done);
    }
    let name = sidebar_page_name(&a.name, "a dataset's name").or_else(invalid)?;
    let mut kept = match entry(ctx.conn, &page.id, SidebarPageEntryKind::Dataset, &name)? {
        Some(found) => found,
        None if a.over => return Ok(Output::Done),
        None => {
            let held = ctx.count(RowKind::SidebarPageEntry, "page = ? AND kind = ?", &[Sql::Text(page.id.to_string()), Sql::Text(SidebarPageEntryKind::Dataset.as_str().into())])?;
            if held >= SIDEBAR_PAGE_DATASETS_MOST {
                return invalid(format!("a page holds at most {SIDEBAR_PAGE_DATASETS_MOST} datasets"));
            }
            SidebarPageEntry {
                id: ctx.id(),
                page: page.id.clone(),
                project: page.project.clone(),
                kind: SidebarPageEntryKind::Dataset,
                key: name.clone(),
                member: None,
                value: None,
                entry_rev: 0,
                dataset: Some(SidebarPageDataset::default()),
                errors: Vec::new(),
                updated_at: ctx.now,
                rev: Revision::ZERO,
                created_rev: Revision::ZERO,
            }
        }
    };
    let mut dataset = kept.dataset.take().unwrap_or_default();
    let before = (dataset.refreshing_since, dataset.waiting.clone());
    let state = if a.over {
        dataset.refreshing_since = None;
        dataset.waiting = None;
        "over"
    } else if let Some(waiting) = a.waiting.as_deref().map(str::trim).filter(|w| !w.is_empty()) {
        dataset.refreshing_since = None;
        dataset.waiting = Some(sidebar_page_cut(waiting, SIDEBAR_PAGE_NOTE_MOST));
        "waiting"
    } else {
        dataset.refreshing_since = Some(ctx.now);
        dataset.waiting = None;
        "refreshing"
    };
    let unchanged = (dataset.refreshing_since, dataset.waiting.clone()) == before && state != "refreshing";
    let waiting = dataset.waiting.clone();
    kept.dataset = Some(dataset);
    if unchanged {
        return Ok(Output::Done);
    }
    kept.entry_rev += 1;
    kept.updated_at = ctx.now;
    ctx.put(&mut kept)?;
    ctx.emit(EventKind::SidebarPageRefresh, ctx::row_ref(&page), json!({ "page": page.id, "name": name, "state": state, "waiting": waiting }));
    Ok(Output::Done)
}

/// What a Sidebar Page may send as itself (`Actor::Page`): only
/// [`SIDEBAR_PAGE_SENDS`], from a page on the sidebar, while the member
/// viewing it is one, the workspace asking nothing first; never a thread
/// passed off as another's (a chosen `origin`, `parent`, id, model, place
/// or claim), and, for a project's page, only in that project. The bridge
/// holds every row it names to the page's scope before it sends; this is
/// the record's own wall behind it.
pub(crate) fn page_may(ctx: &Ctx, page: &SidebarPageId, member: &MemberId, command: &Command) -> R<()> {
    let name = command.name();
    if !SIDEBAR_PAGE_SENDS.contains(&name) {
        return not_allowed(format!("a page sends {} as itself, nothing else: not `{name}`", SIDEBAR_PAGE_SENDS.join(", ")));
    }
    if !ctx.get::<Member>(member.as_str())?.is_some_and(|m| !m.revoked) {
        return not_allowed("a page sends only while a member views it");
    }
    // A pin runs nothing, so sends nothing.
    let Some(row) = ctx.get::<SidebarPage>(page.as_str())?.filter(|p| p.status == SidebarPageStatus::Pinned && !p.is_pin()) else {
        return no_page(page);
    };
    if asks_before_commands(ctx)? {
        return not_allowed("this workspace asks the member before commands, and a page cannot ask");
    }
    // A Home view's reach is work outside every sealed compartment: a
    // sealed project, and the assistant's threads, read to it as not there.
    let home_sees = |project: &ProjectId| -> R<bool> {
        let Some(found) = ctx.get::<Project>(project.as_str())? else { return Ok(false) };
        Ok(match &found.compartment {
            Some(compartment) => !ctx.get::<Compartment>(compartment.as_str())?.is_some_and(|c| c.sealed),
            None => true,
        })
    };
    // A thread's lineage decides its wall, as the bridge's sight does
    // (`thread_seen` → `reads::sight_from`): one the view's work does not
    // see (`sees_thread`) is behind a wall, whatever project it names.
    let walled = |thread: &Thread| -> R<bool> {
        let mine = super::reach::of_work(ctx, row.project.as_ref())?;
        let theirs = super::reach::reaching(ctx, thread)?;
        Ok(!sees_thread(&mine, &theirs))
    };
    let own = |project: Option<&ProjectId>| -> R<()> {
        match (&row.project, project) {
            (Some(own), Some(named)) if own != named => no(Rejected::not_found(RowRef::new(RowKind::Project, named.to_string()))),
            (Some(_), None) => invalid("a project's page names its own project"),
            (None, Some(named)) if !home_sees(named)? => no(Rejected::not_found(RowRef::new(RowKind::Project, named.to_string()))),
            _ => Ok(()),
        }
    };
    match command {
        Command::ThreadCreate(a) => {
            if a.id.is_some() || a.origin.is_some() || a.parent.is_some() || a.claim_item.is_some() || a.ask.is_some() || a.place.is_some() || a.model.is_some() || a.harness.is_some() || a.effort.is_some() || a.target.is_some() || a.folder.is_some() || !a.paths.is_empty() || a.anywhere || a.role.is_some() || !a.focus_paths.is_empty() {
                return invalid("a view starts a thread plainly: a `project`, `title`, `outcomes` and `short_desc` alone, never a role");
            }
            own(a.project.as_ref())
        }
        Command::DiscussionCreate(a) => {
            // From itself, tagging no role or model, as the bridge holds it,
            // word for word: refused before its project is looked at, the
            // same for its own, another or one behind a wall.
            if a.from_thread.is_some() || !a.mentions.is_empty() {
                return invalid("a page starts a discussion from itself, tagging no role or model: leave out `from_thread` and `mentions`");
            }
            own(Some(&a.project))
        }
        Command::ThreadSend(a) => {
            // It tags no role or model: the bridge's `page_says` rule, word
            // for word. The bridge looks for the thread first (`thread_seen`,
            // then `page_says`); here it is refused before the thread is
            // looked for, so a tag gets the same refusal for one there,
            // across a wall or not there at all.
            if !a.mentions.is_empty() {
                return invalid("a page's message tags no role or model: leave out `mentions`");
            }
            let thread: Thread = ctx.need(a.thread.as_str())?;
            let not_there = || no(Rejected::not_found(RowRef::new(RowKind::Thread, a.thread.to_string())));
            // No view, Home's or a project's, ever writes to the assistant's
            // threads, whatever project they sit in: a contact's (tagged, or
            // a conversation a channel opened, or a run of their routine),
            // the owner's own (his assistant thread, one he had, a run of
            // his routine) and every helper or handoff under one. The rule
            // Memory and the bridge hold them by (`Owners::whose`).
            if !matches!(super::assistant::Owners::of(ctx.conn)?.whose(&thread)?, super::assistant::Whose::Work) {
                return not_there();
            }
            match (&row.project, &thread.project) {
                (Some(own), Some(theirs)) if own == theirs => {}
                (Some(_), _) => return not_there(),
                // Nor a Home view into a sealed compartment.
                (None, Some(theirs)) if !home_sees(theirs)? => return not_there(),
                (None, _) => {}
            }
            // And its lineage decides its wall (`walled`): a thread the
            // view's project would hold, under a sealed ancestor or across a
            // wall, is behind it, refused as not there like one that is not.
            if walled(&thread)? {
                return not_there();
            }
            Ok(())
        }
        Command::AskRaise(a) => {
            page_ask_held(a, member)?;
            // The item it is about: one of a project the view's scope sees
            // (never one of no project), owed by no thread of the
            // assistant's or a contact's, nor by one across the wall:
            // refused as not there, as one that is not.
            if let Some(item) = &a.item {
                let not_there = || no(Rejected::not_found(RowRef::new(RowKind::Item, item.to_string())));
                let held = |project: &ProjectId| -> R<bool> {
                    Ok(match &row.project {
                        Some(own) => own == project,
                        None => home_sees(project)?,
                    })
                };
                let Some(found) = ctx.get::<Item>(item.as_str())? else { return not_there() };
                let Some(project) = &found.project else { return not_there() };
                if !held(project)? {
                    return not_there();
                }
                // An owing thread no longer there leaves the item's own
                // project to hold it, as above. One there is held by its own
                // project, and its lineage decides its wall (`walled`), so a
                // helper of no project under a sealed parent is behind that
                // wall, and a root of no project outside every sealed one.
                if let Some(owner) = &found.thread {
                    if let Some(owner) = ctx.get::<Thread>(owner.as_str())? {
                        if !matches!(super::assistant::Owners::of(ctx.conn)?.whose(&owner)?, super::assistant::Whose::Work) {
                            return not_there();
                        }
                        if let Some(theirs) = &owner.project {
                            if !held(theirs)? {
                                return not_there();
                            }
                        }
                        if walled(&owner)? {
                            return not_there();
                        }
                    }
                }
            }
            Ok(())
        }
        Command::BoardPost(a) | Command::BoardReply(a) => own(a.project.as_ref()),
        Command::BoardReact(a) => own(a.project.as_ref()),
        Command::OutcomeRename(OutcomeRename { outcome, .. })
        | Command::OutcomeRank(OutcomeRank { outcome, .. })
        | Command::OutcomeState(OutcomeStatement { outcome, .. })
        | Command::OutcomePark(OutcomePark { outcome, .. })
        | Command::OutcomeResume(OnOutcome { outcome }) => {
            let found: Outcome = ctx.need(outcome.as_str())?;
            own(Some(&found.project))
        }
        _ => not_allowed(format!("a page does not send `{name}` as itself")),
    }
}

/// Where a thread or a discussion a page started came from: the page
/// itself, never a member nor the hub, so it speaks for nobody
/// (`sidebar_page::speaks_for`).
pub(crate) fn page_origin(_ctx: &Ctx, page: &SidebarPageId) -> R<ThreadOrigin> {
    Ok(ThreadOrigin::Page { page: page.clone() })
}

/// An ask a view raises as itself (`ask.raise`): a plain question for the
/// member viewing it, and only them (`to` that member), in parts
/// [`page_may_ask`] allows, showing blocks [`page_may_show`] allows. Never
/// a chosen id, a gate, a blocking ask, a part on a thing, an attachment,
/// or a `thread`: whose an ask is says who is told its answers, and a view
/// passes an answer on itself (`thread.send`, marked as the view's).
pub(crate) fn page_ask_held(a: &AskRaise, member: &MemberId) -> R<()> {
    if a.id.is_some() {
        return invalid("a view raises an ask without an `id`: the record names it");
    }
    if a.thread.is_some() {
        return invalid("a view's ask names no `thread`: read the answer in the view and pass it on with `thread.send`");
    }
    if a.has_gate() {
        return invalid("a view raises an ask for no `gate`");
    }
    if a.blocking {
        return invalid("a view's ask holds up no work: leave out `blocking`");
    }
    if a.to.as_ref() != Some(member) {
        return invalid("a view asks the member viewing it alone: `to` is that member");
    }
    if !a.attachments.is_empty() {
        return invalid("a view's ask brings no `attachments`: show what it rests on inline, in `blocks`");
    }
    for part in &a.parts {
        if !page_may_ask(&part.spec) {
            return invalid(format!("a view asks only a `choice`, `approve`, `text` or `pick`: not a `{}`", part.spec.kind().as_str()));
        }
        if part.on.is_some() {
            return invalid("a view's ask is on no thing: leave out each part's `on`");
        }
    }
    let option_blocks = a.parts.iter().flat_map(|part| match &part.spec {
        PartSpec::Choice { options, .. } => options.iter().flat_map(|o| o.blocks.iter()).collect::<Vec<_>>(),
        _ => Vec::new(),
    });
    let shown = a.blocks.iter().chain(a.parts.iter().flat_map(|part| part.blocks.iter())).chain(option_blocks);
    for block in shown {
        if !page_may_show(block) {
            return invalid("a view's ask shows data written inline alone (a quote, chart, table, facts, link or code of no file): never a page, a file, a picture, a diff, a comparison or HTML");
        }
    }
    Ok(())
}

/// The asks a view raised as itself (`Actor::Page`) that are still open:
/// for one member viewing it (`to` them), or, with `None`, for every member.
/// For one member, a seek on the `(state, to_member)` index; for every
/// member, the open asks alone. Either way the view that raised them is
/// matched in SQL on the body (`json_extract` of `$.raised.by.kind` and
/// `$.raised.by.page`, as `Actor::Page` is kept), never in a scan of every
/// open ask read back; the match is checked again on the rows read.
pub(crate) fn open_asks_of(ctx: &Ctx, page: &SidebarPageId, member: Option<&MemberId>) -> R<Vec<Ask>> {
    let mut cond = String::from("state = 'open'");
    let mut params = Vec::new();
    if let Some(member) = member {
        cond.push_str(" AND to_member = ?");
        params.push(Sql::Text(member.to_string()));
    }
    cond.push_str(" AND json_extract(body, '$.raised.by.kind') = 'page' AND json_extract(body, '$.raised.by.page') = ?");
    params.push(Sql::Text(page.to_string()));
    Ok(ctx
        .list::<Ask>(&cond, &params)?
        .into_iter()
        .filter(|ask| matches!(&ask.raised.by, Actor::Page { page: from, .. } if from == page) && member.is_none_or(|member| ask.to.as_ref() == Some(member)))
        .collect())
}
