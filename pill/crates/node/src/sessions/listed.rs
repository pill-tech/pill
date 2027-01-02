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
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use pill_proto::wire::{PastEntry, SessionCommands, SessionShape, SourceState};
use rusqlite::params;
use serde_json::Value;

use super::{Continued, Found, Sessions, expand, stored};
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
    fn command(&self, harness: &str, words: &[String], fill: &[(&str, &str)], dir: &Path, at_home: bool) -> anyhow::Result<Vec<u8>> {
        let env = self.command_env(harness, at_home)?;
        let filled: Vec<String> = words
            .iter()
            .map(|word| fill.iter().fold(word.clone(), |word, (name, value)| word.replace(&format!("{{{name}}}"), value)))
            .collect();
        let (first, rest) = filled.split_first().ok_or_else(|| anyhow::anyhow!("a command of {harness}'s settings is empty"))?;
        let setup = self.setups.read().unwrap_or_else(std::sync::PoisonError::into_inner).get(harness).cloned();
        let path = setup.filter(|setup| setup.command == *first).and_then(|setup| crate::setup::find(&setup)).unwrap_or_else(|| PathBuf::from(first));
        let mut command = Command::new(&path);
        for (name, value) in &env {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        command.args(rest).current_dir(dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = crate::process::spawn_std(&mut command)
            .map_err(|err| anyhow::anyhow!("{} could not be run: {err}", path.display()))?;
        let mut out = child.stdout.take();
        let mut err = child.stderr.take();
        let reading = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(out) = out.as_mut() {
                let _ = out.read_to_end(&mut bytes);
            }
            bytes
        });
        let erring = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(err) = err.as_mut() {
                let _ = err.read_to_end(&mut bytes);
            }
            bytes
        });
        let until = Instant::now() + COMMAND_WAIT;
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if Instant::now() >= until {
                let _ = child.kill();
                let _ = child.wait();
                anyhow::bail!("{} {} did not finish in {} s", first, rest.join(" "), COMMAND_WAIT.as_secs());
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let bytes = reading.join().unwrap_or_default();
        let said = erring.join().unwrap_or_default();
        if !status.success() {
            let said = String::from_utf8_lossy(&said);
            let said = said.trim();
            let start = said.len().saturating_sub(LAST_WORDS);
            let start = (start..said.len()).find(|n| said.is_char_boundary(*n)).unwrap_or(said.len());
            anyhow::bail!("{} {} failed ({status}): {}", first, rest.join(" "), &said[start..]);
        }
        Ok(bytes)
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

    /// One session as the harness prints it: from the person's own store,
    /// or (`at_home`) from the harness's in the node's folder.
    fn export(&self, harness: &str, commands: &SessionCommands, id: &str, at_home: bool) -> anyhow::Result<Value> {
        let printed = self.command(harness, &commands.read, &[("id", id)], &home(), at_home)?;
        json_in(&printed, b'{')?.ok_or_else(|| anyhow::anyhow!("{harness} printed nothing for the session {id}"))
    }

    /// One session's entries, read through the harness's command.
    /// A session an earlier version kept in files, which the command no
    /// longer prints, is read from them.
    pub(super) fn listed_entries(&self, harness: &str, shape: &SessionShape, commands: &SessionCommands, id: &str) -> Result<Vec<PastEntry>, String> {
        let document = match self.export(harness, commands, id, false) {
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

    /// The sessions the harness lists, counted: what setup offers.
    pub(super) fn count_listed(&self, harness: &str, shape: &SessionShape, commands: &SessionCommands) -> pill_proto::wire::FolderFound {
        let root = expand(&shape.folder);
        let mut found = pill_proto::wire::FolderFound { folder: shape.folder.clone(), exists: root.is_dir(), ..Default::default() };
        if !found.exists {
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
        let read = read_listed(sessions, harness, shape, commands, part);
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
        let read = read_listed(sessions, harness, shape, commands, part);
        done += sessions.apply(source, read, Vec::new())?;
    }
    Ok(done)
}

/// Index a source now, all of it ([`Sessions::index_now`]).
pub(super) fn index_now(sessions: &Sessions, source: &str, harness: &str, shape: &SessionShape, commands: &SessionCommands, root: &Path) -> anyhow::Result<usize> {
    index_listed(sessions, source, harness, shape, commands, root, true)
}

/// Read the sessions that changed, a few at once.
fn read_listed(sessions: &Sessions, harness: &str, shape: &SessionShape, commands: &SessionCommands, part: &[Listed]) -> Vec<(Found, Result<Head, String>)> {
    let one = |session: &Listed| -> (Found, Result<Head, String>) {
        let mut found = Found { path: session.id.clone(), size: 0, mtime: session.changed * 1_000_000, born: session.began.unwrap_or(session.changed), id: Some(session.id.clone()), stamp: None };
        let document = match (&session.stored, &commands.stored) {
            (Some(path), Some(kept)) => stored::document(kept, &session.id, path),
            _ => sessions.export(harness, commands, &session.id, false),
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
    std::thread::scope(|scope| {
        let handles: Vec<_> = part.chunks(chunk).map(|some| scope.spawn(move || some.iter().map(one).collect::<Vec<_>>())).collect();
        handles.into_iter().flat_map(|handle| handle.join().unwrap_or_default()).collect()
    })
}

/// Keep a source's index up to date by running the harness's list at a
/// bounded rate, for as long as the source is read.
pub(super) async fn follow_listed(node: Arc<Node>, source: String, harness: String, shape: SessionShape, commands: SessionCommands, root: PathBuf) {
    let sessions = &node.sessions;
    let every = Duration::from_secs(commands.every_s.unwrap_or(EVERY).max(1));
    let (shape, commands) = (Arc::new(shape), Arc::new(commands));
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
