//! Reading a wiki: its index, one page, a search over its words and a
//! page's revisions. Reads are queries, not commands: the hub answers them
//! for a thread's tools, a client's `get` and the local socket alike.
//!
//! A wiki is a project's or a non-group contact's ([`Wiki`]). A thread of
//! work reads its own project's wiki alone, so nothing of a sealed
//! compartment reaches a thread outside it; the member and the hub read
//! any project's. Contact wikis follow the owner's matrix
//! ([`scope_to_read`], [`scope_to_write`]): the member, the hub and the
//! owner's own assistant every non-blocked contact's; a contact's
//! conversation by its mode ([`ContactWikiMode`]); a group's its people's
//! ([`resolve_group_member_contacts`]); a thread of work none. Every
//! refusal of a wiki the caller may not reach is given before the record
//! looks for it, so no answer says whether a contact or project is there.

use std::collections::BTreeSet;

use pill_proto::*;
use rusqlite::types::Value as Sql;
use rusqlite::Connection;
use serde_json::{json, Value};

use crate::ctx::{self, invalid, not_allowed, R};

// ------------------------------------------------------------------ scope

/// A wiki as a read or a write takes it. Short-lived (one read or one
/// command), so its variants' sizes do not matter.
#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
pub(crate) enum Wiki {
    Project(Project),
    Contact(Contact),
}

impl Wiki {
    pub(crate) fn of(&self) -> WikiOf {
        match self {
            Wiki::Project(project) => WikiOf::Project { project: project.id.clone() },
            Wiki::Contact(contact) => WikiOf::Contact { contact: contact.id.clone() },
        }
    }
    /// Whose wiki it is, by name: `the Apollo wiki`, `Sam's wiki`.
    pub(crate) fn name(&self) -> String {
        match self {
            Wiki::Project(project) => format!("the {} wiki", project.name),
            Wiki::Contact(contact) => format!("{}'s wiki", contact.name_or_kind()),
        }
    }
    pub(crate) fn project(&self) -> Option<&Project> {
        match self {
            Wiki::Project(project) => Some(project),
            Wiki::Contact(_) => None,
        }
    }
    pub(crate) fn contact(&self) -> Option<&Contact> {
        match self {
            Wiki::Contact(contact) => Some(contact),
            Wiki::Project(_) => None,
        }
    }
    pub(crate) fn project_id(&self) -> Option<ProjectId> {
        self.project().map(|p| p.id.clone())
    }
    pub(crate) fn contact_id(&self) -> Option<ContactId> {
        self.contact().map(|c| c.id.clone())
    }
    /// What an answer names it by: `project` or `contact`, and its id; a
    /// contact by the name `actor` is told them by.
    pub(crate) fn tag(&self, actor: &Actor, out: &mut Value) {
        match self {
            Wiki::Project(project) => out["project"] = json!(project.id),
            Wiki::Contact(contact) => {
                out["contact"] = json!(contact.id);
                out["name"] = json!(contact.name_for(actor));
            }
        }
    }
}

/// The condition on a wiki row's own column that holds it.
pub(crate) fn of_cond(of: &WikiOf) -> (String, Sql) {
    (format!("{} = ?", of.column()), Sql::Text(of.key().to_owned()))
}

/// Who asks of a wiki, as the matrix reads them. Short-lived, as
/// [`Wiki`] is.
#[allow(clippy::large_enum_variant)]
enum Caller {
    /// The member, the hub, or (`thread`) the owner's own assistant and
    /// its family: every non-blocked, non-group contact's wiki.
    Owner { thread: Option<Thread> },
    /// A project's thread, or one of work outside every project: its
    /// project's wiki alone.
    Work,
    /// A contact's conversation (a group's too).
    Contact(Side),
    /// A thread sealed in a compartment that would else be the owner's
    /// (`conversation: false`) or a contact's conversation (`true`): it
    /// reaches no contact wiki at all, decided before anything is looked
    /// for (`open_thread_on`, before the assistant's tag, #7074).
    Sealed { conversation: bool },
    /// Someone from outside (`Actor::Outside`): projects' wikis to read.
    Outside,
    /// A routine's run.
    Routine,
}

/// A contact's conversation, as its wiki rights read it.
struct Side {
    /// The conversation's contact: a person or a group. None: gone.
    me: Option<Contact>,
    mode: ContactWikiMode,
    /// Its hive mind (`off` when gone): a `with_owner` conversation reads
    /// no other contact's wiki but the owner's.
    hive_mind: AssistantHiveMindMode,
    group: bool,
    /// A group's people, resolved ([`resolve_group_member_contacts`]); a
    /// group whose mode reads beyond its read-only people's leaves out
    /// any walled off from other contacts (read only, kept private).
    members: Vec<Contact>,
}

impl Side {
    fn who(&self) -> String {
        self.me.as_ref().map(|c| format!("{}'s assistant", c.name_or_kind())).unwrap_or_else(|| "this conversation".to_owned())
    }
    /// The people whose wikis a read-only group reads: its resolved people
    /// whose own tier is read-only, never the owner, a trusted or a
    /// fine-tuned one.
    fn readonly_members(&self) -> impl Iterator<Item = &Contact> {
        self.members.iter().filter(|c| c.tier() == Tier::ReadOnly)
    }
    /// Whether it may read another contact's wiki, beyond its own (or its
    /// people's): the owner's always; never one walled off from other
    /// contacts (read only, blocked, kept private: `Contact::walled_from_contacts`),
    /// nor any but the owner's from a `with_owner` conversation. Whether
    /// its mode reads others at all is `side_contact`'s.
    fn reads_other(&self, c: &Contact) -> bool {
        c.tier() == Tier::Owner || (self.hive_mind != AssistantHiveMindMode::WithOwner && !c.walled_from_contacts())
    }
}

fn caller_of(conn: &Connection, actor: &Actor) -> R<Caller> {
    Ok(caller_of_mode(conn, actor, true)?.expect("a caller is always resolved when a group's people may be read"))
}

/// Who asks ([`caller_of`]); `allow_group_scan: false` (a read on the hub's
/// point look-up readers, [`read_if_fast`]) answers `None` for the one
/// caller whose rights need every contact read: a group's conversation
/// that keeps a wiki ([`resolve_group_member_contacts`]). Every other
/// caller is told by its keys alone, as with `true`.
fn caller_of_mode(conn: &Connection, actor: &Actor, allow_group_scan: bool) -> R<Option<Caller>> {
    Ok(Some(match actor {
        Actor::Member { .. } | Actor::Hub => Caller::Owner { thread: None },
        Actor::Outside { .. } => Caller::Outside,
        // A View (a Sidebar Page) acting reaches no contact wiki, as a
        // routine's run does not: a project's read is refused it in
        // `project_of`'s own words.
        Actor::Routine { .. } | Actor::Page { .. } => Caller::Routine,
        Actor::Thread { thread } => {
            let row: Thread = ctx::need(conn, thread.as_str())?;
            let whose = crate::reduce::assistant::Owners::of(conn)?.whose(&row)?;
            let contact = match &whose {
                _ if whose.owners() => None,
                crate::reduce::assistant::Whose::Tagged(tag) => Some(tag.contact_id.clone()),
                crate::reduce::assistant::Whose::Contact { id, .. } => Some(id.clone()),
                _ => return Ok(Some(Caller::Work)),
            };
            // Sealed in (a conversation a line's rule routed into a sealed
            // project, or the owner's assistant moved into one): no
            // contact wiki, whatever its tag says.
            if !crate::reduce::assistant::open_thread_on(conn, &row)? {
                return Ok(Some(Caller::Sealed { conversation: contact.is_some() }));
            }
            let Some(contact) = contact else { return Ok(Some(Caller::Owner { thread: Some(row) })) };
            let me = ctx::get::<Contact>(conn, contact.as_str())?;
            let mode = me.as_ref().map_or(ContactWikiMode::Off, Contact::wiki_mode);
            let hive_mind = me.as_ref().map_or(AssistantHiveMindMode::Off, Contact::hive_mind_mode);
            let group = me.as_ref().is_some_and(Contact::is_group);
            if !allow_group_scan && group && mode != ContactWikiMode::Off {
                return Ok(None);
            }
            let mut members = match &me {
                Some(group_row) if group && mode != ContactWikiMode::Off => open_only(conn, resolve_group_member_contacts(conn, group_row)?)?,
                _ => Vec::new(),
            };
            // A group that reads (and writes) its people's wikis beyond its
            // read-only people's: never one walled off from other contacts
            // (a read-only or private person in a trusted group), whose
            // wiki is the owner's and theirs alone. A read-only group keeps
            // its read-only people, to read alone (`readonly_members`).
            if mode != ContactWikiMode::Own {
                members.retain(|c| !c.walled_from_contacts());
            }
            Caller::Contact(Side { me, mode, hive_mind, group, members })
        }
    }))
}

/// The people of a group as contacts: each `(channel, address)` it keeps
/// matched to a non-group contact reached there (`same_handle`), or to the
/// owner's contact where it is the line's own member address; each once,
/// never a blocked one; the owner first, then by name, then by id. A
/// person the record keeps no contact for is no one's wiki.
pub(crate) fn resolve_group_member_contacts(conn: &Connection, group: &Contact) -> R<Vec<Contact>> {
    let mut out: Vec<Contact> = Vec::new();
    for found in resolve_each_group_member(conn, group)?.into_iter().flatten() {
        if found.tier() != Tier::Blocked && !out.iter().any(|c| c.id == found.id) {
            out.push(found);
        }
    }
    sort_contacts(&mut out);
    Ok(out)
}

/// Each of a group's people as the contact they resolve to, in the order
/// the group keeps them ([`resolve_group_member_contacts`]'s matching),
/// none for one the record keeps no contact for; a blocked one as they
/// are. A person under two handles is there twice.
pub(crate) fn resolve_each_group_member(conn: &Connection, group: &Contact) -> R<Vec<Option<Contact>>> {
    if group.members.is_empty() {
        return Ok(Vec::new());
    }
    let contacts: Vec<Contact> = ctx::list(conn, "1 = 1", &[])?;
    let owner = contacts.iter().find(|c| c.tier() == Tier::Owner && !c.is_group());
    let mut lines: std::collections::HashMap<String, Option<Channel>> = std::collections::HashMap::new();
    let mut out: Vec<Option<Contact>> = Vec::new();
    for member in &group.members {
        let handle = member.handle();
        if !lines.contains_key(&member.channel) {
            lines.insert(member.channel.clone(), ctx::get::<Channel>(conn, &member.channel)?);
        }
        let line = lines.get(&member.channel).and_then(Option::as_ref);
        let on_line = line.and_then(|l| l.member_address.as_ref()).is_some_and(|me| same_handle(me, &handle));
        let reaches = |c: &Contact| {
            c.addresses.iter().any(|at| {
                at.channel == member.channel
                    && at.kind.as_deref() != Some("group_id")
                    && same_handle(&ChannelAddress { kind: at.kind.clone().unwrap_or_default(), address: at.address.clone() }, &handle)
            })
        };
        let found = if on_line { owner } else { None }.or_else(|| contacts.iter().find(|c| c.id != group.id && !c.is_group() && reaches(c)));
        out.push(found.cloned());
    }
    Ok(out)
}

/// The owner first, then by name, then by id.
fn sort_contacts(list: &mut [Contact]) {
    list.sort_by(|a, b| (a.tier() != Tier::Owner, a.name.to_lowercase(), a.id.as_str()).cmp(&(b.tier() != Tier::Owner, b.name.to_lowercase(), b.id.as_str())));
}

/// Every contact that has a wiki to read: neither a group nor blocked.
/// `walled` (a thread asks): only those the owner's side reaches from a
/// thread ([`open_only`]).
fn wiki_contacts(conn: &Connection, walled: bool) -> R<Vec<Contact>> {
    let mut all: Vec<Contact> = ctx::list::<Contact>(conn, "1 = 1", &[])?.into_iter().filter(|c| !c.is_group() && c.tier() != Tier::Blocked).collect();
    if walled {
        all = open_only(conn, all)?;
    }
    sort_contacts(&mut all);
    Ok(all)
}

/// The contacts a thread reaches: none kept for a sealed project
/// (`open_contact_on`, as the owner's assistant reads contacts). To a
/// thread one it does not reach is not there.
pub(crate) fn open_only(conn: &Connection, contacts: Vec<Contact>) -> R<Vec<Contact>> {
    let mut out = Vec::with_capacity(contacts.len());
    for c in contacts {
        if crate::reduce::assistant::open_contact_on(conn, &c)? {
            out.push(c);
        }
    }
    Ok(out)
}

/// The owner's own contact (`You`): read through the owner's index
/// (`reduce::assistant::owner_contacts_on`), never every contact; of
/// several (never, as a rule), the first [`wiki_contacts`] would list.
fn owner_contact(conn: &Connection) -> R<Option<Contact>> {
    let mut owners: Vec<Contact> = crate::reduce::assistant::owner_contacts_on(conn)?.into_iter().filter(|c| !c.is_group()).collect();
    sort_contacts(&mut owners);
    Ok(owners.into_iter().next())
}

/// Read or write.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Need {
    Read,
    Write,
}

const GROUP_HAS_NO_WIKI: &str = "group chats use their members' contact wikis rather than a wiki of their own";
const SEALED_NO_CONTACT_WIKI: &str = "this thread is in a sealed compartment: it reaches no contact wiki from there";
const WORK_NAMES_NO_CONTACT: &str = "contact wikis are the owner's and his contacts' own: a thread of work reads and writes its project's wiki alone";

/// The same words whether a contact wiki is not there or not readable, so
/// a refusal never says which.
fn not_yours(side: &Side, given: &ContactId, need: Need) -> String {
    let verb = if need == Need::Write { "write" } else { "read" };
    format!("{} has no contact wiki `{given}` it may {verb}", side.who())
}


/// A contact wiki the owner's side names: there, not a group, not blocked.
/// `walled` (one of his threads asks): one kept for a sealed project is
/// not there, in the very words of one that is not.
fn owners_contact(conn: &Connection, given: &ContactId, walled: bool) -> R<Contact> {
    let contact = match ctx::get::<Contact>(conn, given.as_str())? {
        Some(c) if !walled || crate::reduce::assistant::open_contact_on(conn, &c)? => c,
        _ => return ctx::no(Rejected::not_found(RowRef::new(RowKind::Contact, given.as_str()))),
    };
    if contact.is_group() {
        return invalid(GROUP_HAS_NO_WIKI);
    }
    if contact.tier() == Tier::Blocked {
        return not_allowed(format!("{} is blocked: unblock them to reach their wiki", contact.name_or_kind()));
    }
    Ok(contact)
}

/// A contact the conversation may name: there, a person (not a group) and
/// not blocked, refused in the one set of words otherwise.
/// One walled off from other contacts (read only, kept private) or, from
/// a `with_owner` conversation, any but the owner ([`Side::reads_other`]),
/// is refused in those same words.
fn readable_other(conn: &Connection, side: &Side, given: &ContactId, need: Need) -> R<Contact> {
    match ctx::get::<Contact>(conn, given.as_str())? {
        Some(c) if !c.is_group() && c.tier() != Tier::Blocked && side.reads_other(&c) && crate::reduce::assistant::open_contact_on(conn, &c)? => Ok(c),
        _ => not_allowed(not_yours(side, given, need)),
    }
}

/// The contact wiki a contact's conversation names (or its own, left
/// out), as its mode lets it: decided by the conversation's own rights
/// first, so a contact it may not name is refused before it is looked
/// for.
fn side_contact(conn: &Connection, side: &Side, given: Option<&ContactId>, need: Need) -> R<Contact> {
    let me = match (&side.me, side.mode) {
        (Some(me), mode) if mode != ContactWikiMode::Off => me,
        _ => return not_allowed(format!("{} keeps no contact wiki", side.who())),
    };
    let is_member = |id: &ContactId| side.members.iter().any(|c| c.id == *id);
    let Some(given) = given else {
        if side.group {
            return invalid(format!("{GROUP_HAS_NO_WIKI}: name whose with `contact` (`wiki_index` lists them)"));
        }
        return Ok(me.clone());
    };
    if !side.group {
        if *given == me.id {
            return Ok(me.clone());
        }
        return match (side.mode, need) {
            (ContactWikiMode::AllReadOwnWrite, Need::Read) | (ContactWikiMode::AllReadWrite, _) => readable_other(conn, side, given, need),
            _ => not_allowed(not_yours(side, given, need)),
        };
    }
    // A group: its people's wikis, by its mode.
    match (side.mode, need) {
        (ContactWikiMode::Own, Need::Write) => not_allowed(format!("{} only reads its people's wikis: a read-only group writes none", side.who())),
        (ContactWikiMode::Own, Need::Read) => match side.readonly_members().find(|c| c.id == *given) {
            Some(c) => Ok(c.clone()),
            None => not_allowed(not_yours(side, given, need)),
        },
        (_, Need::Write) => match side.members.iter().find(|c| c.id == *given) {
            Some(c) => Ok(c.clone()),
            None => not_allowed(not_yours(side, given, need)),
        },
        (_, Need::Read) if is_member(given) => Ok(side.members.iter().find(|c| c.id == *given).cloned().expect("a member")),
        (_, Need::Read) => readable_other(conn, side, given, need),
    }
}

/// The wiki a read or write is of, for the one asking: a project's (as
/// [`project_of`] and [`project_to_write`] take it) or a contact's (as the
/// matrix takes it). Who may not name a contact (or a project) is refused
/// before either is looked for.
fn scope_for(conn: &Connection, actor: &Actor, project: Option<&ProjectId>, contact: Option<&ContactId>, need: Need) -> R<Wiki> {
    scope_for_caller(conn, caller_of(conn, actor)?, actor, project, contact, need)
}

