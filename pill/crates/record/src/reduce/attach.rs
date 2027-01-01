//! A message with what it carries besides words (`thread.send_attached`):
//! comments with their anchors, references, view events, files the hub
//! keeps and files on nodes, checked, every reference (listed, or named by
//! an inline chip in the words) resolved to what the receiving thread may
//! see, and written as one message, sent or steered as `thread.send` and
//! `thread.steer` are. Each inline chip is shown where it stands in the
//! words, so the agent knows exactly where the person put it; the files
//! the hub keeps go with the message, to be given to the turn natively or
//! staged onto its machine.

use pill_proto::attach::{render_with, shown_words, AttachedFile, AttachedNodeFile, NoticeSaid, Parts, RefKind, Reference, Resolved, SendAttached};
use pill_proto::command::{AttachmentUpload, ThreadText};
use pill_proto::*;

use crate::ctx::{invalid, no, Ctx, R};

/// What the receiving thread may read a reference with.
const THREAD_READS: &[&str] = &["recall_read", "threads_index"];
const PROJECT_READS: &[&str] = &["threads_index", "wiki_index", "record_rows"];
const WORK_READS: &[&str] = &["record_rows"];
const PAGE_READS: &[&str] = &["page_read"];
const WIKI_READS: &[&str] = &["wiki_read", "wiki_index"];
const BOARD_READS: &[&str] = &["board_read"];
const VIEW_READS: &[&str] = &["sidebar_page_read", "sidebar_page_diagnostics"];

/// The most characters of a notice's words after its title a reference
/// tells: the rest is `record_rows`' (`collection: notices`, by its id).
const NOTICE_PREVIEW_MOST: usize = 240;

/// The most of the assistant's conversations one thread is let read
/// ([`Thread::granted_threads`]).
const GRANTED_THREADS_MOST: usize = 64;

fn reads(tools: &[&str]) -> Vec<String> {
    tools.iter().map(|s| (*s).to_owned()).collect()
}

/// A project's name, when it is there.
fn project_name(ctx: &Ctx, project: Option<&ProjectId>) -> R<Option<String>> {
    Ok(match project {
        Some(p) => ctx.get::<Project>(p.as_str())?.map(|p| p.name),
        None => None,
    })
}

/// The project of what a thread or an item owns.
fn project_of_owner(ctx: &Ctx, thread: Option<&ThreadId>, item: Option<&ItemId>) -> R<Option<ProjectId>> {
    if let Some(thread) = thread {
        if let Some(row) = ctx.get::<Thread>(thread.as_str())? {
            if row.project.is_some() {
                return Ok(row.project);
            }
        }
    }
    if let Some(item) = item {
        if let Some(row) = ctx.get::<Item>(item.as_str())? {
            return Ok(row.project);
        }
    }
    Ok(None)
}

/// Whether a thread reads a project's board where a message is: only a
/// thread of that project, through the board's grants.
fn reads_board(ctx: &Ctx, thread: &ThreadId, post: &BoardPost) -> R<bool> {
    let reader = Actor::Thread { thread: thread.clone() };
    Ok(match crate::board::read_gate(ctx.conn, &post.project, &reader) {
        Ok(gate) => gate.allows(&post.path),
        Err(_) => false,
    })
}

/// Words held to `most` characters, cut on a character with an ellipsis.
fn cut_short(words: &str, most: usize) -> String {
    if words.chars().count() <= most {
        return words.to_owned();
    }
    let cut: String = words.chars().take(most - 1).collect();
    format!("{}\u{2026}", cut.trim_end())
}

fn not_found(kind: RowKind, id: &str) -> R<Resolved> {
    no(Rejected::NotFound { row: RowRef::new(kind, id) })
}

