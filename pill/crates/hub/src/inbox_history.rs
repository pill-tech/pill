//! `inbox.history`: the Inbox's past and present in one list, newest first
//! (the app's Inbox History page, and a lazy tool): every ask the member's
//! Inbox lists or listed (open, answered, withdrawn), every integration
//! access request, and every notice the Inbox lists or listed (active or
//! dismissed), searched and filtered, a page at a time.
//!
//! Who is listed is the Inbox's own rule: an ask raised to the member
//! (never one only a Hive thread answers, `for_hive`), from no thread that
//! started on a channel; a notice of anyone's but the hub's own
//! operational alerts (the hub's notices for the member are listed). A
//! thread reads only what `record.rows` would show it of each (never past
//! a sealed compartment either way): its asks as `asks_seen` weighs them,
//! its notices and requests as `Seer::see` does.
//!
//! Words are searched in what the entry says: its id, title and words, an
//! ask's brief and parts (their questions, options, answers and notes, but
//! never a secret's or a private part's), why it was withdrawn, a request's
//! integration, reason and answer, and the names of its project, thread and
//! role. No secret's value is ever read or said: the record keeps none.
//! What the hub words itself (a verdict, a decision, a sender with no name
//! of its own) is found by the app's Chinese for it too ([`CHINESE`]).
//!
//! One read of the record answers it whole: every ask, notice and request
//! is read once, and each project, thread and role they name once, however
//! many name it; the deliverables of the page's notices are read together.

use std::collections::{HashMap, HashSet};

use pill_proto::reads::{
    inbox_history_cursor, parse_inbox_history_cursor, InboxHistoryAnswer, InboxHistoryArgs, InboxHistoryEntry, InboxHistoryEntryKind, InboxHistoryEntryStatus, InboxHistoryKind, InboxHistoryOut,
    InboxHistoryStatus, RowCollection, INBOX_HISTORY_PREVIEW_MOST,
};
use pill_proto::{
    spend_settles, Actor, AnswerValue, Ask, AskState, IntegrationAccessDecision, IntegrationAccessRequestRow, IntegrationPlace, IntegrationRequestState, Notice, Part, PartAnswer, PartSpec, Project, ProjectId, Revision, Role, Thread, ThreadId, ThreadOrigin, SPEND_CANCEL_UNCONFIRMED, SPEND_NOT_CANCELLED,
    SPEND_PROVIDER_THROUGH,
};
use pill_record::{RecordStore, SqliteStore, StoreError};
use serde_json::Value;

use crate::reads::Sight;
use crate::record::Record;

/// One entry before it is paged, with what it is sorted and searched by.
struct Found {
    entry: InboxHistoryEntry,
    /// Its place in the order: `(at, rev, id)`, newest first.
    rev: Revision,
    /// Everything searched, in lower case.
    words: String,
}

/// What the rows name, each read once.
struct Names<'a> {
    store: &'a SqliteStore,
    projects: HashMap<ProjectId, Project>,
    threads: HashMap<ThreadId, Option<Thread>>,
    roles: HashMap<String, Option<Role>>,
    /// Whether a query asks for words: with none, no entry's words are gathered.
    search: bool,
}

