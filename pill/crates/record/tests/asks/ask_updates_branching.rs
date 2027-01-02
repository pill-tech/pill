//! Asks v2, slice 3b: parts asked only on a branch (`when`), and an open
//! ask changed by its asker while it waits (`ask.update`).
//!
//! A follow-up is asked only while the answer it hangs on says so; the ask
//! waits only on what is asked; answers given together are taken in the
//! order their parts are asked; an answer taken back takes the follow-ups
//! that hung on it with it, unless one was used. An update changes what is
//! not answered, never what is, never who the ask is for, and says why.
//!
//! Run with `cargo test -p pill-record --test asks ask_updates_branching::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

fn raise_json(asker: &ThreadId, fields: Value) -> Command {
    let mut v = json!({ "thread": asker, "title": "Book the launch venue", "context": "The spring launch needs a venue booked by Friday, and the team is waiting on it." });
    for (k, x) in fields.as_object().unwrap() {
        v[k] = x.clone();
    }
    Command::AskRaise(serde_json::from_value(v).expect("an ask"))
}

fn update(ask: &AskId, fields: Value) -> Command {
    let mut v = json!({ "ask": ask, "reason": "The hall fell through, so the venue question changed." });
    for (k, x) in fields.as_object().unwrap() {
        v[k] = x.clone();
    }
    Command::AskUpdate(serde_json::from_value(v).expect("an update"))
}

fn answer(ask: &AskId, part: &str, value: AnswerValue) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: part.into(), value, through: "web".into(), note: String::new(), expect_rev: None })
}

fn many(answers: &[(&AskId, &str, AnswerValue)]) -> Command {
    Command::AskAnswerMany(AskAnswerMany {
        retention_sources: Default::default(),
        kept_files: Vec::new(),
        answers: answers.iter().map(|(ask, part, value)| OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: (*ask).clone(), part: (*part).into(), value: value.clone(), note: String::new(), expect_rev: None }).collect(),
        through: "web".into(),
    })
}

fn take_back(ask: &AskId, part: &str) -> Command {
    Command::AskTakeBack(AskTakeBack { ask: ask.clone(), part: part.into() })
}

fn chosen(option: &str) -> AnswerValue {
    AnswerValue::Chosen { options: vec![option.into()] }
}

fn words(text: &str) -> AnswerValue {
    AnswerValue::Text { text: text.into() }
}

fn ask_of(w: &World, ask: &AskId) -> Ask {
    w.store.all::<Ask>().unwrap().into_iter().find(|a| &a.id == ask).unwrap()
}

fn venue() -> Value {
    json!({ "id": "venue", "kind": "choice", "question": "Which venue?", "options": [
        { "id": "hall", "label": "The old hall", "consequence": "Seats 200, booked today." },
        { "id": "other", "label": "Somewhere else", "consequence": "You name it; we look into it." }
    ] })
}

fn where_then() -> Value {
    json!({ "id": "where", "kind": "text", "question": "Where, then?", "when": { "selected": { "part": "venue", "option": "other" } } })
}

fn budget() -> Value {
    json!({ "id": "budget", "kind": "approve", "action": "Spend up to the venue budget", "does": "Books the venue.", "where": "The venue's site", "undo": "Cancel within a week." })
}

fn invalid(r: &Rejected) -> String {
    match r {
        Rejected::Invalid { reason } | Rejected::Conflict { reason } | Rejected::NotAllowed { reason } => reason.clone(),
        other => panic!("not a reason: {other:?}"),
    }
}

fn conflict(r: &Rejected) -> String {
    match r {
        Rejected::Conflict { reason } => reason.clone(),
        other => panic!("not a conflict: {other:?}"),
    }
}

/// What the hub last queued on a thread to tell it, if anything.
fn told(w: &World, thread: &ThreadId) -> Option<String> {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().queued.iter().rev().find(|m| m.id.starts_with(pill_record::TOLD) && matches!(m.by, Actor::Hub)).map(|m| m.text.clone())
}

fn raised(w: &mut World, fields: Value) -> (ThreadId, AskId) {
    let asker = w.thread(None, "Plan the launch");
    let ask = made(&w.ok(World::agent(&asker), raise_json(&asker, fields)));
    (asker, ask)
}

/// A follow-up is asked only on its branch; the ask is answered once what
/// is asked and required is, a follow-up not taken included.
#[test]
fn a_follow_up_is_asked_only_on_its_branch() {
    let mut w = World::new();
    let (_, ask) = raised(&mut w, json!({ "parts": [venue(), where_then(), budget()] }));
    let a = ask_of(&w, &ask);
    assert_eq!(a.active(), vec![true, false, true]);
    assert_eq!(a.next_part().map(|p| p.id.as_str()), Some("venue"));
    let why = conflict(&w.refused(w.member(), answer(&ask, "where", words("The roof"))));
    assert!(why.contains("not active under the current answers"), "{why}");
    w.ok(w.member(), answer(&ask, "venue", chosen("hall")));
    w.ok(w.member(), answer(&ask, "budget", AnswerValue::Yes));
    let a = ask_of(&w, &ask);
    assert_eq!(a.state, AskState::Answered, "the follow-up not taken is not waited on");
    assert!(a.part("where").unwrap().answer.is_none());

    // The other branch: the follow-up is asked and waited on.
    let (_, ask) = raised(&mut w, json!({ "parts": [venue(), where_then(), budget()] }));
    w.ok(w.member(), answer(&ask, "venue", chosen("other")));
    w.ok(w.member(), answer(&ask, "budget", AnswerValue::Yes));
    assert_eq!(ask_of(&w, &ask).state, AskState::Open, "waits on where");
    assert_eq!(ask_of(&w, &ask).next_part().map(|p| p.id.as_str()), Some("where"));
    w.ok(w.member(), answer(&ask, "where", words("The roof terrace")));
    assert_eq!(ask_of(&w, &ask).state, AskState::Answered);
}

