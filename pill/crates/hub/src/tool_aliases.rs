//! The other names a model reaches for, read as the field a tool takes
//! (Hill-Climb Wave 4).
//!
//! Agents send `board_post` its words as `text`, and `thread_send` its as
//! `body` or `message` (or as Antigravity's own `send_message` takes them,
//! `Recipient` and `Message`, Wave 11B): serde refuses the call for its missing field, and
//! the agent reads the schema again to send what it meant. Each such name is
//! read here as the field it stands for before anything reads the
//! arguments. No schema says these names, so no tool's schema grows: the
//! name the schema shows stays the one taught.
//!
//! Both names given with the same value is one value. Both given with
//! different values is refused, naming the field: which one was meant is
//! not guessed.
//!
//! `record_rows` with no `collection` and an `id` whose prefix names one
//! (`itm_…` items) reads that collection, and says which in its answer.
//! Its `item` and `thread` are never read as an id: they name no
//! collection, and the refusal says both forms that do.

use serde_json::{Map, Value};

/// The tool's other names for its fields: `(field, its other names)`.
fn aliases_of(tool: &str) -> &'static [(&'static str, &'static [&'static str])] {
    match tool {
        "board_post" | "board_reply" => &[("body", &["text"])],
        "thread_send" => &[("thread", &["Recipient"]), ("text", &["body", "message", "Message"])],
        "thread_steer" => &[("thread", &["Recipient"]), ("text", &["Message"])],
        _ => &[],
    }
}

/// Whether [`read_aliases`] reads `key`, sent to `tool`, as one of its
/// fields.
pub(crate) fn is_alias(tool: &str, key: &str) -> bool {
    aliases_of(tool).iter().any(|(_, others)| others.contains(&key))
}

/// `arguments` with each other name a tool's field has read as that field:
/// an error (about the arguments) when two of them say different things.
pub(crate) fn read_aliases(tool: &str, arguments: &mut Value) -> Result<(), String> {
    let Value::Object(fields) = arguments else { return Ok(()) };
    for (field, others) in aliases_of(tool) {
        one_field(tool, fields, field, others)?;
    }
    Ok(())
}

fn one_field(tool: &str, fields: &mut Map<String, Value>, field: &str, others: &[&str]) -> Result<(), String> {
    // A `null` says nothing: it is dropped, as a field left out.
    let mut named: Vec<(String, Value)> = Vec::new();
    if let Some(value) = fields.get(field).filter(|v| !v.is_null()) {
        named.push((field.to_owned(), value.clone()));
    }
    for other in others {
        if let Some(value) = fields.remove(*other) {
            if !value.is_null() {
                named.push(((*other).to_owned(), value));
            }
        }
    }
    let Some((_, first)) = named.first().cloned() else { return Ok(()) };
    if let Some((name, _)) = named.iter().find(|(_, value)| *value != first) {
        let names: Vec<String> = named.iter().map(|(n, _)| format!("`{n}`")).collect();
        return Err(format!(
            "the arguments of `{tool}`: {} say different things (`{name}` differs); `{field}` is the field: send it once, as `{field}`",
            names.join(" and ")
        ));
    }
    fields.insert(field.to_owned(), first);
    Ok(())
}

