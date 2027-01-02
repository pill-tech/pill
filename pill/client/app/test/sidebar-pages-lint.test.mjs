// Sidebar Pages (S3): the publish-time lint. It has the spec's 26 rule ids in order (Kit 2's six, then `customize`, last), finds every bad fixture
// under its rule with words that say what to do, passes the good ones clean, closes the known ways round it, reports
// at most a few findings per rule, and runs in time linear in the bundle (a 2 MiB adversarial bundle in well under a
// second). The fixtures are written to be shared with the hub's lint.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { inTime } from "./in-time.mjs";
import { load } from "./ts.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const FIX = JSON.parse(readFileSync(resolve(HERE, "fixtures/sidebar-pages-lint.json"), "utf8"));
const { lintPage, lintHtml, kitNeeded, ruleSays, RULES, RULE_IDS, KIT3_CLASSES, KIT3_HELPERS, KIT3_TOKENS, MOST_PER_RULE, MOST_FINDINGS } = await load("sidebar-pages/lint");
const { blockProblems } = await load("sidebar-pages/customize");
const { KIT_LEAST, KIT_VERSION } = await load("sidebar-pages/types");

const CANON = ["raw-color", "shadow", "gradient", "radius", "font", "emoji", "h1", "position-fixed", "viewport-height", "inline-handler", "eval", "external-url", "empty", "size", "script-src", "stylesheet-link", "embed", "icon", "clipboard-api", "kit-api", "undeclared-port", "port-escape", "unlabelled-control", "status-dot", "drag-only", "customize"];
const KIT2 = CANON.slice(19, 25);

test("lint: the spec's 26 rule ids, core 12, structural 6, clipboard-api, Kit 2's 6 then customize, each with its words", () => {
  assert.deepEqual([...RULE_IDS], CANON);
  assert.deepEqual(Object.keys(RULES), CANON);
  assert.deepEqual(FIX.rules, CANON, "the shared fixtures name the same ids");
  for (const r of CANON) assert.ok(typeof RULES[r] === "string" && RULES[r].length > 20, r);
});

test("lint: every bad fixture is found under its rule, with words that say what to do", () => {
  assert.equal(FIX.kit, KIT_VERSION);
  for (const f of FIX.bad) {
    const found = lintPage(f.html);
    const it = found.find((x) => x.rule === f.rule);
    assert.ok(it, `${f.name}: expected ${f.rule}, got ${JSON.stringify(found)}`);
    assert.ok(it.message.startsWith(RULES[f.rule]), f.name);
    assert.ok(it.line >= 1, f.name);
  }
  const rules = new Set([...FIX.bad, ...FIX.kit2, ...FIX.customize].map((f) => f.rule));
  for (const r of CANON) if (r !== "size") assert.ok(rules.has(r), `a fixture for ${r}`);
});

// The same cases the hub's linter reads (sidebar_page_lint.rs `kit2_fixtures_are_found_at_the_same_lines`): each found
// under its rule at exactly its line and nowhere else, and each negative clean of Kit 2's rules.
test("lint: Kit 2's rules find every shared fixture at exactly the hub's line, and pass every negative", () => {
  const opts = (f) => (f.declaredSlots ? { declaredSlots: f.declaredSlots } : {});
  for (const r of KIT2) assert.ok(FIX.kit2.filter((f) => f.rule === r).length >= 2, `two fixtures for ${r}`);
  for (const f of FIX.kit2) {
    const found = lintPage(f.html, opts(f));
    const lines = found.filter((x) => x.rule === f.rule).map((x) => x.line);
    assert.deepEqual(lines, [f.line], `${f.name}: ${JSON.stringify(found)}`);
    assert.ok(found.find((x) => x.rule === f.rule).message.startsWith(RULES[f.rule]), f.name);
  }
  for (const f of FIX.kit2_ok) {
    const found = lintPage(f.html, opts(f)).filter((x) => KIT2.includes(x.rule));
    assert.deepEqual(found, [], f.name);
  }
  assert.ok(FIX.kit2.some((f) => f.declaredSlots) && FIX.kit2_ok.some((f) => f.declaredSlots), "declaredSlots cases both ways");
  assert.equal(lintHtml, lintPage, "lintHtml is the spec's name for lintPage");
});