/// Answers given together are taken in the order their parts are asked;
/// one still not asked once the rest are answered refuses them all.
#[test]
fn answers_given_together_open_their_own_follow_ups() {
    let mut w = World::new();
    let (_, ask) = raised(&mut w, json!({ "parts": [venue(), where_then(), budget()] }));
    w.ok(w.member(), many(&[(&ask, "where", words("The roof")), (&ask, "budget", AnswerValue::Yes), (&ask, "venue", chosen("other"))]));
    let a = ask_of(&w, &ask);
    assert_eq!(a.state, AskState::Answered);
    assert_eq!(a.part("where").unwrap().answer.as_ref().unwrap().value, words("The roof"));

    let (_, ask) = raised(&mut w, json!({ "parts": [venue(), where_then(), budget()] }));
    let why = conflict(&w.refused(w.member(), many(&[(&ask, "where", words("The roof")), (&ask, "venue", chosen("hall"))])));
    assert!(why.contains("not active"), "{why}");
    assert!(ask_of(&w, &ask).parts.iter().all(|p| p.answer.is_none()), "none of them stands");
}

fn optional(id: &str, when: Option<Value>) -> Value {
    let mut part = json!({ "id": id, "kind": "choice", "required": false, "question": "Which one?", "options": [
        { "id": "a", "label": "The first", "consequence": "We take the first." },
        { "id": "b", "label": "The second", "consequence": "We take the second." }
    ] });
    if let Some(when) = when {
        part["when"] = when;
    }
    part
}

fn picked(part: &str, option: &str) -> Value {
    json!({ "selected": { "part": part, "option": option } })
}

/// An answer already asked for is not taken before the ones its condition
/// reads: one of them would clear it, and another ask for it again, empty.
#[test]
fn answers_given_together_are_all_kept_whatever_their_order() {
    // Asked while (p0 is not b and p2 is not a) or p1 is a: asked at first,
    // closed by p0 alone, asked again with p1.
    let when = json!({ "any": [{ "all": [{ "not": picked("p0", "b") }, { "not": picked("p2", "a") }] }, picked("p1", "a")] });
    let parts = json!([budget(), optional("note", Some(when)), optional("p0", None), optional("p1", None), optional("p2", None)]);
    let answers = [("note", "a"), ("p0", "b"), ("p1", "a")];
    let mut w = World::new();
    for order in [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
        let (_, ask) = raised(&mut w, json!({ "parts": parts }));
        let batch: Vec<_> = order.iter().map(|i| (&ask, answers[*i].0, chosen(answers[*i].1))).collect();
        let done = w.ok(w.member(), many(&batch));
        let a = ask_of(&w, &ask);
        for (part, option) in answers {
            assert_eq!(a.part(part).unwrap().answer.as_ref().map(|g| &g.value), Some(&chosen(option)), "`{part}`, given in the order {order:?}");
        }
        let events = events_of(&done.events, EventKind::AskPartAnswered);
        assert_eq!(events.len(), 3);
        assert!(events.iter().all(|e| e.detail["cleared"] == json!([])), "nothing is cleared on the way");
    }
}

/// Which parts a command answered, in the order it took them.
fn taken_in_order(done: &Applied) -> Vec<String> {
    events_of(&done.events, EventKind::AskPartAnswered).iter().map(|e| e.detail["part"].as_str().unwrap().to_owned()).collect()
}

/// Only what a condition reads goes ahead of it: the rest are taken in the
/// order given.
#[test]
fn answers_that_read_nothing_of_each_other_keep_the_order_given() {
    let mut w = World::new();
    let parts = json!([budget(), optional("x", Some(picked("b", "b"))), optional("a", None), optional("b", None), optional("c", None)]);
    for (order, taken) in [(["x", "a", "b", "c"], ["a", "b", "x", "c"]), (["c", "b", "x", "a"], ["c", "b", "x", "a"]), (["c", "x", "b", "a"], ["c", "b", "x", "a"])] {
        let (_, ask) = raised(&mut w, json!({ "parts": parts }));
        let done = w.ok(w.member(), many(&order.map(|part| (&ask, part, chosen("b")))));
        assert_eq!(taken_in_order(&done), taken, "given as {order:?}");
    }
}

/// `always` is a yes to one use of a machine's files, and so is one still to
/// be taken: an answer given before that waits on that yes is not cleared
/// midway.
#[test]
fn always_to_come_on_a_machines_files_counts_as_the_yes_it_is_taken_as() {
    let mut w = World::new();
    let asker = w.thread(None, "Plan the launch");
    let host = pill_proto::ask::HOST_FILE_PART;
    let kept = optional("kept", Some(json!({ "any": [{ "not": { "answered": { "part": "q" } } }, { "equals": { "part": host, "value": "yes" } }] })));
    let file = json!({ "id": host, "kind": "approve", "action": "Read /srv/notes.txt on the office machine", "does": "It reads all of it.", "where": "The office machine", "undo": "This once" });
    let ask: AskId = match w.hub(raise_json(&asker, json!({ "parts": [kept, optional("q", None), file] }))).unwrap().output {
        Output::Raised { ask } => ask.id,
        other => panic!("no ask was raised: {other:?}"),
    };
    w.ok(w.member(), answer(&ask, "kept", chosen("a")));
    let done = w.ok(w.member(), many(&[(&ask, "q", chosen("a")), (&ask, host, AnswerValue::Always { limits: Default::default() })]));
    assert_eq!(taken_in_order(&done), ["q", host]);
    let a = ask_of(&w, &ask);
    assert_eq!(a.part("kept").unwrap().answer.as_ref().map(|g| &g.value), Some(&chosen("a")), "never cleared between the two");
    assert_eq!(a.part(host).unwrap().answer.as_ref().map(|g| &g.value), Some(&AnswerValue::Yes));
    assert_eq!(a.state, AskState::Answered);
}