/// [`scope_for`], for a caller already resolved.
fn scope_for_caller(conn: &Connection, caller: Caller, actor: &Actor, project: Option<&ProjectId>, contact: Option<&ContactId>, need: Need) -> R<Wiki> {
    match caller {
        Caller::Contact(side) => {
            if project.is_some() {
                return not_allowed(format!("{} reads and writes contact wikis alone, never a project's", side.who()));
            }
            Ok(Wiki::Contact(side_contact(conn, &side, contact, need)?))
        }
        // Sealed in, the owner's side still reads its own project's wiki
        // (`project_wiki`, which never reaches a contact's).
        Caller::Sealed { conversation } if conversation || contact.is_some() => not_allowed(SEALED_NO_CONTACT_WIKI),
        Caller::Work if contact.is_some() => not_allowed(WORK_NAMES_NO_CONTACT),
        Caller::Outside | Caller::Routine if contact.is_some() => not_allowed("a contact's wiki is read by the owner and that contact's own conversations"),
        Caller::Owner { thread } => match (project, contact) {
            (Some(_), Some(_)) => invalid("name one wiki: `project` or `contact`, not both"),
            (None, Some(contact)) => Ok(Wiki::Contact(owners_contact(conn, contact, thread.is_some())?)),
            // The owner's own assistant, outside every project: his own
            // wiki (`You`) unless it names another.
            (None, None) if thread.as_ref().is_some_and(|t| t.project.is_none()) => match owner_contact(conn)? {
                Some(you) => Ok(Wiki::Contact(you)),
                None => not_allowed("there is no owner's contact yet to keep a wiki for: it is made with the first message on your assistant line"),
            },
            _ => project_wiki(conn, actor, project, need),
        },
        _ => project_wiki(conn, actor, project, need),
    }
}

fn project_wiki(conn: &Connection, actor: &Actor, project: Option<&ProjectId>, need: Need) -> R<Wiki> {
    Ok(Wiki::Project(match need {
        Need::Read => project_of(conn, actor, project)?,
        Need::Write => project_to_write(conn, actor, project)?,
    }))
}

/// The wiki a read is of ([`scope_for`]).
pub(crate) fn scope_to_read(conn: &Connection, actor: &Actor, project: Option<&ProjectId>, contact: Option<&ContactId>) -> R<Wiki> {
    scope_for(conn, actor, project, contact, Need::Read)
}

/// The wiki a wiki command writes to, for the one sending it: the
/// reducer's rule for every wiki command (`reduce::wiki::scope_for`), and
/// the hub's before it keeps a wiki picture's bytes ([`asset_admit`]).
pub(crate) fn scope_to_write(conn: &Connection, actor: &Actor, project: Option<&ProjectId>, contact: Option<&ContactId>) -> R<Wiki> {
    scope_for(conn, actor, project, contact, Need::Write)
}

/// The contact wikis a list reaches (`all_contacts`, or a group's own
/// list): each with whether the caller may write it. For the owner's side
/// every non-blocked, non-group contact; a contact's conversation by its
/// mode. `all` is `all_contacts`: a 1:1 conversation that reads its own
/// wiki alone is refused it, before anything is looked for; a group's
/// list left at its default is its people's (or, read-only, its
/// read-only people's).
fn contacts_listed(conn: &Connection, actor: &Actor, project: Option<&ProjectId>, all: bool) -> R<Option<Vec<(Contact, bool)>>> {
    let caller = caller_of(conn, actor)?;
    match caller {
        Caller::Owner { thread } if all => {
            if project.is_some() {
                return invalid("`all_contacts` lists contact wikis: name no `project` with it");
            }
            Ok(Some(wiki_contacts(conn, thread.is_some())?.into_iter().map(|c| (c, true)).collect()))
        }
        Caller::Sealed { conversation } if all || conversation => not_allowed(SEALED_NO_CONTACT_WIKI),
        Caller::Work if all => not_allowed(WORK_NAMES_NO_CONTACT),
        Caller::Outside | Caller::Routine if all => not_allowed("a contact's wiki is read by the owner and that contact's own conversations"),
        Caller::Contact(side) => {
            if project.is_some() {
                return not_allowed(format!("{} reads and writes contact wikis alone, never a project's", side.who()));
            }
            let Some(me) = side.me.as_ref().filter(|_| side.mode != ContactWikiMode::Off) else {
                return not_allowed(format!("{} keeps no contact wiki", side.who()));
            };
            if !side.group {
                return match side.mode {
                    _ if !all => Ok(None),
                    ContactWikiMode::Own => not_allowed(format!("{} reads {}'s own wiki alone", side.who(), me.name_or_kind())),
                    mode => Ok(Some(wiki_contacts(conn, true)?.into_iter().filter(|c| c.id == me.id || side.reads_other(c)).map(|c| {
                        let writes = mode == ContactWikiMode::AllReadWrite || c.id == me.id;
                        (c, writes)
                    }).collect())),
                };
            }
            match (side.mode, all) {
                (ContactWikiMode::Own, _) => Ok(Some(side.readonly_members().map(|c| (c.clone(), false)).collect())),
                (_, false) => Ok(Some(side.members.iter().map(|c| (c.clone(), true)).collect())),
                (_, true) => {
                    let members = &side.members;
                    Ok(Some(wiki_contacts(conn, true)?.into_iter().filter_map(|c| {
                        let writes = members.iter().any(|m| m.id == c.id);
                        (writes || side.reads_other(&c)).then_some((c, writes))
                    }).collect()))
                }
            }
        }
        _ => Ok(None),
    }
}

/// The contacts whose wikis a contact's conversation reads, as
/// `wiki_index` with `all_contacts` lists them for it (its own alone where
/// its mode reads no other's; a group's, its people's as its mode reads
/// them): what its curated recall reaches of contact wikis (Assistant Hive
/// Mind S2). None for any other caller, and none where it keeps no wiki.
pub(crate) fn contact_wikis_read(conn: &Connection, actor: &Actor) -> R<Vec<ContactId>> {
    let Caller::Contact(side) = caller_of(conn, actor)? else { return Ok(Vec::new()) };
    let Some(me) = side.me.as_ref().filter(|_| side.mode != ContactWikiMode::Off) else { return Ok(Vec::new()) };
    if !side.group && side.mode == ContactWikiMode::Own {
        return Ok(vec![me.id.clone()]);
    }
    Ok(contacts_listed(conn, actor, None, true)?.unwrap_or_default().into_iter().map(|(c, _)| c.id).collect())
}

/// Whether the caller may write `wiki` (for an index to say so).
fn writable(conn: &Connection, actor: &Actor, wiki: &Wiki) -> R<bool> {
    Ok(match wiki {
        Wiki::Project(project) => !matches!(actor, Actor::Outside { .. }) && project_to_write(conn, actor, Some(&project.id)).is_ok(),
        Wiki::Contact(contact) => scope_to_write(conn, actor, None, Some(&contact.id)).is_ok(),
    })
}

/// What a contact's conversation is told of a wiki: never who wrote it or
/// from which conversation (`updated_by`, `created_by`, `source_threads`:
/// the ids of the owner's threads and other contacts' conversations).
/// Anyone else is told it whole.
fn for_its_reader(conn: &Connection, actor: &Actor, out: &mut Value) -> R<()> {
    if from_contact_conversation(conn, actor)? {
        strip_writers(out);
    }
    Ok(())
}

fn strip_writers(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for key in ["updated_by", "created_by", "source_threads"] {
                map.remove(key);
            }
            for inner in map.values_mut() {
                strip_writers(inner);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(strip_writers),
        _ => {}
    }
}

pub(crate) fn index(conn: &Connection, actor: &Actor, a: &WikiIndexArgs, now: Millis) -> R<Value> {
    let mut out = index_whole(conn, actor, a, now)?;
    for_its_reader(conn, actor, &mut out)?;
    Ok(out)
}

pub(crate) fn read(conn: &Connection, actor: &Actor, a: &WikiReadArgs, now: Millis) -> R<Value> {
    let caller = caller_of(conn, actor)?;
    read_as(conn, actor, caller, a, now)
}

/// [`read`], on the hub's point look-up readers: by keys and indexes
/// alone, the caller resolved once. `None` for the one caller whose
/// rights need every contact read (a group's conversation that keeps a
/// wiki, [`caller_of_mode`]): read it with [`read`]. A refusal is the
/// refusal [`read`] gives.
pub(crate) fn read_if_fast(conn: &Connection, actor: &Actor, a: &WikiReadArgs, now: Millis) -> R<Option<Value>> {
    let Some(caller) = caller_of_mode(conn, actor, false)? else {
        return Ok(None);
    };
    read_as(conn, actor, caller, a, now).map(Some)
}

/// One page for a caller resolved once: what a contact's conversation is
/// told of it as [`for_its_reader`] tells it.
fn read_as(conn: &Connection, actor: &Actor, caller: Caller, a: &WikiReadArgs, now: Millis) -> R<Value> {
    let conversation = matches!(actor, Actor::Thread { .. }) && matches!(caller, Caller::Contact(_) | Caller::Sealed { conversation: true });
    let mut out = read_whole(conn, actor, caller, a, now)?;
    if conversation {
        strip_writers(&mut out);
    }
    Ok(out)
}

pub(crate) fn search(conn: &Connection, actor: &Actor, a: &WikiSearchArgs, now: Millis) -> R<Value> {
    let mut out = search_whole(conn, actor, a, now)?;
    for_its_reader(conn, actor, &mut out)?;
    Ok(out)
}

pub(crate) fn history(conn: &Connection, actor: &Actor, a: &WikiHistoryArgs) -> R<Value> {
    let mut out = history_whole(conn, actor, a)?;
    for_its_reader(conn, actor, &mut out)?;
    Ok(out)
}

pub(crate) fn asset_list(conn: &Connection, actor: &Actor, a: &WikiAssetListArgs) -> R<Value> {
    let mut out = asset_list_whole(conn, actor, a)?;
    for_its_reader(conn, actor, &mut out)?;
    Ok(out)
}

// --------------------------------------------------------------- projects

/// Whether a thread may name `project`: there, and on the thread's own
/// side of every sealed wall (`sees_thread`, both ways: a sealed
/// compartment's from outside it, an open one from sealed work). The
/// reducer's rule (`reduce::setting::project_seen`), so a wiki read or
/// write answers as every other command does. A thread sees its own
/// project's work unless it straddles: then it names none, its own
/// included.
fn project_seen(conn: &Connection, row: &Thread, project: &ProjectId) -> R<bool> {
    let look = crate::registry::Look(conn);
    if look.project(project)?.is_none() {
        return Ok(false);
    }
    let work = Reaching::work(reach_ctx_of(Some(project), &look)?);
    Ok(sees_thread(&reaching_of(row, &look)?, &work))
}

/// A thread naming a project: one it may not see (not there, or across a
/// sealed wall either way, or any at all when it straddles) is refused as
/// not there, the same way either way (`reduce::setting::guard`), before
/// anything else is said of it; only one it may see goes on to be refused
/// as another project's.
///
/// A straddler's own project left implicit (`project: None`) is refused
/// the same way, as not there: it sees no project's wiki, its own
/// included. One outside projects naming none is told it has no wiki, as
/// before.
fn thread_names(conn: &Connection, row: &Thread, given: Option<&ProjectId>) -> R<()> {
    let missing = |project: &ProjectId| ctx::no(Rejected::not_found(RowRef::new(RowKind::Project, project.as_str())));
    match (given, &row.project) {
        (Some(given), _) if !project_seen(conn, row, given)? => missing(given),
        (None, Some(own)) if crate::reduce::reach::straddles_at(row, &crate::registry::Look(conn))? => missing(own),
        _ => Ok(()),
    }
}

/// The project a read is of, for the one asking.
fn project_of(conn: &Connection, actor: &Actor, given: Option<&ProjectId>) -> R<Project> {
    match actor {
        Actor::Thread { thread } => {
            let row: Thread = ctx::need(conn, thread.as_str())?;
            thread_names(conn, &row, given)?;
            let Some(own) = row.project else {
                return not_allowed("a thread outside any project has no wiki");
            };
            if given.is_some_and(|given| *given != own) {
                return not_allowed("a thread reads and writes its own project's wiki alone");
            }
            ctx::need(conn, own.as_str())
        }
        Actor::Member { .. } | Actor::Hub | Actor::Outside { .. } => match given {
            Some(project) => ctx::need(conn, project.as_str()),
            None => invalid("name the project whose wiki to read: `project`"),
        },
        Actor::Routine { .. } => not_allowed("a routine's run reads no wiki"),
        Actor::Page { .. } => not_allowed("a page reads the wiki as the member viewing it"),
    }
}

/// The project a wiki command writes to, for the one sending it: a thread
/// its own project's alone (so nothing reaches a sealed compartment from
/// outside it), the member and the hub any project they name. The
/// reducer's rule for every wiki command (`reduce::wiki::project_for`), and
/// the hub's before it keeps a wiki picture's bytes ([`asset_admit`]), so
/// both refuse in the same words.
pub(crate) fn project_to_write(conn: &Connection, actor: &Actor, given: Option<&ProjectId>) -> R<Project> {
    match actor {
        Actor::Thread { thread } => {
            let row: Thread = ctx::need(conn, thread.as_str())?;
            // A project that is not there, and one across a sealed wall,
            // read alike (`setting::guard`): nothing, never another
            // project's.
            thread_names(conn, &row, given)?;
            let Some(own) = row.project else {
                return not_allowed("a thread outside any project has no wiki");
            };
            if given.is_some_and(|given| *given != own) {
                return not_allowed("a thread reads and writes its own project's wiki alone");
            }
            ctx::need(conn, own.as_str())
        }
        Actor::Member { .. } | Actor::Hub => match given {
            Some(project) => ctx::need(conn, project.as_str()),
            None => invalid("name the project whose wiki it is: `project`"),
        },
        _ => not_allowed("a project's wiki is written by its threads, the member or the hub"),
    }
}

/// Whether a wiki has room for one more picture: refused, in the words
/// the reducer and the hub both give, once it keeps
/// [`WIKI_ASSET_PROJECT_MOST`]. Counted in SQLite, never by reading every
/// id it keeps.
pub(crate) fn asset_room(conn: &Connection, wiki: &Wiki) -> R<()> {
    let (cond, key) = of_cond(&wiki.of());
    let kept = ctx::count(conn, RowKind::WikiAsset, &cond, &[key])?;
    if kept >= WIKI_ASSET_PROJECT_MOST as i64 {
        return invalid(format!("{} keeps at most {WIKI_ASSET_PROJECT_MOST} pictures: reuse one `wiki_asset_list` gives", wiki.name()));
    }
    Ok(())
}

/// Whether the one asking is a contact's conversation (a group's too):
/// what is written from one is held to [`CONTACT_WIKI_PAGES_MOST`] and
/// its kin.
pub(crate) fn from_contact_conversation(conn: &Connection, actor: &Actor) -> R<bool> {
    Ok(matches!(actor, Actor::Thread { .. }) && matches!(caller_of(conn, actor)?, Caller::Contact(_) | Caller::Sealed { conversation: true }))
}

/// Who wrote what in a contact wiki, as its caps count it: a thread whose
/// sessions are a contact's (tagged or not) wrote from a conversation; the
/// member, the hub, the owner's own threads and threads of work never did.
/// A removed thread is read as the record keeps it (`registry::any_thread`,
/// its ownership stamped when removed), so the owner's side stays his; a
/// thread the record never had counts as a conversation's (it fails
/// closed). Each thread is told once.
pub(crate) struct ConversationWriters<'a> {
    conn: &'a Connection,
    owners: crate::reduce::assistant::Owners<'a>,
    told: std::collections::HashMap<ThreadId, bool>,
}

impl<'a> ConversationWriters<'a> {
    pub(crate) fn of(conn: &'a Connection) -> R<ConversationWriters<'a>> {
        Ok(ConversationWriters { conn, owners: crate::reduce::assistant::Owners::of(conn)?, told: std::collections::HashMap::new() })
    }

    /// Whether `by` wrote from a contact's conversation; one not known
    /// (None) did, so it fails closed.
    pub(crate) fn wrote_known(&mut self, by: Option<&Actor>) -> R<bool> {
        match by {
            Some(by) => self.wrote(by),
            None => Ok(true),
        }
    }

    /// Whether `by` wrote from a contact's conversation.
    pub(crate) fn wrote(&mut self, by: &Actor) -> R<bool> {
        let Actor::Thread { thread } = by else { return Ok(false) };
        if let Some(told) = self.told.get(thread) {
            return Ok(*told);
        }
        let told = match crate::reduce::registry::any_thread(self.conn, thread.as_str())? {
            None => true,
            Some(row) => {
                let whose = self.owners.whose(&row)?;
                !whose.owners() && matches!(whose, crate::reduce::assistant::Whose::Tagged(_) | crate::reduce::assistant::Whose::Contact { .. })
            }
        };
        self.told.insert(thread.clone(), told);
        Ok(told)
    }
}

/// One version of a page of a contact wiki, as its caps read it: whose
/// page, which version, when and by whom (never its words).
pub(crate) struct VersionWritten {
    pub(crate) page: String,
    pub(crate) version: u64,
    pub(crate) at: Millis,
    /// None: its writer cannot be read, so it counts as a conversation's.
    pub(crate) by: Option<Actor>,
}

/// The versions of a contact wiki's pages (archived ones too) that its
/// room is counted from ([`crate::reduce::wiki::outsider_room`]): every
/// page's first, which says who made it, and those written at or after
/// `since`. Bounded (m4): never every revision ever kept. Firsts come by
/// the `(page, version)` index, one a page; the window's walk only the
/// pages changed at or after `since` (a page's `updated_at` is its newest
/// version's), each newest first through the same index, stopping at the
/// first version written before it. A page's versions are written in
/// order, so none older is in the window.
pub(crate) fn contact_wiki_versions(conn: &Connection, contact: &ContactId, since: Millis) -> R<Vec<VersionWritten>> {
    let read = |row: &rusqlite::Row<'_>| -> rusqlite::Result<VersionWritten> {
        let (page, version, at, by) = (row.get::<_, String>(0)?, row.get::<_, Option<i64>>(1)?, row.get::<_, Option<i64>>(2)?, row.get::<_, Option<String>>(3)?);
        let by = by.and_then(|by| serde_json::from_str::<Actor>(&by).ok());
        Ok(VersionWritten { page, version: version.unwrap_or(0).max(0) as u64, at: at.unwrap_or(0), by })
    };
    let mut out = Vec::new();
    let mut firsts = conn.prepare_cached(&contact_wiki_firsts_sql())?;
    for row in firsts.query_map([contact.as_str()], read)? {
        out.push(row?);
    }
    let mut changed = conn.prepare_cached(&contact_wiki_changed_sql())?;
    let pages: Vec<String> = changed.query_map(rusqlite::params![contact.as_str(), since], |row| row.get::<_, String>(0))?.collect::<rusqlite::Result<_>>()?;
    let mut walk = conn.prepare_cached(&contact_wiki_page_versions_sql())?;
    for page in pages {
        let mut rows = walk.query([page.as_str()])?;
        while let Some(row) = rows.next()? {
            let v = read(row)?;
            if v.at < since {
                break;
            }
            // A first is read already.
            if v.version != 1 {
                out.push(v);
            }
        }
    }
    Ok(out)
}

