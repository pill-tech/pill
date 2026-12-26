//! A thread's tools keys ([`crate::store::Store::tools_key`]) kept out of
//! what the node says of the thread.
//!
//! The key is in the environment of whatever the thread's agent starts, so
//! `pill-tool` finds it: an agent that prints its environment prints the
//! key. Every piece of a thread's list is scrubbed of the keys the thread
//! holds or held this run of the node before it is kept or sent
//! ([`entry_json`]).
//!
//! What is looked for is any [`FRAGMENT`] characters of a key in a row, not
//! the whole key alone: an output cut to a size may hold half of one, and
//! streamed words go out in pieces shorter than one ([`Spoken`]).

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use pill_proto::ThreadId;
use pill_proto::transcript::EntryBody;
use pill_proto::wire::{EntryFrame, NodeFrame};
use serde_json::Value;

use crate::routines::REDACTED;

/// How much of a key in a row is taken for the key. A key is random
/// hexadecimal, so this much of one is never met by chance (48 bits), and
/// less of one is of no use to anybody.
const FRAGMENT: usize = 12;
/// The most keys of a thread looked for, the newest: each before them was
/// retired, and reaches nothing.
const KEYS_KEPT: usize = 16;

/// The keys each thread holds or held this run of the node, in memory
/// alone, ready to be looked for.
#[derive(Default)]
pub struct HeldKeys(Mutex<HashMap<ThreadId, Arc<KeyScrub>>>);

impl HeldKeys {
    fn locked(&self) -> MutexGuard<'_, HashMap<ThreadId, Arc<KeyScrub>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `thread` holds `key` now.
    pub fn note(&self, thread: &ThreadId, key: &str) {
        let mut held = self.locked();
        let mut keys = match held.get(thread) {
            Some(scrub) if scrub.keys.last().is_some_and(|newest| newest == key) => return,
            Some(scrub) => scrub.keys.clone(),
            None => Vec::new(),
        };
        keys.retain(|was| was != key);
        keys.push(key.to_owned());
        keys.drain(..keys.len().saturating_sub(KEYS_KEPT));
        held.insert(thread.clone(), Arc::new(KeyScrub::new(keys)));
    }

    /// What scrubs `thread`'s keys; `None` for one that never had any.
    pub fn scrub_of(&self, thread: &ThreadId) -> Option<Arc<KeyScrub>> {
        self.locked().get(thread).cloned()
    }

    /// The thread is forgotten.
    pub fn forget(&self, thread: &ThreadId) {
        self.locked().remove(thread);
    }
}

/// Finds a thread's keys, whole or in part, in text. Never `Debug`: it
/// holds them.
pub struct KeyScrub {
    /// Oldest first.
    keys: Vec<String>,
    /// Every [`FRAGMENT`] bytes in a row of every key.
    fragments: HashSet<[u8; FRAGMENT]>,
    /// The bytes a key has: a run of others is passed over unlooked at.
    bytes: [bool; 256],
}

impl KeyScrub {
    fn new(keys: Vec<String>) -> KeyScrub {
        let mut fragments = HashSet::new();
        let mut bytes = [false; 256];
        // The node's keys are all ASCII ([`crate::store::Store::tools_key`]),
        // so what is cut out of a text is always whole characters.
        for key in keys.iter().filter(|key| key.is_ascii()) {
            fragments.extend(key.as_bytes().windows(FRAGMENT).filter_map(|part| <[u8; FRAGMENT]>::try_from(part).ok()));
            key.bytes().for_each(|byte| bytes[usize::from(byte)] = true);
        }
        KeyScrub { keys, fragments, bytes }
    }

    /// Where `text` holds a key or a part of one, in order, none touching
    /// another.
    fn spans(&self, text: &str) -> Vec<Range<usize>> {
        let text = text.as_bytes();
        let mut spans: Vec<Range<usize>> = Vec::new();
        let mut at = 0;
        while at < text.len() {
            let run = text[at..].iter().take_while(|byte| self.bytes[usize::from(**byte)]).count();
            for (offset, part) in text[at..at + run].windows(FRAGMENT).enumerate() {
                if !<&[u8; FRAGMENT]>::try_from(part).is_ok_and(|part| self.fragments.contains(part)) {
                    continue;
                }
                let (from, to) = (at + offset, at + offset + FRAGMENT);
                match spans.last_mut() {
                    Some(last) if from <= last.end => last.end = to,
                    _ => spans.push(from..to),
                }
            }
            at += run + 1;
        }
        spans
    }

