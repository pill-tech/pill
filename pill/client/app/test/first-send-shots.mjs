#!/usr/bin/env node
// New thread, just sent, and running, on the running app (a real hub, the built client): Phone 390x844, a narrow one
// 320x693 and Tablet 834x1194 (a finger), Desktop 1440x900, in Dark, Light and Windows' High Contrast, dark and light (wiki
// design/silky-motion/switch-and-send, slice C). `sent`: the first moment, the live line's room kept with nothing said;
// `sending`: once it says so (the hub paused for both); `hub-lost`: the hub out of reach under it; `running`: its reply at
// work. And on a phone New discussion, the place picker pressed (in High Contrast with the keyboard on it too), and a first
// line too long for one line.
//
//   CHROME=/path/to/chrome node test/first-send-shots.mjs --out /tmp/first-send
//
// `--only <a size>` takes that size alone. Prints one line a picture: the head's height and where the message, the sender, the live line and the composer stand.

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp, rows } from "./browser.mjs";
import { hubPid } from "./hub-pid.mjs";
import { LINE_BACK, LINE_SAYS, chromePage, sleep } from "./send-glide-fixture.mjs";
import { LIVE_ASK } from "../demo/seed.mjs";

const J = JSON.stringify;
const at = process.argv.indexOf("--out");
const OUT = resolve(at > 0 ? process.argv[at + 1] : "/tmp/first-send");
mkdirSync(OUT, { recursive: true });
const only = process.argv.includes("--only") ? process.argv[process.argv.indexOf("--only") + 1] : "";
const SIZES = [
  ["phone", { width: 390, height: 844, finger: true }],
  ["narrow", { width: 320, height: 693, finger: true }],
  ["tablet", { width: 834, height: 1194, finger: true }],
  ["desktop", { width: 1440, height: 900 }],
].filter(([name]) => !only || name === only);
const LOOKS = [
  ["ink", "dark", ""],
  ["paper", "light", ""],
  ["ink", "contrast-dark", "dark"],
  ["paper", "contrast-light", "light"],
];
const TH = ".app.r27 > .th:not([data-parked])";
const AT = `(() => { const q = (s) => { const r = document.querySelector(${J(TH)} + s)?.getBoundingClientRect(); return r ? [Math.round(r.top), Math.round(r.bottom)] : null; }; return { head: q(' > .thh'), title: document.querySelector(${J(TH)} + ' h1')?.textContent.trim(), state: document.querySelector(${J(TH)} + ' .th-q')?.textContent.trim() ?? null, me: q(' > .msgs > article.me'), sender: q(' > .msgs > article.ag'), live: q(' > .msgs > .live'), composer: q(' > .cmp > .comp') }; })()`;

const app = await openApp({ width: 1440, height: 900, hover: true, room: 40, realistic: true });
const page = chromePage(app);
const pid = hubPid(app.hub);
const project = rows(app.hub, "role").find((r) => r.project_role === "hive" && r.scope?.kind === "project").scope.project;
const manifest = [];
try {
  for (const [name, size] of SIZES)
    for (const [mode, light, contrast] of LOOKS) {
      const phone = size.width <= 600;
      const shot = async (what) => {
        const file = `${name}-${light}-${what}.png`;
        await page.shot(join(OUT, file));
        const s = { file, ...(await page.run(AT)) };
        manifest.push(s);
        console.log(J(s));
      };
      const fresh = async (where) => {
        await page.run(`(__pill.go({ project: ${J(where)}, screen: { kind: "new" } }), true)`);
        await page.until(`!!document.querySelector('${TH}.fresh #msg')?.__api`, 20_000);
        await sleep(1_200);
      };
      const submit = () => page.run(`(document.querySelector('${TH} > .cmp > .comp').requestSubmit(), true)`);
      await page.size(size, mode, false, contrast);
      await fresh(null);
      await shot("1-new");
      if (phone) {
        await fresh(project);
        await shot("1-new-discussion");
        await page.run(`(document.querySelector('.ntp-pill').classList.add('open'), true)`);
        await sleep(200);
        await shot("1-picker-pressed");
        await page.run(`(document.querySelector('.ntp-pill').classList.remove('open'), true)`);
        if (contrast) {
          // A key first, so the focus is the keyboard's.
          for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
          await page.run(`(document.querySelector('.ntp-pill').focus(), true)`);
          await sleep(200);
          await shot("1-picker-focused");
          await page.run(`(document.activeElement?.blur(), true)`);
        }
        await fresh(null);
      }
      for (const [suffix, words] of [["", "Test"], ...(phone ? [["-long", "Plan the launch of the new billing page and tell everyone who has to know about it"]] : [])]) {
        if (suffix) await fresh(null);
        await page.type(words);
        await sleep(200);
        process.kill(pid, "SIGSTOP");
        try {
          // The page's clock held, so the first moment lasts as long as a picture takes.
          await page.run(`(() => { const real = Date.now, now = real.call(Date); Date.now = () => now; window.__letGo = () => { Date.now = real; return true; }; return true; })()`);
          await submit();
          await sleep(500);
          await shot(`2-sent${suffix}`);
          await page.run(`window.__letGo()`);
          await sleep(900);
          await shot(`3-sending${suffix}`);
          if (!suffix) {
            await page.run(LINE_SAYS("offline"));
            await page.until(`document.querySelector('${TH} > .msgs > .live')?.textContent.trim() === 'Waiting to send'`, 40_000);
            await sleep(400);
            await shot("5-hub-lost");
          }
        } finally {
          process.kill(pid, "SIGCONT");
          await page.run(`window.__realLine ? ${LINE_BACK} : true`);
        }
      }
      await fresh(null);
      await page.type(LIVE_ASK);
      await submit();
      await page.until(`document.querySelector('${TH} .th-word')?.textContent.trim() === 'Running' && !!document.querySelector('${TH} > .msgs > article.ag:not([data-ahead])')`, 30_000);
      await sleep(1_200);
      await shot("4-running");
    }
} finally {
  writeFileSync(join(OUT, "manifest.json"), JSON.stringify(manifest, null, 2));
  await app.close();
}
