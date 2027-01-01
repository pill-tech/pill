// A wiki page's rich words in the real app (Spec Wiki S3), against a real hub: the wiki's own pictures read with the
// page's project (another project's never drawn, and none in a reply); Mermaid diagrams of every common kind drawn,
// everyday engineering ones included, a bad one shown as its source; Mermaid run only in its sandboxed frame, so that a
// drawing that loads from elsewhere, put in that frame's own page (a control shows it does load outside the frame), and
// Review 2's live bypasses, drawn there with no refusal first, send not one request out of the app (watched over the browser's own protocol,
// the frame's process included, and counted by a server of the test's own; the app served as a desktop hub serves it,
// with no policy of its own), the frame's own policy seen blocking each; a frame that leaves its own page taken down at
// once, the page it went to sent nothing; a diagram whose words plainly reach elsewhere refused; the drawing cleaned, and held
// still under reduced motion; "Referenced by" following edits and archiving; links to pages not made yet, callout
// titles with links, and pages written to stall the app (nested callouts, a thousand hostile headings with their "On
// this page", a list nested three hundred deep) drawn at once. Then the same diagrams
// under the static host's headers (dist/_headers): drawn, with no policy violation in the page or the frame and no
// `unsafe-eval`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createServer } from "node:http";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp, evalInSession } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const hubCmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub], { maxBuffer: 64 << 20 }).toString());
const hubRead = (hub, name, args) => JSON.parse(execFileSync(HUB, ["read", name, JSON.stringify(args), "--data", hub], { maxBuffer: 64 << 20 }).toString()).result;
const step = (what) => console.log(`step: ${what}`);
const q = JSON.stringify;

const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
const GIF = "R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";
const ASSET = /was_[0-9A-HJKMNP-TV-Z]{26}/;

/** A picture kept in a project's wiki: its asset id. */
function upload(hub, project, data, filename) {
  const r = hubCmd(hub, "wiki.asset_upload", { project, data_base64: data, filename, alt: "A dot", caption: "One pixel" });
  assert.equal(r.ok, true, q(r));
  const id = q(r).match(ASSET)?.[0] ?? q(hubRead(hub, "wiki.asset_list", { project })).match(ASSET)?.[0];
  assert.ok(id, `an asset id: ${q(r)}`);
  return id;
}

/** A page written whole, at whatever version it is at. */
function write(hub, project, slug, title, body) {
  let version = 0;
  try {
    version = hubRead(hub, "wiki.read", { project, slug })?.page?.version ?? 0;
  } catch {
    version = 0;
  }
  const w = hubCmd(hub, "wiki.write", { project, slug, title, summary: `${title}, for the test`, body, expected_version: version, change_summary: version ? "Changed" : "New page" });
  assert.equal(w.ok, true, q(w));
}

/** Opens a page and waits for its words. */
async function open(app, project, slug, title) {
  await app.run(`__pill.go({ project: ${q(project)}, screen: { kind: "wiki", slug: ${q(slug)} } })`);
  await app.until(`document.querySelector('.wk .wk-doc h2')?.textContent === ${q(title)} && !!document.querySelector('.wk .wk-body')`, 20_000);
}

/** Picks an item of the open page's "More" in the bar (the kit's menu), by its name. */
async function more(app, label) {
  await app.until(`!!document.querySelector('.wk .wk-bar .wk-more')`);
  await app.run(`document.querySelector('.wk .wk-bar .wk-more').click()`);
  const item = `[...document.querySelectorAll('.u-menu .u-menu-i')].find((m) => (m.querySelector('.u-menu-l')?.firstChild?.textContent ?? m.textContent).trim() === ${q(label)})`;
  await app.until(`!!${item}`);
  await app.run(`${item}.click()`);
  await app.until(`!document.querySelector('.u-menu .u-menu-i')`);
}

