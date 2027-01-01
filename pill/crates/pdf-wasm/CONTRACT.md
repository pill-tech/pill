# pill-pdf-wasm: the JSON boundary

What `pill/client/app/src/deliverables/pdf/` relies on. Coordinates are page
space everywhere: points from the **displayed** page's top-left (crop box and
`/Rotate` applied), y down — the same space `pdfjs-dist` draws a viewport in
(`viewport.width / scale`). Pages are 0-based. Rectangles are
`[x0, y0, x1, y1]` with `x0 < x1`, `y0 < y1`. Colours are `[r, g, b]`, 0..1.

Every export throws (or the Rust `api` returns `Err`) a JSON object:

```json
{ "code": "too_large|readonly|invalid|unreadable|op_failed|engine_bug",
  "op_index": 3, "message": "plain words" }
```

## `engine_version() -> string`

## `inspect_pdf(bytes) -> Inspect`

```jsonc
{
  "engine_version": "0.1.0",
  "page_count": 3,
  "pages": [{ "index": 0, "width": 612, "height": 792, "rotation": 0 }],
  "form_fields": [{
    "name": "applicant.name",           // fully qualified, what set_field names
    "type": "text|checkbox|radio|combo|list|button|signature|unknown",
    "value": "…" | ["…"] | null,
    "options": ["Yes"],                 // on-states / choice exports
    "choices": [{ "export": "us", "display": "United States" }],
    "read_only": false, "multiline": false, "password": false, "max_len": null,
    "widgets": [{ "page": 0, "rect": [72, 90, 300, 110], "on_state": "Yes" }]
  }],
  "annotations": [{
    "id": "12 0",                       // object id: what edit/move/delete name
    "page": 0, "subtype": "Highlight", "rect": [..], "contents": null,
    "author": null, "editable": true    // markup Pill may move/delete
  }],
  "encrypted": false,
  "signed": false,                      // a signature field holds a value
  "capabilities": { "level": "editable" | "readonly",
                    "code": "encrypted|signed|too_large|unreadable",   // readonly only
                    "reason": "plain words" }                          // readonly only
}
```

A read-only document still inspects (pages, fields, annotations) so the viewer
can show them; only `apply_pdf_ops` refuses it. Exception: a PDF that needs a
password to open inspects as `page_count: 0`, empty lists, `encrypted: true`,
`capabilities: {level: "readonly", code: "encrypted"}` (pdf.js asks for the
password; the engine never does). Widgets (form fields) are not listed in
`annotations`; they are in `form_fields`.

## `apply_pdf_ops(bytes, ops_json) -> Applied`

`ops_json` is `{"ops": [Op, …], "date"?: "2026-12-18T10:00:00Z", "author"?: "Ada"}`
or a bare array, applied in order on one `EditDoc` and saved once. `date`
(ISO or PDF date) stamps new and changed marks (`/M`, `/CreationDate`);
left out, a fixed `D:20000101000000Z`, so output never depends on a clock.
`author` becomes each new mark's `/T`. Page indices in each op are the pages
**as the ops before it left them** (after `insert_blank` / `set_pages`), and
`id`s are the ones `inspect_pdf` gave for the input bytes. Returns:

```jsonc
{ "bytes": Uint8Array, "mode": "incremental|rewrite", "reason": "…",
  "page_count": 3, "applied": 4, "removes_data": ["redaction"] }
```

(The native `api::apply_pdf_ops_json` returns `(bytes, json-without-bytes)`.)
An empty op list returns the input bytes unchanged (`mode: "unchanged"`).
`removes_data` names what forces a rewrite (`redaction`, `removing pages`,
`removing annotations`).

`Op` is tagged by `"op"`; optional fields shown with `?`:

