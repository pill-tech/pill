//! Ending what a stopped turn started.
//!
//! "Stopped" means the turn and everything the turn started. The agent
//! harnesses do not give that by themselves. One ends the command it was
//! running; another lets it run on behind a turn that has ended; and what a
//! turn put in the background stays with each of them. So after an
//! interrupt the node looks at what the turn left, gives it a short while to
//! end by itself, and ends what is still there:
//!
//! - processes that carry the thread's mark, began no earlier than the turn
//!   and are not the harness itself ([`process::left_by_turn`]);
//! - what the harness says it still runs outside a turn and first showed
//!   during this one. The harness is asked to stop each.
//!
//! The harness stays warm through both. Where something of the turn's is
//! still running after that and the node cannot reach it, or the harness
//! says it holds work the node cannot tell from the turn's, the node ends
//! the thread's processes. The thread stays and can take another turn.
//!
//! The hub is told what was ended, each command by at most its first 200
//! characters. A harness often runs its command inside a shell of its own
//! making, and the line of that shell says little: where a process that was
//! ended is one of the commands the turn was running, it is named by the
//! command as the harness gave it. The whole line stays in the action's
//! entry. While the clearing up goes on, no new message is given to the
//! thread, so nothing of a later turn is ended with the earlier one.

use std::sync::Arc;
use std::time::Duration;

use pill_proto::wire::{EndedFrame, NodeFrame};
use tokio::time::Instant;

use crate::node::{Node, now_ms};
use crate::process;
use crate::store::ThreadRow;
use crate::threads::{self, Note};

/// A process asked to end is given this long before the node insists.
const INSIST_AFTER: Duration = Duration::from_secs(1);
/// What the harness was asked to stop is given this long to be gone.
pub const ASKED: Duration = Duration::from_secs(4);

/// The most of a command that the hub is told when the node has ended it.
const NAMED: usize = 200;

/// What is known of a turn just before it is stopped.
pub struct Turn {
    /// When it began, in milliseconds since 1970.
    began: i64,
    /// The commands it was running, as its harness gave them.
    commands: Vec<String>,
}

impl Turn {
    /// When it began ([`crate::engine::Engine::turn_began`]).
    pub fn began(&self) -> i64 {
        self.began
    }
}

/// Note the turn that is about to be stopped. `None` when no turn runs.
/// From here until the clearing up is done the thread is given no message:
/// one that is held for it would otherwise begin the next turn the moment
/// this one ends.
pub fn before(node: &Node, row: &ThreadRow) -> Option<Turn> {
    let began = node.engine.turn_began(&row.chat)?;
    node.threads.set_stopping(&row.thread, true);
    let state: crate::entries::MergeState = serde_json::from_str(&row.merge).unwrap_or_default();
    // The command as the harness gave it: its label is what it does in
    // words (`Running pill-node tests`), which no process line holds. A call
    // kept by a node from before has only its label, which was the command.
    let commands = state.actions.values().filter(|action| action.tool == crate::entries::COMMAND).map(|action| action.command.clone().unwrap_or_else(|| action.label.clone())).collect();
    Some(Turn { began, commands })
}

/// The stop did not happen after all.
pub fn called_off(node: &Arc<Node>, row: &ThreadRow) {
    node.threads.set_stopping(&row.thread, false);
    threads::note(node, &row.thread, Note::Look);
}

/// The turn has been stopped: end what it left, without holding up the
/// frames behind the interrupt.
pub fn after(node: &Arc<Node>, row: ThreadRow, turn: Turn) {
    let node = node.clone();
    tokio::spawn(async move {
        let (what, processes) = clear(&node, &row, &turn).await;
        node.threads.set_stopping(&row.thread, false);
        // A message held meanwhile can go now.
        threads::note(&node, &row.thread, Note::Look);
        if !what.is_empty() || processes {
            tracing::info!(thread = %row.thread, ended = ?what, processes, "ended what a stopped turn had started");
            node.link.send(NodeFrame::Ended(EndedFrame { thread: row.thread.clone(), what, processes, at: now_ms() }));
        }
    });
}

