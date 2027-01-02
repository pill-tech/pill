//! Localhost IPC bearer — who may drive the engine over `ws://127.0.0.1:{port}`.
//!
//! The Origin check in [`crate::serve_ws_listener`] keeps browser pages out, but
//! any local process can open a TCP socket to the port. Every engine start that
//! binds the port therefore mints a fresh 32-byte token, writes it to
//! `{data_dir}/ipc-token` (owner-only, atomic replace), and the server refuses a
//! WebSocket handshake without `Authorization: Bearer <token>`. Clients read the
//! file at dial time, so they keep working across engine restarts.
//!
//! Client resolution order ([`client_tokens`]): the file named by
//! `$ZERON_IPC_TOKEN_FILE` alone when set (what the engine hands the `zeron
//! mcp` servers it injects into agents), else `$ZERON_IPC_TOKEN` (explicit
//! value), then `{data_dir}/ipc-token`.
//! In-process (in-memory) transports never see any of this.
//!
//! Three tokens, two authorities ([`crate::Caller`]):
//!
//! - the full token (`ipc-token`) is the app's and the CLI's;
//! - a chat's token ([`chat_token`], published by [`issue_chat_token`] under
//!   `ipc-chat-tokens/`) is what the engine hands the `zeron mcp` server it
//!   injects into that chat's run. It names its chat under a MAC keyed by
//!   the full token, so the server learns who asks from the credential
//!   itself. An agent can neither make another chat's token nor pass for
//!   another chat with its own;
//! - the shared agent token (`ipc-token-agent`) is for a `zeron mcp` someone
//!   configured by hand. It speaks for no chat.
//!
//! The server answers the last two only the methods [`crate::agent_allowed`]
//! lists. [`CHAT_HEADER`] grants nothing: one that says anything but what the
//! credential proves is refused. A client given `$ZERON_IPC_TOKEN_FILE` uses
//! that file alone: it never falls back to another token.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

/// File name of the token inside the engine's data dir.
pub const TOKEN_FILE_NAME: &str = "ipc-token";
/// Explicit token value for a client (wins over every file).
pub const TOKEN_ENV: &str = "ZERON_IPC_TOKEN";
/// Path of a token file for a client (the engine injects this into `zeron mcp`).
pub const TOKEN_FILE_ENV: &str = "ZERON_IPC_TOKEN_FILE";
/// File name of the agent-scoped token inside the engine's data dir.
pub const AGENT_TOKEN_FILE_NAME: &str = "ipc-token-agent";
/// Handshake header naming the chat an agent's MCP server serves. It proves
/// nothing: the chat is the one the credential proves
/// ([`crate::Caller::Agent`]), and a header naming another is refused.
pub const CHAT_HEADER: &str = "x-zeron-chat";

/// Folder of the chats' own tokens inside the engine's data dir.
pub const CHAT_TOKENS_DIR_NAME: &str = "ipc-chat-tokens";

/// What a chat's token starts with (no other token holds a dot).
const CHAT_TOKEN_PREFIX: &str = "zchat1.";
/// What the MAC is for: it can never be one the full token keys elsewhere.
const CHAT_TOKEN_DOMAIN: &[u8] = b"zeron-agent-chat-v1\0";
/// The longest chat id a token is made for.
const MAX_CHAT_BYTES: usize = 128;

/// `{data_dir}/ipc-token`.
pub fn token_path(data_dir: &Path) -> PathBuf {
    data_dir.join(TOKEN_FILE_NAME)
}

/// `{data_dir}/ipc-token-agent`.
pub fn agent_token_path(data_dir: &Path) -> PathBuf {
    data_dir.join(AGENT_TOKEN_FILE_NAME)
}

/// Where [`issue_chat_token`] publishes `chat`'s token: a name made from the
/// id, which may hold anything.
pub fn chat_token_path(data_dir: &Path, chat: &str) -> PathBuf {
    let name = hex(&Sha256::digest(chat.as_bytes())[..16]);
    data_dir.join(CHAT_TOKENS_DIR_NAME).join(name)
}

