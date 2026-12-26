//! Google Docs, Sheets and Slides as deliverables, reached only through
//! Google's own hosted Workspace MCP servers (the Workspace AI Tools
//! Addendum of 2026-11-24, §1: an agent's access goes through a Google
//! MCP), never a REST endpoint (`googleapis.com/drive/v3`, `docs.googleapis.com/v1`, …):
//!
//! - Drive (`drivemcp.googleapis.com/mcp/v1self`): `get_file_metadata` for
//!   a document's title, type, `etag` (its version) and whether the account
//!   may edit it; `download_file_content` with an `exportMimeType` for its
//!   OOXML copy, the version read on both sides of the export.
//! - Docs, Sheets and Slides (`{docs,sheets,slides}mcp.googleapis.com`): a
//!   push (DL-4B) reads the document's revision (`read_doc`,
//!   `get_spreadsheet`, `read_presentation`) between two reads of its
//!   version, then sends Pill's typed edits ([`super::push`]) as one
//!   batch (`update_doc`, `update_spreadsheet`, `update_presentation`)
//!   guarded by `writeControl.requiredRevisionId`, and checks every reply
//!   before anything is said to be sent. The servers offer no whole-file
//!   upload, and none is ever made.
//!
//! Every call is a JSON-RPC `tools/call` over [`Transport`] (the hub's
//! [`crate::remote_mcp::HyperTransport`]: public HTTPS addresses only, DNS
//! pinned) with the connected account's bearer token
//! ([`ProviderCredentials`]); a token is never said in an answer or a log.
//! A `401` is renewed once and the call made again, for a read or a write
//! guarded by the document's revision alone.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use serde_json::{json, Value};

use super::push;
use super::{host_of, path_segments, plain_id, DeliverableProvider, ParsedProviderDoc, ProviderCallCtx, ProviderCredentials, ProviderDocKind, ProviderDocMeta, ProviderError, ProviderPurged, ProviderPushRequest, ProviderPushResult, ProviderSnapshot, ProviderToken};
use crate::deliverables::{BoxFut, BYTES_MOST};
use crate::remote_mcp::{HttpRequest, HttpResponse, Transport};

pub const ID: &str = "google_workspace";

/// Google's hosted Workspace MCP servers, without form elicitation.
pub const DRIVE_MCP: &str = "https://drivemcp.googleapis.com/mcp/v1self";
pub const DOCS_MCP: &str = "https://docsmcp.googleapis.com/mcp/v1self";
pub const SHEETS_MCP: &str = "https://sheetsmcp.googleapis.com/mcp/v1self";
pub const SLIDES_MCP: &str = "https://slidesmcp.googleapis.com/mcp/v1self";

/// Every server a deliverable's sync calls: a sign-in is used only where
/// it was made for each of them.
pub const SERVERS: [&str; 4] = [DRIVE_MCP, DOCS_MCP, SHEETS_MCP, SLIDES_MCP];

/// The MCP protocol version every call names.
pub const PROTOCOL_VERSION: &str = crate::remote_mcp::PROBE_PROTOCOL_VERSION;

/// The most bytes one answer may hold: a document's export, base64, at
/// [`BYTES_MOST`] (and the JSON around it), read to this and no further.
pub const EXPORT_RESPONSE_MOST: usize = 96 * 1024 * 1024;
/// The same, by its older name.
pub const RESPONSE_MOST: usize = EXPORT_RESPONSE_MOST;
/// How long an export may take: a large document is slow to make.
pub const EXPORT_WITHIN: Duration = Duration::from_secs(120);
/// How long any other call may take.
pub const CALL_WITHIN: Duration = Duration::from_secs(30);
/// The most exports under way at once, whoever asked: each holds up to
/// [`EXPORT_RESPONSE_MOST`] in memory.
pub const EXPORT_CONCURRENCY_MOST: usize = 4;

pub const DOCX: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
pub const XLSX: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
pub const PPTX: &str = "application/vnd.openxmlformats-officedocument.presentationml.presentation";

const GOOGLE_DOC: &str = "application/vnd.google-apps.document";
const GOOGLE_SHEET: &str = "application/vnd.google-apps.spreadsheet";
const GOOGLE_SLIDES: &str = "application/vnd.google-apps.presentation";

/// What each kind of document is, as a link names it and as it is kept.
fn kind_parts(kind: ProviderDocKind) -> Option<(&'static str, &'static str, &'static str, &'static str)> {
    // (path word, product, media type, extension)
    match kind {
        ProviderDocKind::Document => Some(("document", "Google Docs", DOCX, "docx")),
        ProviderDocKind::Spreadsheet => Some(("spreadsheets", "Google Sheets", XLSX, "xlsx")),
        ProviderDocKind::Presentation => Some(("presentation", "Google Slides", PPTX, "pptx")),
        _ => None,
    }
}

fn kind_of_google_type(mime: &str) -> Option<ProviderDocKind> {
    match mime {
        GOOGLE_DOC => Some(ProviderDocKind::Document),
        GOOGLE_SHEET => Some(ProviderDocKind::Spreadsheet),
        GOOGLE_SLIDES => Some(ProviderDocKind::Presentation),
        _ => None,
    }
}