/// A response in the thread is taken as a batch is: each answer after those
/// its part's condition reads, and none given before cleared midway.
#[test]
fn a_response_in_the_thread_is_taken_in_the_order_its_parts_are_asked() {
    let mut w = World::new();
    let respond = |asker: &ThreadId, ask: &AskId, response: Value| Command::ThreadRespond(ThreadRespond { kept_files: Vec::new(), thread: asker.clone(), request: ask.to_string(), response });
    let mut follow = where_then();
    follow["id"] = json!("a_where");
    let (asker, ask) = raised(&mut w, json!({ "parts": [venue(), follow] }));
    let done = w.ok(w.member(), respond(&asker, &ask, json!({ "a_where": "The roof", "venue": { "kind": "chosen", "options": ["other"] } })));
    assert_eq!(taken_in_order(&done), ["venue", "a_where"]);
    let a = ask_of(&w, &ask);
    assert_eq!(a.state, AskState::Answered);
    assert_eq!(a.part("a_where").unwrap().answer.as_ref().map(|g| &g.value), Some(&words("The roof")));

    // `kept` is closed by q alone, and asked again with r.
    let kept = optional("kept", Some(json!({ "any": [{ "not": { "answered": { "part": "q" } } }, { "answered": { "part": "r" } }] })));
    let (asker, ask) = raised(&mut w, json!({ "parts": [budget(), kept, optional("q", None), optional("r", None)] }));
    w.ok(w.member(), answer(&ask, "kept", chosen("a")));
    w.ok(w.member(), respond(&asker, &ask, json!({ "q": { "kind": "chosen", "options": ["a"] }, "r": { "kind": "chosen", "options": ["a"] } })));
    assert!(ask_of(&w, &ask).part("kept").unwrap().answer.is_some(), "asked still, once both are taken");
}

/// A refusal says which part is not asked, and keeps the words the apps
/// know it by.
#[test]
fn a_part_not_asked_is_named_in_the_refusal() {
    let mut w = World::new();
    let (_, ask) = raised(&mut w, json!({ "parts": [venue(), where_then(), budget()] }));
    let alone = conflict(&w.refused(w.member(), answer(&ask, "where", words("The roof"))));
    let batch = conflict(&w.refused(w.member(), many(&[(&ask, "venue", chosen("hall")), (&ask, "where", words("The roof"))])));
    for why in [alone, batch] {
        assert_eq!(why, "that part (`where`) is not active under the current answers");
    }
}

/// An open ask that a batch answers and then asks more of was never
/// answered: it is not shown as new for it. One that was answered is, once.
#[test]
fn a_batch_never_shows_an_ask_as_new_for_what_happens_between_two_answers() {
    let mut w = World::new();
    let (_, ask) = raised(&mut w, json!({ "parts": opens_later() }));
    let before = ask_of(&w, &ask);
    w.pass(MINUTE);
    w.ok(w.member(), many(&[(&ask, "p1", AnswerValue::Yes), (&ask, "p2", chosen("b"))]));
    let a = ask_of(&w, &ask);
    assert_eq!(a.state, AskState::Open);
    assert_eq!((a.surfaced_at, a.surfaced_rev), (before.surfaced_at, before.surfaced_rev));

    let (_, ask) = raised(&mut w, json!({ "parts": opens_later() }));
    w.ok(w.member(), answer(&ask, "p1", AnswerValue::Yes));
    let before = ask_of(&w, &ask);
    w.pass(MINUTE);
    w.ok(w.member(), many(&[(&ask, "p2", chosen("b"))]));
    let a = ask_of(&w, &ask);
    assert_eq!(a.state, AskState::Open);
    assert!(a.surfaced_rev > before.surfaced_rev && a.surfaced_at > before.surfaced_at, "opened again: new in Inbox");
}

/// An answer another one in the batch leaves unasked can never be kept: all
/// of them are refused, whatever their order, and none is dropped unsaid.
#[test]
fn an_answer_the_rest_of_the_batch_closes_refuses_them_all() {
    let mut w = World::new();
    let unless = json!({ "id": "why", "kind": "text", "required": false, "question": "Why no venue yet?", "when": { "not": { "answered": { "part": "venue" } } } });
    for why_first in [true, false] {
        let (_, ask) = raised(&mut w, json!({ "parts": [venue(), unless] }));
        let mut batch = vec![(&ask, "why", words("Still comparing.")), (&ask, "venue", chosen("hall"))];
        if !why_first {
            batch.reverse();
        }
        let why = conflict(&w.refused(w.member(), many(&batch)));
        assert!(why.contains("not active"), "{why}");
        assert!(ask_of(&w, &ask).parts.iter().all(|p| p.answer.is_none()), "none of them stands");
    }
}

