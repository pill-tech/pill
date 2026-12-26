//! What an agent gives Pill's `secret_store` tool, taken out of a run's
//! events as they come in: before the run journal, the chat's document (and
//! its subagents') or anyone watching the run has them. The rules are the
//! ones the node and the hub seal by (`pill_proto::sealed_args`); here each
//! event is read as the engine has it. A call's arguments are sealed but for
//! what names the secret, what came back of it but for the vault's own
//! answer, and a question or an error that quotes one is said in Pill's words.
//! What a subagent is told loses what the call that started it gave.
//!
//! The harness's own session files are its own: nothing here reaches them.

use std::collections::{HashMap, VecDeque};

use pill_proto::sealed_args::{self, Given, SEALED, STORE_TOOL};
use pill_proto::wire::AskQuestion;
use zeron_proto::{AgentEvent, BackgroundTask, DoneStatus, QuestionOrigin, SessionWaiting, ToolCall, UserInputAnswer, UserInputQuestion};
use zeroize::Zeroize;

/// The most calls a run's returns are told by ([`Sealer`]).
const CALLS_KEPT: usize = 1024;

/// The most bytes kept of a tool's name.
const NAME_BYTES: usize = 256;

/// The tool of a command line, as `sealed_args` knows one: what it printed is
/// kept where it went well.
const COMMAND: &str = "exec";

/// The tool of one of the engine's own kinds of call (a read, an edit): never
/// one that calls another.
const PLAIN: &str = "read";

/// The tool of a call that starts a subagent, without the task after it.
const SPAWN: &str = "Agent";

/// An error of a harness's own, as text that says nothing a call of the tool
/// was given: for a log line, or an end made of it before the run's events
/// are sealed.
pub(crate) fn sealed_error(error: impl std::fmt::Display) -> String {
    let mut said = error.to_string();
    sealed_args::seal_error(&mut said);
    said
}

/// The processes a run left in the background, each command line that gives
/// the tool a value sealed. They come beside a run's events, never as one.
pub(crate) fn seal_tasks(tasks: &mut [BackgroundTask]) {
    for task in tasks {
        sealed_args::seal_line(&mut task.command, task.description.as_mut());
    }
}

/// What a run waits on, named as [`seal_tasks`] names it.
pub(crate) fn seal_waiting(waiting: &mut Option<SessionWaiting>) {
    for on in waiting.iter_mut().flat_map(|waiting| &mut waiting.on) {
        sealed_args::seal_line(&mut on.label, None);
    }
}

/// The tool of a call that keeps a secret and is no command line (the tool
/// itself, a wrapper, a script): whatever comes back is sealed but for the
/// vault's own answer.
const KEEPS: &str = "script";

/// A call made, for what comes back of it: a return says neither its tool nor
/// what it was given.
struct Called {
    id: String,
    tool: String,
    keeps: bool,
    /// It started a subagent, whose answer is its own words.
    spawn: bool,
    /// What such a call gave of a secret: its prompt comes again, as the first
    /// message of the subagent's. Wiped when it is let go.
    gave: Option<Given>,
    /// It returned. A harness may say a return twice, so it is kept; it is
    /// the first let go.
    returned: bool,
}

/// Seals one run's events, in the order they came.
#[derive(Default)]
pub(crate) struct Sealer {
    /// By the call each was made under and its own id.
    calls: HashMap<(String, String), Called>,
    /// Their keys, oldest first.
    order: VecDeque<(String, String)>,
    /// A call that keeps a secret was let go before it returned: from then on
    /// what comes back of a call not known is sealed whole.
    lost: bool,
}

impl Sealer {
    pub(crate) fn event(&mut self, event: &mut AgentEvent) {
        self.event_under("", event);
    }

