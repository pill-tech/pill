//! Sessions a harness keeps where no file of them can be read: listed, read
//! and taken out by the harness's own commands, which its settings name
//! ([`SessionCommands`]). The node never opens the harness's own store.
//!
//! The list is run at a bounded rate, newest first where the command can be
//! asked for its newest few (`{count}`), and compared with the index by id
//! and time of last change: only a session that changed is read again. The
//! whole list is run now and then, to notice sessions that went. The sessions
//! are in the person's own store, and only read. A copy an older node had the
//! harness take into its own store inside the node's folder, for a thread to
//! go on from, is left out of the index, and taken out by the harness when
//! that thread is removed.
//!
//! Sessions an earlier version of the harness kept in files, which its
//! commands no longer list, are read beside them ([`super::stored`]): only
//! read, never continued.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use pill_proto::wire::{PastEntry, SessionCommands, SessionShape, SourceState};
use rusqlite::params;
use serde_json::Value;

use super::{Continued, Found, Sessions, expand, stored};
use crate::host_probes::{Asked, SKIP_VAR, Stopped};
use crate::node::Node;
use crate::past::{self, Head};

/// How long one of a harness's commands may run.
const COMMAND_WAIT: Duration = Duration::from_secs(120);
/// How often the list is run, when the settings do not say.
const EVERY: u64 = 10;
/// How many sessions a look asks for first, where the list can be asked for
/// its newest few; four times as many while every one of them changed.
const NEWEST: usize = 50;
/// What `{count}` is for the whole list.
const ALL: usize = 1_000_000_000;
/// Every this many looks the whole list is run, to notice sessions that went.
const WHOLE_EVERY: u32 = 30;
/// How many sessions are read at once.
const READERS: usize = 4;
/// How much of what a command wrote to its error stream is kept for why it
/// failed.
const LAST_WORDS: usize = 2_000;

/// A session as the list shows it.
#[derive(Clone, Debug)]
struct Listed {
    id: String,
    title: Option<String>,
    began: Option<i64>,
    changed: i64,
    folder: Option<String>,
    /// The file of a session an earlier version kept, which the commands
    /// do not list.
    stored: Option<PathBuf>,
}

impl Sessions {
    /// Run one of a harness's commands in `dir`, with `{name}` in its words
    /// filled in, and what it printed. Its first word is looked for where the
    /// harness's setup says, when it is the harness's command.
    ///
    /// `at_home`: run in the harness's own folder inside the node's (a copy
    /// taken out); else as the person, reading their own store.
    ///
    /// It and all it started are gone when this returns, also when it is
    /// late or the node stops ([`crate::host_probes::Probes::output`]).
    fn command(&self, harness: &str, words: &[String], fill: &[(&str, &str)], dir: &Path, at_home: bool) -> anyhow::Result<Vec<u8>> {
        self.command_within(harness, words, fill, dir, at_home, COMMAND_WAIT)
    }

    /// [`Sessions::command`], waited for at most `wait`.
    fn command_within(&self, harness: &str, words: &[String], fill: &[(&str, &str)], dir: &Path, at_home: bool, wait: Duration) -> anyhow::Result<Vec<u8>> {
        let env = self.command_env(harness, at_home)?;
        let filled: Vec<String> = words
            .iter()
            .map(|word| fill.iter().fold(word.clone(), |word, (name, value)| word.replace(&format!("{{{name}}}"), value)))
            .collect();
        let (first, rest) = filled.split_first().ok_or_else(|| anyhow::anyhow!("a command of {harness}'s settings is empty"))?;
        let setup = self.setups.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(harness).cloned();
        let path = setup.filter(|setup| setup.command == *first).and_then(|setup| crate::setup::find(&setup)).unwrap_or_else(|| PathBuf::from(first));
        let named = format!("{first} {}", rest.join(" "));
        self.probes.output(&Asked { program: &path, args: rest, env: &env, dir, named: &named, wait, last_words: LAST_WORDS })
    }