/// An answer given before the batch is not cleared for being closed between
/// two of its answers: only for where the whole batch leaves it.
#[test]
fn an_earlier_answer_the_whole_batch_keeps_asked_is_not_cleared_midway() {
    let mut w = World::new();
    // `kept` is closed by q alone, and asked again with p, which reads q.
    let kept = optional("kept", Some(json!({ "any": [{ "not": { "answered": { "part": "q" } } }, { "answered": { "part": "p" } }] })));
    let p = optional("p", Some(json!({ "not": picked("q", "b") })));
    let parts = json!([budget(), kept, p, optional("q", None)]);
    for p_first in [true, false] {
        let (_, ask) = raised(&mut w, json!({ "parts": parts }));
        w.ok(w.member(), answer(&ask, "kept", chosen("a")));
        let mut batch = vec![(&ask, "p", chosen("a")), (&ask, "q", chosen("a"))];
        if !p_first {
            batch.reverse();
        }
        w.ok(w.member(), many(&batch));
        assert!(ask_of(&w, &ask).parts.iter().filter(|p| p.id != "budget").all(|p| p.answer.is_some()), "p first: {p_first}");
    }
    // Closed by the whole batch, it is cleared, and said to be.
    let (_, ask) = raised(&mut w, json!({ "parts": parts }));
    w.ok(w.member(), answer(&ask, "kept", chosen("a")));
    let done = w.ok(w.member(), many(&[(&ask, "budget", AnswerValue::Yes), (&ask, "q", chosen("b"))]));
    assert!(ask_of(&w, &ask).part("kept").unwrap().answer.is_none());
    let cleared: Vec<_> = events_of(&done.events, EventKind::AskPartAnswered).iter().map(|e| (e.detail["part"].clone(), e.detail["cleared"].clone())).collect();
    assert_eq!(cleared, vec![(json!("budget"), json!([])), (json!("q"), json!(["kept"]))], "by the answer that closed it");
}

/// Asks of every shape, answered some before and some together in any
/// order: taken exactly when all of the batch is asked at the end, and then
/// every answer still asked is kept.
#[test]
fn a_batch_is_taken_exactly_when_all_of_it_can_be_kept() {
    struct Rng(u64);
    impl Rng {
        fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 16) as usize % n
        }
    }
    fn condition(rng: &mut Rng, ids: &[String], deep: usize) -> Value {
        match rng.below(if deep < 2 { 6 } else { 3 }) {
            0 => json!({ "answered": { "part": ids[rng.below(ids.len())] } }),
            1 | 2 => picked(&ids[rng.below(ids.len())], ["a", "b"][rng.below(2)]),
            3 => json!({ "not": condition(rng, ids, deep + 1) }),
            n => json!({ (if n == 4 { "any" } else { "all" }): [condition(rng, ids, deep + 1), condition(rng, ids, deep + 1)] }),
        }
    }
    let mut rng = Rng(0x5eed_cafe);
    let mut w = World::new();
    let (mut taken, mut refused) = (0, 0);
    for case in 0..400 {
        // A record of few asks, so each case stays quick.
        if case % 20 == 0 {
            w = World::new();
        }
        // Conditions read any part before it in `ids`; the ask lists them
        // in another order.
        let ids: Vec<String> = (0..3 + rng.below(4)).map(|i| format!("q{i}")).collect();
        let mut parts = vec![budget()];
        for (i, id) in ids.iter().enumerate() {
            let when = (i > 0 && rng.below(3) > 0).then(|| condition(&mut rng, &ids[..i], 0));
            let at = rng.below(parts.len() + 1);
            parts.insert(at, optional(id, when));
        }
        let (_, ask) = raised(&mut w, json!({ "parts": parts }));
        let mut batch: Vec<(&str, AnswerValue)> = Vec::new();
        for id in &ids {
            let value = chosen(["a", "b"][rng.below(2)]);
            match rng.below(4) {
                0 if ask_of(&w, &ask).part_is_active(id) => drop(w.ok(w.member(), answer(&ask, id, value))),
                1 | 2 => {
                    let at = rng.below(batch.len() + 1);
                    batch.insert(at, (id, value));
                }
                _ => {}
            }
        }
        if batch.is_empty() {
            continue;
        }
        // Where the batch would leave the ask, all of it given at once.
        let before = ask_of(&w, &ask);
        let value_of = |p: &Part| p.answer.as_ref().map(|g| g.value.clone()).or_else(|| batch.iter().find(|(id, _)| *id == p.id).map(|(_, v)| v.clone()));
        let values: Vec<Option<AnswerValue>> = before.parts.iter().map(value_of).collect();
        let on = active_parts(&before.parts.iter().zip(&values).map(|(p, v)| (p.id.as_str(), p.when.as_ref(), v.as_ref())).collect::<Vec<_>>());
        let all_asked = before.parts.iter().zip(&on).all(|(p, on)| *on || !batch.iter().any(|(id, _)| *id == p.id));
        let command = many(&batch.iter().map(|(id, v)| (&ask, *id, v.clone())).collect::<Vec<_>>());
        if all_asked {
            taken += 1;
            w.ok(w.member(), command);
            let expected: Vec<_> = values.into_iter().zip(&on).map(|(v, on)| v.filter(|_| *on)).collect();
            let kept: Vec<_> = ask_of(&w, &ask).parts.iter().map(|p| p.answer.as_ref().map(|g| g.value.clone())).collect();
            assert_eq!(kept, expected, "case {case}: {parts:?} given {batch:?}");
        } else {
            refused += 1;
            conflict(&w.refused(w.member(), command));
            assert_eq!(ask_of(&w, &ask).parts, before.parts, "case {case}: none of a refused batch stands");
        }
    }
    assert!(taken > 100 && refused > 50, "both ways are tried: {taken} taken, {refused} refused");
}

