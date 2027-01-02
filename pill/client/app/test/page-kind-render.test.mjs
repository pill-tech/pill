// A page an ask brings, drawn as what it is written in (waves/active #38839, itm_01MAAMD3G6): a web page (`kind: "html"`)
// in its own sandboxed frame (`viz/HtmlView`), its script run there and its styles its own; plain text (`kind: "text"`)
// as it is; Markdown as before. A web page's styles and script are never read as Markdown (indented CSS once showed as
// numbered code, `* { … }` as a bullet) on the ask, in Review's Expanded view, or in the Deliverable Surface, which opens
// a web page as `text/html` and plain text as `text/plain`. A note on a web page's element is kept on the page
// (`note.add`), and one the hub refuses keeps its words and says why.
//
// In a real browser, on the ask's own screen: page-kind-render-browser.test.mjs.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";
import { saidAtOnce } from "./said-late.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const J = JSON.stringify;
const src = (rel) => saidAtOnce(asEnglish(readFileSync(resolve(SRC, rel), "utf8"), { tr: "" }));

const K = await load("asks/pageKind");

test("a page's kind: a web page, plain text, or Markdown (anything else)", () => {
  for (const k of ["html", "HTML", " htm ", "text/html", "Text/HTML"]) assert.equal(K.pageKindOf(k), "html", k);
  for (const k of ["text", "plain", "txt", "text/plain", " TEXT "]) assert.equal(K.pageKindOf(k), "text", k);
  for (const k of ["markdown", "md", "", "  ", "text/markdown", "pdf", undefined, null, 3, {}, []]) assert.equal(K.pageKindOf(k), "markdown", J(k));
  // The page itself, as the hub's read gives it.
  assert.equal(K.pageKindOf({ id: "pag_1", kind: "html", title: "Board" }), "html");
  assert.equal(K.pageKindOf({ kind: "text" }), "text");
  assert.equal(K.pageKindOf({ kind: 7 }), "markdown");
  assert.equal(K.pageKindOf({}), "markdown");
});

test("a page's view id is one a view takes (letters, digits, `_`, `-`, `.`, at most 80)", () => {
  const ok = /^[A-Za-z0-9_.-]{1,80}$/;
  assert.equal(K.pageViewId("pag_01MAAM5G6C1YCN97WWZ8XNV912", 3), "pag_01MAAM5G6C1YCN97WWZ8XNV912-v3");
  assert.match(K.pageViewId("pag 1/<x>", 2), ok);
  assert.match(K.pageViewId("x".repeat(200), 12), ok);
  assert.match(K.pageViewId("", 0), ok);
  assert.match(K.pageViewId("///", 0), ok);
  assert.notEqual(K.pageViewId("pag_a", 1), K.pageViewId("pag_a", 2), "each version a view of its own");
});

test("the ask's page: a web page in its frame, plain text as it is, Markdown picked as before", () => {
  const s = src("asks/PageReview.tsx");
  assert.match(s, /import \{ HtmlView, HtmlViewTracks, type HtmlViewApi, type HtmlViewHost, type HtmlViewStatus \} from "\.\.\/viz\/HtmlView";/);
  assert.match(s, /const kind = \(\) => pageKindOf\(read\(\)\?\.page\);/);
  // A web page: its own frame, its notes kept on the page on the newest version of an open ask, read only otherwise.
  const html = /<Match when=\{kind\(\) === "html"\}>([\s\S]*?)<\/Match>/.exec(s)?.[1] ?? "";
  assert.match(html, /<div class="pgr-c is-html">/);
  assert.match(html, /<HtmlView\s/);
  assert.match(html, /spec=\{\{ id: pageViewId\(props\.page, r\(\)\.version\), title: title\(\), html: r\(\)\.content, height: props\.full \? 520 : 360 \}\}/);
  assert.match(html, /thread=\{str\(r\(\)\.page\.thread\) \|\| props\.ask \|\| props\.page\}/);
  assert.match(html, /to=\{canNote\(\) \? \{ kind: "page", page: props\.page, version: r\(\)\.version, \.\.\.\(props\.ask \? \{ ask: props\.ask \} : \{\}\) \} : null\}/);
  assert.match(html, /\btools\b/);
  assert.match(html, /\bfit\b/);
  assert.match(html, /inlineTitle=\{false\}/, "named once, by the page's own header");
  assert.doesNotMatch(html, /PickPage|Words|raw=/, "never the Markdown reader, nor a Markdown fallback");
  // The page alone in its frame: its tools are the page's own header's (one line with its name), never a bar over the
  // page nor one under it. The header is told how the view is drawn and handed its Pick and its Full screen.
  assert.match(html, /\bhideInlineBar\b/);
  for (const k of ["width", "onWidthChange", "theme", "onThemeChange", "onStatus", "onReady", "onLeaveFull"]) assert.match(html, new RegExp(`${k}=\\{viewHost\\.${k}\\}`), k);
  assert.match(html, /onWholeNote=\{canNote\(\) \? viewHost\.onWholeNote : undefined\}/, "the whole deliverable offered only where a note can be added");
  assert.match(s, /onStatus: \(s\) => setViewNow\(s\),/);
  assert.match(s, /onReady: \(api, ended\) => \{\s*if \(api\) setViewApi\(\(\) => api\);\s*else if \(untrack\(viewApi\) === ended\) setViewApi\(null\);\s*\},/);
  assert.match(s, /onLeaveFull: \(\) => fullButton\?\.focus\(\{ preventScroll: true \}\),/);
  assert.match(s, /onWholeNote: \(\) => begin\(\{ anchor: null, where: "The whole deliverable" \}\),/);
  assert.match(s, /const viewTools = \(\) => kind\(\) === "html" && !!read\(\) && !!viewNow\(\) && !viewNow\(\)!\.gone;/);
  const head = /<div class="pgr-h">([\s\S]*?)\n      <\/div>/.exec(s)?.[1] ?? "";
  assert.match(head, /<span class=\{\{ "pgr-a": true, "is-view": viewTools\(\) \}\}>/);
  assert.match(head, /<Show when=\{viewTools\(\)\}>[\s\S]{0,260}<span class="pgr-v" role="group" aria-label="View">\s*<HtmlViewTracks narrow=\{viewNow\(\)!\.narrow\} dark=\{viewNow\(\)!\.dark\} onWidth=\{setViewWidth\} onTheme=\{setViewTheme\} \/>/);
  // Its Note: a toggle (pressed, the next element pressed in the page is picked) that keeps its word, so nothing beside
  // it moves as it is pressed.
  assert.match(head, /<Show when=\{canNote\(\) && viewTools\(\)\}>[\s\S]{0,460}class=\{\{ btn: true, ton: true, "pgr-note": true, "is-on": picking\(\) \}\} aria-pressed=\{picking\(\) \? "true" : "false"\} disabled=\{!!pending\(\)\} onClick=\{\(\) => viewApi\(\)\?\.pick\(!picking\(\)\)\}>\s*<Ic i="i-pick" class="ic s" \/>\s*Note\s*<\/button>/);
  // Full screen where Expand stands on every other page, the keyboard given back to it.
  assert.match(head, /<Show when=\{viewTools\(\)\}>[\s\S]{0,200}<button type="button" class="btn ghost pgr-full" aria-label="Full screen" title="Full screen" ref=\{\(el: HTMLButtonElement\) => \(fullButton = el\)\} onClick=\{\(\) => viewApi\(\)\?\.enterFull\(\)\}>/);
  // Plain text: as written.
  const text = /<Match when=\{kind\(\) === "text"\}>([\s\S]*?)<\/Match>/.exec(s)?.[1] ?? "";
  assert.match(text, /<pre class="pgr-txt">\{r\(\)\.content\}<\/pre>/);
  assert.match(text, /<div class="pgr-c is-text"/, "no marks gutter: nothing is marked on plain text");
  assert.doesNotMatch(text, /PickPage|Words/);
  // Markdown: the reader it always had, in the Switch's fallback.
  assert.match(s, /fallback=\{\s*<div class=\{\{ "pgr-c": true, on: noting\(\) \}\}[^>]*>\s*<PickPage content=\{r\(\)\.content\} id=\{`\$\{props\.id\}-w`\} on=\{noting\(\) && !pending\(\)\} onPick=\{pick\} marks=\{here\(\)\} project=\{project\(\)\} noteTo=\{pictureNotes\(\)\} \/>/);
  assert.equal((s.match(/<PickPage /g) ?? []).length, 1, "one PickPage: Markdown's");
  // Add notes (picking words) is Markdown's; plain text, with nothing to pick, takes a note on the whole deliverable at
  // once; a web page's is offered beside its Pick (HtmlView's `onWholeNote`), so its header keeps one Note.
  assert.match(s, /<Show when=\{canNote\(\) && kind\(\) === "markdown"\}>[\s\S]{0,400}\{noting\(\) \? "Finish notes" : "Add notes"\}/);
  assert.match(s, /<Show when=\{canNote\(\) && kind\(\) === "text" && !pending\(\)\}>[\s\S]{0,400}onClick=\{\(\) => begin\(\{ anchor: null, where: "The whole deliverable" \}\)\}[\s\S]{0,120}Note on the whole deliverable/);
  assert.equal((head.match(/Note on the whole deliverable/g) ?? []).length, 1, "in the header, plain text's alone");
  assert.match(s, /<Show when=\{noting\(\) && !pending\(\) && kind\(\) === "markdown"\}>/);
  // Expand: never for a web page (its frame has Full screen); it says what the page is written in.
  assert.match(s, /<Show when=\{read\(\) && kind\(\) !== "html"\}>\s*<button type="button" class="btn ghost" onClick=\{full\}>/);
  assert.match(s, /project: project\(\), pageKind: str\(r\.page\.kind\) \|\| undefined \}/);
});