/// Every page's first version of a contact wiki (`?1`): one a page, by the
/// revisions' `(page, version)` index.
pub(crate) fn contact_wiki_firsts_sql() -> String {
    format!(
        "SELECT page, version, json_extract(body, '$.created_at'), json_extract(body, '$.updated_by') FROM {} \
         WHERE gone = 0 AND version = 1 AND page IN (SELECT id FROM {} WHERE gone = 0 AND contact = ?1)",
        crate::schema::table(RowKind::WikiRevision),
        crate::schema::table(RowKind::WikiPage),
    )
}

/// A contact wiki's (`?1`) pages changed at or after `?2`, by the pages'
/// index on `contact`.
pub(crate) fn contact_wiki_changed_sql() -> String {
    format!(
        "SELECT id FROM {} WHERE gone = 0 AND contact = ?1 AND COALESCE(json_extract(body, '$.updated_at'), ?2) >= ?2",
        crate::schema::table(RowKind::WikiPage),
    )
}

/// One page's (`?1`) versions, newest first, by the revisions' `(page,
/// version)` index.
pub(crate) fn contact_wiki_page_versions_sql() -> String {
    format!(
        "SELECT page, version, json_extract(body, '$.created_at'), json_extract(body, '$.updated_by') FROM {} \
         WHERE gone = 0 AND page = ?1 ORDER BY version DESC",
        crate::schema::table(RowKind::WikiRevision),
    )
}

/// A contact wiki's room for one more picture uploaded from a contact's
/// conversation: [`CONTACT_WIKI_ASSETS_MOST`] of those conversations
/// uploaded (none the owner's side did counts). The owner's side is held
/// to [`asset_room`] alone.
pub(crate) fn outsider_asset_room(conn: &Connection, actor: &Actor, wiki: &Wiki) -> R<()> {
    let Wiki::Contact(contact) = wiki else { return Ok(()) };
    if !from_contact_conversation(conn, actor)? {
        return Ok(());
    }
    let mut writers = ConversationWriters::of(conn)?;
    let mut kept = 0;
    for asset in ctx::list::<WikiAsset>(conn, "contact = ?", &[Sql::Text(contact.id.to_string())])? {
        if writers.wrote(&asset.created_by)? {
            kept += 1;
        }
    }
    if kept >= CONTACT_WIKI_ASSETS_MOST {
        return invalid(format!("{}'s wiki keeps at most {CONTACT_WIKI_ASSETS_MOST} pictures uploaded from a conversation: reuse one `wiki_asset_list` gives", contact.name_or_kind()));
    }
    Ok(())
}

/// The record's word on an upload before the hub keeps its bytes
/// (`wiki.asset_upload`), so a refused one never leaves a file behind: the
/// sender's wiki as every wiki command takes it, and room for one more
/// picture unless that wiki has these bytes already. Whether it has them
/// (then nothing is written: the upload gives the asset it has). The
/// reducer checks it all again, and its word is the last.
pub(crate) fn asset_admit(conn: &Connection, actor: &Actor, project: Option<&ProjectId>, contact: Option<&ContactId>, at: &str) -> R<(WikiOf, bool)> {
    let wiki = scope_to_write(conn, actor, project, contact)?;
    let of = wiki.of();
    let had = !ctx::keys(conn, RowKind::WikiAsset, &format!("{} = ? AND at = ?", of.column()), &[Sql::Text(of.key().to_owned()), Sql::Text(at.to_owned())])?.is_empty();
    if !had {
        asset_room(conn, &wiki)?;
        outsider_asset_room(conn, actor, &wiki)?;
    }
    Ok((of, had))
}

/// A wiki's pages, archived ones too or not.
pub(crate) fn pages_of(conn: &Connection, of: &WikiOf, archived: bool) -> R<Vec<WikiPage>> {
    let (cond, key) = of_cond(of);
    let cond = if archived { cond } else { format!("{cond} AND archived = 0") };
    ctx::list(conn, &cond, &[key])
}

fn pages(conn: &Connection, project: &ProjectId, archived: bool) -> R<Vec<WikiPage>> {
    pages_of(conn, &WikiOf::Project { project: project.clone() }, archived)
}

fn page(conn: &Connection, wiki: &Wiki, slug: &str) -> R<WikiPage> {
    let slug = slug.trim();
    wiki_slug_known(slug).or_else(invalid)?;
    let of = wiki.of();
    let mut found: Vec<WikiPage> = ctx::list(conn, &format!("{} = ? AND slug = ?", of.column()), &[Sql::Text(of.key().to_owned()), Sql::Text(slug.to_owned())])?;
    match found.pop() {
        Some(page) => Ok(page),
        None => invalid(format!("{} has no page `{slug}`: `wiki_index` lists its pages{}", wiki.name(), missing_hint(conn, &wiki.of(), slug).unwrap_or_default())),
    }
}

/// The most pages a missing page's hint names.
const MISSING_HINT_MOST: usize = 5;

/// What a read of a missing page under a folder is told besides: up to
/// [`MISSING_HINT_MOST`] pages that are in that folder (the slug's own,
/// before its last `/`), by slug, or that there is nothing under it, so a
/// thread guessing a slug sees at once what is there instead of looking
/// again. A slug at the root (no `/`) is told nothing more. Best effort:
/// a failure here never hides the refusal it adds to.
fn missing_hint(conn: &Connection, of: &WikiOf, slug: &str) -> R<String> {
    let Some(folder) = wiki_folder(slug) else {
        return Ok(String::new());
    };
    let under = format!("{folder}/");
    let (listed, counted) = missing_hint_sql(of);
    let params = [Sql::Text(of.key().to_owned()), Sql::Text(under.clone()), Sql::Text(format!("{folder}0"))];
    let there: Vec<String> = conn.prepare_cached(&listed)?.query_map(rusqlite::params_from_iter(params.iter()), |row| row.get(0))?.collect::<Result<_, _>>()?;
    if there.is_empty() {
        return Ok(format!("; nothing under `{under}`"));
    }
    // Five named: how many more, counted over the folder's range of the
    // index, each page's row looked up for whether it is live, no body
    // parsed ([`missing_hint_sql`]).
    let more = if there.len() < MISSING_HINT_MOST {
        0
    } else {
        let total: i64 = conn.prepare_cached(&counted)?.query_row(rusqlite::params_from_iter(params.iter()), |row| row.get(0))?;
        usize::try_from(total).unwrap_or(usize::MAX).saturating_sub(MISSING_HINT_MOST)
    };
    let named = there.iter().map(|other| format!("`{other}`")).collect::<Vec<_>>().join(", ");
    Ok(match more {
        0 => format!("; under `{under}`: {named}"),
        more => format!("; under `{under}`: {named} and {more} more (`wiki_index` with `prefix`)"),
    })
}

/// The SQL [`missing_hint`] reads a wiki's live pages under a folder with
/// (the first [`MISSING_HINT_MOST`] slugs, and how many in all): only the
/// folder's range of the wiki's unique `(wiki, slug)` index, in its order,
/// never a page's body given or parsed. Not on the index alone: it holds
/// neither `gone` nor `archived`, so each slug in the range has its row
/// looked up by key, and `archived` is kept after `body`
/// (`schema::kinds_ddl`), so a long body's overflow pages may be walked to
/// reach it. The list stops at its limit; the count looks up every page
/// of the folder, so it grows with the folder. Should `slow_fast_read`
/// lines name `wiki.read`, an index on `(wiki, archived, gone, slug)`
/// would cover both, but not by being added alone: `INDEXED BY` pins the
/// slug index here, so the pin moves to the new one too, for a project's
/// wiki (`r_wiki_page_slug`) and a contact's (`r_wiki_page_contact_slug`),
/// and with it the plan `a_missing_wiki_pages_hint_is_read_through_the_slug_index`
/// expects. `?1` the wiki's key; the folder never its own page, as a slug
/// range from `?2` (`folder/`) up to, not including, `?3` (`folder0`, `0`
/// the byte after `/`), so `folder-x` and `folder0/x` are left out as
/// [`wiki_under`] leaves them.
fn missing_hint_sql(of: &WikiOf) -> (String, String) {
    let index = match of {
        WikiOf::Project { .. } => "r_wiki_page_slug",
        WikiOf::Contact { .. } => "r_wiki_page_contact_slug",
    };
    let from = format!(
        "FROM {} INDEXED BY {index} WHERE gone = 0 AND {} = ?1 AND archived = 0 AND slug >= ?2 AND slug < ?3",
        crate::schema::table(RowKind::WikiPage),
        of.column()
    );
    (format!("SELECT slug {from} ORDER BY slug LIMIT {MISSING_HINT_MOST}"), format!("SELECT COUNT(*) {from}"))
}

/// A page's revisions, newest first: those older than version `before`, or
/// all of them, at most `limit`.
fn revisions(conn: &Connection, page: &WikiPageId, before: Option<u32>, limit: u32) -> R<Vec<WikiRevision>> {
    let sql = format!("SELECT body FROM {} WHERE gone = 0 AND page = ? AND version < ? ORDER BY version DESC LIMIT ?", crate::schema::table(RowKind::WikiRevision));
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut rows = stmt.query(rusqlite::params![page.as_str(), before.map_or(i64::MAX, i64::from), limit as i64])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let body: String = row.get(0)?;
        out.push(serde_json::from_str(&body)?);
    }
    Ok(out)
}

/// One wiki's index: its pages (under `prefix`, archived too or not) in
/// order, and the folders they sit in.
fn one_index(conn: &Connection, of: &WikiOf, prefix: Option<&str>, archived: bool, now: Millis) -> R<(Vec<WikiIndexEntry>, Vec<WikiFolderSummary>)> {
    let mut all = pages_of(conn, of, archived)?;
    if let Some(prefix) = prefix {
        all.retain(|page| wiki_under(&page.slug, prefix));
    }
    wiki_order(&mut all, now);
    let entries: Vec<WikiIndexEntry> = all.iter().map(|p| WikiIndexEntry::of(p, now)).collect();
    // The folders the listed pages sit in: under the prefix alone, so a
    // subwiki's listing sums up its own folders.
    let folders: Vec<WikiFolderSummary> = wiki_folders(&all, now)
        .into_iter()
        .filter(|folder| prefix.is_none_or(|prefix| wiki_under(&folder.folder, prefix)))
        .collect();
    Ok((entries, folders))
}

/// `wiki.index`: one wiki's pages; with `all_contacts`, every contact wiki
/// the caller reads (by name and id, how many pages, whether it may write
/// it: never an address); in a group left at its default, its people's
/// wikis, each whole.
fn index_whole(conn: &Connection, actor: &Actor, a: &WikiIndexArgs, now: Millis) -> R<Value> {
    let prefix = wiki_prefix(a.prefix.as_deref()).or_else(invalid)?;
    if a.all_contacts && a.contact.is_some() {
        return invalid("`all_contacts` lists every contact wiki: name no `contact` with it");
    }
    if a.contact.is_none() {
        if let Some(listed) = contacts_listed(conn, actor, a.project.as_ref(), a.all_contacts)? {
            if a.all_contacts {
                let mut out = Vec::with_capacity(listed.len());
                for (contact, writes) in listed {
                    let of = WikiOf::Contact { contact: contact.id.clone() };
                    let count = ctx::keys(conn, RowKind::WikiPage, "contact = ? AND archived = 0", &[Sql::Text(of.key().to_owned())])?.len();
                    out.push(json!({ "contact": contact.id, "name": contact.name_for(actor), "owner": contact.tier() == Tier::Owner, "writable": writes, "page_count": count }));
                }
                return Ok(json!({ "contacts": out }));
            }
            let mut out = Vec::with_capacity(listed.len());
            for (contact, writes) in listed {
                let of = WikiOf::Contact { contact: contact.id.clone() };
                let (entries, folders) = one_index(conn, &of, prefix.as_deref(), a.archived, now)?;
                out.push(json!({ "contact": contact.id, "name": contact.name_for(actor), "writable": writes, "pages": entries, "folders": folders }));
            }
            let mut answer = json!({ "contacts": out });
            if let Some(prefix) = prefix {
                answer["prefix"] = json!(prefix);
            }
            return Ok(answer);
        }
    }
    let wiki = scope_to_read(conn, actor, a.project.as_ref(), a.contact.as_ref())?;
    let (entries, folders) = one_index(conn, &wiki.of(), prefix.as_deref(), a.archived, now)?;
    let mut out = json!({ "pages": entries, "folders": folders });
    wiki.tag(actor, &mut out);
    match &wiki {
        Wiki::Project(project) => {
            let schedule: Option<WikiReviewSchedule> = ctx::get(conn, project.id.as_str())?;
            out["schedule"] = json!(schedule);
        }
        Wiki::Contact(_) => out["writable"] = json!(writable(conn, actor, &wiki)?),
    }
    if let Some(prefix) = prefix {
        out["prefix"] = json!(prefix);
    }
    Ok(out)
}

fn read_whole(conn: &Connection, actor: &Actor, caller: Caller, a: &WikiReadArgs, now: Millis) -> R<Value> {
    let wiki = scope_for_caller(conn, caller, actor, a.project.as_ref(), a.contact.as_ref(), Need::Read)?;
    let page = page(conn, &wiki, &a.slug)?;
    let freshness = page.freshness(now);
    let mut out = match a.version {
        None => json!({ "page": page, "freshness": freshness, "body_over_soft_limit": page.body.len() > WIKI_BODY_SOFT }),
        Some(v) if v == page.version => json!({ "page": page, "freshness": freshness }),
        Some(v) => {
            let key = wiki_revision_key(&page.id, v);
            let Some(rev): Option<WikiRevision> = ctx::get(conn, &key)? else {
                return invalid(format!("the page `{}` has no version {v}: it is at version {}", page.slug, page.version));
            };
            json!({ "revision": rev, "current_version": page.version })
        }
    };
    wiki.tag(actor, &mut out);
    Ok(out)
}

/// Words as an FTS5 query: each one quoted, a prefix match on the last.
fn match_of(words: &str) -> Option<String> {
    let parts: Vec<String> = words
        .split_whitespace()
        .map(|w| w.replace('"', ""))
        .filter(|w| !w.is_empty())
        .map(|w| format!("\"{w}\""))
        .collect();
    let mut text = parts.join(" ");
    if text.is_empty() {
        return None;
    }
    text.push('*');
    Some(text)
}

