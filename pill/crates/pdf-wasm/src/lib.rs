//! Pill's PDF editing engine for browser and iOS Web Workers.
//!
//! Darkline's pure-Rust `reader-ops` (github.com/anomalyco/darkline, MIT OR
//! Apache-2.0) compiled for `wasm32-unknown-unknown` as plain single-threaded
//! WebAssembly: no `SharedArrayBuffer`, no atomics or threads, no GPU, so it
//! needs no cross-origin isolation headers. The standard fonts and CMaps are
//! compiled in: nothing is fetched beside the module.
//!
//! Documents cross the boundary as `Uint8Array`s, everything else as JSON-
//! shaped JS values; `CONTRACT.md` is the boundary. Every export throws a plain
//! object `{code, op_index, message}` when it refuses: structured-clone safe,
//! so a Worker can post it back as is. (A panic in the release module traps:
//! the Worker sees a `WebAssembly.RuntimeError` and should start a fresh
//! instance.)
//!
//! [`api`] holds the same calls as plain Rust over JSON strings, for native
//! tests and non-JS hosts.

pub mod api;
mod fields;
mod marks;

use wasm_bindgen::prelude::*;

fn js(json: Result<String, String>) -> Result<JsValue, JsValue> {
    match json {
        Ok(s) => js_sys::JSON::parse(&s),
        Err(e) => Err(thrown(e)),
    }
}

fn thrown(e: String) -> JsValue {
    js_sys::JSON::parse(&e).unwrap_or_else(|_| JsValue::from_str(&e))
}

/// The engine's version (the crate's).
#[wasm_bindgen]
pub fn engine_version() -> String {
    api::VERSION.to_string()
}

/// Inspect a PDF: pages (displayed size and turn), form fields, annotations,
/// whether it is encrypted or signed, and whether Pill may edit it.
#[wasm_bindgen]
pub fn inspect_pdf(bytes: &[u8]) -> Result<JsValue, JsValue> {
    js(api::inspect_pdf_json(bytes))
}

/// Apply operations (`{"ops": [...], "date"?, "author"?}` or a bare array) in
/// order and save once: `{bytes: Uint8Array, mode, reason, page_count,
/// applied, removes_data}`.
#[wasm_bindgen]
pub fn apply_pdf_ops(bytes: &[u8], ops_json: &str) -> Result<JsValue, JsValue> {
    let (out, outcome) = api::apply_pdf_ops_json(bytes, ops_json).map_err(thrown)?;
    let value = js_sys::JSON::parse(&outcome)?;
    let array = js_sys::Uint8Array::from(out.as_slice());
    js_sys::Reflect::set(&value, &JsValue::from_str("bytes"), &array)?;
    Ok(value)
}

/// What changed between two revisions: pages paired, and each change with its
/// words and place on either side.
#[wasm_bindgen]
pub fn diff_pdfs(before: &[u8], after: &[u8]) -> Result<JsValue, JsValue> {
    js(api::diff_pdfs_json(before, after))
}

/// The files of the faces stamps are drawn in (Liberation, Carlito and Caladea,
/// their publishers' TTFs unmodified but zlib-compressed: assets/stamp-fonts):
/// what the page fetches and hands to [`add_bundled_font`] before the first
/// stamp. A native build has `reader-ops`' own copies compiled in, by the same
/// names.
#[wasm_bindgen]
pub fn bundled_font_files() -> Vec<String> {
    reader_ops::edit::text::BUNDLED_FILES
        .iter()
        .flatten()
        .map(|f| f.to_string())
        .collect()
}

/// One bundled face's file as fetched (`file` one of [`bundled_font_files`]):
/// true once every one is in. Stamps refuse until then (the browser's build
/// has no system fonts to draw their words in).
#[wasm_bindgen]
pub fn add_bundled_font(file: &str, packed: Vec<u8>) -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        reader_ops::edit::text::add_bundled(file, packed)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (file, packed);
        true
    }
}

/// Whether every bundled face is in (always, natively).
#[wasm_bindgen]
pub fn bundled_fonts_ready() -> bool {
    reader_ops::edit::text::bundled_ready()
}