impl<'a> Names<'a> {
    fn read(store: &'a SqliteStore, search: bool) -> Result<Names<'a>, StoreError> {
        let projects = store.all::<Project>()?.into_iter().map(|p| (p.id.clone(), p)).collect();
        Ok(Names { store, projects, threads: HashMap::new(), roles: HashMap::new(), search })
    }

    /// A thread, live or removed, read once.
    fn thread(&mut self, id: &ThreadId) -> Result<Option<&Thread>, StoreError> {
        if !self.threads.contains_key(id) {
            let row = self.store.find_any_thread(id.as_str())?;
            self.threads.insert(id.clone(), row);
        }
        Ok(self.threads.get(id).and_then(Option::as_ref))
    }

    fn role_name(&mut self, thread: &ThreadId) -> Result<Option<String>, StoreError> {
        let Some(role) = self.thread(thread)?.and_then(|t| t.role.clone()) else { return Ok(None) };
        let key = role.to_string();
        if !self.roles.contains_key(&key) {
            let row = self.store.find::<Role>(&key)?;
            self.roles.insert(key.clone(), row);
        }
        Ok(self.roles.get(&key).and_then(Option::as_ref).map(|r| r.name.clone()).filter(|n| !n.trim().is_empty()))
    }

    fn project_name(&self, project: &ProjectId) -> Option<String> {
        self.projects.get(project).map(|p| p.name.clone())
    }
}

/// `inbox.history`, held to `sight` (a member sees it all).
pub(crate) async fn read(record: &Record, sight: &Sight, actor: &Actor, asked: InboxHistoryArgs) -> Result<Value, String> {
    if asked.home_only && asked.project.is_some() {
        return Err("name a `project` or `home_only`, not both".into());
    }
    if let Some(project) = &asked.project {
        if !sight.sees_project(project) {
            return Err("there is no such thing this caller may see".into());
        }
    }
    if let (Some(since), Some(until)) = (asked.since, asked.until) {
        if since > until {
            return Err("`since` is after `until`".into());
        }
    }
    let cursor = asked.cursor.as_deref().filter(|c| !c.trim().is_empty()).map(parse_inbox_history_cursor).transpose()?;
    let (sight, actor) = (sight.clone(), actor.clone());
    let out = record
        .read(move |store| told(store, &sight, &actor, &asked, cursor))
        .await
        .map_err(|err| err.to_string())?;
    serde_json::to_value(out).map_err(|err| err.to_string())
}

/// [`read`]'s answer, from the record: `sight` is `actor`'s.
pub(crate) fn told(store: &SqliteStore, sight: &Sight, actor: &Actor, asked: &InboxHistoryArgs, cursor: Option<(i64, Revision, String)>) -> Result<InboxHistoryOut, StoreError> {
    let found = gather(store, sight, asked, &terms_of(asked.query.as_deref()))?;
    page(store, actor, found, asked, cursor)
}

/// The words a query looks for: each, lower case, must be held.
pub(crate) fn terms_of(query: Option<&str>) -> Vec<String> {
    query.unwrap_or_default().split_whitespace().map(str::to_lowercase).filter(|t| !t.is_empty()).take(16).collect()
}

/// Every entry that every filter holds, newest first.
fn gather(store: &SqliteStore, sight: &Sight, asked: &InboxHistoryArgs, terms: &[String]) -> Result<Vec<Found>, StoreError> {
    let kind = asked.kind.unwrap_or_default();
    let status = asked.status.unwrap_or_default();
    let mut names = Names::read(store, !terms.is_empty())?;
    let mut found = Vec::new();
    let wants_asks = kind != InboxHistoryKind::Notices && !matches!(status, InboxHistoryStatus::Dismissed);
    let wants_notices = kind != InboxHistoryKind::Asks && matches!(status, InboxHistoryStatus::All | InboxHistoryStatus::Open | InboxHistoryStatus::Dismissed);
    let keep = |entry: &InboxHistoryEntry| -> bool {
        let placed = match (&asked.project, asked.home_only) {
            (Some(project), _) => entry.project.as_ref() == Some(project),
            (None, true) => entry.project.is_none(),
            (None, false) => true,
        };
        placed && asked.since.is_none_or(|since| entry.at >= since) && asked.until.is_none_or(|until| entry.at <= until) && status_holds(status, entry.status)
    };
    if wants_asks {
        let mut asks = Vec::new();
        for ask in store.all::<Ask>()? {
            if ask.for_hive.is_some() {
                continue;
            }
            if let Some(thread) = &ask.thread {
                if names.thread(thread)?.is_some_and(|t| matches!(t.origin, ThreadOrigin::Channel { .. })) {
                    continue;
                }
            }
            asks.push(ask);
        }
        if sight.thread.is_some() {
            asks = crate::reads::asks_seen(store, sight, asks)?;
            // As `record.rows` tells each: neither read nor found by a search.
            for withdrawn in asks.iter_mut().filter_map(|ask| ask.withdrawn.as_mut()) {
                withdrawn.note = pill_record::withdrawal_told(&withdrawn.note).to_owned();
            }
        }
        for ask in &asks {
            let one = ask_entry(&mut names, sight, ask)?;
            if keep(&one.entry) && holds(&one.words, terms) {
                found.push(one);
            }
        }
        let mut requests = store.all::<IntegrationAccessRequestRow>()?;
        if sight.thread.is_some() {
            let seen = seen_ids(store, sight, RowCollection::IntegrationAccessRequests, &requests)?;
            requests.retain(|r| seen.contains(&r.id.to_string()));
        }
        for request in &requests {
            let one = request_entry(&mut names, sight, request)?;
            if keep(&one.entry) && holds(&one.words, terms) {
                found.push(one);
            }
        }
    }
    if wants_notices {
        let mut notices: Vec<Notice> = store.all::<Notice>()?.into_iter().filter(listed_notice).collect();
        if sight.thread.is_some() {
            let seen = seen_ids(store, sight, RowCollection::Notices, &notices)?;
            notices.retain(|n| seen.contains(&n.id.to_string()));
            for notice in &mut notices {
                notice.text = store.notice_text_for(notice)?;
            }
        }
        for notice in &notices {
            let one = notice_entry(&mut names, sight, notice)?;
            if keep(&one.entry) && holds(&one.words, terms) {
                found.push(one);
            }
        }
    }
    found.sort_by(|a, b| order_key(b).cmp(&order_key(a)));
    Ok(found)
}

fn order_key(found: &Found) -> (i64, u64, &str) {
    (found.entry.at, found.rev.0, found.entry.id.as_str())
}

/// The page after the cursor, its pins read together, and how to read on.
fn page(store: &SqliteStore, actor: &Actor, found: Vec<Found>, asked: &InboxHistoryArgs, cursor: Option<(i64, Revision, String)>) -> Result<InboxHistoryOut, StoreError> {
    let total = u32::try_from(found.len()).unwrap_or(u32::MAX);
    let limit = asked.limit() as usize;
    let after: Vec<Found> = match &cursor {
        Some((at, rev, id)) => found.into_iter().filter(|f| order_key(f) < (*at, rev.0, id.as_str())).collect(),
        None => found,
    };
    let has_more = after.len() > limit;
    let mut entries: Vec<(InboxHistoryEntry, Revision)> = after.into_iter().take(limit).map(|f| (f.entry, f.rev)).collect();
    let next_cursor = if has_more { entries.last().map(|(e, rev)| inbox_history_cursor(e.at, *rev, &e.id)) } else { None };
    // The deliverables the page's notices deliver: read together, never one
    // read per notice, held to what the caller sees of each.
    let notices: Vec<pill_proto::NoticeId> = entries.iter().filter(|(e, _)| e.kind == InboxHistoryEntryKind::Notice).filter_map(|(e, _)| e.id.parse().ok()).collect();
    let mut delivered: HashMap<String, String> = HashMap::new();
    for chunk in notices.chunks(pill_proto::PINS_READ_MOST) {
        let args = pill_proto::DeliverablePinsArgs { notices: chunk.to_vec(), ..Default::default() };
        let read = match store.deliverable_pins(actor, &args) {
            Ok(read) => read,
            // A notice's file is said where it can be read; a read refused
            // leaves the page without it rather than without the page.
            Err(StoreError::Refused(_)) => continue,
            Err(err) => return Err(err),
        };
        for pin in read["pins"].as_array().into_iter().flatten() {
            let (Some(notice), Some(name)) = (pin["subject"]["notice"].as_str(), pin["deliverables"][0]["name"].as_str()) else { continue };
            if !name.trim().is_empty() {
                delivered.insert(notice.to_owned(), name.to_owned());
            }
        }
    }
    for (entry, _) in &mut entries {
        if let Some(name) = delivered.remove(&entry.id) {
            entry.deliverable_name = Some(name);
        }
    }
    Ok(InboxHistoryOut { rev: store.revision(), total, has_more, next_cursor, entries: entries.into_iter().map(|(e, _)| e).collect() })
}

/// The ids of `rows` the sight lets its caller see, as `record.rows` decides.
fn seen_ids<T: serde::Serialize>(store: &SqliteStore, sight: &Sight, collection: RowCollection, rows: &[T]) -> Result<HashSet<String>, StoreError> {
    let values: Vec<Value> = rows.iter().map(|r| serde_json::to_value(r).unwrap_or(Value::Null)).collect();
    Ok(crate::reads::seen_among(store, sight, collection, values)?.into_iter().filter_map(|row| row["id"].as_str().map(str::to_owned)).collect())
}

/// Whether the Inbox lists a notice (or listed it, before it was
/// dismissed): never one of the hub's own operational alerts.
pub(crate) fn listed_notice(notice: &Notice) -> bool {
    !matches!(notice.from, Actor::Hub) || notice.for_member
}

fn status_holds(asked: InboxHistoryStatus, is: InboxHistoryEntryStatus) -> bool {
    use InboxHistoryEntryStatus as E;
    match asked {
        InboxHistoryStatus::All => true,
        InboxHistoryStatus::Open => matches!(is, E::Open | E::Active),
        InboxHistoryStatus::Answered => is == E::Answered,
        InboxHistoryStatus::Withdrawn => is == E::Withdrawn,
        InboxHistoryStatus::Dismissed => is == E::Dismissed,
    }
}

/// What a query is searched in: the words, one per line, lower case.
fn searched(words: Vec<String>) -> String {
    words.join("\n").to_lowercase()
}

/// Whether every term is held.
fn holds(words: &str, terms: &[String]) -> bool {
    terms.iter().all(|term| words.contains(term.as_str()))
}

/// The hub's own words as the app says them in Chinese: the catalogs' key
/// (`client/app/src/i18n/catalogs/*/asks.ts`), the English, `zh-CN` and
/// `zh-TW`. A query in Chinese finds a row by what the row reads there.
/// `client/app/test/inbox-history.test.mjs` holds each to the catalogs.
const CHINESE: &[(&str, &str, &str, &str)] = &[
    ("approved", "Approved", "已批准", "已核准"),
    ("pr.merged", "Merged", "已合并", "已合併"),
    ("declined", "Declined", "已拒绝", "已拒絕"),
    ("hist.unconfirmed", "Cancellation not confirmed", "取消尚未确认", "取消尚未確認"),
    ("hist.notCancelled", "Not cancelled", "未取消", "未取消"),
    ("signedOff", "Signed off", "已验收", "已驗收"),
    ("hist.secretSaved", "Secret saved", "已保存机密", "已儲存機密"),
    ("given", "Given", "已提供", "已提供"),
    ("hist.yes", "Yes", "是", "是"),
    ("hist.no", "No", "否", "否"),
    ("share.always", "Always allowed", "始终允许", "一律允許"),
    ("fact.defaultModel", "Default model", "默认模型", "預設模型"),
    ("hist.file1", "1 file", "1 个文件", "1 個檔案"),
    ("nFiles", "{n} files", "{n}个文件", "{n}個檔案"),
    ("hist.prReview", "Approved as a review on {forge}; not merged", "已在{forge}审查并批准，未合并", "已在{forge}審查並核准，未合併"),
    ("hist.prReviewNote", "Approved as a review on {forge}; not merged. Review comment: {comment}", "已在{forge}审查并批准，未合并。审查评论：{comment}", "已在{forge}審查並核准，未合併。審查留言：{comment}"),
    ("hist.prMergedSha", "Merged on {forge} ({sha}) via {method}", "已在{forge}合并（{sha}，{method}）", "已在{forge}合併（{sha}，{method}）"),
    ("hist.prMerged", "Merged on {forge} via {method}", "已在{forge}合并（{method}）", "已在{forge}合併（{method}）"),
    ("hist.merge.merge", "merge", "合并提交", "合併提交"),
    ("hist.merge.squash", "squash", "压缩并合并", "壓縮並合併"),
    ("hist.merge.rebase", "rebase", "变基并合并", "重定基底並合併"),
    ("pr.changes", "Changes requested", "已要求更改", "已要求變更"),
    ("hist.granted", "Granted", "已授权", "已授權"),
    ("share.onceDone", "Allowed once", "已允许一次", "已允許一次"),
    ("unl.denied", "Denied", "未允许", "未允許"),
    ("hist.accessKind", "Access", "访问权限", "存取權限"),
    ("hist.who.assistant", "Assistant", "助手", "助理"),
    ("hist.who.routine", "Routine", "自动化", "自動化"),
    ("hist.who.member", "Member", "成员", "成員"),
    ("hist.who.outside", "Outside", "外部人员", "外部人員"),
    ("notice", "Notice", "通知", "通知"),
];

/// What the hub says as `said`, in `zh-CN` and in `zh-TW`; none where
/// Chinese says it the same (Hive, Pill).
fn chinese(said: &str) -> Option<[&'static str; 2]> {
    CHINESE.iter().find(|(_, english, ..)| *english == said).map(|(_, _, cn, tw)| [*cn, *tw])
}

/// `words` in Chinese with its `{placeholders}` filled in turn, as the app
/// fills them (`i18n/spacing.ts`): `spaced`, one space between Chinese and
/// the Latin letters or digits beside it.
fn filled(words: &str, values: &[(&str, &str)], spaced: bool) -> String {
    let gap = |before: Option<char>, after: Option<char>| -> &'static str {
        let han = |c: Option<char>| c.is_some_and(|c| ('\u{3400}'..='\u{9fff}').contains(&c));
        let latin = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
        if spaced && (han(before) && latin(after) || latin(before) && han(after)) { " " } else { "" }
    };
    let mut out = words.to_owned();
    for (name, value) in values {
        let Some((before, after)) = out.split_once(&format!("{{{name}}}")) else { continue };
        let (open, close) = (gap(before.chars().last(), value.chars().next()), gap(value.chars().last(), after.chars().next()));
        out = format!("{before}{open}{value}{close}{after}");
    }
    out
}