fn search_whole(conn: &Connection, actor: &Actor, a: &WikiSearchArgs, now: Millis) -> R<Value> {
    let Some(query) = match_of(&a.query) else {
        return invalid("say what to search for: `query`");
    };
    let prefix = wiki_prefix(a.prefix.as_deref()).or_else(invalid)?;
    let limit = a.limit.unwrap_or(20).clamp(1, 100);
    if a.all_contacts && a.contact.is_some() {
        return invalid("`all_contacts` searches every contact wiki: name no `contact` with it");
    }
    // Several contact wikis at once (`all_contacts`, or a group's own):
    // one search over the readable contacts' rows alone.
    if a.contact.is_none() {
        if let Some(listed) = contacts_listed(conn, actor, a.project.as_ref(), a.all_contacts)? {
            let ids: Vec<&str> = listed.iter().map(|(c, _)| c.id.as_str()).collect();
            let mut stmt = conn.prepare_cached(
                "SELECT m.page, snippet(wiki_page_fts, 3, '**', '**', '...', 16) FROM wiki_page_fts \
                 JOIN wiki_fts m ON m.fts = wiki_page_fts.rowid \
                 WHERE wiki_page_fts MATCH ?1 AND m.contact IN (SELECT value FROM json_each(?2)) AND (?3 = 1 OR m.archived = 0) \
                 AND (?5 IS NULL OR wiki_page_fts.slug = ?5 OR substr(wiki_page_fts.slug, 1, length(?5) + 1) = ?5 || '/') \
                 ORDER BY bm25(wiki_page_fts) LIMIT ?4",
            )?;
            let hits: Vec<(String, String)> = stmt
                .query_map(rusqlite::params![query, serde_json::to_string(&ids)?, a.archived as i64, limit as i64, prefix], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<Result<_, _>>()?;
            let mut out = Vec::new();
            for (id, snippet) in hits {
                let Some(page): Option<WikiPage> = ctx::get(conn, &id)? else { continue };
                let Some((contact, _)) = listed.iter().find(|(c, _)| page.contact.as_ref() == Some(&c.id)) else { continue };
                let mut entry = serde_json::to_value(WikiIndexEntry::of(&page, now))?;
                entry["contact"] = json!(contact.id);
                entry["name"] = json!(contact.name_for(actor));
                entry["snippet"] = json!(snippet);
                out.push(entry);
            }
            let mut answer = json!({ "query": a.query, "pages": out });
            if let Some(prefix) = prefix {
                answer["prefix"] = json!(prefix);
            }
            return Ok(answer);
        }
    }
    let wiki = scope_to_read(conn, actor, a.project.as_ref(), a.contact.as_ref())?;
    let of = wiki.of();
    // Archived pages, and with a prefix the pages outside it (folder by
    // folder: `a/b` holds `a/b/c`, never `a/bc`), are left out in the
    // query itself, so the limit counts only pages the caller is shown.
    let sql = format!(
        "SELECT m.page, snippet(wiki_page_fts, 3, '**', '**', '...', 16) FROM wiki_page_fts \
         JOIN wiki_fts m ON m.fts = wiki_page_fts.rowid \
         WHERE wiki_page_fts MATCH ?1 AND m.{} = ?2 AND (?3 = 1 OR m.archived = 0) \
         AND (?5 IS NULL OR wiki_page_fts.slug = ?5 OR substr(wiki_page_fts.slug, 1, length(?5) + 1) = ?5 || '/') \
         ORDER BY bm25(wiki_page_fts) LIMIT ?4",
        of.column()
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let hits: Vec<(String, String)> = stmt
        .query_map(rusqlite::params![query, of.key(), a.archived as i64, limit as i64, prefix], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut out = Vec::new();
    for (id, snippet) in hits {
        let Some(page): Option<WikiPage> = ctx::get(conn, &id)? else { continue };
        let mut entry = serde_json::to_value(WikiIndexEntry::of(&page, now))?;
        entry["snippet"] = json!(snippet);
        out.push(entry);
    }
    let mut answer = json!({ "query": a.query, "pages": out });
    wiki.tag(actor, &mut answer);
    if let Some(prefix) = prefix {
        answer["prefix"] = json!(prefix);
    }
    Ok(answer)
}

/// The most characters of a page Memory's excerpt holds: its summary and
/// the sections that say most of what was asked.
const RECALL_EXCERPT_MOST: usize = 1_800;
/// The most sections or paragraphs an excerpt is drawn from.
const RECALL_SECTIONS_MOST: usize = 4;
/// The fewest characters a word is matched as the start of a longer one
/// with: a shorter one (`go`, `s3`) as a whole word only.
const RECALL_PREFIX_FEWEST: usize = 3;
/// The fewest characters of a word that alone brings a page in by a
/// search for any of the words.
const RECALL_LONE_WORD_FEWEST: usize = 5;
/// The most ways of writing one file's name (the paths to it) a search
/// looks for.
const RECALL_FILE_WORDS_MOST: usize = 1_000;
/// The most of a question's file names whose paths are read from the pages,
/// its first: each is looked for through all the project's text.
const RECALL_FILES_MOST: usize = 4;
/// The most bytes of a file's name, the path before it with it, whose paths
/// are read from the pages. A longer word is no file's, and one of some
/// 50,000 would pass SQLite's limit on a `LIKE` pattern and fail the search.
const RECALL_FILE_BYTES_MOST: usize = 1_024;

/// Words Memory never looks for in a wiki page, a standing rule or a role:
/// how a question is put, never what it is about (the hub's own list of
/// what a question looks for, `registry::COMMON`, and the shortest words).
pub(crate) const RECALL_STOPWORDS: &[&str] = &[
    "a", "i", "is", "to", "of", "on", "in", "it", "be", "do", "we", "my", "an", "as", "at", "by", "or", "if", "no", "so", "up", "us", "me",
    "he", "am", "the", "and", "for", "are", "was", "were", "what", "when", "where", "who", "why", "how", "did", "does", "has", "have",
    "had", "with", "that", "this", "from", "about", "into", "they", "them", "their", "you", "your", "our", "she", "her", "his", "him",
    "any", "can", "could", "would", "should", "will", "there", "been", "say", "said", "tell", "told", "ask", "asked", "last", "time",
    "know", "now", "before", "after", "then", "also", "just", "still", "get", "got", "its", "one", "all", "some", "yet", "not", "dont",
    "don", "whats", "currently", "current", "latest", "today", "anything", "something", "things", "thing", "need", "needs", "want",
    "wants", "please", "which", "whom", "whose", "use", "used", "using", "uses", "make", "made", "making", "take", "took", "give", "gave",
    "find", "found", "look", "looked", "worked", "working", "knew", "think", "thought", "well", "good", "back", "even", "very", "much",
    "more", "most", "many", "such", "only", "same", "than", "other", "these", "those", "here", "onto", "over", "under", "without",
    "between", "through", "during", "again", "both", "each", "either", "neither", "because", "while", "being", "having", "doing",
    "didn", "doesn", "isn", "aren", "wasn", "weren", "won", "cant", "cannot", "shouldn", "wouldn", "couldn", "really", "actually",
    "check", "help", "question", "exact", "exactly", "chosen", "identified", "agreed", "directly", "instead", "whether", "already",
    "supposed", "but", "let", "lets", "e.g", "i.e",
];

/// The words of a question as the wiki's index takes them (letters,
/// digits and `_-./` inside a word; nothing that reads as query syntax),
/// lower case, never one of [`RECALL_STOPWORDS`], a plural as its
/// singular (`crate::inflect::plural_stem`), each once. A word with a `.`
/// or a `/` in it is a file, a path or a host, looked for as it is written:
/// `store.rs` is no plural of `store.r`.
fn recall_terms(query: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for word in query.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/'))) {
        let word = word.trim_matches(|c: char| matches!(c, '_' | '-' | '.' | '/')).to_lowercase();
        if word.is_empty() || RECALL_STOPWORDS.contains(&word.as_str()) {
            continue;
        }
        let term = if word.contains(['.', '/']) { word } else { crate::inflect::plural_stem(&word) };
        if !out.contains(&term) {
            out.push(term);
        }
    }
    out
}

/// Each host of a question that a port follows (`localhost:5173`,
/// `https://boat.dev:8080`), and the port, by their places in its `terms`
/// ([`recall_terms`]), each pair once. A line of a file (`store.rs:3237`)
/// reads as one too.
fn recall_ports(query: &str, terms: &[String]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    let place = |word: &str| terms.iter().position(|term| term == word);
    for run in query.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | ':'))) {
        let words: Vec<String> = run.split(':').map(|word| word.trim_matches(|c: char| matches!(c, '_' | '-' | '.' | '/')).to_lowercase()).collect();
        for pair in words.windows(2) {
            if !reads_as_host(&pair[0]) || pair[1].is_empty() || !pair[1].chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if let (Some(host), Some(port)) = (place(&pair[0]), place(&pair[1])) {
                if !out.contains(&(host, port)) {
                    out.push((host, port));
                }
            }
        }
    }
    out
}

/// Whether the search indexes (`unicode61`) keep `c` in a word: a letter or
/// a digit, but for a circled or squared letter (`Ⓐ`, `🅰`), which Rust
/// counts as a letter and they drop.
pub(crate) fn in_word(c: char) -> bool {
    c.is_alphanumeric() && !matches!(c, '\u{24B6}'..='\u{24E9}' | '\u{1F130}'..='\u{1F149}' | '\u{1F150}'..='\u{1F169}' | '\u{1F170}'..='\u{1F189}')
}

/// Whether a word is long enough to be matched as the start of a longer
/// one: [`RECALL_PREFIX_FEWEST`] characters, or two where it has a Chinese,
/// Japanese or Korean one. An index keeps a run of those as one word, so
/// `部署` is found in `部署计划` only as its start.
pub(crate) fn long_enough(word: &str) -> bool {
    let dense = |c: char| {
        matches!(c, '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7A3}'
            | '\u{F900}'..='\u{FAFF}' | '\u{FF66}'..='\u{FF9F}' | '\u{20000}'..='\u{323AF}')
    };
    word.chars().count() >= if word.chars().any(dense) { 2 } else { RECALL_PREFIX_FEWEST }
}

/// Whether a word's last part (`v1.2`: `2`) is matched as the start of a
/// longer one: [`long_enough`], and never a number (`731` never finds
/// `7311`, nor `2026` every timestamp in it).
pub(crate) fn prefixes(term: &str) -> bool {
    let last = term.rsplit(|c: char| !in_word(c)).find(|part| !part.is_empty()).unwrap_or("");
    long_enough(last) && !last.chars().all(|c| c.is_ascii_digit())
}

/// The fewest characters a word's inflectional stem ([`fetch_stem`]) has
/// to be searched for in its place.
const RECALL_STEM_FEWEST: usize = 4;

/// What a word is searched for by as the start of a word, to fetch the
/// pages that may say it: its inflectional stem (`scheduled`: `schedul`;
/// `policies`: `polic`, so `policies` is fetched as well as `policy`) where
/// it is one word of letters that [`prefixes`] and the stem keeps
/// [`RECALL_STEM_FEWEST`] characters, else the word itself. What a page
/// fetched so says is checked word by word ([`says`]).
fn fetch_stem(term: &str) -> String {
    if !prefixes(term) || !term.chars().all(|c| c.is_ascii_alphabetic()) {
        return term.to_owned();
    }
    let mut stem = crate::inflect::inflect_stem(term);
    let b = stem.as_bytes();
    if b.len() > RECALL_STEM_FEWEST && b[b.len() - 1] == b'y' && !matches!(b[b.len() - 2], b'a' | b'e' | b'i' | b'o' | b'u') {
        stem.pop();
    }
    if stem.chars().count() >= RECALL_STEM_FEWEST.min(term.chars().count()) {
        stem
    } else {
        term.to_owned()
    }
}

/// Whether a word reads as a host (`boat.dev`, `localhost:5173`), whose web
/// address the search indexes keep with its slashes (`//boat.dev/docs`): a
/// full stop inside what is before its first `/` or `:`, or `localhost`. A
/// file's name (`store.rs`) and a version read as one too.
pub(crate) fn reads_as_host(word: &str) -> bool {
    let name = word.split(['/', ':']).next().unwrap_or(word);
    name == "localhost" || name.trim_matches('.').contains('.')
}

/// One word as an FTS5 clause: quoted, and matched as the start of a word
/// (by its stem, [`fetch_stem`]) only where its last part [`prefixes`]. One
/// with a full stop in it that is matched whole (`store.rs`, `v1.2`) is
/// found at a sentence's end too, whose full stop the index keeps, and one
/// that [`reads_as_host`] in a web address on it.
fn recall_clause(term: &str) -> String {
    let word = fetch_stem(term).replace('"', "");
    let host = reads_as_host(term);
    match prefixes(term) {
        true if host => format!("(\"{word}\"* OR \"//{word}\"*)"),
        true => format!("\"{word}\"*"),
        false if host => format!("(\"{word}\" OR \"{word}.\" OR \"{word}/\"* OR \"//{word}\" OR \"//{word}.\" OR \"//{word}/\"*)"),
        false if term.contains('.') => format!("(\"{word}\" OR \"{word}.\")"),
        false => format!("\"{word}\""),
    }
}

/// Whether a word reads as a file's name, a path before it or not
/// (`store.rs`, `src/store.rs`): a full stop in its last part, and a letter
/// after it. A version (`v1.2`) is none.
fn names_file(term: &str) -> bool {
    let name = term.rsplit('/').next().unwrap_or(term);
    name.rsplit_once('.').is_some_and(|(stem, ending)| !stem.is_empty() && ending.chars().any(char::is_alphabetic))
}

/// The words of `text`, as the wiki's index keeps them, that name each of
/// `files` in a way [`recall_clause`] does not look for, into its place in
/// `out`: at the end of a path (`crates/record/src/store.rs`), or in marks
/// the index keeps (`_store.rs_`). The name whole, never the end of another
/// (`datastore.rs`). `files` are in lower case, each with a full stop in it
/// ([`names_file`]), so only a word with one is put in lower case, once for
/// them all.
fn file_words(text: &str, files: &[&str], out: &mut [BTreeSet<String>]) {
    for word in text.split(|c: char| !(in_word(c) || matches!(c, '_' | '-' | '.' | '/'))) {
        if !word.contains('.') {
            continue;
        }
        let word = word.to_lowercase();
        let name = word.trim_matches(|c: char| matches!(c, '_' | '-' | '.' | '/'));
        let bare = word.strip_prefix("//").unwrap_or(&word);
        for (&file, words) in files.iter().zip(out.iter_mut()) {
            let named = name.strip_suffix(file).is_some_and(|path| path.is_empty() || path.ends_with('/'));
            if named && bare != file && bare.strip_suffix('.') != Some(file) {
                words.insert(word.clone());
            }
        }
    }
}

/// Each of `terms` as its clause ([`recall_clause`]), a file's name with
/// every word that names it in the project's live pages ([`file_words`], at
/// most [`RECALL_FILE_WORDS_MOST`]). The index keeps a path as one word and
/// finds a word by its start alone, so those are read from the pages
/// themselves, and only for a question that names a file, for its first
/// [`RECALL_FILES_MOST`] of at most [`RECALL_FILE_BYTES_MOST`]. (`CROSS
/// JOIN`: this project's rows first, or SQLite reads every project's
/// pages.)
///
/// Join them with `AND` or `OR`, never a space: FTS5 reads a space as `AND`
/// between words alone, and refuses it beside a clause in brackets.
fn recall_clauses(conn: &Connection, project: &ProjectId, terms: &[String]) -> R<Vec<String>> {
    let mut clauses: Vec<String> = terms.iter().map(|term| recall_clause(term)).collect();
    let files: Vec<usize> = (0..terms.len()).filter(|&n| terms[n].len() <= RECALL_FILE_BYTES_MOST && names_file(&terms[n])).take(RECALL_FILES_MOST).collect();
    if files.is_empty() {
        return Ok(clauses);
    }
    let holding: Vec<String> = files.iter().map(|&n| format!("%{}%", terms[n].replace('_', "\\_"))).collect();
    let mut stmt = conn.prepare_cached(
        "SELECT f.slug, f.title, f.summary, f.body FROM wiki_fts m CROSS JOIN wiki_page_fts f ON f.rowid = m.fts \
         WHERE m.project = ?1 AND m.archived = 0 AND EXISTS (SELECT 1 FROM json_each(?2) AS n \
         WHERE f.body LIKE n.value ESCAPE '\\' OR f.summary LIKE n.value ESCAPE '\\' OR f.title LIKE n.value ESCAPE '\\' OR f.slug LIKE n.value ESCAPE '\\')",
    )?;
    let mut rows = stmt.query(rusqlite::params![project.to_string(), serde_json::to_string(&holding)?])?;
    let names: Vec<&str> = files.iter().map(|&n| terms[n].as_str()).collect();
    let mut found: Vec<BTreeSet<String>> = vec![BTreeSet::new(); files.len()];
    while let Some(row) = rows.next()? {
        for column in 0..4 {
            let text: String = row.get(column)?;
            file_words(&text, &names, &mut found);
        }
    }
    for (words, &n) in found.iter().zip(&files) {
        if !words.is_empty() {
            let words: Vec<String> = words.iter().take(RECALL_FILE_WORDS_MOST).map(|word| format!("\"{word}\"")).collect();
            clauses[n] = format!("({} OR {})", clauses[n], words.join(" OR "));
        }
    }
    Ok(clauses)
}

/// The searches for a question's every word, the likeliest first, from the
/// `clauses` of its `terms` ([`recall_clauses`]): where it gives a host's
/// port (`ports`, [`recall_ports`]), the pages that say the two together,
/// then those that say them anywhere. The index parts a web address at its
/// `:` alone (`http://localhost:5173/inbox`: `http`, `//localhost`,
/// `5173/inbox`), so a port is looked for at a sentence's end too, and with
/// a path after it only right after its host: `clauses` is given that.
fn recall_every(terms: &[String], ports: &[(usize, usize)], clauses: &mut [String]) -> Vec<String> {
    if ports.is_empty() {
        return vec![clauses.join(" AND ")];
    }
    let mut together: Vec<String> = (0..terms.len()).filter(|n| !ports.iter().any(|(host, port)| n == host || n == port)).map(|n| clauses[n].clone()).collect();
    for &(host, port) in ports {
        let place = format!("{}:{}", terms[host], terms[port]);
        let with_path = format!("\"{place}/\"* OR \"//{place}/\"*");
        together.push(format!("(\"{place}\" OR \"{place}.\" OR \"//{place}\" OR \"//{place}.\" OR {with_path})"));
        clauses[port] = format!("({} OR \"{}.\" OR {with_path})", clauses[port], terms[port]);
    }
    vec![together.join(" AND "), clauses.join(" AND ")]
}

/// The words of a text as they are compared with a question's: lower case,
/// split at anything but a letter or a digit.
fn words_of(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

/// Whether a text's `words` say `term`, as the search finds it: its parts
/// (`acme.test`: `acme`, `test`) one after another, each whole but the
/// last, which starts a word where it [`prefixes`] and is whole where not.
/// Never inside a word (`a.b` is not in `data.base`).
fn says(words: &[String], term: &str) -> bool {
    let parts: Vec<&str> = term.split(|c: char| !c.is_alphanumeric()).filter(|part| !part.is_empty()).collect();
    if parts.is_empty() {
        return false;
    }
    let prefix = prefixes(term);
    // One word: as any of its forms (`scheduled` is said by `schedule`,
    // never `passed` by `password`).
    if parts.len() == 1 && prefix {
        return words.iter().any(|word| crate::inflect::says_term(word, parts[0]));
    }
    words.windows(parts.len()).any(|run| {
        run.iter().zip(&parts).enumerate().all(|(n, (word, part))| if n + 1 == parts.len() && prefix { word.starts_with(part) } else { word == part })
    })
}

/// Which of `terms` a text says.
fn said_terms(text: &str, terms: &[String]) -> Vec<bool> {
    let words = words_of(&text.to_lowercase());
    terms.iter().map(|term| says(&words, term)).collect()
}

/// At most `most` characters of `text`, cut at a word's end, `…` where
/// it is cut.
fn cut_words(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let kept: String = text.chars().take(most.saturating_sub(1)).collect();
    let at = kept.rfind(char::is_whitespace).filter(|&at| at > kept.len() / 2).unwrap_or(kept.len());
    format!("{}…", kept[..at].trim_end())
}

/// `most` characters of a long text around where it first says one of
/// `terms`: from a little before it, at the start of a word, cut at
/// words, `…` where it is cut.
fn around(text: &str, terms: &[String], most: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= most {
        return text.to_owned();
    }
    // One lower-case character for each, so places stay the text's own.
    let lower: Vec<char> = chars.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let first = terms
        .iter()
        .filter_map(|term| {
            let term: Vec<char> = term.chars().collect();
            (!term.is_empty()).then(|| (0..lower.len()).find(|&at| lower[at..].starts_with(&term))).flatten()
        })
        .min()
        .unwrap_or(0);
    // A fifth of the room before it, from the start of a word.
    let mut from = first.saturating_sub(most / 5);
    while from > 0 && from < first && !chars[from - 1].is_whitespace() {
        from += 1;
    }
    let rest: String = chars[from..].iter().collect();
    let body = cut_words(rest.trim_start(), most.saturating_sub(usize::from(from > 0)));
    if from > 0 {
        format!("…{body}")
    } else {
        body
    }
}

/// A page's sections and paragraphs, in order, each with the heading it is
/// under: a heading starts a section, and a blank line a paragraph.
fn sections(body: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut heading = String::new();
    let mut para: Vec<&str> = Vec::new();
    let flush = |heading: &str, para: &mut Vec<&str>, out: &mut Vec<(String, String)>| {
        let text = para.iter().map(|line| line.trim()).filter(|line| !line.is_empty()).collect::<Vec<_>>().join(" ");
        if !text.is_empty() {
            out.push((heading.to_owned(), text));
        }
        para.clear();
    };
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            flush(&heading, &mut para, &mut out);
            heading = trimmed.trim_start_matches('#').trim().to_owned();
        } else if trimmed.is_empty() {
            flush(&heading, &mut para, &mut out);
        } else {
            para.push(line);
        }
    }
    flush(&heading, &mut para, &mut out);
    out
}

