// Pictures of @Project tags for looking at by eye (UI Quality Gate L2): the @ list open in a project's discussion
// (Roles, then Projects) and in a thread outside any project (Models, then Projects), and a discussion with a sent
// message's @Project pill and a draft's @Project tag, drawn in the field. Desktop 1440x900, tablet 834x1194 and phone
// 390x844 (both touch, coarse pointer), Ink (dark) and Paper (light). Not a test: a step the build lacks is noted and
// its picture taken as the screen stands.
// CHROME=… node test/project-mentions-shots.mjs <folder>

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";

const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "shots/project-mentions");
mkdirSync(out, { recursive: true });
const notes = [];
const wait = (ms = 500) => new Promise((r) => setTimeout(r, ms));
const listOpen = `!!document.querySelector('[data-slot=trigger-menu-content][data-open]')`;
const groups = `[...document.querySelectorAll('[data-slot=trigger-menu-content] .mng:not([hidden]) .mng-lbl')].map((l) => l.textContent)`;
/** The field holds just these words, a tag drawn in them (the capsule under its letters). */
const taggedIn = (words) => `document.querySelector('#msg')?.value === ${J(words)} && !!document.querySelector('#msg').closest('.rte-w')?.querySelector('.rte-tag')`;
/** The list scrolled to its top: its first group's heading whole. */
const atTop = `(() => { const c = document.querySelector('[data-slot=trigger-menu-content]'); if (c) c.scrollTop = 0; return true; })()`;
/** Only these devices (`SHOTS_ONLY=desktop,phone`), when said. */
const only = (process.env.SHOTS_ONLY ?? "").split(",").filter(Boolean);

/** Types the field's words as a keyboard does: the field emptied, then each word inserted at the caret. */
async function typed(app, value) {
  await app.run(`(() => {
    const t = document.querySelector('#msg');
    t.focus();
    (t instanceof HTMLTextAreaElement ? Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set.call(t, '') : (t.value = ''));
    t.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'deleteContentBackward' }));
    return true;
  })()`);
  await app.send("Input.insertText", { text: value });
}

async function key(app, key) {
  const code = { Enter: 13, Escape: 27 }[key] ?? 0;
  await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key, code: key, windowsVirtualKeyCode: code, nativeVirtualKeyCode: code });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key, code: key, windowsVirtualKeyCode: code, nativeVirtualKeyCode: code });
}

for (const [device, width, height] of [
  ["desktop", 1440, 900],
  ["tablet", 834, 1194],
  ["phone", 390, 844],
]) {
  if (only.length && !only.includes(device)) continue;
  const app = await openApp({ width, height });
  const touch = device !== "desktop";
  const tryStep = async (what, fn) => {
    try {
      await fn();
    } catch (e) {
      notes.push(`${device}: ${what}: ${String(e.message ?? e).slice(0, 240)}`);
    }
  };
  try {
    if (touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const project = app.world.projects[0];
    const shot = async (scene, theme) => {
      await wait(500);
      await app.shot(join(out, `${device}-${theme}-${scene}.png`));
      // And a light copy at one device pixel per CSS pixel, for passing round where a full PNG is too heavy.
      const g = await app.send("Page.captureScreenshot", { format: "jpeg", quality: 50, clip: { x: 0, y: 0, width, height, scale: 0.5 } });
      writeFileSync(join(out, `${device}-${theme}-${scene}.jpg`), Buffer.from(g.data, "base64"));
    };
    for (const [mode, theme] of [
      ["ink", "dark"],
      ["paper", "light"],
    ]) {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === '${mode}' && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp`, 30_000);
      if (touch) await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }] });

      await tryStep("the @ list in a project's discussion", async () => {
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
        await app.until(`!!document.querySelector('.comp #msg')`);
        await typed(app, "Ask @");
        await app.until(listOpen);
        await app.until(`!document.querySelector('[data-slot=trigger-menu-content][data-starting-style]')`);
        await app.run(atTop);
      });
      await shot("1-project-thread-menu", theme);
      // And the list narrowed by what is typed: `@Security` finds the project of that name, and the Roles
      // group, left with nothing, is hidden heading and all. Whole rows, no scroll: nothing cut in half.
      await tryStep("the @ list narrowed to Projects in a project's discussion", async () => {
        await typed(app, "Ask @Security");
        await app.until(listOpen);
        await app.until(`(${groups}).includes('Projects') && !(${groups}).includes('Roles')`);
        await app.run(atTop);
      });
      await shot("1b-project-thread-menu-projects", theme);
      await tryStep("closing the list", () => key(app, "Escape"));

      await tryStep("the @ list outside any project", async () => {
        await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
        await app.until(`!!document.querySelector('.comp #msg')`);
        await typed(app, "@");
        await app.until(listOpen);
        await app.until(`!document.querySelector('[data-slot=trigger-menu-content][data-starting-style]')`);
        await app.run(atTop);
      });
      await shot("2-home-thread-menu", theme);
      await tryStep("closing the list", () => key(app, "Escape"));

      await tryStep("a sent @Project pill and a draft's @Project tag", async () => {
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "new" } })`);
        await app.until(`!!document.querySelector('.comp #msg')`);
        await typed(app, "Ask @Security report about the audit findings");
        await app.until(taggedIn("Ask @Security report about the audit findings"));
        // Sent with the send button: on a touch screen Enter is a new line.
        await app.run(`document.querySelector('.comp .snd').click()`);
        await app.until(`!!document.querySelector('.me button.mnt-btn[data-kind=project]')`, 20_000);
        await app.until(`!!document.querySelector('.th #msg, .comp #msg')`);
        await typed(app, "And loop in @Field notes too");
        await app.until(taggedIn("And loop in @Field notes too"));
        await wait(300);
      });
      await shot("3-chip-and-sent-pill", theme);
    }
  } finally {
    await app.close();
  }
}

writeFileSync(join(out, "notes.txt"), notes.join("\n") + "\n");
console.log(`pictures in ${out}${notes.length ? `; ${notes.length} steps noted` : ""}`);
