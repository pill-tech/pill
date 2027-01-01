//! Why a thread's last turn failed or was interrupted (`TurnOver::reason`),
//! as another thread is told it by the record: a parent of its helper, a
//! project's Hive of a worker or a claim. The words are the hub's, a node's
//! or a program's, and may name the machine, the place or the sandbox
//! provider the turn ran at, which that reader may not be told of. Weighed as
//! the hub's reads weigh the same words of a thread's row
//! (`pill_hub::reads`, `Seer::scrub_last_turn`), before they are cut.
//!
//! What is kept where readers differ (an item's `fenced`, an event) says that
//! a turn failed and never why: who may read why reads it on the thread.

use std::borrow::Cow;

use pill_proto::targets::ExecTarget;
use pill_proto::*;

use super::plain::{machine_seen, Sight};
use super::targets;
use crate::ctx::{Ctx, R};

/// What a thread reads in place of why another thread's last turn failed or
/// was interrupted, where that turn ran, or was to run, on a machine, at a
/// place or with a sandbox provider the reader is not told of.
pub const UNTOLD_TURN: &str = "it ran, or was to run, where this thread is not told of";
/// The same of why a routine's run failed ([`run`]).
pub const UNTOLD_RUN: &str = "it could not go through where it runs, which this thread is not told of";
/// The same of why a routine's watcher waits, or failed ([`watch`]).
pub const UNTOLD_WATCH: &str = "it cannot run where it is to run, which this thread is not told of";

/// How the key of the hub's notice that it takes a thread up again no more
/// after its crashes starts (`crash-spent:{thread}:{seq}`).
pub const CRASH_SPENT: &str = "crash-spent:";
const STOPPED_PICKING_UP: &str = " stopped picking up by itself";
const TRY_AGAIN: &str = ". Send it a message to try again.";
/// The two ways it says its crashes were counted, around the count.
const PICKED_UP_TIMES: (&str, &str) = (" after it was picked up ", " times");
const CRASHES_IN_A_ROW: (&str, &str) = (" after ", " crashes in a row with no progress");

/// The words of a [`CRASH_SPENT`] notice of the thread named `label`: after
/// `crashes` in a row with no progress, or (`in_all`) picked up that often.
/// Every thread that sees the thread reads them, so they never say why it
/// crashed: that is told on the thread's own row, to each as it may be.
pub fn crash_spent_words(label: &str, crashes: u64, in_all: bool) -> String {
    let (before, after) = if in_all { PICKED_UP_TIMES } else { CRASHES_IN_A_ROW };
    format!("{label}{STOPPED_PICKING_UP}{before}{crashes}{after}{TRY_AGAIN}")
}

/// A notice's words as a thread is told them. A hub from before said why the
/// thread crashed in its [`CRASH_SPENT`] notice, in brackets after how often:
/// that is left out. One whose words are not known to end where the reason
/// starts says no more than that a thread stopped. Any other notice's words
/// are its own.
pub fn notice_told<'a>(from: &Actor, key: Option<&str>, text: &'a str) -> Cow<'a, str> {
    if !from.is_hub() || !key.is_some_and(|key| key.starts_with(CRASH_SPENT)) {
        return Cow::Borrowed(text);
    }
    // How often, where `rest` starts with it: its length.
    let counted = |rest: &str| {
        [PICKED_UP_TIMES, CRASHES_IN_A_ROW].into_iter().find_map(|(before, after)| {
            let count = rest.strip_prefix(before)?;
            let digits = count.len() - count.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            (digits > 0 && count[digits..].starts_with(after)).then_some(before.len() + digits + after.len())
        })
    };
    // The first of them: a reason may hold the same words, and a title that
    // does is seen by whoever sees the notice.
    let said = text.find(STOPPED_PICKING_UP).and_then(|at| {
        let how = at + STOPPED_PICKING_UP.len();
        Some(how + counted(&text[how..])?)
    });
    match said {
        Some(end) if &text[end..] == TRY_AGAIN => Cow::Borrowed(text),
        Some(end) => Cow::Owned(format!("{}{TRY_AGAIN}", &text[..end])),
        None => Cow::Owned(format!("A thread{STOPPED_PICKING_UP}{TRY_AGAIN}")),
    }
}

/// Whether `name` stands in `words` as words of its own, not within another.
pub fn stands_in(words: &str, name: &str) -> bool {
    let name = name.trim();
    let within = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    !name.is_empty() && words.match_indices(name).any(|(at, _)| !within(words[..at].chars().next_back()) && !within(words[at + name.len()..].chars().next()))
}