/// Taken back, an answer takes the follow-ups that hung on it with it, and
/// the asker hears of each; once a follow-up's answer is used, it is not.
#[test]
fn taking_an_answer_back_clears_its_follow_ups_unless_one_was_used() {
    let mut w = World::new();
    let (asker, ask) = raised(&mut w, json!({ "parts": [venue(), where_then(), budget()] }));
    w.ok(w.member(), answer(&ask, "venue", chosen("other")));
    w.ok(w.member(), answer(&ask, "where", words("The roof terrace")));
    w.ok(w.member(), answer(&ask, "budget", AnswerValue::Yes));
    assert_eq!(ask_of(&w, &ask).state, AskState::Answered);
    let back = w.ok(w.member(), take_back(&ask, "venue"));
    let taken = events_of(&back.events, EventKind::AskTakenBack);
    assert_eq!(taken[0].detail["cleared"], json!(["where"]));
    let a = ask_of(&w, &ask);
    assert_eq!(a.state, AskState::Open);
    assert!(a.part("venue").unwrap().answer.is_none() && a.part("where").unwrap().answer.is_none());
    assert!(a.part("budget").unwrap().answer.is_some(), "a part that did not hang on it keeps its answer");
    let told = told(&w, &asker).expect("the asker is told");
    assert!(told.contains("The roof terrace") && told.contains("Do not act on any answer to it"), "{told}");

    // A follow-up that acts, used: what it hung on is not taken back.
    let go = json!({ "id": "go", "kind": "approve", "action": "Book the other venue", "does": "Books it.", "where": "Its site", "undo": "Cancel it.", "when": { "selected": { "part": "venue", "option": "other" } } });
    let (_, ask) = raised(&mut w, json!({ "parts": [venue(), go] }));
    w.ok(w.member(), answer(&ask, "venue", chosen("other")));
    w.ok(w.member(), answer(&ask, "go", AnswerValue::Yes));
    let used = w.hub(Command::HubAnswerUsed(AnswerUse { ask: ask.clone(), part: "go".into(), draft: None, spend: None, last_message: None, unapplied: None })).unwrap();
    assert!(matches!(used.output, Output::AnswerUsed), "{:?}", used.output);
    let why = conflict(&w.refused(w.member(), take_back(&ask, "venue")));
    assert!(why.contains("already used"), "{why}");
    assert!(ask_of(&w, &ask).part("venue").unwrap().answer.is_some());
}

/// An answer that closes a branch clears what was given on it.
#[test]
fn an_answer_that_closes_a_branch_clears_it() {
    let mut w = World::new();
    let unless = json!({ "id": "why", "kind": "text", "required": false, "question": "Why no venue yet?", "when": { "not": { "answered": { "part": "venue" } } } });
    let (_, ask) = raised(&mut w, json!({ "parts": [venue(), unless] }));
    w.ok(w.member(), answer(&ask, "why", words("Still comparing.")));
    let given = w.ok(w.member(), answer(&ask, "venue", chosen("hall")));
    assert_eq!(events_of(&given.events, EventKind::AskPartAnswered)[0].detail["cleared"], json!(["why"]));
    let a = ask_of(&w, &ask);
    assert!(a.part("why").unwrap().answer.is_none());
    assert_eq!(a.state, AskState::Answered);
}

/// Conditions are checked as the ask is raised: parts the ask has, no
/// cycle, a required part asked first; an ask written before reads as it was.
#[test]
fn branches_are_checked_as_an_ask_is_raised() {
    let mut w = World::new();
    let asker = w.thread(None, "Plan the launch");
    let mut refused = |parts: Value| invalid(&w.refused(World::agent(&asker), raise_json(&asker, json!({ "parts": parts }))));
    let gone = json!({ "id": "where", "kind": "text", "question": "Where?", "when": { "answered": { "part": "nowhere" } } });
    assert!(refused(json!([venue(), gone])).contains("`nowhere`"));
    let me = json!({ "id": "where", "kind": "text", "question": "Where?", "when": { "answered": { "part": "where" } } });
    assert!(refused(json!([venue(), me])).contains("its own answer"));
    let a = json!({ "id": "a", "kind": "text", "question": "A?", "when": { "answered": { "part": "b" } } });
    let b = json!({ "id": "b", "kind": "text", "question": "B?", "when": { "answered": { "part": "a" } } });
    assert!(refused(json!([venue(), a, b])).contains("cycle"));
    let optional = json!({ "id": "note", "kind": "text", "required": false, "question": "Anything else?" });
    let later = json!({ "id": "later", "kind": "text", "question": "Then what?", "when": { "answered": { "part": "note" } } });
    assert!(refused(json!([optional, later])).contains("required part is asked before anything is answered"));
    let deep = (0..9).fold(json!({ "answered": { "part": "venue" } }), |w, _| json!({ "not": w }));
    let deep = json!({ "id": "deep", "kind": "text", "question": "Deep?", "when": deep });
    assert!(refused(json!([venue(), deep])).contains("8 deep"));

    // Written before `when`: every part asked, as before; none is written.
    let (_, ask) = raised(&mut w, json!({ "parts": [venue(), budget()] }));
    let row = serde_json::to_value(ask_of(&w, &ask)).unwrap();
    assert!(row["parts"].as_array().unwrap().iter().all(|p| p.get("when").is_none()) && row.get("updates").is_none());
    let mut old = row.clone();
    old.as_object_mut().unwrap().remove("updates");
    let back: Ask = serde_json::from_value(old).unwrap();
    assert_eq!(back.active(), vec![true, true]);
}

