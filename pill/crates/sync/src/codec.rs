//! A frame as bytes: two bytes of header, then JSON, deflated when that
//! makes it smaller.

use std::io::{Read, Write};

use bytes::Bytes;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use pill_proto::client::{binary_message, header, split, split_binary, ClientFrame, HeaderError, RawBytes, Wanted, HEADER_LEN};
use pill_proto::event::CommandId;
use pill_proto::vault::{guarded_command, guarded_read, wipe_bytes, wipe_json, WipedBytes};
use serde::de::DeserializeOwned;
use serde::Serialize;

/// Why a message could not be read.
#[derive(Debug, thiserror::Error)]
pub enum CodecError {
    #[error("{0}")]
    Header(#[from] HeaderError),
    #[error("the body does not inflate: {0}")]
    Inflate(std::io::Error),
    #[error("the body inflates to more than {0} bytes")]
    TooLarge(usize),
    #[error("the body is not a frame: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Binary(&'static str),
}

/// How frames are written.
#[derive(Clone, Copy, Debug)]
pub struct Packing {
    /// A body of at least this many bytes is deflated.
    pub deflate_over: usize,
    /// How hard to deflate, 1 (fast) to 9.
    pub level: u32,
}

impl Default for Packing {
    fn default() -> Packing {
        Packing { deflate_over: 512, level: 1 }
    }
}

/// The most JSON packed on an async thread: deflating more keeps the others
/// on it waiting, so it is done on a thread that may block.
pub(crate) const PACK_INLINE_MOST: usize = 64 * 1024;

/// A message from a frame's JSON.
pub fn pack(json: &[u8], packing: Packing) -> Bytes {
    if json.len() >= packing.deflate_over {
        let mut out = Vec::with_capacity(HEADER_LEN + json.len() / 4);
        out.extend_from_slice(&header(true));
        let mut encoder = DeflateEncoder::new(out, Compression::new(packing.level.clamp(1, 9)));
        if encoder.write_all(json).is_ok() {
            if let Ok(out) = encoder.finish() {
                if out.len() < HEADER_LEN + json.len() {
                    return Bytes::from(out);
                }
            }
        }
    }
    let mut out = Vec::with_capacity(HEADER_LEN + json.len());
    out.extend_from_slice(&header(false));
    out.extend_from_slice(json);
    Bytes::from(out)
}

/// A message from a frame.
pub fn encode<T: Serialize>(frame: &T, packing: Packing) -> Bytes {
    // A frame is plain data: it always has a JSON form.
    let json = serde_json::to_vec(frame).unwrap_or_else(|_| b"{}".to_vec());
    pack(&json, packing)
}

/// Counts what is written to it, and keeps none of it.
struct Length(usize);

impl Write for Length {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 += bytes.len();
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// How many bytes `value` takes as JSON, counted with none of them kept.
pub(crate) fn json_len<T: Serialize>(value: &T) -> usize {
    let mut length = Length(0);
    // Plain data always has a JSON form.
    let _ = serde_json::to_writer(&mut length, value);
    length.0
}

/// A message from a frame that may hold what is told once: written over in
/// memory when its last holder lets it go. Never deflated, and measured
/// first, so making it leaves no other copy (a buffer outgrown, the
/// deflater's own).
pub fn encode_wiped<T: Serialize>(frame: &T) -> Bytes {
    let mut out = WipedBytes(Vec::with_capacity(HEADER_LEN + json_len(frame).max(2)));
    out.0.extend_from_slice(&header(false));
    // A frame is plain data: it always has a JSON form.
    if serde_json::to_writer(&mut out.0, frame).is_err() {
        out.0.truncate(HEADER_LEN);
        out.0.extend_from_slice(b"{}");
    }
    Bytes::from_owner(out)
}

/// A message's JSON. `most` bounds what a deflated body may grow to.
pub fn unpack(message: &[u8], most: usize) -> Result<Vec<u8>, CodecError> {
    let (deflated, body) = split(message)?;
    if !deflated {
        if body.len() > most {
            return Err(CodecError::TooLarge(most));
        }
        return Ok(body.to_vec());
    }
    let mut json = Vec::with_capacity(body.len().saturating_mul(4).min(most));
    let mut decoder = DeflateDecoder::new(body).take(most as u64 + 1);
    decoder.read_to_end(&mut json).map_err(CodecError::Inflate)?;
    if json.len() > most {
        return Err(CodecError::TooLarge(most));
    }
    Ok(json)
}

/// A frame from a message.
pub fn decode<T: DeserializeOwned>(message: &[u8], most: usize) -> Result<T, CodecError> {
    Ok(serde_json::from_slice(&unpack(message, most)?)?)
}

/// [`decode`] for a message that may hold a secret: its JSON is written over
/// once read. The message is its caller's to wipe.
pub fn decode_wiped<T: DeserializeOwned>(message: &[u8], most: usize) -> Result<T, CodecError> {
    let json = WipedBytes(unpack(message, most)?);
    Ok(serde_json::from_slice(json.as_ref())?)
}

/// Whether what a message was read as may hold a secret, so its bytes are
/// written over once it is read: a command or a read that may carry one
/// ([`guarded_command`], [`guarded_read`]), what a person types on a desktop
/// they took over, a secret form's frame, a device's new key (its token comes
/// with it), or one that did not read (whatever it was).
pub(crate) fn holds_secrets(read: &Result<ClientFrame, Unread>) -> bool {
    match read {
        Ok(ClientFrame::Cmd(command)) => guarded_command(&command.name),
        Ok(ClientFrame::Get(get)) => match &get.what {
            Wanted::Read { name, .. } => guarded_read(name),
            Wanted::CuaInput { .. } => true,
            _ => false,
        },
        Ok(ClientFrame::SecretIntake(_) | ClientFrame::DeviceKeyAdd(_)) | Err(_) => true,
        Ok(_) => false,
    }
}

/// A frame from a message's JSON, which is written over once read when it
/// may hold a secret ([`holds_secrets`]).
fn read_json(mut json: Vec<u8>) -> Result<ClientFrame, Unread> {
    let read = serde_json::from_slice(&json).map_err(|why| unread(&json, why, false));
    if holds_secrets(&read) {
        wipe_bytes(&mut json);
    }
    read
}

/// A client's frame from a message. `binary`: the line said
/// [`pill_proto::client::BINARY_BYTES_FEATURE`], so a binary message is
/// read too ([`pill_proto::client::FLAG_BINARY`]); only a command carries
/// bytes, as its [`pill_proto::client::CommandFrame::raw`]. Else a binary
/// message is refused, as a hub from before it refuses one.
pub fn decode_client(message: &[u8], most: usize, binary: bool) -> Result<ClientFrame, CodecError> {
    read_client(message, most, binary).map_err(Unread::into_error)
}

/// The most of a reason told back for a frame that did not read, in bytes:
/// a malformed id may be as long as the message, and is never echoed whole.
pub const UNREAD_REASON_MOST: usize = 512;

/// A message on a line that said hello which is not a client's frame, and
/// what the line does about it. Only a well-formed JSON object whose fields
/// do not read (an id that is no id, as `thr_bad`) leaves the line open:
/// the request it names is answered, so one bad id held by a device never
/// drops every other read and command on its line.
#[derive(Debug)]
pub enum Unread {
    /// A read (`get`, `page`, `detail`) with its number: answered `failed`.
    Failed { req: u64, why: CodecError },
    /// A command with its id: refused as invalid.
    Refused { id: CommandId, why: CodecError },
    /// What is on screen (`open`, `close`, `view`, `board`), or how
    /// the line is paced (`pace`): nothing is changed, nothing is answered.
    Ignored { t: &'static str, why: CodecError },
    /// Anything else: the line closes, as it always has.
    Close(CodecError),
}

impl Unread {
    /// The error, whatever the line does about it.
    pub fn into_error(self) -> CodecError {
        match self {
            Unread::Failed { why, .. } | Unread::Refused { why, .. } | Unread::Ignored { why, .. } | Unread::Close(why) => why,
        }
    }

