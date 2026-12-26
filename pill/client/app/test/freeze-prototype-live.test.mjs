// The app on a hub with `Object.prototype` frozen, as the desktop app's web view has it (`"freezePrototype": true` in
// pill/desktop/tauri.conf.json), used rather than only loaded (freeze-prototype-chunks.test.mjs): code in a reply is
// coloured, a file and a diff are drawn, the Terminal opens a shell and runs a line. None of it throws, and "Update
// ready" is offered for a chunk that is gone, never for one that throws.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { cmd, liveNode, missing, withHubEnv } from "./integrations-live-node.mjs";
import { named, sees, typeLine, until } from "./terminal-page.mjs";

const J = JSON.stringify;
const why = missing();
const CODE = 'class Gate {\n  constructor() {\n    this.open = true; // toString, valueOf\n  }\n}\n';
const OFFER = `!!document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update]')`;

test("code, a diff and the Terminal work with Object.prototype frozen, and no update is offered", { skip: why || false, timeout: 180_000 }, async (t) => {
  const app = await withHubEnv({ PILL_HUB_FEATURES: "terminal" }, () => openApp({ listen: true, webgl: true, signal: t.signal }));
  let node;
  try {
    node = await liveNode(app);
    assert.notEqual(cmd(app.hub, "node.remote_commands_configure", { node: node.id, enabled: true })?.ok, false);
    // From here every document is frozen before its first script; what the page said before is not this test's.
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: `Object.freeze(Object.prototype); window.__preload = []; window.addEventListener("vite:preloadError", (e) => window.__preload.push(String(e.payload)), true);` });
    app.said.length = 0;
    await app.send("Page.reload");
    await app.until(`Object.isFrozen(Object.prototype) && typeof __pill !== 'undefined' && typeof __pillWords !== 'undefined' && typeof __pillCode !== 'undefined' && !!document.querySelector('.col')`, 30_000);

    await app.run(`(() => {
      const host = document.createElement('div');
      host.className = 'th fz-host';
      host.style.cssText = 'position:fixed;inset:0;overflow:auto;z-index:50;background:var(--ground)';
      const [words, file, diff] = [0, 1, 2].map(() => host.appendChild(document.createElement('div')));
      document.body.append(host);
      window.__stops = [__pillWords.mount(words, { text: ${J("```js\n" + CODE + "```")} }).stop, __pillCode.code(file, 'gate.js', ${J(CODE)}), __pillCode.diff(diff, 'gate.js', ${J(CODE)}, ${J(CODE.replace("true", "false"))})];
      return true;
    })()`);
    await app.until(`!!document.querySelector(".fz-host [data-markdown='code-block'] pre span[style]")`, 20_000);
    const drawn = `[...document.querySelectorAll('.fz-host diffs-container')].map((d) => d.shadowRoot?.querySelectorAll('[data-line] span[style]').length ?? 0)`;
    await app.until(`(() => { const n = ${drawn}; return n.length === 2 && n.every((x) => x > 0); })()`, 20_000).catch(async (e) => assert.fail(`${e.message}: coloured spans ${J(await app.run(drawn))}`));
    await app.run(`(window.__stops.forEach((s) => s()), document.querySelector('.fz-host').remove(), true)`);

    await app.run(`__pill.go({ project: null, screen: { kind: "terminal", node: ${J(node.id)}, cwd: "/tmp" } })`);
    assert.ok(await until(() => named(app), 30_000), "a session of its own");
    await typeLine(app, "echo FROZEN_$((40 + 2))");
    await sees(app, /FROZEN_42/);

    assert.deepEqual(await app.run(`window.__preload`), []);
    assert.equal(await app.run(OFFER), false, "no update is offered");
    assert.deepEqual(app.said.filter((s) => /read.?only property/i.test(s.text)).map((s) => s.text), []);

    // Words typed and not kept: where a chunk that is gone is offered, never reloaded into.
    await app.run(`(() => { __pill.go({ project: null, screen: { kind: "none" } }); const i = document.createElement('input'); i.type = 'text'; document.body.append(i); i.focus(); i.value = 'half a thought'; i.dispatchEvent(new Event('input', { bubbles: true })); window.__same = true; return true; })()`);
    const fails = (message) => app.run(`(() => { const e = new Event('vite:preloadError', { cancelable: true }); e.payload = new TypeError(${J(message)}); window.dispatchEvent(e); return true; })()`);
    await fails("Attempted to assign to readonly property.");
    await new Promise((r) => setTimeout(r, 1_500));
    assert.equal(await app.run(OFFER), false, "a chunk that throws is no update");
    await fails("Importing a module script failed.");
    await app.until(OFFER, 10_000);
    assert.equal(await app.run(`window.__same`), true, "no reload");
  } finally {
    await node?.stop?.();
    await app.close();
  }
});