/// A Google Docs, Sheets or Slides link read: `https://docs.google.com/`
/// (with `u/<n>/` or not) `{document,spreadsheets,presentation}/d/<id>`,
/// any tail (`/edit`, `/view`, `/preview`, a query, a fragment) left off.
/// A published (`/d/e/…`) or any other host's link is none.
pub fn parse_google_url(url: &str) -> Option<ParsedProviderDoc> {
    let url = super::safe_link(url)?;
    if host_of(url)? != "docs.google.com" {
        return None;
    }
    let mut segments = path_segments(url).into_iter().peekable();
    if segments.peek() == Some(&"u") {
        segments.next();
        segments.next().filter(|n| n.len() <= 3 && n.bytes().all(|b| b.is_ascii_digit()))?;
    }
    let kind = match segments.next()? {
        "document" => ProviderDocKind::Document,
        "spreadsheets" => ProviderDocKind::Spreadsheet,
        "presentation" => ProviderDocKind::Presentation,
        _ => return None,
    };
    if segments.next()? != "d" {
        return None;
    }
    let id = segments.next().filter(|id| plain_id(id, 20, 128))?;
    let (word, product, media_type, extension) = kind_parts(kind)?;
    let canonical = format!("https://docs.google.com/{word}/d/{id}/edit");
    Some(ParsedProviderDoc {
        provider: ID,
        provider_name: product,
        external_id: id.to_owned(),
        doc_kind: kind,
        embed_url: Some(format!("{canonical}?rm=minimal")),
        preview_url: Some(format!("https://docs.google.com/{word}/d/{id}/preview")),
        canonical_url: canonical,
        media_type,
        extension: Some(extension),
        syncs: true,
    })
}

/// Whether a refused call is made again once its sign-in is renewed: a
/// read, or a write Google applies only at the revision it names.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Again {
    Yes,
    No,
}

/// Google Workspace, through its hosted MCP servers over `T`.
pub struct GoogleWorkspaceProvider<T> {
    transport: T,
    credentials: Arc<dyn ProviderCredentials>,
    calls: AtomicU64,
    /// The exports under way ([`EXPORT_CONCURRENCY_MOST`]).
    exports: tokio::sync::Semaphore,
}