/// The tokens one engine start serves: the full one and the agent-scoped one.
#[derive(Clone)]
pub struct IpcTokens {
    pub full: String,
    pub agent: String,
}

impl IpcTokens {
    /// Fresh tokens, not written anywhere (tests, in-process servers).
    pub fn generate() -> io::Result<Self> {
        Ok(Self {
            full: generate_token()?,
            agent: generate_token()?,
        })
    }
}

/// Mint both tokens and publish them at `{data_dir}/ipc-token` and
/// `{data_dir}/ipc-token-agent`. The chats' tokens of the last start go: they
/// stopped working with the full token that keyed them.
pub fn issue_tokens(data_dir: &Path) -> io::Result<IpcTokens> {
    match std::fs::remove_dir_all(data_dir.join(CHAT_TOKENS_DIR_NAME)) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => {
            tracing::warn!(error = %err, "rpc: the last start's chat tokens stay on disk (they no longer work)");
        }
        _ => {}
    }
    let agent = generate_token()?;
    write_token(&agent_token_path(data_dir), &agent)?;
    let full = issue_token(data_dir)?;
    Ok(IpcTokens { full, agent })
}

/// The token that speaks for `chat` alone: `zchat1.<chat, hex>.<HMAC-SHA256
/// of it, keyed by the full token, hex>`. Whoever can make one holds the full
/// token, and already outranks every agent. It works until the next start's
/// full token.
pub fn chat_token(full: &str, chat: &str) -> io::Result<String> {
    if chat.is_empty() || chat.len() > MAX_CHAT_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "a chat's IPC token needs an id of 1 to {MAX_CHAT_BYTES} bytes, not {}",
                chat.len()
            ),
        ));
    }
    let mut mac = Hmac::<Sha256>::new_from_slice(full.as_bytes()).map_err(io::Error::other)?;
    mac.update(CHAT_TOKEN_DOMAIN);
    mac.update(chat.as_bytes());
    let proof = hex(&mac.finalize().into_bytes());
    Ok(format!(
        "{CHAT_TOKEN_PREFIX}{}.{proof}",
        hex(chat.as_bytes())
    ))
}

/// Publish `chat`'s token for the engine now serving `data_dir`, owner-only,
/// and say where. Called as a run of the chat starts; a file that already
/// holds it is left alone.
pub fn issue_chat_token(data_dir: &Path, chat: &str) -> io::Result<PathBuf> {
    let full = read_token(&token_path(data_dir))?.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "the engine has published no IPC token",
        )
    })?;
    let token = chat_token(&full, chat)?;
    let path = chat_token_path(data_dir, chat);
    if read_token(&path).ok().flatten().as_deref() == Some(token.as_str()) {
        return Ok(path);
    }
    let dir = data_dir.join(CHAT_TOKENS_DIR_NAME);
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }
    write_token(&path, &token)?;
    Ok(path)
}

/// 32 bytes from the OS CSPRNG, lowercase hex (64 chars).
pub fn generate_token() -> io::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)
        .map_err(|e| io::Error::other(format!("no OS randomness for the IPC token: {e}")))?;
    Ok(hex(&bytes))
}

/// Mint a fresh token and publish it at `{data_dir}/ipc-token`. Called by the
/// engine on every start that serves the IPC port; the previous token (and
/// every client still holding it) stops working.
pub fn issue_token(data_dir: &Path) -> io::Result<String> {
    let token = generate_token()?;
    write_token(&token_path(data_dir), &token)?;
    Ok(token)
}

