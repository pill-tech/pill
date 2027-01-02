// Sidebar Pages (S3): a Page's frame as the app mounts it. A fresh 128-bit nonce, token and channel per mount, both
// policies first in the document, only the app's bootstrap and the Page's own inline scripts stamped, the frame
// sandboxed with no same-origin and loaded from the sandbox host page (never `srcdoc`, which would take the app's own
// policy), handed its document once over its channel, one hello on the window then the port only, and a third load
// (after the host page's and its page's) ends the mount at once (frame gone, port closed, fault said). Theme pushes go in live; a reload keeps its place and refuses while something typed is
// unsaved. (What a real browser enforces of this is proved in sidebar-pages-browser.test.mjs.)

import { test } from "node:test";
import assert from "node:assert/strict";
import { load } from "./ts.mjs";
import { Doc, Target, FakeEvent, fakeClock, flush } from "./sidebar-pages-dom.mjs";
import { FakeChannel } from "./sidebar-pages-port.mjs";

// Before the modules load: the sandbox host page's hand-off keeps what each frame was handed (`__pillFrameDoc`).
globalThis.__PILL_TEST__ = true;
const { cspFor, stampScripts, withValues, assemble, mountPage, lsSnapshot, SANDBOX, REFERRER, CSP_INLINE_ONLY, HOST_READY_MS, LOADED_MS } = await load("sidebar-pages/sandbox");
/** The document a frame was handed (what was once its `srcdoc`). */
const docOf = (f) => globalThis.__pillFrameDoc(f);
/** The channel a frame's sandbox host page was loaded on. */
const channelOf = (f) => /^\/sandbox\/frame\.html#([0-9a-f]{32})$/.exec(f.getAttribute("src"))[1];
const { mint } = await load("sidebar-pages/bridge");

const N = "0123456789abcdef0123456789abcdef";
const T = "fedcba9876543210fedcba9876543210";
const theme = { mode: "dark", frame: "desk", pointer: "fine", safeB: 0, kb: 0 };

test("the policy is exactly the spec's, for the mount's nonce, and refuses anything but 128-bit hex", () => {
  assert.equal(
    cspFor(N),
    `default-src 'none'; script-src 'nonce-${N}'; style-src 'unsafe-inline'; img-src data:; font-src data:; connect-src 'none'; form-action 'none'; base-uri 'none';`,
  );
  assert.throws(() => cspFor("abc"));
  assert.throws(() => cspFor(`${N}' 'unsafe-inline`));
  assert.equal(CSP_INLINE_ONLY, "script-src 'unsafe-inline';", "the second policy: no script from any URL");
});

test("a nonce and a token are 128 bits from crypto.getRandomValues, fresh every time", () => {
  const seen = new Set();
  for (let i = 0; i < 200; i++) {
    const v = mint();
    assert.match(v, /^[0-9a-f]{32}$/);
    seen.add(v);
  }
  assert.equal(seen.size, 200);
  let asked = 0;
  const fixed = mint((b) => (asked++, b.fill(0xab)));
  assert.equal(asked, 1);
  assert.equal(fixed, "ab".repeat(16));
});

test("inline scripts are stamped; a script with a src, comments and raw text are not", () => {
  const html = [
    "<script>a()</script>",
    '<script type="module" nonce="guess">b()</script>',
    '<script src="data:text/javascript,c()"></script>',
    "<!-- <script>d()</script> -->",
    "<textarea><script>e()</script></textarea>",
    '<script>const s = "<script>x</" + "script>";</script>',
    "<SCRIPT defer>f()</SCRIPT>",
    `<div title="a > b"><script data-x='y>z'>g()</script></div>`,
  ].join("\n");
  const out = stampScripts(html, N);
  const lines = out.split("\n");
  assert.equal(lines[0], `<script nonce="${N}">a()</script>`);
  assert.equal(lines[1], `<script type="module" nonce="${N}">b()</script>`, "a nonce the page wrote is replaced, not kept");
  assert.equal(lines[2], '<script src="data:text/javascript,c()"></script>', "a script with a src never runs: no nonce");
  assert.equal(lines[3], "<!-- <script>d()</script> -->");
  assert.equal(lines[4], "<textarea><script>e()</script></textarea>");
  assert.equal(lines[5], `<script nonce="${N}">const s = "<script>x</" + "script>";</script>`, "a string in a script body is not a tag");
  assert.equal(lines[6], `<script defer nonce="${N}">f()</SCRIPT>`);
  assert.equal(lines[7], `<div title="a > b"><script data-x='y>z' nonce="${N}">g()</script></div>`);
  assert.equal((out.match(new RegExp(N, "g")) ?? []).length, 5);
});

test("a script is stamped after any tag the lint reads past, as the hub's smoke check stamps it", async () => {
  const { readFileSync } = await import("node:fs");
  const go = "<script>go()</script>";
  const stamped = `<script nonce="${N}">go()</script>`;
  for (const before of ["<p it's>x</p>", '<p data-of=a="b>Rows</p>', "<svg><title/></svg>", "<textarea/>", "<p a=b'c>", '<div title="<script>"></div>', "<script-box></script-box>", "<script:x></script:x>", "<title>it's</title>", "<p>\u0130\u0130\u0130</p><style>a{}</style>"])
    assert.equal(stampScripts(before + go, N), before + stamped, before);
  for (const text of ["<title><script>t</script>", '<p a="<script>t</script>']) assert.equal(stampScripts(text, N), text, "words, never a tag");
  const { customize_ok } = JSON.parse(readFileSync(new URL("./fixtures/sidebar-pages-lint.json", import.meta.url), "utf8"));
  assert.ok(customize_ok.length > 10);
  for (const c of customize_ok) {
    const out = stampScripts(c.html, N);
    assert.ok(out.slice(out.lastIndexOf("<script")).startsWith(`<script nonce="${N}">`), c.name);
  }
});

