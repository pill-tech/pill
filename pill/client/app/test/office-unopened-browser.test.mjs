// Office files that never open, in the built app (Review 1 of itm_01MAGNXNBSE6D09F8VR7CNE5D0, Minor 1 to 4): locked with
// a password (whole, or its sheets alone), something else under an Office name, a good workbook past the engine's limits,
// and nothing the engine can read. Each shows one card in the editor's place, what is wrong and the way back in, with no
// View only or tools beside it, on a desktop, a phone and a thread's card. It tells the person to upload a revised file
// exactly where More offers that (Delta Review 2, Minor 1): never for an older version, in Compare, for a file in
// a machine's folder or on a card. A signed workbook still opens, View only, and says so.

import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, hubRead, registerKept, rows, VERSIONS, uploadKept, workbook } from "./deliverables-seed.mjs";
import * as Files from "./office-unopened-files.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const XLSX = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
const DOCX = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
const MAIN = "section.dlv:not([data-placement=inline])";

const LOCKED = { why: "Locked with a password", step: "Remove the password in Excel" };
/** What a card says, `upload` where the surface offers it. */
const says = ({ why, step }, upload) => [why, `${step}${upload ? ", then upload the revised file" : ""}.`];
/** The card's words are `f`'s. One with nothing wrong says its program, its kind and its size, a token each, never a sentence. */
function saysOf(said, f, upload, at) {
  if (!f.whole) return assert.deepEqual(said, says(f, upload), at);
  assert.equal(said.length, 2, `${at}: ${J(said)}`);
  assert.equal(said[0], f.why, at);
  assert.match(said[1], f.whole, at);
}
const FILES = [
  { name: "Payroll.xlsx", mime: XLSX, bytes: Files.locked, ...LOCKED },
  { name: "Payroll, sheets locked.xlsx", mime: XLSX, bytes: () => Files.lockedInside(workbook(VERSIONS[0])), ...LOCKED },
  { name: "Q3 figures.xlsx", mime: XLSX, bytes: Files.foreign, why: "This isn't an Excel file", step: "Export it as .xlsx from the app that made it" },
  { name: "Sales ledger 2026.xlsx", mime: XLSX, bytes: () => Files.large(workbook(VERSIONS[0])), why: "Opens in Excel", whole: /^XLSX[\d.]+ [KM]B$/ },
  { name: "Vendor brief.docx", mime: DOCX, bytes: Files.text, why: "This file can't be read", step: "Open it in Word and save it as .docx" },
];
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false },
  { name: "phone", width: 390, height: 844, touch: true },
];