/// The asker changes its open ask: title, brief, blocks and unanswered
/// parts, each line kept with why; the member sees it as it now is.
#[test]
fn an_asker_updates_its_open_ask_and_says_why() {
    let mut w = World::new();
    let (asker, ask) = raised(&mut w, json!({ "parts": [venue(), where_then(), budget()] }));
    let changed = w.ok(
        World::agent(&asker),
        update(&ask, json!({
            "title": "Book the launch venue (hall gone)",
            "blocks": [{ "kind": "link", "url": "https://example.com/venues", "title": "Venues near the office" }],
            "replace_parts": [{ "id": "where", "kind": "text", "question": "Which venue instead, and why?", "when": { "selected": { "part": "venue", "option": "other" } } }],
            "remove_parts": ["budget"],
            "add_parts": [{ "kind": "approve", "action": "Hold the date", "does": "Holds the 4th with the venue.", "where": "The venue", "undo": "Release it." }],
        })),
    );
    assert!(matches!(changed.output, Output::Done), "{:?}", changed.output);
    let a = ask_of(&w, &ask);
    assert_eq!(a.title, "Book the launch venue (hall gone)");
    assert_eq!(a.parts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec!["venue", "where", "p3"], "a new part is numbered on");
    assert_eq!(a.blocks.len(), 1);
    assert_eq!(a.updates.len(), 1);
    let note = &a.updates[0];
    assert_eq!(note.reason, "The hall fell through, so the venue question changed.");
    assert_eq!(note.summary, vec!["Updated title", "Updated review blocks", "Removed part budget", "Updated part where", "Added part p3"]);
    assert_eq!(note.by, World::agent(&asker));
    let event = &events_of(&changed.events, EventKind::AskUpdated)[0];
    assert_eq!(event.detail["summary"], json!(note.summary));
    // Who it is for, and how, stay as raised.
    let before = ask_of(&w, &ask);
    assert_eq!((before.to.clone(), before.gate.clone(), before.for_hive.clone(), before.blocking), (None, None, None, false));

    // The member may change it too; nothing new is skipped.
    let same = w.ok(w.member(), update(&ask, json!({ "title": "Book the launch venue (hall gone)" })));
    assert!(matches!(same.output, Output::Skipped { .. }), "{:?}", same.output);
    w.ok(w.member(), update(&ask, json!({ "brief": { "context": "The spring launch needs a venue by Friday; the old hall cancelled on us this morning." } })));
    let a = ask_of(&w, &ask);
    assert_eq!(a.updates.last().unwrap().summary, vec!["Updated context"]);
    assert_eq!(a.updates.last().unwrap().by, w.member());

    // Each is kept, up to the most an ask is updated; past that it is raised anew.
    for n in a.updates.len()..ASK_UPDATES_MOST {
        w.ok(World::agent(&asker), update(&ask, json!({ "title": format!("Book the launch venue ({n})") })));
    }
    let a = ask_of(&w, &ask);
    assert_eq!(a.updates.len(), ASK_UPDATES_MOST);
    assert_eq!(a.updates.last().unwrap().summary, vec!["Updated title"]);
    let why = conflict(&w.refused(World::agent(&asker), update(&ask, json!({ "title": "Once more" }))));
    assert!(why.contains("at most 64 times"), "{why}");
}

/// What an update may not do: another thread's ask, a closed one, a
/// harness's, an answered part, routing parts, a broken branch, an unseen
/// page, a context no one could read cold, nothing left to answer.
#[test]
fn an_update_is_refused_where_it_would_change_what_it_may_not() {
    let mut w = World::new();
    let (asker, ask) = raised(&mut w, json!({ "parts": [venue(), where_then(), budget()] }));
    let other = w.thread(None, "Someone else");
    let refused = |w: &mut World, actor: Actor, fields: Value| w.refused(actor, update(&ask, fields));
    let r = refused(&mut w, World::agent(&other), json!({ "title": "Mine now" }));
    assert!(matches!(r, Rejected::NotAllowed { .. }), "{r:?}");
    assert!(invalid(&refused(&mut w, World::agent(&asker), json!({ "reason": "  ", "title": "X" }))).contains("`reason`"));
    w.ok(w.member(), answer(&ask, "venue", chosen("other")));
    assert!(conflict(&refused(&mut w, World::agent(&asker), json!({ "remove_parts": ["venue"] }))).contains("answered parts stay"));
    assert!(conflict(&refused(&mut w, World::agent(&asker), json!({ "replace_parts": [{ "id": "venue", "kind": "text", "question": "Venue?" }] }))).contains("answered parts stay"));
    assert!(invalid(&refused(&mut w, World::agent(&asker), json!({ "add_parts": [{ "kind": "draft", "recipient": "Dana", "text": "Hi" }] }))).contains("ask of its own"));
    assert!(invalid(&refused(&mut w, World::agent(&asker), json!({ "add_parts": [{ "kind": "text", "question": "?", "when": { "answered": { "part": "gone" } } }] }))).contains("`gone`"));
    assert!(invalid(&refused(&mut w, World::agent(&asker), json!({ "brief": { "context": "TBD" } }))).contains("context"));
    // Nothing required left to answer: an update never answers an ask.
    w.ok(w.member(), answer(&ask, "where", words("The roof")));
    assert!(invalid(&refused(&mut w, World::agent(&asker), json!({ "remove_parts": ["budget"] }))).contains("never answers an ask"));
    // A page it cannot see is no page.
    let sealed = w.project("Sealed one");
    let compartment = made::<CompartmentId>(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Sealed".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: sealed.clone(), compartment: Some(compartment) }));
    let page: PageId = made(&w.ok(
        w.member(),
        Command::PageCreate(PageCreate { retention_sources: Default::default(), id: None, project: Some(sealed), thread: None, title: "secret.md".into(), kind: "markdown".into(), content: None, blob: format!("sha256:{}", "1".repeat(64)), inline: false }),
    ));
    let r = refused(&mut w, World::agent(&asker), json!({ "add_parts": [{ "kind": "page", "page": page }] }));
    assert!(matches!(r, Rejected::NotFound { .. }), "{r:?}");
    // Answered, it is closed to updates.
    w.ok(w.member(), answer(&ask, "budget", AnswerValue::Yes));
    assert!(conflict(&refused(&mut w, World::agent(&asker), json!({ "title": "Too late" }))).contains("answered or withdrawn"));

    // A harness's own request stays as it asked.
    let harness = w.thread(None, "A harness asks");
    let theirs: AskId = made(&w.hub(raise_json(&harness, json!({ "parts": [budget()] }))).unwrap());
    let r = w.refused(World::agent(&harness), update(&theirs, json!({ "title": "Changed" })));
    assert!(matches!(r, Rejected::NotAllowed { .. }), "{r:?}");
}

fn answer_seen(ask: &AskId, part: &str, value: AnswerValue, seen: Revision) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: part.into(), value, through: "web".into(), note: String::new(), expect_rev: Some(seen) })
}

