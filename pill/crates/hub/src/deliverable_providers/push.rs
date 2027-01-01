//! Edits made in Pill sent back to a provider (Deliverable Layer DL-4B):
//! never a file diffed to guess what changed, only the typed edits Pill
//! itself recorded (`pill-office-patch/1` inline patches, each a committed
//! revision on one line from the synced copy to the head), replayed as the
//! provider's own requests.
//!
//! - [`pending_chain`]: the revisions since the sync point, each a
//!   committed inline patch on the one before it; anything else (a file
//!   saved whole, a branch, a proposal) blocks the push ([`Blocked`]).
//! - [`check_ops`] and [`edits_of`]: only what Google takes as it is meant
//!   (a Sheet's cell values and formulas, a Doc's paragraph or a deck's
//!   shape text replaced) becomes a [`PushEdit`]; every other op blocks it.
//! - [`check_parts`]: the bytes the edits made change no part of the
//!   package they could not have (a style, a picture, a header).
//! - [`check_replacements`]: a text replaced through `replaceAllText` is
//!   found exactly once, at its turn, in every text the document shows
//!   ([`pill_office::text_corpus`]), so Google replaces that one alone.
//! - [`sheet_requests`], [`replace_requests`], [`verify_replies`]: Google's
//!   requests, sent in one atomic batch, and its replies checked.

use std::collections::HashMap;

use pill_office::{CellRef, CellValue, OfficeChangeSet, OfficePatch, SheetSelector};
use pill_proto::{DeliverableRevision, DeliverableRevisionId, RevisionContentRef, RevisionState};
use serde_json::{json, Value};

use super::{ProviderDocKind, ProviderError};
use crate::deliverables::{PATCH_CHAIN_MOST, PATCH_FORMAT};
use crate::tool_args::clipped_plain;

/// One edit a push sends.
#[derive(Clone, Debug, PartialEq)]
pub enum PushEdit {
    /// A cell set or cleared, on the sheet of this title, by its zero-based
    /// row and column.
    Cell { sheet: String, row: u32, col: u32, input: CellInput },
    /// A text found exactly once in the document replaced by another.
    Replace { before: String, after: String },
}

/// What a cell is set to: Google's `ExtendedValue`, or nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum CellInput {
    Text(String),
    Number(f64),
    Bool(bool),
    /// A formula, with its leading `=`.
    Formula(String),
    Clear,
}

/// A sheet of the synced workbook: its stable `sheetId` there, its title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetName {
    pub sheet_id: u32,
    pub name: String,
}

/// One revision's typed edits, in the order they were made.
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    pub revision: DeliverableRevisionId,
    pub patches: Vec<OfficePatch>,
}

/// Why the edits since the last pull cannot be pushed: in a few words
/// ([`Blocked::words`], what a screen shows) or in full
/// ([`Blocked::error`], what a refused push says).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Blocked {
    /// A revision holds a whole file (a save from an editor), not typed
    /// edits.
    WholeFile { revision: DeliverableRevisionId },
    /// A revision's op is none Google takes as it is meant.
    Unsupported { revision: DeliverableRevisionId, op: String },
    /// A revision is not on one line from the sync point (a merge, a
    /// patch against another revision, one unreadable).
    Lineage { revision: DeliverableRevisionId, why: String },
    /// More revisions than are replayed.
    TooMany,
    /// No synced copy on the head's line.
    NoBase,
}

impl Blocked {
    pub fn words(&self) -> String {
        match self {
            Blocked::WholeFile { .. } => "Whole-file save".into(),
            Blocked::Unsupported { op, .. } => format!("Unsupported edit: {op}"),
            Blocked::Lineage { .. } => "Branched history".into(),
            Blocked::TooMany => "Too many edits".into(),
            Blocked::NoBase => "No synced base".into(),
        }
    }

    pub fn error(&self) -> ProviderError {
        let tail = "make the change in Google, then Pull latest";
        ProviderError::Unsupported(match self {
            Blocked::WholeFile { revision } => format!("revision {revision} saves the whole file, not typed edits: Google is sent typed edits alone, so nothing was pushed. {tail}"),
            Blocked::Unsupported { revision, op } => format!("revision {revision} holds `{op}`, which Google can't be sent as it was meant: nothing was pushed. {tail}"),
            Blocked::Lineage { revision, why } => format!("revision {revision} {why}: only one line of typed edits from the last pull is pushed, and nothing was. {tail}"),
            Blocked::TooMany => format!("more than {PATCH_CHAIN_MOST} revisions were made since the last pull: nothing was pushed. {tail}"),
            Blocked::NoBase => "the head is not on the line of the copy last pulled: Pull latest first".into(),
        })
    }
}

/// An op's name as a patch says it (`xlsx_set_cell_style`).
pub fn op_name(patch: &OfficePatch) -> String {
    serde_json::to_value(patch).ok().and_then(|v| v.get("op").and_then(Value::as_str).map(str::to_owned)).unwrap_or_else(|| "unknown".into())
}