/// Who is told why a turn ended.
pub(crate) struct Reader {
    sight: Sight,
    /// Inside an Isolated VM: told of no machine but by its VM's own reach.
    in_vm: bool,
}

impl Reader {
    /// The thread `row`, as itself.
    pub(crate) fn thread(ctx: &Ctx, row: &Thread) -> R<Reader> {
        Ok(Reader { sight: Sight::of_thread(ctx, row)?, in_vm: targets::caller_in_vm(ctx, row)? })
    }

    /// The Hive of `project`, whichever of its threads hears it, one not open
    /// yet too: by the project's work, inside a VM where its role runs in one.
    pub(crate) fn hive(ctx: &Ctx, project: &ProjectId) -> R<Reader> {
        let in_vm = match crate::may::project_role(ctx, project, ProjectRole::Hive)? {
            Some(hive) => targets::role_in_isolated_vm(ctx, project, &hive.id)?,
            None => false,
        };
        Ok(Reader { sight: Sight::of_work(ctx, Some(project))?, in_vm })
    }

    /// [`Reader::hive`], for what is told to the project's check-in
    /// (`hub::tell_hive`): one there to hear it may be kept in an Isolated VM
    /// of its own, whatever its role is set to.
    pub(crate) fn check_in(ctx: &Ctx, project: &ProjectId) -> R<Reader> {
        let mut hive = Reader::hive(ctx, project)?;
        if let Some(hears) = crate::hub::check_in_told(ctx, project)? {
            hive.in_vm |= targets::caller_in_vm(ctx, &hears)?;
        }
        Ok(hive)
    }

    /// `words`, why `of`'s last turn ended, as this reader is told them:
    /// [`UNTOLD_TURN`] in their place where `of` runs, or is to run, on what
    /// it is not told of, or where they name any such thing.
    fn told(&self, ctx: &Ctx, of: &Thread, words: &str) -> R<String> {
        let told = self.told_each(ctx, &targets::runs_at(ctx, of)?)? && !self.names_untold(ctx, words)?;
        Ok(if told { words } else { UNTOLD_TURN }.to_owned())
    }

    /// Whether it is told of where the stage of `run` that failed runs, as
    /// the hub's reads weigh it (`Seer::scrub_failure`): a gate, a script or
    /// a watcher where it is pinned, a turn where it was tried as it failed
    /// (`Run::tried`; one from before that was kept, where its thread runs
    /// now), one refused at dispatch any of them. Only the hub's own words name a
    /// machine, but no row says which words are whose.
    fn told_run(&self, ctx: &Ctx, run: &Run) -> R<bool> {
        // One never begun is said why by the record, of no machine.
        if run.result == Some(RunResult::Missed) {
            return Ok(true);
        }
        let Some(routine) = ctx.get::<Routine>(run.routine.as_str())? else { return Ok(false) };
        let failed_at = match &run.outcome {
            Some(RoutineRunOutcome::Error { stage, .. }) => Some(*stage),
            _ => None,
        };
        let of = |stage: RoutineErrorStage| failed_at.is_none_or(|at| at == RoutineErrorStage::Dispatch || at == stage);
        if let Some(gate) = routine.gate.as_ref().filter(|_| of(RoutineErrorStage::Gate)) {
            if !self.told_runs_on(ctx, &gate.runs_on)? {
                return Ok(false);
            }
        }
        if let RoutineWhen::Watch(watch) = &routine.when {
            if of(RoutineErrorStage::Watch) && !self.told_runs_on(ctx, &watch.runs_on)? {
                return Ok(false);
            }
        }
        match &routine.does {
            RoutineDoes::Script { runs_on, .. } if of(RoutineErrorStage::Script) => self.told_runs_on(ctx, runs_on),
            RoutineDoes::Turn { .. } if of(RoutineErrorStage::Turn) && !run.tried.is_empty() => self.told_each(ctx, &run.tried),
            RoutineDoes::Turn { .. } if of(RoutineErrorStage::Turn) => self.told_each(ctx, &targets::routine_runs_at(ctx, &routine)?),
            _ => Ok(true),
        }
    }

