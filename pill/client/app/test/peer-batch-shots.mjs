#!/usr/bin/env node
// Pictures of a queued message that holds several agents' (`coalesced_from`: a turn took them together, failed, and the
// hub put them back as one), waiting in the thread's foot ("Queued") beside one agent's own, for the UI Quality Gate's
// look by eye (layer 3): folded rows, then the batch opened, and on the phone its list scrolled to the end. The real app
// on a real hub (demo/run.mjs), at the desktop (1440x900, a mouse), a tablet (834x1194) and a phone (390x844, both a
// finger), each in Dark and Light.
//
// No send makes such a row while a turn runs (only a failed turn does), so three messages of two agents are queued as they are
// sent, then made one in the demo hub's own database, as the record writes it (`coalesce_peers`, `steer_folded`). A
// third agent's message, sent next, has the hub write and sync the row itself. Not a test: what is wrong is said as FAIL.
//
//   CHROME=/path/to/chrome node test/peer-batch-shots.mjs --out /tmp/peer-batch-shots

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";
import { cmd, openAppWithRoom } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const argv = process.argv.slice(2);
const OUT = argv.includes("--out") ? argv[argv.indexOf("--out") + 1] : "/tmp/peer-batch-shots";
mkdirSync(OUT, { recursive: true });
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
// demo/seed.mjs: a turn of live work held open for LIVE_HOLD_MS (20s).
const LIVE_ASK = "show me live work";
const FRAMES = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];

// Two agents, one with a name longer than any row, and what each sent, the oldest first.
const DOCS = "Docs sweep";
const API = "Review the public API surface for the 1.0 release candidate before the freeze";
const SAID = [
  [DOCS, "The docs sweep found two stale pages under ops/. Both are flagged."],
  [API, "The API review is done: approve, with one note on the retry header."],
  [DOCS, "Both stale pages are fixed now, so nothing in the docs holds the release."],
];