/// `record_rows`'s `collection` when it was left out: the one its `id`'s
/// prefix names, put in the arguments (and returned, to say it in the
/// answer). Left out with nothing to read it from, a refusal that says
/// both forms that work; given, nothing changes.
pub(crate) fn record_rows_collection(arguments: &mut Value) -> Result<Option<pill_proto::reads::RowCollection>, String> {
    use pill_proto::reads::RowCollection;
    let Value::Object(fields) = arguments else { return Ok(None) };
    if fields.get("collection").is_some_and(|c| !c.is_null()) {
        return Ok(None);
    }
    let id = fields.get("id").and_then(Value::as_str).map(str::to_owned);
    if let Some(id) = &id {
        if let Some(collection) = RowCollection::of_id(id) {
            fields.insert("collection".into(), serde_json::to_value(collection).unwrap_or(Value::Null));
            // The id as the record keeps it, so the read finds the row it
            // was inferred from: trimmed, its prefix lowercase, the rest
            // as sent.
            let kept = id.trim();
            let kept = match kept.split_once('_') {
                Some((prefix, rest)) => format!("{}_{rest}", prefix.to_ascii_lowercase()),
                None => kept.to_owned(),
            };
            if kept != *id {
                fields.insert("id".into(), Value::String(kept));
            }
            return Ok(Some(collection));
        }
        if let Some(tool) = RowCollection::read_elsewhere(id) {
            return Err(format!("the arguments of `record_rows`: `{id}` is in no `record_rows` collection: read it with `{tool}`"));
        }
    }
    // What was meant is either the row itself or the rows tied to it, so
    // both are said. `item` is no field of `record_rows`; `thread` is one,
    // but names no `collection`.
    if let Some(value) = fields.get("item").and_then(Value::as_str) {
        return Err(format!(
            "the arguments of `record_rows`: name the `collection`; `item` is no field of it. For that item itself: `collection: \"items\", id: \"{value}\"`; for rows tied to it, `collection: <the kind>` with `project`, then pick by its `item`"
        ));
    }
    if let Some(value) = fields.get("thread").and_then(Value::as_str) {
        return Err(format!(
            "the arguments of `record_rows`: name the `collection`. For that thread itself: `collection: \"threads\", id: \"{value}\"`; for rows tied to it, `collection: <the kind>` with `thread: \"{value}\"`"
        ));
    }
    match id {
        Some(id) => Err(format!("the arguments of `record_rows`: missing field `collection`; `{id}` has no prefix that names one: name the `collection` (`items`, `threads`, `asks`, ...)")),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// `board_post`'s words sent as `text` are its `body`; both, the same,
    /// are one; both, different, are refused naming the field; `null` is
    /// left out. Only the tools named read other names.
    #[test]
    fn board_post_reads_text_as_its_body() {
        let mut args = json!({ "channel": "waves/active", "text": "ready" });
        read_aliases("board_post", &mut args).unwrap();
        assert_eq!(args, json!({ "channel": "waves/active", "body": "ready" }));
        let mut args = json!({ "thread": 7, "text": "ready" });
        read_aliases("board_reply", &mut args).unwrap();
        assert_eq!(args, json!({ "thread": 7, "body": "ready" }));
        let mut same = json!({ "body": "ready", "text": "ready" });
        read_aliases("board_post", &mut same).unwrap();
        assert_eq!(same, json!({ "body": "ready" }));
        let mut differ = json!({ "body": "ready", "text": "not ready" });
        let why = read_aliases("board_post", &mut differ).unwrap_err();
        assert!(why.contains("`body` and `text` say different things") && why.contains("`body` is the field"), "{why}");
        let mut null = json!({ "body": "ready", "text": null });
        read_aliases("board_post", &mut null).unwrap();
        assert_eq!(null, json!({ "body": "ready" }));
        let mut untouched = json!({ "text": "hello" });
        read_aliases("board_edit", &mut untouched).unwrap();
        assert_eq!(untouched, json!({ "text": "hello" }), "no other tool reads `text` as `body`");
        let mut none = json!({ "channel": "a" });
        read_aliases("board_post", &mut none).unwrap();
        assert_eq!(none, json!({ "channel": "a" }), "nothing to read, nothing added: serde still says `body` is missing");
    }

    /// `thread_send`'s words sent as `body` or `message` are its `text`;
    /// any two that differ are refused.
    #[test]
    fn thread_send_reads_body_and_message_as_its_text() {
        let thread = "thr_01M9MYSZ810B9B9QGWMNZF7PY7";
        for other in ["body", "message"] {
            let mut args = json!({ "thread": thread, other: "go" });
            read_aliases("thread_send", &mut args).unwrap();
            assert_eq!(args, json!({ "thread": thread, "text": "go" }), "{other}");
        }
        let mut all = json!({ "thread": thread, "text": "go", "body": "go", "message": "go" });
        read_aliases("thread_send", &mut all).unwrap();
        assert_eq!(all, json!({ "thread": thread, "text": "go" }));
        let mut differ = json!({ "thread": thread, "body": "go", "message": "stop" });
        let why = read_aliases("thread_send", &mut differ).unwrap_err();
        assert!(why.contains("`body` and `message` say different things") && why.contains("`text` is the field"), "{why}");
        let mut differ = json!({ "thread": thread, "text": "go", "message": "stop" });
        assert!(read_aliases("thread_send", &mut differ).is_err());
    }

    /// Hill-Climb Wave 11B: Antigravity's own `send_message` names,
    /// `Recipient` and `Message`, are the `thread` and `text` of a message
    /// sent or steered, read as the record reads them; two that differ are
    /// refused, naming the field.
    #[test]
    fn a_message_by_antigravitys_own_names_is_its_thread_and_text() {
        let (thread, other) = ("thr_01M9MYSZ810B9B9QGWMNZF7PY7", "thr_01M9GPZBWX6NV6QXY0TV476KHK");
        let wanted = json!({ "thread": thread, "text": "go" });
        for (tool, command) in [("thread_send", "thread.send"), ("thread_steer", "thread.steer")] {
            for sent in [
                wanted.clone(),
                json!({ "Recipient": thread, "Message": "go" }),
                json!({ "thread": thread, "Message": "go" }),
                json!({ "Recipient": thread, "text": "go" }),
                json!({ "thread": null, "Recipient": thread, "text": null, "Message": "go" }),
                json!({ "thread": thread, "Recipient": thread, "text": "go", "Message": "go" }),
            ] {
                let mut args = sent.clone();
                read_aliases(tool, &mut args).unwrap();
                assert_eq!(args, wanted, "{tool} {sent}");
                let read = match crate::tool_args::command(command, args) {
                    Ok(pill_proto::Command::ThreadSend(read) | pill_proto::Command::ThreadSteer(read)) => read,
                    other => panic!("{tool}: {other:?}"),
                };
                assert_eq!((read.thread.as_str(), read.text.as_str()), (thread, "go"), "{tool} {sent}");
            }
            for (sent, names, field) in [
                (json!({ "thread": thread, "Recipient": other, "text": "go" }), "`thread` and `Recipient` say different things", "`thread` is the field"),
                (json!({ "thread": thread, "text": "go", "Message": "stop" }), "`text` and `Message` say different things", "`text` is the field"),
            ] {
                let why = read_aliases(tool, &mut sent.clone()).unwrap_err();
                assert!(why.contains(names) && why.contains(field) && !why.contains(other) && !why.contains("stop"), "{why}");
            }
        }
        // No other tool's, and no other case or spelling of them.
        for (tool, sent) in [("thread_ask_peer", json!({ "Recipient": thread, "Message": "go" })), ("thread_send", json!({ "recipient": thread, "thread_id": thread })), ("thread_steer", json!({ "thread": thread, "body": "go" }))] {
            let mut args = sent.clone();
            read_aliases(tool, &mut args).unwrap();
            assert_eq!(args, sent, "{tool}: as sent");
        }
    }

    /// No `collection` and a prefixed `id`: the collection it names, put
    /// in and said. A given `collection` is kept as given.
    #[test]
    fn record_rows_reads_the_collection_from_an_ids_prefix() {
        use pill_proto::reads::RowCollection;
        let mut args = json!({ "id": "itm_01M9GPZBWX6NV6QXY0TV476KHK", "view": "full" });
        assert_eq!(record_rows_collection(&mut args).unwrap(), Some(RowCollection::Items));
        assert_eq!(args, json!({ "id": "itm_01M9GPZBWX6NV6QXY0TV476KHK", "view": "full", "collection": "items" }));
        let read: pill_proto::reads::RecordRowsArgs = serde_json::from_value(args).unwrap();
        assert_eq!(read.collection, RowCollection::Items);
        for (id, collection) in [("thr_01M9MYSZ810B9B9QGWMNZF7PY7", "threads"), ("out_01M98DX0HGN0AV0XEK2F3ZFVWH", "outcomes"), ("rol_01M97EWDP5QCEZDEZM20FGYDE2", "roles"), ("con_01M9BG30V382NBGP9GDCBV7SQW", "connections"), ("job_01M97EWDP5QCEZDEZM20FGYDE3", "jobs"), ("prl_01M97EWDP5QCEZDEZM20FGYDE2", "pr_links")] {
            let mut args = json!({ "id": id });
            assert!(record_rows_collection(&mut args).unwrap().is_some(), "{id}");
            assert_eq!(args["collection"], json!(collection), "{id}");
        }
        let mut named = json!({ "collection": "asks", "id": "itm_01M9GPZBWX6NV6QXY0TV476KHK" });
        assert_eq!(record_rows_collection(&mut named).unwrap(), None);
        assert_eq!(named["collection"], json!("asks"), "what was named is read as named");
        let mut nothing = json!({ "project": "prj_01M97EWDP5QCEZDEZM20FGYDE0" });
        assert_eq!(record_rows_collection(&mut nothing).unwrap(), None, "serde still says `collection` is missing");
    }

    /// An id inferred from with spaces round it or its prefix in capitals
    /// is put back as the record keeps it, so the read finds the row; the
    /// rest of it is kept as sent.
    #[test]
    fn record_rows_puts_back_the_id_it_inferred_from_as_kept() {
        use pill_proto::reads::RowCollection;
        let mut args = json!({ "id": " ITM_01M9GPZBWX6NV6QXY0TV476KHK " });
        assert_eq!(record_rows_collection(&mut args).unwrap(), Some(RowCollection::Items));
        assert_eq!(args, json!({ "id": "itm_01M9GPZBWX6NV6QXY0TV476KHK", "collection": "items" }));
        let mut args = json!({ "id": "Thr_01M9MYSZ810B9B9QGWMNZF7PY7" });
        assert_eq!(record_rows_collection(&mut args).unwrap(), Some(RowCollection::Threads));
        assert_eq!(args["id"], json!("thr_01M9MYSZ810B9B9QGWMNZF7PY7"));
        let mut kept = json!({ "id": "out_01M98DX0HGN0AV0XEK2F3ZFVWH" });
        record_rows_collection(&mut kept).unwrap();
        assert_eq!(kept["id"], json!("out_01M98DX0HGN0AV0XEK2F3ZFVWH"), "already as kept: as sent");
    }

    /// `item` or `thread` with no `collection` is never read as an id: the
    /// refusal says both forms. An id of no collection names its tool.
    #[test]
    fn record_rows_never_guesses_from_item_or_thread() {
        let mut args = json!({ "item": "itm_01M9GPZBWX6NV6QXY0TV476KHK" });
        let why = record_rows_collection(&mut args).unwrap_err();
        assert!(why.contains("collection: \"items\", id: \"itm_01M9GPZBWX6NV6QXY0TV476KHK\"") && why.contains("`project`"), "{why}");
        assert!(why.contains("`item` is no field of it") && why.contains("pick by its `item`"), "{why}");
        assert!(args.get("collection").is_none());
        let mut args = json!({ "thread": "thr_01M9MYSZ810B9B9QGWMNZF7PY7", "collection": null });
        let why = record_rows_collection(&mut args).unwrap_err();
        assert!(why.contains("collection: \"threads\", id: \"thr_01M9MYSZ810B9B9QGWMNZF7PY7\""), "{why}");
        assert!(why.contains("`collection: <the kind>` with `thread: \"thr_01M9MYSZ810B9B9QGWMNZF7PY7\"`"), "{why}");
        assert!(!why.contains("no field of it") && !why.contains("`project`"), "`thread` is a field of it: {why}");
        let mut args = json!({ "id": "bpo_01M9GPZZVMGV473Y9R2037WQEK" });
        let why = record_rows_collection(&mut args).unwrap_err();
        assert!(why.contains("read it with `board_read`"), "{why}");
        let mut args = json!({ "id": "something" });
        let why = record_rows_collection(&mut args).unwrap_err();
        assert!(why.contains("missing field `collection`"), "{why}");
    }
}