/// Adds what the hub says as `said` in Chinese to what is searched, its
/// placeholders filled by language: as the row reads, and with no space
/// beside a name or a number, as it may be typed.
fn chinese_words(said: &str, values: [&[(&str, &str)]; 2], words: &mut Vec<String>) {
    for (own, values) in chinese(said).into_iter().flatten().zip(values) {
        let shown = filled(own, values, true);
        let close = filled(&own.replace(' ', ""), values, false);
        if close != shown {
            words.push(close);
        }
        words.push(shown);
    }
}

/// Adds an answer the hub or a forge's action worded, in Chinese, to what is
/// searched. Never called for a person's own words ([`own_words`]).
fn answer_chinese(said: &str, words: &mut Vec<String>) {
    fn alike(said: &str, values: &[(&str, &str)], words: &mut Vec<String>) {
        chinese_words(said, [values, values], words);
    }
    if let Some(on) = said.strip_prefix("Approved as a review on ") {
        let Some((forge, rest)) = on.split_once("; not merged") else { return };
        match rest.strip_prefix(". Review comment: ") {
            Some(comment) => alike("Approved as a review on {forge}; not merged. Review comment: {comment}", &[("forge", forge), ("comment", comment)], words),
            None => alike("Approved as a review on {forge}; not merged", &[("forge", forge)], words),
        }
    } else if let Some((on, [cn, tw])) = said.strip_prefix("Merged on ").and_then(|on| on.rsplit_once(" via ")).and_then(|(on, method)| Some((on, chinese(method)?))) {
        alike("Merged", &[], words);
        match on.strip_suffix(')').and_then(|on| on.rsplit_once(" (")) {
            Some((forge, sha)) => chinese_words("Merged on {forge} ({sha}) via {method}", [cn, tw].map(|method| [("forge", forge), ("sha", sha), ("method", method)]).each_ref().map(|v| v.as_slice()), words),
            None => chinese_words("Merged on {forge} via {method}", [cn, tw].map(|method| [("forge", on), ("method", method)]).each_ref().map(|v| v.as_slice()), words),
        }
    } else if let Some(asked) = said.strip_prefix("Changes requested") {
        let asked = asked.strip_prefix(": ").unwrap_or_default();
        words.extend(chinese("Changes requested").into_iter().flatten().map(|label| if asked.is_empty() { label.to_owned() } else { format!("{label}：{asked}") }));
    } else if let Some(n) = said.strip_suffix(" files") {
        alike("{n} files", &[("n", n)], words);
    } else {
        alike(said, &[], words);
    }
}

/// Who an entry is from, as its row names them.
struct Who {
    name: String,
    /// Whether the name is the hub's own word for one it knows no name of,
    /// not a role's or a person's.
    hubs: bool,
}

impl Who {
    fn hubs(name: &str) -> Who {
        Who { name: name.into(), hubs: true }
    }

    fn named(name: String) -> Who {
        Who { name, hubs: false }
    }

    /// Adds the name to what is searched, and what Chinese says for the
    /// hub's own: never for a role that has the same name.
    fn searched(&self, words: &mut Vec<String>) {
        words.push(self.name.clone());
        if self.hubs {
            chinese_words(&self.name, [&[], &[]], words);
        }
    }
}

/// Who is named for a thread: its role's name, else Hive in a project and
/// the assistant outside every one.
fn thread_who(names: &mut Names, thread: &ThreadId, project: Option<&ProjectId>) -> Result<Who, StoreError> {
    Ok(match names.role_name(thread)? {
        Some(role) => Who::named(capitalized(&role)),
        None if project.is_some() => Who::hubs("Hive"),
        None => Who::hubs("Assistant"),
    })
}

fn actor_who(names: &mut Names, sight: &Sight, by: &Actor, project: Option<&ProjectId>) -> Result<Who, StoreError> {
    Ok(match by {
        Actor::Thread { thread } => thread_who(names, thread, project)?,
        Actor::Hub => Who::hubs("Pill"),
        Actor::Routine { .. } => Who::hubs("Routine"),
        Actor::Member { .. } | Actor::Page { .. } => Who::hubs("Member"),
        Actor::Outside { name } => {
            let name = if sight.thread.is_some() { pill_proto::outside_name_told(name) } else { name.clone() };
            if name.trim().is_empty() {
                Who::hubs("Outside")
            } else {
                Who::named(name)
            }
        }
    })
}

