//! What the feed to clients is given.
//!
//! The feed (`pill-sync`) keeps every client's copy current: the rows a
//! client holds, the last pieces of the threads it has on screen, the
//! answers to its commands. It opens neither the record nor the
//! transcripts. It names what it needs as four traits, and this module
//! answers each from what the hub holds:
//!
//! - rows, from the record: each call is one read of one state of it;
//! - a thread's pieces, from the transcripts: by range from the disk, and
//!   as they arrive, before they are written;
//! - who a device is, from the hub's own keys;
//! - a member's command, through the one way in ([`crate::way_in`]), so a
//!   message a client sends reaches its thread's node like any other.
//!
//! The feed itself is not built here. [`Clients::start`] starts it over
//! these four and hands it each connection a client makes.

use base64::Engine as _;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use futures_util::FutureExt;
use pill_proto::wire::{ActionDetail, EntryFrame};
use pill_proto::{AnyRow, Applied, Change, Device, DeviceId, Envelope, Member, Millis, ProjectId, Rejected, Revision, SyncCollection, ThreadId};
use pill_record::RecordStore;
use pill_sync::needs::{Commands, Devices, Fut, Listening, Needs, Pieces, Rows, Since, Who, Whole};
use pill_sync::{DirectLine, Feed, WeakFeed};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::{AbortHandle, JoinHandle};

use crate::keys::Keys;
use crate::record::Record;
use crate::transcripts::Transcripts;
use crate::way_in::WayIn;

/// Why a member who is not the owner is refused an update of a harness, or
/// calling one off ([`Wanted::HarnessUpdates`](pill_proto::client::Wanted::HarnessUpdates)).
pub const HARNESS_UPDATES_OWNER_ONLY: &str = "only the workspace's owner updates a harness on a machine or calls an update off";

/// How long reading one collection whole may take before the hub says so.
const FEED_LOAD_SLOW_MS: u128 = 2_000;

/// The largest revision gap an incremental delta (a client's catch-up, a
/// board's touched channels) may span and still be read on the record's
/// short-read readers ([`Record::read_fast`]). A wider gap (a client back
/// after a long time away, or every client at once after the hub restarts)
/// or a read from revision zero is an unbounded scan: it goes to the shared
/// readers, so it never saturates the few short-read ones.
pub const FAST_SINCE_MAX_REV_GAP: u64 = 2048;

/// Whether a delta from `rev` to the record's revision `now` is short
/// enough for the short-read readers ([`FAST_SINCE_MAX_REV_GAP`]): never
/// from revision zero.
pub fn since_is_short(now: Revision, rev: Revision) -> bool {
    rev > Revision::ZERO && now.0.saturating_sub(rev.0) <= FAST_SINCE_MAX_REV_GAP
}

/// Reads the record on the short-read readers when `short`, else on the
/// shared ones.
async fn read_delta<T: Send + 'static>(
    record: &Record,
    short: bool,
    read: impl FnOnce(&pill_record::SqliteStore) -> Result<T, pill_record::StoreError> + Send + 'static,
) -> Result<T, crate::record::RecordError> {
    if short {
        record.read_fast(read).await
    } else {
        record.read(read).await
    }
}

/// The rows clients hold, from the record.
pub struct RecordRows {
    record: Record,
    files: Arc<crate::files::Files>,
    transcripts: Transcripts,
    /// The content of pages, which the record does not keep.
    pages: crate::pages::Pages,
    /// Pictures for icons.
    pictures: crate::pictures::Pictures,
    /// What nodes found of their machines.
    setup: Arc<crate::setup::Setup>,
    /// The lines since a member looked, kept until something changes.
    since: crate::since::SinceSeen,
    /// Sandbox providers and moving, for the reads that need the hub.
    places: Arc<crate::places::Places>,
    transcripts_for_reads: Transcripts,
    /// The usage store: the dashboard and its settings.
    usage: Arc<crate::usage::Requests>,
    /// The way in, for the reads only the hub answers.
    way: Arc<WayIn>,
}

/// Why a member who is not the workspace's owner is refused a terminal: a
/// shell on a machine is the owner's alone.
pub const TERMINAL_OWNER_ONLY: &str = "Only the workspace's owner opens a terminal on a machine";

/// Why another member is refused a harness's own sign-in on a machine.
pub const HARNESS_SIGN_IN_OWNER_ONLY: &str = "only the workspace's owner signs a harness in on a machine";

/// Why another member is refused a metered integration session's live view.
pub const SESSION_FRAMES_OWNER_ONLY: &str = "only the workspace's owner watches an integration's live session";

impl RecordRows {
    /// A row as a client is to see it: with what the hub holds of it live
    /// laid over it, a thread's last line, whether a device is connected and
    /// where the desktop app's update stands.
    fn current(&self, row: AnyRow) -> AnyRow {
        crate::desktop_control::laid_over(&self.places, self.way.lines.current(self.transcripts.current(row)))
    }

    /// Refused where the hub does not offer read aloud of its own.
    fn offers_tts(&self) -> Result<(), String> {
        if self.way.offers_feature(pill_proto::tts::HUB_TTS_FEATURE) {
            Ok(())
        } else {
            Err(crate::tools::TTS_NOT_OFFERED.into())
        }
    }

    /// Refused with `why` unless `member` is the workspace's owner, not
    /// revoked.
    async fn owner_only(&self, member: &pill_proto::MemberId, why: &str) -> Result<(), String> {
        if crate::registry::is_other_member(&self.record, &pill_proto::Actor::Member { member: member.clone() }).await? {
            return Err(why.into());
        }
        Ok(())
    }
}

impl Rows for RecordRows {
    fn whole(&self, collections: Vec<SyncCollection>) -> Fut<'_, Result<Whole, String>> {
        Box::pin(async move {
            // One read, so every collection is of the one revision: each
            // read whole, with one query a kind (`rows_in`), never the
            // removed rows nor a read for each row. Each collection read is
            // a beat the watchdog hears, so a hub starting on a large
            // record is seen to move; a slow one is said.
            let read = self.record.read(move |store| {
                let rev = store.revision();
                let mut rows = Vec::new();
                for collection in collections {
                    let began = std::time::Instant::now();
                    let (_, found) = store.rows_in(collection)?;
                    rows.extend(found);
                    let ms = began.elapsed().as_millis();
                    if ms > FEED_LOAD_SLOW_MS {
                        eprintln!("pill-hub: feed load collection {collection:?} took {ms}ms (>{FEED_LOAD_SLOW_MS}ms)");
                    }
                    crate::phase::beat();
                }
                Ok((rev, rows))
            });
            let (rev, rows) = read.await.map_err(|err| err.to_string())?;
            Ok(Whole { rev, rows: rows.into_iter().map(|row| self.current(row)).collect() })
        })
    }

    fn since(&self, collections: Vec<SyncCollection>, rev: Revision) -> Fut<'_, Result<Since, String>> {
        Box::pin(async move {
            // An indexed `rev > ?` delta per table. A short one (a few
            // revisions behind) reads on the short-read readers, so a
            // client's catch-up never queues behind the long reads (whole
            // snapshots, searches) that hold the shared ones; a wide one, or
            // one from revision zero, is a long read itself and goes to the
            // shared readers ([`FAST_SINCE_MAX_REV_GAP`]).
            let short = since_is_short(self.record.revision(), rev);
            let read = read_delta(&self.record, short, move |store| {
                let mut changes = Vec::new();
                for collection in collections {
                    changes.extend(store.changes_since(collection, rev)?);
                }
                Ok((store.revision(), changes))
            });
            let (now, changes) = read.await.map_err(|err| err.to_string())?;
            let changes = changes
                .into_iter()
                .map(|change| match change {
                    Change::Put { row } => Change::Put { row: self.current(row) },
                    gone => gone,
                })
                .collect();
            // The record keeps the mark of every row that left a
            // collection, so it can always tell.
            Ok(Since::Changes { rev: now, changes })
        })
    }

    fn follow(&self) -> watch::Receiver<Revision> {
        self.record.follow()
    }

    fn rev_gaps(&self) -> Fut<'_, Result<Vec<pill_sync::needs::RevGap>, String>> {
        Box::pin(async move {
            let gaps = self.record.rollback_rev_gaps().await.map_err(|err| err.to_string())?;
            Ok(gaps.into_iter().map(|(restored, floor)| pill_sync::needs::RevGap { restored, floor }).collect())
        })
    }

    fn closed_items(&self, project: ProjectId, since: Revision) -> Fut<'_, Result<Whole, String>> {
        Box::pin(async move {
            let read = self.record.read(move |store| Ok((store.revision(), store.closed_items(&project, since)?)));
            let (rev, items) = read.await.map_err(|err| err.to_string())?;
            Ok(Whole { rev, rows: items.into_iter().map(AnyRow::Item).collect() })
        })
    }

    fn board_changed(&self, project: ProjectId, since: Revision, most: usize) -> Fut<'_, Result<pill_sync::BoardChangedRead, String>> {
        Box::pin(async move {
            self.record
                .read(move |store| {
                    let (msgs, more) = store.board_changed(&project, since, most)?;
                    Ok(pill_sync::BoardChangedRead { rev: store.revision(), msgs, more, head: store.board_head(&project)? })
                })
                .await
                .map_err(|err| err.to_string())
        })
    }

    fn board_after(&self, project: ProjectId, after: u64, most: usize) -> Fut<'_, Result<pill_sync::BoardChangedRead, String>> {
        Box::pin(async move {
            self.record
                .read(move |store| {
                    let query = pill_record::BoardQuery {
                        project: project.clone(),
                        scope: pill_proto::BoardScope::All,
                        thread: None,
                        matcher: pill_record::Matcher::everything(),
                        after: Some(after),
                        before: None,
                        limit: most.min(pill_proto::BOARD_READ_MOST as usize) as u32,
                    };
                    let view = store.board_read(&query)?;
                    Ok(pill_sync::BoardChangedRead { rev: store.revision(), more: view.more, head: view.head, msgs: view.posts })
                })
                .await
                .map_err(|err| err.to_string())
        })
    }

    fn board_touched(&self, projects: Vec<ProjectId>, since: Revision) -> Fut<'_, Result<Vec<(ProjectId, pill_proto::BoardChannelId)>, String>> {
        Box::pin(async move {
            let short = since_is_short(self.record.revision(), since);
            read_delta(&self.record, short, move |store| store.board_touched(&projects, since)).await.map_err(|err| err.to_string())
        })
    }

    fn board_schedules_touched(&self, projects: Vec<ProjectId>, since: Revision) -> Fut<'_, Result<Vec<ProjectId>, String>> {
        Box::pin(async move {
            let short = since_is_short(self.record.revision(), since);
            read_delta(&self.record, short, move |store| store.board_schedules_touched(&projects, since)).await.map_err(|err| err.to_string())
        })
    }

    fn deliverables_touched(&self, since: Revision) -> Fut<'_, Result<Vec<pill_proto::deliverable::DeliverablesTouched>, String>> {
        Box::pin(async move {
            let short = since_is_short(self.record.revision(), since);
            read_delta(&self.record, short, move |store| store.deliverables_touched(since)).await.map_err(|err| err.to_string())
        })
    }

    fn files(&self, member: pill_proto::MemberId, wanted: pill_proto::client::Wanted) -> Fut<'_, Result<pill_sync::Read, String>> {
        Box::pin(async move { self.files.read_as(&self.record, &member, wanted).await })
    }

    fn ask(&self, member: pill_proto::MemberId, req: u64, wanted: pill_proto::client::Wanted) -> Fut<'_, Result<pill_proto::client::FeedFrame, String>> {
        use pill_proto::client::{ChangesGot, ChannelSentGot, FeedFrame, FoundGot, SentOnChannel, SinceSeenGot, Wanted};
        Box::pin(async move {
            match wanted {
                // What is on a machine (its harnesses, the accounts its
                // tools are signed in as, its repositories): the owner's.
                Wanted::Found { node, folders, fresh } => {
                    self.owner_only(&member, crate::registry::MACHINES_OWNER_ONLY).await?;
                    let fresh = fresh || folders.is_some();
                    let found = match (fresh, self.setup.last(&node)) {
                        (false, Some(found)) => found,
                        _ => {
                            let folders = match folders {
                                Some(folders) => folders,
                                None => self
                                    .record
                                    .read({
                                        // Those on this machine, or on any: never one bound to another.
                                        let on = node.clone();
                                        move |store| Ok(store.all::<pill_proto::Project>()?.into_iter().flat_map(|p| p.settings.sent.folders).filter(|f| f.read_on(&on)).map(|f| f.path).collect::<Vec<String>>())
                                    })
                                    .await
                                    .map_err(|err| err.to_string())?,
                            };
                            self.files.look(&self.setup, &node, folders).await?
                        }
                    };
                    Ok(FeedFrame::Found(FoundGot { req, found: self.setup.answer_known(&self.record, &node, found).await }))
                }
                Wanted::Changes { thread, scope, base, turn_seq } => {
                    let on_none = || format!("thread {thread} is on no machine yet");
                    let node = self.transcripts.view(&thread).and_then(|view| view.runner()).ok_or_else(on_none)?;
                    // An Agent-Managed server that does not take the thread's
                    // work is asked nothing and never named, as for the
                    // `thread.changes` tool.
                    if crate::runner::server_refuses(&self.record, &thread, &node).await {
                        return Err(on_none());
                    }
                    let changes = self.files.changes_at(&node, thread.clone(), scope, base, turn_seq).await?;
                    // A folder in no git checkout has no changes to show:
                    // said, not shown as an empty diff.
                    if let Some(folder) = &changes.not_git {
                        return Err(format!("{folder} is not a git checkout"));
                    }
                    // Failing checks and review comments come from the pull
                    // requests tied to the thread, or to an item it holds.
                    let of = thread.clone();
                    let links = self
                        .record
                        .read(move |store| crate::reads::pr_links_tied_to(store, &of))
                        .await
                        .map_err(|err| err.to_string())?;
                    let notes = crate::git::notes(&links, &changes.files);
                    Ok(FeedFrame::Changes(ChangesGot {
                        req,
                        thread,
                        branch: changes.branch,
                        files: changes.files,
                        additions: changes.additions,
                        deletions: changes.deletions,
                        truncated: changes.truncated,
                        notes,
                    }))
                }
                Wanted::SinceSeen { project } => {
                    let (since, lines) = self.since.lines(&self.record, &member, &project).await?;
                    Ok(FeedFrame::SinceSeen(SinceSeenGot { req, project, lines, since }))
                }
                Wanted::ChannelSent { thread } => {
                    // The conversation's sends and its sub-threads' (a helper may write the member on its
                    // parent's line), as one: the chat draws the conversation, never its helpers as threads.
                    let root = thread.clone();
                    let read = self.record.read(move |store| {
                        // Its sub-threads are found through the record's index on the starter, one lookup a
                        // thread found (`threads_started_by`), never by reading every thread on each ask.
                        let owners_thread = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.and_then(|w| w.assistant_thread);
                        Ok((store.revision(), crate::assistant::conversation_sends(store, &root, owners_thread.as_ref(), |_| true)?))
                    });
                    let (rev, events) = read.await.map_err(|err| err.to_string())?;
                    let sent = events
                        .into_iter()
                        .filter_map(|event| {
                            let detail = &event.detail;
                            Some(SentOnChannel {
                                seq: event.seq,
                                at: event.at,
                                channel: detail["channel"].as_str()?.to_owned(),
                                contact: detail["contact"].as_str().and_then(|id| pill_proto::ContactId::parse(id).ok()),
                                member: sent_to_member(detail),
                                messages: serde_json::from_value(detail["messages"].clone()).ok()?,
                                attachments: serde_json::from_value(detail["attachments"].clone()).unwrap_or_default(),
                            })
                        })
                        .collect();
                    Ok(FeedFrame::ChannelSent(ChannelSentGot { req, thread, rev, sent }))
                }
                // A project's message board, read on demand: no client
                // holds it, and the member reads any project's.
                Wanted::BoardChannels { project } => {
                    let read = self.record.read(move |store| Ok((store.revision(), store.board_channels(&project, None, false)?)));
                    let (rev, (channels, _)) = read.await.map_err(|err| err.to_string())?;
                    Ok(FeedFrame::Got(pill_proto::client::Got { req, rev, rows: channels.into_iter().map(|view| AnyRow::BoardChannel(view.channel)).collect() }))
                }
                // One of the board's reads, as the member: the same answer a
                // thread's tool or the socket gives.
                Wanted::BoardRead { name, args } => {
                    let rev = self.record.revision();
                    let with = crate::registry::ReadWith { now: self.record.now(), transcripts: None, past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
                    let actor = pill_proto::Actor::Member { member: member.clone() };
                    if !name.starts_with("board.") {
                        return Err(format!("`{name}` is not one of the board's reads"));
                    }
                    let result = crate::board::read(&self.record, &with, &actor, &name, args).await?;
                    let rev = result.get("rev").and_then(|r| serde_json::from_value(r.clone()).ok()).unwrap_or(rev);
                    Ok(FeedFrame::BoardGot(pill_proto::client::BoardGot { req, rev, name, result }))
                }
                // What may be added: public fields only, never a client secret.
                Wanted::Providers => {
                    let providers = crate::providers::registry().views();
                    Ok(FeedFrame::Providers(pill_proto::client::ProvidersGot { req, providers }))
                }
                // One of the reads, as the member: what a tool of the same
                // name gives.
                Wanted::Read { name, args } => {
                    let with = crate::registry::ReadWith { now: crate::now_ms(), transcripts: Some(&self.transcripts_for_reads), past: self.way.past.get(), places: Some(&self.places), way: Some(&self.way), stores: self.way.stores.get(), decider: self.way.decider.get(), outbox: Some(&self.way.outbox), shown: pill_proto::Shown::Unsaid };
                    let actor = pill_proto::Actor::Member { member };
                    let answer = crate::board::read(&self.record, &with, &actor, &name, args).await?;
                    Ok(FeedFrame::ReadGot(pill_proto::client::ReadGot { req, answer }))
                }
                // The usage dashboard, read off the async threads; the
                // ask's `live` was taken by the feed for this line.
                Wanted::UsageDashboard { range, tz, group_by, filter, live: _ } => {
                    // By thread or outcome, through the record's links as they
                    // stand: the member sees every thread.
                    let scope = crate::reads::resolve_usage_event_scope(&self.record, None, &filter, group_by).await?;
                    let usage = self.usage.clone();
                    let ask = crate::usage::read::Ask { range, tz, group_by, filter: *filter, now: self.record.now(), scope };
                    let view = tokio::task::spawn_blocking(move || usage.dashboard(&ask)).await.map_err(|err| err.to_string())??;
                    Ok(FeedFrame::UsageDashboard(pill_proto::usage::UsageDashboardGot { req, view: (*view).clone() }))
                }
                Wanted::UsageSettings { change } => {
                    // Any member reads them; only the owner changes them.
                    if change.is_some() {
                        let id = member.clone();
                        let row = self.record.read(move |store| store.find::<pill_proto::Member>(id.as_str())).await.map_err(|err| err.to_string())?;
                        if !row.is_some_and(|row| row.role == pill_proto::MemberRole::Owner && !row.revoked) {
                            return Err(crate::usage::OWNER_ONLY.into());
                        }
                    }
                    let usage = self.usage.clone();
                    let settings = tokio::task::spawn_blocking(move || usage.settings(change.as_ref())).await.map_err(|err| err.to_string())??;
                    Ok(FeedFrame::UsageSettings(pill_proto::usage::UsageSettingsGot { req, settings }))
                }
                // Speech written down on the hub, for every client alike.
                Wanted::DictationTranscribe { project, thread, audio_base64, mime_type, filename, skip_cleanup } => {
                    let ctx = crate::dictation::DictationContext::at(project, thread);
                    let most = pill_proto::dictation::DICTATION_AUDIO_MOST;
                    let result = if audio_base64.len() > most / 3 * 4 + 8 {
                        pill_proto::dictation::DictationResult::failed(format!("a recording is at most {} MB", most >> 20))
                    } else {
                        // Decoded on the blocking pool: up to the recording's
                        // most in base64 stays off the async workers.
                        let decoding = std::time::Instant::now();
                        let base64_bytes = audio_base64.len();
                        let decoded = tokio::task::spawn_blocking(move || crate::pictures::base64_decode(audio_base64.trim())).await;
                        let decode_ms = u64::try_from(decoding.elapsed().as_millis()).unwrap_or(u64::MAX);
                        // A decode that failed is said here; one that worked, on its
                        // dictation's latency line. How long it took, never what it held.
                        let failed = || eprintln!("pill-hub: dictation: latency req={req} base64_bytes={base64_bytes} base64_decode_ms={decode_ms} outcome=failed");
                        match decoded {
                            Ok(Ok(audio)) => self.places.dictation.transcribe_in_with_decode_ms(&audio, &mime_type, filename.as_deref(), skip_cleanup.unwrap_or(false), &ctx, Some(decode_ms)).await,
                            Ok(Err(_)) => {
                                failed();
                                pill_proto::dictation::DictationResult::failed("the audio is not base64")
                            }
                            Err(err) if err.is_cancelled() => {
                                failed();
                                pill_proto::dictation::DictationResult::failed("the hub is stopping")
                            }
                            Err(err) => {
                                failed();
                                // The task's panic, never the audio.
                                eprintln!("pill-hub: dictation: req={req} decoding the audio panicked: {err}");
                                pill_proto::dictation::DictationResult::failed("could not decode the audio")
                            }
                        }
                    };
                    Ok(FeedFrame::DictationResult(pill_proto::client::DictationResultGot { req, result }))
                }
                // The member began to dictate: what the recording will need is
                // readied meanwhile, off this line. Answered at once, whatever
                // comes of it: a warm is never what a client waits on.
                Wanted::DictationWarm { project, thread } => {
                    let ctx = crate::dictation::DictationContext::at(project, thread);
                    let dictation = self.places.dictation.clone();
                    tokio::spawn(async move {
                        let started = std::time::Instant::now();
                        // Bounded within: at most a few at once, one every
                        // half second, each given up on after a while.
                        let warmed = dictation.warm(&ctx).await;
                        let warm_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                        // How it went and how long it took, never what for.
                        match warmed {
                            Ok(warmed) => eprintln!("pill-hub: dictation: warm req={req} outcome={} warm_ms={warm_ms}", warmed.outcome()),
                            Err(why) => eprintln!("pill-hub: dictation: warm req={req} outcome=failed warm_ms={warm_ms} why={}", why.lines().next().unwrap_or_default()),
                        }
                    });
                    Ok(FeedFrame::Got(pill_proto::client::Got { req, rev: self.record.revision(), rows: Vec::new() }))
                }
                Wanted::DictationStatus => {
                    let status = self.places.dictation.status().await?;
                    Ok(FeedFrame::DictationStatus(pill_proto::client::DictationStatusGot { req, status }))
                }
                // How read aloud stands, where the hub offers its own.
                Wanted::TtsStatus => {
                    self.offers_tts()?;
                    Ok(FeedFrame::TtsStatus(pill_proto::client::TtsStatusGot { req, status: self.places.tts.status().await? }))
                }
                // A harness's own account on the owner's machines: the
                // owner's alone, how it stands too (it names the account),
                // passed through and kept nowhere.
                Wanted::HarnessSignIn { node, harness, action } => {
                    self.owner_only(&member, HARNESS_SIGN_IN_OWNER_ONLY).await?;
                    // Refused on a machine while the hub holds the account.
                    let id = pill_proto::api::harness_id(&harness);
                    let hub_holds = match self.record.read(|store| store.all::<pill_proto::Account>()).await {
                        Ok(accounts) => crate::files::hub_holds_sign_in(&id, &accounts),
                        Err(err) => return Err(format!("the record could not be read: {err}")),
                    };
                    let (harness, nodes) = self.files.harness_sign_in(&harness, node.as_ref(), action, hub_holds, None).await?;
                    self.way.lines.machines_sign_in_said(&harness, &nodes, self.way.clock.now());
                    Ok(FeedFrame::HarnessSignIn(pill_proto::client::HarnessSignInGot { req, harness, nodes }))
                }
                // How a harness's CLI stands and a check for its newest
                // release: any member's. An update, or calling one off,
                // installs software on a machine: the owner's alone.
                Wanted::HarnessUpdates { node, harness, action } => {
                    if matches!(action, pill_proto::wire::HarnessUpdatesAction::Apply | pill_proto::wire::HarnessUpdatesAction::Cancel) {
                        let id = member.clone();
                        let row = self.record.read(move |store| store.find::<pill_proto::Member>(id.as_str())).await.map_err(|err| err.to_string())?;
                        if !row.is_some_and(|row| row.role == pill_proto::MemberRole::Owner && !row.revoked) {
                            return Err(HARNESS_UPDATES_OWNER_ONLY.into());
                        }
                    }
                    let (harness, nodes) = self.files.harness_updates(&harness, node.as_ref(), action, None).await?;
                    Ok(FeedFrame::HarnessUpdates(pill_proto::client::HarnessUpdatesGot { req, harness, nodes }))
                }
                // The member's own sign-ins for a View: theirs alone (a
                // client's line is always a member's), never a value back.
                Wanted::SidebarPageAuth { page, scope, provider, action } => {
                    let got = self.way.page_auth(&member, page, scope, &provider, action).await?;
                    Ok(FeedFrame::SidebarPageAuth(pill_proto::client::SidebarPageAuthGot { req, ..got }))
                }
                // A metered integration session's last frames (NI-P4): held
                // in the hub's memory alone, of a session the record keeps.
                // A browser or a simulator signed in as the owner, whose live
                // view drives it: the owner's alone, as its live frames are
                // sent to no other member (`pill_sync`'s `integration_pip`).
                Wanted::IntegrationSessionFrames { session_id, limit, refresh_live_url } => {
                    self.owner_only(&member, SESSION_FRAMES_OWNER_ONLY).await?;
                    let sessions = self.way.sessions().ok_or("the hub is still starting: retry")?;
                    let read = |id: pill_proto::IntegrationSessionId| self.record.read(move |store| store.find::<pill_proto::IntegrationSessionRow>(id.as_str()));
                    let mut kept = read(session_id.clone()).await.map_err(|err| err.to_string())?;
                    if kept.is_none() {
                        return Err("there is no such session".into());
                    }
                    // The live view the screen holds stopped answering (a Run
                    // Cloud viewer's token ran out): asked for again first,
                    // paced and one ask at a time by the sessions themselves;
                    // the row read again, as the provider may say it ended.
                    let run_cloud = |row: &pill_proto::IntegrationSessionRow| matches!(row.kind, pill_proto::IntegrationSessionKind::RunCloudIos | pill_proto::IntegrationSessionKind::RunCloudAndroid);
                    let refresh = refresh_live_url && kept.as_ref().is_some_and(|row| row.state == pill_proto::IntegrationSessionState::Active && run_cloud(row));
                    if refresh && sessions.refresh_live_view_url(&session_id).await == crate::integrations::sessions::LiveViewRefresh::Ended {
                        kept = read(session_id.clone()).await.map_err(|err| err.to_string())?;
                    }
                    let frames = sessions.frames(&session_id, limit);
                    // A session's whole live view (a cloud browser's, a Run
                    // Cloud simulator's), while it runs alone: from the hub's
                    // memory, never the record.
                    let live = kept.filter(|row| row.state == pill_proto::IntegrationSessionState::Active).and_then(|_| sessions.live_view_url(&session_id));
                    let (live_url_seq, live_url) = live.map_or((None, None), |(seq, url)| (Some(seq), Some(url)));
                    Ok(FeedFrame::IntegrationSessionFrames(pill_proto::IntegrationSessionFramesGot { req, session_id, frames, live_url, live_url_seq }))
                }
                _ => Err("this hub does not answer that".into()),
            }
        })
    }

    /// A recording streamed in pieces is kept by the line it began on:
    /// another line, even one of the same member, never reaches it.
    fn ask_on(&self, line: u64, member: pill_proto::MemberId, req: u64, wanted: pill_proto::client::Wanted) -> Fut<'_, Result<pill_proto::client::FeedFrame, String>> {
        use pill_proto::client::{FeedFrame, Got, Wanted};
        let got = move |rev| Ok(FeedFrame::Got(Got { req, rev, rows: Vec::new() }));
        match wanted {
            Wanted::DictationBegin { id, rate, project, thread, skip_cleanup, mime_type, filename } => Box::pin(async move {
                let ctx = crate::dictation::DictationContext::at(project, thread);
                let (skip_cleanup, now) = (skip_cleanup.unwrap_or(false), std::time::Instant::now());
                let streams = self.places.dictation.streams();
                match mime_type {
                    None => streams.begin(line, &id, rate, ctx, skip_cleanup, now)?,
                    Some(mime) => streams.begin_recorded(line, &id, &mime, filename.as_deref(), ctx, skip_cleanup, now)?,
                }
                got(self.record.revision())
            }),
            Wanted::DictationChunk { id, seq, pcm_b64 } => Box::pin(async move {
                // Off the async workers: a long recording goes on on disk.
                let dictation = self.places.dictation.clone();
                tokio::task::spawn_blocking(move || dictation.streams().chunk_b64(line, &id, seq, &pcm_b64, std::time::Instant::now())).await.map_err(|_| "the hub is stopping".to_owned())??;
                got(self.record.revision())
            }),
            Wanted::DictationEnd { id } => Box::pin(async move {
                let result = self.places.dictation.end_streamed(line, &id).await?;
                Ok(FeedFrame::DictationResult(pill_proto::client::DictationResultGot { req, result }))
            }),
            Wanted::DictationAbort { id } => Box::pin(async move {
                self.places.dictation.streams().abort(line, &id);
                got(self.record.revision())
            }),
            // A text read aloud, on this line alone.
            Wanted::TtsSpeak { rate, session_id, text, voice } => Box::pin(async move {
                self.offers_tts()?;
                self.places.tts.speak(crate::tts::Speak { line, req, session_id, text, voice, rate }).await
            }),
            // A standalone terminal on one of the member's machines or
            // sandboxes ([`crate::terminals`]): a shell there is the
            // owner's alone.
            Wanted::TerminalOpen { node, cwd, cols, rows, shell } => Box::pin(async move {
                self.owner_only(&member, TERMINAL_OWNER_ONLY).await?;
                // A sandbox asleep, or going to sleep with its link still
                // up, takes none; one that runs is used from now.
                if let Some(links) = self.places.sandbox_links()? {
                    links.terminal_opening(&node)?;
                }
                self.files.terminals().open(req, pill_proto::terminal::TerminalOpenReq { node, cwd, cols, rows, shell }).await
            }),
            Wanted::TerminalList { node } => Box::pin(async move {
                self.owner_only(&member, TERMINAL_OWNER_ONLY).await?;
                self.files.terminals().list(req, node).await
            }),
            Wanted::TerminalSubscribe { node, terminal_id, after_seq } => Box::pin(async move {
                if let Err(why) = self.owner_only(&member, TERMINAL_OWNER_ONLY).await {
                    self.files.terminals().arrival_refused(line, req);
                    return Err(why);
                }
                self.files.terminals().subscribe(line, req, node, terminal_id, after_seq).await
            }),
            Wanted::TerminalStatus { node, terminal_id } => Box::pin(async move {
                self.owner_only(&member, TERMINAL_OWNER_ONLY).await?;
                self.files.terminals().status(req, node, terminal_id).await
            }),
            // A machine's clipboard: asked for by the owner alone, and read
            // by its node only while its remote commands are on.
            Wanted::TerminalClipboardRead { node } => Box::pin(async move {
                self.owner_only(&member, TERMINAL_OWNER_ONLY).await?;
                self.files.terminals().clipboard(req, node).await
            }),
            Wanted::TerminalClose { node, terminal_id } => Box::pin(async move {
                self.owner_only(&member, TERMINAL_OWNER_ONLY).await?;
                self.files.terminals().close(req, node, terminal_id).await
            }),
            // Typing, a resize, an unsubscribe: from a line that subscribed
            // (as the owner) alone. Taken at once when they come
            // ([`Rows::ask_now`](pill_sync::Rows::ask_now)); here only on
            // the way any read goes.
            wanted @ (Wanted::TerminalInput { .. } | Wanted::TerminalResize { .. } | Wanted::TerminalUnsubscribe { .. } | Wanted::CuaInput { .. }) => {
                let answer = self.ask_now(line, &member, req, &wanted).unwrap_or_else(|| Err("this hub does not answer that".into()));
                Box::pin(async move { answer })
            }
            wanted => self.ask(member, req, wanted),
        }
    }

    fn ask_now(&self, line: u64, member: &pill_proto::MemberId, req: u64, wanted: &pill_proto::client::Wanted) -> Option<Result<pill_proto::client::FeedFrame, String>> {
        let _ = member;
        // Called off as it is asked, never behind the line's other reads.
        if let pill_proto::client::Wanted::TtsCancel { session_id } = wanted {
            return Some(self.offers_tts().map(|()| {
                self.places.tts.cancel(line, session_id);
                pill_proto::client::FeedFrame::Got(pill_proto::client::Got { req, rev: self.record.revision(), rows: Vec::new() })
            }));
        }
        // The owner's own hands on a desktop this line took over, which
        // weighed who they are ([`crate::nodes::cua_takeover`]).
        if let pill_proto::client::Wanted::CuaInput { thread, node, seq, event } = wanted {
            let done = match self.places.nodes.get() {
                Some(nodes) => nodes.cua_input(line, thread, node.as_ref(), *seq, event),
                None => Err("the hub is still starting: retry".into()),
            };
            return Some(done.map(|()| pill_proto::client::FeedFrame::TerminalAck(pill_proto::terminal::TerminalAck { req })));
        }
        self.files.terminals().now(line, req, wanted)
    }

    fn arrived(&self, line: u64, member: &pill_proto::MemberId, req: u64, wanted: &pill_proto::client::Wanted) {
        let _ = member;
        if let pill_proto::client::Wanted::TtsSpeak { session_id, text, rate, .. } = wanted {
            if self.offers_tts().is_ok() {
                self.places.tts.arrived(line, req, session_id, text, *rate);
            }
        }
        self.files.terminals().arrived(line, req, wanted);
    }

    fn answered(&self, line: u64, req: u64, sent: bool) {
        self.places.tts.answered(line, req, sent);
    }

    fn line_closed(&self, line: u64) {
        self.places.dictation.streams().line_closed(line);
        self.places.tts.line_closed(line);
        self.files.terminals().line_closed(line);
        if let Some(nodes) = self.places.nodes.get() {
            nodes.cua_line_closed(line);
        }
    }

    fn picture(&self, at: String) -> Fut<'_, Result<Option<pill_sync::PictureData>, String>> {
        let pictures = self.pictures.clone();
        Box::pin(async move {
            // Read and encoded on the blocking pool: up to 1 MiB of base64 stays off the async workers.
            tokio::task::spawn_blocking(move || {
                pictures.get(&at).map(|picture| pill_sync::PictureData {
                    media_type: picture.media_type.to_owned(),
                    data: crate::pictures::base64_encode(&picture.bytes),
                })
            })
            .await
            .map_err(|err| err.to_string())
        })
    }

    fn page(&self, page: pill_proto::PageId, version: Option<u32>) -> Fut<'_, Result<Option<pill_sync::PageText>, String>> {
        Box::pin(async move {
            // The page and its notes in one read of the record, as of one
            // revision. A client is the member's: every anchor whole.
            let read = self.record.read(move |store| {
                let Some(row) = store.find::<pill_proto::Page>(page.as_str())? else {
                    return Ok(None);
                };
                let notes = store.notes_of(row.id.as_str())?;
                Ok(Some((store.revision(), row, notes)))
            });
            let Some((rev, row, notes)) = read.await.map_err(|err| err.to_string())? else { return Ok(None) };
            let Some(at) = (match version {
                Some(number) => row.versions.iter().find(|v| v.number == number),
                None => row.versions.last(),
            }) else {
                return Ok(None);
            };
            let (number, blob) = (at.number, at.blob.clone());
            let pages = self.pages.clone();
            let content = tokio::task::spawn_blocking(move || pages.get(&blob)).await.map_err(|err| err.to_string())?;
            let content = content.ok_or_else(|| format!("the content of version {number} is not kept on this hub"))?;
            let open_notes = notes.iter().filter(|note| note.state == pill_proto::NoteState::Open).count();
            Ok(Some(pill_sync::PageText { rev, page: row, version: number, content, notes, open_notes }))
        })
    }
}

