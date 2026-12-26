// A new Home thread whose first message the hub refuses, in the app against a real hub: one carrying a reference the
// thread may not read (a sealed project's thread) leaves the draft whole where it was written, its chip in place, says
// why in plain words (never an id), and leaves no empty "New thread" behind.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
const step = (what) => console.log(`step: ${what}`);
const J = JSON.stringify;
const RAW_ID = /\b[a-z]{2,8}_[0-9A-HJKMNP-TV-Z]{26}\b/;

const type = (text) => `(() => { const t = document.querySelector('#msg'); t.focus(); t.value = ${J(text)}; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
const why = `(document.querySelector('.cmp .cmpw[data-refused]')?.textContent.trim() ?? '')`;
const onNew = `document.querySelector('#nt-t')?.textContent === "New thread" && !!document.querySelector('#msg')`;

test("a new thread's refused first message leaves its draft whole, says why, and no empty thread", async (t) => {
  const app = await openApp({ signal: t.signal });
  try {
    assert.equal(cmd(app.hub, "compartment.create", { name: "Vault", sealed: true }).ok, true);
    const compartment = rows(app.hub, "compartment").find((c) => c.name === "Vault").id;
    const project = madeId(cmd(app.hub, "project.create", { name: "Vault work" }));
    assert.equal(cmd(app.hub, "project.set_compartment", { project, compartment }).ok, true);
    const sealed = madeId(cmd(app.hub, "thread.create", { title: "Audit", project }));
    assert.ok(sealed, "a sealed project's thread");
    const homeThreads = () => rows(app.hub, "thread").filter((t) => !t.project).map((t) => t.id);
    const before = new Set(homeThreads());

    step("a reference the new Home thread may not read: refused, the draft stays with its chip, why in plain words");
    await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
    await app.until(onNew, 20_000);
    const words = `Look at [[pill:ref:thread:${sealed}]] please`;
    await app.run(type(words));
    await app.until(`document.querySelectorAll('#msg .ich').length === 1`);
    await app.run(`document.querySelector('.comp').requestSubmit(); true`);
    const said = await app.until(`(() => { const w = ${why}; return w || false; })()`, 20_000);
    assert.equal(said, "This thread can’t access that conversation");
    assert.ok(!RAW_ID.test(said), said);
    assert.equal(await app.run(onNew), true, "still on the new thread's composer");
    assert.equal(await app.run(`document.querySelectorAll('#msg .ich').length`), 1, "the chip stays");
    assert.equal(await app.run(`document.querySelector('#msg').value`), words, "the words stay in the box");
    assert.equal(await app.run(`localStorage.getItem('pill:draft:new:home')`), words, "the draft stays whole");
    // The thread made for it goes: nothing new is left in Home.
    let left = [];
    for (let i = 0; i < 50; i++) {
      left = homeThreads().filter((id) => !before.has(id));
      if (!left.length) break;
      await new Promise((r) => setTimeout(r, 200));
    }
    assert.deepEqual(left, [], "an empty thread was left behind");
  } finally {
    await app.close();
  }
});
