// A mini-app card under the real policies (R1 P1-1, PC-3 Step 4): the app as Cloudflare Pages serves app.pill.link
// (`--pages`: dist/_headers, the app's own `APP_CSP` and the sandbox host page's `SANDBOX_FRAME_CSP`), at localhost so
// the hub answers. The card's page is the hub's own bridge (`BRIDGE`, read from crates/hub/src/cards/app.rs) and a
// button: drawn in the app's sandbox host page (never srcdoc, whose page would take the app's policy and run no
// inline script on any surface), its height told up and its press reaching `cards.action`, with no policy violation
// in the app's page.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const J = JSON.stringify;
const APP_RS = readFileSync(resolve(here, "../../../crates/hub/src/cards/app.rs"), "utf8");
const BRIDGE = /pub const BRIDGE: &str = r#"([\s\S]*?)"#;/.exec(APP_RS)?.[1];
// The policy the hub puts first in every card page (`cards::app::PAGE_POLICY`), for a host page served with no headers.
const POLICY = /pub const PAGE_POLICY: &str = r#"([\s\S]*?)"#;/.exec(APP_RS)?.[1];
const ID = "crd_01JDPC4000000000000000CSP1";

const PAGE = `<!doctype html><html><head>${POLICY}${BRIDGE}<style>body{margin:0;font:15px system-ui}#z{position:fixed;left:0;top:0;width:100%;height:60px}main{padding:70px 14px 0}</style></head><body><button id="z" type="button">Zuma</button><main><p>Where for lunch?</p><div style="height:520px"></div></main><script>document.getElementById('z').onclick=function(){fetch('action',{method:'POST',body:JSON.stringify({choice:'Zuma'})})}</script></body></html>`;

test("a mini-app runs under the app's and the sandbox frame's own policies: drawn by the host page, sized by its page, its press reaching the hub", async (t) => {
  assert.ok(BRIDGE && BRIDGE.includes('pillCard:"action"'), "the hub's bridge is read from its source");
  const app = await openApp({ pages: true, width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const WATCH = `window.__csp = []; document.addEventListener('securitypolicyviolation', (e) => window.__csp.push(e.effectiveDirective + ' ' + e.blockedURI));`;
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: WATCH });
    await app.send("Page.navigate", { url: `http://localhost:${app.port}/` });
    await app.until(`typeof __pill !== 'undefined' && !!__pill.inApp && !!document.querySelector('.col')`, 30_000);
    const policies = await app.run(`Promise.all([fetch('/').then((r) => r.headers.get('content-security-policy')), fetch('/sandbox/frame.html').then((r) => r.headers.get('content-security-policy'))])`);
    assert.doesNotMatch(policies[0] ?? "", /script-src[^;]*'unsafe-inline'/, `the app's own policy runs no inline script: ${policies[0]}`);
    assert.match(policies[1] ?? "", /script-src 'unsafe-inline'/, `the host page's runs it: ${policies[1]}`);

    const view = { id: ID, url: null, version: 1, project: null, thread: "thr_stand_in", kind: "interactive_html", subkind: null, title: "Lunch poll", visibility: "in_app_only", og_mode: "rich", password: false, status: "active", created_at: 1, updated_at: 1, expires_at: null, revoked_at: null };
    await app.run(`__pill.inApp.cards(${J({ cards: [{ card: view, content: { kind: "interactive_html", title: "Lunch poll", caption: "", subcaption: "", summary: "", page: PAGE } }] })})`);
    await app.run(`__pill.inApp.standIn(${J({ feed: { thread: "thr_stand_in", messages: [{ message_id: "m1", side: "in", text: "", at: Date.now(), card: { id: ID, title: "Lunch poll", view } }] } })})`);
    await app.run(`__pill.go({ project: null, screen: { kind: "in-app" } })`);
    const FRAME = `document.querySelector('[data-card="${ID}"] iframe')`;
    await app.until(`!!${FRAME}`, 20_000);
    const attrs = await app.run(`({ src: ${FRAME}.getAttribute('src'), srcdoc: ${FRAME}.hasAttribute('srcdoc'), sandbox: ${FRAME}.getAttribute('sandbox') })`);
    assert.match(attrs.src, /^\/sandbox\/frame\.html#[0-9a-f]{24,64}$/);
    assert.equal(attrs.srcdoc, false);
    assert.equal(attrs.sandbox, "allow-scripts allow-forms");
    // The page is taller than a bubble: its height told up by the bridge (so it ran) brings the bubble to its most.
    await app.until(`document.querySelector('[data-card="${ID}"] .iac-frame').getBoundingClientRect().height >= 319`, 20_000);
    await app.until(`document.querySelector('[data-card="${ID}"] .iac-frame').classList.contains('is-cut')`, 5_000);

    await app.run(`${FRAME}.scrollIntoView({ block: 'center' }); true`);
    await new Promise((r) => setTimeout(r, 400));
    const r = await app.run(`(() => { const b = ${FRAME}.getBoundingClientRect(); return { x: b.x + b.width / 2, y: b.y + 30 }; })()`);
    for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: r.x, y: r.y, button: "left", clickCount: 1 });
    let actions = [];
    for (let i = 0; i < 40 && !actions.length; i++) {
      await new Promise((res) => setTimeout(res, 250));
      actions = await app.run(`__pill.inApp.cardActions()`);
    }
    assert.deepEqual(actions, [{ card: ID, payload: { choice: "Zuma" } }], "the press reached the hub's stand-in");
    assert.deepEqual(await app.run(`window.__csp`), [], "no policy violation in the app's page");
  } finally {
    await app.close();
  }
});

