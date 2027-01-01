// Pictures of the inline rename for the visual gate and the owner's sign-off (itm_01MAFFM3XT0XNXJ65JYE1NR9M9), on the real
// app, each at rest and renaming: a two-line sidebar row, a two-line thread title (by touch, right to left too) and a short
// one, a contact's own name and a long one. On a phone the long one is taken with the Assistant's model set, and so are the
// contact's own name (at rest) and a request from a sender with no name.
// Desktop 1440x900, tablet 834x1194, 1194x834 and 1366x1024 and phone 390x844 (touch, coarse pointer), Ink (dark) and Paper (light).
// Measurements go to notes.txt. Not a test: a step the build lacks is noted and its picture taken as the screen stands.
// CHROME=… node test/inline-rename-settled-shots.mjs <folder> [device …]

import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
const made = (o) => o?.result?.output?.row?.id ?? null;
const out = resolve(process.argv[2] ?? "shots/inline-rename-settled");
mkdirSync(out, { recursive: true });
const only = process.argv.slice(3);
const notes = [];
const wait = (ms = 500) => new Promise((r) => setTimeout(r, ms));

const FAMILY = `ctc_01JDAS${String(4).padStart(20, "0")}`;
const REQUEST = `arq_01JDAS${String(1).padStart(20, "0")}`;
const LI = (id) => `document.querySelector('.col li.trw[data-row-id="${id}"]')`;
const FIELD = `document.querySelector('.col li.trw>input.row-rn')`;
const TITLE = `document.querySelector('#th-title')`;
const BTN = `document.querySelector('#th-title>.th-title-btn')`;
const IN = `document.querySelector('#th-title>.th-title-in')`;
const H2 = `document.querySelector('.asx .adp .adh h2.arn-n')`;
const PENCIL = `document.querySelector('.asx .adp .adh button.arn-b')`;
const CIN = `document.querySelector('.asx .adp .adh input.arn-in')`;
const CHIP = `document.querySelector('.asx .amh .amm .u-mp-chip')`;
/** The phone's bar: its height, the room its name has and needs, and how far Pre-approve is under the model (0: beside it). */
const BAR = `(() => { const b = document.querySelector('.asx .amh'), t = b.querySelector('.amt'); return 'bar ' + Math.round(b.getBoundingClientRect().height) + 'px, ' + JSON.stringify(t.textContent) + ' ' + t.firstElementChild.clientWidth + ' of ' + t.firstElementChild.scrollWidth + 'px, plus ' + Math.round(b.querySelector('.ib.apreb').getBoundingClientRect().top - b.querySelector('.amm').getBoundingClientRect().top) + 'px under the model, page ' + document.documentElement.scrollWidth + ' of ' + innerWidth + 'px'; })()`;
/** How far a box stands from its pane's left and right sides. */
const CLEAR = (el) => `(() => { const r = ${el}.getBoundingClientRect(), p = ${el}.closest('.th').getBoundingClientRect(); return (r.left - p.left).toFixed(1) + 'px left, ' + (p.right - r.right).toFixed(1) + 'px right'; })()`;
const H = (el) => `Math.round(${el}.getBoundingClientRect().height)`;
const X = (el) => `(() => { const e = ${el}, s = getComputedStyle(e); if (e instanceof HTMLInputElement) return Math.round(e.getBoundingClientRect().left + parseFloat(s.borderLeftWidth) + parseFloat(s.paddingLeft)); const r = document.createRange(); r.selectNodeContents(e); return Math.round(r.getBoundingClientRect().left); })()`;
const F2 = { key: "F2", code: "F2", windowsVirtualKeyCode: 113, nativeVirtualKeyCode: 113 };
const ESC = { key: "Escape", code: "Escape", windowsVirtualKeyCode: 27, nativeVirtualKeyCode: 27 };

const ROW_NAME = "Quarterly planning notes for the Lisbon offsite and the venue shortlist";
/** Wraps at 1440px too, where the row's own name is one line. */
const TITLE_NAME = "Quarterly planning notes for the Lisbon offsite and the venue shortlist, with the catering quotes, the travel holds and the final headcount to confirm by Friday noon";
const LONG_CONTACT = "Family group for the Lisbon summer holiday, the flights and the house by the sea";