    /// The sessions the harness lists, run in the source's folder: the
    /// newest `count`, or all.
    fn list(&self, harness: &str, commands: &SessionCommands, root: &Path, count: usize) -> anyhow::Result<Vec<Listed>> {
        let printed = self.command(harness, &commands.list, &[("count", &count.to_string())], root, false)?;
        let printed = match &commands.list_at {
            Some(at) => json_in(&printed, b'{')?.map(|mut document| document.pointer_mut(at).map(Value::take).unwrap_or(Value::Null)),
            None => json_in(&printed, b'[')?,
        };
        let items = match printed {
            Some(Value::Array(items)) => items,
            None | Some(Value::Null) => Vec::new(),
            Some(_) => anyhow::bail!("the list of {harness}'s sessions is not a JSON list"),
        };
        let text = |item: &Value, at: &Option<String>| at.as_deref().and_then(|at| item.pointer(at)).and_then(Value::as_str).map(str::to_owned).filter(|text| !text.is_empty());
        let time = |item: &Value, at: &Option<String>| at.as_deref().and_then(|at| item.pointer(at)).and_then(past::time_of);
        Ok(items
            .iter()
            .filter_map(|item| {
                let id = item.pointer(&commands.id_at)?.as_str()?.to_owned();
                Some(Listed {
                    id,
                    title: text(item, &commands.title_at),
                    began: time(item, &commands.began_at),
                    changed: time(item, &commands.changed_at).unwrap_or(0),
                    folder: text(item, &commands.folder_at),
                    stored: None,
                })
            })
            .collect())
    }