impl<T: Transport + Send + Sync + 'static> GoogleWorkspaceProvider<T> {
    pub fn new(transport: T, credentials: Arc<dyn ProviderCredentials>) -> GoogleWorkspaceProvider<T> {
        GoogleWorkspaceProvider { transport, credentials, calls: AtomicU64::new(0), exports: tokio::sync::Semaphore::new(EXPORT_CONCURRENCY_MOST) }
    }

    async fn token(&self, ctx: &ProviderCallCtx) -> Result<ProviderToken, ProviderError> {
        self.credentials.token(ID, ctx).await
    }

    /// One `tools/call` sent, waited for at most `within`: its id and the
    /// answer.
    async fn send(&self, server: &str, token: &str, tool: &str, arguments: &Value, within: Duration) -> Result<(u64, HttpResponse), ProviderError> {
        let id = self.calls.fetch_add(1, Ordering::Relaxed) + 1;
        let body = json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": tool, "arguments": arguments } });
        let request = HttpRequest {
            method: "POST",
            url: server.to_owned(),
            headers: vec![
                ("content-type".into(), "application/json".into()),
                ("accept".into(), "application/json, text/event-stream".into()),
                ("mcp-protocol-version".into(), PROTOCOL_VERSION.into()),
                ("authorization".into(), format!("Bearer {token}")),
            ],
            body: body.to_string().into_bytes(),
        };
        let response = match tokio::time::timeout(within, self.transport.send(request)).await {
            Ok(sent) => sent.map_err(|why| ProviderError::Unavailable(format!("Google could not be reached: {why}")))?,
            Err(_) => return Err(ProviderError::Unavailable(format!("Google did not answer within {} s", within.as_secs()))),
        };
        Ok((id, response))
    }

    /// One `tools/call` on one server as `ctx`'s account: its result's
    /// payload (its structured content, else its text read as JSON, else
    /// its text). Refused with `401`, the sign-in is renewed once and the
    /// call made again where `again` allows; `token` is then the renewed one.
    #[allow(clippy::too_many_arguments)]
    async fn call_as(&self, ctx: &ProviderCallCtx, token: &mut ProviderToken, server: &str, tool: &str, arguments: Value, again: Again, within: Duration) -> Result<Value, ProviderError> {
        let (mut id, mut response) = self.send(server, &token.access_token, tool, &arguments, within).await?;
        if response.status == 401 && again == Again::Yes {
            *token = self.credentials.refresh(ID, ctx, &token.access_token).await?;
            (id, response) = self.send(server, &token.access_token, tool, &arguments, within).await?;
        }
        let message = rpc_message(&response, id)?;
        if let Some(error) = message.get("error") {
            return Err(rpc_error(error));
        }
        let result = message.get("result").cloned().unwrap_or(Value::Null);
        if result.get("isError").and_then(Value::as_bool) == Some(true) {
            return Err(tool_error(&text_of(&result)));
        }
        Ok(payload(&result))
    }

    async fn metadata_as(&self, ctx: &ProviderCallCtx, token: &mut ProviderToken, external_id: &str) -> Result<(ProviderDocMeta, Option<ProviderDocKind>), ProviderError> {
        let found = self.call_as(ctx, token, DRIVE_MCP, "get_file_metadata", json!({ "fileId": external_id, "excludeContentSnippets": true }), Again::Yes, CALL_WITHIN).await?;
        let kind = found.get("mimeType").and_then(Value::as_str).and_then(kind_of_google_type);
        let version = found.get("etag").and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty()).ok_or_else(|| ProviderError::Unavailable("Google said no version (etag) for the document".into()))?;
        let can_edit = found.get("capabilities").and_then(|c| c.get("canEdit")).and_then(Value::as_bool).unwrap_or(false) && found.get("readOnly").and_then(Value::as_bool) != Some(true);
        let media_type = kind.and_then(kind_parts).map_or_else(|| found.get("mimeType").and_then(Value::as_str).unwrap_or_default().to_owned(), |(_, _, media_type, _)| media_type.to_owned());
        let meta = ProviderDocMeta {
            name: found.get("title").and_then(Value::as_str).unwrap_or_default().trim().to_owned(),
            media_type,
            external_version: pill_proto::deliverable_external_version(version).map_err(ProviderError::Unavailable)?,
            web_url: found.get("viewUrl").and_then(Value::as_str).and_then(|u| parse_google_url(u).map(|p| p.canonical_url)),
            can_edit,
        };
        Ok((meta, kind))
    }

    /// A document's OOXML copy: at most [`EXPORT_CONCURRENCY_MOST`] at once,
    /// each waited for at most [`EXPORT_WITHIN`].
    async fn export(&self, ctx: &ProviderCallCtx, token: &mut ProviderToken, external_id: &str, kind: ProviderDocKind) -> Result<Vec<u8>, ProviderError> {
        let (_, _, media_type, _) = kind_parts(kind).ok_or_else(|| ProviderError::Unsupported("only Docs, Sheets and Slides are pulled".into()))?;
        let _exporting = self.exports.acquire().await.map_err(|_| ProviderError::Unavailable("the hub is stopping".into()))?;
        let got = self.call_as(ctx, token, DRIVE_MCP, "download_file_content", json!({ "fileId": external_id, "exportMimeType": media_type }), Again::Yes, EXPORT_WITHIN).await?;
        let bytes = base64_of(&got).ok_or_else(|| ProviderError::Unavailable("Google's export held no file".into()))?;
        drop(got);
        if bytes.len() as u64 > BYTES_MOST {
            return Err(ProviderError::Unsupported(format!("the document is over {} MiB as a file", BYTES_MOST >> 20)));
        }
        if !bytes.starts_with(b"PK\x03\x04") {
            return Err(ProviderError::Unavailable("Google's export is not an Office file".into()));
        }
        Ok(bytes)
    }

    /// The document is still at `expected` (and still the kind pushed, and
    /// still the account's to edit): else a conflict naming the version
    /// Google holds now.
    async fn still_at(&self, ctx: &ProviderCallCtx, token: &mut ProviderToken, request: &ProviderPushRequest<'_>) -> Result<(), ProviderError> {
        let (meta, kind) = self.metadata_as(ctx, token, request.external_id).await?;
        if kind != Some(request.doc_kind) {
            return Err(ProviderError::Invalid("the link names another kind of document than Google holds: link it again".into()));
        }
        if meta.external_version != request.expected_external_version {
            return Err(ProviderError::Conflict { current_version: Some(meta.external_version) });
        }
        if !meta.can_edit {
            return Err(ProviderError::ReadOnlyScope("this Google account may only view the document: nothing was pushed".into()));
        }
        Ok(())
    }

    async fn push_edits(&self, ctx: &ProviderCallCtx, request: ProviderPushRequest<'_>) -> Result<ProviderPushResult, ProviderError> {
        let mut token = self.token(ctx).await?;
        let product = kind_parts(request.doc_kind).map_or("Google", |(_, product, _, _)| product);
        if token.read_only {
            return Err(ProviderError::ReadOnlyScope("Google Workspace is connected Read-only: Pill pulls, never pushes".into()));
        }
        if !token.may_write(request.doc_kind) {
            return Err(ProviderError::ReadOnlyScope(format!("this Google sign-in may not edit {product}: connect it at Standard to push")));
        }
        let id = request.external_id;
        let sent = request.edits.len();
        // The revision read between two reads of the version: it is the
        // version pulled, and every write below is applied at it alone.
        self.still_at(ctx, &mut token, &request).await?;
        let (server, read, read_args, write, id_key) = match request.doc_kind {
            ProviderDocKind::Document => (DOCS_MCP, "read_doc", json!({ "documentId": id }), "update_doc", "documentId"),
            ProviderDocKind::Spreadsheet => (SHEETS_MCP, "get_spreadsheet", json!({ "spreadsheetId": id, "includeGridData": false, "fields": ["sheets.properties.sheetId", "sheets.properties.title", "sheets.properties.index"] }), "update_spreadsheet", "spreadsheetId"),
            ProviderDocKind::Presentation => (SLIDES_MCP, "read_presentation", json!({ "presentationId": id, "fields": ["revisionId"] }), "update_presentation", "presentationId"),
            _ => return Err(ProviderError::Unsupported("only Docs, Sheets and Slides are pushed".into())),
        };
        let found = self.call_as(ctx, &mut token, server, read, read_args, Again::Yes, CALL_WITHIN).await?;
        self.still_at(ctx, &mut token, &request).await?;
        let revision = revision_of(&found);
        let requests = match request.doc_kind {
            ProviderDocKind::Spreadsheet => push::sheet_requests(request.edits, &sheet_ids(&found)?)?,
            // A Doc's replacement is held to its one tab, named: a read that
            // names no tab, more than one, or one with no id, says nothing
            // of where `replaceAllText` would reach, and nothing is sent.
            ProviderDocKind::Document => match tabs_of(&found).as_deref() {
                Some([tab]) if !tab.is_empty() => push::replace_requests(request.edits, Some(tab.as_str()))?,
                Some([_, _, ..]) => return Err(ProviderError::Unsupported("this Google Doc has tabs, and a replacement would reach every one: nothing was pushed. Make the change in Google, then Pull latest".into())),
                _ => return Err(ProviderError::Unsupported("Google did not say which tab this Doc's text is in, so a replacement could reach another: nothing was pushed. Make the change in Google, then Pull latest".into())),
            },
            _ => push::replace_requests(request.edits, None)?,
        };
        // A Doc's or a deck's write is applied at the revision read, or not
        // at all; a Sheet's where Google names one.
        if revision.is_none() && request.doc_kind != ProviderDocKind::Spreadsheet {
            return Err(ProviderError::Unavailable(format!("{product} said no revision for the document: nothing was pushed")));
        }
        let mut args = json!({ "requests": requests });
        args[id_key] = json!(id);
        if let Some(revision) = &revision {
            args["writeControl"] = json!({ "requiredRevisionId": revision });
        }
        let again = if revision.is_some() { Again::Yes } else { Again::No };
        let answer = self.call_as(ctx, &mut token, server, write, args, again, CALL_WITHIN).await.map_err(|err| match err {
            // A write refused as asked wrongly at a revision: the revision moved.
            ProviderError::Invalid(why) if revision.is_some() && why.to_ascii_lowercase().contains("revision") => ProviderError::Conflict { current_version: None },
            // No answer, or a broken one: Google may have applied it.
            ProviderError::Unavailable(why) => ProviderError::Unverified(format!("{product} may have taken the edits but did not say so ({why}): Pull latest to see what it holds before editing again")),
            other => other,
        })?;
        let unverified = |why: String| ProviderError::Unverified(format!("{product} took the edits but {why}: Pull latest to see what it holds before editing again"));
        let (external_version, pinned) = match request.doc_kind {
            ProviderDocKind::Spreadsheet => {
                push::verify_sheet_reply(&answer, sent)?;
                // Sheets names no revision: the version read now may hold
                // another's edit too, so the next pull reads it again.
                let (after, _) = self.metadata_as(ctx, &mut token, id).await.map_err(|err| unverified(format!("its new version could not be read ({})", err.message())))?;
                (after.external_version, false)
            }
            _ => {
                push::verify_replies(&answer, sent)?;
                match written_revision(&answer) {
                    // The sync point is Pill's own write: the revision the
                    // write made, read again between two equal versions.
                    Some(written) => {
                        let (before, _) = self.metadata_as(ctx, &mut token, id).await.map_err(|err| unverified(format!("its new version could not be read ({})", err.message())))?;
                        let read_again = match request.doc_kind {
                            ProviderDocKind::Document => json!({ "documentId": id }),
                            _ => json!({ "presentationId": id, "fields": ["revisionId"] }),
                        };
                        let now = self.call_as(ctx, &mut token, server, read, read_again, Again::Yes, CALL_WITHIN).await.map_err(|err| unverified(format!("its revision could not be read again ({})", err.message())))?;
                        let (after, _) = self.metadata_as(ctx, &mut token, id).await.map_err(|err| unverified(format!("its new version could not be read ({})", err.message())))?;
                        if before.external_version != after.external_version || revision_of(&now).as_deref() != Some(written.as_str()) {
                            return Err(unverified("it was changed again at once, so its new version isn't only Pill's edits".into()));
                        }
                        let pinned = pinnable(&after.external_version, request.expected_external_version);
                        (after.external_version, pinned)
                    }
                    // No revision said (Slides' `update_presentation` answers
                    // its replies alone): kept as a Sheet's is, unpinned, and
                    // read again by the next pull.
                    None => {
                        let (after, _) = self.metadata_as(ctx, &mut token, id).await.map_err(|err| unverified(format!("its new version could not be read ({})", err.message())))?;
                        (after.external_version, false)
                    }
                }
            }
        };
        let edits = if sent == 1 { "1 edit".to_owned() } else { format!("{sent} edits") };
        Ok(ProviderPushResult { external_version, applied: sent, summary: format!("{edits} to {product}"), account: token.account.clone(), pinned })
    }
}

