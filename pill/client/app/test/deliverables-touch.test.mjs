// The Deliverable Surface under a finger, read from its sheets and sources with no page: the press grammar the kit's own
// controls have (unified.css `.u-ib`, `.u-btn`: a hover only where a pointer hovers, a pressed face, no tap flash),
// chrome that is pressed and never selected, the home bar kept clear by whatever ends the phone's surface, the Notes
// sheet's handle swiped as well as pressed, the file's own drags kept from the phone's swipe back, a workbook's filter
// list as a sheet from the foot, a narrow PDF row's Find asked for by its glyph, a search field's own clear, and the
// disclosure's words beside its icon where no tip shows.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "..", "src");
const read = (p) => asEnglish(readFileSync(resolve(SRC, p), "utf8"), { tr: "" });
const noComments = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "");

/** Every sheet of the deliverable layer, by its path under src/. */
const sheets = (dir = resolve(SRC, "deliverables")) =>
  readdirSync(dir, { withFileTypes: true })
    .flatMap((e) => (e.isDirectory() ? sheets(join(dir, e.name)) : e.name.endsWith(".css") ? [relative(SRC, join(dir, e.name)).split("\\").join("/")] : []))
    .sort();

/** A sheet with each `@media (hover:hover){…}` block taken out, its braces counted. */
function withoutHoverBlocks(css) {
  const open = "@media (hover:hover){";
  let out = "";
  let at = 0;
  for (;;) {
    const i = css.indexOf(open, at);
    if (i < 0) return out + css.slice(at);
    out += css.slice(at, i);
    let depth = 1;
    let j = i + open.length;
    for (; j < css.length && depth > 0; j++) {
      if (css[j] === "{") depth++;
      else if (css[j] === "}") depth--;
    }
    assert.equal(depth, 0, "a hover block closes");
    at = j;
  }
}

const surface = read("deliverables/deliverables.css");
const adapters = read("deliverables/adapters/adapters.css");