/// The processes of a thread that its turn started, as far as the node can
/// tell them from the harness.
async fn left(node: &Arc<Node>, row: &ThreadRow, turn: &Turn) -> Vec<process::Started> {
    let thread = row.thread.to_string();
    let own = std::env::current_exe().ok();
    let mut servers: Vec<Vec<String>> = node.shared.tool_servers.iter().map(|server| std::iter::once(&server.command).chain(&server.args).cloned().collect()).collect();
    servers.extend(crate::harness_tools::command_lines(&node.shared.settings()));
    let began_s = (turn.began / 1000).max(0) as u64;
    tokio::task::spawn_blocking(move || {
        process::left_by_turn(&process::of_thread(&thread), std::process::id() as i32, began_s, own.as_deref(), &servers)
    })
    .await
    .unwrap_or_default()
}

/// End every process that carries a thread's mark. For a thread whose
/// processes the node has ended: nothing of it is to stay.
pub async fn sweep(row: &ThreadRow) -> Vec<String> {
    let thread = row.thread.to_string();
    tokio::task::spawn_blocking(move || {
        let found = process::of_thread(&thread);
        let pids: Vec<i32> = found.iter().map(|process| process.pid).collect();
        let ended = process::end(&pids, INSIST_AFTER);
        tops(&found, &ended, &[])
    })
    .await
    .unwrap_or_default()
}

/// At most the first [`NAMED`] characters of a command, on one line. One that
/// gives a secret to keep is said sealed: this is logged and told to the hub,
/// and the process's own line is read from the system, as it was started.
fn short(command: &str) -> String {
    let mut command = command.to_owned();
    pill_proto::sealed_args::seal_line(&mut command, None);
    let line = command.lines().next().unwrap_or_default().trim();
    if line.chars().count() <= NAMED {
        return line.to_owned();
    }
    let mut cut: String = line.chars().take(NAMED - 1).collect();
    cut.push('…');
    cut
}