/// The revisions strictly after `synced` up to `head`, oldest first, each
/// a committed inline patch whose base is the one before it, as `find`
/// reads them; or why not.
pub fn pending_chain(head: &DeliverableRevision, synced: &DeliverableRevision, mut find: impl FnMut(&DeliverableRevisionId) -> Option<DeliverableRevision>) -> Result<Vec<Pending>, Blocked> {
    let mut chain = Vec::new();
    let mut at = head.clone();
    while at.id != synced.id {
        if chain.len() >= PATCH_CHAIN_MOST {
            return Err(Blocked::TooMany);
        }
        let lineage = |why: &str| Blocked::Lineage { revision: at.id.clone(), why: why.to_owned() };
        if at.state != RevisionState::Committed {
            return Err(lineage("is not committed"));
        }
        let RevisionContentRef::InlinePatch { patch_json } = &at.content_ref else {
            return Err(Blocked::WholeFile { revision: at.id.clone() });
        };
        let [parent] = at.parents.as_slice() else { return Err(lineage("has more than one parent")) };
        let spec: Value = serde_json::from_str(patch_json).map_err(|_| lineage("holds an inline patch that does not read"))?;
        if spec["format"] != PATCH_FORMAT {
            return Err(lineage("holds an inline patch of another format"));
        }
        // The hub writes both base fields on every inline patch: one without
        // them is none of its own, and never replayed to a provider.
        match spec.get("base_revision").and_then(Value::as_str) {
            Some(base) if base == parent.as_str() => {}
            Some(_) => return Err(lineage("is a patch against another revision than its parent")),
            None => return Err(lineage("names no base revision")),
        }
        let patches: Vec<OfficePatch> = serde_json::from_value(spec["patches"].clone()).map_err(|_| lineage("holds patches that do not read"))?;
        let parent_row = find(parent).ok_or_else(|| lineage("names a parent that is not there"))?;
        if parent_row.deliverable != at.deliverable {
            return Err(lineage("names another deliverable's revision as its parent"));
        }
        match spec.get("base_sha256").and_then(Value::as_str) {
            Some(sha) if sha == parent_row.sha256 => {}
            Some(_) => return Err(lineage("was made on other bytes than its parent's")),
            None => return Err(lineage("names no base bytes")),
        }
        chain.push(Pending { revision: at.id.clone(), patches });
        at = parent_row;
    }
    chain.reverse();
    Ok(chain)
}

/// Whether every op of `pending` is one a push of a `kind` document sends.
pub fn check_ops(kind: ProviderDocKind, pending: &[Pending]) -> Result<(), Blocked> {
    for revision in pending {
        for patch in &revision.patches {
            let ok = matches!(
                (kind, patch),
                (_, OfficePatch::ExpectHash { .. })
                    | (ProviderDocKind::Spreadsheet, OfficePatch::XlsxSetCell { .. } | OfficePatch::XlsxSetCellValue { .. } | OfficePatch::XlsxSetCellFormula { .. } | OfficePatch::XlsxClearCell { .. })
                    | (ProviderDocKind::Document, OfficePatch::DocxReplaceParagraph { track_changes: false, .. })
                    | (ProviderDocKind::Presentation, OfficePatch::PptxReplaceText { .. })
            );
            if !ok {
                return Err(Blocked::Unsupported { revision: revision.revision.clone(), op: op_name(patch) });
            }
        }
    }
    Ok(())
}

/// The edits `pending` make, in order: a cell's sheet named by its title
/// in the synced workbook (`sheets`). Refused (naming the op) for any op
/// Google takes otherwise than meant.
pub fn edits_of(kind: ProviderDocKind, pending: &[Pending], sheets: &[SheetName]) -> Result<Vec<PushEdit>, ProviderError> {
    check_ops(kind, pending).map_err(|blocked| blocked.error())?;
    let mut edits = Vec::new();
    for revision in pending {
        let refuse = |patch: &OfficePatch, why: &str| ProviderError::Unsupported(format!("`{}` in revision {} {why}: nothing was pushed. Make the change in Google, then Pull latest", op_name(patch), revision.revision));
        for patch in &revision.patches {
            let cell = |sheet: &SheetSelector, cell: &str, input: CellInput| -> Result<PushEdit, ProviderError> {
                let title = sheet_title(sheet, sheets).ok_or_else(|| refuse(patch, "names a sheet the copy last pulled does not have"))?;
                let at = CellRef::parse(cell).map_err(|_| refuse(patch, "names no cell"))?;
                Ok(PushEdit::Cell { sheet: title, row: at.row - 1, col: at.col - 1, input })
            };
            let edit = match patch {
                OfficePatch::ExpectHash { .. } => continue,
                OfficePatch::XlsxSetCell { sheet, cell: at, value, formula, .. } => {
                    let input = match (formula.as_deref().map(str::trim).filter(|f| !f.is_empty()), value) {
                        (Some(formula), _) => CellInput::Formula(formula_input(formula).map_err(|why| refuse(patch, why))?),
                        (None, Some(value)) => value_input(value).map_err(|why| refuse(patch, why))?,
                        (None, None) => return Err(refuse(patch, "sets nothing")),
                    };
                    cell(sheet, at, input)?
                }
                OfficePatch::XlsxSetCellValue { sheet, cell: at, value, .. } => cell(sheet, at, value_input(value).map_err(|why| refuse(patch, why))?)?,
                OfficePatch::XlsxSetCellFormula { sheet, cell: at, formula, .. } => cell(sheet, at, CellInput::Formula(formula_input(formula).map_err(|why| refuse(patch, why))?))?,
                OfficePatch::XlsxClearCell { sheet, cell: at, .. } => cell(sheet, at, CellInput::Clear)?,
                OfficePatch::DocxReplaceParagraph { expect_text, new_text, .. } => {
                    if new_text.contains(['\n', '\r', '\u{b}']) {
                        return Err(refuse(patch, "splits a paragraph"));
                    }
                    PushEdit::Replace { before: expect_text.clone(), after: new_text.clone() }
                }
                OfficePatch::PptxReplaceText { expect_text, new_text, .. } => PushEdit::Replace { before: expect_text.clone(), after: new_text.clone() },
                other => return Err(refuse(other, "is not sent to Google")),
            };
            edits.push(edit);
        }
    }
    Ok(edits)
}