/// A reference as `to` may see it, and as the sender may: anything across
/// a sealed compartment, either way, or reached through a conversation the
/// assistant holds from either of them (`assistant::holds_from`: a
/// contact's conversation, the owner's assistant thread and the rest of his
/// own, from a thread of work), is refused as nothing, and tells nothing
/// of it.
///
/// One exception, the member's alone: a thread of the assistant's he
/// attaches to a message of his to an open Home thread
/// (`assistant::is_open_home_thread`) resolves, and is given back in
/// `granted` for the receiver to be let read it ([`Thread::granted_threads`])
/// once the whole message holds. Never across a sealed compartment, never
/// for anything such a thread owns, never for a thread's or a routine's
/// message.
fn resolve(ctx: &Ctx, to: Receiver<'_>, kind: RefKind, id: &str, granted: &mut Option<ThreadId>) -> R<Resolved> {
    *granted = None;
    let to_id = to.thread().map(|t| &t.id);
    let receiver = match to {
        Receiver::Thread(to) => super::reach::reaching(ctx, to)?,
        Receiver::Work(project) => super::reach::of_work(ctx, project)?,
    };
    let sender = match &ctx.actor {
        Actor::Thread { thread } if Some(thread) != to_id => match ctx.get::<Thread>(thread.as_str())? {
            Some(row) => Some(super::reach::reaching(ctx, &row)?),
            None => None,
        },
        _ => None,
    };
    let sender_thread = match &ctx.actor {
        Actor::Thread { thread } if Some(thread) != to_id => Some(thread),
        _ => None,
    };
    let seen = |other: &Reaching| sees_thread(&receiver, other) && sender.as_ref().is_none_or(|s| sees_thread(s, other));
    // A thread is seen across no sealed wall, and only when the assistant
    // holds it from neither the receiver nor a sending thread
    // (`assistant::holds_from`: a contact's conversation, the owner's
    // assistant thread and the rest of his own, from a thread of work), as
    // `registry::Viewer::sees_id` and `setting::Viewer::sees_other` hold
    // it. A thread is never held from itself.
    let thread_seen = |other: &Thread| -> R<bool> {
        if !seen(&super::reach::reaching(ctx, other)?) {
            return Ok(false);
        }
        // Work with no thread is held from what the assistant holds from
        // any thread of work.
        let held = match to_id {
            Some(to) => super::assistant::holds_from(ctx.conn, to, other)?,
            None => super::assistant::held_from_work(ctx.conn, other)?,
        };
        if held {
            return Ok(false);
        }
        match sender_thread {
            Some(from) => Ok(!super::assistant::holds_from(ctx.conn, from, other)?),
            None => Ok(true),
        }
    };
    // The project of a hidden check-in the hub has swept, whose asks, pages
    // and notices outlive it: only where the receiver, and a sending thread
    // too, may each read what it left, by its own reach
    // (`swept::sees_swept_hidden_worker`), so none names to another what it
    // does not see itself. Never asked for a thread or a task named.
    let swept = |thread: &ThreadId| -> R<Option<ProjectId>> {
        let Some(project) = super::swept::sees_swept_hidden_worker(ctx.conn, to_id, &receiver, thread)? else { return Ok(None) };
        if let Some(from) = sender_thread {
            let Some(reach) = &sender else { return Ok(None) };
            if super::swept::sees_swept_hidden_worker(ctx.conn, Some(from), reach, thread)?.is_none() {
                return Ok(None);
            }
        }
        Ok(Some(project))
    };
    // What a thread, a task or a project owns (a page, an ask, a task) is
    // seen only when everything that owns it is: the thread, which must
    // still be there (one removed leaves what it owned to the member
    // alone, but for a hidden check-in the hub has swept), the task with whatever owns it, and the project. With none
    // of them it is the workspace's own. As `page.read` and
    // `entities.resolve` judge it, so nothing crosses a sealed compartment
    // by naming an owner on the open side, and nothing of a conversation
    // the assistant holds (`thread_seen`) is told by naming what it owns.
    let owned_seen = |thread: Option<&ThreadId>, item: Option<&ItemId>, project: Option<&ProjectId>| -> R<bool> {
        if let Some(thread) = thread {
            match ctx.get::<Thread>(thread.as_str())? {
                Some(owner) if thread_seen(&owner)? => {}
                None if swept(thread)?.is_some() => {}
                _ => return Ok(false),
            }
        }
        if let Some(item) = item {
            let Some(task) = ctx.get::<Item>(item.as_str())? else { return Ok(false) };
            // By its project, and by the thread that owes it, as
            // `setting::Viewer::sees_item` has it: one owed by a thread
            // that is gone and in no project is seen by no thread.
            if let Some(p) = &task.project {
                if !seen(&super::reach::of_work(ctx, Some(p))?) {
                    return Ok(false);
                }
            }
            if let Some(owner) = &task.thread {
                match ctx.get::<Thread>(owner.as_str())? {
                    Some(owner) => {
                        if !thread_seen(&owner)? {
                            return Ok(false);
                        }
                    }
                    None if task.project.is_none() => return Ok(false),
                    None => {}
                }
            }
            if task.project.is_none() && task.thread.is_none() && !seen(&super::reach::of_work(ctx, None)?) {
                return Ok(false);
            }
        }
        if let Some(project) = project {
            if !seen(&super::reach::of_work(ctx, Some(project))?) {
                return Ok(false);
            }
        }
        if thread.is_none() && item.is_none() && project.is_none() {
            return Ok(seen(&super::reach::of_work(ctx, None)?));
        }
        Ok(true)
    };
    // Its project, where the thread that owns a row is a swept check-in.
    let of_swept = |thread: Option<&ThreadId>| -> R<Option<ProjectId>> {
        match thread {
            Some(thread) => swept(thread),
            None => Ok(None),
        }
    };
    match kind {
        RefKind::Thread => {
            let Ok(thread) = ThreadId::parse(id) else { return not_found(RowKind::Thread, id) };
            let Some(row) = ctx.get::<Thread>(thread.as_str())? else { return not_found(RowKind::Thread, id) };
            if Some(&row.id) == to_id {
                return invalid("a thread is not a reference of its own");
            }
            if !thread_seen(&row)? {
                // The member attaching one of the assistant's conversations
                // to an open Home thread lets it read that one: asked across
                // the compartments first, so no sealed wall is ever crossed.
                let Receiver::Thread(to) = to else { return not_found(RowKind::Thread, id) };
                if !member_grants(ctx, to)? || !seen(&super::reach::reaching(ctx, &row)?) || !super::assistant::holds_from(ctx.conn, &to.id, &row)? {
                    return not_found(RowKind::Thread, id);
                }
                *granted = Some(row.id.clone());
            }
            let project = match &row.project {
                Some(p) => ctx.get::<Project>(p.as_str())?,
                None => None,
            };
            Ok(Resolved {
                kind: if row.project.is_some() { "discussion".into() } else { "thread".into() },
                id: row.id.to_string(),
                // Kept on the message and told to the thread it goes to.
                title: if row.title.trim().is_empty() { "New thread".into() } else { super::assistant::title_for(ctx.conn, &Actor::Hub, &row)? },
                project: row.project.clone(),
                project_name: project.map(|p| p.name),
                read_with: THREAD_READS.iter().map(|s| (*s).to_owned()).collect(),
                inline: false,
                notice: None,
            })
        }
        RefKind::Project => {
            let Ok(project) = ProjectId::parse(id) else { return not_found(RowKind::Project, id) };
            let Some(row) = ctx.get::<Project>(project.as_str())? else { return not_found(RowKind::Project, id) };
            if !seen(&super::reach::of_work(ctx, Some(&row.id))?) {
                return not_found(RowKind::Project, id);
            }
            Ok(Resolved {
                kind: "project".into(),
                id: row.id.to_string(),
                title: row.name.clone(),
                project: Some(row.id.clone()),
                project_name: None,
                read_with: PROJECT_READS.iter().map(|s| (*s).to_owned()).collect(),
                inline: false,
                notice: None,
            })
        }
        RefKind::Outcome => {
            let Ok(outcome) = OutcomeId::parse(id) else { return not_found(RowKind::Outcome, id) };
            let Some(row) = ctx.get::<Outcome>(outcome.as_str())? else { return not_found(RowKind::Outcome, id) };
            if !seen(&super::reach::of_work(ctx, Some(&row.project))?) {
                return not_found(RowKind::Outcome, id);
            }
            let project = ctx.get::<Project>(row.project.as_str())?;
            Ok(Resolved {
                kind: "outcome".into(),
                id: row.id.to_string(),
                title: row.title.clone(),
                project: Some(row.project.clone()),
                project_name: project.map(|p| p.name),
                read_with: WORK_READS.iter().map(|s| (*s).to_owned()).collect(),
                inline: false,
                notice: None,
            })
        }
        RefKind::Item => {
            let Ok(item) = ItemId::parse(id) else { return not_found(RowKind::Item, id) };
            let Some(row) = ctx.get::<Item>(item.as_str())? else { return not_found(RowKind::Item, id) };
            // A task is seen as its project is and as the thread that owes
            // it is (`thread_seen`), as `setting::Viewer::sees_item` has
            // it: one owed by a thread that is gone and in no project is
            // seen by no thread; one in neither, as the workspace's own.
            if !owned_seen(None, Some(&row.id), None)? {
                return not_found(RowKind::Item, id);
            }
            let project = match &row.project {
                Some(p) => ctx.get::<Project>(p.as_str())?,
                None => None,
            };
            Ok(Resolved {
                kind: "task".into(),
                id: row.id.to_string(),
                title: row.title.clone(),
                project: row.project.clone(),
                project_name: project.map(|p| p.name),
                read_with: WORK_READS.iter().map(|s| (*s).to_owned()).collect(),
                inline: false,
                notice: None,
            })
        }
        RefKind::Ask => {
            let Ok(ask) = AskId::parse(id) else { return not_found(RowKind::Ask, id) };
            let Some(row) = ctx.get::<Ask>(ask.as_str())? else { return not_found(RowKind::Ask, id) };
            // An ask is seen only as both the thread that raised it (still
            // there, or a swept check-in) and its task are; with neither, as
            // the workspace's own.
            if !owned_seen(row.thread.as_ref(), row.item.as_ref(), None)? {
                return not_found(RowKind::Ask, id);
            }
            let project = match of_swept(row.thread.as_ref())? {
                Some(project) => Some(project),
                None => project_of_owner(ctx, row.thread.as_ref(), row.item.as_ref())?,
            };
            Ok(Resolved {
                kind: "ask".into(),
                id: row.id.to_string(),
                title: row.title.clone(),
                project_name: project_name(ctx, project.as_ref())?,
                project,
                read_with: reads(WORK_READS),
                inline: false,
                notice: None,
            })
        }
        RefKind::Page => {
            let Ok(page) = PageId::parse(id) else { return not_found(RowKind::Page, id) };
            let Some(row) = ctx.get::<Page>(page.as_str())? else { return not_found(RowKind::Page, id) };
            // Seen as its thread (still there, or a swept check-in) and its
            // project both are,
            // as `page.read` keeps it; a page of neither is the workspace's.
            if !owned_seen(row.thread.as_ref(), None, row.project.as_ref())? {
                return not_found(RowKind::Page, id);
            }
            let project = match &row.project {
                Some(p) => Some(p.clone()),
                None => match of_swept(row.thread.as_ref())? {
                    Some(project) => Some(project),
                    None => project_of_owner(ctx, row.thread.as_ref(), None)?,
                },
            };
            Ok(Resolved {
                kind: "page".into(),
                id: row.id.to_string(),
                title: row.title.clone(),
                project_name: project_name(ctx, project.as_ref())?,
                project,
                read_with: reads(PAGE_READS),
                inline: false,
                notice: None,
            })
        }
        RefKind::Routine => {
            let Ok(routine) = RoutineId::parse(id) else { return not_found(RowKind::Routine, id) };
            let Some(row) = ctx.get::<Routine>(routine.as_str())? else { return not_found(RowKind::Routine, id) };
            // Seen as `setting::Viewer::sees_routine` has it, by the
            // receiver and by a sending thread each: its scope, an
            // assistant's routine by the owner's own alone, and the
            // threads it last ran in, was proposed in and turns in, each
            // seen by that viewer (`sees_other`: across no sealed wall and
            // not held from it). A routine turning in the receiver is the
            // receiver's to see, never a sending thread's it is held from.
            // Work with no thread is shown no routine: none is its own.
            let Receiver::Thread(to) = to else { return not_found(RowKind::Routine, id) };
            if !super::sight::Viewer::thread(ctx, to)?.sees_routine(ctx, &row)? {
                return not_found(RowKind::Routine, id);
            }
            if let Some(from) = sender_thread {
                let Some(from) = ctx.get::<Thread>(from.as_str())? else { return not_found(RowKind::Routine, id) };
                if !super::sight::Viewer::thread(ctx, &from)?.sees_routine(ctx, &row)? {
                    return not_found(RowKind::Routine, id);
                }
            }
            let project = match &row.scope {
                Scope::Project { project } => Some(project.clone()),
                Scope::Workspace => None,
            };
            Ok(Resolved {
                kind: "routine".into(),
                id: row.id.to_string(),
                title: row.name.clone(),
                project_name: project_name(ctx, project.as_ref())?,
                project,
                read_with: reads(WORK_READS),
                inline: false,
                notice: None,
            })
        }
        RefKind::Wiki => {
            let Ok(page) = WikiPageId::parse(id) else { return not_found(RowKind::WikiPage, id) };
            let Some(row) = ctx.get::<WikiPage>(page.as_str())? else { return not_found(RowKind::WikiPage, id) };
            // A contact's page is never a chip: read where its wiki is.
            let Some(row_project) = row.project.clone() else { return not_found(RowKind::WikiPage, id) };
            if !seen(&super::reach::of_work(ctx, Some(&row_project))?) {
                return not_found(RowKind::WikiPage, id);
            }
            Ok(Resolved {
                kind: "wiki".into(),
                id: row.id.to_string(),
                // `wiki_read` takes its slug.
                title: format!("{} ({})", row.title, row.slug),
                project_name: project_name(ctx, Some(&row_project))?,
                project: Some(row_project),
                read_with: reads(WIKI_READS),
                inline: false,
                notice: None,
            })
        }
        RefKind::BoardPost => {
            let Ok(post) = BoardPostId::parse(id) else { return not_found(RowKind::BoardPost, id) };
            let Some(row) = ctx.get::<BoardPost>(post.as_str())? else { return not_found(RowKind::BoardPost, id) };
            if !seen(&super::reach::of_work(ctx, Some(&row.project))?) {
                return not_found(RowKind::BoardPost, id);
            }
            // A thread reads its own project's board alone, and there only
            // the channels its grants let it: both the receiver and a
            // sending thread.
            // Work with no thread reads no board.
            let Some(to_id) = to_id else { return not_found(RowKind::BoardPost, id) };
            if !reads_board(ctx, to_id, &row)? {
                return not_found(RowKind::BoardPost, id);
            }
            if let Some(from) = sender_thread {
                if !reads_board(ctx, from, &row)? {
                    return not_found(RowKind::BoardPost, id);
                }
            }
            Ok(Resolved {
                kind: "board_post".into(),
                id: row.id.to_string(),
                title: format!("#{} {}", row.seq, crate::board::title_of(&row)).trim_end().to_owned(),
                project_name: project_name(ctx, Some(&row.project))?,
                project: Some(row.project.clone()),
                read_with: reads(BOARD_READS),
                inline: false,
                notice: None,
            })
        }
        RefKind::Notice => {
            let Ok(notice) = NoticeId::parse(id) else { return not_found(RowKind::Notice, id) };
            let Some(row) = ctx.get::<Notice>(notice.as_str())? else { return not_found(RowKind::Notice, id) };
            // Across no sealed wall, either way, as the record's guard has
            // it for a thread that names it (`setting::notice_sealed_from`):
            // for the receiver, and for a sending thread.
            let walled = match to {
                Receiver::Thread(to) => super::setting::notice_sealed_from(ctx, to, &row.id)?,
                Receiver::Work(project) => super::setting::notice_sealed_from_work(ctx, project, &row)?,
            };
            if walled {
                return not_found(RowKind::Notice, id);
            }
            if let Some(from) = sender_thread {
                let Some(from) = ctx.get::<Thread>(from.as_str())? else { return not_found(RowKind::Notice, id) };
                if super::setting::notice_sealed_from(ctx, &from, &row.id)? {
                    return not_found(RowKind::Notice, id);
                }
            }
            // Nor told of a conversation the assistant holds, as
            // `record.rows` keeps it: by the thread it is about, and by the
            // one that posted it when it is about nothing. A swept check-in
            // holds nothing back, but is never the thread it names: that is
            // one still there.
            let poster = match &row.from {
                Actor::Thread { thread } => Some(thread),
                _ => None,
            };
            let told = |thread: &ThreadId| -> R<bool> {
                match ctx.get::<Thread>(thread.as_str())? {
                    Some(other) => thread_seen(&other),
                    None => Ok(false),
                }
            };
            let held_by = row.thread.as_ref().or(if row.project.is_none() { poster } else { None });
            if let Some(thread) = held_by {
                if !told(thread)? && swept(thread)?.is_none() {
                    return not_found(RowKind::Notice, id);
                }
            }
            let about = match row.thread.as_ref().or(poster) {
                Some(thread) if told(thread)? => Some(thread.clone()),
                _ => None,
            };
            // As the Inbox files it (the app's `noticeProject.ts`): its own
            // project, else that of the thread that posted it, else (the
            // hub's, a member's) of the one it is about.
            let filed_by = match poster {
                Some(thread) if told(thread)? => Some(thread),
                Some(_) => None,
                None => about.as_ref(),
            };
            let project = match &row.project {
                Some(p) => Some(p.clone()),
                None => match of_swept(poster.or(row.thread.as_ref()))? {
                    Some(project) => Some(project),
                    None => project_of_owner(ctx, filed_by, None)?,
                },
            };
            // A thread reads it, whoever sends it.
            let (title, rest) = pill_proto::plain_markdown::notice_parts(&super::why_told::notice_told(&row.from, row.key.as_deref(), &row.text));
            Ok(Resolved {
                kind: "notice".into(),
                id: row.id.to_string(),
                title,
                project_name: project_name(ctx, project.as_ref())?,
                project,
                read_with: reads(WORK_READS),
                inline: false,
                notice: Some(NoticeSaid { state: if row.past { "dismissed" } else { "active" }.into(), thread: about, preview: cut_short(&rest, NOTICE_PREVIEW_MOST), links: row.links.clone() }),
            })
        }
        RefKind::View => {
            let Ok(page) = SidebarPageId::parse(id) else { return not_found(RowKind::SidebarPage, id) };
            let Some(row) = ctx.get::<SidebarPage>(page.as_str())? else { return not_found(RowKind::SidebarPage, id) };
            // Across no sealed wall, either way: its project's, or (one on
            // Home's sidebar) the workspace's own.
            if !seen(&super::reach::of_work(ctx, row.project.as_ref())?) {
                return not_found(RowKind::SidebarPage, id);
            }
            // Nor told to a contact's conversation, nor a pin's name to who
            // may not see what it pins (`sidebar_page::named_to`): the
            // receiver, and a sending thread.
            let told = match to {
                Receiver::Thread(to) => crate::sidebar_page::named_to(ctx.conn, to, &row)?,
                Receiver::Work(project) => crate::sidebar_page::named_to_work(ctx.conn, project, &row)?,
            };
            if !told {
                return not_found(RowKind::SidebarPage, id);
            }
            if let Some(from) = sender_thread {
                let Some(from) = ctx.get::<Thread>(from.as_str())? else { return not_found(RowKind::SidebarPage, id) };
                if !crate::sidebar_page::named_to(ctx.conn, &from, &row)? {
                    return not_found(RowKind::SidebarPage, id);
                }
            }
            // A thread reads the Views of its own project and Home alone: of
            // another project's it is told what it is, never to read it with
            // a tool that would refuse it.
            let readable = match to {
                Receiver::Thread(to) => crate::sidebar_page::read_by(ctx.conn, &to.id, &row)?,
                // Work outside projects reads every open project's.
                Receiver::Work(project) => row.project.is_none() || project.is_none() || row.project.as_ref() == project,
            };
            Ok(Resolved {
                kind: "view".into(),
                id: row.id.to_string(),
                title: row.shown_title().to_owned(),
                project_name: project_name(ctx, row.project.as_ref())?,
                project: row.project.clone(),
                read_with: if readable { reads(VIEW_READS) } else { Vec::new() },
                inline: false,
                notice: None,
            })
        }
    }
}