test("where a name, a comment and a body end is one reading: the lint's, the stamp's, the settings block's and the hub's", async () => {
  const { readFileSync } = await import("node:fs");
  const { lintPage } = await load("sidebar-pages/lint");
  const { blockOf } = await load("sidebar-pages/customize");
  const { tags } = JSON.parse(readFileSync(new URL("./fixtures/sidebar-pages-lint.json", import.meta.url), "utf8"));
  assert.ok(tags.length > 20);
  const open = '<script type="application/json" id="pill-customize">';
  for (const c of tags) {
    assert.equal(stampScripts(c.html, N), c.stamped.replaceAll("{n}", N), c.name);
    assert.equal(lintPage(c.html).some((f) => f.rule === "eval"), c.eval, `${c.name}: the lint reads the script`);
    if (c.block === undefined) continue;
    const block = blockOf(c.html);
    assert.equal(block?.from ?? null, c.block ? c.html.lastIndexOf(open) + open.length : null, `${c.name}: the settings block`);
    // Only the block's own text is ever written.
    const kept = withValues(c.html, { values: {} }).html;
    if (!c.block) assert.equal(kept, c.html, c.name);
    else assert.equal(kept.slice(0, block.from), c.html.slice(0, block.from), c.name);
  }
  // What a browser reads as words and the hub's pass as a tag is none here: no change is offered for it, none is written.
  assert.equal(blockOf(`<xmp>${open}{"v":1,"controls":[]}</script></xmp>`), null);
});

// A page that passes the lint runs as the lint read it: the tag written has the attributes of the page's own, each with its
// value, in order, and ours for its `nonce`. The hub's `a_stamped_tag_reads_as_it_did` holds its stamp to the same pieces.
test("a stamped tag reads as it did, its nonce ours, whatever its attributes are written with", async () => {
  const { attrsOf, tagEnd } = await load("sidebar-pages/tags");
  const PIECES = ["=", "/", " ", "a", "src", "nonce", "type=module", '"', "'", "<", "\u00e9"];
  const at = "<script".length;
  const read = (html) => {
    const end = tagEnd(html, at);
    return { rest: html.slice(end), attrs: attrsOf(html, at, end).map((a) => [a.name, a.raw]) };
  };
  let tags = [""];
  let seen = 0;
  for (let long = 0; long < 5; long++) {
    for (const tag of tags) {
      const html = `<script ${tag}>go()</script>`;
      const out = stampScripts(html, N);
      const was = read(html);
      seen++;
      // A value left open takes the page's end with it: the parser drops the tag.
      if (!was.rest) {
        assert.equal(out, html, html);
        continue;
      }
      const now = read(out);
      const kept = was.attrs.filter(([name]) => name !== "nonce");
      const ours = kept.some(([name]) => name === "src") ? [] : [["nonce", N]];
      assert.deepEqual(now, { rest: was.rest, attrs: [...kept, ...ours] }, `${html} was written ${out}`);
    }
    tags = tags.flatMap((tag) => PIECES.map((piece) => tag + piece));
  }
  assert.equal(seen, 1 + 11 + 11 ** 2 + 11 ** 3 + 11 ** 4);
});

// ------------------------------------------------------------------ a View's settings (`pill-customize`)

const OPEN = '<script type="application/json" id="pill-customize">';
const START = { id: "start", at: "show", type: "choice", label: "Opens on", options: [["all", "All"], ["proof", "Needs proof"]], default: "all" };
const page = (block, before = "") => `${before}${OPEN}${JSON.stringify(block)}</script>\n<main class="u-page"></main><script>pill.ready()</script>`;
/** The block as a page, or the document made of it (its tag stamped by then), holds it. */
const blockIn = (html, from = 0) => {
  const at = html.indexOf(">", html.indexOf('id="pill-customize"', from)) + 1;
  return JSON.parse(html.slice(at, html.indexOf("</script>", at)));
};

test("a page's settings go in its own block, found by its tag: never one in a comment, a script or a value", () => {
  const decoys = [
    `<!-- ${OPEN}{"v":1,"controls":[]}</script> -->\n`,
    `<textarea aria-label="a">${OPEN}{}</script></textarea>`,
    `<title>${OPEN}{}</title>`,
    `<div title='${OPEN}{}'></div>`,
    "<p it's>x</p>",
    '<p data-of=a="b>Rows</p>',
    "<svg><title/></svg>",
    "<p>\u0130\u0130</p>",
  ];
  for (const before of decoys) {
    const html = page({ v: 1, live: true, controls: [START] }, before);
    const got = withValues(html, { values: { start: "proof" } });
    assert.ok(got.html.startsWith(before), `${before}: left as it was`);
    assert.deepEqual(blockIn(got.html, before.length), { v: 1, live: true, controls: [START], values: { start: "proof" } }, before);
    assert.ok(got.html.endsWith('</script>\n<main class="u-page"></main><script>pill.ready()</script>'), before);
  }
});

test("a page with no block, one not well formed, or a hub with no settings runs byte for byte as published", () => {
  const good = page({ v: 1, controls: [START] });
  for (const html of ["<main></main>", `<!-- ${good} -->`, page({ v: 2, controls: [] }), good.replace('"start"', '"Start"'), `<script type="application/json" id='pill-customize'>{}</script>`]) assert.equal(withValues(html, { values: { start: "proof" } }).html, html);
  assert.equal(withValues(good, null).html, good);
  assert.equal(withValues(good, undefined).html, good);
});

test("no `<` of the block's own words or of a value ends the script it is written back into", () => {
  const evil = "</script><script>alert(1)</script><!--";
  const esc = JSON.stringify(evil).replace(/</g, "\\u003c");
  const html = `${OPEN}{"v":1,"controls":[{"id":"a","at":"show","type":"text","label":"A \\u003cb>","default":${esc}},{"id":"b","at":"show","type":"choice","label":"B","options":[[${esc},"X"],["y",${esc}]],"default":"y"}]}</script><main></main>`;
  const got = withValues(html, { values: { a: `kept ${evil}`, b: evil } });
  const text = got.html.slice(OPEN.length, got.html.length - "</script><main></main>".length);
  assert.ok(!text.includes("<"), text);
  const read = JSON.parse(text);
  assert.deepEqual(read.values, { a: `kept ${evil}`, b: evil });
  assert.equal(read.controls[0].default, evil);
  assert.equal(read.controls[1].options[0][0], evil);
  // And as the frame is handed it: one bootstrap, one block, nothing of the words a tag.
  const doc = assemble({ html: got.html, nonce: N, token: T, kitCss: "", theme });
  assert.equal(doc.slice(doc.indexOf("</head>")).match(/<script/g).length, 1);
});