    /// The sessions an earlier version of the harness kept in files, as the
    /// list would show them, but those the list shows. As the list, only
    /// sessions started on their own: one whose file names the session it
    /// was started from is a part of that one. A session kept twice is
    /// listed once, as last changed.
    fn list_stored(commands: &SessionCommands, listed: &[Listed]) -> Vec<Listed> {
        let Some(kept) = &commands.stored else {
            return Vec::new();
        };
        let shown: HashSet<&str> = listed.iter().map(|session| session.id.as_str()).collect();
        let mut found: Vec<Listed> = Vec::new();
        let mut at: HashMap<String, usize> = HashMap::new();
        for (id, path) in stored::session_files(kept) {
            if shown.contains(id.as_str()) {
                continue;
            }
            let info = stored::info(&path).unwrap_or(Value::Null);
            let text = |at: &Option<String>| at.as_deref().and_then(|at| info.pointer(at)).and_then(Value::as_str).map(str::to_owned).filter(|text| !text.is_empty());
            if text(&kept.parent_at).is_some() {
                continue;
            }
            let time = |at: &Option<String>| at.as_deref().and_then(|at| info.pointer(at)).and_then(past::time_of);
            let written = std::fs::metadata(&path).ok().and_then(|meta| meta.modified().ok()).and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok()).map(|at| at.as_millis() as i64);
            let session = Listed {
                id,
                title: text(&kept.title_at),
                began: time(&kept.began_at),
                changed: time(&kept.changed_at).or(written).unwrap_or(0),
                folder: text(&kept.folder_at),
                stored: Some(path),
            };
            match at.get(&session.id) {
                Some(&n) => {
                    if session.changed > found[n].changed {
                        found[n] = session;
                    }
                }
                None => {
                    at.insert(session.id.clone(), found.len());
                    found.push(session);
                }
            }
        }
        found
    }

    /// A session an earlier version of the harness kept in files, as one
    /// document, when it is one.
    fn stored_document(commands: &SessionCommands, id: &str) -> Option<anyhow::Result<Value>> {
        let kept = commands.stored.as_ref()?;
        let path = stored::find(kept, id)?;
        Some(stored::document(kept, id, &path))
    }

    /// One session as the harness prints it, from the person's own store.
    fn export(&self, harness: &str, commands: &SessionCommands, id: &str) -> anyhow::Result<Value> {
        let printed = self.command(harness, &commands.read, &[("id", id)], &home(), false)?;
        json_in(&printed, b'{')?.ok_or_else(|| anyhow::anyhow!("{harness} printed nothing for the session {id}"))
    }

    /// One session's entries, read through the harness's command.
    /// A session an earlier version kept in files, which the command no
    /// longer prints, is read from them.
    pub(super) fn listed_entries(&self, harness: &str, shape: &SessionShape, commands: &SessionCommands, id: &str) -> Result<Vec<PastEntry>, String> {
        let document = match self.export(harness, commands, id) {
            Ok(document) => document,
            Err(err) => match Self::stored_document(commands, id) {
                Some(document) => document.map_err(|err| format!("{err:#}"))?,
                None => return Err(format!("{err:#}")),
            },
        };
        Ok(past::entries_of_lines(shape, past::document_lines(&commands.lines_at, document)))
    }

    /// The time of a session's last change, as the index has it.
    pub(super) fn changed_of(&self, source: &str, id: &str) -> i64 {
        self.db()
            .query_row("SELECT mtime FROM files WHERE source = ?1 AND path = ?2", params![source, id], |row| row.get(0))
            .unwrap_or(0)
    }

    /// The sessions the harness lists, counted: what setup offers. None
    /// where the node takes no such look ([`SKIP_VAR`]).
    pub(super) fn count_listed(&self, harness: &str, shape: &SessionShape, commands: &SessionCommands) -> pill_proto::wire::FolderFound {
        let root = expand(&shape.folder);
        let mut found = pill_proto::wire::FolderFound { folder: shape.folder.clone(), exists: root.is_dir(), ..Default::default() };
        if !found.exists || self.probes.skipped() {
            return found;
        }
        let copies = self.copies_of(harness).unwrap_or_default();
        // What the commands list, and what an earlier version kept in files:
        // either may be there without the other.
        let mut listed = self.list(harness, commands, &root, ALL).unwrap_or_default();
        listed.extend(Self::list_stored(commands, &listed));
        for session in listed.iter().filter(|session| !copies.contains(&session.id)) {
            found.count += 1;
            found.newest = Some(found.newest.map_or(session.changed, |newest| newest.max(session.changed)));
        }
        found
    }

    /// The ids of the copies the node made of a harness's sessions: the
    /// index leaves them out.
    fn copies_of(&self, harness: &str) -> anyhow::Result<HashSet<String>> {
        let db = self.db();
        let mut statement = db.prepare_cached("SELECT resume FROM continued WHERE harness = ?1 AND resume != ''")?;
        let rows = statement.query_map([harness], |row| row.get::<_, String>(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// A thread that went on from a copy is removed: the harness takes the
    /// copy out, where its settings say how.
    pub(super) fn remove_listed(&self, continued: &Continued) -> anyhow::Result<bool> {
        let Some(commands) = self.shape(&continued.harness).and_then(|shape| shape.commands) else {
            return Ok(false);
        };
        let Some(delete) = commands.delete.as_ref() else {
            return Ok(false);
        };
        self.command(&continued.harness, delete, &[("id", &continued.resume)], &home(), true)?;
        Ok(true)
    }
}

/// Bring a source's index up to date with what the harness lists.
fn index_listed(sessions: &Sessions, source: &str, harness: &str, shape: &SessionShape, commands: &SessionCommands, root: &Path, whole: bool) -> anyhow::Result<usize> {
    let counted = commands.list.iter().any(|word| word.contains("{count}"));
    // The whole list, or its newest few: then four times as many while the
    // oldest of them changed since the last look. Newest first, once the
    // oldest is as the index has it, so is every session older.
    let (mut listed, whole) = if whole || !counted {
        match sessions.list(harness, commands, root, ALL) {
            Ok(listed) => (listed, true),
            // The list failed: what an earlier version kept in files is
            // indexed still (nothing is taken as gone), and the failure told.
            Err(err) => {
                if whole {
                    index_stored(sessions, source, harness, shape, commands)?;
                }
                return Err(err);
            }
        }
    } else {
        let mut count = NEWEST;
        loop {
            let listed = sessions.list(harness, commands, root, count)?;
            if listed.len() < count {
                // Fewer than asked for: that is all of them.
                break (listed, true);
            }
            let oldest_known = listed.last().is_some_and(|last| {
                sessions.known_of(source, std::slice::from_ref(&last.id)).ok().and_then(|known| known.get(&last.id).map(|had| had.mtime)) == Some(last.changed * 1_000_000)
            });
            if oldest_known || count >= ALL / 4 {
                break (listed, false);
            }
            count *= 4;
        }
    };
    // What an earlier version kept in files, looked at with the whole list:
    // they change no more, and are only noticed gone with it.
    if whole {
        let kept = Sessions::list_stored(commands, &listed);
        listed.extend(kept);
    }
    let copies = sessions.copies_of(harness)?;
    listed.retain(|session| !copies.contains(&session.id));
    let ids: Vec<String> = listed.iter().map(|session| session.id.clone()).collect();
    let known = if whole { sessions.known(source)? } else { sessions.known_of(source, &ids)? };
    let gone: Vec<String> = if whole {
        let present: HashSet<&str> = ids.iter().map(String::as_str).collect();
        known.keys().filter(|id| !present.contains(id.as_str())).cloned().collect()
    } else {
        Vec::new()
    };
    let changed: Vec<Listed> = listed.into_iter().filter(|session| known.get(&session.id).is_none_or(|had| had.mtime != session.changed * 1_000_000)).collect();
    let mut done = 0;
    for part in changed.chunks(200) {
        let read = read_listed(sessions, harness, shape, commands, part)?;
        done += sessions.apply(source, read, Vec::new())?;
    }
    done += sessions.apply(source, Vec::new(), gone)?;
    Ok(done)
}

/// Index what an earlier version of the harness kept in files, when its list
/// cannot be run: sessions that changed are read, and none is taken as gone.
fn index_stored(sessions: &Sessions, source: &str, harness: &str, shape: &SessionShape, commands: &SessionCommands) -> anyhow::Result<usize> {
    let listed = Sessions::list_stored(commands, &[]);
    if listed.is_empty() {
        return Ok(0);
    }
    let ids: Vec<String> = listed.iter().map(|session| session.id.clone()).collect();
    let known = sessions.known_of(source, &ids)?;
    let changed: Vec<Listed> = listed.into_iter().filter(|session| known.get(&session.id).is_none_or(|had| had.mtime != session.changed * 1_000_000)).collect();
    let mut done = 0;
    for part in changed.chunks(200) {
        let read = read_listed(sessions, harness, shape, commands, part)?;
        done += sessions.apply(source, read, Vec::new())?;
    }
    Ok(done)
}

/// Index a source now, all of it ([`Sessions::index_now`]).
pub(super) fn index_now(sessions: &Sessions, source: &str, harness: &str, shape: &SessionShape, commands: &SessionCommands, root: &Path) -> anyhow::Result<usize> {
    index_listed(sessions, source, harness, shape, commands, root, true)
}

/// A session as the index finds it, and what its reading came to.
type Read = (Found, Result<Head, String>);

/// Read the sessions that changed, a few at once. None of them once the
/// node stops: one cut short is not one that cannot be read, and is read at
/// the next start.
fn read_listed(sessions: &Sessions, harness: &str, shape: &SessionShape, commands: &SessionCommands, part: &[Listed]) -> Result<Vec<Read>, Stopped> {
    let one = |session: &Listed| -> Read {
        let mut found = Found { path: session.id.clone(), size: 0, mtime: session.changed * 1_000_000, born: session.began.unwrap_or(session.changed), id: Some(session.id.clone()), stamp: None };
        let document = match (&session.stored, &commands.stored) {
            (Some(path), Some(kept)) => stored::document(kept, &session.id, path),
            _ => sessions.export(harness, commands, &session.id),
        };
        let head = document.map_err(|err| format!("{err:#}")).and_then(|document| {
            found.size = serde_json::to_vec(&document).map(|bytes| bytes.len() as u64).unwrap_or(0);
            let lines = past::document_lines(&commands.lines_at, document);
            let mut head = past::head_of_lines(shape, &lines, session.id.clone())?;
            if let Some(title) = &session.title {
                head.title = title.clone();
            }
            head.began = session.began.or(head.began);
            head.folder = session.folder.clone().or(head.folder);
            Ok(head)
        });
        (found, head)
    };
    let chunk = part.len().div_ceil(READERS).max(1);
    let read = std::thread::scope(|scope| {
        let handles: Vec<_> = part.chunks(chunk).map(|some| scope.spawn(move || some.iter().map(one).collect::<Vec<_>>())).collect();
        handles.into_iter().flat_map(|handle| handle.join().unwrap_or_default()).collect()
    });
    if sessions.probes.stopping() { Err(Stopped) } else { Ok(read) }
}

/// Keep a source's index up to date by running the harness's list at a
/// bounded rate, for as long as the source is read and the node runs. Where
/// the node takes no such look ([`SKIP_VAR`]), the source says so.
pub(super) async fn follow_listed(node: Arc<Node>, source: String, harness: String, shape: SessionShape, commands: SessionCommands, root: PathBuf) {
    let sessions = &node.sessions;
    let every = Duration::from_secs(commands.every_s.unwrap_or(EVERY).max(1));
    let (shape, commands) = (Arc::new(shape), Arc::new(commands));
    if sessions.probes.skipped() {
        sessions.state_now(&node, &source, SourceState::Failed, Some(format!("not read: {SKIP_VAR} is set on this node")));
        return;
    }
    sessions.state_now(&node, &source, SourceState::Indexing, None);
    let mut looks: u32 = 0;
    loop {
        let whole = looks.is_multiple_of(WHOLE_EVERY);
        let (node2, source2, harness2, shape2, commands2, root2) = (node.clone(), source.clone(), harness.clone(), shape.clone(), commands.clone(), root.clone());
        let result = tokio::task::spawn_blocking(move || {
            let started = Instant::now();
            let result = index_listed(&node2.sessions, &source2, &harness2, &shape2, &commands2, &root2, whole);
            if whole {
                tracing::info!(source = %source2, ms = started.elapsed().as_millis() as u64, sessions = result.as_ref().ok().copied(), "a harness's list of sessions is read");
            }
            result
        })
        .await;
        match result {
            Ok(Ok(read)) => {
                sessions.state_now(&node, &source, SourceState::Ready, None);
                if read > 0 {
                    node.link.wake();
                }
            }
            // The look was cut, and so is this: the source itself is well.
            Ok(Err(_)) if sessions.probes.stopping() => return,
            Ok(Err(err)) => sessions.state_now(&node, &source, SourceState::Failed, Some(format!("{err:#}"))),
            Err(_) => return,
        }
        looks = looks.wrapping_add(1);
        tokio::time::sleep(every).await;
    }
}

/// The JSON a command printed: from the first `[` or `{` it printed (a
/// harness may say something before it). Nothing when it printed nothing.
fn json_in(printed: &[u8], open: u8) -> anyhow::Result<Option<Value>> {
    let Some(start) = printed.iter().position(|b| *b == open) else {
        anyhow::ensure!(printed.iter().all(u8::is_ascii_whitespace), "it printed no JSON: {}", String::from_utf8_lossy(&printed[..printed.len().min(200)]));
        return Ok(None);
    };
    Ok(Some(serde_json::from_slice(&printed[start..])?))
}

fn home() -> PathBuf {
    expand("~")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copies_are_found_by_their_harness_in_the_index() {
        let data = std::env::temp_dir().join(format!("pill-copies-of-{}-{}", std::process::id(), crate::node::now_ms()));
        std::fs::create_dir_all(&data).unwrap();
        let sessions = Sessions::open(&data).unwrap();
        let copy = |harness: &str, resume: &str| Continued { harness: harness.into(), resume: resume.into(), folder: "/w".into(), copy: data.join("c"), placed: PathBuf::new() };
        sessions.remember("t1", "s", "a", &copy("h", "ses_1")).unwrap();
        sessions.remember("t2", "s", "b", &copy("other", "ses_2")).unwrap();
        sessions.remember("t3", "s", "c", &copy("h", "")).unwrap();
        assert_eq!(sessions.copies_of("h").unwrap(), HashSet::from(["ses_1".to_owned()]));
        assert_eq!(sessions.continued("t1").unwrap().unwrap().harness, "h");
        let _ = std::fs::remove_dir_all(&data);
    }

    /// 1.x history: a session on its own and one started from it (a part
    /// of it), the first kept twice. The list of 2.x cannot be run.
    #[test]
    fn stored_history_is_indexed_on_its_own_sessions_only_even_when_the_list_fails() {
        let dir = std::env::temp_dir().join(format!("pill-stored-index-{}-{}", std::process::id(), crate::node::now_ms()));
        let write = |path: &str, value: Value| {
            let path = dir.join("storage").join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, value.to_string()).unwrap();
        };
        let session = |id: &str, parent: Option<&str>, updated: i64| {
            let mut info = serde_json::json!({ "id": id, "directory": "/w", "title": id, "time": { "created": 1_763_500_000_000_i64, "updated": updated } });
            if let Some(parent) = parent {
                info["parentID"] = Value::from(parent);
            }
            info
        };
        write("session/proj1/ses_top.json", session("ses_top", None, 1_763_500_002_000));
        write("session/proj2/ses_top.json", session("ses_top", None, 1_763_500_003_000));
        write("session/proj1/ses_child.json", session("ses_child", Some("ses_top"), 1_763_500_002_500));
        for id in ["ses_top", "ses_child"] {
            write(&format!("message/{id}/msg_{id}.json"), serde_json::json!({ "id": format!("msg_{id}"), "role": "user", "time": { "created": 1_763_500_000_000_i64 } }));
            write(&format!("part/msg_{id}/prt_1.json"), serde_json::json!({ "type": "text", "text": format!("hello from {id}") }));
        }
        let table: pill_proto::wire::HarnessSettings = serde_json::from_str(include_str!("../../../../harnesses/opencode.json")).unwrap();
        let shape = table.sessions.unwrap();
        let mut commands = shape.commands.clone().unwrap();
        commands.list = vec![dir.join("no-such-opencode").to_string_lossy().into_owned()];
        commands.stored.as_mut().unwrap().folder = dir.join("storage").to_string_lossy().into_owned();

        let listed = Sessions::list_stored(&commands, &[]);
        assert_eq!(listed.iter().map(|session| (session.id.as_str(), session.changed)).collect::<Vec<_>>(), [("ses_top", 1_763_500_003_000)], "the part left out, the session once (as last changed)");

        std::fs::create_dir_all(dir.join("data")).unwrap();
        let sessions = Sessions::open(&dir.join("data")).unwrap();
        let source = "~";
        sessions.add_source(source, &pill_proto::wire::SourceFormat::Harness { harness: "opencode".into() }).unwrap();
        let failed = index_listed(&sessions, source, "opencode", &shape, &commands, &dir, true).unwrap_err();
        assert!(format!("{failed:#}").contains("could not be run"), "{failed:#}");
        let rows = sessions.rows_after(source, 0, 10).unwrap();
        assert_eq!(rows.iter().map(|row| row.path.as_str()).collect::<Vec<_>>(), ["ses_top"], "1.x history indexed though the list failed");
        assert_eq!(rows[0].parent, None);
        // A look at the newest few only says the list failed.
        assert!(index_listed(&sessions, source, "opencode", &shape, &commands, &dir, false).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A harness's command that hangs, as the sessions run it.
    #[cfg(unix)]
    fn hanging(name: &str) -> (PathBuf, Sessions, Arc<crate::host_probes::Probes>, Vec<String>) {
        use crate::host_probes::test_hang;
        let dir = test_hang::dir(name);
        let tool = test_hang::hangs(&dir, "");
        std::fs::create_dir_all(dir.join("data")).unwrap();
        let mut sessions = Sessions::open(&dir.join("data")).unwrap();
        let probes = Arc::new(crate::host_probes::Probes::new(false));
        sessions.set_probes(probes.clone());
        (dir, sessions, probes, vec![tool.to_string_lossy().into_owned(), "list".into()])
    }

    #[cfg(unix)]
    #[test]
    fn a_harness_command_that_is_late_ends_with_all_it_started() {
        use crate::host_probes::test_hang;
        let (dir, sessions, _, words) = hanging("sessions-late");
        let err = sessions.command_within("opencode", &words, &[], &dir, false, test_hang::STARTS_WITHIN).unwrap_err();
        assert!(err.to_string().ends_with("list did not finish in 3 s"), "{err}");
        test_hang::all_ended(&dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A stop ends a list under way with all it started, long before its
    /// wait is over, and the index keeps what it had.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_stop_ends_a_harness_command_under_way_with_all_it_started() {
        use crate::host_probes::test_hang;
        let (dir, sessions, probes, words) = hanging("sessions-stop");
        let sessions = Arc::new(sessions);
        let run = tokio::task::spawn_blocking({
            let (sessions, words, dir) = (sessions.clone(), words.clone(), dir.clone());
            move || sessions.command("opencode", &words, &[], &dir, false)
        });
        test_hang::started(&dir);
        tokio::time::timeout(test_hang::STOPS_WITHIN, probes.stop_all()).await.expect("the stop ends");
        test_hang::all_ended(&dir);
        assert!(run.await.unwrap().unwrap_err().is::<Stopped>());

        // A session whose reading the stop refused is not noted as one that
        // cannot be read.
        let table: pill_proto::wire::HarnessSettings = serde_json::from_str(include_str!("../../../../harnesses/opencode.json")).unwrap();
        let shape = table.sessions.unwrap();
        let mut commands = shape.commands.clone().unwrap();
        commands.read = words;
        let part = [Listed { id: "ses_1".into(), title: None, began: None, changed: 1, folder: None, stored: None }];
        assert_eq!(read_listed(&sessions, "opencode", &shape, &commands, &part).err(), Some(Stopped));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Counted through the harness's command, unless the node takes no such
    /// look: then it is not run.
    #[cfg(unix)]
    #[test]
    fn sessions_are_counted_by_the_harnesss_command_unless_looks_are_skipped() {
        let dir = crate::host_probes::test_hang::dir("sessions-count");
        let (tool, ran) = (dir.join("opencode"), dir.join("ran"));
        crate::test_files::write_executable(&tool, format!("#!/bin/sh\necho x >> '{}'\necho '{{\"data\":[{{\"id\":\"ses_1\",\"time\":{{\"updated\":1763500000000}}}}]}}'\n", ran.display()));
        let table: pill_proto::wire::HarnessSettings = serde_json::from_str(include_str!("../../../../harnesses/opencode.json")).unwrap();
        let mut shape = table.sessions.unwrap();
        shape.folder = dir.to_string_lossy().into_owned();
        let commands = shape.commands.as_mut().unwrap();
        commands.list = vec![tool.to_string_lossy().into_owned()];
        commands.stored = None;
        std::fs::create_dir_all(dir.join("data")).unwrap();
        let mut sessions = Sessions::open(&dir.join("data")).unwrap();

        sessions.set_probes(Arc::new(crate::host_probes::Probes::new(true)));
        let skipped = sessions.count("opencode", &shape);
        assert_eq!((skipped.exists, skipped.count), (true, 0));
        assert!(!ran.exists(), "the harness's command was run");

        sessions.set_probes(Arc::new(crate::host_probes::Probes::new(false)));
        let counted = sessions.count("opencode", &shape);
        assert_eq!((counted.count, counted.newest), (1, Some(1_763_500_000_000)));
        assert!(ran.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_printed_session_reads_as_its_document_then_its_lines() {
        let document = serde_json::json!({ "info": { "id": "s" }, "messages": [{ "n": 1 }, { "n": 2 }] });
        let lines = past::document_lines("/messages", document);
        assert_eq!(lines, vec![serde_json::json!({ "info": { "id": "s" } }), serde_json::json!({ "n": 1 }), serde_json::json!({ "n": 2 })]);
        assert_eq!(json_in(b"Exporting session: s\n{\"a\":1}\n", b'{').unwrap(), Some(serde_json::json!({ "a": 1 })));
        assert_eq!(json_in(b"\n", b'[').unwrap(), None);
        assert!(json_in(b"no sessions", b'[').is_err());
    }
}