/// `p1` required; `p2` optional, whose `b` opens a required `p3`.
fn opens_later() -> Value {
    json!([
        { "id": "p1", "kind": "approve", "action": "Book the hall", "does": "Books it.", "where": "The hall's site", "undo": "Cancel it." },
        { "id": "p2", "kind": "choice", "required": false, "question": "Catering too?", "options": [
            { "id": "a", "label": "No catering", "consequence": "Guests bring their own." },
            { "id": "b", "label": "Catering", "consequence": "We order food; how many is asked next." }
        ] },
        { "id": "p3", "kind": "text", "question": "How many guests?", "when": { "selected": { "part": "p2", "option": "b" } } }
    ])
}

/// An ask for a gate stays as it was raised: what the gate judges is never
/// rewritten in place, by anyone.
#[test]
fn an_ask_for_a_gate_is_never_updated() {
    let mut w = World::new();
    let (asker, ask) = raised(&mut w, json!({ "gate": "irreversible", "parts": [budget()] }));
    assert_eq!(ask_of(&w, &ask).gate.as_deref(), Some("irreversible"));
    assert!(!ask_of(&w, &ask).record_raised, "the thread raised it");
    for actor in [World::agent(&asker), w.member()] {
        let r = w.refused(actor, update(&ask, json!({ "title": "Something gentler" })));
        assert!(matches!(&r, Rejected::NotAllowed { reason } if reason.contains("gate")), "{r:?}");
    }
}

/// Answers given together are decided by where they leave the ask: a
/// follow-up one of them opens keeps it open, unclaimed; an answered ask a
/// later answer reopens says so to its asker; one whose parts went together
/// is never reopened.
#[test]
fn an_answer_that_opens_a_required_follow_up_keeps_the_ask_open() {
    let mut w = World::new();
    let (asker, ask) = raised(&mut w, json!({ "parts": opens_later() }));
    let batch = w.ok(w.member(), many(&[(&ask, "p1", AnswerValue::Yes), (&ask, "p2", chosen("b"))]));
    assert!(matches!(batch.output, Output::Batch { answered: 0, .. }), "{:?}", batch.output);
    assert!(events_of(&batch.events, EventKind::AskAnswered).is_empty());
    assert_eq!(ask_of(&w, &ask).state, AskState::Open);
    assert!(told(&w, &asker).is_none(), "never told it was answered");
    w.ok(w.member(), answer(&ask, "p3", words("About 80")));
    assert_eq!(ask_of(&w, &ask).state, AskState::Answered);

    // Answered first, then reopened by a later optional answer.
    let (asker, ask) = raised(&mut w, json!({ "parts": opens_later() }));
    let first = w.ok(w.member(), answer(&ask, "p1", AnswerValue::Yes));
    assert_eq!(events_of(&first.events, EventKind::AskAnswered).len(), 1);
    let again = w.ok(w.member(), answer(&ask, "p2", chosen("b")));
    assert!(events_of(&again.events, EventKind::AskAnswered).is_empty());
    assert_eq!(ask_of(&w, &ask).state, AskState::Open);
    let said = told(&w, &asker).expect("told");
    assert!(said.contains("It is open again until part `p3` is answered"), "{said}");

    // Together, given in one step in any order: taken.
    for order in [["p1", "p2", "p3"], ["p2", "p1", "p3"]] {
        let (_, ask) = raised(&mut w, json!({ "together": true, "parts": opens_later() }));
        let value = |part: &str| match part {
            "p1" => AnswerValue::Yes,
            "p2" => chosen("b"),
            _ => words("About 80"),
        };
        let batch = w.ok(w.member(), many(&order.map(|part| (&ask, part, value(part)))));
        assert!(matches!(batch.output, Output::Batch { answered: 1, .. }), "{order:?}: {:?}", batch.output);
        assert_eq!(ask_of(&w, &ask).state, AskState::Answered, "{order:?}");
    }
    // Together: answered as one, and never reopened.
    let (_, ask) = raised(&mut w, json!({ "together": true, "parts": opens_later() }));
    w.ok(w.member(), answer(&ask, "p1", AnswerValue::Yes));
    assert_eq!(ask_of(&w, &ask).state, AskState::Answered);
    let why = conflict(&w.refused(w.member(), answer(&ask, "p2", chosen("b"))));
    assert!(why.contains("already answered together"), "{why}");
    assert!(ask_of(&w, &ask).part("p2").unwrap().answer.is_none());
}

