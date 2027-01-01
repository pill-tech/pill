// The desktop's and the tablet's Notices, as clean as the phone's (owner, 16 Dec 2026: "Lets make notices list cleaner
// like we have on mobile"). A notice is one row on the asks' own columns: its mark, its title on one line, one quiet line
// of the rest of its words, and, when it delivers a file, that file as one line; who sent it and the time where an ask
// has them; Dismiss where an ask's tick stands. No markdown is drawn in the list, nothing folds, no file is drawn. The
// row opens the file in Notice Focus, or a plain notice whole in the shared sheet (`NoticeDetailSheet`), 720 wide on the
// desktop, with Open thread and Dismiss (with Undo).
//
// What only the page shows is checked here, in the source; the rest in a real browser against a real hub
// (`desktop-notices-e2e.test.mjs`).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (p) => asEnglish(readFileSync(resolve(SRC, p), "utf8"));
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "").replace(/\{\/\*[\s\S]*?\*\/\}/g, "");
// A rule inside an `@media (hover:hover)` block, however many rules (or selector lists) that block holds; comments never count.
const underHover = (css, sel, decl) => [...css.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/@media \(hover:hover\)\{((?:[^{}]*\{[^{}]*\})*)\s*\}/g)].some(([, body]) =>
  [...body.matchAll(/([^{}]+)\{([^{}]*)\}/g)].some(([, s, d]) => s.split(",").map((x) => x.trim()).includes(sel) && d.split(";").map((x) => x.trim()).includes(decl)));

/** A top-level function's source in a file, from its `function` line to the next top-level declaration. */
const fn = (src, name) => {
  const at = src.search(new RegExp(`^(export )?function ${name}\\(`, "m"));
  assert.ok(at >= 0, `${name} is there`);
  const rest = src.slice(at + 1);
  const end = rest.search(/^(export |\/\*\*|function |const |type |interface )/m);
  return end < 0 ? src.slice(at) : src.slice(at, at + 1 + end);
};

// ---- The source ----

test("the desktop's notice row names its sender as the phone's and the sheet's do (useNoticeFrom)", () => {
  const needs = code(read("asks/NeedsYou.tsx"));
  const row = fn(needs, "NoticeRow");
  assert.match(needs, /import \{ NoticeDetailSheet, useNoticeFrom, useNoticePins \} from "\.\/NoticeDetailSheet";/);
  assert.match(row, /const from = useNoticeFrom\(n, pid, \(\) => props\.showProject, true\);/, "one reading of who sent it, as a row says it");
  assert.match(row, /<span class="akr-who">\s*<bdi>\{from\.who\(\)\}<\/bdi>\s*<\/span>/);
  // No sender of its own: a hub notice reads Pill and a member's A member, never Hive or The assistant.
  assert.ok(!/"Hive" : "The assistant"/.test(row), "no inline Hive / The assistant fallback");
  assert.ok(!/const who = /.test(row), "no who() of its own");
  const sheet = code(read("asks/NoticeDetailSheet.tsx"));
  assert.match(fn(sheet, "useNoticeFrom"), /hub: "Pill", member: "A member"/);
});

