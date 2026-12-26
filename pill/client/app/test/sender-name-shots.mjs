// Pictures of a group's nameless senders for the UI Quality Gate: Assistant, Approved, Chat and the channel's chat of a
// Telegram group with two people it knows only by ids (both Someone), beside named ones; a mouse over one (desktop); one
// of them being named; refused, and just after a tap on Cancel (phone); and named, the other still Someone. Then
// Requests: a sender with no name and a long email address, and its bubble; on the phone a short number too. Desktop
// 1440x900 with a mouse, Tablet 834x1194 and Phone 390x844 with a finger, Ink (dark) and Paper (light). A real hub, the
// app itself; the request alone is the app's own stand-in (assistant/fixture.ts).
// Not a test: what is wrong is printed as FOUND and exits 1.
// CHROME=… node test/sender-name-shots.mjs <folder>

import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { openAppWithRoom as openApp } from "./browser.mjs";
import { cmd } from "./deliverables-seed.mjs";
import { SENDER_IDS, saidLater, seedSenders } from "./group-senders-seed.mjs";
import { CHATS, FRAMES, WATCH, frame, headers, hover, inRun, key, press, refuseNext, tap, type } from "./sender-name-kit.mjs";

const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "shots/sender-name");
mkdirSync(out, { recursive: true });
const wait = (ms = 500) => new Promise((r) => setTimeout(r, ms));
const found = [];
const COUNT = 8;
const app = await openApp({ hover: true });
const shot = async (name) => {
  await wait(450);
  if (await app.run(`document.documentElement.scrollWidth > innerWidth + 1`)) found.push(`${name}: the page scrolls sideways`);
  if (SENDER_IDS.test(await app.run(`document.body.innerText`))) found.push(`${name}: a provider's id is on screen`);
  await app.shot(join(out, `${name}.png`));
  console.log(`shot ${name}`);
};
/** Toasts of an earlier picture gone. */
const calm = () => app.until(`!document.querySelector('.u-toast-item')`, 15_000).catch(() => {});
try {
  const gym = await seedSenders(app);
  await saidLater(app, gym);
  for (const f of FRAMES.filter((x) => x.name !== "small")) {
    for (const mode of ["ink", "paper"]) {
      const at = `${f.name}-${mode === "ink" ? "dark" : "light"}`;
      for (const which of ["approved", "channel"]) {
        const chat = CHATS[which];
        await frame(app, f, mode);
        await chat.open(app, gym, COUNT);
        await calm();
        const second = (await app.run(headers(chat)))[2].key;
        const middle = () => app.run(`document.querySelector(${J(`${chat.run}[data-key="${second}"]`)}).scrollIntoView({ block: 'center' })`);
        if (!f.finger) await hover(app, null);
        await middle();
        await shot(`${at}-${which}-1-rest`);
        if (!f.finger) {
          await hover(app, inRun(chat, second, ".sn-b>b"));
          await shot(`${at}-${which}-1-rest-hover`);
          await hover(app, null);
        }
        await press(app, inRun(chat, second, ".sn-b"));
        await app.until(`!!document.activeElement?.matches('.sn-in')`, 5_000);
        await middle();
        await shot(`${at}-${which}-2-open`);
        await type(app, "Nadia");
        await shot(`${at}-${which}-3-typed`);
        if (f.name === "phone") {
          await app.run(WATCH);
          await app.run(refuseNext);
          await key(app, "Enter");
          await app.until(`!!document.querySelector('.sn-why')`, 5_000);
          await shot(`${at}-${which}-4-refused`);
          await tap(app, inRun(chat, second, ".sn-x"), { still: true });
          await app.until(`!document.querySelector('.sn-e')`, 5_000);
          await shot(`${at}-${which}-6-cancelled`);
          await tap(app, inRun(chat, second, ".sn-b"), { still: true });
          await app.until(`!!document.activeElement?.matches('.sn-in')`, 5_000);
          await type(app, "Nadia");
        }
        await key(app, "Enter");
        await app.until(`(${headers(chat)})[2].name === 'Nadia'`, 10_000);
        await middle();
        await shot(`${at}-${which}-5-named`);
        cmd(app.hub, "assistant.contact.update", { contact: gym, member_names: [{ channel: "Telegram", address: "7123456704", kind: "user_id", name: "" }] });
        await app.until(`(${headers(chat)})[2].name === 'Someone'`, 10_000);
      }
      await frame(app, f, mode);
      await app.run(`__pill.assistant.fixture({ longEmail: true })`);
      await app.run(`__pill.go({ project: null, screen: ${J({ kind: "assistant", tab: "requests", sel: `arq_01JDAS${"12".padStart(20, "0")}` })} })`);
      await app.until(`!!document.querySelector('.asx .amsgs .abub')`, 15_000);
      await shot(`${at}-request-long-email`);
      if (f.name === "phone") {
        await app.run(`__pill.go({ project: null, screen: ${J({ kind: "assistant", tab: "requests", sel: `arq_01JDAS${"1".padStart(20, "0")}` })} })`);
        await app.until(`document.querySelector('.asx .adp>.adh h2')?.textContent === '+44 7700 900418'`, 15_000);
        await shot(`${at}-request-short-number`);
      }
    }
  }
} catch (e) {
  found.push(`stopped: ${String(e?.stack ?? e).slice(0, 1500)}`);
  await app.shot(join(out, "stopped.png")).catch(() => {});
} finally {
  await app.close();
}
for (const f of found) console.log(`FOUND ${f}`);
console.log(`sender-name-shots: ${found.length} found`);
process.exit(found.length ? 1 : 0);