/// The longest a turn's end waits on its thread's newest channel send: the
/// read queues on the record's readers that every client and tool shares,
/// and without the answer the client goes by its own guess.
const SENT_SEQ_WAIT: Duration = Duration::from_millis(300);

/// A thread's pieces, from the transcripts.
pub struct ThreadPieces {
    transcripts: Transcripts,
    /// Where a thread's channel sends are kept, for the newest a turn's end
    /// mark says.
    record: Record,
    /// How many pieces may wait for one listener before it is let go.
    room: usize,
}

impl ThreadPieces {
    /// Reads the disk off the async threads. A piece that was taken and is
    /// not yet written is waited for first, so a read holds every piece of
    /// the thread the hub has taken. A thread that was dropped has none,
    /// though the disk may hold some until the next write.
    async fn read<T: Default + Send + 'static>(
        &self,
        thread: &ThreadId,
        read: impl FnOnce(&Transcripts) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        if self.transcripts.is_forgotten(thread) {
            return Ok(T::default());
        }
        if self.transcripts.unwritten(thread) {
            self.transcripts.flush().await;
        }
        let transcripts = self.transcripts.clone();
        tokio::task::spawn_blocking(move || read(&transcripts)).await.map_err(|err| err.to_string())?
    }
}

impl Pieces for ThreadPieces {
    fn after(&self, thread: ThreadId, after: u64, limit: usize) -> Fut<'_, Result<Vec<EntryFrame>, String>> {
        Box::pin(async move {
            let of = thread.clone();
            self.read(&thread, move |transcripts| transcripts.read(&of, after, limit, false)).await
        })
    }

    fn before(&self, thread: ThreadId, before: u64, limit: usize) -> Fut<'_, Result<Vec<EntryFrame>, String>> {
        Box::pin(async move {
            let of = thread.clone();
            self.read(&thread, move |transcripts| transcripts.read_before(&of, before, limit)).await
        })
    }

    fn detail(&self, thread: ThreadId, seq: u64) -> Fut<'_, Result<Option<ActionDetail>, String>> {
        Box::pin(async move {
            if seq == 0 {
                return Ok(None);
            }
            // The whole of the action: what it was given, from its first
            // piece, even when asked for by the piece that says it returned.
            let of = thread.clone();
            self.read(&thread, move |transcripts| transcripts.action_detail(&of, seq)).await
        })
    }

    fn live(&self, thread: &ThreadId) -> Listening {
        self.transcripts.listen(thread, self.room)
    }

    /// The newest channel send of the thread, read for no longer than
    /// `SENT_SEQ_WAIT`: the turn's end waits on it. A send is kept in the record
    /// before its tool call is answered, so before the turn that made it can
    /// end: read when a turn's end arrives, it is at least that turn's last
    /// send, to a contact or to the member alike. `Some(0)`: none yet. A
    /// read that fails says nothing, and the client goes by its own guess.
    fn sent_seq(&self, thread: &ThreadId) -> Fut<'_, Option<u64>> {
        let row = pill_proto::RowRef::new(pill_proto::RowKind::Thread, thread.to_string());
        let of = thread.clone();
        Box::pin(async move {
            let read = self.record.read(move |store| store.last_event_seq(&row, pill_proto::EventKind::ChannelSent));
            match tokio::time::timeout(SENT_SEQ_WAIT, read).await {
                Ok(Ok(seq)) => Some(seq.unwrap_or(0)),
                Ok(Err(e)) => {
                    eprintln!("pill-hub: {of}'s newest channel send could not be read: {e}");
                    None
                }
                Err(_) => {
                    eprintln!("pill-hub: {of}'s newest channel send took over {SENT_SEQ_WAIT:?} to read");
                    None
                }
            }
        })
    }
}

tokio::task_local! {
    /// The client's line a task serves.
    static LINE: u64;
    /// Where the client's line comes from.
    static REMOTE: SocketAddr;
}

/// Pairing tries, counted in memory before anything is written: per token
/// and per address in a window of a minute. A screen behind a proxy (such as
/// `tailscale serve`) comes from the proxy's address, so that one is the
/// looser. A stream through the pill.link relay has no address the hub can
/// tell: it is counted by its token alone (a pairing token is too long to
/// guess), never in one bucket with every other screen through the relay,
/// where anyone could fill it with made-up tokens and keep real screens
/// out. The relay's own limits and the hub's cap on streams still proving
/// themselves bound how fast such tries come.
///
/// A try whose address or token is already past its bound is refused
/// before anything new is counted for it, so one address adds at most its
/// own entry and `per_remote` tokens a window, however many made-up tokens
/// it sends.
///
/// The addresses and tokens counted at once are held to
/// [`TRIES_MAX_ENTRIES`]: once that many are counted in the window, a try
/// that would count a new one is refused (fail closed) rather than the
/// memory growing with every made-up token, or a counted one being
/// forgotten early so its bound could be got round. Those already counted
/// go on being counted, and refused past their bounds, as before. The
/// trade-off left: hundreds of addresses at once (or a relay of the
/// owner's own that lets streams open without limit) can fill it. Only
/// made-up and spent links are told to wait then: one that lets a screen in
/// is counted apart ([`PairedDevices::live_tries`]), and every paired device
/// connects as it always does. The hub says so in its log, at most once a
/// window.
struct Tries {
    window: Duration,
    per_token: u32,
    per_remote: u32,
    /// The most addresses and tokens counted at once.
    max_entries: usize,
    seen: Mutex<Seen>,
}

/// What [`Tries`] keeps under its one lock.
#[derive(Default)]
struct Seen {
    /// Each address and token counted: since when, and how many tries.
    counts: HashMap<String, (std::time::Instant, u32)>,
    /// When a try was last refused for the cap, as the log said.
    full_said: Option<std::time::Instant>,
}

/// The most addresses and tokens pairing tries are counted for at once.
const TRIES_MAX_ENTRIES: usize = 10_000;

impl Tries {
    fn new() -> Tries {
        Tries::with_max_entries(TRIES_MAX_ENTRIES)
    }

    fn with_max_entries(max_entries: usize) -> Tries {
        Tries { window: Duration::from_secs(60), per_token: 5, per_remote: 30, max_entries, seen: Mutex::new(Seen::default()) }
    }

    /// Counts one try; false when either count is past its bound (then
    /// nothing is counted), or when it would count a new address or token
    /// while [`Tries::max_entries`] are counted already. `remote` is None
    /// for a stream through the relay.
    fn allow(&self, remote: Option<String>, token: &str) -> bool {
        self.allow_at(std::time::Instant::now(), remote, token)
    }

    fn allow_at(&self, now: std::time::Instant, remote: Option<String>, token: &str) -> bool {
        let mut seen = self.seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let Seen { counts, full_said } = &mut *seen;
        // Those whose window passed are forgotten first, so only the ones
        // still counted take room.
        counts.retain(|_, (since, _)| now.saturating_duration_since(*since) < self.window);
        let keys = [remote.map(|remote| (format!("remote:{remote}"), self.per_remote)), Some((format!("token:{token}"), self.per_token))];
        // An address or token already past its bound is refused before
        // anything new is counted: one address sending made-up tokens
        // cannot fill the table for everyone else.
        if keys.iter().flatten().any(|(key, most)| counts.get(key).is_some_and(|(_, n)| *n >= *most)) {
            return false;
        }
        // Both or neither: a refused try leaves nothing half counted.
        let new = keys.iter().flatten().filter(|(key, _)| !counts.contains_key(key)).count();
        if new > 0 && counts.len().saturating_add(new) > self.max_entries {
            if full_said.is_none_or(|said| now.saturating_duration_since(said) >= self.window) {
                *full_said = Some(now);
                eprintln!("pill-hub: pairing tries are counted for {} addresses and tokens, the most kept at once; new pairing tries with links that let nobody in are refused until older ones are a minute old (said at most once a minute)", counts.len());
            }
            return false;
        }
        let mut allowed = true;
        for (key, most) in keys.into_iter().flatten() {
            let (_, n) = counts.entry(key).or_insert((now, 0));
            *n = n.saturating_add(1);
            allowed &= *n <= most;
        }
        allowed
    }
}

/// The lines clients have open, and the device each belongs to once it
/// has said who it is. A device that loses its access loses its lines at
/// once: the feed sends each `bye` with the reason and closes it, and a
/// client that dials again is refused.
#[derive(Clone, Default)]
pub struct Lines {
    inner: Arc<Mutex<Open>>,
    /// The feed, once started. Held weakly: it answers its clients through
    /// the way in, which holds these lines; [`Clients`] holds the feed.
    feed: Arc<std::sync::OnceLock<WeakFeed>>,
    /// The hub's notifications, once started: told what a device's line
    /// says of them (in use, push registration). Held weakly: they send
    /// through these lines, and the channels' book holds them.
    notifications: Arc<std::sync::OnceLock<Weak<crate::notifications::Notifications>>>,
    /// The record, from the hub's start on: when each device was last seen
    /// is kept there ([`Lines::keep_seen`]).
    record: Arc<std::sync::OnceLock<Record>>,
    /// The accounts threads' people must verify, told to the screens that
    /// have those threads open: in memory alone.
    verifications: Arc<crate::verifications::Verifications>,
    /// Whether this hub offers the card they are opened from
    /// ([`Lines::offer_verifications`]): not until it is said.
    verifies: Arc<std::sync::atomic::AtomicBool>,
    /// The nodes: a device linked to a machine is told by both
    /// ([`Lines::set_nodes`]). Never asked with `inner` held, nor these
    /// lines with a lock of theirs.
    nodes: Arc<std::sync::OnceLock<crate::nodes::WeakNodes>>,
    /// Tests' stand-in lines while no feed is up: each its member, its
    /// device and the notification frames it was sent.
    #[cfg(test)]
    stand_ins: Arc<Mutex<Vec<StandIn>>>,
}

/// A test's stand-in for one connected line that takes notifications.
#[cfg(test)]
struct StandIn {
    member: pill_proto::MemberId,
    device: Option<String>,
    frames: Vec<pill_proto::client::FeedFrame>,
}

/// How long a revoked device's line may stay open after the feed was told
/// to close it before its task is ended.
const CUT_AFTER: Duration = Duration::from_secs(1);

/// How often, at most, a device that stays connected has its time written
/// to the record: the time a hub that stops without a word forgets of it.
const DEVICE_SEEN_PERSIST_INTERVAL: Duration = Duration::from_secs(5 * 60);

/// How long after its last line closes a device is still taken as
/// connected: a page loaded again is back well within it, and no other
/// screen is told that it left and came back.
const DEVICE_LEAVE_GRACE: Duration = Duration::from_secs(4);

/// How many more times the leave of a device that stays away is written,
/// where the record could not keep it (its disk full a moment): nothing
/// else would say it again before the device is back or the hub restarts,
/// and other screens would show it as connected till then.
const DEVICE_LEAVE_RETRIES: u32 = 5;

/// How long before the first of them. Each later one waits twice as long
/// as the one before: half a minute in all.
const DEVICE_LEAVE_RETRY_AFTER: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Open {
    next: u64,
    lines: HashMap<u64, (Option<DeviceId>, Option<AbortHandle>)>,
    /// When each device that had a line since the hub started was last
    /// seen. One that loses its access is let go of ([`Open::forget`]).
    seen: HashMap<DeviceId, SeenDevice>,
    /// The devices whose last line closed less than a grace ago: still
    /// connected, unless they stay away.
    leaving: HashMap<DeviceId, Leaving>,
    /// The devices that left with the record failing to keep it, each until
    /// its leave is written again ([`Lines::wrote_seen`]). None of them is
    /// connected: one that comes back is taken out ([`Open::stay`]).
    unwritten: HashMap<DeviceId, Leaving>,
    /// Numbers each leave, and each wait to write one again, so a wait that
    /// ends late never ends a newer one.
    leaves: u64,
    /// The grace, where it is not [`DEVICE_LEAVE_GRACE`].
    grace: Option<Duration>,
    /// The first wait to write a leave again, where it is not
    /// [`DEVICE_LEAVE_RETRY_AFTER`].
    retry_after: Option<Duration>,
    /// The hub is stopping: whoever leaves now has left.
    stopping: bool,
    /// Makes the id of each write of a device's time.
    ids: pill_proto::IdGen,
}

/// When a device was last seen, and the newest such time handed to the
/// record: `None` before the first, and again once a write of it failed.
/// Neither ever moves back, whatever the clock does.
#[derive(Clone, Copy)]
struct SeenDevice {
    at: Millis,
    persisted_at: Option<Millis>,
}

/// A device whose last line closed: which leave this is, and the task that
/// waits its grace out, or waits to write it again.
struct Leaving {
    leave: u64,
    wait: AbortHandle,
}

impl Open {
    /// Whether `device` has a line open. Read off the lines themselves, so
    /// however one ends (closed, cut, its task aborted) it is never counted
    /// after.
    fn has_line(&self, device: &DeviceId) -> bool {
        self.lines.values().any(|(of, _)| of.as_ref() == Some(device))
    }

    /// Whether `device` is connected, as every reader is told it: it has a
    /// line open, or its last closed less than a grace ago. Were it told as
    /// gone meanwhile, a screen that read it then would keep it so, for its
    /// coming back is not written.
    fn connected(&self, device: &DeviceId) -> bool {
        self.leaving.contains_key(device) || self.has_line(device)
    }