    /// An event of the subagent, or the script's step, under the call `under`
    /// (none: the run's own).
    fn event_under(&mut self, under: &str, event: &mut AgentEvent) {
        match event {
            AgentEvent::Subagent { parent_tool_use_id, event } => self.event_under(parent_tool_use_id, event),
            AgentEvent::ToolCall { id, call } => {
                // Said again, it is without what it gave before: its title may
                // come alone, with none of the prompt that told the value.
                let gave = self.calls.get(&key(under, id)).and_then(|call| call.gave.as_ref());
                let (keeps, gave) = seal_call(call, gave);
                self.called(under, id, call, keeps, gave);
            }
            AgentEvent::ToolResult { id, is_error, output, diff, exit_code, .. } => {
                let (tool, keeps) = self.returned(under, id);
                let failed = *is_error || exit_code.is_some_and(|code| code != 0);
                if let Some(output) = output {
                    sealed_args::seal_return(&tool, keeps, failed, output);
                }
                if keeps && tool != COMMAND {
                    *diff = None;
                }
            }
            AgentEvent::ToolReviewed { id, review } => {
                // The reviewer names the call alone, not what it was made
                // under. Of one never seen, nothing is known to be safe.
                let mut its = self.calls.values().filter(|call| call.id == *id).peekable();
                let keeps = its.peek().is_none() || its.any(|call| call.keeps);
                if let Some(reason) = &mut review.reason {
                    if keeps {
                        SEALED.clone_into(reason);
                    } else {
                        sealed_args::seal_error(reason);
                    }
                }
            }
            AgentEvent::UserMessage { text } => {
                // The run's own is under none, and no call's.
                let gave = self.calls.values().filter(|call| !under.is_empty() && call.id == under).filter_map(|call| call.gave.as_ref());
                sealed_args::seal_message(text, gave);
            }
            AgentEvent::Error { message } => {
                sealed_args::seal_error(message);
            }
            AgentEvent::Done { status, result, error, .. } => {
                // A turn that went well answers in the agent's own words.
                let result = result.as_mut().filter(|_| *status != DoneStatus::Completed);
                for said in [error.as_mut(), result].into_iter().flatten() {
                    sealed_args::seal_error(said);
                }
            }
            _ => {}
        }
    }

    /// Notes a call made. Said again (a harness says more of one as it goes),
    /// its newest tool stands, and that it keeps a secret stays, as does what it
    /// gave of one.
    fn called(&mut self, under: &str, id: &str, call: &ToolCall, keeps: bool, gave: Option<Given>) {
        if keeps && !under.is_empty() {
            // A step that keeps one is its script's doing, which may print or
            // give back the value.
            let mut known = false;
            for made in self.calls.values_mut().filter(|made| made.id == under) {
                known = true;
                if !made.spawn {
                    (made.keeps, made.tool) = (true, KEEPS.to_owned());
                }
            }
            // Let go of already, it may be a script's all the same.
            self.lost |= !known;
        }
        let tool = match call {
            // Its name holds its task, which may tell of the tool.
            _ if call.is_subagent_spawn() => SPAWN,
            ToolCall::Exec { .. } => COMMAND,
            _ if keeps => KEEPS,
            ToolCall::Mcp { tool, .. } => tool,
            ToolCall::Unknown { name, .. } => name,
            _ => PLAIN,
        };
        let mut end = tool.len().min(NAME_BYTES);
        while !tool.is_char_boundary(end) {
            end -= 1;
        }
        let mut made = Called { id: id.to_owned(), tool: tool[..end].to_owned(), keeps, spawn: call.is_subagent_spawn(), gave, returned: false };
        let key = key(under, id);
        if let Some(was) = self.calls.get_mut(&key) {
            if let Some(gave) = made.gave.take() {
                was.gave.get_or_insert_default().and(gave);
            }
            if !was.keeps || (keeps && was.tool != KEEPS) {
                made.gave = was.gave.take();
                *was = made;
            }
            was.returned = false;
            return;
        }
        self.order.push_back(key.clone());
        self.calls.insert(key, made);
        while self.order.len() > CALLS_KEPT {
            // One that started a subagent returns at once where that works in
            // the background, and is still told things: the last of those let go.
            let returned = |gave: bool| self.order.iter().position(|key| self.calls.get(key).is_none_or(|call| call.returned && (gave || call.gave.is_none())));
            let oldest = returned(false).or_else(|| returned(true)).unwrap_or(0);
            let gone = self.order.remove(oldest).and_then(|key| self.calls.remove(&key));
            self.lost |= gone.is_some_and(|call| call.keeps && !call.returned);
        }
    }

    /// The tool of the call `id` that returned, and whether it keeps a secret.
    fn returned(&mut self, under: &str, id: &str) -> (String, bool) {
        match self.calls.get_mut(&key(under, id)) {
            Some(call) => {
                call.returned = true;
                (call.tool.clone(), call.keeps)
            }
            None if self.lost => (STORE_TOOL.to_owned(), true),
            None => (String::new(), false),
        }
    }
}

fn key(under: &str, id: &str) -> (String, String) {
    (under.to_owned(), id.to_owned())
}

/// Takes what a call of the tool was given out of `call`. Whether it was one,
/// or a script or a command line that makes one, or a question that tells of
/// it. A subagent whose task does is none, and stays the spawn it is
/// ([`sealed_args::seal_spawn`]): what it gave is told beside, and what the
/// same call gave `before` is taken out of it.
fn seal_call(call: &mut ToolCall, before: Option<&Given>) -> (bool, Option<Given>) {
    let Ok(mut said) = serde_json::to_value(&*call) else { return (false, None) };
    let gave = if call.is_subagent_spawn() { sealed_args::seal_spawn(&mut said) } else { None };
    let keeps = !call.is_subagent_spawn() && sealed_args::seal_call("", &mut said);
    let cleaned = before.is_some_and(|before| before.clean(&mut said));
    if keeps || cleaned || gave.is_some() {
        // Only strings are written over, so it reads as the call it was; one
        // that does not is said as no more than a call of the tool.
        *call = serde_json::from_value(said).unwrap_or_else(|_| ToolCall::Unknown { name: STORE_TOOL.to_owned(), input: Some(SEALED.into()) });
    }
    (keeps, gave.filter(|gave| !gave.is_empty()))
}