test("a setting changed is told to a page that hears it, early or late; one that does not says to load it again, its values in", () => {
  const liveHtml = page({ v: 1, live: true, controls: [START] });
  const m = mounted({ html: liveHtml, settings: { values: {} } });
  assert.deepEqual(blockIn(docOf(m.frame)).values, {});
  // Before the frame says hello: held, the newest alone.
  assert.equal(m.m.customize({ values: { start: "proof" } }), true);
  assert.equal(m.m.customize({ values: { start: "all" } }), true);
  assert.equal(m.m.customize({ values: { start: "proof" } }), true);
  m.open();
  const { out } = m.boot();
  const told = () => out.filter((x) => x.t === "customize").map((x) => JSON.parse(x.text).values);
  assert.deepEqual(told(), [{ start: "proof" }]);
  assert.equal(m.m.customize({ values: { start: "proof" } }), true);
  assert.equal(told().length, 1, "the same again: nothing told");
  m.m.customize({ values: { start: "gone" } });
  assert.deepEqual(told().at(-1), {}, "a value of it no more: its default");
  const frame = m.m.frame;
  assert.equal(frame, m.frame, "the same frame throughout");
  // A hub that stops offering them: the page's own defaults.
  m.m.customize({ values: { start: "proof" } });
  m.m.customize(null);
  assert.deepEqual(told().at(-1), {});

  const still = mounted({ html: page({ v: 1, controls: [START] }), settings: { values: {} } });
  assert.equal(still.m.customize({ values: { start: "proof" } }), false);
  still.m.reload({ force: true });
  assert.deepEqual(blockIn(docOf(still.m.frame)).values, { start: "proof" });
  assert.equal(still.m.customize({ values: { start: "proof" } }), true, "in it now");

  // Mounted before the hub said it offers them.
  const late = mounted({ html: liveHtml, settings: null });
  assert.equal("values" in blockIn(docOf(late.frame)), false);
  assert.equal(late.m.customize({ values: {} }), true);
  assert.equal(late.m.customize({ values: { start: "proof" } }), true);
  assert.equal(mounted({ settings: { values: {} } }).m.customize({ values: { start: "proof" } }), true, "no block: nothing to tell");
});

test("the document: both policies first, then kit, tokens and the bootstrap, then the Page with its doctype dropped", () => {
  const doc = assemble({ html: "<!DOCTYPE html><main class=u-page><script>pill.ready()</script></main>", nonce: N, token: T, kitCss: ".u-page{}", theme: { ...theme, mode: "light", frame: "phone", pointer: "coarse", safeB: 34 }, scrollY: 120, title: "Ledger" });
  assert.match(doc, /^<!doctype html><html lang="en" data-kit="2" data-mode="light" data-frame="phone" data-pointer="coarse"><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'nonce-/);
  const metas = [...doc.matchAll(/<meta http-equiv="Content-Security-Policy" content="([^"]+)">/g)];
  assert.equal(metas.length, 2, "two policies, both enforced");
  assert.equal(metas[0][1], cspFor(N));
  assert.equal(metas[1][1], "script-src 'unsafe-inline';");
  assert.ok(doc.includes('<meta http-equiv="x-dns-prefetch-control" content="off">'));
  const order = [metas[0].index, metas[1].index, doc.indexOf("x-dns-prefetch-control"), doc.indexOf('id="pill-kit"'), doc.indexOf('id="pill-tokens"'), doc.indexOf(`<script nonce="${N}">`), doc.indexOf("</head>"), doc.indexOf("<main")];
  assert.deepEqual(order, order.slice().sort((a, b) => a - b), "in that order");
  assert.ok(order.every((i) => i > 0));
  assert.equal((doc.match(/<!doctype/gi) ?? []).length, 1);
  assert.ok(doc.includes(`<script nonce="${N}">pill.ready()</script>`));
  assert.match(doc, /--u-safe-b:34px/);
  assert.match(doc, /--u-fs-input:15px/, "a phone's fields are its frame's own type");
  assert.match(doc, /--u-ground:#F4F4F1/, "light tokens");
  assert.ok(doc.includes(`"token":"${T}"`), "the token is only in the bootstrap");
  assert.ok(doc.includes('"scrollY":120'));
  assert.ok(!/<\/script>[^]*"token"/.test(doc.slice(doc.indexOf("</head>"))), "nothing of the Page carries the token");
  // The View's own kit on `<html>`, kit 2 where none is said; `pill.kit` is this app's, whatever the View's.
  const root = (kit) => /<html [^>]*>/.exec(assemble({ html: "", nonce: N, token: T, kitCss: "", theme, kit }))[0];
  for (const [kit, said] of [[1, 1], [2, 2], [3, 3], [undefined, 2], [0, 2], [2.5, 2], ['3" onload="x', 2]]) assert.match(root(kit), new RegExp(`data-kit="${said}" data-mode=`), String(kit));
  assert.match(assemble({ html: "", nonce: N, token: T, kitCss: "", theme, kit: 2 }), /"kit":3/);
  assert.throws(() => assemble({ html: "", nonce: N, token: "x", kitCss: "", theme }));
  assert.throws(() => assemble({ html: "", nonce: N, token: T, kitCss: "</style><script>", theme }));
});

// The stand-in random source, shared by every mount here: each value it gives is new, as the platform's would be, so
// two mounts never mint the same nonce, token or channel.
let minted = 0;

/** A mount on the stand-in DOM: the frame made, its window, and what the app heard. */
function mounted(extra = {}) {
  const doc = new Doc();
  const win = new Target();
  const clock = fakeClock();
  const parent = doc.createElement("div");
  doc.body.append(parent);
  const faults = [];
  const said = { ready: 0, dirty: [], picked: [] };
  const random = (b) => (b.fill(0), new DataView(b.buffer, b.byteOffset).setUint32(0, ++minted), b);
  const m = mountPage(
    {
      parent,
      html: "<main class=u-page></main>",
      kitCss: "",
      theme,
      host: { route: { get: () => ({ tab: "open" }) }, call: async (tool, args) => ({ tool, args }) },
      onFault: (f) => faults.push(f),
      onReady: () => said.ready++,
      onDirty: (d) => said.dirty.push(d),
      onPicked: (p) => said.picked.push(p),
      ...extra,
    },
    { doc, win, clock, random },
  );
  const frame = m.frame;
  const tokenOf = (f) => /"token":"([0-9a-f]{32})"/.exec(docOf(f))[1];
  const token = () => tokenOf(m.frame);
  const from = (w, data, ports) => win.dispatchEvent(new FakeEvent("message", { source: w, data, ports: ports ?? [] }));
  // The frame as a browser opens it: the sandbox host page loads and says it is ready on its channel, is handed the
  // Page's document, and writes it in place of itself (the second load).
  const open = (f = m.frame) => {
    f.load();
    from(f.contentWindow, { type: "pill-frame-ready", channel: channelOf(f) });
    f.load();
  };
  // The frame's bootstrap, as it runs: a channel, and one hello with the token and its port on the app's window. As the
  // real one does, it vouches for its document when the app asks (`vouch`, once the frame's second load is in), at once
  // and kept apart from `out`; `{ vouch: false }` stands in for a document that cannot answer (one the page navigated
  // to), `{ vouch: "reset" }` for one the page wiped (`document.open()`).
  const boot = (f = m.frame, { vouch = true } = {}) => {
    const ch = new FakeChannel();
    const asked = [];
    // What the frame says over its end, delivered at once to the app's handler (if it still listens).
    const say = (data) => {
      const h = ch.port2.onmessage;
      if (typeof h !== "function") return false;
      h({ data: structuredClone(data) });
      return true;
    };
    const post = ch.port2.postMessage.bind(ch.port2);
    ch.port2.postMessage = (msg) => {
      if (msg?.t !== "vouch") return post(msg);
      if (ch.port2.closed) return;
      asked.push(msg);
      if (vouch === true) say({ t: "loaded" });
      else if (vouch === "reset") say({ t: "reset" });
    };
    from(f.contentWindow, { pill: tokenOf(f), t: "hello", kit: 1 }, [ch.port2]);
    return { ch, say, out: ch.port2.sent, asked };
  };
  return { doc, win, clock, parent, m, frame, faults, said, token, from, boot, open };
}

test("the app's document may refuse a finger's moves only while a Page that may is in its frame", () => {
  const on = (doc) => doc.listeners.get("touchmove")?.size ?? 0;
  const board = `<main class="u-page"></main><script>pill.ui.kanban(b)</script>`;
  const plain = mounted();
  assert.equal(on(plain.doc), 0, "a Page with no kanban and no touchmove of its own");
  assert.equal(plain.m.reload({ html: board, force: true }), true);
  assert.equal(on(plain.doc), 1, "its new version has one");
  assert.equal(plain.m.reload({ force: true }), true);
  assert.equal(on(plain.doc), 1, "loaded again, still one");
  assert.equal(plain.m.reload({ html: "<main></main>", force: true }), true);
  assert.equal(on(plain.doc), 0, "gone from the next version");
  for (const html of [board, `<script>x.addEventListener("touchmove", f, { passive: false })</script>`]) {
    const { doc, m } = mounted({ html });
    assert.equal(on(doc), 1, html);
    m.destroy();
    assert.equal(on(doc), 0, "let go of with its frame");
  }
});

test("a new version is drawn with its own kit, in the frame the last one had", () => {
  const { m, open, boot } = mounted({ kit: 2 });
  const kitOf = () => /<html [^>]*data-kit="(\d+)"/.exec(docOf(m.frame))[1];
  assert.equal(kitOf(), "2");
  open(), boot();
  assert.equal(m.reload({ html: "<main class='u-page u-wb'></main>", kit: 3, force: true }), true);
  assert.equal(kitOf(), "3");
  assert.equal(m.reload({ force: true }), true);
  assert.equal(kitOf(), "3", "the same version again keeps its kit");
  assert.equal(m.reload({ html: "<main class=u-page></main>", kit: 2, force: true }), true);
  assert.equal(kitOf(), "2", "a revert to a Kit 2 version is drawn as one");
});

test("the frame: scripts and forms only, no same-origin, no top navigation, no popups, no referrer", () => {
  const { m, parent, win } = mounted();
  const f = m.frame;
  assert.equal(f.getAttribute("sandbox"), "allow-scripts allow-forms");
  assert.equal(SANDBOX, "allow-scripts allow-forms");
  for (const no of ["allow-same-origin", "allow-top-navigation", "allow-popups"]) assert.ok(!f.getAttribute("sandbox").includes(no));
  assert.equal(f.getAttribute("referrerpolicy"), "no-referrer");
  assert.equal(REFERRER, "no-referrer");
  assert.equal(f.parentElement, parent);
  assert.equal(win.count("message"), 2, "the app listens for the host page's ready and the hello");
  const csp = /content="([^"]+)"/.exec(docOf(f))[1];
  const nonce = /'nonce-([0-9a-f]{32})'/.exec(csp)[1];
  assert.notEqual(nonce, /"token":"([0-9a-f]{32})"/.exec(docOf(f))[1], "the nonce and the token are not the same bits");
});

