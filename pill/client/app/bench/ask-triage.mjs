// How long an answer takes to bring the next ask, on a real hub in the built app: from the press's own event to the next
// ask in the page (`swap`), to the frame that shows it painted (`paint`), to its words readable (`read`), and to a press
// on it counting (`press`). One scenario for each kind of ask (a plain approval, one with a file pinned, several questions,
// a pre-flight approval, an access request), and ten approvals in a row, each pressed as soon as the page takes one.
// `nothing` is a press that changes one word and no more: the least this machine takes to paint anything at all. The hub
// is on this machine: `--line` adds that many ms to every answer and read of it, as a phone's or a relay's line does.
//
//   npm run build && CHROME=/path/to/chrome-headless-shell node bench/ask-triage.mjs [--line 0,100] [--times 5] [--out file.json]

import { writeFileSync } from "node:fs";
import { openAppWithRoom } from "../test/browser.mjs";
import * as L from "../test/ask-triage-lib.mjs";

const arg = (name, fallback) => {
  const i = process.argv.indexOf(`--${name}`);
  return i > 0 ? process.argv[i + 1] : fallback;
};
const LINES = String(arg("line", "0,100")).split(",").map(Number);
const TIMES = Number(arg("times", "5"));
const OUT = arg("out", "");

const mid = (xs) => {
  const v = xs.filter(Number.isFinite).sort((a, b) => a - b);
  const q = (p) => +(v[Math.min(v.length - 1, Math.floor(v.length * p))] ?? NaN).toFixed(1);
  return { n: v.length, median: q(0.5), p90: q(0.9), worst: q(1) };
};
const figures = (took) => Object.fromEntries(["swap", "paint", "read", "press"].map((k) => [k, mid(took.map((t) => t[k]))]));
const app = await openAppWithRoom({ width: 1440, height: 900, hover: true });
const result = { chrome: process.env.CHROME, times: TIMES, scenarios: {} };
let n = 0;
try {
  await app.listen();
  const { hub } = app;
  for (const line of LINES) {
    const kinds = {
      plain: (p, th, title) => L.raise(hub, th, title, L.APPROVE(title)),
      pinned: (p, th, title) => L.raisePinned(hub, p, th, title).ask,
      several: (p, th, title) => L.raise(hub, th, title, L.MULTI),
      preflight: (p, th, title) => L.raise(hub, th, title, L.PREFLIGHT),
    };
    for (const [kind, make] of Object.entries(kinds)) {
      const project = L.makeProject(hub, `Bench ${++n}`);
      const thread = L.makeThread(hub, project, `Asks ${n}`);
      const ids = [];
      // Newest first: the last raised is the first listed. One more than is answered, so there is always a next.
      for (let i = TIMES; i >= 0; i--) ids.unshift(make(project, thread, `${kind} ${n}-${i}`));
      await L.openFromList(app, project, ids[0]);
      await app.run(L.LINE(line));
      const took = [];
      for (let i = 0; i < TIMES; i++) {
        await L.sleep(900);
        const own = kind === "preflight";
        const at = await L.timed(app, () => L.clickAt(app, L.PRIMARY)).catch((e) => ({ error: String(e.message).slice(0, 120) }));
        took.push(at);
        if (at.error || at.timeout) {
          // It never went on by itself: opened by hand, for the next look.
          if (own || at.error) await L.waitState(app, ids[i], "answered").catch(() => {});
          await L.openFromList(app, project, ids[i + 1]);
        }
      }
      const stuck = took.filter((t) => t.error || t.timeout).length;
      result.scenarios[`${kind} · line ${line}ms`] = stuck === took.length ? { "never goes on": stuck } : { ...figures(took), ...(stuck ? { "never went on": stuck } : {}) };
      for (const id of ids.slice(0, TIMES)) await L.waitState(app, id, "answered");
      await app.run(L.LINE(0));
    }
    // Ten in a row, each pressed as soon as the page takes it.
    const project = L.makeProject(hub, `Bench ${++n}`);
    const thread = L.makeThread(hub, project, `Asks ${n}`);
    const ids = [];
    for (let i = 10; i >= 0; i--) ids.unshift(L.raise(hub, thread, `streak ${n}-${i}`, L.APPROVE(`streak ${i}`)));
    await L.openFromList(app, project, ids[0]);
    await app.run(L.LINE(line));
    await L.sleep(900);
    const least = [];
    for (let i = 0; i < 10; i++) (least.push(await L.floor(app)), await L.sleep(300));
    result.scenarios[`nothing · line ${line}ms`] = { paint: mid(least.map((t) => t.paint)) };
    const steps = [];
    const began = Date.now();
    for (let i = 0; i < 10; i++) steps.push(await L.timed(app, () => L.clickAt(app, L.PRIMARY)));
    const whole = Date.now() - began;
    for (const id of ids.slice(0, 10)) await L.waitState(app, id, "answered");
    result.scenarios[`ten in a row · line ${line}ms`] = { ...figures(steps), whole_ms: whole, answered: 10 };
    await app.run(L.LINE(0));
    // An access request, then the ask after it.
    const access = L.makeProject(hub, `Bench ${++n}`);
    if (line === LINES[0]) L.connectGithub(hub, access);
    else L.setGithub(hub, access);
    L.raise(hub, L.makeThread(hub, access, `Asks ${n}`), `after access ${n}`, L.APPROVE("it"));
    const request = await L.requestAccess(hub, access, `Access ${n}`).catch((e) => (console.error(String(e)), null));
    if (request) {
      await L.openFromList(app, access, request);
      await app.run(L.LINE(line));
      await L.sleep(900);
      const at = await L.timed(app, () => L.clickAt(app, L.PRIMARY)).catch(() => ({ timeout: true }));
      result.scenarios[`access request · line ${line}ms`] = at.timeout ? { "never goes on": 1 } : at;
      await app.run(L.LINE(0));
    }
  }
  result.errors = L.pageErrors(app);
} finally {
  await app.close();
}
console.log(JSON.stringify(result, null, 1));
if (OUT) writeFileSync(OUT, JSON.stringify(result, null, 1));
