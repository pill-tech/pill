// Native bottom sheets, keyboard polish and the growing composer (waves/active #26622), read from the files themselves:
// - one phone sheet everywhere: `--_sheet-r` (20px), `--_sheet-gap` (clear of the status bar, compact in a short
//   window), `--_sheet-edge` (Dark's top hairline), `--_sheet-grab`, a 320ms rise on the way screens are pushed; the
//   shape tokens unchanged;
// - every phone sheet reads them: the kit's, Attach's (a steady medium-high detent and its grab), the model picker's,
//   the kit menu's (on the keys), the boards' pickers, Dismiss ask's, More's thread sheet;
// - the composer's words measured against the thread (`--th-h`, on every surface: the pane is no query container) less what stands around them, never `--app-h - 300px`;
//   the composer structurally bounded; its row bottom-aligned; a new discussion's intro compacted with the keys up;
// - the keyboard's slide and its transcript on a tablet's frame too (`.app.r27 > .th`), the kit menu's sheet a foot;
//   a tap on nothing in the thread puts the keys away; the sheets' swipe wired.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (p) => readFileSync(resolve(SRC, p), "utf8");
const bare = (s) => s.replace(/\/\*[\s\S]*?\*\//g, "");
const unified = bare(read("design/unified.css"));
const fixes = bare(read("design/mobile-composer-fixes.css"));
const app = bare(read("design/app.css"));
const board = bare(read("design/board9a.css"));
const desk = bare(read("design/r5d-pals-desk.css"));
const settle = bare(read("design/settle-touch.css"));
const dismiss = bare(read("design/asks-dismiss.css"));
const picker = bare(read("kit/model-picker.css"));
const mentions = bare(read("design/mentions.css"));
const viewport = read("shell/viewport.ts");
const sheet = read("kit/Sheet.tsx");
const chips = read("attach/RefPicker.tsx");

test("the phone sheet's measures: radius, top clearance, edge, grab and rise; the shape tokens unchanged", () => {
  assert.match(unified, /--u-r-panel: 12px;/);
  assert.match(unified, /--u-r-window: 16px;/);
  assert.match(unified, /--_sheet-r: 20px;/);
  assert.match(unified, /--_sheet-gap: max\(56px, calc\(var\(--u-safe-t\) \+ 28px\)\);/);
  assert.match(unified, /@media \(max-height: 500px\) \{\s*:root \{\s*--_sheet-gap: max\(12px, var\(--u-safe-t\)\);/);
  assert.match(unified, /--_sheet-edge: inset 0 1px 0 color-mix\(in srgb, var\(--u-text\) 10%, transparent\);/);
  assert.match(unified, /html\[data-mode="paper"\],\s*\.pd\[data-mode="paper"\] \{[^}]*--_sheet-edge: inset 0 0 0 0 transparent;/);
  assert.match(unified, /--_sheet-grab: color-mix\(in srgb, var\(--u-text\) 28%, transparent\);/);
  assert.match(unified, /--_sheet-t: 320ms;/);
  // The kit's sheet on the phone: its corners, its room over it, its edge and its rise.
  assert.match(unified, /\.u-sheet\.u-sheet-in \{\s*left: 0;[^}]*max-height: min\(86dvh, calc\(var\(--app-h, 100dvh\) - var\(--_sheet-gap\)\)\);[^}]*border-radius: var\(--_sheet-r\) var\(--_sheet-r\) 0 0;\s*box-shadow: var\(--_sheet-edge\);/);
  assert.match(unified, /html\[data-u-at="phone"\] \.u-sheet\.u-sheet-in:not\(\[data-settled\]\) \{\s*animation: u-up var\(--_sheet-t\) var\(--u-ease-nav\) backwards;/);
  assert.match(unified, /\.u-scrim \{[^}]*opacity: calc\(1 - var\(--u-pull, 0\)\);/);
  assert.doesNotMatch(unified, /max\(12px, var\(--u-safe-t, env\(safe-area-inset-top, 0px\)\)\)/, "no sheet rises to 12px under the status bar");
});

test("every phone sheet reads them", () => {
  // Attach (RefPicker): a steady medium-high detent clear of the top, its grab, its rise and its scrim.
  assert.match(fixes, /\.bd \.rfw \.srp\.rfs\{[^}]*height:min\(62dvh,520px,calc\(var\(--app-h,100dvh\) - var\(--_sheet-gap,56px\)\)\);min-height:min\(260px,calc\(var\(--app-h,100dvh\) - var\(--_sheet-gap,56px\)\)\);/);
  assert.match(fixes, /\.bd \.rfw \.srp\.rfs\{[^}]*border-radius:var\(--_sheet-r,20px\) var\(--_sheet-r,20px\) 0 0;/);
  assert.match(fixes, /\.bd \.rfw \.srp\.rfs>\.u-grab\{display:block;flex:none;width:36px;height:4px;/);
  assert.match(fixes, /\.bd \.rfw \.srp\.rfs:not\(\[data-settled\]\)\{animation:u-up var\(--_sheet-t,320ms\) var\(--u-ease-nav\) both\}/);
  assert.doesNotMatch(fixes, /85dvh|- 48px\)/, "no longer up to the Dynamic Island");
  // The kit menu's sheet: on the keys, clear of the top.
  assert.match(unified, /\.u-menu\.u-menu-sheet:not\(\[data-driver="scroll-snap"\]\) \{[^}]*inset: auto 0 var\(--kb, 0px\) 0 !important;/);
  assert.match(unified, /\.u-menu\.u-menu-sheet \{[^}]*max-height: min\(86dvh, 100%, calc\(var\(--app-h, 100dvh\) - var\(--_sheet-gap\)\)\);/);
  assert.match(unified, /\.u-menu\.u-menu-sheet::before \{[^}]*width: 36px;\s*height: 4px;/);
  // The model picker's.
  assert.match(picker, /height: min\(86dvh, calc\(var\(--app-h, 100dvh\) - var\(--_sheet-gap\)\),/);
  assert.match(picker, /border-radius: var\(--_sheet-r\) var\(--_sheet-r\) 0 0;/);
  // The boards' picker sheets.
  assert.match(app, /\.bd \.pkp\.upop\.pksh,\.bd \.hp\.upop\.pksh\{[^}]*max-height:min\(85dvh,calc\(var\(--app-h,100dvh\) - var\(--_sheet-gap,56px\)\)\);[^}]*border-radius:var\(--_sheet-r,20px\)/);
  assert.match(app, /\.bd :is\(\.pkp,\.hp\)\.upop\.pksh::before\{/);
  assert.doesNotMatch(app, /\.pksh\{[^}]*env\(safe-area-inset-bottom/, "the safe area is the shell's (`--u-safe-b`)");
  // Dismiss ask's.
  assert.match(dismiss, /\.akd\.akd-ph\{[^}]*max-height:calc\(var\(--app-h,100dvh\) - var\(--_sheet-gap,56px\)\);[^}]*border-radius:var\(--_sheet-r,20px\)/);
  assert.match(dismiss, /\.akd\.akd-ph::before\{/);
  // More's thread sheet: what the keys leave, the shell's safe area.
  assert.match(settle, /\.sw-sheet\.u-sheet\.u-sheet-in\{max-height:min\(75dvh,calc\(var\(--app-h,100dvh\) - var\(--_sheet-gap,56px\)\)\);padding-bottom:max\(16px,var\(--u-safe-b,0px\)\)\}/);
  // The @ list clear of the status bar: the room its placement leaves (`--u-pop-room`, app.css), up to its 320.
  assert.match(mentions, /\.mnp\{[^}]*max-height:min\(320px,var\(--u-pop-room,calc\(var\(--app-h,100dvh\) - 16px\)\)\);[^}]*overflow:hidden;/);
  // Its list scrolls inside the rounded box (which clips the scrollbar), held to the same room.
  assert.match(mentions, /\.mnp>\.mnli\{[^}]*max-height:var\(--mnp-h\);[^}]*overflow-y:auto;overscroll-behavior:contain;scrollbar-width:thin\}/);
  assert.doesNotMatch(mentions, /--available-height/, "the @ list reads the room, never ui-sdk's raw room");
});

test("the composer's words are measured against the thread, the composer bounded, its row on its foot", () => {
  assert.doesNotMatch(app, /var\(--app-h,100dvh\) - 300px/, "no fixed 300px guess");
  // The pane is size contained but no query container, a phone's too (WebKit restyles a query container's whole subtree
  // on every resize, waves/active #30331, and clamps its turns while one streams in, itm_01MADGC702TKDTENNP4TVFYRE7):
  // its own height comes as `--th-h` (watchPane), `100cqh` only the fallback.
  assert.doesNotMatch(app, /\.bd \.app\.r27>\.th\{container-type:size\}/);
  assert.match(app, /\.bd \.app\.r27>\.th\{container:none;contain:size style\}/);
  assert.match(app, /\.bd \.app\.r27>\.th \.comp \.rte\{max-height:min\(240px,max\(64px,calc\(var\(--th-h,100cqh\) - var\(--_cmp-x\) - var\(--_cmp-desk,0px\) - var\(--_cmp-more,0px\) - var\(--th-lists,0px\) - var\(--u-safe-b,0px\)\)\)\)\}/);
  assert.match(app, /\.bd \.app\.r27>\.th\{--_cmp-x:max\(300px,calc\(var\(--th-top,0px\) \+ 195px\)\)\}/, "the 300px the words always left, more under a title of two lines");
  assert.match(app, /\.bd \.app\.r27>\.th>\.desk\[data-desk=new\]~\.cmp\{--_cmp-desk:72px\}/);
  assert.match(app, /html\[data-u-kb\] \.bd \.app\.r27>\.th>\.desk\[data-desk=new\]~\.cmp\{--_cmp-desk:20px\}/);
  assert.match(app, /\.bd \.app\.r27>\.th>\.cmp\{display:flex;flex-direction:column;max-height:100%\}/);
  assert.match(app, /\.bd \.app\.r27>\.th>\.cmp\[data-more\]\{flex:0 1 auto;min-height:0\}/, "it shrinks only with strips or a brief to give up");
  assert.match(app, /\.bd \.app\.r27\.phn>\.th>\.cmp\.cmp\[data-more\]\{flex:0 1 auto;min-height:0\}/, "a phone's too");
  assert.match(app, /\.bd \.app\.r27>\.th>\.cmp>\.brc\{[^}]*flex:0 1 auto;min-height:44px\}/, "a brief gives up height down to its own line, unclipped as it folds");
  assert.match(app, /\.bd \.app\.r27>\.th>\.cmp>\.brc:has\(\.brt\[aria-expanded=true\]\)\{overflow:clip\}/, "clipped only while unfolded, and never scrolled by a focus");
  assert.match(app, /\.bd \.app\.r27>\.th>\.cmp>:is\(\.qs,\.acs\)\{flex:0 1 auto;min-height:32px;overflow-y:auto;/, "the strips over the box give up height first (quotes are in the words now, Track 5)");
  assert.match(app, /\.bd \.app\.r27>\.th>\.cmp>\.comp>\*\{flex:none\}/, "the box never does");
  assert.match(app, /\.bd \.app\.r27\.phn>\.th>\.msgs,\.bd \.app\.r27\.phn>\.th>\.home-msgs\{flex:1 1 0;/, "the turns never share a shrink with the composer");
  assert.match(app, /\.bd \.hp\.upop\.pksh::before\{grid-column:1\/-1;justify-self:center\}/, "Health's grab centred across its grid");
  assert.match(app, /\.bd \.app\.r27>\.th>\.desk\{z-index:1\}/, "the Desk over the composer on a tablet too");
  assert.match(board, /\.comp-t\{align-items:flex-end\}/);
  assert.match(desk, /html\[data-u-kb\] \.th>\.desk\[data-desk=new\]>\.desk-intro>:first-child\{zoom:\.5\}/);
  assert.match(desk, /html\[data-u-kb\] \.th>\.desk\[data-desk=new\]>\.desk-intro \.desk-why\{display:none\}/);
});

test("the keyboard on a tablet's frame too; the kit menu's sheet a foot; a tap away; the sheets' swipe wired", () => {
  for (const sel of [".app.r27 > .th:not([data-parked]) > .desk", ".app.r27 > .th:not([data-parked]) > .th-foot", ".app.r27 > .th:not([data-parked]) > .cmp", ".u-menu.u-menu-sheet:not([data-driver])"]) {
    assert.ok(viewport.includes(JSON.stringify(sel).replace(/^"|"$/g, "")) || viewport.includes(`'${sel}'`), `${sel} is a foot`);
  }
  assert.doesNotMatch(viewport, /\.app\.r27\.phn > \.th/, "no longer the phone's alone");
  // Under the pointer driver the kit menu's sheet stands in its host, as the model picker's, and the host is slid.
  assert.match(viewport, /const PICKER = "[^"]*\.u-menu\.u-menu-sheet\[data-driver=pointer\]";/);
  assert.match(app, /\[popover\]>\.u-menu\.u-menu-sheet\[data-driver=pointer\]\{position:relative;inset:auto !important\}/);
  // Its height from its host as well as the shell's reading (#43449 M2): at its new size as the library measures it.
  assert.match(app, /\n\[popover\]>\.u-menu\.u-menu-sheet\[data-driver=pointer\]\{max-height:min\(86dvh,calc\(100% - var\(--_sheet-gap\)\),calc\(var\(--app-h,100dvh\) - var\(--_sheet-gap\)\)\)\}/);
  assert.match(viewport, /const MSGS = "\.app\.r27 > \.th:not\(\[data-parked\]\) > \.msgs";/);
  assert.match(viewport, /const TAP_AWAY = "\.app\.r27 > \.th > \.msgs, \.app\.r27 > \.th > \.desk";/);
  assert.match(viewport, /on\(document, "pointerdown", tapDown/);
  assert.match(viewport, /wireSheetDrags\(document\)/);
  assert.match(sheet, /<SheetGrab onDismiss=\{\(\) => props\.onClose\(\)\} canDismiss=\{\(\) => props\.canDrag\?\.\(\) \?\? true\} \/>/);
  assert.match(sheet, /<SheetGrab onDismiss=\{\(\) => props\.onCancel\(\)\} canDismiss=\{\(\) => !props\.busy\} \/>/, "a busy Confirm takes no drag");
  assert.match(sheet, /<AlertDialogBackdrop class="u-scrim" onClick=\{\(\) => !props\.busy && props\.onCancel\(\)\} \/>/, "nor a press on its scrim");
  assert.match(chips, /<SheetGrab onDismiss=\{close\}/);
});

test("an iPad's Shortcuts Bar (data-u-kb-bar): sheets stand on it, the composer's safe area folds, the dock steps aside for the native app's alone", () => {
  // The model picker's and the kit menu's hosts read the shell's `--kb` under the bar as under the keys (a host of the
  // shell's: the parity test below).
  assert.match(picker, /html:is\(\[data-u-kb\], \[data-u-kb-bar\]\) \[popover\]:has\(> \.u-mp\.u-mp-sheet:not\(\[data-driver="pointer"\]\), > \.u-mp\[data-presentation="sheet"\]:not\(\[data-driver="pointer"\]\)\),/);
  assert.doesNotMatch(picker, /^html\[data-u-kb\] \[popover\]/m, "no keys-only rule left beside it");
  assert.doesNotMatch(app, /^html\[data-u-kb\] \[popover\]/m, "no keys-only rule left beside it");
  // The dock and the phone's safe area answer to the keys and to the native app's bar (a phone's hardware keyboard,
  // `data-u-kb-bar="native"`); a bar read off the web's viewport (a 44px Safari toolbar) never hides the dock (M4).
  const dock = bare(read("shell/dock.css"));
  assert.match(dock, /html:is\(\[data-u-kb\], \[data-u-kb-bar="native"\]\) \.u-dock \{\s*display: none;/);
  assert.doesNotMatch(dock, /\[data-u-kb-bar\][^"]/, "no rule for an unmarked bar");
  assert.match(unified, /\nhtml\[data-u-kb-bar="native"\],\s*html\[data-u-at="desk"\]\[data-u-kb-bar\] \{\s*--u-safe-b: 0px;\s*\}/);
  assert.match(unified, /\nhtml\[data-u-at="phone"\]\[data-u-kb-bar="native"\] \{\s*--u-dock: 0px;\s*\}/);
  assert.doesNotMatch(unified, /html\[data-u-at="phone"\]\[data-u-kb-bar\]/, "a phone's unmarked bar keeps its dock and safe area");
  // "Updating the hub…" keeps to the dock only while the dock is up: under the keys or the native app's bar (where
  // `--u-dock` is 0 and the dock is hidden) it goes back to the top, never behind a 55px bar at the foot.
  const sync = bare(read("shell/sync.css"));
  const gate = 'html:not([data-u-kb]):not([data-u-kb-bar="native"]) .bd .app.r27.phn';
  assert.ok(sync.includes(`${gate}>.uphr[data-at="dock"] .uphc{top:auto;bottom:calc(var(--u-dock,0px) + 12px)}`), "the card over the dock");
  assert.ok(sync.includes(`${gate}.dock.uph-on,`), "the page's room for it");
  assert.ok(sync.includes(`${gate}.dock:not(.side).uph-on{padding-bottom:calc(var(--u-dock,0px) + 76px)}`));
  assert.equal(sync.match(/\.uphr\[data-at="dock"\]|\.uph-on/g)?.length, 3, "three rules, each gated");
  assert.doesNotMatch(sync, /html:not\(\[data-u-kb\]\) \.bd/, "none gated on the keys alone");
  // A centred sheet on a tablet's frame stands in what the bar leaves, as in what the keys leave (M5).
  assert.match(unified, /html\[data-u-at="desk"\]:is\(\[data-u-kb\], \[data-u-kb-bar\]\) dialog\.u-sheet \{\s*top: var\(--vv-top, 0px\);\s*bottom: var\(--kb, 0px\);/);
  assert.match(unified, /html\[data-u-at="desk"\]:is\(\[data-u-kb\], \[data-u-kb-bar\]\) \.u-sheet\.u-sheet-in \{\s*top: calc\(var\(--vv-top, 0px\) \+ var\(--app-h, 100dvh\) \/ 2\);/);
  assert.match(viewport, /export const ACCESSORY_MIN_PX = 24;/);
});

test("pointer-driver sheets keep parity with the keys: the library's own reading on its web hosts, the shell's on its own and the native app's", () => {
  const MENU = "\\.u-menu\\.u-menu-sheet\\[data-driver=pointer\\]";
  // The shell's `--kb` stands in for the library's reading only on a host the library does not mark, or marks with its
  // reading at 0 (ui-sdk from 0.1.0-beta.26), or on any under the native app's keys or bar: never over the library's inline reading on a web host it marks.
  const kbRule = (s, sel, sp) => new RegExp(`html:is\\(\\[data-u-kb\\],${sp}\\[data-u-kb-bar\\]\\) \\[popover\\]:is\\(:not\\(\\[data-keyboard\\]\\),${sp}\\[style\\*="--keyboard-inset:0px"\\],${sp}\\[style\\*="--keyboard-inset: 0px"\\]\\):has\\(>${sp}${sel}\\),\\s*html:is\\(\\[data-u-kb=${s}native${s}\\],${sp}\\[data-u-kb-bar=${s}native${s}\\]\\) \\[popover\\]:has\\(>${sp}${sel}\\)\\s*\\{\\s*--keyboard-inset:\\s*var\\(--kb,\\s*0px\\) !important;?\\s*\\}`);
  assert.match(app, kbRule("", MENU, ""), "the kit menu's host");
  assert.doesNotMatch(app, /html:is\(\[data-u-kb\],\[data-u-kb-bar\]\) \[popover\]:has\(/, "app.css: no unconditional override of the library's reading left");
  // The model picker: the split is its pointer driver's alone (Review 1 P2-3); its scroll-snap driver's host (a finger's)
  // keeps the shell's reading under the keys or a bar, unconditionally, as before.
  const PTR = '\\.u-mp\\.u-mp-sheet\\[data-driver="pointer"\\], > \\.u-mp\\[data-presentation="sheet"\\]\\[data-driver="pointer"\\]';
  assert.match(
    picker,
    new RegExp(`html:is\\(\\[data-u-kb\\], \\[data-u-kb-bar\\]\\) \\[popover\\]:has\\(> \\.u-mp\\.u-mp-sheet:not\\(\\[data-driver="pointer"\\]\\), > \\.u-mp\\[data-presentation="sheet"\\]:not\\(\\[data-driver="pointer"\\]\\)\\),\\s*${kbRule('"', PTR, " ").source}`),
    "the model picker's hosts: scroll-snap unconditional, pointer split",
  );
  // On a web host the library marks, the sheet is sized from the host and the library's own `--visual-viewport-height`,
  // written with its inset at once: a second jump (either way) sizes it as the library measures it, never a frame later.
  assert.match(app, new RegExp(`html:not\\(\\[data-u-kb=native\\],\\[data-u-kb-bar=native\\]\\) \\[popover\\]\\[data-keyboard\\]:not\\(\\[style\\*="--keyboard-inset:0px"\\],\\[style\\*="--keyboard-inset: 0px"\\]\\)>${MENU}\\{max-height:min\\(86dvh,calc\\(100% - var\\(--_sheet-gap\\)\\),calc\\(var\\(--visual-viewport-height,100dvh\\) - var\\(--_sheet-gap\\)\\)\\)\\}`));
  assert.match(
    picker,
    /html:not\(\[data-u-kb="native"\], \[data-u-kb-bar="native"\]\) \[popover\]\[data-keyboard\]:not\(\[style\*="--keyboard-inset:0px"\], \[style\*="--keyboard-inset: 0px"\]\) > \.u-mp\.u-mp-sheet\[data-driver="pointer"\],\s*html:not\(\[data-u-kb="native"\], \[data-u-kb-bar="native"\]\) \[popover\]\[data-keyboard\]:not\(\[style\*="--keyboard-inset:0px"\], \[style\*="--keyboard-inset: 0px"\]\) > \.u-mp\[data-presentation="sheet"\]\[data-driver="pointer"\] \{\s*height: min\(\s*86dvh,\s*calc\(100% - var\(--_sheet-gap\)\),\s*calc\(var\(--visual-viewport-height, 100dvh\) - var\(--_sheet-gap\)\),\s*calc\(var\(--u-mp-h\) \+ 64px \+ max\(12px, var\(--u-safe-b\)\)\)\s*\);\s*\}/,
  );
  // The scroll-snap driver's sheet is left as it was: its base height, and no rule of these names it. The one that does
  // keeps a drag in the picker's list, and sets nothing else.
  assert.match(picker, /height: min\(86dvh, calc\(var\(--app-h, 100dvh\) - var\(--_sheet-gap\)\), calc\(var\(--u-mp-h\) \+ 64px \+ max\(12px, var\(--u-safe-b\)\)\)\);/);
  const named = [...picker.matchAll(/([^{}]*)\{([^{}]*)\}/g)].filter((r) => r[1].includes('data-driver="scroll-snap"')).map((r) => r[2].trim());
  assert.deepEqual(named, ["overscroll-behavior: contain !important;"]);
  // The shell: the native app's keys marked as its bar is, its hosts the shell's whatever the library marks, and the
  // pointer driver's spring for a host of the shell's finished as it starts (once, let go of in two frames).
  assert.match(viewport, /const want = up \? \(native \? "native" : ""\) : undefined;\s*if \(want === root\.dataset\.uKb\) return;/);
  assert.match(viewport, /kbNative: fullKb && native,/);
  assert.match(viewport, /const ours = \(host: HTMLElement, native: boolean\) => !host\.hasAttribute\("data-keyboard"\) \|\| host\.style\.getPropertyValue\("--keyboard-inset"\)\.trim\(\) === "0px" \|\| native;/);
  assert.match(viewport, /if \(!host\?\.matches\("\[popover\]"\) \|\| !ours\(host, native\) \|\| moving\(host\)\) continue;/);
  assert.match(viewport, /if \(was\.appH !== \(appH \?\? ""\) \|\| was\.kb !== \(kb \?\? ""\)\) holdSprings\(native\);\s*put\("--app-h", appH\);/, "the springs held before the batch is written");
  const hold = viewport.slice(viewport.indexOf("function holdSprings("), viewport.indexOf("function foot("));
  assert.ok(hold.length > 0, "holdSprings is there");
  assert.match(hold, /new ResizeObserver\(/);
  assert.match(viewport, /const driven = \(a: Animation\) => a\.id !== SLIDE_ID && !\("animationName" in a\) && !\("transitionProperty" in a\);/);
  assert.match(hold, /if \(before\.has\(a\) \|\| !driven\(a\)\) continue;/, "only the driver's new motions");
  assert.match(viewport, /const driverMoving = \(sheet: Element\) => sheet\.getAnimations\(\)\.some\(\(a\) => a\.playState === "running" && driven\(a\)\);/);
  assert.match(hold, /if \(driverMoving\(sheet\)\) continue;/, "never a sheet its driver still moves (Review 1 P2-1)");
  // A pointer-driver sheet at rest is slid from where its top stood (Review 1 P2-2); one its driver still moves, and a
  // scroll-snap one, by its host's inset (Review 2 residual P2).
  assert.match(viewport, /const still = sheet\.getAttribute\("data-driver"\) === "pointer" && !driverMoving\(sheet\);\s*add\(host, sheet, still \? undefined : insetOf\(host\)\);/);
  assert.match(hold, /a\.finish\(\);/);
  assert.doesNotMatch(hold, /\.cancel\(\)/, "finished, never cancelled: the driver's onfinish settles it");
  assert.match(hold, /requestAnimationFrame\(\(\) => requestAnimationFrame\(stop\)\);/);
});