// Kit 3's cases, the hub's linter's too (`kit3_fixtures_are_found_alike_under_either_kit`): found at the same line, passed
// clean, held to kit 2 where a hub offers no more, and each said to need the same kit.
test("lint: kit 3's cases are found, passed and held to kit 2 exactly as the hub does", () => {
  const at = (html, kit) => lintPage(html, { kit }).map((x) => [x.rule, x.line]);
  for (const f of FIX.kit3) {
    const found = lintPage(f.html);
    assert.deepEqual(found.map((x) => [x.rule, x.line]), [[f.rule, f.line]], `${f.name}: ${JSON.stringify(found)}`);
    assert.deepEqual(at(f.html, 3), at(f.html), `${f.name}: this app's own kit when none is said`);
    assert.deepEqual(at(f.html, 2), [[f.rule, f.line]], `${f.name}, under kit 2`);
    assert.equal(kitNeeded(f.html), f.needs, f.name);
  }
  for (const f of FIX.kit3_ok) {
    assert.deepEqual(lintPage(f.html), [], f.name);
    assert.deepEqual(at(f.html, 2), f.kit2, `${f.name}, under kit 2`);
    assert.equal(kitNeeded(f.html), f.needs, f.name);
  }
  // Every case from before kit 3 reads the same under either, and needs no newer one.
  for (const f of [...FIX.ok, ...FIX.bad, ...FIX.kit2, ...FIX.kit2_ok]) {
    const opts = f.declaredSlots ? { declaredSlots: f.declaredSlots } : {};
    const said = (kit) => lintPage(f.html, { ...opts, kit }).map((x) => [x.rule, x.line, x.excerpt]);
    assert.deepEqual(said(2), said(3), f.name);
    assert.equal(kitNeeded(f.html), 2, f.name);
  }
});

// A View's settings, the hub's linter's cases too (`sidebar_page_customize_fixtures_are_found_alike_under_either_kit`).
test("lint: customize finds every bad settings block at the hub's line in the hub's words, and passes every good one", () => {
  assert.ok(FIX.customize.length >= 30 && FIX.customize_ok.length >= 4);
  for (const f of FIX.customize) {
    for (const kit of [2, 3]) {
      const found = lintPage(f.html, { kit });
      assert.deepEqual(found.map((x) => [x.rule, x.line, x.excerpt]), f.found.map((why) => ["customize", f.line, why]), `${f.name} under kit ${kit}`);
      assert.ok(found.every((x) => x.message === RULES.customize), f.name);
    }
    assert.equal(kitNeeded(f.html), 2, f.name);
  }
  for (const f of FIX.customize_ok) {
    assert.equal(kitNeeded(f.html), f.needs, f.name);
    for (let kit = f.needs; kit <= 3; kit++) assert.deepEqual(lintPage(f.html, { kit }), [], `${f.name} under kit ${kit}`);
  }
});

// The hub's `a_bad_settings_block_is_told_however_much_else_is_wrong`.
test("lint: a bad settings block is told however much else is wrong before it", () => {
  const more = ["<h1>A</h1>", '<iframe></iframe>', '<p onclick="a()">x</p>', '<a href="https://a.example">x</a>', '<p style="box-shadow: 0 0 1px; border-radius: 3px; position: fixed">x</p>', "<button><svg></svg></button>"].map((x) => `${x}\n`.repeat(6)).join("");
  const found = lintPage(`${more}<script type="application/json" id="pill-customize">{}</script>\n<script>pill.ready();</script>`);
  assert.equal(found.length, 30);
  assert.deepEqual(found.filter((x) => x.rule === "customize").map((x) => x.excerpt), ["`v` is 1"]);
});

test("lint: a settings block is read as the hub's JSON reader reads it", () => {
  const nested = (n) => `{"v":1,"controls":[],"x":${"[".repeat(n - 1)}1${"]".repeat(n - 1)}}`;
  assert.deepEqual(blockProblems(nested(127)), ["no key `x` in a block"]);
  for (const none of [nested(128), nested(6000), '{"v":1e999,"controls":[]}', '{"v":1,"controls":["\\ud800"]}', '{"v":1,"\\udc00":1}', "", "\ufeff{}"]) assert.deepEqual(blockProblems(none), ["not JSON"], none.slice(0, 40));
  // What an object has by itself is nothing the block said.
  assert.deepEqual(blockProblems('{"v":1,"controls":[{"id":"constructor","at":"show","type":"toggle","label":"A"}]}'), ["constructor: no `default`"]);
});

