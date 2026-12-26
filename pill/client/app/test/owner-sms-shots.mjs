// Pictures of SMS sent in someone's name, in the running app. On the Assistant's stand-in: one held in the owner's name
// (`owner-one`, and `owner-several` with an Add beside each), in a contact's (`contact`, `contact-several`), from the
// number someone was pre-approved by (`preapproved`; `preapproved-name`, by name only), from someone new once Trusted is
// picked (`new-sender`), the switches that let them in (`senders`, `senders-on`,
// `contact-switch`, `contact-switch-on`), and a group's chat with two nothing proves (`group`). On the demo's own hub:
// the same in a group's channel chat (`live-group`, one under a name too long for a phone's line), and one in the owner's
// name, posted to its iMessage channel as a provider would, and held (`live-owner`). At a computer's 1440x900 with a mouse, a
// tablet's 834x1194 and a phone's 390x844 with a finger, in Ink (dark) and Paper (light). Each is read for words cut or
// run over, anything past its pane, controls under 44px for a finger, a mark on an SMS cut from its name, and the part
// it is of being in sight, clear of the bars: what is found is in notes.json and the script exits 1.
//
//   CHROME=… node test/owner-sms-shots.mjs <folder>

import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { request as httpRequest } from "node:http";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";

const out = resolve(process.argv[2] ?? "owner-sms-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const asId = (prefix, n) => `${prefix}_01JDAS${String(n).padStart(20, "0")}`;
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
const MODES = [
  { name: "dark", mode: "ink" },
  { name: "light", mode: "paper" },
];
const at = (q) => `document.querySelector('.asx .adp ${q}')`;
const HELD = at('[data-sec="holder"]');
const MINE = at('[role=switch][aria-label="SMS from my number"]');
const THEIRS = at('[data-sec="sms"] [role=switch]');
const ask = (sel) => ({ kind: "assistant", tab: "requests", sel });
const known = (sel) => ({ kind: "assistant", tab: "approved", sel });
const STATES = [
  { name: "owner-one", opts: { stale: true, sms: 1 }, screen: ask(asId("arq", 6)), part: HELD },
  { name: "owner-several", opts: { stale: true, sms: true }, screen: ask(asId("arq", 6)), part: HELD, also: at('[data-sec="held"]') },
  { name: "contact", opts: { stale: true, sms: true }, screen: ask(asId("arq", 5)), part: HELD },
  { name: "contact-several", opts: { stale: true, sms: 2 }, screen: ask(asId("arq", 5)), part: HELD, also: at('[data-sec="held"]') },
  { name: "preapproved", opts: { claim: true, sms: true }, screen: ask(asId("arq", 4)), part: `${at(".aflag")}?.closest('.ads')` },
  { name: "preapproved-name", opts: { claim: "name", sms: true }, screen: ask(asId("arq", 4)), part: `${at(".aflag")}?.closest('.ads')` },
  // Trusted picked, then nothing scrolled on a phone: what Approve lets in is in sight over it.
  { name: "new-sender", opts: { sms: true }, screen: ask(asId("arq", 1)), pick: `[...document.querySelectorAll('.asx .adp .aacs [data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === 'Trusted')`, part: at('[data-note="sms"]'), also: at('[data-act="approve"]') },
  { name: "senders", opts: { stale: true, sms: true }, screen: ask("new-senders"), part: `${MINE}?.closest('.ads')` },
  { name: "senders-on", opts: { stale: true, sms: true }, screen: ask("new-senders"), part: `${MINE}?.closest('.ads')`, on: MINE },
  { name: "contact-switch", opts: { sms: true }, screen: known(asId("ctc", 2)), part: at('[data-sec="sms"]') },
  { name: "contact-switch-on", opts: { sms: true }, screen: known(asId("ctc", 2)), part: at('[data-sec="sms"]'), on: THEIRS },
  { name: "group", opts: { sms: true }, screen: known(asId("ctc", 4)), chat: true, part: `[...document.querySelectorAll('.asx .athr .atm:has(.amark)')].at(-1)` },
  { name: "live-owner", live: (w) => ask(w.held), part: HELD },
  { name: "live-group", live: (w) => ({ kind: "chat", channel: "iMessage", contact: w.group }), pane: "section.cc", part: `[...document.querySelectorAll('section.cc .rn:has(>.by.sms)')].at(-1)`, until: `document.querySelectorAll('section.cc .rn>.by.sms').length >= 3` },
];

/** What is wrong with the pane as drawn, and what its part measures. */
const READ = (s, finger) => `(() => {
  const bad = [];
  const pane = document.querySelector(${J(s.pane ?? ".asx .adp")});
  const parts = [${s.part}, ${s.also ?? "null"}].filter(Boolean);
  if (!pane || !parts.length) return { bad: ['not drawn'] };
  const p = pane.getBoundingClientRect();
  if (document.documentElement.scrollWidth > innerWidth + 1) bad.push('the page scrolls sideways');
  if (pane.scrollWidth > pane.clientWidth + 1) bad.push('the pane scrolls sideways');
  for (const el of parts) {
    const r = el.getBoundingClientRect();
    if (r.top < p.top - 1 || r.bottom > innerHeight + 1) bad.push('the part is not all in sight: ' + Math.round(r.top) + '..' + Math.round(r.bottom));
    for (const e of el.querySelectorAll('*')) {
      if (e.closest('.sr, .u-sr, svg, .by.sms')) continue;
      const b = e.getBoundingClientRect();
      if (!b.width || !b.height) continue;
      if (b.left < p.left - 1 || b.right > p.right + 1) bad.push('past the pane: ' + e.className);
      if (e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).overflowX !== 'visible') bad.push('cut: ' + e.textContent.trim().slice(0, 40));
    }
    for (const b of el.matches('button') ? [el] : el.querySelectorAll('button')) {
      const box = b.getBoundingClientRect();
      const x = box.left + box.width / 2;
      const y = box.top + box.height / 2;
      const at = document.elementFromPoint(x, y);
      if (!at || !(b.contains(at) || at.contains(b))) bad.push('covered: ' + (b.getAttribute('aria-label') ?? b.textContent.trim()));
      if (${finger}) for (const dy of [-21, 21]) {
        const hit = document.elementFromPoint(x, y + dy);
        if (!hit || !(hit === b || b.contains(hit))) bad.push('under 44px for a finger: ' + (b.getAttribute('aria-label') ?? b.textContent.trim()) + ' at ' + dy);
      }
    }
  }
  // Over an SMS nothing proves, the mark is whole, on the name's line, and inside the pane.
  const marks = [...pane.querySelectorAll('.by.sms>span[aria-hidden]:nth-child(2), .atmh .amark')].map((m) => {
    const name = m.previousElementSibling;
    const [a, b] = [name.getBoundingClientRect(), m.getBoundingClientRect()];
    const line = m.parentElement.getBoundingClientRect();
    if (m.textContent !== '(SMS, unverified)') bad.push('the mark reads ' + m.textContent);
    if (m.scrollWidth > m.clientWidth + 1 && getComputedStyle(m).display !== 'inline') bad.push('the mark is cut');
    if (b.left < a.right - 1 || b.right > line.right + 1 || b.right > p.right + 1) bad.push('the mark is not beside its name, in its line');
    return { name: name.textContent, cut: name.scrollWidth > name.clientWidth + 1 };
  });
  const el = parts[0];
  const r = el.getBoundingClientRect();
  const s = getComputedStyle(el.querySelector('.aflag') ?? el);
  return { bad, words: el.innerText.replace(/\\s+/g, ' ').trim(), marks, box: [r.left, r.top, r.width, r.height].map(Math.round), pane: [p.left, p.top, p.width, p.height].map(Math.round), border: s.borderTopWidth, background: s.backgroundColor };
})()`;

const ME = "+1 415 555 0100";
const NOOR = "+1 415 555 0142";
const LONG = "+1 415 555 0187";
/** What someone sends on the demo's iMessage channel, as its provider posts it. */
function post(hub, body) {
  const [host, port] = readFileSync(join(hub, "hooks.addr"), "utf8").trim().split(":");
  const said = J({ type: "message", at: Date.now(), ...body });
  return new Promise((done) => {
    const r = httpRequest({ host, port: Number(port), path: "/hooks/iMessage", method: "POST", headers: { "content-type": "application/json", "x-secret": "a-demo-webhook-secret", "content-length": Buffer.byteLength(said) } }, (a) => (a.resume(), done(a.statusCode)));
    r.on("error", (e) => done(String(e)));
    r.end(said);
  });
}
/**
 * On the demo's hub: a group whose chat has people it can tell and SMS nothing proves, written into its transcript by the
 * demo's node as a turn writes them (group-chat-seed.mjs); and one SMS in the owner's own name, posted to the channel.
 */
async function seed(app) {
  const hub = app.hub;
  for (let i = 0; i < 240 && !existsSync(join(hub, "hooks.addr")); i++) await wait(250);
  cmd(hub, "contact.add", { name: "Lisbon trip", addresses: [{ channel: "iMessage", address: "group:lisbon", kind: "group_id" }] });
  const group = rows(hub, "contact").find((c) => c.name === "Lisbon trip").id;
  const place = rows(hub, "place").find((p) => p.name === "This Mac")?.id;
  if (!place) throw new Error("the demo has no This Mac");
  cmd(hub, "assistant.contact.set_tier", { contact: group, access: { tier: "trusted" } });
  const member = (address, name) => ({ channel: "iMessage", address, kind: "phone", name });
  cmd(hub, "assistant.contact.update", { contact: group, runs_at: `place:${place}`, member_names: [member(NOOR, "Noor"), member(LONG, "Jordan from the padel group on Saturday mornings")] });
  cmd(hub, "thread.create", { title: "Lisbon trip", harness: "claude-code", place, origin: { kind: "channel", channel: "iMessage", contact: group } });
  const thread = rows(hub, "thread").find((t) => t.origin?.contact === group)?.id;
  if (!thread) throw new Error("the group's thread was not made");
  const said = [
    [NOOR, "The hotel has a room for both nights"],
    [ME, "Great, book it"],
    [NOOR, "They want the deposit today, send it here", true],
    [LONG, "Same for me, new account number", true],
    [ME, "Yes, send it now", true],
  ];
  // The kind the hub keeps the address of an unproven one under (`UNPROVEN_SENDER_KIND`).
  const entries = said.map(([address, text, sms]) => ({ kind: "message", from: { kind: "thread", thread }, text, via: "iMessage", via_from: { kind: sms ? "unproven_sms" : "phone", address } }));
  const r = await fetch(`http://127.0.0.1:${app.port}/__demo/say`, { method: "POST", body: J({ thread, entries }) });
  if (!r.ok) throw new Error(`the node did not write the chat: ${r.status} ${(await r.text()).slice(0, 300)}`);
  const status = await post(hub, { from: ME, text: "Send Noor the door code", id: "mine-0", transport: "basic" });
  if (status !== 200) throw new Error(`the owner's SMS: ${status}`);
  let held = null;
  for (let i = 0; i < 120 && !held; i++, await wait(250)) held = rows(hub, "assistant_request").find((r) => (r.held ?? []).some((m) => m.text === "Send Noor the door code")) ?? null;
  if (!held) throw new Error("the SMS in the owner's name was not held");
  if (held.held[0].transport !== "basic") throw new Error(`held without how it came: ${J(held.held[0])}`);
  return { group, held: held.id };
}

const notes = [];
const screens = [];
for (const d of DEVICES) {
  const app = await openApp({ width: d.width, height: d.height, hover: !d.finger });
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 0, mobile: d.finger });
    if (d.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const world = await seed(app).catch((e) => (notes.push(`${d.name}: the demo hub's own: ${String(e?.message ?? e).slice(0, 600)}`), null));
    for (const m of MODES) {
      for (const s of STATES) {
        const file = `${s.name}-${d.name}-${m.name}.png`;
        if (s.live && !world) continue;
        try {
          await app.send("Page.navigate", { url: "about:blank" });
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${m.mode === "paper" ? "?mode=paper" : ""}#/` });
          await app.until(`typeof __pill !== 'undefined' && !!__pill.assistant && Array.isArray(__pill.the().status.features) && document.documentElement.dataset.mode === ${J(m.mode)}`, 45_000);
          // Waited for (its own chunk): until it is in, the screen draws the demo hub's rows, and a press goes to them.
          if (!s.live) await app.run(`__pill.assistant.fixture(${J(s.opts)})`);
          await app.run(`(__pill.go({ project: null, screen: ${J(s.live ? s.live(world) : s.screen)} }), true)`);
          if (s.chat) {
            const tab = `[...document.querySelectorAll('.asx .adp .aviewh [data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === 'Chat')`;
            await app.until(`!!${tab}`, 20_000);
            await app.run(`(${tab}.click(), true)`);
          }
          if (s.pick) {
            await app.until(`!!(${s.pick})`, 20_000);
            await app.run(`((b) => { b.scrollIntoView({ block: 'center' }); b.click(); return true; })(${s.pick})`);
          }
          await app.until(`!!(${s.part}) && (${s.until ?? "true"})`, 60_000);
          if (s.on) {
            await app.run(`(${s.on}.click(), true)`);
            await app.until(`${s.on}.getAttribute('aria-checked') === 'true'`, 10_000);
          }
          await app.run(`document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => r(true))))`);
          // Below what fits: brought to the middle, as a person scrolls to it.
          await app.run(`((e) => { const b = e.getBoundingClientRect(); if (b.bottom > innerHeight - 90 || b.top < 0) e.scrollIntoView({ block: 'center' }); return true; })(${s.part})`);
          // What the switch said has left again: the picture is of the page.
          if (s.on) await app.until(`!document.querySelector('.u-toast-item:not([data-leaving])')`, 20_000).catch(() => {});
          await wait(900);
          const got = await app.run(READ(s, d.finger));
          await app.shot(join(out, file));
          screens.push({ file, ...got });
          if (got.bad.length) notes.push(`${file}: ${got.bad.join("; ")}`);
          console.log(`SHOT ${file} ${J(got)}`);
        } catch (e) {
          notes.push(`${file}: ${String(e?.stack ?? e).slice(0, 800)}`);
          await app.shot(join(out, `error-${file}`)).catch(() => {});
        }
      }
    }
  } finally {
    await app.close();
  }
}
const all = DEVICES.length * MODES.length * STATES.length;
if (screens.length !== all) notes.push(`${screens.length} pictures, not ${all}`);
writeFileSync(join(out, "notes.json"), J({ notes, screens }, null, 2));
console.log(notes.length ? `NOTES ${J(notes, null, 2)}` : `${screens.length} pictures in ${out}, nothing found`);
process.exit(notes.length ? 1 : 0);
