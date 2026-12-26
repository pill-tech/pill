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

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pill_proto::wire::{ActionDetail, EntryFrame};
use pill_proto::{AnyRow, Applied, Change, Device, DeviceId, Envelope, Member, ProjectId, Rejected, Revision, SyncCollection, ThreadId};
use pill_record::RecordStore;
use pill_sync::needs::{Commands, Devices, Fut, Listening, Needs, Pieces, Rows, Since, Who, Whole};
use pill_sync::Feed;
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

impl RecordRows {
    /// Refused unless `member` is the workspace's owner, not revoked.
    async fn owner_only(&self, member: &pill_proto::MemberId) -> Result<(), String> {
        let id = member.clone();
        let row = self.record.read(move |store| store.find::<pill_proto::Member>(id.as_str())).await.map_err(|err| err.to_string())?;
        if row.is_some_and(|row| row.role == pill_proto::MemberRole::Owner && !row.revoked) {
            Ok(())
        } else {
            Err(TERMINAL_OWNER_ONLY.into())
        }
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
            Ok(Whole { rev, rows: rows.into_iter().map(|row| self.transcripts.current(row)).collect() })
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
                    Change::Put { row } => Change::Put { row: self.transcripts.current(row) },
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

    fn files(&self, wanted: pill_proto::client::Wanted) -> Fut<'_, Result<pill_sync::Read, String>> {
        Box::pin(async move { self.files.read(&self.record, wanted).await })
    }

