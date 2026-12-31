// The sheet and the script every Kit 3 stock View carries word for word (wiki `architecture/sidebar-pages/
// stock-views-kit-3-retrofit/recipes`). They stay out of kit.css: a phone whose Kit 3 is older than the classes would
// draw a newer View with no style, and nothing would warn it. So each bundle holds a copy, from `/*sheet:begin*/` to
// `/*sheet:end*/` and from `/*parts:begin*/` to `/*parts:end*/`, and each copy is held here, byte for byte, to
// fixtures/stock-kit3/sheet.css and parts.js. To change one, change the fixture and every `"kit": 3` package together.
//
// The two themselves are held too: they pass the kit's lint in a page, and each shared part does what its name says.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { HEvent, runBundle, settle } from "./stock-view-harness.mjs";
import { load } from "./ts.mjs";

const { lintPage } = await load("sidebar-pages/lint");
const HERE = dirname(fileURLToPath(import.meta.url));
const STOCK = resolve(HERE, "../../../crates/hub/stock_views");
const fixture = (name) => readFileSync(resolve(HERE, "fixtures/stock-kit3", name), "utf8");
const SHEET = fixture("sheet.css");
const PARTS = fixture("parts.js");

/** What is wrong with a bundle's copies of the two, in words. */
function copyProblems(html) {
  return [["sheet", SHEET], ["parts", PARTS]].flatMap(([name, want]) => {
    const [begin, end] = [`/*${name}:begin*/`, `/*${name}:end*/`];
    if (html.split(begin).length !== 2 || html.split(end).length !== 2) return [`${name}: one ${begin} and one ${end}`];
    return html.slice(html.indexOf(begin), html.indexOf(end) + end.length) === want ? [] : [`${name}: not the fixture's, byte for byte`];
  });
}

const folders = (at) => readdirSync(at, { withFileTypes: true }).filter((d) => d.isDirectory()).map((d) => d.name);
const packages = folders(STOCK).flatMap((niche) =>
  folders(join(STOCK, niche)).map((slug) => {
    const read = (file) => readFileSync(join(STOCK, niche, slug, file), "utf8");
    return { id: `${niche}.${slug}`, kit: JSON.parse(read("manifest.json")).kit, html: read("index.html") };
  }),
);

test("every Kit 3 stock View carries the shared sheet and script, byte for byte", () => {
  assert.ok(packages.length >= 56, `${packages.length} packages under ${STOCK}`);
  for (const p of packages.filter((k) => k.kit === 3)) assert.deepEqual(copyProblems(p.html), [], p.id);
});

/** A small Kit 3 View that carries both, and a settings block. */
const BLOCK = `<script type="application/json" id="pill-customize">
{"v":1,"live":true,"controls":[{"id":"start","at":"show","type":"choice","label":"Opens on","options":[["all","All"],["open","Open"]],"default":"all"},{"id":"dense","at":"layout","type":"toggle","label":"Compact rows","default":false}]}
</script>
`;
const page = (block = BLOCK) => `${block}<main class="u-page u-wb sk" id="t" data-layout="full">
  <div id="t-split">
    <section class="u-split-list u-pane" aria-label="Work">
      <div class="u-bar">
        <div id="t-tabs"></div>
        <div class="u-bar-q" id="t-find" hidden><input class="u-input" id="t-q" type="search" aria-label="Search work" placeholder="Search"></div>
        <span class="u-grow"></span>
        <button type="button" class="u-ib" id="t-search" aria-label="Search" aria-expanded="false"><pill-icon name="search"></pill-icon></button>
      </div>
      <div class="u-pane-body"><div class="sk-attn" id="t-attn" hidden></div><div id="t-rows"></div></div>
    </section>
    <section class="u-split-detail u-pane" aria-label="Selected work"><div class="u-pane-body" id="t-detail" data-pad></div></section>
  </div>
</main>
<style>
${SHEET}
</style>
<script>
${PARTS}
pill.ui.splitPane(document.getElementById("t-split"), { label: "Work" });
pill.ui.groupedList(document.getElementById("t-rows"), { label: "Work", groups: [] });
</script>
`;

