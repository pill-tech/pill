//! A client of one MCP server spoken over a pair of streams, one JSON-RPC
//! message a line: here the embedded driver's `cua-driver mcp --embedded`
//! proxy, over its stdin and stdout.
//!
//! Requests from many callers go side by side, each under an id of the
//! client's own, and each answer reaches the request it answers. When the
//! server's side ends (the proxy exited, the daemon behind it went away),
//! every request still waiting is answered with an error at once, and so is
//! every later one: a client is never used again after that, the
//! supervisor starts a new generation instead.

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pill_proto::vault::wipe_json;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot};
use zeroize::{Zeroize, Zeroizing};

/// What a caller reads when the server's side has ended.
pub const GONE: &str = "the computer-use driver went away";

type Reply = oneshot::Sender<Result<Said, McpError>>;

/// What the server wrote, wiped where it is let go of unread: a notice, an
/// answer nobody waits for any more. Best effort: what reads JSON may keep a
/// part of a text with escapes in it.
struct Said(Value);

impl Drop for Said {
    fn drop(&mut self) {
        wipe_json(&mut self.0);
    }
}

impl Said {
    fn taken(mut self) -> Value {
        self.0.take()
    }
}

/// The server's lines, one after another, in buffers wiped as they are read
/// out of and when dropped.
struct Lines<R> {
    read: R,
    /// Read, and not in a line yet: `chunk[at..end]`.
    chunk: Zeroizing<Vec<u8>>,
    at: usize,
    end: usize,
    line: Zeroizing<Vec<u8>>,
}

impl<R: AsyncRead + Unpin> Lines<R> {
    fn new(read: R) -> Self {
        Self {
            read,
            chunk: Zeroizing::new(vec![0; 16 * 1024]),
            at: 0,
            end: 0,
            line: Zeroizing::default(),
        }
    }

    /// The next one, without its newline; none once the server's side ended.
    async fn next(&mut self) -> Option<&[u8]> {
        self.line = Zeroizing::default();
        loop {
            if self.at == self.end {
                self.chunk[..self.end].zeroize();
                (self.at, self.end) = (0, self.read.read(&mut self.chunk).await.ok()?);
                if self.end == 0 {
                    return (!self.line.is_empty()).then_some(self.line.as_slice());
                }
            }
            let unread = &self.chunk[self.at..self.end];
            let ends = unread.iter().position(|byte| *byte == b'\n');
            let more = &unread[..ends.unwrap_or(unread.len())];
            if self.line.capacity() - self.line.len() < more.len() {
                // Into a wider one, for what a buffer grows out of is not wiped.
                let mut wider = Zeroizing::new(Vec::with_capacity(
                    (self.line.len() + more.len()).max(self.line.capacity() * 2),
                ));
                wider.extend_from_slice(&self.line);
                self.line = wider;
            }
            self.line.extend_from_slice(more);
            self.at += more.len() + usize::from(ends.is_some());
            if ends.is_some() {
                return Some(self.line.as_slice());
            }
        }
    }
}

/// A request that failed: the server's JSON-RPC error, or the client's own.
#[derive(Clone, Debug, PartialEq)]
pub enum McpError {
    /// The server answered with an error. Its words may repeat what it was
    /// given ([`McpClient::request_secret`]): wiped when dropped.
    Server {
        code: i64,
        message: Zeroizing<String>,
    },
    /// No answer: the server went away, or the wait was cancelled.
    Transport(String),
    /// No answer to `method` within `wait`: the server may still be at it.
    Timeout { method: String, wait: Duration },
    /// Never sent: its line of `bytes` is over the `most` the server reads.
    TooLong { bytes: usize, most: usize },
}