/// Who a reference is resolved for: a thread that receives it, or work of
/// a project (none: outside projects) with no thread, as an ask with no
/// asking thread is.
#[derive(Clone, Copy)]
pub(crate) enum Receiver<'a> {
    Thread(&'a Thread),
    Work(Option<&'a ProjectId>),
}

impl<'a> Receiver<'a> {
    fn thread(self) -> Option<&'a Thread> {
        match self {
            Receiver::Thread(thread) => Some(thread),
            Receiver::Work(_) => None,
        }
    }
}

/// A reference attached to an answer's note, as the ask's asker may see
/// it, and as an answering thread may ([`resolve`]): the asking thread
/// while it is there, else the work of the ask's project. One that is not
/// there, or is across a sealed compartment either way, is refused as
/// nothing. An answer's note never lets the asker read one of the
/// assistant's conversations it may not otherwise: that is a message's
/// alone, to an open Home thread.
pub(crate) fn resolve_noted(ctx: &Ctx, asker: Option<&ThreadId>, project: Option<&ProjectId>, r: &Reference) -> R<Resolved> {
    let thread = match asker {
        Some(asker) => ctx.get::<Thread>(asker.as_str())?,
        None => None,
    };
    let to = match &thread {
        Some(thread) => Receiver::Thread(thread),
        None => Receiver::Work(project),
    };
    let mut granted = None;
    let resolved = resolve(ctx, to, r.kind, &r.id, &mut granted)?;
    if granted.is_some() {
        return no(Rejected::NotFound { row: RowRef::new(RowKind::Thread, r.id.as_str()) });
    }
    Ok(resolved)
}