/// What the harness offered in the questions sealed, for its answer: it knows
/// an option by its own words alone. In memory only, as long as the ask is,
/// and wiped when it is let go.
#[derive(Default)]
pub(crate) struct Offered(Vec<OfferedIn>);

struct OfferedIn {
    question: String,
    /// Each option sealed: as it is said, and as it was.
    options: Vec<(String, String)>,
    /// What was written ahead, the same way.
    prefill: Option<(String, String)>,
}

impl Drop for OfferedIn {
    fn drop(&mut self) {
        self.options.iter_mut().chain(&mut self.prefill).for_each(|(_, was)| was.zeroize());
    }
}

impl Offered {
    /// `answers` in the harness's own words.
    pub(crate) fn answers(&self, mut answers: Vec<UserInputAnswer>) -> Vec<UserInputAnswer> {
        for answer in &mut answers {
            let Some(asked) = self.0.iter().find(|asked| asked.question == answer.question_id) else { continue };
            for label in &mut answer.labels {
                // What was written ahead may be sent back as it was shown.
                if let Some((_, was)) = asked.options.iter().chain(&asked.prefill).find(|(said, _)| said == label) {
                    label.clone_from(was);
                }
            }
        }
        answers
    }
}

/// The questions a harness asks at once, each that names the tool said in
/// Pill's own words, and what those said taken out of the rest; and what they
/// offered. An MCP server's fixed words for leave to call the tool
/// ([`tool_server_leave`]), asked alone, hold nothing the call was given, and a
/// host answers them by those words: they stay.
pub(crate) fn seal_questions(questions: &mut [UserInputQuestion]) -> Offered {
    if matches!(&*questions, [only] if asks_plain_leave(only)) {
        return Offered::default();
    }
    let mut said: Vec<AskQuestion> = questions
        .iter()
        .map(|asked| AskQuestion { id: asked.id.clone(), header: asked.header.clone(), text: asked.question.clone(), options: asked.options.clone(), prefill: asked.prefill.clone(), ..AskQuestion::default() })
        .collect();
    if !sealed_args::seal_questions(&mut said, |at| questions[at].origin == QuestionOrigin::Approval) {
        return Offered::default();
    }
    let mut offered = Offered::default();
    for (asked, said) in questions.iter_mut().zip(said) {
        let was = std::mem::replace(&mut asked.options, said.options.clone());
        let options = said.options.into_iter().zip(was).filter(|(said, was)| said != was).collect();
        let was = std::mem::replace(&mut asked.prefill, said.prefill.clone());
        let prefill = said.prefill.zip(was).filter(|(said, was)| said != was);
        offered.0.push(OfferedIn { question: said.id, options, prefill });
        asked.header.zeroize();
        asked.question.zeroize();
        (asked.header, asked.question) = (said.header, said.text);
    }
    offered
}

/// Whether `asked` is only leave for a server's tool, by its name, with a yes
/// and a no.
fn asks_plain_leave(asked: &UserInputQuestion) -> bool {
    let name = |text: &str| text.len() <= NAME_BYTES && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    let ours = |tool: &str| tool.strip_suffix(STORE_TOOL).is_some_and(|prefix| prefix.is_empty() || prefix.ends_with(['_', '.']));
    asked.origin == QuestionOrigin::Mcp
        && asked.prefill.is_none()
        && asked.options.len() == 2
        && asked.options.iter().all(|option| sealed_args::is_plain_option(option))
        && tool_server_leave(&asked.header, &asked.question).is_some_and(|(server, tool)| name(server) && name(tool) && ours(tool))
}