    /// `device` was seen at `now`: what to write of it, if it is time to.
    /// `force`: it connected or left just now, always written.
    fn seen(&mut self, device: &DeviceId, now: Millis, force: bool) -> Option<SeenWrite> {
        let at = self.saw(device, now);
        let seen = self.seen.get_mut(device)?;
        let due = seen.persisted_at.is_none_or(|last| at.saturating_sub(last) >= DEVICE_SEEN_PERSIST_INTERVAL.as_millis() as Millis);
        if !force && !due {
            return None;
        }
        // The time that is written, not the clock's: `at` never moves back,
        // so neither does this when the clock does.
        seen.persisted_at = Some(at);
        let seen = pill_proto::command::DeviceSeen { device: device.clone(), at, force };
        Some(SeenWrite { id: format!("device-seen:{}", self.ids.ulid(now)), seen, tries: 0 })
    }

    /// `device` was seen at `now`, known here alone. Gives when it was last
    /// seen: never before what was known.
    fn saw(&mut self, device: &DeviceId, now: Millis) -> Millis {
        let seen = self.seen.entry(device.clone()).or_insert(SeenDevice { at: now, persisted_at: None });
        seen.at = seen.at.max(now);
        seen.at
    }

    /// Lets `line` go, giving its device where it was the last line of it,
    /// seen until `now`.
    fn remove(&mut self, line: u64, now: Millis) -> Option<DeviceId> {
        let (device, _) = self.lines.remove(&line)?;
        self.let_go(device?, now)
    }

    /// `line`, still open, is no device's from here on. Gives its device as
    /// [`Open::remove`] does.
    fn untag(&mut self, line: u64, now: Millis) -> Option<DeviceId> {
        let device = self.lines.get_mut(&line)?.0.take()?;
        self.let_go(device, now)
    }

    /// `device` lost a line: given back where that was its last one, seen
    /// until `now`.
    fn let_go(&mut self, device: DeviceId, now: Millis) -> Option<DeviceId> {
        if self.has_line(&device) {
            return None;
        }
        self.saw(&device, now);
        Some(device)
    }

    /// `device` has left: no longer connected, and what to write of it, at
    /// the time its last line closed.
    fn left(&mut self, device: &DeviceId) -> Option<SeenWrite> {
        self.stay(device);
        let at = self.seen.get(device)?.at;
        self.seen(device, at, true)
    }

    /// Calls off `device`'s leave, where one is waited on, or is to be
    /// written again.
    fn stay(&mut self, device: &DeviceId) {
        for leaving in [self.leaving.remove(device), self.unwritten.remove(device)].into_iter().flatten() {
            leaving.wait.abort();
        }
    }

    /// Lets go of all that is held of a device that lost its access. Its
    /// lines, which may take a moment to close, are no device's from here
    /// on: none of them brings it back as it ends.
    fn forget(&mut self, device: &DeviceId) -> Vec<u64> {
        self.stay(device);
        self.seen.remove(device);
        let of_device = self.lines.iter_mut().filter(|(_, (of, _))| of.as_ref() == Some(device));
        of_device
            .map(|(line, (of, _))| {
                *of = None;
                *line
            })
            .collect()
    }
}

/// One write of when a device was last seen, by its command's id.
struct SeenWrite {
    id: String,
    seen: pill_proto::command::DeviceSeen,
    /// How many times this same leave failed to be written before.
    tries: u32,
}

impl Lines {
    /// A frame for one member's devices alone, those connected now.
    /// Returns how many lines it went to: none before the feed is up.
    pub fn to_member(&self, member: &pill_proto::MemberId, frame: &pill_proto::client::FeedFrame) -> usize {
        self.feed().map_or(0, |feed| feed.to_member(member, frame))
    }

    /// A notification frame for one member's connected devices whose client
    /// takes `feature` and that `allow` lets have it (by the device the line
    /// belongs to). Kept nowhere. The devices it went to: none before the
    /// feed is up.
    pub fn notify_member(&self, member: &pill_proto::MemberId, feature: &str, frame: &pill_proto::client::FeedFrame, allow: &dyn Fn(Option<&str>) -> bool) -> Vec<Option<String>> {
        #[cfg(test)]
        if self.feed.get().is_none() {
            let mut stand_ins = self.stand_ins.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut went = Vec::new();
            for line in stand_ins.iter_mut().filter(|line| &line.member == member && allow(line.device.as_deref())) {
                line.frames.push(frame.clone());
                went.push(line.device.clone());
            }
            return went;
        }
        self.feed().map_or_else(Vec::new, |feed| feed.to_member_with(member, feature, allow, frame))
    }

    /// A test's stand-in line of `member`'s `device`, taking notifications
    /// while no feed is up: its index, for [`Lines::stand_in_frames`].
    #[cfg(test)]
    pub(crate) fn stand_in(&self, member: &pill_proto::MemberId, device: Option<&str>) -> usize {
        let mut stand_ins = self.stand_ins.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        stand_ins.push(StandIn { member: member.clone(), device: device.map(str::to_owned), frames: Vec::new() });
        stand_ins.len() - 1
    }

    /// The notification frames stand-in line `line` was sent.
    #[cfg(test)]
    pub(crate) fn stand_in_frames(&self, line: usize) -> Vec<pill_proto::client::FeedFrame> {
        self.stand_ins.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(line).map(|line| line.frames.clone()).unwrap_or_default()
    }

    /// The hub's notifications, from their start on.
    pub fn set_notifications(&self, notifications: &Arc<crate::notifications::Notifications>) {
        let _ = self.notifications.set(Arc::downgrade(notifications));
    }

    /// The hub's notifications, once started.
    pub fn notifications(&self) -> Option<Arc<crate::notifications::Notifications>> {
        self.notifications.get().and_then(Weak::upgrade)
    }

    /// Whether a client has `thread` open now.
    pub fn watching(&self, thread: &pill_proto::ThreadId) -> bool {
        self.feed().is_some_and(|feed| feed.watching(thread))
    }

    /// One live picture of the desktop a thread drives, for the lines that
    /// have that thread open and no other, but one it is held back from
    /// ([`pill_sync::Feed::cua_pip`]). Kept nowhere here. Returns how many
    /// lines it went to: none before the feed is up.
    pub fn cua_pip(&self, frame: &pill_proto::cua::CuaPipFrameEvent) -> usize {
        self.feed().map_or(0, |feed| feed.cua_pip(frame))
    }

    /// A thread drives a desktop no more: what was held back of its picture
    /// from any line goes ([`pill_sync::Feed::cua_ended`]).
    pub fn cua_ended(&self, thread: &pill_proto::ThreadId) {
        if let Some(feed) = self.feed() {
            feed.cua_ended(thread);
        }
    }

    /// An integration session ended, as [`Lines::cua_ended`]
    /// ([`pill_sync::Feed::integration_screen_ended`]).
    pub fn integration_screen_ended(&self, session: &pill_proto::IntegrationSessionId) {
        if let Some(feed) = self.feed() {
            feed.integration_screen_ended(session);
        }
    }

    /// A frame for each of `lines` alone, kept nowhere: a terminal's events
    /// to the lines that watch it ([`crate::terminals`]). Each line is
    /// [`pill_sync::LinePush::Gone`] before the feed is up.
    pub fn to_lines(&self, lines: &[u64], frame: &pill_proto::client::FeedFrame, bounded: bool) -> Vec<(u64, pill_sync::LinePush)> {
        match self.feed() {
            Some(feed) => feed.to_lines(lines, frame, bounded),
            None => lines.iter().map(|line| (*line, pill_sync::LinePush::Gone)).collect(),
        }
    }

    /// Whether `line` is open ([`pill_sync::Feed::line_open`]): none is
    /// before the feed is up.
    pub fn line_open(&self, line: u64) -> bool {
        self.feed().is_some_and(|feed| feed.line_open(line))
    }

    /// A terminal's output for `line` alone, waiting `wait` at most for the
    /// room it lacks ([`pill_sync::Feed::to_line_wait`]): a replay pushed
    /// with backpressure.
    pub async fn to_line_wait(&self, line: u64, frame: &pill_proto::client::FeedFrame, wait: std::time::Duration, still: &(dyn Fn() -> bool + Send + Sync)) -> pill_sync::LinePush {
        match self.feed() {
            Some(feed) => feed.to_line_wait(line, frame, wait, still).await,
            None => pill_sync::LinePush::Gone,
        }
    }

    /// One live frame of a metered integration session (NI-P4), for the
    /// lines that have its thread open and no other. Kept nowhere here.
    /// Returns how many lines it went to.
    pub fn integration_pip(&self, frame: &pill_proto::IntegrationPipFrameEvent) -> usize {
        self.feed().map_or(0, |feed| feed.integration_pip(frame))
    }

    /// Whether this hub offers the card an account is verified from
    /// ([`crate::verifications::FEATURE`]), as its welcome says.
    pub(crate) fn offer_verifications(&self, offered: bool) {
        self.verifies.store(offered, std::sync::atomic::Ordering::Release);
    }

    pub(crate) fn offers_verifications(&self) -> bool {
        self.verifies.load(std::sync::atomic::Ordering::Acquire)
    }

    /// A thread's turn fails on an account its person must verify: held
    /// ([`crate::verifications`]), and told to the owner's lines that have
    /// the thread open, and no other. Returns how many lines it went to.
    pub(crate) async fn verification_required(&self, required: pill_proto::verification::VerificationRequired, clock: &Arc<dyn crate::clock::Clock>) -> usize {
        let thread = required.thread.clone();
        // Held first: a screen that opens the thread from here on is told
        // as it does ([`Lines::verification_for`]).
        let holding = self.verifications.hold(required.clone(), clock.now());
        if holding.sweep {
            // Swept while any stands: a lapsed address is not kept for want
            // of anyone asking.
            let (held, clock) = (self.verifications.clone(), clock.clone());
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    if !held.sweep(clock.now()) {
                        break;
                    }
                }
            });
        }
        for gone in &holding.let_go {
            self.tell_verification_over(gone);
        }
        let Some(feed) = self.feed() else { return 0 };
        let mut members = Vec::new();
        for member in feed.viewers(&thread) {
            if self.owns_and_sees(&member, &thread).await {
                members.push(member);
            }
        }
        // Over, or replaced by a newer one, while the record was read.
        if self.verifications.of(&thread, clock.now()).as_ref() != Some(&required) {
            return 0;
        }
        feed.to_viewers(&thread, &members, &pill_proto::client::FeedFrame::VerificationRequired(required))
    }

    /// What stands for `thread`, for a screen of `member`'s that just opened
    /// it: none for any member but the owner, or where they do not see it.
    pub(crate) async fn verification_for(&self, member: &pill_proto::MemberId, thread: &pill_proto::ThreadId, clock: &dyn crate::clock::Clock) -> Option<pill_proto::verification::VerificationRequired> {
        self.verifications.of(thread, clock.now())?;
        if !self.owns_and_sees(member, thread).await {
            return None;
        }
        self.verifications.of(thread, clock.now())
    }

    /// `thread`'s verification is over (a turn of it completed): the lines
    /// that have it open are told, where one stood.
    pub(crate) fn verification_over(&self, thread: &pill_proto::ThreadId, now: pill_proto::Millis) {
        if self.verifications.clear(thread, now) {
            self.tell_verification_over(thread);
        }
    }

    /// Every verification is over: Antigravity was signed in again.
    pub(crate) fn verifications_over(&self, now: pill_proto::Millis) {
        for thread in self.verifications.clear_all(now) {
            self.tell_verification_over(&thread);
        }
    }

    /// How machines' own sign-ins to `harness` (an id) stand, as they just
    /// said: Antigravity's done on one ends every verification.
    pub(crate) fn machines_sign_in_said(&self, harness: &str, machines: &[pill_proto::client::NodeHarnessSignIn], now: pill_proto::Millis) {
        if harness != "antigravity" {
            return;
        }
        // Each is heard: one done does not leave another's word unread.
        let done = machines.iter().filter(|machine| self.verifications.sign_in_said(&machine.node, &machine.state)).count();
        if done > 0 {
            self.verifications_over(now);
        }
    }

    fn tell_verification_over(&self, thread: &pill_proto::ThreadId) {
        if let Some(feed) = self.feed() {
            let over = pill_proto::client::FeedFrame::VerificationCleared(pill_proto::verification::VerificationCleared { thread: thread.clone() });
            feed.to_viewers(thread, &feed.viewers(thread), &over);
        }
    }

    /// Whether `member` is the workspace's owner, and the record has `thread`
    /// and lets them see it. Not where that cannot be told. The owner's
    /// alone, as the machines' own sign-ins are: the address signs whoever
    /// opens it in to the account, with no password asked.
    async fn owns_and_sees(&self, member: &pill_proto::MemberId, thread: &pill_proto::ThreadId) -> bool {
        let Some(record) = self.record.get() else { return false };
        let (member, thread) = (member.clone(), thread.clone());
        record
            .read(move |store| {
                if store.find::<pill_proto::Member>(member.as_str())?.is_none_or(|row| row.revoked || row.role != pill_proto::MemberRole::Owner) || store.find::<pill_proto::Thread>(thread.as_str())?.is_none() {
                    return Ok(false);
                }
                let actor = pill_proto::Actor::Member { member };
                Ok(store.sees_thread_ids(&actor, std::slice::from_ref(&thread)).is_ok_and(|seen| seen.contains(&thread)))
            })
            .await
            .unwrap_or(false)
    }

    /// A running cloud browser's whole live view, as it arrives or changes
    /// (NI-P4), for the lines that have its thread open and no other. Kept
    /// nowhere here. Returns how many lines it went to.
    pub fn integration_session_live_url(&self, event: &pill_proto::IntegrationSessionLiveUrlEvent) -> usize {
        self.feed().map_or(0, |feed| feed.integration_session_live_url(event))
    }

    fn open(&self) -> u64 {
        let mut open = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        open.next += 1;
        let line = open.next;
        open.lines.insert(line, (None, None));
        line
    }

    fn serving(&self, line: u64, task: AbortHandle) {
        let mut open = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(entry) = open.lines.get_mut(&line) {
            entry.1 = Some(task);
        }
    }

    /// `line` ended. Its device, where that was its last one, has left once
    /// it stays away for the grace; at once on a hub that is stopping, or
    /// where nothing can wait.
    fn closed(&self, line: u64) {
        let now = self.now();
        let left = {
            let mut open = self.held();
            let Some(device) = open.remove(line, now) else { return };
            self.leaves(&mut open, device)
        };
        self.write_seen(left);
    }

    /// `device` lost its last line: its grace begins, or what to write of
    /// it where it has none and has left already.
    fn leaves(&self, open: &mut Open, device: DeviceId) -> Option<SeenWrite> {
        let grace = open.grace.unwrap_or(DEVICE_LEAVE_GRACE);
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) if !open.stopping && !grace.is_zero() => {
                open.leaves += 1;
                let leave = open.leaves;
                let (lines, leaver) = (self.clone(), device.clone());
                let wait = runtime.spawn(async move {
                    tokio::time::sleep(grace).await;
                    lines.stayed_away(&leaver, leave);
                });
                open.leaving.insert(device, Leaving { leave, wait: wait.abort_handle() });
                None
            }
            _ => open.left(&device),
        }
    }

    /// The grace of `device`'s `leave` ran out: it has left, unless it came
    /// back meanwhile.
    fn stayed_away(&self, device: &DeviceId, leave: u64) {
        let left = {
            let mut open = self.held();
            if open.leaving.get(device).is_none_or(|leaving| leaving.leave != leave) {
                return;
            }
            open.left(device)
        };
        self.write_seen(left);
    }

    /// The hub is stopping: every device whose leave is waited on has left
    /// now, handed to the record before this returns, and one whose last
    /// line ends after this leaves as it ends. A leave the record failed to
    /// keep is not written again: the next start says it ([`Lines::say_again`]).
    fn stopping(&self) {
        let left: Vec<SeenWrite> = {
            let mut open = self.held();
            open.stopping = true;
            for (_, unwritten) in open.unwritten.drain() {
                unwritten.wait.abort();
            }
            let leaving: Vec<DeviceId> = open.leaving.keys().cloned().collect();
            leaving.iter().filter_map(|device| open.left(device)).collect()
        };
        for write in left {
            self.write_seen(Some(write));
        }
    }

    /// Sets how long a device is still taken as connected after its last
    /// line closes. For tests.
    #[doc(hidden)]
    pub fn leave_grace_for_tests(&self, grace: Duration) {
        self.held().grace = Some(grace);
    }

    /// Sets how long after a leave the record failed to keep it is first
    /// written again.
    #[cfg(test)]
    fn leave_retry_for_tests(&self, after: Duration) {
        self.held().retry_after = Some(after);
    }

    /// The line the calling task serves belongs to `device`, which is
    /// connected from now on: before its welcome, so what it is first told
    /// has it so.
    fn of(&self, device: &DeviceId) {
        let Ok(line) = LINE.try_with(|line| *line) else { return };
        self.belongs(line, device);
    }

    /// The line the calling task serves turned out not to be known as its
    /// device's ([`PairedDevices::admit`]): that line alone is let go of, as
    /// if it had closed. The device's other lines stay as they are.
    fn not_of(&self) {
        let Ok(line) = LINE.try_with(|line| *line) else { return };
        let now = self.now();
        let left = {
            let mut open = self.held();
            let Some(device) = open.untag(line, now) else { return };
            self.leaves(&mut open, device)
        };
        self.write_seen(left);
    }

    /// `device`, whose hello the calling task is answering, has lost its
    /// access: [`Lines::cut`], but for that line, which is only let go of.
    /// Its task is this one, and it has yet to tell the client so.
    fn cut_others(&self, device: &DeviceId, reason: &str) {
        self.cut_but(LINE.try_with(|line| *line).ok(), device, reason);
    }

    /// Whether the line the calling task serves is still `device`'s, as
    /// [`Lines::of`] made it: not once the device was cut. A task that
    /// serves no line has none to lose.
    fn still_of(&self, device: &DeviceId) -> bool {
        let Ok(line) = LINE.try_with(|line| *line) else { return true };
        self.held().lines.get(&line).is_some_and(|(of, _)| of.as_ref() == Some(device))
    }

    fn belongs(&self, line: u64, device: &DeviceId) {
        let now = self.now();
        let came = {
            let mut open = self.held();
            let first = !open.connected(device);
            let Some(entry) = open.lines.get_mut(&line) else { return };
            entry.0 = Some(device.clone());
            open.stay(device);
            open.seen(device, now, first)
        };
        self.write_seen(came);
    }

    /// `device` is in use now, over a line it has open: its time moves on
    /// here, and in the record every [`DEVICE_SEEN_PERSIST_INTERVAL`] at
    /// most. A device with no line open is left as it is.
    pub fn touch(&self, device: &DeviceId) {
        let now = self.now();
        let active = {
            let mut open = self.held();
            if !open.has_line(device) {
                return;
            }
            open.seen(device, now, false)
        };
        self.write_seen(active);
    }

    /// Keeps when each device was last seen in `record`, from now on.
    pub fn keep_seen(&self, record: Record) {
        let _ = self.record.set(record);
    }

    /// The machines devices are linked to (`Device::node`), asked how each
    /// stands from now on. Held weakly: the nodes hold these lines.
    pub fn set_nodes(&self, nodes: &crate::nodes::Nodes) {
        let _ = self.nodes.set(nodes.downgrade());
    }

    fn nodes(&self) -> Option<crate::nodes::Nodes> {
        self.nodes.get().and_then(crate::nodes::WeakNodes::upgrade)
    }

    /// Says again of every device that was ever seen how it stands. A screen
    /// keeps the rows it was sent, a device's `connected` among them, and
    /// coming back is sent only what the record changed since: a leave that
    /// was never written (the hub killed, or stopped before a slow line
    /// ended; the record frozen for a move's copy) would have it show a
    /// device that is gone as active now, for good. Each one's row moves
    /// with the time it has, never a later one than it was seen at: its own,
    /// not its machine's, which is said again beside it
    /// ([`crate::nodes::Nodes::say_again`]).
    pub async fn say_again(&self) {
        let Some(record) = self.record.get() else { return };
        let devices = match record.read(|store| store.all::<Device>()).await {
            Ok(devices) => devices,
            Err(err) => return eprintln!("pill-hub: which devices are connected was not said again: {err}"),
        };
        if let Some(nodes) = self.nodes() {
            nodes.say_again(record, &devices).await;
        }
        for device in devices.into_iter().filter(|device| !device.revoked) {
            let Some(at) = device.last_seen.max(self.standing(&device.id).1) else { continue };
            let id = format!("device-seen:{}", self.held().ids.ulid(record.now()));
            self.write_seen(Some(SeenWrite { id, seen: pill_proto::command::DeviceSeen { device: device.id, at, force: true }, tries: 0 }));
        }
    }

    /// [`Lines::say_again`] each time the record takes writes again after a
    /// freeze, which refused those of whoever came or left meanwhile. It
    /// holds the record open itself ([`Lines::keep_seen`]), so it ends only
    /// once this copy is demoted, or as [`crate::Hub::stop`] aborts it.
    pub async fn say_again_as_it_thaws(self) {
        let Some(mut thaws) = self.record.get().map(Record::each_thaw) else { return };
        while thaws.next().await {
            self.say_again().await;
        }
    }

    /// Hands a device's time to the record's writer, waiting for nothing.
    /// Always after the lines it speaks of changed here, so whoever reads
    /// the row it moves is told how the device stands by then ([`Lines::current`]).
    /// Never on a hub a move left behind, whose record takes no more. One
    /// the record refuses (frozen for a move's copy) or fails to keep is
    /// said, and made again ([`Lines::wrote_seen`]).
    fn write_seen(&self, write: Option<SeenWrite>) {
        let (Some(SeenWrite { id, seen, tries }), Some(record)) = (write, self.record.get()) else { return };
        if record.is_demoted() {
            return;
        }
        let (device, at, record) = (seen.device.clone(), seen.at, record.clone());
        let mut writing = Box::pin(async move { record.hub(id, pill_proto::Command::HubDeviceSeen(seen)).await });
        // Its first poll puts it in the writer's queue, so it is there before
        // this returns: whatever is waited on after ([`Record::barrier`], a
        // freeze) comes after it. Only its outcome is left to a task.
        match (&mut writing).now_or_never() {
            Some(done) => self.wrote_seen(&device, at, tries, done),
            None => {
                if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                    let lines = self.clone();
                    runtime.spawn(async move {
                        let done = writing.await;
                        lines.wrote_seen(&device, at, tries, done);
                    });
                }
            }
        }
    }

    /// How the write of `device`'s time `at` ended, one that failed `tries`
    /// times before. One that failed was never written, so the next is due
    /// at once; unless a newer one was handed on since, which says it all.
    ///
    /// A device that is connected has its next word written. One that left
    /// says no more, so its leave is written again a little later, up to
    /// [`DEVICE_LEAVE_RETRIES`] times: not one refused by a freeze, which is
    /// said as the record thaws ([`Lines::say_again_as_it_thaws`]).
    fn wrote_seen(&self, device: &DeviceId, at: Millis, tries: u32, done: Result<Applied, Rejected>) {
        let Err(err) = done else { return };
        eprintln!("pill-hub: when a device was last seen could not be kept: {err:?}");
        let mut open = self.held();
        let Some(seen) = open.seen.get_mut(device).filter(|seen| seen.persisted_at == Some(at)) else { return };
        seen.persisted_at = None;
        let over = open.stopping || self.record.get().is_none_or(Record::is_demoted);
        if over || open.connected(device) || crate::record::is_frozen_out(&err) {
            return;
        }
        if tries >= DEVICE_LEAVE_RETRIES {
            drop(open);
            eprintln!("pill-hub: that {device} left was not kept after {tries} more tries: other screens may show it as connected until it is back or the hub starts again");
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        let after = open.retry_after.unwrap_or(DEVICE_LEAVE_RETRY_AFTER) * 2u32.pow(tries);
        open.stay(device);
        open.leaves += 1;
        let leave = open.leaves;
        let (lines, leaver) = (self.clone(), device.clone());
        let wait = runtime.spawn(async move {
            tokio::time::sleep(after).await;
            lines.leave_again(&leaver, leave, tries + 1);
        });
        open.unwritten.insert(device.clone(), Leaving { leave, wait: wait.abort_handle() });
    }

    /// Writes `device`'s leave again, for the `tries`th time: unless the
    /// wait for it, `leave`, was called off as it ended (the device back, or
    /// its access gone, or the hub stopping), or a newer time of it was
    /// handed to the record meanwhile, or a move left this hub behind.
    fn leave_again(&self, device: &DeviceId, leave: u64, tries: u32) {
        let left = {
            let mut open = self.held();
            if open.unwritten.get(device).is_none_or(|unwritten| unwritten.leave != leave) {
                return;
            }
            open.unwritten.remove(device);
            if self.record.get().is_none_or(Record::is_demoted) {
                return;
            }
            if open.stopping || open.connected(device) || open.seen.get(device).is_none_or(|seen| seen.persisted_at.is_some()) {
                return;
            }
            open.left(device).map(|write| SeenWrite { tries, ..write })
        };
        self.write_seen(left);
    }

    /// The time as the record goes by it.
    fn now(&self) -> Millis {
        self.record.get().map_or_else(crate::now_ms, Record::now)
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Open> {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A row as a reader is to see it: a device's says whether it is
    /// connected now, and when it was last seen where that is newer than
    /// the record's, by the machine it is linked to as by itself. Any other
    /// row is as it was.
    pub fn current(&self, row: AnyRow) -> AnyRow {
        match row {
            AnyRow::Device(device) => AnyRow::Device(self.current_device(device)),
            other => other,
        }
    }

    /// [`Lines::current`] of a device's row. One revoked is as the record
    /// has it, never connected, though its line may take a moment to close.
    pub fn current_device(&self, mut device: Device) -> Device {
        if !device.revoked {
            let (connected, seen) = self.standing_with_node(&device.id, device.node.as_ref());
            device.connected = connected;
            device.last_seen = device.last_seen.max(seen);
        }
        device
    }

    /// Whether `device` is connected now, or was a moment ago
    /// ([`DEVICE_LEAVE_GRACE`]), and when it was last seen since the hub
    /// started.
    pub fn standing(&self, device: &DeviceId) -> (bool, Option<Millis>) {
        let open = self.held();
        (open.connected(device), open.seen.get(device).map(|seen| seen.at))
    }

    /// [`Lines::standing`] of a device linked to `node`, as every reader is
    /// told it: connected when either is, and last seen when the later of
    /// the two was.
    pub fn standing_with_node(&self, device: &DeviceId, node: Option<&pill_proto::NodeId>) -> (bool, Option<Millis>) {
        let (connected, seen) = self.standing(device);
        let Some((nodes, node)) = self.nodes().zip(node) else { return (connected, seen) };
        let (node_connected, node_seen) = nodes.standing(node);
        (connected || node_connected, seen.max(node_seen))
    }

    /// Closes every line of a device, saying why: the feed sends each
    /// `bye` with the reason and a close of 4001. A line still open a second
    /// later has its task ended. Gives how many lines the device had. The
    /// device is not connected from here on, and nothing is kept of it.
    pub fn cut(&self, device: &DeviceId, reason: &str) -> usize {
        self.cut_but(None, device, reason)
    }

    /// [`Lines::cut`], all of it under one lock, but that `own`, where it is
    /// a line of the device's, is let go of and neither ended nor counted.
    fn cut_but(&self, own: Option<u64>, device: &DeviceId, reason: &str) -> usize {
        let mut lines = self.held().forget(device);
        lines.retain(|line| Some(*line) != own);
        if lines.is_empty() {
            return 0;
        }
        let count = lines.len();
        let told = self.feed().map(|feed| feed.revoke(device.as_str(), reason));
        let all = self.clone();
        let end = move || {
            for line in lines {
                let task = all.held().lines.remove(&line).and_then(|(_, task)| task);
                if let Some(task) = task {
                    task.abort();
                }
            }
        };
        match (told, tokio::runtime::Handle::try_current()) {
            (Some(_), Ok(runtime)) => {
                runtime.spawn(async move {
                    tokio::time::sleep(CUT_AFTER).await;
                    end();
                });
            }
            _ => end(),
        }
        count
    }

    /// The feed, once it has started: a revoked device is told through it.
    fn set_feed(&self, feed: &Feed) {
        let _ = self.feed.set(feed.downgrade());
    }

    fn feed(&self) -> Option<Feed> {
        self.feed.get().and_then(WeakFeed::upgrade)
    }

    /// How many lines are open.
    pub fn count(&self) -> usize {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).lines.len()
    }
}

/// The paired devices, from the hub's own keys. A device is let in while
/// it has its access and the member whose device it is has theirs.
pub struct PairedDevices {
    keys: Arc<Keys>,
    record: Record,
    /// Pairing tries, counted before the record is written.
    tries: Tries,
    /// Those of links that let a screen in now, counted apart by the link
    /// alone: made-up ones, however many and from wherever, never take a real
    /// link's room.
    live_tries: Tries,
    /// `secrets.pill.link` forms' frames (VC-1), answered apart from
    /// every device's line.
    intake: Arc<crate::secret_intake::Intake>,
    /// The hub's way in: a pairing request's id comes from its own
    /// generator at its clock ([`crate::way_in::WayIn::fresh_id`]); its
    /// clients' lines and its places are read through it.
    way: Arc<crate::way_in::WayIn>,
}

/// Whether a `channel.send` the record kept went to the member on his own
/// assistant line: it says so, or (an event from before it said) it named
/// no contact.
pub(crate) fn sent_to_member(detail: &serde_json::Value) -> bool {
    detail["member"].as_bool().unwrap_or(false) || detail["contact"].is_null()
}

/// How long a screen waits for a member to approve it, at most: the
/// record's own bound, or less when `PILL_HUB_PAIRING_WAIT_MS` says so.
fn pairing_wait(config: &crate::config::Config) -> Duration {
    let most = pill_proto::PAIRING_WAIT_MS as u64;
    Duration::from_millis(config.pairing_wait_ms.unwrap_or(most).clamp(1, most))
}

/// What a hub rejection means to the screen that paired.
fn spent(why: &str) -> String {
    if why.contains("expired") || why.contains("used") || why.contains("revoked") || why.contains("not one the hub made") || why.contains("no member") {
        "this pairing link has expired or was used".to_owned()
    } else {
        why.to_owned()
    }
}

/// Ends the pairing of a screen that never took its token. One that still
/// waits ends, so its link is revoked and nobody approves a screen that is
/// gone; one approved already has its device revoked, unless it connected.
#[derive(Clone)]
pub(crate) struct Unclaimed {
    record: Record,
    keys: Arc<Keys>,
    lines: Lines,
}

impl Unclaimed {
    pub(crate) fn new(record: Record, keys: Arc<Keys>, lines: Lines) -> Unclaimed {
        Unclaimed { record, keys, lines }
    }

    /// Ends `request`, as the command `id`. Gives the devices revoked by it.
    async fn end(&self, id: String, request: pill_proto::PairingId, why: &str) -> Vec<DeviceId> {
        let ended = pill_proto::command::PairingEnded { request, why: why.into(), gone: true };
        let Ok(applied) = self.record.hub(id, pill_proto::Command::HubPairingEnded(ended)).await else { return Vec::new() };
        if applied.replayed {
            return Vec::new();
        }
        let revoked = crate::places::revoked_devices(&applied.events);
        if !revoked.is_empty() {
            let _ = crate::mirror(&self.record, &self.keys).await;
            for device in &revoked {
                self.lines.cut(device, "this device's access was revoked");
            }
        }
        revoked
    }

    /// The approved requests whose device has not connected once in
    /// [`pill_proto::PAIRING_UNCLAIMED_MS`]: the screen went as its token was
    /// on its way, which no end of its line tells. Never the last device that
    /// stands for the workspace, which the record would not revoke, nor one
    /// whose coming may not have been kept
    /// ([`pill_proto::PairingRequest::claimable`]). Each with its device.
    async fn due(&self) -> Result<Vec<(pill_proto::PairingId, DeviceId)>, String> {
        let now = self.record.now();
        let read = self.record.read(move |store| {
            let Some(ws) = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)? else { return Ok(None) };
            let late = |r: &&pill_proto::PairingRequest| r.decided_at.is_some_and(|at| now >= at + pill_proto::PAIRING_UNCLAIMED_MS);
            let asked: Vec<_> = ws.pairing_requests.iter().filter(late).filter_map(|r| Some((r.id.clone(), r.claimable(&ws.enrollments)?.clone()))).collect();
            if asked.is_empty() {
                return Ok(None);
            }
            Ok(Some((asked, store.all::<Device>()?, store.all::<Member>()?)))
        });
        let Some((asked, mut devices, members)) = read.await.map_err(|err| err.to_string())? else { return Ok(Vec::new()) };
        let mut due = Vec::new();
        for (request, of) in asked {
            let Some(at) = devices.iter().position(|device| device.id == of) else { continue };
            if devices[at].revoked || devices[at].last_seen.is_some() || self.lines.standing(&devices[at].id) != (false, None) {
                continue;
            }
            let device = devices.remove(at);
            if pill_record::device_holds(&devices, &members, device.member.as_ref()) {
                due.push((request, of));
            } else {
                devices.push(device);
            }
        }
        Ok(due)
    }

    /// One look for devices never claimed: those `noticed` by the look before
    /// are revoked, the rest noticed. Two looks, so a hub that was asleep or
    /// off all that hour gives the device the time between them to connect.
    async fn sweep(&self, noticed: &mut std::collections::HashSet<pill_proto::PairingId>) -> Vec<DeviceId> {
        let due = match self.due().await {
            Ok(due) => due,
            Err(err) => {
                eprintln!("pill-hub: which paired devices never connected could not be read: {err}");
                return Vec::new();
            }
        };
        let mut revoked = Vec::new();
        for (request, device) in due.iter().filter(|(request, _)| noticed.contains(request)) {
            revoked.extend(self.never_came(request, device).await);
        }
        *noticed = due.into_iter().map(|(request, _)| request).collect();
        revoked
    }

    /// Revokes `device`, which `request` let in, unless it has connected since
    /// it was found due: the record hears of that a moment later. Each try is
    /// a command of its own, since one the record skipped (the last device,
    /// for now) is answered from what it kept of it ever after.
    async fn never_came(&self, request: &pill_proto::PairingId, device: &DeviceId) -> Vec<DeviceId> {
        if self.lines.standing(device) != (false, None) {
            return Vec::new();
        }
        let attempt = self.lines.held().ids.ulid(self.record.now());
        self.end(format!("pairing-unclaimed:{request}:{attempt}"), request.clone(), "it never connected").await
    }

    /// Looks every [`UNCLAIMED_EVERY`], until this copy is demoted or
    /// [`crate::Hub::stop`] aborts it.
    pub(crate) async fn keep(self) {
        let mut noticed = std::collections::HashSet::new();
        let mut every = tokio::time::interval(UNCLAIMED_EVERY);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            if self.record.is_demoted() {
                return;
            }
            let revoked = self.sweep(&mut noticed).await;
            if !revoked.is_empty() {
                eprintln!("pill-hub: {} paired but never connected: revoked", revoked.len());
            }
        }
    }
}