fn capitalized(word: &str) -> String {
    let mut chars = word.trim().chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// The thread's title and project, where the caller sees the thread.
fn thread_facts(names: &mut Names, sight: &Sight, thread: Option<&ThreadId>) -> Result<(Option<String>, Option<ProjectId>), StoreError> {
    let Some(id) = thread else { return Ok((None, None)) };
    if !sight.sees_thread_id(id) {
        return Ok((None, None));
    }
    let store = names.store;
    Ok(match names.thread(id)? {
        Some(t) => {
            let title = if sight.thread.is_some() { store.title_for(&Actor::Hub, t)? } else { t.title.clone() };
            (Some(title).filter(|title| !title.trim().is_empty()), t.project.clone())
        }
        None => (None, None),
    })
}

/// The project an ask or a notice that names none is filed in: its
/// thread's (`of_thread`, [`thread_facts`]), or, where that is a hidden
/// check-in the hub has swept, that one's still, though it is never named.
///
/// A thread a member removed keeps its project here ([`Names::thread`]), so
/// what a project was asked and told stays in its History. The Inbox's lists
/// and Notice Focus part from this on purpose: they read the device's copy,
/// which holds no removed thread, and show such a notice as Home's (the
/// app's `noticeProject.ts`).
fn filed_in(names: &Names, sight: &Sight, own: Option<&ProjectId>, of_thread: Option<ProjectId>, thread: Option<&ThreadId>) -> Result<Option<ProjectId>, StoreError> {
    match own.cloned().or(of_thread) {
        Some(project) => Ok(Some(project)),
        None => sight.swept_project_of(names.store, thread),
    }
}

fn ask_entry(names: &mut Names, sight: &Sight, ask: &Ask) -> Result<Found, StoreError> {
    let (thread_title, thread_project) = thread_facts(names, sight, ask.thread.as_ref())?;
    let project = filed_in(names, sight, ask.project.as_ref(), thread_project, ask.thread.as_ref())?;
    let who = actor_who(names, sight, &ask.raised.by, project.as_ref())?;
    let (status, at) = match ask.state {
        AskState::Answered => (InboxHistoryEntryStatus::Answered, ask.parts.iter().filter_map(|p| p.answer.as_ref().map(|a| a.at)).max().unwrap_or(ask.raised.at)),
        AskState::Withdrawn => (InboxHistoryEntryStatus::Withdrawn, ask.withdrawn.as_ref().map(|w| w.at).unwrap_or(ask.raised.at)),
        AskState::Open => (InboxHistoryEntryStatus::Open, ask.surfaced_at.unwrap_or(ask.raised.at)),
    };
    let answers = (ask.state == AskState::Answered).then(|| answers_of(&ask.parts));
    let preview = match ask.state {
        AskState::Answered => answers_said(&ask.parts, answers.as_deref().unwrap_or_default()),
        AskState::Withdrawn => ask.withdrawn.as_ref().map(withdrawn_said).filter(|n| !n.is_empty()).unwrap_or_else(|| plain(&ask.brief.context)),
        AskState::Open => plain(&ask.brief.context),
    };
    let project_name = project.as_ref().and_then(|p| names.project_name(p));
    let words = if names.search {
        let mut words = vec![ask.id.to_string(), ask.title.clone(), ask.brief.context.clone()];
        who.searched(&mut words);
        if let Some(w) = &ask.withdrawn {
            words.push(w.note.clone());
            words.extend(attached_names(w));
        }
        for part in &ask.parts {
            part_words(part, ask.state == AskState::Answered, &mut words);
        }
        words.extend(project_name.clone());
        words.extend(thread_title.clone());
        searched(words)
    } else {
        String::new()
    };
    // An ask to run a command, as a thread is told it (`record.rows` of
    // asks): no link's key, in what it reads or in what its search finds.
    let runs = |part: &Part| matches!(&part.spec, PartSpec::Change { of: Some(pill_proto::ChangeOf::Setting { command }), .. } if matches!(**command, pill_proto::Command::JobStart(_)));
    let cut = sight.thread.is_some() && ask.parts.iter().any(runs);
    let told = |text: String| if cut { pill_proto::link_tokens::redact(&text) } else { text };
    let (words, preview) = (told(words), told(preview));
    // Each answer is cut of its keys whole, before it is made short.
    let answers = answers.map(|answers| short_answers(answers.into_iter().map(|a| InboxHistoryAnswer { text: told(a.text), ..a }).collect()));
    let entry = InboxHistoryEntry {
        kind: InboxHistoryEntryKind::Ask,
        id: ask.id.to_string(),
        status,
        at,
        raised_at: ask.raised.at,
        project,
        project_name,
        thread: ask.thread.clone().filter(|t| sight.sees_thread_id(t)),
        thread_title,
        who_own: !who.hubs,
        who: who.name,
        title: told(plain(&ask.title)),
        preview: short(&preview),
        answers,
        blocking: ask.blocking,
        parts_count: u32::try_from(ask.parts.len()).unwrap_or(u32::MAX),
        deliverable_name: None,
        integration: None,
    };
    Ok(Found { entry, rev: ask.created_rev, words })
}

/// Whether a part's answer stays unsaid: a secret's or a private part's.
fn unsaid(part: &Part) -> bool {
    matches!(part.spec, PartSpec::Secret { .. } | PartSpec::Private { .. })
}

/// What a part asks and how it was answered, for the search: never a
/// secret's or a private part's answer or note, and that it was given or
/// declined only once the ask is `answered`, when its row says so.
fn part_words(part: &Part, answered: bool, words: &mut Vec<String>) {
    match &part.spec {
        PartSpec::Choice { question, options, .. } => {
            words.push(question.clone());
            words.extend(options.iter().map(|o| o.label.clone()));
        }
        PartSpec::Text { question, .. } | PartSpec::Pick { question, .. } | PartSpec::File { question, .. } | PartSpec::Model { question, .. } => words.push(question.clone()),
        PartSpec::Approve { action, does, .. } => words.extend([action.clone(), does.clone()]),
        PartSpec::SignOff { what, .. } | PartSpec::Private { what } | PartSpec::ComputerUse { what, .. } => words.push(what.clone()),
        PartSpec::Secret { name, what, service, .. } => words.extend([name.clone(), what.clone(), service.clone()]),
        PartSpec::Spend { vendor, item, .. } => words.extend([vendor.clone(), item.clone()]),
        PartSpec::Draft { recipient, text, .. } => words.extend([recipient.clone(), text.clone()]),
        PartSpec::Change { before, after, .. } => words.extend([before.clone(), after.clone()]),
        PartSpec::Connect { account, integration_id, .. } => words.extend(account.iter().chain(integration_id.iter()).cloned()),
        PartSpec::OutwardDraft { to, subject, body, integration_id, .. } => {
            words.extend(to.iter().cloned());
            words.extend([subject.clone(), body.clone()]);
            words.extend(integration_id.iter().cloned());
        }
        PartSpec::PreflightApproval { action, target, undo, integration_id, .. } => {
            words.extend([action.clone(), target.clone(), undo.clone()]);
            words.extend(integration_id.iter().cloned());
        }
        PartSpec::SecretLease { vault_integration, item_name, target_host, why, .. } => {
            words.extend([vault_integration.clone(), item_name.clone(), target_host.clone(), why.clone()]);
        }
        PartSpec::VaultUnlock { secret, reason, target, .. } => {
            words.extend([secret.clone(), reason.clone()]);
            words.extend(target.iter().cloned());
        }
        PartSpec::CardSave { card, vendor, purpose, billing_terms } => {
            words.extend([card.clone(), vendor.clone(), purpose.clone()]);
            words.extend(billing_terms.iter().cloned());
        }
        PartSpec::Page { .. } => {}
    }
    let Some(answer) = &part.answer else { return };
    let said = answer_said(part);
    if let Some(said) = said.as_deref().filter(|said| (answered || !unsaid(part)) && !own_words(part, said)) {
        answer_chinese(said, words);
    }
    if unsaid(part) {
        return;
    }
    words.extend(said);
    for hubs in denied_in_words(part).then_some(DENIED).into_iter().chain(still_going(part)) {
        words.push(hubs.into());
        answer_chinese(hubs, words);
    }
    words.push(answer.note.clone());
    // What a forge's action did is its note's too, where its answer is a yes.
    if forge_worded(answer, &answer.note) {
        answer_chinese(&plain(&answer.note), words);
    }
}

/// Whether `said`, an answer's words or its note, is what an action on a
/// pull request says it did (`git_forge::settlement`), not a person's: the
/// answer came through that action, and it starts as the action's words do.
fn forge_worded(answer: &PartAnswer, said: &str) -> bool {
    matches!(answer.through.as_str(), "pr_approve" | "pr_merge" | "pr_request_changes") && ["Approved as a review on ", "Merged on ", "Changes requested"].iter().any(|says| said.starts_with(says))
}

/// Whether how a part was answered (`said`, [`answer_said`]) is in a
/// person's or an agent's own words, not the hub's or a forge's action's.
fn own_words(part: &Part, said: &str) -> bool {
    let Some(answer) = part.answer.as_ref().filter(|_| !unsaid(part)) else { return false };
    match &answer.value {
        AnswerValue::Text { .. } => !forge_worded(answer, said),
        AnswerValue::Chosen { .. } | AnswerValue::Model { model: Some(_) } => true,
        AnswerValue::Yes | AnswerValue::No | AnswerValue::Always { .. } | AnswerValue::Given { .. } | AnswerValue::Files { .. } | AnswerValue::Model { model: None } => false,
    }
}

/// How one part was answered, in plain words; none for a part answered
/// with nothing to say, and never a secret's or private part's words.
fn answer_said(part: &Part) -> Option<String> {
    let answer = part.answer.as_ref()?;
    if unsaid(part) {
        return match &answer.value {
            AnswerValue::Given { .. } | AnswerValue::Text { .. } if matches!(part.spec, PartSpec::Secret { .. }) => Some("Secret saved".into()),
            AnswerValue::No => Some("Declined".into()),
            _ => Some("Given".into()),
        };
    }
    let approval = matches!(
        part.spec,
        PartSpec::Approve { .. }
            | PartSpec::Spend { .. }
            | PartSpec::Change { .. }
            | PartSpec::Draft { .. }
            | PartSpec::Connect { .. }
            | PartSpec::ComputerUse { .. }
            | PartSpec::OutwardDraft { .. }
            | PartSpec::PreflightApproval { .. }
            | PartSpec::SecretLease { .. }
            | PartSpec::VaultUnlock { .. }
            | PartSpec::CardSave { .. }
    );
    Some(match &answer.value {
        // As its card's button and its notice say it, in Pill or at its provider.
        AnswerValue::No if part.spec.names_spend_provider() => DENIED.into(),
        AnswerValue::Yes if matches!(part.spec, PartSpec::SignOff { .. }) => "Signed off".into(),
        AnswerValue::Yes if approval => "Approved".into(),
        AnswerValue::Yes => "Yes".into(),
        AnswerValue::No if approval || matches!(part.spec, PartSpec::SignOff { .. }) => "Declined".into(),
        AnswerValue::No => "No".into(),
        AnswerValue::Always { .. } => "Always allowed".into(),
        AnswerValue::Chosen { options } => {
            let labels: Vec<String> = match &part.spec {
                PartSpec::Choice { options: offered, .. } => options.iter().map(|id| offered.iter().find(|o| &o.id == id).map(|o| o.label.clone()).filter(|l| !l.trim().is_empty()).unwrap_or_else(|| id.clone())).collect(),
                _ => options.clone(),
            };
            labels.join(", ")
        }
        AnswerValue::Text { text } => plain(text),
        AnswerValue::Given { .. } => "Given".into(),
        AnswerValue::Files { files, .. } => match files.len() {
            1 => "1 file".into(),
            n => format!("{n} files"),
        },
        AnswerValue::Model { model } => model.as_ref().map(|m| m.model.clone()).unwrap_or_else(|| "Default model".into()),
    })
    .filter(|said| !said.trim().is_empty())
}

/// How a no to a payment a provider asks for reads.
const DENIED: &str = "Denied";

/// Whether the member said no to a provider's payment in words of their own: as
/// the hub takes it, any answer of theirs but a yes.
fn denied_in_words(part: &Part) -> bool {
    let said = part.answer.as_ref().is_some_and(|a| !matches!(a.value, AnswerValue::Yes | AnswerValue::No) && a.through != SPEND_PROVIDER_THROUGH);
    said && matches!(part.spec, PartSpec::Spend { .. }) && part.spec.names_spend_provider()
}

/// What is left of a payment the member denied, where its provider did not
/// cancel it or has not said it did: their answered ask has left the Inbox and
/// its thread, and one that only waited has no notice, so its row here says it.
/// None once it is over, nor of any other part.
fn still_going(part: &Part) -> Option<&'static str> {
    let PartSpec::Spend { next_action: Some(next), approval_status, .. } = &part.spec else { return None };
    let denied = part.answer.as_ref().is_some_and(|a| a.value != AnswerValue::Yes && a.through != SPEND_PROVIDER_THROUGH);
    if !denied || approval_status.as_deref().and_then(spend_settles).is_some() {
        return None;
    }
    if next.kind == SPEND_NOT_CANCELLED {
        return Some("Not cancelled");
    }
    (next.kind == SPEND_CANCEL_UNCONFIRMED || next.resolution.as_deref() == Some(SPEND_CANCEL_UNCONFIRMED)).then_some("Cancellation not confirmed")
}