    /// Why, in at most [`UNREAD_REASON_MOST`] bytes.
    pub fn reason(&self) -> String {
        let why = match self {
            Unread::Failed { why, .. } | Unread::Refused { why, .. } | Unread::Ignored { why, .. } | Unread::Close(why) => why,
        };
        bounded(&why.to_string(), UNREAD_REASON_MOST)
    }
}

/// At most `most` bytes of `text`, cut on a character's boundary.
fn bounded(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_owned();
    }
    let mut end = most;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

/// A client's frame from a message, or what to do with one that is not
/// ([`Unread`]). As [`decode_client`] otherwise.
pub fn read_client(message: &[u8], most: usize, binary: bool) -> Result<ClientFrame, Unread> {
    if !binary {
        return read_json(unpack(message, most).map_err(Unread::Close)?);
    }
    let parts = split_binary(message).map_err(|why| Unread::Close(why.into()))?;
    let Some(raw) = parts.raw else {
        return read_json(unpack(message, most).map_err(Unread::Close)?);
    };
    if parts.json.len() > most {
        return Err(Unread::Close(CodecError::TooLarge(most)));
    }
    match serde_json::from_slice::<ClientFrame>(parts.json).map_err(|why| unread(parts.json, why, true))? {
        ClientFrame::Cmd(mut command) => {
            command.raw = Some(RawBytes(raw.to_vec()));
            Ok(ClientFrame::Cmd(command))
        }
        _ => Err(Unread::Close(CodecError::Binary("only a command carries bytes after its frame"))),
    }
}

/// What a line does with JSON that did not read as a client's frame.
/// `bytes`: it came with bytes after it, which only a command may.
fn unread(json: &[u8], why: serde_json::Error, bytes: bool) -> Unread {
    // JSON that does not parse at all, or ends early, is a broken line.
    if !why.is_data() {
        return Unread::Close(why.into());
    }
    let Ok(mut frame) = serde_json::from_slice::<serde_json::Value>(json) else {
        return Unread::Close(why.into());
    };
    let unread = unread_as(&frame, why, bytes);
    // A second copy of whatever it held.
    wipe_json(&mut frame);
    unread
}

/// [`unread`], by what the JSON says it is.
fn unread_as(frame: &serde_json::Value, why: serde_json::Error, bytes: bool) -> Unread {
    let Some(t) = frame.get("t").and_then(|t| t.as_str()) else {
        return Unread::Close(why.into());
    };
    let why = CodecError::Json(why);
    match t {
        "cmd" => match frame.get("id").and_then(|id| id.as_str()) {
            Some(id) if !id.is_empty() => Unread::Refused { id: id.to_owned(), why },
            _ => Unread::Close(why),
        },
        _ if bytes => Unread::Close(CodecError::Binary("only a command carries bytes after its frame")),
        "get" | "page" | "detail" => match frame.get("req").and_then(|req| req.as_u64()) {
            Some(req) if req > 0 => Unread::Failed { req, why },
            _ => Unread::Close(why),
        },
        "open" => Unread::Ignored { t: "open", why },
        "close" => Unread::Ignored { t: "close", why },
        "view" => Unread::Ignored { t: "view", why },
        "board" => Unread::Ignored { t: "board", why },
        "pace" => Unread::Ignored { t: "pace", why },
        _ => Unread::Close(why),
    }
}

/// A frame and bytes after it, as a binary message
/// ([`pill_proto::client::FLAG_BINARY`]): only to a line that said
/// [`pill_proto::client::BINARY_BYTES_FEATURE`].
pub fn encode_binary<T: Serialize>(frame: &T, raw: &[u8]) -> Bytes {
    let json = serde_json::to_vec(frame).unwrap_or_else(|_| b"{}".to_vec());
    Bytes::from(binary_message(&json, raw))
}

#[cfg(test)]
mod wiped_tests {
    use super::*;