/// A sheet's title in the synced workbook, by how an op names it.
fn sheet_title(selector: &SheetSelector, sheets: &[SheetName]) -> Option<String> {
    match selector {
        SheetSelector::Id(id) => sheets.iter().find(|s| s.sheet_id == *id),
        SheetSelector::Name(name) => sheets.iter().find(|s| s.name == *name).or_else(|| sheets.iter().find(|s| s.name.eq_ignore_ascii_case(name))),
        SheetSelector::Index(index) => sheets.get(*index),
    }
    .map(|s| s.name.clone())
}

fn value_input(value: &CellValue) -> Result<CellInput, &'static str> {
    Ok(match value {
        CellValue::Empty => CellInput::Clear,
        CellValue::Number(n) if n.is_finite() => CellInput::Number(*n),
        CellValue::Number(_) => return Err("sets a number that is not finite"),
        CellValue::Text(text) => CellInput::Text(text.clone()),
        CellValue::Bool(b) => CellInput::Bool(*b),
        CellValue::Error(_) => return Err("sets an error value"),
    })
}

/// A formula as Google takes it: with one leading `=`; one naming a
/// function by one of Excel's own prefixes (`_xlfn.`, `_xlws.`, a user
/// function's `_xludf.`, an add-in's `_xll.`) is none Google reads as meant.
fn formula_input(formula: &str) -> Result<String, &'static str> {
    let body = formula.trim();
    let body = body.strip_prefix('=').unwrap_or(body).trim();
    if body.is_empty() {
        return Err("sets an empty formula");
    }
    let lower = body.to_ascii_lowercase();
    if ["_xlfn.", "_xlws.", "_xludf.", "_xll."].iter().any(|prefix| lower.contains(prefix)) {
        return Err("uses a function Google does not read as Excel wrote it (`_xlfn.`, `_xludf.`, `_xll.`)");
    }
    Ok(format!("={body}"))
}

/// The edits to send for `pending`, made on the synced copy's bytes
/// (`synced`) into the head's (`head`): every op one the provider takes
/// ([`edits_of`]), no part changed outside them ([`check_parts`]) and, for
/// a Doc or a deck, every text replaced found exactly once at its turn
/// ([`check_replacements`]). A refusal quotes an entry's name, of any
/// length, as [`clipped_plain`] cuts it. Run on a blocking thread.
pub fn plan(kind: ProviderDocKind, pending: &[Pending], synced: &[u8], head: &[u8]) -> Result<Vec<PushEdit>, ProviderError> {
    let unreadable = |err: pill_office::OfficeError| ProviderError::Unsupported(format!("the copy can't be read as an Office file ({}): nothing was pushed", clipped_plain(&err.to_string())));
    let changes = pill_office::diff_packages(synced, head).map_err(unreadable)?;
    check_parts(kind, &changes)?;
    let sheets: Vec<SheetName> = match kind {
        ProviderDocKind::Spreadsheet => pill_office::inspect_xlsx(synced).map_err(unreadable)?.sheets.into_iter().map(|s| SheetName { sheet_id: s.sheet_id, name: s.name }).collect(),
        _ => Vec::new(),
    };
    let edits = edits_of(kind, pending, &sheets)?;
    if matches!(kind, ProviderDocKind::Document | ProviderDocKind::Presentation) {
        let mut corpus: Vec<String> = pill_office::text_corpus(synced).map_err(unreadable)?.into_iter().map(|p| p.text).collect();
        check_replacements(&mut corpus, &edits)?;
    }
    Ok(edits)
}