describe("the Deliverable Surface under a finger", () => {
  test("a hover is drawn only where a pointer hovers: no tap leaves one stuck on a control", () => {
    // What may name :hover outside the media query: a rule that says a state holds *even* when pointed at (it restates
    // the rest, so nothing sticks), and a slide's shapes, whose dashed outline says what a press would pick.
    const allowed = [
      ".dlv-tool.is-icon.is-primary,.dlv-tool.is-icon.is-primary:hover:not(:disabled)",
      ".dlv-od-hit:hover",
      ".dlv-od-hit.is-locked:hover",
      ".dlv-od-hit.is-selected,.dlv-od-hit.is-selected:hover",
    ];
    const all = sheets();
    assert.ok(all.includes("deliverables/deliverables.css") && all.includes("deliverables/adapters/adapters.css") && all.includes("deliverables/office/css/deck.css"), all.join(" "));
    let guarded = 0;
    for (const file of all) {
      const css = noComments(read(file));
      guarded += css.split("@media (hover:hover){").length - 1;
      const bare = [...withoutHoverBlocks(css).matchAll(/([^{}]*:hover[^{}]*)\{/g)].map((m) => m[1].trim());
      assert.deepEqual(
        bare.filter((sel) => !allowed.includes(sel)),
        [],
        `${file}: a hover outside @media (hover:hover)`,
      );
    }
    assert.ok(guarded >= 20, `the layer's hovers are all there, guarded: ${guarded}`);
    // The kit's own spelling of the same rule, so the two stay one grammar.
    assert.match(read("design/unified.css"), /@media \(hover: hover\), \(any-hover: hover\) and \(any-pointer: fine\) \{\s*\.u-btn\.quiet:hover:not\(:disabled/);
    assert.match(read("design/hover-fill.css"), /@media \(hover: hover\) and \(forced-colors: none\), \(any-hover: hover\) and \(any-pointer: fine\) and \(forced-colors: none\) \{\s*:where\(:root:not\(\[data-dragging\]\)\)\s*:where\(\s*\.u-btn:not\(\.quiet\)/);
  });

  test("pressed, a control answers at once: an icon takes its hover's step, a pill gives a little while held", () => {
    // The surface's controls.
    assert.match(surface, /\n:is\(\.dlv-btn,\.dlv-tool,\.dlv-tab\):active:not\(:disabled,\.is-primary,\.dlv-sp-present-btn,\[aria-pressed=true\],\[aria-selected=true\],\[aria-expanded=true\]\)\{background-color:var\(--dlv-over,var\(--u-hover\)\)\}/);
    assert.match(surface, /\n\.dlv-tool\.is-icon:active:not\(:disabled,\.is-primary\)\{color:var\(--u-text\)\}/);
    assert.match(surface, /\n\.dlv-icon-btn:active:not\(:disabled,\[aria-pressed=true\]\)\{background-color:var\(--dlv-over,var\(--u-hover\)\)\}/);
    assert.match(surface, /\n\.dlv-bar \.dlv-icon-btn:is\(:active,\[aria-expanded=true\],\[aria-pressed=true\]\)\{color:var\(--u-text\)\}/);
    assert.match(surface, /\n\.dlv-notes-btn:active:not\(\[aria-pressed=true\]\)\{background-color:var\(--dlv-over\);color:var\(--u-text\)\}/);
    // The give is motion: only where motion is welcome, and only while held (the transition is the pressed rule's own,
    // so a control is back at once when let go and nothing is still moving when the press has done its work).
    assert.match(
      surface,
      /@media \(prefers-reduced-motion:no-preference\)\{\s*:is\(\.dlv-btn,\.dlv-tool:not\(\.is-icon\),\.dlv-tool\.is-primary\):active:not\(:disabled,\.dlv-office-viewswitch>\.dlv-tool\)\{transform:scale\(\.97\);transition:transform 80ms var\(--u-ease-out\)\}\s*\}/,
    );
    for (const css of [noComments(surface), noComments(adapters)]) {
      const moving = [...css.matchAll(/([^{}]*\.(?:dlv-btn|dlv-tool|dlv-tab|dla-tool)\b[^{}]*)\{[^{}]*transition:[^{}]*\}/g)].map((m) => m[1].trim());
      assert.ok(moving.length >= 1 && moving.every((sel) => sel.includes(":active")), `no control keeps a transition at rest: ${moving.join(" | ")}`);
    }
    // The adapters' tools: the same grammar.
    assert.match(adapters, /\n\.dla-tool:active:not\(:disabled,\[aria-pressed="true"\]\)\{background-color:var\(--dlv-over,var\(--u-control\)\)\}/);
    assert.match(adapters, /\n\.dla-tool\.is-icon:active:not\(:disabled\)\{color:var\(--u-text\)\}/);
    assert.match(adapters, /@media \(prefers-reduced-motion:no-preference\)\{\.dla-tool:not\(\.is-icon\):active:not\(:disabled,\.dla-seg>\.dla-tool\)\{transform:scale\(\.97\);transition:transform 80ms var\(--u-ease-out\)\}\}/);
    // A segment of a two-view track is chosen, not pushed: pressed, it takes its ink, and it never gives (the two rules
    // above leave it out, the segment in force too).
    assert.match(adapters, /\n\.dla-seg>\.dla-tool:active:not\(:disabled,\[aria-pressed="true"\]\)\{background-color:transparent;color:var\(--u-text\)\}/);
    assert.match(read("deliverables/office/css/document.css"), /\n\.dlv-office-tools \.dlv-office-viewswitch \.dlv-tool:active:not\(\[aria-pressed=true\]\)\{background-color:transparent;color:var\(--u-text\)\}/);
    assert.match(read("deliverables/office/DocumentEditor.tsx"), /<div class="dlv-office-viewswitch" role="group" aria-label=\{VIEW_WORDS\.group\}>\s*<button ref=\{\(el\) => \(flowButton = el\)\} type="button" class="dlv-tool"/);
    assert.match(read("deliverables/adapters/CodeAndDocsAdapter.tsx"), /<span class="dla-seg">/);
    // The kit's ease is there to be used.
    assert.match(read("design/unified.css"), /--u-ease-out:/);
  });

  test("no grey flash under a tap: the surface, its opening shell, and the menus and lists it opens on the page's body", () => {
    assert.match(surface, /\n\.dlv,\.dlv-state-shell,\.dlv-menu,\.dlv-cap-pop\{-webkit-tap-highlight-color:transparent\}/);
    // Every menu and popover the layer opens carries one of those two classes.
    const opened = ["deliverables/DeliverableSurface.tsx", "deliverables/CompareView.tsx", "deliverables/office/DocumentEditor.tsx", "deliverables/office/SpreadsheetEditor.tsx", "deliverables/office/CapabilityDisclosure.tsx"]
      .flatMap((f) => [...read(f).matchAll(/<(?:MenuContent|PopoverContent)\s+class=(?:"([^"]*)"|\{[^}]*\})/g)].map((m) => ({ f, cls: m[1] ?? m[0] })));
    assert.ok(opened.length >= 8, `the layer's menus and popovers: ${opened.length}`);
    for (const o of opened) assert.match(o.cls, /dlv-menu|dlv-cap-pop/, `${o.f}: ${o.cls}`);
  });

  test("chrome is pressed, never selected, under a finger; a field in it is still typed in and the file stays selectable", () => {
    const coarse = surface.slice(surface.indexOf("@media (pointer:coarse){"));
    assert.match(
      coarse,
      /\n {2}\.dlv :is\(\.dlv-bar,\.dlv-row,\.dlv-nav,\.dlv-office-tools,\.dla-tools,\.dla-review,\.dlv-tabs,\.dlv-filmstrip,\.dlv-sheet-handle\)\{-webkit-user-select:none;user-select:none;-webkit-touch-callout:none\}/,
    );
    // Every strip that may hold a field (a page's number, Find, a sheet's new name) hands it back its selection.
    assert.match(coarse, /\n {2}\.dlv :is\(\.dlv-bar,\.dlv-row,\.dlv-nav,\.dlv-office-tools,\.dla-tools,\.dla-review,\.dlv-tabs,\.dlv-filmstrip\) :is\(input,textarea\)\{-webkit-user-select:text;user-select:text\}/);
    // Never the canvas, the paper, the grid or the notes: what a person reads is theirs to select and copy.
    const rule = coarse.match(/\.dlv :is\(([^)]*)\)\{-webkit-user-select:none/)?.[1] ?? "";
    for (const content of [".dlv-canvas", ".dlv-body", ".dlv-paper", ".dlv-grid", ".dlv-notes", ".dlv-doc", ".dlv-foot"]) assert.ok(!rule.split(",").includes(content), `${content} stays selectable`);
    // The page under it already takes a double tap for nothing but a press (no zoom, no wait), and no scroll that runs
    // out inside the surface pulls the page or the browser's own back and refresh with it.
    assert.match(read("design/app.css"), /html,body\{[^}]*overscroll-behavior:none;touch-action:manipulation/);
  });

  test("whatever ends the phone's surface keeps clear of the home bar", () => {
    // No Steer foot to clear it any more (#38561): a host's foot, the tray, or the bottom bar ends the surface.
    assert.doesNotMatch(surface, /\.dlv-steer/);
    assert.match(surface, /\n\.dlv\[data-placement=mobile\]>\.dlv-host-foot\{padding-bottom:max\(8px,var\(--u-safe-b\)\)\}/);
    // A tray inside a host's foot (a notice that sends back to its thread) takes none of its own: its foot has it once.
    assert.match(surface, /\n\.dlv\[data-placement=mobile\]>\.dlv-foot:not\(\.dlv-host-foot\)>\.dlv-tray-foot\{padding-bottom:max\(8px,var\(--u-safe-b\)\)\}/);
    assert.match(surface, /\n\.dlv-host-foot\.has-tray>\.dlv-tray-foot\{[^}]*padding:0\}/);
    assert.match(surface, /\n\.dlv\[data-placement=mobile\]:not\(:has\(>\.dlv-foot\)\)>\.dlv-bottom\{padding-bottom:max\(6px,var\(--u-safe-b\)\)\}/);
    // Nothing at the foot at all (a file only read: no tray, no host foot, no bottom tools): the surface keeps its own
    // end clear of the home bar, the Notes sheet laid on it too (#40228 P2-1).
    assert.match(surface, /\n\.dlv\[data-placement=mobile\]:not\(:has\(>\.dlv-foot,>\.dlv-bottom:not\(:empty\)\)\)\{padding-bottom:var\(--u-safe-b\)\}/);
    // An empty bottom strip is never drawn, whatever follows it (the hidden upload field included).
    assert.match(surface, /\n\.dlv-bottom:empty\{display:none\}/);
    assert.doesNotMatch(surface, /\.dlv-bottom:empty:last-child/);
    // The foot and the bottom bar are the surface's own children, as those rules and the keyboard's slide name them.
    const code = read("deliverables/DeliverableSurface.tsx");
    assert.match(code, /<div class=\{\["dlv-foot dlv-host-foot", \{ "has-tray": sendsBack\(\) && !!summary\(\) \}\]\}>/);
    assert.match(code, /<div class="dlv-nav dlv-bottom" ref=/);
    assert.match(code, /<Show when=\{summary\(\)\}>\s*<div class="dlv-foot">\{tray\(\)\}<\/div>\s*<\/Show>/);
    // With the keys up there is no home bar to clear: the kit says so once, for every foot.
    assert.match(read("design/unified.css"), /\nhtml\[data-u-kb\] \{[^}]*--u-safe-b: 0px;/);
  });

  test("the Notes sheet is dragged by the kit's own drag, between its two heights and away; its grab still answers a press", () => {
    const code = read("deliverables/DeliverableSurface.tsx");
    // One gesture system (kit/sheetDrag.ts): the surface reads no pointer of its own on the handle.
    assert.match(code, /\nimport \{ BACK_MS, sheetDrag \} from "\.\.\/kit\/sheetDrag";/);
    assert.match(code, /<aside class="dlv-notes" aria-label="Notes" data-detent=\{detent\(\)\} data-rising=\{rising\(\) \? "" : undefined\} ref=\{\(el\) => setSheetEl\(el\)\}>\s*<button type="button" class="dlv-sheet-handle" aria-label=\{detent\(\) === "half" \? "Expand notes" : "Shrink notes"\} onClick=\{stepSheet\} \/>/);
    for (const gone of ["onPointerDown", "grabStart", "grabEnd", "swipedAt", "sheetSwipe"]) assert.ok(!code.includes(gone), `no ${gone} left in the surface`);
    const wired = code.slice(code.indexOf("const stop = sheetDrag(el, {"), code.indexOf("const stepSheet = (e: MouseEvent) => {"));
    assert.ok(wired.startsWith("const stop = sheetDrag(el, {"), "the drag is wired in the surface");
    // Away from half, as Hide does; only as a sheet over the foot, never as a rail beside the file.
    assert.match(wired, /onDismiss: \(\) => setNotesBy\(false\),/);
    assert.match(code, /const isSheet = \(\) => getComputedStyle\(el\)\.position === "absolute";\s*const stop = sheetDrag\(el, \{/);
    assert.match(wired, /canDismiss: isSheet,\s*standing: isSheet,/);
    // Its two heights are the model's to say (deliverables-surface.test.mjs runs it), from what its CSS gives it and
    // from where it rests: whole when stepped there or held there by the keys (a phone's note being written), else
    // half. Never from its height at that moment (Review 1 #30808 P2-2): a finger that takes it while a press still
    // eases it, or a short lift springs back, ends that motion, and a room measured mid-way is no height of the sheet's.
    assert.match(wired, /stops: \(\) => \{\s*const h = sheetHeights\(el\);\s*return sheetStops\(untrack\(detent\) === "full" \|\| heldWhole\(el\) \? "whole" : "half", h\.half, h\.whole\);\s*\},/);
    assert.match(code, /const heldWhole = \(el: HTMLElement\) => props\.placement === "mobile" && document\.documentElement\.hasAttribute\("data-u-kb"\) && el\.matches\(":focus-within"\);/);
    const heights = code.slice(code.indexOf("const sheetHeights = (el: HTMLElement) => {"), code.indexOf("const heldWhole = "));
    assert.match(heights, /return \{ half: \(all \* \(Number\.isFinite\(part\) \? part : 56\)\) \/ 100, whole: all - \(Number\.isFinite\(top\) \? top : 8\) \};/);
    assert.doesNotMatch(heights, /\bown:|\bel\.getBoundingClientRect\(\)/, "the sheet's own height of the moment is never read");
    assert.match(code, /css\.getPropertyValue\("--dlv-sheet-half"\)/);
    assert.match(code, /css\.getPropertyValue\("--dlv-sheet-top"\)/);
    // There once the drag is: drawn at its new height before the drag lets go of it. The keys are let go of on the way
    // down only where they alone hold it whole (a phone's note being written): a tablet's sheet is whole by its own
    // height, and its note is still being written at half (#30808 M2).
    assert.match(wired, /onStop: \(to\) => \{[\s\S]*?if \(to === "shorter" && heldWhole\(el\) && at instanceof HTMLElement\) at\.blur\(\);\s*setDetent\(to === "taller" \? "full" : "half"\);[\s\S]*?flush\(\);\s*\},/);
    // Wired while Notes is drawn as its panel, let go of when it is not: put away, or the surface in Compare, which
    // keeps Notes open and draws no panel (#30808 M1). Either way nothing is kept of the panel that was, and it comes
    // back at half (never whole, rising from the foot with the file already cut for it).
    assert.match(code, /const notesShown = \(\) => notesOpen\(\) && offersNotes\(\) && props\.placement !== "inline" && props\.placement !== "compare";/);
    assert.match(code, /const drawnSheet = createMemo\(\(\) => \(notesShown\(\) \? sheetEl\(\) : null\)\);\s*createEffect\(\s*drawnSheet,\s*\(el\) => \{\s*if \(!el\) \{[\s\S]{0,500}?setSheetEl\(null\);\s*setDetent\("half"\);\s*return;\s*\}/);
    assert.match(code, /<Show when=\{notesShown\(\)\}>\{notesPanel\(\)\}<\/Show>/);
    assert.match(code, /data-sheet=\{notesShown\(\) \? detent\(\) : undefined\}/);
    assert.equal(code.split('notesOpen() && offersNotes() && props.placement !== "inline" && props.placement !== "compare"').length - 1, 1, "what draws the panel is said once");
    // A rail has no height of the sheet's: a tablet turned on its side and upright again has Notes at half.
    assert.match(code, /\n {6}if \(w >= NOTES_RAIL_MIN\) setDetent\("half"\);/);
    // The press that ends a drag never steps the sheet as well: the sheet is the finger's as it is let go
    // (`data-settled`). With less motion asked for the drag has let go by the time a browser's press is sent, so there
    // (and only there: a press of its own right after a drag steps the sheet) it is the drag's for the kit's own
    // `BACK_MS` (#30808 N4), between the lift and the press as the browser stamped them, never as a busy page got to
    // them on either clock (`isPostDragPress`): its stamps (Chrome), or when the page got to each (WebKit) (waves/active
    // #39613 P2-1).
    assert.ok(!code.includes("stampOf"), "the stamps are read by surfaceModel's eventStamp, never a helper of the surface's own");
    assert.match(code, /\nimport \{[^}]*\beventStamp,[^}]*\bisPostDragPress,[^}]*\btype DragLiftClock,\s*\} from "\.\/surfaceModel";/);
    assert.match(code, /let draggedAt: DragLiftClock = \{ stamp: Number\.NEGATIVE_INFINITY, seen: Number\.NEGATIVE_INFINITY \};/);
    assert.match(wired, /return \(\) => \{\s*el\.removeEventListener\("touchend", letGo\);\s*el\.removeEventListener\("touchcancel", letGo\);\s*stop\(\);\s*\};/);
    assert.match(code, /const letGo = \(e: Event\) => \{\s*if \(!el\.hasAttribute\("data-settled"\)\) return;\s*const seen = performance\.now\(\);\s*draggedAt = \{ stamp: eventStamp\(e, seen\), seen \};\s*\};\s*el\.addEventListener\("touchend", letGo, \{ passive: true \}\);\s*el\.addEventListener\("touchcancel", letGo, \{ passive: true \}\);\s*const isSheet = [^\n]*\n\s*const stop = sheetDrag\(el, \{/);
    const step = code.slice(code.indexOf("const stepSheet = (e: MouseEvent) => {"), code.indexOf("const notesPanel = () => ("));
    assert.match(step, /const el = sheetEl\(\);[\s\S]*?const now = performance\.now\(\);\s*const still = lessMotion\(\);\s*if \(el\?\.hasAttribute\("data-settled"\) \|\| \(still && isPostDragPress\(draggedAt, \{ stamp: eventStamp\(e, now\), seen: now \}, BACK_MS\)\)\) return;\s*const whole = detent\(\) === "half";/);
    assert.match(step, /setRising\(whole\);\s*setDetent\(whole \? "full" : "half"\);\s*if \(!whole\) return;/);
    // Eased up by a press, it says it is on its way (`data-rising`) for as long as its own easing runs, and no longer:
    // read from the transition itself, so where none runs (less motion, the keys up) it is there at once, and one cut
    // short (a finger took it, Notes was put away) ends it too. An older press never ends a newer one's.
    assert.match(step, /flush\(\);\s*const moves = \(el\?\.getAnimations\?\.\(\) \?\? \[\]\)\.filter\(\(a\) => \(a as Partial<CSSTransition>\)\.transitionProperty === "height" && a\.playState === "running"\);/);
    assert.match(step, /void Promise\.allSettled\(moves\.map\(\(a\) => a\.finished\)\)\.then\(\(\) => \{\s*if \(mine !== rise\) return;\s*setRising\(false\);\s*flush\(\);\s*\}\);/);
    // The handle is the sheet's whole top edge, the kit's grab at its middle, and its move is its own.
    assert.match(surface, /\n\.dlv-sheet-handle\{flex:none;align-self:stretch;height:24px;padding:0;border:0;background:none;position:relative;touch-action:none\}/);
    assert.match(surface, /\n\.dlv-sheet-handle::after\{content:"";position:absolute;left:calc\(50% - 18px\);width:36px;top:8px;height:4px;border-radius:2px;background:var\(--_sheet-grab,var\(--u-text-2\)\)\}/);
    // A sheet as the kit's are: its corners and top edge, two heights its CSS names, grown by the drag's lift and never
    // past whole. The phone's taller half is the same rule's half, so whole is whole there too.
    const sheet = surface.match(/\n {2}\.dlv-notes\{(grid-area:auto;position:absolute;inset:auto 0 0 0;[^}]*)\}/)?.[1] ?? "";
    for (const part of [
      "--dlv-sheet-half:56%",
      "height:calc(var(--dlv-sheet-half) + var(--u-lift,0px))",
      "max-height:calc(100% - var(--dlv-sheet-top))",
      "border-radius:var(--_sheet-r,20px) var(--_sheet-r,20px) 0 0",
      "box-shadow:var(--_sheet-edge,0 0 0 transparent),var(--u-shadow-float)",
    ])
      assert.ok(sheet.includes(part), `the sheet's rule says ${part}: ${sheet}`);
    assert.match(surface, /\n {2}\.dlv-notes\[data-detent=full\]\{height:calc\(100% - var\(--dlv-sheet-top\)\)\}/);
    // The lift is written on every move of the finger: registered not to inherit, so the sheet alone is styled again
    // for it, never each row of its notes (#30808 N2).
    assert.match(read("design/unified.css"), /\n@property --u-lift \{\n {2}syntax: "<length>";\n {2}inherits: false;\n {2}initial-value: 0px;\n\}\n/);
    // What whole leaves clear is the body's to say: the file under the sheet reads it too, and is cut to under the
    // sheet's corners while the sheet stands whole (by its grab, or held whole by the keys), so the gap and the corners
    // show the surface's ground and never the top edge of the file's tools or a scrollbar's end. Not under a finger: a
    // sheet pulled down uncovers a file drawn whole. And not while a press eases it up: its top edge is still on its way
    // over those tools.
    assert.match(surface, /\n {2}\.dlv-body\{--dlv-sheet-top:8px\}/);
    assert.match(surface, /\n {2}\.dlv-body:has\(>\.dlv-notes\[data-detent=full\]:not\(\[data-settled\],\[data-rising\]\)\)>\.dlv-main\{clip-path:inset\(calc\(var\(--dlv-sheet-top\) \+ var\(--_sheet-r,20px\)\) 0 0 0\)\}/);
    assert.match(surface, /\n {2}html\[data-u-kb\] \.dlv\[data-placement=mobile\] \.dlv-body:has\(>\.dlv-notes:focus-within:not\(\[data-settled\]\)\)>\.dlv-main\{clip-path:inset\(calc\(var\(--dlv-sheet-top\) \+ var\(--_sheet-r,20px\)\) 0 0 0\)\}/);
    assert.match(surface, /\n {2}\.dlv\[data-placement=mobile\] \.dlv-notes\{--dlv-sheet-half:60%\}/);
    assert.doesNotMatch(surface, /\.dlv\[data-placement=mobile\] \.dlv-notes\{height:/, "no height of the phone's own to outweigh whole");
    // It rises as the kit's sheets do and eases to its other height on a press; never under a finger, and never while
    // a note is being written (a field of its own in focus: the keyboard's slide is the one motion then). Let go with
    // the keys still up, it eases back to its own height ahead of their way out, as it always has. Those two rules
    // are all that ease its height (#30808 P2-1): the one that eased it in every state, the keys up and a note being
    // written too, is gone, and a rail's height is its row's. What the browser makes of them, with the keys up and
    // without, is read in `mobile-keyboard-viewport-browser.test.mjs`.
    assert.match(surface, /\n {4}\.dlv-notes:not\(\[data-settled\]\)\{animation:u-up var\(--_sheet-t,320ms\) var\(--u-ease-nav\) both\}/);
    assert.match(surface, /\n {4}html:not\(\[data-u-kb\]\) \.dlv-notes:not\(:has\(:is\(textarea,input,\[contenteditable\]\):focus\)\)\{transition:height var\(--_sheet-t,320ms\) var\(--u-ease-nav\)\}/);
    assert.match(surface, /\n {4}html\[data-u-kb\] \.dlv-notes:not\(:focus-within\)\{transition:height var\(--u-move\) var\(--u-ease\)\}/);
    const eased = [...surface.matchAll(/([^{}\n]*\.dlv-notes[^{}\n]*)\{[^}]*transition:[^};]*height/g)].map((m) => m[1].trim());
    assert.deepEqual(eased, ["html:not([data-u-kb]) .dlv-notes:not(:has(:is(textarea,input,[contenteditable]):focus))", "html[data-u-kb] .dlv-notes:not(:focus-within)"], "no other rule eases the sheet's height");
    const motion = surface.slice(surface.indexOf("@media (prefers-reduced-motion:no-preference){\n  @container dlv (max-width:719px){\n    .dlv-notes:not([data-settled])"));
    assert.ok(motion.startsWith("@media (prefers-reduced-motion:no-preference)"), "its motion only where motion is welcome");
    // The keyboard's slide still knows it, and leaves it alone under a finger (shell/viewport.ts).
    const feet = read("shell/viewport.ts").match(/const FOOT = \[([\s\S]*?)\]\.join\(", "\);/)?.[1] ?? "";
    assert.ok(feet.includes('".dlv[data-placement=mobile] > .dlv-body > .dlv-notes"'), "the Notes sheet is slid with the keys");
    assert.match(read("shell/viewport.ts"), /el\.closest\("\[data-settled\]"\)/);
    assert.match(read("deliverables/surfaceModel.ts"), /export function sheetStops\(at: "half" \| "whole", half: number, whole: number\): \{ taller: number; shorter: number \} \{/);
  });

  test("a drag the file owns is never the phone's swipe back from the screen's edge", () => {
    // The shell goes Back on a swipe in from the left edge unless what is touched keeps the touch (shell/swipeBack.ts).
    assert.match(read("shell/swipeBack.ts"), /const KEEPS_TOUCH = `\$\{FIELDS\}, \[role="slider"\], \[data-sw="open"\], \[data-no-swipe-back\]`;/);
    // A picture is panned and marked by a drag, a model turned by one: wherever they are more than a card's crop.
    assert.match(read("deliverables/adapters/ImageAdapter.tsx"), /class="dla-viewport"[\s\S]{0,260}?data-no-swipe-back=\{props\.placement === "inline" \? undefined : ""\}/);
    assert.match(read("deliverables/adapters/Model3dAdapter.tsx"), /<div class="dla-3d-host" data-no-swipe-back=\{props\.placement === "inline" \? undefined : ""\}/);
    // While Pill's PDF editor edits, every drag in the view is the editor's (a stroke, a box, a mark moved, a tool
    // row pulled along): the whole adapter keeps the touch until Done. Held by behaviour, the shell's own \`mayStart\`
    // asked at the edge strip over the page and the editor's bar, read and editing: pdf-editor-browser.test.mjs.
    // Read, a PDF's page is boxed by a drag only while Notes annotates: at rest the edge still goes Back.
    assert.match(read("deliverables/adapters/PdfAdapter.tsx"), /data-annotating=\{annotating\(\) \? "" : undefined\}[\s\S]{0,160}?data-no-swipe-back=\{annotating\(\) \? "" : undefined\}/);
    // A deck: the slide in view dragged along the filmstrip, a picked shape dragged by its body or a handle. Each says
    // so exactly where deck.css gives it the touch (`touch-action:none`).
    const deck = read("deliverables/office/PresentationEditor.tsx");
    assert.match(deck, /data-no-swipe-back=\{i\(\) === active\(\) && editable\(\) && slides\(\)\.length > 1 \? "" : undefined\}/);
    // Iter 3B: any shape in a multi-pick moves the lot, so each picked one keeps the touch (slides-parity.css).
    assert.match(deck, /data-no-swipe-back=\{pickedKeys\(\)\.has\(h\(\)\.key\) && h\(\)\.transformable && editable\(\) \? "" : undefined\}/);
    assert.match(deck, /class=\{\["dlv-od-sel",[\s\S]{0,700}?data-no-swipe-back=""\s+aria-hidden="true"/);
    const deckCss = read("deliverables/office/css/deck.css");
    assert.match(deckCss, /\n\.dlv-film\[aria-current=true\]\[data-movable=true\]\{touch-action:none\}/);
    assert.match(deckCss, /\n\.dlv-od-hit\.is-selected\.is-movable\{touch-action:none\}/);
    assert.match(read("deliverables/office/slides-parity.css"), /\n\.dlv-od-hit\.is-picked\.is-movable\{touch-action:none\}/);
    // A recording's timeline is a slider, which the shell keeps for itself already.
    assert.match(read("deliverables/adapters/MediaAdapter.tsx"), /class="dla-track"\s+[\s\S]{0,80}?role="slider"/);
  });

  test("a workbook's filter list is the kit's sheet from the foot on a phone: its grab, pulled down to dismiss, on the keys while its search is typed in", () => {
    const code = read("deliverables/office/SpreadsheetEditor.tsx");
    assert.match(code, /<PopoverContent class=\{props\.placement === "mobile" \? "pop upop dlv-menu dlv-filter-pop pksh" : "pop upop dlv-menu dlv-filter-pop"\} side="bottom" align="start"/);
    const css = read("deliverables/office/css/sheet-po2b.css");
    const rule = css.match(/\n\.pop\.upop\.dlv-filter-pop\.pksh\{([^}]*)\}/)?.[1] ?? "";
    for (const part of [
      "inset:auto 0 var(--kb,0px) 0 !important",
      "inline-size:100%",
      "max-inline-size:none",
      "max-block-size:min(85dvh,calc(var(--app-h,100dvh) - var(--_sheet-gap,56px)))",
      "padding:8px calc(16px + var(--u-safe-r,0px)) max(16px,var(--u-safe-b,env(safe-area-inset-bottom,0px))) calc(16px + var(--u-safe-l,0px))",
      "border-radius:var(--_sheet-r,20px) var(--_sheet-r,20px) 0 0",
      "box-shadow:var(--_sheet-edge,0 0 0 transparent),0 -8px 24px -12px var(--shade)",
    ])
      assert.ok(rule.includes(part), `the sheet's rule says ${part}: ${rule}`);
    // The kit's sheet in every part, as the thread's pickers are (app.css): the same grab, the same way in, never under
    // a finger; and the kit drags it by its top and dismisses it as Escape does (kit/sheetDrag.ts, run by
    // sheet-drag.test.mjs).
    const picker = read("design/app.css");
    assert.match(picker, /\n\.bd :is\(\.pkp,\.hp\)\.upop\.pksh::before\{content:"";display:block;width:36px;height:4px;margin:0 auto 8px;border-radius:2px;background:var\(--_sheet-grab\)\}/, "the pickers' grab, which this one matches");
    assert.match(css, /\n\.pop\.upop\.dlv-filter-pop\.pksh::before\{content:"";flex:none;align-self:center;inline-size:36px;block-size:4px;margin-block-end:-2px;border-radius:2px;background:var\(--_sheet-grab\)\}/, "8px over it and 8px under, the list's own gap being 10px");
    assert.match(css, /\n@media \(prefers-reduced-motion:no-preference\)\{\.pop\.upop\.dlv-filter-pop\.pksh:not\(\[data-settled\]\)\{animation:u-up var\(--_sheet-t,320ms\) var\(--u-ease-nav\) both\}\}/);
    assert.match(read("kit/sheetDrag.ts"), /export const DELEGATED = "[^"]*, \.dlv-filter-pop\.upop\.pksh";/);
    // Wired by the shell wherever a finger can pull it (a touch screen, or once one is said or touched).
    const shell = read("shell/viewport.ts");
    assert.match(shell, /off = typeof KeyboardEvent !== "undefined" \? wireSheetDrags\(document\) : null;/);
    assert.match(shell, /offs\.push\(sheetDragsOnTouch\(\)\);/);
    // Its list keeps a fling to itself: past its end, the grid behind the sheet never scrolls.
    assert.match(css, /\n\.dlv-filter-list\{[^}]*overflow:auto;overscroll-behavior:contain;/);
    // A finger's rows and actions.
    assert.match(css, /\n\.dlv-filter-pop\.pksh \.dlv-filter-item\{min-block-size:44px;/);
    assert.match(css, /\n\.dlv-filter-pop\.pksh \.dlv-filter-actions>\.dlv-btn\{flex:1 1 0\}/);
    // The app's own sheet presentation: the page dimmed behind every `pksh` with the kit's scrim (a token since the
    // native sheets, #26622: named here, so a clear backdrop never passes), and the keyboard's slide knows this one.
    assert.match(read("design/app.css"), /\n\.bd \.upop\.pksh::backdrop\{background:var\(--u-scrim,/);
    const feet = read("shell/viewport.ts").match(/const FOOT = \[([\s\S]*?)\]\.join\(", "\);/)?.[1] ?? "";
    assert.ok(feet.includes('".dlv-filter-pop.pksh"'), "the filter sheet is slid with the keys");
    assert.ok(feet.includes('".pkp.upop.pksh"'), "as the thread's pickers are");
  });

  test("a PDF's row too narrow for its Find field is one line: Find is a glyph at the row's end, its field drawn only while asked for", () => {
    const code = read("deliverables/adapters/PdfAdapter.tsx");
    // Narrow is the row's own measured width (docs.ts `pdfFindOnAsk`, run in deliverables-adapters.test.mjs): a phone
    // always, the Side Panel, a tablet upright and a side of Compare too. The row is the adapter's root, whose width no
    // scrollbar inside it changes.
    assert.match(code, /const findOnAsk = createMemo\(\(\) => pdfFindOnAsk\(props\.placement, rowW\(\)\)\);/);
    assert.match(code, /if \(root\) setRowW\(root\.clientWidth\);/);
    assert.match(code, /data-find=\{findOnAsk\(\) \? "ask" : undefined\}\s+ref=\{\(el\) => \{\s*root = el;\s*ro\?\.observe\(el\);\s*setRowW\(el\.clientWidth\);\s*\}\}/);
    assert.match(code, /<Show when=\{findOnAsk\(\)\}>\s*<span class="dla-tools-end">\s*<Tool icon="i-search" label="Find" pressed=\{findOpen\(\)\} onClick=\{toggleFind\} \/>\s*<\/span>\s*<\/Show>\s*<Show when=\{!findOnAsk\(\) \|\| findOpen\(\)\}>\s*<form\s+class="dla-search"\s+role="search"/);
    // A field that still holds a word (typed in a wide row since narrowed) stays drawn: nothing is found unseen.
    assert.match(code, /const findOpen = \(\) => finding\(\) \|\| query\(\) !== "";/);
    // Fit width is drawn on a phone only once the page is zoomed: at rest its row is its pages, its zoom and Find.
    assert.match(code, /const phone = \(\) => props\.placement === "mobile";/);
    assert.match(code, /<Show when=\{!\(phone\(\) && fitWidth\(\)\)\}>\s*<Tool icon="i-fit-w" does="fit-width" label="Fit width" pressed=\{fitWidth\(\)\} onClick=\{\(\) => setFitWidth\(true\)\} \/>\s*<\/Show>/);
    assert.match(adapters, /\n\.dla-pdf\[data-placement="mobile"\] \.dla-pageno input\{width:44px\}/);
    assert.match(adapters, /\n\.dla-pdf\[data-placement="mobile"\] \.dla-zoom\{display:none\}\n@container dlv \(max-width:459px\)\{\.dla-pdf \.dla-zoom\{display:none\}\}/);
    // Asked for, the field takes the keys; put away (the glyph again, or Escape in the field), nothing stays found.
    const toggle = code.slice(code.indexOf("const toggleFind = () => {"), code.indexOf("/** The current page's text spans holding the query, highlighted. */"));
    // Drawn and focused inside the tap itself (the app's `flush()` way): iOS raises the keys only for such a focus.
    assert.match(toggle.replace(/^\s*\/\/.*$/gm, ""), /if \(!findOpen\(\)\) \{\s*setFinding\(true\);\s*flush\(\);\s*return void findField\?\.focus\(\);\s*\}/);
    assert.doesNotMatch(toggle, /requestAnimationFrame|setTimeout/);
    assert.match(toggle, /setFinding\(false\);\s*setQuery\(""\);\s*setHits\(null\);/);
    assert.match(toggle, /classList\.remove\("highlight"\)/);
    assert.match(code, /if \(e\.isComposing \|\| e\.keyCode === 229 \|\| e\.key !== "Escape" \|\| !findOnAsk\(\)\) return;\s*e\.preventDefault\(\);\s*e\.stopPropagation\(\);\s*toggleFind\(\);\s*root\?\.querySelector<HTMLButtonElement>\("\.dla-tools-end > \.dla-tool"\)\?\.focus\(\);/);
    // What the PDF engine's lane reads off this row stays as it was.
    assert.match(code, /<Tool icon="i-chev" label="Next page"/);
    assert.match(code, /<label class="dla-pageno" dir="ltr">/);
    assert.match(code, /<span class="dla-readout">\{`of \$\{pages\(\) \|\| "…"\}`\}<\/span>/);
    // The asked-for field is the row's second line, the row's width.
    assert.match(adapters, /\n\.dla-pdf\[data-find="ask"\] \.dla-search\{flex:1 1 100%;margin:0;padding:0\}/);
    assert.match(adapters, /\n\.dla-pdf\[data-find="ask"\] \.dla-search input\{width:100%\}/);
    assert.match(adapters, /\n\.dla-tools-end\{margin-inline-start:auto\}/);
  });

  test("a search field's clear is the surface's own cross, never the browser's", () => {
    assert.match(surface, /\n:is\(\.dlv input\[type=search\],\.dlv-filter-search\)::-webkit-search-cancel-button\{display:none\}/);
    // The sprite's own cross (`FieldClear`), in the field's ink, there only while the field holds words.
    assert.match(read("deliverables/adapters/shared.tsx"), /export function FieldClear\(\)[\s\S]*?tabindex=\{-1\}\s*aria-hidden="true"[\s\S]*?<Glyph i="i-x" \/>/);
    assert.match(surface, /\n\.dlv-clear\{[^}]*color:inherit;opacity:\.6;/);
    assert.match(surface, /\ninput:where\(\[type\]\):placeholder-shown~\.dlv-clear\{display:none\}/);
    // Under a finger it is larger to press.
    const coarse = surface.slice(surface.indexOf("@media (pointer:coarse){"));
    assert.match(coarse, /\n {2}\.dlv-clear\{inset-inline-end:2px;width:32px;height:32px\}/);
    // Every search field has one right after it.
    for (const f of ["adapters/PdfAdapter.tsx", "adapters/DataGridAdapter.tsx", "office/SpreadsheetEditor.tsx"]) {
      const code = read(`deliverables/${f}`);
      assert.equal((code.match(/<FieldClear \/>/g) ?? []).length, (code.match(/type="search"/g) ?? []).length, f);
    }
    // Every search field of the layer is under one of the two names.
    assert.match(read("deliverables/office/SpreadsheetEditor.tsx"), /<input class="dlv-input dlv-filter-search" type="search"/);
  });

  test("a find field's return key says Search", () => {
    assert.match(read("deliverables/DeliverableSurface.tsx"), /aria-label="Find"\s+placeholder="Find"\s+enterkeyhint="search"/);
    assert.match(read("deliverables/adapters/PdfAdapter.tsx"), /type="search"\s+placeholder="Find"\s+enterkeyhint="search"/);
    assert.match(read("deliverables/office/SpreadsheetEditor.tsx"), /aria-label="Find in sheet"\s+placeholder="Find"\s+enterkeyhint="search"/);
  });

  test("the view-only disclosure says its words beside its icon on a phone, where no tip shows", () => {
    const code = read("deliverables/office/CapabilityDisclosure.tsx");
    assert.match(code, /<PopoverTrigger class="dlv-tool is-icon dlv-cap-pill" data-cap-scope=\{props\.readOnlyWhy \? "whole" : "partial"\} aria-label=\{`\$\{word\(\)\}: what can be edited`\} title=\{word\(\)\}>\s*<Ic i="i-eye" \/>\s*(?:\{\/\*[\s\S]*?\*\/\}\s*)?<span class="dlv-cap-word">\{word\(\)\}<\/span>\s*<\/PopoverTrigger>/);
    const css = read("deliverables/office/css/office.css");
    assert.match(css, /\n\.dlv-cap-word\{display:none\}/);
    assert.match(css, /\n\.dlv\[data-placement=mobile\] \.dlv-cap-pill\{width:auto;gap:6px;padding:0 12px 0 10px\}/);
    assert.match(css, /\n\.dlv\[data-placement=mobile\] \.dlv-cap-word\{display:inline;font:var\(--u-t-small\);white-space:nowrap\}/);
  });

  test("what the document holds keeps its own size: a to-do's box is never a 44px control, a diagram scrolls in its own box", () => {
    const css = noComments(read("deliverables/adapters/adapters.css"));
    // The 44px floor is for the adapter's own controls. A checkbox or a radio (a to-do in a Markdown file, a form's box
    // on a PDF page) is left out of it, at no weight: the floor's rule weighs what it did.
    const floor = ":is(.dla-tool,input:where(:not([type=checkbox],[type=radio])),select,.dla-review-chip)";
    // A pin on a page, a picture or a model paints its 22px number on a phone too (its press is a finger's invisible
    // reach, adapters.css): only a line's, a quote's and a track's number keep the floor, at no weight (`:where`).
    assert.ok(css.includes(`\n.dla[data-placement="mobile"] ${floor},.dla[data-placement="mobile"] :where(:not(.dla-pin))>.dla-pin-n{min-height:44px;min-width:44px}`), "the phone's floor");
    assert.doesNotMatch(css, /\.dla\[data-placement="mobile"\] \.dla-pin-n\{/, "no 44px number on a phone's page or picture");
    assert.ok(css.includes(`@media (pointer:coarse){.dla ${floor}{min-height:44px;min-width:44px}`), "a finger's floor");
    assert.doesNotMatch(css, /:is\(\.dla-tool,input,select/, "no floor under every input");
    // A to-do's box stands where the marker stood, as in the wiki (`wiki.css`).
    assert.ok(css.includes("\n.dla-md-body [data-markdown=li]:has(>input[type=checkbox]:first-child,>p:first-child>input[type=checkbox]:first-child){list-style:none}"));
    // A file's diagram: the wiki's frame. Its own box scrolls sideways, so the page of words never does; a box holds
    // its place while it is drawn; the parts of the page it splits stand a block's gap apart.
    assert.match(css, /\n\.dla-md-body \.wk-blk\{display:grid;grid-template-columns:minmax\(0,1fr\);gap:8px;min-width:0;margin:0\}/);
    assert.match(css, /\n\.dla-md-body \.wk-mmd-x\{min-width:0;max-width:100%;[^}]*overflow-x:auto;overflow-y:hidden;overscroll-behavior-x:contain;/);
    assert.match(css, /\n\.dla-md-body \.wk-mmd-i\{display:block;max-width:none;height:auto\}/);
    assert.match(css, /\n\.dla-md-body \.wk-mmd-w\{display:block;height:160px;/);
    // The waiting box breathes as a film's does while it loads, where motion is welcome (the layer stills it otherwise).
    assert.ok(css.includes("\n@media (prefers-reduced-motion:no-preference){.dla-md-body .wk-mmd-w{animation:dla-wait-pulse 1.6s ease-in-out infinite}}"));
    assert.match(css, /\n@keyframes dla-wait-pulse\{/);
    assert.match(css, /\n@media \(prefers-reduced-motion:reduce\)\{\.dla \*\{transition:none!important;animation:none!important\}\}/);
    assert.match(css, /\n\.dla-md-part\+\.dla-md-part\{margin-top:12px\}/);
    // Beside a thread and on a phone (under 520px of surface) the box's own margin is the bar's 12px.
    assert.match(css, /\n@container dlv \(max-width:519px\)\{\.dla-md-body \.wk-mmd-x\{padding:12px\}\}/);
    // The larger view's button: its glyph on the box's edge, its press area (the kit's `.u-ib`) past it.
    assert.ok(css.includes("\n.dla-md-body .wk-zoom{flex:none;margin-inline-end:calc((var(--u-ic) - var(--u-tap)) / 2)}"));
    // No ring on the box that scrolls (waves/active #14745), and nothing but the kit's tokens in the frame.
    const frame = css.match(/\n\.dla-md-body \.wk-[a-z-]+\{[^}]*\}/g) ?? [];
    assert.ok(frame.length >= 9, `the frame's rules: ${frame.length}`);
    for (const rule of frame) {
      assert.doesNotMatch(rule, /outline/, rule);
      assert.doesNotMatch(rule, /var\(--(?!u-)/, `only --u-* tokens: ${rule}`);
    }
    // The classes are the diagram block's own: a rename there would leave these rules holding nothing.
    const block = read("wiki/Mermaid.tsx");
    for (const cls of ['class="wk-blk wk-mmd"', 'class="wk-mmd-x"', 'class="wk-mmd-i"', 'class="wk-mmd-w"', 'class="wk-cap"', 'class="wk-cap-t"', 'class="u-ib wk-zoom"', 'class="wk-blk-x"', 'class="wk-blk-why"', 'class="wk-blk-src"'])
      assert.ok(block.includes(cls), `the diagram block draws ${cls}`);
    assert.match(read("deliverables/adapters/CodeAndDocsAdapter.tsx"), /<div class="dla-md-part" data-at=\{String\(p\.start\)\}[^\n]*>\s*\{p\.t === "mermaid" \? <MermaidBlock source=\{p\.source\} \/> :/);
  });
});

// ------------------------------------------------------------- DL-3B Track 3B-B P2 fixes (waves/active #29545)

/** The body of the first `@media (pointer:coarse){…}` block in `css` that holds `needle`, its braces counted. */
function coarseBlockWith(css, needle) {
  const open = "@media (pointer:coarse){";
  for (let at = css.indexOf(open); at >= 0; at = css.indexOf(open, at + 1)) {
    let depth = 1;
    let j = at + open.length;
    for (; j < css.length && depth > 0; j++) {
      if (css[j] === "{") depth++;
      else if (css[j] === "}") depth--;
    }
    const body = css.slice(at + open.length, j - 1);
    if (body.includes(needle)) return body;
  }
  return "";
}

describe("a finger's press on a workbook's filter and its notes is 44 by 44 (#29302, #29450)", () => {
  test("P2-1: a filtered sheet's header row is 45px under a finger, so the filter button and its touch area are 44 whole", () => {
    const coarse = coarseBlockWith(noComments(read("deliverables/office/css/sheet-po2b.css")), ".dlv-filter-btn::after");
    // The collapsed 1px border takes a pixel of the row: 44 gave the button 43.
    assert.match(coarse, /\.dlv-grid\[data-has-filter\] thead tr th\{block-size:45px\}/);
    assert.match(coarse, /\.dlv-filter-btn\{inset-block:0;block-size:auto;margin:0\}/, "the button fills the cell's own box, top to bottom");
    assert.match(coarse, /\.dlv-filter-btn::after\{content:"";position:absolute;inset-block:0;inset-inline-end:0;inline-size:44px;min-block-size:44px\}/, "its touch area: 44 wide, 44 tall, inside the header row");
    assert.doesNotMatch(coarse, /thead th\{block-size:44px\}/);
  });

  test("P2-4: a note marker keeps its 28px badge with a 44px touch area that reaches past its cell, under the sheet's sticky heads", () => {
    const css = noComments(surface);
    const coarse = coarseBlockWith(css, ".dlv-marker.dlv-marker{");
    assert.match(coarse, /\.dlv-marker\.dlv-marker\{min-width:28px;height:28px;border-radius:14px;line-height:28px;z-index:2\}/, "the crisp 28px badge, over the next cells");
    assert.match(coarse, /\.dlv-marker::after\{content:"";position:absolute;inset:50% auto auto 50%;inline-size:44px;block-size:44px;transform:translate\(-50%,-50%\)\}/);
    assert.match(coarse, /\.dlv-grid td\.has-note\{overflow:visible\}/, "a noted cell lets its marker's touch area out, as a list or fill cell does");
    assert.match(coarse, /\.dlv-para \.dlv-marker,\.dlv-slide-markers \.dlv-marker\{position:relative;inset:auto\}/, "a paragraph's and a slide's markers hold their own touch area, never offset by the cell marker's corner");
    // Review 1 Minor 3: side by side, touch areas never reach the next badge; a slide's markers stay under the deck's own
    // selection and handles.
    assert.match(coarse, /\.dlv-slide-markers\{gap:16px\}/);
    assert.match(coarse, /\.dlv-para \.dlv-marker\{margin-inline-start:16px\}/);
    assert.match(coarse, /\.dlv-slide-markers \.dlv-marker\{z-index:auto\}/);
    // The sheet's heads stay over a marker scrolled under them; the grid's layers stay inside it (the Notes sheet, 3,
    // lies over the whole grid).
    assert.match(css, /\n\.dlv-grid\{isolation:isolate;/);
    assert.match(css, /\n\.dlv-grid th\{position:sticky;top:0;z-index:5;/);
    assert.match(css, /\n\.dlv-grid tbody th\{left:0;top:auto;z-index:4\}/);
    assert.match(css, /\n\.dlv-grid \.dlv-corner\{left:0;z-index:6\}/);
    assert.doesNotMatch(coarse, /\.dlv-grid[^{}]*(?:th|\.dlv-corner)\{z-index/, "a finger's heads are layered as a mouse's");
    // The cell's words clip in their own box once the cell no longer clips.
    assert.match(css, /\n\.dlv-grid \.dlv-cell-v\{display:block;overflow:hidden;text-overflow:ellipsis;white-space:inherit\}/);
  });
});