/// An answer that closes a branch of an answered ask tells the asker which
/// answers no longer hold.
#[test]
fn answers_a_closed_branch_takes_back_are_told() {
    let mut w = World::new();
    let unless = json!({ "id": "why", "kind": "text", "required": false, "question": "Why no catering?", "when": { "not": { "answered": { "part": "food" } } } });
    let food = json!({ "id": "food", "kind": "text", "required": false, "question": "What food?" });
    let (asker, ask) = raised(&mut w, json!({ "parts": [budget(), unless, food] }));
    w.ok(w.member(), answer(&ask, "budget", AnswerValue::Yes));
    w.ok(w.member(), answer(&ask, "why", words("Guests eat before.")));
    w.ok(w.member(), answer(&ask, "food", words("Sandwiches")));
    let said = told(&w, &asker).expect("told");
    assert!(said.contains("no longer hold") && said.contains("Guests eat before."), "{said}");
}

/// An answer made against a part's older words is refused once its asker
/// rewrote it; parts it did not touch take answers as before.
#[test]
fn an_answer_to_a_part_rewritten_since_it_was_read_is_refused() {
    let mut w = World::new();
    let (asker, ask) = raised(&mut w, json!({ "parts": [venue(), budget()] }));
    let seen = ask_of(&w, &ask).rev;
    let mut rewritten = budget();
    rewritten["does"] = json!("Books the venue and pays the deposit today.");
    w.ok(World::agent(&asker), update(&ask, json!({ "replace_parts": [rewritten] })));
    let now = ask_of(&w, &ask);
    assert_eq!(now.part("budget").unwrap().updated_rev, now.rev, "marked with the update's revision");
    assert!(now.part("venue").unwrap().updated_rev.is_zero(), "an untouched part is not");
    let why = conflict(&w.refused(w.member(), answer_seen(&ask, "budget", AnswerValue::Yes, seen)));
    assert!(why.contains("updated while you were answering"), "{why}");
    let r = w.refused(
        w.member(),
        Command::AskAnswerMany(AskAnswerMany { retention_sources: Default::default(), kept_files: Vec::new(), answers: vec![OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: ask.clone(), part: "budget".into(), value: AnswerValue::Yes, note: String::new(), expect_rev: Some(seen) }], through: "web".into() }),
    );
    assert!(matches!(r, Rejected::Conflict { .. }), "{r:?}");
    w.ok(w.member(), answer_seen(&ask, "venue", chosen("hall"), seen));
    w.ok(w.member(), answer_seen(&ask, "budget", AnswerValue::Yes, now.rev));
    assert_eq!(ask_of(&w, &ask).state, AskState::Answered);
}

/// A part's id is never given again, across updates.
#[test]
fn a_removed_parts_id_is_never_given_again() {
    let mut w = World::new();
    let (asker, ask) = raised(&mut w, json!({ "parts": [
        { "kind": "approve", "action": "Book it", "does": "Books it.", "where": "The site", "undo": "Cancel it." },
        { "kind": "text", "question": "Which date?" }
    ] }));
    assert_eq!(ask_of(&w, &ask).parts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec!["p1", "p2"]);
    w.ok(World::agent(&asker), update(&ask, json!({ "remove_parts": ["p2"] })));
    assert_eq!(ask_of(&w, &ask).retired_parts, vec!["p2"]);
    w.ok(World::agent(&asker), update(&ask, json!({ "add_parts": [{ "kind": "text", "question": "Which week?" }] })));
    assert_eq!(ask_of(&w, &ask).parts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec!["p1", "p3"]);
    let why = invalid(&w.refused(World::agent(&asker), update(&ask, json!({ "add_parts": [{ "id": "p2", "kind": "text", "question": "Which month?" }] }))));
    assert!(why.contains("`p2`"), "{why}");
}

/// Rows from before an ask was marked as the record's: an approval to send
/// and a command's change are still never updated.
#[test]
fn rows_from_before_the_mark_are_still_never_updated() {
    let dir = std::env::temp_dir().join(format!("pill-ask-updates-legacy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    // An approval naming a send's key, as a legacy pre-mark row
    // (`record_raised: false`) kept one (a thread's own ask names none now,
    // `ask::reserved_actions_refused`: written into the row below).
    let (asker, send) = raised(&mut w, json!({ "parts": [{ "id": "send", "kind": "approve", "action": "Send it", "does": "Sends it.", "where": "iMessage", "undo": "Nothing to undo." }] }));
    // A command's change: an outcome Hive proposed.
    let launch = w.project("Spring launch");
    let hive = w.discussion(&launch, "The press kit");
    let proposal: AskId = made(&w.ok(World::agent(&hive), Command::OutcomePropose(OutcomePropose { id: None, title: "Press kit ready".into(), statement: String::new() })));
    assert!(ask_of(&w, &proposal).record_raised);
    // As an older record kept them: no mark.
    let raw = rusqlite::Connection::open(&path).unwrap();
    for id in [&send, &proposal] {
        let body: String = raw.query_row("SELECT body FROM r_ask WHERE id = ?", [id.as_str()], |r| r.get(0)).unwrap();
        let mut body: Value = serde_json::from_str(&body).unwrap();
        body.as_object_mut().unwrap().remove("record_raised");
        if id == &send {
            body["parts"][0]["spec"]["action"] = json!("channel.send:iMessage:con_01ARZ3NDEKTSV4RRFFQ69G5FAV:-");
        }
        raw.execute("UPDATE r_ask SET body = ? WHERE id = ?", [body.to_string(), id.to_string()]).unwrap();
    }
    drop(raw);
    assert!(!ask_of(&w, &proposal).record_raised);
    for (actor, ask) in [(World::agent(&asker), &send), (w.member(), &send), (World::agent(&hive), &proposal), (w.member(), &proposal)] {
        let r = w.refused(actor, update(ask, json!({ "title": "Something gentler" })));
        assert!(matches!(&r, Rejected::NotAllowed { reason } if reason.contains("record raised")), "{r:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