test("the fixtures begin and end at their marks, and a copy that strays by a byte is found", () => {
  assert.ok(SHEET.startsWith("/*sheet:begin*/") && SHEET.endsWith("/*sheet:end*/"));
  assert.ok(PARTS.startsWith("/*parts:begin*/") && PARTS.endsWith("/*parts:end*/"));
  assert.deepEqual(copyProblems(page()), []);
  assert.deepEqual(copyProblems(page().replace("gap: 8px", "gap: 9px")), ["sheet: not the fixture's, byte for byte"]);
  assert.deepEqual(copyProblems(page().replace("var skPrefs", "var  skPrefs")), ["parts: not the fixture's, byte for byte"]);
  assert.deepEqual(copyProblems(page().replace("/*sheet:end*/", "")), ["sheet: one /*sheet:begin*/ and one /*sheet:end*/"]);
  assert.deepEqual(copyProblems("<main></main>").length, 2, "a View with neither");
});

test("a page of the two passes the kit's lint", () => {
  assert.deepEqual(lintPage(page(), { kit: 3 }), []);
  assert.deepEqual(lintPage(page(""), { kit: 3 }), [], "with no settings too");
});

/* ---- the shared parts, run ---- */

/** The page run, `$` its elements by id. The harness's DOM has no `replaceChildren`, which `skSearch` calls. */
async function open(pill = {}, block) {
  const at = await runBundle(page(block), pill);
  Object.getPrototypeOf(at.doc.body).replaceChildren ??= function (...nodes) {
    this.textContent = "";
    this.append(...nodes);
  };
  return { ...at, $: (id) => at.doc.getElementById(id) };
}
const iconsOf = (el) => el.querySelectorAll("pill-icon").map((i) => i.getAttribute("name"));

test("skEl, skIcon and skButton make what they are asked, and no more", async () => {
  const { win } = await open();
  const el = win.skEl("p", "sk-t", 0);
  assert.deepEqual([el.tagName, el.className, el.textContent], ["P", "sk-t", "0"]);
  assert.equal(win.skEl("p").hasAttribute("class"), false);
  assert.deepEqual([...win.skIcon("check", "ok", "Done", 14).attrs], [["name", "check"], ["data-tone", "ok"], ["label", "Done"], ["size", "14"]]);
  assert.deepEqual([...win.skIcon("check").attrs], [["name", "check"]]);

  const pressed = [];
  const plain = win.skButton("Approve", "pri", (b) => pressed.push(b), { icon: "check" });
  plain.click();
  assert.deepEqual([plain.type, plain.className, plain.textContent, iconsOf(plain), plain.hasAttribute("aria-haspopup")], ["button", "u-btn pri", "Approve", ["check"], false]);
  assert.ok(pressed.length === 1 && pressed[0] === plain, "its press is given the button, to open a menu under");
  const menu = win.skButton("Assign", "", null, { menu: true });
  assert.deepEqual([menu.className, menu.getAttribute("aria-haspopup"), iconsOf(menu)], ["u-btn", "menu", ["chevron-down"]]);
});

test("skMenu opens under its button and answers the id chosen, or null, with the focus back on the button", async () => {
  let pick = "b";
  const { win, doc, ui } = await open({ menu: () => (assert.equal(button.getAttribute("aria-expanded"), "true"), pick) });
  const button = win.skButton("More", "");
  doc.body.append(button);
  const items = [{ id: "a", label: "One" }, { id: "b", label: "Two" }];
  doc.activeElement = doc.body;
  assert.equal(await win.skMenu(button, items), "b");
  assert.equal(ui.menus[0].anchor, button);
  assert.equal(button.hasAttribute("aria-expanded"), false);
  assert.equal(doc.activeElement, button);
  const elsewhere = (doc.activeElement = doc.getElementById("t-q"));
  pick = null;
  assert.equal(await win.skMenu(button, items), null, "dismissed");
  assert.equal(doc.activeElement, elsewhere, "a focus that went somewhere stays there");
  assert.equal(await win.skMenu(button, []), null, "a menu the app refuses is no choice, not a throw");
  assert.equal(button.hasAttribute("aria-expanded"), false);
});