/// Whether the message is the member's own, to an open Home thread
/// (`assistant::is_open_home_thread`): the only one that may let the
/// receiver read one of the assistant's conversations by attaching it.
fn member_grants(ctx: &Ctx, to: &Thread) -> R<bool> {
    Ok(matches!(ctx.actor, Actor::Member { .. }) && super::assistant::is_open_home_thread(ctx.conn, to)?)
}

/// A short title for a thread that has none, from what the message carries.
fn title_of(a: &SendAttached, refs: &[Resolved]) -> Option<String> {
    if !a.text.trim().is_empty() {
        return None;
    }
    if let Some(r) = refs.first() {
        return Some(format!("About {}", r.title));
    }
    if !a.notes.is_empty() {
        return Some(if a.notes.len() == 1 { "A comment".into() } else { format!("{} comments", a.notes.len()) });
    }
    let files = a.attachments.len() + a.files.len();
    if files > 0 {
        return Some(if files == 1 { "A file".into() } else { format!("{files} files") });
    }
    None
}

pub(crate) fn send_attached(ctx: &mut Ctx, a: &SendAttached) -> R<Output> {
    if let Err(why) = a.check() {
        return invalid(why);
    }
    let mut row: Thread = ctx.need(a.thread.as_str())?;
    // A thread sends to (or steers) another only when it may see it, both
    // ways, as `thread.send` and `thread.steer` let it, asked before any
    // reference is resolved or any node looked up: one across a sealed
    // compartment, or held from the sender (a contact's conversation, the
    // owner's own, his assistant thread included: a thread of work hands it
    // what it needs with `assistant.a2a.send`), reads as no thread at all,
    // never as a missing node or record. A run of the owner's own routine
    // (tagged his), or a thread under one, sees his assistant thread but is
    // refused writing into it too, `not_allowed` naming `assistant_a2a_send`.
    super::run::kept_from_sender(ctx, &row)?;
    super::run::worker_reaches(ctx, &row, a.steer)?;
    let wanted = a.wanted();
    // Every reference, listed or inline, each once: one the receiver (or a
    // sending thread) may not see is refused as one that is not there.
    let mut refs = Vec::with_capacity(wanted.refs.len());
    let mut asked = Vec::with_capacity(wanted.refs.len());
    // The assistant's conversations the member lets the receiver read by
    // attaching them, kept only once the whole message holds.
    let mut grants: Vec<ThreadId> = Vec::new();
    for (r, inline) in &wanted.refs {
        let mut granted = None;
        let mut resolved = resolve(ctx, Receiver::Thread(&row), r.kind, &r.id, &mut granted)?;
        resolved.inline = *inline;
        refs.push(resolved);
        asked.push(r.clone());
        if let Some(thread) = granted {
            if !grants.contains(&thread) {
                grants.push(thread);
            }
        }
    }
    // The files the hub keeps: each one named has what the hub kept of it,
    // and the hub gave nothing more.
    let mut stored = Vec::with_capacity(wanted.attachments.len());
    let mut attached = Vec::with_capacity(wanted.attachments.len());
    for (id, inline) in &wanted.attachments {
        let Some(meta) = a.stored.iter().find(|m| m.id == *id) else {
            return invalid(format!("no file `{id}` is kept on the hub: upload it with `attachment.upload` and name the id it gives"));
        };
        attached.push(AttachedFile::of(meta, *inline));
        stored.push(meta.clone());
    }
    if a.stored.len() != stored.len() {
        return invalid("the hub's files are named in `attachments` or inline, never sent as `stored`");
    }
    // The files the hub read where the sending thread runs and kept for
    // the message (`promoted_files`): a thread's alone, each one a file the
    // message names, named once, and none a file it also names by id. Each
    // goes as the kept file it now is, never as a path on that machine.
    if !a.promoted_files.is_empty() && !matches!(ctx.actor, Actor::Thread { .. }) {
        return invalid("the hub keeps a thread's files for its message; none are sent as `promoted_files`");
    }
    for (i, promoted) in a.promoted_files.iter().enumerate() {
        if !wanted.files.iter().any(|(file, _)| promoted.is(&file.node, &file.path)) {
            return invalid("the hub's files are kept for those the message names, never sent as `promoted_files`");
        }
        let earlier = &a.promoted_files[..i];
        if earlier.iter().any(|p| p.is(&promoted.file.node, &promoted.file.path) || p.meta.id == promoted.meta.id) || stored.iter().any(|m| m.id == promoted.meta.id) {
            return invalid(format!("`{}` is attached twice", promoted.meta.id));
        }
    }
    let mut files = Vec::with_capacity(wanted.files.len());
    for (file, inline) in &wanted.files {
        if let Some(kept) = a.promoted_files.iter().find(|p| p.is(&file.node, &file.path)) {
            attached.push(AttachedFile::of(&kept.meta, *inline));
            stored.push(kept.meta.clone());
            continue;
        }
        if let Some(node) = &file.node {
            if ctx.get::<Node>(node.as_str())?.is_none() {
                return no(Rejected::NotFound { row: RowRef::new(RowKind::Node, node.to_string()) });
            }
        }
        files.push(AttachedNodeFile { file: file.clone(), inline: *inline });
    }
    // Every reference, file and node held: the grants are kept, each once,
    // in the order first given, the threads since removed let go first. A
    // message refused before here leaves none.
    let fresh: Vec<ThreadId> = grants.into_iter().filter(|t| !row.granted_threads.contains(t)).collect();
    if !fresh.is_empty() {
        let mut kept = Vec::with_capacity(row.granted_threads.len() + fresh.len());
        for id in std::mem::take(&mut row.granted_threads) {
            if ctx.get::<Thread>(id.as_str())?.is_some() {
                kept.push(id);
            }
        }
        kept.extend(fresh);
        if kept.len() > GRANTED_THREADS_MOST {
            return invalid(format!("a thread reads at most {GRANTED_THREADS_MOST} of the assistant's conversations: start a new thread for this one"));
        }
        row.granted_threads = kept;
        ctx.put(&mut row)?;
    }
    let parts = Parts { refs: &refs, asked: &asked, attachments: &attached, files: &files, promoted: &a.promoted_files };
    let text = render_with(&a.text, &a.notes, &parts, &a.events);
    // What a thread with no title yet is named, worked out here and named
    // with the message (`thread_send_carrying`): never written ahead of what
    // may still refuse it, nor ahead of a settled thread coming back.
    let auto_title = if !a.steer && row.named_by == NamedBy::Auto && row.title.is_empty() {
        // Words with chips in them name it as they read, each chip by its
        // title or its name, never by its link.
        match wanted.chips.is_empty() {
            true => title_of(a, &refs),
            false => Some(super::run::title_from(&shown_words(&a.text, &parts))).filter(|t| !t.trim().is_empty()),
        }
    } else {
        None
    };
    // Marked as carrying a `pill-attached` block only when the hub itself
    // rendered one (`Parts::structured`, the test `render_with` makes):
    // words alone, even ones that spell out a block, are stamped plain.
    let structured = parts.structured(&a.notes, &a.events);
    let message = ThreadText { thread: a.thread.clone(), text, mentions: a.mentions.clone(), execution_target: a.execution_target.clone(), draft: None };
    if a.steer {
        super::run::thread_steer_carrying(ctx, &message, stored, structured)
    } else {
        super::run::thread_send_carrying(ctx, &message, stored, auto_title, "thread.send_attached", structured)
    }
}