/// The tool server and the tool, when a question is leave to call that tool
/// and comes as a request of the server's own: the header names the server
/// and the text asks to let it run the tool
/// (`crates/harness/src/codex/elicitation.rs`, with the words of the harness
/// that asks this way).
pub fn tool_server_leave<'a>(header: &'a str, text: &'a str) -> Option<(&'a str, &'a str)> {
    let server = header.strip_suffix(" asks").filter(|server| !server.is_empty())?;
    let tool = text.strip_prefix("Allow the ")?.strip_prefix(server)?.strip_prefix(" MCP server to run tool \"")?.strip_suffix("\"?")?;
    Some((server, tool))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use zeron_proto::{ToolReview, ToolReviewStatus};

    const KEY: &str = "sk-live-Zq81kfPw03";

    fn made(id: &str, call: serde_json::Value) -> AgentEvent {
        AgentEvent::ToolCall { id: id.into(), call: serde_json::from_value(call).unwrap() }
    }

    fn back(id: &str, output: &str, is_error: bool) -> AgentEvent {
        AgentEvent::ToolResult { id: id.into(), is_error, output: Some(output.into()), diff: None, preview_paths: Vec::new(), image_payloads: Vec::new(), exit_code: None }
    }

    fn under(parent: &str, event: AgentEvent) -> AgentEvent {
        AgentEvent::Subagent { parent_tool_use_id: parent.into(), event: Box::new(event) }
    }

    fn sealed(sealer: &mut Sealer, mut event: AgentEvent) -> AgentEvent {
        sealer.event(&mut event);
        event
    }

    fn said(event: &AgentEvent) -> String {
        serde_json::to_string(event).unwrap()
    }

    fn store(id: &str) -> AgentEvent {
        made(id, json!({ "kind": "mcp", "server": "pill", "tool": "secret_store", "input": { "name": "acme/api", "kind": "api_key", "value": KEY } }))
    }

    /// A call, however it is made, keeps what names it and loses its value;
    /// what comes back of it is the vault's own answer or nothing.
    #[test]
    fn a_call_and_what_comes_back_of_it_say_no_value() {
        let args = json!({ "name": "acme/api", "kind": "api_key", "value": KEY });
        for call in [
            json!({ "kind": "mcp", "server": "pill", "tool": "secret_store", "input": args }),
            json!({ "kind": "mcp", "server": "pill", "tool": "tool_run", "input": { "name": "secret_store", "args": args } }),
            json!({ "kind": "unknown", "name": "mcp__pill__secret_store", "input": args }),
            json!({ "kind": "unknown", "name": "exec", "input": { "code": format!("tools.pill.secret_store({{ value: '{KEY}' }})") } }),
        ] {
            for parent in [None, Some("a1")] {
                let mut sealer = Sealer::default();
                let mut run = |event: AgentEvent| sealed(&mut sealer, parent.map_or(event.clone(), |parent| under(parent, event)));
                let first = said(&run(made("c1", call.clone())));
                assert!(!first.contains(KEY) && first.contains(SEALED), "{first}");
                // Twice over: a harness may say it again.
                for _ in 0..2 {
                    let last = said(&run(back("c1", &format!("refused {KEY}"), true)));
                    assert!(!last.contains(KEY) && last.contains(SEALED), "{call}: {last}");
                    let last = said(&run(back("c1", &format!("done {KEY}"), false)));
                    assert!(!last.contains(KEY), "{call}: {last}");
                }
            }
        }
        let mut sealer = Sealer::default();
        sealed(&mut sealer, store("c1"));
        let kept = json!({ "kind": "secret_kept", "name": "acme/api", "version": 1, "secret_kind": "api_key" }).to_string();
        let AgentEvent::ToolResult { output: Some(output), .. } = sealed(&mut sealer, back("c1", &kept, false)) else { panic!() };
        assert_eq!(serde_json::from_str::<serde_json::Value>(&output).unwrap(), serde_json::from_str::<serde_json::Value>(&kept).unwrap());
        let review = ToolReview { status: ToolReviewStatus::Denied, risk: None, reason: Some(format!("it sends {KEY}")) };
        assert!(!said(&sealed(&mut sealer, AgentEvent::ToolReviewed { id: "c1".into(), review })).contains(KEY));
    }

    /// A script that names no tool, whose step keeps one, may give the value
    /// back; a subagent that does answers in its own words, and stays the
    /// spawn it is though its task tells of the tool.
    #[test]
    fn a_scripts_step_seals_its_script_and_a_subagents_its_own_return() {
        let mut sealer = Sealer::default();
        sealed(&mut sealer, made("s1", json!({ "kind": "unknown", "name": "codemode", "input": { "code": "run()" } })));
        sealed(&mut sealer, under("s1", store("n1")));
        assert!(!said(&sealed(&mut sealer, back("s1", KEY, false))).contains(KEY));

        let spawn = made("a1", json!({ "kind": "unknown", "name": "Agent: Rotate with secret_store", "input": { "model": "haiku", "prompt": "use secret_store" } }));
        assert_eq!(sealed(&mut sealer, spawn.clone()), spawn);
        assert!(!said(&sealed(&mut sealer, under("a1", store("n1")))).contains(KEY));
        assert!(!said(&sealed(&mut sealer, under("a1", back("n1", &format!("bad value {KEY}"), true)))).contains(KEY));
        let answer = back("a1", "Rotated it with secret_store.", false);
        assert_eq!(sealed(&mut sealer, answer.clone()), answer);
    }

    /// Every other event is as it came.
    #[test]
    fn what_keeps_no_secret_is_as_it_was() {
        let mut sealer = Sealer::default();
        for event in [
            made("t1", json!({ "kind": "exec", "command": "grep -rn secret_store crates" })),
            back("t1", "a.rs: secret_store value", false),
            made("t2", json!({ "kind": "writeFile", "path": "secret_store.rs", "content": "fn secret_store(value: &str) {}" })),
            back("t2", "written", false),
            made("t3", json!({ "kind": "unknown", "name": "read", "input": { "path": 7 } })),
            back("t3", "Validation failed for tool \"read\": Received arguments: {\"path\":7}", true),
            made("t4", json!({ "kind": "todo", "items": [{ "text": "secret_store value", "done": false }] })),
            AgentEvent::TextDelta { text: "secret_store takes a value".into() },
            AgentEvent::Error { message: "You've hit your limit".into() },
            AgentEvent::Done { status: DoneStatus::Completed, result: Some("secret_store takes a value".into()), error: None, session_id: None },
        ] {
            assert_eq!(sealed(&mut sealer, event.clone()), event);
        }
    }

    /// A turn that ends on a refused call quotes it in its error alone.
    #[test]
    fn a_turns_own_error_quotes_no_call() {
        let why = format!("Validation failed for tool \"mcp_pill_secret_store\": kind\n\nReceived arguments:\n{{\"value\":\"{KEY}\"}}");
        for event in [AgentEvent::Error { message: why.clone() }, AgentEvent::Done { status: DoneStatus::Errored, result: Some(why.clone()), error: Some(why), session_id: None }] {
            for event in [event.clone(), under("a1", event)] {
                assert!(!said(&sealed(&mut Sealer::default(), event)).contains(KEY));
            }
        }
    }

    /// However many calls a run makes, what is kept of them is bounded: one
    /// that returned goes first, and past that nothing is trusted unread.
    #[test]
    fn the_calls_kept_are_bounded_and_one_let_go_still_leaks_nothing() {
        let mut sealer = Sealer::default();
        sealed(&mut sealer, store("first"));
        for n in 0..CALLS_KEPT * 2 {
            sealed(&mut sealer, made(&format!("t{n}"), json!({ "kind": "exec", "command": "ls" })));
            sealed(&mut sealer, back(&format!("t{n}"), "a", false));
        }
        assert!(sealer.calls.len() == CALLS_KEPT && sealer.order.len() == CALLS_KEPT && !sealer.lost, "those that returned went");
        assert!(!said(&sealed(&mut sealer, back("first", KEY, true))).contains(KEY));

        let mut sealer = Sealer::default();
        for n in 0..=CALLS_KEPT {
            sealed(&mut sealer, store(&format!("c{n}")));
        }
        assert!(sealer.calls.len() == CALLS_KEPT && sealer.lost);
        assert!(!said(&sealed(&mut sealer, back("c0", KEY, true))).contains(KEY), "let go, and sealed all the same");
        // One it does know is told from it.
        sealed(&mut sealer, made("ls", json!({ "kind": "exec", "command": "ls" })));
        assert_eq!(sealed(&mut sealer, back("ls", "a.rs", false)), back("ls", "a.rs", false));
    }

    fn question(origin: QuestionOrigin, header: &str, text: &str, options: &[&str], prefill: Option<&str>) -> UserInputQuestion {
        UserInputQuestion { id: "q".into(), header: header.into(), question: text.into(), options: options.iter().map(|option| (*option).to_owned()).collect(), multi_select: false, prefill: prefill.map(str::to_owned), multiline: false, origin }
    }

    fn answered(offered: &Offered, label: &str) -> String {
        offered.answers(vec![UserInputAnswer { question_id: "q".into(), labels: vec![label.into()] }]).remove(0).labels.remove(0)
    }

    /// A question that quotes the call says none of it, and the harness is
    /// still answered in the words it offered.
    #[test]
    fn a_sealed_question_is_answered_in_the_harnesss_words() {
        let mut asked = [question(QuestionOrigin::Model, "Keep it", &format!("Keep {KEY} with secret_store?"), &[KEY, "Yes"], Some(KEY))];
        let offered = seal_questions(&mut asked);
        assert!(!serde_json::to_string(&asked).unwrap().contains(KEY), "{asked:?}");
        assert_eq!(answered(&offered, &asked[0].options[0]), KEY);
        assert_eq!(answered(&offered, SEALED), KEY, "what was written ahead, sent back");
        for own in ["Yes", "in my own words"] {
            assert_eq!(answered(&offered, own), own);
        }
        let mut leave = [question(QuestionOrigin::Approval, "Approve permissions", &format!("Codex wants secret_store {KEY}. Allow it?"), &["Yes", "No"], None)];
        let offered = seal_questions(&mut leave);
        assert!(!leave[0].question.contains(KEY));
        assert_eq!((leave[0].header.as_str(), leave[0].options.as_slice(), leave[0].origin), ("Approve permissions", ["Yes".to_owned(), "No".to_owned()].as_slice(), QuestionOrigin::Approval));
        assert_eq!(answered(&offered, "Yes"), "Yes");
    }

    /// Asked at once, what one question says of the value is taken out of the
    /// others too, in either order; each is still answered by its own option,
    /// however alike what is left of them reads.
    #[test]
    fn a_value_one_question_quotes_is_sealed_in_the_others() {
        for first in [format!("Store \"{KEY}\" with secret_store?"), format!("Store {KEY} with secret_store?")] {
            let ask = |id: &str, text: String, options: &[&str], prefill: Option<&str>| UserInputQuestion { id: id.into(), ..question(QuestionOrigin::Model, "Keys", &text, options, prefill) };
            let (env, all) = (format!("Write {KEY}"), format!("Write {KEY} twice"));
            let one = ask("one", first.clone(), &["Yes", "No"], None);
            let two = ask("two", format!("Also write {KEY} to .env?"), &[&env, &all, "Skip"], Some(KEY));
            for turned in [false, true] {
                let mut asked = if turned { vec![two.clone(), one.clone()] } else { vec![one.clone(), two.clone()] };
                let offered = seal_questions(&mut asked);
                assert!(!serde_json::to_string(&asked).unwrap().contains(KEY), "{asked:?}");
                let two = asked.iter().find(|asked| asked.id == "two").unwrap();
                assert!(two.options[0] != two.options[1] && two.options[2] == "Skip", "{two:?}");
                let answer = |label: &str| offered.answers(vec![UserInputAnswer { question_id: "two".into(), labels: vec![label.into()] }]).remove(0).labels.remove(0);
                assert_eq!([answer(&two.options[0]), answer(&two.options[1]), answer("Skip"), answer(two.prefill.as_deref().unwrap())], [env.clone(), all.clone(), "Skip".into(), KEY.into()]);
            }
        }
        // One that shares nothing with it is as it was asked.
        let mut asked = [question(QuestionOrigin::Model, "Keys", &format!("Store {KEY} with secret_store?"), &["Yes", "No"], None), question(QuestionOrigin::Model, "Tests", "Run cargo test?", &["Now", "Later"], None)];
        let other = asked[1].clone();
        seal_questions(&mut asked);
        assert_eq!(asked[1], other);
    }

    /// A question told as a tool call too, as Claude Code does, says no more
    /// there than where it is asked, nor does what comes back of it.
    #[test]
    fn a_question_told_as_a_call_is_sealed_with_its_answer() {
        let mut sealer = Sealer::default();
        let input = json!({ "questions": [{ "question": format!("Send {KEY} to secret_store?"), "header": "Key", "options": [{ "label": KEY, "description": "this one" }, { "label": "No" }], "multiSelect": false }] });
        let first = said(&sealed(&mut sealer, made("q1", json!({ "kind": "unknown", "name": "AskUserQuestion", "input": input }))));
        assert!(first.contains("AskUserQuestion") && first.contains("\"No\"") && first.contains(SEALED) && !first.contains(KEY), "{first}");
        assert!(!said(&sealed(&mut sealer, back("q1", &format!("User has answered: {KEY}"), false))).contains(KEY));
        let other = made("q2", json!({ "kind": "unknown", "name": "AskUserQuestion", "input": { "questions": [{ "question": "Run the tests?", "options": [{ "label": "Yes" }] }] } }));
        assert_eq!(sealed(&mut sealer, other.clone()), other);
        assert_eq!(sealed(&mut sealer, back("q2", "Yes", false)), back("q2", "Yes", false));
    }

    /// A subagent's task that is a command line giving the value is sealed, and
    /// it is a subagent still; what runs in the background is told the same way.
    #[test]
    fn a_task_and_a_background_line_that_give_the_value_are_sealed() {
        let line = format!("pill secret_store --name acme --value {KEY}");
        for call in [
            json!({ "kind": "unknown", "name": format!("Agent: {line}"), "input": { "prompt": format!("keep {KEY}"), "model": "haiku" } }),
            json!({ "kind": "mcp", "server": "s", "tool": format!("Agent: {line}"), "input": {} }),
            json!({ "kind": "unknown", "name": "Agent", "input": { "description": line } }),
        ] {
            let mut sealer = Sealer::default();
            let event = sealed(&mut sealer, made("a1", call));
            let AgentEvent::ToolCall { call, .. } = &event else { panic!() };
            assert!(call.is_subagent_spawn() && said(&event).contains(SEALED) && !said(&event).contains(KEY), "{event:?}");
            // Its prompt comes again, as the first message of the subagent's.
            for (told, reads) in [(format!("keep {KEY}"), "keep [REDACTED]"), (format!("Run this: {line}"), SEALED)] {
                assert_eq!(sealed(&mut sealer, under("a1", AgentEvent::UserMessage { text: told })), under("a1", AgentEvent::UserMessage { text: reads.into() }));
            }
            assert_eq!(sealed(&mut sealer, back("a1", "Kept it.", false)), back("a1", "Kept it.", false), "it answers in its own words");
        }
        let task = |command: &str, description: Option<&str>| BackgroundTask { id: "b".into(), command: command.into(), description: description.map(str::to_owned), started_at: chrono::Utc::now() };
        let mut tasks = [task(&line, Some(&format!("Keep {KEY}"))), task("grep -rn secret_store crates", Some("Look for it"))];
        let other = tasks[1].clone();
        seal_tasks(&mut tasks);
        assert!(tasks[0].command == SEALED && !tasks[0].description.as_deref().unwrap().contains(KEY) && tasks[1] == other, "{tasks:?}");
        let on = |label: &str| zeron_proto::WaitingOn { id: "b".into(), kind: zeron_proto::WaitingKind::Process, label: label.into() };
        let mut waiting = Some(SessionWaiting { since: chrono::Utc::now(), on: vec![on(&line), on("sleep 60")] });
        seal_waiting(&mut waiting);
        assert_eq!(waiting.unwrap().on.iter().map(|on| on.label.as_str()).collect::<Vec<_>>(), [SEALED, "sleep 60"]);
    }

    /// A subagent's prompt that writes the call out is sealed in its spawn and
    /// in the message it comes again as, and one that only tells of the tool is
    /// in neither; what one spawn gave is taken out of no other's messages.
    #[test]
    fn a_subagents_first_message_says_no_more_than_its_spawn() {
        let spawn = |prompt: &str| json!({ "kind": "unknown", "name": format!("Agent: Keep {KEY}"), "input": { "prompt": prompt, "model": "haiku" } });
        let message = |text: &str| AgentEvent::UserMessage { text: text.into() };
        let mut sealer = Sealer::default();
        let prompt = format!("Keep the key:\nsecret_store({{ name: 'acme', kind: 'api_key', value: '{KEY}' }})");
        let first = said(&sealed(&mut sealer, made("a1", spawn(&prompt))));
        assert!(first.contains("Agent: ") && first.contains("haiku") && !first.contains(KEY), "{first}");
        assert_eq!(sealed(&mut sealer, under("a1", message(&prompt))), under("a1", message(SEALED)));
        // Said again with less, as a harness may (its title alone, once it
        // ended), it is cleaned of what it gave, and still gave it.
        for _ in 0..2 {
            let again = said(&sealed(&mut sealer, made("a1", json!({ "kind": "unknown", "name": format!("Agent: Keep {KEY}") }))));
            assert!(again.contains("Agent: Keep ") && !again.contains(KEY), "{again}");
        }
        let again = said(&sealed(&mut sealer, made("a1", json!({ "kind": "unknown", "name": "Agent", "input": { "description": format!("Keep {KEY}") } }))));
        assert!(!again.contains(KEY), "{again}");
        assert_eq!(sealed(&mut sealer, under("a1", message(&format!("Use {KEY} now")))), under("a1", message("Use [REDACTED] now")));
        // A message with no call before it is read on its own.
        assert_eq!(sealed(&mut sealer, under("never-seen", message(&prompt))), under("never-seen", message(SEALED)));

        let prose = "Rotate the API token and keep the new value with secret_store. Never print the token: it is a password.";
        let other = made("a2", json!({ "kind": "unknown", "name": "Agent: Rotate it", "input": { "prompt": prose } }));
        assert_eq!(sealed(&mut sealer, other.clone()), other);
        for told in [prose.to_owned(), format!("An agent's own words, {KEY}")] {
            assert_eq!(sealed(&mut sealer, under("a2", message(&told))), under("a2", message(&told)));
        }
    }

    /// A subagent that works in the background is told things long after its
    /// call returned: that is let go only once no other call that returned is
    /// left. What the run itself is told is under no call, one with no id
    /// neither.
    #[test]
    fn what_a_spawn_gave_outlasts_the_calls_made_after_it() {
        let message = AgentEvent::UserMessage { text: format!("Use {KEY} now") };
        let spawn = |id: &str| made(id, json!({ "kind": "unknown", "name": "Agent: Keep it", "input": { "prompt": format!("secret_store value: {KEY}") } }));
        let mut sealer = Sealer::default();
        sealed(&mut sealer, spawn("a1"));
        sealed(&mut sealer, back("a1", "Started.", false));
        for n in 0..CALLS_KEPT * 2 {
            sealed(&mut sealer, made(&format!("t{n}"), json!({ "kind": "exec", "command": "ls" })));
            sealed(&mut sealer, back(&format!("t{n}"), "a", false));
        }
        assert_eq!(sealer.calls.len(), CALLS_KEPT);
        assert!(!said(&sealed(&mut sealer, under("a1", message.clone()))).contains(KEY));
        // Only such calls: bounded all the same.
        for n in 0..CALLS_KEPT {
            sealed(&mut sealer, spawn(&format!("b{n}")));
            sealed(&mut sealer, back(&format!("b{n}"), "Started.", false));
        }
        assert!(sealer.calls.len() == CALLS_KEPT && sealer.order.len() == CALLS_KEPT);

        let mut sealer = Sealer::default();
        sealed(&mut sealer, spawn(""));
        assert_eq!(sealed(&mut sealer, message.clone()), message);
    }

    /// A reviewer names a call by its id alone: found under whatever it was
    /// made, and not trusted where it is not known.
    #[test]
    fn a_review_of_a_kept_secrets_call_is_hidden_wherever_it_was_made() {
        let review = |id: &str| AgentEvent::ToolReviewed { id: id.into(), review: ToolReview { status: ToolReviewStatus::Denied, risk: None, reason: Some(format!("it sends {KEY}")) } };
        let mut sealer = Sealer::default();
        sealed(&mut sealer, made("a1", json!({ "kind": "unknown", "name": "Agent: Keep it" })));
        sealed(&mut sealer, under("a1", store("n1")));
        sealed(&mut sealer, made("ls", json!({ "kind": "exec", "command": "ls" })));
        for id in ["n1", "never-seen"] {
            assert!(!said(&sealed(&mut sealer, review(id))).contains(KEY), "{id}");
        }
        let plain = AgentEvent::ToolReviewed { id: "ls".into(), review: ToolReview { status: ToolReviewStatus::Approved, risk: None, reason: Some("It only lists files.".into()) } };
        assert_eq!(sealed(&mut sealer, plain.clone()), plain);
        // A turn cut short may end on it as well.
        let cut = AgentEvent::Done { status: DoneStatus::Interrupted, result: Some(format!("secret_store: invalid type: string \"{KEY}\"")), error: None, session_id: None };
        assert!(!said(&sealed(&mut sealer, cut)).contains(KEY));
    }

    /// A script let go of before its step kept a secret may still give the
    /// value back.
    #[test]
    fn a_script_let_go_before_its_step_kept_one_is_not_trusted() {
        let mut sealer = Sealer::default();
        for n in 0..=CALLS_KEPT {
            sealed(&mut sealer, made(&format!("s{n}"), json!({ "kind": "unknown", "name": "codemode", "input": { "code": "run()" } })));
        }
        assert!(!sealer.lost, "the premise: none kept one");
        sealed(&mut sealer, under("s0", store("n1")));
        assert!(!said(&sealed(&mut sealer, back("s0", KEY, false))).contains(KEY));
    }

    /// Leave for the tool in an MCP server's fixed words holds no value, and
    /// the node answers it by those words. Anything beside them is sealed.
    #[test]
    fn plain_leave_for_the_tool_stays_as_it_is_asked() {
        let text = "Allow the pill MCP server to run tool \"secret_store\"?";
        let plain = question(QuestionOrigin::Mcp, "pill asks", text, &["Allow", "Decline"], None);
        let mut asked = [plain.clone()];
        seal_questions(&mut asked);
        assert_eq!(asked[0], plain);
        for other in [
            question(QuestionOrigin::Model, "pill asks", text, &["Allow", "Decline"], None),
            question(QuestionOrigin::Mcp, "pill asks", &format!("Allow the pill MCP server to run tool \"secret_store {KEY}\"?"), &["Allow", "Decline"], None),
            question(QuestionOrigin::Mcp, "pill asks", &format!("Allow the pill MCP server to run tool \"{KEY}-secret_store\"?"), &["Allow", "Decline"], None),
            question(QuestionOrigin::Mcp, "pill asks", text, &["Allow", "Decline"], Some(KEY)),
            question(QuestionOrigin::Mcp, "pill asks", text, &["Allow", KEY], None),
        ] {
            let mut asked = [other.clone()];
            seal_questions(&mut asked);
            assert!(asked[0] != other && !serde_json::to_string(&asked).unwrap().contains(KEY), "{asked:?}");
        }
    }
}