for (const [device, width, height] of [
  ["desktop", 1440, 900],
  ["tablet", 834, 1194],
  ["tablet-landscape", 1194, 834],
  ["tablet-13", 1366, 1024],
  ["phone", 390, 844],
].filter(([d]) => !only.length || only.includes(d))) {
  const touch = device !== "desktop";
  const app = await openApp({ width, height, hover: !touch });
  const tryStep = async (what, fn) => {
    try {
      await fn();
    } catch (e) {
      notes.push(`${device}: ${what}: ${String(e.message ?? e).slice(0, 240)}`);
    }
  };
  const key = async (k) => {
    await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...k });
    await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...k });
  };
  try {
    if (device === "phone") await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
    if (touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const short = made(cmd(app.hub, "thread.create", { title: "Venue deposit", harness: "claude-code" }));
    const titled = device === "desktop" ? made(cmd(app.hub, "thread.create", { title: TITLE_NAME, harness: "claude-code" })) : null;
    const id = made(cmd(app.hub, "thread.create", { title: ROW_NAME, harness: "claude-code" }));
    if (device === "phone") cmd(app.hub, "model.add", { name: "Opus 5.6", names: { harnesses: [{ harness: "claude-code", name: "claude-opus-5-6" }] }, efforts: ["Low", "Medium", "High", "Max"] });
    for (const [mode, theme] of [
      ["ink", "dark"],
      ["paper", "light"],
    ]) {
      const shot = async (scene) => {
        await wait(400);
        await app.shot(join(out, `${device}-${width}x${height}${touch ? "-coarse" : ""}-${theme}-${scene}.png`));
      };
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === '${mode}' && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp`, 30_000);
      if (touch) await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });

      // A two-line row, with one under it.
      await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
      await tryStep(`${theme} row`, async () => {
        await app.until(`!!${LI(id)}`, 15_000);
        const rest = await app.run(H(LI(id)));
        await shot("1a-sidebar-row-rest");
        await app.run(`${LI(id)}.querySelector(':scope>.row').focus()`);
        await key(F2);
        await app.until(`!!${FIELD} && document.activeElement === ${FIELD}`);
        notes.push(`${device} ${theme}: two-line row ${rest}px at rest, ${await app.run(H(LI(id)))}px renamed`);
        await shot("1b-sidebar-row-renamed");
        await key(ESC);
        await app.until(`!${FIELD}`);
      });

      // A thread's two-line title.
      await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(titled ?? id)} } })`);
      await tryStep(`${theme} title`, async () => {
        await app.until(`!!${BTN}`, 15_000);
        const [th, hh, x] = [await app.run(H(TITLE)), await app.run(H(`${TITLE}.closest('.thh')`)), await app.run(X(`${BTN}.querySelector('.th-title-tx')`))];
        await shot("2a-thread-title-rest");
        await app.run(`${BTN}.click()`);
        await app.until(`!!${IN} && document.activeElement === ${IN}`);
        notes.push(`${device} ${theme}: two-line title ${th}px (header ${hh}px, words at ${x}) at rest; renamed ${await app.run(H(TITLE))}px (header ${await app.run(H(`${TITLE}.closest('.thh')`))}px, words at ${await app.run(X(IN))})`);
        notes.push(`${device} ${theme}: title field ${await app.run(CLEAR(IN))}`);
        await shot("2b-thread-title-renamed");
        await key(ESC);
        await app.until(`!${IN}`);
      });

      // The same title right to left.
      if (touch)
        await tryStep(`${theme} title, right to left`, async () => {
          await app.run(`(document.documentElement.dir = 'rtl', true)`);
          try {
            await app.until(`!!${BTN}`);
            await shot("2c-thread-title-rtl-rest");
            await app.run(`${BTN}.click()`);
            await app.until(`!!${IN} && document.activeElement === ${IN}`);
            notes.push(`${device} ${theme}: title field, right to left, ${await app.run(CLEAR(IN))}`);
            await shot("2d-thread-title-rtl-renamed");
            await key(ESC);
            await app.until(`!${IN}`);
          } finally {
            await app.run(`(document.documentElement.removeAttribute('dir'), true)`);
          }
        });

      // A short one: its field as wide as its words, which stay where they were.
      await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(short)} } })`);
      await tryStep(`${theme} short title`, async () => {
        await app.until(`!!${BTN} && ${TITLE}.textContent === "Venue deposit"`, 15_000);
        const x = await app.run(X(`${BTN}.querySelector('.th-title-tx')`));
        await shot("2e-short-title-rest");
        await app.run(`${BTN}.click()`);
        await app.until(`!!${IN} && document.activeElement === ${IN}`);
        notes.push(`${device} ${theme}: short title words at ${x}, renamed ${await app.run(X(IN))}; field ${await app.run(CLEAR(IN))}`);
        await shot("2f-short-title-renamed");
        await key(ESC);
        await app.until(`!${IN}`);
      });

      // A contact's own name, then a long one (last: the Assistant's stand-in takes over the page's lists).
      await tryStep(`${theme} contact`, async () => {
        await app.until(`!!__pill.assistant`, 15_000);
        await app.run(`__pill.assistant.fixture({})`);
        await app.run(`__pill.go({ project: null, screen: { kind: "assistant", tab: "approved", sel: ${J(FAMILY)} } })`);
        await app.until(`!!${H2} && !!${PENCIL}`, 15_000);
        const head = `document.querySelector('.asx .adp .adh')`;
        const press = (k) => app.run(`${CIN}.dispatchEvent(new KeyboardEvent('keydown', { key: ${J(k)}, bubbles: true, cancelable: true }))`);
        const pair = async (n, what) => {
          // On a phone the name is the bar's and the heading is hidden: the field takes the place of the line beside the picture.
          const x = await app.run(device === "phone" ? `Math.round(document.querySelector('.asx .adp .adh .ameta').getBoundingClientRect().left)` : X(H2));
          const hh = await app.run(H(head));
          await shot(`${n}a-${what}-rest`);
          await app.run(`${PENCIL}.click()`);
          await app.until(`!!${CIN} && document.activeElement === ${CIN}`);
          notes.push(`${device} ${theme}: ${what} words at ${x} at rest, ${await app.run(X(CIN))} renamed; head ${hh}px, ${await app.run(H(head))}px renamed; field ${await app.run(H(CIN))}px`);
          if (device === "phone") notes.push(`${device} ${theme}: ${what} ${await app.run(BAR)}`);
          await shot(`${n}b-${what}-renamed`);
        };
        if (device === "phone") {
          cmd(app.hub, "workspace.set_assistant_model", { model: "Opus 5.6", harness: "claude-code", effort: "High" });
          await app.until(`${CHIP}?.textContent.includes('Opus 5.6')`, 15_000);
          notes.push(`${device} ${theme}: contact-name, model set, ${await app.run(BAR)}`);
          await shot("3c-contact-name-model-set-rest");
          cmd(app.hub, "workspace.set_assistant_model", { model: "" });
          await app.until(`${CHIP}?.textContent.includes('Choose a model')`, 15_000);
        }
        await pair(3, "contact-name");
        if (device === "phone") {
          cmd(app.hub, "workspace.set_assistant_model", { model: "Opus 5.6", harness: "claude-code", effort: "High" });
          await app.until(`${CHIP}?.textContent.includes('Opus 5.6')`, 15_000);
        }
        await app.run(`(${CIN}.value = ${J(LONG_CONTACT)}, true)`);
        await press("Enter");
        await app.until(`!${CIN} && ${H2}?.textContent === ${J(LONG_CONTACT)}`);
        // The toast that says the rename, gone before the picture.
        await app.until(`![...document.querySelectorAll('.u-toast-item')].some((t) => t.checkVisibility())`, 20_000).catch(() => {});
        await pair(4, "long-contact-name");
        await press("Escape");
      });

      // A request from a sender with no name: their number is in the bar alone, above Approve and Block.
      if (device === "phone")
        await tryStep(`${theme} request`, async () => {
          await app.run(`__pill.go({ project: null, screen: { kind: "assistant", tab: "requests", sel: ${J(REQUEST)} } })`);
          await app.until(`!!document.querySelector('.asx .arqf [data-act=approve]')`, 15_000);
          notes.push(`${device} ${theme}: request ${await app.run(BAR)}`);
          await shot("5a-request-no-name");
        });
    }
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, "notes.txt"), notes.join("\n") + "\n");
console.log(notes.join("\n"));
