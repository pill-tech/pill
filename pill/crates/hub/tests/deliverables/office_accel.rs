//! Native Office acceleration end to end through a hub (PO-2A):
//! `deliverable_inspect` reads a package once and keeps its inspection by
//! its content (a second call, or the same bytes under another revision,
//! read back, never re-parsed); a large workbook inspects with its range
//! and recalculation metadata; a preview of a slide, page or sheet is
//! drawn on demand when the member's app streams it
//! (`files.stream_ticket`, `derived_asset`), kept as the revision's, and
//! reused for the same bytes; a package with a DTD, an encrypted one, a
//! key of another kind or past the end is refused, opaquely, with nothing
//! kept; and forgetting a revision lets every asset derived from it go.
//!
//! Run with `cargo test -p pill-hub --test deliverables office_accel::`.

use crate::common;

use std::io::{Cursor, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use common::{Client, Scratch};
use pill_hub::attachments::{keep_upload, Stores};
use pill_hub::derived_assets::DerivedAssetCache;
use pill_hub::office_accel::{self, PreviewKey, INSPECT_KEY};
use pill_proto::ThreadId;
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const XLSX: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
const DOCX: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
const PPTX: &str = "application/vnd.openxmlformats-officedocument.presentationml.presentation";
const NO_ASSET: &str = "no derived asset is kept under that key";

// ------------------------------------------------------------- packages

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const DECL: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;

fn zip_of(parts: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in parts {
        w.start_file(name.as_str(), zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn parts_of(zip: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip)).unwrap();
    (0..archive.len())
        .map(|i| {
            let mut file = archive.by_index(i).unwrap();
            let mut data = Vec::new();
            file.read_to_end(&mut data).unwrap();
            (file.name().unwrap().into_owned(), data)
        })
        .collect()
}

/// A one-sheet workbook (`Sales`) with `sheet_data` and `calc_pr`.
fn workbook_with(sheet_data: &str, calc_pr: &str) -> Vec<u8> {
    let parts: Vec<(&str, String)> = vec![
        (
            "[Content_Types].xml",
            format!(r#"{DECL}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/></Types>"#),
        ),
        ("_rels/.rels", format!(r#"{DECL}<Relationships xmlns="{PKG_REL}"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#)),
        ("xl/workbook.xml", format!(r#"{DECL}<workbook xmlns="{MAIN}" xmlns:r="{REL}"><sheets><sheet name="Sales" sheetId="1" r:id="rId1"/></sheets>{calc_pr}</workbook>"#)),
        ("xl/_rels/workbook.xml.rels", format!(r#"{DECL}<Relationships xmlns="{PKG_REL}"><Relationship Id="rId1" Type="{REL}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId3" Type="{REL}/styles" Target="styles.xml"/></Relationships>"#)),
        ("xl/worksheets/sheet1.xml", format!(r#"{DECL}<worksheet xmlns="{MAIN}"><sheetData>{sheet_data}</sheetData></worksheet>"#)),
        ("xl/styles.xml", format!(r#"{DECL}<styleSheet xmlns="{MAIN}"><cellXfs count="1"><xf numFmtId="0"/></cellXfs></styleSheet>"#)),
    ];
    zip_of(&parts.into_iter().map(|(name, data)| (name.to_owned(), data.into_bytes())).collect::<Vec<_>>())
}

/// A small workbook a recalculation has things to say of.
fn forecast() -> Vec<u8> {
    workbook_with(
        r#"<row r="1"><c r="A1" t="inlineStr"><is><t>Region &lt;Q3&gt; &amp; "co"</t></is></c><c r="B1" t="inlineStr"><is><t>Amount</t></is></c><c r="C1"><f>NOW()</f></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>North</t></is></c><c r="B2"><v>100</v></c><c r="C2"><f t="shared" ref="C2:C3" si="0">B2*2</f><v>200</v></c></row><row r="3"><c r="A3" t="inlineStr"><is><t>South</t></is></c><c r="B3"><v>250</v></c><c r="C3"><f t="shared" si="0"/><v>500</v></c><c r="D3" t="e"><f>1/0</f><v>#DIV/0!</v></c></row>"#,
        r#"<calcPr calcId="191029" fullCalcOnLoad="1"/>"#,
    )
}

/// A workbook of `rows` rows: an amount, a rate, and their product by
/// formula.
fn ledger(rows: usize) -> Vec<u8> {
    let mut data = String::with_capacity(rows * 140);
    for r in 1..=rows {
        data.push_str(&format!(r#"<row r="{r}"><c r="A{r}"><v>{r}</v></c><c r="B{r}"><v>{}</v></c><c r="C{r}"><v>{}</v></c><c r="D{r}"><f>B{r}*C{r}</f><v>{}</v></c></row>"#, r % 997, r % 13, (r % 997) * (r % 13)));
    }
    workbook_with(&data, r#"<calcPr calcId="191029"/>"#)
}

/// A workbook of `rows` rows of ten numbers: over 2 million XML nodes from
/// about 48,000 rows, past what the default limits parse.
fn wide(rows: usize) -> Vec<u8> {
    let mut data = String::with_capacity(rows * 260);
    for r in 1..=rows {
        data.push_str(&format!(r#"<row r="{r}">"#));
        for (c, col) in ["A", "B", "C", "D", "E", "F", "G", "H", "I", "J"].iter().enumerate() {
            data.push_str(&format!(r#"<c r="{col}{r}"><v>{}</v></c>"#, (r * 7919 + c * 104_729) % 1_000_003));
        }
        data.push_str("</row>");
    }
    workbook_with(&data, r#"<calcPr calcId="191029"/>"#)
}

/// A package with an SVG that names an external DTD added: kept, listed in
/// the audit, never parsed.
fn with_dtd_image(package: &[u8]) -> Vec<u8> {
    let svg = r#"<?xml version="1.0" encoding="UTF-8" standalone="no"?>
<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd">
<svg xmlns="http://www.w3.org/2000/svg" version="1.1" width="10" height="10"><rect width="10" height="10"/></svg>"#;
    let mut parts: Vec<(String, Vec<u8>)> = parts_of(package)
        .into_iter()
        .map(|(name, data)| {
            if name == "[Content_Types].xml" {
                let types = String::from_utf8(data).unwrap().replace("</Types>", r#"<Override PartName="/xl/media/image9.svg" ContentType="image/svg+xml"/></Types>"#);
                (name, types.into_bytes())
            } else {
                (name, data)
            }
        })
        .collect();
    parts.push(("xl/media/image9.svg".into(), svg.as_bytes().to_vec()));
    zip_of(&parts)
}

fn encrypted() -> Vec<u8> {
    let mut cfb = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    cfb.extend(std::iter::repeat_n(0u8, 512));
    cfb.extend("EncryptedPackage".encode_utf16().flat_map(u16::to_le_bytes));
    cfb.extend(std::iter::repeat_n(0u8, 512));
    cfb
}

fn sha(bytes: &[u8]) -> String {
    pill_proto::sha256_hex(bytes)
}

// ------------------------------------------------------------------ a hub

struct World {
    _scratch: Scratch,
    hub: pill_hub::Hub,
    member: Client,
    docs: String,
    agent: ThreadId,
    address: SocketAddr,
    calls: u64,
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
    let agent = member.created("thread.create", json!({ "project": docs, "title": "Look at the forecast" }));
    let address = hub.clients.as_ref().expect("listening for clients").address();
    World { _scratch: scratch, hub, member, docs, agent: ThreadId::parse(&agent).unwrap(), address, calls: 0 }
}

impl World {
    /// A tool called as the thread: its answer, or its refusal, as JSON.
    async fn call(&mut self, tool: &str, args: Value) -> Result<Value, Value> {
        self.calls += 1;
        let (content, error) = Box::pin(self.hub.tools.call_as_thread(&self.agent, &format!("accel-call-{}", self.calls), tool, args)).await;
        match error {
            None => Ok(serde_json::from_str(&content).unwrap_or(Value::String(content))),
            Some(why) => {
                let refusal = why.split("\nThe input schema of").next().unwrap_or_default();
                Err(serde_json::from_str(refusal).unwrap_or(Value::String(why)))
            }
        }
    }

    async fn inspect(&mut self, deliverable: &str, extra: Value) -> Value {
        let mut args = json!({ "deliverable": deliverable });
        if let (Some(args), Value::Object(extra)) = (args.as_object_mut(), extra) {
            args.extend(extra);
        }
        self.call("deliverable_inspect", args).await.unwrap_or_else(|why| panic!("inspected: {why}"))
    }

    /// A kept file registered as a deliverable, its first revision the
    /// kept file itself: its id and revision.
    fn register(&mut self, bytes: &[u8], name: &str, media_type: &str) -> (String, String) {
        let (id, revision, _) = self.register_kept(bytes, name, media_type);
        (id, revision)
    }

    /// [`World::register`], with the kept file's id.
    fn register_kept(&mut self, bytes: &[u8], name: &str, media_type: &str) -> (String, String, pill_proto::AttachmentId) {
        let stores = Stores::under(&self.hub.config.data);
        let kept = keep_upload(&stores, bytes, Some(name), Some(media_type), T0).unwrap();
        let made = self.member.done("deliverable.register", json!({ "project": self.docs, "name": name, "media_type": media_type, "source": { "kind": "artifact", "attachment": kept.id } }));
        let id = made["output"]["deliverable"]["deliverable"].as_str().unwrap().to_owned();
        let first = self.member.done("deliverable.commit_revision", json!({ "deliverable": id, "content_ref": { "kind": "attachment", "attachment": kept.id }, "sha256": kept.sha256, "byte_size": kept.size, "summary": "As it was" }));
        (id, first["output"]["deliverable"]["revision"].as_str().unwrap().to_owned(), kept.id)
    }

    fn cache(&self) -> Arc<DerivedAssetCache> {
        self.hub.way.derived_assets().expect("the derived asset cache").clone()
    }

    /// The member's ticket for a derived asset, or its refusal's words.
    fn ticket(&mut self, revision: &str, asset_key: &str) -> Result<Value, String> {
        self.member.try_get("read", json!({ "name": "files.stream_ticket", "args": { "target": { "kind": "derived_asset", "asset_key": asset_key, "revision": revision } } })).map_err(|refused| refused.to_string())
    }

    /// A derived asset streamed: its head (lower case) and body.
    fn streamed(&mut self, revision: &str, asset_key: &str) -> (Value, String, Vec<u8>) {
        let ticket = self.ticket(revision, asset_key).unwrap_or_else(|why| panic!("a ticket for {asset_key}: {why}"));
        let (head, body) = http(self.address, ticket["url_path"].as_str().unwrap());
        (ticket, head, body)
    }
}

/// What the clients' address answers a GET of `path`.
fn http(address: SocketAddr, path: &str) -> (String, Vec<u8>) {
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(5)).expect("the clients' address");
    stream.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    stream.write_all(format!("GET {path} HTTP/1.1\r\nhost: hub\r\norigin: https://app.pill.link\r\nconnection: close\r\n\r\n").as_bytes()).unwrap();
    let mut all = Vec::new();
    let _ = stream.read_to_end(&mut all);
    let end = all.windows(4).position(|w| w == b"\r\n\r\n").expect("a head");
    (String::from_utf8_lossy(&all[..end]).to_ascii_lowercase(), all[end + 4..].to_vec())
}

fn has(head: &str, line: &str) -> bool {
    head.split("\r\n").any(|l| l == line)
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(work).await.unwrap()
}

// -------------------------------------------------------------------- tests

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_inspection_is_kept_by_content_and_read_back_across_calls_and_revisions() {
    let mut w = world("accel-inspect-cache").await;
    let book = forecast();
    let (plan, r1) = w.register(&book, "plan.xlsx", XLSX);

    let first = w.inspect(&plan, json!({})).await;
    assert_eq!((&first["kind"], &first["matches_head"]), (&json!("xlsx"), &json!(true)), "{first}");
    assert_eq!(first["acceleration"]["cached"], json!(false), "{first}");
    assert_eq!(first["acceleration"]["large_file_mode"], json!(false), "{first}");
    // The summary is pill-office's own, every field as before.
    assert_eq!(first["summary"], serde_json::to_value(pill_office::inspect_xlsx(&book).unwrap()).unwrap());
    for field in ["recommended_tier", "audit", "sha256", "byte_size", "head_revision"] {
        assert!(first.get(field).is_some_and(|v| !v.is_null()), "{field}: {first}");
    }
    // Recalculation metadata.
    let recalc = &first["recalc"];
    assert_eq!((&recalc["calc_id"], &recalc["full_calc_on_load"], &recalc["has_calc_chain"]), (&json!("191029"), &json!(true), &json!(false)), "{recalc}");
    assert_eq!((&recalc["total_formulas"], &recalc["uncached_formulas"], &recalc["volatile_formulas"]), (&json!(4), &json!(1), &json!(1)), "{recalc}");
    assert_eq!((&recalc["shared_formula_groups"], &recalc["shared_formula_cells"], &recalc["error_cells"]), (&json!(1), &json!(2), &json!(1)), "{recalc}");
    assert_eq!(recalc["needs_recalc"], json!(true));
    assert_eq!(recalc["recalc_reasons"], json!(["full_calc_on_load", "uncached_formulas", "volatile_formulas", "missing_calc_chain"]));
    // Previews there to stream: the cover and the one sheet, of r1.
    assert_eq!(first["acceleration"]["derived_thumbnails"], json!([{ "revision": r1, "asset_key": "office-thumb.png" }, { "revision": r1, "asset_key": "office-sheet-0.png" }]), "{first}");
    let cache = w.cache();
    let kept = blocking({
        let (cache, r1) = (cache.clone(), r1.clone());
        move || cache.get(&r1, INSPECT_KEY)
    })
    .await
    .expect("kept as r1's");
    assert_eq!((kept.media_type.as_str(), kept.source_sha256.as_deref()), ("application/json", Some(sha(&book).as_str())));

    // Again: read back, the same.
    let second = w.inspect(&plan, json!({})).await;
    assert_eq!(second["acceleration"]["cached"], json!(true), "{second}");
    for field in ["kind", "audit", "summary", "recalc", "recommended_tier", "sha256"] {
        assert_eq!(second[field], first[field], "{field}");
    }

    // The same bytes as another deliverable's revision: read back at once,
    // and kept as that revision's too.
    let (copy, r2) = w.register(&book, "copy.xlsx", XLSX);
    let third = w.inspect(&copy, json!({ "range": "B2:C3" })).await;
    assert_eq!(third["acceleration"]["cached"], json!(true), "{third}");
    assert_eq!((&third["summary"], &third["recalc"], &third["audit"]), (&first["summary"], &first["recalc"], &first["audit"]));
    assert_eq!(third["range"]["cells"][1]["value"], json!({ "type": "number", "value": 200.0 }), "{third}");
    assert!(blocking({
        let cache = cache.clone();
        move || cache.get(&r2, INSPECT_KEY)
    })
    .await
    .is_some());

    // A cached inspection that no longer reads back is made again.
    let asset = blocking({
        let (cache, r1) = (cache.clone(), r1.clone());
        move || cache.get(&r1, INSPECT_KEY).unwrap()
    })
    .await;
    std::fs::write(cache.object_path(&asset), b"{ not json").unwrap();
    let again = blocking({
        let (cache, book) = (cache.clone(), book.clone());
        move || office_accel::inspect_cached(Some(&cache), Some(r1.as_str()), true, &book).unwrap()
    })
    .await;
    assert!(!again.cache_hit, "remade");
    assert_eq!(serde_json::to_value(&again.inspection.recalc).unwrap(), first["recalc"]);
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_large_workbook_inspects_with_its_range_and_recalculation_metadata() {
    let mut w = world("accel-large").await;
    let rows = 25_000;
    let book = ledger(rows);
    let (ledger_id, _) = w.register(&book, "ledger.xlsx", XLSX);
    let seen = w.inspect(&ledger_id, json!({ "sheet": "Sales", "range": format!("A{rows}:D{rows}") })).await;
    assert_eq!(seen["summary"]["sheets"][0]["row_count"], json!(rows), "{}", seen["summary"]);
    assert_eq!(seen["summary"]["total_formula_count"], json!(rows));
    let recalc = &seen["recalc"];
    assert_eq!((&recalc["total_formulas"], &recalc["uncached_formulas"], &recalc["volatile_formulas"]), (&json!(rows), &json!(0), &json!(0)), "{recalc}");
    assert_eq!(recalc["recalc_reasons"], json!(["missing_calc_chain"]));
    let cells = seen["range"]["cells"].as_array().unwrap();
    assert_eq!(cells.len(), 4);
    assert_eq!(cells[3]["formula"], json!(format!("B{rows}*C{rows}")));
    assert_eq!(cells[0]["value"], json!({ "type": "number", "value": rows as f64 }));
    // Read back the second time, its range still read.
    let again = w.inspect(&ledger_id, json!({ "range": "D2" })).await;
    assert_eq!((&again["acceleration"]["cached"], &again["range"]["cells"][0]["value"]), (&json!(true), &json!({ "type": "number", "value": 4.0 })), "{again}");
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn previews_are_drawn_on_demand_streamed_immutable_and_reused_for_the_same_bytes() {
    let mut w = world("accel-previews").await;
    let cache = w.cache();
    for (bytes, name, media_type, keys) in [
        (forecast(), "plan.xlsx", XLSX, vec!["office-thumb.png", "office-sheet-0.png"]),
        (pill_office::blank_docx(), "memo.docx", DOCX, vec!["office-thumb.png", "office-page-0.png"]),
        (pill_office::blank_pptx(), "deck.pptx", PPTX, vec!["office-thumb.png", "office-slide-0.png"]),
    ] {
        let (id, revision) = w.register(&bytes, name, media_type);
        let listed = w.inspect(&id, json!({})).await["acceleration"]["derived_thumbnails"].clone();
        let listed_keys: Vec<&str> = listed.as_array().unwrap().iter().map(|t| t["asset_key"].as_str().unwrap()).collect();
        assert_eq!(listed_keys, keys, "{name}");
        for key in keys {
            let (ticket, head, body) = w.streamed(&revision, key);
            assert!(head.starts_with("http/1.1 200 "), "{name} {key}: {head}");
            assert!(has(&head, "content-type: image/png") && has(&head, "cache-control: private, max-age=3600, immutable"), "{name} {key}: {head}");
            assert!(body.starts_with(b"\x89PNG\r\n\x1a\n") && body.len() > 200, "{name} {key}: a PNG of {} bytes", body.len());
            let etag = format!("\"sha256:{}\"", sha(&body));
            assert_eq!(ticket["etag"], json!(etag), "{name} {key}");
            assert!(has(&head, &format!("etag: {etag}")), "{head}");
            assert_eq!(ticket["media_type"], json!("image/png"));
            let kept = blocking({
                let (cache, revision, key) = (cache.clone(), revision.clone(), key.to_owned());
                move || cache.get(&revision, &key)
            })
            .await
            .expect("kept as the revision's");
            assert_eq!(kept.source_sha256.as_deref(), Some(sha(&bytes).as_str()));
            // Again: the one kept.
            let (_, _, again) = w.streamed(&revision, key);
            assert_eq!(again, body, "{name} {key}");
        }
    }

    // The same bytes under another revision: the picture kept for them is
    // reused, never drawn again (a stand-in kept for them is what streams).
    let book = ledger(3);
    let stand_in = b"\x89PNG\r\n\x1a\nkept-for-the-same-bytes".to_vec();
    blocking({
        let (cache, source, stand_in) = (cache.clone(), sha(&book), stand_in.clone());
        move || cache.put_for_source("rev_elsewhere", "office-sheet-0.png", &source, "image/png", "x.png", &stand_in).unwrap()
    })
    .await;
    let (_, r2) = w.register(&book, "copy.xlsx", XLSX);
    let (_, head, body) = w.streamed(&r2, "office-sheet-0.png");
    assert!(head.starts_with("http/1.1 200 "), "{head}");
    assert_eq!(body, stand_in, "reused for the same bytes");
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn previews_are_refused_opaquely_with_nothing_kept_for_what_is_never_drawn() {
    let mut w = world("accel-refusals").await;
    let cache = w.cache();
    let entries = |cache: &Arc<DerivedAssetCache>| cache.len();

    // A DTD anywhere in the package: inspected, never previewed.
    let dtd = with_dtd_image(&forecast());
    let (dtd_id, dtd_rev) = w.register(&dtd, "dtd.xlsx", XLSX);
    let seen = w.inspect(&dtd_id, json!({})).await;
    assert_eq!(seen["acceleration"]["derived_thumbnails"], json!([]), "{seen}");
    assert!(seen["warning"].as_str().is_some_and(|w| w.contains("DTD")), "{seen}");
    let before = entries(&cache);
    for key in ["office-thumb.png", "office-sheet-0.png"] {
        assert!(w.ticket(&dtd_rev, key).unwrap_err().contains(NO_ASSET), "{key}");
    }
    assert_eq!(entries(&cache), before, "nothing kept");
    assert!(office_accel::render_thumbnail(&dtd, PreviewKey::Cover).unwrap_err().contains("DTD"));

    // Encrypted: described, never previewed.
    let locked = encrypted();
    let (locked_id, locked_rev) = w.register(&locked, "locked.xlsx", XLSX);
    let seen = w.inspect(&locked_id, json!({})).await;
    assert_eq!((&seen["audit"]["is_encrypted"], &seen["summary"], &seen["acceleration"]["derived_thumbnails"]), (&json!(true), &Value::Null, &json!([])), "{seen}");
    assert!(seen.get("recalc").is_none(), "{seen}");
    let before = entries(&cache);
    assert!(w.ticket(&locked_rev, "office-thumb.png").unwrap_err().contains(NO_ASSET));
    assert_eq!(entries(&cache), before);

    // Another kind's key, an index past the end, a key that is no preview,
    // a revision that is not one: refused alike, nothing kept.
    let (_, r1) = w.register(&forecast(), "plan.xlsx", XLSX);
    let live = format!("live-{}", sha(&forecast()));
    let before = entries(&cache);
    let mut said = Vec::new();
    for (revision, key) in [
        (r1.as_str(), "office-slide-0.png"),
        (r1.as_str(), "office-page-0.png"),
        (r1.as_str(), "office-sheet-1.png"),
        (r1.as_str(), "office-sheet-499.png"),
        (r1.as_str(), "office-sheet-500.png"),
        (r1.as_str(), "office-sheet-01.png"),
        (r1.as_str(), "thumb.png"),
        (r1.as_str(), "../office-thumb.png"),
        ("rev_01JD0000000000000000000001", "office-thumb.png"),
        (live.as_str(), "office-thumb.png"),
    ] {
        said.push(w.ticket(revision, key).unwrap_err());
    }
    assert!(said.iter().all(|why| why.contains(NO_ASSET)), "{said:?}");
    assert_eq!(entries(&cache), before, "nothing kept for a refused preview");
    assert!(office_accel::render_thumbnail(&forecast(), PreviewKey::Slide(0)).unwrap_err().contains("another kind"));
    assert!(office_accel::render_thumbnail(&pill_office::blank_pptx(), PreviewKey::Slide(1)).unwrap_err().contains("no preview 2"));
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn forgetting_a_revision_lets_every_asset_derived_from_it_go_and_a_providers_live_bytes_are_never_kept() {
    let mut w = world("accel-forget").await;
    let cache = w.cache();
    let book = forecast();
    let (plan, r1) = w.register(&book, "plan.xlsx", XLSX);
    w.inspect(&plan, json!({})).await;
    for key in ["office-thumb.png", "office-sheet-0.png"] {
        w.streamed(&r1, key);
    }
    let source = sha(&book);
    let held = blocking({
        let (cache, r1) = (cache.clone(), r1.clone());
        move || [INSPECT_KEY, "office-thumb.png", "office-sheet-0.png"].iter().all(|key| cache.get(&r1, key).is_some())
    })
    .await;
    assert!(held, "the inspection and both previews kept as r1's");
    let payloads = std::fs::read_dir(cache.objects_dir()).unwrap().count();
    // The cover is sheet 0's picture: one payload for both.
    assert_eq!(payloads, 2, "the inspection and one picture");

    // What a provider's purge does (DL-4): the revision forgotten.
    let forgotten = blocking({
        let (cache, r1) = (cache.clone(), r1.clone());
        move || cache.forget_revisions(&[r1].into_iter().collect())
    })
    .await;
    assert_eq!(forgotten, 3);
    let gone = blocking({
        let (cache, source) = (cache.clone(), source.clone());
        move || [INSPECT_KEY, "office-thumb.png", "office-sheet-0.png"].iter().all(|key| cache.get_by_source(&source, key).is_none())
    })
    .await;
    assert!(gone, "nothing derived from the bytes is left anywhere");
    assert_eq!(std::fs::read_dir(cache.objects_dir()).unwrap().count(), 0, "every payload let go");
    assert!(cache.is_empty());
    // Forgotten: nothing is kept as r1's again, even drawn anew.
    assert!(w.ticket(&r1, "office-thumb.png").unwrap_err().contains(NO_ASSET));
    assert!(cache.is_empty(), "nothing left behind");

    // Bytes no revision names: kept as their own where allowed, and for a
    // provider's document (not allowed) never.
    let not_kept = blocking({
        let (cache, book) = (cache.clone(), book.clone());
        move || office_accel::inspect_cached(Some(&cache), None, false, &book).unwrap()
    })
    .await;
    assert!(!not_kept.cache_hit && cache.is_empty(), "a provider's live bytes are never kept");
    let live = blocking({
        let (cache, book) = (cache.clone(), book.clone());
        move || office_accel::inspect_cached(Some(&cache), None, true, &book).unwrap()
    })
    .await;
    assert!(!live.cache_hit);
    let kept = blocking({
        let cache = cache.clone();
        move || cache.get(&format!("live-{source}"), INSPECT_KEY)
    })
    .await;
    assert!(kept.is_some(), "a machine's file as it is now, by its hash");
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_workbook_past_the_default_limits_is_read_in_large_file_mode_and_said_inspect_only() {
    let mut w = world("accel-large-file-mode").await;
    // 520,000 cells parsed by an unoptimised build, beside a loaded test
    // run, can outlast the hub's own read deadline (27 s): not what this
    // tests.
    w.hub.tools.set_read_deadline(Duration::from_secs(120));
    let book = wide(52_000);
    assert!(pill_office::inspect_xlsx(&book).is_err(), "the premise: past the default limits");
    let (id, _) = w.register(&book, "wide.xlsx", XLSX);
    let seen = w.inspect(&id, json!({ "range": "J52000" })).await;
    assert_eq!(seen["acceleration"]["large_file_mode"], json!(true), "{}", seen["acceleration"]);
    assert_eq!(seen["recommended_tier"], json!("collabora_preferred"));
    assert_eq!(seen["audit"]["oversized_xml_parts"], json!(["xl/worksheets/sheet1.xml"]));
    assert_eq!(seen["summary"]["sheets"][0]["cell_count"], json!(520_000));
    assert!(seen["warning"].as_str().is_some_and(|w| w.contains("large-file mode")), "{seen}");
    assert_eq!(seen["range"]["cells"][0]["value"]["type"], json!("number"), "{}", seen["range"]);
    // A small workbook says none of it.
    let (small, _) = w.register(&forecast(), "plan.xlsx", XLSX);
    let seen = w.inspect(&small, json!({})).await;
    assert_eq!(seen["acceleration"]["large_file_mode"], json!(false), "{seen}");
    assert_eq!(seen["recommended_tier"], json!(pill_office::audit_package(&forecast()).unwrap().recommended_tier), "as the audit says it: {seen}");
    assert!(seen["warning"].as_str().is_none_or(|w| !w.contains("large-file")), "{seen}");
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_preview_is_reused_without_reading_the_bytes_and_never_for_a_revision_whose_bytes_are_gone() {
    let mut w = world("accel-alias").await;
    let cache = w.cache();
    let book = forecast();
    let (_, r1) = w.register(&book, "plan.xlsx", XLSX);
    let (_, _, first) = w.streamed(&r1, "office-sheet-0.png");

    // The same bytes, kept again: reused, never drawn (the picture kept
    // for them is what streams).
    let (_, r2) = w.register(&book, "copy.xlsx", XLSX);
    let (_, head, again) = w.streamed(&r2, "office-sheet-0.png");
    assert!(head.starts_with("http/1.1 200 "), "{head}");
    assert_eq!(again, first);
    let aliased = blocking({
        let (cache, r2) = (cache.clone(), r2.clone());
        move || cache.get(&r2, "office-sheet-0.png")
    })
    .await
    .expect("kept as r2's");
    assert_eq!(aliased.source_sha256.as_deref(), Some(sha(&book).as_str()));

    // The same bytes, their kept file let go of: no preview, whatever is
    // kept for the same bytes elsewhere, and nothing kept for it.
    let (_, r3, attachment) = w.register_kept(&book, "gone.xlsx", XLSX);
    pill_hub::attachments::forget(&Stores::under(&w.hub.config.data).uploads, &attachment);
    let before = cache.len();
    assert!(w.ticket(&r3, "office-sheet-0.png").unwrap_err().contains(NO_ASSET));
    assert!(w.ticket(&r3, "office-thumb.png").unwrap_err().contains(NO_ASSET));
    assert_eq!(cache.len(), before);

    // A preview drawn cold keeps the inspection it was drawn from beside it.
    let fresh = ledger(5);
    let (_, r4) = w.register(&fresh, "fresh.xlsx", XLSX);
    w.streamed(&r4, "office-thumb.png");
    let inspection = blocking({
        let cache = cache.clone();
        move || cache.get(&r4, INSPECT_KEY)
    })
    .await
    .expect("kept beside the picture");
    assert_eq!(inspection.source_sha256.as_deref(), Some(sha(&fresh).as_str()));
    w.hub.stop().await;
}