const app = await openAppWithRoom({ width: 1440, height: 900, hover: true });
const fails = [];
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? out?.result?.row?.id ?? out?.row?.id ?? null;
const newThread = (title) => {
  const out = cmd(app.hub, "thread.create", { project: null, title, harness: "claude-code" });
  const id = madeId(out);
  if (!id) throw new Error(`thread.create: ${J(out).slice(0, 400)}`);
  return id;
};
/** A message from one agent's thread to another, never quietly refused. */
const says = (from, to, text) => {
  const out = JSON.parse(execFileSync(HUB, ["cmd", "thread.send", J({ thread: to, text }), "--data", app.hub, "--as-thread-id", from], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  if (out.ok === false) throw new Error(`thread.send: ${J(out).slice(0, 400)}`);
};
const queued = (thread) => app.run(`(__pill.the().row('thread', ${J(thread)})?.queued ?? []).map((q) => q.id)`);

/** The messages in `thread`'s queue made one, put back after its turn failed. `titles`: each sender's, by its thread. */
function putBackTogether(thread, titles) {
  const db = new DatabaseSync(join(app.hub, "record.db"));
  try {
    db.exec("PRAGMA busy_timeout = 5000; BEGIN IMMEDIATE");
    const row = JSON.parse(db.prepare("SELECT body FROM r_thread WHERE id = ?").get(thread).body);
    const all = row.queued;
    const n = all.length;
    const from = [...new Set(all.map((m) => m.by.thread))].map((thread) => ({ kind: "thread", thread }));
    const part = (m, i) => `--- Update ${i + 1}/${n} · "${titles[m.by.thread]}" (${m.by.thread}) · ${new Date(m.at).toISOString().slice(0, 19).replace("T", " ")}Z ---\n${m.text}`;
    const text = `[Combined ${n} queued updates from ${from.length} agent threads (oldest to newest — later updates supersede earlier ones; none from the member):]\n\n${all.map(part).join("\n\n")}`;
    row.queued = [{ ...all[0], id: `failed-${all[0].id}`, text, coalesced_ids: all.slice(1).map((m) => m.id), coalesced_from: from }];
    db.prepare("UPDATE r_thread SET body = ? WHERE id = ?").run(J(row), thread);
    db.exec("COMMIT");
  } finally {
    db.close();
  }
}

const PROBE = `(() => {
  const rows = [...document.querySelectorAll('.th .th-qnext-l > .sys')].map((e) => {
    const tag = e.querySelector('.sys-tag'), who = e.querySelector('.sys-who');
    return { q: e.dataset.q, who: who?.textContent, tag: tag?.textContent, preview: e.querySelector('.sys-pv')?.textContent ?? null, label: e.querySelector('.sys-btn')?.getAttribute('aria-label'),
      buttons: [...e.querySelectorAll('.sys-go')].map((b) => b.getAttribute('aria-label')),
      parts: [...e.querySelectorAll('.sys-body > .sys-part')].map((p) => [p.querySelector('.sys-part-h > .ech .echt')?.textContent, (p.querySelector('.sys-part-h > .ts')?.getBoundingClientRect().width ?? 0) > 0, [...p.children].slice(1).map((x) => x.textContent).join(' ').trim()]),
      raw: /Combined \\d|--- Update/.test(e.querySelector('.sys-body')?.textContent ?? ''), h: Math.round(e.querySelector('.sys-h').getBoundingClientRect().height), cut: [who, tag].some((x) => x && x.scrollWidth > x.clientWidth + 1) };
  });
  const list = document.querySelector('.th .th-qnext-l');
  return { rows, flow: [...document.querySelectorAll('.th .msgs .sys-ag .sys-who')].map((e) => e.textContent), bar: list.offsetWidth - list.clientWidth, more: list.scrollHeight - list.clientHeight, top: Math.round(list.scrollTop), hScroll: document.documentElement.scrollWidth - innerWidth };
})()`;

async function shoot(name, open) {
  await sleep(400);
  const said = await app.run(PROBE);
  const { data } = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  writeFileSync(join(OUT, `${name}.png`), Buffer.from(data, "base64"));
  console.log(`shot ${name}.png ${J(said)}`);
  const [batch, one] = said.rows;
  const bad = (m) => (fails.push(`${name}: ${m}`), console.log(`FAIL ${name}: ${m}`));
  if (said.rows.length !== 2) return bad(`${said.rows.length} rows, not 2`);
  if (batch.who !== "Agent messages" || batch.tag !== "3") bad(`the batch reads ${J([batch.who, batch.tag])}`);
  if (batch.label !== `3 queued agent messages from ${DOCS}, ${API}`) bad(`the batch is named ${J(batch.label)}`);
  if (batch.preview !== (open ? null : `${DOCS}, ${API}`)) bad(`its senders read ${J(batch.preview)}`);
  if (J(batch.buttons) !== J(["Remove all 3 from queue"])) bad(`its buttons are ${J(batch.buttons)}`);
  if (J(batch.parts) !== J(open ? SAID.map(([who, words]) => [who, true, words]) : [])) bad(`its messages read ${J(batch.parts)}`);
  if (batch.raw) bad("the lines written for the model show");
  if (said.flow.length) bad(`drawn in the transcript too: ${J(said.flow)}`);
  if (said.bar > 0) bad(`a scrollbar takes ${said.bar}px of the list`);
  if (one.who !== "Release notes") bad(`the other row is ${J(one.who)}'s`);
  if (batch.cut) bad("its name or tag is cut");
  if (said.hScroll > 0) bad(`the page scrolls sideways by ${said.hScroll}px`);
}

try {
  const [docs, api, notes] = [DOCS, API, "Release notes"].map(newThread);
  const ids = { [DOCS]: docs, [API]: api };
  for (const f of FRAMES) {
    for (const [mode, look] of [["ink", "dark"], ["paper", "light"]]) {
      const T = newThread("Release prep");
      await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 0, mobile: f.finger });
      if (f.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}` });
      await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)} && !!__pill.the().row('thread', ${J(T)})`, 30_000);
      await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(T)} } })`);
      await app.until(`!!document.querySelector('#th-title')`, 20_000);
      await app.run(`__pill.the().send("thread.send", { thread: ${J(T)}, text: ${J(LIVE_ASK)} }).answer`);
      await app.until(`__pill.the().row('thread', ${J(T)})?.state === 'running' && !!document.querySelector('.th .msgs > .live')`, 30_000);
      // The turn has its own message before the queue is touched.
      await app.until(`(__pill.the().row('thread', ${J(T)})?.queued ?? []).length === 0`, 15_000);
      for (const [who, words] of SAID) says(ids[who], T, words);
      await app.until(`(__pill.the().row('thread', ${J(T)})?.queued ?? []).length === ${SAID.length}`, 10_000);
      putBackTogether(T, { [docs]: DOCS, [api]: API });
      says(notes, T, "The release notes are drafted and wait on the runbook page.");
      await app.until(`(__pill.the().row('thread', ${J(T)})?.queued ?? []).some((q) => (q.coalesced_from ?? []).length === 2)`, 10_000);
      if ((await queued(T)).length !== 2) throw new Error(`the queue holds ${J(await queued(T))}`);
      await app.run(`document.querySelector('.th .th-qnext-h').click()`);
      await app.until(`document.querySelectorAll('.th .th-qnext-l > .sys').length > 0`, 5_000);
      await shoot(`${f.name}-${look}-queued`);
      await app.run(`document.querySelector('.th .th-qnext-l .sys-btn').click()`);
      await app.until(`!!document.querySelector('.th .th-qnext-l .sys[data-open]')`, 5_000);
      await shoot(`${f.name}-${look}-queued-open`, true);
      if (f.name !== "phone") continue;
      await app.run(`(() => { const l = document.querySelector('.th .th-qnext-l'); l.scrollTop = l.scrollHeight; })()`);
      await shoot(`${f.name}-${look}-queued-open-end`, true);
    }
  }
} finally {
  await app.close();
}
if (fails.length) process.exit(1);