/// Atomically replace `path` with `token`: a uniquely named sibling created
/// exclusively (never follows a planted symlink) with mode 0600, fsynced, then
/// renamed over the target. A reader sees the old token or the new one, never
/// a torn write.
///
/// Windows has no mode bits: the file inherits the ACL of the data dir
/// (`%LOCALAPPDATA%\Zeron` — owner, SYSTEM and Administrators only by
/// default), the same protection `session.json` relies on there.
pub fn write_token(path: &Path, token: &str) -> io::Result<()> {
    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let suffix = generate_token()?;
    let tmp = dir.join(format!(".{TOKEN_FILE_NAME}.{}.tmp", &suffix[..16]));
    let written = write_exclusive(&tmp, token).and_then(|()| std::fs::rename(&tmp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

/// Create `path` (which must not exist) owner-only and durably write `token`.
fn write_exclusive(path: &Path, token: &str) -> io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    #[cfg(unix)]
    {
        // umask can only clear bits, but be explicit about the contract.
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(token.as_bytes())?;
    file.write_all(b"\n")?;
    file.sync_all()
}

/// The token stored at `path`; `None` when the file is missing or empty.
pub fn read_token(path: &Path) -> io::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(raw) => Ok(Some(raw.trim().to_owned()).filter(|t| !t.is_empty())),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

/// Every token a client should try, best first, deduplicated: the
/// `$ZERON_IPC_TOKEN_FILE` file alone when it's set (an agent's MCP server),
/// else the `$ZERON_IPC_TOKEN` value, then `{data_dir}/ipc-token`. Read at call time — after an engine restart the
/// file already holds the new token. Empty when nothing is configured (an
/// older engine that predates IPC auth still accepts a bare dial).
pub fn client_tokens(data_dir: Option<&Path>) -> Vec<String> {
    let mut tokens: Vec<String> = Vec::new();
    let mut push = |token: Option<String>| {
        if let Some(token) = token.map(|t| t.trim().to_owned())
            && !token.is_empty()
            && !tokens.contains(&token)
        {
            tokens.push(token);
        }
    };
    if let Some(file) = std::env::var_os(TOKEN_FILE_ENV).filter(|f| !f.is_empty()) {
        // The file it was given is its authority (an agent's MCP server:
        // its chat's token). Never reach past it for another token.
        push(read_logged(Path::new(&file)));
        return tokens;
    }
    push(std::env::var(TOKEN_ENV).ok());
    if let Some(dir) = data_dir {
        push(read_logged(&token_path(dir)));
    }
    tokens
}

/// The tokens an agent's MCP server tries: the `$ZERON_IPC_TOKEN_FILE` file
/// when set (its chat's own token), else `{data_dir}/ipc-token-agent`. Never
/// the full token.
pub fn agent_client_tokens(data_dir: Option<&Path>) -> Vec<String> {
    let file = std::env::var_os(TOKEN_FILE_ENV)
        .filter(|f| !f.is_empty())
        .map(PathBuf::from)
        .or_else(|| data_dir.map(agent_token_path));
    file.and_then(|file| read_logged(&file))
        .map(|token| token.trim().to_owned())
        .filter(|token| !token.is_empty())
        .into_iter()
        .collect()
}

fn read_logged(path: &Path) -> Option<String> {
    read_token(path).unwrap_or_else(|err| {
        tracing::warn!(path = %path.display(), error = %err, "rpc: cannot read the IPC token");
        None
    })
}

/// What an `Authorization` header proves about its sender.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Bearer {
    /// The full token: the app or the CLI.
    Full,
    /// The shared agent token: an agent, of no chat it can prove.
    Agent,
    /// A chat's own token: an agent of this chat.
    Chat(String),
}

/// Which of this start's tokens an `Authorization` header carries; `None`:
/// none of them.
pub(crate) fn bearer(tokens: &IpcTokens, header: Option<&[u8]>) -> Option<Bearer> {
    // Both compared, always, in constant time.
    let full = bearer_matches(&tokens.full, header);
    let agent = bearer_matches(&tokens.agent, header);
    match (full, agent) {
        (true, _) => Some(Bearer::Full),
        (false, true) => Some(Bearer::Agent),
        _ => chat_of(&tokens.full, strip_bearer(header?)?).map(Bearer::Chat),
    }
}

/// The chat whose token `presented` is. The token is made again from the chat
/// it names and compared whole, in constant time: it has one spelling.
fn chat_of(full: &str, presented: &[u8]) -> Option<String> {
    let named = presented.strip_prefix(CHAT_TOKEN_PREFIX.as_bytes())?;
    let named = &named[..named.iter().position(|byte| *byte == b'.')?];
    if named.len() > MAX_CHAT_BYTES * 2 {
        return None;
    }
    let chat = String::from_utf8(unhex(named)?).ok()?;
    let expected = chat_token(full, &chat).ok()?;
    constant_time_eq(presented, expected.as_bytes()).then_some(chat)
}

/// Does an `Authorization` header value carry exactly `expected` as its bearer?
/// Constant-time over the token bytes (the length is not secret: these tokens
/// are 64 hex chars).
pub(crate) fn bearer_matches(expected: &str, header: Option<&[u8]>) -> bool {
    let Some(header) = header else {
        return false;
    };
    let Some(presented) = strip_bearer(header) else {
        return false;
    };
    constant_time_eq(presented, expected.as_bytes())
}

fn strip_bearer(header: &[u8]) -> Option<&[u8]> {
    const SCHEME: &[u8] = b"bearer ";
    if header.len() < SCHEME.len() || !header[..SCHEME.len()].eq_ignore_ascii_case(SCHEME) {
        return None;
    }
    Some(header[SCHEME.len()..].trim_ascii())
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let diff = a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y));
    std::hint::black_box(diff) == 0
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[usize::from(byte >> 4)] as char);
        out.push(DIGITS[usize::from(byte & 0x0f)] as char);
    }
    out
}