test("skSearch opens in the tabs' place by its button or `/`, and Escape closes it and lets the words go", async () => {
  const { win, doc, $ } = await open();
  const [field, tabs, input, button] = ["t-find", "t-tabs", "t-q", "t-search"].map($);
  const said = [];
  const search = win.skSearch({ field, tabs, input, button, onInput: (words) => said.push(words) });
  const now = () => [field.hidden, tabs.hidden, button.getAttribute("aria-expanded"), button.getAttribute("aria-label"), iconsOf(button).join()];
  const OPEN = [false, true, "true", "Close search", "x"];
  const SHUT = [true, false, "false", "Search", "search"];
  const press = (on, key, more = {}) => {
    const e = new HEvent("keydown", { key, ...more });
    on.dispatchEvent(e);
    return e.defaultPrevented;
  };

  button.click();
  assert.deepEqual([now(), doc.activeElement === input], [OPEN, true]);
  input.value = "late";
  input.dispatchEvent(new HEvent("input"));
  assert.equal(press(input, "/"), false, "a `/` typed into a field is a letter");
  assert.equal(press(input, "Escape"), true);
  assert.deepEqual([now(), doc.activeElement === button, input.value, said], [SHUT, true, "", ["late", ""]]);

  assert.equal(press(doc.body, "/", { metaKey: true }), false);
  assert.deepEqual(now(), SHUT);
  assert.equal(press(doc.body, "/"), true);
  assert.deepEqual(now(), OPEN);
  search.open(false);
  assert.deepEqual([now(), said.length], [SHUT, 2], "closed with no words: nothing to say");
  search.open(true);
  search.open(true);
  assert.deepEqual(now(), OPEN);
  search.open(false);

  // One pane, the detail over the list: `/` would open it where no one sees. Back on the list, or beside it, it opens.
  const split = $("t-split");
  split.setAttribute("data-stack", "");
  split.setAttribute("data-show", "detail");
  assert.deepEqual([press(doc.body, "/"), now()], [false, SHUT]);
  split.setAttribute("data-show", "list");
  assert.deepEqual([press(doc.body, "/"), now()], [true, OPEN]);
  search.open(false);
  split.removeAttribute("data-stack");
  split.setAttribute("data-show", "detail");
  assert.deepEqual([press(doc.body, "/"), now()], [true, OPEN]);
});

test("skDots sets facts on a line, a mid-dot with each but the first, and the words read as they did", async () => {
  const { win, $ } = await open();
  const into = $("t-detail");
  assert.equal(win.skDots(into, "INV-2033 \u00b7 46 days late \u00b7 Halden"), into);
  assert.equal(into.textContent, "INV-2033 \u00b7 46 days late \u00b7 Halden");
  assert.deepEqual(into.children.map((f) => [f.className, f.querySelectorAll(".sk-dot").length]), [["sk-f", 0], ["sk-f", 1], ["sk-f", 1]]);
  const tone = win.skEl("span", "u-tone", "SEV1");
  const line = win.skDots(win.skEl("p"), ["INC-1", tone]);
  assert.deepEqual([line.textContent, tone.parentElement.className], ["INC-1 \u00b7 SEV1", "sk-f"]);
  assert.equal(win.skDots(win.skEl("p"), "One fact").querySelector(".sk-dot"), null);
});

