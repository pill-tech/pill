//! JSON with comments and trailing commas (`opencode.jsonc`), read the one way
//! by the hub, as it is saved, and by the node, as a run starts on it.

use serde_json::{Map, Value};

/// `text` as the object it holds. One with nothing in it but blanks and
/// comments says nothing, as OpenCode has it: an empty object. None where it
/// is no JSON object.
pub fn object(text: &str) -> Option<Map<String, Value>> {
    let json = plain_json(text);
    if json.trim().is_empty() {
        return Some(Map::new());
    }
    serde_json::from_str(&json).ok()
}

/// `text`, JSON with comments, as plain JSON: a space for each comment, and
/// no comma before a `]` or `}`. What a string holds is left as it is, and so
/// is a comment that never ends with all after it, which is no JSON.
fn plain_json(text: &str) -> String {
    let mut rest = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out = String::with_capacity(rest.len());
    // Where the last comma is in `out`, while only blanks have followed it.
    let mut comma = None;
    while let Some(next) = rest.chars().next() {
        let comment = if rest.starts_with("//") {
            Some(rest.find(['\n', '\r']).unwrap_or(rest.len()))
        } else if let Some(inner) = rest.strip_prefix("/*") {
            let Some(end) = inner.find("*/") else {
                // It never ends, so neither does any after it: looking for
                // the end of each would take the square of the text's length.
                out.push_str(rest);
                break;
            };
            Some(end + 4)
        } else {
            None
        };
        if let Some(end) = comment {
            out.push(' ');
            rest = &rest[end..];
            continue;
        }
        let mut end = next.len_utf8();
        match next {
            '"' => {
                let mut escaped = false;
                let close = rest[1..].find(|c| {
                    let closes = c == '"' && !escaped;
                    escaped = c == '\\' && !escaped;
                    closes
                });
                end = close.map_or(rest.len(), |at| at + 2);
                comma = None;
            }
            ',' => comma = Some(out.len()),
            ']' | '}' => {
                if let Some(at) = comma.take() {
                    out.remove(at);
                }
            }
            blank if blank.is_ascii_whitespace() => {}
            _ => comma = None,
        }
        out.push_str(&rest[..end]);
        rest = &rest[end..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Comments and trailing commas go, and nothing in a string does.
    #[test]
    fn json_with_comments_is_read_as_plain_json() {
        for (text, want) in [
            ("{\"a\": [1, 2, /* two */ ], // end\r}", json!({ "a": [1, 2] })),
            ("\u{feff}{\"a\": {\"b\": 1,\n},}//", json!({ "a": { "b": 1 } })),
            (r#"{"url": "http://x//y", "glob": "a/**/b", "c": ",]", "q": "\\", "r": "\",}",}"#, json!({ "url": "http://x//y", "glob": "a/**/b", "c": ",]", "q": "\\", "r": "\",}" })),
            (r#"{"é": "日本", /* 日本 */ "e": "\ud83d\ude00",}"#, json!({ "é": "日本", "e": "😀" })),
        ] {
            assert_eq!(serde_json::from_str::<Value>(&plain_json(text)).unwrap(), want, "{text}");
        }
        for wrong in ["{\"a\": 1/**/2}", "[1,,]", "{\"a\": 1} /*", "{\"a\": 1} /*/", "{\"a\": \"b}", "{\"a\": \"\\", "/", "{\"a\" 1}"] {
            assert!(serde_json::from_str::<Value>(&plain_json(wrong)).is_err(), "{wrong}");
        }
    }

    /// Only an object is one, and nothing at all is an empty one.
    #[test]
    fn an_object_is_read_and_nothing_else_is() {
        for nothing in ["", " \n", "\u{feff}", "// mine\n", "/* mine */ // {"] {
            assert_eq!(object(nothing), Some(Map::new()), "{nothing:?}");
        }
        assert_eq!(object("// mine\n{\"a\": [1,],}").map(Value::Object), Some(json!({ "a": [1] })));
        for wrong in ["[]", "null", "\"a\"", "{\"a\": ", "{} /* never ends", "{\"a\": '日本'}", &"[".repeat(5_000)] {
            assert_eq!(object(wrong), None, "{wrong}");
        }
    }

    /// Many comments that never end are refused in one pass. A search to the
    /// end for each took minutes at this size.
    #[test]
    fn comments_that_never_end_are_refused_at_once() {
        let text = format!("{{\"a\": 1, {}", "/* ".repeat(350_000));
        let began = std::time::Instant::now();
        assert_eq!(object(&text), None);
        assert!(began.elapsed() < std::time::Duration::from_secs(5), "took {:?}", began.elapsed());
    }
}
