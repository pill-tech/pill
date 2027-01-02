//! What reading a hosted MCP server's JSON may hold in memory.
//!
//! A body's length says little of what it holds once read: each `{"":0}` of
//! a few bytes is a map of its own, so 8 MiB written so takes over a
//! gigabyte as a [`Value`]. A server an unattended check calls
//! (`crate::remote_mcp_oauth::probe_session`) is not trusted with that:
//! every value is counted as it is read ([`Held`]), before it is kept, at
//! no less than what it takes, and the reading stops at the bound.

use std::fmt;

use serde::de::{DeserializeSeed, Deserializer, Error, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Number, Value};

/// A value, where its list may have grown to twice what it holds.
const SLOT: usize = 2 * size_of::<Value>();
/// A list with anything in it: room for four at first.
const LIST: usize = 4 * size_of::<Value>();
/// An entry of an object, its name's own bytes aside.
const ENTRY: usize = size_of::<String>() + size_of::<Value>();
/// An object with anything in it: one node, with room for eleven.
const OBJECT: usize = 12 * ENTRY;
/// An entry past the first, its node at worst less than half full.
const MORE: usize = 2 * ENTRY;
/// A string's own allocation, past its bytes.
const TEXT: usize = 16;

/// Why a body was not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unread {
    NotJson,
    /// It holds more than [`Held`] had left.
    TooMuch,
}

/// What is read of the messages a server answers with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reading {
    /// Everything, uncounted.
    Whole,
    /// Everything.
    Counted,
    /// A `tools/list`'s, its tools counted apart.
    Tools,
    /// A `tools/call`'s, what the tool said passed over.
    Outcome,
}

/// What may still be held of a server's answers, in bytes of memory. One is
/// good for every message of an answer, its server's own among them.
#[derive(Debug)]
pub(crate) struct Held {
    reading: Reading,
    left: usize,
    tools_left: usize,
    cut: bool,
}

impl Held {
    /// No bound but the body's own: a proxied call's answer, passed on as
    /// it came.
    pub(crate) const fn whole() -> Held {
        Held { reading: Reading::Whole, left: 0, tools_left: 0, cut: false }
    }

    /// Any answer, held to `most`.
    pub(crate) const fn counted(most: usize) -> Held {
        Held { reading: Reading::Counted, left: most, tools_left: 0, cut: false }
    }

    /// A page of `tools/list`, held to `most` beside its tools, and those to
    /// `tools`. A page whose tools go past that is no failure: it is read
    /// with the ones before ([`Self::cut`]).
    pub(crate) const fn listing(most: usize, tools: usize) -> Held {
        Held { reading: Reading::Tools, left: most, tools_left: tools, cut: false }
    }

    /// A `tools/call`'s answer, held to `most`, for whether it passed alone:
    /// its `content` and `structuredContent` are passed over, read as `null`.
    pub(crate) const fn outcome(most: usize) -> Held {
        Held { reading: Reading::Outcome, left: most, tools_left: 0, cut: false }
    }

    /// What the tools of the next page may hold.
    pub(crate) fn tools_left(&self) -> usize {
        self.tools_left
    }

    /// Whether a list had tools past its bound: what they were is not known,
    /// so one kept may be listed again among them.
    pub(crate) fn cut(&self) -> bool {
        self.cut
    }

    /// `body` read, and counted.
    pub(crate) fn read(&mut self, body: &[u8]) -> Result<Value, Unread> {
        if self.reading == Reading::Whole {
            return serde_json::from_slice(body).map_err(|_| Unread::NotJson);
        }
        let mut over = false;
        let mut from = serde_json::Deserializer::from_slice(body);
        let read = Read { held: self, over: &mut over, at: At::Message }.deserialize(&mut from).and_then(|read| from.end().map(|()| read));
        read.map_err(|_| if over { Unread::TooMuch } else { Unread::NotJson })
    }
}

/// Where in a message a value is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum At {
    /// A message, or a batch of them.
    Message,
    /// Its `result`.
    Result,
    /// A listing's `result.tools`.
    Tools,
    /// In one of those.
    Tool,
    Beside,
}

/// One value of a message, read and counted.
struct Read<'h> {
    held: &'h mut Held,
    over: &'h mut bool,
    at: At,
}

impl Read<'_> {
    fn inner(&mut self, at: At) -> Read<'_> {
        Read { held: &mut *self.held, over: &mut *self.over, at }
    }

    /// `bytes` more counted. Past the bound the whole reading fails, but for
    /// a listing's tools: those are cut ([`Held::cut`]), and `false`.
    fn count<E: Error>(&mut self, bytes: usize) -> Result<bool, E> {
        let left = if self.at == At::Tool { &mut self.held.tools_left } else { &mut self.held.left };
        if let (Some(after), false) = (left.checked_sub(bytes), self.at == At::Tool && self.held.cut) {
            *left = after;
            return Ok(true);
        }
        if self.at == At::Tool {
            (self.held.tools_left, self.held.cut) = (0, true);
            return Ok(false);
        }
        *self.over = true;
        Err(E::custom("more than may be held"))
    }

    fn scalar<E: Error>(mut self, value: Value) -> Result<Value, E> {
        Ok(if self.count(SLOT)? { value } else { Value::Null })
    }
}