impl std::fmt::Display for McpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            McpError::Server { message, .. } => f.write_str(message),
            McpError::Transport(why) => f.write_str(why),
            McpError::Timeout { method, wait } => write!(
                f,
                "the computer-use driver did not answer {method} within {} seconds",
                wait.as_secs().max(1)
            ),
            McpError::TooLong { bytes, most } => write!(
                f,
                "the call is {bytes} bytes, and one call may be {most} at most"
            ),
        }
    }
}

pub struct McpClient {
    /// The lines to write, each wiped once written, or dropped unwritten:
    /// one may hold a secret ([`McpClient::request_secret`]).
    out: mpsc::UnboundedSender<Zeroizing<String>>,
    pending: Arc<Mutex<HashMap<u64, Reply>>>,
    next: AtomicU64,
    closed: Arc<AtomicBool>,
    /// The longest line the server reads, its newline counted: it hangs up
    /// on a longer one.
    line_most: usize,
}

fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A request no longer waited for: taken out of the waiting ones, and the
/// driver told (`notifications/cancelled`), unless it was answered.
struct Forget<'a> {
    client: &'a McpClient,
    id: u64,
    /// Empty once answered.
    reason: &'static str,
}

impl Drop for Forget<'_> {
    fn drop(&mut self) {
        if self.reason.is_empty() {
            return;
        }
        if locked(&self.client.pending).remove(&self.id).is_some() || self.reason != "cancelled" {
            self.client.notify(
                "notifications/cancelled",
                json!({ "requestId": self.id, "reason": self.reason }),
            );
        }
    }
}