test("lint: a Page's kit is what it uses, in the hub's own words", () => {
  for (const f of FIX.kits) {
    assert.equal(kitNeeded(f.html), f.kit, f.name);
    // Refused where kit 2 is offered only for what is surely kit 3's.
    assert.equal(typeof f.sure, f.kit === 3 ? "boolean" : "undefined", f.name);
    assert.equal(kitNeeded(f.html, 2), f.sure ? 3 : 2, `${f.name}, where kit 2 is offered`);
  }
  assert.deepEqual([kitNeeded(""), KIT_LEAST, KIT_VERSION], [2, 2, 3]);
  assert.deepEqual([KIT3_CLASSES.size, KIT3_HELPERS.length, KIT3_TOKENS.length], [51, 7, 13]);
  for (const c of KIT3_CLASSES) assert.equal(kitNeeded(`<p class="${c}"></p>`, 2), 3, c);
  for (const h of KIT3_HELPERS) assert.equal(kitNeeded(`<script>pill.ui.${h}(el, {})</script>`, 2), 3, h);
  for (const t of KIT3_TOKENS) assert.equal(kitNeeded(`<style>.a{color:var(${t})}</style>`, 2), 3, t);
});

test("lint: each rule's words name nothing the kit lacks", () => {
  for (const r of CANON) assert.ok(ruleSays(r, 2).length > 20 && ruleSays(r, 3) === RULES[r], r);
  for (const t of KIT3_TOKENS) {
    assert.ok(RULES["raw-color"].includes(`var(${t})`), t);
    assert.ok(!ruleSays("raw-color", 2).includes(`var(${t})`), t);
  }
  assert.ok(!ruleSays("icon", 2).includes("chevron-down") && RULES.icon.includes("chevron-down"));
  const [ground] = lintPage("<main><p style=\"background: var(--u-merged)\">x</p></main>");
  assert.ok(ground.message.endsWith("a ground takes its tint, var(--u-tint-merged)."), ground.message);
});

test("lint: every stock View needs the kit its manifest says and passes under it and each later one", () => {
  const root = resolve(HERE, "../../../crates/hub/stock_views");
  const views = readdirSync(root, { recursive: true }).filter((f) => f.endsWith("index.html"));
  assert.equal(views.length, 56);
  for (const f of views) {
    const html = readFileSync(resolve(root, f), "utf8");
    const { kit: said } = JSON.parse(readFileSync(resolve(root, f, "../manifest.json"), "utf8"));
    assert.ok(said >= KIT_LEAST && said <= KIT_VERSION, `${f}: kit ${said}`);
    assert.equal(kitNeeded(html), said, f);
    for (let kit = said; kit <= KIT_VERSION; kit++) assert.deepEqual(lintPage(html, { kit }), [], `${f} under kit ${kit}`);
  }
});

test("lint: the page the guide starts an agent from passes, and needs kit 3", () => {
  const hub = readFileSync(resolve(HERE, "../../../crates/hub/src/sidebar_pages.rs"), "utf8");
  const html = /pub const GUIDE_SKELETON: &str = r#"([^]*?)"#;/.exec(hub)[1];
  assert.deepEqual(lintPage(html), []);
  assert.equal(kitNeeded(html), 3);
});

test("lint: undeclared-port holds a literal slot to a slot's syntax, and to the declared slots when given", () => {
  const ports = (html, declaredSlots) => lintPage(html, declaredSlots ? { declaredSlots } : {}).filter((x) => x.rule === "undeclared-port").map((x) => x.excerpt);
  const page = (call) => `<main class="u-page"><h2>A</h2></main><script>pill.ready(); ${call}</script>`;
  assert.deepEqual(ports(page("pill.contract.call('', 'list');")), ['pill.contract.call("")']);
  assert.deepEqual(ports(page("pill.contract.call('a'.repeat(2), 'list'); pill.contract.call('" + "a".repeat(33) + "', 'list');")), [`pill.contract.call("${"a".repeat(33)}")`]);
  assert.deepEqual(ports(page("pill.contract.call('ledger', 'list');"), ["limits"]), ['pill.contract.call("ledger")']);
  assert.deepEqual(ports(page("pill.contract.call('ledger', 'list');"), ["ledger"]), []);
  assert.deepEqual(ports(page("pill.contract.call(`led${x}`, 'list');"), ["ledger"]), [], "a template with a hole is no literal");
});