/// A file the hub now keeps for a message to carry (`attachment.upload`).
/// The record keeps no bytes and no row: it checks what the hub kept, says
/// so, and answers with what the composer shows and later names.
pub(crate) fn attachment_upload(ctx: &mut Ctx, a: &AttachmentUpload) -> R<Output> {
    if a.data.is_some() || a.raw.is_some() {
        return invalid("the hub keeps a file; the record is given only what it kept");
    }
    let Some(kept) = &a.kept else {
        return invalid("send the file in `data`, in base64: the hub keeps it");
    };
    // Of any size: one over 25 MiB came in pieces, and a turn is given
    // its path, not its bytes.
    if kept.size == 0 {
        return invalid("the file is empty");
    }
    if kept.name.trim().is_empty() || kept.name.chars().count() > pill_proto::attach::NAME_MOST {
        return invalid("a file is named, in at most 1000 characters");
    }
    ctx.emit(
        EventKind::AttachmentKept,
        RowRef::new(RowKind::Workspace, WORKSPACE_KEY),
        serde_json::json!({ "id": kept.id, "name": kept.name, "mime": kept.mime, "size": kept.size, "class": kept.class }),
    );
    Ok(Output::Attachment {
        id: kept.id.clone(),
        name: kept.name.clone(),
        mime: kept.mime.clone(),
        size: kept.size,
        class: kept.class,
        width: kept.dims.map(|(w, _)| w),
        height: kept.dims.map(|(_, h)| h),
    })
}
