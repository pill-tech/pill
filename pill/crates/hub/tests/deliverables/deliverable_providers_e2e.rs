//! Cloud providers' documents as deliverables, end to end (Deliverable
//! Layer DL-4): a Google Doc, Sheet and Slides deck linked by an agent,
//! pulled through Google's hosted Workspace MCP servers (a stand-in here,
//! behind the provider's own `Transport` seam) into a copy the hub keeps,
//! inspected and proposed on, accepted by the member. The sync point is the
//! bytes pulled (`<version>@<sha256>`), never a summary: edits made in Pill
//! are pulled over, and purged, by the member alone. Push refuses and
//! changes nothing (DL-4B). A copy purged is pulled again; a link naming
//! another kind of document is refused; a Read-only grant pulls; assets
//! derived from a copy go 30 days after it was made, read or not. Every
//! call reached a `*mcp.googleapis.com/mcp/v1self` server and nothing
//! else. The member's app reads the same through
//! `deliverables.provider_*`; a thread that only reads links, syncs and
//! purges nothing; a Notion provider plugs in with no schema change.
//!
//! Push (DL-4B): accepted typed edits go back as one batch guarded by the
//! document's revision (a Doc's and a deck's `replaceAllText`, a Sheet's
//! `updateCells`), each reply checked; a document moved on at Google is a
//! conflict, kept across a restart until a pull clears it; a text found
//! more than once is never sent; a reply that replaced more than was meant
//! keeps no sync point. The hub's own credentials use the connected
//! `dev.pill.google-workspace` sign-in, and its disconnect lets every copy
//! go.
//!
//! Run with `cargo test -p pill-hub --test deliverables deliverable_providers_e2e::`.

use crate::common;