const DIAGRAMS = {
  flowchart: "flowchart TD\n  accTitle: Release flow\n  A[Start] --> B{Ready?}\n  B -- yes --> C((Ship))\n  B -. no .-> D[Wait]\n  classDef hot fill:#f96\n  class C hot",
  sequence: "sequenceDiagram\n  Alice->>+Bob: Hello<br>there\n  Bob-->>-Alice: Hi\n  Note right of Bob: Thinks",
  state: "stateDiagram-v2\n  [*] --> Still\n  Still --> Moving : push\n  Moving --> [*]",
  class: "classDiagram\n  class Animal {\n    <<interface>>\n    +String name\n    +eat(food) bool\n  }\n  Animal <|-- Duck",
  er: "erDiagram\n  CUSTOMER ||--o{ ORDER : places\n  ORDER ||--|{ LINE-ITEM : contains",
  gantt: "gantt\n  title Plan\n  dateFormat YYYY-MM-DD\n  section A\n  One :a1, 2026-01-01, 30d\n  Two :after a1, 20d",
  elk: "---\nconfig:\n  layout: elk\n---\nflowchart TD\n  A --> B\n  B --> C",
  init: '%%{init: {"htmlLabels": true, "flowchart": {"htmlLabels": true}, "theme": "forest"}}%%\nflowchart TD\n  A[Label] --> B',
  animated: "flowchart LR\n  A e1@--> B\n  e1@{ animate: true }",
  // Everyday engineering diagrams a word list once refused (Review 2, Minor 1).
  subscribe: "sequenceDiagram\n  Client->>WS: subscribe\n  WS-->>Client: ack",
  getItems: "sequenceDiagram\n  Client->>HTTP: GET /items\n  HTTP-->>Client: 200 OK",
  classMembers: "classDiagram\n  class Avatar {\n    +img: Image\n    +getUrl() String\n  }",
  ampersand: "flowchart TD\nA-->B&C;",
  xychart: "xychart-beta\n  x-axis [Mon, Tue, Wed]\n  y-axis 0 --> 10\n  bar [1, 5, 9]\n  line [2, 4, 8]",
  pie: `pie title Time\n${Array.from({ length: 14 }, (_, i) => `  "s${i}" : ${30 - i}`).join("\n")}`,
  // Names every object holds, as nodes (Mermaid 12 could not draw them where the prototype is frozen).
  heldNames: "flowchart TD\n  constructor --> toString",
  // An address of the app's own: drawn as words, never a link.
  linked: 'flowchart TD\n  A["<a href=\'/settings\'>Settings</a>"] --> B\n  click B href "/b"',
  broken: "flowchart TD\n  A -->",
};
/** Review 2's live bypasses, exactly: each passed the old word list and made Mermaid 12.3.0 fetch from elsewhere (13 does not). */
const BYPASSES = {
  participantIcon: 'sequenceDiagram\nparticipant A\nproperties A: {"icon": "https%3A%2F%2Fexample.invalid/p.png"}',
  participantIconEscaped: 'sequenceDiagram\nparticipant A\nproperties A: {"icon": "h%74tps:example.invalid/p.png"}',
  yamlAlias: 'flowchart TD\nA@{ label: &k img, *k : "ht\ttps:example.invalid/p.png" }',
};
/** The same three, aimed at the test's own server, so what leaves is counted where it arrives. */
const tracked = (port) => ({
  participantIcon: `sequenceDiagram\nparticipant A\nproperties A: {"icon": "http%3A%2F%2F127.0.0.1%3A${port}%2Fp1.png"}`,
  participantIconEscaped: `sequenceDiagram\nparticipant A\nproperties A: {"icon": "h%74tp%3A%2F%2F127.0.0.1%3A${port}%2Fp2.png"}`,
  yamlAlias: `flowchart TD\nA@{ label: &k img, *k : "ht\ttp://127.0.0.1:${port}/p3.png" }`,
});
/** Diagrams that would fetch from elsewhere: never drawn. */
const FETCHING = {
  picture: 'flowchart TD\n  A@{ img: "https://example.invalid/p.png", label: "x", h: 40 }',
  themeCss: '%%{init: {"themeCSS": "@import url(https://example.invalid/a.css);"}}%%\nflowchart TD\n  A-->B',
  quotedKey: 'flowchart TD\n  A@{ "img" : "http://example.invalid/q.png", label: "y" }',
  fontFace: '%%{init: {"themeCSS": "@font-face{font-family:z;src:url(http://example.invalid/f.woff)}"}}%%\nflowchart TD\n  A-->B',
  styled: "flowchart TD\n  A-->B\n  style A fill:url(http://example.invalid/s.png)",
};
const fence = (src) => "```mermaid\n" + src + "\n```";

/**
 * Diagrams whose drawing holds a picture from the test's own server, where Mermaid is let draw one (`imageLabels`, which
 * the app never sets).
 */
const pictured = (port) => [`flowchart TD\n  A@{ img: "http://127.0.0.1:${port}/p4.png", label: "x", h: 40 }`, `flowchart TD\n  A["<img src='http://127.0.0.1:${port}/p5.png' width='40' height='40'/>"]`];

/** Evaluates `expression` in the diagram frame: Chrome runs it in a process of its own, a target of its own. */
async function inDiagramFrame(app, expression) {
  const channel = (await app.run(`document.querySelector('iframe.wk-mmd-frame').getAttribute('src')`)).split("#")[1];
  const { targetInfos } = await app.cdp("Target.getTargets", {});
  const target = targetInfos.find((t) => t.type === "iframe" && t.url.endsWith(`#${channel}`));
  assert.ok(target, `no diagram frame in ${q(targetInfos.map((t) => `${t.type} ${t.url}`))}`);
  const { sessionId } = await app.cdp("Target.attachToTarget", { targetId: target.targetId, flatten: true });
  return evalInSession(app.cdp, sessionId, expression);
}

/** What the `n`th diagram's picture holds, as text: the SVG inside its `data:` address. */
const svgAt = (n) =>
  `(() => { const i = document.querySelectorAll('.wk .wk-body .wk-mmd')[${n}]?.querySelector('img'); if (!i) return null; const s = i.getAttribute('src'); return s.startsWith('data:image/svg+xml;base64,') ? new TextDecoder().decode(Uint8Array.from(atob(s.slice(s.indexOf(',') + 1)), (c) => c.charCodeAt(0))) : 'not data: ' + s.slice(0, 30); })()`;
const states = `[...document.querySelectorAll('.wk .wk-body .wk-mmd')].map((f) => f.dataset.state)`;

/** A request to anywhere but this page's own address, `data:` and `blob:`. */
const outside = (port) => (r) => !/^(data|blob|about|chrome|devtools|chrome-extension):/.test(r.url) && !r.url.startsWith(`http://127.0.0.1:${port}/`) && !r.url.startsWith(`http://localhost:${port}/`) && !r.url.startsWith(`ws://127.0.0.1:${port}/`) && !r.url.startsWith(`ws://localhost:${port}/`);
/** Requests that left the app: outside it, and not blocked by a policy in the browser before they went. */
const leftApp = (app) => {
  const blocked = new Set(app.failures.filter((f) => f.blockedReason === "csp").map((f) => `${f.session}\0${f.id}`));
  return app.requests.filter(outside(app.port)).filter((r) => !blocked.has(`${r.session}\0${r.id}`));
};
const settle = (ms) => new Promise((r) => setTimeout(r, ms));

/**
 * A page elsewhere a diagram frame could be sent to: it reports every message it is sent (`/got?…`), as a page that
 * took a frame's place would hope to receive the app's diagrams and the frame's token.
 */
const AWAY = `<!doctype html><script>addEventListener("message", (e) => { new Image().src = "/got?" + encodeURIComponent(String(JSON.stringify(e.data)).slice(0, 400)); }); new Image().src = "/alive";</script>`;