    /// Whether it is told of where a program is pinned; one pinned nowhere
    /// names none.
    fn told_runs_on(&self, ctx: &Ctx, runs_on: &RoutineRunsOn) -> R<bool> {
        match runs_on {
            RoutineRunsOn::Node { node } => self.told_machine(ctx, node, false),
            RoutineRunsOn::Place { place } => ctx.get::<Place>(place.as_str())?.map_or(Ok(false), |place| self.told_place(ctx, &place)),
            RoutineRunsOn::Kind { .. } | RoutineRunsOn::ProjectDefault => Ok(true),
        }
    }

    /// Whether it is told of a place: of the machine it is on, where it is on
    /// one, and by the place's own reach. A contact's conversation of none.
    fn told_place(&self, ctx: &Ctx, place: &Place) -> R<bool> {
        let machine = match &place.node {
            Some(node) => self.told_machine(ctx, node, false)?,
            None => !self.sight.contact(),
        };
        Ok(machine && self.sight.covers(&place.reach))
    }

    fn told_each(&self, ctx: &Ctx, targets: &[ExecTarget]) -> R<bool> {
        for target in targets {
            if !self.told_target(ctx, target)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn told_machine(&self, ctx: &Ctx, node: &NodeId, isolated: bool) -> R<bool> {
        let bare = !self.in_vm && machine_seen(ctx, node.as_str(), false, Some(&self.sight))?.is_some();
        Ok(bare || (isolated && machine_seen(ctx, node.as_str(), true, Some(&self.sight))?.is_some()))
    }

    fn told_target(&self, ctx: &Ctx, target: &ExecTarget) -> R<bool> {
        match target {
            ExecTarget::Node { node } => self.told_machine(ctx, node, false),
            ExecTarget::Vm { node } => self.told_machine(ctx, node, true),
            ExecTarget::Sandbox { .. } | ExecTarget::SandboxChain { .. } => targets::providers_told(ctx, target, self.sight.told_providers_by()),
            // Of the providers it may use where there are any
            // (`targets::runs_at`): with none, nothing says whose words
            // these are.
            ExecTarget::SandboxAuto => Ok(false),
        }
    }

    /// Whether `words` name a machine, a place or a sandbox provider this
    /// reader is not told of, by the letters alone ([`stands_in`]): so an
    /// ordinary word that is also such a name withholds them whole.
    fn names_untold(&self, ctx: &Ctx, words: &str) -> R<bool> {
        for node in ctx.list::<Node>("1", &[])? {
            if stands_in(words, &node.name) && !self.told_machine(ctx, &node.id, true)? {
                return Ok(true);
            }
        }
        for place in ctx.list::<Place>("1", &[])? {
            if stands_in(words, &place.name) && !self.told_place(ctx, &place)? {
                return Ok(true);
            }
        }
        let providers = ctx.get::<Workspace>(WORKSPACE_KEY)?.map(|ws| ws.sandbox_providers).unwrap_or_default();
        for provider in providers {
            if stands_in(words, &provider.name) && !self.told_target(ctx, &ExecTarget::Sandbox { provider: provider.id })? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// `words`, why `of`'s turn ended, as `reader` is told them. Failing closed:
/// what cannot be weighed is not told, and never refuses the change that
/// tells it.
pub(crate) fn words(ctx: &Ctx, reader: &R<Reader>, of: &Thread, words: &str) -> String {
    let told = reader.as_ref().ok().and_then(|reader| reader.told(ctx, of, words).ok());
    told.unwrap_or_else(|| UNTOLD_TURN.to_owned())
}

/// [`words`], of `of`'s last turn; none where it said no reason.
pub(crate) fn last_turn(ctx: &Ctx, reader: &R<Reader>, of: &Thread) -> Option<String> {
    let said = of.last_turn.as_ref()?.reason.as_deref().filter(|said| !said.trim().is_empty())?;
    Some(words(ctx, reader, of, said))
}

/// [`last_turn`], as `reader`, a thread by its id, is told it: one that is
/// not there is told no reason.
pub(crate) fn last_turn_to(ctx: &Ctx, reader: Option<&ThreadId>, of: &Thread) -> Option<String> {
    let row = ctx.get::<Thread>(reader?.as_str()).ok().flatten()?;
    last_turn(ctx, &Reader::thread(ctx, &row), of)
}

/// Why a routine's `run` failed, as `reader` is told it, failing closed as
/// [`words`] does; none where it said no reason. The words were weighed as
/// they were kept too (`routine::said_of_program`, `targets::turn_untold`),
/// but by the routine's work alone, by where it ran and never by what they
/// name, and as things stood then.
pub(crate) fn run(ctx: &Ctx, reader: &R<Reader>, run: &Run) -> Option<String> {
    let said = run.error.as_deref().filter(|said| !said.trim().is_empty())?;
    let told = |reader: &Reader| -> R<bool> { Ok(reader.told_run(ctx, run)? && !reader.names_untold(ctx, said)?) };
    Some(if weighed(reader, told) { said } else { UNTOLD_RUN }.to_owned())
}

/// Why `routine`'s watcher crashed or backs off, as `reader` is told it: by
/// where it is pinned, the machine it last ran on, and what the words name,
/// failing closed as [`words`] does; none where it did neither.
pub(crate) fn watch(ctx: &Ctx, reader: &R<Reader>, routine: &Routine) -> Option<String> {
    let (said, on) = match routine.watch.as_ref().map(|watch| &watch.status) {
        Some(RoutineWatchStatus::Crashed { last_error, .. }) => (last_error.as_str(), None),
        Some(RoutineWatchStatus::Backoff { node, last_error, .. }) => (last_error.as_str(), Some(node)),
        _ => return None,
    };
    let told = |reader: &Reader| -> R<bool> {
        let pinned = match &routine.when {
            RoutineWhen::Watch(watch) => reader.told_runs_on(ctx, &watch.runs_on)?,
            _ => true,
        };
        let there = match on {
            Some(node) => reader.told_machine(ctx, node, false)?,
            None => true,
        };
        Ok(pinned && there && !reader.names_untold(ctx, said)?)
    };
    Some(if weighed(reader, told) { said } else { UNTOLD_WATCH }.to_owned())
}

/// Whether `reader` is `told`; one that cannot be read or weighed is not.
fn weighed(reader: &R<Reader>, told: impl Fn(&Reader) -> R<bool>) -> bool {
    reader.as_ref().is_ok_and(|reader| told(reader).unwrap_or(false))
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: Option<&str> = Some("crash-spent:thr_01JD0000000000000000000001:7");

    /// What the hub writes now is told as it is; what a hub from before
    /// wrote, without the reason, whatever the reason or the title holds.
    #[test]
    fn a_crash_spent_notice_is_told_without_why() {
        let row = "\"Build it\" stopped picking up by itself after 3 crashes in a row with no progress. Send it a message to try again.";
        let all = "Untitled thread stopped picking up by itself after it was picked up 8 times. Send it a message to try again.";
        assert_eq!((crash_spent_words("\"Build it\"", 3, false).as_str(), crash_spent_words("Untitled thread", 8, true).as_str()), (row, all));
        for now in [row, all] {
            assert!(matches!(notice_told(&Actor::Hub, KEY, now), Cow::Borrowed(told) if told == now));
            let bare = now.strip_suffix(TRY_AGAIN).unwrap();
            for why in ["", "SECRET Mac went away", "exit code 1 (SECRET). Send it a message to try again.", "SECRET stopped picking up by itself after 2 crashes in a row with no progress", "SECRET\u{2026} caf\u{e9}"] {
                assert_eq!(notice_told(&Actor::Hub, KEY, &format!("{bare} ({why}){TRY_AGAIN}")), now, "{why}");
            }
        }
        let titled = "\"It stopped picking up by itself after lunch\" stopped picking up by itself after 3 crashes in a row with no progress (SECRET). Send it a message to try again.";
        for unknown in [titled, "\"Build it\" stopped picking up by itself after many crashes (SECRET).", "\"Build it\" stopped picking up by itself after  crashes in a row with no progress (SECRET)", "SECRET", ""] {
            assert_eq!(notice_told(&Actor::Hub, KEY, unknown), "A thread stopped picking up by itself. Send it a message to try again.", "{unknown}");
        }
    }

    /// Anyone else's notice, and the hub's of anything else, are their own.
    #[test]
    fn any_other_notice_is_told_as_it_is() {
        let text = "\"Build it\" stopped picking up by itself after 3 crashes in a row with no progress (a reason). Send it a message to try again.";
        let thread = Actor::Thread { thread: "thr_01JD0000000000000000000001".parse().unwrap() };
        for (from, key) in [(&thread, KEY), (&Actor::Hub, Some("stuck:thr_01JD0000000000000000000001:7")), (&Actor::Hub, None)] {
            assert!(matches!(notice_told(from, key, text), Cow::Borrowed(told) if told == text), "{from:?} {key:?}");
        }
    }
}