/// A command with its quoting taken out and its spaces made single. A
/// process's line has lost the quotes its command was written with, so the
/// two are compared like this.
fn bare(command: &str) -> String {
    let unquoted: String = command.chars().filter(|c| !matches!(c, '\'' | '"' | '\\')).collect();
    unquoted.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// What the hub is told was ended: the topmost of the processes that were,
/// one name each. A process is named by the command the turn's harness gave
/// when its own line, or the line of something it started, holds that
/// command; otherwise by its own line. No name is longer than [`NAMED`].
fn tops(found: &[process::Started], ended: &[i32], commands: &[String]) -> Vec<String> {
    let under = |top: &process::Started| -> Vec<String> {
        let mut pids = vec![top.pid];
        let mut lines = vec![bare(&top.command)];
        // The list is small: walked until nothing more is found.
        loop {
            let more: Vec<&process::Started> =
                found.iter().filter(|process| !pids.contains(&process.pid) && process.parent.is_some_and(|parent| pids.contains(&parent))).collect();
            if more.is_empty() {
                break lines;
            }
            for process in more {
                pids.push(process.pid);
                lines.push(bare(&process.command));
            }
        }
    };
    let mut names: Vec<String> = Vec::new();
    for top in found.iter().filter(|process| ended.contains(&process.pid) && !process.parent.is_some_and(|parent| ended.contains(&parent))) {
        let lines = under(top);
        let given = commands.iter().find(|command| {
            let command = bare(command);
            !command.is_empty() && lines.iter().any(|line| line.contains(&command))
        });
        let name = short(given.map_or(top.command.as_str(), String::as_str));
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// End what a stopped turn left (`found`), once it has had `grace` to end
/// by itself; the pids that were ended. Nothing left, nothing is waited
/// for: the thread takes its next message at once.
async fn end_left(found: &[process::Started], grace: Duration) -> Vec<i32> {
    if found.is_empty() {
        return Vec::new();
    }
    tokio::time::sleep(grace).await;
    let pids: Vec<i32> = found.iter().map(|process| process.pid).collect();
    tokio::task::spawn_blocking(move || process::end(&pids, INSIST_AFTER)).await.unwrap_or_default()
}

/// Whether the harness holds work that it lists nowhere: work that asks
/// the model (its agents in the background, a wake that is due) is never
/// listed, and other work it holds is unlisted when it lists nothing at all.
fn has_unlisted_work(holds_work: bool, holds_model_work: bool, all_listed_empty: bool) -> bool {
    holds_model_work || (holds_work && all_listed_empty)
}

async fn clear(node: &Arc<Node>, row: &ThreadRow, turn: &Turn) -> (Vec<String>, bool) {
    // Taken at once, so nothing a later turn starts is mistaken for it.
    let found = left(node, row, turn).await;
    let ended = end_left(&found, node.shared.config.stop_grace).await;
    let mut what = tops(&found, &ended, &turn.commands);

    let mut asked: Vec<String> = Vec::new();
    let deadline = Instant::now() + ASKED;
    let unreachable = loop {
        // What the harness itself says it still runs, read once; of it, what
        // was first seen in this turn.
        let all_listed = node.engine.left_running(&row.chat);
        let listed: Vec<&crate::engine::LeftRunning> = all_listed.iter().filter(|left| left.since >= turn.began).collect();
        for left in &listed {
            if !asked.contains(&left.id) {
                asked.push(left.id.clone());
                node.engine.stop_left_running(&row.chat, &left.id);
                let named = short(&left.command);
                if !what.contains(&named) {
                    what.push(named);
                }
            }
        }
        // Work the harness holds and lists nowhere cannot be told from the
        // turn's own. Its agents in the background and a wake that is due
        // are never listed with its shells, so they count even while a
        // shell of an earlier turn is listed.
        let unlisted = has_unlisted_work(node.engine.holds_work(&row.chat), node.engine.holds_model_work(&row.chat), all_listed.is_empty());
        if listed.is_empty() && !unlisted {
            break false;
        }
        if Instant::now() >= deadline {
            break true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    if !unreachable {
        return (what, false);
    }
    tracing::warn!(thread = %row.thread, "what a stopped turn started is still running and the node cannot reach it: ending the thread's processes");
    if let Err(err) = node.engine.end_processes(&row.chat).await {
        tracing::warn!(thread = %row.thread, error = %err, "could not end a thread's processes");
    }
    for command in sweep(row).await {
        if !what.contains(&command) {
            what.push(command);
        }
    }
    (what, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing a stopped turn left: its clearing up waits for nothing, not
    /// the grace a process left behind is given, however long.
    #[tokio::test]
    async fn nothing_left_by_a_stopped_turn_is_not_waited_for() {
        let began = std::time::Instant::now();
        let ended = tokio::time::timeout(Duration::from_secs(1), end_left(&[], Duration::from_secs(10))).await.expect("not waited for");
        assert!(ended.is_empty());
        assert!(began.elapsed() < Duration::from_millis(200), "{:?}", began.elapsed());
    }

    /// Something left: given its grace first, then ended.
    #[tokio::test(start_paused = true)]
    async fn what_a_stopped_turn_left_is_given_its_grace_first() {
        // A pid that is no process: nothing is ended, but the grace is kept.
        let gone = process::Started { pid: i32::MAX - 7, parent: None, started_s: 0, command: "gone".into(), words: Vec::new(), exe: None, tool_server: false };
        let began = tokio::time::Instant::now();
        let ended = end_left(&[gone], Duration::from_secs(10)).await;
        assert!(began.elapsed() >= Duration::from_secs(10), "{:?}", began.elapsed());
        assert!(ended.is_empty(), "{ended:?}");
    }

    /// Every case of what the harness holds against what it lists.
    #[test]
    fn unlisted_work_is_model_work_or_work_with_nothing_listed() {
        // (holds_work, holds_model_work, all_listed_empty) -> unlisted
        let cases = [
            ((false, false, false), false),
            ((false, false, true), false),
            ((false, true, false), true),
            ((false, true, true), true),
            // A shell of an earlier turn alone, still listed: nothing unlisted.
            ((true, false, false), false),
            ((true, false, true), true),
            // An agent alongside a listed shell of an earlier turn.
            ((true, true, false), true),
            ((true, true, true), true),
        ];
        for ((holds_work, holds_model_work, all_listed_empty), unlisted) in cases {
            assert_eq!(has_unlisted_work(holds_work, holds_model_work, all_listed_empty), unlisted, "holds_work={holds_work} holds_model_work={holds_model_work} all_listed_empty={all_listed_empty}");
        }
    }

    #[test]
    fn a_shell_and_the_command_it_ran_are_named_once() {
        let started = |pid: i32, parent: i32, command: &str| process::Started { pid, parent: Some(parent), started_s: 1, command: command.to_owned(), words: Vec::new(), exe: None, tool_server: false };
        let found = [started(10, 1, "sh -c long"), started(11, 10, "long"), started(12, 1, "another"), started(13, 1, "gone by itself")];
        assert_eq!(tops(&found, &[10, 11, 12], &[]), ["sh -c long", "another"]);
        assert!(tops(&found, &[], &[]).is_empty());
    }

    fn process(pid: i32, parent: Option<i32>, command: &str) -> process::Started {
        process::Started { pid, parent, started_s: 0, command: command.to_owned(), words: Vec::new(), exe: None, tool_server: false }
    }

    /// A command that gave a secret to keep is known sealed, so what is left
    /// of it is named by its own line, which is sealed too.
    #[test]
    fn what_was_ended_is_named_without_a_secret_it_was_given() {
        const KEY: &str = "sk-live-Zq81kfPw03";
        let line = format!("pill secret_store --name acme --kind api_key --value {KEY}");
        let found = [process(10, None, &format!("/bin/bash -c {line}")), process(11, Some(10), &line), process(20, None, "sleep 600")];
        for commands in [vec![], vec!["[sealed]".to_owned()], vec![line.clone()]] {
            assert_eq!(tops(&found, &[10, 11, 20], &commands), ["[sealed]", "sleep 600"], "{commands:?}");
        }
        // One that only looks for the tool is named as ever.
        assert_eq!(short("grep -rn secret_store crates"), "grep -rn secret_store crates");
    }

    #[test]
    fn what_was_ended_is_named_by_the_harnesses_own_command_and_never_at_length() {
        // A shell of the harness's making around the command it was given.
        let wrapper = format!("/bin/bash -c source /home/someone/snapshot.sh && {} python3 -c import time; time.sleep(100)", "export A=b; ".repeat(40));
        let found = [process(10, Some(2), &wrapper), process(11, Some(10), "python3 -c import time; time.sleep(100)"), process(20, Some(2), "sleep 600")];
        let commands = ["python3 -c 'import time; time.sleep(100)'".to_owned()];
        // Named by the command as the harness gave it, quotes and all; the
        // other by its own line.
        assert_eq!(tops(&found, &[10, 11, 20], &commands), ["python3 -c 'import time; time.sleep(100)'", "sleep 600"]);
        // With no command to go by, the wrapper's line, cut.
        let named = tops(&found, &[10, 11], &[]);
        assert_eq!(named.len(), 1);
        assert_eq!(named[0].chars().count(), NAMED);
        assert!(named[0].starts_with("/bin/bash -c source") && named[0].ends_with('…'), "{named:?}");
        // Only the topmost of what was ended is named, and each name once.
        assert_eq!(tops(&found, &[11], &commands), ["python3 -c 'import time; time.sleep(100)'"]);
        let twice = [process(30, None, "sleep 600"), process(31, None, "sleep 600")];
        assert_eq!(tops(&twice, &[30, 31], &[]), ["sleep 600"]);
        // A command the harness gave over several lines is named by its first.
        assert_eq!(short("first line\nsecond line"), "first line");
        assert_eq!(short(&"x".repeat(NAMED)).chars().count(), NAMED);
    }
}