test("skSec folds by its heading, and skCall says what waits, in its tone", async () => {
  const { win, $ } = await open();
  const into = $("t-detail");
  const body = win.skSec(into, "Checks", "3 of 4");
  const [section] = into.children;
  const heading = section.querySelector(".u-isec-t");
  assert.deepEqual([section.getAttribute("aria-label"), heading.textContent, section.querySelector(".u-tally").textContent], ["Checks", "Checks", "3 of 4"]);
  const state = () => [heading.getAttribute("aria-expanded"), body.hidden];
  assert.deepEqual(state(), ["true", false]);
  heading.click();
  assert.deepEqual(state(), ["false", true]);
  heading.click();
  assert.deepEqual(state(), ["true", false]);
  win.skSec(into, "Notes");
  assert.equal(into.children[1].querySelector(".u-tally"), null);

  const call = win.skCall(into, "warn", "clock", "Approval needed", "2h");
  assert.ok(into.lastChild === call && call.matches(".u-panel.sk-call"));
  assert.deepEqual([call.getAttribute("aria-label"), call.textContent, call.querySelector("pill-icon").getAttribute("data-tone")], ["Approval needed", "Approval needed2h", "warn"]);
  assert.equal(win.skCall(into, "warn", "clock", "Approval needed").querySelector("small"), null);
});

test("skAttn shows the one thing that needs a look, with Discuss beside it, and hides with nothing", async () => {
  const { win, $ } = await open();
  const into = $("t-attn");
  const did = [];
  const one = { verb: "Open", title: "Payments are failing", note: "42m", icon: "alert", tone: "fault", open: () => did.push("open"), discuss: () => did.push("discuss") };
  win.skAttn(into, one);
  assert.equal(into.hidden, false);
  assert.deepEqual(into.children.map((b) => b.getAttribute("aria-label")), ["Open: Payments are failing", "Discuss: Payments are failing"]);
  assert.deepEqual([into.querySelector(".sk-t").textContent, into.querySelector(".sk-m").textContent], ["Payments are failing", "42m"]);
  for (const b of into.children) b.click();
  assert.deepEqual(did, ["open", "discuss"]);
  win.skAttn(into, { ...one, discuss: undefined });
  assert.equal(into.children.length, 1, "drawn again, not twice");
  win.skAttn(into, null);
  assert.deepEqual([into.hidden, into.children.length], [true, 0]);
});

/** What the page's own objects say, as this file's: `deepEqual` holds two realms' apart. */
const plain = (v) => JSON.parse(JSON.stringify(v));

test("skPrefs answers each setting's default, or what the member chose, and follow hears a change", async () => {
  const { win, doc, $ } = await open();
  assert.deepEqual(plain(win.skPrefs.now), { start: "all", dense: false });
  const heard = [];
  win.skPrefs.follow((now) => heard.push(plain(now)));
  const block = $("pill-customize");
  block.textContent = JSON.stringify({ ...JSON.parse(block.textContent), values: { start: "open", gone: 1 } });
  assert.equal(win.skPrefs.now.start, "all", "not before the event");
  doc.dispatchEvent(new HEvent("pill:customize"));
  assert.deepEqual(heard, [{ start: "open", dense: false }], "a value for no control is left out");
  assert.deepEqual(plain(win.skPrefs.now), heard[0]);
});

test("skPrefs with a saved value opens on it; with no block, or one that does not read, it is empty and throws nothing", async () => {
  const saved = await open({}, BLOCK.replace('{"v":1,', '{"v":1,"values":{"dense":true},'));
  assert.deepEqual(plain(saved.win.skPrefs.now), { start: "all", dense: true });
  for (const block of ["", BLOCK.replace('"live":true', '"live":')]) {
    const { win, doc } = await open({}, block);
    assert.deepEqual(plain(win.skPrefs.now), {});
    const heard = [];
    win.skPrefs.follow((now) => heard.push(plain(now)));
    doc.dispatchEvent(new HEvent("pill:customize"));
    await settle();
    assert.deepEqual(heard, [{}]);
  }
});