/// Whether the parts the edits changed (`changes`, the synced bytes to the
/// head's) are only ones the edits of a `kind` document write: no style,
/// picture, header, comment or any other part changed outside them.
pub fn check_parts(kind: ProviderDocKind, changes: &OfficeChangeSet) -> Result<(), ProviderError> {
    let norm = |name: &String| name.trim_start_matches('/').to_ascii_lowercase();
    let worksheet = |name: &str| name.strip_prefix("xl/worksheets/").is_some_and(|rest| !rest.contains('/') && rest.ends_with(".xml"));
    let slide = |name: &str| name.strip_prefix("ppt/slides/").is_some_and(|rest| !rest.contains('/') && rest.ends_with(".xml"));
    let calc_chain = changes.parts.removed.iter().any(|p| norm(p) == "xl/calcchain.xml");
    let modified_ok = |name: &str| match kind {
        ProviderDocKind::Spreadsheet => worksheet(name) || name == "xl/workbook.xml" || name == "xl/calcchain.xml" || (calc_chain && (name == "[content_types].xml" || name == "xl/_rels/workbook.xml.rels")),
        ProviderDocKind::Document => name == "word/document.xml",
        ProviderDocKind::Presentation => slide(name),
        _ => false,
    };
    let uncovered = |why: &str, part: &str| ProviderError::Unsupported(format!("the copy's {} {why} besides the typed edits, which Google can't be sent: nothing was pushed. Make the change in Google, then Pull latest", clipped_plain(part)));
    if let Some(added) = changes.parts.added.first() {
        return Err(uncovered("was added", added));
    }
    if let Some(removed) = changes.parts.removed.iter().find(|p| !(kind == ProviderDocKind::Spreadsheet && norm(p) == "xl/calcchain.xml")) {
        return Err(uncovered("was removed", removed));
    }
    if let Some(changed) = changes.parts.modified.iter().find(|p| !modified_ok(&norm(p))) {
        return Err(uncovered("changed", changed));
    }
    Ok(())
}

/// Each text replaced is found exactly once, at its turn, in the working
/// `corpus` (every paragraph the document shows, as the copy last pulled
/// holds it): found nowhere, or more than once (in a header, a text box,
/// notes, or put there by an earlier replacement), Google would replace
/// none or every one, so nothing is sent. The corpus is changed as each
/// replacement would change it.
pub fn check_replacements(corpus: &mut [String], edits: &[PushEdit]) -> Result<(), ProviderError> {
    for edit in edits {
        let PushEdit::Replace { before, after } = edit else { continue };
        let said = excerpt(before);
        if before.is_empty() {
            return Err(ProviderError::Unsupported("an edit replaces an empty text: Google can't be sent it, so nothing was pushed. Make the change in Google, then Pull latest".into()));
        }
        if before.contains(['\n', '\r', '\u{b}']) {
            return Err(ProviderError::Unsupported(format!("\"{said}\" spans more than one paragraph: Google can't be sent it, so nothing was pushed. Make the change in Google, then Pull latest")));
        }
        let count: usize = corpus.iter().map(|paragraph| paragraph.matches(before.as_str()).count()).sum();
        if count != 1 {
            let found = if count == 0 { "is not found".to_owned() } else { format!("is found {count} times") };
            return Err(ProviderError::Unsupported(format!(
                "\"{said}\" {found} in the document at its turn, so Google would not replace that one alone: nothing was pushed. Make the change in Google, then Pull latest"
            )));
        }
        if let Some(paragraph) = corpus.iter_mut().find(|paragraph| paragraph.contains(before.as_str())) {
            *paragraph = paragraph.replacen(before.as_str(), after, 1);
        }
    }
    Ok(())
}

fn excerpt(text: &str) -> String {
    let short: String = text.chars().take(60).collect();
    if short.len() < text.len() {
        format!("{short}…")
    } else {
        short
    }
}

/// Google's `ExtendedValue` for a cell set; none for one cleared.
pub fn extended_value(input: &CellInput) -> Option<Value> {
    Some(match input {
        CellInput::Text(text) => json!({ "stringValue": text }),
        CellInput::Number(n) => json!({ "numberValue": n }),
        CellInput::Bool(b) => json!({ "boolValue": b }),
        CellInput::Formula(formula) => json!({ "formulaValue": formula }),
        CellInput::Clear => return None,
    })
}

/// Whether a Google sheet title is one an Excel export cannot keep as it
/// is (over 31 characters, or one of `/?*[]:\\`): the copy's own title is
/// then another, and the two are never matched.
pub fn title_unkept(title: &str) -> bool {
    title.chars().count() > 31 || title.contains(['/', '?', '*', '[', ']', ':', '\\'])
}

/// One `updateCells` request for each cell edit, in order, its sheet by
/// the id Google gives the title now (`sheet_ids`); a sheet gone since the
/// last pull is a conflict, but one whose title the export could not keep
/// (it is never matched, pulled again or not) is not pushed at all. A
/// cleared cell's value is unset (its format kept): `userEnteredValue`
/// named in `fields` and not given.
pub fn sheet_requests(edits: &[PushEdit], sheet_ids: &HashMap<String, i64>) -> Result<Vec<Value>, ProviderError> {
    edits
        .iter()
        .map(|edit| {
            let PushEdit::Cell { sheet, row, col, input } = edit else {
                return Err(ProviderError::Invalid("a Sheet is sent cell edits alone".into()));
            };
            let Some(id) = sheet_ids.get(sheet) else {
                if sheet_ids.keys().any(|title| title_unkept(title)) {
                    return Err(ProviderError::Unsupported("a sheet's title in Google is one an Office file cannot keep (over 31 characters, or `/?*[]:`), so its edits can't be matched to it: nothing was pushed. Make the change in Google, then Pull latest".into()));
                }
                return Err(ProviderError::Conflict { current_version: None });
            };
            let cell = match extended_value(input) {
                Some(value) => json!({ "userEnteredValue": value }),
                None => json!({}),
            };
            Ok(json!({ "updateCells": { "start": { "sheetId": id, "rowIndex": row, "columnIndex": col }, "rows": [{ "values": [cell] }], "fields": "userEnteredValue" } }))
        })
        .collect()
}