/// An answered ask's answers, each part's in order. A denied payment says
/// first that it was, then what is left of it ([`still_going`]), and only then
/// the member's own words, where they gave some: the line is cut at its end.
fn answers_of(parts: &[Part]) -> Vec<InboxHistoryAnswer> {
    let hubs = |text: &str| InboxHistoryAnswer { own: false, text: text.into() };
    let of = |part: &Part| {
        let said = answer_said(part).map(|text| InboxHistoryAnswer { own: own_words(part, &text), text });
        let left = still_going(part).map(hubs);
        if denied_in_words(part) {
            [Some(hubs(DENIED)), left, said]
        } else {
            [said, left, None]
        }
    };
    parts.iter().flat_map(of).flatten().collect()
}

/// An answered ask's answers on one line, else the first note given with one.
fn answers_said(parts: &[Part], answers: &[InboxHistoryAnswer]) -> String {
    if !answers.is_empty() {
        return answers.iter().map(|a| a.text.as_str()).collect::<Vec<_>>().join("; ");
    }
    parts.iter().filter(|p| !unsaid(p)).filter_map(|p| p.answer.as_ref()).map(|a| plain(&a.note)).find(|n| !n.is_empty()).unwrap_or_default()
}

/// Why an ask was withdrawn, as its row shows it: the note's words (not that
/// they were dictated), else the names of what came attached to it.
fn withdrawn_said(w: &pill_proto::ask::Withdrawn) -> String {
    let said = plain(pill_proto::attach::strip_dictation_signature(&w.note));
    if said.is_empty() {
        attached_names(w).join(", ")
    } else {
        said
    }
}

/// The names of the files and the titles of the references attached to a
/// withdrawal's note.
fn attached_names(w: &pill_proto::ask::Withdrawn) -> Vec<String> {
    w.note_stored.iter().map(|file| &file.name).chain(w.note_refs.iter().map(|r| &r.title)).map(|name| plain(name)).filter(|name| !name.is_empty()).collect()
}

fn notice_entry(names: &mut Names, sight: &Sight, notice: &Notice) -> Result<Found, StoreError> {
    // Its project as the Inbox files it (the app's `noticeProject.ts`): the
    // one it names, else that of who posted it, else (the hub's, a
    // member's) of the thread it is about.
    let poster = notice.from.thread().or(notice.thread.as_ref()).cloned();
    let (poster_title, poster_project) = thread_facts(names, sight, poster.as_ref())?;
    let thread = notice.thread.clone().or(poster.clone()).filter(|t| sight.sees_thread_id(t));
    let thread_title = match (&notice.thread, &poster) {
        (Some(named), Some(from)) if named != from => thread_facts(names, sight, Some(named))?.0,
        _ => poster_title,
    };
    let project = filed_in(names, sight, notice.project.as_ref(), poster_project, poster.as_ref())?;
    let who = actor_who(names, sight, &notice.from, project.as_ref())?;
    let (title, rest) = title_and_rest(&notice.text);
    let project_name = project.as_ref().and_then(|p| names.project_name(p));
    let words = if names.search {
        let mut words = vec![notice.id.to_string(), notice.text.clone()];
        who.searched(&mut words);
        if title.is_empty() {
            chinese_words("Notice", [&[], &[]], &mut words);
        }
        words.extend(project_name.clone());
        words.extend(thread_title.clone());
        searched(words)
    } else {
        String::new()
    };
    let entry = InboxHistoryEntry {
        kind: InboxHistoryEntryKind::Notice,
        id: notice.id.to_string(),
        status: if notice.past { InboxHistoryEntryStatus::Dismissed } else { InboxHistoryEntryStatus::Active },
        at: notice.at,
        raised_at: notice.at,
        project,
        project_name,
        thread,
        thread_title,
        who_own: !who.hubs,
        who: who.name,
        title: if title.is_empty() { "Notice".into() } else { title },
        preview: short(&rest),
        answers: None,
        blocking: false,
        parts_count: 0,
        deliverable_name: None,
        integration: None,
    };
    Ok(Found { entry, rev: notice.created_rev, words })
}