/// How often devices that were paired and never connected are looked for.
const UNCLAIMED_EVERY: Duration = Duration::from_secs(5 * 60);

/// A pairing request from before it is made until its screen's answer is
/// ready: a screen that goes away in between drops it, and the pairing ends.
struct Abandoned {
    left: Option<Unclaimed>,
    request: pill_proto::PairingId,
}

impl Abandoned {
    fn keep(&mut self) {
        self.left = None;
    }

    /// The screen's answer, for it to be told, with its request in `state`.
    /// One let in keeps its device; one approved that has no token to be given
    /// does not. One denied, ended or dropped has nothing left to end.
    fn told(&mut self, state: Option<pill_proto::PairingState>, answer: Result<pill_proto::client::Paired, String>) -> Result<pill_proto::client::Paired, String> {
        if answer.is_ok() || state != Some(pill_proto::PairingState::Approved) {
            self.keep();
        }
        answer
    }
}

impl Drop for Abandoned {
    fn drop(&mut self) {
        let Some(left) = self.left.take() else { return };
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        let request = self.request.clone();
        // After its `pairing_requested`, which is in the writer's queue from
        // its first poll on, whether or not anyone waits for it still.
        runtime.spawn(async move { left.end(format!("pairing-gone:{request}"), request, "the screen went away").await });
    }
}

/// Why a screen with a good link was not paired: its line was closed to make
/// room for another. The link is not spent.
const LINE_GIVEN_UP: &str = "too many screens at once: try the link again";

impl PairedDevices {
    /// Whether the pairing link of this token's digest lets a screen in now.
    /// A look, with nothing written; one that fails says no, and the try is
    /// counted as any other.
    async fn lets_in(&self, digest: &str) -> bool {
        let digest = digest.to_owned();
        let now = self.record.now();
        let live = self.record.read_fast(move |store| {
            let ws = store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?;
            Ok(ws.is_some_and(|ws| ws.enrollments.iter().any(|e| e.kind == pill_proto::EnrollKind::Device && e.digest.eq_ignore_ascii_case(&digest) && e.usable(now).is_ok())))
        });
        live.await.unwrap_or(false)
    }

    /// The request's state now, and the device an approval made.
    async fn request(&self, id: &pill_proto::PairingId) -> Result<Option<pill_proto::PairingRequest>, String> {
        let id = id.clone();
        let ws = self.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.map_err(|err| err.to_string())?;
        Ok(ws.and_then(|ws| ws.pairing_requests.into_iter().find(|r| r.id == id)))
    }

    /// The answer once a request was decided: paired, or why not. None
    /// while it waits.
    async fn decided(&self, request: Option<pill_proto::PairingRequest>, own: &str, key: &str) -> Option<Result<pill_proto::client::Paired, String>> {
        use pill_proto::PairingState as S;
        let Some(request) = request else { return Some(Err("this pairing request was dropped: scan a new link".into())) };
        match request.state {
            S::Waiting => None,
            S::Denied => Some(Err("this screen was denied: ask for a new link".into())),
            S::Ended => Some(Err("nobody approved this screen in time: scan a new link".into())),
            S::Approved => Some(self.paired(request.device, own, key).await),
        }
    }

    async fn paired(&self, device: Option<DeviceId>, own: &str, key: &str) -> Result<pill_proto::client::Paired, String> {
        let device = device.ok_or("the device was not paired")?;
        let of = device.clone();
        let paired = self.record.read(move |store| store.find::<pill_proto::Device>(of.as_str())).await.map_err(|err| err.to_string())?.ok_or("the device was not paired")?;
        // A failed read leaves the devices held not current: the new
        // device's first hello reads them again (`paired_device`) and is
        // let in, or, if that read fails too, told to dial again, never
        // that its token is nobody's.
        let _ = crate::mirror(&self.record, &self.keys).await;
        let member = paired.member.ok_or("the device has no member")?;
        Ok(pill_proto::client::Paired { device, member, token: own.to_owned(), hub_key: key.to_owned(), hardens: self.way.device_auth.offered() })
    }
}

impl Devices for PairedDevices {
    fn relay_early_key(&self) -> Option<pill_proto::client::RelayEarlyKey> {
        let pill_link_client::EarlyKey { id, key, ttl_ms } = self.way.early_keys.current();
        let text = |bytes: &[u8]| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
        Some(pill_proto::client::RelayEarlyKey { id: text(&id), key: text(&key), ttl_ms })
    }

    fn secret_intake(&self, frame: pill_proto::vault::SecretIntake) -> Fut<'_, pill_proto::vault::SecretIntakeReply> {
        let intake = self.intake.clone();
        // The screen's own address keys its failed tries; a stream through
        // the relay has none (one peer, "relay").
        let peer = REMOTE.try_with(|remote| remote.ip().to_string()).ok();
        Box::pin(async move { intake.answer(frame, peer).await })
    }

    /// How its member's sign-ins under way stand: a page loaded again would
    /// miss that a return was caught, and wait for good.
    fn greet(&self, member: &pill_proto::MemberId, push: &mut dyn FnMut(&pill_proto::client::FeedFrame)) {
        self.way.oauth_capture.greet(member, push);
    }

    /// The verification its thread's account waits on, if one stands: a
    /// page loaded again would lose the address, which is told once.
    fn opened(&self, member: pill_proto::MemberId, thread: pill_proto::ThreadId) -> Fut<'_, Vec<pill_proto::client::FeedFrame>> {
        Box::pin(async move { self.way.lines.verification_for(&member, &thread, &*self.way.clock).await.map(pill_proto::client::FeedFrame::VerificationRequired).into_iter().collect() })
    }

    fn seen(&self, device: &str) {
        if let Ok(device) = DeviceId::parse(device) {
            self.way.lines.touch(&device);
        }
    }

    /// What a device's line says of its notifications goes to the hub's
    /// notifications, which keep it (a push token sealed, never in the
    /// record); a hub that has not started them lets it go.
    fn notifications(&self, member: pill_proto::MemberId, device: Option<String>, line: u64, frame: pill_sync::DeviceNotice) -> Fut<'_, ()> {
        // Come back to: its time moves on at once, however lately its line
        // said anything.
        if let (pill_sync::DeviceNotice::Focus(focus), Some(Ok(device))) = (&frame, device.as_deref().map(DeviceId::parse)) {
            if focus.focused {
                self.way.lines.touch(&device);
            }
        }
        Box::pin(async move {
            if let Some(notifications) = self.way.lines.notifications() {
                notifications.device_notice(member, device, line, frame).await;
            }
        })
    }

    /// A screen shows a pairing link's token. The hub checks it, makes the
    /// device's own token (the record keeps only its digest) and asks the
    /// members to approve the screen; it waits, told so, until one does,
    /// one denies it, or the wait ends. Approved, it is given its token,
    /// once.
    fn pair(&self, pair: pill_proto::client::Pair, waits: pill_sync::PairWaits) -> Fut<'_, Result<pill_proto::client::Paired, String>> {
        Box::pin(async move {
            let token = pair.token.trim().to_owned();
            // A review hub is reached through one front (its Worker), so
            // every screen comes from the same address: its tries are
            // counted by token alone, as the relay's are, and the front
            // holds each screen's own address to its bound
            // (deploy/review-hub). Never one bucket anyone could fill.
            let remote = match self.way.places.config.review {
                Some(_) => None,
                None => REMOTE.try_with(|r| *r).ok(),
            };
            let shown = crate::keys::digest(&token);
            let live = self.lets_in(&shown).await;
            let allowed = match live {
                true => self.live_tries.allow(None, &shown),
                false => self.tries.allow(remote.map(|r| r.ip().to_string()), &shown),
            };
            if !allowed {
                return Err("too many pairing tries: wait a minute and try again".into());
            }
            if !token.starts_with("pd_") {
                return Err("this pairing link has expired or was used".into());
            }
            // A link names the hub's `hpk_` key (a direct link) or its
            // Ed25519 key (a relay link, which the screen checked end to
            // end already). Either is this hub's; anything else is not. The
            // device is told back the key its link named.
            let direct = self.way.places.hub_key();
            let key = match pair.hub_key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
                None => direct,
                Some(k) if k == direct => direct,
                Some(k) if self.way.places.relay_key().as_deref() == Some(k) => k.to_owned(),
                Some(_) => return Err("this pairing link is for another hub".into()),
            };
            let name = match pair.name.trim() {
                "" => "A screen".to_owned(),
                given => given.chars().take(80).collect(),
            };
            let short = |t: Option<&str>| t.map(|t| t.trim().chars().take(80).collect::<String>()).unwrap_or_default();
            let own = crate::keys::random_hex(32)?;
            let digest = crate::keys::digest(&token);
            let request: pill_proto::PairingId = self.way.fresh_id();
            let asked = pill_proto::command::PairingRequested {
                request: request.clone(),
                digest: digest.clone(),
                name,
                os: short(pair.os.as_deref()),
                client: short(pair.client.as_deref()),
                public_key: crate::keys::digest(&own),
                // Only a hub started in review mode lets a reviewer link's
                // screen in at once; every other hub refuses such a link.
                review: self.way.places.config.review.is_some(),
            };
            // Told once per link: a second screen with a single-use link
            // reads as the same command again, and is refused. A review
            // hub's reviewer link lets in many screens, so there each
            // screen's request is its own.
            let once = match self.way.places.config.review {
                Some(_) => format!("pairing-requested:{digest}:{request}"),
                None => format!("pairing-requested:{digest}"),
            };
            // A good link, about to be spent: its line is not cut from here on,
            // or the screen would be left with a link used and no token.
            if live && !waits.let_in() {
                return Err(LINE_GIVEN_UP.into());
            }
            // From before it is asked for: a screen that goes while it is
            // written leaves a request written all the same.
            let mut abandoned = Abandoned { left: Some(Unclaimed::new(self.record.clone(), self.keys.clone(), self.way.lines.clone())), request: request.clone() };
            let applied = self.record.hub(once, pill_proto::Command::HubPairingRequested(asked)).await.map_err(|why| {
                abandoned.keep();
                spent(&why.to_string())
            })?;
            if applied.replayed {
                abandoned.keep();
                return Err("this pairing link has expired or was used".into());
            }
            let wait = pairing_wait(&self.way.places.config);
            let until = tokio::time::Instant::now() + wait;
            let ends = crate::now_ms() + wait.as_millis() as pill_proto::Millis;
            let asked = self.request(&request).await?;
            // A reviewer link's screen was let in as it asked: it is told
            // so at once, never that it waits.
            let state = asked.as_ref().map(|r| r.state);
            if state == Some(pill_proto::PairingState::Approved) {
                if let Some(answer) = self.decided(asked, &own, &key).await {
                    return abandoned.told(state, answer);
                }
                return Err("the device was not paired".into());
            }
            let expires_at = asked.map_or(ends, |r| r.expires_at.min(ends));
            waits.say(pill_proto::client::PairWaiting { request: request.clone(), expires_at });
            let mut follow = self.record.follow();
            loop {
                let _ = follow.borrow_and_update();
                let asked = self.request(&request).await?;
                let state = asked.as_ref().map(|r| r.state);
                if let Some(answer) = self.decided(asked, &own, &key).await {
                    return abandoned.told(state, answer);
                }
                match tokio::time::timeout_at(until, follow.changed()).await {
                    Ok(Ok(())) => continue,
                    Ok(Err(_)) => return Err("the hub is stopping".into()),
                    Err(_) => break,
                }
            }
            // Nobody answered in time: ended, unless an answer came just now.
            let ended = pill_proto::command::PairingEnded { request: request.clone(), why: "nobody approved it in time".into(), gone: false };
            let _ = self.record.hub(format!("pairing-ended:{request}"), pill_proto::Command::HubPairingEnded(ended)).await;
            let asked = self.request(&request).await?;
            let state = asked.as_ref().map(|r| r.state);
            match self.decided(asked, &own, &key).await {
                Some(answer) => abandoned.told(state, answer),
                None => Err("nobody approved this screen in time: scan a new link".into()),
            }
        })
    }

    fn challenge(&self) -> Option<String> {
        self.way.device_auth.challenge()
    }

    fn who_proved(&self, proof: pill_proto::client::DeviceProof, nonce: String) -> Fut<'_, Result<Option<Who>, String>> {
        Box::pin(async move {
            match self.way.device_auth.proved(&proof, &nonce)? {
                Some(device) => self.who_is(device).await,
                None => Ok(None),
            }
        })
    }

    fn keep_key(&self, device: Option<String>, key: pill_proto::client::DeviceKeyAdd) -> Fut<'_, pill_proto::client::DeviceKeyKept> {
        Box::pin(async move { self.way.device_auth.keep_key(device.as_deref(), &key).await })
    }

    fn who(&self, token: String) -> Fut<'_, Result<Option<Who>, String>> {
        Box::pin(async move {
            // A page's access token, traded for its session: good once.
            if let Some(device) = self.way.device_auth.take_access(&token) {
                return self.who_is(device).await;
            }
            let Some(device) = paired_device(&self.keys, &self.record, &token).await? else { return Ok(None) };
            self.admit(&token, device).await
        })
    }
}

impl PairedDevices {
    /// Lets in the device `token` was just found to be: its line is its own
    /// from here on, and then its access is read once more. A revoke cuts
    /// the lines that are the device's by then ([`Lines::cut`]), so one that
    /// landed between the first read and the line becoming the device's cut
    /// nothing of this one. Whichever way the two fall, either the cut finds
    /// this line or this read finds the revoke.
    ///
    /// The cut may find it while this read is under way, one that saw the
    /// device as it was before: so a line that is the device's no more
    /// ([`Lines::still_of`]) is let in by no read, whatever it says.
    ///
    /// `Ok(None)`: revoked meanwhile, and nothing is left of the device.
    /// `Err`: the record could not be read just now. That says nothing of
    /// the device, so this line alone is let go of.
    async fn admit(&self, token: &str, device: crate::keys::PairedDevice) -> Result<Option<Who>, String> {
        self.admit_once(device, paired_device(&self.keys, &self.record, token)).await
    }

    /// Lets in a device known by something else than its token.
    async fn who_is(&self, device: DeviceId) -> Result<Option<Who>, String> {
        let look = || paired_device_by_id(&self.keys, &self.record, &device);
        let Some(found) = look().await? else { return Ok(None) };
        self.admit_once(found, look()).await
    }

    /// [`PairedDevices::admit`], `again` the second look at its access.
    async fn admit_once(&self, device: crate::keys::PairedDevice, again: impl std::future::Future<Output = Result<Option<crate::keys::PairedDevice>, String>>) -> Result<Option<Who>, String> {
        let lines = &self.way.lines;
        lines.of(&device.id);
        match again.await {
            Ok(Some(device)) if !lines.still_of(&device.id) => Ok(None),
            Ok(Some(device)) => Ok(Some(Who { member: device.member, device: Some(device.id.to_string()) })),
            Ok(None) => {
                lines.cut_others(&device.id, "this device's access was revoked");
                Ok(None)
            }
            Err(why) => {
                lines.not_of();
                Err(why)
            }
        }
    }
}