/// A document's revision as Google's read of it says it (`revisionId`, at
/// the top or under `content`); none where it says none (a Sheet).
fn revision_of(found: &Value) -> Option<String> {
    [found.get("revisionId"), found.get("content").and_then(|c| c.get("revisionId")), found.get("document").and_then(|c| c.get("revisionId"))]
        .into_iter()
        .flatten()
        .find_map(|v| v.as_str().map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned))
}

/// The revision a write says it made (`writeControl.requiredRevisionId`,
/// at the top or under `content`); none where it says none.
fn written_revision(answer: &Value) -> Option<String> {
    answer
        .get("writeControl")
        .or_else(|| answer.get("content").and_then(|c| c.get("writeControl")))
        .and_then(|w| w.get("requiredRevisionId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Whether the version read after a write may be pinned as its sync point:
/// never one still equal to the version pushed over (Drive's version lagging
/// the write), which the next pull would take as unchanged.
fn pinnable(after: &str, pushed_over: &str) -> bool {
    after != pushed_over
}

/// A Doc's tabs' ids, every child tab's too, as its read says them (an id
/// it does not say is empty); none where it names no tab at all, or an
/// empty list.
fn tabs_of(found: &Value) -> Option<Vec<String>> {
    fn collect(tabs: &[Value], out: &mut Vec<String>, depth: usize) {
        for tab in tabs {
            out.push(tab.get("tabProperties").and_then(|p| p.get("tabId")).or_else(|| tab.get("tabId")).and_then(Value::as_str).unwrap_or_default().trim().to_owned());
            if let Some(children) = tab.get("childTabs").and_then(Value::as_array).filter(|_| depth < 16) {
                collect(children, out, depth + 1);
            }
        }
    }
    let tabs = found.get("tabs").or_else(|| found.get("content").and_then(|c| c.get("tabs"))).and_then(Value::as_array).filter(|tabs| !tabs.is_empty())?;
    let mut out = Vec::new();
    collect(tabs, &mut out, 0);
    Some(out)
}

/// A spreadsheet's sheets' ids by title, as `get_spreadsheet` says them.
/// Google leaves an id of 0 out (proto3 JSON), so one sheet saying none is
/// sheet 0; more than one saying none, or two saying one id or one title,
/// is no answer to write by.
fn sheet_ids(found: &Value) -> Result<HashMap<String, i64>, ProviderError> {
    let unread = |why: &str| ProviderError::Unavailable(format!("Google's list of the Sheet's sheets {why}: nothing was pushed"));
    let sheets = found.get("sheets").or_else(|| found.get("content").and_then(|c| c.get("sheets"))).and_then(Value::as_array).ok_or_else(|| unread("is missing"))?;
    let mut ids: HashMap<String, i64> = HashMap::new();
    let mut seen: std::collections::HashSet<i64> = std::collections::HashSet::new();
    let mut unnamed = 0;
    for sheet in sheets {
        let Some(props) = sheet.get("properties") else { continue };
        let Some(title) = props.get("title").and_then(Value::as_str) else { continue };
        let id = match props.get("sheetId") {
            None => {
                unnamed += 1;
                0
            }
            Some(id) => id.as_i64().ok_or_else(|| unread("names a sheet id that is not a number"))?,
        };
        if unnamed > 1 || !seen.insert(id) || ids.insert(title.to_owned(), id).is_some() {
            return Err(unread("names one sheet twice, or more than one without an id"));
        }
    }
    Ok(ids)
}

impl<T: Transport + Send + Sync + 'static> DeliverableProvider for GoogleWorkspaceProvider<T> {
    fn id(&self) -> &'static str {
        ID
    }

    fn display_name(&self) -> &'static str {
        "Google Workspace"
    }

    fn parse_url(&self, url: &str) -> Option<ParsedProviderDoc> {
        parse_google_url(url)
    }

    fn syncs(&self) -> bool {
        true
    }

    fn connection<'a>(&'a self, ctx: &'a ProviderCallCtx) -> BoxFut<'a, Result<(), ProviderError>> {
        Box::pin(async move {
            let token = self.token(ctx).await?;
            let writes = [ProviderDocKind::Document, ProviderDocKind::Spreadsheet, ProviderDocKind::Presentation].into_iter().any(|kind| token.may_write(kind));
            if token.read_only || !writes {
                return Err(ProviderError::ReadOnlyScope("Google Workspace is connected Read-only: Pill pulls, never pushes".into()));
            }
            Ok(())
        })
    }

    fn writable<'a>(&'a self, ctx: &'a ProviderCallCtx, kind: ProviderDocKind) -> BoxFut<'a, Result<(), ProviderError>> {
        Box::pin(async move {
            if self.token(ctx).await?.may_write(kind) {
                Ok(())
            } else {
                Err(ProviderError::ReadOnlyScope("this Google sign-in may not edit that kind of document".into()))
            }
        })
    }

    fn fetch_metadata<'a>(&'a self, ctx: &'a ProviderCallCtx, external_id: &'a str) -> BoxFut<'a, Result<ProviderDocMeta, ProviderError>> {
        Box::pin(async move {
            let mut token = self.token(ctx).await?;
            Ok(self.metadata_as(ctx, &mut token, external_id).await?.0)
        })
    }

    fn pull_snapshot<'a>(&'a self, ctx: &'a ProviderCallCtx, external_id: &'a str) -> BoxFut<'a, Result<ProviderSnapshot, ProviderError>> {
        Box::pin(async move {
            let mut token = self.token(ctx).await?;
            // The version read on both sides of the export: a document that
            // changed while it was read is read again, once.
            for _ in 0..2 {
                let (before, kind) = self.metadata_as(ctx, &mut token, external_id).await?;
                let kind = kind.ok_or_else(|| ProviderError::Unsupported("that Drive file is not a Google Doc, Sheet or Slides deck".into()))?;
                let bytes = self.export(ctx, &mut token, external_id, kind).await?;
                let (after, _) = self.metadata_as(ctx, &mut token, external_id).await?;
                if after.external_version == before.external_version {
                    let product = kind_parts(kind).map_or("Google", |(_, product, _, _)| product);
                    return Ok(ProviderSnapshot {
                        media_type: before.media_type.clone(),
                        external_version: before.external_version,
                        name: before.name,
                        summary: format!("{} bytes from {product}", bytes.len()),
                        bytes,
                        account: token.account.clone(),
                    });
                }
            }
            Err(ProviderError::Unavailable("the document kept changing while it was read: pull it again".into()))
        })
    }

    fn push_revision<'a>(&'a self, ctx: &'a ProviderCallCtx, request: ProviderPushRequest<'a>) -> BoxFut<'a, Result<ProviderPushResult, ProviderError>> {
        Box::pin(self.push_edits(ctx, request))
    }

    fn purge_account<'a>(&'a self, ctx: &'a ProviderCallCtx) -> BoxFut<'a, Result<ProviderPurged, ProviderError>> {
        Box::pin(async move { Ok(ProviderPurged { credentials: self.credentials.forget(ID, ctx.account.as_deref()).await }) })
    }
}