// Review 2 P1: the iOS, iPad and Android apps serve the sandbox host page from their bundle with no headers, so a card's
// page holds itself to the frame's policy (`PAGE_POLICY`, first in its head). The default demo sends no policy at all
// (as the mobile shells): a card with the hub's head can reach nothing outside its frame (a picture from a server, a
// fetch), while the same page without that head reaches both (so the check is no vacuous one). And a re-read that brings
// the same page (another version of the card) keeps its frame running: same channel, no reload.
test("a card's page holds itself to the frame's policy where no header gives it (the mobile apps), and keeps its frame across re-reads", async (t) => {
  assert.ok(POLICY && POLICY.includes("connect-src 'none'") && POLICY.includes("default-src 'none'"), "the hub's page policy is read from its source");
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await app.send("Page.navigate", { url: `http://localhost:${app.port}/` });
    await app.until(`typeof __pill !== 'undefined' && !!__pill.inApp && !!document.querySelector('.col')`, 30_000);
    const policies = await app.run(`fetch('/sandbox/frame.html').then((r) => r.headers.get('content-security-policy'))`);
    assert.equal(policies, null, "the host page comes with no policy here, as from the mobile apps' bundle");

    const remote = `http://localhost:${app.port}/icon-192.png`;
    const probe = (head) =>
      `<!doctype html><html><head>${head}</head><body><p>probe</p><script>(function(){var out={v:[]},n=0;` +
      `document.addEventListener('securitypolicyviolation',function(e){out.v.push(e.effectiveDirective)});` +
      `function done(){if(++n===2)setTimeout(function(){fetch('action',{method:'POST',body:JSON.stringify(out)})},50)}` +
      `var i=new Image();i.onload=function(){out.img='loaded';done()};i.onerror=function(){out.img='refused';done()};i.src=${JSON.stringify(remote)};` +
      `fetch(${JSON.stringify(remote)},{mode:'no-cors'}).then(function(){out.fetch='reached'},function(){out.fetch='refused'}).then(done);` +
      `})()</script></body></html>`;
    const GUARDED = "crd_01JDPC4000000000000000CSP2";
    const BARE = "crd_01JDPC4000000000000000CSP3";
    const view = (id, version) => ({ id, url: null, version, project: null, thread: "thr_stand_in", kind: "interactive_html", subkind: null, title: id === GUARDED ? "Guarded" : "Bare", visibility: "in_app_only", og_mode: "rich", password: false, status: "active", created_at: 1, updated_at: version, expires_at: null, revoked_at: null });
    const content = (id) => ({ kind: "interactive_html", title: id, caption: "", subcaption: "", summary: "", page: probe(id === GUARDED ? `${POLICY}${BRIDGE}` : BRIDGE) });
    const draw = async (version) => {
      await app.run(`__pill.inApp.cards(${J({ cards: [GUARDED, BARE].map((id) => ({ card: view(id, version), content: content(id) })) })})`);
      await app.run(`__pill.inApp.standIn(${J({ feed: { thread: "thr_stand_in", messages: [GUARDED, BARE].map((id, i) => ({ message_id: `m${i}`, side: "in", text: "", at: Date.now() + i, card: { id, title: id, view: view(id, version) } })) } })})`);
    };
    await draw(1);
    await app.run(`__pill.go({ project: null, screen: { kind: "in-app" } })`);
    const FRAME = (id) => `document.querySelector('[data-card="${id}"] iframe')`;
    await app.until(`!!${FRAME(GUARDED)} && !!${FRAME(BARE)}`, 20_000);
    await app.run(`${FRAME(GUARDED)}.scrollIntoView({ block: 'center' }); ${FRAME(BARE)}.scrollIntoView({ block: 'center' }); true`);
    let actions = [];
    for (let i = 0; i < 60 && actions.length < 2; i++) {
      await new Promise((res) => setTimeout(res, 250));
      actions = await app.run(`__pill.inApp.cardActions()`);
    }
    const said = Object.fromEntries(actions.map((a) => [a.card, a.payload]));
    assert.ok(said[BARE], `the bare page said: ${J(actions)}`);
    assert.deepEqual([said[BARE].img, said[BARE].fetch], ["loaded", "reached"], "with no policy anywhere a page reaches out (the check is real)");
    assert.ok(said[GUARDED], `the guarded page said: ${J(actions)}`);
    assert.deepEqual([said[GUARDED].img, said[GUARDED].fetch], ["refused", "refused"], `the hub's head refuses both: ${J(said[GUARDED])}`);
    assert.ok(said[GUARDED].v.includes("img-src") && said[GUARDED].v.includes("connect-src"), `by its own policy: ${J(said[GUARDED].v)}`);

    // R2 M3: another version of the card with the same page keeps the frame (and whatever the mini-app holds).
    const before = await app.run(`${FRAME(GUARDED)}.getAttribute('src')`);
    await draw(2);
    await new Promise((res) => setTimeout(res, 1500));
    assert.equal(await app.run(`${FRAME(GUARDED)}.getAttribute('src')`), before, "same page, same frame and channel");
  } finally {
    await app.close();
  }
});