    fn ask(&self, member: pill_proto::MemberId, req: u64, wanted: pill_proto::client::Wanted) -> Fut<'_, Result<pill_proto::client::FeedFrame, String>> {
        use pill_proto::client::{ChangesGot, ChannelSentGot, FeedFrame, FoundGot, SentOnChannel, SinceSeenGot, Wanted};
        Box::pin(async move {
            match wanted {
                Wanted::Found { node, folders, fresh } => {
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
                    let node = self.transcripts.view(&thread).and_then(|view| view.runner()).ok_or_else(|| format!("thread {thread} is on no machine yet"))?;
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
                // A harness's own account on the member's machines: the
                // member's alone (a client's line is always a member's),
                // passed through and kept nowhere.
                Wanted::HarnessSignIn { node, harness, action } => {
                    // Refused on a machine while the hub holds the account.
                    let id = pill_proto::api::harness_id(&harness);
                    let hub_holds = match self.record.read(|store| store.all::<pill_proto::Account>()).await {
                        Ok(accounts) => crate::files::hub_holds_sign_in(&id, &accounts),
                        Err(err) => return Err(format!("the record could not be read: {err}")),
                    };
                    let (harness, nodes) = self.files.harness_sign_in(&harness, node.as_ref(), action, hub_holds, None).await?;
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
                Wanted::IntegrationSessionFrames { session_id, limit, refresh_live_url } => {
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
            // A standalone terminal on one of the member's machines or
            // sandboxes ([`crate::terminals`]): a shell there is the
            // owner's alone.
            Wanted::TerminalOpen { node, cwd, cols, rows, shell } => Box::pin(async move {
                self.owner_only(&member).await?;
                // A sandbox asleep, or going to sleep with its link still
                // up, takes none; one that runs is used from now.
                if let Some(links) = self.places.sandbox_links.get() {
                    links.terminal_opening(&node)?;
                }
                self.files.terminals().open(req, pill_proto::terminal::TerminalOpenReq { node, cwd, cols, rows, shell }).await
            }),
            Wanted::TerminalList { node } => Box::pin(async move {
                self.owner_only(&member).await?;
                self.files.terminals().list(req, node).await
            }),
            Wanted::TerminalSubscribe { node, terminal_id, after_seq } => Box::pin(async move {
                if let Err(why) = self.owner_only(&member).await {
                    self.files.terminals().arrival_refused(line, req);
                    return Err(why);
                }
                self.files.terminals().subscribe(line, req, node, terminal_id, after_seq).await
            }),
            Wanted::TerminalStatus { node, terminal_id } => Box::pin(async move {
                self.owner_only(&member).await?;
                self.files.terminals().status(req, node, terminal_id).await
            }),
            Wanted::TerminalClose { node, terminal_id } => Box::pin(async move {
                self.owner_only(&member).await?;
                self.files.terminals().close(req, node, terminal_id).await
            }),
            // Typing, a resize, an unsubscribe: from a line that subscribed
            // (as the owner) alone. Taken at once when they come
            // ([`Rows::ask_now`](pill_sync::Rows::ask_now)); here only on
            // the way any read goes.
            wanted @ (Wanted::TerminalInput { .. } | Wanted::TerminalResize { .. } | Wanted::TerminalUnsubscribe { .. }) => {
                let answer = self.files.terminals().now(line, req, &wanted).unwrap_or_else(|| Err("this hub does not answer that".into()));
                Box::pin(async move { answer })
            }
            wanted => self.ask(member, req, wanted),
        }
    }

    fn ask_now(&self, line: u64, member: &pill_proto::MemberId, req: u64, wanted: &pill_proto::client::Wanted) -> Option<Result<pill_proto::client::FeedFrame, String>> {
        let _ = member;
        self.files.terminals().now(line, req, wanted)
    }

    fn arrived(&self, line: u64, member: &pill_proto::MemberId, req: u64, wanted: &pill_proto::client::Wanted) {
        let _ = member;
        self.files.terminals().arrived(line, req, wanted);
    }

    fn line_closed(&self, line: u64) {
        self.places.dictation.streams().line_closed(line);
        self.files.terminals().line_closed(line);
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
    /// the thread the hub has taken.
    async fn read<T: Send + 'static>(
        &self,
        thread: &ThreadId,
        read: impl FnOnce(&Transcripts) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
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
        let (last, pieces) = self.transcripts.listen(thread, self.room);
        Listening { last, pieces }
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
/// owner's own that lets streams open without limit) can fill it, and
/// until the window passes no new screen can pair, though every paired
/// device still connects as it always does. The hub says so in its log, at
/// most once a window.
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
                eprintln!("pill-hub: pairing tries are counted for {} addresses and tokens, the most kept at once; new pairing tries are refused until older ones are a minute old (said at most once a minute)", counts.len());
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
    feed: Arc<std::sync::OnceLock<Feed>>,
    /// The hub's notifications, once started: told what a device's line
    /// says of them (in use, push registration).
    notifications: Arc<std::sync::OnceLock<Arc<crate::notifications::Notifications>>>,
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

#[derive(Default)]
struct Open {
    next: u64,
    lines: HashMap<u64, (Option<DeviceId>, Option<AbortHandle>)>,
}

impl Lines {
    /// A frame for one member's devices alone, those connected now.
    /// Returns how many lines it went to: none before the feed is up.
    pub fn to_member(&self, member: &pill_proto::MemberId, frame: &pill_proto::client::FeedFrame) -> usize {
        self.feed.get().map_or(0, |feed| feed.to_member(member, frame))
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
        self.feed.get().map_or_else(Vec::new, |feed| feed.to_member_with(member, feature, allow, frame))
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
    pub fn set_notifications(&self, notifications: Arc<crate::notifications::Notifications>) {
        let _ = self.notifications.set(notifications);
    }

    /// The hub's notifications, once started.
    pub fn notifications(&self) -> Option<Arc<crate::notifications::Notifications>> {
        self.notifications.get().cloned()
    }

    /// One live picture of the desktop a thread drives, for the lines that
    /// have that thread open and no other. Kept nowhere. Returns how many
    /// lines it went to: none before the feed is up.
    /// Whether a client has `thread` open now.
    pub fn watching(&self, thread: &pill_proto::ThreadId) -> bool {
        self.feed.get().is_some_and(|feed| feed.watching(thread))
    }

    pub fn cua_pip(&self, frame: &pill_proto::cua::CuaPipFrameEvent) -> usize {
        self.feed.get().map_or(0, |feed| feed.cua_pip(frame))
    }

    /// A frame for each of `lines` alone, kept nowhere: a terminal's events
    /// to the lines that watch it ([`crate::terminals`]). Each line is
    /// [`pill_sync::LinePush::Gone`] before the feed is up.
    pub fn to_lines(&self, lines: &[u64], frame: &pill_proto::client::FeedFrame, bounded: bool) -> Vec<(u64, pill_sync::LinePush)> {
        match self.feed.get() {
            Some(feed) => feed.to_lines(lines, frame, bounded),
            None => lines.iter().map(|line| (*line, pill_sync::LinePush::Gone)).collect(),
        }
    }

    /// A terminal's output for `line` alone, waiting `wait` at most for the
    /// room it lacks ([`pill_sync::Feed::to_line_wait`]): a replay pushed
    /// with backpressure.
    pub async fn to_line_wait(&self, line: u64, frame: &pill_proto::client::FeedFrame, wait: std::time::Duration, still: &(dyn Fn() -> bool + Send + Sync)) -> pill_sync::LinePush {
        match self.feed.get() {
            Some(feed) => feed.to_line_wait(line, frame, wait, still).await,
            None => pill_sync::LinePush::Gone,
        }
    }

    /// One live frame of a metered integration session (NI-P4), for the
    /// lines that have its thread open and no other. Kept nowhere here.
    /// Returns how many lines it went to.
    pub fn integration_pip(&self, frame: &pill_proto::IntegrationPipFrameEvent) -> usize {
        self.feed.get().map_or(0, |feed| feed.integration_pip(frame))
    }

    /// A running cloud browser's whole live view, as it arrives or changes
    /// (NI-P4), for the lines that have its thread open and no other. Kept
    /// nowhere here. Returns how many lines it went to.
    pub fn integration_session_live_url(&self, event: &pill_proto::IntegrationSessionLiveUrlEvent) -> usize {
        self.feed.get().map_or(0, |feed| feed.integration_session_live_url(event))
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

    fn closed(&self, line: u64) {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner).lines.remove(&line);
    }

    /// The line the calling task serves belongs to `device`.
    fn of(&self, device: &DeviceId) {
        let Ok(line) = LINE.try_with(|line| *line) else { return };
        let mut open = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(entry) = open.lines.get_mut(&line) {
            entry.0 = Some(device.clone());
        }
    }

    /// Closes every line of a device, saying why: the feed sends each
    /// `bye` with the reason and a close of 4001. A line still open a second
    /// later has its task ended. Gives how many lines the device had.
    pub fn cut(&self, device: &DeviceId, reason: &str) -> usize {
        let of_device = |open: &Open| -> Vec<u64> {
            open.lines.iter().filter(|(_, (of, _))| of.as_ref() == Some(device)).map(|(line, _)| *line).collect()
        };
        let lines = of_device(&self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        if lines.is_empty() {
            return 0;
        }
        let count = lines.len();
        let told = self.feed.get().map(|feed| feed.revoke(device.as_str(), reason));
        let inner = self.inner.clone();
        let end = move || {
            let mut open = inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for line in &lines {
                if let Some((_, Some(task))) = open.lines.remove(line) {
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
    fn feed(&self, feed: Feed) {
        let _ = self.feed.set(feed);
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

/// A pairing request the screen left before it was answered: ended, so its
/// link is revoked and nobody approves a screen that is gone.
struct Abandoned {
    record: Option<Record>,
    request: pill_proto::PairingId,
}

impl Abandoned {
    fn keep(&mut self) {
        self.record = None;
    }
}

impl Drop for Abandoned {
    fn drop(&mut self) {
        let Some(record) = self.record.take() else { return };
        let Ok(runtime) = tokio::runtime::Handle::try_current() else { return };
        let request = self.request.clone();
        runtime.spawn(async move {
            let ended = pill_proto::command::PairingEnded { request: request.clone(), why: "the screen went away".into() };
            let _ = record.hub(format!("pairing-ended:{request}"), pill_proto::Command::HubPairingEnded(ended)).await;
        });
    }
}

impl PairedDevices {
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
        Ok(pill_proto::client::Paired { device, member, token: own.to_owned(), hub_key: key.to_owned() })
    }
}

impl Devices for PairedDevices {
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

    /// What a device's line says of its notifications goes to the hub's
    /// notifications, which keep it (a push token sealed, never in the
    /// record); a hub that has not started them lets it go.
    fn notifications(&self, member: pill_proto::MemberId, device: Option<String>, line: u64, frame: pill_sync::DeviceNotice) -> Fut<'_, ()> {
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
            if !self.tries.allow(remote.map(|r| r.ip().to_string()), &crate::keys::digest(&token)) {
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
            let applied = self.record.hub(once, pill_proto::Command::HubPairingRequested(asked)).await.map_err(|why| spent(&why.to_string()))?;
            if applied.replayed {
                return Err("this pairing link has expired or was used".into());
            }
            let mut abandoned = Abandoned { record: Some(self.record.clone()), request: request.clone() };
            let wait = pairing_wait(&self.way.places.config);
            let until = tokio::time::Instant::now() + wait;
            let ends = crate::now_ms() + wait.as_millis() as pill_proto::Millis;
            let asked = self.request(&request).await?;
            // A reviewer link's screen was let in as it asked: it is told
            // so at once, never that it waits.
            if asked.as_ref().is_some_and(|r| r.state == pill_proto::PairingState::Approved) {
                abandoned.keep();
                if let Some(answer) = self.decided(asked, &own, &key).await {
                    return answer;
                }
                return Err("the device was not paired".into());
            }
            let expires_at = asked.map_or(ends, |r| r.expires_at.min(ends));
            waits.say(pill_proto::client::PairWaiting { request: request.clone(), expires_at });
            let mut follow = self.record.follow();
            loop {
                let _ = follow.borrow_and_update();
                if let Some(answer) = self.decided(self.request(&request).await?, &own, &key).await {
                    abandoned.keep();
                    return answer;
                }
                match tokio::time::timeout_at(until, follow.changed()).await {
                    Ok(Ok(())) => continue,
                    Ok(Err(_)) => return Err("the hub is stopping".into()),
                    Err(_) => break,
                }
            }
            // Nobody answered in time: ended, unless an answer came just now.
            abandoned.keep();
            let ended = pill_proto::command::PairingEnded { request: request.clone(), why: "nobody approved it in time".into() };
            let _ = self.record.hub(format!("pairing-ended:{request}"), pill_proto::Command::HubPairingEnded(ended)).await;
            match self.decided(self.request(&request).await?, &own, &key).await {
                Some(answer) => answer,
                None => Err("nobody approved this screen in time: scan a new link".into()),
            }
        })
    }

    fn who(&self, token: String) -> Fut<'_, Result<Option<Who>, String>> {
        Box::pin(async move {
            let Some(device) = paired_device(&self.keys, &self.record, &token).await? else { return Ok(None) };
            self.way.lines.of(&device.id);
            Ok(Some(Who { member: device.member, device: Some(device.id.to_string()) }))
        })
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
async fn paired_device(keys: &Keys, record: &Record, token: &str) -> Result<Option<crate::keys::PairedDevice>, String> {
    crate::mirror_if_stale(record, keys).await;
    // Whether what is held is current, taken before the token is looked up
    // in it: a fresh read landing between the two would otherwise make a
    // miss in the stale map read as a miss in the current one.
    let current = keys.current();
    let Some(device) = keys.device_of(token) else {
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
    /// `.plugin_approve` and `.plugin_remove`, each held on the way in
    /// ([`crate::integrations::unrecorded`]). Any other is left to
    /// [`Self::apply`].
    fn send_unrecorded(&self, member: pill_proto::MemberId, id: String, name: String, args: serde_json::Value, expect: Vec<pill_proto::Expect>) -> Fut<'_, Option<Result<Applied, Rejected>>> {
        Box::pin(async move {
            if !crate::integrations::UNRECORDED_COMMANDS.contains(&name.as_str()) {
                return None;
            }
            Some(self.way.send_now(pill_proto::Actor::Member { member }, Some(id), &name, args, expect).await)
        })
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
        devices: Arc::new(PairedDevices { keys, record, tries: Tries::new(), intake: Arc::new(crate::secret_intake::Intake::new(way.clone())), way: way.clone() }),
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

/// Serves one client's line on the feed: the same for a socket the hub
/// accepted and a stream through the relay. `remote` is where it comes
/// from, when the hub can tell (a stream through the relay has none: its
/// pairing tries are counted together).
fn serve_line<S>(feed: Feed, lines: Lines, io: S, remote: Option<SocketAddr>)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let line = lines.open();
    let closing = lines.clone();
    let serving = LINE.scope(line, async move {
        feed.serve(io).await;
        closing.closed(line);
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
/// it, as the feed's pings are answered by the bridge's own end of the
/// pipe (`crate::relay::bridge`), and the screen sends nothing while it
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
fn keep_alive(stream: &tokio::net::TcpStream) {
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
/// Never on the address's other connections: with a user timeout, Linux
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
    /// `/oauth/remote-mcp/callback` ([`crate::remote_mcp_oauth`]).
    #[allow(clippy::too_many_arguments)]
    pub async fn start(listen: &str, needs: Needs, lines: Lines, app_version: &str, advertised_features: Vec<String>, fleet: Option<Arc<crate::fleet::Fleet>>, ids: crate::front::HubIds, direct: Option<Arc<crate::e2e::Direct>>, streams: Option<Arc<crate::file_stream::FileStream>>, remote_mcp_oauth: Option<Arc<crate::remote_mcp_oauth::RemoteMcpOauthRegistry>>) -> Result<Clients, String> {
        let config = pill_sync::Config { app_version: Some(app_version.to_owned()), hub_key: ids.hub_key.clone(), hub_e2e_key: ids.e2e_key.clone(), advertised_features, ..pill_sync::Config::default() };
        let feed = Feed::start(config, needs).await?;
        lines.feed(feed.clone());
        let listener = bind(listen).await?;
        let address = listener.local_addr().map_err(|err| err.to_string())?;
        let serving = feed.clone();
        let kept_lines = lines.clone();
        let front = Arc::new(crate::front::Front { app: crate::front::app_dir(), version: app_version.to_owned(), fleet, ids, streams: streams.clone(), gzipped: crate::front::GzipCache::default(), remote_mcp_oauth });
        let answering = Answering::default();
        let answers = answering.clone();
        let accepting = tokio::spawn(async move {
            loop {
                match listener.accept().await {
                    Ok((stream, remote)) => {
                        let _ = stream.set_nodelay(true);
                        // A screen gone without a word is found, even
                        // straight to the hub and quiet (`/e2e`).
                        keep_alive(&stream);
                        // A plain request (the app's files, `/healthz`) is
                        // answered beside the feed; a WebSocket handshake
                        // goes to the feed untouched.
                        let (front, feed, lines, direct, answers) = (front.clone(), serving.clone(), lines.clone(), direct.clone(), answers.clone());
                        tokio::spawn(async move {
                            let Some(head) = crate::front::peek_head(&stream).await else { return };
                            // A plain request on a task a stop ends: a
                            // file's bytes are never sent on after it.
                            if !head.is_upgrade() {
                                return answers.spawn(async move { front.serve(stream).await });
                            }
                            // A screen's end-to-end stream straight to the
                            // hub: the handshake first, then the feed.
                            if head.path == crate::e2e::PATH {
                                return match direct {
                                    Some(direct) => {
                                        give_up_unacknowledged(&stream);
                                        direct.serve(stream, move |io| serve_line(feed, lines, io, Some(remote))).await
                                    }
                                    None => {
                                        let mut stream = stream;
                                        let _ = crate::front::take_head(&mut stream).await;
                                        crate::front::respond(&mut stream, 404, "text/plain", &[], b"", false).await
                                    }
                                };
                            }
                            serve_line(feed, lines, stream, Some(remote));
                        });
                    }
                    Err(err) => {
                        eprintln!("pill-hub: a client's connection was not taken: {err}");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                }
            }
        });
        Ok(Clients { feed, address, accepting, lines: kept_lines, streams, answering })
    }

    /// Serves one more client on a byte stream that is not a socket the
    /// hub accepted: a screen's end-to-end stream through the relay
    /// (`crate::relay`). The feed takes it from its WebSocket handshake on,
    /// exactly as it takes a socket.
    pub fn serve_io<S>(&self, io: S, remote: Option<SocketAddr>)
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    {
        serve_line(self.feed.clone(), self.lines.clone(), io, remote);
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
mod who_tests {
    use super::paired_device;
    use crate::keys::Keys;
    use crate::record::Record;
    use pill_proto::{Device, DeviceId, IdGen, MemberId, Revision};

    fn scratch(name: &str) -> std::path::PathBuf {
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
            revoked,
            push: None,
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
    fn workspace(dir: &std::path::Path) -> (Record, MemberId, crate::transcripts::Transcripts) {
        use crate::clock::ManualClock;
        use std::sync::Arc;
        let clock = Arc::new(ManualClock::at(1_800_000_000_000));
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
        let pair = DevicePair { id: None, name: "A phone".into(), public_key: crate::keys::digest("the-phones-token") };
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
    use pill_proto::{Actor, Output};
    use pill_sync::{Devices, PairWaits};
    use std::sync::Arc;

    /// A screen's pairing request takes its id from the hub's own generator
    /// at the hub's clock ([`crate::way_in::WayIn::fresh_id`]), never a
    /// throwaway one, on the real pairing path: a real link, the real
    /// `PairedDevices::pair`, its id told to the waiting screen bracketed in
    /// one frozen millisecond between two ULIDs the hub made one after the
    /// other, so no id of another generator could fall between them.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_pairing_requests_id_comes_from_the_hubs_generator() {
        let dir = std::env::temp_dir().join(format!("pill-hub-pairing-ids-{}-{}", std::process::id(), crate::now_ms()));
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
        let devices = Arc::new(PairedDevices { keys: hub.keys.clone(), record: hub.record.clone(), tries: Tries::new(), intake: Arc::new(crate::secret_intake::Intake::new(hub.way.clone())), way: hub.way.clone() });

        let before = clock.now();
        let a = hub.way.fresh_ulid();
        let (waits, mut told) = PairWaits::new();
        let pair = pill_proto::client::Pair { token, hub_key: Some(hub_key), name: "A tablet".into(), os: None, client: None };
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
}