// ------------------------------------------------------------------ answers

/// The JSON-RPC message answering call `id`: a JSON body, or the event of
/// an event stream that carries it.
fn rpc_message(response: &HttpResponse, id: u64) -> Result<Value, ProviderError> {
    match response.status {
        200..=299 => {}
        401 => return Err(ProviderError::NotConnected("Google Workspace's sign-in ran out: connect it again".into())),
        // Google answers 403 for its rate limits too, said in the body.
        403 if limited(&response.body) => return Err(ProviderError::RateLimited { retry_after_s: response.headers_named("retry-after").find_map(|v| v.trim().parse().ok()) }),
        403 => return Err(ProviderError::ReadOnlyScope("Google refused: this account (or its grant) may not do that".into())),
        404 => return Err(ProviderError::NotFound("Google has no such document for this account".into())),
        // A write at a revision the document is no longer at.
        400 if String::from_utf8_lossy(&response.body[..response.body.len().min(4096)]).to_ascii_lowercase().contains("revision") => return Err(ProviderError::Conflict { current_version: None }),
        429 => {
            let retry = response.headers_named("retry-after").find_map(|v| v.trim().parse().ok());
            return Err(ProviderError::RateLimited { retry_after_s: retry });
        }
        status => return Err(ProviderError::Unavailable(format!("Google answered {status}"))),
    }
    let body = std::str::from_utf8(&response.body).map_err(|_| ProviderError::Unavailable("Google's answer is not text".into()))?;
    let event_stream = response.headers_named("content-type").any(|t| t.to_ascii_lowercase().starts_with("text/event-stream"));
    let candidates: Vec<Value> = if event_stream {
        let mut events = Vec::new();
        let mut data = String::new();
        for line in body.lines().chain(std::iter::once("")) {
            if let Some(rest) = line.strip_prefix("data:") {
                data.push_str(rest.strip_prefix(' ').unwrap_or(rest));
                data.push('\n');
            } else if line.is_empty() && !data.is_empty() {
                if let Ok(value) = serde_json::from_str(data.trim_end()) {
                    events.push(value);
                }
                data.clear();
            }
        }
        events
    } else {
        vec![serde_json::from_str(body).map_err(|_| ProviderError::Unavailable("Google's answer is not JSON".into()))?]
    };
    candidates
        .into_iter()
        .flat_map(|v| match v {
            Value::Array(batch) => batch,
            one => vec![one],
        })
        .find(|m| m.get("id").and_then(Value::as_u64) == Some(id) && (m.get("result").is_some() || m.get("error").is_some()))
        .ok_or_else(|| ProviderError::Unavailable("Google's answer did not answer the call".into()))
}