// The hub's linter reads the same cases (`addresses_and_system_colors_are_refused_as_the_app_refuses_them`).
test("lint: an address is refused where a Page loads or calls it, and passed where it opens it through Pill", () => {
  const has = (html, rule) => lintPage(html).some((x) => x.rule === rule);
  const said = (name) => FIX.urls.find((f) => f.name === name).refused;
  assert.deepEqual(["a web page opened through Pill", "window.open", "a request opened"].map(said), [false, true, true]);
  for (const f of FIX.urls) assert.equal(has(f.html, "external-url"), f.refused, f.name);
  for (const f of FIX.system_colors) assert.equal(has(`<style>.a { color: ${f.value}; }</style>`, "raw-color"), f.refused, f.value);
});

// The hub's linter reads the same cases (`a_position_fixed_in_a_script_is_found_where_the_app_finds_it`).
test("lint: position: fixed is found where a script sets it, at its line, and never in a comment", () => {
  for (const f of FIX.position) assert.deepEqual(lintPage(f.html).filter((x) => x.rule === "position-fixed").map((x) => x.line), f.lines, f.name);
});

// The hub's linter reads the same cases (`fonts_and_emoji_are_refused_as_the_app_refuses_them`).
test("lint: a family beside or behind a var() is held to the kit's, and a symbol drawn as text is no emoji", () => {
  const has = (html, rule) => lintPage(html).some((x) => x.rule === rule);
  for (const f of FIX.fonts) assert.equal(has(`<style>.a { ${f.css}; }</style>`, "font"), f.refused, f.css);
  for (const f of FIX.emoji) {
    assert.equal(has(`<p>${f.text}</p>`, "emoji"), f.refused, `text: ${f.text}`);
    assert.equal(has(`<button title="${f.text}">x</button>`, "emoji"), f.refused, `title: ${f.text}`);
  }
  // Escaped, in a style or a script: drawn alike.
  for (const f of FIX.emoji_escapes) assert.equal(has(f.html, "emoji"), f.refused, f.html);
  // Each at its own line.
  for (const f of FIX.emoji_lines) assert.deepEqual(lintPage(f.html).filter((x) => x.rule === "emoji").map((x) => x.line), f.lines ?? [f.line], f.name);
  assert.deepEqual(lintPage("<main>x</main>\n<script>\nlet a = '\\u2705';\n\nlet b = '\\u{1F680}';</script>").map((x) => [x.rule, x.line]), [["emoji", 3], ["emoji", 5]]);
  assert.deepEqual(lintPage("<style>\n.a\u2705 {\n  --a: '/* \u2705 */'; /* \u2705 */\n}\n/* \u2705 */\n.b { --b: '\\2705'; }</style>").map((x) => [x.rule, x.line]), [["emoji", 2], ["emoji", 3], ["emoji", 6]]);
  assert.deepEqual(lintPage("<style>.a { /* x\n y */ --a: '\u2705'; }\n.b\u2705 { margin: 0; }</style>").map((x) => [x.rule, x.line]), [["emoji", 2], ["emoji", 3]], "past a comment over lines");
});

test("lint: the good fixtures pass clean; size is checked; lines are counted", () => {
  for (const f of FIX.ok) assert.deepEqual(lintPage(f.html), [], f.name);
  const big = `<main>${"x".repeat(2 * 1024 * 1024)}</main>`;
  assert.ok(lintPage(big).some((x) => x.rule === "size"));
  const two = lintPage('<main>\n\n<h1>A</h1>\n<div style="color: #fff"></div></main>');
  assert.deepEqual(two.map((x) => [x.rule, x.line]), [["h1", 3], ["raw-color", 4]]);
  const late = lintPage(`<main>${"\n".repeat(999)}<h1>A</h1></main>`);
  assert.deepEqual(late.map((x) => x.line), [1000]);
});

