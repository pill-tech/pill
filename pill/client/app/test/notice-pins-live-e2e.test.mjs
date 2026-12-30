// A notice's files in the Inbox, live, against a real hub in a real Chromium (waves/active #56865), on the desktop's
// Inbox (`NeedsYou`, a mouse), the tablet's (the same, a finger) and the phone's (`MobileInbox`): one posted with its
// files (`notice.post`'s `deliverables`) is listed with them and, pressed before its files are read, opens in Notice
// Focus on their place, never in the sheet without them; one pinned after it was listed says its file with no reload;
// one pinned while it is open in its sheet goes on in Notice Focus, but never from under a comment being written, nor
// one folded with its words kept; and a comment sent as it goes on, then refused, has its words in Notice Focus.
//
// Reads of `deliverables.pins` are slowed, and a comment's send held then refused, in the page itself (the engine's
// `read` and `send`, wrapped).
//
//   cargo build --release -p pill-hub --bin pill-hub && cargo build --release -p pill-sync --example stand_in_node
//   npm run build && CHROME="$(sh ../sync/bench/chrome.sh)" node --test test/notice-pins-live-e2e.test.mjs

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { cmd, registerKept, rows } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const made = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? o?.result?.row?.id ?? o?.row?.id ?? null;

/**
 * In the page: `deliverables.pins` reads answered `__pinsDelay` ms late; and, once `__holdSend` is set, a `thread.send`
 * never leaves: it waits for `__refuse()`, which answers it as the hub refusing it.
 */
const HOOK = `(() => {
  const p = __pill.the();
  const orig = p.read.bind(p);
  window.__pinsDelay = 0;
  p.read = (name, args) => (name === "deliverables.pins" && window.__pinsDelay > 0 ? new Promise((r) => setTimeout(r, window.__pinsDelay)).then(() => orig(name, args)) : orig(name, args));
  const send = p.send.bind(p);
  window.__holdSend = false;
  window.__refuse = null;
  p.send = (name, args, opts) => (name === "thread.send" && window.__holdSend ? { id: "held", answer: new Promise((r) => (window.__refuse = () => (r({ id: "held", ok: false, reason: "the thread was archived" }), true))) } : send(name, args, opts));
  window.__pageId = Math.random();
  return true;
})()`;

const DEVICES = [
  { name: "desktop", width: 1200, height: 900, touch: false, line: true },
  { name: "tablet", width: 834, height: 1194, touch: true, line: true },
  { name: "phone", width: 390, height: 844, touch: true, line: true },
  // A hub told to leave the reply line out (`-asks_notices_ux_v2`): the comment is written in a field Comment opens.
  { name: "desktop, through Comment", width: 1200, height: 900, touch: false, line: false },
];