impl McpClient {
    /// A client over `read` (the server's output) and `write` (its input).
    /// Its reader and writer run as tasks of their own until either side
    /// ends.
    pub fn over<R, W>(read: R, write: W) -> Arc<Self>
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        Self::over_lines(read, write, usize::MAX)
    }

    /// [`Self::over`], to a server that hangs up on a line longer than
    /// `line_most` bytes, its newline counted: a request that would be one is
    /// refused here ([`McpError::TooLong`]), and never sent.
    pub fn over_lines<R, W>(read: R, write: W, line_most: usize) -> Arc<Self>
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let (out, mut outgoing) = mpsc::unbounded_channel::<Zeroizing<String>>();
        let pending: Arc<Mutex<HashMap<u64, Reply>>> = Arc::default();
        let closed = Arc::new(AtomicBool::new(false));
        let client = Arc::new(Self {
            out,
            pending: pending.clone(),
            next: AtomicU64::new(1),
            closed: closed.clone(),
            line_most,
        });

        let close = {
            let (pending, closed) = (pending.clone(), closed.clone());
            move || {
                closed.store(true, Ordering::Release);
                for (_, reply) in locked(&pending).drain() {
                    let _ = reply.send(Err(McpError::Transport(GONE.into())));
                }
            }
        };
        let close_writer = close.clone();
        let mut write = write;
        tokio::spawn(async move {
            while let Some(line) = outgoing.recv().await {
                if write.write_all(line.as_bytes()).await.is_err()
                    || write.write_all(b"\n").await.is_err()
                    || write.flush().await.is_err()
                {
                    break;
                }
            }
            close_writer();
        });
        tokio::spawn(async move {
            // What it says may repeat a secret it was given: each line is
            // wiped, and what of it nobody is handed ([`Said`]).
            let mut lines = Lines::new(read);
            while let Some(line) = lines.next().await {
                let Ok(message) = serde_json::from_slice::<Value>(line) else {
                    tracing::debug!("the computer-use driver wrote a line that is not JSON");
                    continue;
                };
                let messages = match message {
                    Value::Array(many) => many,
                    one => vec![one],
                };
                for mut said in messages.into_iter().map(Said) {
                    let message = &mut said.0;
                    // Only answers are read: the server's own notices and
                    // requests (none expected) are passed over.
                    if message.get("method").is_some() {
                        continue;
                    }
                    let Some(id) = message.get("id").and_then(Value::as_u64) else {
                        continue;
                    };
                    let Some(reply) = locked(&pending).remove(&id) else {
                        continue;
                    };
                    let answer = match message.get_mut("error") {
                        Some(error) => Err(McpError::Server {
                            code: error.get("code").and_then(Value::as_i64).unwrap_or(-32000),
                            message: Zeroizing::new(
                                match error.get_mut("message").map(Value::take) {
                                    Some(Value::String(said)) => said,
                                    _ => "the driver refused the call".to_owned(),
                                },
                            ),
                        }),
                        None => Ok(Said(
                            message
                                .get_mut("result")
                                .map(Value::take)
                                .unwrap_or(Value::Null),
                        )),
                    };
                    let _ = reply.send(answer);
                }
            }
            close();
        });
        client
    }

    /// The server's side has ended: nothing more is answered.
    pub fn closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    /// A notice to the server: no answer.
    pub fn notify(&self, method: &str, params: Value) {
        let _ = self.out.send(Zeroizing::new(
            json!({ "jsonrpc": "2.0", "method": method, "params": params }).to_string(),
        ));
    }

    /// One request, answered within `wait`.
    pub async fn request(
        &self,
        method: &str,
        params: Value,
        wait: Duration,
    ) -> Result<Value, McpError> {
        self.request_until(method, params, wait, std::future::pending::<()>())
            .await
    }

    /// One request, answered within `wait` unless `cancel` ends first: then
    /// the server is told the request is cancelled and the caller reads
    /// that it was.
    pub async fn request_until(
        &self,
        method: &str,
        params: Value,
        wait: Duration,
        cancel: impl Future<Output = ()>,
    ) -> Result<Value, McpError> {
        let line = |id: u64| {
            Zeroizing::new(
                json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
                    .to_string(),
            )
        };
        self.request_line(method, line, wait, cancel).await
    }

    /// [`McpClient::request_until`], its params given as JSON text that
    /// holds a secret: written into one line, wiped once it is written, and
    /// never into a [`Value`], a log or an error of this client's. What the
    /// server says back is its own and may repeat it: an answer is its
    /// caller's to wipe.
    pub async fn request_secret(
        &self,
        method: &str,
        params: &str,
        wait: Duration,
        cancel: impl Future<Output = ()>,
    ) -> Result<Value, McpError> {
        let line = |id: u64| {
            let method = Value::from(method).to_string();
            // Room for all of it, so it is never copied out of a smaller one.
            let mut line = Zeroizing::new(String::with_capacity(params.len() + method.len() + 80));
            line.push_str("{\"jsonrpc\":\"2.0\",\"id\":");
            line.push_str(&id.to_string());
            line.push_str(",\"method\":");
            line.push_str(&method);
            line.push_str(",\"params\":");
            line.push_str(params);
            line.push('}');
            line
        };
        self.request_line(method, line, wait, cancel).await
    }

    /// One request let run until it is answered, or the server goes away: the
    /// server is never told it is cancelled, not even once nobody waits for
    /// it any more.
    pub async fn request_to_end(&self, method: &str, params: Value) -> Result<Value, McpError> {
        let (_, answered) = self.send(|id| {
            Zeroizing::new(
                json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
                    .to_string(),
            )
        })?;
        answered
            .await
            .unwrap_or_else(|_| Err(McpError::Transport(GONE.into())))
            .map(Said::taken)
    }

    /// Sends one request, written as `line` has it under the id it is given:
    /// that id, and where its answer comes.
    fn send(
        &self,
        line: impl FnOnce(u64) -> Zeroizing<String>,
    ) -> Result<(u64, oneshot::Receiver<Result<Said, McpError>>), McpError> {
        if self.closed() {
            return Err(McpError::Transport(GONE.into()));
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let line = line(id);
        // As the writer sends it: these bytes, then one for the newline.
        let bytes = line.len() + 1;
        if bytes > self.line_most {
            return Err(McpError::TooLong {
                bytes,
                most: self.line_most,
            });
        }
        let (reply, answered) = oneshot::channel();
        locked(&self.pending).insert(id, reply);
        if self.out.send(line).is_err() {
            locked(&self.pending).remove(&id);
            return Err(McpError::Transport(GONE.into()));
        }
        // Answered before it was put in, the server having gone meanwhile.
        if self.closed() && locked(&self.pending).remove(&id).is_some() {
            return Err(McpError::Transport(GONE.into()));
        }
        Ok((id, answered))
    }

    /// One request, written as `line` has it under the id it is given.
    async fn request_line(
        &self,
        method: &str,
        line: impl FnOnce(u64) -> Zeroizing<String>,
        wait: Duration,
        cancel: impl Future<Output = ()>,
    ) -> Result<Value, McpError> {
        let (id, answered) = self.send(line)?;
        // However the wait ends without an answer (its time up, stopped, or
        // the caller gone: the harness cancelled the call), the request is
        // forgotten and the driver told, so it does not go on acting.
        let mut forget = Forget {
            client: self,
            id,
            reason: "cancelled",
        };
        let result = tokio::select! {
            answer = answered => {
                forget.reason = "";
                answer.unwrap_or_else(|_| Err(McpError::Transport(GONE.into()))).map(Said::taken)
            }
            _ = tokio::time::sleep(wait) => {
                forget.reason = "timed out";
                Err(McpError::Timeout { method: method.to_owned(), wait })
            }
            _ = cancel => {
                forget.reason = "stopped";
                Err(McpError::Transport("cancelled".into()))
            }
        };
        drop(forget);
        result
    }

    /// The MCP handshake: `initialize`, then `notifications/initialized`.
    pub async fn initialize(&self, wait: Duration) -> Result<Value, McpError> {
        let result = self
            .request(
                "initialize",
                json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "pill-node", "version": crate::update::version() } }),
                wait,
            )
            .await?;
        self.notify("notifications/initialized", json!({}));
        Ok(result)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    /// A server over a duplex pipe that answers with `answer(method,
    /// params)`; `None` leaves the request unanswered.
    pub(crate) fn fake_server(
        answer: impl Fn(&str, &Value) -> Option<Result<Value, (i64, String)>> + Send + 'static,
    ) -> Arc<McpClient> {
        let (client_side, server_side) = tokio::io::duplex(1 << 20);
        let (client_read, client_write) = tokio::io::split(client_side);
        let (server_read, mut server_write) = tokio::io::split(server_side);
        tokio::spawn(async move {
            let mut lines = BufReader::new(server_read).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let message: Value = serde_json::from_str(&line).unwrap();
                let (Some(id), Some(method)) = (
                    message.get("id").cloned(),
                    message.get("method").and_then(Value::as_str),
                ) else {
                    continue;
                };
                let reply = match answer(method, &message["params"]) {
                    Some(Ok(result)) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                    Some(Err((code, text))) => {
                        json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": text } })
                    }
                    None => continue,
                };
                if server_write
                    .write_all(format!("{reply}\n").as_bytes())
                    .await
                    .is_err()
                {
                    break;
                }
            }
        });
        McpClient::over(client_read, client_write)
    }

    #[tokio::test]
    async fn answers_reach_their_requests_and_errors_are_the_servers() {
        let client = fake_server(|method, params| match method {
            "initialize" => Some(Ok(json!({ "serverInfo": { "name": "cua-driver" } }))),
            "tools/call" if params["name"] == "boom" => Some(Err((-32602, "bad arguments".into()))),
            "tools/call" => Some(Ok(
                json!({ "content": [{ "type": "text", "text": params["name"] }] }),
            )),
            _ => None,
        });
        assert_eq!(
            client.initialize(Duration::from_secs(5)).await.unwrap()["serverInfo"]["name"],
            "cua-driver"
        );
        let (a, b) = tokio::join!(
            client.request("tools/call", json!({ "name": "a" }), Duration::from_secs(5)),
            client.request("tools/call", json!({ "name": "b" }), Duration::from_secs(5)),
        );
        assert_eq!(a.unwrap()["content"][0]["text"], "a");
        assert_eq!(b.unwrap()["content"][0]["text"], "b");
        assert_eq!(
            client
                .request(
                    "tools/call",
                    json!({ "name": "boom" }),
                    Duration::from_secs(5)
                )
                .await,
            Err(McpError::Server {
                code: -32602,
                message: Zeroizing::new("bad arguments".into())
            })
        );
    }

    #[tokio::test]
    async fn a_request_times_out_or_is_cancelled() {
        let client = fake_server(|_, _| None);
        let late = client
            .request("tools/call", json!({}), Duration::from_millis(50))
            .await;
        let late = late.unwrap_err();
        assert_eq!(
            late,
            McpError::Timeout {
                method: "tools/call".into(),
                wait: Duration::from_millis(50)
            }
        );
        assert_eq!(
            late.to_string(),
            "the computer-use driver did not answer tools/call within 1 seconds"
        );
        let cancelled = client
            .request_until("tools/call", json!({}), Duration::from_secs(5), async {})
            .await;
        assert_eq!(cancelled, Err(McpError::Transport("cancelled".into())));
    }

    /// A request whose line is as long as the server reads goes out whole; one
    /// byte more and nothing is sent, in the bytes of the line, not its
    /// characters.
    #[tokio::test]
    async fn a_line_longer_than_the_server_reads_is_never_sent() {
        const MOST: usize = 65_536;
        let (client_side, server_side) = tokio::io::duplex(1 << 20);
        let (read, write) = tokio::io::split(client_side);
        let client = McpClient::over_lines(read, write, MOST);
        let (server_read, mut server_write) = tokio::io::split(server_side);
        let mut server = BufReader::new(server_read);
        // What the line holds beside its text, under an id of one digit.
        let bare =
            json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "text": "" } })
                .to_string()
                .len()
                + 1;
        for (text, sent) in [
            ("a".repeat(MOST - bare), true),
            ("a".repeat(MOST - bare + 1), false),
            ("é".repeat((MOST - bare) / 2 + 1), false),
            ("\n".repeat((MOST - bare) / 2 + 1), false),
            ("short".to_owned(), true),
        ] {
            let asked = client.request(
                "tools/call",
                json!({ "text": text }),
                Duration::from_secs(5),
            );
            if !sent {
                let refused = asked.await.unwrap_err();
                assert!(
                    matches!(refused, McpError::TooLong { bytes, most: MOST } if bytes > MOST && bytes <= MOST + 2),
                    "{refused:?}"
                );
                assert!(locked(&client.pending).is_empty(), "nothing is waited for");
                continue;
            }
            let answer = async {
                let mut line = Vec::new();
                server.read_until(b'\n', &mut line).await.unwrap();
                let got: Value = serde_json::from_slice(&line).unwrap();
                assert_eq!(
                    got["params"]["text"],
                    json!(text),
                    "whole, and with nothing refused before it"
                );
                server_write
                    .write_all(
                        format!(
                            "{}\n",
                            json!({ "jsonrpc": "2.0", "id": got["id"], "result": line.len() })
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
            };
            let (answered, ()) = tokio::join!(asked, answer);
            let bytes = answered.unwrap();
            assert!(text == "short" || bytes == json!(MOST), "{bytes}");
        }
        assert!(!client.closed());
    }

    /// A secret's request reads as any other's, whatever its text holds, and
    /// none of it is in what this client says when it goes unanswered.
    #[tokio::test]
    async fn a_secrets_request_is_written_as_it_is_and_never_said_back() {
        let client = fake_server(|method, params| {
            (params["name"] != "slow").then(|| Ok(json!({ "method": method, "params": params })))
        });
        let text = "a \"quoted\" \\ secret\n\u{1f511}";
        let params = json!({ "name": "type_text", "arguments": { "text": text, "literal": true } });
        let answer = client
            .request_secret(
                "tools/call",
                &params.to_string(),
                Duration::from_secs(5),
                std::future::pending(),
            )
            .await
            .unwrap();
        assert_eq!(answer, json!({ "method": "tools/call", "params": params }));
        let late = client
            .request_secret(
                "tools/call",
                r#"{"name":"slow","text":"hunter2"}"#,
                Duration::from_millis(50),
                std::future::pending(),
            )
            .await
            .unwrap_err();
        assert!(
            matches!(late, McpError::Timeout { .. })
                && !format!("{late:?} {late}").contains("hunter2"),
            "{late}"
        );
        let stopped = client
            .request_secret(
                "tools/call",
                r#"{"name":"slow","text":"hunter2"}"#,
                Duration::from_secs(5),
                async {},
            )
            .await;
        assert_eq!(stopped, Err(McpError::Transport("cancelled".into())));
        assert!(locked(&client.pending).is_empty(), "nothing left waiting");
    }

    /// A line reads the same however it comes: in pieces, many at once,
    /// longer than a read, or the last with no newline.
    #[tokio::test]
    async fn a_line_reads_whole_however_it_comes() {
        let (server, client) = tokio::io::duplex(7);
        let long = "x".repeat(50_000);
        let sent = format!("one\n\ntwo\n{long}\nlast");
        tokio::spawn(async move {
            let mut server = server;
            server.write_all(sent.as_bytes()).await.unwrap();
        });
        let mut lines = Lines::new(client);
        for want in ["one", "", "two", long.as_str(), "last"] {
            assert_eq!(
                lines.next().await.map(<[u8]>::to_vec),
                Some(want.as_bytes().to_vec())
            );
        }
        assert!(lines.next().await.is_none() && lines.line.is_empty());
        let mut whole = Lines::new(&b"a\nb\n"[..]);
        assert_eq!(whole.next().await, Some(&b"a"[..]));
        assert_eq!(whole.next().await, Some(&b"b"[..]));
        assert_eq!(whole.next().await, None);
    }

    #[tokio::test]
    async fn a_dropped_request_is_forgotten_and_the_server_told() {
        let (client_side, server_side) = tokio::io::duplex(1 << 16);
        let (read, write) = tokio::io::split(client_side);
        let client = McpClient::over(read, write);
        let (server_read, _server_write) = tokio::io::split(server_side);
        let mut lines = BufReader::new(server_read).lines();
        let waiting = {
            let client = client.clone();
            tokio::spawn(async move {
                client
                    .request(
                        "tools/call",
                        json!({ "name": "slow" }),
                        Duration::from_secs(30),
                    )
                    .await
            })
        };
        let asked: Value =
            serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        waiting.abort();
        let _ = waiting.await;
        let told: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(told["method"], "notifications/cancelled");
        assert_eq!(told["params"]["requestId"], asked["id"]);
        assert!(locked(&client.pending).is_empty(), "nothing left waiting");
    }

    #[tokio::test]
    async fn a_server_that_goes_away_fails_every_wait() {
        let (client_side, server_side) = tokio::io::duplex(1024);
        let (read, write) = tokio::io::split(client_side);
        let client = McpClient::over(read, write);
        let waiting = {
            let client = client.clone();
            tokio::spawn(async move {
                client
                    .request("tools/list", json!({}), Duration::from_secs(5))
                    .await
            })
        };
        tokio::task::yield_now().await;
        drop(server_side);
        assert_eq!(
            waiting.await.unwrap(),
            Err(McpError::Transport(GONE.into()))
        );
        assert!(client.closed());
        assert_eq!(
            client
                .request("tools/list", json!({}), Duration::from_secs(5))
                .await,
            Err(McpError::Transport(GONE.into()))
        );
    }
}
