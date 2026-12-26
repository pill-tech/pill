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

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};

/// What a caller reads when the server's side has ended.
pub const GONE: &str = "the computer-use driver went away";

type Reply = oneshot::Sender<Result<Value, McpError>>;

/// A request that failed: the server's JSON-RPC error, or the client's own.
#[derive(Clone, Debug, PartialEq)]
pub enum McpError {
    /// The server answered with an error.
    Server { code: i64, message: String },
    /// No answer: the server went away, or the wait was cancelled.
    Transport(String),
    /// No answer to `method` within `wait`: the server may still be at it.
    Timeout { method: String, wait: Duration },
}

impl std::fmt::Display for McpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            McpError::Server { message, .. } => f.write_str(message),
            McpError::Transport(why) => f.write_str(why),
            McpError::Timeout { method, wait } => write!(f, "the computer-use driver did not answer {method} within {} seconds", wait.as_secs().max(1)),
        }
    }
}

pub struct McpClient {
    out: mpsc::UnboundedSender<String>,
    pending: Arc<Mutex<HashMap<u64, Reply>>>,
    next: AtomicU64,
    closed: Arc<AtomicBool>,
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
            self.client.notify("notifications/cancelled", json!({ "requestId": self.id, "reason": self.reason }));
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
        let (out, mut outgoing) = mpsc::unbounded_channel::<String>();
        let pending: Arc<Mutex<HashMap<u64, Reply>>> = Arc::default();
        let closed = Arc::new(AtomicBool::new(false));
        let client = Arc::new(Self { out, pending: pending.clone(), next: AtomicU64::new(1), closed: closed.clone() });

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
                if write.write_all(line.as_bytes()).await.is_err() || write.write_all(b"\n").await.is_err() || write.flush().await.is_err() {
                    break;
                }
            }
            close_writer();
        });
        tokio::spawn(async move {
            let mut lines = BufReader::new(read).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let Ok(message) = serde_json::from_str::<Value>(&line) else {
                    tracing::debug!("the computer-use driver wrote a line that is not JSON");
                    continue;
                };
                let messages = match message {
                    Value::Array(many) => many,
                    one => vec![one],
                };
                for message in messages {
                    // Only answers are read: the server's own notices and
                    // requests (none expected) are passed over.
                    if message.get("method").is_some() {
                        continue;
                    }
                    let Some(id) = message.get("id").and_then(Value::as_u64) else { continue };
                    let Some(reply) = locked(&pending).remove(&id) else { continue };
                    let answer = match message.get("error") {
                        Some(error) => Err(McpError::Server {
                            code: error.get("code").and_then(Value::as_i64).unwrap_or(-32000),
                            message: error.get("message").and_then(Value::as_str).unwrap_or("the driver refused the call").to_owned(),
                        }),
                        None => Ok(message.get("result").cloned().unwrap_or(Value::Null)),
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
        let _ = self.out.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }).to_string());
    }

    /// One request, answered within `wait`.
    pub async fn request(&self, method: &str, params: Value, wait: Duration) -> Result<Value, McpError> {
        self.request_until(method, params, wait, std::future::pending::<()>()).await
    }

    /// One request, answered within `wait` unless `cancel` ends first: then
    /// the server is told the request is cancelled and the caller reads
    /// that it was.
    pub async fn request_until(&self, method: &str, params: Value, wait: Duration, cancel: impl Future<Output = ()>) -> Result<Value, McpError> {
        if self.closed() {
            return Err(McpError::Transport(GONE.into()));
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (reply, answered) = oneshot::channel();
        locked(&self.pending).insert(id, reply);
        let line = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string();
        if self.out.send(line).is_err() {
            locked(&self.pending).remove(&id);
            return Err(McpError::Transport(GONE.into()));
        }
        // Answered before it was put in, the server having gone meanwhile.
        if self.closed() && locked(&self.pending).remove(&id).is_some() {
            return Err(McpError::Transport(GONE.into()));
        }
        // However the wait ends without an answer (its time up, stopped, or
        // the caller gone: the harness cancelled the call), the request is
        // forgotten and the driver told, so it does not go on acting.
        let mut forget = Forget { client: self, id, reason: "cancelled" };
        let result = tokio::select! {
            answer = answered => {
                forget.reason = "";
                answer.unwrap_or_else(|_| Err(McpError::Transport(GONE.into())))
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
    pub(crate) fn fake_server(answer: impl Fn(&str, &Value) -> Option<Result<Value, (i64, String)>> + Send + 'static) -> Arc<McpClient> {
        let (client_side, server_side) = tokio::io::duplex(1 << 20);
        let (client_read, client_write) = tokio::io::split(client_side);
        let (server_read, mut server_write) = tokio::io::split(server_side);
        tokio::spawn(async move {
            let mut lines = BufReader::new(server_read).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let message: Value = serde_json::from_str(&line).unwrap();
                let (Some(id), Some(method)) = (message.get("id").cloned(), message.get("method").and_then(Value::as_str)) else { continue };
                let reply = match answer(method, &message["params"]) {
                    Some(Ok(result)) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                    Some(Err((code, text))) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": text } }),
                    None => continue,
                };
                if server_write.write_all(format!("{reply}\n").as_bytes()).await.is_err() {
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
            "tools/call" => Some(Ok(json!({ "content": [{ "type": "text", "text": params["name"] }] }))),
            _ => None,
        });
        assert_eq!(client.initialize(Duration::from_secs(5)).await.unwrap()["serverInfo"]["name"], "cua-driver");
        let (a, b) = tokio::join!(
            client.request("tools/call", json!({ "name": "a" }), Duration::from_secs(5)),
            client.request("tools/call", json!({ "name": "b" }), Duration::from_secs(5)),
        );
        assert_eq!(a.unwrap()["content"][0]["text"], "a");
        assert_eq!(b.unwrap()["content"][0]["text"], "b");
        assert_eq!(client.request("tools/call", json!({ "name": "boom" }), Duration::from_secs(5)).await, Err(McpError::Server { code: -32602, message: "bad arguments".into() }));
    }

    #[tokio::test]
    async fn a_request_times_out_or_is_cancelled() {
        let client = fake_server(|_, _| None);
        let late = client.request("tools/call", json!({}), Duration::from_millis(50)).await;
        let late = late.unwrap_err();
        assert_eq!(late, McpError::Timeout { method: "tools/call".into(), wait: Duration::from_millis(50) });
        assert_eq!(late.to_string(), "the computer-use driver did not answer tools/call within 1 seconds");
        let cancelled = client.request_until("tools/call", json!({}), Duration::from_secs(5), async {}).await;
        assert_eq!(cancelled, Err(McpError::Transport("cancelled".into())));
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
            tokio::spawn(async move { client.request("tools/call", json!({ "name": "slow" }), Duration::from_secs(30)).await })
        };
        let asked: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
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
            tokio::spawn(async move { client.request("tools/list", json!({}), Duration::from_secs(5)).await })
        };
        tokio::task::yield_now().await;
        drop(server_side);
        assert_eq!(waiting.await.unwrap(), Err(McpError::Transport(GONE.into())));
        assert!(client.closed());
        assert_eq!(client.request("tools/list", json!({}), Duration::from_secs(5)).await, Err(McpError::Transport(GONE.into())));
    }
}