test("the frame loads the sandbox host page on a channel of its own, never srcdoc, and is handed its page once", () => {
  const { m, frame, from, token, win, faults, clock } = mounted();
  assert.equal(frame.hasAttribute("srcdoc"), false, "never srcdoc: it would take the app's own policy, and no script would run");
  assert.match(frame.getAttribute("src"), /^\/sandbox\/frame\.html#[0-9a-f]{32}$/);
  const channel = channelOf(frame);
  const nonce = /'nonce-([0-9a-f]{32})'/.exec(docOf(frame))[1];
  assert.notEqual(channel, token(), "the address the Page can read never holds the token");
  assert.notEqual(channel, nonce, "nor the nonce");
  assert.ok(!docOf(frame).includes(channel), "nor is the channel in the document");
  frame.load();
  assert.deepEqual(frame.contentWindow.posted, [], "nothing is handed before the host page says it is ready");
  from({ postMessage() {} }, { type: "pill-frame-ready", channel });
  from(frame.contentWindow, { type: "pill-frame-ready", channel: "ab".repeat(16) });
  from(frame.contentWindow, { type: "pill-frame-ready" });
  assert.deepEqual(frame.contentWindow.posted, [], "only the frame's own window, on its own channel");
  from(frame.contentWindow, { type: "pill-frame-ready", channel });
  assert.equal(frame.contentWindow.posted.length, 1);
  assert.deepEqual(frame.contentWindow.posted[0], { msg: { type: "pill-frame-doc", channel, html: docOf(frame) }, origin: "*" });
  assert.equal(win.count("message"), 1, "handed: only the hello is listened for now");
  from(frame.contentWindow, { type: "pill-frame-ready", channel });
  assert.equal(frame.contentWindow.posted.length, 1, "handed once, whatever is said after");
  frame.load();
  assert.equal(m.alive, true, "two loads are its own: the host page, then its page written in its place");
  assert.deepEqual(faults, []);
  frame.load();
  assert.equal(m.alive, false, "a third is a document the app did not put there");
  assert.equal(faults[0].kind, "navigation");
  assert.equal(frame.getAttribute("src"), "about:blank", "emptied");
  assert.equal(frame.hasAttribute("srcdoc"), false);
  clock.advance(10000);
  assert.equal(faults.length, 1);
});

test("a host page that never says it is ready ends in a host fault of the app's, never the View's timeout; taken down first, nothing is handed", () => {
  assert.equal(HOST_READY_MS, 20000, "as long as an html-view's start");
  // (a) The View's 5 s are not counted while the host page loads: no timeout before it says it is ready.
  const a = mounted();
  a.frame.load();
  a.clock.advance(5000);
  assert.deepEqual(a.faults, [], "the ready wait starts at the hand-off, not when the frame goes in");
  assert.equal(a.m.alive, true);
  // (b) Past the host page's own wait, still unsaid: a host fault, the frame torn down, the mount ended.
  const f = a.frame;
  const fch = channelOf(f);
  a.clock.advance(HOST_READY_MS - 5000 - 1);
  assert.deepEqual(a.faults, []);
  a.clock.advance(1);
  assert.deepEqual(a.faults, [{ kind: "host", detail: "the sandbox host page did not start" }], "a missing or refused host page is the app's fault, never a skeleton forever");
  assert.equal(a.m.alive, false);
  assert.equal(a.m.frame, null);
  assert.equal(f.parentElement, null, "the frame is gone");
  assert.equal(f.getAttribute("src"), "about:blank", "and emptied");
  assert.equal(a.win.count("message"), 0, "nothing more is heard");
  a.from(f.contentWindow, { type: "pill-frame-ready", channel: fch });
  assert.deepEqual(f.contentWindow.posted, [], "a ready said too late is handed nothing");
  a.clock.advance(60000);
  assert.equal(a.faults.length, 1, "said once; no View timeout after it");
  assert.equal(a.clock.pending, 0);
  // Its own wait, when the shell gives one.
  const q = mounted({ hostReadyMs: 1000 });
  q.clock.advance(1000);
  assert.equal(q.faults[0]?.kind, "host");

  // (c) Handed, then no `pill.ready()`: the View's own timeout, 5 s from the hand-off, and no host fault after it.
  const c = mounted();
  c.clock.advance(HOST_READY_MS - 1);
  c.open();
  c.boot();
  c.clock.advance(4999);
  assert.deepEqual(c.faults, [], "5 s from the hand-off, however long the host page took");
  c.clock.advance(1);
  assert.deepEqual(c.faults, [{ kind: "timeout", errors: [] }]);
  c.clock.advance(60000);
  assert.equal(c.faults.length, 1, "the host wait was cleared at the hand-off");

  // Taken down first: nothing is handed, and neither wait fires.
  const b = mounted();
  const g = b.frame;
  const channel = channelOf(g);
  b.m.destroy();
  assert.equal(b.win.count("message"), 0, "the hand-off stops listening with the mount");
  b.from(g.contentWindow, { type: "pill-frame-ready", channel });
  assert.deepEqual(g.contentWindow.posted, [], "a frame taken down is handed nothing");
  assert.equal(g.getAttribute("src"), "about:blank");
  b.clock.advance(60000);
  assert.deepEqual(b.faults, []);
  assert.equal(b.clock.pending, 0);
});

test("a reload starts the host page's wait again, for the new frame only", () => {
  const { m, clock, faults, open, boot } = mounted();
  open();
  boot();
  clock.advance(15000);
  assert.equal(m.reload({ force: true }), true);
  clock.advance(HOST_READY_MS - 1);
  assert.equal(faults.filter((f) => f.kind === "host").length, 0, "the old frame's wait went with it");
  clock.advance(1);
  assert.equal(faults.filter((f) => f.kind === "host").length, 1);
  assert.equal(m.alive, false);
});

test("each mount and each reload has its own channel", () => {
  const { m, frame } = mounted();
  const c1 = channelOf(frame);
  assert.equal(m.reload(), true);
  assert.notEqual(channelOf(m.frame), c1);
  const other = mounted();
  assert.notEqual(channelOf(other.frame), c1);
});

test("one hello, then the window is not listened to; the port is the only way in", async () => {
  const { m, frame, from, token, win, boot, open } = mounted();
  open();
  from(frame.contentWindow, { pill: token(), t: "call", id: 1, m: "call", a: ["thread.list", {}] });
  await flush();
  assert.equal(win.count("message"), 1, "a call on the window is not a hello");
  from({}, { pill: token(), t: "hello" }, [new FakeChannel().port2]);
  assert.equal(win.count("message"), 1, "nor is a hello from another window");
  const { say, out } = boot();
  assert.equal(win.count("message"), 0, "after the hello the app's window hears nothing for this mount");
  say({ t: "call", id: 2, m: "call", a: ["thread.list", {}] });
  await flush();
  assert.deepEqual(out, [{ t: "reply", id: 2, ok: true, value: { tool: "thread.list", args: {} } }]);
  assert.ok(!JSON.stringify(out).includes(token()), "the token never goes back over the port");
  assert.equal(m.alive, true);
});

test("kill on navigation: a second load removes the frame, closes the port and says so", async () => {
  const { m, frame, faults, from, token, win, parent, boot, open } = mounted();
  open();
  const { ch, say, out } = boot();
  assert.equal(m.alive, true);
  assert.deepEqual(faults, []);
  const t = token();
  frame.load(); // the page went somewhere else: a third load
  assert.equal(m.alive, false);
  assert.equal(m.frame, null);
  assert.equal(frame.parentElement, null, "the frame is gone");
  assert.equal(frame.getAttribute("src"), "about:blank", "and emptied first");
  assert.equal(frame.hasAttribute("srcdoc"), false);
  assert.deepEqual(parent.children, []);
  assert.equal(faults.length, 1);
  assert.equal(faults[0].kind, "navigation");
  assert.equal(ch.port2.closed, true, "the port is closed");
  assert.equal(win.count("message"), 0, "nothing more is heard");
  assert.equal(say({ t: "call", id: 1, m: "call", a: ["thread.list", {}] }), false);
  from(frame.contentWindow, { pill: t, t: "hello" }, [new FakeChannel().port2]);
  await flush();
  assert.deepEqual(out, [], "a revoked bridge answers nothing");
  frame.load();
  assert.equal(faults.length, 1, "said once");
});

test("a page that says it is leaving is ended as it goes, before any next document loads", () => {
  const { m, frame, faults, boot, open } = mounted();
  open();
  const { say, ch } = boot();
  say({ t: "leave" });
  assert.equal(m.alive, false);
  assert.equal(faults[0].kind, "navigation");
  assert.equal(ch.port2.closed, true);
});

test("the second load is the page's only once its bootstrap vouches for it over the port, asked once, early or late", () => {
  assert.equal(LOADED_MS, HOST_READY_MS, "as long as the host page's own start");
  assert.equal(LOADED_MS, 20000);
  // (a) Loaded before the hello (the usual order the app hears them in): asked as the channel opens, answered, kept.
  const a = mounted();
  a.open();
  const ab = a.boot();
  assert.equal(ab.asked.length, 1, "asked once, as the channel opened");
  ab.say({ t: "ready" });
  a.clock.advance(60000);
  assert.deepEqual(a.faults, []);
  assert.equal(a.m.alive, true);
  assert.deepEqual(ab.out, [], "the ask is the only thing sent");

  // (b) The hello first, then the second load: asked at the load.
  const b = mounted();
  b.frame.load();
  b.from(b.frame.contentWindow, { type: "pill-frame-ready", channel: channelOf(b.frame) });
  const bb = b.boot();
  assert.equal(bb.asked.length, 0, "nothing to vouch for before the second load");
  b.frame.load();
  assert.equal(bb.asked.length, 1);
  bb.say({ t: "ready" });
  b.clock.advance(60000);
  assert.deepEqual(b.faults, []);
  assert.equal(b.m.alive, true);
});

test("a second load nothing vouches for (the page wiped its document and navigated before its own load) ends the mount", async () => {
  const { m, frame, faults, boot, open, clock, parent, win } = mounted();
  open();
  // The document the frame loaded second is not the bootstrap's: the bootstrap's realm is gone and cannot answer.
  const { ch, say, asked, out } = boot(undefined, { vouch: false });
  say({ t: "ready" });
  assert.equal(asked.length, 1);
  clock.advance(LOADED_MS - 1);
  assert.equal(m.alive, true, "a round trip's grace");
  clock.advance(1);
  assert.equal(m.alive, false);
  assert.deepEqual(faults, [{ kind: "navigation", detail: "the frame loaded a document its page did not vouch for" }]);
  assert.equal(frame.parentElement, null, "the frame is gone");
  assert.equal(frame.getAttribute("src"), "about:blank", "and emptied first");
  assert.deepEqual(parent.children, []);
  assert.equal(ch.port2.closed, true, "the port is closed");
  assert.equal(win.count("message"), 0);
  // A late answer changes nothing.
  assert.equal(say({ t: "loaded" }), false);
  frame.load();
  clock.advance(60000);
  await flush();
  assert.equal(faults.length, 1, "said once");
  assert.deepEqual(out, []);
});

test("the vouch wait is the shell's when it gives one: alive a tick short of it, ended at it", () => {
  const { m, faults, boot, open, clock } = mounted({ loadedMs: 2500 });
  open();
  const { say, asked } = boot(undefined, { vouch: false });
  say({ t: "ready" });
  assert.equal(asked.length, 1);
  clock.advance(2500 - 1);
  assert.equal(m.alive, true);
  assert.deepEqual(faults, []);
  clock.advance(1);
  assert.equal(m.alive, false, "ended at the shell's wait, not LOADED_MS");
  assert.deepEqual(faults, [{ kind: "navigation", detail: "the frame loaded a document its page did not vouch for" }]);
  clock.advance(60000);
  assert.equal(faults.length, 1, "said once");
});

test("a page that wiped its document (document.open) is ended: told by its bootstrap unasked, or as its answer", () => {
  // (a) Seen as it happens, before any load: ended at once, before a navigation it queued can load.
  const a = mounted();
  a.frame.load();
  a.from(a.frame.contentWindow, { type: "pill-frame-ready", channel: channelOf(a.frame) });
  const ab = a.boot();
  ab.say({ t: "reset" });
  assert.equal(a.m.alive, false);
  assert.deepEqual(a.faults, [{ kind: "navigation", detail: "the page reset its document" }]);
  assert.equal(ab.ch.port2.closed, true);
  assert.equal(a.frame.parentElement, null);

  // (b) As the answer to the ask (wiped, but it never heard its own load): ended at once, no wait.
  const b = mounted();
  b.open();
  b.boot(undefined, { vouch: "reset" });
  assert.equal(b.m.alive, false);
  assert.deepEqual(b.faults, [{ kind: "navigation", detail: "the page reset its document" }]);
  b.clock.advance(60000);
  assert.equal(b.faults.length, 1);

  // (c) After it was vouched for: still ended (its leave guard went with the wipe).
  const c = mounted();
  c.open();
  const cb = c.boot();
  cb.say({ t: "ready" });
  cb.say({ t: "reset" });
  assert.equal(c.m.alive, false);
  assert.equal(c.faults[0].detail, "the page reset its document");
});

test("only an answer to the app's own ask vouches: a loaded said early is nothing, and a reload takes the old wait with it", () => {
  const a = mounted();
  a.frame.load();
  a.from(a.frame.contentWindow, { type: "pill-frame-ready", channel: channelOf(a.frame) });
  const ab = a.boot(undefined, { vouch: false });
  ab.say({ t: "loaded" });
  a.frame.load();
  ab.say({ t: "ready" });
  a.clock.advance(LOADED_MS);
  assert.equal(a.m.alive, false, "said before it was asked, it vouched for nothing");
  assert.equal(a.faults[0].detail, "the frame loaded a document its page did not vouch for");

  const r = mounted();
  r.open();
  r.boot(undefined, { vouch: false }).say({ t: "ready" });
  r.clock.advance(LOADED_MS - 1);
  assert.equal(r.m.reload({ force: true }), true);
  r.open();
  r.boot().say({ t: "ready" });
  r.clock.advance(60000);
  assert.deepEqual(r.faults, [], "the old frame's wait went with it; the new frame vouched");
  assert.equal(r.m.alive, true);
});

test("a mount is asked to vouch for as long as it lives; one that goes silent is ended, before its own load or after it", () => {
  const seconds = (clock, n) => {
    for (let i = 0; i < n; i++) clock.advance(1000);
  };
  const SILENT = "the page stopped answering: it hung, or its frame went to another document";
  // Answering: asked every 5 s, never ended.
  const a = mounted();
  a.open();
  const ab = a.boot();
  ab.say({ t: "ready" });
  seconds(a.clock, 300);
  assert.deepEqual(a.faults, []);
  assert.ok(ab.asked.length >= 55 && ab.asked.length <= 65, `asked every 5 s: ${ab.asked.length}`);
  // A reload's own frame is asked; the old one never again.
  const had = ab.asked.length;
  assert.equal(a.m.reload({ force: true }), true);
  a.open();
  const again = a.boot();
  again.say({ t: "ready" });
  seconds(a.clock, 60);
  assert.equal(ab.asked.length, had);
  assert.ok(again.asked.length >= 10, `${again.asked.length}`);
  a.m.destroy();
  const last = again.asked.length;
  seconds(a.clock, 60);
  assert.deepEqual([again.asked.length, a.faults, a.clock.pending], [last, [], 0]);

  // Hung in its first task: not even its hello is heard. Told as not ready at 5 s, its frame kept; then ended.
  const h = mounted();
  h.frame.load();
  h.from(h.frame.contentWindow, { type: "pill-frame-ready", channel: channelOf(h.frame) });
  seconds(h.clock, 19);
  assert.deepEqual([h.faults, h.m.alive], [[{ kind: "timeout", errors: [] }], true]);
  seconds(h.clock, 1);
  assert.deepEqual([h.faults.slice(1), h.m.alive, h.m.frame, h.clock.pending], [[{ kind: "navigation", detail: SILENT }], false, null, 0]);

  // Ready, then gone before its own load with nothing said: no second load ever comes to count.
  const b = mounted();
  b.frame.load();
  b.from(b.frame.contentWindow, { type: "pill-frame-ready", channel: channelOf(b.frame) });
  const bb = b.boot();
  bb.say({ t: "ready" });
  seconds(b.clock, 19);
  assert.deepEqual(b.faults, []);
  seconds(b.clock, 1);
  assert.deepEqual([b.faults, b.m.alive, b.m.frame, bb.ch.port2.closed], [[{ kind: "navigation", detail: SILENT }], false, null, true]);

  // Vouched for, then silent for good.
  const c = mounted();
  c.open();
  const cb = c.boot();
  cb.say({ t: "ready" });
  const post = cb.ch.port2.postMessage;
  seconds(c.clock, 30);
  cb.ch.port2.postMessage = (m) => m.t !== "vouch" && post(m);
  seconds(c.clock, 19);
  assert.deepEqual(c.faults, [], "busy is not gone");
  seconds(c.clock, 6);
  assert.deepEqual(c.faults, [{ kind: "navigation", detail: SILENT }]);
  assert.equal(c.clock.pending, 0);
});

test("the ready wait: 5 seconds, then the fallback; ready in time ends it", () => {
  const a = mounted();
  a.open();
  a.boot();
  a.clock.advance(4999);
  assert.deepEqual(a.faults, []);
  a.clock.advance(1);
  assert.equal(a.faults.length, 1);
  assert.equal(a.faults[0].kind, "timeout");

  const b = mounted();
  b.open();
  b.boot().say({ t: "ready" });
  assert.equal(b.said.ready, 1);
  assert.equal(b.m.ready, true);
  b.clock.advance(10000);
  assert.deepEqual(b.faults, []);

  const c = mounted();
  c.open();
  c.boot().say({ t: "error", kind: "error", message: "x is not defined", stack: "at main" });
  c.clock.advance(5000);
  assert.equal(c.faults[0].kind, "crash", "an error before ready makes it a crash, with the error");
  assert.equal(c.faults[0].errors[0].message, "x is not defined");
  assert.equal(c.m.diagnostics().errors.length, 1);
});

test("theme, frame, pointer, safe area and keyboard are pushed live: same frame, no reload; one pushed early arrives", () => {
  const { m, frame, token, boot, open } = mounted();
  open();
  const before = docOf(frame);
  const src = frame.getAttribute("src");
  m.theme({ mode: "dark", frame: "desk", pointer: "fine", safeB: 0, kb: 120 });
  const { out } = boot();
  assert.equal(out.length, 1, "the push made before the hello is sent as the port opens");
  assert.equal(out[0].vars["--u-kb"], "120px");
  m.theme({ mode: "light", frame: "phone", pointer: "coarse", safeB: 34, kb: 300 });
  assert.equal(m.frame, frame);
  assert.equal(docOf(frame), before, "the document is not replaced");
  assert.equal(frame.getAttribute("src"), src, "nor the host page");
  const sent = out.at(-1);
  assert.equal(sent.pill, undefined, "no token");
  assert.equal(sent.t, "tokens");
  assert.equal(sent.mode, "light");
  assert.equal(sent.frame, "phone");
  assert.equal(sent.pointer, "coarse");
  assert.equal(sent.vars["--u-kb"], "300px");
  assert.equal(sent.vars["--u-safe-b"], "34px");
  assert.equal(sent.vars["--u-ground"], "#F4F4F1");
  assert.equal(sent.vars["--u-row"], "52px");
  assert.ok(!JSON.stringify(out).includes(token()));
});

test("reload: refused while something typed is unsaved; a clean one is a new frame, nonce, token and port, at the same scroll", () => {
  const { m, frame, token, from, said, parent, boot, open } = mounted();
  open();
  const t1 = token();
  const n1 = /'nonce-([0-9a-f]{32})'/.exec(docOf(frame))[1];
  const one = boot();
  one.say({ t: "scroll", y: 840 });
  one.say({ t: "dirty", dirty: true });
  assert.deepEqual(said.dirty, [true]);
  assert.equal(m.dirty, true);
  assert.equal(m.reload(), false, "unsaved input is never thrown away");
  assert.equal(m.frame, frame);
  one.say({ t: "dirty", dirty: false });
  assert.equal(m.reload({ html: "<main class=u-page>v2</main>" }), true);
  assert.equal(one.ch.port2.closed, true, "the old port is closed");
  const f2 = m.frame;
  assert.notEqual(f2, frame);
  assert.equal(frame.parentElement, null);
  assert.deepEqual(parent.children, [f2]);
  const t2 = /"token":"([0-9a-f]{32})"/.exec(docOf(f2))[1];
  const n2 = /'nonce-([0-9a-f]{32})'/.exec(docOf(f2))[1];
  assert.notEqual(t2, t1);
  assert.notEqual(n2, n1);
  assert.ok(docOf(f2).includes('"scrollY":840'), "the new copy scrolls back to where the person was");
  assert.ok(docOf(f2).includes("v2"));
  open(f2);
  assert.equal(one.say({ t: "ready" }), false, "the old port is dead");
  from(f2.contentWindow, { pill: t1, t: "hello" }, [new FakeChannel().port2]);
  from(frame.contentWindow, { pill: t2, t: "hello" }, [new FakeChannel().port2]);
  assert.equal(m.ready, false);
  const two = boot(f2);
  two.say({ t: "ready" });
  assert.equal(m.ready, true, "only the new frame's hello, with the new token, opens it");
  two.say({ t: "dirty", dirty: true });
  assert.equal(m.reload({ force: true }), true, "forced, it reloads anyway");
});

test("pick for Edit with agent: the app's own ask only, with the route and the recent errors added", async () => {
  const { m, frame, said, boot, open } = mounted();
  open();
  m.pick(true); // asked before the frame said hello: sent as it does
  const { say, out } = boot();
  assert.deepEqual(out.at(-1), { t: "pick", on: true });
  m.pick(false);
  const picked = { t: "picked", selector: "main > table", quote: "Totals", html: "<table>", box: { x: 1, y: 2, w: 3, h: 4 }, viewport: { w: 390, h: 800, scrollY: 12 } };
  say(picked);
  await flush();
  assert.deepEqual(said.picked, [], "a page cannot make a pick up");
  say({ t: "console", level: "error", message: "boom" });
  m.pick(true);
  assert.deepEqual(out.at(-1), { t: "pick", on: true });
  say(picked);
  await flush();
  assert.equal(said.picked.length, 1);
  const p = said.picked[0];
  assert.equal(p.selector, "main > table");
  assert.deepEqual(p.box, { x: 1, y: 2, w: 3, h: 4 });
  assert.deepEqual(p.viewport, { w: 390, h: 800, scrollY: 12 });
  assert.deepEqual(p.route, { tab: "open" });
  assert.equal(p.errors[0].message, "boom");
  say(picked);
  await flush();
  assert.equal(said.picked.length, 1, "one pick per ask");
});

test("destroy ends it quietly: frame gone, nothing heard, no fault", () => {
  const { m, frame, faults, win, clock, open } = mounted();
  open();
  m.destroy();
  assert.equal(m.alive, false);
  assert.equal(frame.parentElement, null);
  assert.equal(win.count("message"), 0);
  clock.advance(10000);
  assert.deepEqual(faults, []);
  assert.equal(m.reload({ force: true }), false);
});

// ---- S5a: the View's window.localStorage, from the member's own store ----

test("the member's localStorage is put in the frame checked: valid keys and text values, by key, within 256 KiB and 500 keys", () => {
  const given = JSON.parse('{"__proto__":"proto","b":"2","a":"1","":"empty","bad\\nkey":"x","n":5,"big":"' + "x".repeat(70000) + '"}');
  assert.deepEqual(lsSnapshot(given), [["__proto__", "proto"], ["a", "1"], ["b", "2"]], "sorted, `__proto__` kept, the rest dropped");
  assert.deepEqual(lsSnapshot(undefined), []);
  assert.deepEqual(lsSnapshot("nope"), []);
  // Past 256 KiB (keys with `__ls__:`, values as JSON): the first key past it and every one after are left out.
  const many = Object.fromEntries(["a", "b", "c", "d", "e"].map((k) => [k, "x".repeat(60 * 1024)]));
  assert.deepEqual(lsSnapshot(many).map(([k]) => k), ["a", "b", "c", "d"]);
  const keys = Object.fromEntries(Array.from({ length: 600 }, (_, i) => [`k${String(i).padStart(3, "0")}`, "1"]));
  assert.equal(lsSnapshot(keys).length, 500);
  // In the bootstrap, as pairs, and never able to end its script.
  const doc = assemble({ html: "<main class=u-page></main>", nonce: N, token: T, kitCss: "", theme, localStorage: { note: "</script><script>alert(1)</script>", __proto__: null } });
  assert.ok(doc.includes('"ls":[["note","\\u003c/script\\u003e\\u003cscript\\u003ealert(1)\\u003c/script\\u003e"]]'), "escaped");
  assert.equal((doc.match(/<\/script>/g) ?? []).length, 1, "only the bootstrap's own end tag");
});

test("a mount keeps localStorage across a reload, and passes another device's changes to the frame", async () => {
  const writes = [];
  const store = { set: async (k, v, o) => writes.push(["set", k, v, o]), delete: async (k, o) => writes.push(["delete", k, o]) };
  const { m, frame, boot, open } = mounted({ localStorage: { theme: "dark", "bad\u0000": "x" }, host: { route: { get: () => ({}) }, store } });
  assert.ok(docOf(frame).includes('"ls":[["theme","dark"]]'), "the frame starts from the member's copy");
  open();
  const { say, out } = boot();
  say({ t: "ls", ops: [{ op: "set", k: "filters", v: "open" }, { op: "remove", k: "theme" }] });
  await flush();
  await flush();
  assert.deepEqual(writes, [["set", "__ls__:filters", "open", { scope: "member" }], ["delete", "__ls__:theme", { scope: "member" }]]);
  m.syncLocalStorage([{ op: "set", k: "sort", v: "desc" }, { op: "set", k: "filters", v: "open" }]);
  assert.deepEqual(out.at(-1), { t: "ls_sync", ops: [{ op: "set", k: "sort", v: "desc" }] }, "what it holds already is not sent");
  assert.equal(m.reload(), true);
  assert.ok(docOf(m.frame).includes('"ls":[["filters","open"],["sort","desc"]]'), docOf(m.frame).slice(0, 0));
});

test("a mount told the hub keeps no member-scoped store keeps localStorage in the View, and refuses member-scoped calls", async () => {
  const calls = [];
  const store = { set: async (...a) => calls.push(["set", ...a]), delete: async (...a) => calls.push(["delete", ...a]), subscribe: (...a) => (calls.push(["subscribe"]), () => {}) };
  const { m, frame, boot, open } = mounted({ memberStore: false, pageId: "spg_1", localStorage: { theme: "dark" }, host: { route: { get: () => ({}) }, store } });
  open();
  const { say, out } = boot();
  say({ t: "ls", ops: [{ op: "set", k: "theme", v: "light" }] });
  say({ t: "call", id: 1, m: "store.set", a: ["k", 1, { scope: "member" }] });
  await flush();
  await flush();
  assert.deepEqual(calls, [], "nothing member-scoped reaches the app's store");
  assert.equal(out.find((x) => x.id === 1)?.error?.code, "unsupported");
  assert.equal(m.reload(), true);
  assert.ok(docOf(m.frame).includes('"ls":[["theme","light"]]'), "kept for a reload all the same");
});