fn decision_said(decision: IntegrationAccessDecision) -> &'static str {
    match decision {
        IntegrationAccessDecision::GrantToProject => "Granted",
        IntegrationAccessDecision::AllowOnce => "Allowed once",
        IntegrationAccessDecision::Deny => "Denied",
    }
}

fn request_entry(names: &mut Names, sight: &Sight, request: &IntegrationAccessRequestRow) -> Result<Found, StoreError> {
    let (thread_title, _) = thread_facts(names, sight, Some(&request.thread))?;
    let project = match &request.place {
        IntegrationPlace::Project { project } => Some(project.clone()),
        IntegrationPlace::Home => None,
    };
    let who = thread_who(names, &request.thread, project.as_ref())?;
    let answered = request.state == IntegrationRequestState::Answered;
    let decision = request.decision.map(decision_said);
    let project_name = project.as_ref().and_then(|p| names.project_name(p));
    let integration = request.integration_id.trim().to_owned();
    // A reason of Markdown's marks alone has no words, and is none.
    let reason = plain(&request.reason);
    let preview = match (answered, decision) {
        (true, Some(said)) if !reason.is_empty() => format!("{said}: {reason}"),
        (true, Some(said)) => said.to_owned(),
        _ => reason.clone(),
    };
    let words = if names.search {
        let mut words = vec![request.id.to_string(), integration.clone(), request.reason.clone(), "access".into()];
        who.searched(&mut words);
        // As the row reads: a decision only once it is answered, and the
        // reason without its Markdown.
        words.push(preview.clone());
        // In Chinese as the app joins them: the title with no space, as it
        // may be typed, and the decision before its reason (`i18n/join.ts`).
        words.extend(chinese("Access").into_iter().flatten().map(|label| format!("{integration}{label}")));
        for label in decision.filter(|_| answered).and_then(chinese).into_iter().flatten() {
            words.push(if reason.is_empty() { label.to_owned() } else { format!("{label}：{reason}") });
        }
        words.extend(project_name.clone());
        words.extend(thread_title.clone());
        searched(words)
    } else {
        String::new()
    };
    let entry = InboxHistoryEntry {
        kind: InboxHistoryEntryKind::AccessRequest,
        id: request.id.to_string(),
        status: if answered { InboxHistoryEntryStatus::Answered } else { InboxHistoryEntryStatus::Open },
        at: if answered { request.answered_at.unwrap_or(request.created_at) } else { request.created_at },
        raised_at: request.created_at,
        project,
        project_name,
        thread: Some(request.thread.clone()).filter(|t| sight.sees_thread_id(t)),
        thread_title,
        who_own: !who.hubs,
        who: who.name,
        title: format!("{} access", capitalized(&integration)),
        preview: short(&preview),
        answers: None,
        blocking: request.blocking,
        parts_count: 0,
        deliverable_name: None,
        integration: Some(integration).filter(|i| !i.is_empty()),
    };
    Ok(Found { entry, rev: request.created_rev, words })
}

/// A notice's title (its first line with words in it) and the words after
/// it, each in plain words.
fn title_and_rest(text: &str) -> (String, String) {
    let mut lines = text.lines().map(plain).filter(|l| !l.is_empty());
    let title = lines.next().unwrap_or_default();
    let rest = lines.collect::<Vec<_>>().join(" ");
    (short(&title), rest)
}

/// Words held to [`INBOX_HISTORY_PREVIEW_MOST`] characters, cut on a
/// character with an ellipsis.
fn short(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= INBOX_HISTORY_PREVIEW_MOST {
        return text.to_owned();
    }
    let cut: String = text.chars().take(INBOX_HISTORY_PREVIEW_MOST - 1).collect();
    format!("{}…", cut.trim_end())
}

/// Answers held, all together, to what [`short`] holds their one line to:
/// the one that goes past it is cut with an ellipsis, and none follows it.
fn short_answers(answers: Vec<InboxHistoryAnswer>) -> Vec<InboxHistoryAnswer> {
    const BETWEEN: usize = "; ".len();
    let whole = answers.iter().map(|a| a.text.chars().count()).sum::<usize>() + BETWEEN * answers.len().saturating_sub(1);
    if whole <= INBOX_HISTORY_PREVIEW_MOST {
        return answers;
    }
    let mut kept = Vec::new();
    let mut room = INBOX_HISTORY_PREVIEW_MOST - 1;
    for mut answer in answers {
        let long = answer.text.chars().count();
        if long > room {
            let cut: String = answer.text.chars().take(room).collect();
            answer.text = format!("{}…", cut.trim_end());
            kept.push(answer);
            break;
        }
        kept.push(answer);
        room = room.saturating_sub(long + BETWEEN);
    }
    kept
}