| op | fields | Darkline op |
|---|---|---|
| `highlight` / `underline` / `strike` | `page, rects: Rect[], color?, opacity?, contents?` | `AddMarkup` text marks |
| `note` | `page, at: [x,y], contents, color?` | `AddMarkup Note` |
| `ink` | `page, strokes: [[x,y]][], color?, width?, opacity?` | `AddMarkup Ink` |
| `rect` | `page, rect, color?, width?, fill?` | `AddMarkup Square` |
| `arrow` | `page, from, to, color?, width?` | `AddMarkup Arrow` |
| `text_box` | `page, rect, text, size? (12), color?, align? (0/1/2)` | `AddMarkup FreeText` |
| `stamp` | `page, center: [x,y], width, text: string, color?, angle?` | `AddStamp Look::Text` (boxed) |
| `signature` | `page, rect, ink: {kind:"strokes", strokes: [[x,y]][], pad: [w,h], width?} \| {kind:"image", png_base64}, color?` | `AddSignature` |
| `set_field` | `name, value: string \| bool \| string[]` (bool: checkbox on/off; string on a checkbox/radio: that on-state) | `SetFields` |
| `move_annot` | `page, id, rect` | `SetAnnotRect` (stamps, signatures) or `EditMarkup` refit (ink, rect, arrow, text box; a note moves by its corner). Text marks (highlight/underline/strike) refuse `invalid`: they stay on their text |
| `edit_note` | `page, id, contents` | `EditMarkup` contents |
| `delete_annots` | `items: [{page, id}]` | `DeleteAnnots` |
| `rotate` | `pages: number[], degrees: ±90/180/270` | `/Rotate` on the page objects (relative) |
| `crop` | `page, rect` | `Crop` |
| `uncrop` | `pages` | `Uncrop` |
| `insert_blank` | `at, count? (1), size? ([w,h] of the page before, else Letter)` | `InsertBlank` |
| `set_pages` | `order: number[]` (indices into the pages as they are now; repeat = duplicate, omit = delete) | `SetPages` |
| `redact` | `areas: [{page, rects: Rect[]}], fill? ([0,0,0])` | `Redact` (true removal, forces rewrite) |