    #[test]
    fn a_frame_told_once_is_written_as_any_and_never_deflated() {
        for text in ["PRK1-TOLD".to_owned(), "PRK1-TOLD ".repeat(1_000)] {
            let frame = serde_json::json!({ "t": "done", "recovery_key": text });
            let bytes = encode_wiped(&frame);
            assert_eq!(bytes[..HEADER_LEN], header(false));
            assert_eq!(decode::<serde_json::Value>(&bytes, usize::MAX).unwrap(), frame);
            assert_eq!(decode_wiped::<serde_json::Value>(&bytes, usize::MAX).unwrap(), frame);
        }
    }

    #[test]
    fn only_what_may_hold_a_secret_is_written_over() {
        let read = |frame: serde_json::Value| read_client(&encode(&frame, Packing::default()), usize::MAX, false);
        let command = |name: &str| serde_json::json!({ "t": "cmd", "id": "c", "name": name, "args": {} });
        for name in ["vault.password_enable", "vault.source_add", "secret.save"] {
            assert!(holds_secrets(&read(command(name))), "{name}");
        }
        assert!(!holds_secrets(&read(command("thread.send"))));
        for name in ["ask.answer", "ask.answer_many"] {
            assert!(holds_secrets(&read(command(name))), "{name}");
        }
        let get = |name: &str| serde_json::json!({ "t": "get", "req": 1, "what": "read", "name": name, "args": { "settings_token": "vsu_a" } });
        for (name, holds) in [("secrets.list", true), (pill_proto::reads::SECRET_HISTORY_READ, true), ("settings.list", false)] {
            let read = read(get(name));
            assert!(matches!(&read, Ok(ClientFrame::Get(_))), "{name}: {read:?}");
            assert_eq!(holds_secrets(&read), holds, "{name}");
        }
        let typed = read(serde_json::json!({ "t": "get", "req": 1, "what": "cua_input", "thread": "thr_01JD0000000000000000000001", "seq": 1, "event": { "kind": "type_text", "text": "hunter2" } }));
        assert!(matches!(&typed, Ok(ClientFrame::Get(_))), "{typed:?}");
        assert!(holds_secrets(&typed), "what a person types on a desktop they took over");
        let key = read(serde_json::json!({ "t": "device_key_add", "public_key": "BA", "token": "the-devices-own" }));
        assert!(matches!(&key, Ok(ClientFrame::DeviceKeyAdd(_))), "{key:?}");
        assert!(holds_secrets(&key), "the device's token comes with its key");
        assert!(holds_secrets(&read(serde_json::json!({ "t": "cmd", "id": "c", "name": 7 }))), "one that did not read");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::client::{ClientFrame, FeedFrame, Ping, FLAG_DEFLATE};

    #[test]
    fn a_small_frame_is_plain_and_a_large_one_is_deflated() {
        let packing = Packing { deflate_over: 64, level: 1 };
        let small = encode(&FeedFrame::Pong(Ping { n: 7 }), packing);
        assert_eq!(small[1], 0);
        assert_eq!(&small[HEADER_LEN..], br#"{"t":"pong","n":7}"#);
        assert_eq!(decode::<FeedFrame>(&small, 1 << 20).unwrap(), FeedFrame::Pong(Ping { n: 7 }));

        let json = format!(r#"{{"t":"ping","n":1,"pad":"{}"}}"#, "abc".repeat(400));
        let large = pack(json.as_bytes(), packing);
        assert_eq!(large[1], FLAG_DEFLATE);
        assert!(large.len() < json.len() / 4, "{} of {}", large.len(), json.len());
        assert_eq!(unpack(&large, 1 << 20).unwrap(), json.as_bytes());
        assert_eq!(decode::<ClientFrame>(&large, 1 << 20).unwrap(), ClientFrame::Ping(Ping { n: 1 }));
    }

    #[test]
    fn what_does_not_shrink_is_sent_plain() {
        // Bytes with no pattern to them do not deflate.
        let mut noise = Vec::new();
        let mut x: u32 = 0x9e37_79b9;
        for _ in 0..2_000 {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            noise.push(b'!' + (x % 90) as u8);
        }
        let message = pack(&noise, Packing { deflate_over: 16, level: 9 });
        assert!(message.len() <= HEADER_LEN + noise.len());
        assert_eq!(unpack(&message, 1 << 20).unwrap(), noise);
    }

    #[test]
    fn a_command_carries_its_bytes_on_a_binary_line_and_nothing_else_does() {
        use pill_proto::client::{binary_message, BINARY_HEADER_LEN, FLAG_BINARY};
        let json = br#"{"t":"cmd","id":"c1","name":"attachment.upload","args":{"upload_id":"ul_1","offset":0,"done":false}}"#;
        let raw = vec![7u8; 300_000];
        let message = binary_message(json, &raw);
        match decode_client(&message, 1 << 20, true).unwrap() {
            ClientFrame::Cmd(command) => {
                assert_eq!((command.name.as_str(), command.args["offset"].as_u64()), ("attachment.upload", Some(0)));
                assert_eq!(command.raw, Some(RawBytes(raw.clone())));
            }
            other => panic!("not a command: {other:?}"),
        }
        // A line that did not say `binary_bytes` refuses it, as an older hub does.
        assert!(matches!(decode_client(&message, 1 << 20, false), Err(CodecError::Header(HeaderError::Flags(FLAG_BINARY)))));
        // Only a command carries bytes.
        let ping = binary_message(br#"{"t":"ping","n":1}"#, b"xx");
        assert!(matches!(decode_client(&ping, 1 << 20, true), Err(CodecError::Binary(_))));
        // The JSON is bounded as a plain frame's is; the bytes by the message.
        assert!(matches!(decode_client(&message, 16, true), Err(CodecError::TooLarge(16))));
        // A plain message reads as before on a binary line, and carries nothing.
        let plain = encode(&ClientFrame::Ping(Ping { n: 3 }), Packing::default());
        assert_eq!(decode_client(&plain, 1 << 20, true).unwrap(), ClientFrame::Ping(Ping { n: 3 }));
        // A hub's binary answer: its frame, then the bytes, never deflated.
        let answer = encode_binary(&FeedFrame::Pong(Ping { n: 9 }), &raw);
        assert_eq!(answer[1], FLAG_BINARY);
        assert_eq!(answer.len(), BINARY_HEADER_LEN + br#"{"t":"pong","n":9}"#.len() + raw.len());
    }

    fn read(json: &str) -> Result<ClientFrame, Unread> {
        read_client(&pack(json.as_bytes(), Packing::default()), 1 << 20, false)
    }

    #[test]
    fn a_frame_whose_ids_do_not_read_names_what_it_was_for() {
        let bad = r#"{"t":"get","req":7,"what":"threads","threads":["thr_bad"]}"#;
        match read(bad) {
            Err(Unread::Failed { req: 7, why }) => assert!(why.to_string().contains("thr_bad"), "{why}"),
            other => panic!("not failed: {other:?}"),
        }
        // 128 bits overflow: the ULID's first character is at most 7.
        let overflow = r#"{"t":"page","req":3,"thread":"thr_ZZZZZZZZZZZZZZZZZZZZZZZZZZ","before":5,"limit":1}"#;
        assert!(matches!(read(overflow), Err(Unread::Failed { req: 3, .. })), "{:?}", read(overflow));
        let detail = r#"{"t":"detail","req":4,"thread":"itm_01M9D36J8FN91HZWKXSJH465TX","seq":1}"#;
        assert!(matches!(read(detail), Err(Unread::Failed { req: 4, .. })), "{:?}", read(detail));
        let command = r#"{"t":"cmd","id":"c9","name":"thread.open","args":{},"expect":"nope"}"#;
        match read(command) {
            Err(Unread::Refused { id, .. }) => assert_eq!(id, "c9"),
            other => panic!("not refused: {other:?}"),
        }
        for (json, t) in [
            (r#"{"t":"open","thread":"thr_bad","have":0}"#, "open"),
            (r#"{"t":"close","thread":"thr_bad"}"#, "close"),
            (r#"{"t":"view","project":"prj_bad"}"#, "view"),
            (r#"{"t":"board","project":"prj_bad"}"#, "board"),
            (r#"{"t":"pace","low_bandwidth":true,"defer_live_screens":true,"live_screen_threads":["thr_bad"]}"#, "pace"),
        ] {
            match read(json) {
                Err(Unread::Ignored { t: ignored, .. }) => assert_eq!(ignored, t),
                other => panic!("{t} not ignored: {other:?}"),
            }
        }
        // The client's check (`isTypedId` in `client/sync/src/ids.ts`) passes lower case: the hub reads it too.
        assert!(matches!(read(r#"{"t":"close","thread":"thr_01m9d36j8fn91hzwkxsjh465tx"}"#), Ok(ClientFrame::Close(_))));
        // Well-formed ones read as before.
        assert_eq!(read(r#"{"t":"close","thread":"thr_01M9D36J8FN91HZWKXSJH465TX"}"#).unwrap(), decode::<ClientFrame>(&pack(br#"{"t":"close","thread":"thr_01M9D36J8FN91HZWKXSJH465TX"}"#, Packing::default()), 1 << 20).unwrap());
    }

    #[test]
    fn a_broken_message_still_closes_the_line() {
        for json in [
            "{not json",
            r#"{"t":"get","req":7,"what":"threads","threads":["thr_bad"]"#,
            r#"["get"]"#,
            r#""get""#,
            r#"{"req":7,"threads":["thr_bad"]}"#,
            r#"{"t":7,"req":7}"#,
            r#"{"t":"get","req":0,"what":"threads","threads":["thr_bad"]}"#,
            r#"{"t":"get","what":"threads","threads":["thr_bad"]}"#,
            r#"{"t":"get","req":-1,"what":"threads","threads":["thr_bad"]}"#,
            r#"{"t":"get","req":"7","what":"threads","threads":["thr_bad"]}"#,
            r#"{"t":"cmd","id":"","name":"x","args":{},"expect":"nope"}"#,
            r#"{"t":"cmd","name":"x","args":{},"expect":"nope"}"#,
            r#"{"t":"ping","n":"x"}"#,
            r#"{"t":"hello","token":7}"#,
        ] {
            assert!(matches!(read(json), Err(Unread::Close(_))), "{json}: {:?}", read(json));
            assert!(decode_client(&pack(json.as_bytes(), Packing::default()), 1 << 20, false).is_err(), "{json}");
        }
        assert!(matches!(read_client(&[9, 0, b'{'], 10, false), Err(Unread::Close(CodecError::Header(_)))));
        assert!(matches!(read_client(&pack(&[b' '; 2_000], Packing::default()), 100, false), Err(Unread::Close(CodecError::TooLarge(100)))));
    }

    #[test]
    fn a_reason_is_bounded_however_long_the_bad_id() {
        let long = format!("thr_{}", "é".repeat(400_000));
        let json = format!(r#"{{"t":"get","req":2,"what":"threads","threads":["{long}"]}}"#);
        let unread = read(&json).unwrap_err();
        assert!(matches!(unread, Unread::Failed { req: 2, .. }), "{unread:?}");
        let reason = unread.reason();
        assert!(reason.len() <= UNREAD_REASON_MOST && !reason.is_empty(), "{}", reason.len());
        assert_eq!(bounded("ab", 1), "a");
        assert_eq!(bounded("é", 1), "");
    }

    #[test]
    fn bytes_after_a_frame_are_refused_unless_a_command_names_itself() {
        use pill_proto::client::binary_message;
        let command = binary_message(br#"{"t":"cmd","id":"c1","name":"attachment.upload","args":{},"expect":"nope"}"#, b"xx");
        match read_client(&command, 1 << 20, true) {
            Err(Unread::Refused { id, .. }) => assert_eq!(id, "c1"),
            other => panic!("not refused: {other:?}"),
        }
        let get = binary_message(br#"{"t":"get","req":7,"what":"threads","threads":["thr_bad"]}"#, b"xx");
        assert!(matches!(read_client(&get, 1 << 20, true), Err(Unread::Close(CodecError::Binary(_)))));
        let open = binary_message(br#"{"t":"open","thread":"thr_bad","have":0}"#, b"xx");
        assert!(matches!(read_client(&open, 1 << 20, true), Err(Unread::Close(CodecError::Binary(_)))));
        let broken = binary_message(br#"{"t":"cmd","id":"c1""#, b"xx");
        assert!(matches!(read_client(&broken, 1 << 20, true), Err(Unread::Close(CodecError::Json(_)))));
        // Not said in the hello: the flag alone closes the line.
        assert!(matches!(read_client(&command, 1 << 20, false), Err(Unread::Close(CodecError::Header(_)))));
    }

    #[test]
    fn a_body_that_inflates_past_the_limit_is_refused() {
        let json = vec![b' '; 100_000];
        let message = pack(&json, Packing::default());
        assert!(message.len() < 1_000);
        assert!(matches!(unpack(&message, 10_000), Err(CodecError::TooLarge(10_000))));
        assert!(unpack(&message, 100_000).is_ok());
        assert!(matches!(unpack(&[9, 0, b'{'], 10), Err(CodecError::Header(HeaderError::Version(9)))));
    }
}
