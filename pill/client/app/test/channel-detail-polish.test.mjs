// A channel's page in the Assistant, polished (waves/active #13158, itm_01M9V886VS8R7FQPT4QV82QQTQ): the owner's Telegram
// page read "so messy". Eight fixes, each held here with no page: one head that holds the state (no second row naming the
// channel), kit controls that show on the panel, How it writes on the ledger's own row, Fresh after as one pill with no
// "Never min", no Plan & capabilities section that only says there is no plan, the link out's own icon and its row,
// Access's heading and rows on the ledger's rhythm, and reported facts receding behind what can be changed.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"));
/** A file's code with its comments taken out, so a word in a comment never passes for one on screen. */
const code = (path) => source(path).replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`])\/\/.*$/gm, "$1").replace(/\{\/\*[\s\S]*?\*\/\}/g, "");
const css = () => source("design/assistant.css").replace(/\/\*[\s\S]*?\*\//g, "");
/** The declarations of the one rule written exactly as `selector{…}` at a line's start (assistant.css is one rule a line). */
const rule = (sheet, selector) => {
  const all = sheet.split("\n").filter((l) => l.startsWith(`${selector}{`));
  assert.equal(all.length, 1, `one rule for ${selector}`);
  return all[0].slice(selector.length + 1, all[0].indexOf("}"));
};

const lines = code("assistant/Lines.tsx");
const page = lines.slice(lines.indexOf("function ChannelPage("), lines.indexOf("function PluginPage("));
const head = lines.slice(lines.indexOf("function Head("), lines.indexOf("function LRow("));
const plan = lines.slice(lines.indexOf("function Plan("), lines.indexOf("function ChannelPage("));

test("1. the head holds the state: no row under it names the channel again", () => {
  assert.match(head, /status\?: JSX\.Element/, "Head takes a state for its end");
  // Read once, as the kit reads an icon (kit/Row.tsx): never built a second time for the body.
  assert.match(head, /<Show when=\{props\.status\}>\{\(s\) => <div class="lnhs">\{s\(\) as JSX\.Element\}<\/div>\}<\/Show>/);
  assert.match(head, /<div class="lnk">\s*<h2 tabindex="-1">\{props\.name\}<\/h2>\s*\{props\.children\}/, "the name, and a line under it");
  // The state word sits in the head, announced as it changes.
  assert.match(page, /<Head\s+icon=\{lineIcon\(channelKind\(props\.c\), name\(\)\)\}\s+name=\{label\(\)\}\s+class="lnst"\s+status=\{\s*<span class="lnv" role="status">\s*<StateWord word=\{stateWord\(\)\} stands=\{atFault\(\)\} fault=\{atFault\(\) && !checking\(\)\} \/>/);
  // Under the name: the account's label and the channel's own address, each once and never the name itself.
  assert.match(page, /const idLines = createMemo\(\(\) => \[\.\.\.new Set\(\[account\(\), ownShown\(props\.c\)\]\.map\(\(s\) => \(s \?\? ""\)\.trim\(\)\)\.filter\(\(s\) => s && s !== label\(\)\)\)\]\);/);
  assert.match(page, /<Show when=\{idLines\(\)\.length > 0\}>\s*<div class="ameta">/);
  assert.doesNotMatch(page, /fallback=\{<span>\{label\(\)\}<\/span>\}/, "the name is never drawn a second time as the state row's fallback");
  assert.equal((page.match(/<StateWord /g) ?? []).length, 1, "one state word");
  // The fault is its own block under the head: the hub's reason, one filled button that names the mend, never "Fix".
  const fault = page.slice(page.indexOf("<Show when={atFault() && !line().paused}>"));
  assert.match(fault, /^<Show when=\{atFault\(\) && !line\(\)\.paused\}>\s*<div class="ads lnfb">\s*<div class="lnfault">\s*<Show when=\{faultReason\(\)\}>\s*<p>\{faultReason\(\)\}<\/p>/);
  assert.match(fault, /<button type="button" class="u-btn pri" aria-disabled=\{mendOff\(\) \? "true" : undefined\} onClick=\{\(\) => !mendOff\(\) && mend\(\)\}>\s*<span>\{fault\(\)\.label\}<\/span>/);
  assert.ok(page.indexOf("<Head") < page.indexOf('class="ads lnfb"') && page.indexOf('class="ads lnfb"') < page.indexOf('name="On"'), "under the head, over the rows");
  const sheet = css();
  assert.doesNotMatch(sheet, /(^|[^-\w])\.lnst\{/m, "no state row's own rules are left");
  assert.match(rule(sheet, ".adh.lnh>.lnhs"), /justify-content:flex-end/, "the state at the head's end");
  assert.match(sheet, /@container \(max-width:559px\)\{\.adh\.lnh:has\(>\.lnhs\)\{grid-template-columns:auto minmax\(0,1fr\) auto\}\}/, "and still beside the name in a narrow detail");
  // A page on its own (a phone, a tablet's one column) hides the head's name (the bar says it), never the state: the head
  // keeps a 44px line, on its page's own gutter.
  const phone = rule(sheet, ".asx.astk.adet .adp .adh.lnh:has(>.lnhs)");
  assert.match(phone, /display:flex/);
  assert.match(phone, /min-height:44px/);
  assert.match(phone, /padding:8px 24px/);
  assert.match(rule(sheet, ".asx.aphn.adet .adp .adh.lnh:has(>.lnhs)"), /^padding:8px 16px$/);
  assert.match(rule(sheet, ".asx.astk.adet .adp .adh.lnh h2"), /clip-path:inset\(50%\)/, "one visible name, the heading kept");
  // Reading order as on the desktop (Step 4, Minor 5): account and address at the start, the state word at the end; with
  // nothing under the name, the name's box gives way (its heading kept for a screen reader) and the state word starts.
  assert.match(phone, /justify-content:space-between/);
  assert.doesNotMatch(sheet, /order:-1/, "never the state word before the account in the DOM's stead");
  assert.match(rule(sheet, ".asx.astk.adet .adp .adh.lnh>.lnk:not(:has(.ameta))"), /^display:contents$/, "never display:none: the heading stays");
  assert.match(rule(sheet, ".lnfault"), /background:var\(--step\)/);
});

test("1b. every page with that head is named by the bar, which alone says it on a phone and a tablet: Shared links too", () => {
  const shown = code("assistant/Assistant.tsx").split("const shown = createMemo(")[1].split("\n  });")[0];
  const sharing = shown.indexOf('if (sel === SHARING_SEL && cardsOnHub()) return ');
  assert.ok(sharing > 0, "Shared links has its own name");
  assert.ok(sharing < shown.indexOf("linesTarget("), "before its address is read as a routine's");
  for (const kind of ["channel", "plugin", "attach", "create", "routine"]) assert.ok(shown.includes(`it.kind === "${kind}"`), kind);
  // With no state in it that head has no height there: no line of the first section's under the bar, a phone's as a tablet's.
  assert.match(rule(css(), ".asx.astk.adet .adp .adh.lnh:not(:has(>.lnhs))+.ads"), /^border-top:0$/);
  // Shared links' list stands on the page's own edges, as the rows over it do: no inset of its own.
  assert.doesNotMatch(source("design/cards.css"), /\.ln-shl\b/);
});

test("2. a kit control on the list's and the page's panel steps off the panel, and off the ground on a phone", () => {
  const sheet = css();
  const panel = sheet.slice(sheet.indexOf(".alp,.adp{"), sheet.indexOf("}", sheet.indexOf(".alp,.adp{")));
  assert.match(panel, /--u-surf:var\(--u-panel\)/);
  // Step 4, P2-2: kit and legacy step are one tone, so a Sel, a chip and a kit button on one ledger never differ (Paper's
  // --control #DEDED9 included).
  assert.match(panel, /--step:var\(--control\)/);
  assert.match(panel, /--u-step:var\(--control\)/);
  assert.match(panel, /--u-hover:color-mix\(in srgb,var\(--control\) 60%,transparent\)/);
  const phone = rule(sheet, ".asx.aphn :is(.alp,.adp)");
  for (const d of ["--step:var(--control-g)", "--surf:var(--ground)", "--u-surf:var(--u-ground)", "--u-step:var(--control-g)", "--u-hover:color-mix(in srgb,var(--control-g) 60%,transparent)"]) assert.ok(phone.includes(d), d);
});

test("3. How it writes sits on the ledger's row: its words at the start in the text colour, its chip at the end", () => {
  const sheet = css();
  const grid = rule(sheet, ".asx .lnsty>.styf");
  assert.match(grid, /grid-template-columns:minmax\(0,1fr\) auto/);
  assert.match(grid, /align-items:center/);
  assert.match(grid, /width:100%/);
  const words = rule(sheet, ".asx .lnsty .styk");
  assert.match(words, /color:var\(--text\)/, "as a row's name (.lnk), never the second colour");
  assert.match(words, /font:var\(--t-ui\)/);
  assert.match(rule(sheet, ".asx .lnsty .styv"), /justify-content:flex-end/);
  const chip = rule(sheet, ".asx .lnsty .chip.styc");
  assert.match(chip, /margin:0/, "no overhang past the row's edges (start-edge alignment)");
  assert.match(chip, /border:0/);
  assert.match(chip, /background:var\(--step\)/, "the Sel's own fill");
  assert.match(chip, /height:var\(--u-tap,32px\)/, "32px to a mouse, 44px to a finger");
  assert.match(rule(sheet, ".asx.aphn .lnsty .chip.styc"), /height:44px/);
  // Custom: Instructions and its field take the whole row under the chip.
  // Only Instructions' own label (the one before the textarea): a Voice row, if one comes, stays two columns (Minor 1).
  assert.match(rule(sheet, ".asx .lnsty .styk:has(+.styv .stya)"), /grid-column:1\/-1/);
  assert.doesNotMatch(sheet, /\.styk\+\.styv\+\.styk/);
  assert.match(rule(sheet, ".asx .lnsty .styv:has(.stya)"), /grid-column:1\/-1/);
  // StyleField keeps its own grid on every other screen.
  assert.match(source("design/picker.css"), /\.styf\{display:grid;grid-template-columns:max-content minmax\(0,1fr\)/);
});

test('4. Fresh after is one pill, with no spin buttons and never "Never min"', () => {
  const sheet = css();
  const pill = rule(sheet, ".lnnum");
  for (const d of ["display:inline-flex", "height:var(--u-tap,32px)", "border-radius:999px", "background:var(--step)", "padding:0 12px"]) assert.ok(pill.includes(d), d);
  assert.match(rule(sheet, ".lnnum:focus-within"), /outline:2px solid var\(--text\);outline-offset:1px/, "the pill shows the focus");
  // Scoped under .asx (0,3,0): the phone's html[data-u-at=phone] .u-input (0,2,1) never puts its padding back.
  const field = rule(sheet, ".asx .lnnum .u-input");
  for (const d of ["padding:0", "border-radius:0"]) assert.ok(field.includes(d), d);
  // Only the pill draws the ring: the field's own kit focus ring (.u-input:focus-visible, kit :focus-visible) is off.
  assert.match(rule(sheet, ".asx .lnnum .u-input:is(:focus,:focus-visible)"), /^outline:none$/);
  assert.match(rule(sheet, ".asx .lnnum .u-input::placeholder"), /color:var\(--text-2\)/);
  for (const d of ["background:transparent", "padding:0", "text-align:end", "outline:none", "appearance:textfield", "-moz-appearance:textfield"]) assert.ok(field.includes(d), d);
  // As wide as what it holds ("15", or "Never"), never a fixed 56px with the minutes far from "min" (Minor 6).
  for (const d of ["width:auto", "min-width:2ch", "max-width:72px", "field-sizing:content"]) assert.ok(field.includes(d), d);
  assert.doesNotMatch(field, /width:56px/);
  // All of the pill is the field, by room its margin takes back: a finger has its 44 however short the number, and the
  // pill is never wider than what it says (a 44px field stood "45" off to one side of it).
  for (const d of ["box-sizing:content-box", "margin-inline:-12px", "padding:0 12px"]) assert.ok(field.includes(d), d);
  assert.equal(rule(sheet, ".asx .lnnum:has(>.aq) .u-input"), "margin-inline-end:-36px;padding-inline-end:36px");
  assert.equal(rule(sheet, ".lnnum>.aq"), "pointer-events:none", "a press on min is the field's");
  assert.doesNotMatch(sheet, /\.lnnum \.u-input\{min-width:44px/);
  assert.match(rule(sheet, ".asx .lnnum .u-input::-webkit-inner-spin-button,.asx .lnnum .u-input::-webkit-outer-spin-button"), /-webkit-appearance:none;margin:0/);
  assert.match(rule(sheet, ".asx.aphn .lnnum"), /height:44px/);
  const row = page.slice(page.indexOf('<LRow name="Fresh after"'), page.indexOf('title="Setup"'));
  assert.match(row, /placeholder="Never"/);
  assert.match(row, /<Show when=\{freshTyped\(\)\}>\s*<span class="aq" aria-hidden="true">\s*min\s*<\/span>\s*<\/Show>/, "min only once there are minutes");
  assert.doesNotMatch(row.replace(/<Show when=\{freshTyped\(\)\}>[\s\S]*?<\/Show>/, ""), />\s*min\s*</, "no other min");
  assert.match(row, /aria-describedby=\{ids\.unit\}/);
  assert.match(row, /<span class="sr" id=\{ids\.unit\}>\s*Minutes\s*<\/span>/, "a screen reader always hears the unit");
  assert.match(row, /onInput=\{\(e\) => setFreshTyped\(e\.currentTarget\.value\.trim\(\) !== ""\)\}/, "typed minutes show it at once");
  assert.match(page, /const \[freshTyped, setFreshTyped\] = createSignal\(fresh\(\) != null/);
  assert.match(page, /createEffect\(fresh, \(f\) => \{\s*setFreshTyped\(f != null\);/, "a saved value, or one cleared, says it again");
  // 0 or a negative saves Never: the field is emptied, never left reading "0 min" (Minor 3).
  // ...at once, before the save is sent, never "0 min" while it is in flight; a refusal puts the saved value back.
  const change = row.slice(row.indexOf("onChange="));
  assert.match(change, /if \(!\(n > 0\)\) \{\s*el\.value = "";\s*setFreshTyped\(false\);\s*\}\s*void act\("channel\.update"/);
  assert.match(change, /if \(!out\.ok\) \{\s*say\(out\.reason\);\s*el\.value = fresh\(\) == null \? "" : String\(fresh\(\)\);\s*setFreshTyped\(fresh\(\) != null\);\s*\}\s*\}\);/);
  assert.doesNotMatch(change, /else if \(!\(n > 0\)\)/, "not only after the save comes back");
  assert.doesNotMatch(row, /data-empty/, "no attribute nothing reads (Minor 2)");
  // An id is one token: "Telegram desk" would split an aria reference in two.
  assert.match(page, /const idKey = name\(\)\.replace\(\/\[\^\\w-\]\+\/g, "_"\);/);
  assert.match(page, /unit: `lnu-\$\{idKey\}`/);
});

test("5. no Plan & capabilities section only to say the plugin reports no plan", () => {
  assert.match(plan, /function Plan\(props: \{ tier: Row \| null \| undefined \}\)/);
  assert.match(plan, /<Show when=\{x\(\)\}>\s*<LSec title="Plan & capabilities">/);
  assert.doesNotMatch(plan, /doesn't report a plan|Detecting plan/);
  assert.match(page, /<Plan tier=\{tier\(\)\} \/>/);
  assert.match(plan, /"Plan pending detection"/, "a tier still being read says so, inside a real section");
  const channels = code("settings/Channels.tsx");
  const card = channels.slice(channels.indexOf("function PlanCard("), channels.indexOf("function Configuration("));
  assert.match(card, /<Show when=\{tier\(\)\}>\s*\{\(one\) => \(\s*<Section title="Plan & capabilities" class="dst">/);
  assert.equal((card.match(/<Show when=\{tier\(\)\}>/g) ?? []).length, 1, "one Show for the tier (Minor 10)");
  assert.doesNotMatch(card, /doesn't report a plan|Detecting plan/);
  assert.doesNotMatch(channels, /doesn't report a plan|Detecting plan/);
});

test("6. a link out wears the open-in-new icon, and the channel's provider dashboard is a ledger row", () => {
  const parts = code("settings/DetailParts.tsx");
  const out = parts.slice(parts.indexOf("export function OutLink("), parts.indexOf("export function Section("));
  assert.match(out, /<Ic i="i-open" class="ic s" \/>/);
  assert.doesNotMatch(out, /i-out/, "i-out is a person with an arrow");
  assert.match(out, /<a class=\{props\.class \?\? "olk"\}/, "a class passes through");
  const sprite = source("design/sprite.svg");
  assert.match(sprite, /<symbol id="i-open"/);
  // "Provider | Telegram dashboard", never "Dashboard | Telegram dashboard" (Minor 4).
  assert.match(page, /<LRow name="Provider">\s*<OutLink href=\{setup\(\)\.url\} class="u-btn quiet lnlink">\s*<span>\{dashboardName\(siteName\(setup\(\)\.url\)\)\}<\/span>\s*<\/OutLink>\s*<\/LRow>/);
  assert.doesNotMatch(page, /<div class="lnr">\s*<OutLink/, "never a bare row of its own");
  assert.match(rule(css(), ".lnlink>.ic"), /width:16px;height:16px/);
  // The chevron and the arrow end on the edge the other rows' controls do: the fill's side padding hangs past it.
  assert.match(rule(css(), ".asx .lnv>.u-btn.quiet"), /padding:0 10px/);
  assert.match(rule(css(), ".asx .lnv>.u-btn.quiet.lnlink"), /margin-inline-end:-10px/);
  assert.match(rule(css(), ".asx .lnv>button.lnlink>.u-ic,.lnacc .u-list .u-row-e>.u-ic"), /margin-inline-end:-5px/, "Plugin's, and Access's rows with it");
  assert.match(rule(css(), ".asx .lnv>a.lnlink>.ic"), /margin-inline-end:-2px/);
  // OutLink's .olk (and its reset) is replaced by the class it is passed: the link resets its own underline (P2-1).
  assert.match(rule(css(), ".lnlink"), /text-decoration:none/);
});

test("7. Access reads as every section on the page: its heading as an .ads h3, its rows on the ledger's rules", () => {
  const sheet = css();
  const h = rule(sheet, ".lnacc .u-set-sec>h2");
  for (const d of ["display:flex", "align-items:center", "min-height:24px", "margin:0 0 8px", "padding:0", "border:0", "color:var(--text)", "font:var(--t-name)", "text-transform:none", "letter-spacing:normal"]) assert.ok(h.includes(d), d);
  assert.match(rule(sheet, ".lnacc .u-set-sec"), /margin:0;padding:0;border:0/);
  assert.match(rule(sheet, ".lnacc .u-list>li+li"), /border-top:1px solid var\(--line\)/);
  const row = rule(sheet, ".lnacc .u-list .u-row");
  assert.match(row, /min-height:var\(--u-row,40px\)/);
  assert.match(row, /padding:6px 0/, "no inline bleed: the ledger's start edge");
  assert.match(row, /border-radius:0/);
  // Reach still draws it as the kit's section and list.
  assert.match(code("settings/Reach.tsx"), /<Sec title="Access" id=\{sid\} class="u-set-sec">\s*<ul class="u-list"/);
});

test("9. a phone's row puts a control too wide to share the line under its name, never over it (Layer-3 #14653)", () => {
  const sheet = css();
  const row = rule(sheet, ".asx.aphn .lnr");
  assert.match(row, /flex-wrap:wrap/);
  assert.match(row, /row-gap:6px/);
  // The name keeps a 120px basis: with flex:1 (a 0% basis) "New senders" sat beside "As every channel (…)" and was crushed.
  const name = rule(sheet, ".asx.aphn .lnr>.lnk");
  for (const d of ["flex:1 0 120px", "min-width:min(120px,100%)", "overflow-wrap:break-word"]) assert.ok(name.includes(d), d);
  assert.match(rule(sheet, ".asx.aphn .lnv"), /max-width:100%/);
  // And a tablet's narrow column, where a value kept to 60% of the row cut the same choice short.
  assert.ok(sheet.includes("@container (max-width:559px){.asx .lnr{flex-wrap:wrap;row-gap:6px}.asx .lnr>.lnk{flex:1 0 120px;min-width:min(120px,100%);overflow-wrap:break-word}.asx .lnv{max-width:100%}}"));
});

test("8. reported facts recede; Change and Add read as buttons", () => {
  const sheet = css();
  assert.match(rule(sheet, ".asx .lnv>:is(.num,[data-debounce=declared])"), /color:var\(--text-2\)/);
  assert.match(page, /<span data-debounce="declared">\{waitsValue\(waits\(\)\)\}<\/span>/, "the declared Waits kept as it is");
  const btn = rule(sheet, ".asx .lnv>.u-btn.quiet");
  assert.match(btn, /height:var\(--u-tap,32px\)/);
  assert.match(btn, /padding:0 10px/);
  assert.match(btn, /border-radius:999px/);
  assert.match(rule(sheet, ".asx .lnv>.u-btn.quiet:not(.lnlink)"), /background:var\(--step\)/, "a tonal pill, the ledger's one control tone (P2-2)");
  assert.match(rule(sheet, ".asx .lnv>.u-btn.quiet:hover"), /background:var\(--u-hover\)/);
  // Every colour here is a role token: no new colour.
  const added = sheet.slice(sheet.indexOf(".asx .lnv>:is(.num"), sheet.indexOf(".lnrm,.asx .lnrm"));
  assert.doesNotMatch(added, /#[0-9a-f]{3,8}\b|rgb\(|hsl\(/i);
});