/// How much each of `terms` tells about which part of a page answers:
/// longer words more (the root of their length), and words fewer of the
/// page's `parts` say far more (`ln((parts + 1) / saying)`), so a section
/// with the question's one distinctive word beats an overview with its
/// words every section says.
fn term_weights(parts: &[(String, String)], terms: &[String]) -> Vec<f64> {
    let total = parts.len() as f64;
    let saying: Vec<usize> = (0..terms.len())
        .map(|t| parts.iter().filter(|(heading, text)| said_terms(heading, &terms[t..=t])[0] || said_terms(text, &terms[t..=t])[0]).count())
        .collect();
    terms.iter().zip(saying).map(|(term, saying)| (term.chars().count() as f64).sqrt() * ((total + 1.0) / saying.max(1) as f64).ln()).collect()
}

/// What Memory is given of a page for a question: its summary (where it
/// says something its chosen sections do not), then the
/// [`RECALL_SECTIONS_MOST`] sections or paragraphs that say most of what
/// tells (each of `terms` it says, weighed by [`term_weights`]; a heading
/// that says one counts half besides), in the page's order, each under its
/// heading, joined by ` … `; at most [`RECALL_EXCERPT_MOST`] characters,
/// cut at words, a section deep in a long page as much as its first. Where
/// no part of the body says any, its first paragraphs.
pub(crate) fn recall_excerpt(summary: &str, body: &str, terms: &[String]) -> String {
    let parts = sections(body);
    let weights = term_weights(&parts, terms);
    let weigh = |said: Vec<bool>| said.iter().zip(&weights).filter(|(said, _)| **said).map(|(_, weight)| weight).sum::<f64>();
    let mut scored: Vec<(usize, f64)> = parts
        .iter()
        .enumerate()
        .map(|(i, (heading, text))| (i, weigh(said_terms(text, terms)) + 0.5 * weigh(said_terms(heading, terms))))
        .filter(|(_, score)| *score > 0.0)
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then(a.0.cmp(&b.0)));
    let mut chosen: Vec<usize> = scored.into_iter().take(RECALL_SECTIONS_MOST).map(|(i, _)| i).collect();
    if chosen.is_empty() {
        chosen = (0..parts.len().min(2)).collect();
    }
    chosen.sort();
    // Where in a long section its words are: by their stems.
    let stems: Vec<String> = terms.iter().map(|term| fetch_stem(term)).collect();
    let mut pieces: Vec<String> = Vec::new();
    let summary = summary.trim();
    let mut room = RECALL_EXCERPT_MOST;
    let chosen_text: String = chosen.iter().map(|&i| parts[i].1.to_lowercase()).collect::<Vec<_>>().join(" ");
    if !summary.is_empty() && !chosen_text.contains(&summary.to_lowercase()) {
        let piece = cut_words(summary, RECALL_EXCERPT_MOST / 3);
        room = room.saturating_sub(piece.chars().count() + 3);
        pieces.push(piece);
    }
    for (n, &i) in chosen.iter().enumerate() {
        if room < 40 {
            break;
        }
        let (heading, text) = &parts[i];
        let lead = if heading.is_empty() || text.to_lowercase().starts_with(&heading.to_lowercase()) { String::new() } else { format!("{heading}: ") };
        // What is left, shared among the sections still to come.
        let share = (room / (chosen.len() - n)).max(room.min(160));
        let body_room = share.saturating_sub(lead.chars().count()).max(20);
        let piece = format!("{lead}{}", around(text, &stems, body_room));
        room = room.saturating_sub(piece.chars().count() + 3);
        pieces.push(piece);
    }
    cut_words(&pieces.join(" … "), RECALL_EXCERPT_MOST)
}

/// Memory's search of a project's wiki: pages with every word (a plural as
/// its stem, a word of three characters or more as the start of a word, a
/// host in the web addresses on it, a file's name at the end of a path to
/// it), the slug, title and summary weighed above the body, those that say a
/// host and its port together (`localhost:5173`) first; where fewer than
/// `limit` hold them all, pages with any of them besides, each holding at
/// least two (one, where the question has one, or where that one is in its
/// slug, title or summary, or is [`RECALL_LONE_WORD_FEWEST`] characters or
/// more). Each page with an excerpt of where it says them
/// ([`recall_excerpt`]). As [`search`] gates it: a thread reads its own
/// project's wiki alone. Archived pages never.
pub(crate) fn recall_search(conn: &Connection, actor: &Actor, project: Option<&ProjectId>, query: &str, limit: u32, now: Millis) -> R<Value> {
    let project = project_of(conn, actor, project)?;
    let terms = recall_terms(query);
    if terms.is_empty() {
        // Only words of how a question is put: nothing to look for.
        return Ok(json!({ "project": project.id, "query": query, "pages": [] }));
    }
    let limit = limit.clamp(1, 100);
    let mut clauses = recall_clauses(conn, &project.id, &terms)?;
    let every = recall_every(&terms, &recall_ports(query, &terms), &mut clauses);
    let mut stmt = conn.prepare_cached(
        "SELECT m.page FROM wiki_page_fts JOIN wiki_fts m ON m.fts = wiki_page_fts.rowid \
         WHERE wiki_page_fts MATCH ?1 AND m.project = ?2 AND m.archived = 0 \
         ORDER BY bm25(wiki_page_fts, 8.0, 6.0, 4.0, 1.0) LIMIT ?3",
    )?;
    let mut fetch = |words: &str, most: u32| -> R<Vec<String>> {
        Ok(stmt.query_map(rusqlite::params![words, project.id.to_string(), most as i64], |row| row.get::<_, String>(0))?.collect::<Result<_, _>>()?)
    };
    let mut ids: Vec<(String, bool)> = Vec::new();
    let mut searches: Vec<(String, u32, bool)> = every.into_iter().map(|words| (words, limit, true)).collect();
    if terms.len() >= 2 {
        searches.push((clauses.join(" OR "), limit * 3, false));
    }
    for (words, most, every) in searches {
        if ids.len() >= limit as usize {
            break;
        }
        for id in fetch(&words, most)? {
            if !ids.iter().any(|(held, _)| *held == id) {
                ids.push((id, every));
            }
        }
    }
    let mut out = Vec::new();
    for (id, every) in ids {
        if out.len() >= limit as usize {
            break;
        }
        let Some(page): Option<WikiPage> = ctx::get(conn, &id)? else { continue };
        let head = said_terms(&format!("{} {} {}", page.slug.replace(['-', '/'], " "), page.title, page.summary), &terms);
        let all = said_terms(&format!("{} {} {} {}", page.slug.replace(['-', '/'], " "), page.title, page.summary, page.body), &terms);
        let matched = all.iter().filter(|&&s| s).count();
        // Fetched by a stem it only starts (`polic` in `police`): it holds
        // every word only where each is said as a form of it.
        let every = every && terms.iter().zip(&all).all(|(term, &said)| said || fetch_stem(term) == *term);
        if !every {
            let lone = terms.iter().zip(&all).any(|(term, &said)| said && crate::inflect::telling_len(term) >= RECALL_LONE_WORD_FEWEST);
            if matched < 2.min(terms.len()) && !head.iter().any(|&s| s) && !lone {
                continue;
            }
            if matched == 0 {
                continue;
            }
        }
        let mut entry = serde_json::to_value(WikiIndexEntry::of(&page, now))?;
        // Its secrets go before it is cut: a cut paragraph, its lines
        // joined, may lose a key's END and keep its lines as plain words.
        entry["snippet"] = json!(recall_excerpt(&crate::redact::secrets(&page.summary), &crate::redact::secrets(&page.body), &terms));
        entry["matched"] = json!(matched);
        entry["every_word"] = json!(every);
        out.push(entry);
    }
    Ok(json!({ "project": project.id, "query": query, "pages": out }))
}

fn history_whole(conn: &Connection, actor: &Actor, a: &WikiHistoryArgs) -> R<Value> {
    let wiki = scope_to_read(conn, actor, a.project.as_ref(), a.contact.as_ref())?;
    let page = page(conn, &wiki, &a.slug)?;
    let limit = a.limit.unwrap_or(20).clamp(1, 200);
    let mut revs = revisions(conn, &page.id, a.before, limit)?;
    if !a.bodies.unwrap_or(true) {
        for rev in &mut revs {
            rev.body.clear();
        }
    }
    let mut out = json!({ "slug": page.slug, "version": page.version, "revisions": revs });
    wiki.tag(actor, &mut out);
    Ok(out)
}

/// The index a thread of this project is shown at the start of a turn.
pub(crate) fn turn_index(conn: &Connection, project: &ProjectId, now: Millis) -> R<Option<String>> {
    Ok(wiki_index_text(&pages(conn, project, false)?, now))
}

/// An asset of a wiki, by its id or `pill-wiki-asset://` link: one of
/// another wiki, or none, is refused alike, so nothing says an asset of
/// another wiki is there.
fn asset_in(conn: &Connection, wiki: &Wiki, given: &str) -> R<WikiAsset> {
    let found = match wiki_asset_of_uri(given) {
        Some(id) => ctx::get::<WikiAsset>(conn, id.as_str())?,
        None => None,
    };
    match found {
        Some(asset) if asset.of().as_ref() == Some(&wiki.of()) => Ok(asset),
        _ => invalid(format!("{} keeps no asset `{}`: `wiki_asset_list` lists them", wiki.name(), given.trim())),
    }
}

/// `wiki.asset_list`: the pictures a wiki keeps, newest first, a page at a
/// time (`limit`, 50 when left out, at most 200; `before`, the
/// `next_before` the last page gave), held to those whose file name, alt
/// text or caption holds `query` (any case), or one alone (`asset`).
/// `total` counts every match, `next_before` is there while more follow.
fn asset_list_whole(conn: &Connection, actor: &Actor, a: &WikiAssetListArgs) -> R<Value> {
    let wiki = scope_to_read(conn, actor, a.project.as_ref(), a.contact.as_ref())?;
    let mut head = json!({});
    wiki.tag(actor, &mut head);
    if let Some(one) = &a.asset {
        let asset = asset_in(conn, &wiki, one)?;
        head["assets"] = json!([asset.listed()]);
        head["total"] = json!(1);
        return Ok(head);
    }
    let (cond, key) = of_cond(&wiki.of());
    let limit = a.limit.map_or(WIKI_ASSET_LIST_DEFAULT, |n| (n as usize).clamp(1, WIKI_ASSET_LIST_MOST));
    let Some(words) = a.query.as_deref().map(str::trim).filter(|q| !q.is_empty()) else {
        // No words to match: counted from the wiki's live index alone
        // (`r_wiki_asset_{project,contact}_live`), and a page (and one
        // more, to know whether more follow) walked newest first along
        // it: no sort, and never the whole wiki read.
        let total = ctx::count(conn, RowKind::WikiAsset, &cond, std::slice::from_ref(&key))?;
        let mut page = asset_page(conn, &cond, key, a.before.as_ref(), limit + 1)?;
        let more = page.len() > limit;
        page.truncate(limit);
        head["assets"] = json!(page.iter().map(|asset| asset.listed()).collect::<Vec<Value>>());
        head["total"] = json!(total);
        if more {
            head["next_before"] = json!(page.last().map(|asset| asset.id.clone()));
        }
        return Ok(head);
    };
    let mut all: Vec<WikiAsset> = ctx::list(conn, &cond, &[key])?;
    // Ids sort by when they were made: newest first, and a cursor that
    // never skips or repeats one.
    all.sort_by(|x, y| y.id.as_str().cmp(x.id.as_str()));
    let words = words.to_lowercase();
    all.retain(|asset| [Some(&asset.filename), asset.alt.as_ref(), asset.caption.as_ref()].into_iter().flatten().any(|text| text.to_lowercase().contains(&words)));
    let total = all.len();
    let after: Vec<&WikiAsset> = all.iter().filter(|asset| a.before.as_ref().is_none_or(|before| asset.id.as_str() < before.as_str())).collect();
    let page: Vec<&WikiAsset> = after.iter().take(limit).copied().collect();
    head["assets"] = json!(page.iter().map(|asset| asset.listed()).collect::<Vec<Value>>());
    head["total"] = json!(total);
    if after.len() > page.len() {
        head["next_before"] = json!(page.last().map(|asset| asset.id.clone()));
    }
    Ok(head)
}

/// At most `most` of a wiki's pictures (`cond` on its own column, `key`
/// its id), newest first and older than `before` if given: ids sort by
/// when they were made, so a cursor never skips or repeats one.
fn asset_page(conn: &Connection, cond: &str, key: Sql, before: Option<&WikiAssetId>, most: usize) -> R<Vec<WikiAsset>> {
    let older = if before.is_some() { " AND id < ?" } else { "" };
    let sql = format!("SELECT body FROM {} WHERE gone = 0 AND ({cond}){older} ORDER BY id DESC LIMIT ?", crate::schema::table(RowKind::WikiAsset));
    let mut params = vec![key];
    params.extend(before.map(|id| Sql::Text(id.as_str().to_owned())));
    params.push(Sql::Integer(most as i64));
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut rows = stmt.query(rusqlite::params_from_iter(params.iter()))?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let body: String = row.get(0)?;
        out.push(serde_json::from_str::<WikiAsset>(&body)?);
    }
    Ok(out)
}

/// What the record knows of one asset, for `wiki.asset_read`: a thread an
/// asset of a wiki it reads alone; the member and the hub any, or, naming
/// a `project` or `contact`, only one of that wiki. Refused alike when
/// there is none and when it is another wiki's.
pub(crate) fn asset(conn: &Connection, actor: &Actor, a: &WikiAssetReadArgs) -> R<WikiAsset> {
    if a.project.is_none() && a.contact.is_none() && matches!(actor, Actor::Member { .. } | Actor::Hub) {
        let found = match wiki_asset_of_uri(&a.asset) {
            Some(id) => ctx::get::<WikiAsset>(conn, id.as_str())?,
            None => None,
        };
        return match found {
            Some(asset) => Ok(asset),
            None => invalid(format!("no wiki keeps an asset `{}`", a.asset.trim())),
        };
    }
    let wiki = scope_to_read(conn, actor, a.project.as_ref(), a.contact.as_ref())?;
    asset_in(conn, &wiki, &a.asset)
}

/// The contact wikis a turn opens with ([`contact_turn_wikis`]).
#[derive(Clone, Debug, Default)]
pub struct ContactTurnWikis {
    /// The wikis shown whole, each with whether it may be written: a 1:1
    /// conversation's own, a group's people's (a read-only group's
    /// read-only people's; past [`WIKI_GROUP_MEMBERS_MOST`] counted with no
    /// pages read, as its text only counts them), the owner's assistant's
    /// `You`.
    pub wikis: Vec<(Contact, Vec<WikiPage>, bool)>,
    /// The other contacts whose wikis may be read besides, by id, name, how
    /// many live pages each holds and whether it is the owner's own: only
    /// those that hold any, never the owner's whole address book, never an
    /// address or a tier.
    pub others: Vec<(ContactId, String, usize, bool)>,
    /// Whether those others may be written too (the owner's assistant, a
    /// 1:1 conversation that reads and writes every wiki).
    pub others_write: bool,
    /// Whether it is a group's conversation.
    pub group: bool,
    /// The owner's assistant alone: the pages of his `You` wiki whose words
    /// were last written from a contact's conversation
    /// (`words_from_conversation`), so its opening marks them as theirs.
    /// Empty for any contact's conversation, which is never told who wrote
    /// a page.
    pub from_conversation: Vec<WikiPageId>,
}

impl ContactTurnWikis {
    /// Whether there is nothing to say.
    pub fn is_empty(&self) -> bool {
        self.wikis.is_empty() && self.others.is_empty()
    }
}