fn unhex(digits: &[u8]) -> Option<Vec<u8>> {
    let (pairs, []) = digits.as_chunks::<2>() else {
        return None;
    };
    let digit = |byte: u8| {
        char::from(byte)
            .to_digit(16)
            .and_then(|value| u8::try_from(value).ok())
    };
    pairs
        .iter()
        .map(|&[high, low]| Some((digit(high)? << 4) | digit(low)?))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_fresh_32_byte_hex() {
        let a = generate_token().unwrap();
        let b = generate_token().unwrap();
        assert_eq!(a.len(), 64);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn issue_replaces_the_file_owner_only() {
        let dir = tempfile::tempdir().unwrap();
        let first = issue_token(dir.path()).unwrap();
        assert_eq!(
            read_token(&token_path(dir.path())).unwrap(),
            Some(first.clone())
        );
        let second = issue_token(dir.path()).unwrap();
        assert_ne!(first, second, "every engine start rotates the token");
        assert_eq!(read_token(&token_path(dir.path())).unwrap(), Some(second));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(token_path(dir.path()))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "token file must be owner-only");
        }
        // No temp files left behind.
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, vec![TOKEN_FILE_NAME.to_string()]);
    }

    #[cfg(unix)]
    #[test]
    fn issue_replaces_a_planted_symlink_instead_of_writing_through_it() {
        let dir = tempfile::tempdir().unwrap();
        let victim = dir.path().join("victim");
        std::fs::write(&victim, "untouched").unwrap();
        std::os::unix::fs::symlink(&victim, token_path(dir.path())).unwrap();
        issue_token(dir.path()).unwrap();
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "untouched");
        assert!(
            !std::fs::symlink_metadata(token_path(dir.path()))
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    #[test]
    fn missing_or_empty_token_reads_as_none() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read_token(&token_path(dir.path())).unwrap(), None);
        std::fs::write(token_path(dir.path()), "\n").unwrap();
        assert_eq!(read_token(&token_path(dir.path())).unwrap(), None);
    }

    /// A chat's token proves that chat, to the start whose full token made
    /// it, and nothing else does.
    #[test]
    fn a_chat_token_proves_its_chat_alone() {
        let tokens = IpcTokens::generate().unwrap();
        let proves = |token: &str| bearer(&tokens, Some(format!("Bearer {token}").as_bytes()));
        for chat in [
            "parent",
            "0b1c-4f",
            "with.dots and \u{e9}",
            &"x".repeat(128),
        ] {
            let token = chat_token(&tokens.full, chat).unwrap();
            assert_eq!(proves(&token), Some(Bearer::Chat(chat.to_owned())));
            assert!(!token.contains(&tokens.full) && !token.contains(&tokens.agent));
        }
        assert_eq!(proves(&tokens.full), Some(Bearer::Full));
        assert_eq!(proves(&tokens.agent), Some(Bearer::Agent));

        let mine = chat_token(&tokens.full, "parent").unwrap();
        let (_, proof) = mine.rsplit_once('.').unwrap();
        let named = |chat: &str| hex(chat.as_bytes());
        for forged in [
            // Another chat's name beside this one's proof.
            format!("zchat1.{}.{proof}", named("helper")),
            // What an agent can make with the tokens it may hold.
            chat_token(&tokens.agent, "helper").unwrap(),
            chat_token(&mine, "helper").unwrap(),
            chat_token("", "helper").unwrap(),
            // Another start's.
            chat_token(&generate_token().unwrap(), "parent").unwrap(),
            // Unproven, cut short, run on, respelled.
            format!("zchat1.{}.", named("parent")),
            format!("zchat1.{}", named("parent")),
            format!("zchat1..{proof}"),
            "zchat1.".to_owned(),
            mine[..mine.len() - 1].to_owned(),
            format!("{mine}0"),
            mine.replace(&named("parent"), &named("parent").to_uppercase()),
            mine.replace("zchat1", "zchat2"),
            format!("zchat1.zz.{proof}"),
            format!("zchat1.7.{proof}"),
            format!("zchat1.ff.{proof}"),
            format!("zchat1.{}.{proof}", "70".repeat(4096)),
        ] {
            assert_eq!(proves(&forged), None, "{forged}");
        }

        assert!(chat_token(&tokens.full, "").is_err());
        assert!(chat_token(&tokens.full, &"x".repeat(129)).is_err());
    }

    /// A chat's token is published owner-only, for the engine now serving,
    /// and goes with the next start.
    #[test]
    fn a_chat_token_is_published_for_this_start_owner_only() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            issue_chat_token(dir.path(), "main").is_err(),
            "no engine has served here"
        );

        let first = issue_tokens(dir.path()).unwrap();
        // An id is never a path.
        for chat in ["main", "../../ipc-token", "/etc/passwd"] {
            let path = issue_chat_token(dir.path(), chat).unwrap();
            assert_eq!(
                path.parent(),
                Some(dir.path().join(CHAT_TOKENS_DIR_NAME).as_path())
            );
            assert_eq!(
                read_token(&path).unwrap(),
                Some(chat_token(&first.full, chat).unwrap())
            );
        }
        assert_eq!(
            read_token(&token_path(dir.path())).unwrap(),
            Some(first.full.clone())
        );
        let path = issue_chat_token(dir.path(), "main").unwrap();
        assert_eq!(path, chat_token_path(dir.path(), "main"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&path), 0o600);
            assert_eq!(mode(path.parent().unwrap()), 0o700);
            // The chat's next run writes nothing.
            let inode = std::fs::metadata(&path).unwrap().ino();
            issue_chat_token(dir.path(), "main").unwrap();
            assert_eq!(std::fs::metadata(&path).unwrap().ino(), inode);
        }

        let second = issue_tokens(dir.path()).unwrap();
        assert!(!path.exists(), "the last start's went");
        issue_chat_token(dir.path(), "main").unwrap();
        assert_eq!(
            read_token(&path).unwrap(),
            Some(chat_token(&second.full, "main").unwrap())
        );
    }

    #[test]
    fn bearer_matching_is_exact() {
        let token = "ab".repeat(32);
        let header = format!("Bearer {token}");
        assert!(bearer_matches(&token, Some(header.as_bytes())));
        assert!(bearer_matches(
            &token,
            Some(format!("bearer  {token} ").as_bytes())
        ));
        assert!(!bearer_matches(&token, None));
        assert!(!bearer_matches(&token, Some(token.as_bytes())));
        assert!(!bearer_matches(&token, Some(b"Bearer ")));
        assert!(!bearer_matches(
            &token,
            Some(format!("Bearer {}", "ab".repeat(31)).as_bytes())
        ));
        assert!(!bearer_matches(
            &token,
            Some(format!("Bearer {}cd", "ab".repeat(31)).as_bytes())
        ));
        assert!(!bearer_matches(
            &token,
            Some(format!("Basic {token}").as_bytes())
        ));
    }
}