A text box's words are drawn in Helvetica, which has Windows-1252: ASCII,
Latin-1 and `€ ‚ ƒ „ … † ‡ ˆ ‰ Š ‹ Œ Ž ‘ ’ “ ” • – — ˜ ™ š › œ ž Ÿ`, and line
breaks. Any other letter is refused (`op_failed`, "no font on this system has
'→' (U+2192) for a text box"), the same whether `text_box` places the box,
`edit_note` changes its words or `move_annot` draws it again, and the same
before and after the stamps' faces are in (`add_bundled_font`): they never lend
a text box a letter. So a box another program saved with such a letter can be
removed or given other words, not moved. A box in another standard font takes
the same letters; one in Symbol or ZapfDingbats, the characters U+0020 to
U+00FF, each drawn as that code of the font. The 17 of these letters Darkline
doesn't set itself (`š`, `œ` and the like) need a Latin-1 letter the words
don't use, so words with nearly all of Latin-1 can be refused one. A `note`
takes any text.

A text, drop-down or list field's words are drawn in the form's own font, or,
where that lacks any of them, all in one face compiled in and embedded as a
subset: Liberation Sans (Greek, Cyrillic, Hebrew, more of Latin), then Vazirmatn
(Arabic script and Latin), shaped and in reading order. The stored value is the
one given. Copied out of the page's drawing, a letter reads as itself, and so
does a mark on it (a Hebrew point, an Arabic vowel, an accent), whatever other
letters have the same mark. Where the face has one glyph for a letter and its
mark (`שׁ`, `ךְ`), that reads as the two, the letter first. Readers put
right-to-left glyphs in order themselves, by place or as they are drawn, so some
give a mark before its letter. As drawn only, a tab is a space, a
non-breaking hyphen is a hyphen, and marks that only steer text (direction
embeddings and isolates, the Arabic letter mark, emoji variation selectors) are
left out, in a document's own choice labels and a value typed over them too.

The left-to-right and right-to-left marks (U+200E, U+200F), a space of no width
(U+200B) and the joiners (U+200C, U+200D) are kept: they order or join the
letters around them and take no width. WinAnsi has none of them, so one moves a
Latin value out of the form's own font into Liberation Sans. In a comb field
none fills a cell, whichever way the words read: `U+200E -45` starts in the
first cell, in the form's own font. The Arabic letter mark (U+061C), which no
face has, is drawn as U+200F where the value has Arabic or Persian digits: a
pasted `U+061C -٤٥` has its minus on the right, `٤٥-`. Elsewhere it is left out,
so a Latin value keeps the form's font.

In a face compiled in, each of these, a soft hyphen and the grapheme joiner
(U+034F, a mark that isn't seen), is drawn as the space's glyph, and a glyph
reads as one thing when copied. A direction mark reads as a space. The others do
where the value (or a list's choices) has a space, so `کتاب را می‌خواهم` is
copied with its spaces and one more for its joiner (two for a U+200D where the
words have any right-to-left character, a Persian or Arabic digit among them);
with no space, as in `می‌خواهم`, a joiner reads as itself. The stored value has
them all as given, but where `/MaxLen` leaves no room for them (below).

In a comb field a letter's marks are in its cell, on it: `שָׁלוֹם`, seven
characters, fills four cells. A field's own font (`/ReaderFontFile`) can be one
that can't be done in, such as one with only CFF2 outlines. A value with marks is
then refused (`invalid`, "this field's font can't draw letters with marks in its
cells"), and the ops sent with it.

In a font file of the field's own (`/ReaderFontFile`) U+200D is drawn as given,
and one glyph stands for the letter before it and the joiner together. In
left-to-right words that is the letter's, but for a stretch with letters that a
Persian digit starts, which is shaped right to left. There, and in right-to-left
words, it is the joiner's, which is the space's glyph and reads as whichever of
the two is drawn first (line by line, each from its left). In a field with its
own Vazirmatn, `سال ۱۴۰۳ ه‍.ش` is copied with `ه` and the joiner for every
space, and `ه‍ را` with its spaces but without its `ه`; so too `۲‍ ABC x` with
`۲` and the joiner for every space, and `۱۲ AB‍C x` without its `B`.

A text field with a `/MaxLen` takes that many seen characters: a mark that isn't
seen (the direction marks, the space of no width and the joiners, and those left
out of the drawing) never costs a letter its place or its cell. A soft hyphen
(U+00AD) does, in any face, as Helvetica draws it as a hyphen: `При`, U+00AD and
`ветАВГ` in eight are kept as far as `ветА`. So does a letter's mark, though it
fills no cell: other readers count it. `/MaxLen` counts every character of
the stored value, though, and other readers cut a longer one at its end. So where
the letters leave too little room, the last of the marks are left out of the
stored value: `U+200E ABCDEFGH` in eight cells is stored as `ABCDEFGH`. It is
drawn with all of them: `U+200F -٤٥٦٧٨٩٠` still has its minus on the right. In a
password every character counts, seen or not (`password` in `form_fields` says
which fields those are). The app's own fields hold what is typed to the same
count (`pdfMaxLen.ts`).

Letters no one face has are refused (`invalid`, "A form field can't hold
“中”."), never drawn as `?`. One face draws all of a field's words, so letters
that no single face has are refused together: Arabic with Cyrillic or Greek
("A form field can't hold “П” and “ش” together."), and Cyrillic or Greek with
`₽`, `₺` or `₹`, which only Vazirmatn has ("Итого: 100 ₽"; "100 ₽" alone is
drawn). `₸` is in neither face. A list draws every choice, so one label that
can't be drawn refuses them all; where the letters are the document's own the
message says so ("This field's choices have “中”, which can't be drawn.").

Ids/dates Darkline needs (`id`, `date`) are made in the crate
deterministically from the op's index and content (no clock), so the same ops
give the same bytes — except the trailer's second `/ID`, which every save makes
new (as PDF asks of a new revision).

Limits: input at most `BYTES_MOST` (256 MiB); at most 2,000 ops a call. A
panic inside the engine is caught natively (`engine_bug`); the release wasm
is `panic = "abort"`, so there a panic traps as a `WebAssembly.RuntimeError`:
the Worker should report it as `engine_bug` and start a fresh instance.
Defaults: highlight yellow at 0.4 opacity, underline blue, strike/ink/rect/
arrow red 2 pt, text box black 12 pt Helvetica, stamp red boxed, signature
dark blue.

## `diff_pdfs(before, after) -> Diff`

Pages are paired by their text (a moved page pairs with where it went).
Graphics-only changes are not compared in Phase 1 (`graphics: false`).

```jsonc
{
  "pages_before": 3, "pages_after": 4,
  "pages": [{ "before": 0, "after": 0, "status": "same|changed|added|removed" }],
  "changes": [{
    "kind": "text|annotation|form|page",
    "change": "insert|delete|change|move",
    "label": "field name / annotation type",   // when there is one
    "page_before": 0, "page_after": 0,     // null where absent
    "before": "old words", "after": "new words",
    "rect_before": [..] | null, "rect_after": [..] | null
  }],
  "summary": { "changed_pages": 1, "added_pages": 1, "removed_pages": 0, "changes": 5 }
}
```

## Crash traces

The module ships without its functions' names (the wasm `name` section), so a
trap's stack has numbers: `wasm-function[1234]:0xabcdef`. The names are in
`symbols/`, made with the module and never downloaded. The worker writes the
stack to the browser's console ("The PDF engine stopped") and nowhere else:
Pill sends no crash reports. To read one, check out the commit the app was
built from, then:

```sh
python3 -I crates/pdf-wasm/scripts/symbols.py trace trace.txt
```

It needs no build. The names are taken out after wasm-bindgen, which renumbers
the functions, and sit after the code: every number and offset stays what it
was. `tests/trace_smoke.mjs` forces a trap on each build and reads it back.
`client-wasm-sources.sh --check` fails if the map is not the module's.

The Office engine is built the same way (`crates/office-wasm`; "The Office
engine stopped"). Give `trace` its map:
`--map crates/office-wasm/symbols/pill_office_wasm.symbols.txt.xz`.

Why, measured at Darkline 1.7.9 (`735171a1166b`), wasm-bindgen's output each
time, against a budget of 4,194,304 bytes of brotli-11:

| Build | Raw bytes | Brotli-11 | Room left | Inspect | Highlight | Redact | Diff |
|---|---|---|---|---|---|---|---|
| `s`, names in (before) | 21,446,868 | 3,701,567 | 11.7% | 22 ms | 17 ms | 213 ms | 3.2 s |
| **`s`, names out (shipped)** | 17,065,053 | 3,428,022 | 18.3% | 25 ms | 20 ms | 225 ms | 3.3 s |
| `z`, names out | 16,738,462 | 3,275,505 | 21.9% | 43 ms | 29 ms | 328 ms | 5.4 s |
| `s`, names out, `wasm-opt -Oz` | 15,559,611 | 3,595,642 | 14.3% | 24 ms | 19 ms | 227 ms | 3.6 s |
| `z`, names out, `wasm-opt -Oz` | 15,058,918 | 3,429,274 | 18.2% | 39 ms | 26 ms | 311 ms | 5.0 s |

Times are medians in Node 24, on 600-page files, of 15 runs in 5 processes on a
shared machine. The first two rows run the same code: the gap between them is
noise. Reading and compiling the module took 55 ms without the names and 74 ms
with them, with ranges that overlap.

- `opt-level = "z"` saves 152,517 bytes more and is 1.4 to 1.7 times slower.
  It is what to reach for if the budget runs out.
- `wasm-opt -Oz` makes the module smaller but its brotli larger, and takes
  about half an hour. Left off.
- LTO is already `fat`, with one codegen unit and `panic = "abort"`.
- `strip = "symbols"` in Cargo.toml saves the same, but leaves no names to make
  the map from, and drops the section wasm-bindgen reads the target's features
  from. Keep `strip = "debuginfo"`.