test("lint: the ways round it are closed", () => {
  const rules = (html) => new Set(lintPage(html).map((x) => x.rule));
  // A token with a token fallback, or none, is fine; a raw fallback is not.
  assert.ok(!rules("<style>.a { color: var(--u-text); background: var(--u-panel, var(--u-step)); }</style>").has("raw-color"));
  assert.ok(rules("<style>.a { color: var(--u-text, rgb(255 128 0)); }</style>").has("raw-color"));
  assert.ok(rules("<style>.a { --x: var(--y, var(--z, #f80)); }</style>").has("raw-color"));
  // A stray quote in an attribute name does not hide the rest of the bundle, as it does not hide it from the browser.
  assert.ok(rules("<p data-x'>hi</p><h1>A</h1>").has("h1"));
  // An unclosed quoted value is dropped with the rest by the browser: no false findings after it, and no hang.
  assert.ok(!rules('<p title="unclosed><h1>A</h1>').has("h1"));
  // A script or a style that closes itself is open, as the hub's lint and the stamp read it (the fixtures' `tags`): what
  // follows is its body, and is read as that.
  assert.ok(rules('<script/>eval("1");</script>').has("eval"));
  // `location` that is not the page's is left alone.
  assert.ok(!rules("<script>const location = 1; obj.location = 2; if (location == 3) {}</script>").has("external-url"));
  assert.ok(rules("<script>self.location.href='/x'</script>").has("external-url"));
  // Emoji in CSS content are drawn too.
  assert.ok(rules('<style>.a::before { content: "\\2705 ✅"; }</style>').has("emoji"));
  // A keycap is an emoji, as the hub's lint (`is_emoji`) reads it: with its selector, or its enclosing mark bare.
  for (const k of ["1\uFE0F\u20E3", "#\uFE0F\u20E3", "1\u20E3"]) {
    assert.ok(rules(`<p>Step ${k}</p>`).has("emoji"), `text: ${k}`);
    assert.ok(rules(`<button title="Step ${k}">x</button>`).has("emoji"), `title: ${k}`);
  }
  assert.ok(!rules("<p>Step 1 #1</p>").has("emoji"), "digits and # alone are no emoji");
  // A vbscript: URL is a handler like javascript:.
  assert.ok(rules('<a href="vbscript:x">x</a>').has("inline-handler"));
});

test("lint: clipboard-api refuses navigator.clipboard in a script and names pill.clipboard.write", () => {
  const rules = (html) => lintPage(html).map((x) => x.rule);
  // The same cases as the hub's own linter (sidebar_page_lint.rs).
  for (const html of [
    "<script>navigator.clipboard.writeText(url);</script>",
    "<script>await window.navigator.clipboard.readText();</script>",
    "<script>navigator.clipboard?.writeText(url).catch(() => {});</script>",
    "<script>navigator . clipboard\n  .write([item]);</script>",
  ]) {
    const found = lintPage(html).find((x) => x.rule === "clipboard-api");
    assert.ok(found, html);
    assert.ok(found.message.includes("pill.clipboard.write(text)"), found.message);
    assert.ok(found.excerpt.startsWith("navigator"), found.excerpt);
  }
  assert.deepEqual(
    rules("<script>pill.clipboard.write(url); myNavigator.clipboard.writeText(1); navigator.clipboardy.writeText(2); navigator.clipboard.writeTextual(3);</script><p>navigator.clipboard.writeText is refused</p>"),
    [],
    "the SDK's own copy, another object's clipboard, and the words in text pass",
  );
});

test("lint: at most a few findings per rule, and a few in all", () => {
  const h1s = lintPage("<main>" + "<h1>a</h1>\n".repeat(50) + "</main>");
  assert.equal(h1s.length, MOST_PER_RULE);
  assert.ok(h1s.every((x) => x.rule === "h1"));
  const row = '<h1>a</h1><div style="color:#fff; box-shadow: 0 0 1px; border-radius: 3px; position: fixed; height: 100vh"></div><button onclick="x()">🚀</button><img src="https://example.com/a.png"><link><iframe></iframe><pill-icon name="rocket"></pill-icon>\n';
  const all = lintPage("<main>" + row.repeat(40) + "</main>");
  assert.equal(all.length, MOST_FINDINGS);
  const per = new Map();
  for (const f of all) per.set(f.rule, (per.get(f.rule) ?? 0) + 1);
  for (const [r, n] of per) assert.ok(n <= MOST_PER_RULE, `${r}: ${n}`);
  assert.ok(MOST_PER_RULE === 5 && MOST_FINDINGS === 30);
});