/// The contact wikis a thread reads at the start of a turn: a contact's
/// conversation by its mode (a 1:1 one its own; a group its people's, a
/// read-only group its read-only people's), and the owner's side outside
/// every project its own (`You`), each with whether it may write it; with
/// the other contacts whose wikis it may read besides
/// ([`ContactTurnWikis::others`]). None for a thread of work, one sealed
/// in, a routine's run of no one's or a conversation whose mode is `off`.
/// The owner's side here is every thread the record takes as his
/// (`Caller::Owner`: his assistant, his line, his routines' runs and
/// helpers outside projects): which of them is told it is the hub's
/// (`runner::contact_wiki_turn`).
pub(crate) fn contact_turn_wikis(conn: &Connection, thread: &ThreadId) -> R<Option<ContactTurnWikis>> {
    let actor = Actor::Thread { thread: thread.clone() };
    let mut walls: Option<Side> = None;
    let (shown, reads_all, others_write, group, owners) = match caller_of(conn, &actor)? {
        Caller::Contact(side) => {
            let Some(me) = side.me.as_ref().filter(|_| side.mode != ContactWikiMode::Off) else { return Ok(None) };
            // A group's people as its own list gives them (`contacts_listed`):
            // a read-only group its read-only people's, read only; else all,
            // written. Read from the side already made, never twice.
            let shown: Vec<(Contact, bool)> = match (side.group, side.mode) {
                (false, _) => vec![(me.clone(), true)],
                (true, ContactWikiMode::Own) => side.readonly_members().map(|c| (c.clone(), false)).collect(),
                (true, _) => side.members.iter().map(|c| (c.clone(), true)).collect(),
            };
            let told = (shown, side.mode.reads_all(), !side.group && side.mode == ContactWikiMode::AllReadWrite, side.group, false);
            // Its others as its reads allow them: never one walled off.
            walls = Some(side);
            told
        }
        // The owner's side outside every project: its project's wiki is
        // said there instead.
        Caller::Owner { thread: Some(row) } if row.project.is_none() => (owner_contact(conn)?.map(|you| (you, true)).into_iter().collect(), true, true, false, true),
        _ => return Ok(None),
    };
    let mut wikis = Vec::with_capacity(shown.len());
    for (at, (contact, writes)) in shown.into_iter().enumerate() {
        // A group's text shows its first people alone and counts the rest:
        // their pages are never read.
        let pages = if group && at >= WIKI_GROUP_MEMBERS_MOST { Vec::new() } else { pages_of(conn, &WikiOf::Contact { contact: contact.id.clone() }, false)? };
        wikis.push((contact, pages, writes));
    }
    let mut from_conversation = Vec::new();
    if owners {
        let mut writers = ConversationWriters::of(conn)?;
        for (_, pages, _) in &wikis {
            for page in pages {
                if words_from_conversation(conn, &mut writers, page)? {
                    from_conversation.push(page.id.clone());
                }
            }
        }
    }
    let mut others = Vec::new();
    if reads_all {
        // Only the contacts whose wikis hold pages are looked at, each
        // once: never every contact the record keeps.
        let counts = live_page_counts(conn)?;
        let mut found: Vec<Contact> = Vec::new();
        for (id, count) in &counts {
            if *count == 0 || wikis.iter().any(|(w, _, _)| w.id.as_str() == id.as_str()) {
                continue;
            }
            if let Some(c) = ctx::get::<Contact>(conn, id)? {
                if !c.is_group() && c.tier() != Tier::Blocked && walls.as_ref().is_none_or(|side| side.reads_other(&c)) {
                    found.push(c);
                }
            }
        }
        let mut found = open_only(conn, found)?;
        // M5: the owner first, then the wikis holding most (then by name,
        // then id): the line fits only so many, and the rest are counted.
        let held = |c: &Contact| counts.get(c.id.as_str()).copied().unwrap_or_default();
        found.sort_by(|a, b| (a.tier() != Tier::Owner, std::cmp::Reverse(held(a)), a.name.to_lowercase(), a.id.as_str()).cmp(&(b.tier() != Tier::Owner, std::cmp::Reverse(held(b)), b.name.to_lowercase(), b.id.as_str())));
        for c in found {
            let count = counts.get(c.id.as_str()).copied().unwrap_or_default();
            let owner = c.tier() == Tier::Owner;
            let name = c.name_or_kind();
            others.push((c.id, name, count, owner));
        }
    }
    Ok(Some(ContactTurnWikis { wikis, others, others_write, group, from_conversation }))
}

/// [`words_from_conversation`] for one page, its writers read anew: what a
/// command that copies a page's words asks before it writes them as its
/// own caller's (`reduce::wiki::split`).
pub(crate) fn page_words_from_conversation(conn: &Connection, page: &WikiPage) -> R<bool> {
    let mut writers = ConversationWriters::of(conn)?;
    words_from_conversation(conn, &mut writers, page)
}

/// Whether a page's words (its title, summary and body) were last written
/// from a contact's conversation (m1): the mark the owner's own index sets
/// on it. Its versions are read newest first, by the revisions' `(page,
/// version)` index, until one decides ([`words_marked`]). A page with no
/// version to read falls back on who last changed it.
fn words_from_conversation(conn: &Connection, writers: &mut ConversationWriters<'_>, page: &WikiPage) -> R<bool> {
    let mut stmt = conn.prepare_cached(&page_words_sql())?;
    let rows = stmt.query_map([page.id.as_str()], |row| {
        let text = |at: usize| row.get::<_, Option<String>>(at).map(Option::unwrap_or_default);
        let by = row.get::<_, Option<String>>(4)?.and_then(|by| serde_json::from_str::<Actor>(&by).ok());
        // A kind is a plain string in the row's JSON; one this build does
        // not know reads as `Unknown`.
        let kind = row.get::<_, Option<String>>(5)?.map(|kind| serde_json::from_value::<WikiRevisionKind>(Value::String(kind)).unwrap_or(WikiRevisionKind::Unknown));
        Ok(WordsVersion { slug: text(0)?, title: text(1)?, summary: text(2)?, change: text(3)?, by, kind })
    })?;
    match words_marked(rows.map(|row| row.map_err(Into::into)), |by| writers.wrote_known(by))? {
        Some(marked) => Ok(marked),
        None => writers.wrote(&page.updated_by),
    }
}

/// One version of a page as [`words_marked`] reads it: never its body.
#[derive(Clone, Debug, Default)]
struct WordsVersion {
    slug: String,
    title: String,
    summary: String,
    change: String,
    /// None: its writer cannot be read, so it counts as a conversation's.
    by: Option<Actor>,
    /// None: kept before kinds were.
    kind: Option<WikiRevisionKind>,
}

/// Whether a page's versions, newest first, say its words were last
/// written from a contact's conversation (`from_conversation` tells of a
/// writer). None: there is no version to read.
///
/// A version that says what it did (its [`WikiRevisionKind`], set by the
/// reducer) decides by that and its writer, never by its change summary:
/// - one that wrote words (`write`) decides: marked if a conversation wrote
///   it, unmarked if the owner's side did, whatever its change summary says;
/// - a conversation's `move` marks it: the slug it chose leads the page's
///   line in the owner's index (`- {slug} …`), so it is their words too;
/// - the rest (an owner's `move`; any `relink`, the links a move rewrote
///   to its new slugs; any `metadata`, watched paths alone) are passed
///   over, setting no mark and clearing none: a conversation's move never
///   marks the owner's other pages whose links it rewrote, and the owner's
///   change of a page's watched paths keeps a contact's words marked.
///
/// A version kept before kinds (or of a kind a newer build wrote) is read
/// as it was before them (m1): one a conversation wrote marks it, whatever
/// it changed; one the owner's side wrote that only moved the page or
/// rewrote its links (its title and summary as the version before, and its
/// slug changed or its change summary a relink's) is passed over; any
/// other the owner's side wrote leaves it unmarked.
///
/// Archiving and unarchiving write no version, so they never decide it.
/// With no version left that says it wrote words (older ones removed), it
/// is marked if any version passed over was a conversation's: it fails
/// closed. A version kept before kinds with none older is the page's first,
/// so it wrote its words.
fn words_marked(mut versions: impl Iterator<Item = R<WordsVersion>>, mut from_conversation: impl FnMut(Option<&Actor>) -> R<bool>) -> R<Option<bool>> {
    let Some(first) = versions.next() else { return Ok(None) };
    let mut newer = first?;
    let mut passed_conversation = false;
    loop {
        let conversation = from_conversation(newer.by.as_ref())?;
        let writes_words = newer.kind.and_then(WikiRevisionKind::writes_words);
        match writes_words {
            Some(true) => return Ok(Some(conversation)),
            // P2-1: the slug a conversation chose is read at the head of
            // the page's line: theirs.
            Some(false) if conversation && newer.kind == Some(WikiRevisionKind::Move) => return Ok(Some(true)),
            Some(false) => passed_conversation |= conversation,
            None if conversation => return Ok(Some(true)),
            None => {}
        }
        // None older: one kept before kinds is the page's first, so it wrote
        // its words (the owner's side's, as a conversation's returned above).
        let Some(older) = versions.next() else { return Ok(Some(writes_words.is_some() && passed_conversation)) };
        let older = older?;
        if writes_words.is_none() {
            let moved_or_relinked = newer.title == older.title
                && newer.summary == older.summary
                && (newer.slug != older.slug || newer.change.starts_with(crate::reduce::wiki::LINKS_UPDATED));
            if !moved_or_relinked {
                return Ok(Some(false));
            }
        }
        newer = older;
    }
}

/// One page's (`?1`) versions, newest first, as [`words_from_conversation`]
/// reads them: slug, title, summary, change summary, writer and kind,
/// never the page's body.
fn page_words_sql() -> String {
    format!(
        "SELECT json_extract(body, '$.slug'), json_extract(body, '$.title'), json_extract(body, '$.summary'), json_extract(body, '$.change_summary'), \
         json_extract(body, '$.updated_by'), json_extract(body, '$.kind') FROM {} WHERE gone = 0 AND page = ?1 ORDER BY version DESC",
        crate::schema::table(RowKind::WikiRevision),
    )
}