test("Review's Expanded view draws a page as what it is written in", () => {
  const s = src("review/Review.tsx");
  assert.match(s, /export type Subject = \{ kind: "page"; [^}]*pageKind\?: string \};/);
  assert.match(s, /const kind = \(\) => pageKindOf\(s\(\)\.pageKind\);/);
  const html = /<Match when=\{kind\(\) === "html"\}>([\s\S]*?)<\/Match>/.exec(s)?.[1] ?? "";
  assert.match(html, /<HtmlView\s/);
  assert.match(html, /html: s\(\)\.content/);
  assert.match(html, /to=\{sink\(\) \?\? draft\(\) \?\? null\}/);
  assert.match(html, /\btools\b[\s\S]*\bfit\b/);
  assert.match(html, /inlineTitle=\{false\}/);
  assert.match(html, /Defense in depth/);
  assert.doesNotMatch(html, /PickPage|Words/);
  const text = /<Match when=\{kind\(\) === "text"\}>([\s\S]*?)<\/Match>/.exec(s)?.[1] ?? "";
  assert.match(text, /<pre class="pgr-txt">\{s\(\)\.content\}<\/pre>/);
  assert.doesNotMatch(text, /PickPage|Words/);
  assert.match(s, /<Show when=\{canNote\(\) && kind\(\) === "markdown"\}>\s*<button type="button" class=\{\{ btn: true, ton: !noting\(\), pri: noting\(\) \}\}/, "Add notes: Markdown's alone");
});