/** A server of the test's own: counts every request that reaches it, answering each with a one-pixel PNG (`/away…`, a page). */
async function tracker() {
  const hits = [];
  const png = Buffer.from(PNG, "base64");
  const server = createServer((req, res) => {
    hits.push(req.url);
    if (req.url.startsWith("/away")) {
      res.writeHead(200, { "content-type": "text/html" });
      return res.end(AWAY);
    }
    res.writeHead(200, { "content-type": "image/png", "access-control-allow-origin": "*" });
    res.end(png);
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  return { hits, port: server.address().port, close: () => new Promise((r) => server.close(r)) };
}

test("wiki pages in the app: pictures by project, diagrams drawn with nothing fetched, links, callouts and what links here", async (t) => {
  const app = await openApp({ signal: t.signal });
  const track = await tracker();
  try {
    const [project, other] = app.world.projects;
    assert.ok(project && other, "two projects");
    // The page's requests, and those of every frame in a process of its own (the diagram frame) and worker.
    await app.watchFrames();

    step("the network watch sees a request that leaves the app (so its silence below means something)");
    await app.run(`(new Image().src = 'http://example.invalid/control.png', true)`);
    await app.until(`new Promise((r) => setTimeout(() => r(true), 300))`);
    assert.ok(app.requests.some((r) => r.url === "http://example.invalid/control.png"), q(app.requests.slice(-5)));
    assert.equal(leftApp(app).filter((r) => r.url.includes("example.invalid")).length, 1, "a request not blocked by a policy counts as leaving");
    await app.run(`(new Image().src = 'http://127.0.0.1:${track.port}/control.png', true)`);
    await settle(500);
    assert.deepEqual(track.hits, ["/control.png"], "the test's own server counts what reaches it");
    track.hits.length = 0;
    app.requests.length = 0;

    step("a page's pictures: its own project's drawn, another's refused, every read sent with the page's project");
    const mine = upload(app.hub, project, PNG, "dot.png");
    const theirs = upload(app.hub, other, GIF, "dot.gif");
    write(app.hub, project, "pictures", "Pictures", [`![Mine](pill-wiki-asset://${mine})`, "", `![Theirs](pill-wiki-asset://${theirs})`, "", "![Remote](https://example.invalid/r.png)", "", "Done."].join("\n"));
    await app.until(`typeof __pillWords !== 'undefined'`);
    assert.equal(await app.run(`(__pillWords.resetImageCache(), __pillWords.watchWikiAssets())`), true);
    await open(app, project, "pictures", "Pictures");
    await app.until(`!!document.querySelector('.wk .wk-body .limg-i') && [...document.querySelectorAll('.wk .wk-body .limg-err .limg-err-n')].some((e) => e.textContent.trim() === 'Theirs')`, 20_000);
    const drawn = await app.run(`[...document.querySelectorAll('.wk .wk-body .limg-i')].map((i) => [i.getAttribute('alt'), i.getAttribute('src').slice(0, 5)])`);
    assert.deepEqual(drawn, [["Mine", "blob:"]]);
    const asked = await app.run(`window.__wikiAsked`);
    assert.ok(asked.length >= 2, q(asked));
    assert.ok(asked.every(([p]) => p === project), `every read names the page's project: ${q(asked)}`);
    assert.deepEqual(new Set(asked.map(([, a]) => a)), new Set([mine, theirs]));
    assert.equal(await app.run(`document.querySelectorAll('.wk .wk-body img[src*="example.invalid"]').length`), 0, "a remote picture is never an <img>");

    step("in a reply, a wiki's picture is dropped: no placeholder, no box saying it is unavailable");
    const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Reply pictures", harness: "claude-code" }).answer`);
    assert.equal(made.ok, true, q(made));
    const reply = await app.run(`(() => {
      const host = document.createElement('div');
      host.className = 'th wr-host';
      (document.querySelector('.pd') ?? document.body).append(host);
      window.__reply = __pillWords.mount(host, { text: ${q(`Here: ![Logo](pill-wiki-asset://${mine}) done`)}, thread: ${q(made.output.row.id)}, messageable: true });
      return new Promise((r) => setTimeout(() => r([host.querySelectorAll('[data-limg], .limg, .limg-x, .limg-err').length, host.textContent.includes('unavailable'), host.textContent.trim()]), 800));
    })()`);
    assert.deepEqual(reply.slice(0, 2), [0, false], q(reply));
    await app.run(`(window.__reply.stop(), document.querySelector('.wr-host').remove(), true)`);

    step("diagrams of every common kind drawn as pictures; a broken one shows its source");
    write(app.hub, project, "diagrams", "Diagrams", Object.values(DIAGRAMS).map(fence).join("\n\n"));
    app.requests.length = 0;
    await open(app, project, "diagrams", "Diagrams");
    await app.until(`(${states}).length === ${Object.keys(DIAGRAMS).length} && !(${states}).includes('wait')`, 60_000);
    const got = await app.run(states);
    assert.deepEqual(Object.fromEntries(Object.keys(DIAGRAMS).map((k, i) => [k, got[i]])), { ...Object.fromEntries(Object.keys(DIAGRAMS).map((k) => [k, "ok"])), broken: "no" });
    assert.equal(await app.run(`document.querySelectorAll('.wk .wk-body .wk-mmd')[0].querySelector('img').getAttribute('alt')`), "Release flow");
    assert.match(await app.run(`document.querySelector('.wk .wk-body .wk-mmd[data-state=no] .wk-blk-src')?.textContent ?? ''`), /A -->/);
    // Every picture is a `data:` SVG with nothing in it that loads, runs or links elsewhere; HTML labels stay off even
    // when a diagram asks for them.
    for (let i = 0; i < Object.keys(DIAGRAMS).length - 1; i++) {
      const svg = await app.run(svgAt(i));
      assert.ok(svg && svg.startsWith("<svg"), `${Object.keys(DIAGRAMS)[i]}: ${String(svg).slice(0, 80)}`);
      assert.doesNotMatch(svg, /<image|<foreignObject|<script|\son[a-z]+=|https?:\/\/(?!www\.w3\.org)/i, Object.keys(DIAGRAMS)[i]);
      // Its colours are its own: none waits on a variable the page would have to hold.
      assert.doesNotMatch(svg, /var\(--/, Object.keys(DIAGRAMS)[i]);
    }
    const linked = await app.run(svgAt(Object.keys(DIAGRAMS).indexOf("linked")));
    assert.match(linked, />Settings</);
    assert.doesNotMatch(linked, /href=|text-decoration|cursor=/, "a link's words, as plain words");
    // What the app puts right in a drawing (`diagramLook.ts`), in the picture it shows.
    const shown = async (kind, read) => app.run(`(() => { const d = new DOMParser().parseFromString(${svgAt(Object.keys(DIAGRAMS).indexOf(kind))}, 'image/svg+xml'); return (${read})(d); })()`);
    for (const kind of ["flowchart", "state", "er"]) {
      const labels = await shown(kind, `(d) => [...d.querySelectorAll('.edgeLabel > rect')].map((r) => [r.getAttribute('stroke'), Number(r.getAttribute('rx')) === Math.min(Number(r.getAttribute('height')) / 2, 13.2)])`);
      assert.ok(labels.length > 0, `${kind} has a line with words`);
      assert.ok(labels.every(([stroke, round]) => stroke === "none" && round), `${kind}: ${q(labels)}`);
    }
    const chart = await shown("xychart", `(d) => [d.querySelector('rect.background').getAttribute('fill'), [...d.querySelectorAll('[class^="line-plot"] > path')].map((p) => [p.getAttribute('stroke'), p.getAttribute('stroke-width'), p.getAttribute('d')])]`);
    assert.match(chart[0], /^#[0-9a-f]{6}$/i);
    assert.equal(chart[1].length, 2, "a line and its edge");
    assert.deepEqual(chart[1][0], [chart[0], "6", chart[1][1][2]], "the edge first, in the chart's ground, along the line");
    assert.equal(chart[1][1][1], "2.5");
    assert.notEqual(chart[1][1][0], chart[0]);
    const slices = await shown("pie", `(d) => [...d.querySelectorAll('path[fill]')].map((p) => p.getAttribute('fill').toLowerCase())`);
    assert.equal(slices.length, 14);
    assert.equal(new Set(slices).size, 6, `the app's six, over again: ${q(slices)}`);
    assert.deepEqual(slices.slice(6, 12), slices.slice(0, 6));

    assert.deepEqual(app.requests.filter(outside(app.port)), [], "drawing diagrams asked for nothing outside the app");
    assert.equal(await app.run(`__pillDiagram.frames()`), 1, "one diagram frame, reused");
    assert.deepEqual(await app.run(`__pillDiagram.blocked()`), [], "the frame's policy blocked nothing while ordinary diagrams drew");
    const frameAttrs = await app.run(`(() => { const f = document.querySelector('iframe.wk-mmd-frame'); return [f.getAttribute('sandbox'), f.getAttribute('aria-hidden'), f.tabIndex, getComputedStyle(f).visibility, f.getBoundingClientRect().width, __pillFrameDoc(f).includes(${q("default-src 'none'")}), (f.getAttribute('src') ?? '').startsWith('/sandbox/frame.html#'), f.hasAttribute('srcdoc')]; })()`);
    assert.deepEqual(frameAttrs, ["allow-scripts", "true", -1, "hidden", 1200, true, true, false]);
    // Only the frame's own two scripts run, by a nonce of its own: never `unsafe-inline`.
    const scripts = await app.run(`(() => { const d = __pillFrameDoc(document.querySelector('iframe.wk-mmd-frame')); const n = /script-src 'nonce-([0-9a-f]{32})'/.exec(d)?.[1]; return [/script-src [^;"]+/.exec(d)?.[0], (d.match(/<script\\b[^>]*>/g) || []).every((t) => t === '<script nonce="' + n + '">'), (d.match(/<script\\b/g) || []).length]; })()`);
    assert.match(scripts[0], /^script-src 'nonce-[0-9a-f]{32}'$/);
    assert.deepEqual(scripts.slice(1), [true, 2]);

    step("the frame is the boundary: a drawing that loads, put in its page, sends nothing out of the app; nor do Review 2's bypasses, drawn in it with no refusal first");
    const aimed = tracked(track.port);
    // Mermaid with pictures let into its drawings, and each drawing put in the page around it, as markup.
    const loads = `(async () => {
      const m = window.mermaid;
      m.initialize({ startOnLoad: false, securityLevel: 'strict', imageLabels: true });
      const out = [];
      for (const [i, src] of ${q(pictured(track.port))}.entries()) {
        const { svg } = await m.render('ctl' + i, src);
        const at = document.createElement('div');
        at.innerHTML = svg;
        document.body.append(at);
        out.push(/<image /.test(svg));
      }
      await new Promise((r) => setTimeout(r, 1500));
      return out;
    })()`;
    // The control: in a plain frame of the page (same origin, no policy) those do load, so the silence below is the
    // sandboxed frame's doing and not the drawings'. The bypasses that made Mermaid 12 fetch make this one fetch nothing.
    const control = await app.run(`(async () => {
      const js = await __pillDiagram.script();
      const f = document.createElement('iframe');
      f.style.cssText = 'position:fixed;left:-9999px;top:0;width:1200px;height:800px';
      f.srcdoc = '<!doctype html><body><' + 'script>' + js.replace(/<\\/(script)/gi, '<\\\\/$1') + '</' + 'script></body>';
      const loaded = new Promise((r) => (f.onload = r));
      document.body.append(f);
      await loaded;
      const m = f.contentWindow.mermaid;
      m.initialize({ startOnLoad: false, securityLevel: 'strict' });
      const bypasses = [];
      for (const [i, src] of ${q(Object.values(aimed))}.entries()) {
        try { await m.render('byp' + i, src); bypasses.push('drawn'); } catch { bypasses.push('not drawn'); }
      }
      await new Promise((r) => setTimeout(r, 1000));
      window.__control = f;
      return bypasses;
    })()`);
    assert.deepEqual(track.hits, [], `Mermaid itself fetches nothing: ${q(control)}`);
    const loaded = await app.run(`window.__control.contentWindow.eval(${q(loads)}).then((out) => (window.__control.remove(), out))`);
    console.log(`control (unsandboxed): ${q(control)}; drawings with a picture: ${q(loaded)}, reached the test's server: ${q(track.hits)}`);
    assert.deepEqual(loaded, [true, true], "each drawing holds its picture");
    assert.deepEqual([...new Set(track.hits)].sort(), ["/p4.png", "/p5.png"], "outside the frame, each loads");
    track.hits.length = 0;
    app.requests.length = 0;
    app.failures.length = 0;
    // Now the same in the app's own diagram frame.
    assert.deepEqual(await inDiagramFrame(app, loads), [true, true], "the same drawings, in the frame's page");
    const frameBlocked = await app.run(`__pillDiagram.blocked()`);
    console.log(`in the frame, its policy blocked: ${q(frameBlocked)}`);
    // The frame's own evidence: its policy blocked each where it was asked for.
    for (const file of ["/p4.png", "/p5.png"])
      assert.ok(frameBlocked.some((b) => b.startsWith("img-src ") && b.includes(`127.0.0.1:${track.port}${file}`)), `the frame's policy blocked ${file}: ${q(frameBlocked)}`);
    // And the bypasses, with no refusal first: the exact ones, and the same aimed at the server.
    const inFrame = {};
    for (const [k, src] of [...Object.entries(BYPASSES), ...Object.entries(aimed).map(([k, v]) => [`${k} (aimed)`, v])]) {
      assert.notEqual(await app.run(`__pillDiagram.refusal(${q(src)})`), null, `${k} is refused by the page too (defence in depth)`);
      const r = await app.run(`__pillDiagram.unguarded(${q(src)})`);
      inFrame[k] = r.ok ? "drawn" : `not drawn (${r.why})`;
      if (r.ok) assert.doesNotMatch(r.svg, /<image|example\.invalid|127\.0\.0\.1/, `${k}: cleaned`);
    }
    console.log(`the bypasses in the frame: ${q(inFrame)}`);
    await settle(1500);
    assert.deepEqual(track.hits, [], "not one request reached the test's server from the frame");
    assert.deepEqual(leftApp(app), [], "not one request left the app");
    assert.equal(leftApp(app).filter((r) => r.url.includes("example.invalid")).length, 0);
    assert.equal(await app.run(`__pillDiagram.frames()`), 1, "still the one frame");

    step("a diagram frame sent to another page is taken down at once: that page gets no diagram and no token, and the next diagram draws in a new frame");
    track.hits.length = 0;
    const away = `http://127.0.0.1:${track.port}/away.html`;
    assert.equal(await app.run(`(() => { const f = document.querySelector('iframe.wk-mmd-frame'); window.__leftFrame = f; f.setAttribute('src', ${q(away)}); return f.isConnected; })()`), true);
    await app.until(`!window.__leftFrame.isConnected`, 10_000);
    assert.equal(await app.run(`__pillDiagram.frames()`), 0, "taken down");
    assert.equal(await app.run(`window.__leftFrame.getAttribute('src')`), "about:blank", "its page emptied");
    const again = await app.run(`__pillDiagram.unguarded(${q(DIAGRAMS.flowchart)})`);
    assert.equal(again.ok, true, q(again).slice(0, 300));
    assert.equal(await app.run(`__pillDiagram.frames()`), 1, "one new frame");
    assert.equal(await app.run(`document.querySelector('iframe.wk-mmd-frame') !== window.__leftFrame`), true);
    // It is asked to vouch for as long as it lives (shell/frameGuard.ts, `watchUnload`), and does. Its asks alone carry a token.
    await app.run(`(() => { const post = MessagePort.prototype.postMessage; window.__vouches = 0; MessagePort.prototype.postMessage = function (m, ...rest) { if (m?.t === "vouch" && m.token) window.__vouches++; return Reflect.apply(post, this, [m, ...rest]); }; return true; })()`);
    await app.until(`window.__vouches >= 2`, 20_000);
    assert.equal(await app.run(`__pillDiagram.frames()`), 1, "asked again and again, and still there");
    await settle(1000);
    console.log(`the page the frame was sent to saw: ${q(track.hits)}`);
    assert.deepEqual(track.hits.filter((h) => h.startsWith("/got")), [], "the page it went to was sent no diagram and no token");
    assert.ok(track.hits.every((h) => /^\/(away\.html|alive)$/.test(h)), q(track.hits));
    track.hits.length = 0;

    step("a diagram that would fetch from elsewhere: never drawn, its source shown, and not one request leaves the app");
    app.requests.length = 0;
    write(app.hub, project, "fetching", "Fetching", Object.values(FETCHING).map(fence).join("\n\n") + "\n\n" + fence("graph TD; A-->B"));
    await open(app, project, "fetching", "Fetching");
    await app.until(`(${states}).length === ${Object.keys(FETCHING).length + 1} && !(${states}).includes('wait')`, 60_000);
    assert.deepEqual(await app.run(states), [...Object.keys(FETCHING).map(() => "no"), "ok"]);
    assert.match(await app.run(`document.querySelector('.wk .wk-body .wk-mmd[data-state=no] .wk-blk-src').textContent`), /example\.invalid\/p\.png/);
    await settle(1500);
    assert.deepEqual(app.requests.filter(outside(app.port)), [], "nothing fetched from elsewhere");
    assert.equal(app.requests.filter((r) => r.url.includes("example.invalid")).length, 0);
    assert.deepEqual(track.hits, []);

    step("the guard as the page runs it: a drawing cleaned of what loads, runs or links");
    const dirty = `<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 10 10"><style>@import url(https://x.invalid/a.css);.a{background:url(https://x.invalid/b.png);fill:url(#g)}.e{animation:dash 9s linear infinite}</style><image href="https://x.invalid/c.png"/><foreignObject><div>x</div></foreignObject><script>1</script><a xlink:href="https://x.invalid"><text onclick="1">t</text></a><use href="https://x.invalid/d.svg#a"/><use href="#ok"/><rect style="fill:url(https://x.invalid/e.png)" fill="url(https://x.invalid/f.png)"/><rect id="ok" fill="url(#g)"/><animate attributeName="x"/></svg>`;
    const clean = await app.run(`__pillDiagram.clean(${q(dirty)}, false)`);
    assert.doesNotMatch(clean, /x\.invalid|<image|<foreignObject|<script|onclick|@import/);
    assert.match(clean, /<use href="#ok"/);
    assert.match(clean, /fill="url\(#g\)"/);
    assert.match(clean, /<animate /, "motion kept when none is asked to stop");
    const still = await app.run(`__pillDiagram.clean(${q(dirty)}, true)`);
    assert.doesNotMatch(still, /<animate |animation:dash/);
    assert.match(still, /animation:none!important/);
    assert.equal(await app.run(`__pillDiagram.refusal(${q(FETCHING.picture)})`), "a picture");

    step("under reduced motion an animated edge is held still");
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
    await open(app, project, "rules", "Rules");
    await open(app, project, "diagrams", "Diagrams");
    const animatedAt = Object.keys(DIAGRAMS).indexOf("animated");
    await app.until(`document.querySelectorAll('.wk .wk-body .wk-mmd')[${animatedAt}]?.dataset.state === 'ok'`, 30_000);
    const animatedSvg = await app.until(`(() => { const t = ${svgAt(animatedAt)}; return !!t && t.includes('animation:none!important') && t; })()`, 20_000);
    assert.doesNotMatch(animatedSvg, /animation:\s*dash/);
    await app.send("Emulation.setEmulatedMedia", { features: [] });

    step("links: to a page there, to one not made yet (offered), a callout's title with a link");
    write(app.hub, project, "target", "Target", "# Target\n\nThe page others link to.");
    write(app.hub, project, "source", "Source", "Links to [[target]] and [[not-made-yet]].\n\n> [!TIP] See [[target]]\n> Body of the tip.");
    await open(app, project, "source", "Source");
    await app.until(`!!document.querySelector('.wk .wk-body a.wk-lnk[data-missing]') && !!document.querySelector('.wk .wk-body .wk-cot a.wk-lnk')`, 15_000);
    assert.equal(await app.run(`document.querySelector('.wk .wk-body a.wk-lnk[data-missing]').getAttribute('aria-description')`), "Doc not made yet. Opens a new doc");
    assert.equal(await app.run(`document.querySelector('.wk .wk-body a.wk-lnk[data-missing]').getAttribute('aria-disabled')`), null);
    assert.equal(await app.run(`document.querySelector('.wk .wk-body .wk-cot a.wk-lnk').textContent`), "Target");
    assert.equal(await app.run(`document.querySelector('.wk .wk-body .wk-co').getAttribute('aria-labelledby') !== null`), true);

    step("an old version: a link to a page not made yet is only words, with no plus and no tap");
    write(app.hub, project, "source", "Source", "Links to [[target]] and [[not-made-yet]].\n\n> [!TIP] See [[target]]\n> Body of the tip, again.");
    await open(app, project, "source", "Source");
    // History is under the page's More (UNIFIED_SPEC 7.9, "More").
    await more(app, "History");
    await app.until(`document.querySelectorAll('.wk .wk-rev').length >= 2`, 10_000);
    await app.run(`[...document.querySelectorAll('.wk .wk-rev')].at(-1).click()`);
    await app.until(`!!document.querySelector('.wk .wk-old a.wk-lnk[data-missing][aria-disabled=true]')`, 10_000);
    const old = await app.run(`(() => { const a = document.querySelector('.wk .wk-old a.wk-lnk[data-missing]'); const cs = getComputedStyle(a); return [a.getAttribute('aria-description'), a.tabIndex, cs.pointerEvents, getComputedStyle(a, '::after').content]; })()`);
    assert.deepEqual(old, ["Doc not made yet", -1, "none", "none"]);
    await more(app, "Hide history");
    await app.until(`!document.querySelector('.wk .wk-hist')`);

    step("what links here follows edits and archiving");
    await open(app, project, "target", "Target");
    const refs = `[...document.querySelectorAll('.wk .wk-bl .wk-bln')].map((e) => e.textContent)`;
    await app.until(`(${refs}).join('|') === 'Source'`, 15_000);
    write(app.hub, project, "source", "Source", "No links any more.");
    await app.until(`!document.querySelector('.wk .wk-bl')`, 15_000);
    write(app.hub, project, "source", "Source", "Back to [[target]].");
    await app.until(`(${refs}).join('|') === 'Source'`, 15_000);
    const archived = hubCmd(app.hub, "wiki.archive", { project, slug: "source" });
    assert.equal(archived.ok, true, q(archived));
    await app.until(`!document.querySelector('.wk .wk-bl')`, 15_000);

    step("a page written to stall the app is drawn at once");
    const nested = (() => {
      let t = "";
      for (let k = 1; t.length < 128 << 10; k++) t += `${"> ".repeat(k)}[!NOTE] level ${k}\n`;
      return t.slice(0, 128 << 10);
    })();
    const hostile = { brackets: "[".repeat(128 << 10), openers: "[a](".repeat(32 << 10), wiki: "[[a|".repeat(32 << 10), callouts: nested };
    // One draw's time holds the machine's own noise too: the nested callouts take about 450 ms and now and then 960 on a
    // busy one (job_01MAGBXSXQ3XK02DP5W0ZEA7GK), while a page that stalls the app does so every time. So a draw over the
    // limit is drawn again, twice at most, each a new page of its own words (nothing kept from the last), and the page
    // stalls only if none of the three is in time. The limit itself stays a second. No draw may take three, the first
    // least of all: what is kept warm for the next ones would hide a stall only it has.
    const TRIES = 3;
    const CEILING = 3000;
    for (const [slug, body] of Object.entries(hostile)) {
      const took = [];
      while (took.length < TRIES && !(took.at(-1) < 1000)) {
        const again = took.length ? `-${took.length + 1}` : "";
        const title = `Hostile ${slug}${again}`;
        // Through the app's own line: a 128 KiB body is longer than one command-line argument may be (`E2BIG`).
        const w = await app.run(`__pill.the().send("wiki.write", ${q({ project, slug: `hostile-${slug}${again}`, title, summary: "A page written to stall the app", body: again ? body.slice(0, -again.length) + again : body, expected_version: 0, change_summary: "New page" })}).answer`);
        assert.equal(w?.ok, true, q(w).slice(0, 300));
        const t0 = Date.now();
        await open(app, project, `hostile-${slug}${again}`, title);
        // Its longest words (a callout's title is words of its own, drawn first).
        await app.until(`Math.max(0, ...[...document.querySelectorAll('.wk .wk-body .wk-md')].map((e) => e.textContent.length)) > 1000`, 20_000);
        took.push(Date.now() - t0);
        console.log(`hostile ${slug}${again}: drawn in ${took.at(-1)} ms`);
        assert.ok(took.at(-1) < CEILING, `${slug}${again}: drawn in ${took.at(-1)} ms, over ${CEILING} (all: ${took.join(", ")})`);
        // Still answering at once, whichever draw it is.
        const t1 = Date.now();
        await app.run(`1`);
        assert.ok(Date.now() - t1 < 1000);
      }
      assert.ok(took.at(-1) < 1000, `${slug}: ${took.join(", ")} ms, over a second every time`);
    }
    // Nested callouts: cut out four deep, the rest one quote.
    await open(app, project, "hostile-callouts", "Hostile callouts");
    assert.equal(await app.run(`document.querySelectorAll('.wk .wk-body .wk-co').length`), 4);

    step("hostile headings: a thousand, repeated, long, markup-shaped, drawn at once and each in On this doc by its own anchor");
    const headings = [
      ...Array.from({ length: 1000 }, (_, i) => (i % 4 === 0 ? "## Same" : i % 4 === 1 ? `### Part ${i}` : `## Part ${i}`)),
      `## ${"#".repeat(200)} hashes`,
      `## <img src=x onerror="window.__pwned = 1"> markup`,
      `## [[not-a-page|${"[".repeat(5000)}`,
      `## ${"Long heading words ".repeat(2000).trim()}`,
      "### `code` and **bold** _em_",
      `${"#".repeat(7)} seven hashes is no heading`,
      "#".repeat(16 << 10),
    ].join("\n\n");
    {
      const w = await app.run(`__pill.the().send("wiki.write", ${q({ project, slug: "hostile-headings", title: "Hostile headings", summary: "A page written to stall the app", body: headings, expected_version: 0, change_summary: "New page" })}).answer`);
      assert.equal(w?.ok, true, q(w).slice(0, 300));
      const t0 = Date.now();
      await open(app, project, "hostile-headings", "Hostile headings");
      await app.until(`document.querySelectorAll('.wk .wk-body .wk-md :is(h2,h3)').length >= 1005`, 20_000);
      const ms = Date.now() - t0;
      console.log(`hostile headings: drawn in ${ms} ms`);
      assert.ok(ms < 1000, `headings: ${ms} ms`);
      const t1 = Date.now();
      await app.run(`1`);
      assert.ok(Date.now() - t1 < 1000, "still answering at once");
      // Words, never markup: no picture made from a heading, nothing it carried run.
      assert.deepEqual(await app.run(`[typeof window.__pwned, document.querySelectorAll('.wk .wk-body img[src="x"]').length]`), ["undefined", 0]);
      // Every heading has an anchor of its own, a repeated one numbered; seven hashes is no heading.
      const anchors = await app.until(`(() => { const a = [...document.querySelectorAll('.wk .wk-body .wk-md :is(h1,h2,h3,h4,h5,h6)')].map((h) => h.dataset.anchor ?? ''); return a.length >= 1005 && a.every(Boolean) && a; })()`, 10_000);
      assert.equal(new Set(anchors).size, anchors.length, "no two headings share an anchor");
      assert.equal(await app.run(`[...document.querySelectorAll('.wk .wk-body .wk-md :is(h1,h2,h3,h4,h5,h6)')].some((h) => h.textContent.includes('seven hashes'))`), false);
      // At 1440 "On this doc" is a menu in the bar (Wiki 5): one item a heading, the last "Same" taken to its heading.
      await app.until(`!!document.querySelector('.wk .wk-bar .wk-toc-m')`, 10_000);
      const t2 = Date.now();
      await app.run(`document.querySelector('.wk .wk-bar .wk-toc-m').click()`);
      const n = await app.until(`document.querySelectorAll('.u-menu .u-menu-i').length`, 10_000);
      console.log(`hostile headings: On this doc opened in ${Date.now() - t2} ms with ${n} items`);
      assert.ok(Date.now() - t2 < 3000, "On this doc opens in time");
      assert.equal(n, anchors.length, "one item a heading");
      const sames = await app.run(`[...document.querySelectorAll('.u-menu .u-menu-i')].filter((m) => m.textContent.trim() === 'Same').length`);
      assert.equal(sames, 250);
      await app.run(`[...document.querySelectorAll('.u-menu .u-menu-i')].filter((m) => m.textContent.trim() === 'Same').at(-1).click()`);
      await app.until(`!document.querySelector('.u-menu .u-menu-i') && document.activeElement?.matches('.wk .wk-body .wk-md h2') && document.activeElement.textContent === 'Same'`, 10_000);
      // Scrolled there (smoothly, so given its moment), the heading in the pane's view.
      const at = await app
        .until(`(() => { const h = document.activeElement, p = document.querySelector('.wk .wk-pane'); const a = h.getBoundingClientRect(), b = p.getBoundingClientRect(); const seen = a.top >= b.top - 1 && a.top < b.bottom; return seen && { anchor: h.dataset.anchor, seen }; })()`, 10_000)
        .catch(() => app.run(`(() => { const h = document.activeElement, p = document.querySelector('.wk .wk-pane'); const a = h.getBoundingClientRect(), b = p.getBoundingClientRect(); return { anchor: h.dataset.anchor, seen: false, top: a.top, pane: [b.top, b.bottom], scrolled: p.scrollTop }; })()`));
      assert.equal(at.anchor, [...anchors].reverse().find((a) => a === "same" || /^same-\d+$/.test(a)), q(at));
      assert.equal(at.seen, true, q(at));
      assert.equal(await app.run(`document.documentElement.scrollWidth <= innerWidth`), true, "nothing wider than the window");
    }

    step("a list nested three hundred deep, drawn at once, every level's words kept, nothing wider than the window");
    const deepList = Array.from({ length: 300 }, (_, k) => `${"  ".repeat(k)}- level ${k + 1}`).join("\n");
    {
      const w = await app.run(`__pill.the().send("wiki.write", ${q({ project, slug: "hostile-list", title: "Hostile list", summary: "A page written to stall the app", body: deepList, expected_version: 0, change_summary: "New page" })}).answer`);
      assert.equal(w?.ok, true, q(w).slice(0, 300));
      const t0 = Date.now();
      await open(app, project, "hostile-list", "Hostile list");
      const titled = Date.now() - t0;
      await app.until(`(document.querySelector('.wk .wk-body .wk-md')?.textContent ?? '').includes('level 300')`, 20_000);
      const ms = Date.now() - t0;
      const depth = await app.run(`(() => { let d = 0; for (let e = [...document.querySelectorAll('.wk .wk-body .wk-md li')].at(-1); e; e = e.parentElement?.closest('.wk-md li')) d++; return d; })()`);
      console.log(`hostile list: titled in ${titled} ms, drawn in ${ms} ms, ${depth} levels drawn`);
      assert.ok(ms < 1000, `list: ${ms} ms (its title in ${titled} ms; ${depth} levels drawn)`);
      const t1 = Date.now();
      await app.run(`1`);
      assert.ok(Date.now() - t1 < 1000, "still answering at once");
      const drawn = await app.run(`(() => { const t = document.querySelector('.wk .wk-body .wk-md').textContent; const p = document.querySelector('.wk .wk-pane'); return { levels: [1, 150, 300].every((k) => t.includes('level ' + k)), page: document.documentElement.scrollWidth - innerWidth, pane: p.scrollWidth - p.clientWidth }; })()`);
      console.log(`hostile list: ${q(drawn)}`);
      assert.equal(drawn.levels, true, "every level's words kept");
      assert.ok(drawn.page <= 0, `nothing wider than the window: ${q(drawn)}`);
      assert.ok(drawn.pane <= 1, `nothing wider than the page's pane: ${q(drawn)}`);
    }
  } finally {
    await app.close();
    await track.close();
  }
});

test("diagrams under the static host's headers: drawn with no policy violation and no eval", async (t) => {
  const app = await openApp({ pages: true, signal: t.signal });
  try {
    const WATCH = `window.__csp = []; document.addEventListener('securitypolicyviolation', (e) => window.__csp.push(e.effectiveDirective + ' ' + e.blockedURI + ' ' + (e.sourceFile || '') + ':' + e.lineNumber));`;
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: WATCH });
    await app.send("Page.navigate", { url: `http://localhost:${app.port}/` });
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
    const csp = await app.run(`fetch('/').then((r) => r.headers.get('content-security-policy'))`);
    assert.match(csp, /img-src/);
    assert.doesNotMatch(csp, /'unsafe-eval'/);
    const project = app.world.projects[0];
    const ok = Object.fromEntries(Object.entries(DIAGRAMS).filter(([k]) => k !== "broken"));
    write(app.hub, project, "diagrams", "Diagrams", Object.values(ok).map(fence).join("\n\n"));
    await open(app, project, "diagrams", "Diagrams");
    await app.until(`(${states}).length === ${Object.keys(ok).length} && !(${states}).includes('wait')`, 60_000);
    const got = await app.run(states);
    assert.deepEqual(Object.fromEntries(Object.keys(ok).map((k, i) => [k, got[i]])), Object.fromEntries(Object.keys(ok).map((k) => [k, "ok"])));
    await settle(1000);
    assert.deepEqual(await app.run(`window.__csp`), [], "no CSP violation in the page while drawing");
    assert.deepEqual(await app.run(`__pillDiagram.blocked()`), [], "no CSP violation in the diagram frame while drawing");
  } finally {
    await app.close();
  }
});
