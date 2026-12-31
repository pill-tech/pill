//! Requests the SDK's JSON client (`pill_sandbox_sdk::Api`) does not make:
//! raw bodies (gRPC-Web frames), answers read piece by piece as they
//! arrive, and an answer's headers (a trailers-only refusal). Over the
//! SDK's own TLS ([`pill_sandbox_sdk::http::tls`]: rustls with `ring`,
//! never the system's OpenSSL) and hyper, on a single-threaded runtime.

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::{HeaderMap, Request, Response};
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::client::legacy::Client;
use hyper_util::rt::TokioExecutor;
use pill_sandbox_sdk::http::{ApiError, Provider};
use std::future::Future;
use std::time::Duration;

type Connector = hyper_rustls::HttpsConnector<HttpConnector>;
/// The client requests go out on: cheap to clone into a task.
pub type HttpClient = Client<Connector, Full<Bytes>>;

/// How long a connection may take to open: one an address silently drops is
/// then no connection made ([`OpenError`]), never a request with no answer.
pub const CONNECT: Duration = Duration::from_secs(10);

/// A client and the runtime it runs on.
pub struct Net {
    runtime: tokio::runtime::Runtime,
    client: HttpClient,
}

/// A whole answer: its status, headers and body.
#[derive(Debug)]
pub struct Whole {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Bytes,
}

impl Net {
    /// A client that gives up on opening a connection after `connect`.
    pub fn new(connect: Duration) -> Result<Net, String> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|err| format!("could not start: {err}"))?;
        let mut http = HttpConnector::new();
        // `https://` too: the TLS is the wrapping connector's.
        http.enforce_http(false);
        http.set_connect_timeout(Some(connect));
        let connector = hyper_rustls::HttpsConnectorBuilder::new().with_tls_config(pill_sandbox_sdk::http::tls()?).https_or_http().enable_http1().wrap_connector(http);
        let client = {
            let _inside = runtime.enter();
            Client::builder(TokioExecutor::new()).build(connector)
        };
        Ok(Net { runtime, client })
    }

    pub fn client(&self) -> HttpClient {
        self.client.clone()
    }

    pub fn block_on<F: Future>(&self, f: F) -> F::Output {
        self.runtime.block_on(f)
    }

    /// One request and its whole answer, of at most `most` bytes, within
    /// `within`.
    pub fn send(&self, provider: &'static Provider, req: Request<Full<Bytes>>, within: Duration, most: usize) -> Result<Whole, ApiError> {
        let client = self.client.clone();
        self.runtime.block_on(async move {
            match tokio::time::timeout(within, whole(&client, provider, req, most)).await {
                Ok(got) => got,
                Err(_) => Err(network(provider, format!("no answer within {} s", within.as_secs()))),
            }
        })
    }
}

/// No answer, or none that could be read.
pub fn network(provider: &'static Provider, why: String) -> ApiError {
    ApiError::Network { provider, why }
}

/// A request with no answer, and whether a connection was made for it:
/// with none, it never left.
#[derive(Debug)]
pub struct OpenError {
    pub err: ApiError,
    pub connected: bool,
}

impl From<OpenError> for ApiError {
    fn from(failed: OpenError) -> ApiError {
        failed.err
    }
}

/// A request sent: its answer's head, its body still to read.
pub async fn open(client: &HttpClient, provider: &'static Provider, req: Request<Full<Bytes>>) -> Result<Response<Incoming>, OpenError> {
    client.request(req).await.map_err(|err| OpenError { connected: !err.is_connect(), err: network(provider, describe(&err)) })
}

/// A request sent and its whole answer read, at most `most` bytes.
pub async fn whole(client: &HttpClient, provider: &'static Provider, req: Request<Full<Bytes>>, most: usize) -> Result<Whole, ApiError> {
    let (head, body) = open(client, provider, req).await?.into_parts();
    let body = Limited::new(body, most).collect().await.map_err(|err| network(provider, format!("the answer could not be read: {err}")))?.to_bytes();
    Ok(Whole { status: head.status.as_u16(), headers: head.headers, body })
}

/// The next piece of a body as it arrives; `None` at its end.
pub async fn next_data(body: &mut Incoming, provider: &'static Provider) -> Result<Option<Bytes>, ApiError> {
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|err| network(provider, format!("the answer was cut short: {err}")))?;
        if let Ok(data) = frame.into_data() {
            if !data.is_empty() {
                return Ok(Some(data));
            }
        }
    }
    Ok(None)
}

fn describe(err: &hyper_util::client::legacy::Error) -> String {
    use std::error::Error;
    let mut said = err.to_string();
    let mut source = err.source();
    while let Some(inner) = source {
        said = format!("{said}: {inner}");
        source = inner.source();
    }
    said
}