use std::collections::HashMap;
use std::io::{Cursor, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use common::{Client, Scratch};
use pill_hub::deliverable_providers::google_workspace::{GoogleWorkspaceProvider, DOCX, PPTX, XLSX};
use pill_hub::deliverable_providers::{DeliverableProvider, MemoryCredentials, ParsedProviderDoc, ProviderDocKind, ProviderToken};
use pill_hub::remote_mcp::{HttpRequest, HttpResponse, Transport};
use pill_proto::{Actor, Deliverable, DeliverableRevision, RevisionContentRef, ThreadId};
use serde_json::{json, Value};
use sha2::Digest;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const T0: i64 = 1_900_000_000_000;
const TOKEN: &str = "ya29.test-token";
const DOC_ID: &str = "1DocDocDocDocDocDocDocDocDocDocDocDocDocDoc";
const SHEET_ID: &str = "1SheetSheetSheetSheetSheetSheetSheetSheetSh";
const DECK_ID: &str = "1DeckDeckDeckDeckDeckDeckDeckDeckDeckDeckDe";
const MIXED_ID: &str = "1MixedMixedMixedMixedMixedMixedMixedMixedMi";

// ------------------------------------------------------------- packages

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const DECL: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const SML: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const P_NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;

fn zip_of(parts: &[(&str, String)]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in parts {
        w.start_file(*name, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn types(overrides: &[(&str, &str)]) -> String {
    let mut s = format!(r#"{DECL}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>"#);
    for (part, kind) in overrides {
        s.push_str(&format!(r#"<Override PartName="{part}" ContentType="{kind}"/>"#));
    }
    s + "</Types>"
}

fn rels(items: &[(&str, &str, &str)]) -> String {
    let mut s = format!(r#"{DECL}<Relationships xmlns="{PKG_REL}">"#);
    for (id, kind, target) in items {
        s.push_str(&format!(r#"<Relationship Id="{id}" Type="{REL}/{kind}" Target="{target}"/>"#));
    }
    s + "</Relationships>"
}

/// A document of three paragraphs; the second is `middle`.
fn document(middle: &str) -> Vec<u8> {
    let body = format!(
        r#"{DECL}<w:document xmlns:w="{W}"><w:body><w:p><w:r><w:t>Quarterly plan</w:t></w:r></w:p><w:p><w:r><w:t xml:space="preserve">{middle}</w:t></w:r></w:p><w:p><w:r><w:t>Risks are low.</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#
    );
    zip_of(&[
        ("[Content_Types].xml", types(&[("/word/document.xml", "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml")])),
        ("_rels/.rels", rels(&[("rId1", "officeDocument", "word/document.xml")])),
        ("word/document.xml", body),
    ])
}

/// A one-sheet workbook: `Sales`, B2 = `b2`.
fn workbook(b2: f64) -> Vec<u8> {
    let sheet = format!(
        r#"{DECL}<worksheet xmlns="{SML}"><dimension ref="A1:B2"/><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Region</t></is></c><c r="B1" t="inlineStr"><is><t>Amount</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>North</t></is></c><c r="B2"><v>{b2}</v></c></row></sheetData></worksheet>"#
    );
    zip_of(&[
        (
            "[Content_Types].xml",
            types(&[("/xl/workbook.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"), ("/xl/worksheets/sheet1.xml", "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml")]),
        ),
        ("_rels/.rels", rels(&[("rId1", "officeDocument", "xl/workbook.xml")])),
        ("xl/workbook.xml", format!(r#"{DECL}<workbook xmlns="{SML}" xmlns:r="{REL}"><sheets><sheet name="Sales" sheetId="1" r:id="rId1"/></sheets></workbook>"#)),
        ("xl/_rels/workbook.xml.rels", rels(&[("rId1", "worksheet", "worksheets/sheet1.xml")])),
        ("xl/worksheets/sheet1.xml", sheet),
    ])
}

fn shape(id: u32, name: &str, text: &str) -> String {
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="{name}"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp>"#
    )
}

/// A deck of one slide: a title and a body box saying `body`.
fn deck(body: &str) -> Vec<u8> {
    let slide = format!(
        r#"{DECL}<p:sld {P_NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>{}{}</p:spTree></p:cSld></p:sld>"#,
        shape(2, "Title 1", "Launch"),
        shape(3, "Body 2", body)
    );
    let layout = format!(r#"{DECL}<p:sldLayout {P_NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/></p:spTree></p:cSld></p:sldLayout>"#);
    zip_of(&[
        (
            "[Content_Types].xml",
            types(&[
                ("/ppt/presentation.xml", "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"),
                ("/ppt/slides/slide1.xml", "application/vnd.openxmlformats-officedocument.presentationml.slide+xml"),
                ("/ppt/slideLayouts/slideLayout1.xml", "application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml"),
            ]),
        ),
        ("_rels/.rels", rels(&[("rId1", "officeDocument", "ppt/presentation.xml")])),
        ("ppt/presentation.xml", format!(r#"{DECL}<p:presentation {P_NS}><p:sldIdLst><p:sldId id="256" r:id="rId2"/></p:sldIdLst><p:sldSz cx="9144000" cy="6858000"/></p:presentation>"#)),
        ("ppt/_rels/presentation.xml.rels", rels(&[("rId2", "slide", "slides/slide1.xml")])),
        ("ppt/slides/slide1.xml", slide),
        ("ppt/slides/_rels/slide1.xml.rels", rels(&[("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml")])),
        ("ppt/slideLayouts/slideLayout1.xml", layout),
    ])
}

fn sha(bytes: &[u8]) -> String {
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

// ------------------------------------------------------- a stand-in Google

const GOOGLE_DOC: &str = "application/vnd.google-apps.document";
const GOOGLE_SHEET: &str = "application/vnd.google-apps.spreadsheet";
const GOOGLE_SLIDES: &str = "application/vnd.google-apps.presentation";

struct Doc {
    title: String,
    google_type: &'static str,
    export_type: &'static str,
    bytes: Vec<u8>,
    version: u64,
    can_edit: bool,
    /// Tabs a Doc says it has.
    tabs: usize,
    /// Text Google holds that its export does not show (a smart chip's
    /// words): matched by a replacement all the same.
    hidden: Vec<String>,
}

impl Doc {
    fn revision(&self) -> String {
        format!("rev-{}", self.version)
    }
}

/// What a call reached: its address, tool and arguments, and whether it
/// carried the account's token.
#[derive(Clone, Debug)]
struct Seen {
    url: String,
    tool: String,
    args: Value,
    bearer: bool,
    /// The token it carried.
    token: String,
}

#[derive(Default)]
struct GoogleState {
    docs: HashMap<String, Doc>,
    seen: Vec<Seen>,
    /// Accounts' tokens Google takes besides [`TOKEN`].
    tokens: Vec<String>,
}

/// Google's hosted Workspace MCP servers, as a table: each tool answers as
/// Google's does (the metadata as structured content, a download as base64
/// text in an event stream, a write moving the document's version on).
#[derive(Clone, Default)]
struct Google(Arc<Mutex<GoogleState>>);

impl Google {
    fn put(&self, id: &str, title: &str, google_type: &'static str, export_type: &'static str, bytes: Vec<u8>) {
        self.0.lock().unwrap().docs.insert(id.into(), Doc { title: title.into(), google_type, export_type, bytes, version: 1, can_edit: true, tabs: 1, hidden: Vec::new() });
    }

    /// Someone edits it in Google: its version moves on.
    fn edit_there(&self, id: &str, bytes: Vec<u8>) {
        let mut state = self.0.lock().unwrap();
        let doc = state.docs.get_mut(id).unwrap();
        doc.bytes = bytes;
        doc.version += 1;
    }

    fn seen(&self) -> Vec<Seen> {
        self.0.lock().unwrap().seen.clone()
    }

    /// Google takes `token` too (another account's).
    fn takes(&self, token: &str) {
        self.0.lock().unwrap().tokens.push(token.to_owned());
    }

    /// The token the last call carried.
    fn last_token(&self) -> String {
        self.0.lock().unwrap().seen.last().map(|s| s.token.clone()).unwrap_or_default()
    }

    fn writes(&self) -> Vec<Seen> {
        self.seen().into_iter().filter(|s| s.tool.starts_with("update_")).collect()
    }

    fn bytes(&self, id: &str) -> Vec<u8> {
        self.0.lock().unwrap().docs[id].bytes.clone()
    }

    fn with(&self, id: &str, change: impl FnOnce(&mut Doc)) {
        change(self.0.lock().unwrap().docs.get_mut(id).unwrap());
    }
}

/// Every XML part of a package with `find` replaced by `with`: the new
/// bytes and how many were replaced.
fn replace_in_package(bytes: &[u8], find: &str, with: &str) -> (Vec<u8>, usize) {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes.to_vec())).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut count = 0;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).unwrap();
        let name = entry.name().expect("an entry's name").into_owned();
        let mut data = String::new();
        std::io::Read::read_to_string(&mut entry, &mut data).unwrap();
        if name.ends_with(".xml") && !name.contains("_rels") {
            count += data.matches(find).count();
            data = data.replace(find, with);
        }
        out.start_file(name, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
        out.write_all(data.as_bytes()).unwrap();
    }
    (out.finish().unwrap().into_inner(), count)
}

/// A1 for a zero-based row and column.
fn a1(row: u64, col: u64) -> String {
    let mut letters = String::new();
    let mut n = col + 1;
    while n > 0 {
        letters.insert(0, (b'A' + ((n - 1) % 26) as u8) as char);
        n = (n - 1) / 26;
    }
    format!("{letters}{}", row + 1)
}

/// A Sheet's `updateCells` requests applied to its workbook, as Google
/// applies them (sheet 0 is `Sales`).
fn update_cells(bytes: &[u8], requests: &[Value]) -> Vec<u8> {
    let patches: Vec<Value> = requests
        .iter()
        .map(|r| {
            let cells = &r["updateCells"];
            assert_eq!(cells["fields"], "userEnteredValue", "{r}");
            assert_eq!(cells["start"]["sheetId"], 0, "{r}");
            let cell = a1(cells["start"]["rowIndex"].as_u64().unwrap(), cells["start"]["columnIndex"].as_u64().unwrap());
            let value = &cells["rows"][0]["values"][0]["userEnteredValue"];
            let sheet = json!({ "name": "Sales" });
            if let Some(formula) = value["formulaValue"].as_str() {
                json!({ "op": "xlsx_set_cell_formula", "sheet": sheet, "cell": cell, "formula": formula.trim_start_matches('=') })
            } else if let Some(n) = value["numberValue"].as_f64() {
                json!({ "op": "xlsx_set_cell_value", "sheet": sheet, "cell": cell, "value": { "type": "number", "value": n } })
            } else if let Some(t) = value["stringValue"].as_str() {
                json!({ "op": "xlsx_set_cell_value", "sheet": sheet, "cell": cell, "value": { "type": "text", "value": t } })
            } else if let Some(b) = value["boolValue"].as_bool() {
                json!({ "op": "xlsx_set_cell_value", "sheet": sheet, "cell": cell, "value": { "type": "bool", "value": b } })
            } else {
                json!({ "op": "xlsx_clear_cell", "sheet": sheet, "cell": cell })
            }
        })
        .collect();
    let patches: Vec<pill_office::OfficePatch> = serde_json::from_value(Value::Array(patches)).unwrap();
    pill_office::apply_patches(bytes, &patches).unwrap().bytes
}

fn answer(id: &Value, result: Value) -> HttpResponse {
    HttpResponse { status: 200, headers: vec![("content-type".into(), "application/json".into())], body: json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string().into_bytes() }
}

fn failed(id: &Value, text: &str) -> HttpResponse {
    answer(id, json!({ "isError": true, "content": [{ "type": "text", "text": text }] }))
}

impl Transport for Google {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let body: Value = serde_json::from_slice(&request.body).map_err(|e| e.to_string())?;
        let (id, tool, args) = (body["id"].clone(), body["params"]["name"].as_str().unwrap_or_default().to_owned(), body["params"]["arguments"].clone());
        let mut state = self.0.lock().unwrap();
        let token = request.header("authorization").and_then(|h| h.strip_prefix("Bearer ")).unwrap_or_default().to_owned();
        let bearer = token == TOKEN || state.tokens.contains(&token);
        state.seen.push(Seen { url: request.url.clone(), tool: tool.clone(), args: args.clone(), bearer, token });
        if !bearer {
            return Ok(HttpResponse { status: 401, ..Default::default() });
        }
        assert_eq!(body["method"], "tools/call", "{body}");
        let server = request.url.trim_start_matches("https://").split('.').next().unwrap_or_default().to_owned();
        let file = ["fileId", "documentId", "spreadsheetId", "presentationId"].iter().find_map(|key| args[*key].as_str()).unwrap_or_default().to_owned();
        let Some(doc) = state.docs.get_mut(&file) else { return Ok(failed(&id, "NOT_FOUND: no such file")) };
        Ok(match (server.as_str(), tool.as_str()) {
            ("drivemcp", "get_file_metadata") => answer(
                &id,
                json!({ "structuredContent": { "id": file, "title": doc.title, "mimeType": doc.google_type, "etag": format!("\"v{}\"", doc.version), "viewUrl": format!("https://docs.google.com/x/d/{file}/edit"), "capabilities": { "canEdit": doc.can_edit } } }),
            ),
            ("drivemcp", "download_file_content") => {
                assert_eq!(args["exportMimeType"], doc.export_type, "exported as its OOXML type");
                let text = base64::engine::general_purpose::STANDARD.encode(&doc.bytes);
                let event = json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [{ "type": "text", "text": text }] } });
                HttpResponse { status: 200, headers: vec![("content-type".into(), "text/event-stream".into())], body: format!("event: message\ndata: {event}\n\n").into_bytes() }
            }
            ("docsmcp", "read_doc") => {
                let tabs: Vec<Value> = (0..doc.tabs).map(|i| json!({ "tabProperties": { "tabId": format!("t.{i}") } })).collect();
                answer(&id, json!({ "structuredContent": { "content": { "documentId": file, "revisionId": doc.revision(), "tabs": tabs } } }))
            }
            ("slidesmcp", "read_presentation") => {
                assert_eq!(args["fields"], json!(["revisionId"]), "only the revision is read");
                answer(&id, json!({ "structuredContent": { "content": { "presentationId": file, "revisionId": doc.revision() } } }))
            }
            // Sheets says no revision; a first sheet's id 0 is left out.
            ("sheetsmcp", "get_spreadsheet") => answer(&id, json!({ "structuredContent": { "content": { "spreadsheetId": file, "sheets": [{ "properties": { "title": "Sales", "index": 0 } }] } } })),
            ("docsmcp", "update_doc") | ("slidesmcp", "update_presentation") => {
                let required = args["writeControl"]["requiredRevisionId"].as_str().expect("a Doc's or a deck's write is guarded by its revision");
                if required != doc.revision() {
                    return Ok(failed(&id, "FAILED_PRECONDITION: the required revision ID does not match the latest revision"));
                }
                let mut replies = Vec::new();
                for request in args["requests"].as_array().unwrap() {
                    let replace = &request["replaceAllText"];
                    assert_eq!(replace["containsText"]["matchCase"], true, "{request}");
                    let (find, with) = (replace["containsText"]["text"].as_str().unwrap(), replace["replaceText"].as_str().unwrap());
                    let (bytes, replaced) = replace_in_package(&doc.bytes, find, with);
                    doc.bytes = bytes;
                    let replaced = replaced + doc.hidden.iter().filter(|h| h.contains(find)).count();
                    // proto3 JSON: a zero is left out.
                    replies.push(if replaced == 0 { json!({ "replaceAllText": {} }) } else { json!({ "replaceAllText": { "occurrencesChanged": replaced } }) });
                }
                doc.version += 1;
                // Docs says the revision its write made; Slides' answer is its
                // replies alone (as the live `update_presentation` declares).
                if tool == "update_doc" {
                    answer(&id, json!({ "structuredContent": { "replies": replies, "writeControl": { "requiredRevisionId": doc.revision() } } }))
                } else {
                    answer(&id, json!({ "structuredContent": { "replies": replies } }))
                }
            }
            ("sheetsmcp", "update_spreadsheet") => {
                if let Some(required) = args["writeControl"]["requiredRevisionId"].as_str() {
                    if required != doc.revision() {
                        return Ok(failed(&id, "FAILED_PRECONDITION: the required revision ID does not match the latest revision"));
                    }
                }
                let requests = args["requests"].as_array().unwrap().clone();
                doc.bytes = update_cells(&doc.bytes, &requests);
                doc.version += 1;
                let replies: Vec<Value> = requests.iter().map(|_| json!({})).collect();
                answer(&id, json!({ "structuredContent": { "content": { "spreadsheetId": file, "replies": replies, "status": "ok" } } }))
            }
            other => panic!("no such Google tool: {other:?}"),
        })
    }
}

// ------------------------------------------------------------------ a hub

struct World {
    _scratch: Scratch,
    hub: pill_hub::Hub,
    clock: Arc<pill_hub::ManualClock>,
    member: Client,
    docs: String,
    agent: ThreadId,
    google: Google,
    credentials: Arc<MemoryCredentials>,
    calls: u64,
}

fn read(client: &mut Client, name: &str, args: Value) -> Result<Value, String> {
    client.try_get("read", json!({ "name": name, "args": args })).map_err(|refused| refused.to_string())
}

fn token(read_only: bool) -> ProviderToken {
    ProviderToken::new(TOKEN, read_only)
}

async fn world(name: &str) -> World {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(pill_hub::ManualClock::at(T0));
    let mut config = pill_hub::Config::at(&data);
    config.tick_ms = 50;
    config.clients = Some("127.0.0.1:0".into());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = pill_hub::Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let docs = member.created("project.create", json!({ "name": "Docs" }));
    let agent = member.created("thread.create", json!({ "project": docs, "title": "Plan Q4" }));
    // Google, through the stand-in, with an account connected.
    let google = Google::default();
    let credentials = MemoryCredentials::new();
    credentials.set(pill_hub::deliverable_providers::google_workspace::ID, None, token(false));
    hub.way.deliverable_providers().registry().register(Arc::new(GoogleWorkspaceProvider::new(google.clone(), credentials.clone())));
    World { _scratch: scratch, hub, clock, member, docs, agent: ThreadId::parse(&agent).unwrap(), google, credentials, calls: 0 }
}

impl World {
    /// A tool called as `thread`: its answer, or its refusal, as JSON.
    async fn call(&mut self, thread: &ThreadId, tool: &str, args: Value) -> Result<Value, Value> {
        self.calls += 1;
        let (content, error) = Box::pin(self.hub.tools.call_as_thread(thread, &format!("dl4-call-{}", self.calls), tool, args)).await;
        match error {
            None => Ok(serde_json::from_str(&content).unwrap_or(Value::String(content))),
            Some(why) => {
                let refusal = why.split("\nThe input schema of").next().unwrap_or_default();
                Err(serde_json::from_str(refusal).unwrap_or(Value::String(why)))
            }
        }
    }

    /// The member's app's read: its answer, or its refusal as JSON.
    fn app(&mut self, name: &str, args: Value) -> Result<Value, Value> {
        self.member.try_get("read", json!({ "name": name, "args": args })).map_err(|refused| {
            // The hub's words are the tool's refusal, as JSON text.
            let said = refused.get("error").and_then(Value::as_str).map(str::to_owned).unwrap_or_else(|| refused.to_string());
            serde_json::from_str(&said).unwrap_or(Value::String(said))
        })
    }

    async fn deliverable(&self, id: &str) -> Deliverable {
        let id = id.to_owned();
        self.hub.record.read(move |store| store.find::<Deliverable>(&id)).await.unwrap().expect("the deliverable")
    }

    async fn revision(&self, id: &str) -> DeliverableRevision {
        let id = id.to_owned();
        self.hub.record.read(move |store| store.find::<DeliverableRevision>(&id)).await.unwrap().expect("the revision")
    }

    /// The deliverable's head streamed to the member's app.
    async fn streamed(&mut self, id: &str) -> Result<(u16, Vec<u8>), String> {
        let ticket = read(&mut self.member, "files.stream_ticket", json!({ "target": { "kind": "deliverable_revision", "deliverable": id } }))?;
        let clients = self.hub.clients.as_ref().unwrap().address();
        let mut stream = tokio::net::TcpStream::connect(clients).await.unwrap();
        stream.write_all(format!("GET {} HTTP/1.1\r\nhost: hub\r\nconnection: close\r\n\r\n", ticket["url_path"].as_str().unwrap()).as_bytes()).await.unwrap();
        let mut all = Vec::new();
        tokio::time::timeout(Duration::from_secs(30), stream.read_to_end(&mut all)).await.unwrap().unwrap();
        let end = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let status = String::from_utf8_lossy(&all[..end]).split(' ').nth(1).unwrap().parse().unwrap();
        Ok((status, all[end + 4..].to_vec()))
    }

    /// The agent links `url`, pulls it, and gets the deliverable and its
    /// first revision.
    async fn linked_and_pulled(&mut self, url: &str) -> (String, String) {
        let agent = self.agent.clone();
        let linked = self.call(&agent, "deliverable_provider_link", json!({ "url": url })).await.unwrap();
        assert_eq!((&linked["created"], &linked["can_pull"], &linked["syncs"]), (&json!(true), &json!(true), &json!(true)), "{linked}");
        let id = linked["deliverable"].as_str().unwrap().to_owned();
        let pulled = self.call(&agent, "deliverable_provider_sync", json!({ "deliverable": id, "direction": "pull" })).await.unwrap();
        assert_eq!(pulled["outcome"], "pulled", "{pulled}");
        (id, pulled["revision_id"].as_str().unwrap().to_owned())
    }

    /// Every call went to one of Google's hosted Workspace MCP servers,
    /// with the account's token, and only read: never a REST address, never
    /// a write.
    fn only_workspace_mcp_reads(&self) {
        let seen = self.google.seen();
        assert!(!seen.is_empty());
        for call in seen {
            assert_eq!(call.url, "https://drivemcp.googleapis.com/mcp/v1self", "{call:?}");
            assert!(["get_file_metadata", "download_file_content"].contains(&call.tool.as_str()), "{call:?}");
            assert!(call.bearer, "{call:?}");
        }
    }

    /// Kept files of a deliverable's revisions.
    async fn kept_files(&self, id: &str) -> Vec<pill_proto::AttachmentId> {
        let id = id.to_owned();
        self.hub
            .record
            .read(move |store| Ok(store.all::<DeliverableRevision>()?.into_iter().filter(|r| r.deliverable.as_str() == id).collect::<Vec<_>>()))
            .await
            .unwrap()
            .into_iter()
            .filter_map(|r| match r.content_ref {
                RevisionContentRef::Attachment { attachment } => Some(attachment),
                _ => None,
            })
            .collect()
    }
}

/// A thread whose role only reads, in `project`.
async fn reader(w: &mut World) -> ThreadId {
    w.member.harness("a-harness");
    let role = w.member.created("role.create", json!({ "scope": { "kind": "project", "project": w.docs }, "name": "Reader", "reads_only": true, "harness": "a-harness" }));
    let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": "Look it over", "project": w.docs, "role": role })).unwrap();
    create.origin = Some(pill_proto::ThreadOrigin::Hub { why: "a role's work".into(), hidden: false, scope: None });
    let applied = w.hub.record.apply(pill_proto::Envelope::new("dl4-reader", Actor::Hub, pill_proto::Command::ThreadCreate(create))).await.unwrap();
    match applied.output {
        pill_proto::Output::Created { row } => ThreadId::parse(row.id.as_str()).unwrap(),
        other => panic!("{other:?}"),
    }
}

fn marker(version: &str, bytes: &[u8]) -> String {
    format!("{version}@{}", sha(bytes))
}

// -------------------------------------------------------------------- tests

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_google_doc_is_linked_pulled_proposed_on_accepted_and_pulled_over_or_purged_by_the_member_alone() {
    let mut w = world("dl4-doc").await;
    let first = document("Revenue grew 12%.");
    w.google.put(DOC_ID, "Q4 plan", GOOGLE_DOC, DOCX, first.clone());
    let agent = w.agent.clone();

    // Linked: no copy yet, and every reader is told to pull one.
    let linked = w.call(&agent, "deliverable_provider_link", json!({ "url": format!("https://docs.google.com/document/d/{DOC_ID}/edit?usp=sharing#heading=h.1") })).await.unwrap();
    let doc = linked["deliverable"].as_str().unwrap().to_owned();
    assert_eq!((&linked["name"], &linked["hint"]), (&json!("Q4 plan.docx"), &json!("Pull a copy from Google Docs to inspect or co-edit in Pill")), "{linked}");
    assert_eq!(linked["embed_url"], format!("https://docs.google.com/document/d/{DOC_ID}/edit?rm=minimal"));
    let row = w.deliverable(&doc).await;
    assert_eq!(row.source, pill_proto::DeliverableSource::Provider { provider: "google_workspace".into(), external_id: DOC_ID.into(), url: Some(format!("https://docs.google.com/document/d/{DOC_ID}/edit")) });
    assert_eq!((row.media_type.as_str(), row.external_version.as_deref(), row.head_revision.is_none()), (DOCX, None, true), "a link sets no version: a pull does");
    let unpulled = w.call(&agent, "deliverable_inspect", json!({ "deliverable": doc })).await.unwrap_err();
    assert_eq!((&unpulled["code"], &unpulled["hint_tool"]), (&json!("snapshot_required"), &json!("deliverable_provider_sync")), "{unpulled}");
    assert!(unpulled["message"].as_str().unwrap().starts_with("Pull a copy from Google"), "{unpulled}");
    assert!(w.streamed(&doc).await.unwrap_err().contains("Pull a copy from Google"));
    let again = w.call(&agent, "deliverable_provider_link", json!({ "url": format!("https://docs.google.com/u/0/document/d/{DOC_ID}/view") })).await.unwrap();
    assert_eq!((&again["deliverable"], &again["created"]), (&json!(doc), &json!(false)));

    // Pulled: a kept file of the hub's, the head; its version names the
    // provider's version and the bytes pulled.
    let pulled = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": doc, "direction": "pull" })).await.unwrap();
    let r1 = pulled["revision_id"].as_str().unwrap().to_owned();
    let one = w.revision(&r1).await;
    assert!(matches!(one.content_ref, RevisionContentRef::Attachment { .. }), "{:?}", one.content_ref);
    assert!(one.summary.starts_with("Pulled from Google Docs"), "{}", one.summary);
    assert_eq!(w.deliverable(&doc).await.external_version, Some(marker("\"v1\"", &first)));
    let same = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": doc, "direction": "pull" })).await.unwrap();
    assert_eq!(same["outcome"], "unchanged", "{same}");
    let (status, body) = w.streamed(&doc).await.unwrap();
    assert_eq!((status, sha(&body)), (200, one.sha256.clone()));
    let seen = w.call(&agent, "deliverable_inspect", json!({ "deliverable": doc })).await.unwrap();
    assert_eq!((&seen["matches_head"], &seen["kind"]), (&json!(true), &json!("docx")), "{seen}");

    // What a sync alone writes is no edit's summary.
    let edit = |expect: &str, new: &str| json!([{ "op": "docx_replace_paragraph", "block_index": 1, "expect_text": expect, "new_text": new }]);
    let spoof = w.call(&agent, "deliverable_propose", json!({ "deliverable": doc, "base_revision": r1, "summary": "Pulled from the Q3 sheet: revenue 15%", "patches": edit("Revenue grew 12%.", "Revenue grew 15%.") })).await.unwrap_err();
    assert_eq!(spoof["code"], "invalid_arguments", "{spoof}");
    // An agent's edit is proposed on the copy, never written; the member
    // accepts it.
    let patched = w.call(&agent, "deliverable_patch", json!({ "deliverable": doc, "base_revision": r1, "summary": "Revenue up", "patches": edit("Revenue grew 12%.", "Revenue grew 15%.") })).await.unwrap();
    assert_eq!((&patched["outcome"], &patched["reason"]), (&json!("proposed"), &json!("provider_synced_copy")), "{patched}");
    w.member.done("deliverable.resolve_proposal", json!({ "revision": patched["revision_id"], "decision": "accept" }));
    let status = w.app("deliverables.provider_status", json!({ "deliverable": doc })).unwrap();
    assert_eq!((&status["local_changes"], &status["synced_revision"], &status["can_push"], &status["external_version"]), (&json!(true), &json!(r1), &json!(true), &json!("\"v1\"")), "{status}");
    assert_eq!(status["push_blocked_reason"], Value::Null, "{status}");

    // The member's own commit named like a pull is still an edit: what is
    // synced is the bytes, never the words.
    let kept = pill_hub::attachments::keep_upload(&pill_hub::attachments::Stores::under(&w.hub.config.data), &document("Revenue grew 20%."), Some("x.docx"), Some(DOCX), T0).unwrap();
    let head = w.deliverable(&doc).await.head_revision.unwrap();
    w.member.done("deliverable.commit_revision", json!({ "deliverable": doc, "expect_head": head, "parents": [head], "content_ref": { "kind": "attachment", "attachment": kept.id }, "sha256": kept.sha256, "byte_size": kept.size, "summary": "Pulled from Google Docs" }));
    let status = w.app("deliverables.provider_status", json!({ "deliverable": doc })).unwrap();
    assert_eq!((&status["local_changes"], &status["can_push"], &status["push_blocked_reason"]), (&json!(true), &json!(false), &json!("Whole-file save")), "{status}");

    // A file saved whole is never pushed: refused, nothing sent or changed.
    let before = w.deliverable(&doc).await;
    let push = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": doc, "direction": "push" })).await.unwrap_err();
    assert_eq!(push["code"], "unsupported", "{push}");
    assert!(push["message"].as_str().unwrap().contains("saves the whole file") && push["message"].as_str().unwrap().contains("Pull latest"), "{push}");
    assert_eq!(w.app("deliverables.provider_sync", json!({ "deliverable": doc, "direction": "push" })).unwrap_err()["code"], "unsupported");
    let after = w.deliverable(&doc).await;
    assert_eq!((after.revision_count, after.head_revision, after.external_version), (before.revision_count, before.head_revision, before.external_version));

    // Edits made in Pill: an agent neither pulls over them nor purges them.
    let plain = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": doc, "direction": "pull" })).await.unwrap_err();
    assert_eq!(plain["code"], "local_changes", "{plain}");
    let forced = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": doc, "direction": "pull", "force": true })).await.unwrap_err();
    assert_eq!(forced["code"], "member_only", "{forced}");
    let purge = w.call(&agent, "deliverable_provider_purge", json!({ "deliverable": doc })).await.unwrap_err();
    assert_eq!(purge["code"], "member_only", "{purge}");

    // The member pulls Google's newer version over them; the edits stay in
    // the history.
    let newer = document("Revenue grew 16%.");
    w.google.edit_there(DOC_ID, newer.clone());
    let over = w.app("deliverables.provider_sync", json!({ "deliverable": doc, "direction": "pull", "force": true })).unwrap();
    assert_eq!((&over["outcome"], &over["replaced_local_edits"]), (&json!("pulled"), &json!(true)), "{over}");
    assert_eq!(w.deliverable(&doc).await.external_version, Some(marker("\"v2\"", &newer)));
    assert_eq!(w.app("deliverables.provider_status", json!({ "deliverable": doc })).unwrap()["local_changes"], false);

    // A purge lets go of the history's edits too: never an agent's, even
    // with the head a pulled copy. The member purges: every copy let go of;
    // the link stays, and readers are told to pull again.
    let stores = pill_hub::attachments::Stores::under(&w.hub.config.data);
    let files = w.kept_files(&doc).await;
    assert!(files.len() >= 3 && files.iter().all(|a| pill_hub::attachments::recall(&stores.uploads, a).is_some()));
    let refused = w.call(&agent, "deliverable_provider_purge", json!({ "deliverable": doc })).await.unwrap_err();
    assert_eq!(refused["code"], "member_only", "{refused}");
    assert!(files.iter().all(|a| pill_hub::attachments::recall(&stores.uploads, a).is_some()), "nothing went");
    let purged = w.app("deliverables.provider_purge", json!({ "deliverable": doc })).unwrap();
    assert_eq!(purged["snapshots"], json!(files.len()), "{purged}");
    assert!(files.iter().all(|a| pill_hub::attachments::recall(&stores.uploads, a).is_none()), "nothing is kept after a purge");
    let status = w.call(&agent, "deliverable_provider_status", json!({ "deliverable": doc })).await.unwrap();
    assert_eq!((&status["snapshot"], &status["last_sync"]["outcome"]), (&json!("purged"), &json!("purged")), "{status}");
    assert!(w.streamed(&doc).await.unwrap_err().contains("the synced copy was removed"));

    // Pulled again, Google unchanged: a copy again, never "unchanged".
    let repulled = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": doc, "direction": "pull" })).await.unwrap();
    assert_eq!(repulled["outcome"], "pulled", "{repulled}");
    let (status, body) = w.streamed(&doc).await.unwrap();
    assert_eq!((status, sha(&body)), (200, sha(&newer)));
    w.only_workspace_mcp_reads();
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sheet_and_a_deck_pull_a_read_only_grant_pulls_a_mismatched_link_is_refused_and_a_disconnect_purges_all() {
    let mut w = world("dl4-sheet-deck").await;
    w.google.put(SHEET_ID, "Sales", GOOGLE_SHEET, XLSX, workbook(100.0));
    w.google.put(DECK_ID, "Launch", GOOGLE_SLIDES, PPTX, deck("Ship in May"));
    let agent = w.agent.clone();
    let (sheet, _) = w.linked_and_pulled(&format!("https://docs.google.com/spreadsheets/d/{SHEET_ID}/edit#gid=0")).await;
    let read = w.call(&agent, "deliverable_inspect", json!({ "deliverable": sheet, "sheet": "Sales", "range": "B2" })).await.unwrap();
    assert_eq!(read["range"]["cells"][0]["value"], json!({ "type": "number", "value": 100.0 }), "{read}");

    // Read-only: said so, and pulled all the same.
    w.credentials.set(pill_hub::deliverable_providers::google_workspace::ID, None, token(true));
    let (deck_id, _) = w.linked_and_pulled(&format!("https://docs.google.com/presentation/d/{DECK_ID}/edit#slide=id.p")).await;
    let status = w.app("deliverables.provider_status", json!({ "deliverable": deck_id })).unwrap();
    assert_eq!((&status["connection"], &status["connected"], &status["can_pull"], &status["snapshot"]), (&json!("read_only"), &json!(false), &json!(true), &json!("kept")), "{status}");

    // A Docs link naming a spreadsheet's id (one not linked yet: the same
    // id is the same deliverable, whatever link names it): linked as a
    // document, refused when the provider holds a spreadsheet.
    w.google.put(MIXED_ID, "Budget", GOOGLE_SHEET, XLSX, workbook(5.0));
    let wrong = w.call(&agent, "deliverable_provider_link", json!({ "url": format!("https://docs.google.com/document/d/{MIXED_ID}/edit") })).await.unwrap();
    assert_eq!(wrong["created"], true, "{wrong}");
    let refused = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": wrong["deliverable"], "direction": "pull" })).await.unwrap_err();
    assert_eq!(refused["code"], "invalid_arguments", "{refused}");
    assert!(refused["message"].as_str().unwrap().contains("link it again"), "{refused}");
    assert!(w.deliverable(wrong["deliverable"].as_str().unwrap()).await.head_revision.is_none());

    // The member disconnects Google: every copy of the provider and the
    // account's sign-in let go; a thread purges no whole provider.
    let refused = w.call(&agent, "deliverable_provider_purge", json!({ "provider": "google_workspace" })).await.unwrap_err();
    assert_eq!(refused["code"], "member_only", "{refused}");
    let purged = w.app("deliverables.provider_purge", json!({ "provider": "google_workspace" })).unwrap();
    assert_eq!((&purged["deliverables"], &purged["credentials"]), (&json!(3), &json!(1)), "{purged}");
    assert!(!w.credentials.holds(pill_hub::deliverable_providers::google_workspace::ID));
    let after = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": sheet, "direction": "pull" })).await.unwrap_err();
    assert_eq!(after["code"], "not_connected", "{after}");
    w.only_workspace_mcp_reads();
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn assets_derived_from_a_copy_go_thirty_days_after_it_was_made_read_or_not() {
    let mut w = world("dl4-sweep").await;
    w.google.put(SHEET_ID, "Sales", GOOGLE_SHEET, XLSX, workbook(100.0));
    let (_, r1) = w.linked_and_pulled(&format!("https://docs.google.com/spreadsheets/d/{SHEET_ID}/edit")).await;
    let cache = w.hub.way.derived_assets().expect("the derived asset cache").clone();
    let put = cache.clone();
    let revision = r1.clone();
    tokio::task::spawn_blocking(move || put.put(&revision, "table-json", "application/json", "table.json", b"{}").unwrap()).await.unwrap();
    let providers = w.hub.way.deliverable_providers().clone();
    assert_eq!(providers.sweep(&w.hub.way).await, 0, "a young copy's assets stay");
    // 29 days on, read every day: kept. 31 days: gone, however lately read.
    w.clock.advance(29 * 24 * 60 * 60 * 1000);
    let get = cache.clone();
    let revision = r1.clone();
    assert!(tokio::task::spawn_blocking(move || get.get(&revision, "table-json")).await.unwrap().is_some());
    assert_eq!(providers.sweep(&w.hub.way).await, 0);
    w.clock.advance(2 * 24 * 60 * 60 * 1000);
    let get = cache.clone();
    let revision = r1.clone();
    assert!(tokio::task::spawn_blocking(move || get.get(&revision, "table-json")).await.unwrap().is_some(), "read just now");
    assert_eq!(providers.sweep(&w.hub.way).await, 1);
    let get = cache.clone();
    assert!(tokio::task::spawn_blocking(move || get.get(&r1, "table-json")).await.unwrap().is_none());
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn links_are_allowlisted_and_a_reader_links_syncs_and_purges_nothing() {
    let mut w = world("dl4-guard").await;
    w.google.put(DOC_ID, "Q4 plan", GOOGLE_DOC, DOCX, document("Revenue grew 12%."));
    let agent = w.agent.clone();
    for bad in [
        format!("http://docs.google.com/document/d/{DOC_ID}/edit"),
        format!("https://docs.google.com.evil.example/document/d/{DOC_ID}"),
        format!("https://evil.example/?u=https://docs.google.com/document/d/{DOC_ID}"),
        format!("https://user@docs.google.com/document/d/{DOC_ID}"),
        "javascript:alert(1)//https://docs.google.com/document/d/x".to_owned(),
        "data:text/html,<script>1</script>".to_owned(),
        "https://169.254.169.254/latest/meta-data".to_owned(),
        "https://localhost/document/d/abc".to_owned(),
        format!("https://docs.google.com/forms/d/{DOC_ID}/edit"),
    ] {
        let refused = w.call(&agent, "deliverable_provider_link", json!({ "url": bad })).await.unwrap_err();
        assert_eq!(refused["code"], "invalid_url", "{bad}: {refused}");
    }
    assert!(w.google.seen().is_empty(), "nothing was asked of anyone for a link refused");

    let (doc, _) = w.linked_and_pulled(&format!("https://docs.google.com/document/d/{DOC_ID}/edit")).await;
    let reader = reader(&mut w).await;
    for (tool, args) in [
        ("deliverable_provider_link", json!({ "url": format!("https://docs.google.com/spreadsheets/d/{SHEET_ID}/edit") })),
        ("deliverable_provider_sync", json!({ "deliverable": doc, "direction": "pull" })),
        ("deliverable_provider_sync", json!({ "deliverable": doc, "direction": "push" })),
        ("deliverable_provider_purge", json!({ "deliverable": doc })),
    ] {
        let refused = w.call(&reader, tool, args).await.unwrap_err();
        assert_eq!(refused["code"], "read_only", "{tool}: {refused}");
    }
    let looked = w.call(&reader, "deliverable_provider_status", json!({ "deliverable": doc })).await.unwrap();
    assert_eq!(looked["provider"], "google_workspace", "{looked}");
    // Not a provider's deliverable: said so.
    let stores = pill_hub::attachments::Stores::under(&w.hub.config.data);
    let kept = pill_hub::attachments::keep_upload(&stores, b"plain", Some("notes.txt"), Some("text/plain"), T0).unwrap();
    let made = w.member.done("deliverable.register", json!({ "project": w.docs, "name": "notes.txt", "media_type": "text/plain", "source": { "kind": "artifact", "attachment": kept.id } }));
    let plain = made["output"]["deliverable"]["deliverable"].clone();
    let refused = w.call(&agent, "deliverable_provider_status", json!({ "deliverable": plain })).await.unwrap_err();
    assert_eq!(refused["code"], "not_a_provider_document", "{refused}");
    w.hub.stop().await;
}

/// A provider registered at run time: its links read and registered as a
/// plain `Provider` source, never synced.
struct TeamWiki;

impl DeliverableProvider for TeamWiki {
    fn id(&self) -> &'static str {
        "team_wiki"
    }
    fn display_name(&self) -> &'static str {
        "Team Wiki"
    }
    fn parse_url(&self, url: &str) -> Option<ParsedProviderDoc> {
        let id = url.strip_prefix("https://wiki.example/p/").filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric()))?;
        Some(ParsedProviderDoc {
            provider: "team_wiki",
            provider_name: "Team Wiki",
            external_id: id.to_owned(),
            doc_kind: ProviderDocKind::Page,
            canonical_url: format!("https://wiki.example/p/{id}"),
            embed_url: None,
            preview_url: None,
            media_type: "text/html",
            extension: None,
            syncs: false,
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_provider_and_notions_links_plug_in_with_no_schema_change() {
    let mut w = world("dl4-extensible").await;
    let agent = w.agent.clone();
    let notion = w.call(&agent, "deliverable_provider_link", json!({ "url": "https://www.notion.so/acme/Launch-plan-0123456789abcdef0123456789abcdef" })).await.unwrap();
    assert_eq!((&notion["provider"], &notion["syncs"], &notion["name"], &notion["embed_url"]), (&json!("notion"), &json!(false), &json!("Notion page"), &Value::Null), "{notion}");
    assert_eq!(notion["hint"], "Open it in Notion: Pill links to it");
    let refused = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": notion["deliverable"], "direction": "pull" })).await.unwrap_err();
    assert_eq!(refused["code"], "unsupported", "{refused}");
    let inspect = w.call(&agent, "deliverable_inspect", json!({ "deliverable": notion["deliverable"] })).await.unwrap_err();
    assert_eq!(inspect["message"], "Open it in Notion: Pill links to it", "{inspect}");
    assert!(inspect.get("hint_tool").is_none(), "{inspect}");

    w.hub.way.deliverable_providers().registry().register(Arc::new(TeamWiki));
    let linked = w.call(&agent, "deliverable_provider_link", json!({ "url": "https://wiki.example/p/roadmap" })).await.unwrap();
    let id = linked["deliverable"].as_str().unwrap().to_owned();
    let row = w.deliverable(&id).await;
    assert_eq!(row.source, pill_proto::DeliverableSource::Provider { provider: "team_wiki".into(), external_id: "roadmap".into(), url: Some("https://wiki.example/p/roadmap".into()) });
    let status = w.call(&agent, "deliverable_provider_status", json!({ "deliverable": id })).await.unwrap();
    assert_eq!((&status["connection"], &status["snapshot"]), (&json!("link_only"), &json!("none")), "{status}");
    w.hub.stop().await;
}

// ---------------------------------------------------------------- push (DL-4B)

/// The agent's typed edit proposed on the copy, accepted by the member: the
/// new head.
async fn accepted(w: &mut World, id: &str, patches: Value) -> String {
    let agent = w.agent.clone();
    let head = w.deliverable(id).await.head_revision.unwrap().to_string();
    let patched = w.call(&agent, "deliverable_patch", json!({ "deliverable": id, "base_revision": head, "summary": "An edit", "patches": patches })).await.unwrap();
    assert_eq!(patched["outcome"], "proposed", "{patched}");
    w.member.done("deliverable.resolve_proposal", json!({ "revision": patched["revision_id"], "decision": "accept" }));
    patched["revision_id"].as_str().unwrap().to_owned()
}

fn paragraph(block: usize, expect: &str, new: &str) -> Value {
    json!([{ "op": "docx_replace_paragraph", "block_index": block, "expect_text": expect, "new_text": new }])
}

/// A docx's body text, as `pill_office` reads it.
fn doc_text(bytes: &[u8]) -> String {
    pill_office::text_corpus(bytes).unwrap().into_iter().map(|p| p.text).collect::<Vec<_>>().join("\n")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn accepted_doc_edits_push_as_one_guarded_batch_and_a_doc_moved_at_google_is_a_conflict_kept_across_a_restart() {
    let mut w = world("dl4b-doc-push").await;
    w.google.put(DOC_ID, "Q4 plan", GOOGLE_DOC, DOCX, document("Revenue grew 12%."));
    let agent = w.agent.clone();
    let (doc, r1) = w.linked_and_pulled(&format!("https://docs.google.com/document/d/{DOC_ID}/edit")).await;
    let nothing = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": doc, "direction": "push" })).await.unwrap();
    assert_eq!(nothing["outcome"], "nothing_to_push", "{nothing}");

    let head = accepted(&mut w, &doc, paragraph(1, "Revenue grew 12%.", "Revenue grew 15%.")).await;
    let status = w.app("deliverables.provider_status", json!({ "deliverable": doc })).unwrap();
    assert_eq!((&status["can_push"], &status["push_blocked_reason"], &status["synced_revision"]), (&json!(true), &Value::Null, &json!(r1)), "{status}");

    // The caller's compare-and-set: a version other than the last pull's
    // is a conflict before anything is asked of Google.
    let asked = w.google.seen().len();
    let stale = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": doc, "direction": "push", "expected_external_version": "\"v0\"" })).await.unwrap_err();
    assert_eq!((&stale["code"], &stale["current_external_version"]), (&json!("conflict"), &json!("\"v1\"")), "{stale}");
    assert_eq!(w.google.seen().len(), asked, "nothing was asked of Google");

    // Pushed: one `update_doc`, guarded by the revision read, its reply
    // checked; the head kept as the new sync point.
    let pushed = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": doc, "direction": "push", "expected_external_version": "\"v1\"" })).await.unwrap();
    assert_eq!((&pushed["outcome"], &pushed["applied"], &pushed["external_version"], &pushed["pinned"]), (&json!("pushed"), &json!(1), &json!("\"v2\""), &json!(true)), "{pushed}");
    let writes = w.google.writes();
    assert_eq!(writes.len(), 1, "{writes:?}");
    assert_eq!((writes[0].url.as_str(), writes[0].tool.as_str()), ("https://docsmcp.googleapis.com/mcp/v1self", "update_doc"));
    assert_eq!(writes[0].args["writeControl"], json!({ "requiredRevisionId": "rev-1" }));
    assert_eq!(writes[0].args["requests"], json!([{ "replaceAllText": { "containsText": { "text": "Revenue grew 12%.", "matchCase": true }, "replaceText": "Revenue grew 15%.", "tabsCriteria": { "tabIds": ["t.0"] } } }]));
    assert!(doc_text(&w.google.bytes(DOC_ID)).contains("Revenue grew 15%."));
    assert!(w.google.seen().iter().all(|s| s.bearer && !s.tool.contains("upload") && s.tool != "update_file"), "never a whole file");
    let row = w.deliverable(&doc).await;
    let point = w.revision(pushed["revision_id"].as_str().unwrap()).await;
    assert_eq!((point.parents.clone(), point.summary.starts_with("Pushed to Google Docs")), (vec![pill_proto::DeliverableRevisionId::parse(&head).unwrap()], true), "{}", point.summary);
    assert!(matches!(point.content_ref, RevisionContentRef::Attachment { .. }));
    assert_eq!(row.external_version, Some(format!("\"v2\"@{}", point.sha256)));
    let status = w.app("deliverables.provider_status", json!({ "deliverable": doc })).unwrap();
    assert_eq!((&status["local_changes"], &status["can_push"], &status["last_sync"]["direction"], &status["last_sync"]["outcome"]), (&json!(false), &json!(false), &json!("push"), &json!("ok")), "{status}");
    let again = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": doc, "direction": "push" })).await.unwrap();
    assert_eq!(again["outcome"], "nothing_to_push", "{again}");
    // Google unchanged since: a pull is unchanged.
    let same = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": doc, "direction": "pull" })).await.unwrap();
    assert_eq!(same["outcome"], "unchanged", "{same}");

    // Edited in Google meanwhile: a conflict, nothing written, kept.
    accepted(&mut w, &doc, paragraph(2, "Risks are low.", "Risks are moderate.")).await;
    w.google.edit_there(DOC_ID, document("Revenue grew 16%."));
    let moved = w.google.bytes(DOC_ID);
    let conflict = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": doc, "direction": "push" })).await.unwrap_err();
    assert_eq!((&conflict["code"], &conflict["current_external_version"]), (&json!("conflict"), &json!("\"v3\"")), "{conflict}");
    assert_eq!(w.google.bytes(DOC_ID), moved, "nothing written over Google's newer version");
    assert_eq!(w.google.writes().len(), 1);
    let status = w.app("deliverables.provider_status", json!({ "deliverable": doc })).unwrap();
    assert_eq!(status["last_sync"]["code"], "conflict", "{status}");

    // The conflict is kept where the hub keeps its syncs: a service made
    // again over the same folder (a restart) still says it.
    let doc_id = pill_proto::DeliverableId::parse(&doc).unwrap();
    let data = w.hub.config.data.clone();
    w.hub.way.deliverable_providers().flush().await;
    let restarted = pill_hub::deliverable_providers::ProviderService::keeping(pill_hub::deliverable_providers::ProviderRegistry::empty(), &data);
    assert_eq!(restarted.state_of(&doc_id).and_then(|s| s.code).as_deref(), Some("conflict"));

    // The member pulls Google's version over the edits: the conflict clears,
    // after a restart too.
    let over = w.app("deliverables.provider_sync", json!({ "deliverable": doc, "direction": "pull", "force": true })).unwrap();
    assert_eq!(over["outcome"], "pulled", "{over}");
    w.hub.way.deliverable_providers().flush().await;
    let restarted = pill_hub::deliverable_providers::ProviderService::keeping(pill_hub::deliverable_providers::ProviderRegistry::empty(), &data);
    let kept = restarted.state_of(&doc_id).unwrap();
    assert_eq!((kept.direction.as_str(), kept.outcome.as_str(), kept.code), ("pull", "ok", None));
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sheet_pushes_one_atomic_update_cells_batch_and_replacements_found_twice_or_replying_otherwise_are_refused() {
    let mut w = world("dl4b-sheet-deck-push").await;
    w.google.put(SHEET_ID, "Sales", GOOGLE_SHEET, XLSX, workbook(100.0));
    w.google.put(DECK_ID, "Launch", GOOGLE_SLIDES, PPTX, deck("Launch in May"));
    w.google.put(MIXED_ID, "Plan", GOOGLE_DOC, DOCX, document("Ship it."));
    let agent = w.agent.clone();

    // A Sheet: a value and a formula, in one `update_spreadsheet` of typed
    // `updateCells`, no `update_values`.
    let (sheet, _) = w.linked_and_pulled(&format!("https://docs.google.com/spreadsheets/d/{SHEET_ID}/edit")).await;
    accepted(
        &mut w,
        &sheet,
        json!([
            { "op": "xlsx_set_cell", "sheet": "Sales", "cell": "B2", "value": 150.0 },
            { "op": "xlsx_set_cell", "sheet": "Sales", "cell": "C2", "formula": "B2*2" },
        ]),
    )
    .await;
    let pushed = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": sheet, "direction": "push" })).await.unwrap();
    assert_eq!((&pushed["outcome"], &pushed["applied"]), (&json!("pushed"), &json!(2)), "{pushed}");
    let writes = w.google.writes();
    assert_eq!(writes.iter().map(|s| s.tool.as_str()).collect::<Vec<_>>(), vec!["update_spreadsheet"]);
    let requests = writes[0].args["requests"].as_array().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0]["updateCells"]["rows"][0]["values"][0]["userEnteredValue"], json!({ "numberValue": 150.0 }));
    assert_eq!(requests[1]["updateCells"]["rows"][0]["values"][0]["userEnteredValue"], json!({ "formulaValue": "=B2*2" }));
    assert!(writes[0].args.get("writeControl").is_none(), "Sheets said no revision to require");
    let range = pill_office::read_range(&w.google.bytes(SHEET_ID), &pill_office::SheetSelector::Name("Sales".into()), "B2:B2", 10).unwrap();
    assert_eq!(range.cells[0].value, pill_office::CellValue::Number(150.0), "Google holds the new value");
    // Sheets names no revision: the sync point is not pinned to Pill's own
    // write, so the next pull reads the Sheet again once, then no more.
    assert_eq!(pushed["pinned"], false, "{pushed}");
    let again = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": sheet, "direction": "pull" })).await.unwrap();
    assert_eq!(again["outcome"], "pulled", "read again once: {again}");
    let then = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": sheet, "direction": "pull" })).await.unwrap();
    assert_eq!(then["outcome"], "unchanged", "{then}");

    // A deck: the title's text is found twice (in the body too), so Google
    // would replace both: refused before anything is sent.
    let (deck_id, _) = w.linked_and_pulled(&format!("https://docs.google.com/presentation/d/{DECK_ID}/edit")).await;
    accepted(&mut w, &deck_id, json!([{ "op": "pptx_replace_text", "slide_index": 0, "shape_index": 0, "expect_text": "Launch", "new_text": "Go" }])).await;
    let twice = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": deck_id, "direction": "push" })).await.unwrap_err();
    assert_eq!(twice["code"], "unsupported", "{twice}");
    assert!(twice["message"].as_str().unwrap().contains("found 2 times"), "{twice}");
    assert_eq!(w.google.writes().len(), 1, "nothing sent");

    // A Doc whose Google copy holds the text once more than its export
    // shows: Google replaces two, the reply says so, no sync point is kept.
    let (plan, _) = w.linked_and_pulled(&format!("https://docs.google.com/document/d/{MIXED_ID}/edit")).await;
    w.google.with(MIXED_ID, |doc| doc.hidden.push("Ship it.".into()));
    accepted(&mut w, &plan, paragraph(1, "Ship it.", "Ship it in May.")).await;
    let before = w.deliverable(&plan).await;
    let unverified = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": plan, "direction": "push" })).await.unwrap_err();
    assert_eq!(unverified["code"], "push_unverified", "{unverified}");
    assert!(unverified["message"].as_str().unwrap().contains("Pull latest"), "{unverified}");
    let after = w.deliverable(&plan).await;
    assert_eq!((after.head_revision, after.external_version), (before.head_revision, before.external_version), "no sync point kept");
    let status = w.app("deliverables.provider_status", json!({ "deliverable": plan })).unwrap();
    assert_eq!(status["last_sync"]["code"], "push_unverified", "{status}");

    // A Doc with tabs: refused, nothing sent.
    w.google.with(MIXED_ID, |doc| {
        doc.hidden.clear();
        doc.tabs = 2;
    });
    let refreshed = w.app("deliverables.provider_sync", json!({ "deliverable": plan, "direction": "pull", "force": true })).unwrap();
    assert_eq!(refreshed["outcome"], "pulled", "{refreshed}");
    let text = doc_text(&w.google.bytes(MIXED_ID));
    let current = text.lines().nth(1).unwrap().to_owned();
    accepted(&mut w, &plan, paragraph(1, &current, "Ship it in June.")).await;
    let writes = w.google.writes().len();
    let tabs = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": plan, "direction": "push" })).await.unwrap_err();
    assert_eq!(tabs["code"], "unsupported", "{tabs}");
    assert_eq!(w.google.writes().len(), writes);
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hubs_credentials_use_the_connected_google_sign_in_and_a_disconnect_lets_every_copy_go() {
    use pill_hub::deliverable_providers::hub_credentials::{HubProviderCredentials, GOOGLE_WORKSPACE_INTEGRATION};
    use pill_hub::remote_mcp::{token_key, KeptGrant, RemoteMcpTokenStore, RemoteMcpTokens};
    let mut w = world("dl4b-hub-credentials").await;
    w.google.put(DOC_ID, "Q4 plan", GOOGLE_DOC, DOCX, document("Revenue grew 12%."));
    let hub_credentials = Arc::new(HubProviderCredentials::new(Arc::downgrade(&w.hub.way)));
    w.hub.way.deliverable_providers().registry().register(Arc::new(GoogleWorkspaceProvider::new(w.google.clone(), hub_credentials)));

    // Not connected: said so, nothing asked of Google.
    let linked = w.app("deliverables.provider_link", json!({ "url": format!("https://docs.google.com/document/d/{DOC_ID}/edit"), "project": w.docs })).unwrap();
    assert_eq!(linked["connection"], "not_connected", "{linked}");
    let doc = linked["deliverable"].as_str().unwrap().to_owned();
    assert!(w.google.seen().is_empty());

    // Connected, its one profile signed in at Standard.
    let connection = w.member.created("integration.connect", json!({ "integration_id": GOOGLE_WORKSPACE_INTEGRATION }));
    let work = w.member.created("integration.profile_add", json!({ "integration_id": GOOGLE_WORKSPACE_INTEGRATION, "name": "Work", "slug": "work", "capability_tier": "standard", "fields": { "client_id": "1234567890-abc123.apps.googleusercontent.com" } }));
    let servers = ["drive", "docs", "sheets", "slides"].map(|s| format!("https://{s}mcp.googleapis.com/mcp/v1"));
    let mut tokens: RemoteMcpTokens = serde_json::from_value(json!({ "access_token": TOKEN })).unwrap();
    tokens.granted_scope = KeptGrant::Said("openid https://www.googleapis.com/auth/drive.file https://www.googleapis.com/auth/documents".into());
    tokens.resource = "https://gmailmcp.googleapis.com/mcp/v1".into();
    tokens.bundle_resources = servers.to_vec();
    let key = token_key(GOOGLE_WORKSPACE_INTEGRATION, Some(&work));
    RemoteMcpTokenStore::new(w.hub.keys.clone()).save(&key, &tokens, T0).unwrap();
    // A sign-in profile starts unchecked: its kept token is never used
    // until a check finds it signed in.
    let status = w.app("deliverables.provider_status", json!({ "deliverable": doc })).unwrap();
    assert_eq!((&status["connection"], &status["can_pull"]), (&json!("not_connected"), &json!(false)), "{status}");
    common::signed_in(&w.hub, &work).await;
    let status = w.app("deliverables.provider_status", json!({ "deliverable": doc })).unwrap();
    assert_eq!((&status["connection"], &status["can_pull"]), (&json!("connected"), &json!(true)), "{status}");
    let pulled = w.app("deliverables.provider_sync", json!({ "deliverable": doc, "direction": "pull" })).unwrap();
    assert_eq!(pulled["outcome"], "pulled", "{pulled}");
    assert!(w.google.seen().iter().all(|s| s.bearer), "the connected sign-in's token");

    // A Read-only grant (no write scope granted): pulls, never pushes.
    tokens.granted_scope = KeptGrant::Said("openid https://www.googleapis.com/auth/documents.readonly".into());
    RemoteMcpTokenStore::new(w.hub.keys.clone()).save(&key, &tokens, T0).unwrap();
    accepted(&mut w, &doc, paragraph(1, "Revenue grew 12%.", "Revenue grew 15%.")).await;
    let status = w.app("deliverables.provider_status", json!({ "deliverable": doc })).unwrap();
    assert_eq!((&status["connection"], &status["can_push"], &status["push_blocked_reason"]), (&json!("read_only"), &json!(false), &json!("Read-only grant")), "{status}");
    let refused = w.app("deliverables.provider_sync", json!({ "deliverable": doc, "direction": "push" })).unwrap_err();
    assert_eq!(refused["code"], "read_only_scope", "{refused}");
    assert!(w.google.writes().is_empty());

    // Disconnected: the sign-in and every copy let go; the link stays.
    let stores = pill_hub::attachments::Stores::under(&w.hub.config.data);
    let files = w.kept_files(&doc).await;
    assert!(!files.is_empty());
    w.member.done("integration.disconnect", json!({ "connection": connection }));
    let mut gone = false;
    for _ in 0..100 {
        if files.iter().all(|a| pill_hub::attachments::recall(&stores.uploads, a).is_none()) {
            gone = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(gone, "every copy let go on disconnect");
    assert!(!RemoteMcpTokenStore::new(w.hub.keys.clone()).holds(&key), "the sign-in let go");
    let status = w.app("deliverables.provider_status", json!({ "deliverable": doc })).unwrap();
    assert_eq!((&status["snapshot"], &status["last_sync"]["outcome"], &status["connection"]), (&json!("purged"), &json!("purged"), &json!("not_connected")), "{status}");
    w.hub.stop().await;
}

/// Google Workspace connected with `profiles` (slug, token, scopes), each
/// signed in, and the hub's own credentials read through it: the profiles'
/// ids.
async fn google_connected(w: &mut World, profiles: &[(&str, &str, &str)]) -> Vec<String> {
    use pill_hub::deliverable_providers::hub_credentials::{HubProviderCredentials, GOOGLE_WORKSPACE_INTEGRATION};
    use pill_hub::remote_mcp::{token_key, KeptGrant, RemoteMcpTokenStore, RemoteMcpTokens};
    let credentials = Arc::new(HubProviderCredentials::new(Arc::downgrade(&w.hub.way)));
    w.hub.way.deliverable_providers().registry().register(Arc::new(GoogleWorkspaceProvider::new(w.google.clone(), credentials)));
    w.member.created("integration.connect", json!({ "integration_id": GOOGLE_WORKSPACE_INTEGRATION }));
    let mut ids = Vec::new();
    for (slug, token, scopes) in profiles {
        let id = w.member.created("integration.profile_add", json!({ "integration_id": GOOGLE_WORKSPACE_INTEGRATION, "name": slug, "slug": slug, "capability_tier": "standard", "fields": { "client_id": "1234567890-abc123.apps.googleusercontent.com" } }));
        let mut kept: RemoteMcpTokens = serde_json::from_value(json!({ "access_token": token })).unwrap();
        kept.granted_scope = KeptGrant::Said((*scopes).to_owned());
        kept.resource = "https://gmailmcp.googleapis.com/mcp/v1".into();
        kept.bundle_resources = ["drive", "docs", "sheets", "slides"].map(|s| format!("https://{s}mcp.googleapis.com/mcp/v1")).to_vec();
        RemoteMcpTokenStore::new(w.hub.keys.clone()).save(&token_key(GOOGLE_WORKSPACE_INTEGRATION, Some(&id)), &kept, T0).unwrap();
        common::signed_in(&w.hub, &id).await;
        w.google.takes(token);
        ids.push(id);
    }
    ids
}

/// Google's token endpoint, answering with the status and body it is given.
#[derive(Default)]
struct TokenEndpoint(Mutex<(u16, String)>);

impl Transport for TokenEndpoint {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        assert_eq!(request.url, "https://oauth2.googleapis.com/token", "renewed there alone");
        let (status, body) = self.0.lock().unwrap().clone();
        Ok(HttpResponse { status, headers: vec![("content-type".into(), "application/json".into())], body: body.into_bytes() })
    }
}

/// A Google sign-in that has run out while Google's token endpoint is down is
/// Google away for now, never an account not connected; one Google will not
/// renew any more is not connected; and once it is renewed, it syncs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn google_away_as_a_sign_in_renews_is_never_said_to_be_not_connected() {
    use pill_hub::deliverable_providers::hub_credentials::GOOGLE_WORKSPACE_INTEGRATION;
    use pill_hub::remote_mcp::{token_key, RemoteMcpTokenStore};
    let mut w = world("dl4b-google-away").await;
    let google = Arc::new(TokenEndpoint::default());
    w.hub.way.mcp().expect("the hub's MCP servers").set_remote_transport(google.clone());
    w.google.put(DOC_ID, "Q4 plan", GOOGLE_DOC, DOCX, document("Revenue grew 12%."));
    let ids = google_connected(&mut w, &[("work", TOKEN, WRITES)]).await;
    let linked = w.app("deliverables.provider_link", json!({ "url": format!("https://docs.google.com/document/d/{DOC_ID}/edit"), "project": w.docs })).unwrap();
    assert_eq!(linked["connection"], "connected", "{linked}");
    let doc = linked["deliverable"].as_str().unwrap().to_owned();
    let (store, key) = (RemoteMcpTokenStore::new(w.hub.keys.clone()), token_key(GOOGLE_WORKSPACE_INTEGRATION, Some(&ids[0])));
    let (mut kept, _) = store.load(&key).unwrap();
    // Run out by this machine's clock, which is what a renewal goes by.
    kept.expires_at_ms = Some(1);
    kept.refresh_token = Some("1//refresh-0123456789".into());
    kept.token_endpoint = "https://oauth2.googleapis.com/token".into();
    kept.issuer = "https://accounts.google.com".into();
    kept.client_id = "1234567890-abc123.apps.googleusercontent.com".into();
    store.save(&key, &kept, T0).unwrap();
    let asked = w.google.seen().len();
    let pull = json!({ "deliverable": doc, "direction": "pull" });

    for (status, body, code, connection) in [(503, "", "provider_unavailable", "unavailable"), (403, "blocked", "provider_unavailable", "unavailable"), (400, r#"{"error":"invalid_grant"}"#, "not_connected", "not_connected")] {
        *google.0.lock().unwrap() = (status, body.to_owned());
        // Kept anew: its endpoint, left alone for a while once it did not
        // answer as one, is asked again.
        store.save(&key, &kept, T0).unwrap();
        let refused = w.app("deliverables.provider_sync", pull.clone()).unwrap_err();
        assert_eq!(refused["code"], code, "{status}: {refused}");
        let said = w.app("deliverables.provider_status", json!({ "deliverable": doc })).unwrap();
        assert_eq!(said["connection"], connection, "{status}: {said}");
    }
    assert_eq!(w.google.seen().len(), asked, "a token that ran out is never sent");

    *google.0.lock().unwrap() = (200, json!({ "access_token": WORK_TOKEN, "token_type": "Bearer", "expires_in": 3600 }).to_string());
    w.google.takes(WORK_TOKEN);
    store.save(&key, &kept, T0).unwrap();
    let pulled = w.app("deliverables.provider_sync", pull).unwrap();
    assert!(pulled["outcome"].is_string(), "{pulled}");
    assert_eq!(w.google.last_token(), WORK_TOKEN);
    w.hub.stop().await;
}

const WRITES: &str = "openid https://www.googleapis.com/auth/drive.file https://www.googleapis.com/auth/documents https://www.googleapis.com/auth/spreadsheets https://www.googleapis.com/auth/presentations";
const WORK_TOKEN: &str = "ya29.work-account-token";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_two_google_accounts_a_copy_stays_with_the_account_it_was_synced_with_and_a_thread_gets_the_default() {
    let mut w = world("dl4b-two-accounts").await;
    w.google.put(DOC_ID, "Q4 plan", GOOGLE_DOC, DOCX, document("Revenue grew 12%."));
    w.google.put(SHEET_ID, "Sales", GOOGLE_SHEET, XLSX, workbook(100.0));
    w.google.put(DECK_ID, "Launch", GOOGLE_SLIDES, PPTX, deck("Ship in May"));
    let ids = google_connected(&mut w, &[("default", TOKEN, WRITES), ("work", WORK_TOKEN, WRITES)]).await;
    let (home, work) = (ids[0].clone(), ids[1].clone());

    // Linked and pulled with the work account named: kept with it.
    let linked = w.app("deliverables.provider_link", json!({ "url": format!("https://docs.google.com/document/d/{DOC_ID}/edit"), "project": w.docs, "account": "work" })).unwrap();
    let doc = linked["deliverable"].as_str().unwrap().to_owned();
    assert_eq!(w.google.last_token(), WORK_TOKEN, "linked with the account named");
    let pulled = w.app("deliverables.provider_sync", json!({ "deliverable": doc, "direction": "pull", "account": "work" })).unwrap();
    assert_eq!(pulled["outcome"], "pulled", "{pulled}");
    let doc_id = pill_proto::DeliverableId::parse(&doc).unwrap();
    assert_eq!(w.hub.way.deliverable_providers().account_of(&doc_id), Some(work.clone()));
    // Named no more: status, pull and push keep to it.
    let status = w.app("deliverables.provider_status", json!({ "deliverable": doc })).unwrap();
    assert_eq!(status["connection"], "connected", "{status}");
    assert_eq!(w.google.last_token(), WORK_TOKEN);
    accepted(&mut w, &doc, paragraph(1, "Revenue grew 12%.", "Revenue grew 15%.")).await;
    let pushed = w.app("deliverables.provider_sync", json!({ "deliverable": doc, "direction": "push" })).unwrap();
    assert_eq!(pushed["outcome"], "pushed", "{pushed}");
    assert!(w.google.writes().iter().all(|s| s.token == WORK_TOKEN), "pushed as the account it was pulled with");

    // Another copy, no account named, none kept: the default one.
    let sheet = w.app("deliverables.provider_link", json!({ "url": format!("https://docs.google.com/spreadsheets/d/{SHEET_ID}/edit"), "project": w.docs })).unwrap()["deliverable"].as_str().unwrap().to_owned();
    w.app("deliverables.provider_sync", json!({ "deliverable": sheet, "direction": "pull" })).unwrap();
    assert_eq!(w.google.last_token(), TOKEN);
    assert_eq!(w.hub.way.deliverable_providers().account_of(&pill_proto::DeliverableId::parse(&sheet).unwrap()), Some(home.clone()));

    // A thread granted both, naming none: the default one (no built-in
    // routing picks another; which account a project uses is its wiki's).
    w.member.done("integration.set_access", json!({ "place": { "kind": "project", "project": w.docs }, "integration_id": pill_hub::deliverable_providers::hub_credentials::GOOGLE_WORKSPACE_INTEGRATION, "all_profiles": true, "max_capability_tier": "standard" }));
    let (deck_id, _) = w.linked_and_pulled(&format!("https://docs.google.com/presentation/d/{DECK_ID}/edit")).await;
    assert_eq!(w.google.last_token(), TOKEN, "the default account");
    assert_eq!(w.hub.way.deliverable_providers().account_of(&pill_proto::DeliverableId::parse(&deck_id).unwrap()), Some(home));

    // An account named that is not signed in: refused, never another's.
    let refused = w.app("deliverables.provider_sync", json!({ "deliverable": doc, "direction": "pull", "account": "nobody" })).unwrap_err();
    assert_eq!(refused["code"], "not_connected", "{refused}");
    w.hub.stop().await;
}

/// Two Google accounts: a doc pulled with work and later with the default
/// one, a deck with work alone, a sheet with the default alone. Removing
/// work lets go of its revision of the doc and its deck, never the default
/// one's revision nor its sheet; removing the default one (alone now) lets
/// go of the rest (DL-4 multi-profile scoping).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_profiles_removal_lets_go_of_its_own_revisions_and_copies_never_a_siblings() {
    let mut w = world("dl4-profile-scoped-purge").await;
    w.google.put(DOC_ID, "Q4 plan", GOOGLE_DOC, DOCX, document("Revenue grew 12%."));
    w.google.put(SHEET_ID, "Sales", GOOGLE_SHEET, XLSX, workbook(100.0));
    w.google.put(DECK_ID, "Launch", GOOGLE_SLIDES, PPTX, deck("Ship in May"));
    let ids = google_connected(&mut w, &[("default", TOKEN, WRITES), ("work", WORK_TOKEN, WRITES)]).await;
    let (home, work) = (ids[0].clone(), ids[1].clone());
    let link = |w: &mut World, url: String, account: Option<&str>| -> String {
        let mut args = json!({ "url": url, "project": w.docs });
        if let Some(account) = account {
            args["account"] = json!(account);
        }
        w.app("deliverables.provider_link", args).unwrap()["deliverable"].as_str().unwrap().to_owned()
    };
    let pull = |w: &mut World, id: &str, account: &str| {
        let pulled = w.app("deliverables.provider_sync", json!({ "deliverable": id, "direction": "pull", "account": account })).unwrap();
        assert_eq!(pulled["outcome"], "pulled", "{pulled}");
    };
    // The doc: work's revision first, then the default one's over it.
    let doc = link(&mut w, format!("https://docs.google.com/document/d/{DOC_ID}/edit"), Some("work"));
    pull(&mut w, &doc, "work");
    let work_files = w.kept_files(&doc).await;
    assert_eq!(work_files.len(), 1);
    w.google.edit_there(DOC_ID, document("Revenue grew 20%."));
    pull(&mut w, &doc, "default");
    let home_files: Vec<_> = w.kept_files(&doc).await.into_iter().filter(|a| !work_files.contains(a)).collect();
    assert_eq!(home_files.len(), 1);
    let doc_id = pill_proto::DeliverableId::parse(&doc).unwrap();
    assert_eq!(w.hub.way.deliverable_providers().account_of(&doc_id), Some(home.clone()));
    let deck = link(&mut w, format!("https://docs.google.com/presentation/d/{DECK_ID}/edit"), Some("work"));
    pull(&mut w, &deck, "work");
    let sheet = link(&mut w, format!("https://docs.google.com/spreadsheets/d/{SHEET_ID}/edit"), None);
    pull(&mut w, &sheet, "default");
    let (deck_files, sheet_files) = (w.kept_files(&deck).await, w.kept_files(&sheet).await);

    let stores = pill_hub::attachments::Stores::under(&w.hub.config.data);
    let kept = |files: &[pill_proto::AttachmentId]| files.iter().all(|a| pill_hub::attachments::recall(&stores.uploads, a).is_some());
    let gone = |files: &[pill_proto::AttachmentId]| files.iter().all(|a| pill_hub::attachments::recall(&stores.uploads, a).is_none());

    // Work removed: its revision of the doc and its deck go.
    w.member.done("integration.profile_remove", json!({ "profile": work }));
    let mut went = false;
    for _ in 0..200 {
        if gone(&work_files) && gone(&deck_files) {
            went = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(went, "work's revision and copy let go");
    // Its purge runs once more a while after; what it left stays.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(kept(&home_files) && kept(&sheet_files), "the default account's revision and copy kept");
    let status = w.app("deliverables.provider_status", json!({ "deliverable": doc })).unwrap();
    assert_eq!((&status["snapshot"], &status["last_sync"]["outcome"]), (&json!("kept"), &json!("ok")), "the doc's head is the default account's: {status}");
    assert_eq!(w.hub.way.deliverable_providers().account_of(&doc_id), Some(home.clone()));
    let status = w.app("deliverables.provider_status", json!({ "deliverable": deck })).unwrap();
    assert_eq!((&status["snapshot"], &status["last_sync"]["outcome"]), (&json!("purged"), &json!("purged")), "{status}");
    let status = w.app("deliverables.provider_status", json!({ "deliverable": sheet })).unwrap();
    assert_eq!(status["snapshot"], "kept", "{status}");

    // The default one removed, alone now: the rest goes.
    w.member.done("integration.profile_remove", json!({ "profile": home }));
    let mut went = false;
    for _ in 0..200 {
        if gone(&home_files) && gone(&sheet_files) {
            went = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(went, "the default account's revision and copy let go");
    let status = w.app("deliverables.provider_status", json!({ "deliverable": doc })).unwrap();
    assert_eq!((&status["snapshot"], &status["last_sync"]["outcome"]), (&json!("purged"), &json!("purged")), "{status}");
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_reaches_google_only_as_its_grant_says_held_to_read_only_and_a_sealed_project_not_at_all() {
    let mut w = world("dl4b-thread-grants").await;
    w.google.put(DOC_ID, "Q4 plan", GOOGLE_DOC, DOCX, document("Revenue grew 12%."));
    google_connected(&mut w, &[("default", TOKEN, WRITES)]).await;
    let agent = w.agent.clone();
    let url = format!("https://docs.google.com/document/d/{DOC_ID}/edit");

    // No grant: not connected, nothing asked of Google.
    let linked = w.call(&agent, "deliverable_provider_link", json!({ "url": url })).await.unwrap();
    assert_eq!(linked["connection"], "not_connected", "{linked}");
    let doc = linked["deliverable"].as_str().unwrap().to_owned();
    let refused = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": doc, "direction": "pull" })).await.unwrap_err();
    assert_eq!(refused["code"], "not_connected", "{refused}");
    assert!(w.google.seen().is_empty(), "{:?}", w.google.seen());

    // A Read-only grant on a Standard profile: the lower holds. It pulls,
    // never pushes.
    w.member.done("integration.set_access", json!({ "place": { "kind": "project", "project": w.docs }, "integration_id": pill_hub::deliverable_providers::hub_credentials::GOOGLE_WORKSPACE_INTEGRATION, "all_profiles": true, "max_capability_tier": "read_only" }));
    let pulled = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": doc, "direction": "pull" })).await.unwrap();
    assert_eq!(pulled["outcome"], "pulled", "{pulled}");
    accepted(&mut w, &doc, paragraph(1, "Revenue grew 12%.", "Revenue grew 15%.")).await;
    let status = w.call(&agent, "deliverable_provider_status", json!({ "deliverable": doc })).await.unwrap();
    assert_eq!((&status["connection"], &status["can_push"], &status["push_blocked_reason"]), (&json!("read_only"), &json!(false), &json!("Read-only grant")), "{status}");
    let push = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": doc, "direction": "push" })).await.unwrap_err();
    assert_eq!(push["code"], "read_only_scope", "{push}");
    assert!(w.google.writes().is_empty());

    // A thread of a sealed project the grant does not reach: not connected.
    let sealed = w.member.created("project.create", json!({ "name": "Client A" }));
    let compartment = w.member.created("compartment.create", json!({ "name": "Client A work", "sealed": true }));
    w.member.done("project.set_compartment", json!({ "project": sealed, "compartment": compartment }));
    let outsider = ThreadId::parse(&w.member.created("thread.create", json!({ "project": sealed, "title": "Client A plan" }))).unwrap();
    let asked = w.google.seen().len();
    let theirs = w.call(&outsider, "deliverable_provider_link", json!({ "url": format!("https://docs.google.com/spreadsheets/d/{SHEET_ID}/edit") })).await.unwrap();
    assert_eq!(theirs["connection"], "not_connected", "{theirs}");
    assert_eq!(w.google.seen().len(), asked, "nothing asked of Google for it");
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_decks_edits_push_though_slides_names_no_revision_and_the_next_pull_reads_it_again_once() {
    let mut w = world("dl4b-deck-push").await;
    w.google.put(DECK_ID, "Launch", GOOGLE_SLIDES, PPTX, deck("Ship in May"));
    let agent = w.agent.clone();
    let (deck_id, _) = w.linked_and_pulled(&format!("https://docs.google.com/presentation/d/{DECK_ID}/edit")).await;
    let shape = |expect: &str, new: &str| json!([{ "op": "pptx_replace_text", "slide_index": 0, "shape_index": 1, "expect_text": expect, "new_text": new }]);

    // Pushed: one guarded `update_presentation`, its reply checked; Slides
    // names no revision, so the sync point is not pinned to Pill's write.
    accepted(&mut w, &deck_id, shape("Ship in May", "Ship in June")).await;
    let pushed = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": deck_id, "direction": "push" })).await.unwrap();
    assert_eq!((&pushed["outcome"], &pushed["applied"], &pushed["pinned"]), (&json!("pushed"), &json!(1), &json!(false)), "{pushed}");
    let writes = w.google.writes();
    assert_eq!(writes.iter().map(|s| (s.url.as_str(), s.tool.as_str())).collect::<Vec<_>>(), vec![("https://slidesmcp.googleapis.com/mcp/v1self", "update_presentation")]);
    assert_eq!(writes[0].args["writeControl"], json!({ "requiredRevisionId": "rev-1" }), "guarded all the same");
    assert!(doc_text_of_deck(&w.google.bytes(DECK_ID)).contains("Ship in June"));

    // Read again once, then no more.
    let again = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": deck_id, "direction": "pull" })).await.unwrap();
    assert_eq!(again["outcome"], "pulled", "read again once: {again}");
    let then = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": deck_id, "direction": "pull" })).await.unwrap();
    assert_eq!(then["outcome"], "unchanged", "{then}");

    // A second edit pushes over the copy read again, no false conflict.
    accepted(&mut w, &deck_id, shape("Ship in June", "Ship in July")).await;
    let second = w.call(&agent, "deliverable_provider_sync", json!({ "deliverable": deck_id, "direction": "push" })).await.unwrap();
    assert_eq!((&second["outcome"], &second["applied"]), (&json!("pushed"), &json!(1)), "{second}");
    assert_eq!(w.google.writes().len(), 2);
    assert!(doc_text_of_deck(&w.google.bytes(DECK_ID)).contains("Ship in July"));
    w.hub.stop().await;
}

/// A deck's text, as `pill_office` reads it.
fn doc_text_of_deck(bytes: &[u8]) -> String {
    pill_office::text_corpus(bytes).unwrap().into_iter().map(|p| p.text).collect::<Vec<_>>().join("\n")
}

/// A document linked again with an `outcome` is linked to it when it has
/// none; linked again with another, it is refused and keeps its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_document_linked_again_takes_an_outcome_once_and_never_moves_by_its_link() {
    let mut w = world("dl4-link-outcome").await;
    let agent = w.agent.clone();
    let docs = w.docs.clone();
    let out_a = w.member.created("outcome.create", json!({ "project": docs, "title": "Launch" }));
    let out_b = w.member.created("outcome.create", json!({ "project": docs, "title": "Retro" }));
    let url = "https://www.notion.so/acme/Launch-plan-0123456789abcdef0123456789abcdef";
    let first = w.call(&agent, "deliverable_provider_link", json!({ "url": url })).await.unwrap();
    let id = first["deliverable"].as_str().unwrap().to_owned();
    assert_eq!((&first["created"], w.deliverable(&id).await.outcome), (&json!(true), None), "{first}");

    let linked = w.call(&agent, "deliverable_provider_link", json!({ "url": url, "outcome": out_a })).await.unwrap();
    assert_eq!((&linked["deliverable"], &linked["created"]), (&json!(id), &json!(false)), "{linked}");
    assert_eq!(w.deliverable(&id).await.outcome.map(|o| o.to_string()), Some(out_a.clone()));

    let refused = w.call(&agent, "deliverable_provider_link", json!({ "url": url, "outcome": out_b })).await.unwrap_err();
    assert_eq!(refused["code"], "refused", "{refused}");
    assert!(refused["message"].as_str().unwrap().contains("`deliverable_register` with `deliverable`"), "{refused}");
    assert_eq!(w.deliverable(&id).await.outcome.map(|o| o.to_string()), Some(out_a));
    w.hub.stop().await;
}