/// One `replaceAllText` request for each text replaced, case kept, in
/// order, held to `tab` where a Doc names its one tab.
pub fn replace_requests(edits: &[PushEdit], tab: Option<&str>) -> Result<Vec<Value>, ProviderError> {
    edits
        .iter()
        .map(|edit| {
            let PushEdit::Replace { before, after } = edit else {
                return Err(ProviderError::Invalid("a Doc or a deck is sent text replacements alone".into()));
            };
            let mut request = json!({ "containsText": { "text": before, "matchCase": true }, "replaceText": after });
            if let Some(tab) = tab {
                request["tabsCriteria"] = json!({ "tabIds": [tab] });
            }
            Ok(json!({ "replaceAllText": request }))
        })
        .collect()
}

/// An error a reply carries (`error`, `errors`): a revision Google is no
/// longer at is a conflict (the batch, all or nothing, was not applied);
/// any other leaves what Google did unknown.
fn reply_error(reply: &Value) -> Option<ProviderError> {
    // Each looked at alone: a null `error` never hides the `errors` beside it.
    let error = ["error", "errors"].into_iter().filter_map(|key| reply.get(key)).find(|e| !e.is_null() && e.as_array().is_none_or(|all| !all.is_empty()))?;
    let said = error.to_string().to_ascii_uppercase();
    Some(if said.contains("REVISION") || said.contains("FAILED_PRECONDITION") || said.contains("ABORTED") {
        ProviderError::Conflict { current_version: None }
    } else {
        ProviderError::Unverified("Google answered the edits with an error: Pull latest to see what Google holds before editing again".into())
    })
}

/// A batch answer's replies, at its top or under `content`.
fn replies_of(answer: &Value) -> Option<&Vec<Value>> {
    answer.get("replies").or_else(|| answer.get("content").and_then(|c| c.get("replies"))).and_then(Value::as_array)
}

/// The replies of a batch of `sent` replacements, each having changed
/// exactly one occurrence. An error anywhere in the answer is said as
/// [`reply_error`] says it; warnings and other entries (the tool's own
/// notes beside the API's replies) are passed over; anything else (a
/// replacement's reply missing, none changed, more than one) is
/// [`ProviderError::Unverified`]: Google applied a batch that may not be
/// what Pill meant, and no sync point is kept.
pub fn verify_replies(answer: &Value, sent: usize) -> Result<(), ProviderError> {
    let unverified = |why: String| ProviderError::Unverified(format!("Google applied the edits but {why}: Pull latest to see what Google holds before editing again"));
    if let Some(error) = reply_error(answer).or_else(|| answer.get("content").and_then(reply_error)) {
        return Err(error);
    }
    let Some(replies) = replies_of(answer) else { return Err(unverified("said nothing of what it replaced".into())) };
    if let Some(error) = replies.iter().find_map(reply_error) {
        return Err(error);
    }
    let replaced: Vec<&Value> = replies.iter().filter_map(|reply| reply.get("replaceAllText")).collect();
    if replaced.len() != sent {
        return Err(unverified(format!("answered {} of {sent} replacements", replaced.len())));
    }
    for (at, reply) in replaced.iter().enumerate() {
        // proto3 JSON leaves out a zero: no count is none replaced.
        let changed = reply.get("occurrencesChanged").and_then(|n| n.as_u64().or_else(|| n.as_str().and_then(|s| s.parse().ok()))).unwrap_or(0);
        if changed != 1 {
            return Err(unverified(format!("replaced {changed} occurrences for edit {}", at + 1)));
        }
    }
    Ok(())
}