/// The paired device a token is, while it and its member have access.
/// `Ok(None)`: no paired device's, or one revoked. `Err`: the record could
/// not be read just now (stopped, or a store error), which says nothing of
/// the token and must never be told to its device as though it did.
///
/// The token is looked for among the devices held in memory; while those
/// are not the record's ([`Keys::current`]: never read, or the last read
/// failed) they are read again first, and a token still not among them is
/// an `Err`, not nobody's. One found is checked against the record itself,
/// its device's row and its member's in one read, so a device revoked is
/// let in by nobody even while what is held in memory says otherwise.
pub(crate) async fn paired_device(keys: &Keys, record: &Record, token: &str) -> Result<Option<crate::keys::PairedDevice>, String> {
    paired_device_as(keys, record, |keys| keys.device_of(token)).await
}

/// [`paired_device`], of a device named by its id: one that showed it is that
/// device in some other way ([`crate::device_auth`]).
pub(crate) async fn paired_device_by_id(keys: &Keys, record: &Record, device: &DeviceId) -> Result<Option<crate::keys::PairedDevice>, String> {
    paired_device_as(keys, record, |keys| keys.device(device).filter(|device| !device.revoked)).await
}

async fn paired_device_as(keys: &Keys, record: &Record, find: impl Fn(&Keys) -> Option<crate::keys::PairedDevice>) -> Result<Option<crate::keys::PairedDevice>, String> {
    crate::mirror_if_stale(record, keys).await;
    // Whether what is held is current, taken before the token is looked up
    // in it: a fresh read landing between the two would otherwise make a
    // miss in the stale map read as a miss in the current one.
    let current = keys.current();
    let Some(device) = find(keys) else {
        return if current { Ok(None) } else { Err("the paired devices could not be read just now".into()) };
    };
    let (id, member) = (device.id.clone(), device.member.clone());
    let (row, member) = record
        .read(move |store| Ok((store.find::<Device>(id.as_str())?, store.find::<Member>(member.as_str())?)))
        .await
        .map_err(|err| err.to_string())?;
    let live = row.is_some_and(|row| !row.revoked && row.public_key == device.public_key && row.member.as_ref() == Some(&device.member));
    match member {
        Some(member) if live && !member.revoked => Ok(Some(device)),
        _ => Ok(None),
    }
}

/// A member's commands, through the one way in.
pub struct MemberCommands {
    way: Arc<WayIn>,
}

impl Commands for MemberCommands {
    fn apply(&self, command: Envelope) -> Fut<'_, Result<Applied, Rejected>> {
        Box::pin(async move { self.way.apply(command).await })
    }

    /// The hub's own commands a screen sends that are no record command:
    /// `integration.extension_pair` (a step of an extension's setup),
    /// Wave B's `integration.install`, `.profile_secret_set`,
    /// `.profile_secret_clear`, `.profile_test` and `.owner_step`, a live
    /// sign-in's `.owner_step_start`, `.owner_step_poll` and
    /// `.owner_step_cancel` (§15.3) and its `.owner_step_input`, and the
    /// owner's own plugins' `integration.plugin_check`, `.plugin_add`,
    /// `.plugin_approve`, `.plugin_update` and `.plugin_remove`, each held
    /// on the way in ([`crate::integrations::unrecorded`]). Any other is
    /// left to [`Self::apply`].
    fn send_unrecorded(&self, member: pill_proto::MemberId, id: String, name: String, args: serde_json::Value, expect: Vec<pill_proto::Expect>) -> Fut<'_, Option<Result<Applied, Rejected>>> {
        Box::pin(async move {
            if !crate::integrations::UNRECORDED_COMMANDS.contains(&name.as_str()) {
                return None;
            }
            Some(self.way.send_now(pill_proto::Actor::Member { member }, Some(id), &name, args, expect).await)
        })
    }

    fn send_unrecorded_on(&self, line: u64, member: pill_proto::MemberId, id: String, name: String, args: serde_json::Value, expect: Vec<pill_proto::Expect>) -> Fut<'_, Option<Result<Applied, Rejected>>> {
        Box::pin(crate::nodes::cua_takeover::on_line(line, self.send_unrecorded(member, id, name, args, expect)))
    }
}

/// The four things the feed is given (files read through `files`), over what the hub holds. `room` is
/// how many pieces may wait for one listener to a thread.
#[allow(clippy::too_many_arguments)]
pub fn needs(
    record: Record,
    transcripts: Transcripts,
    keys: Arc<Keys>,
    way: Arc<WayIn>,
    files: Arc<crate::files::Files>,
    setup: Arc<crate::setup::Setup>,
    usage: Arc<crate::usage::Requests>,
    room: usize,
) -> Needs {
    // Each change of a member's sign-ins for Views goes to that member's
    // connected devices alone, as metadata: kept again under one name, so
    // a feed made again tells each change once.
    let lines = way.lines.clone();
    keys.on_page_auth_change("client_lines", move |change| {
        let page = pill_proto::PageAuthScope::of_key(&change.scope_key).and_then(|(_, page)| page);
        let frame = pill_proto::client::FeedFrame::SidebarPageAuthChanged(pill_proto::client::SidebarPageAuthChanged { page, status: change.status.clone() });
        lines.to_member(&change.member, &frame);
    });
    Needs {
        rows: Arc::new(RecordRows {
            record: record.clone(),
            files,
            transcripts: transcripts.clone(),
            pages: way.pages.clone(),
            pictures: way.pictures.clone(),
            setup,
            since: crate::since::SinceSeen::default(),
            places: way.places.clone(),
            transcripts_for_reads: transcripts.clone(),
            usage,
            way: way.clone(),
        }),
        pieces: Arc::new(ThreadPieces { transcripts, record: record.clone(), room }),
        devices: Arc::new(PairedDevices { keys, record, tries: Tries::new(), live_tries: Tries::new(), intake: Arc::new(crate::secret_intake::Intake::new(way.clone())), way: way.clone() }),
        commands: Arc::new(MemberCommands { way }),
    }
}

/// The clients' listener: the one a watchdog holds and handed down
/// (`PILL_HUB_CLIENTS_FD`), so a screen that reloads while the hub swaps
/// never meets a closed port; else one bound on `listen` (on Windows,
/// always: the hub binds `PILL_HUB_CLIENTS` itself).
async fn bind(listen: &str) -> Result<TcpListener, String> {
    // Taken from the environment, and closed on exec, at start
    // (`phase::init_from_env`), before the hub had a second thread.
    #[cfg(unix)]
    if let Some(fd) = crate::phase::take_clients_fd() {
        use std::os::fd::FromRawFd;
        // SAFETY: the watchdog bound this listening socket and handed it to
        // this process alone; it is taken from `phase` once.
        let held = unsafe { std::net::TcpListener::from_raw_fd(fd) };
        held.set_nonblocking(true).map_err(|err| format!("the listener handed down: {err}"))?;
        return TcpListener::from_std(held).map_err(|err| format!("the listener handed down: {err}"));
    }
    TcpListener::bind(listen).await.map_err(|err| format!("{listen}: {err}"))
}

/// The feed, started, and the port clients dial.
pub struct Clients {
    pub feed: Feed,
    address: SocketAddr,
    accepting: JoinHandle<()>,
    lines: Lines,
    /// The file stream tickets `/files/stream/<ticket>` reads, cleared by a
    /// stop.
    streams: Option<Arc<crate::file_stream::FileStream>>,
    /// What carries cloud sandboxes' screens by VNC.
    vnc: Arc<crate::screen_vnc::Vnc>,
    /// The plain requests being answered now (a file's bytes among them),
    /// ended by a stop. Never a line: those end through the feed, told why.
    answering: Answering,
}

/// The plain requests being answered now, each on a task of its own: a
/// task is let go of as it ends, whichever way ([`Answered`]), so nothing
/// is held for one that is done; a stop aborts the rest.
#[derive(Clone, Default)]
struct Answering(Arc<Mutex<Answers>>);

#[derive(Default)]
struct Answers {
    next: u64,
    running: HashMap<u64, AbortHandle>,
    /// Ended before it was counted running: never counted.
    ended: std::collections::HashSet<u64>,
    stopped: bool,
}

impl Answering {
    fn held(&self) -> std::sync::MutexGuard<'_, Answers> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Answers on a task of its own, ended by [`Answering::stop`]. After a
    /// stop, nothing more is answered.
    fn spawn(&self, answer: impl std::future::Future<Output = ()> + Send + 'static) {
        let id = {
            let mut held = self.held();
            if held.stopped {
                return;
            }
            held.next += 1;
            held.next
        };
        let gone = Answered { answering: self.clone(), id };
        // Not under the lock: a task that never ran is dropped in place,
        // and its `Answered` takes the lock.
        let task = tokio::spawn(async move {
            let _gone = gone;
            answer.await
        });
        let mut held = self.held();
        if held.stopped {
            task.abort();
        } else if !held.ended.remove(&id) {
            held.running.insert(id, task.abort_handle());
        }
    }

    /// Aborts every request being answered, and any let in after.
    fn stop(&self) {
        let running: Vec<AbortHandle> = {
            let mut held = self.held();
            held.stopped = true;
            held.ended.clear();
            held.running.drain().map(|(_, task)| task).collect()
        };
        running.iter().for_each(AbortHandle::abort);
    }

    /// How many are being answered now.
    #[cfg(test)]
    fn len(&self) -> usize {
        self.held().running.len()
    }
}

/// Lets go of one request's task as it ends, run to its end, aborted or
/// dropped unrun.
struct Answered {
    answering: Answering,
    id: u64,
}

impl Drop for Answered {
    fn drop(&mut self) {
        let mut held = self.answering.held();
        if held.running.remove(&self.id).is_none() && !held.stopped {
            held.ended.insert(self.id);
        }
    }
}

/// Lets a line go when dropped: however its task ends (served to its end,
/// aborted, or a panic in it), its device is never left connected.
struct Closing {
    lines: Lines,
    line: u64,
}

impl Drop for Closing {
    fn drop(&mut self) {
        self.lines.closed(self.line);
    }
}

/// What a client's line comes over: a connection the hub accepted, before
/// its WebSocket handshake, or an end-to-end stream's messages (`/e2e`, or
/// through the relay), handed over by [`crate::relay::bridge`].
enum Over {
    Socket(tokio::net::TcpStream),
    Direct(DirectLine),
}

/// Serves one client's line on the feed: the same for a socket the hub
/// accepted and an end-to-end stream. `remote` is where it comes
/// from, when the hub can tell (a stream through the relay has none: its
/// pairing tries are counted together). `held` is its place among those not
/// known yet, and `turn` how long it may keep it ([`crate::knocks`]); an
/// end-to-end stream straight to the hub has none, as [`crate::e2e`] ends its
/// line then.
fn serve_line(feed: Feed, lines: Lines, over: Over, remote: Option<SocketAddr>, held: Option<Box<dyn pill_sync::Held>>, turn: Option<crate::knocks::Turn>) {
    let line = lines.open();
    let closing = Closing { lines: lines.clone(), line };
    let serving = LINE.scope(line, async move {
        let _closing = closing;
        let served = async move {
            match over {
                Over::Socket(io) => feed.serve_held(io, held).await,
                Over::Direct(direct) => feed.serve_channel(direct, held).await,
            }
        };
        match turn {
            Some(mut turn) => tokio::select! {
                () = turn.is_over() => {}
                () = served => {}
            },
            None => served.await,
        }
    });
    let task = match remote {
        Some(remote) => tokio::spawn(REMOTE.scope(remote, serving)),
        None => tokio::spawn(serving),
    };
    lines.serving(line, task.abort_handle());
}

/// How long a client's connection may sit quiet before the kernel asks
/// whether the other end is still there ([`keep_alive`]).
const KEEPALIVE_IDLE: Duration = Duration::from_secs(30);
/// How often it asks again, once the first went unanswered.
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(10);
/// How many unanswered asks drop the connection.
const KEEPALIVE_PROBES: u32 = 3;
/// How long a quiet screen that is gone keeps its connection: the probes'
/// whole run, and, straight to the hub, how long data it never
/// acknowledges may sit ([`give_up_unacknowledged`]).
const GONE_AFTER: Duration = Duration::from_secs(60);
const _: () = assert!(KEEPALIVE_IDLE.as_secs() + KEEPALIVE_INTERVAL.as_secs() * KEEPALIVE_PROBES as u64 == GONE_AFTER.as_secs());

/// Every connection taken on the clients' address is probed while quiet
/// (TCP keepalive: [`KEEPALIVE_IDLE`], then every [`KEEPALIVE_INTERVAL`],
/// dropped after [`KEEPALIVE_PROBES`] unanswered). That is tighter than
/// the gateway's accept, on purpose: it sets the same idle and interval but
/// leaves the count to the kernel (9 on Linux, 8 on macOS), about two
/// minutes, and sets no user timeout.
///
/// A screen straight to the hub (`/e2e`) needs this: the hub never pings
/// it, as the feed's pings are answered by the bridge taking them
/// (`crate::relay::bridge`), and the screen sends nothing while it
/// has nothing to say. So a screen that vanished without a word (its
/// Wi-Fi gone, asleep, a new address) would keep its bridge, its line,
/// both of the stream's tasks and the socket for ever. With the probes
/// the socket's read fails within about a minute of the screen going
/// quiet, and that ends the stream, the bridge and the line, as a close
/// does.
///
/// A probe only asks whether the other end's kernel is there: a reader
/// that is alive but not reading (a paused `<video>`, a paused download
/// of `/files/stream/<ticket>`) answers it and keeps its connection.
pub(crate) fn keep_alive(stream: &tokio::net::TcpStream) {
    let socket = socket2::SockRef::from(stream);
    let probes = socket2::TcpKeepalive::new().with_time(KEEPALIVE_IDLE).with_interval(KEEPALIVE_INTERVAL);
    #[cfg(any(target_os = "linux", target_os = "android", target_os = "macos", target_os = "ios", target_os = "freebsd"))]
    let probes = probes.with_retries(KEEPALIVE_PROBES);
    let _ = socket.set_tcp_keepalive(&probes);
}

/// A screen's stream straight to the hub (`/e2e`) alone: where the kernel
/// allows it (Linux), data the screen has not acknowledged in
/// [`GONE_AFTER`] drops the connection (`TCP_USER_TIMEOUT`). The probes of
/// [`keep_alive`] only run while nothing is in flight, so a screen gone
/// while the feed was still sending to it would else hold on for the
/// kernel's quarter of an hour of retries.
///
/// And a cloud sandbox screen's VNC, which reads as steadily. Never on the
/// address's other connections: with a user timeout, Linux
/// also drops a peer that is alive but keeps its window shut that long,
/// and a paused `<video>` or download (`/files/stream/<ticket>`) is
/// exactly that. A feed line has the feed's own pings besides. A screen
/// straight to the hub reads all the bridge sends it as it comes, so its
/// window shut for a minute means it is gone.
fn give_up_unacknowledged(stream: &tokio::net::TcpStream) {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    let _ = socket2::SockRef::from(stream).set_tcp_user_timeout(Some(GONE_AFTER));
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    let _ = stream;
}

impl Clients {
    /// Starts the feed over `needs` and listens on `listen` for clients.
    /// Each connection is handed to the feed, which does the rest.
    /// `app_version` is said to every client in its welcome, and so are
    /// `advertised_features` (the parts of the app this hub offers,
    /// [`crate::Config::resolve_advertised_features`]) and the hub's `hpk_` key and its Ed25519 key (`ids`); `/pill.json` says the
    /// `hpk_` key too, with the relay key while the relay is on. `fleet`
    /// answers `/whats-new.json` ([`crate::front`]). With `direct`, an
    /// upgrade to exactly `/e2e` is a screen's end-to-end stream straight to
    /// the hub ([`crate::e2e`]); without, it is refused. `streams` answers
    /// `/files/stream/<ticket>` ([`crate::file_stream`]); `remote_mcp_oauth`
    /// takes a hosted MCP server's sign-in's return at
    /// `/oauth/remote-mcp/callback` ([`crate::remote_mcp_oauth`]). `origins`
    /// says which pages may open a line ([`crate::origins`]), or a screen's
    /// VNC, which `vnc` carries ([`crate::screen_vnc`]). Connections
    /// not known yet are bounded ([`crate::knocks`]).
    #[allow(clippy::too_many_arguments)]
    pub async fn start(listen: &str, needs: Needs, lines: Lines, app_version: &str, advertised_features: Vec<String>, fleet: Option<Arc<crate::fleet::Fleet>>, ids: crate::front::HubIds, direct: Option<Arc<crate::e2e::Direct>>, streams: Option<Arc<crate::file_stream::FileStream>>, remote_mcp_oauth: Option<Arc<crate::remote_mcp_oauth::RemoteMcpOauthRegistry>>, origins: crate::origins::Origins, vnc: Arc<crate::screen_vnc::Vnc>) -> Result<Clients, String> {
        let config = pill_sync::Config { app_version: Some(app_version.to_owned()), hub_key: ids.hub_key.clone(), hub_e2e_key: ids.e2e_key.clone(), advertised_features, ..pill_sync::Config::default() };
        let feed = Feed::start(config, needs).await?;
        lines.set_feed(&feed);
        let listener = bind(listen).await?;
        let address = listener.local_addr().map_err(|err| err.to_string())?;
        let serving = feed.clone();
        let kept_lines = lines.clone();
        let front = Arc::new(crate::front::Front { app: crate::front::app_dir(), version: app_version.to_owned(), fleet, ids, streams: streams.clone(), gzipped: crate::front::GzipCache::default(), remote_mcp_oauth });
        let answering = Answering::default();
        let answers = answering.clone();
        let kept_vnc = vnc.clone();
        let screens = crate::knocks::Knocks::new("screens not signed in yet", crate::knocks::SCREENS);
        let requests = crate::knocks::Knocks::new("connections for the app's files", crate::knocks::REQUESTS);
        let accepting = tokio::spawn(async move {
            loop {
                match listener.accept().await {
                    Ok((stream, remote)) => {
                        // Before anything is spent on it: closed at once
                        // while too many are open whose sender is not known.
                        let Some((place, mut turn)) = screens.enter(remote.ip()) else { continue };
                        let _ = stream.set_nodelay(true);
                        // A screen gone without a word is found, even
                        // straight to the hub and quiet (`/e2e`).
                        keep_alive(&stream);
                        // A plain request (the app's files, `/healthz`) is
                        // answered beside the feed; a WebSocket handshake
                        // goes to the feed untouched.
                        let (front, feed, lines, direct, answers) = (front.clone(), serving.clone(), lines.clone(), direct.clone(), answers.clone());
                        let (requests, origins, vnc) = (requests.clone(), origins.clone(), vnc.clone());
                        tokio::spawn(async move {
                            let head = tokio::select! {
                                () = turn.is_over() => return,
                                head = crate::front::peek_head(&stream) => head,
                            };
                            let Some(head) = head else { return };
                            // A plain request on a task a stop ends: a
                            // file's bytes are never sent on after it.
                            // Kept open between requests, it is counted
                            // apart from the screens signing in.
                            if !head.is_upgrade() {
                                let knock = match requests.enter(remote.ip()) {
                                    Some(knock) => {
                                        drop(place);
                                        knock
                                    }
                                    // Whoever keeps the hub up asks this, and
                                    // is answered however many files are read.
                                    None if head.path == "/healthz" => (place, turn),
                                    None => return,
                                };
                                return answers.spawn(async move { front.serve(stream, Some(knock)).await });
                            }
                            // Another site's page opens no line here.
                            if !origins.allow(&head).await {
                                let mut stream = stream;
                                let _ = crate::front::take_head(&mut stream).await;
                                return crate::front::respond(&mut stream, 403, "text/plain", &[], crate::origins::REFUSED.as_bytes(), false).await;
                            }
                            // A cloud sandbox screen's VNC: no line, but a
                            // WebSocket of its own, by its ticket, ended by
                            // a stop.
                            if crate::screen_vnc::is_path(&head.path) {
                                let peer = crate::file_stream::peer_taken_on(remote.ip(), stream.local_addr().ok().map(|addr| addr.ip()));
                                // It reads all it is sent as it comes, as an
                                // end-to-end stream does.
                                give_up_unacknowledged(&stream);
                                return answers.spawn(async move { vnc.serve(stream, peer, Some((place, turn))).await });
                            }
                            // A screen's end-to-end stream straight to the
                            // hub: the handshake first, then the feed.
                            if head.path == crate::e2e::PATH {
                                return match direct {
                                    Some(direct) => {
                                        give_up_unacknowledged(&stream);
                                        let serve = move |line, asked, held| match asked {
                                            crate::relay::Asked::Feed => serve_line(feed, lines, Over::Direct(line), Some(remote), Some(held), None),
                                            crate::relay::Asked::ScreenVnc(asked) => answers.spawn(async move { vnc.serve_line(line, asked, Some(held)).await }),
                                        };
                                        direct.serve(stream, remote.ip(), (place, turn), serve).await
                                    }
                                    None => {
                                        let mut stream = stream;
                                        let _ = crate::front::take_head(&mut stream).await;
                                        crate::front::respond(&mut stream, 404, "text/plain", &[], b"", false).await
                                    }
                                };
                            }
                            serve_line(feed, lines, Over::Socket(stream), Some(remote), Some(Box::new(place)), Some(turn));
                        });
                    }
                    Err(err) => {
                        eprintln!("pill-hub: a client's connection was not taken: {err}");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                }
            }
        });
        Ok(Clients { feed, address, accepting, lines: kept_lines, streams, vnc: kept_vnc, answering })
    }

    /// Serves one more client whose messages come whole, over no socket the
    /// hub accepted: a screen's end-to-end stream through the relay
    /// (`crate::relay`). From its first message on, the feed takes it exactly
    /// as it takes a socket. `held` is what it holds until the feed lets it in.
    pub fn serve_channel(&self, line: DirectLine, remote: Option<SocketAddr>, held: Option<Box<dyn pill_sync::Held>>) {
        serve_line(self.feed.clone(), self.lines.clone(), Over::Direct(line), remote, held, None);
    }

    /// Serves a cloud sandbox screen's VNC on a screen's end-to-end stream
    /// through the relay, as [`Clients::serve_channel`] serves the feed.
    pub(crate) fn serve_screen_vnc(&self, line: DirectLine, asked: crate::screen_vnc::LineAsked) {
        let vnc = self.vnc.clone();
        self.answering.spawn(async move { vnc.serve_line(line, asked, None).await });
    }

    /// Where clients dial in.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Stops taking connections and ends the ones there are: every file
    /// stream ticket goes, every plain request being answered ends (a
    /// file's bytes cut off where they were), and every line is told the
    /// hub is stopping through the feed. A line's task, one straight to
    /// the hub (`/e2e`) too, is left to end with it, so the words reach it.
    pub fn stop(&self) {
        self.accepting.abort();
        if let Some(streams) = &self.streams {
            streams.clear();
        }
        self.answering.stop();
        self.lines.stopping();
        self.feed.stop();
    }
}

#[cfg(test)]
mod answering_tests {
    use super::Answering;
    use std::time::Duration;

    /// Waits a moment for `answering` to hold `n`.
    async fn holds(answering: &Answering, n: usize) {
        for _ in 0..200 {
            if answering.len() == n {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(answering.len(), n);
    }

    /// A request answered is let go of as it ends, so many answered hold
    /// nothing; one still being answered is held until a stop aborts it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_request_is_held_while_it_is_answered_and_a_stop_ends_it() {
        let answering = Answering::default();
        for _ in 0..500 {
            answering.spawn(async {});
        }
        holds(&answering, 0).await;
        let ended = answering.held().ended.len();
        assert_eq!(ended, 0, "nothing left of those that ended");

        // Two that wait: held, then ended by a stop (each one's end is seen
        // as its sender is dropped).
        let (tx_a, rx_a) = tokio::sync::oneshot::channel::<()>();
        let (tx_b, rx_b) = tokio::sync::oneshot::channel::<()>();
        answering.spawn(async move {
            let _tx = tx_a;
            std::future::pending::<()>().await
        });
        answering.spawn(async move {
            let _tx = tx_b;
            std::future::pending::<()>().await
        });
        holds(&answering, 2).await;
        answering.stop();
        assert!(tokio::time::timeout(Duration::from_secs(5), rx_a).await.expect("aborted at once").is_err());
        assert!(tokio::time::timeout(Duration::from_secs(5), rx_b).await.expect("aborted at once").is_err());
        assert_eq!(answering.len(), 0);

        // After a stop, nothing more is answered.
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        answering.spawn(async move {
            let _ = tx.send(());
        });
        assert!(tokio::time::timeout(Duration::from_secs(5), rx).await.expect("dropped at once").is_err(), "never ran");
        assert_eq!(answering.len(), 0);
    }
}

#[cfg(test)]
mod tries_tests {
    use super::Tries;