/// Whether a 403's body says a rate limit or quota, not a permission.
fn limited(body: &[u8]) -> bool {
    let text = String::from_utf8_lossy(&body[..body.len().min(4096)]).to_ascii_lowercase();
    ["ratelimitexceeded", "userratelimitexceeded", "resource_exhausted", "quota"].iter().any(|word| text.contains(word))
}

fn rpc_error(error: &Value) -> ProviderError {
    let said = error.get("message").and_then(Value::as_str).unwrap_or("Google refused the call");
    match error.get("code").and_then(Value::as_i64) {
        Some(-32602) => ProviderError::Invalid(format!("Google: {said}")),
        _ => tool_error(said),
    }
}

/// A tool's refusal by its words: Google's status names, as Google's APIs
/// say them.
fn tool_error(said: &str) -> ProviderError {
    let upper = said.to_ascii_uppercase();
    let words = format!("Google: {}", said.chars().take(300).collect::<String>());
    if upper.contains("FAILED_PRECONDITION") || upper.contains("ABORTED") || (upper.contains("REVISION") && (upper.contains("REQUIRED") || upper.contains("MATCH") || upper.contains("LATEST"))) {
        ProviderError::Conflict { current_version: None }
    } else if upper.contains("UNAUTHENTICATED") || upper.contains("INVALID TOKEN") || upper.contains("INVALID_TOKEN") {
        ProviderError::NotConnected("Google Workspace's sign-in ran out: connect it again".into())
    } else if upper.contains("PERMISSION_DENIED") || upper.contains("INSUFFICIENT") {
        ProviderError::ReadOnlyScope(words)
    } else if upper.contains("NOT_FOUND") || upper.contains("NOT FOUND") {
        ProviderError::NotFound(words)
    } else if upper.contains("RESOURCE_EXHAUSTED") || upper.contains("RATE") && upper.contains("LIMIT") {
        ProviderError::RateLimited { retry_after_s: None }
    } else {
        ProviderError::Unavailable(words)
    }
}