test("lint: a 2 MiB adversarial bundle is linted in well under a second", () => {
  const near = 1.9 * 1024 * 1024;
  const fill = (unit) => unit.repeat(Math.floor(near / unit.length));
  const cases = {
    "style attributes": fill('<div style="color:#fff; border-radius: 3px">x</div>\n'),
    "unclosed styles": fill("<style>a{color:#fff;}/*"),
    "unclosed scripts": fill("<script>'100vh\"location=1 "),
    "unclosed comments": fill("<!--<h1>"),
    "unclosed tags and values": fill("<a b='<p x=\"<q "),
    "stray angles and references": fill("a < b &#x1F680 &colon; < "),
    "declarations without ends": "<style>" + fill("a:b c:d url(//x var(--x, "),
    "whitespace in scripts": "<script>" + fill("          \n") + "location",
    "long names": "<" + fill("a") + " x>",
    // `position` set to nothing, to a choice that goes on, and before spaces, `=`s and comments that do.
    "positions": "<script>" + fill("position=") + "</script>",
    "positions of choices": "<script>" + fill("position:a?b:") + "</script>",
    "positions before spaces": "<script>" + fill("position:a" + " ".repeat(1000)) + "</script>",
    "a position before spaces": "<script>position:" + fill(" ") + "</script>",
    "a position before equals signs": "<script>position=a" + fill("=") + "</script>",
    "positions before comments": "<script>" + fill("position=//\n") + "</script>",
    "positions by name": "<script>" + fill("'position', ") + "</script>",
    "positions by name, of choices": "<script>" + fill("'position',a?b:") + "</script>",
    "positions by name before spaces": "<script>" + fill("'position',a" + " ".repeat(1000)) + "</script>",
    "positions by name, of choices in choices": "<script>" + fill("'position'," + "a ".repeat(40) + "?" + "b ?".repeat(39)) + "</script>",
    "positions set when nothing else is": "<script>" + fill("position||=a||") + "</script>",
    // Elements whose body is words: many, and one that holds the rest of the page.
    "words in elements": fill("<xmp><script></xmp><noscript><style></noscript>"),
    "words with no end": fill("<xmp><script></xmpx>"),
    "mixed rows": fill('<h1>a</h1><svg><rect fill=#fff/><linearGradient></linearGradient></svg><a href="javascript:x">y</a><script>location.reload()</script>\n'),
    // Kit 2's (Review 1 m4): controls left open, icon buttons, the SDK reached through itself, drags and dots.
    "unclosed icon buttons": fill("<button><svg>"),
    "icon buttons": fill("<button><svg></svg></button>\n"),
    "pill.pill.pill": "<script>" + fill("pill."),
    "drags and dots": fill('<div draggable="true" class="d"></div><span data-dot></span>\n'),
    // Kit 3's: tokens with no end, grounds with no start, icons with no name, SDKs taken apart.
    "tokens": "<style>.a{b:" + fill("var(--u-merged"),
    "grounds": "<style>.a{background:" + fill("var(--u-merged) "),
    "nameless icons": "<script>'" + fill("<pill-icon name "),
    "classes": '<p class="' + fill("u-bar-x u- "),
    "taken apart": "<script>pill.ui;" + fill("{{}={ui}=pill ") + "</script>",
    "helpers called on nothing": "<script>pill.ui;" + fill(". \n tabs ?. ") + "</script>",
    "icons called for ever": "<script>" + fill("icon(") + "</script>",
    "icons in values with no end": "<script>" + fill('icon="${') + "</script>",
    "icons joined for ever": "<script>'" + fill("<pill-icon name=\"' + ") + "</script>",
    "tones of tones": "<script>" + fill("data-tone=") + "</script>",
    "icons made and toned": "<script>" + fill('i="pill-icon";i.setAttribute("data-tone",') + "</script>",
    "braces with no end": "<script>" + fill("{ui") + "</script>",
    // `ui` for ever, each a link of the one before; and as many names for it, each new.
    "ui.1.ui.1": "<script>" + fill("ui.1.") + "</script>",
    "ui aliases": "<script>" + Array.from({ length: Math.floor(near / 14) }, (_, n) => `a${n}=b.ui;`).join("") + "</script>",
    "ui aliases and helpers": "<script>" + Array.from({ length: Math.floor(near / 22) }, (_, n) => `a${n}=b.ui;z.tabs;`).join("") + "</script>",
    // Menus of anything, anchors and rules that are none, and one that is with no menu ever taken out.
    "menus and anchors": "<script>" + fill('a.menu ;, anchor ; ( "-" ;') + "</script>",
    "menus never closed": '<script>["-", 1];' + fill("{ menu ") + "</script>",
    // A scheme, and an `open`, each before a comment with no end, and an address on the line after each `open(`.
    "schemes before comments": "<script>" + fill('src"https:"/*') + "</script>",
    "schemes before HTML-like comments": "<script>" + fill('src"https:"<!--\n') + "</script>",
    "schemes in calls of concat": "<script>" + fill('src"https:"./*') + "</script>",
    "opens before comments": "<script>pill;" + fill('open/*"https:"') + "</script>",
    "opens over lines": "<script>pill;" + fill('with open/**/(\n"//"') + "</script>",
    // Comments before nothing, with no end, and one after another.
    "comments and rules": "<script>" + fill('*/{ // {\n"-" /*') + "</script>",
    "comments with no end": "<script>" + fill('/* {"-"') + "</script>",
    // Addresses: many called, many only said, and calls with no end.
    "addresses said": "<script>" + fill('"https://a.b" ') + "</script>",
    "addresses opened": "<script>" + fill('pill.open("https://a.b") ') + "</script>",
    "opens and no address": "<script>" + fill('pill.open(".open(') + "</script>",
    "pictures with no end": "<style>.a{b:" + fill("image-set('") + "</style>",
    "comments ended by carriage returns": "<script>" + fill("//\r") + "</script>",
    "comments ended by U+2028": "<script>" + fill("//\u2028") + "</script>",
    "HTML-like comments": "<script>" + fill("<!--'\n-->/*\r") + "</script>",
    "counts down": "<script>" + fill("a-->") + "</script>",
    // Comments with no end between scripts, each read on its own.
    "comments with no end between scripts": fill("/*<script>a</script>"),
    "modules that compare": fill("<script type=module>a<!--b</script>"),
    "spaces past ASCII": "<script>{" + fill("\u2028\u00a0") + "anchor</script>",
    "strings over lines": "<script>" + fill("'\\\r\n") + "</script>",
    "comments in a row": "<script>" + fill("/**/ //\n") + "{ anchor</script>",
    // Emoji, and text past ASCII that is none: as themselves, and with each kind of escape, whole and with no end.
    "emoji": "<p>" + fill("\u2705") + "</p>",
    "text past ASCII": "<p>" + fill("\u00e9\u2713 ") + "</p>",
    "emoji references": "<p>" + fill("&#x2705;") + "</p>",
    "emoji in a style": "<style>.a{--b:'" + fill("\\2705 ") + "'}</style>",
    "escapes in a style": "<style>.a{--b:'" + fill("\\2713 \u00e9") + "'}</style>",
    "emoji in a script": "<script>'" + fill("\\u2705\\u{1F680}\\uD83D\\uDE80") + "'</script>",
    "escapes in a script": "<script>'" + fill("\\u2713\n") + "'</script>",
    "ranges in a script": "<script>'" + fill("\\u2705-") + "'</script>",
    "script escapes with no end": "<script>'" + fill("\\u{0") + "'</script>",
    "a script escape of zeros": "<script>'\\u{" + fill("0") + "'</script>",
    // Strings, escapes and comments in a style, whole and with no end; regexes, divisions and templates likewise.
    "strings in a style": "<style>/**/" + fill("'/*'\"\\\"*/\" ") + "</style>",
    "strings with no end in a style": "<style>/**/" + fill("'/*\n") + "</style>",
    "escapes and comments in a style": "<style>" + fill("\\'/**/") + "</style>",
    "selectors past ASCII": "<style>" + fill(".\u00e9\\e9 \n") + "</style>",
    "style attributes with comments": fill('<p style="/*\u2705*/--a:\'\u2705\'">'),
    "regexes": "<script>" + fill("=/[/*]/g;") + "</script>",
    "regexes with no end": "<script>" + fill("(/[") + "</script>",
    "regexes with no end on many lines": "<script>" + fill("=/[/*\n") + "</script>",
    "divisions": "<script>" + fill("a/") + "</script>",
    "templates in templates": "<script>" + fill("`${") + "</script>",
    "braces in templates": "<script>`${" + fill("{`}`}") + "</script>",
    // Addresses on other lines than what calls them: many in one call, in one object and in one chain, each in a call of
    // its own, and each after spaces that go on.
    "addresses in one call": "<script>a(" + fill('\n"//a",') + "</script>",
    "addresses in one object": "<script>a(" + " ".repeat(near / 2) + "{" + 'b:\n"//a",'.repeat(near / 18) + "</script>",
    "addresses that go on": "<script>" + fill('?\n"//a"') + "</script>",
    "addresses over lines": "<script>" + fill('a(\n"//a")\n') + "</script>",
    "addresses after gaps": "<script>" + fill("a(" + "\n".repeat(1000) + '"//a")') + "</script>",
    "a long name that calls": "<script>" + "a.".repeat(near / 4) + "(\n" + '"//a",\n'.repeat(near / 18) + "</script>",
    "names that call in calls": "<script>" + fill('a.b?.(\n"//a",') + "</script>",
    // Strings in what templates put in, those written over lines, and those that a U+2028 or a carriage return is in.
    "addresses in templates": "<script>" + fill('`${\n"//a"}`') + "</script>",
    "addresses in templates in templates": "<script>" + fill('`${"//a"+') + "</script>",
    "an address over lines": '<script>fetch("' + fill("\\\n") + '//a")</script>',
    "addresses over lines of their own": "<script>" + fill('fetch("ht\\\ntps://a")\n') + "</script>",
    "strings ended by carriage returns": "<script>" + fill("'\r") + "</script>",
    "strings ended by U+2028": "<script>" + fill("'\u2028") + "</script>",
    "strings with no end past U+2028": "<script>" + fill("'\u2028\\") + "</script>",
    "both quotes with no end past U+2028": "<script>" + fill("'\u2028\"\u2029a=") + "</script>",
    "regexes that hold quotes": "<script>" + fill('a(/"/g,\n"//a")') + "</script>",
    // Sizes, each inside the one before, one after another, and a name that is none.
    "sizes with no end": "<style>.a{font:" + fill("calc(") + "}</style>",
    "sizes": "<style>.a{font:" + fill("max(1px,min(2px,3px))/") + " var(--u-sans)}</style>",
    "a size's name for ever": "<style>.a{font:" + fill("c") + "}</style>",
    "pictures and far addresses": "<style>.a{b:" + fill("image-set(\n'//a' ") + "</style>",
    // Names that end as one that loads does, and callbacks handed to Pill.
    "names that end in action": "<script>" + fill("action") + "</script>",
    "actions of actions": "<script>" + fill("action.") + "</script>",
    "callbacks handed to Pill": "<script>" + fill('pill.x(()=>a=\n"//a",') + "</script>",
    "callbacks in one call": "<script>pill.x(" + fill('()=>a=\n"//a",') + "</script>",
    // Functions, classes and arrows, each inside the one before.
    "functions in functions": "<script>" + fill("async function*a(b=") + "</script>",
    "bodies in bodies": "<script>" + fill("x=function(){") + "</script>",
    "classes with no body": "<script>" + fill("class a extends ") + "</script>",
    "generators after fields": "<script>class a{" + fill("x=async in b\ny\n*g(){}") + "</script>",
    "classes in fields": "<script>" + fill("class a{x\n*g(){}y=") + "</script>",
    "arrows that give arrows": "<script>" + fill("async a=>") + "</script>",
  };
  for (const [name, html] of Object.entries(cases)) {
    let found;
    let ms;
    const lint = () => {
      const t0 = performance.now();
      found = lintPage(html);
      kitNeeded(html);
      ms = performance.now() - t0;
    };
    inTime(1500, lint, name);
    console.log(`lint ${name}: ${(html.length / 1024 / 1024).toFixed(2)} MiB in ${ms.toFixed(0)} ms, ${found.length} findings`);
    assert.ok(found.length <= MOST_FINDINGS);
  }
});