    #[test]
    fn made_up_tokens_through_the_relay_never_keep_a_real_one_out() {
        let tries = Tries::new();
        // Through the relay there is no address: 35 made-up tokens, one try
        // each, fill no shared bucket.
        for n in 0..35 {
            assert!(tries.allow(None, &format!("bogus-{n}")));
        }
        assert!(tries.allow(None, "the-real-token"), "a real token still gets through");
        // Its own token is still bounded.
        for _ in 0..4 {
            assert!(tries.allow(None, "the-real-token"));
        }
        assert!(!tries.allow(None, "the-real-token"), "past five tries of one token");
    }

    #[test]
    fn a_socket_keeps_its_bound_per_address() {
        let tries = Tries::new();
        let from = || Some("192.0.2.7".to_owned());
        for n in 0..30 {
            assert!(tries.allow(from(), &format!("t-{n}")));
        }
        assert!(!tries.allow(from(), "t-new"), "the 31st try from one address in a minute is refused");
        assert!(tries.allow(Some("192.0.2.8".to_owned()), "t-other"), "another address is not");
    }

    fn counted(tries: &Tries) -> usize {
        tries.seen.lock().unwrap().counts.len()
    }

    #[test]
    fn the_default_cap_is_ten_thousand() {
        assert_eq!(super::TRIES_MAX_ENTRIES, 10_000);
        assert_eq!(Tries::new().max_entries, 10_000);
    }

    #[test]
    fn past_the_cap_a_new_token_is_refused_and_nothing_more_is_kept() {
        let tries = Tries::with_max_entries(8);
        let now = std::time::Instant::now();
        for n in 0..8 {
            assert!(tries.allow_at(now, None, &format!("t-{n}")), "token {n} fits under the cap");
        }
        assert_eq!(counted(&tries), 8);
        assert!(!tries.allow_at(now, None, "t-8"), "the ninth new token is refused");
        assert!(!tries.allow_at(now, None, "t-9"));
        assert_eq!(counted(&tries), 8, "a refused try keeps nothing");
    }

    #[test]
    fn a_try_that_would_count_two_new_keys_past_the_cap_keeps_neither() {
        let tries = Tries::with_max_entries(8);
        let now = std::time::Instant::now();
        for n in 0..7 {
            assert!(tries.allow_at(now, None, &format!("t-{n}")));
        }
        // A new address and a new token need two places; one is left.
        assert!(!tries.allow_at(now, Some("192.0.2.7".to_owned()), "t-new"));
        assert_eq!(counted(&tries), 7, "not half counted: neither the address nor the token");
        let seen = tries.seen.lock().unwrap();
        assert!(!seen.counts.contains_key("remote:192.0.2.7") && !seen.counts.contains_key("token:t-new"));
        drop(seen);
        // One new key still fits.
        assert!(tries.allow_at(now, None, "t-7"));
        assert_eq!(counted(&tries), 8);
    }

    #[test]
    fn at_the_cap_those_already_counted_are_still_counted_and_bounded() {
        let tries = Tries::with_max_entries(4);
        let now = std::time::Instant::now();
        let from = || Some("192.0.2.7".to_owned());
        assert!(tries.allow_at(now, from(), "t-0"));
        assert!(tries.allow_at(now, None, "t-1"));
        assert!(tries.allow_at(now, None, "t-2"));
        assert_eq!(counted(&tries), 4, "full");
        // A token already counted goes on to its bound of five, then no.
        for _ in 0..4 {
            assert!(tries.allow_at(now, None, "t-1"));
        }
        assert!(!tries.allow_at(now, None, "t-1"), "past five tries of one token, at the cap as anywhere");
        // An address and token both counted are taken as before.
        assert!(tries.allow_at(now, from(), "t-0"));
        // A counted address with a new token would need a new place.
        assert!(!tries.allow_at(now, from(), "t-new"));
        assert_eq!(counted(&tries), 4);
        let seen = tries.seen.lock().unwrap();
        assert_eq!(seen.counts["token:t-1"].1, 5, "a try past its bound is refused before it is counted");
        assert_eq!(seen.counts["remote:192.0.2.7"].1, 2, "a refused try for a new token does not count against its address");
        assert!(seen.full_said.is_some(), "the cap's refusal was said");
    }

    #[test]
    fn one_address_past_its_bound_cannot_fill_the_table_with_made_up_tokens() {
        let tries = Tries::with_max_entries(100);
        let now = std::time::Instant::now();
        let flood = || Some("192.0.2.66".to_owned());
        // More made-up tokens from one address than the table holds.
        let allowed = (0..250).filter(|n| tries.allow_at(now, flood(), &format!("made-up-{n}"))).count();
        assert_eq!(allowed, 30, "its own bound of 30 a minute");
        assert_eq!(counted(&tries), 1 + 30, "its address and the 30 tokens it was allowed, nothing for the rest");
        // Another screen, through the relay or from elsewhere, still pairs.
        assert!(tries.allow_at(now, None, "the-real-token"), "a relay try still has room");
        assert!(tries.allow_at(now, Some("192.0.2.8".to_owned()), "another-real-token"), "another address still has room");
        assert_eq!(counted(&tries), 31 + 1 + 2);
        assert!(tries.seen.lock().unwrap().full_said.is_none(), "the cap was never reached");
    }

    #[test]
    fn a_token_past_its_bound_is_refused_without_counting_a_new_address_for_it() {
        let tries = Tries::with_max_entries(100);
        let now = std::time::Instant::now();
        for _ in 0..5 {
            assert!(tries.allow_at(now, None, "guessed"));
        }
        // The same token from fresh addresses adds no address entries.
        for n in 0..50 {
            assert!(!tries.allow_at(now, Some(format!("198.51.100.{n}")), "guessed"));
        }
        assert_eq!(counted(&tries), 1, "only the token");
    }

    #[test]
    fn the_cap_is_said_once_a_window_not_once_a_try() {
        let tries = Tries::with_max_entries(2);
        let start = std::time::Instant::now();
        assert!(tries.allow_at(start, None, "a"));
        assert!(tries.allow_at(start, None, "b"));
        assert!(!tries.allow_at(start, None, "c"));
        let first = tries.seen.lock().unwrap().full_said;
        assert_eq!(first, Some(start));
        let later = start + std::time::Duration::from_secs(1);
        assert!(!tries.allow_at(later, None, "d"));
        assert_eq!(tries.seen.lock().unwrap().full_said, Some(start), "not said again within the window");
    }

    #[test]
    fn once_the_window_passes_the_old_are_forgotten_and_new_ones_taken_again() {
        let tries = Tries::with_max_entries(8);
        let start = std::time::Instant::now();
        for n in 0..8 {
            assert!(tries.allow_at(start, None, &format!("t-{n}")));
        }
        assert!(!tries.allow_at(start, None, "late"), "full");
        let just_before = start + tries.window - std::time::Duration::from_millis(1);
        assert!(!tries.allow_at(just_before, None, "late"), "still full a moment before the window passes");
        let after = start + tries.window;
        assert!(tries.allow_at(after, None, "late"), "the window passed: room again");
        assert_eq!(counted(&tries), 1, "only the new one is counted");
    }
}

#[cfg(test)]
pub(crate) use who_tests::workspace_at as workspace_for_tests;

#[cfg(test)]
mod who_tests {
    use super::paired_device;
    use crate::keys::Keys;
    use crate::record::Record;
    use pill_proto::{Device, DeviceId, IdGen, MemberId, Revision};

    pub(super) fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-hub-who-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn device(id: DeviceId, member: MemberId, token: &str, revoked: bool) -> Device {
        Device {
            id,
            name: "A phone".into(),
            public_key: crate::keys::digest(token),
            member: Some(member),
            os: String::new(),
            client: String::new(),
            last_seen: None,
            connected: false,
            revoked,
            push: None,
            node: None,
            paired_by: None,
            rev: Revision::ZERO,
            created_rev: Revision::ZERO,
        }
    }