impl<'de> DeserializeSeed<'de> for Read<'_> {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, from: D) -> Result<Value, D::Error> {
        from.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Read<'_> {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("any JSON value")
    }

    fn visit_unit<E: Error>(self) -> Result<Value, E> {
        self.scalar(Value::Null)
    }

    fn visit_bool<E: Error>(self, said: bool) -> Result<Value, E> {
        self.scalar(Value::Bool(said))
    }

    fn visit_i64<E: Error>(self, said: i64) -> Result<Value, E> {
        self.scalar(said.into())
    }

    fn visit_u64<E: Error>(self, said: u64) -> Result<Value, E> {
        self.scalar(said.into())
    }

    fn visit_f64<E: Error>(self, said: f64) -> Result<Value, E> {
        self.scalar(Number::from_f64(said).map_or(Value::Null, Value::Number))
    }

    fn visit_str<E: Error>(mut self, said: &str) -> Result<Value, E> {
        Ok(if self.count(SLOT + TEXT + said.len())? { Value::String(said.to_owned()) } else { Value::Null })
    }

    fn visit_seq<A: SeqAccess<'de>>(mut self, mut items: A) -> Result<Value, A::Error> {
        let inner = match self.at {
            At::Message => At::Message,
            At::Tools | At::Tool => At::Tool,
            At::Result | At::Beside => At::Beside,
        };
        let mut kept = Vec::new();
        let mut whole = self.count(SLOT + LIST)?;
        while whole {
            let Some(item) = items.next_element_seed(self.inner(inner))? else { return Ok(Value::Array(kept)) };
            whole = inner != At::Tool || !self.held.cut;
            if whole {
                kept.push(item);
            }
        }
        // Cut: what is left is passed over, and a tool it was in is not kept.
        while items.next_element::<IgnoredAny>()?.is_some() {}
        Ok(if self.at == At::Tools { Value::Array(kept) } else { Value::Null })
    }

    fn visit_map<A: MapAccess<'de>>(mut self, mut entries: A) -> Result<Value, A::Error> {
        // A `tools` that is no list is none.
        if self.at == At::Tools {
            self.at = At::Beside;
        }
        let mut kept = Map::new();
        let mut whole = self.count(SLOT + OBJECT)?;
        while whole {
            let Some(name) = entries.next_key::<String>()? else { return Ok(Value::Object(kept)) };
            whole = self.count(MORE + TEXT + name.len())?;
            if !whole {
                entries.next_value::<IgnoredAny>()?;
                break;
            }
            let inner = match (self.at, name.as_str(), self.held.reading) {
                (At::Message, "result", _) => At::Result,
                (At::Result, "tools", Reading::Tools) => At::Tools,
                (At::Result, "content" | "structuredContent", Reading::Outcome) => {
                    entries.next_value::<IgnoredAny>()?;
                    kept.insert(name, Value::Null);
                    continue;
                }
                (At::Tool, ..) => At::Tool,
                _ => At::Beside,
            };
            let value = entries.next_value_seed(self.inner(inner))?;
            whole = self.at != At::Tool || !self.held.cut;
            if whole {
                kept.insert(name, value);
            }
        }
        while entries.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
        Ok(Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// What a value takes, its lists and objects at the sizes the standard
    /// library gives them.
    fn takes(value: &Value) -> usize {
        match value {
            Value::String(said) => said.capacity(),
            Value::Array(items) => items.capacity() * size_of::<Value>() + items.iter().map(takes).sum::<usize>(),
            // Full nodes of eleven: the least it can take.
            Value::Object(entries) => entries.len().div_ceil(11) * 11 * ENTRY + entries.iter().map(|(name, value)| name.capacity() + takes(value)).sum::<usize>(),
            _ => 0,
        }
    }

    fn listed(tools: &str) -> String {
        format!(r#"{{"result":{{"tools":[{tools}],"nextCursor":"n"}},"jsonrpc":"2.0","id":"l"}}"#)
    }

    /// What is read within its bound is what `serde_json` reads, and is
    /// counted at no less than it takes.
    #[test]
    fn what_is_read_is_the_same_and_counted_at_no_less_than_it_takes() {
        const MOST: usize = 64 * 1024 * 1024;
        let dense = [r#"{"":0}"#, "[0]", "[]", "{}", r#""""#, "1", r#"{"a":{"b":[1,2,3,4,5]},"c":"d"}"#].map(|one| listed(&vec![one; 20_000].join(",")));
        let plain = [
            r#"{"jsonrpc":"2.0","id":1,"result":{"a":[1,-2,3.5,1e300,true,false,null,"é\u0000\n"],"tools":{"x":1},"content":[{"type":"text"}]}}"#,
            r#"[{"id":1,"result":{"tools":[{"name":"a","inputSchema":{"type":"object"}}]}},{"method":"x"}]"#,
            r#"{"id":1,"id":2,"result":{}}"#,
            " 7 ",
            "[[],[[]],{}]",
        ];
        for body in dense.iter().map(String::as_str).chain(plain) {
            let as_read: Value = serde_json::from_str(body).unwrap();
            for mut held in [Held::whole(), Held::counted(MOST), Held::listing(MOST, MOST)] {
                let read = held.read(body.as_bytes()).unwrap();
                assert!(read == as_read && !held.cut(), "{:?}: {}", held.reading, &body[..body.len().min(80)]);
                if held.reading != Reading::Whole {
                    let counted = 2 * MOST - held.left - held.tools_left - if held.reading == Reading::Counted { MOST } else { 0 };
                    assert!(counted >= takes(&read), "{counted} counted, {} taken: {}", takes(&read), &body[..body.len().min(80)]);
                }
            }
        }
        for body in ["", "{", "{} x", r#"{"a":}"#, "nope"] {
            for mut held in [Held::whole(), Held::counted(MOST), Held::listing(MOST, MOST), Held::outcome(MOST)] {
                assert_eq!(held.read(body.as_bytes()), Err(Unread::NotJson), "{body}");
            }
        }
    }

    /// Past its bound an answer is not read, whatever shape fills it, and the
    /// bound is one for all an answer's messages.
    #[test]
    fn an_answer_past_its_bound_is_not_read() {
        const MOST: usize = 256 * 1024;
        for one in [r#"{"":0}"#, "[0]", "[]", "{}", r#""""#, "1", r#"{"a":[{"b":1}]}"#] {
            let body = format!(r#"{{"id":1,"result":{{"x":[{}]}}}}"#, vec![one; 20_000].join(","));
            for mut held in [Held::counted(MOST), Held::listing(MOST, MOST), Held::outcome(MOST)] {
                assert_eq!(held.read(body.as_bytes()), Err(Unread::TooMuch), "{one}");
            }
        }
        let mut held = Held::counted(MOST);
        let notice = format!(r#"{{"method":"m","params":"{}"}}"#, "x".repeat(100 * 1024));
        assert_eq!([0; 3].map(|_| held.read(notice.as_bytes()).err()), [None, None, Some(Unread::TooMuch)]);
    }

    /// A list past its tools' bound is read with the tools before it, none in
    /// part, and the rest of its answer whole; the next page gets what is left.
    #[test]
    fn a_list_past_its_bound_is_cut_between_tools() {
        const MOST: usize = 64 * 1024;
        let tool = json!({ "name": "a", "inputSchema": { "type": "object", "properties": { "b": { "enum": ["c", "d"] } } } });
        let mut held = Held::listing(MOST, MOST);
        let read = held.read(listed(&vec![tool.to_string(); 1_000].join(",")).as_bytes()).unwrap();
        let tools = read["result"]["tools"].as_array().unwrap();
        assert!(held.cut() && held.tools_left() == 0, "{held:?}");
        assert!((2..100).contains(&tools.len()) && tools.iter().all(|kept| *kept == tool), "{}", tools.len());
        assert_eq!((&read["result"]["nextCursor"], &read["id"]), (&json!("n"), &json!("l")));
        // One tool past it by itself, a list or an object: none kept.
        for dense in [format!("[{}]", vec![r#"{"":0}"#; 1_000].join(",")), format!(r#"{{"name":"a","x":[{}]}}"#, vec!["[0]"; 1_000].join(",")), format!("\"{}\"", "x".repeat(MOST))] {
            let mut held = Held::listing(MOST, MOST);
            let read = held.read(listed(&format!("{dense},{tool}")).as_bytes()).unwrap();
            assert!(held.cut() && read["result"]["tools"] == json!([]), "{read}");
        }
        // Page after page, one bound.
        let (mut left, mut pages) = (MOST, 0);
        loop {
            let mut held = Held::listing(MOST, left);
            held.read(listed(&tool.to_string()).as_bytes()).unwrap();
            if held.cut() {
                break;
            }
            assert!(held.tools_left() < left);
            (left, pages) = (held.tools_left(), pages + 1);
        }
        assert_eq!(pages, tools.len());
    }

    /// A call is read for whether it passed: what its tool said is never
    /// held, and `isError` after it is still read.
    #[test]
    fn a_calls_outcome_is_read_past_what_its_tool_said() {
        let dense = vec![r#"{"":0}"#; 50_000].join(",");
        let body = format!(r#"{{"id":"c","result":{{"content":[{dense}],"structuredContent":{{"x":[{dense}]}},"isError":true,"resultType":"complete"}}}}"#);
        let read = Held::outcome(64 * 1024).read(body.as_bytes()).unwrap();
        assert_eq!(read, json!({ "id": "c", "result": { "content": null, "structuredContent": null, "isError": true, "resultType": "complete" } }));
    }
}