/// A result's text content, joined.
fn text_of(result: &Value) -> String {
    result.get("content").and_then(Value::as_array).map(|items| items.iter().filter_map(|i| i.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n")).unwrap_or_default()
}

/// A result's payload: its structured content, else its first text read
/// as JSON, else its text, else an embedded resource.
fn payload(result: &Value) -> Value {
    if let Some(structured) = result.get("structuredContent").filter(|v| !v.is_null()) {
        return structured.clone();
    }
    let items = result.get("content").and_then(Value::as_array).cloned().unwrap_or_default();
    for item in &items {
        if let Some(text) = item.get("text").and_then(Value::as_str) {
            return serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_owned()));
        }
        if let Some(resource) = item.get("resource") {
            return resource.clone();
        }
    }
    Value::Null
}

/// The bytes of a download's answer, base64 in it somewhere: a string
/// itself, or one of its usual fields.
fn base64_of(got: &Value) -> Option<Vec<u8>> {
    let decode = |text: &str| {
        let clean: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        base64::engine::general_purpose::STANDARD.decode(clean.as_bytes()).ok().or_else(|| base64::engine::general_purpose::URL_SAFE.decode(clean.as_bytes()).ok())
    };
    match got {
        Value::String(text) => decode(text),
        Value::Object(fields) => ["content", "base64Content", "blob", "data", "fileContent"].iter().find_map(|key| fields.get(*key).and_then(Value::as_str).and_then(decode)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID44: &str = "1AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_abcd";

    #[test]
    fn google_links_are_read_and_rebuilt_without_their_tails() {
        for (url, kind, word) in [
            (format!("https://docs.google.com/document/d/{ID44}/edit"), ProviderDocKind::Document, "document"),
            (format!("https://docs.google.com/spreadsheets/d/{ID44}/edit#gid=0"), ProviderDocKind::Spreadsheet, "spreadsheets"),
            (format!("https://docs.google.com/presentation/d/{ID44}/preview?slide=id.p"), ProviderDocKind::Presentation, "presentation"),
            (format!("https://docs.google.com/u/0/document/d/{ID44}/view"), ProviderDocKind::Document, "document"),
            (format!("https://DOCS.GOOGLE.COM/document/d/{ID44}"), ProviderDocKind::Document, "document"),
        ] {
            let parsed = parse_google_url(&url).unwrap_or_else(|| panic!("{url}"));
            assert_eq!((parsed.doc_kind, parsed.external_id.as_str()), (kind, ID44), "{url}");
            assert_eq!(parsed.canonical_url, format!("https://docs.google.com/{word}/d/{ID44}/edit"));
            assert_eq!(parsed.embed_url, Some(format!("https://docs.google.com/{word}/d/{ID44}/edit?rm=minimal")));
            assert_eq!(parsed.preview_url, Some(format!("https://docs.google.com/{word}/d/{ID44}/preview")));
        }
    }

    #[test]
    fn anything_else_is_no_google_link() {
        for bad in [
            format!("http://docs.google.com/document/d/{ID44}/edit"),
            format!("https://docs.google.com.evil.example/document/d/{ID44}"),
            format!("https://evil.example/docs.google.com/document/d/{ID44}"),
            format!("https://user@docs.google.com/document/d/{ID44}"),
            format!("https://docs.google.com:8443/document/d/{ID44}"),
            format!("https://docs.google.com/document/d/e/{ID44}/pub"),
            format!("https://docs.google.com/forms/d/{ID44}/edit"),
            format!("https://drive.google.com/file/d/{ID44}/view"),
            "https://docs.google.com/document/d/short/edit".to_owned(),
            format!("https://docs.google.com/document/d/{ID44}%2F..%2F/edit"),
            format!("javascript:alert('https://docs.google.com/document/d/{ID44}')"),
            format!("data:text/html,https://docs.google.com/document/d/{ID44}"),
            format!("https://docs.google.com/document/d/{ID44}\u{0}/edit"),
        ] {
            assert!(parse_google_url(&bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_tool_answer_is_read_from_json_or_an_event_stream() {
        let json_body = HttpResponse { status: 200, headers: vec![("content-type".into(), "application/json".into())], body: br#"{"jsonrpc":"2.0","id":7,"result":{"structuredContent":{"etag":"v1"}}}"#.to_vec() };
        assert_eq!(payload(&rpc_message(&json_body, 7).unwrap()["result"]), json!({ "etag": "v1" }));
        let sse = HttpResponse { status: 200, headers: vec![("Content-Type".into(), "text/event-stream".into())], body: b"event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{\"content\":[{\"type\":\"text\",\"text\":\"{\\\"etag\\\":\\\"v2\\\"}\"}]}}\n\n".to_vec() };
        assert_eq!(payload(&rpc_message(&sse, 3).unwrap()["result"]), json!({ "etag": "v2" }));
        assert!(matches!(rpc_message(&HttpResponse { status: 401, ..Default::default() }, 1), Err(ProviderError::NotConnected(_))));
        let limited = HttpResponse { status: 429, headers: vec![("retry-after".into(), "12".into())], body: Vec::new() };
        assert_eq!(rpc_message(&limited, 1), Err(ProviderError::RateLimited { retry_after_s: Some(12) }));
        assert!(matches!(tool_error("FAILED_PRECONDITION: revision"), ProviderError::Conflict { .. }));
        assert!(matches!(tool_error("PERMISSION_DENIED"), ProviderError::ReadOnlyScope(_)));
    }

    #[test]
    fn a_docs_tabs_and_a_sheets_ids_are_read_fail_closed() {
        assert_eq!(tabs_of(&json!({ "content": { "tabs": [{ "tabProperties": { "tabId": "t.0" } }] } })), Some(vec!["t.0".to_owned()]));
        assert_eq!(tabs_of(&json!({ "content": { "body": {} } })), None, "no tabs said: unknown");
        assert_eq!(tabs_of(&json!({ "tabs": [] })), None);
        assert_eq!(tabs_of(&json!({ "tabs": [{}] })), Some(vec![String::new()]));
        // A child tab is a tab: a Doc with one is more than one.
        let nested = json!({ "content": { "tabs": [{ "tabProperties": { "tabId": "t.0" }, "childTabs": [{ "tabProperties": { "tabId": "t.1" } }] }] } });
        assert_eq!(tabs_of(&nested), Some(vec!["t.0".to_owned(), "t.1".to_owned()]));
        // A write's revision, said or not; a version still the one pushed over is never pinned.
        assert_eq!(written_revision(&json!({ "replies": [], "writeControl": { "requiredRevisionId": " r2 " } })).as_deref(), Some("r2"));
        assert_eq!(written_revision(&json!({ "content": { "writeControl": { "requiredRevisionId": "r3" } } })).as_deref(), Some("r3"));
        assert_eq!(written_revision(&json!({ "replies": [] })), None, "Slides says its replies alone");
        assert_eq!(written_revision(&json!({ "writeControl": { "requiredRevisionId": "" } })), None);
        assert!(pinnable("\"v2\"", "\"v1\"") && !pinnable("\"v1\"", "\"v1\""), "a lagging version is never pinned");
        let one = json!({ "content": { "sheets": [{ "properties": { "title": "Sales" } }, { "properties": { "sheetId": 7, "title": "Costs" } }] } });
        assert_eq!(sheet_ids(&one).unwrap(), HashMap::from([("Sales".to_owned(), 0), ("Costs".to_owned(), 7)]));
        for bad in [
            json!({ "sheets": [{ "properties": { "title": "A" } }, { "properties": { "title": "B" } }] }),
            json!({ "sheets": [{ "properties": { "sheetId": 3, "title": "A" } }, { "properties": { "sheetId": 3, "title": "B" } }] }),
            json!({ "sheets": [{ "properties": { "sheetId": 1, "title": "A" } }, { "properties": { "sheetId": 2, "title": "A" } }] }),
            json!({ "content": {} }),
        ] {
            assert!(matches!(sheet_ids(&bad), Err(ProviderError::Unavailable(_))), "{bad}");
        }
    }

    #[test]
    fn a_download_is_read_from_its_base64() {
        let b64 = base64::engine::general_purpose::STANDARD.encode(b"PK\x03\x04abc");
        assert_eq!(base64_of(&json!(b64)).unwrap(), b"PK\x03\x04abc");
        assert_eq!(base64_of(&json!({ "content": b64 })).unwrap(), b"PK\x03\x04abc");
        assert!(base64_of(&json!({ "nothing": 1 })).is_none());
    }

    #[test]
    fn a_rate_limit_said_with_403_is_a_rate_limit() {
        let limited = HttpResponse { status: 403, headers: vec![], body: br#"{"error":{"errors":[{"reason":"userRateLimitExceeded"}]}}"#.to_vec() };
        assert!(matches!(rpc_message(&limited, 1), Err(ProviderError::RateLimited { .. })));
        let denied = HttpResponse { status: 403, headers: vec![], body: br#"{"error":{"status":"PERMISSION_DENIED"}}"#.to_vec() };
        assert!(matches!(rpc_message(&denied, 1), Err(ProviderError::ReadOnlyScope(_))));
    }
}