    #[tokio::test]
    async fn a_record_that_cannot_be_read_is_an_error_never_a_token_that_is_nobodys() {
        let dir = scratch("unreadable");
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let mut ids = IdGen::new();
        let (phone, gone): (DeviceId, DeviceId) = (ids.id(1), ids.id(1));
        let member: MemberId = ids.id(1);
        keys.mirror(&[], &[device(phone, member.clone(), "the-phones-token", false), device(gone, member, "a-revoked-token", true)]);
        let record = Record::stopped();

        // A paired device's token, and a record that cannot be read: an
        // error, never "no paired device's".
        let checked = paired_device(&keys, &record, "the-phones-token").await;
        assert!(matches!(&checked, Err(why) if why.contains("stopped")), "{checked:?}");
        // A token that is no paired device's, or a revoked one's, is known
        // to be so without the record: nobody's, as before.
        assert!(matches!(paired_device(&keys, &record, "not a token").await, Ok(None)));
        assert!(matches!(paired_device(&keys, &record, "a-revoked-token").await, Ok(None)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn devices_never_read_say_nothing_of_a_token_they_do_not_hold() {
        let dir = scratch("never-read");
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let record = Record::stopped();
        assert!(!keys.current());
        // Nothing held, and the record cannot be read to fill it: a token
        // is not known to be nobody's, so it is an error (the device dials
        // again), never `Ok(None)` (the device drops its token).
        let checked = paired_device(&keys, &record, "a-paired-devices-token").await;
        assert!(checked.is_err(), "{checked:?}");
        // Read once, then a read that failed (as a refresh after a pairing
        // can): what is held is no longer current, so the same.
        keys.mirror(&[], &[]);
        assert!(keys.current());
        assert!(crate::mirror(&record, &keys).await.is_err());
        assert!(!keys.current(), "a read that failed leaves what is held stale");
        assert!(paired_device(&keys, &record, "a-paired-devices-token").await.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn hellos_that_find_the_devices_stale_share_one_read() {
        let dir = scratch("one-read");
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        // Any read of this record fails and marks what is held stale, so
        // `current()` staying true proves no read was made.
        let record = Record::stopped();
        keys.mirror(&[], &[]);
        crate::mirror_if_stale(&record, &keys).await;
        assert!(keys.current(), "current: no read on a hello");

        // Stale, and another reader's turn is held: the hello waits for it,
        // and once that read has landed it makes none of its own.
        keys.stale();
        let turn = keys.reading().await;
        tokio::join!(crate::mirror_if_stale(&record, &keys), async {
            tokio::task::yield_now().await;
            keys.mirror(&[], &[]);
            drop(turn);
        });
        assert!(keys.current(), "the hello used the read it waited for");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A record of one workspace, open, its owner, and the transcripts it
    /// reads (kept for as long as the record is).
    pub(super) fn workspace(dir: &std::path::Path) -> (Record, MemberId, crate::transcripts::Transcripts) {
        workspace_at(dir, std::sync::Arc::new(crate::clock::ManualClock::at(1_800_000_000_000)))
    }

    /// [`workspace`], by a clock its caller moves.
    pub(crate) fn workspace_at(dir: &std::path::Path, clock: std::sync::Arc<crate::clock::ManualClock>) -> (Record, MemberId, crate::transcripts::Transcripts) {
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: std::time::Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let outbox = crate::outbox::Outbox::with_bound(64);
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, outbox, tx.clone()).unwrap();
        let record = Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        (record, owner, transcripts)
    }

    #[tokio::test]
    async fn a_device_revoked_in_the_record_is_nobodys_though_the_devices_held_say_it_is_live() {
        use pill_proto::command::{DevicePair, OnDevice};
        use pill_proto::{Actor, Command, Envelope, Output};
        let dir = scratch("revoked-stale");
        let keys = Keys::open(&dir.join("keys.db"), &dir.join("local.key")).unwrap();
        let (record, owner, _transcripts) = workspace(&dir);
        let as_owner = |id: &str, command: Command| Envelope::new(id.to_owned(), Actor::Member { member: owner.clone() }, command);
        let pair = DevicePair { id: None, name: "A phone".into(), public_key: crate::keys::digest("the-phones-token"), node: None };
        let phone = match record.apply(as_owner("pair", Command::DevicePair(pair))).await.unwrap().output {
            Output::Created { row } => DeviceId::parse(&row.id).unwrap(),
            other => panic!("{other:?}"),
        };

        // Never read (or a refresh after the pairing failed): read now, on
        // the hello, and the device is let in.
        assert!(!keys.current());
        let found = paired_device(&keys, &record, "the-phones-token").await.unwrap();
        assert_eq!(found.map(|device| device.id), Some(phone.clone()));
        assert!(keys.current());
        assert!(matches!(paired_device(&keys, &record, "not a token").await, Ok(None)));

        // Revoked in the record with no read after (as when the refresh
        // after a revoke fails): what is held still says live, the record
        // says revoked, and the record is believed.
        record.apply(as_owner("revoke", Command::DeviceRevoke(OnDevice { device: phone.clone() }))).await.unwrap();
        assert!(keys.device(&phone).is_some_and(|held| !held.revoked), "what is held is stale");
        assert!(matches!(paired_device(&keys, &record, "the-phones-token").await, Ok(None)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A revoke that lands while a device's hello is being answered.
#[cfg(test)]
mod hello_and_revoke_tests {
    use super::{paired_device, PairedDevices, Tries, LINE};
    use crate::record::Record;
    use pill_proto::command::{DevicePair, OnDevice};
    use pill_proto::{Actor, Command, DeviceId, Envelope, MemberId, Output};
    use std::sync::Arc;
    use std::time::Duration;

    const PHONE: &str = "the-phones-token";

    /// A hub with a phone and a desk paired, whose clients' feed is up or
    /// not.
    async fn hub(name: &str, feed: bool) -> (std::path::PathBuf, crate::Hub, MemberId, DeviceId) {
        let dir = super::who_tests::scratch(name);
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let mut config = crate::Config::at(&dir);
        config.clients = feed.then(|| "127.0.0.1:0".into());
        config.features_override = Some(pill_proto::features::WEB_TOKEN_HARDENING_FEATURE.into());
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let mut paired = Vec::new();
        for (name, token) in [("Phone", PHONE), ("Desk", "the-desks-token")] {
            let pair = DevicePair { id: None, name: name.into(), public_key: crate::keys::digest(token), node: None };
            let pair = Envelope::new(format!("pair-{name}"), Actor::Member { member: owner.clone() }, Command::DevicePair(pair));
            match hub.record.apply(pair).await.unwrap().output {
                Output::Created { row } => paired.push(DeviceId::parse(&row.id).unwrap()),
                other => panic!("{other:?}"),
            }
        }
        crate::mirror(&hub.record, &hub.keys).await.unwrap();
        (dir, hub, owner, paired.remove(0))
    }

    fn devices(hub: &crate::Hub, record: Record) -> Arc<PairedDevices> {
        Arc::new(PairedDevices { keys: hub.keys.clone(), record, tries: Tries::new(), live_tries: Tries::new(), intake: Arc::new(crate::secret_intake::Intake::new(hub.way.clone())), way: hub.way.clone() })
    }

    /// The second half of a hello, on a line's own task as the feed runs it:
    /// what it answers, and that the task was never ended under it. The
    /// line's number too, for its end.
    async fn admitted(devices: &Arc<PairedDevices>, found: crate::keys::PairedDevice) -> (u64, Result<Option<pill_sync::needs::Who>, String>) {
        let lines = devices.way.lines.clone();
        let line = lines.open();
        let (go, wait) = tokio::sync::oneshot::channel::<()>();
        let devices = devices.clone();
        let task = tokio::spawn(LINE.scope(line, async move {
            let _ = wait.await;
            let answer = devices.admit(PHONE, found).await;
            // Where the feed would now say goodbye: an end set on this task
            // would show here.
            tokio::task::yield_now().await;
            answer
        }));
        lines.serving(line, task.abort_handle());
        let _ = go.send(());
        let answer = tokio::time::timeout(Duration::from_secs(30), task).await.expect("a hello is answered").expect("its task is not ended before it has answered");
        (line, answer)
    }

    /// The device read as live, then revoked, read again into the keys and
    /// its lines cut, and only then the line made its own: let in by nobody,
    /// with nothing left of it, whether or not the feed is up. Another line
    /// of it that came the same way is ended too.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_device_revoked_between_its_check_and_its_line_is_not_let_in() {
        for feed in [false, true] {
            let (dir, hub, owner, phone) = hub(&format!("race-{feed}"), feed).await;
            let (devices, lines) = (devices(&hub, hub.record.clone()), hub.way.lines.clone());
            let found = paired_device(&hub.keys, &hub.record, PHONE).await.unwrap().expect("live as its hello came");

            hub.way.send_now(Actor::Member { member: owner }, None, "device.revoke", serde_json::json!({ "device": phone }), Vec::new()).await.unwrap();
            // Its cut has been and gone, and found no line of it.
            let other = lines.open();
            lines.belongs(other, &phone);

            let (line, answer) = admitted(&devices, found).await;
            assert!(matches!(answer, Ok(None)), "feed {feed}: let in: {:?}", answer.map(|who| who.is_some()));
            assert_eq!(lines.standing(&phone), (false, None), "feed {feed}");
            lines.touch(&phone);
            lines.closed(line);
            {
                let open = lines.held();
                assert!(!open.seen.contains_key(&phone) && open.leaving.is_empty() && open.unwritten.is_empty(), "feed {feed}: something is left of it");
            }
            let end = std::time::Instant::now() + Duration::from_secs(10);
            while lines.held().lines.contains_key(&other) {
                assert!(std::time::Instant::now() < end, "feed {feed}: its other line stays open");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            hub.stop().await;
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// An access token a page was given for its session, its device revoked
    /// before the hello that says it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_device_revoked_between_its_access_token_and_its_hello_is_not_let_in() {
        use pill_sync::needs::Devices as _;
        let (dir, hub, owner, phone) = hub("race-access", false).await;
        let devices = devices(&hub, hub.record.clone());
        let bind = "ab".repeat(32);
        let given = || async {
            let lines = [("Host", "localhost:7420"), ("Origin", "http://localhost:7420"), (crate::device_auth::BIND_HEADER, &bind), (crate::device_auth::TOKEN_HEADER, PHONE)];
            let headers = lines.iter().map(|(n, v)| ((*n).to_owned(), (*v).to_owned())).collect();
            let head = crate::front::Head { method: "POST".into(), path: "/session/start".into(), version: "HTTP/1.1".into(), headers };
            hub.way.device_auth.answer(&head).await.unwrap().body["token"].as_str().expect("an access token").to_owned()
        };
        let (good, late) = (given().await, given().await);
        let says = |token: String| {
            let devices = devices.clone();
            LINE.scope(hub.way.lines.open(), async move { devices.who(token).await })
        };
        assert_eq!(says(good).await.unwrap().expect("let in while it is live").device, Some(phone.to_string()));
        hub.way.send_now(Actor::Member { member: owner }, None, "device.revoke", serde_json::json!({ "device": phone }), Vec::new()).await.unwrap();
        assert!(matches!(says(late).await, Ok(None)));
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The same where the record alone knows of the revoke (the read after
    /// it failed): what is held in memory still says the device is live.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_revoke_the_keys_never_heard_of_lets_no_line_in() {
        let (dir, hub, owner, phone) = hub("race-unread", false).await;
        let (devices, lines) = (devices(&hub, hub.record.clone()), hub.way.lines.clone());
        let found = paired_device(&hub.keys, &hub.record, PHONE).await.unwrap().expect("live as its hello came");
        let revoke = Command::DeviceRevoke(OnDevice { device: phone.clone() });
        hub.record.apply(Envelope::new("revoke".to_owned(), Actor::Member { member: owner }, revoke)).await.unwrap();
        lines.cut(&phone, "this device's access was revoked");
        assert!(hub.keys.current() && hub.keys.device(&phone).is_some_and(|held| !held.revoked), "what is held is stale");
        let (_, answer) = admitted(&devices, found).await;
        assert!(matches!(answer, Ok(None)));
        assert_eq!(lines.standing(&phone), (false, None));
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Its lines cut while the second look is under way, by a revoke or by
    /// another hello of it that found one: not let in, though that look saw
    /// the device as it was before the revoke, and nothing is left of it.
    /// The record here never hears of the revoke, so the look is always such
    /// a one.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_device_cut_while_it_is_checked_again_is_not_let_in() {
        for (feed, by_a_hello) in [(false, false), (true, false), (false, true), (true, true)] {
            let what = format!("feed {feed}, by a hello {by_a_hello}");
            let (dir, hub, _, phone) = hub(&format!("race-cut-{feed}-{by_a_hello}"), feed).await;
            let (devices, lines) = (devices(&hub, hub.record.clone()), hub.way.lines.clone());
            let found = paired_device(&hub.keys, &hub.record, PHONE).await.unwrap().expect("live as its hello came");

            // The second look waits for its turn to read the devices.
            let turn = hub.keys.reading().await;
            hub.keys.stale();
            let line = lines.open();
            // Its task's handle is not kept with the line, so a slow machine
            // never has the cut end it before it has answered.
            let hello = tokio::spawn(LINE.scope(line, async move { devices.admit(PHONE, found).await }));
            let end = std::time::Instant::now() + Duration::from_secs(10);
            while !lines.held().has_line(&phone) {
                assert!(std::time::Instant::now() < end, "{what}: the line is never its own");
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
            if by_a_hello {
                let other = lines.open();
                lines.belongs(other, &phone);
                LINE.sync_scope(other, || lines.cut_others(&phone, "this device's access was revoked"));
                assert!(lines.held().lines.get(&other).is_some_and(|(of, _)| of.is_none()), "{what}: its own line is let go of, not ended");
            } else {
                assert_eq!(lines.cut(&phone, "this device's access was revoked"), 1, "{what}");
            }
            assert!(!hello.is_finished(), "{what}: the second look is under way");
            drop(turn);

            let answer = tokio::time::timeout(Duration::from_secs(30), hello).await.expect("a hello is answered").unwrap();
            assert!(paired_device(&hub.keys, &hub.record, PHONE).await.unwrap().is_some(), "{what}: the look itself finds it live");
            assert!(matches!(answer, Ok(None)), "{what}: let in: {:?}", answer.map(|who| who.is_some()));
            lines.touch(&phone);
            lines.closed(line);
            assert_eq!(lines.standing(&phone), (false, None), "{what}");
            {
                let open = lines.held();
                assert!(!open.seen.contains_key(&phone) && open.leaving.is_empty() && open.unwritten.is_empty(), "{what}: something is left of it");
            }
            hub.stop().await;
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Nobody revoked it: let in, and connected. And a record that cannot be
    /// read for the second look: an error, with that line alone let go of.
    /// The device's other line is not touched; with none, it leaves as it
    /// would by closing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_check_that_fails_lets_go_of_its_own_line_alone() {
        let (dir, hub, _, phone) = hub("race-unreadable", false).await;
        let lines = hub.way.lines.clone();
        lines.leave_grace_for_tests(Duration::from_secs(600));
        let find = || async { paired_device(&hub.keys, &hub.record, PHONE).await.unwrap().expect("live") };
        let (healthy, answer) = admitted(&devices(&hub, hub.record.clone()), find().await).await;
        assert_eq!(answer.unwrap().and_then(|who| who.device).as_deref(), Some(phone.as_str()));
        assert!(lines.standing(&phone).0);

        let unreadable = devices(&hub, Record::stopped());
        let (failed, answer) = admitted(&unreadable, find().await).await;
        assert!(answer.is_err());
        {
            let open = lines.held();
            assert_eq!(open.lines[&healthy].0.as_ref(), Some(&phone), "its other line is still its own");
            assert!(open.lines[&failed].0.is_none() && open.leaving.is_empty());
        }
        lines.closed(failed);
        assert!(lines.held().has_line(&phone));
        assert!(lines.held().leaving.is_empty());

        // Its last line gone, and back within its grace over a record that
        // cannot be read: its grace begins again, and nothing else does.
        lines.closed(healthy);
        let (failed, answer) = admitted(&unreadable, find().await).await;
        assert!(answer.is_err());
        lines.closed(failed);
        {
            let open = lines.held();
            assert!(!open.has_line(&phone) && open.leaving.len() == 1 && open.unwritten.is_empty());
        }
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod sent_tests {
    use super::sent_to_member;
    use serde_json::json;

    #[test]
    fn a_send_to_the_member_reads_as_his_whether_it_says_so_or_names_no_contact() {
        assert!(sent_to_member(&json!({ "channel": "iMessage", "contact": null, "member": true })));
        assert!(sent_to_member(&json!({ "channel": "iMessage", "contact": null })), "an event from before it said");
        assert!(sent_to_member(&json!({ "channel": "iMessage" })), "no contact at all");
        assert!(!sent_to_member(&json!({ "channel": "iMessage", "contact": "ctc_01ARZ3NDEKTSV4RRFFQ69G5FA1", "member": false })));
        assert!(!sent_to_member(&json!({ "channel": "iMessage", "contact": "ctc_01ARZ3NDEKTSV4RRFFQ69G5FA1" })));
    }
}

/// `ThreadPieces::sent_seq`: the newest channel send a turn's end mark
/// says, read from the record the hub keeps.
#[cfg(test)]
mod sent_seq_tests {
    use std::sync::Arc;
    use std::time::Duration;

    use pill_proto::{EventKind, RowKind, RowRef, ThreadId};
    use pill_record::RecordStore;
    use pill_sync::needs::Pieces;
    use serde_json::json;

    use super::ThreadPieces;
    use crate::clock::ManualClock;
    use crate::record::Record;

    /// A send as the record keeps one (`reduce::channel`): on the sending
    /// thread's row, to a contact or to the member.
    fn sent(path: &std::path::Path, thread: &ThreadId, detail: serde_json::Value) {
        let conn = rusqlite::Connection::open(path).unwrap();
        conn.busy_timeout(Duration::from_secs(5)).unwrap();
        conn.execute(
            "INSERT INTO events (rev, at, actor, cause, kind, row_kind, row_id, detail) \
             VALUES (COALESCE((SELECT MAX(rev) FROM events), 0) + 1, 1000, '{\"kind\":\"hub\"}', NULL, ?1, ?2, ?3, ?4)",
            rusqlite::params![EventKind::ChannelSent.as_str(), RowKind::Thread.as_str(), thread.to_string(), detail.to_string()],
        )
        .unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_threads_newest_send_is_said_zero_before_any_and_nothing_when_unreadable() {
        let dir = std::env::temp_dir().join(format!("pill-hub-sent-seq-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(ManualClock::at(1_000));
        let path = dir.join("record.db");
        crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(16), tx.clone()).unwrap();
        let record = Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let pieces = ThreadPieces { transcripts, record: record.clone(), room: 16 };
        let mine: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FB1".parse().unwrap();
        let other: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FB2".parse().unwrap();

        // Never sent: zero, which a client tells apart from unsaid.
        assert_eq!(pieces.sent_seq(&mine).await, Some(0));

        // To a contact, then the member, then files alone to the member:
        // a turn that sends more than once says its last.
        sent(&path, &mine, json!({ "channel": "iMessage", "contact": "ctc_01ARZ3NDEKTSV4RRFFQ69G5FA1", "member": false, "messages": ["On it"], "choices": [], "attachments": [] }));
        let contact_send = pieces.sent_seq(&mine).await.unwrap();
        assert!(contact_send > 0, "a contact send counts");
        sent(&path, &mine, json!({ "channel": "iMessage", "contact": null, "member": true, "messages": ["Booked"], "choices": [], "attachments": [] }));
        let member_send = pieces.sent_seq(&mine).await.unwrap();
        assert!(member_send > contact_send, "a member send counts too");
        sent(&path, &mine, json!({ "channel": "iMessage", "contact": null, "member": true, "messages": [], "choices": [], "attachments": ["brief.png"] }));
        let files = pieces.sent_seq(&mine).await.unwrap();
        assert!(files > member_send, "files alone count");
        // Another thread's sends are its own.
        sent(&path, &other, json!({ "channel": "iMessage", "contact": null, "member": true, "messages": ["Elsewhere"], "choices": [], "attachments": [] }));
        assert_eq!(pieces.sent_seq(&mine).await, Some(files));
        assert!(pieces.sent_seq(&other).await.unwrap() > files);
        // It is the highest of what the client's list of sends holds.
        let row = RowRef::new(RowKind::Thread, mine.to_string());
        let listed = record.read(move |store| store.events_of(&row, EventKind::ChannelSent)).await.unwrap();
        assert_eq!(listed.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![contact_send, member_send, files]);

        // A record that cannot be read says nothing: the client guesses.
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts-2.db"), grouping, crate::outbox::Outbox::with_bound(16), tx).unwrap();
        let unread = ThreadPieces { transcripts, record: Record::stopped(), room: 16 };
        assert_eq!(unread.sent_seq(&mine).await, None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// [`keep_alive`] and [`give_up_unacknowledged`]: what a connection on
/// the clients' address is set to once taken, and one straight to the hub
/// besides.
#[cfg(test)]
mod keep_alive_tests {
    use socket2::SockRef;
    use tokio::net::{TcpListener, TcpStream};

    #[cfg_attr(windows, allow(unused_imports))]
    use super::{give_up_unacknowledged, keep_alive, KEEPALIVE_IDLE, KEEPALIVE_INTERVAL, KEEPALIVE_PROBES};

    async fn taken() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let screen = TcpStream::connect(listener.local_addr().unwrap()).await.unwrap();
        let (taken, _) = listener.accept().await.unwrap();
        (taken, screen)
    }

    #[tokio::test]
    async fn every_taken_connection_gets_the_hubs_keepalive_and_no_user_timeout() {
        let (taken, _screen) = taken().await;
        assert!(!SockRef::from(&taken).keepalive().unwrap(), "no probes before");

        keep_alive(&taken);
        let socket = SockRef::from(&taken);
        assert!(socket.keepalive().unwrap(), "probed while quiet");
        #[cfg(any(target_os = "linux", target_os = "android", target_os = "macos", target_os = "ios", target_os = "freebsd"))]
        {
            assert_eq!(socket.tcp_keepalive_time().unwrap(), KEEPALIVE_IDLE);
            assert_eq!(socket.tcp_keepalive_interval().unwrap(), KEEPALIVE_INTERVAL);
            assert_eq!(socket.tcp_keepalive_retries().unwrap(), KEEPALIVE_PROBES);
        }
        // A paused `<video>` or download keeps its connection: no user
        // timeout on a connection that is not `/e2e`.
        #[cfg(any(target_os = "linux", target_os = "android"))]
        assert_eq!(socket.tcp_user_timeout().unwrap(), None, "a plain request or feed line is never given up on for a shut window");
    }

    #[tokio::test]
    async fn a_screen_straight_to_the_hub_also_gives_up_on_data_never_acknowledged() {
        let (taken, _screen) = taken().await;
        keep_alive(&taken);
        give_up_unacknowledged(&taken);
        let socket = SockRef::from(&taken);
        assert!(socket.keepalive().unwrap(), "still probed while quiet");
        #[cfg(any(target_os = "linux", target_os = "android"))]
        assert_eq!(socket.tcp_user_timeout().unwrap(), Some(super::GONE_AFTER));
    }
}

#[cfg(test)]
mod since_routing_tests {
    use pill_proto::Revision;

    use super::{since_is_short, FAST_SINCE_MAX_REV_GAP};

    /// A delta reads on the short-read readers only when it starts after
    /// revision zero and spans at most [`FAST_SINCE_MAX_REV_GAP`]
    /// revisions; a client ahead of the record (a hub moved back) is short.
    #[test]
    fn only_a_bounded_gap_from_past_zero_is_short() {
        let now = Revision(10_000);
        assert!(!since_is_short(now, Revision::ZERO), "from zero: every row");
        assert!(!since_is_short(Revision::ZERO, Revision::ZERO));
        assert!(since_is_short(now, now), "nothing since");
        assert!(since_is_short(now, Revision(now.0 - 1)));
        assert!(since_is_short(now, Revision(now.0 - FAST_SINCE_MAX_REV_GAP)), "the bound itself");
        assert!(!since_is_short(now, Revision(now.0 - FAST_SINCE_MAX_REV_GAP - 1)), "one past it");
        assert!(!since_is_short(now, Revision(1)), "back after a long time away");
        assert!(since_is_short(now, Revision(now.0 + 5)), "ahead of the record");
        assert!(since_is_short(Revision(3), Revision(1)), "a young record");
    }
}

#[cfg(test)]
mod pairing_id_tests {
    use super::{PairedDevices, Tries};
    use crate::Clock;
    use pill_proto::{Actor, DeviceId, Output};
    use pill_sync::{Devices, PairWaits};
    use std::sync::Arc;

    /// A hub with a pairing link made: the hub, its clock, the paired devices
    /// it pairs by, and the link's token and the hub's key as it names them.
    async fn with_a_link(name: &str) -> (std::path::PathBuf, crate::Hub, Arc<crate::ManualClock>, Arc<PairedDevices>, pill_proto::client::Pair) {
        let dir = std::env::temp_dir().join(format!("pill-hub-{name}-{}-{}", std::process::id(), crate::now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        // A local address for the link to name: the clients' listener, on loopback.
        let mut config = crate::Config::at(&dir);
        config.clients = Some("127.0.0.1:0".into());
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        hub.settle().await;
        let mut tries = 0;
        let link = loop {
            match hub.way.send_now(Actor::Member { member: owner.clone() }, None, "device.pair_link", serde_json::json!({}), Vec::new()).await {
                Ok(link) => break link,
                Err(why) if tries < 50 && format!("{why:?}").contains("no local address yet") => {
                    tries += 1;
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
                Err(why) => panic!("a pairing link: {why:?}"),
            }
        };
        let (token, hub_key) = match &link.output {
            Output::Enrollment { token: Some(token), hub_key: Some(hub_key), .. } => (token.clone(), hub_key.clone()),
            other => panic!("a pairing link: {other:?}"),
        };
        let devices = Arc::new(PairedDevices { keys: hub.keys.clone(), record: hub.record.clone(), tries: Tries::new(), live_tries: Tries::new(), intake: Arc::new(crate::secret_intake::Intake::new(hub.way.clone())), way: hub.way.clone() });
        let pair = pill_proto::client::Pair { token, hub_key: Some(hub_key), name: "A tablet".into(), os: None, client: None };
        (dir, hub, clock, devices, pair)
    }

    /// A screen's pairing request takes its id from the hub's own generator
    /// at the hub's clock ([`crate::way_in::WayIn::fresh_id`]), never a
    /// throwaway one, on the real pairing path: a real link, the real
    /// `PairedDevices::pair`, its id told to the waiting screen bracketed in
    /// one frozen millisecond between two ULIDs the hub made one after the
    /// other, so no id of another generator could fall between them.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_pairing_requests_id_comes_from_the_hubs_generator() {
        let (dir, hub, clock, devices, pair) = with_a_link("pairing-ids").await;
        let before = clock.now();
        let a = hub.way.fresh_ulid();
        let (waits, mut told) = PairWaits::new();
        let pairing = tokio::spawn({
            let devices = devices.clone();
            async move { devices.pair(pair, waits).await }
        });
        let waiting = tokio::time::timeout(std::time::Duration::from_secs(30), told.recv()).await.expect("told it waits in time").expect("told it waits");
        let b = hub.way.fresh_ulid();
        pairing.abort();
        assert_eq!(clock.now(), before, "the same millisecond throughout");
        let request = &waiting.request.as_str()[4..];
        assert!(a.as_str() < request && request < b.as_str(), "a pairing request's id between the hub's: {a}, {}, {b}", waiting.request);
        assert_eq!(waiting.request.made_at(), before, "made at the hub's clock: {}", waiting.request);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A line's place among those not known, taken back already or not: when
    /// it was asked, how many pairing requests there were.
    struct Place {
        free: bool,
        record: crate::record::Record,
        asked: tokio::sync::mpsc::UnboundedSender<usize>,
    }

    impl pill_sync::Held for Place {
        fn let_in(self: Box<Self>) -> bool {
            let requests = tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(self.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)))).unwrap().map_or(0, |ws| ws.pairing_requests.len());
            let _ = self.asked.send(requests);
            self.free
        }
    }

    /// SEC-3A H-3: a line closed to make room for another never takes a
    /// pairing link with it: one given up before its link is spent spends
    /// nothing, and the link then pairs; from then on it is never given up.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_line_is_let_in_before_its_link_is_spent_and_one_given_up_spends_nothing() {
        let (dir, hub, _clock, devices, pair) = with_a_link("pairing-let-in").await;
        let (tx, mut asked) = tokio::sync::mpsc::unbounded_channel();
        let place = |free: bool| -> Option<Box<dyn pill_sync::Held>> { Some(Box::new(Place { free, record: hub.record.clone(), asked: tx.clone() })) };

        let (waits, _told) = PairWaits::held(place(false));
        let given_up = devices.pair(pair.clone(), waits).await.unwrap_err();
        assert_eq!(given_up, super::LINE_GIVEN_UP);
        assert_eq!(asked.recv().await, Some(0));

        // A made-up link is never let in: it stays among those not known.
        let (waits, _told) = PairWaits::held(place(true));
        devices.pair(pill_proto::client::Pair { token: format!("pd_{}", "0".repeat(36)), ..pair.clone() }, waits).await.unwrap_err();
        assert!(asked.try_recv().is_err());

        let (waits, mut told) = PairWaits::held(place(true));
        let pairing = tokio::spawn({
            let devices = devices.clone();
            async move { devices.pair(pair, waits).await }
        });
        tokio::time::timeout(std::time::Duration::from_secs(30), told.recv()).await.expect("told it waits in time").expect("the link was not spent");
        assert_eq!(asked.recv().await, Some(0), "let in before its request was made");
        pairing.abort();
        drop(hub);
        let _ = std::fs::remove_dir_all(&dir);
    }

    async fn request(hub: &crate::Hub) -> Option<pill_proto::PairingRequest> {
        hub.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap().and_then(|ws| ws.pairing_requests.into_iter().last())
    }

    async fn device(hub: &crate::Hub, id: &DeviceId) -> pill_proto::Device {
        let id = id.clone();
        hub.record.read(move |store| store.find::<pill_proto::Device>(id.as_str())).await.unwrap().unwrap()
    }

    async fn owner(hub: &crate::Hub) -> Actor {
        let members = hub.record.read(|store| store.all::<pill_proto::Member>()).await.unwrap();
        Actor::Member { member: members.into_iter().find(|m| m.role == pill_proto::MemberRole::Owner).unwrap().id }
    }

    /// Another device of the owner's, so the one a test pairs is not the last.
    async fn a_desk(hub: &crate::Hub) -> DeviceId {
        another(hub, "desk").await
    }

    /// A device of the owner's paired with no link, called `name`.
    async fn another(hub: &crate::Hub, name: &str) -> DeviceId {
        let pair = pill_proto::command::DevicePair { id: None, name: name.into(), public_key: crate::keys::digest(name), node: None };
        match hub.record.apply(pill_proto::Envelope::new(format!("pair-{name}"), owner(hub).await, pill_proto::Command::DevicePair(pair))).await.unwrap().output {
            Output::Created { row } => DeviceId::parse(&row.id).unwrap(),
            other => panic!("{other:?}"),
        }
    }

    /// A screen called `name` asks to be let in by the link whose token is
    /// `token`, as the record has it, with no screen there to wait.
    async fn asks(hub: &crate::Hub, name: &str, token: &str, review: bool) -> pill_proto::PairingId {
        let request: pill_proto::PairingId = hub.way.fresh_id();
        let asked = pill_proto::command::PairingRequested { request: request.clone(), digest: crate::keys::digest(token), name: name.into(), os: String::new(), client: String::new(), public_key: crate::keys::digest(&format!("the token of {name}")), review };
        hub.record.hub(format!("asks-{name}"), pill_proto::Command::HubPairingRequested(asked)).await.unwrap();
        request
    }

    /// A screen called `name`, let in by a link of its own and approved, that
    /// never connects: its request and its device.
    async fn let_in(hub: &crate::Hub, name: &str) -> (pill_proto::PairingId, DeviceId) {
        let token = format!("the link of {name}");
        let link = pill_proto::command::DevicePairLink { via: Some(pill_proto::Via::Local), replaces: None, digest: crate::keys::digest(&token) };
        hub.record.apply(pill_proto::Envelope::new(format!("link-{name}"), owner(hub).await, pill_proto::Command::DevicePairLink(link))).await.unwrap();
        let request = asks(hub, name, &token, false).await;
        let device = approve(hub, &request).await;
        (request, device)
    }

    /// Every pairing request written as approved by a hub that keeps when a
    /// device was last seen, or by one from before.
    fn tracked(dir: &std::path::Path, tracked: bool) {
        let raw = rusqlite::Connection::open(crate::Config::at(dir).record_path()).unwrap();
        raw.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
        let body: String = raw.query_row("SELECT body FROM r_workspace WHERE id = ?1", [pill_proto::WORKSPACE_KEY], |row| row.get(0)).unwrap();
        let mut body: serde_json::Value = serde_json::from_str(&body).unwrap();
        for request in body["pairing_requests"].as_array_mut().unwrap() {
            let request = request.as_object_mut().unwrap();
            request.remove("claim_tracked");
            if tracked {
                request.insert("claim_tracked".into(), true.into());
            }
        }
        assert_eq!(raw.execute("UPDATE r_workspace SET body = ?1 WHERE id = ?2", [body.to_string(), pill_proto::WORKSPACE_KEY.to_owned()]).unwrap(), 1);
    }

    fn unclaimed(hub: &crate::Hub) -> super::Unclaimed {
        super::Unclaimed::new(hub.record.clone(), hub.keys.clone(), hub.way.lines.clone())
    }

    async fn approve(hub: &crate::Hub, request: &pill_proto::PairingId) -> DeviceId {
        match hub.way.send_now(owner(hub).await, None, "device.approve_pairing", serde_json::json!({ "request": request }), Vec::new()).await.unwrap().output {
            Output::Created { row } => DeviceId::parse(&row.id).unwrap(),
            other => panic!("{other:?}"),
        }
    }

    /// Waits until `so` holds of the record.
    async fn until<F: std::future::Future<Output = bool>>(what: &str, so: impl Fn() -> F) {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !so().await {
            assert!(std::time::Instant::now() < end, "{what}");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    /// A screen that goes while its request is being written: the request is
    /// written all the same, and ends at once, not when its wait is over.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_screen_gone_while_its_request_is_written_leaves_none_waiting() {
        let (dir, hub, _clock, devices, pair) = with_a_link("pairing-dropped-commit").await;
        let (tx, mut asked) = tokio::sync::mpsc::unbounded_channel();
        let place: Box<dyn pill_sync::Held> = Box::new(Place { free: true, record: hub.record.clone(), asked: tx });
        let (waits, mut told) = PairWaits::held(Some(place));
        {
            // Its line is let in just before the request is handed to the
            // record's writer, in the same poll: dropped right after it.
            let mut pairing = devices.pair(pair, waits);
            std::future::poll_fn(|cx| {
                assert!(pairing.as_mut().poll(cx).is_pending());
                match asked.try_recv() {
                    Ok(_) => std::task::Poll::Ready(()),
                    Err(_) => std::task::Poll::Pending,
                }
            })
            .await;
        }
        assert!(told.try_recv().is_err(), "dropped before it was told it waits");
        until("its request still waits", || async { request(&hub).await.is_some_and(|r| r.state == pill_proto::PairingState::Ended) }).await;
        let ws = hub.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap().unwrap();
        assert!(ws.enrollments.iter().all(|e| e.revoked), "and its link with it");
        drop(hub);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A screen that goes as a member approves it, before it is given its
    /// token: the device made for it is revoked, here and in what the hub
    /// holds of its devices.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_screen_gone_as_it_is_approved_leaves_no_device() {
        let (dir, hub, _clock, devices, pair) = with_a_link("pairing-crossed").await;
        let desk = a_desk(&hub).await;
        let (waits, mut told) = PairWaits::new();
        let mut pairing = devices.pair(pair, waits);
        let waiting = tokio::select! {
            answer = &mut pairing => panic!("answered: {:?}", answer.map(|paired| paired.device)),
            waiting = told.recv() => waiting.expect("told it waits"),
        };
        // Approved, with the screen's line not looked at since.
        let orphan = approve(&hub, &waiting.request).await;
        assert!(!device(&hub, &orphan).await.revoked);
        drop(pairing);
        until("its device is still paired", || async { device(&hub, &orphan).await.revoked && hub.keys.device(&orphan).is_none_or(|held| held.revoked) }).await;
        assert!(!device(&hub, &desk).await.revoked);
        drop(hub);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A screen given its token keeps its device; one that has not connected
    /// with it an hour on is revoked at the second look that finds it so, and
    /// one that is connected never is.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_device_that_never_connects_is_revoked_after_an_hour() {
        let (dir, hub, clock, devices, pair) = with_a_link("pairing-unclaimed").await;
        let desk = a_desk(&hub).await;
        let (waits, mut told) = PairWaits::new();
        let pairing = tokio::spawn(async move { devices.pair(pair, waits).await });
        let waiting = tokio::time::timeout(std::time::Duration::from_secs(30), told.recv()).await.expect("told it waits in time").expect("told it waits");
        let phone = approve(&hub, &waiting.request).await;
        let paired = tokio::time::timeout(std::time::Duration::from_secs(30), pairing).await.expect("answered in time").unwrap().unwrap();
        assert_eq!(paired.device, phone);

        let unclaimed = unclaimed(&hub);
        let mut noticed = Default::default();
        clock.advance(pill_proto::PAIRING_UNCLAIMED_MS - 1);
        for _ in 0..2 {
            assert!(unclaimed.sweep(&mut noticed).await.is_empty() && noticed.is_empty(), "within its hour");
        }
        clock.advance(1);
        assert!(unclaimed.sweep(&mut noticed).await.is_empty(), "only noticed");
        assert_eq!(noticed.len(), 1);
        // Connected between the two looks, though the record has not heard.
        let line = hub.way.lines.open();
        hub.way.lines.held().lines.insert(line, (Some(phone.clone()), None));
        assert!(unclaimed.sweep(&mut noticed).await.is_empty() && noticed.is_empty(), "it is connected");
        hub.way.lines.held().lines.remove(&line);

        assert!(unclaimed.sweep(&mut noticed).await.is_empty(), "noticed again");
        assert_eq!(unclaimed.sweep(&mut noticed).await, std::slice::from_ref(&phone));
        assert!(device(&hub, &phone).await.revoked && !device(&hub, &desk).await.revoked);
        assert!(unclaimed.sweep(&mut noticed).await.is_empty() && noticed.is_empty(), "once");
        drop(hub);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A device approved before the hub kept when a device was last seen has
    /// none kept, however often it connected: an upgrade never revokes it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_device_approved_before_its_coming_was_kept_is_never_revoked() {
        let (dir, hub, clock, _devices, _pair) = with_a_link("pairing-from-before").await;
        a_desk(&hub).await;
        let (_, phone) = let_in(&hub, "phone").await;
        tracked(&dir, false);
        clock.advance(2 * pill_proto::PAIRING_UNCLAIMED_MS);
        let (unclaimed, mut noticed) = (unclaimed(&hub), Default::default());
        for _ in 0..3 {
            assert!(unclaimed.sweep(&mut noticed).await.is_empty() && noticed.is_empty());
        }
        let row = device(&hub, &phone).await;
        assert!(!row.revoked && row.last_seen.is_none());
        // The same row, tracked, is due: nothing else kept it.
        tracked(&dir, true);
        assert!(unclaimed.sweep(&mut noticed).await.is_empty());
        assert_eq!(unclaimed.sweep(&mut noticed).await, [phone]);
        drop(hub);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A device that was the last one as it was to be revoked is revoked once
    /// another is paired: the try that was skipped does not stand for the next.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_device_skipped_as_the_last_one_is_revoked_once_it_is_not() {
        let (dir, hub, clock, _devices, _pair) = with_a_link("pairing-last-then-not").await;
        let desk = a_desk(&hub).await;
        let (request, phone) = let_in(&hub, "phone").await;
        clock.advance(pill_proto::PAIRING_UNCLAIMED_MS);
        let (unclaimed, mut noticed) = (unclaimed(&hub), Default::default());
        assert!(unclaimed.sweep(&mut noticed).await.is_empty());
        assert_eq!(unclaimed.due().await.unwrap(), [(request.clone(), phone.clone())]);
        // The other device goes after the phone was found due.
        let revoke = pill_proto::Command::DeviceRevoke(pill_proto::command::OnDevice { device: desk });
        hub.record.apply(pill_proto::Envelope::new("desk-goes", owner(&hub).await, revoke)).await.unwrap();
        assert!(unclaimed.never_came(&request, &phone).await.is_empty());
        assert!(!device(&hub, &phone).await.revoked, "the last one");
        assert!(unclaimed.sweep(&mut noticed).await.is_empty() && noticed.is_empty(), "nor is it due");

        let laptop = another(&hub, "laptop").await;
        assert!(unclaimed.sweep(&mut noticed).await.is_empty());
        assert_eq!(unclaimed.sweep(&mut noticed).await, std::slice::from_ref(&phone));
        assert!(device(&hub, &phone).await.revoked && !device(&hub, &laptop).await.revoked);
        drop(hub);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A device that connects after it was found due, and before it is
    /// revoked, keeps its access though the record has not heard of it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_device_that_connects_as_it_is_to_be_revoked_is_not() {
        let (dir, hub, clock, _devices, _pair) = with_a_link("pairing-just-came").await;
        a_desk(&hub).await;
        let (request, phone) = let_in(&hub, "phone").await;
        clock.advance(pill_proto::PAIRING_UNCLAIMED_MS);
        let unclaimed = unclaimed(&hub);
        assert_eq!(unclaimed.due().await.unwrap(), [(request.clone(), phone.clone())]);
        let line = hub.way.lines.open();
        hub.way.lines.held().lines.insert(line, (Some(phone.clone()), None));
        assert!(unclaimed.never_came(&request, &phone).await.is_empty());
        assert!(!device(&hub, &phone).await.revoked);
        hub.way.lines.held().lines.remove(&line);
        assert_eq!(unclaimed.never_came(&request, &phone).await, [phone]);
        drop(hub);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A reviewer link's screen is never looked for, whatever its request
    /// says: its link ends with every screen it let in.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_reviewer_links_screen_is_never_due() {
        let (dir, hub, clock, _devices, _pair) = with_a_link("pairing-reviewer").await;
        a_desk(&hub).await;
        let link = pill_proto::command::ReviewPairing { digest: Some(crate::keys::digest("the reviewers link")), member: String::new(), days: 30, max_uses: 5 };
        hub.record.hub("review-link", pill_proto::Command::HubReviewPairing(link)).await.unwrap();
        let asked = asks(&hub, "reviewer", "the reviewers link", true).await;
        let held = request(&hub).await.unwrap();
        assert_eq!((&held.id, held.state, held.claim_tracked), (&asked, pill_proto::PairingState::Approved, false));
        tracked(&dir, true);
        clock.advance(2 * pill_proto::PAIRING_UNCLAIMED_MS);
        assert!(unclaimed(&hub).due().await.unwrap().is_empty());
        assert!(!device(&hub, &held.device.unwrap()).await.revoked);
        drop(hub);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two devices that never connected and no other: one is revoked, and the
    /// last stays.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn of_devices_that_never_connected_the_last_one_stays() {
        let (dir, hub, clock, _devices, _pair) = with_a_link("pairing-two-unclaimed").await;
        let (_, phone) = let_in(&hub, "phone").await;
        let (_, tablet) = let_in(&hub, "tablet").await;
        clock.advance(pill_proto::PAIRING_UNCLAIMED_MS);
        let (unclaimed, mut noticed) = (unclaimed(&hub), Default::default());
        let mut revoked = Vec::new();
        for _ in 0..4 {
            revoked.extend(unclaimed.sweep(&mut noticed).await);
        }
        assert_eq!(revoked.len(), 1, "{revoked:?}");
        assert_ne!(device(&hub, &phone).await.revoked, device(&hub, &tablet).await.revoked);
        drop(hub);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A screen told no has nothing left to end: no command is sent for a
    /// request that was denied, ended or dropped. One approved that could not
    /// be given its token still has its device to revoke.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn only_an_approved_screen_with_no_answer_is_ended_as_gone() {
        use pill_proto::PairingState as S;
        let (dir, hub, _clock, _devices, _pair) = with_a_link("pairing-told").await;
        let paired = || pill_proto::client::Paired { device: hub.way.fresh_id(), member: hub.way.fresh_id(), token: String::new(), hub_key: String::new(), hardens: false };
        for (state, answer, ends) in [
            (Some(S::Denied), Err("no".to_owned()), false),
            (Some(S::Ended), Err("no".to_owned()), false),
            (None, Err("no".to_owned()), false),
            (Some(S::Approved), Ok(paired()), false),
            (Some(S::Approved), Err("the record could not be read".to_owned()), true),
        ] {
            let mut abandoned = super::Abandoned { left: Some(unclaimed(&hub)), request: hub.way.fresh_id() };
            let _ = abandoned.told(state, answer);
            assert_eq!(abandoned.left.is_some(), ends, "{state:?}");
            abandoned.keep();
        }
        drop(hub);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod device_seen_tests {
    use super::{Closing, Lines, Open, DEVICE_LEAVE_GRACE, DEVICE_LEAVE_RETRIES, DEVICE_LEAVE_RETRY_AFTER, DEVICE_SEEN_PERSIST_INTERVAL};
    use pill_proto::{DeviceId, IdGen, Millis};
    use std::time::Duration;

    const EVERY: Millis = DEVICE_SEEN_PERSIST_INTERVAL.as_millis() as Millis;

    fn on(open: &mut Open, line: u64, device: &DeviceId) {
        open.lines.insert(line, (Some(device.clone()), None));
    }

    /// While a device stays connected its time moves on in memory at once,
    /// and is written once every [`DEVICE_SEEN_PERSIST_INTERVAL`] at most;
    /// never back, whatever the clock does.
    #[test]
    fn a_device_in_use_is_written_once_every_five_minutes() {
        let (mut open, phone) = (Open::default(), IdGen::new().id::<DeviceId>(1));
        on(&mut open, 1, &phone);
        let came = open.seen(&phone, 1_000, true).expect("a connect is written");
        assert_eq!((came.seen.at, came.seen.force), (1_000, true));
        assert!(open.seen(&phone, 1_000 + EVERY - 1, false).is_none());
        assert_eq!(open.seen[&phone].at, 1_000 + EVERY - 1, "but known here");
        assert!(open.seen(&phone, 500, false).is_none());
        assert_eq!(open.seen[&phone].at, 1_000 + EVERY - 1, "never back");
        let active = open.seen(&phone, 1_000 + EVERY, false).expect("five minutes on");
        assert_eq!((active.seen.at, active.seen.force), (1_000 + EVERY, false));
        assert!(open.seen(&phone, 1_001 + EVERY, false).is_none());
        assert_ne!(came.id, active.id, "each write is its own command");
    }

    /// A device with several lines leaves with the last of them alone, and
    /// a line let go twice (cut, then its task's own end) leaves once.
    #[test]
    fn a_device_leaves_with_its_last_line() {
        let mut ids = IdGen::new();
        let (mut open, phone, desk): (Open, DeviceId, DeviceId) = (Open::default(), ids.id(1), ids.id(1));
        on(&mut open, 1, &phone);
        on(&mut open, 2, &phone);
        on(&mut open, 3, &desk);
        assert!(open.remove(1, 10).is_none() && open.connected(&phone));
        assert_eq!(open.remove(2, 20), Some(phone.clone()), "its last line");
        let left = open.left(&phone).expect("a leave is written");
        assert_eq!((left.seen.device, left.seen.at, left.seen.force), (phone.clone(), 20, true));
        assert!(!open.connected(&phone) && open.connected(&desk));
        assert!(open.remove(2, 30).is_none(), "let go already");
        // A line that never said who it is leaves nobody.
        open.lines.insert(4, (None, None));
        assert!(open.remove(4, 40).is_none());
    }

    /// A clock set back moves neither time back: not what a forced write
    /// says, nor when the next is due.
    #[test]
    fn a_clock_set_back_moves_no_time_of_a_device_back() {
        let (mut open, phone) = (Open::default(), IdGen::new().id::<DeviceId>(1));
        on(&mut open, 1, &phone);
        let late = 10 * EVERY;
        open.seen(&phone, late, true).unwrap();
        let back = open.seen(&phone, EVERY, true).expect("a connect is written, whatever the clock says");
        assert_eq!(back.seen.at, late);
        assert_eq!(open.seen[&phone].persisted_at, Some(late));
        assert!(open.seen(&phone, 2 * EVERY, false).is_none(), "nothing newer to write");
        assert!(open.seen(&phone, late + EVERY - 1, false).is_none());
        assert_eq!(open.seen(&phone, late + EVERY, false).unwrap().seen.at, late + EVERY);
    }

    /// Waits until `phone` is no longer connected.
    async fn gone(lines: &Lines, phone: &DeviceId) {
        let end = std::time::Instant::now() + Duration::from_secs(10);
        while lines.standing(phone).0 {
            assert!(std::time::Instant::now() < end, "it never left");
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    /// A page loaded again is back within the grace: connected throughout,
    /// and the wait of the leave it called off ends no later one.
    #[tokio::test(start_paused = true)]
    async fn a_device_back_within_the_grace_never_left() {
        let (lines, phone) = (Lines::default(), IdGen::new().id::<DeviceId>(1));
        let come = || {
            let line = lines.open();
            lines.belongs(line, &phone);
            line
        };
        let first = come();
        lines.closed(first);
        assert!(lines.standing(&phone).0 && lines.count() == 0, "still connected, with no line");
        let at = lines.standing(&phone).1;
        lines.touch(&phone);
        assert_eq!(lines.standing(&phone).1, at, "a late word of it moves nothing on");
        tokio::time::sleep(DEVICE_LEAVE_GRACE - Duration::from_millis(100)).await;
        let second = come();
        assert!(lines.held().leaving.is_empty());
        // Closed again just before the first leave's wait would have ended.
        lines.closed(second);
        tokio::time::sleep(DEVICE_LEAVE_GRACE - Duration::from_millis(100)).await;
        assert!(lines.standing(&phone).0, "the second leave has its own grace");
        lines.stayed_away(&phone, 1);
        assert!(lines.standing(&phone).0, "a wait that ends late ends no newer leave");
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!lines.standing(&phone).0 && lines.held().leaving.is_empty());
    }

    /// A stop waits out no grace: whoever is leaving has left, and whoever
    /// leaves after it leaves at once.
    #[tokio::test]
    async fn a_stop_ends_every_grace() {
        let mut ids = IdGen::new();
        let (lines, phone, desk): (Lines, DeviceId, DeviceId) = (Lines::default(), ids.id(1), ids.id(1));
        let (one, two) = (lines.open(), lines.open());
        lines.belongs(one, &phone);
        lines.belongs(two, &desk);
        lines.closed(one);
        assert!(lines.standing(&phone).0);
        lines.stopping();
        assert!(!lines.standing(&phone).0 && lines.standing(&desk).0);
        lines.closed(two);
        assert!(!lines.standing(&desk).0 && lines.held().leaving.is_empty());
    }

    /// Nothing is kept of a device cut, with a line open or within its
    /// grace, and its line's own end does not bring it back.
    #[tokio::test]
    async fn a_device_cut_is_let_go_of() {
        let (lines, phone) = (Lines::default(), IdGen::new().id::<DeviceId>(1));
        let line = lines.open();
        lines.belongs(line, &phone);
        lines.closed(line);
        assert!(lines.standing(&phone).0);
        assert_eq!(lines.cut(&phone, "its access was revoked"), 0, "it had no line, only its grace");
        assert_eq!(lines.standing(&phone), (false, None));
        let line = lines.open();
        lines.belongs(line, &phone);
        assert_eq!(lines.held().forget(&phone), vec![line], "its line, open until the feed has said goodbye");
        lines.touch(&phone);
        lines.closed(line);
        let open = lines.held();
        assert!(open.seen.is_empty() && open.leaving.is_empty() && open.lines.is_empty());
    }

    /// A write the record refuses or cannot keep was never made: the next
    /// word of the device is written, not held back for five minutes.
    #[tokio::test]
    async fn a_time_the_record_did_not_take_is_due_again() {
        let (lines, phone) = (Lines::default(), IdGen::new().id::<DeviceId>(1));
        lines.keep_seen(crate::record::Record::stopped());
        lines.belongs(lines.open(), &phone);
        let end = std::time::Instant::now() + Duration::from_secs(10);
        while lines.held().seen[&phone].persisted_at.is_some() {
            assert!(std::time::Instant::now() < end, "a failed write is still taken as made");
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        // One that failed after a newer was handed on changes nothing.
        let mut open = lines.held();
        let newer = open.seen(&phone, 2_000_000_000_000, false).expect("due at once").seen.at;
        drop(open);
        lines.wrote_seen(&phone, newer - 1, 0, Err(pill_proto::Rejected::Failed { error: "the disk is full".into() }));
        assert_eq!(lines.held().seen[&phone].persisted_at, Some(newer));
        lines.wrote_seen(&phone, newer, 0, Err(pill_proto::Rejected::Failed { error: "the disk is full".into() }));
        assert_eq!(lines.held().seen[&phone].persisted_at, None);
        assert!(lines.held().unwritten.is_empty(), "it is connected: its next word is written");
    }

    /// `phone` came and went over `lines`, whose record keeps nothing, and
    /// its leave failed to be written: it waits to be written again.
    async fn left_unwritten(lines: &Lines, phone: &DeviceId) {
        lines.keep_seen(crate::record::Record::stopped());
        let line = lines.open();
        lines.belongs(line, phone);
        lines.closed(line);
        waits_to_be_written(lines, phone).await;
        assert!(!lines.standing(phone).0, "it has left all the same");
    }

    /// Waits until `phone`'s leave is to be written again.
    async fn waits_to_be_written(lines: &Lines, phone: &DeviceId) {
        let end = std::time::Instant::now() + Duration::from_secs(10);
        while !lines.held().unwritten.contains_key(phone) {
            assert!(std::time::Instant::now() < end, "its leave is not to be written again");
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    /// A leave the record cannot keep is written again, each wait twice the
    /// one before, and given up after [`DEVICE_LEAVE_RETRIES`]: nothing is
    /// left waiting, and the device's next word is due at once.
    #[tokio::test(start_paused = true)]
    async fn a_leave_the_record_never_keeps_is_given_up() {
        let (lines, phone) = (Lines::default(), IdGen::new().id::<DeviceId>(1));
        let began = tokio::time::Instant::now();
        left_unwritten(&lines, &phone).await;
        // Each wait to write it again, and when it began.
        let mut waits = vec![(lines.held().unwritten[&phone].leave, began.elapsed())];
        while tokio::time::Instant::now() < began + Duration::from_secs(120) {
            tokio::time::sleep(Duration::from_millis(2)).await;
            let open = lines.held();
            assert!(open.unwritten.len() <= 1);
            if let Some(next) = open.unwritten.get(&phone).filter(|next| next.leave != waits.last().unwrap().0) {
                waits.push((next.leave, began.elapsed()));
            }
        }
        assert_eq!(waits.len(), DEVICE_LEAVE_RETRIES as usize, "one wait for each try: {waits:?}");
        for (n, pair) in waits.windows(2).enumerate() {
            let (waited, meant) = (pair[1].1 - pair[0].1, DEVICE_LEAVE_RETRY_AFTER * 2u32.pow(n as u32));
            assert!(waited >= meant - Duration::from_millis(10) && waited <= meant + Duration::from_millis(50), "{n}: {waited:?}, not {meant:?}");
        }
        let open = lines.held();
        assert!(open.unwritten.is_empty() && open.leaving.is_empty() && !open.connected(&phone));
        assert_eq!(open.seen[&phone].persisted_at, None);
    }

    /// Back, signed out, or the hub stopping: a leave to be written again is
    /// called off, its task ended, and a wait that ends all the same writes
    /// nothing.
    #[tokio::test]
    async fn a_leave_to_be_written_again_is_called_off() {
        type Ends = fn(&Lines, &DeviceId);
        let ends: [(&str, Ends); 3] = [
            ("back", |lines, phone| lines.belongs(lines.open(), phone)),
            ("signed out", |lines, phone| {
                lines.cut(phone, "its access was revoked");
            }),
            ("stopping", |lines, _| lines.stopping()),
        ];
        for (what, end) in ends {
            let (lines, phone) = (Lines::default(), IdGen::new().id::<DeviceId>(1));
            lines.leave_grace_for_tests(Duration::from_millis(1));
            // Far longer than the test: it is never written by waiting.
            lines.leave_retry_for_tests(Duration::from_secs(600));
            left_unwritten(&lines, &phone).await;
            let (leave, wait) = {
                let open = lines.held();
                let unwritten = &open.unwritten[&phone];
                (unwritten.leave, unwritten.wait.clone())
            };
            end(&lines, &phone);
            assert!(lines.held().unwritten.is_empty(), "{what}: still to be written");
            let by = std::time::Instant::now() + Duration::from_secs(10);
            while !wait.is_finished() {
                assert!(std::time::Instant::now() < by, "{what}: its wait goes on");
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
            // The wait had ended just before it was called off.
            let before = lines.held().seen.get(&phone).map(|seen| (seen.at, seen.persisted_at));
            lines.leave_again(&phone, leave, 1);
            let open = lines.held();
            assert_eq!(open.seen.get(&phone).map(|seen| (seen.at, seen.persisted_at)), before, "{what}: written again");
            assert!(open.unwritten.is_empty(), "{what}");
            assert_eq!(open.connected(&phone), what == "back", "{what}");
        }
    }

    /// A failed leave is written again only where nothing else will say it:
    /// never one a freeze refused, nor on a hub that is stopping, nor one a
    /// newer time was handed on after, nor of a device signed out since.
    #[tokio::test]
    async fn a_leave_something_else_says_is_not_written_again() {
        let full = || Err(pill_proto::Rejected::Failed { error: "the disk is full".into() });
        let left = || {
            let (lines, phone) = (Lines::default(), IdGen::new().id::<DeviceId>(1));
            lines.keep_seen(crate::record::Record::stopped());
            // Handed on, its outcome yet to come.
            let at = lines.held().seen(&phone, 1_000, true).unwrap().seen.at;
            (lines, phone, at)
        };
        let (lines, phone, at) = left();
        lines.wrote_seen(&phone, at, 0, Err(crate::record::frozen_out()));
        assert!(lines.held().unwritten.is_empty(), "said as it thaws");
        assert_eq!(lines.held().seen[&phone].persisted_at, None);
        let (lines, phone, at) = left();
        lines.stopping();
        lines.wrote_seen(&phone, at, 0, full());
        assert!(lines.held().unwritten.is_empty(), "stopping");
        let (lines, phone, at) = left();
        lines.held().seen(&phone, at + 1, true).unwrap();
        lines.wrote_seen(&phone, at, 0, full());
        assert!(lines.held().unwritten.is_empty(), "a newer one says it");
        let (lines, phone, at) = left();
        lines.cut(&phone, "its access was revoked");
        lines.wrote_seen(&phone, at, 0, full());
        assert!(lines.held().unwritten.is_empty(), "signed out");
        assert!(lines.held().seen.is_empty(), "signed out");
        // None of those: written again, one wait however often it is said.
        let (lines, phone, at) = left();
        lines.wrote_seen(&phone, at, 0, full());
        let first = lines.held().unwritten[&phone].wait.clone();
        lines.held().seen(&phone, at, true).unwrap();
        lines.wrote_seen(&phone, at, 0, full());
        assert_eq!(lines.held().unwritten.len(), 1);
        while !first.is_finished() {
            tokio::task::yield_now().await;
        }
    }

    /// A hub a move left behind writes no leave again: neither one that was
    /// waiting as it was demoted, nor one that fails after.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_leave_is_not_written_again_on_a_hub_left_behind() {
        use pill_proto::{Actor, Command, Envelope};
        let full = || Err(pill_proto::Rejected::Failed { error: "the disk is full".into() });
        let dir = super::who_tests::scratch("leave-demoted");
        let (record, owner, _transcripts) = super::who_tests::workspace(&dir);
        let (lines, phone) = (Lines::default(), IdGen::new().id::<DeviceId>(1));
        lines.keep_seen(record.clone());
        // Far longer than the test: it is never written by waiting.
        lines.leave_retry_for_tests(Duration::from_secs(600));
        let at = lines.held().seen(&phone, 1_000, true).unwrap().seen.at;
        lines.wrote_seen(&phone, at, 0, full());
        let leave = lines.held().unwritten[&phone].leave;

        let start: Command = serde_json::from_value(serde_json::json!({ "name": "workspace.move_hub", "args": { "dest": { "kind": "new", "mode": "standalone" }, "digest": format!("sha256:{}", "ab".repeat(32)) } })).unwrap();
        record.apply(Envelope::new("move".to_owned(), Actor::Member { member: owner }, start)).await.unwrap();
        let demoted = Command::HubDemoted(pill_proto::command::HubDemoted { to: "a new machine".into(), export_id: "e1".into() });
        record.hub("demoted:e1", demoted).await.unwrap();
        assert!(record.is_demoted());

        lines.leave_again(&phone, leave, 1);
        assert_eq!(lines.held().seen[&phone].persisted_at, None, "taken as written again");
        assert!(lines.held().unwritten.is_empty(), "nothing waits any more");
        let at = lines.held().seen(&phone, at, true).unwrap().seen.at;
        lines.wrote_seen(&phone, at, 0, full());
        assert!(lines.held().unwritten.is_empty(), "waits to be written again");
        drop(record);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The record's disk full as a device leaves, and room on it again a
    /// moment later: the leave is kept, at the time its line closed, though
    /// the device never says another word.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_leave_is_kept_once_the_record_can() {
        use pill_proto::command::DevicePair;
        use pill_proto::{Actor, Command, Device, Envelope, Output};
        let dir = super::who_tests::scratch("leave-again");
        let (record, owner, _transcripts) = super::who_tests::workspace(&dir);
        let pair = DevicePair { id: None, name: "A phone".into(), public_key: crate::keys::digest("the-phones-token"), node: None };
        let phone = match record.apply(Envelope::new("pair".to_owned(), Actor::Member { member: owner }, Command::DevicePair(pair))).await.unwrap().output {
            Output::Created { row } => DeviceId::parse(&row.id).unwrap(),
            other => panic!("{other:?}"),
        };
        let kept = || async {
            let id = phone.clone();
            record.read(move |store| store.find::<Device>(id.as_str())).await.unwrap().expect("the device's row")
        };
        let disk = rusqlite::Connection::open(dir.join("record.db")).unwrap();
        disk.busy_timeout(Duration::from_secs(10)).unwrap();
        disk.execute_batch(
            "CREATE TRIGGER full_on_insert BEFORE INSERT ON r_device BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;\
             CREATE TRIGGER full_on_update BEFORE UPDATE ON r_device BEGIN SELECT RAISE(ABORT, 'the disk is full'); END;",
        )
        .unwrap();

        let lines = Lines::default();
        lines.keep_seen(record.clone());
        lines.leave_grace_for_tests(Duration::from_millis(1));
        lines.leave_retry_for_tests(Duration::from_millis(200));
        let line = lines.open();
        lines.belongs(line, &phone);
        // Its connect has failed before it leaves: what is written again
        // below is the leave.
        let end = std::time::Instant::now() + Duration::from_secs(10);
        while lines.held().seen[&phone].persisted_at.is_some() {
            assert!(std::time::Instant::now() < end, "the disk is not full");
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        lines.closed(line);
        waits_to_be_written(&lines, &phone).await;
        assert_eq!(kept().await.last_seen, None, "nothing of it was kept");
        disk.execute_batch("DROP TRIGGER full_on_insert; DROP TRIGGER full_on_update;").unwrap();

        let end = std::time::Instant::now() + Duration::from_secs(20);
        while kept().await.last_seen.is_none() {
            assert!(std::time::Instant::now() < end, "its leave was never kept");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!((kept().await.last_seen, lines.standing(&phone)), (Some(record.now()), (false, Some(record.now()))));
        assert!(lines.held().unwritten.is_empty(), "written: nothing more waits");
        drop(disk);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A device cut is no longer connected, and one with no line is not
    /// moved on by a late word of it.
    #[test]
    fn a_device_cut_is_gone_and_a_late_word_of_it_changes_nothing() {
        let (lines, phone) = (Lines::default(), IdGen::new().id::<DeviceId>(1));
        lines.touch(&phone);
        assert_eq!(lines.standing(&phone), (false, None));
        let (one, two) = (lines.open(), lines.open());
        lines.belongs(one, &phone);
        lines.belongs(two, &phone);
        assert!(lines.standing(&phone).0);
        assert_eq!(lines.cut(&phone, "its access was revoked"), 2);
        assert_eq!(lines.standing(&phone), (false, None));
        lines.touch(&phone);
        assert_eq!(lines.standing(&phone), (false, None));
    }

    /// A line whose task panics, or is ended before it says anything, lets
    /// its device go as one served to its end does.
    #[tokio::test]
    async fn a_line_whose_task_dies_leaves_no_device_connected() {
        let (lines, phone) = (Lines::default(), IdGen::new().id::<DeviceId>(1));
        lines.leave_grace_for_tests(Duration::from_millis(5));
        let closing = |lines: &Lines| {
            let line = lines.open();
            lines.belongs(line, &phone);
            Closing { lines: lines.clone(), line }
        };
        let held = closing(&lines);
        assert!(lines.standing(&phone).0);
        let died = tokio::spawn(async move {
            let _closing = held;
            panic!("a line's task");
        });
        assert!(died.await.unwrap_err().is_panic());
        gone(&lines, &phone).await;
        let held = closing(&lines);
        let ended = tokio::spawn(async move {
            let _closing = held;
            std::future::pending::<()>().await;
        });
        ended.abort();
        assert!(ended.await.unwrap_err().is_cancelled());
        gone(&lines, &phone).await;
        assert_eq!(lines.count(), 0);
    }

    /// A row of a device signed out is as the record has it, whatever its
    /// line still says in the moment before it is cut.
    #[test]
    fn a_revoked_device_is_told_as_the_record_has_it() {
        let (lines, phone) = (Lines::default(), IdGen::new().id::<DeviceId>(1));
        lines.belongs(lines.open(), &phone);
        let row = |revoked: bool| {
            let row = serde_json::json!({ "id": phone, "name": "Phone", "public_key": "sha256:00", "last_seen": 5, "revoked": revoked, "rev": 1, "created_rev": 1 });
            lines.current_device(serde_json::from_value(row).unwrap())
        };
        let (held, gone) = (row(false), row(true));
        assert!(held.connected && held.last_seen > Some(5));
        assert_eq!((gone.connected, gone.last_seen), (false, Some(5)));
    }
}