test("a file that never opens: one card says why and what to do; a signed one still opens View only", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    const project = rows(app.hub, "project")[0]?.id ?? null;
    const title = `Unopened ${Date.now().toString(36)}`;
    cmd(app.hub, "thread.create", { project, title, harness: "claude-code" });
    const thread = rows(app.hub, "thread").find((t) => t.title === title)?.id;
    assert.ok(thread, "the thread was made");
    for (const f of FILES) f.id = registerKept(app.hub, { project, thread, name: f.name, mime: f.mime, bytes: f.bytes() });
    const signed = registerKept(app.hub, { project, thread, name: "Signed budget.xlsx", mime: XLSX, bytes: Files.signed(workbook(VERSIONS[1])) });
    // A workbook locked in its first version and not since, and a locked file in a folder of a machine.
    const since = registerKept(app.hub, { project, thread, name: "Bonus plan.xlsx", mime: XLSX, bytes: Files.locked() });
    const first = hubRead(app.hub, "deliverables.get", { deliverable: since }).head.id;
    const open = workbook(VERSIONS[1]);
    cmd(app.hub, "deliverable.commit_revision", { deliverable: since, content_ref: { kind: "attachment", attachment: uploadKept(app.hub, "Bonus plan.xlsx", XLSX, open) }, sha256: createHash("sha256").update(open).digest("hex"), byte_size: open.length, summary: "Password removed", expect_head: first }, thread);
    const node = rows(app.hub, "node").find((n) => /studio/i.test(String(n.name ?? "")))?.id;
    assert.ok(node, "the Studio machine is there");
    const path = join(dirname(app.hub), "files", "Film", "Crew pay.xlsx");
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, Files.locked());
    await sleep(500);
    const go = (screen, of = project) => app.run(`__pill.go({ project: ${J(of)}, screen: ${J(screen)} })`);

    for (const device of DEVICES) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 0, mobile: device.touch });
      await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(500);
      await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);

      for (const f of FILES) {
        const at = `${device.name}, ${f.name}`;
        await go({ kind: "deliverable", id: f.id });
        await app.until(`document.querySelector(${J(`${MAIN} .dlv-title`)})?.textContent.trim() === ${J(f.name)} && !!document.querySelector(${J(`${MAIN} .dlv-office > .dlv-fallback`)})`, 30_000);
        await sleep(300);
        const seen = await app.run(`(() => {
          const s = document.querySelector(${J(MAIN)});
          const card = s.querySelector(".dlv-office > .dlv-fallback");
          const shown = (e) => !!e && e.getClientRects().length > 0;
          const get = card.querySelector(".dlv-fallback-actions button");
          const r = card.getBoundingClientRect();
          return {
            says: [...card.querySelectorAll("[role=alert] > p")].map((p) => p.textContent.trim()),
            alerts: s.querySelectorAll(".dlv-office [role=alert]").length,
            viewOnly: shown(document.querySelector(".dlv-cap-pill")),
            tools: [...s.querySelectorAll('[role=toolbar][aria-label="Edit"]')].some(shown),
            word: s.querySelector(".dlv-save")?.textContent.trim() ?? "",
            download: get?.textContent.trim() ?? null,
            tap: get ? Math.round(get.getBoundingClientRect().height) : 0,
            tall: r.height - card.lastElementChild.getBoundingClientRect().bottom + r.top,
            wide: r.left >= 0 && r.right <= innerWidth,
          };
        })()`);
        saysOf(seen.says, f, true, at);
        assert.equal(seen.alerts, 1, `${at}: said once`);
        assert.equal(seen.viewOnly, false, `${at}: no View only`);
        assert.equal(seen.tools, false, `${at}: no tools row`);
        assert.notEqual(seen.word, "Read-only", `${at}: a file that never opens is not one to read`);
        assert.equal(seen.download, "Download", at);
        if (device.touch) assert.ok(seen.tap >= 44, `${at}: Download is ${seen.tap}px under a finger`);
        assert.ok(seen.tall <= 24, `${at}: the card ends under its button (${seen.tall}px), never stretched to the editor's height`);
        assert.ok(seen.wide, `${at}: inside the window`);
      }

      // The words name More's "Upload revised file" exactly where More has it.
      for (const [where, screen, of, offered] of [
        ["the current version", { kind: "deliverable", id: FILES[0].id }, project, true],
        ["an older version", { kind: "deliverable", id: since, rev: first }, project, false],
        ["Files", { kind: "files", node, path }, null, false],
        ...(device.touch ? [] : [["Compare", { kind: "deliverable", id: since, view: "compare" }, project, false]]),
      ]) {
        const at = `${device.name}, ${where}`;
        // From a thread each time: the card read is this surface's, never the one before it.
        await go({ kind: "thread", id: thread });
        await app.until(`!document.querySelector(${J(`${MAIN} .dlv-office`)})`, 20_000);
        await go(screen, of);
        await app.until(`!!document.querySelector(${J(`${MAIN} .dlv-office > .dlv-fallback .dlv-fallback-next`)})`, 30_000);
        await sleep(300);
        assert.deepEqual(await app.run(`[...document.querySelectorAll(${J(`${MAIN} .dlv-office > .dlv-fallback [role=alert] > p`)})].map((p) => p.textContent.trim())`), says(LOCKED, offered), at);
        const more = `[...document.querySelectorAll(${J(`${MAIN} .dlv-bar [aria-label=More]`)})].find((b) => b.getClientRects().length > 0)`;
        // Compare's bar has no More, so nothing there could be uploaded to.
        assert.equal(await app.run(`!!${more}`), where !== "Compare", at);
        if (where === "Compare") continue;
        await app.run(`(${more}.click(), true)`);
        const items = `[...document.querySelectorAll("[role=menuitem], [role=dialog] button")].filter((m) => m.getClientRects().length > 0).map((m) => m.textContent.trim())`;
        await app.until(`${items}.length > 0`, 5_000);
        await sleep(200);
        const menu = await app.run(items);
        assert.equal(menu.includes("Upload revised file"), offered, `${at}: ${J(menu)}`);
        await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
        await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
        await sleep(300);
      }

      // Signed: it opens, and its View only says why.
      await go({ kind: "deliverable", id: signed });
      await app.until(`!!document.querySelector(${J(`${MAIN} .dlv-office .dlv-grid td`)})`, 30_000);
      await app.until(`!!document.querySelector(".dlv-cap-pill")`, 10_000);
      await app.run(`(document.querySelector(".dlv-cap-pill").click(), true)`);
      await app.until(`!!document.querySelector(".dlv-cap-pop")`, 5_000);
      assert.deepEqual(await app.run(`[document.querySelector(".dlv-cap-pop .dlv-cap-head").textContent.trim(), document.querySelector(".dlv-cap-pop .dlv-cap-lead").textContent.trim()]`), ["View only", "This file is protected, so it opens read-only."], device.name);

      // A thread's card says the same, whole inside its crop, with nothing in it to press.
      await go({ kind: "thread", id: thread });
      for (const f of FILES) {
        const card = `.dlc[data-deliverable="${f.id}"]`;
        // A card's file opens once it is near; a thread just opened keeps to its newest message, so it is scrolled again.
        await app.until(`(() => { const c = document.querySelector(${J(card)}); c?.scrollIntoView({ block: "center" }); return !!c?.querySelector(".dlv-fallback-said"); })()`, 20_000);
        const seen = await app.run(`(() => {
          const c = document.querySelector(${J(`${card} .dlc-crop`)}).getBoundingClientRect();
          const said = document.querySelector(${J(`${card} .dlv-fallback-said`)});
          const r = said.getBoundingClientRect();
          const bg = (e) => getComputedStyle(e).backgroundColor;
          return { toned: bg(said.closest(".dlv-office")) !== bg(document.querySelector(${J(card)}).closest(".dlc-list, .th, body")), says: [...said.children].map((p) => p.textContent.trim()), above: r.top - c.top, below: c.bottom - r.bottom, press: [...document.querySelectorAll(${J(`${card} .dlc-crop button`)})].filter((b) => b.getClientRects().length > 0).length };
        })()`);
        const at = `${device.name}, the card of ${f.name}`;
        saysOf(seen.says, f, false, at);
        assert.ok(seen.above >= 8 && seen.below >= 8, `${at}: whole inside its crop (${seen.above}px over, ${seen.below}px under)`);
        assert.ok(Math.abs(seen.above - seen.below) <= 2, `${at}: in the crop's middle (${seen.above}px over, ${seen.below}px under)`);
        assert.equal(seen.press, 0, at);
        assert.ok(seen.toned, `${at}: on a tone of its own`);
      }
    }
  } finally {
    await app.close();
  }
});