test("a note on a web page's element is kept on the page; one refused opens its box again with its words, or waits its turn (M1)", () => {
  const s = src("viz/HtmlView.tsx");
  assert.match(s, /import \{ keepRefusedPageNote, refusedPageRev, takeRefusedPageNote \} from "\.\/refusedPageNotes";/);
  assert.match(s, /onAdd=\{\(text, voice\) => \{/);
  assert.match(s, /if \(to && typeof to === "object" && to\.kind === "page"\) return addOnPage\(to, p, anchor, text, voice\);/);
  const add = /const addOnPage = ([\s\S]*?)\n {2}\};\n/.exec(s)?.[1] ?? "";
  // Kept at once, and the box closes at once: an answer that comes late never closes a box opened since.
  assert.match(add, /const sent = addPageNote\(page, version, \{ \.\.\.anchor, page, version \}, text, voice\);\s*drop\(\);\s*void sent\.then\(/);
  assert.match(add, /return true;\s*$/, "the box is done with at once");
  assert.doesNotMatch(add, /await /, "never waits on the hub with the box open");
  assert.match(add, /if \(!refused\) return void to\.onChanged\?\.\(\);/);
  // Refused while the view is still where notes go on that version, nothing else picked: its box again, its words, why.
  assert.match(add, /if \(alive && !parked\(\) && !closed && ok\(\) && !picked\(\) && !picking\(\) && !props\.busy && samePageSink\(page, version\)\) \{\s*draft = \{ text, spoken: voice \};\s*setWhy\(refused\);\s*(\/\/.*\n\s*)*setPicked\(\{ \.\.\.p \}\);\s*return;\s*\}/);
  // Otherwise: kept in turn for the page, why said where the page is still on screen, and a toast with View to the ask.
  assert.match(add, /keepRefusedPageNote\(page, \{ picked: p, text, voice, why: refused, ask \}\);\s*(\/\/.*\n\s*)*if \(alive && !closed && !picked\(\) && !picking\(\) && !props\.busy && pageSink\(\)\?\.page === page\) setWhy\(refused\);/, "why said only while no other box is open (Minor 3)");
  assert.match(add, /toast\(\{\s*text: "Note not added",\s*subtitle: `“\$\{short\(text, 60\)\}” \$\{refused\}`,\s*tone: "fault",\s*actions: ask \? \[\{ label: "View", run: \(\) => openAsk\(ask, \{ under: null \}\) \}\] : undefined,\s*\}\);/);
  // Opened in turn wherever the page's notes go and nothing else is picked or being picked; Cancel clears why (drop).
  // Nor while its host's own note box is open (#48259 N2): `busy`, never two boxes at once.
  assert.match(s, /return !parked\(\) && ps && ok\(\) && !gone\(\) && !picked\(\) && !picking\(\) && !props\.busy \? \{ page: ps\.page, ask: ps\.ask, rev \} : null;/);
  // Scoped by ask (#46831 residuals, as PageReview's own): coming free, the first kept whichever ask; staying free, a
  // note kept since opens only in a view of the ask it was written for, so another ask's view never takes it.
  assert.match(s, /const before = was;\s*was = free;\s*if \(!free \|\| closed\) return;\s*const stayed = before !== null && before\.page === free\.page && before\.ask === free\.ask;\s*if \(stayed && before\.rev === free\.rev\) return;/);
  assert.match(s, /const r = untrack\(\(\) => takeRefusedPageNote\(free\.page, stayed \? \{ ask: free\.ask \} : undefined\)\);\s*if \(!r\) return;\s*restoredOn = untrack\(docBasis\);\s*draft = \{ text: r\.text, spoken: r\.voice \};\s*setWhy\(r\.why\);\s*setPicked\(\{ \.\.\.r\.picked \}\);/, "a copy: a box of its own");
  // #48259 m1: PageReview keeps its own the same way, pinned here beside HtmlView's so the two never drift apart.
  const pr = src("asks/PageReview.tsx");
  assert.match(pr, /\? \{ page: props\.page, ask: props\.ask, rev \} : null;/);
  assert.match(pr, /const before = was;\s*was = free;\s*if \(!free\) return;\s*const stayed = before !== null && before\.page === free\.page && before\.ask === free\.ask;\s*if \(stayed && before\.rev === free\.rev\) return;/);
  assert.match(pr, /const r = untrack\(\(\) => takeRefused\(free\.page, stayed \? \{ ask: free\.ask \} : undefined\)\);\s*if \(!r\) return;/);
  assert.match(s, /onCancel=\{drop\}/);
  // A note opened again on a page drawn anew (back on the newest version) is never dropped by that page's own reset.
  assert.match(s, /createEffect\(docBasis, \(b\) => \{\s*if \(!based\) return void \(based = true\);\s*if \(restoredOn !== b\) drop\(\);\s*restoredOn = "";/);
  // Review 1 P2: only the box drawn last holds the words; a box gone since says nothing more.
  assert.match(s, /const box = \+\+boxSeq;/);
  assert.match(s, /onDraftChange=\{\(text, spoken\) => \{\s*if \(box === boxSeq\) draft = \{ text, spoken \};\s*\}\}/);
  const cmb = src("attach/CommentBox.tsx");
  assert.match(cmb, /let disposed = false;\s*onCleanup\(\(\) => \(disposed = true\)\);/);
  assert.match(cmb, /finally \{\s*if \(!disposed\) setSaving\(false\);\s*\}/);
  assert.match(cmb, /if \(disposed \|\| taken === false\) return;/);
  // Minor 4: one way to cut a note's words, shared.
  assert.match(src("asks/pageNotes.ts"), /export const short = \(t: string, most: number\) =>/);
  assert.match(s, /import \{ addPageNote, short \} from "\.\.\/asks\/pageNotes";/);
  assert.doesNotMatch(s, /const short = /);
  assert.match(src("asks/PageReview.tsx"), /subtitle: `“\$\{short\(text, 60\)\}” \$\{refused\}`/);
  assert.match(s, /let alive = true;\s*onSettled\(\(\) => \(\) => \(alive = false\)\);/);
  // Why is said where it can be seen when the view sends no events (on an ask, in Review), and cleared with the pick.
  assert.match(s, /<Show when=\{!sendsEvents\(\) && why\(\)\}>\s*<p class="ask-err" role="alert">/);
  assert.match(s, /const drop = \(\) => \{\s*setPicked\(null\);\s*draft = EMPTY_DRAFT;\s*if \(!sendsEvents\(\)\) setWhy\(""\);/);
  assert.match(s, /if \(on\) drop\(\);/, "a new Pick clears it too");
  // The ask a page is read for goes with its notes' sink, for the toast's View.
  assert.match(src("review/Review.tsx"), /export type Sink = \{ kind: "page"; page: string; version: number; ask\?: string; onChanged\?: \(\) => void \}/);
  assert.match(src("asks/PageReview.tsx"), /to=\{canNote\(\) \? \{ kind: "page", page: props\.page, version: r\(\)\.version, \.\.\.\(props\.ask \? \{ ask: props\.ask \} : \{\}\) \} : null\}/);
  // A host with a bar of its own (an ask's page, the Deliverable Surface): the width and theme it picks win and are told
  // back; inline the view is its page alone (no bar, no foot: `vbare`), full screen keeps its whole bar; the page may
  // fill the room; full screen and Pick are pressed from the host, the keyboard given back to the host's own Full screen.
  assert.match(s, /const chosen = \(\) => props\.width \?\? ownWidth\(\);/);
  assert.match(s, /const setChosen = \(w: "desktop" \| "mobile"\) => \{\s*setOwnWidth\(w\);\s*props\.onWidthChange\?\.\(w\);\s*\};/);
  assert.match(s, /const theme = \(\) => props\.theme \?\? ownTheme\(\);/);
  assert.match(s, /const ownBar = \(inFull: boolean\) => inFull \|\| \(!!props\.tools && !gone\(\) && !props\.hideInlineBar\);/);
  assert.match(s, /const bare = \(inFull: boolean\) => !inFull && !!props\.tools && !!props\.hideInlineBar;/);
  assert.match(s, /class=\{\{ viz: true, vhv: true, vfull: inFull, vbare: bare\(inFull\) \}\}/);
  assert.match(s, /<Show\s*when=\{ownBar\(inFull\)\}/);
  assert.match(s, /const filled = \(inFull: boolean\) => inFull \|\| !!props\.fill;/);
  assert.match(s, /return \{ height: filled\(inFull\) \? undefined : `\$\{height\(\)\}px`, width: f\.width \? `\$\{f\.width\}px` : undefined \};/);
  assert.match(s, /const api: HtmlViewApi = \{ enterFull, pick, busy: \(\) => picking\(\) \|\| !!picked\(\), gone, ok \};\s*props\.onReady\?\.\(api\);\s*(\/\/.*\n\s*)*return \(\) => props\.onReady\?\.\(null, api\);/);
  // One bar, nothing at the foot: Note stands at the end of the view's tools, with Full screen; only a view with no
  // tools (a reply's, a wiki's) keeps its Comment under the page.
  const bar = /<div class="vtb" role="toolbar"[^>]*>([\s\S]*?)\n            <\/div>/.exec(s)?.[1] ?? "";
  assert.match(bar, /<HtmlViewTracks narrow=\{narrow\(\)\} dark=\{dark\(\)\} onWidth=\{setChosen\} onTheme=\{setTheme\} \/>/);
  assert.match(bar, /<span class="vta">\s*<Show when=\{notable\(\)\}>\s*<span class="vpk">\{noteTool\(false\)\}<\/span>\s*<\/Show>\s*<Show when=\{!inFull\}>\s*<button type="button" class="ib" ref=\{\(el: HTMLButtonElement\) => \(fullButton = el\)\} aria-label="Full screen" title="Full screen" onClick=\{enterFull\}>/);
  assert.match(s, /<Show when=\{notable\(\) && !\(ownBar\(inFull\) && props\.tools\) && !bare\(inFull\)\}>\s*<div class="vpk">\{noteTool\(true\)\}<\/div>/);
  // Among a bar's tools Note keeps its word, so nothing beside it moves as it is pressed; alone at a view's foot it
  // reads Cancel while pressed, as it always has.
  assert.match(s, /const noteTool = \(swaps: boolean\) => \([\s\S]{0,260}<Ic i="i-pick" class="ic s" \/>\s*\{swaps && picking\(\) \? "Cancel" : noun\(\)\}/);
  // While an element is being picked among a bar's tools, the page says so over its top, offers the whole deliverable
  // where its host takes such a note (never in full screen, whose box for it is under the view left behind), and ends
  // the pick. A view with no tools (a reply's, a wiki's) keeps its page clear.
  assert.match(s, /<Show when=\{picking\(\) && props\.tools\}>\s*<div class="vph">/);
  assert.match(s, /<Show when=\{!inFull && props\.onWholeNote\}>[\s\S]{0,200}onClick=\{\(\) => \{\s*pick\(false\);\s*props\.onWholeNote\?\.\(\);\s*\}\}/);
  assert.match(s, /<button type="button" class="vph-x" aria-label="Cancel" title="Cancel" onClick=\{\(\) => pick\(false\)\}>/);
  // The tracks: glyphs named by their words, the same component in the view's bar and a host's.
  assert.match(s, /export function ViewTrack\(/);
  assert.match(s, /export function HtmlViewTracks\(/);
  assert.match(s, /<SegmentedControlItem value=\{c\.value\} title=\{c\.label\} disabled=\{props\.disabled\}>\s*<Ic i=\{c\.icon\} \/>\s*<span class="vtw">\{c\.label\}<\/span>/);
  assert.match(s, /\{ value: "desktop", label: "Desktop", icon: "i-laptop" \},\s*\{ value: "mobile", label: "Mobile", icon: "i-phone" \},/);
  assert.match(s, /\{ value: "light", label: "Light", icon: "i-sun" \},\s*\{ value: "dark", label: "Dark", icon: "i-moon" \},/);
  const sprite = src("design/sprite.svg");
  for (const icon of ["i-laptop", "i-phone", "i-sun", "i-moon", "i-eye", "i-code", "i-full", "i-pick"]) assert.match(sprite, new RegExp(`<symbol id="${icon}" viewBox="0 0 24 24">`), `${icon} is a sprite symbol`);
  // Filling its room (full screen, a surface), the page is the stage's own height and scrolls in its frame, drawn
  // smaller or not: a frame that much taller before it is drawn smaller. The stage holds no height of the page's (only
  // a view its page's own height does), so it never scrolls and keeps no bar's room beside the page.
  assert.match(s, /if \(f\.scale < 1\) return \{ width: `\$\{DESKTOP_W\}px`, height: filled\(inFull\) \? `\$\{100 \/ f\.scale\}%` : `\$\{height\(\)\}px`, transform: `scale\(\$\{f\.scale\}\)` \};/);
  assert.match(s, /const holdStyle = \(inFull: boolean\) => \(parked\(\) && !scaled\(\) && !filled\(inFull\) \? \{ height: `\$\{height\(\)\}px` \} : zoomIn\(inFull\) \? \{ width: zoomIn\(inFull\)!\.hold \} : scaled\(\) && !filled\(inFull\) \? \{ height: `\$\{Math\.ceil\(height\(\) \* fitTo\(\)\.scale\)\}px` \} : undefined\);/);
  assert.match(s, /<div class=\{\{ vps: true, sc: scaled\(\) \|\| !!zoomIn\(inFull\) \}\} style=\{holdStyle\(inFull\)\}>/);
  // Full screen's page says the window's height: never the height the view is given back inline.
  assert.match(s, /if \(m\.t === "resize" && !full\(\)\) tall\.say\(m\.height\);/);
  assert.doesNotMatch(s, /stageH|fullH|scaledWrapH/, "no height of the stage's is measured: CSS holds it");
  assert.match(s, /if \(back\?\.isConnected\) back\.focus\(\{ preventScroll: true \}\);\s*else props\.onLeaveFull\?\.\(\);/);
  assert.match(s, /\(\) => \(\{ narrow: narrow\(\), dark: dark\(\), gone: gone\(\), picking: picking\(\) \}\),\s*(\/\/.*\n\s*)*\(s\) => \{\s*props\.onStatus\?\.\(s\);\s*\},/, "nothing returned: an effect's return is its cleanup");
  // `inlineTitle={false}`: the title is drawn only full screen, and still names the view, its frame and its notes.
  assert.match(s, /tools\?: boolean; inlineTitle\?: boolean; persist\?: boolean \} & HtmlViewHost\): JSX\.Element/);
  assert.match(s, /<Show when=\{spec\(\)\.title && props\.inlineTitle !== false\}>\s*<figcaption class="vzt">/);
  assert.match(s, /<Show when=\{spec\(\)\.title && \(inFull \|\| props\.inlineTitle !== false\)\}>\s*<span class="vzt">/);
  assert.match(s, /aria-label=\{title\(\)\}/);
  assert.match(s, /title=\{title\(\)\}\s*sandbox="allow-scripts"/);
  // Still only scripts in its frame: never the app's origin.
  assert.match(s, /sandbox="allow-scripts"/);
  assert.doesNotMatch(s, /allow-same-origin/);
});

test("a page's whole-deliverable box and its web page's element box are never open at once (#48259 N2)", () => {
  const s = src("viz/HtmlView.tsx");
  const pr = src("asks/PageReview.tsx");
  // The host reads the view's own busy live, never its status relayed a step later (Review 1 P2: two boxes once), and
  // the view takes the host's own box being open (`busy`).
  assert.match(s, /export interface HtmlViewApi \{[^}]*\bbusy: \(\) => boolean;[^}]*\}/);
  assert.doesNotMatch(s, /\bnoting: /, "nothing relayed: the status says only how the view is drawn");
  assert.match(pr, /const \[viewApi, setViewApi\] = createSignal<HtmlViewApi \| null>\(null, \{ ownedWrite: true \}\);/);
  assert.doesNotMatch(pr, /viewNow\(\)!?\.noting/);
  assert.match(s, /\n {2}busy\?: boolean;\n\}/, "HtmlViewHost takes the host's box being open");
  // While the host's box is open, nothing is picked here: Note barred (left free to turn a Pick off), `pick(true)` a no-op.
  assert.match(s, /const pick = \(on: boolean\) => \{\s*(\/\/.*\n\s*)*if \(closed \|\| \(on && \(props\.busy \|\| !ok\(\)\)\)\) return;/);
  assert.match(s, /const noteTool = \(swaps: boolean\) => \(\s*<button [^>]*disabled=\{!picking\(\) && !!props\.busy\}/);
  // The host: its box open is the view's `busy`; the view picking or its box open is the host's, both where a kept note
  // opens and where one refused opens again at once.
  assert.match(pr, /onWholeNote=\{canNote\(\) \? viewHost\.onWholeNote : undefined\}\s*busy=\{!!pending\(\)\}/);
  // Counted from the flush the page is first drawn (Review 1b P2): by what this page draws, never the view's relayed
  // status; a view not yet settled (no tools handed over) counts as busy, so neither store opens before it has.
  assert.match(pr, /const viewDrawn = \(\) => kind\(\) === "html" && !!read\(\);/);
  assert.match(pr, /const viewBusy = \(\) => viewDrawn\(\) && \(!viewApi\(\) \|\| viewApi\(\)!\.busy\(\)\);/);
  assert.doesNotMatch(pr, /const viewBusy = \(\) => viewTools\(\)/);
  // The view hands its tools over on every mount, whatever it shows (an unreadable page, one gone), so none waits on it.
  assert.match(s, /\n {2}onSettled\(\(\) => \{\s*const api: HtmlViewApi = /);
  assert.match(pr, /if \(alive && !parked\(\) && !pending\(\) && !viewBusy\(\) && canNote\(\) && chosen\(\) === undefined\) \{/);
  assert.match(pr, /return !parked\(\) && canNote\(\) && chosen\(\) === undefined && !pending\(\) && !viewBusy\(\) && !viewHolds\(\) \? \{ page: props\.page, ask: props\.ask, rev \} : null;/);
  // Both coming free at once, each with a note kept: the view's opens first, the host's waits its turn.
  assert.match(pr, /import \{ hasRefusedPageNote, refusedPageRev \} from "\.\.\/viz\/refusedPageNotes";/);
  assert.match(pr, /const viewHolds = \(\) => \{\s*refusedPageRev\(\);\s*return viewDrawn\(\) && viewTakes\(\) && hasRefusedPageNote\(props\.page\);\s*\};/);
  // Whole deliverable, pressed while picking: Pick off, then the host's box; the view, busy then, opens nothing kept.
  assert.match(s, /onClick=\{\(\) => \{\s*pick\(false\);\s*props\.onWholeNote\?\.\(\);\s*\}\}/);
});

test("a view that takes no kept note (gone, never started, or its page unreadable) never holds the page's own back (#49944)", async () => {
  const s = src("viz/HtmlView.tsx");
  const pr = src("asks/PageReview.tsx");
  // The view hands over whether it is gone and whether its page is one it can draw, each read live (its own signal and
  // memo), never the status told a step later: stale on a view drawn afresh, it would reopen the first-draw race.
  const api = /export interface HtmlViewApi \{([\s\S]*?)\n\}/.exec(s)?.[1] ?? "";
  for (const m of ["enterFull: () => void;", "pick: (on: boolean) => void;", "busy: () => boolean;", "gone: () => boolean;", "ok: () => boolean;"]) assert.ok(api.includes(m), m);
  assert.match(s, /const api: HtmlViewApi = \{ enterFull, pick, busy: \(\) => picking\(\) \|\| !!picked\(\), gone, ok \};/);
  assert.match(s, /const \[gone, setGone\] = createSignal\(false\);/, "`gone` is the view's live signal");
  assert.match(s, /const ok = \(\) => typeof read\(\) !== "string";/, "`ok` is read live from the spec");
  // Closed for leaving its page and closed for never starting are the one `close`, which sets `gone`.
  assert.match(s, /setStalled\(true\);\s*(\/\/.*\n\s*)*close\(true\);\s*\}, startMostMs\(\)\);/);
  // A note open then is kept, and its box drawn whether the view is gone or not: added or cancelled, it is no longer
  // `picked`, so the view's `busy` lets this page's own box open.
  assert.match(s, /<Show when=\{notable\(\) && picked\(\)\} keyed>/);
  assert.match(s, /onCancel=\{drop\}/);
  assert.match(s, /const drop = \(\) => \{\s*setPicked\(null\);/);
  assert.match(s, /const close = \(keep = false\) => \{\s*if \(closed\) return;\s*closed = true;\s*const left = frame;\s*frame = undefined;\s*setGone\(true\);/);
  // The host: a view settled and taking no note holds nothing back; one not yet settled is counted as one that will
  // (its busy already bars this page's box then), so the first-draw order is kept.
  assert.match(pr, /const viewTakes = \(\) => \{\s*const api = viewApi\(\);\s*return !api \|\| \(api\.ok\(\) && !api\.gone\(\)\);\s*\};/);
  assert.doesNotMatch(pr, /viewNow\(\)!?\??\.gone\s*\)?\s*&&\s*hasRefusedPageNote/, "never the relayed status");
  const holds = /const viewHolds = \(\) => \{([\s\S]*?)\n {2}\};/.exec(pr)?.[1] ?? "";
  assert.match(holds, /viewTakes\(\)/);
  assert.doesNotMatch(holds, /viewNow/);
  // The view: a page it cannot draw takes no kept note (its box would never be drawn, the note lost and the view busy
  // for good), opens no refused one again, and picks nothing.
  const take = /let was: \{ page: string; ask: string \| undefined; rev: number \} \| null = null;\s*createEffect\(([\s\S]*?)\n {2}\);/.exec(s)?.[1] ?? "";
  assert.match(take, /return !parked\(\) && ps && ok\(\) && !gone\(\)/);
  assert.match(s, /if \(alive && !parked\(\) && !closed && ok\(\) && !picked\(\)/);
  assert.match(s, /if \(closed \|\| \(on && \(props\.busy \|\| !ok\(\)\)\)\) return;/);
  // A view's page with no html is one it cannot draw (`readView`), and is shown as words, never a frame.
  const V = await load("viz/view");
  for (const html of ["", "   ", "\n\t ", undefined, 3]) assert.equal(typeof V.readView({ id: "pag_1-v3", html }), "string", J(html));
  assert.equal(typeof V.readView({ id: "pag_1-v3", html: "<p>x</p>" }), "object", "one with html is drawn");
  assert.match(s, /<Show when=\{ok\(\)\} fallback=\{<Words text=\{props\.raw \?\? ""\} \/>\}>/);
  // Its frame taken out as its page turns unreadable is let go of first, never heard leaving (which closes the view for
  // good): the next page it can draw is drawn, and a note kept for it opens there.
  assert.match(s, /createEffect\(ok, \(can\) => \{\s*if \(can\) return;\s*link\?\.stop\(\);\s*link = undefined;\s*unhand\?\.\(\);\s*unhand = undefined;\s*moves\?\.stop\(\);\s*clearTimeout\(late\);\s*wheels\.cancel\(\);\s*frame = undefined;\s*(\/\/.*\n\s*)*leaveFull\(\);\s*\}\);/);
  assert.match(s, /onEnd: \(detail\) => \{\s*if \(frame !== el\) return;/, "only the frame shown now closes the view");
});

test("full screen only of a page the view can draw: never entered on one it cannot, and left as its page turns unreadable (#51506)", () => {
  const s = src("viz/HtmlView.tsx");
  const fn = (name) => new RegExp(`const ${name} = \\(\\) => \\{([\\s\\S]*?)\\n {2}\\};`).exec(s)?.[1] ?? "";
  // m1: Full screen pressed (its own bar or its host's, `HtmlViewApi.enterFull`) on a page it cannot draw does nothing,
  // as Pick does: `full` never turns, so a version it can draw later opens inline, not full screen unasked.
  const enter = fn("enterFull");
  assert.ok(enter, "enterFull");
  assert.match(enter, /^\s*(\/\/.*\n\s*)*if \(!ok\(\)\) return;\s*setSpotH\(/, "the guard comes first, before anything turns");
  // n1: a page turning unreadable while full screen leaves it the one way Done does (`leaveFull`): what is around it
  // freed and `full` off, so nothing stays inert under a scrim no longer drawn, and full screen never comes back unasked.
  const letGo = /createEffect\(ok, \(can\) => \{([\s\S]*?)\n {2}\}\);/.exec(s)?.[1] ?? "";
  assert.match(letGo, /^\s*if \(can\) return;[\s\S]*frame = undefined;\s*(\/\/.*\n\s*)*leaveFull\(\);\s*$/, "left after the frame is let go");
  const leave = fn("leaveFull");
  assert.match(leave, /^\s*if \(!full\(\)\) return;\s*freeAround\(\);\s*setFull\(false\);/, "left once: freed, then off");
  // Freed at most once whichever runs first (leaving, or `full`'s own effect cleaning up): `freeAround` forgets what it
  // undid.
  assert.match(s, /const freeAround = \(\) => \{\s*undoInert\?\.\(\);\s*undoInert = undefined;\s*\};/);
  assert.match(s, /createEffect\(full, \(on\) => \{\s*if \(!on \|\| !scrimEl\) return;\s*freeAround\(\);\s*undoInert = inertAround\(scrimEl\);\s*return freeAround;\s*\}\);/);
  // The keyboard goes back only to what is still drawn: a note's box or Full screen in the page; else (a host's bar, or
  // the view drawn as words now) the host's own.
  assert.match(leave, /const back = picked\(\) \? noteField\(\) : fullButton;\s*(\/\/.*\n\s*)*if \(back\?\.isConnected\) back\.focus\(\{ preventScroll: true \}\);\s*else props\.onLeaveFull\?\.\(\);/);
  // The page under it is drawn only while it can be (`ok`), full screen within it.
  assert.match(s, /<Show when=\{ok\(\)\} fallback=\{<Words text=\{props\.raw \?\? ""\} \/>\}>\s*<Show when=\{full\(\)\} fallback=\{view\(false\)\}>/);
});

test("refused notes are kept by page, the first refused first, and a second never takes the first one's place (M1)", async () => {
  const Q = await load("viz/refusedPageNotes");
  const el = (sel) => ({ selector: sel, html: `<${sel}>`, styles: {} });
  const rev0 = Q.refusedPageRev();
  assert.equal(Q.takeRefusedPageNote("pag_a"), undefined, "none while there is none");
  Q.keepRefusedPageNote("pag_a", { picked: el("h1"), text: "first", voice: false, why: "No room" });
  Q.keepRefusedPageNote("pag_b", { picked: el("p"), text: "other page", voice: true, why: "Closed" });
  Q.keepRefusedPageNote("pag_a", { picked: el("h2"), text: "second", voice: true, why: "Still adding" });
  assert.ok(Q.refusedPageRev() >= rev0, "the rev is read without a page");
  const a1 = Q.takeRefusedPageNote("pag_a");
  assert.deepEqual([a1.text, a1.picked.selector, a1.why, a1.voice], ["first", "h1", "No room", false]);
  const a2 = Q.takeRefusedPageNote("pag_a");
  assert.deepEqual([a2.text, a2.picked.selector, a2.why, a2.voice], ["second", "h2", "Still adding", true]);
  assert.equal(Q.takeRefusedPageNote("pag_a"), undefined, "the page's list is done");
  assert.equal(Q.takeRefusedPageNote("pag_b")?.text, "other page", "each page its own");
  assert.equal(Q.takeRefusedPageNote("pag_b"), undefined);
});

test("refused notes kept for an ask are taken by that ask only, the others left in their places (#46831 residuals)", async () => {
  const Q = await load("viz/refusedPageNotes");
  const el = (sel) => ({ selector: sel, html: `<${sel}>`, styles: {} });
  Q.keepRefusedPageNote("pag_s", { picked: el("h1"), text: "x first", voice: false, why: "Gone", ask: "ask_x" });
  Q.keepRefusedPageNote("pag_s", { picked: el("p"), text: "none", voice: false, why: "Gone" });
  Q.keepRefusedPageNote("pag_s", { picked: el("h2"), text: "x second", voice: false, why: "Gone", ask: "ask_x" });
  assert.equal(Q.takeRefusedPageNote("pag_s", { ask: "ask_y" }), undefined, "ask Y's view never takes ask X's note");
  assert.equal(Q.takeRefusedPageNote("pag_s", { ask: "ask_x" })?.text, "x first", "ask X's own, the first kept first");
  assert.equal(Q.takeRefusedPageNote("pag_s", { ask: undefined })?.text, "none", "a view read for no ask takes one kept with none");
  assert.equal(Q.takeRefusedPageNote("pag_s", { ask: undefined }), undefined, "and only that one");
  Q.keepRefusedPageNote("pag_s", { picked: el("h3"), text: "x third", voice: false, why: "Gone", ask: "ask_x" });
  assert.equal(Q.takeRefusedPageNote("pag_s")?.text, "x second", "unscoped (a view coming free): the first kept, whichever ask");
  assert.equal(Q.takeRefusedPageNote("pag_s", { ask: "ask_x" })?.text, "x third");
  assert.equal(Q.takeRefusedPageNote("pag_s"), undefined, "the page's list is done");
});

test("whether a note is kept for a page: any ask's, until the last is taken (#48259 N2)", async () => {
  const Q = await load("viz/refusedPageNotes");
  const el = (sel) => ({ selector: sel, html: `<${sel}>`, styles: {} });
  assert.equal(Q.hasRefusedPageNote("pag_h"), false, "none kept");
  Q.keepRefusedPageNote("pag_h", { picked: el("h1"), text: "x", voice: false, why: "Gone", ask: "ask_x" });
  Q.keepRefusedPageNote("pag_h", { picked: el("p"), text: "none", voice: false, why: "Gone" });
  assert.equal(Q.hasRefusedPageNote("pag_h"), true, "kept, whichever ask");
  assert.equal(Q.hasRefusedPageNote("pag_other"), false, "each page its own");
  Q.takeRefusedPageNote("pag_h", { ask: "ask_x" });
  assert.equal(Q.hasRefusedPageNote("pag_h"), true, "one still kept");
  Q.takeRefusedPageNote("pag_h");
  assert.equal(Q.hasRefusedPageNote("pag_h"), false, "the last taken");
});

test("a view starts at Mobile in a narrow room and Desktop in a wide one, until a width is picked (container width)", () => {
  const s = src("viz/HtmlView.tsx");
  assert.match(s, /const NARROW_STAGE_MAX = 560;/);
  // With a deadband (Review 1 round 2 P2-A): Mobile at 560px or less, Desktop again only at 584px or more, so a page's
  // scrollbar gutter (drawn smaller at Desktop only) never flips a room just over 560px back and forth.
  assert.match(s, /const WIDE_STAGE_MIN = 584;/);
  assert.match(s, /createEffect\(stageW, \(w\) => \{\s*if \(w <= 0\) return;\s*setRoomNarrow\(\(was\) => \(w <= NARROW_STAGE_MAX \? true : w >= WIDE_STAGE_MIN \? false : \(was \?\? false\)\)\);\s*\}\);/);
  assert.match(s, /const autoNarrow = \(\) => roomNarrow\(\) \?\? phone\(\);/);
  assert.match(s, /const narrow = \(\) => !!props\.tools && \(chosen\(\) \?\? \(autoNarrow\(\) \? "mobile" : "desktop"\)\) === "mobile";/);
  assert.doesNotMatch(s, /chosen\(\) \?\? \(phone\(\)/, "never the window's width once the room is measured");
  // Mobile is a phone on a stage only in a room with a wing to spare each side (48px); in a narrower one (a Side Panel,
  // an iPad upright's ask column, a phone) the page takes the room's whole width, never a phone with a sliver beside it.
  assert.match(s, /const STAGE_WING_MIN = 48;/);
  assert.match(s, /if \(narrow\(\)\) return \{ width: w >= PHONE_W \+ 2 \* STAGE_WING_MIN \? PHONE_W : 0, scale: 1 \};/);
  assert.match(s, /const staged = \(\) => fitTo\(\)\.width === PHONE_W;/);
  assert.match(s, /<div class="vpw" data-staged=\{staged\(\) \? "" : undefined\}/);
});

test("the Deliverable Surface opens a web page as a web page and plain text as text", () => {
  const s = src("deliverables/DeliverableView.tsx");
  assert.match(s, /import \{ pageKindOf \} from "\.\.\/asks\/pageKind";/);
  assert.match(s, /const kind = pageKindOf\(read\.page\);/);
  assert.match(s, /const type = kind === "html" \? "text\/html" : kind === "text" \? "text\/plain" : "text\/markdown";/);
  assert.match(s, /kind === "html" \? \(\/\\\.html\?\$\/i\.test\(title\) \? title : `\$\{title\}\.html`\)/);
  assert.match(s, /kind === "text" \? \(\/\\\.txt\$\/i\.test\(title\) \? title : `\$\{title\}\.txt`\)/);
  assert.match(s, /\/\\\.\(md\|markdown\)\$\/i\.test\(title\) \? title : `\$\{title\}\.md`/);
  assert.match(s, /const blob = new Blob\(\[read\.content\], \{ type \}\);/);
  assert.match(s, /fileRecord\(\{ kind: "local", blob, name \}\)/);
  // Named `page:<id>`, its version its revision count; its thread left as it is (standalone, Start thread unchanged).
  assert.match(s, /setRecord\(\{ \.\.\.fileRecord\(\{ kind: "local", blob, name \}\), id: `page:\$\{t\.page\}`, revision_count: read\.version \|\| 1, \.\.\.\(project \? \{ project \} : \{\}\) \}\)/);
});

test("the Deliverable Surface runs a web page's own script in Preview, a hub page's and any other HTML file's (M5, #61110)", () => {
  const c = src("deliverables/adapters/CodeAndDocsAdapter.tsx");
  assert.match(c, /import \{ HtmlView as InteractiveHtmlView, HtmlViewTracks, ViewTrack, type HtmlViewApi, type HtmlViewHost, type HtmlViewStatus, type TrackChoice \} from "\.\.\/\.\.\/viz\/HtmlView";/);
  assert.match(c, /import \{ pageViewId \} from "\.\.\/\.\.\/asks\/pageKind";/);
  // A hub page (`page:<id>`) is handed over as it is; any other file is one written for a browser.
  assert.match(c, /const pageId = \(\) => \(props\.deliverable\.id\.startsWith\("page:"\) \? props\.deliverable\.id\.slice\(5\) : ""\);/);
  const live = /function LivePage\([\s\S]*?\n\}\n/.exec(c)?.[0] ?? "";
  // Drawn afresh after a plain re-insert of the shared surface (WebKit: no moveBefore reloads its frame; Review 1 P1).
  assert.match(c, /import \{ surfaceReparentRev \} from "\.\.\/surfaceMoves";/);
  assert.match(live, /const name = \(\) => props\.page \|\| d\(\)\.id;\s*const live = \(\) => `\$\{name\(\)\}:\$\{surfaceReparentRev\(\)\}`;/);
  assert.match(live, /class="dla-html-live"[\s\S]*?>\s*<Show when=\{live\(\)\} keyed>\s*\{\(_key\) => \(\s*<InteractiveHtmlView/);
  const shared = src("deliverables/sharedSurface.tsx");
  assert.match(shared, /import \{ noteSurfaceReparented \} from "\.\/surfaceMoves";/);
  assert.match(shared, /const plain = \(\) => \{\s*noteSurfaceReparented\(\);\s*to\.appendChild\(node\);\s*\};/);
  assert.match(shared, /if \(typeof move === "function" && box\.isConnected && to\.isConnected\) move\.call\(to, box, null\);\s*else plain\(\);\s*\} catch \{\s*plain\(\);\s*\}/, "counted on every plain re-insert, never a moveBefore");
  assert.equal((shared.match(/appendChild/g) ?? []).length, 1, "the one plain re-insert, counted");
  const moves = src("deliverables/surfaceMoves.ts");
  assert.match(moves, /export const surfaceReparentRev = moves;/);
  assert.match(moves, /export function noteSurfaceReparented\(\): void \{\s*setMoves\(\(n\) => n \+ 1\);\s*\}/);
  assert.match(live, /spec=\{\{ id: props\.page \? pageViewId\(props\.page, d\(\)\.revision_count \|\| 1\) : viewIdOf\(d\(\)\.id\), title: d\(\)\.name\.replace\(\/\\\.html\?\$\/i, ""\), html: html\(\), height: 520 \}\}/);
  assert.match(live, /thread=\{\(props\.page && d\(\)\.thread\) \|\| name\(\)\}/);
  assert.match(live, /to=\{null\}/, "read only: no note, no event sent");
  // A hub page's state is kept; a file's, which may be anyone's, never is.
  assert.match(live, /persist=\{!!props\.page\}/);
  const kept = src("viz/HtmlView.tsx");
  assert.match(kept, /props\.persist === false \? null : loadState\(props\.thread, spec\(\)\.id\)/);
  assert.match(kept, /if \(m\.t === "save" && props\.persist !== false\) saveState\(/);
  assert.equal((kept.match(/\b(?:load|save)State\(/g) ?? []).length, 2, "the one read and the one write");
  // The page alone, filling the surface, its tools the surface's own; a card's glimpse has neither.
  assert.match(live, /const whole = \(\) => props\.adapter\.placement !== "inline";/);
  assert.match(live, /tools=\{whole\(\)\}\s*fit\s*fill=\{whole\(\)\}\s*hideInlineBar=\{whole\(\)\}\s*inlineTitle=\{false\}/);
  for (const k of ["width", "onWidthChange", "theme", "onThemeChange", "onStatus", "onReady", "onLeaveFull"]) assert.match(live, new RegExp(`${k}=\\{props\\.host\\.${k}\\}`), k);
  // Its tools where the surface keeps every file's (`ChromeTools`: the bar from 880px, the row under a narrower bar, a
  // phone's bottom bar), never a bar of the page's own over it: Preview or Source (their words where there is room),
  // the view's own two tracks, then Full screen.
  const tools = /function PageTools\([\s\S]*?\n\}\n/.exec(c)?.[0] ?? "";
  assert.match(tools, /<ChromeTools label="Page view">\s*<span class="dla-page-tools" ref=\{props\.toolsRef\} onKeyDown=\{\(e\) => props\.onKey\(e\)\}>\s*<ViewTrack label="View" words value=\{props\.source \? "source" : "preview"\} choices=\{PAGE_VIEWS\} onPick=\{\(v\) => props\.onView\(v === "source" \? "source" : "preview"\)\} \/>/);
  assert.match(c, /const PAGE_VIEWS: readonly TrackChoice\[\] = \[\s*\{ value: "preview", label: "Preview", icon: "i-eye" \},\s*\{ value: "source", label: "Source", icon: "i-code" \},\s*\];/);
  assert.match(tools, /<span class="dla-page-seen" role="group" aria-label="Page">\s*<HtmlViewTracks narrow=\{props\.narrow\} dark=\{props\.dark\} disabled=\{props\.off\} onWidth=\{props\.onWidth\} onTheme=\{props\.onTheme\} \/>\s*<\/span>\s*<ZoomTool [^>]*\/>\s*<Show when=\{props\.full\}>\s*<IconTool icon="i-full" label="Full screen" class="dla-page-full" disabled=\{props\.off\} ref=\{props\.fullRef\} onClick=\{props\.onFull\} \/>/);
  const view = /function HtmlView\(props: DeliverableAdapterProps\)[\s\S]*?\n\}\n/.exec(c)?.[0] ?? "";
  // Preview and Source stay, Preview first however large the page; a page whose scripts are not in it is said, over it.
  assert.match(view, /<Show when=\{pageTools\(\)\}>\s*<PageTools/);
  assert.match(view, /const pageTools = \(\) => props\.placement !== "inline";/, "never in a card's glimpse");
  assert.doesNotMatch(tools, /props\.note/, "a large page opens on its Preview: no word for a Source shown unasked");
  // Said in a card too, whose crop of such a page is blank.
  assert.match(view, /<Show when=\{!source\(\) && linked\(\)\}>\s*<p class="dla-hint dla-page-linked">/);
  assert.doesNotMatch(c, /Scripts are off/);
  // Unpicked, a file is seen in Light, as a browser opens it; a hub page in the app's own theme.
  assert.match(view, /const seen = \(\) => theme\(\) \?\? \(pageId\(\) \? null : "light"\);/);
  // In Source the page's own tools stay where they are, dimmed: Preview and Source never move under the pointer.
  assert.match(view, /off=\{source\(\) \|\| html\(\) === null \|\| !!live\(\)\?\.gone\}/);
  // What the tracks say before a view is drawn (a large page not loaded yet): the theme it will be in, a desktop's width (a phone's, on a phone).
  assert.match(view, /narrow=\{narrow\(\)\}\s*dark=\{live\(\)\?\.dark \?\? \(seen\(\) \?\? props\.theme\) === "dark"\}/);
  // Beside a thread the surface's own Expand, in the bar just above, is the one way to more room: one glyph for it,
  // never two stacked. Full screen stands in the tools once Expanded, and on a phone.
  assert.match(view, /full=\{props\.placement !== "panel"\}/);
  assert.match(view, /const source = \(\) => asked\(\) === "source";/);
  assert.match(view, /<LivePage page=\{pageId\(\)\} html=\{html\(\)!\} adapter=\{props\} host=\{host\} zoom=\{zoom\} gone=\{!!live\(\)\?\.gone\} \/>/);
  // Its zoom stands after the page's own tracks, dimmed with them; a narrow surface has it in the line under the page (#59658).
  assert.match(tools, /<\/span>\s*<ZoomTool zoom=\{props\.zoom\} disabled=\{props\.off\} \/>\s*<Show when=\{props\.full\}>/);
  assert.match(view, /<CodeOrPlain name=\{props\.deliverable\.name\} text=\{t\.text\(\)!\} path=\{path\(\)\} adapter=\{props\} \/>/);
  // Never a frame of its own.
  assert.doesNotMatch(c, /"allow-|allow-same-origin/);
  assert.equal((c.match(/<iframe/g) ?? []).length, 0);
  // Edge to edge in the surface; full screen, drawn over the app, keeps its own look.
  const css = src("deliverables/adapters/adapters.css").replace(/\/\*[\s\S]*?\*\//g, "");
  // The zoom leaves the line only where the line has no room for it: later in a panel (no Full screen there), sooner for a
  // finger's 44px, and for the phone's frame whatever points at it.
  const over = (sel, w) => new RegExp(`@container dlv \\(max-width:${w}px\\)\\{\\s*${sel} \\.dla-page-tools>\\.dla-zoomer\\{display:none\\}\\s*${sel} :is\\(\\.dla-page-foot,\\.dla-zoomer\\.dla-zoom-foot\\)\\{display:flex\\}\\s*\\}`);
  const [ANY, WIDE, PHONE] = ["\\.dlv", "\\.dlv:not\\(\\[data-placement=panel\\]\\)", 'html\\[data-u-at="phone"\\] '];
  for (const [sel, w] of [[WIDE, 413.98], [ANY, 373.98], [WIDE, 503.98], [ANY, 451.98], [PHONE + WIDE, 503.98], [PHONE + ANY, 451.98]]) assert.match(css, over(sel, w), `${sel} ${w}`);
  // A phone on its side has one bar for everything: the zoom is never in it.
  assert.match(css, /\.dlv\[data-placement=mobile\]\[data-short-wide=true\] \.dla-page-tools>\.dla-zoomer\{display:none\}\s*\.dlv\[data-placement=mobile\]\[data-short-wide=true\] :is\(\.dla-page-foot,\.dla-zoomer\.dla-zoom-foot\)\{display:flex\}/);
  // Under the page, never over it: a row of the column the page's frame is in, nothing placed out of the flow.
  assert.doesNotMatch(css, /dla-zoom-over/);
  assert.doesNotMatch(/\.dla-page-foot\{[^}]*\}/.exec(css)[0] + /\.dla-zoomer\.dla-zoom-foot\{[^}]*\}/.exec(css)[0], /position|inset|z-index|shadow|border:/);
  assert.match(css, /\.dla-html-live\{position:relative;display:flex;flex-direction:column;flex:1;min-height:0;overflow:hidden\}/);
  // In the surface the page is the frame: no tray round it (`--vw-mat`), so a phone's stage keeps its whole 16px.
  assert.match(css, /\.dla-html-live>\.viz\.vhv:not\(\.vfull\)\{--vw-mat:0px;display:flex;flex-direction:column;flex:1;gap:0;min-height:0;margin:0;padding:0;border:0;border-radius:0;background:transparent\}/);
  // The stage is the page's window: it never scrolls and keeps no gutter, the page scrolls in its own frame (drawn
  // smaller or not), so its ground runs to both of the surface's edges.
  assert.match(css, /\.dla-html-live>\.viz\.vhv:not\(\.vfull\)>\.vpw\{flex:1;min-height:0;height:100%;border:0;border-radius:0;overflow:hidden;overscroll-behavior:contain\}/);
  assert.doesNotMatch(css, /\.dla-html-live[^{}]*\{[^}]*(scrollbar-gutter|overflow-y:auto)/, "no strip kept beside the page, no second scroll around it");
  assert.match(css, /\.dla-html-live>\.viz\.vhv:not\(\.vfull\) \.vps,\.dla-html-live>\.viz\.vhv:not\(\.vfull\) \.vps:not\(\.sc\)>\.vfr\{height:100%\}/);
  // A view closed says so on the surface's gutter, never against its edge.
  assert.match(css, /\.dla-html-live>\.viz\.vhv:not\(\.vfull\)>\.vgo\{margin:0;padding:12px var\(--u-gutter\);/);
  // One line at every width, on the bar's own two edges: the tracks from the gutter (under the file's name), Full
  // screen at the end (under the bar's last action); where their words do not fit, Preview and Source are their glyphs.
  assert.match(css, /\.dla-page-tools\{display:flex;flex:1 1 auto;align-items:center;gap:8px;min-width:0\}/);
  assert.match(css, /\.dla-page-tools>\.dla-page-full\{margin-inline-start:auto\}/);
  assert.match(css, /\.dlv-tool-row:has\(\.dla-page-tools\),\.dlv-bottom:has\(\.dla-page-tools\)\{padding-inline:var\(--u-gutter\)\}/);
  // A phone's bar under a finger ends 8px from the edge (deliverables.css); the line under it ends where the bar does.
  assert.match(css, /@media \(pointer:coarse\)\{\s*@container dlv \(max-width:440px\)\{\s*\.dlv\[data-placement=mobile\]:not\(:has\(>\.dlv-bar \.dlv-sig-btn\)\)>\.dlv-bottom:has\(\.dla-page-tools\)\{padding-inline-end:8px\}/);
  assert.match(css, /\.dlv-tool-row \.dlv-tools:has\(>\.dla-page-tools\),\.dlv-bottom>\.dlv-tools:has\(>\.dla-page-tools\)\{flex:1 1 auto;margin:0\}/);
  for (const w of ["495", "567"]) assert.match(css, new RegExp(`@container dlv \\(max-width:${w}\\.98px\\)`));
  assert.match(css, /@container dlv \(max-width:495\.98px\)\{\s*\.dla-page-tools>\.vsg\.vsg-w>\[data-slot=segmented-control-item\]\{padding:0\}\s*\.dla-page-tools>\.vsg\.vsg-w \.ic\{display:block\}/);
  assert.doesNotMatch(css, /flex-wrap:wrap[^}]*\}[^{]*\.dla-page|\.dla-page-tools\{[^}]*flex-wrap:wrap/, "never a second line");
  // The view's tracks are the pills they are everywhere (never the surface's square: no local corner, ring or pressed
  // tone of its own); only what is painted under a finger is the surface's. Full screen's face is a pill beside them.
  assert.match(css, /\.dlv \.vsg\{--vt-h:min\(36px,var\(--u-tap,32px\)\)\}/);
  assert.match(css, /\.dlv \.dlv-tools \.dla-page-tools>\.dla-page-full\{border-radius:var\(--u-r-pill,999px\)\}/);
  assert.doesNotMatch(css, /\.vsg[^{}]*\{[^}]*(--dlv-r-|border-radius|box-shadow|--vt-on)/, "no square, ring or tone of the surface's own on a track");
  // Expanded under 880px: the line starts under the bar's first mark (the sidebar toggle's glyph, inside its box).
  assert.match(css, /@container dlv \(min-width:600px\)\{\s*\.dlv:has\(>\.dlv-bar \.dlv-sb-toggle\) \.dlv-tool-row:has\(\.dla-page-tools\)\{padding-inline-start:calc\(var\(--u-gutter\) \+ 8px\)\}\s*\}/);
  assert.match(css, /@media \(pointer:coarse\)\{\s*@container dlv \(min-width:600px\)\{\s*\.dlv:has\(>\.dlv-bar \.dlv-sb-toggle\) \.dlv-tool-row:has\(\.dla-page-tools\)\{padding-inline-start:calc\(var\(--u-gutter\) \+ 13px\)\}/);
  // Full screen handed over by the view drawn now, taken back only by its own; another file starts afresh.
  assert.match(c, /onReady: \(api, ended\) => \{\s*if \(api\) full = api;\s*else if \(full === ended\) full = null;\s*\}/);
  assert.match(c, /onLeaveFull: \(\) => fullTool\?\.focus\(\{ preventScroll: true \}\),/);
  assert.match(c, /if \(lastId !== undefined && lastId !== id\) \{\s*setWidth\(null\);\s*setTheme\(null\);\s*setLive\(null\);\s*full = null;/);
  // A web page has no row of its own in the view's body.
  assert.doesNotMatch(css, /\.dla-html[^{,]*\.dla-seg/, "no .dla-seg rule of an HTML file's own");
  assert.match(c, /<div class="dla dla-html" data-placement=\{props\.placement\} ref=\{wheels\} onKeyDown=\{onKey\}>/);
  assert.doesNotMatch(css, /\.dla-html-live[^{]*\.vfull\{/, "full screen untouched");
});

test("a web page on the ask has no page gutter, edge, tint or scrolling frame of its own; plain text wraps", () => {
  const css = src("design/asks-pages.css").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.match(css, /\.pgr \.pgr-c\.is-html\{padding:0;border:0;border-radius:0;background:none;max-height:none;overflow:visible\}/);
  assert.match(css, /\.pgr-txt\{margin:0;font:var\(--u-t-code,13px\/1\.55 var\(--u-mono\)\);white-space:pre-wrap;overflow-wrap:anywhere;color:var\(--u-text\)\}/);
  assert.match(css, /\.pgr-c\.is-text\{padding:10px 12px\}/);
  assert.match(css, /\.pgr-c\.is-html \.viz\{margin:0\}/, "no gap of the figure's own between the header and the notes");
  // On a phone, the same frame as wider, its height bounded.
  const phone = /@media \(max-width:700px\)\{([\s\S]*?)\n\}/.exec(css.slice(css.indexOf(".pgr .pgr-c.is-html{")))?.[1] ?? "";
  assert.doesNotMatch(phone, /\.pgr-c\.is-html \.viz\{|padding-inline:6px/, "no phone-only card of its own");
  assert.match(phone, /\.pgr-c\.is-html \.vhv:not\(\.vfull\)>\.vpw\{max-height:min\(560px,65dvh\);overflow-x:hidden;overflow-y:auto;scrollbar-width:thin;-webkit-overflow-scrolling:touch\}/);
  // A page's tray, a text page's and a Markdown page's alike: a soft panel a tone step from what it stands on, with no
  // edge drawn round it (its box as it was, so nothing in it moves); its version is a pill, and a web page's Note,
  // pressed, is a tone step deeper, never ringed.
  assert.match(css, /\.pgr-c\{position:relative;min-width:0;padding:4px 12px 4px 34px;border:1px solid transparent;border-radius:var\(--u-r-panel,12px\);background:color-mix\(in srgb,var\(--u-text\) 6%,transparent\)\}/);
  assert.doesNotMatch(css, /\.pgr-c\{[^}]*border:1px solid var\(/, "no hairline round a page");
  assert.match(css, /\.pgr-b\{flex:none;padding:0 7px;border-radius:var\(--u-r-pill,999px\);/);
  assert.match(css, /\.pgr-a \.btn\.pgr-note\.is-on\{background:color-mix\(in srgb,var\(--u-text\) 18%,transparent\);box-shadow:none\}/);
  assert.ok(css.indexOf(".pgr-a .btn.pgr-note.is-on{") > css.indexOf(".pgr-a .btn.ton.is-on{"), "after the toggle's own pressed look, at its weight");
  // Its tracks are drawn in the pair every choice in the app is (the buttons' tone, then the tone of what the ask
  // stands on), on the ground and on a panel alike.
  assert.match(css, /\.pgr-a\.is-view\{--vt-h:min\(32px,var\(--u-tap,32px\)\);--vt-pad:calc\(\(var\(--u-tap,32px\) - var\(--vt-h\)\) \/ 2\);--vt-track:var\(--step,var\(--u-step\)\);--vt-on:var\(--surf,var\(--u-surf\)\)\}/);
  assert.doesNotMatch(css, /\.pgr-(b|c|t|v)[^{}]*\{[^}]*box-shadow:inset 0 0 0 1px/, "no ring on what a page's tray or its tracks draw");
  // A small page among an ask's blocks: its window is the one container it has, at every width (one of things compared
  // keeps no tinted box of its own round it: one soft panel, never one nested in another).
  const blocks = src("design/asks-blocks.css").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.match(blocks, /\n\.rbk-ci:has\(>\.rbk-html\)\{padding:0;background:none\}/, "said once, outside any width's own rules");
  assert.equal(blocks.split(".rbk-ci:has(>.rbk-html){").length - 1, 1);
  // The header: the name, its version beside it, and its actions at the line's end; a web page's tools take the next
  // line whole only where one line cannot hold them (the header's own width decides), Full screen then its glyph alone.
  assert.match(css, /\.pgr-h\{container:pgrh\/inline-size;display:flex;flex-wrap:wrap;align-items:center;gap:8px;min-width:0\}/);
  // Two classes: over the app's own one-line class on the name (`.one`, a block), so its glyph and its words are one
  // centred line, 6px apart, never the glyph riding high against the first letter.
  assert.match(css, /\.pgr \.pgr-t\{display:flex;align-items:center;gap:6px;flex:0 1 auto;/, "the version stands beside the name it is a version of");
  assert.match(css, /@container pgrh \(max-width:600px\)\{\s*\.pgr-a\.is-view\{flex:1 1 100%;flex-wrap:nowrap;margin-left:0\}\s*\.pgr-a\.is-view>\.pgr-v\{margin-inline-end:auto\}\s*\.pgr-a\.is-view>\.pgr-full\{min-width:var\(--u-tap,32px\);padding-inline:0\}\s*\.pgr-a\.is-view>\.pgr-full>\.pgr-full-w\{display:none\}/);
  const canvas = src("design/canvas.css").replace(/\/\*[\s\S]*?\*\//g, "");
  // One kind of track wherever a view's tools are drawn: a glyph a part, named by its word, sized from the control's
  // own height (32px with a mouse; 44px to press under a finger, the part in force a 32px face).
  assert.match(canvas, /\.vsg\{--vt-h:min\(32px,var\(--u-tap,32px\)\);--vt-pad:calc\(\(var\(--u-tap,32px\) - var\(--vt-h\)\) \/ 2\);--vt-bx:min\(2px,var\(--vt-pad\)\);/);
  assert.match(canvas, /\.viz\.vhv\{[^}]*--vt-h:min\(32px,var\(--u-tap,32px\)\);/, "never painted taller than it is pressed (28px at Compact density)");
  assert.match(css, /@media \(forced-colors:active\)\{\s*\.pgr-a>\.btn\.ghost\{--_edge:ButtonBorder;background-color:ButtonFace!important\}/, "High Contrast: Expand and Full screen have the edge the Note beside them has");
  assert.match(canvas, /:where\(html\[data-u-at="phone"\],\.phn\) \.vsg\{--vt-h:44px\}/, "a phone paints what it presses, as its buttons do");
  // A web page's Note and Full screen, in its header, are pressed and painted as the tracks beside them are.
  assert.match(css, /\.pgr-a\.is-view>\.btn\{box-sizing:border-box;height:auto;min-height:var\(--u-tap,32px\);border:solid transparent;border-width:var\(--vt-pad\) 0;border-radius:calc\(var\(--vt-h\) \/ 2\) \/ calc\(var\(--u-tap,32px\) \/ 2\);background-clip:padding-box\}/);
  assert.match(canvas, /\.vsg>\[data-slot=segmented-control-item\]\{[^}]*min-width:var\(--u-tap,32px\);height:var\(--u-tap,32px\);/);
  assert.match(canvas, /\.vsg \.vtw\{position:absolute;width:1px;height:1px;overflow:hidden;clip-path:inset\(50%\);white-space:nowrap\}/, "the word is read out, never taken out of the tree");
  // A track is a pill, flat: its track a tone step, the part in force the surface's tone again (the kit's `.u-seg`),
  // with no ring, no edge and no corner of a host's own.
  assert.match(canvas, /\.vsg::before\{content:"";position:absolute;inset:var\(--vt-pad\) 0;border-radius:var\(--u-r-pill,999px\);background:var\(--vt-track,var\(--u-step\)\)\}/);
  // A corner whose two sides are not as thick says a radius for each, so what is painted inside them ends in a half circle.
  assert.match(canvas, /\.vsg>\[data-slot=segmented-control-item\]\{[^}]*border-width:calc\(var\(--vt-pad\) \+ 2px\) var\(--vt-bx\);border-radius:calc\(var\(--vt-h\)\/2 - 2px \+ var\(--vt-bx\)\)\/calc\(var\(--u-tap,32px\)\/2\);/);
  assert.match(canvas, /\.vsg>\[data-slot=segmented-control-item\]:is\(\[aria-checked=true\],\[aria-pressed=true\]\)\{background-color:var\(--vt-on,var\(--u-surf\)\);color:var\(--u-text\)\}/);
  const views = canvas.slice(canvas.indexOf(".vsg{"), canvas.indexOf(".vev{"));
  assert.ok(views.length > 2000, "the views' own rules");
  assert.doesNotMatch(views, /box-shadow:(inset )?0 0 0 1px/, "no ring drawn round a track's part, a pressed Note or a page");
  assert.doesNotMatch(views, /border(-bottom|-top)?:1px solid/, "no hairline round a window, under its bar or round a page");
  assert.doesNotMatch(views, /--vt-r\b|--vt-ri\b|--vt-on-line/, "no shape or ring a host may set");
  // A view with its tools is a page in a window: a tray, one soft panel a tone step from whatever it stands on (a wash
  // of the ink: a step on the ground and on a panel alike) with no edge, the same mat at every side; in it its bar and,
  // under the bar, the page as a sheet with corners concentric with the window's; nothing at its foot. Its tracks read
  // on the tray, in Dark and Light (in Light a wash too, so a track is a step from the tray wherever the tray stands).
  assert.match(canvas, /\.viz\.vhv\{--step:var\(--ground\);--surf:var\(--control\);--vt-track:var\(--step\);--vt-on:var\(--surf\);[^}]*--vw-mat:8px;--vw-r:var\(--u-r-panel,12px\);--vw-tray:color-mix\(in srgb,var\(--u-text\) 6%,transparent\)\}/);
  assert.match(canvas, /:is\(:root,\.pd\)\[data-mode=paper\] \.viz\.vhv\{--step:color-mix\(in srgb,var\(--text\) 8%,transparent\);--surf:var\(--ground\)\}/);
  assert.match(canvas, /:where\(html\[data-u-at="phone"\],\.phn\) \.viz\.vhv\{--vt-h:44px;--vw-mat:4px\}/, "a phone's mat is thinner: the page keeps its column");
  assert.match(canvas, /\.viz\.vhv:has\(>\.vh\)\{padding:0 var\(--vw-mat\) var\(--vw-mat\);border:0;border-radius:var\(--vw-r\);background:var\(--vw-tray\);overflow:hidden\}/);
  // The bar stands on the sheet's own two edges (no inset of its own: the window's mat is its room), so the window has
  // one left edge and one right one whatever the page's own margins are and however small it is drawn.
  assert.match(canvas, /\.viz\.vhv:has\(>\.vh\)>\.vh\{container:vhv\/inline-size;box-sizing:border-box;margin:0;padding:calc\(max\(6px,var\(--vw-mat\)\) - var\(--vt-pad\)\) 0;gap:0 12px\}/);
  // Note and Full screen are pills the tone of the tracks beside them, as they are in a host's own bar; pressed, Note
  // is a tone step deeper, flat.
  assert.match(canvas, /\.vhv \.vta>\.ib\{[^}]*border-radius:var\(--u-r-pill,999px\);background-color:var\(--vt-track\);background-clip:padding-box;/);
  assert.match(canvas, /\.vhv \.vta \.lk\{[^}]*border-width:var\(--vt-pad\) 0;border-radius:calc\(var\(--vt-h\) \/ 2\) \/ calc\(var\(--u-tap,32px\) \/ 2\);background-color:var\(--vt-track\);background-clip:padding-box;/);
  assert.match(canvas, /\.vhv \.vta \.lk\.on\{background-color:color-mix\(in srgb,var\(--text\) 18%,transparent\);color:var\(--text\)\}/);
  // Held while the host's own note box is open (PageReview `busy`), Note is faded whole to the kit's dim, as the same
  // Note is in an ask's header, with no pointer and no hover's lift: never a press that looks live and does nothing (#49944).
  assert.match(canvas, /@media \(hover:hover\)\{\.vhv \.vta \.lk:hover:not\(:disabled\)\{color:var\(--text\)\}\}/);
  assert.doesNotMatch(canvas, /\.vta \.lk:hover\{/, "a held Note never lifts under the pointer");
  assert.match(canvas, /\.vhv \.vta \.lk:disabled\{opacity:var\(--u-dim,\.45\);color:var\(--text-2\);cursor:default\}/);
  // Full screen's face ends the bar on the sheet's edge under a finger too: its wider target keeps its room at the
  // face's other side, inside the bar (never a margin that pulls it past the bar's end).
  assert.match(canvas, /\.vhv:not\(\.vfull\)>\.vh \.vta>\.ib:last-child\{border-inline-end-width:0;border-inline-start-width:calc\(var\(--vt-pad\) \* 2\);border-start-start-radius:calc\(var\(--vt-h\) \/ 2 \+ var\(--vt-pad\) \* 2\) calc\(var\(--u-tap,32px\) \/ 2\);border-end-start-radius:calc\(var\(--vt-h\) \/ 2 \+ var\(--vt-pad\) \* 2\) calc\(var\(--u-tap,32px\) \/ 2\);border-start-end-radius:calc\(var\(--vt-h\) \/ 2\) calc\(var\(--u-tap,32px\) \/ 2\);border-end-end-radius:calc\(var\(--vt-h\) \/ 2\) calc\(var\(--u-tap,32px\) \/ 2\)\}/);
  // Done, 36px to press with a mouse round a 32px face, is as round as the Note beside it.
  assert.match(canvas, /\.vhv \.vhv-close\{[^}]*border-radius:calc\(var\(--vt-h,32px\) \/ 2\) \/ calc\(max\(36px,var\(--u-tap,32px\)\) \/ 2\);background-clip:padding-box;/);
  assert.doesNotMatch(canvas, /\.vta>\.ib[^{}]*\{[^}]*margin-inline-end:calc\(/, "no tool pulled past the bar's end");
  assert.match(canvas, /\.viz\.vhv:has\(>\.vh\)>\.vpw\{border-radius:calc\(var\(--vw-r\) - var\(--vw-mat\)\);overflow:clip;background:var\(--ground\)\}/);
  assert.match(canvas, /@container vhv \(max-width:540px\)\{\s*\.vhv:not\(\.vfull\)>\.vh>\.vtb\{flex:1 1 100%\}\s*\.vhv:not\(\.vfull\)>\.vh>\.vtb>\.vta\{margin-inline-start:auto\}/);
  assert.doesNotMatch(canvas, /\.vpk\{[^}]*border-top/, "no foot bar: Note is one of the bar's tools");
  // Full screen is the same window, larger: its bar on the sheet's two edges too (a phone's, with no sheet's edge to
  // stand on, on the phone's own gutter at both ends), over the card's own bar by coming after it at the same weight.
  assert.match(canvas, /\.viz\.vhv\.vfull>\.vh\{display:grid;grid-template-columns:minmax\(0,1fr\) auto auto;grid-template-areas:"t b x";align-items:center;gap:0 8px;padding:calc\(8px - var\(--vt-pad\)\) 0\}/);
  assert.ok(canvas.indexOf(".viz.vhv.vfull>.vh{") > canvas.indexOf(".viz.vhv:has(>.vh)>.vh{"), "full screen's bar after the card's");
  // Full screen has a window's corners, a wider mat and the app's own panel under it (over the app, it is never seen
  // through). A phone's is the screen: no mat, no corners, and the device's own insets kept clear, said at the window's
  // own weight and after it (a rule of less weight lost its padding to the window's, and the bar went under the status
  // bar).
  assert.match(canvas, /\.viz\.vhv\.vfull\{--vw-r:var\(--u-r-window,16px\);--vw-mat:12px;background:var\(--panel\);position:absolute;inset:max\(16px,env\(safe-area-inset-top,0px\)\)/);
  const phoneFull = /@media \(max-width:700px\)\{([\s\S]*?)\n\}/.exec(canvas.slice(canvas.indexOf(".viz.vhv.vfull{")))?.[1] ?? "";
  assert.match(phoneFull, /\.viz\.vhv\.vfull\{--vw-mat:0px;--vw-r:0px;inset:0;border:0;border-radius:0;box-shadow:none;padding:env\(safe-area-inset-top,0px\) env\(safe-area-inset-right,0px\) var\(--u-safe-b,0px\) env\(safe-area-inset-left,0px\)\}/);
  assert.doesNotMatch(canvas, /(^|[},\s])\.vhv\.vfull\{/, "full screen's own box is never said at less than the window's weight");
  assert.match(phoneFull, /\.viz\.vhv\.vfull>\.vh\{grid-template-columns:minmax\(0,1fr\) auto;grid-template-areas:"t x" "b b";padding:calc\(6px - var\(--vt-pad\)\) var\(--u-gutter,16px\)\}/);
  // Its two lines never touch: Done and the Note under it are two pills (the gap is the tools' own, so a bar with none
  // keeps no empty strip).
  assert.match(phoneFull, /\.vhv\.vfull>\.vh>\.vtb\{margin-block-start:max\(0px,calc\(6px - var\(--vt-pad\) \* 2\)\)\}/);
  assert.ok(canvas.lastIndexOf(".viz.vhv.vfull{") > canvas.indexOf(".viz.vhv:has(>.vh){"), "after the window's own padding");
  // Its stage is the page's window: it never scrolls and keeps no gutter (the page scrolls in its own frame, drawn
  // smaller or not), so the page reaches both of its edges.
  assert.match(canvas, /\.vhv\.vfull>\.vpw\{min-height:0;height:100%;overflow:hidden;overscroll-behavior:contain\}/);
  assert.match(canvas, /\.vhv\.vfull \.vps,\.vhv\.vfull \.vps:not\(\.sc\)>\.vfr\{height:100%\}/);
  assert.doesNotMatch(canvas, /\.vpw[^{}]*\{[^}]*scrollbar-gutter/, "no strip kept beside a page");
  // Mobile with room to spare is a phone on a stage: the tray whole (mat and floor one tone), the phone a sheet with
  // corners of its own and no edge drawn, 16px of tray above and below it with the mat's share counted.
  assert.match(canvas, /\.viz\.vhv>\.vpw\[data-staged\]\{box-sizing:border-box;padding:calc\(16px - var\(--vw-mat\)\) 0;border-color:transparent;background:var\(--vw-tray\) border-box\}/);
  assert.match(canvas, /\.viz\.vhv>\.vpw\[data-staged\] \.vfr\{margin-inline:auto;border-radius:var\(--u-r-panel,12px\)\}/);
  // In a window the tray is the window itself: its stage is not tinted a second time.
  assert.match(canvas, /\.viz\.vhv:has\(>\.vh\)>\.vpw\[data-staged\]\{background:none\}/);
  assert.ok(canvas.indexOf(".viz.vhv:has(>.vh)>.vpw[data-staged]{") > canvas.indexOf(".viz.vhv>.vpw[data-staged]{"), "after the stage's own tone");
  // After every frame's own ground, so a stage is a stage in a host's frame too (the same weight: the later one holds).
  assert.ok(canvas.indexOf(".viz.vhv>.vpw[data-staged]{") > canvas.indexOf(".viz.vhv.vbare>.vpw{"), "the stage's ground after a host frame's");
  assert.doesNotMatch(canvas, /\.vfr\[style\*="width"\]/, "no rule drawn beside a page by its width alone");
  // In a host's own bar the view is its page alone, in a frame like a text page's.
  assert.match(canvas, /\.viz\.vhv\.vbare\{display:grid;grid-template-columns:minmax\(0,1fr\);gap:10px;margin:0;padding:0;border:0;border-radius:0;background:none;overflow:visible\}/);
  // Its tray: the mat is the stage's own edge in the tray's tone, so the stage measured is the sheet itself.
  assert.match(canvas, /\.viz\.vhv\.vbare>\.vpw\{border:var\(--vw-mat\) solid var\(--vw-tray\);border-radius:var\(--vw-r\);overflow:clip;background:var\(--u-ground\) padding-box\}/);
  // A phone on its stage keeps its own corners in every host: only a page flush in its frame is squared off.
  assert.match(canvas, /\.viz\.vhv\.vbare>\.vpw:not\(\[data-staged\]\) :is\(\.vfr,\.vps\.sc\)\{border-radius:0\}/);
  assert.match(canvas, /\.viz\.vhv:has\(>\.vh\)>\.vpw:not\(\[data-staged\]\) :is\(\.vfr,\.vps\.sc\)\{border-radius:0\}/);
  // Only a view with its bar, or one in a host's bar, is flush (Review 1 round 2 P2-B): a reply's or a wiki's view with
  // none (a caption alone) keeps the card's own padding.
  for (const rule of canvas.match(/\.viz\.vhv(?![\w-])[^{]*\{/g) ?? []) {
    if (/^\.viz\.vhv\{/.test(rule) || /(\[data-mode=paper\]|\.phn\)) \.viz\.vhv\{/.test(rule)) continue;
    assert.match(rule, /:has\(>\.vh\)|\.vbare|\.vfull|\[data-staged\]/, rule);
  }
  assert.doesNotMatch(canvas, /(^|\})\.viz\.vhv\{[^}]*padding/, "the card's own padding is never taken off every view");
  // After the phone's own scrolling frame (55vh), so it holds there too.
  assert.ok(css.indexOf(".pgr .pgr-c.is-html{") > css.indexOf(".pgr:not(.full) .pgr-c{max-height:55vh}"), "after the phone's rule");
});