test("the desktop's notice row: one button, plain words, its file as one line, Dismiss beside it", () => {
  const needs = code(read("asks/NeedsYou.tsx"));
  const row = fn(needs, "NoticeRow");
  assert.match(row, /<button type="button" class="ar akno-face" data-notice=\{id\(\)\} onClick=\{open\}>/, "the whole row is one button");
  assert.match(row, /const parts = createMemo\(\(\) => noticePreviewParts\(str\(n\(\)\.text\)\)\);/, "plain words, as the phone's row");
  assert.match(row, /<span class="akno-t">\s*<bdi>\{parts\(\)\.title \|\| noticeLead\(n\(\)\)\}<\/bdi>/);
  // A new device's notice alone goes without them: its line below names the device (`new-device-notice.test.mjs`).
  assert.match(row, /const device = useNewDevice\(n\);/);
  assert.match(row, /<Show when=\{!device\(\) && parts\(\)\.preview\}>\s*<span class="akno-pv">\s*<bdi>\{parts\(\)\.preview\}<\/bdi>\s*<\/span>/);
  assert.match(row, /const pins = useNoticePins\(id, \(\) => noticePinsKey\(n\(\)\)\);/, "its files read with every other row's in one go");
  // Its files and links as one line: the first's name, then tokens (`notice-attachments.test.mjs`).
  assert.match(row, /<span class="akno-att" data-device=\{device\(\) \? "" : undefined\}>\s*<Ic i=\{a\(\)\.icon\} class="ic s akno-att-i" \/>\s*<span class="akno-att-n">\{a\(\)\.name\}<\/span>/);
  // Beside the list it takes the entry of what was open there (`switchesBeside`): closing it and Back leave the Inbox.
  assert.match(row, /const open = \(\) => \(inboxWide\(\) && !phone\(\) \? go\(inboxPlace\(inboxScopeOf\(place\(\)\), \{ notice: id\(\) \}\), switchesBeside\(inboxScopeOf\(place\(\)\)\) \? \{ replace: true \} : undefined\) : hasPins\(\) \? go\(inboxPlace\(isHomeScope\(props\.where\) \? props\.where : pid\(\) \|\| null, \{ notice: id\(\) \}\)\) : props\.onRead\(id\(\)\)\);/);
  assert.match(row, /<button type="button" class="u-ib ib akno-x" aria-label=\{`Dismiss: \$\{noticeLead\(n\(\)\)\}`\}/);
  // Nothing of the old row: its words drawn whole, their fold, its file's card, its own links.
  for (const gone of ["<Words", "<NoticeCard", "ResizeObserver", "Show all", "Show less", "Open thread", "openThread", "akno-b", "akno-h", "data-fold"]) assert.ok(!row.includes(gone), `no ${gone} in the row`);
  // One button in the row's face: nothing nested in it.
  const face = row.slice(row.indexOf('class="ar akno-face"'), row.indexOf('<button type="button" class="u-ib ib akno-x"'));
  assert.equal((face.match(/<button/g) ?? []).length, 0, "no button inside the row's button");
  // The sheet stands over the list, never in the Notices group (which goes with its last notice): a notice dismissed
  // elsewhere closes it; its Dismiss takes the keyboard on to the next row, else the group's head, else the heading.
  assert.ok(!fn(needs, "NoticeGroup").includes("<NoticeDetailSheet"), "not inside the group");
  assert.match(fn(needs, "NoticeGroup"), /onRead=\{props\.onRead\}/);
  const screen = fn(needs, "NeedsYou");
  assert.match(screen, /<NoticeGroup [^>]*onRead=\{setReading\} \/>/);
  assert.match(screen, /<NoticeDetailSheet notice=\{readingRow\(\)\}[\s\S]*?onDismiss=\{\(id\) => \(setReading\(null\), dismissNoticeRow\(notices\(\), id, true\)\)\} \/>/);
  assert.match(screen, /createEffect\(\s*\(\) => !!reading\(\) && !readingRow\(\),\s*\(gone\) => \{\s*if \(gone\) setReading\(null\);/, "dismissed elsewhere, the sheet closes");
  const drop = fn(needs, "dismissNoticeRow");
  assert.match(drop, /`\.main\.akn li\[data-notice-id="\$\{CSS\.escape\(near\)\}"\] > \.akno-face`/);
  assert.match(drop, /\?\? noticesHead\(\)/, "the last notice's Dismiss: the group's head, else the heading");
  assert.match(needs, /const noticesHead = \(\) => document\.querySelector<HTMLElement>\("\.main\.akn \.gp\[data-group=notices\] h2 \.fw"\) \?\? document\.querySelector<HTMLElement>\("\.main\.akn h1"\);/);
  assert.match(needs, /<h1 class="tt" tabindex="-1">/, "the heading takes the keyboard");
  assert.ok(!/pinned:/.test(fn(needs, "NoticeRow")), "no class nothing reads");
});

test("Notices stand first in the list, above All clear, the access requests and the asks, and J and K step through them first", () => {
  // Owner, 24 Dec 2026: "Always keep notice at the top".
  const screen = fn(code(read("asks/NeedsYou.tsx")), "NeedsYou");
  assert.match(screen, /<div class="ng">\s*(?:\{\}\s*)?<Show when=\{notices\(\)\.length > 0\}>\s*<NoticeGroup [^>]*\/>\s*<\/Show>\s*(?:\{\}\s*)?<Show when=\{cleared\(\)\}>[\s\S]*?<ReviewQueueComplete\b[\s\S]*?<\/Show>\s*<Show when=\{clear\(\) && !cleared\(\)\}>\s*<AllClear alone=\{bare\(\)\} \/>\s*<\/Show>\s*<AccessRequestGroup [^>]*\/>\s*<For each=\{waits\(\) > 0 \? groups\(\) : \[\]\} keyed=\{\(g\) => g\.k\}>\s*\{\(g\) => <GroupList /);
  assert.equal((screen.match(/<NoticeGroup /g) ?? []).length, 1, "drawn in one place");
  assert.match(screen, /const ids = \[\.\.\.shownNotices\(\), \.\.\.shownAsks\(\)\];/, "the keys in the list's own order");
  // Only what the list shows: a group folded away is passed over, never unfolded by a key.
  assert.match(screen, /const shownNotices = \(\) => \(isFolded\(where, "notices", false\) \? \[\] : /);
  assert.match(screen, /const openGroups = \(\) => \(waits\(\) > 0 \? groups\(\) : \[\]\)\.filter\(\(g\) => !isFolded\(where, g\.k, !opens\(g\)\)\);/);
  assert.match(screen, /const shownAsks = \(\) => queueIds\(openGroups\(\)\);/);
  assert.match(screen, /open=\{opens\(g\(\)\)\}/, "folded as the group itself is drawn");
});

test("one notice sheet for every Inbox: wide on the desktop and the tablet, its words with the hub's pictures", () => {
  const sheet = code(read("asks/NoticeDetailSheet.tsx"));
  assert.match(sheet, /export function NoticeDetailSheet\(/);
  assert.match(sheet, /<Sheet\s+open=\{!!n\(\)\}\s+wide=\{!phone\(\)\}/, "720 wide on the desktop, the phone's own sheet there");
  // Title-only (no words, no links, no comment box drawn under them; a reply line stands in the foot): the sheet closes
  // up on its actions (`mbi-solo`).
  assert.match(sheet, /class=\{!body\(\) && links\(\)\.length === 0 && \(replies\(\) \|\| !\(comment\.open\(\) && from\.opens\(\)\)\) \? "mbi-sheet mbi-solo" : "mbi-sheet"\}/);
  assert.match(sheet, /<Show when=\{!replies\(\) && comment\.open\(\) && from\.opens\(\)\}>/, "the comment box shows on the same test that lifts mbi-solo");
  assert.match(sheet, /<Words text=\{body\(\)\} id=\{`mbi-n-\$\{str\(n\(\)\?\.id\)\}`\} class="mbi-words" hubImages project=\{props\.project \|\| undefined\} noteTo=\{picturesNoteTo\(\)\} \/>/);
  assert.match(sheet, /<Show when=\{noticeAsk\(n\(\)\)\}>[\s\S]*?openAsk\(id, \{ fromList: false \}\);[\s\S]*?>\s*(?:\{"Open ask"\}|Open ask)\s*<\/Btn>[\s\S]*?<Show when=\{from\.opens\(\)\}>/, "a notice about an ask opens that one, with a thread or none");
  assert.match(sheet, /<Show when=\{!noticeAsk\(n\(\)\)\}>\s*<Btn[\s\S]*?>\s*(?:\{"Open thread"\}|Open thread)\s*<\/Btn>\s*<\/Show>/, "any other its thread");
  // Dismiss while the notice is active and the list can dismiss it; a past one (Inbox History) reads only, with Close.
  assert.match(sheet, /<Show when=\{!past\(\) && !kept\(\) && props\.onDismiss\} fallback=\{<Btn onClick=\{props\.onClose\}>Close<\/Btn>\}>/);
  // The main button, except beside the one link a notice of Pill's is for (`noticePrimaryLink`), which then is, and while
  // a reply is written in the foot's own line: Send is the one filled then.
  assert.match(sheet, /const primary = createMemo\(\(\) => noticePrimaryLink\(n\(\)\)\);/);
  assert.match(sheet, /<a class=\{replies\(\) && comment\.draft\(\)\.trim\(\) \? "u-btn" : "u-btn pri"\} href=\{safeWeb\(l\(\)\.url\)!\} target="_blank" rel="noopener noreferrer">/);
  assert.match(sheet, /<Btn kind=\{primary\(\) \|\| \(replies\(\) && comment\.draft\(\)\.trim\(\)\) \? undefined : "pri"\} onClick=\{\(\) => n\(\) && dismiss\(\)\(str\(n\(\)!\.id\)\)\}>\s*Dismiss\s*</);
  assert.match(sheet, /import "\.\/notice-sheet\.css";/, "its rules load with it, wherever it is drawn");
  assert.match(sheet, /<time class="mbi-at num" datetime=\{isoTime\(at\(\)\)\} title=\{fullTime\(at\(\)\) \|\| undefined\}>\s*<bdi>\{\(finger\(\) \? dayClock : ago\)\(at\(\)\)\}<\/bdi>\s*<\/time>/, "a mouse's time in its list's words, the moment in its tooltip; a finger's (a phone, an iPad) the moment itself");
  const phoneInbox = code(read("asks/MobileInbox.tsx"));
  assert.ok(!/function (NoticeDetailSheet|useNoticeFrom|usePin|Mark)\(/.test(phoneInbox), "the phone's Inbox keeps no copy of its own");
  assert.match(phoneInbox, /<NoticeDetailSheet notice=\{readingRow\(\)\}/);
  const css = read("asks/notice-sheet.css");
  assert.match(css, /\.u-sheet\.mbi-sheet \.mbi-words :is\(ul, \[data-markdown="ul"\]\) \{\s*list-style-type: disc;/, "its lists keep their markers");
  assert.match(css, /\.u-sheet\.mbi-sheet \.mbi-words :is\(ol, \[data-markdown="ol"\]\) \{\s*list-style-type: decimal;/);
  assert.match(css, /\.u-sheet\.mbi-sheet \.mbi-pi > \.pic\.ltr \{[^}]*background: var\(--u-control\);/, "a project's letter on its tile");
  assert.match(css, /\.u-sheet\.mbi-sheet \.mbi-words :not\(pre\) > \[data-markdown="code"\] \{\s*background: var\(--u-control\);/, "inline code on its chip, off the sheet's own colour");
  assert.match(css, /\.u-sheet\.mbi-sheet\.mbi-solo \.mbi-sm \{\s*margin-bottom: 0;\s*\}/, "a title-only sheet: no gap under its who-and-when line");
  // 4px over the foot's own room: 6 of padding, so Copy ID is never cut or scrolled for, 2 of them over the foot.
  const solo = css.match(/\n\.u-sheet\.mbi-sheet\.mbi-solo \.u-sheet-b \{\s*margin-bottom: -(\d+)px;\s*padding-bottom: (\d+)px;\s*\}/);
  assert.equal(solo && Number(solo[2]) - Number(solo[1]), 4, "a title-only sheet: its body keeps no room under the line");
  for (const sel of [".u-sheet.mbi-sheet .mbi-sm {", ".u-sheet.mbi-sheet .mbi-words {", ".u-sheet.mbi-sheet .mbi-tw,"]) {
    assert.ok(css.includes(sel), sel);
    assert.ok(!read("asks/mobile-inbox.css").includes(sel), `${sel} said once`);
  }
});

test("the row's rules: the asks' columns, one line on the desktop, tokens only, never animated", () => {
  const css = read("design/asks-focus.css").replace(/\/\*[\s\S]*?\*\//g, "");
  const face = ".bd .app ul.al.akrl>li.akno>.ar.akno-face{";
  assert.ok(css.includes(`${face}grid-column:1;grid-row:1;display:grid;grid-template-columns:20px minmax(0,1fr) auto;grid-template-areas:"pi body body" ". who at";`), "two lines under 900px");
  assert.match(css, /@container um-needs \(min-width:900px\)\{[^@]*\.bd \.app ul\.al\.akrl>li\.akno>\.ar\.akno-face\{grid-template-columns:20px minmax\(240px,1fr\) 72px minmax\(0,200px\) minmax\(0,240px\) 76px;grid-template-areas:"pi body body body who at";/, "the asks' own tracks from 900px");
  assert.match(css, /\.bd \.akno-w>\.akno-t\{[^}]*-webkit-line-clamp:2;[^}]*font:var\(--u-t-name\)/, "13px titles, two lines at most");
  assert.match(css, /\.bd \.akno-w>\.akno-pv\{[^}]*-webkit-line-clamp:2;[^}]*color:var\(--u-text-2\);font:var\(--u-t-ui\)/);
  assert.match(css, /\.bd \.akno-w>:is\(\.akno-t,\.akno-pv\)\{display:block;white-space:nowrap;text-overflow:ellipsis\}/, "one line each on the desktop");
  // The file's line rests on the ground's control surface and lifts a step off the row's fill on a hover, as an ask row's answer
  // chip (`.akr-a1>.rt`) does: apart from the card either way.
  assert.match(css, /\.bd \.akno-w>\.akno-att\{[^}]*background:var\(--u-control-g\)/, "the file's line on the control surface, apart from the card");
  assert.ok(underHover(css, ".bd .akno>.ar:hover .akno-att", "background:color-mix(in srgb,var(--u-text) 6%,var(--u-control-g))"), "lifted under a hover");
  assert.match(css, /\.bd \.app ul\.al\.akrl>li\.akno\+li\.akno::before\{content:"";position:absolute;inset:0 8px auto;border-top:1px solid var\(--u-rule\);pointer-events:none\}/, "a hairline between notices, on the groups' rule");
  assert.ok(!/li\.akno\+li\.akno\{[^}]*border-radius:0/.test(css), "the row keeps its corners");
  assert.match(css, /\.bd \.akno-w>\.akno-att\{[^}]*margin-block:4px 2px;/, "room under the file's line");
  assert.ok(!/akno-w\{[^}]*font:var\(--u-t-read\)/.test(css), "nothing louder than an ask's row");
  for (const [, sel, body] of css.matchAll(/([^{}]*akno[^{}]*)\{([^{}]*)\}/g)) {
    for (const v of body.match(/var\(--[\w-]+/g) ?? []) assert.ok(v.startsWith("var(--u-"), `${sel}: ${v}`);
    assert.ok(!/transition|animation/.test(body), `${sel}: never animated`);
    assert.ok(!/#[0-9a-f]{3,8}\b|rgb\(|orange|box-shadow/i.test(body), `${sel}: no literal colour, no shadow`);
  }
});
