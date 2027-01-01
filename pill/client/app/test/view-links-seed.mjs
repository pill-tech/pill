// The View the web page runs press in (view-links-browser.test.mjs, view-links-shots.mjs): a list of links, each a
// button, that says what it was told; and how a run opens it and presses in it as a person does.

import { evalInSession } from "./browser.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

export const LINK = "https://github.com/pill-tech/pill/pull/203/files?diff=split&w=1#diff-view-links";
/** As long as an address may be, on a host long enough to hide what it is if it were cut. */
export const LONG_LINK = (() => {
  const head = `https://github.com.${"accounts-and-settings.".repeat(8)}example/login/oauth?state=`;
  return head + "k3".repeat(1000).slice(0, 2000 - head.length);
})();

/** `more`: rows of its own, `[id, name, address]`. `before`: a script run before the View's own. */
export function linksHtml({ word = "First", more = [], before = "" } = {}) {
  const rows = [["go", "Fix the menu's anchor", LINK], ["three", "Three at once", LINK], ["long", "A long address", LONG_LINK], ["http", "Plain http", "http:" + "//github.com/"], ["script", "A script", "javascript:alert(1)"], ["creds", "A password", "https:" + "//me:secret@github.com/"], ...more];
  return `<main class="u-page"><h2>Pull requests</h2><p>${word}</p><ul class="lk">${rows.map(([id, name]) => `<li class="u-row"><span>${name}</span><button type="button" class="u-btn" id="${id}">Open</button></li>`).join("")}</ul></main>
<style>.lk{list-style:none;margin:0;padding:0}.lk .u-row{display:flex;justify-content:space-between;align-items:center;gap:12px;padding:8px 0;border-bottom:1px solid var(--u-rule)}</style>
${before && `<script>${before}</script>`}
<script>
const URLS = ${J(Object.fromEntries(rows.map(([id, , url]) => [id, url])))};
const tell = (v) => { document.body.dataset.said = v; };
window.go = (id = "go") => { delete document.body.dataset.said; return pill.open({ kind: "url", id: URLS[id] }).then((v) => tell(v ? "yes" : "not opened"), (e) => tell("no: " + e.message)); };
for (const b of document.querySelectorAll(".lk button")) b.addEventListener("click", () => { if (b.id === "three") { window.go(); window.go(); } window.go(b.id); });
pill.ready();
window.go();
</script>`;
}

/** Opens the View and waits for its page (the version that says `word`), drawn and ready. */
export async function openLinks(app, project, slug, word = null) {
  await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
  await sleep(300);
  await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "view", slug: ${J(slug)} } }), true)`);
  await app.until(`(() => { const f = document.querySelector('.vw-stage[data-state=ready] .vw-canvas > iframe'); return !!f && ${word ? `__pillFrameDoc(f).includes('<p>${word}</p>')` : "true"}; })()`, 30_000);
  await sleep(300);
  app.inFrame = (expression) => inFrame(app, expression);
}

/** Evaluates in the View's own document: its own target when Chrome runs it apart, else an isolated world of the frame. */
export async function inFrame(app, expression) {
  const { targetInfos } = await app.cdp("Target.getTargets", {});
  const t = targetInfos.filter((x) => x.type === "iframe").at(-1);
  if (t) {
    const { sessionId } = await app.cdp("Target.attachToTarget", { targetId: t.targetId, flatten: true });
    return evalInSession(app.cdp, sessionId, expression);
  }
  const kid = (await app.send("Page.getFrameTree", {})).frameTree.childFrames?.at(-1)?.frame;
  if (!kid) throw new Error("no frame for the View");
  const { executionContextId } = await app.send("Page.createIsolatedWorld", { frameId: kid.id, worldName: "links-test" });
  // The isolated world's: evaluated, held and polled there (contextId), on the app's own session (app.send's).
  return evalInSession((m, p) => app.send(m, p), undefined, expression, { contextId: executionContextId });
}

/** Presses one of the View's buttons: with a mouse, a finger (`tap`), or Enter on the one that has the focus (`key`). */
export async function pressLink(app, id, how = "mouse") {
  await app.inFrame("(delete document.body.dataset.said, true)");
  if (how === "key") {
    for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, ...(type === "keyDown" ? { text: "\r" } : {}) });
    return;
  }
  const f = await app.run("(() => { const r = document.querySelector('.vw-canvas > iframe').getBoundingClientRect(); return { x: r.x, y: r.y }; })()");
  const b = await app.inFrame(`(() => { const r = document.getElementById(${J(id)}).getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()`);
  const at = { x: f.x + b.x, y: f.y + b.y };
  if (how === "tap") {
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ ...at, id: 1 }] });
    return void (await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] }));
  }
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at, button: "left", clickCount: type === "mouseMoved" ? 0 : 1 });
}