/// Markdown said as plain words on one line: no heading, quote or list
/// marks, emphasis, code ticks or link targets (a link's and a picture's
/// words stay), runs of space made one.
pub(crate) fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let mut line = line.trim();
        line = line.trim_start_matches('#').trim_start();
        while let Some(rest) = line.strip_prefix('>') {
            line = rest.trim_start();
        }
        for mark in ["- [ ] ", "- [x] ", "- ", "* ", "+ "] {
            if let Some(rest) = line.strip_prefix(mark) {
                line = rest;
                break;
            }
        }
        let digits = line.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 && line[digits..].starts_with(". ") {
            line = &line[digits + 2..];
        }
        if line.chars().all(|c| matches!(c, '-' | '*' | '_' | '`' | '~' | ' ')) {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(&unlinked(line));
    }
    let cleaned: String = out.replace("**", "").replace("__", "").replace("~~", "").replace('`', "");
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `[words](target)` and `![words](target)` as their words alone.
fn unlinked(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find("](").map(|c| open + c) else { break };
        let Some(end) = rest[close + 2..].find(')').map(|e| close + 2 + e) else { break };
        let before = &rest[..open];
        out.push_str(before.strip_suffix('!').unwrap_or(before));
        out.push_str(&rest[open + 1..close]);
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn markdown_is_said_as_plain_words() {
        assert_eq!(plain("## Shipped **v2**\n\n- see [the notes](https://example.com/n) and ![a chart](x.png)\n---\n> `done`"), "Shipped v2 see the notes and a chart done");
        assert_eq!(plain("1. First\n2. Second"), "First Second");
        assert_eq!(plain("  "), "");
        assert_eq!(title_and_rest("# Title\n\nBody line one\nline two"), ("Title".to_owned(), "Body line one line two".to_owned()));
    }

    #[test]
    fn a_dismissal_is_said_by_its_words_else_by_what_it_carried() {
        let gone = |note: &str, carried: bool| -> pill_proto::ask::Withdrawn {
            let mut row = serde_json::json!({ "by": { "kind": "hub" }, "at": 1, "note": note, "explicit": true });
            if carried {
                row["note_files"] = serde_json::json!(["att_01JD0000000000000000000000"]);
                row["note_stored"] = serde_json::json!([{ "id": "att_01JD0000000000000000000000", "name": "hero-crop.png", "mime": "image/png", "size": 10 }]);
                row["note_refs"] = serde_json::json!([{ "kind": "project", "id": "prj_01JD0000000000000000000000", "title": "Launch", "read_with": [] }]);
            }
            serde_json::from_value(row).unwrap()
        };
        assert_eq!(withdrawn_said(&gone("Use **this** crop.", true)), "Use this crop.");
        assert_eq!(withdrawn_said(&gone("", true)), "hero-crop.png, Launch");
        assert_eq!(withdrawn_said(&gone("", false)), "");
        let spoken = format!("Not now.\n\n{}", pill_proto::attach::DICTATION_SIGNATURE);
        assert_eq!(withdrawn_said(&gone(&spoken, false)), "Not now.");
    }

    /// A part as the record keeps it, answered.
    fn answered(spec: Value, value: Value, through: &str, note: &str) -> Part {
        serde_json::from_value(json!({ "id": "p", "spec": spec, "answer": { "value": value, "note": note, "at": 1, "through": through } })).unwrap()
    }

    fn preflight() -> Value {
        json!({ "kind": "preflight_approval", "action": "Merge the fix", "target": "acme/site#12", "undo": "Revert it" })
    }

    fn found(part: &Part) -> String {
        found_in(part, true)
    }

    /// What a part is found by, in an ask `answered` or not.
    fn found_in(part: &Part, answered: bool) -> String {
        let mut words = Vec::new();
        part_words(part, answered, &mut words);
        searched(words)
    }

    fn finds(part: &Part, query: &str) -> bool {
        holds(&found(part), &terms_of(Some(query)))
    }

    #[test]
    fn each_answer_says_whose_words_it_is_in() {
        let approve = json!({ "kind": "approve", "action": "Book it", "does": "Holds the hall" });
        let text = json!({ "kind": "text", "question": "When?" });
        let choice = json!({ "kind": "choice", "question": "Go?", "options": [{ "id": "a", "label": "Approved", "consequence": "" }] });
        let model = json!({ "kind": "model", "question": "Which?" });
        let parts = [
            answered(approve.clone(), json!({ "kind": "yes" }), "web", ""),
            answered(text.clone(), json!({ "kind": "text", "text": "Yes; but **after** the launch" }), "web", ""),
            answered(choice, json!({ "kind": "chosen", "options": ["a"] }), "web", ""),
            answered(model.clone(), json!({ "kind": "model", "model": null }), "web", ""),
            answered(json!({ "kind": "secret", "name": "KEY", "what": "A key", "service": "" }), json!({ "kind": "given" }), "web", "hush-note"),
            answered(json!({ "kind": "private", "what": "A code" }), json!({ "kind": "given" }), "web", "hush-note"),
        ];
        let answers = answers_of(&parts);
        let told: Vec<(&str, bool)> = answers.iter().map(|a| (a.text.as_str(), a.own)).collect();
        assert_eq!(told, [("Approved", false), ("Yes; but after the launch", true), ("Approved", true), ("Default model", false), ("Secret saved", false), ("Given", false)]);
        assert_eq!(answers_said(&parts, &answers), "Approved; Yes; but after the launch; Approved; Default model; Secret saved; Given");

        // No answer with words: the line is a note's, and no answer is told.
        let noted = [answered(text, json!({ "kind": "text", "text": " " }), "web", "Approved")];
        assert_eq!((answers_of(&noted), answers_said(&noted, &[])), (Vec::new(), "Approved".to_owned()));
        let hushed = [answered(json!({ "kind": "private", "what": "A code" }), json!({ "kind": "given" }), "web", "hush-note")];
        assert_eq!(answers_said(&hushed, &[]), "", "a private part's note is never said");
    }

    /// A payment the member denied, in whatever words, that its provider did not
    /// cancel or has not said it did, says so right after that it was denied, before
    /// any words of theirs, however long, and is found by both in both languages;
    /// not once it is over, nor any other answer. Another ask's no is as it was.
    #[test]
    fn a_denied_payment_still_going_says_so_before_the_members_own_words() {
        let spend = |status: &str, kind: &str, resolution: Option<&str>| {
            json!({ "kind": "spend", "vendor": "Example Shop", "item": "A ticket", "amount": 2_500, "currency": "usd", "how_often": "once", "spend_request_id": "lsrq_001", "approval_status": status, "next_action": { "kind": kind, "resolution": resolution } })
        };
        let said = |part: &Part| answers_of(std::slice::from_ref(part)).into_iter().map(|a| (a.text, a.own)).collect::<Vec<_>>();
        let (no, words, yes) = (json!({ "kind": "no" }), json!({ "kind": "text", "text": "Use the other card" }), json!({ "kind": "yes" }));
        let unsure = || spend("pending_approval", "cancel_unconfirmed", Some("cancel_unconfirmed"));
        for (spec, left, chinese) in [(unsure(), "Cancellation not confirmed", "取消尚未确认"), (spend("requires_action", "terms_changed", Some("cancel_unconfirmed")), "Cancellation not confirmed", "取消尚未確認"), (spend("requires_action", "not_cancelled", None), "Not cancelled", "未取消")] {
            let part = answered(spec.clone(), no.clone(), "the app", "");
            assert_eq!(said(&part), [("Denied".to_owned(), false), (left.to_owned(), false)]);
            assert!(finds(&part, left) && finds(&part, chinese), "{left}");
            let part = answered(spec.clone(), words.clone(), "imessage", "");
            assert_eq!(said(&part), [("Denied".to_owned(), false), (left.to_owned(), false), ("Use the other card".to_owned(), true)]);
            for query in ["denied", "未允许", "未允許", "other card", left, chinese] {
                assert!(finds(&part, query), "{query}: {}", found(&part));
            }
            let long = answered(spec, json!({ "kind": "text", "text": "Use the other card ".repeat(40) }), "imessage", "");
            let short: Vec<String> = short_answers(answers_of(std::slice::from_ref(&long))).into_iter().map(|a| a.text).collect();
            assert!(short.len() == 3 && short[1] == left && short[2].ends_with('…'), "{short:?}");
        }
        // Over: their no is still said first, and in the word of its card.
        assert_eq!(said(&answered(spend("denied", "x", None), words.clone(), "the app", "")), [("Denied".to_owned(), false), ("Use the other card".to_owned(), true)]);
        let approve = json!({ "kind": "approve", "action": "Book it", "does": "Holds the hall" });
        assert_eq!(said(&answered(approve, no.clone(), "the app", "")), [("Declined".to_owned(), false)]);
        for part in [answered(unsure(), yes, "payment_provider", ""), answered(spend("denied", "cancel_unconfirmed", None), no.clone(), "the app", ""), answered(spend("requires_action", "terms_changed", Some("create_new_spend_request")), no, "the app", "")] {
            assert_eq!(said(&part).len(), 1, "{part:?}");
        }
    }

    /// What `git_forge` settles an ask with, itself: its words are its own
    /// only when they came through its action.
    #[test]
    fn a_pull_requests_settlement_is_not_a_persons_words() {
        use crate::integrations::git_forge::{settlement, ActionAsk, ForgeKind, MergeMethod, PrAction};
        let done = |action: PrAction, comment: Option<&str>, sha: Option<&str>, kind: Option<&str>| {
            let ask = ActionAsk { action, comment: comment.map(str::to_owned), method: MergeMethod::Squash, head_sha: None };
            settlement(&ask, ForgeKind::Github, sha, kind)
        };
        let sha = Some("fedcba9876543210");
        let cases = [
            (done(PrAction::Approve, None, None, None), "已在 GitHub 审查并批准，未合并", "已在 GitHub 審查並核准，未合併"),
            (done(PrAction::Approve, Some("Ship it"), None, None), "已在 GitHub 审查并批准，未合并。审查评论：Ship it", "已在 GitHub 審查並核准，未合併。審查留言：Ship it"),
            (done(PrAction::Merge, None, sha, Some("pr_approve")), "已在 GitHub 合并（fedcba9，压缩并合并）", "已在 GitHub 合併（fedcba9，壓縮並合併）"),
            (done(PrAction::Merge, None, None, Some("pr_approve")), "已在 GitHub 合并（压缩并合并）", "已在 GitHub 合併（壓縮並合併）"),
            (done(PrAction::RequestChanges, Some("Fix the tests"), None, None), "已要求更改：Fix the tests", "已要求變更：Fix the tests"),
        ];
        for ((value, through, note), cn, tw) in cases {
            let forges = answered(preflight(), value.clone(), through, &note);
            let [answer] = &answers_of(std::slice::from_ref(&forges))[..] else { panic!("one answer") };
            assert!(!answer.own, "{answer:?}");
            for shown in [cn, tw] {
                assert!(finds(&forges, shown), "{shown}: {}", found(&forges));
                assert!(finds(&forges, &shown.replace("在 GitHub ", "在github")), "typed with no spaces: {shown}");
            }
            // The same words through the app are the member's.
            let members = answered(preflight(), value, "web", "");
            assert!(answers_of(std::slice::from_ref(&members))[0].own);
            assert!(!finds(&members, cn) && !finds(&members, tw), "{}", found(&members));
        }
        // A merge that is a plain yes says how in its note.
        let (value, through, note) = done(PrAction::Merge, None, sha, None);
        let merged = answered(preflight(), value, through, &note);
        for query in ["已批准", "已核准", "已合并", "已合併", "merged squash", "approved"] {
            assert!(finds(&merged, query), "{query}: {}", found(&merged));
        }
        // A person's words through the action, were there any, stay theirs.
        assert!(answers_of(&[answered(preflight(), json!({ "kind": "text", "text": "Yes" }), "pr_merge", "")])[0].own);
    }

    #[test]
    fn a_verdict_is_found_by_its_chinese_and_a_persons_same_word_is_not() {
        let approve = json!({ "kind": "approve", "action": "Book it", "does": "Holds the hall" });
        let text = json!({ "kind": "text", "question": "When?" });
        let files = |n: usize| json!({ "kind": "files", "files": (0..n).map(|i| format!("att_01JD000000000000000000000{i}")).collect::<Vec<_>>() });
        let file = json!({ "kind": "file", "question": "Which?" });
        for (part, said, cn, tw) in [
            (answered(approve.clone(), json!({ "kind": "yes" }), "web", ""), "approved", "已批准", "已核准"),
            (answered(approve.clone(), json!({ "kind": "no" }), "web", ""), "declined", "已拒绝", "已拒絕"),
            (answered(approve.clone(), json!({ "kind": "always" }), "web", ""), "always allowed", "始终允许", "一律允許"),
            (answered(json!({ "kind": "sign_off", "what": "The poster" }), json!({ "kind": "yes" }), "web", ""), "signed off", "已验收", "已驗收"),
            (answered(json!({ "kind": "model", "question": "Which?" }), json!({ "kind": "model", "model": null }), "web", ""), "default model", "默认模型", "預設模型"),
            (answered(file.clone(), files(1), "web", ""), "1 file", "1 个文件", "1 個檔案"),
            (answered(file, files(3), "web", ""), "3 files", "3 个文件", "3 個檔案"),
        ] {
            assert!(finds(&part, said), "{said}, as before: {}", found(&part));
            for shown in [cn, tw] {
                assert!(finds(&part, shown) && finds(&part, &shown.replace(' ', "")), "{shown}: {}", found(&part));
            }
        }
        let members = answered(text, json!({ "kind": "text", "text": "Approved" }), "web", "Declined");
        assert!(finds(&members, "approved") && finds(&members, "declined"));
        for never in ["已批准", "已核准", "已拒绝", "已拒絕"] {
            assert!(!finds(&members, never), "{never}: {}", found(&members));
        }
        // A secret's row is found by what it reads, never by what was given with it.
        let secret = answered(json!({ "kind": "secret", "name": "KEY", "what": "A key", "service": "" }), json!({ "kind": "given" }), "web", "hush-note");
        assert!(finds(&secret, "已保存机密") && finds(&secret, "已儲存機密"));
        assert!(!finds(&secret, "hush-note") && !finds(&secret, "secret saved"), "{}", found(&secret));
    }

    #[test]
    fn a_hushed_parts_verdict_is_found_only_once_its_ask_is_answered() {
        let secret = json!({ "kind": "secret", "name": "KEY", "what": "A key", "service": "" });
        let private = json!({ "kind": "private", "what": "A key" });
        for (spec, value, cn, tw) in [
            (&secret, "given", "已保存机密", "已儲存機密"),
            (&secret, "no", "已拒绝", "已拒絕"),
            (&private, "given", "已提供", "已提供"),
            (&private, "no", "已拒绝", "已拒絕"),
        ] {
            let part = answered(spec.clone(), json!({ "kind": value }), "web", "hush-note");
            let (open, done) = (found_in(&part, false), found_in(&part, true));
            for shown in [cn, tw] {
                assert!(done.contains(shown) && !open.contains(shown), "{shown}: {open:?}, {done:?}");
            }
            for words in [open, done] {
                assert!(words.contains("a key") && !words.contains("hush-note"), "{words:?}");
            }
        }
        // Any other part's is found as it was.
        let approve = answered(json!({ "kind": "approve", "action": "Book it", "does": "Holds the hall" }), json!({ "kind": "yes" }), "web", "");
        assert_eq!(found_in(&approve, false), found_in(&approve, true));
    }

    #[test]
    fn a_name_of_the_hubs_own_is_found_in_chinese_and_a_roles_alike_is_not() {
        let words = |who: Who| {
            let mut words = Vec::new();
            who.searched(&mut words);
            words
        };
        assert_eq!(words(Who::hubs("Assistant")), ["Assistant", "助手", "助理"]);
        assert_eq!(words(Who::named("Assistant".into())), ["Assistant"]);
        assert_eq!(words(Who::hubs("Hive")), ["Hive"]);
    }

    #[test]
    fn answers_are_as_short_in_all_as_the_line_they_make() {
        let made = |texts: &[&str]| texts.iter().map(|t| InboxHistoryAnswer { text: (*t).to_owned(), own: true }).collect::<Vec<_>>();
        let line = |answers: &[InboxHistoryAnswer]| answers.iter().map(|a| a.text.as_str()).collect::<Vec<_>>().join("; ");
        let (half, long) = ("é".repeat(119), "é".repeat(400));
        for texts in [&["Approved", "Friday"][..], &[&half, &half], &[&half, &half, "Yes"], &[&long], &["No", &long, "Yes"], &[&half, &long]] {
            let whole = made(texts);
            let kept = short_answers(whole.clone());
            assert_eq!(line(&kept), short(&line(&whole)), "{texts:?}");
            assert!(line(&kept).chars().count() <= INBOX_HISTORY_PREVIEW_MOST);
        }
        let many = short_answers(made(&["Yes"; 1_000]));
        assert!(many.len() < 60 && many.iter().map(|a| a.text.chars().count()).sum::<usize>() <= INBOX_HISTORY_PREVIEW_MOST);
        // No room left for even a letter: still said to go on.
        let full = short_answers(made(&[&"é".repeat(238), "Yes"]));
        assert_eq!(full.last().map(|a| a.text.as_str()), Some("…"));
        assert!(short_answers(Vec::new()).is_empty());
    }

    #[test]
    fn a_long_preview_is_cut_on_a_character() {
        let long = "é".repeat(400);
        let cut = short(&long);
        assert_eq!(cut.chars().count(), INBOX_HISTORY_PREVIEW_MOST);
        assert!(cut.ends_with('…'));
    }

    #[test]
    fn every_term_must_be_held_case_aside() {
        let terms = terms_of(Some("  Launch   VENUE "));
        assert_eq!(terms, ["launch", "venue"]);
        assert!(holds("the launch needs a venue", &terms));
        assert!(!holds("the launch needs a date", &terms));
        assert!(holds("anything", &terms_of(None)));
    }

    #[test]
    fn statuses_filter_as_the_page_offers_them() {
        use InboxHistoryEntryStatus as E;
        assert!(status_holds(InboxHistoryStatus::Open, E::Active) && status_holds(InboxHistoryStatus::Open, E::Open));
        assert!(!status_holds(InboxHistoryStatus::Open, E::Answered));
        assert!(status_holds(InboxHistoryStatus::Dismissed, E::Dismissed) && !status_holds(InboxHistoryStatus::Dismissed, E::Withdrawn));
        assert!([E::Open, E::Answered, E::Withdrawn, E::Active, E::Dismissed].into_iter().all(|s| status_holds(InboxHistoryStatus::All, s)));
    }
}