/// How many live pages each contact's wiki holds, by contact id: one read
/// of the pages' index on `contact`, never one a contact.
fn live_page_counts(conn: &Connection) -> R<std::collections::HashMap<String, usize>> {
    let sql = format!("SELECT contact, COUNT(*) FROM {} WHERE gone = 0 AND archived = 0 AND contact IS NOT NULL GROUP BY contact", crate::schema::table(RowKind::WikiPage));
    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)))?;
    let mut out = std::collections::HashMap::new();
    for row in rows {
        let (id, n) = row?;
        out.insert(id, n.max(0) as usize);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recall_search_takes_words_stems_plurals_and_matches_short_ones_whole() {
        assert_eq!(recall_terms("Which webhooks on acme.test? \"s3\" class"), ["webhook", "acme.test", "s3", "class"]);
        assert_eq!(recall_terms("is there a rule on publishing to my site?"), ["rule", "publishing", "site"], "how it is put is never looked for");
        assert_eq!(recall_terms(" -- ?? "), Vec::<String>::new());
        assert_eq!(recall_clause("webhook"), "\"webhook\"*");
        assert_eq!(recall_clause("s3"), "\"s3\"");
        assert_eq!(recall_clause("acme.test"), "(\"acme.test\"* OR \"//acme.test\"*)");
        // A number, or a last part that is one or short, is matched whole.
        for whole in ["2026", "443", "731", "a-b", "部", "11ⓐ"] {
            assert_eq!(recall_clause(whole), format!("\"{whole}\""), "{whole}");
        }
        // With a full stop in it, at a sentence's end and in a web address
        // too; still never as the start of a longer one.
        for whole in ["v1.2", "a.b", "store.rs"] {
            assert_eq!(recall_clause(whole), format!("(\"{whole}\" OR \"{whole}.\" OR \"{whole}/\"* OR \"//{whole}\" OR \"//{whole}.\" OR \"//{whole}/\"*)"), "{whole}");
        }
        assert_eq!(recall_clause("src/store.rs"), "(\"src/store.rs\" OR \"src/store.rs.\")", "a path is no host");
        assert_eq!(recall_clause("localhost"), "(\"localhost\"* OR \"//localhost\"*)");
        assert_eq!(recall_clause("部署"), "\"部署\"*");
        assert_eq!(said_terms("部署计划", &recall_terms("部署 计划")), [true, false], "the start of a run, never inside one");
        assert_eq!(said_terms("port 7311 since 20260114, v1.20 and a-bc", &recall_terms("731 2026 v1.2 a-b")), [false, false, false, false]);
        assert_eq!(said_terms("port 731 in 2026, v1.2 and a-b", &recall_terms("731 2026 v1.2 a-b")), [true, true, true, true]);
        assert_eq!(said_terms("the data.base and a.b", &recall_terms("a.b")), [true]);
        assert_eq!(said_terms("the data.base", &recall_terms("a.b")), [false], "never inside a word");
        let terms = recall_terms("go webhooks acme.test");
        assert_eq!(said_terms("We go to the webhook relay on acme.test", &terms), [true, true, true]);
        assert_eq!(said_terms("Going nowhere; the hooks", &terms), [false, false, false], "a short word whole only");
    }

    /// A file, a path or a host is looked for as it is written: its last
    /// `s` is no plural's. Asked of the index the wiki keeps.
    #[test]
    fn a_file_name_that_ends_in_s_is_no_plural() {
        assert_eq!(recall_terms("store.rs index.ts app.js main.css crates/record/src/store.rs docs/rules"), ["store.rs", "index.ts", "app.js", "main.css", "crates/record/src/store.rs", "docs/rules"]);
        assert_eq!(recall_terms("rules check-ins policies job_starts rules."), ["rule", "check-in", "policy", "job_start"], "words are");

        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE VIRTUAL TABLE t USING fts5 (b, tokenize = \"unicode61 remove_diacritics 2 tokenchars '_-./'\");").unwrap();
        let page = "The rule: `store.rs` asks, index.ts and app.js show, main.css paints (crates/record/src/store.rs:12).";
        conn.execute("INSERT INTO t VALUES (?1)", [page]).unwrap();
        let finds = |query: &str| {
            let clauses: Vec<String> = recall_terms(query).iter().map(|term| recall_clause(term)).collect();
            conn.query_row("SELECT count(*) FROM t WHERE t MATCH ?1", [clauses.join(" AND ")], |row| row.get::<_, i64>(0)).unwrap() == 1
        };
        for query in ["store.rs", "index.ts", "app.js", "main.css", "crates/record/src/store.rs", "rules in store.rs", "index.ts app.js store.rs:12"] {
            assert!(finds(query), "{query}");
            assert!(said_terms(page, &recall_terms(query)).iter().all(|&said| said), "{query}");
        }
        for query in ["store.r", "store.ts"] {
            assert!(!finds(query), "{query}");
        }
    }

    #[test]
    fn a_file_is_named_by_the_paths_that_end_in_it_and_never_by_another_file() {
        for file in ["store.rs", "src/store.rs", "main.css", "app.d.ts", "notes.7z"] {
            assert!(names_file(file), "{file}");
        }
        for other in ["store", "v1.2", "1.0.3", "127.0.0.1", "docs/rules", "v1.2/notes", "2026"] {
            assert!(!names_file(other), "{other}");
        }
        let words = |text: &str, term: &str| {
            let mut out = [BTreeSet::new()];
            file_words(text, &[term], &mut out);
            out[0].iter().cloned().collect::<Vec<_>>()
        };
        let text = "See crates/record/src/Store.rs:12, `./store.rs`, _store.rs_ and https://git.test/blob/store.rs.";
        assert_eq!(words(text, "store.rs"), ["./store.rs", "//git.test/blob/store.rs.", "_store.rs_", "crates/record/src/store.rs"]);
        assert_eq!(words(text, "src/store.rs"), ["crates/record/src/store.rs"]);
        assert_eq!(words("store.rs, in store.rs. //store.rs", "store.rs"), Vec::<String>::new(), "the clause's own");
        assert_eq!(words("datastore.rs src/my-store.rs src/store.rst src/store.rs.bak store.rs/x", "store.rs"), Vec::<String>::new(), "other files");
        // Several at once: each its own.
        let mut out = [BTreeSet::new(), BTreeSet::new(), BTreeSet::new()];
        file_words("SRC/Store.rs web/main.css web/main.css.", &["store.rs", "main.css", "app.js"], &mut out);
        assert_eq!(out.map(|words| words.into_iter().collect::<Vec<_>>()), [vec!["src/store.rs"], vec!["web/main.css", "web/main.css."], vec![]]);
    }

    /// `e.g.` and `i.e.` are how a question is put, never files; a file
    /// that starts or ends like one still is.
    #[test]
    fn a_question_that_says_for_example_names_no_file() {
        assert_eq!(recall_terms("ports, e.g. 7311, i.e. E.g., (I.E.) the relay"), ["port", "7311", "relay"]);
        assert_eq!(recall_terms("e.g.rs i.e.md src/e.g"), ["e.g.rs", "i.e.md", "src/e.g"]);
    }

    /// A project's pages, each `(slug, body)`, in the index alone.
    fn indexed(pages: &[(&str, &str)]) -> (crate::SqliteStore, ProjectId) {
        let store = crate::SqliteStore::in_memory().unwrap();
        let project = ProjectId::parse("prj_01JD0000000000000000000001").unwrap();
        for (n, (slug, body)) in pages.iter().enumerate() {
            let conn = store.test_conn();
            conn.execute("INSERT INTO wiki_page_fts (rowid, slug, title, summary, body) VALUES (?1, ?2, '', '', ?3)", rusqlite::params![n as i64 + 1, slug, body]).unwrap();
            conn.execute("INSERT INTO wiki_fts (fts, page, project, archived) VALUES (?1, ?2, ?3, 0)", rusqlite::params![n as i64 + 1, slug, project.to_string()]).unwrap();
        }
        (store, project)
    }

    #[test]
    fn a_question_reads_the_paths_of_its_first_files_alone() {
        let names: Vec<String> = (0..=RECALL_FILES_MOST).map(|n| format!("file{n}.rs")).collect();
        let body: Vec<String> = names.iter().map(|name| format!("src/{name}")).collect();
        let (store, project) = indexed(&[("paths", &body.join(" "))]);
        // A word too long to be a file's takes no file's place, and fails nothing.
        let long = format!("{}.rs", "x".repeat(60_000));
        let mut terms = vec![long.clone(), "relay".to_owned()];
        terms.extend(names.iter().cloned());
        let clauses = recall_clauses(store.test_conn(), &project, &terms).unwrap();
        assert!(clauses[0] == recall_clause(&long) && clauses[1] == recall_clause("relay"));
        for (n, name) in names.iter().enumerate() {
            let own = recall_clause(name);
            let expected = if n < RECALL_FILES_MOST { format!("({own} OR \"src/{name}\")") } else { own };
            assert_eq!(clauses[n + 2], expected, "{name}");
        }
        // The longest that is read, and one byte more.
        for (bytes, read) in [(RECALL_FILE_BYTES_MOST, true), (RECALL_FILE_BYTES_MOST + 1, false)] {
            let name = format!("{}.rs", "_".repeat(bytes - 4) + "x");
            let (store, project) = indexed(&[("long", &format!("src/{name}"))]);
            let clause = &recall_clauses(store.test_conn(), &project, std::slice::from_ref(&name)).unwrap()[0];
            assert_eq!((name.len(), clause.contains("\"src/")), (bytes, read));
        }
    }

    #[test]
    fn a_file_is_looked_for_by_so_many_paths_and_no_more() {
        let path = |n: usize| format!("d{n:04}/store.rs");
        // The last first: the paths kept go by their names, not by their places.
        let body: Vec<String> = (0..=RECALL_FILE_WORDS_MOST).rev().map(path).collect();
        let (store, project) = indexed(&[("paths", &body.join(" ")), ("kept", &path(RECALL_FILE_WORDS_MOST - 1)), ("past", &path(RECALL_FILE_WORDS_MOST))]);
        let conn = store.test_conn();
        let clause = recall_clauses(conn, &project, &["store.rs".to_owned()]).unwrap().remove(0);
        assert_eq!(clause.matches("/store.rs\"").count(), RECALL_FILE_WORDS_MOST + 1, "its paths, and `//store.rs`");
        let mut stmt = conn.prepare("SELECT slug FROM wiki_page_fts WHERE wiki_page_fts MATCH ?1 ORDER BY rowid").unwrap();
        let found: Vec<String> = stmt.query_map([&clause], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        assert_eq!(found, ["paths", "kept"], "the index takes them all");
    }

    #[test]
    fn a_port_is_known_by_the_host_before_it() {
        let ports = |query: &str| {
            let terms = recall_terms(query);
            recall_ports(query, &terms).into_iter().map(|(host, port)| format!("{} {}", terms[host], terms[port])).collect::<Vec<_>>()
        };
        assert_eq!(ports("is http://Localhost:5173/ up, (boat.dev:8080) or 127.0.0.1:80?"), ["localhost 5173", "boat.dev 8080", "127.0.0.1 80"]);
        assert_eq!(ports("localhost:5173 localhost:3000 boat.dev:3000 localhost:5173"), ["localhost 5173", "localhost 3000", "boat.dev 3000"]);
        for none in ["localhost 5173", "localhost: 5173", "12:30", "status:5173", "localhost:", ":5173", "localhost::5173", "https://boat.dev", "http://localhost:5173/inbox", "e.g:80"] {
            assert_eq!(ports(none), Vec::<String>::new(), "{none}");
        }
    }

    /// Asked of the bundled SQLite itself, one character a row.
    #[test]
    fn the_index_keeps_and_drops_the_characters_in_word_says_it_does() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE VIRTUAL TABLE t USING fts5 (b, tokenize = 'unicode61 remove_diacritics 2'); CREATE VIRTUAL TABLE v USING fts5vocab (t, 'instance');").unwrap();
        let symbols = ('\u{24B6}'..='\u{24E9}').chain('\u{1F130}'..='\u{1F149}').chain('\u{1F150}'..='\u{1F169}').chain('\u{1F170}'..='\u{1F189}');
        for c in symbols {
            assert!(c.is_alphanumeric() && !in_word(c), "{c}");
            conn.execute("INSERT INTO t VALUES (?1)", [c.to_string()]).unwrap();
        }
        let words = || conn.query_row("SELECT count(*) FROM v", [], |row| row.get::<_, i64>(0)).unwrap();
        assert_eq!(words(), 0, "a symbol is no word");
        for word in ["部署计划", "デプロイ", "ひらがな", "배포를", "ﾃｽﾄ", "11"] {
            assert!(word.chars().all(in_word) && long_enough(word) != (word == "11"), "{word}");
            conn.execute("INSERT INTO t VALUES (?1)", [word]).unwrap();
        }
        assert_eq!(words(), 6, "a run is one word");
    }

    #[test]
    fn an_excerpt_holds_the_summary_and_the_sections_that_answer() {
        let filler = "Lorem ipsum dolor sit amet, consectetur adipiscing elit. ".repeat(6);
        let body = format!(
            "# Zephyr\n\n{filler}\n\n## Ports\n\nThe zephyr gateway listens on port 7311.\n\n## History\n\n{filler}\n\n## Webhooks\n\nThe webhook relay for Acme was retired; Nova handles callbacks now.\n\n## Misc\n\n{filler}"
        );
        let terms = recall_terms("zephyr gateway port webhooks relay");
        let excerpt = recall_excerpt("Where the Zephyr gateway runs", &body, &terms);
        assert!(excerpt.starts_with("Where the Zephyr gateway runs"), "{excerpt}");
        assert!(excerpt.contains("Ports: The zephyr gateway listens on port 7311."), "{excerpt}");
        assert!(excerpt.contains("Webhooks: The webhook relay for Acme was retired; Nova handles callbacks now."), "{excerpt}");
        assert!(excerpt.find("7311").unwrap() < excerpt.find("Nova").unwrap(), "in the page's order: {excerpt}");
        assert!(excerpt.chars().count() <= RECALL_EXCERPT_MOST, "{}", excerpt.chars().count());
        // A long paragraph: the part around its words, cut at words.
        let long = format!("{} The answer: Milo keeps the zephyr keys. {}", "word ".repeat(400), "tail ".repeat(400));
        let excerpt = recall_excerpt("", &long, &recall_terms("zephyr keys"));
        assert!(excerpt.contains("Milo keeps the zephyr keys"), "{excerpt}");
        assert!(excerpt.starts_with('…') && excerpt.ends_with('…'), "{excerpt}");
        assert!(excerpt.chars().count() <= RECALL_EXCERPT_MOST, "{}", excerpt.chars().count());
        // Nothing in the body says them: its first paragraphs.
        assert_eq!(recall_excerpt("", "First part.\n\nSecond part.\n\nThird part.", &recall_terms("absent")), "First part. … Second part.");
    }

    /// A word is said by any of its forms, and searched for by its stem.
    #[test]
    fn a_word_is_matched_by_its_inflected_forms() {
        let terms = recall_terms("scheduled removing stalls passed");
        assert_eq!(said_terms("We schedule it, remove the old one, the queue stalled, a pass", &terms), [true, true, true, true]);
        assert_eq!(said_terms("Scheduling and removes; stalling; passing", &terms), [true, true, true, true]);
        // Never a word the stem only starts.
        for (asked, said) in [("passed", "the password field"), ("ready", "see the readme"), ("applied", "the application form"), ("reply", "replace it"), ("logged", "login first"), ("opened", "the openai key")] {
            assert_eq!(said_terms(said, &recall_terms(asked)), [false], "{asked} in {said}");
        }
        // Plurals of every kind reach their singular, and are fetched by it.
        assert_eq!(said_terms("our policy on each entry and query", &recall_terms("policies entries queries")), [true, true, true]);
        assert_eq!(said_terms("a fix for the box, then a patch", &recall_terms("fixes boxes patches")), [true, true, true]);
        assert_eq!(said_terms("cancel it", &recall_terms("cancelled")), [true]);
        // Words not of ASCII letters never panic, and match as written.
        let terms = recall_terms("日本人 子ども भारत 退");
        assert_eq!(said_terms("unrelated text", &terms), [false, false, false, false]);
        assert_eq!(said_terms("日本人です、子ども と भारत 退", &terms), [true, true, true, true]);
        assert_eq!(recall_clause("policies"), "\"polic\"*");
        assert_eq!(recall_clause("ready"), "\"read\"*", "fetched broadly, then checked word by word");
        assert_eq!(said_terms("a red bed, a set ring", &recall_terms("reds beds sets rings")), [true, true, true, true], "short words by their plural only");
        assert_eq!(said_terms("the bedding was reset", &recall_terms("bed set")), [true, false], "a short word is the start of a word, never inside one");
        assert_eq!(recall_clause("scheduled"), "\"schedul\"*");
        assert_eq!(recall_clause("passed"), "\"pass\"*");
        assert_eq!(recall_clause("running"), "\"running\"*", "never searched by a stem under four characters");
        assert_eq!(recall_clause("acme.test"), "(\"acme.test\"* OR \"//acme.test\"*)");
    }

    /// A section deep in a long page that says the question's distinctive
    /// word beats the overview and the sections that say its common ones.
    #[test]
    fn a_deep_section_with_the_distinctive_word_beats_the_overview() {
        let filler = "Lorem ipsum dolor sit amet, consectetur adipiscing elit. ".repeat(12);
        let mut body = String::from("# Overview\n\nThe gateway and every deploy of it are described below.\n\n");
        for n in 0..10 {
            body.push_str(&format!("## Region {n}\n\nThe gateway in region {n} takes a deploy weekly. {filler}\n\n"));
        }
        body.push_str("## Canary\n\nA canary takes five percent of traffic for one hour before the rest moves.\n");
        assert!(body.find("## Canary").unwrap() > 6 * 1024, "deep in the page");
        let excerpt = recall_excerpt("How the gateway is deployed", &body, &recall_terms("gateway deploy canary"));
        assert!(excerpt.contains("Canary: A canary takes five percent of traffic for one hour before the rest moves."), "{excerpt}");
        assert!(excerpt.chars().count() <= RECALL_EXCERPT_MOST, "{}", excerpt.chars().count());
        // A long section, by its inflected words: the part that says them.
        let long = format!("{}\n\nThe nightly job was rescheduled: it is scheduled at 02:00 now. {}", "word ".repeat(600), "tail ".repeat(600));
        let excerpt = recall_excerpt("", &long, &recall_terms("schedule nightly"));
        assert!(excerpt.contains("scheduled at 02:00"), "{excerpt}");
    }

    /// m4: a contact wiki's room is counted through indexes, never by
    /// reading every revision it ever kept: its pages by `contact`, each
    /// page's first by `(page, version)`, and one page's versions newest
    /// first by the same index with no sort of its own.
    #[test]
    fn a_contact_wikis_room_is_read_through_the_indexes() {
        let store = crate::SqliteStore::in_memory().unwrap();
        let revisions = crate::schema::table(RowKind::WikiRevision);
        // A plan is read with its values in place: a statement with a
        // placeholder left is not prepared without them.
        let plan_of = |sql: String| {
            let sql = sql.replace("?1", "'ctc_01JD0000000000000000000001'").replace("?2", "0");
            store.explain(&sql).unwrap_or_else(|| panic!("a plan for {sql}"))
        };
        for sql in [contact_wiki_firsts_sql(), contact_wiki_changed_sql(), contact_wiki_page_versions_sql()] {
            let plan = plan_of(sql.clone());
            // No step reads a whole table without an index.
            assert!(!plan.split("; ").any(|step| step.starts_with("SCAN ") && !step.contains("INDEX")), "{sql}\n{plan}");
        }
        let firsts = plan_of(contact_wiki_firsts_sql());
        assert!(firsts.contains(&format!("SEARCH {revisions}")) && firsts.contains("version=?"), "{firsts}");
        let walk = plan_of(contact_wiki_page_versions_sql());
        assert!(walk.contains(&format!("SEARCH {revisions}")) && walk.contains("page=?") && !walk.contains("TEMP B-TREE"), "{walk}");
    }

    /// Latency Wave A2: a turn's project brief names its playbooks by one
    /// walk of its own project's pages on the unique `r_wiki_page_slug
    /// (project, slug)` index, which serves the `ORDER BY slug` too (no
    /// temporary B-tree), its slugs alone: never a scan of every wiki's
    /// pages, bodies and all.
    #[test]
    fn a_projects_playbook_slugs_are_read_through_its_index() {
        let store = crate::SqliteStore::in_memory().unwrap();
        let pages = crate::schema::table(RowKind::WikiPage);
        let sql = crate::SqliteStore::wiki_playbook_slugs_sql().replace("?1", "'prj_01JD0000000000000000000001'").replace("?2", "'playbooks/%'");
        let plan = store.explain(&sql).unwrap_or_else(|| panic!("a plan for {sql}"));
        assert!(!plan.split("; ").any(|step| step.starts_with("SCAN ") && !step.contains("INDEX")), "{sql}\n{plan}");
        assert!(plan.contains(&format!("SEARCH {pages} USING INDEX")) && plan.contains("project=?"), "{plan}");
        assert!(plan.contains("r_wiki_page_slug") && !plan.contains("TEMP B-TREE"), "the unique (project, slug) index, in its order: {plan}");
    }

    /// #52771: a missing page's hint reads its folder's slugs alone, on the
    /// wiki's unique `(wiki, slug)` index in its order (no temporary
    /// B-tree, no scan), for a project's wiki and a contact's alike, the
    /// count of the rest too.
    #[test]
    fn a_missing_wiki_pages_hint_is_read_through_the_slug_index() {
        let store = crate::SqliteStore::in_memory().unwrap();
        let pages = crate::schema::table(RowKind::WikiPage);
        for (of, index) in [
            (WikiOf::Project { project: ProjectId::parse("prj_01JD0000000000000000000001").unwrap() }, "r_wiki_page_slug"),
            (WikiOf::Contact { contact: ContactId::parse("ctc_01JD0000000000000000000001").unwrap() }, "r_wiki_page_contact_slug"),
        ] {
            let (listed, counted) = missing_hint_sql(&of);
            for sql in [listed, counted] {
                let sql = sql.replace("?1", &format!("'{}'", of.key())).replace("?2", "'ops/'").replace("?3", "'ops0'");
                let plan = store.explain(&sql).unwrap_or_else(|| panic!("a plan for {sql}"));
                assert!(!plan.split("; ").any(|step| step.starts_with("SCAN ")), "{sql}\n{plan}");
                assert!(plan.contains(&format!("SEARCH {pages} USING INDEX {index}")) && !plan.contains("TEMP B-TREE"), "{sql}\n{plan}");
                assert!(!sql.contains("body"), "{sql}");
            }
        }
    }

    /// The hint as it was read before #52771: every live page of the wiki,
    /// bodies and all, filtered and sorted here.
    fn missing_hint_by_scan(conn: &Connection, of: &WikiOf, slug: &str) -> String {
        let Some(folder) = wiki_folder(slug) else { return String::new() };
        let under = format!("{folder}/");
        let mut there: Vec<String> = pages_of(conn, of, false).unwrap().into_iter().map(|page| page.slug).filter(|other| wiki_under(other, folder) && other != folder).collect();
        if there.is_empty() {
            return format!("; nothing under `{under}`");
        }
        there.sort();
        let more = there.len().saturating_sub(MISSING_HINT_MOST);
        let named = there.iter().take(MISSING_HINT_MOST).map(|other| format!("`{other}`")).collect::<Vec<_>>().join(", ");
        match more {
            0 => format!("; under `{under}`: {named}"),
            more => format!("; under `{under}`: {named} and {more} more (`wiki_index` with `prefix`)"),
        }
    }

    /// Writes (or archives) a page of `project`'s wiki as the hub.
    fn hub_writes(store: &mut crate::SqliteStore, project: &ProjectId, slug: &str, n: &mut u32) {
        use crate::RecordStore;
        *n += 1;
        let write = WikiWrite { project: Some(project.clone()), slug: slug.into(), title: Some(slug.into()), summary: Some(format!("About {slug}")), body: format!("# {slug}\n{}", "x".repeat(64)), ..Default::default() };
        store.apply(&Envelope::new(format!("w{n}"), Actor::Hub, Command::WikiWrite(write)), 1_000).unwrap();
    }

    /// #52771: the indexed hint answers as the scan did with 0, 3, 5 and 7
    /// pages under the folder: never the folder's own page, an archived
    /// one, `ops-extra/a`, `ops0/a` or another project's, a deeper page
    /// under it counted.
    #[test]
    fn a_missing_wiki_pages_indexed_hint_answers_as_the_scan_did() {
        use crate::RecordStore;
        let (mut store, brand, other) = two_projects();
        let mut n = 0;
        for slug in ["ops", "ops-extra/a", "ops0/a", "opsx", "aaa/ops/z"] {
            hub_writes(&mut store, &brand, slug, &mut n);
        }
        hub_writes(&mut store, &other, "ops/elsewhere", &mut n);
        let hints = |store: &mut crate::SqliteStore| -> Vec<(String, String)> {
            store
                .in_test_ctx(Actor::Hub, |ctx| {
                    let of = WikiOf::Project { project: brand.clone() };
                    Ok(["ops/nope", "ops/deep/nope", "nope", "ops-extra/nope"].into_iter().map(|slug| (missing_hint(ctx.conn, &of, slug).unwrap(), missing_hint_by_scan(ctx.conn, &of, slug))).collect())
                })
                .unwrap()
        };
        let first = hints(&mut store);
        assert_eq!(first[0].0, "; nothing under `ops/`");
        let mut seen = vec![first];
        let mut written = 0;
        for upto in [3, 5, 7] {
            while written < upto {
                written += 1;
                // Out of order, so the index's order is what sorts them.
                let slug = if written % 2 == 0 { format!("ops/page-{written}") } else { format!("ops/deep/p-{written}") };
                hub_writes(&mut store, &brand, &slug, &mut n);
            }
            seen.push(hints(&mut store));
        }
        // An archived page under it is left out.
        hub_writes(&mut store, &brand, "ops/archived", &mut n);
        n += 1;
        store.apply(&Envelope::new(format!("w{n}"), Actor::Hub, Command::WikiArchive(WikiOnPage { project: Some(brand.clone()), contact: None, slug: "ops/archived".into() })), 1_000).unwrap();
        seen.push(hints(&mut store));
        for (stage, hints) in seen.iter().enumerate() {
            for (indexed, scanned) in hints {
                assert_eq!(indexed, scanned, "stage {stage}");
            }
        }
        let three = &seen[1][0].0;
        assert_eq!(three, "; under `ops/`: `ops/deep/p-1`, `ops/deep/p-3`, `ops/page-2`", "{three}");
        let five = &seen[2][0].0;
        assert!(five.matches("`ops/deep/").count() + five.matches("`ops/page-").count() == 5 && !five.contains("more"), "{five}");
        let seven = &seen[3][0].0;
        assert!(seven.ends_with(" and 2 more (`wiki_index` with `prefix`)") && !seven.contains("ops-extra") && !seven.contains("ops0") && !seven.contains("elsewhere"), "{seven}");
        assert_eq!(seen[4][0].0, *seven, "an archived page is not counted");
        assert_eq!(seen[3][1].0, "; under `ops/deep/`: `ops/deep/p-1`, `ops/deep/p-3`, `ops/deep/p-5`, `ops/deep/p-7`");
        assert_eq!(seen[3][2].0, "", "a slug at the root is told nothing more");
    }

    /// #52771: `read_if_fast` answers the member and the hub as `read` does,
    /// a page as it is, one missing (with its hint), an earlier version and
    /// one not there, and a project not there, refusals alike.
    #[test]
    fn wiki_read_if_fast_answers_the_member_and_the_hub_as_wiki_read_does() {
        use crate::RecordStore;
        let (mut store, brand, _other) = two_projects();
        let mut n = 0;
        hub_writes(&mut store, &brand, "ops/guide", &mut n);
        n += 1;
        let again = WikiWrite { project: Some(brand.clone()), slug: "ops/guide".into(), body: "Rewritten.".into(), expected_version: Some(1), change_summary: "Rewrote".into(), ..Default::default() };
        store.apply(&Envelope::new(format!("w{n}"), Actor::Hub, Command::WikiWrite(again)), 1_000).unwrap();
        let member = Actor::Member { member: store.all::<Member>().unwrap().remove(0).id };
        let nowhere = ProjectId::parse("prj_01JD0000000000000000000099").unwrap();
        let asks = [
            WikiReadArgs { project: Some(brand.clone()), slug: "ops/guide".into(), ..Default::default() },
            WikiReadArgs { project: Some(brand.clone()), slug: "ops/nope".into(), ..Default::default() },
            WikiReadArgs { project: Some(brand.clone()), slug: "ops/guide".into(), version: Some(1), ..Default::default() },
            WikiReadArgs { project: Some(brand.clone()), slug: "ops/guide".into(), version: Some(2), ..Default::default() },
            WikiReadArgs { project: Some(brand.clone()), slug: "ops/guide".into(), version: Some(9), ..Default::default() },
            WikiReadArgs { project: Some(nowhere), slug: "ops/guide".into(), ..Default::default() },
            WikiReadArgs { project: None, slug: "ops/guide".into(), ..Default::default() },
        ];
        for actor in [member, Actor::Hub] {
            for asked in &asks {
                let whole = store.wiki_read(&actor, asked, 2_000).map_err(|err| err.to_string());
                let fast = store.wiki_read_if_fast(&actor, asked, 2_000).map_err(|err| err.to_string());
                assert_eq!(fast, whole.clone().map(Some), "{actor:?} {asked:?}");
                if asked.slug == "ops/nope" {
                    let why = whole.unwrap_err();
                    assert!(why.contains("; under `ops/`: `ops/guide`"), "the hint: {why}");
                }
            }
        }
    }

    /// A record with two projects, `Brand` and `Other`, made by the member.
    fn two_projects() -> (crate::SqliteStore, ProjectId, ProjectId) {
        use crate::RecordStore;
        let mut store = crate::SqliteStore::in_memory().unwrap();
        let owner = store.init("A workspace", "The owner", 1_000).unwrap();
        let member = Actor::Member { member: owner };
        let mut made = |n: u32, name: &str| -> ProjectId {
            let create = pill_proto::command::ProjectCreate { id: None, name: name.into(), icon: None, description: None, metadata: None, setup_thread: None, rank: None, hive: None, workhorse: None };
            let applied = store.apply(&Envelope::new(format!("p{n}"), member.clone(), Command::ProjectCreate(create)), 1_000).unwrap();
            match applied.output {
                Output::Created { row } => row.id.parse().unwrap(),
                other => panic!("made nothing: {other:?}"),
            }
        };
        let brand = made(1, "Brand");
        let other = made(2, "Other");
        (store, brand, other)
    }

    /// A seeded picture's id: `tag` keeps one wiki's apart from another's,
    /// and a larger `n` is newer.
    fn seed_id(tag: char, n: usize) -> WikiAssetId {
        WikiAssetId::parse(&format!("was_0{tag}{n:024}")).unwrap()
    }

    /// Pictures `range` of `project`'s wiki, written straight into the
    /// record (live, or let go), as a hub's uploads would leave them.
    fn seed(conn: &Connection, project: &ProjectId, tag: char, range: std::ops::Range<usize>, gone: bool) {
        let sql = format!("INSERT INTO {} (id, rev, created_rev, gone, body, project, at, contact) VALUES (?1, 1, 1, ?2, ?3, ?4, ?5, NULL)", crate::schema::table(RowKind::WikiAsset));
        let mut stmt = conn.prepare(&sql).unwrap();
        for n in range {
            let asset = WikiAsset {
                id: seed_id(tag, n),
                project: Some(project.clone()),
                contact: None,
                at: format!("sha256:{tag}{n:063x}"),
                media_type: "image/png".into(),
                size: 10,
                filename: format!("seed-{n}.png"),
                alt: None,
                caption: None,
                created_at: 1_000,
                created_by: Actor::Hub,
                rev: Revision(1),
                created_rev: Revision(1),
            };
            stmt.execute(rusqlite::params![asset.id.as_str(), gone as i64, serde_json::to_string(&asset).unwrap(), project.as_str(), asset.at]).unwrap();
        }
    }

    fn listed_ids(listed: &Value) -> Vec<String> {
        listed["assets"].as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap().to_owned()).collect()
    }

    /// A wiki's room counts its own live pictures alone (never another
    /// project's, never one let go), and is refused at
    /// [`WIKI_ASSET_PROJECT_MOST`] in the words the hub gives.
    #[test]
    fn a_wikis_room_counts_its_own_live_pictures_up_to_its_cap() {
        let (mut store, brand, other) = two_projects();
        store
            .in_test_ctx(Actor::Hub, |ctx| {
                let conn = ctx.conn;
                let wiki = Wiki::Project(ctx::need(conn, brand.as_str())?);
                seed(conn, &other, '2', 0..10, false);
                seed(conn, &brand, '1', 0..WIKI_ASSET_PROJECT_MOST - 1, false);
                seed(conn, &brand, '1', WIKI_ASSET_PROJECT_MOST..WIKI_ASSET_PROJECT_MOST + 5, true);
                assert!(asset_room(conn, &wiki).is_ok(), "one short of the cap, others' and gone ones aside");
                assert!(asset_room(conn, &Wiki::Project(ctx::need(conn, other.as_str())?)).is_ok());
                seed(conn, &brand, '1', WIKI_ASSET_PROJECT_MOST - 1..WIKI_ASSET_PROJECT_MOST, false);
                let no = asset_room(conn, &wiki).unwrap_err().into_rejected().to_string();
                assert!(no.contains("the Brand wiki keeps at most 50000 pictures: reuse one `wiki_asset_list` gives"), "{no}");
                assert!(asset_room(conn, &Wiki::Project(ctx::need(conn, other.as_str())?)).is_ok(), "another wiki's room is its own");
                Ok(())
            })
            .unwrap();
    }

    /// An unqueried list is paged in SQLite: newest first, `limit` held to
    /// 1..=200, a `before` cursor that never skips or repeats one, `total`
    /// every live picture of that wiki alone, `next_before` while more
    /// follow; and it answers as the queried list does for the same page.
    #[test]
    fn an_unqueried_list_pages_in_sqlite_as_a_queried_one_does() {
        let (mut store, brand, other) = two_projects();
        store
            .in_test_ctx(Actor::Hub, |ctx| {
                let conn = ctx.conn;
                const LIVE: usize = 205;
                seed(conn, &brand, '1', 0..LIVE, false);
                seed(conn, &brand, '1', LIVE..LIVE + 3, true);
                seed(conn, &other, '2', 0..4, false);
                let list = |limit: Option<u32>, before: Option<WikiAssetId>, query: Option<&str>| {
                    let args = WikiAssetListArgs { project: Some(brand.clone()), limit, before, query: query.map(str::to_owned), ..Default::default() };
                    asset_list_whole(conn, &Actor::Hub, &args).unwrap()
                };
                let newest: Vec<String> = (0..LIVE).rev().map(|n| seed_id('1', n).to_string()).collect();

                // The default page: 50, newest first, more to follow.
                let first = list(None, None, None);
                assert_eq!(first["total"], json!(LIVE));
                assert_eq!(listed_ids(&first), newest[..WIKI_ASSET_LIST_DEFAULT]);
                assert_eq!(first["next_before"], json!(newest[WIKI_ASSET_LIST_DEFAULT - 1]));
                // `limit` held to 1..=200.
                assert_eq!(listed_ids(&list(Some(0), None, None)), newest[..1]);
                let most = list(Some(10_000), None, None);
                assert_eq!(listed_ids(&most), newest[..WIKI_ASSET_LIST_MOST]);
                assert_eq!(most["next_before"], json!(newest[WIKI_ASSET_LIST_MOST - 1]));
                // Ten older than the cursor: one left after nine, a cursor;
                // the exact last page of ten, none.
                let nine = list(Some(9), Some(seed_id('1', 10)), None);
                assert_eq!(listed_ids(&nine), newest[LIVE - 10..LIVE - 1]);
                assert_eq!(nine["next_before"], json!(newest[LIVE - 2]));
                let last = list(Some(10), Some(seed_id('1', 10)), None);
                assert_eq!(listed_ids(&last), newest[LIVE - 10..]);
                assert!(last.get("next_before").is_none(), "{last}");
                // Older than every picture: none, the total as it was.
                let past = list(Some(10), Some(WikiAssetId::parse(&format!("was_{}", "0".repeat(26))).unwrap()), None);
                assert_eq!((past["assets"].clone(), past["total"].clone()), (json!([]), json!(LIVE)));
                assert!(past.get("next_before").is_none(), "{past}");

                // Walked page by page: every live picture once, in order.
                let mut walked = Vec::new();
                let mut before = None;
                loop {
                    let page = list(Some(37), before.clone(), None);
                    assert_eq!(page["total"], json!(LIVE));
                    walked.extend(listed_ids(&page));
                    match page["next_before"].as_str() {
                        Some(next) => before = Some(WikiAssetId::parse(next).unwrap()),
                        None => break,
                    }
                }
                assert_eq!(walked, newest);

                // The same page, queried by words every picture holds: the
                // same answer, bit for bit.
                for (limit, before) in [(None, None), (Some(1), None), (Some(200), None), (Some(7), Some(seed_id('1', 100))), (Some(4), Some(seed_id('1', 4))), (Some(50), Some(seed_id('1', 0)))] {
                    assert_eq!(list(limit, before.clone(), None), list(limit, before.clone(), Some(" SEED- ")), "limit {limit:?} before {before:?}");
                }
                // Words a few hold: the queried path, counted by its matches.
                let some = list(None, None, Some("seed-20"));
                assert_eq!(some["total"], json!(1 + 5), "seed-20 and seed-200..=204, never a gone one: {some}");
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn words_are_quoted_and_the_last_matches_a_prefix() {
        assert_eq!(match_of("  offbox  tests "), Some("\"offbox\" \"tests\"*".into()));
        assert_eq!(match_of("a\"b OR"), Some("\"ab\" \"OR\"*".into()));
        assert_eq!(match_of("   "), None);
    }

    /// #24603 N1: the mark's walk, newest version first, on versions that
    /// say what they did and on those kept before kinds (m1's reading).
    #[test]
    fn a_pages_mark_follows_the_version_that_wrote_its_words() {
        let owner = || Some(Actor::Hub);
        let them = || Some(Actor::Outside { name: "them".into() });
        let v = |kind: Option<WikiRevisionKind>, by: Option<Actor>, slug: &str, title: &str, change: &str| WordsVersion {
            slug: slug.into(),
            title: title.into(),
            summary: "s".into(),
            change: change.into(),
            by,
            kind,
        };
        let marked = |versions: Vec<WordsVersion>| words_marked(versions.into_iter().map(Ok), |by| Ok(!matches!(by, Some(Actor::Hub)))).unwrap();
        use WikiRevisionKind::*;
        assert_eq!(marked(vec![]), None, "no version: the caller falls back on who last changed it");
        // Kinds decide by what was done, whoever wrote it.
        assert_eq!(marked(vec![v(Some(Write), them(), "a", "t", "x")]), Some(true));
        assert_eq!(marked(vec![v(Some(Write), owner(), "a", "t", "Links updated: x"), v(Some(Write), them(), "a", "t", "x")]), Some(false), "an owner's write that reads as a relink is his");
        for passed in [Move, Relink, Metadata] {
            assert_eq!(marked(vec![v(Some(passed), owner(), "b", "t", "x"), v(Some(Write), them(), "a", "t", "x")]), Some(true), "{passed:?} by the owner keeps the mark");
        }
        for passed in [Relink, Metadata] {
            assert_eq!(marked(vec![v(Some(passed), them(), "b", "t", "x"), v(Some(Write), owner(), "a", "t", "x")]), Some(false), "{passed:?} by a conversation sets none");
        }
        // P2-1: a conversation's move chose the slug the owner's index leads
        // the page's line with: marked.
        assert_eq!(marked(vec![v(Some(Move), them(), "b", "t", "x"), v(Some(Write), owner(), "a", "t", "x")]), Some(true), "a conversation's move marks");
        assert_eq!(marked(vec![v(Some(Relink), owner(), "b", "t", "x"), v(Some(Move), them(), "b", "t", "x"), v(Some(Write), owner(), "a", "t", "x")]), Some(true), "under a later pass-over too");
        // M-2: a writer not read fails closed, kinded too.
        assert_eq!(marked(vec![v(Some(Write), None, "a", "t", "x")]), Some(true), "a write whose writer is not read");
        assert_eq!(marked(vec![v(Some(Relink), None, "a", "t", "x")]), Some(true), "pass-overs alone, one whose writer is not read");
        assert_eq!(marked(vec![v(Some(Metadata), owner(), "a", "t", "x"), v(Some(Relink), None, "a", "t", "x")]), Some(true));
        // Passed over to the end (the version that wrote words removed):
        // marked if a conversation's was passed over.
        assert_eq!(marked(vec![v(Some(Relink), them(), "a", "t", "x")]), Some(true));
        assert_eq!(marked(vec![v(Some(Metadata), owner(), "a", "t", "x")]), Some(false));
        // Kept before kinds (or a newer build's kind): m1's reading.
        for legacy in [None, Some(Unknown)] {
            assert_eq!(marked(vec![v(legacy, them(), "a", "t", "Links updated: x"), v(Some(Write), owner(), "a", "t", "x")]), Some(true), "a conversation's marks");
            assert_eq!(marked(vec![v(legacy, owner(), "b", "t", "Moved"), v(legacy, them(), "a", "t", "x")]), Some(true), "an owner's move passes");
            assert_eq!(marked(vec![v(legacy, owner(), "a", "t", "Links updated: x"), v(legacy, them(), "a", "t", "x")]), Some(true), "an owner's relink passes");
            assert_eq!(marked(vec![v(legacy, owner(), "a", "t2", "Links updated: x"), v(legacy, them(), "a", "t", "x")]), Some(false), "a retitle is words");
            assert_eq!(marked(vec![v(legacy, owner(), "a", "t", "Rewrote"), v(legacy, them(), "a", "t", "x")]), Some(false));
            assert_eq!(marked(vec![v(legacy, owner(), "a", "t", "x")]), Some(false));
            assert_eq!(marked(vec![v(legacy, None, "a", "t", "x")]), Some(true), "a writer not read fails closed");
        }
        // Kinded versions over older ones kept before kinds.
        assert_eq!(marked(vec![v(Some(Metadata), owner(), "a", "t", "x"), v(None, owner(), "a", "t", "Links updated: y"), v(None, them(), "a", "t", "x")]), Some(true));
        assert_eq!(marked(vec![v(Some(Relink), them(), "a", "t", "x"), v(None, owner(), "a", "t", "Rewrote")]), Some(false));
    }

    /// A version's kind is kept as a plain word, and one left out (a
    /// version kept before kinds) reads as none; one a newer build wrote
    /// reads as `Unknown`, never failing the row.
    #[test]
    fn a_revisions_kind_reads_old_and_newer_rows() {
        for (kind, word) in [(WikiRevisionKind::Write, "write"), (WikiRevisionKind::Move, "move"), (WikiRevisionKind::Relink, "relink"), (WikiRevisionKind::Metadata, "metadata")] {
            assert_eq!(serde_json::to_value(kind).unwrap(), Value::String(word.into()));
            assert_eq!(serde_json::from_value::<WikiRevisionKind>(Value::String(word.into())).unwrap(), kind);
        }
        assert_eq!(serde_json::from_value::<WikiRevisionKind>(Value::String("squash".into())).unwrap(), WikiRevisionKind::Unknown);
        // A version as a build before kinds kept it: no `kind`.
        let kept = json!({
            "page": "wk_01JD0000000000000000000001", "slug": "a", "version": 1, "title": "t", "summary": "s",
            "change_summary": "First version", "updated_by": Actor::Hub, "created_at": 0, "rev": Revision::ZERO, "created_rev": Revision::ZERO,
        });
        let mut row: WikiRevision = serde_json::from_value(kept).unwrap();
        assert_eq!(row.kind, None);
        let old = serde_json::to_value(&row).unwrap();
        assert!(old.get("kind").is_none(), "none is left out, as a version kept before kinds was: {old}");
        assert_eq!(serde_json::from_value::<WikiRevision>(old).unwrap(), row);
        row.kind = Some(WikiRevisionKind::Relink);
        let new = serde_json::to_value(&row).unwrap();
        assert_eq!(new["kind"], "relink");
        assert_eq!(serde_json::from_value::<WikiRevision>(new).unwrap(), row);
    }
}