for (const d of DEVICES) {
  test(`${d.name}: a notice arrives with its files, a later pin shows at once, and an open sheet goes on to them`, { timeout: 300_000 }, async (t) => {
    const had = process.env.PILL_DEMO_HUB_ENV;
    process.env.PILL_DEMO_HUB_ENV = J({ ...JSON.parse(had || "{}"), PILL_HUB_FEATURES: d.line ? "asks_notices_ux_v2" : "-asks_notices_ux_v2" });
    t.after(() => {
      if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
      else process.env.PILL_DEMO_HUB_ENV = had;
    });
    const app = await openApp({ width: d.width, height: d.height, listen: true, signal: t.signal });
    try {
      if (d.touch) {
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
        await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 0, mobile: true });
      }
      const tag = Date.now().toString(36);
      const name = `Live pins ${d.name} ${tag}`;
      const project = made(cmd(app.hub, "project.create", { name })) ?? rows(app.hub, "project").find((x) => x.name === name)?.id;
      const title = `Live pins thread ${tag}`;
      const thread = made(cmd(app.hub, "thread.create", { project, title, harness: "claude-code" })) ?? rows(app.hub, "thread").find((x) => x.title === title)?.id;
      assert.ok(project && thread, "a project and its thread");
      const file = (n) => registerKept(app.hub, { project, thread, name: n, mime: "text/markdown", bytes: Buffer.from(`# ${n}\n\nWhat goes in the pack.\n`, "utf8") });
      const [notes, pack] = [file("Board notes.md"), file("Board pack.md")];
      const post = (text, extra = {}) => {
        cmd(app.hub, "notice.post", { project, thread, text, key: `npl-${text.length}-${tag}-${Math.random()}`, ...extra }, thread);
        const row = rows(app.hub, "notice").find((x) => x.text === text);
        assert.ok(row, `${text} posted`);
        return row;
      };
      const pin = (notice, ids) => cmd(app.hub, "deliverable.pin", { notice, deliverables: ids.map((deliverable) => ({ deliverable })) }, thread);

      const phone = d.name === "phone";
      const LIST = phone ? ".main.mbi" : ".main.akn";
      const row = (id) => `document.querySelector(${J(`${LIST} li[data-notice-id="${id}"]`)})`;
      const face = (id) => `${row(id)}?.querySelector(${J(phone ? ".mbi-face" : ".akno-face")})`;
      const line = (id) => `(${row(id)}?.querySelector(${J(phone ? ".mbi-att-n" : ".akno-att-n")})?.textContent.trim() ?? null)`;
      const SHEET = ".u-sheet.mbi-sheet";
      const FOCUS = ".akn-focus";
      const WAIT = `${FOCUS} .akpin-loading`;
      const FILE = `${FOCUS} .akpin section.dlv`;
      const inbox = async () => {
        await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "needs" } }), true)`);
        if (phone) {
          await app.until(`!!document.querySelector('.main.mbi #mbi-tab-notices')`, 20_000);
          await app.run(`(document.querySelector('.main.mbi #mbi-tab-notices').click(), true)`);
        }
      };

      const plain = post(`The nightly build passed ${tag}`).id;
      await inbox();
      await app.until(`!!${face(plain)}`, 30_000);
      await app.run(HOOK);
      const pageId = await app.run("window.__pageId");

      // Posted with its files, their read slow: pressed before it has answered.
      await app.run("(window.__pinsDelay = 4000, true)");
      const atomic = post(`The board pack is final ${tag}`, { deliverables: [{ deliverable: pack }, { deliverable: notes }] });
      assert.equal(atomic.pinned_deliverables_count, 2, "its row says its files from its first write");
      assert.equal(atomic.pins_rev, atomic.rev);
      await app.until(`!!${face(atomic.id)}`, 10_000);
      assert.equal(await app.run(line(atomic.id)), null, "the premise: its files are not read yet");
      if (phone) assert.equal(await app.run(`${row(atomic.id)}.classList.contains("mbi-pinned")`), true);
      await app.run(`(${face(atomic.id)}.click(), true)`);
      await app.until(`!!document.querySelector(${J(WAIT)})`, 3_000);
      assert.equal(await app.run(`document.querySelector(${J(WAIT)}).textContent.trim()`), "Loading 2 delivered files");
      assert.equal(await app.run(`!!document.querySelector(${J(SHEET)})`), false, "never its sheet, without them");
      await app.run("(window.__pinsDelay = 0, true)");
      await app.until(`!!document.querySelector(${J(FILE)})`, 30_000);

      // Pinned after it was listed: its line at once, with no reload; pinned again, the new first file's.
      await inbox();
      await app.until(`!!${face(plain)}`, 20_000);
      await sleep(500);
      assert.equal(await app.run(line(plain)), null);
      pin(plain, [notes]);
      await app.until(`${line(plain)} === "Board notes.md"`, 10_000);
      pin(plain, [pack]);
      await app.until(`${line(plain)} === "Board pack.md"`, 10_000);

      // Pinned while it is open in its sheet: it goes on in Notice Focus, and Back is the list it was opened from.
      const open = post(`The plan is drafted ${tag}`).id;
      await app.until(`!!${face(open)}`, 10_000);
      await app.run(`(${face(open)}.click(), true)`);
      await app.until(`!!document.querySelector(${J(SHEET)})`, 10_000);
      pin(open, [notes]);
      await app.until(`!!document.querySelector(${J(FILE)})`, 30_000);
      await app.until(`!document.querySelector(${J(SHEET)})`, 5_000);
      await app.run("(history.back(), true)");
      await app.until(`!!document.querySelector(${J(LIST)}) && !document.querySelector(${J(FOCUS)})`, 10_000);
      await sleep(500);
      assert.equal(await app.run(`!!document.querySelector(${J(SHEET)}) || !!document.querySelector(${J(FOCUS)})`), false, "back on the list, nothing opens again by itself");

      // A comment being written on it: it stays, words and all, open or folded, until there are none.
      const button = (words, within = SHEET) => `[...document.querySelectorAll(${J(`${within} button`)})].find((b) => b.textContent.trim() === ${J(words)})`;
      const press = async (words, within) => {
        await app.until(`!!${button(words, within)}`, 10_000);
        await app.run(`(${button(words, within)}.click(), true)`);
      };
      const FIELD = d.line ? ".nc-line textarea" : ".nc-input";
      const INPUT = `${SHEET} ${FIELD}`;
      const value = (sel) => app.run(`document.querySelector(${J(sel)})?.value ?? null`);
      const type = (words) => app.run(`(() => { const f = document.querySelector(${J(INPUT)}); f.value = ${J(words)}; f.dispatchEvent(new InputEvent("input", { bubbles: true })); return true; })()`);
      const escape = async () => {
        await app.run(`(document.querySelector(${J(INPUT)}).focus(), true)`);
        for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27, nativeVirtualKeyCode: 27 });
      };
      // The line is there still, left; the field is folded away.
      const folded = () => app.until(`!!document.querySelector(${J(SHEET)}) && ${d.line ? `document.activeElement !== document.querySelector(${J(INPUT)})` : `!document.querySelector(${J(INPUT)})`}`, 5_000);
      const write = async (within) => {
        if (!d.line) await press("Comment", within);
        await app.until(`!!document.querySelector(${J(`${within ?? SHEET} ${FIELD}`)})`, 5_000);
      };
      const leave = () => (d.line ? escape() : press("Cancel"));
      const stays = async (why) => {
        await sleep(500);
        assert.deepEqual(await app.run(`[!!document.querySelector(${J(SHEET)}), !!document.querySelector(${J(FOCUS)})]`), [true, false], why);
      };
      /** A notice posted and opened in its sheet, with `words` typed as its comment. */
      const commenting = async (text, words) => {
        if (phone) await inbox();
        const id = post(text).id;
        await app.until(`!!${face(id)}`, 10_000);
        await app.run(`(${face(id)}.click(), true)`);
        await write();
        await type(words);
        return id;
      };
      const back = async () => {
        await app.run("(history.back(), true)");
        await app.until(`!!document.querySelector(${J(LIST)}) && !document.querySelector(${J(FOCUS)})`, 10_000);
      };

      // Pinned while it is written, then left (folded by Cancel): the words are still there to send.
      const written = await commenting(`The figures are in ${tag}`, "Check the Gulf total");
      pin(written, [pack]);
      await app.until(`${line(written)} === "Board pack.md"`, 10_000);
      assert.equal(await value(INPUT), "Check the Gulf total", "the words stay as typed");
      await leave();
      await folded();
      await stays("left, its words not sent: it stays");
      await write();
      assert.equal(await value(INPUT), "Check the Gulf total", "and has them");
      // Emptied, it goes on: at once from the line, and as it folds from a field, which holds it while open.
      await type("");
      if (!d.line) {
        await stays("its field still open");
        await leave();
      }
      await app.until(`!!document.querySelector(${J(FILE)})`, 30_000);
      await back();

      // Folded by Escape first, then pinned.
      const early = await commenting(`The forecast is in ${tag}`, "Name the source");
      await escape();
      await folded();
      pin(early, [notes]);
      await app.until(`${line(early)} === "Board notes.md"`, 10_000);
      await stays("a pin landing over folded words: it stays");
      await write();
      assert.equal(await value(INPUT), "Name the source");
      await type("");
      if (!d.line) await escape();
      await app.until(`!!document.querySelector(${J(FILE)})`, 30_000);
      await back();

      // Sent as a pin waits: it goes on at once, and the hub's refusal comes after. Its words are in Notice Focus's own.
      const refused = await commenting(`The minutes are in ${tag}`, "Add who was there");
      pin(refused, [pack]);
      await app.until(`${line(refused)} === "Board pack.md"`, 10_000);
      await app.run("(window.__holdSend = true)");
      if (d.line) await app.run(`(document.querySelector(${J(`${SHEET} .nc-go`)}).click(), true)`);
      else await press("Send");
      await app.until(`!!document.querySelector(${J(FILE)}) && !document.querySelector(${J(SHEET)})`, 30_000);
      assert.equal(await app.run("window.__refuse()"), true, "the premise: refused only once it had gone on");
      await app.until(`document.body.textContent.includes("Comment not sent")`, 5_000);
      await write(FOCUS);
      await app.until(`!!document.querySelector(${J(`${FOCUS} ${FIELD}`)})?.value`, 5_000);
      assert.equal(await value(`${FOCUS} ${FIELD}`), "Add who was there", "the words refused, to send again");
      assert.equal(await app.run(`document.querySelector(${J(`${FOCUS} .nc-error`)})?.textContent.trim() ?? null`), "the thread was archived");
      await app.run("(window.__holdSend = false, true)");
      assert.equal(await app.run("window.__pageId"), pageId, "no reload");

      const errors = app.said.filter((s) => (s.level === "error" && !s.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(s.text)).map((s) => s.text.slice(0, 300));
      assert.deepEqual(errors, [], "no errors on the console");
    } finally {
      await app.close();
    }
  });
}