    /// `text` with every key in it replaced; `None` when it holds none.
    fn redact(&self, text: &str) -> Option<String> {
        let spans = self.spans(text);
        if spans.is_empty() {
            return None;
        }
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        for span in spans {
            out.push_str(&text[at..span.start]);
            out.push_str(REDACTED);
            at = span.end;
        }
        out.push_str(&text[at..]);
        Some(out)
    }

    /// Every string in `value`, an object's names too, scrubbed.
    fn redact_value(&self, value: &mut Value) {
        match value {
            Value::String(text) => {
                if let Some(clean) = self.redact(text) {
                    *text = clean;
                }
            }
            Value::Array(items) => items.iter_mut().for_each(|item| self.redact_value(item)),
            Value::Object(fields) => {
                fields.values_mut().for_each(|field| self.redact_value(field));
                if fields.keys().any(|name| !self.spans(name).is_empty()) {
                    *fields = std::mem::take(fields).into_iter().map(|(name, field)| (self.redact(&name).unwrap_or(name), field)).collect();
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }
}

/// The end of what a thread's agent last said or thought, as it said it.
/// Its words go out in pieces as they stream, a few characters each, so a
/// key it says is in no one piece: each is read on from the end of the one
/// before. Of a key said so, less than [`FRAGMENT`] characters go out
/// before it is known for one.
#[derive(Default)]
pub struct Spoken {
    block: u64,
    tail: String,
    /// It ended in a key, already replaced: the rest of that key goes
    /// without another word.
    in_key: bool,
}

impl Spoken {
    fn redact(&mut self, scrub: &KeyScrub, block: u64, text: &mut String) {
        if self.block != block {
            *self = Spoken { block, ..Spoken::default() };
        }
        if text.is_empty() {
            return;
        }
        let new = self.tail.len();
        let whole = std::mem::take(&mut self.tail) + text;
        let spans = scrub.spans(&whole);
        let ends_in_key = spans.last().is_some_and(|span| span.end == whole.len());
        text.clear();
        let mut at = new;
        for span in spans.iter().filter(|span| span.end > new) {
            text.push_str(&whole[at..span.start.max(new)]);
            if !(self.in_key && span.start < new) {
                text.push_str(REDACTED);
            }
            at = span.end;
        }
        text.push_str(&whole[at..]);
        self.in_key = ends_in_key;
        let mut from = whole.len().saturating_sub(FRAGMENT - 1);
        while !whole.is_char_boundary(from) {
            from += 1;
        }
        self.tail = whole[from..].to_owned();
    }
}

/// `piece` as it is kept and sent, with none of its thread's keys anywhere
/// in it: its entry, its action's input, output, steps and trace, its ask.
/// Read into only when it holds one.
pub fn entry_json(mut piece: EntryFrame, scrub: Option<&KeyScrub>, spoken: &mut Spoken) -> serde_json::Result<String> {
    let Some(scrub) = scrub else { return serde_json::to_string(&NodeFrame::Entry(piece)) };
    let block = piece.block;
    if let Some(EntryBody::Text { text } | EntryBody::Thinking { text }) = &mut piece.entry {
        spoken.redact(scrub, block, text);
    }
    let frame = NodeFrame::Entry(piece);
    let json = serde_json::to_string(&frame)?;
    if scrub.spans(&json).is_empty() {
        return Ok(json);
    }
    // Never read back from `json`: a tool's input may be nested deeper than
    // a reader takes.
    let mut value = serde_json::to_value(&frame)?;
    scrub.redact_value(&mut value);
    serde_json::to_string(&value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::transcript::ActionState;
    use pill_proto::wire::{ActionDetail, CodeModeCallDetail};
    use serde_json::json;

    const KEY: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f00123456789abcdeffedcba9876543210";
    const OLD: &str = "aa11bb22cc33dd44ee55ff6600778899a1b2c3d4e5f60718293a4b5c6d7e8f90";

    fn thread() -> ThreadId {
        "thr_01M9ECNYV31QHP2887N7N10837".parse().unwrap()
    }

    fn scrub() -> KeyScrub {
        KeyScrub::new(vec![OLD.to_owned(), KEY.to_owned()])
    }

    fn piece(block: u64, entry: EntryBody, detail: Option<ActionDetail>) -> EntryFrame {
        EntryFrame { thread: thread(), seq: 1, at: 1, block, open: true, entry: Some(entry), detail, turn: None, ask: None, retract: false }
    }

    fn read(json: &str) -> EntryFrame {
        match serde_json::from_str(json).unwrap() {
            NodeFrame::Entry(piece) => piece,
            other => panic!("not a piece: {other:?}"),
        }
    }

    /// No [`FRAGMENT`] of either key is left in `text`.
    fn clean(text: &str) -> bool {
        [KEY, OLD].iter().all(|key| (0..=key.len() - FRAGMENT).all(|at| !text.contains(&key[at..at + FRAGMENT])))
    }

    #[test]
    fn a_piece_goes_out_with_no_key_anywhere_in_it_and_the_rest_as_it_was() {
        let action: EntryBody = serde_json::from_value(json!({
            "kind": "action", "label": format!("curl -H {KEY}"), "state": "done",
            "subagent": { "task": format!("use {KEY}"), "children": [{ "last": format!("echo {OLD}") }] },
        }))
        .unwrap();
        let detail = ActionDetail {
            tool: "exec".into(),
            input: Some(json!({ "command": format!("PILL_TOOLS_KEY={KEY} pill-tool list"), "env": [{ KEY: 7 }], "timeout": 120 })),
            output: Some(format!("HOME=/home/ada\nPILL_TOOLS_KEY={KEY}\nOLD={OLD}\nTERM=xterm\n")),
            exit_code: Some(0),
            subagent_trace: vec![serde_json::from_value(json!({ "kind": "tool_result", "at": 5, "text": format!("key {KEY}."), "input": { "say": OLD } })).unwrap()],
            code_mode_calls: vec![CodeModeCallDetail { label: "step".into(), input: Some(json!([KEY])), output: Some(OLD.into()), error: Some(format!("bad {KEY}")), ..Default::default() }],
            ..Default::default()
        };
        let json = entry_json(piece(3, action, Some(detail)), Some(&scrub()), &mut Spoken::default()).unwrap();
        assert!(clean(&json), "{json}");
        let said = read(&json);
        let Some(EntryBody::Action { label, state, subagent, .. }) = said.entry else { panic!("an action") };
        assert_eq!((label.as_str(), state), ("curl -H [REDACTED]", ActionState::Done));
        let subagent = subagent.unwrap();
        assert_eq!((subagent.task.as_str(), subagent.children[0].last.as_deref()), ("use [REDACTED]", Some("echo [REDACTED]")));
        let detail = said.detail.unwrap();
        assert_eq!(detail.output.as_deref(), Some("HOME=/home/ada\nPILL_TOOLS_KEY=[REDACTED]\nOLD=[REDACTED]\nTERM=xterm\n"));
        assert_eq!(detail.input, Some(json!({ "command": "PILL_TOOLS_KEY=[REDACTED] pill-tool list", "env": [{ "[REDACTED]": 7 }], "timeout": 120 })));
        assert_eq!(detail.exit_code, Some(0));
        assert_eq!((detail.subagent_trace[0].text.as_deref(), detail.subagent_trace[0].at), (Some("key [REDACTED]."), 5));
        assert_eq!(detail.subagent_trace[0].input, Some(json!({ "say": "[REDACTED]" })));
        let step = &detail.code_mode_calls[0];
        assert_eq!((step.input.clone(), step.output.as_deref(), step.error.as_deref()), (Some(json!(["[REDACTED]"])), Some("[REDACTED]"), Some("bad [REDACTED]")));
    }

    #[test]
    fn a_note_and_whole_words_are_scrubbed_and_a_piece_with_no_key_is_the_same_bytes() {
        let mut spoken = Spoken::default();
        for (block, entry) in [
            EntryBody::Text { text: format!("it is {KEY}, é") },
            EntryBody::Thinking { text: format!("it is {KEY}, é") },
            EntryBody::Note { text: format!("it is {KEY}, é"), divider: None },
        ]
        .into_iter()
        .enumerate()
        {
            let json = entry_json(piece(block as u64, entry, None), Some(&scrub()), &mut spoken).unwrap();
            assert_eq!(serde_json::from_str::<Value>(&json).unwrap()["entry"]["text"].as_str().or_else(|| json.contains("it is [REDACTED], é").then_some("it is [REDACTED], é")), Some("it is [REDACTED], é"), "{json}");
            assert!(clean(&json));
        }
        // Commits, digests and ids are not a key's, however alike they look.
        let plain = piece(9, EntryBody::Text { text: "commit f9139928ff7ca5a0f707aa0cc2aa8fdd60fcd4fb, 0f1e2d3c4b5".into() }, None);
        let whole = serde_json::to_string(&NodeFrame::Entry(plain.clone())).unwrap();
        assert_eq!(entry_json(plain.clone(), Some(&scrub()), &mut spoken).unwrap(), whole);
        assert_eq!(entry_json(plain, None, &mut spoken).unwrap(), whole, "a thread with no key");
    }

    #[test]
    fn a_key_in_an_input_nested_deeper_than_json_is_read_is_scrubbed() {
        let input = (0..200).fold(json!(KEY), |inner, _| json!([inner]));
        let entry = serde_json::from_value(json!({ "kind": "action", "label": "call", "state": "done" })).unwrap();
        let detail = ActionDetail { tool: "mcp".into(), input: Some(input), ..Default::default() };
        let json = entry_json(piece(3, entry, Some(detail)), Some(&scrub()), &mut Spoken::default()).unwrap();
        assert!(serde_json::from_str::<Value>(&json).is_err(), "deeper than is read");
        assert!(clean(&json) && json.contains(&format!("{}\"{REDACTED}\"{}", "[".repeat(200), "]".repeat(200))), "{json}");
    }

    /// An output or a step cut to a size may hold only one end of a key.
    #[test]
    fn a_key_cut_short_is_scrubbed() {
        let scrub = scrub();
        assert_eq!(scrub.redact(&format!("KEY={}", &KEY[..20])).as_deref(), Some("KEY=[REDACTED]"));
        assert_eq!(scrub.redact(&format!("{}\nPATH=/bin", &KEY[40..])).as_deref(), Some("[REDACTED]\nPATH=/bin"));
        assert_eq!(scrub.redact(&KEY[..FRAGMENT - 1]), None);
    }

    /// Words stream in pieces shorter than a key: however they are cut, no
    /// more than a few characters of it go out, and all else does.
    #[test]
    fn a_key_streamed_in_pieces_is_scrubbed() {
        let scrub = scrub();
        let said = format!("The key is `{KEY}` — é, and before it {OLD}.");
        for size in [1, 2, 3, 7, 11, 12, 13, 40, 200] {
            let mut spoken = Spoken::default();
            let chars: Vec<char> = said.chars().collect();
            let mut out = String::new();
            for part in chars.chunks(size) {
                let json = entry_json(piece(4, EntryBody::Text { text: part.iter().collect() }, None), Some(&scrub), &mut spoken).unwrap();
                // A piece of another kind between them parts nothing.
                entry_json(piece(5, EntryBody::Note { text: "beside".into(), divider: None }, None), Some(&scrub), &mut spoken).unwrap();
                let Some(EntryBody::Text { text }) = read(&json).entry else { panic!("text") };
                out.push_str(&text);
            }
            assert!(clean(&out), "{size}: {out}");
            assert!(out.starts_with("The key is `") && out.contains("[REDACTED]` — é, and before it ") && out.ends_with("[REDACTED]."), "{size}: {out}");
            assert_eq!(out.matches(REDACTED).count(), 2, "{size}: {out}");
        }
        // Another block's words are not read on from this one's.
        let mut spoken = Spoken::default();
        let (mut one, mut two) = (KEY[..8].to_owned(), KEY[8..16].to_owned());
        spoken.redact(&scrub, 1, &mut one);
        spoken.redact(&scrub, 2, &mut two);
        assert_eq!((one.as_str(), two.as_str()), (&KEY[..8], &KEY[8..16]));
    }

    #[test]
    fn a_thread_keeps_its_retired_keys_looked_for_and_no_other_threads() {
        let held = HeldKeys::default();
        let (mine, other) = (thread(), "thr_01M9ECNYV31QHP2887N7N10838".parse::<ThreadId>().unwrap());
        assert!(held.scrub_of(&mine).is_none());
        held.note(&mine, OLD);
        held.note(&mine, KEY);
        held.note(&other, OLD);
        let scrub = held.scrub_of(&mine).unwrap();
        assert!(scrub.redact(OLD).is_some() && scrub.redact(KEY).is_some());
        assert!(held.scrub_of(&other).unwrap().redact(KEY).is_none());
        held.note(&mine, KEY);
        assert!(Arc::ptr_eq(&scrub, &held.scrub_of(&mine).unwrap()), "noted again, nothing is made anew");
        for n in 0..KEYS_KEPT {
            held.note(&mine, &format!("{n:064x}"));
        }
        assert_eq!(held.scrub_of(&mine).unwrap().keys.len(), KEYS_KEPT);
        held.forget(&mine);
        assert!(held.scrub_of(&mine).is_none());
    }
}