/// A Sheet's batch answer checked: no error in it, a status (where said)
/// that is no failure, and (where replies are said) one for each request.
pub fn verify_sheet_reply(answer: &Value, sent: usize) -> Result<(), ProviderError> {
    let unverified = |why: String| ProviderError::Unverified(format!("Google took the cell edits but {why}: Pull latest to see what Google holds before editing again"));
    if let Some(error) = reply_error(answer).or_else(|| answer.get("content").and_then(reply_error)) {
        return Err(error);
    }
    let status = answer.get("status").or_else(|| answer.get("content").and_then(|c| c.get("status"))).and_then(Value::as_str).unwrap_or_default().to_ascii_lowercase();
    if status.contains("error") || status.contains("fail") {
        return Err(unverified(format!("said its status was `{status}`")));
    }
    if let Some(replies) = replies_of(answer) {
        if let Some(error) = replies.iter().find_map(reply_error) {
            return Err(error);
        }
        if replies.len() != sent {
            return Err(unverified(format!("answered {} of {sent} cell edits", replies.len())));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rev(id: &str, parents: &[&str], content: RevisionContentRef, sha: &str) -> DeliverableRevision {
        serde_json::from_value(json!({
            "id": id, "deliverable": "del_00000000000000000000000001", "seq": 1, "parents": parents,
            "state": "committed", "content_ref": content, "sha256": sha, "byte_size": 1,
            "summary": "s", "actor": { "kind": "hub" }, "created_at": 1, "rev": 1, "created_rev": 1,
        }))
        .unwrap_or_else(|err| panic!("a revision: {err}"))
    }

    fn rid(n: u8) -> String {
        format!("rev_0000000000000000000000000{}", (b'0' + n) as char)
    }

    fn patch(base: &str, base_sha: &str, patches: Value) -> RevisionContentRef {
        RevisionContentRef::InlinePatch { patch_json: json!({ "format": PATCH_FORMAT, "base_revision": base, "base_sha256": base_sha, "patches": patches }).to_string() }
    }

    fn set_b2(v: f64) -> Value {
        json!([{ "op": "xlsx_set_cell_value", "sheet": { "name": "Sales" }, "cell": "B2", "value": { "type": "number", "value": v } }])
    }

    #[test]
    fn the_chain_since_the_pull_is_committed_inline_patches_on_one_line_alone() {
        let (a, b, c) = ("a".repeat(64), "b".repeat(64), "c".repeat(64));
        let synced = rev(&rid(1), &[], RevisionContentRef::Attachment { attachment: pill_proto::AttachmentId::parse("att_00000000000000000000000001").unwrap() }, &a);
        let one = rev(&rid(2), &[&rid(1)], patch(&rid(1), &a, set_b2(1.0)), &b);
        let two = rev(&rid(3), &[&rid(2)], patch(&rid(2), &b, set_b2(2.0)), &c);
        let all: HashMap<DeliverableRevisionId, DeliverableRevision> = [&synced, &one, &two].into_iter().map(|r| (r.id.clone(), r.clone())).collect();
        let find = |id: &DeliverableRevisionId| all.get(id).cloned();
        let chain = pending_chain(&two, &synced, find).unwrap();
        assert_eq!(chain.iter().map(|p| p.revision.to_string()).collect::<Vec<_>>(), vec![rid(2), rid(3)]);
        assert_eq!(pending_chain(&synced, &synced, find).unwrap(), vec![]);

        // A file saved whole on the line: blocked, said in a few words.
        let saved = rev(&rid(4), &[&rid(3)], RevisionContentRef::Attachment { attachment: pill_proto::AttachmentId::parse("att_00000000000000000000000002").unwrap() }, &a);
        let mut more = all.clone();
        more.insert(saved.id.clone(), saved.clone());
        let blocked = pending_chain(&saved, &synced, |id| more.get(id).cloned()).unwrap_err();
        assert_eq!(blocked.words(), "Whole-file save");
        assert!(matches!(blocked.error(), ProviderError::Unsupported(why) if why.contains(&rid(4))));
        // A patch made on other bytes than its parent's.
        let liar = rev(&rid(5), &[&rid(3)], patch(&rid(3), &a, set_b2(3.0)), &b);
        assert!(matches!(pending_chain(&liar, &synced, |id| all.get(id).cloned()), Err(Blocked::Lineage { .. })));
        // A merge.
        // A patch naming no base revision or no base bytes is none of the hub's own.
        let bare = rev(&rid(7), &[&rid(3)], RevisionContentRef::InlinePatch { patch_json: json!({ "format": PATCH_FORMAT, "patches": set_b2(3.0) }).to_string() }, &b);
        assert!(matches!(pending_chain(&bare, &synced, |id| all.get(id).cloned()), Err(Blocked::Lineage { why, .. }) if why.contains("no base revision")));
        let unhashed = rev(&rid(8), &[&rid(3)], RevisionContentRef::InlinePatch { patch_json: json!({ "format": PATCH_FORMAT, "base_revision": rid(3), "patches": set_b2(3.0) }).to_string() }, &b);
        assert!(matches!(pending_chain(&unhashed, &synced, |id| all.get(id).cloned()), Err(Blocked::Lineage { why, .. }) if why.contains("no base bytes")));
        let merge = rev(&rid(6), &[&rid(3), &rid(2)], patch(&rid(3), &c, set_b2(3.0)), &b);
        assert!(matches!(pending_chain(&merge, &synced, |id| all.get(id).cloned()), Err(Blocked::Lineage { .. })));
    }

    fn sheets() -> Vec<SheetName> {
        vec![SheetName { sheet_id: 7, name: "Sales".into() }]
    }

    fn pending(patches: Value) -> Vec<Pending> {
        vec![Pending { revision: DeliverableRevisionId::parse(&rid(2)).unwrap(), patches: serde_json::from_value(patches).unwrap() }]
    }

    #[test]
    fn a_sheets_cells_become_typed_values_and_formulas_and_anything_else_is_refused() {
        let ops = json!([
            { "op": "xlsx_set_cell_value", "sheet": { "index": 0 }, "cell": "B2", "value": { "type": "text", "value": "=not a formula" } },
            { "op": "xlsx_set_cell_formula", "sheet": { "id": 7 }, "cell": "C3", "formula": "SUM(B1:B2)" },
            { "op": "xlsx_set_cell", "sheet": { "name": "sales" }, "cell": "A1", "value": { "type": "bool", "value": true } },
            { "op": "xlsx_clear_cell", "sheet": { "name": "Sales" }, "cell": "D4" },
            { "op": "expect_hash", "target": { "kind": "part", "part": "xl/workbook.xml" }, "hash": "x" },
        ]);
        let edits = edits_of(ProviderDocKind::Spreadsheet, &pending(ops), &sheets()).unwrap();
        assert_eq!(
            edits,
            vec![
                PushEdit::Cell { sheet: "Sales".into(), row: 1, col: 1, input: CellInput::Text("=not a formula".into()) },
                PushEdit::Cell { sheet: "Sales".into(), row: 2, col: 2, input: CellInput::Formula("=SUM(B1:B2)".into()) },
                PushEdit::Cell { sheet: "Sales".into(), row: 0, col: 0, input: CellInput::Bool(true) },
                PushEdit::Cell { sheet: "Sales".into(), row: 3, col: 3, input: CellInput::Clear },
            ]
        );
        let ids: HashMap<String, i64> = [("Sales".to_owned(), 42)].into();
        let requests = sheet_requests(&edits, &ids).unwrap();
        assert_eq!(requests[0]["updateCells"]["rows"][0]["values"][0]["userEnteredValue"], json!({ "stringValue": "=not a formula" }));
        assert_eq!(requests[1]["updateCells"]["start"], json!({ "sheetId": 42, "rowIndex": 2, "columnIndex": 2 }));
        assert_eq!(requests[1]["updateCells"]["rows"][0]["values"][0]["userEnteredValue"], json!({ "formulaValue": "=SUM(B1:B2)" }));
        assert_eq!(requests[3]["updateCells"]["rows"][0]["values"][0], json!({}));
        assert!(requests.iter().all(|r| r["updateCells"]["fields"] == "userEnteredValue"));
        assert_eq!(sheet_requests(&edits, &HashMap::new()), Err(ProviderError::Conflict { current_version: None }), "a sheet gone is a conflict");

        for refused in [
            json!([{ "op": "xlsx_set_cell_formula", "sheet": { "name": "Sales" }, "cell": "A1", "formula": "_xlfn.XLOOKUP(1,A:A,B:B)" }]),
            json!([{ "op": "xlsx_set_cell_formula", "sheet": { "name": "Sales" }, "cell": "A1", "formula": "_xludf.MYFN(A1)" }]),
            json!([{ "op": "xlsx_set_cell_formula", "sheet": { "name": "Sales" }, "cell": "A1", "formula": "_xll.ADDIN(A1)" }]),
            json!([{ "op": "xlsx_set_cell_value", "sheet": { "name": "Gone" }, "cell": "A1", "value": { "type": "number", "value": 1.0 } }]),
            json!([{ "op": "xlsx_set_cell_value", "sheet": { "name": "Sales" }, "cell": "A1", "value": { "type": "error", "value": "#N/A" } }]),
            json!([{ "op": "xlsx_rename_sheet", "sheet": { "name": "Sales" }, "new_name": "Revenue" }]),
        ] {
            assert!(matches!(edits_of(ProviderDocKind::Spreadsheet, &pending(refused.clone()), &sheets()), Err(ProviderError::Unsupported(_))), "{refused}");
        }
        let styled = pending(json!([{ "op": "xlsx_set_number_format", "sheet": { "name": "Sales" }, "range": "A1", "format_code": "0.00" }]));
        assert_eq!(check_ops(ProviderDocKind::Spreadsheet, &styled).unwrap_err().words(), "Unsupported edit: xlsx_set_number_format");
        // A Doc's op on a Sheet is no Sheet's edit.
        let wrong = pending(json!([{ "op": "docx_replace_paragraph", "block_index": 0, "expect_text": "a", "new_text": "b" }]));
        assert!(check_ops(ProviderDocKind::Spreadsheet, &wrong).is_err() && check_ops(ProviderDocKind::Document, &wrong).is_ok());
        // Written as a tracked change, it would reach Google as a plain edit.
        let tracked = pending(json!([{ "op": "docx_replace_paragraph", "block_index": 0, "expect_text": "a", "new_text": "b", "track_changes": true }]));
        assert!(check_ops(ProviderDocKind::Document, &tracked).is_err());
    }

    /// An entry's name may be 64 KiB long: a refusal says it cut, on one
    /// line, and still says that nothing was pushed.
    #[test]
    fn a_push_refused_for_a_long_entry_name_says_a_short_reason() {
        let doc = pill_office::blank_docx();
        // The blank document with one more entry, of this name.
        let with = |name: String| {
            let mut zip = zip::ZipWriter::new_append(std::io::Cursor::new(doc.clone())).unwrap();
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.finish().unwrap().into_inner()
        };
        let long = "x".repeat(60_000);
        let (extra, hostile) = (with(format!("word/a\nb{long}")), with(format!("../a\nb{long}")));
        let besides = "besides the typed edits, which Google can't be sent: nothing was pushed. Make the change in Google, then Pull latest";
        for (synced, head, begins, ends) in [
            (&doc, &extra, r"the copy's word/a\nbx", format!("x… was added {besides}")),
            (&extra, &doc, r"the copy's word/a\nbx", format!("x… was removed {besides}")),
            (&doc, &hostile, r#"the copy can't be read as an Office file (unsafe entry path "../a\nbx"#, "x…): nothing was pushed".to_owned()),
        ] {
            let Err(ProviderError::Unsupported(said)) = plan(ProviderDocKind::Document, &[], synced, head) else { panic!("refused: {begins}") };
            let shown: String = said.chars().take(600).collect();
            assert!(said.starts_with(begins) && said.ends_with(&ends), "{shown}");
            assert!(said.chars().count() < 256 + 200, "{} characters: {shown}", said.chars().count());
        }
        // A short name is said whole.
        let short = plan(ProviderDocKind::Document, &[], &doc, &with("word/a.bin".into()));
        assert_eq!(short, Err(ProviderError::Unsupported(format!("the copy's word/a.bin was added {besides}"))));
    }

    #[test]
    fn a_replacement_is_sent_only_when_found_exactly_once_at_its_turn() {
        let corpus = || vec!["Quarterly plan".to_owned(), "Draft: revenue grew 12%.".to_owned(), "Risks are low.".to_owned()];
        let replace = |pairs: &[(&str, &str)]| pairs.iter().map(|(b, a)| PushEdit::Replace { before: (*b).into(), after: (*a).into() }).collect::<Vec<_>>();
        let mut ok = corpus();
        check_replacements(&mut ok, &replace(&[("Draft: revenue grew 12%.", "Revenue grew 15%."), ("Risks are low.", "Risks are moderate.")])).unwrap();
        assert_eq!(ok[1], "Revenue grew 15%.");
        // Chained: the second finds what the first wrote, and the first's text too.
        let chained = replace(&[("Draft", "Final"), ("Final", "Approved")]);
        let mut header = corpus();
        header.push("Final".into());
        assert!(matches!(check_replacements(&mut header, &chained), Err(ProviderError::Unsupported(why)) if why.contains("found 2 times")));
        // In a header too: found twice.
        let mut twice = corpus();
        twice.push("Risks are low.".into());
        assert!(check_replacements(&mut twice, &replace(&[("Risks are low.", "x")])).is_err());
        // Gone since: found nowhere. Empty, or over paragraphs: never sent.
        for bad in [replace(&[("Nowhere", "x")]), replace(&[("", "x")]), replace(&[("plan\nDraft", "x")])] {
            assert!(check_replacements(&mut corpus(), &bad).is_err(), "{bad:?}");
        }
        let requests = replace_requests(&replace(&[("a", "b")]), Some("t.0")).unwrap();
        assert_eq!(requests[0], json!({ "replaceAllText": { "containsText": { "text": "a", "matchCase": true }, "replaceText": "b", "tabsCriteria": { "tabIds": ["t.0"] } } }));
    }

    #[test]
    fn every_reply_must_have_changed_exactly_one_occurrence() {
        let one = json!({ "replaceAllText": { "occurrencesChanged": 1 } });
        assert!(verify_replies(&json!({ "replies": [one, one] }), 2).is_ok());
        assert!(verify_replies(&json!({ "content": { "replies": [one] } }), 1).is_ok());
        // The tool's own notes beside the replies are passed over.
        assert!(verify_replies(&json!({ "replies": [{ "warning": "deprecated field" }, one, one] }), 2).is_ok());
        for bad in [json!({ "replies": [one, { "replaceAllText": {} }] }), json!({ "replies": [one, { "replaceAllText": { "occurrencesChanged": 2 } }] }), json!({ "replies": [one] }), json!({}), json!({ "replies": [one, {}] })] {
            assert!(matches!(verify_replies(&bad, 2), Err(ProviderError::Unverified(_))), "{bad}");
        }
        // An error in the replies: a revision moved is a conflict, any other unknown.
        assert_eq!(verify_replies(&json!({ "replies": [{ "error": { "message": "The required revision ID does not match" } }] }), 1), Err(ProviderError::Conflict { current_version: None }));
        assert!(matches!(verify_replies(&json!({ "replies": [one], "errors": [{ "message": "INTERNAL" }] }), 1), Err(ProviderError::Unverified(_))));
        // A null `error` beside `errors` hides nothing; empty or null ones are none.
        assert!(matches!(verify_replies(&json!({ "replies": [one], "error": null, "errors": [{ "message": "INTERNAL" }] }), 1), Err(ProviderError::Unverified(_))));
        assert_eq!(verify_replies(&json!({ "replies": [{ "error": null, "errors": [{ "message": "required revision mismatch" }] }] }), 1), Err(ProviderError::Conflict { current_version: None }));
        assert!(verify_replies(&json!({ "replies": [one], "error": null, "errors": [] }), 1).is_ok());
        // A Sheet's answer: its status, its errors, its count.
        assert!(verify_sheet_reply(&json!({ "content": { "replies": [{}, {}], "status": "ok" } }), 2).is_ok());
        assert!(verify_sheet_reply(&json!({ "content": { "spreadsheetId": "x" } }), 2).is_ok(), "no replies said: nothing to count");
        assert!(matches!(verify_sheet_reply(&json!({ "content": { "replies": [{}] } }), 2), Err(ProviderError::Unverified(_))));
        assert!(matches!(verify_sheet_reply(&json!({ "content": { "status": "FAILED" } }), 1), Err(ProviderError::Unverified(_))));
        assert!(title_unkept(&"x".repeat(32)) && title_unkept("Q1/Q2") && !title_unkept("Sales 2026"));
    }
}
