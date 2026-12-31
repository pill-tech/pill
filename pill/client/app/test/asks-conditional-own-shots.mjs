#!/usr/bin/env node
// The contact sheet of a part asked only under an earlier answer (UI Quality Gate, layer 3), on the real app and a real
// hub: a secret before anything is sent (the choice with a comment, the secret filled), after one press of Save secret,
// and with the choice answered first; the card in its thread; on an answered ask, an email draft (as written, and with
// edits that can no longer be saved) and a lease with its vault locked (and its words open); and a press that was not
// sent, another question changed by the asker while it waited. Desktop (1440x900, mouse), Tablet (834x1194, finger) and
// Phone (390x844, finger), in Dark (ink) and Light (paper). Each frame has a hub of its own, so its names are plain ones
// and several run side by side (`--only phone-dark`). Each picture is measured: no sideways scroll, every control of the
// part at least 44px tall under a finger, no thread shown as failed; and on the phone, the saved receipt clear of a 34px
// home indicator.
//
//   CHROME=/path/to/chrome node test/asks-conditional-own-shots.mjs --out /tmp/conditional-own [--only tablet-light]

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { HOVER_FLAGS, openApp } from "./browser.mjs";
import { J, WHEN, askRow, barSend, cmd, errOf, field, fillSecret, fromList, hang, lag, open, part, press, raise, rows, save, secretPart, sent, sleep, typeIn, view, waitFor, writeComment } from "./conditional-own-world.mjs";

const argv = process.argv.slice(2);
const arg = (name, or) => (argv.includes(name) ? argv[argv.indexOf(name) + 1] : or);
const OUT = arg("--out", "/tmp/conditional-own");
const ONLY = arg("--only", "");
mkdirSync(OUT, { recursive: true });
const FINGER = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];
const SIZES = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
const FRAMES = SIZES.flatMap((s) => [
  { ...s, mode: "ink", tag: `${s.name}-dark` },
  { ...s, mode: "paper", tag: `${s.name}-light` },
]).filter((f) => !ONLY || f.tag === ONLY);
if (!FRAMES.length) throw new Error(`no frame named ${ONLY}`);
/** An iPhone's home-indicator room, which a headless browser reports as none. */
const HOME_BAR = 34;
const NAME = "telegram-app";
const TITLE = "Telegram sign-in";
/** Every box round `e` that scrolls, scrolled to its very end. */
const TO_END = `((e) => { for (; e; e = e.parentElement) if (e.scrollHeight > e.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(e).overflowY)) e.scrollTop = e.scrollHeight; })`;
let bad = 0;

for (const f of FRAMES) {
  const audit = [];
  const app = await openApp({ width: f.width, height: f.height, webgl: true, chrome: f.finger ? FINGER : HOVER_FLAGS, room: 64 });
  try {
    await app.listen();
    // A thread of its own at Home, on a model the demo serves (the seeded one's provider is switched off, so it fails).
    cmd(app.hub, "thread.create", { title: "Telegram setup", harness: "claude-code" });
    const thread = rows(app.hub, "thread").find((t) => t.title === "Telegram setup" && !t.project).id;
    await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 0, mobile: f.finger });
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: f.finger, maxTouchPoints: f.finger ? 5 : 1 });
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${f.mode === "paper" ? "?mode=paper" : ""}#/inbox` });
    await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(f.mode)}`, 30_000);
    await sleep(900);

    /** One picture: `where` brought into view at `block`, `scope` measured; `more` adds what it found to the audit. */
    const shot = async (label, scope, where, block = "center", more = "null") => {
      const see = where === "latest" ? `(() => { document.querySelector('.desk-dn')?.click(); return true; })()` : `(() => { const e = ${where}; e?.closest('.msgs')?.dispatchEvent(new WheelEvent('wheel', { deltaY: -300, bubbles: true })); e?.scrollIntoView({ block: ${J(block)} }); if (${J(block)} === 'end') { ${TO_END}(e); } return true; })()`;
      await app.run(see);
      // A toast stands over the page's top: put away, so nothing of the ask is hidden.
      await app.run(`(() => { document.activeElement?.blur?.(); for (const b of document.querySelectorAll('button.u-toast-x')) b.click(); return true; })()`);
      await sleep(600);
      // A thread keeps to its end as its cards grow: scrolled again, as a reader does, just before the picture.
      await app.run(see);
      await sleep(250);
      const file = `${f.tag}-${label}.png`;
      await app.shot(join(OUT, file));
      const found = await app.run(`(() => {
        const d = document.documentElement;
        const controls = [...(${scope}?.querySelectorAll('.um-secret-bar button, .um-secret-typed input, .nip-acts button, .akv-ctl button') ?? [])].filter((b) => b.getClientRects().length);
        return {
          sideways: d.scrollWidth > innerWidth + 1,
          small: controls.filter((b) => b.getBoundingClientRect().height < 44).map((b) => (b.textContent.trim() || b.getAttribute('aria-label') || b.id) + ' ' + Math.round(b.getBoundingClientRect().height)),
          words: controls.filter((b) => b.textContent.trim() === 'Answer in words').map((b) => Math.round(b.getBoundingClientRect().height)),
          failed: [...document.querySelectorAll('.th-word')].some((w) => w.textContent.trim() === 'Failed'),
          // A closed ask's badge stands on the middle of the line that says where it is from (wide, one line).
          badgeOff: (() => { const b = ${scope}?.querySelector('.akv-m>.akv-st'), o = ${scope}?.querySelector('.akv-m>.akv-from'); if (!b?.getClientRects().length || !o) return null; const x = b.getBoundingClientRect(), y = o.getBoundingClientRect(); const mid = (z) => z.top + z.height / 2; return y.left >= x.right ? Math.round((mid(x) - mid(y)) * 10) / 10 : null; })(),
          more: ${more},
        };
      })()`);
      audit.push({ file, ...found, small: f.finger ? found.small : [] });
      console.log(`shot: ${file}`);
    };
    /** The phone's home indicator, on or off; how far `el` then stands above the screen's foot, the page at its end. */
    const homeBar = (on) => app.run(`(() => { document.getElementById('shot-home-bar')?.remove(); if (${on}) { const s = document.createElement('style'); s.id = 'shot-home-bar'; s.textContent = ':root{--u-safe-b:${HOME_BAR}px}'; document.head.append(s); } return true; })()`);
    const aboveFoot = (el) => `(() => { const e = ${el}; ${TO_END}(e); return { aboveFoot: Math.round(innerHeight - e.getBoundingClientRect().bottom) }; })()`;
    const clear = () => { const a = audit.at(-1); a.covered = a.more.aboveFoot < HOME_BAR; };
    const secret = secretPart(NAME);
    const fill = async (id, how = open) => {
      await how(app, id);
      await writeComment(app, id, "Use one key for the whole team.");
      await fillSecret(app, part(id, "p2"));
    };

    // One of its kind saved already, as a member has, for another thread: the secret then offers From vault
    // or New value.
    const brunch = rows(app.hub, "thread").find((t) => t.title === "Weekend plans" && !t.project).id;
    const before = raise(app.hub, brunch, "Calendar sign-in", [secretPart("team-calendar", { label: "Team calendar", what: "The calendar's ID and key", service: "Calendar" })]);
    await open(app, before);
    await fillSecret(app, part(before, "p2"));
    await press(app, save(part(before, "p2")));
    await app.until(sent(part(before, "p2")), 20_000);

    // The card in its thread, its choice just answered: first, while it is the only one there. The phone shows its end.
    const carded = raise(app.hub, thread, TITLE, [secret]);
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } }); true`);
    const card = `document.querySelector(${J(`.th article.ask[aria-label="${TITLE}"]`)})`;
    await app.until(`(() => { const c = ${card}; c?.scrollIntoView({ block: 'center' }); return !!c?.querySelector('.aop-o'); })()`, 30_000);
    await press(app, `[...${card}.querySelectorAll('button')].find((b) => /Choose/.test(b.textContent))`);
    await waitFor("answered", () => askRow(app.hub, carded)?.state === "answered");
    await app.until(`!!${field(card, "api_id")} && /From vault/.test(${card}.textContent)`, 20_000);
    // The answer wakes the thread: shot once its turn is over and has stayed so, the card still there, nothing moving it.
    await app.run(`(() => { window.__calm = 0; const t = setInterval(() => { const w = document.querySelector('.th-word')?.textContent.trim(); window.__calm = w === 'Idle' ? window.__calm + 1 : 0; }, 250); window.__calmStop = () => clearInterval(t); return true; })()`);
    await app.until(`window.__calm >= 20`, 120_000);
    await app.run(`window.__calmStop(); true`);
    if (!(await app.run(`!!${field(card, "api_id")}`))) throw new Error("the card did not outlast its thread's turn");
    // A phone and a tablet show its end, as a reader gets there (Jump to latest): Save secret in full, nothing over it.
    const saveIt = save(card);
    const whole = `(() => { const b = ${saveIt}; const r = b.getBoundingClientRect(); const at = (y) => b.contains(document.elementFromPoint(r.left + r.width / 2, y)); return { saveWhole: at(r.top + 2) && at(r.bottom - 2) }; })()`;
    await shot("d-thread-card", card, f.finger ? "latest" : card, "start", whole);
    if (!audit.at(-1).more.saveWhole) audit.at(-1).covered = true;

    // The choice first, from the bar.
    const first = raise(app.hub, thread, TITLE, [secret]);
    await fill(first);
    await press(app, barSend(first));
    await waitFor("answered", () => askRow(app.hub, first)?.state === "answered");
    await app.until(`${view(first)}?.dataset.state === 'answered' && !!${field(part(first, "p2"), "api_id")}`, 20_000);
    await shot("c-choice-answered-secret-ready", view(first), part(first, "p2"));

    // On an answered ask: a draft read as written, and a lease its locked vault cannot give, its words then opened.
    const late = (title, p2) => {
      const id = raise(app.hub, thread, title, [{ id: "p2", required: false, when: WHEN, ...p2 }]);
      const out = cmd(app.hub, "ask.answer", { ask: id, part: "p1", value: { kind: "chosen", options: ["app"] } });
      if (out.ok === false) throw new Error(J(out).slice(0, 400));
      return id;
    };
    const draft = { kind: "outward_draft", channel: "email", to: ["dana@example.com"], subject: "The new sign-in", body: "It ships on Friday." };
    const drawn = (id) => `${view(id)}?.dataset.state === 'answered' && !!${part(id, "p2")}?.querySelector('.nip-acts button')`;
    const email = late("Tell Dana about sign-in", draft);
    await open(app, email, drawn(email));
    await shot("e-late-draft", view(email), part(email, "p2"));
    const lease = late("Lend the Telegram key", { kind: "secret_lease", vault_integration: "bitwarden", item_name: "Telegram app key", target_host: "api.telegram.org", ttl_secs: 600, why: "Sign members in" });
    await open(app, lease, drawn(lease));
    await shot("f-late-lease-locked", view(lease), part(lease, "p2"));
    await press(app, `[...${part(lease, "p2")}.querySelectorAll('.akv-ctl button')].find((b) => b.textContent.trim() === 'Answer in words')`);
    await app.until(`!!${part(lease, "p2")}?.querySelector('.akv-ctl form :is(input, textarea)')`, 10_000);
    // The open field at full strength: its own colour, its placeholder readable on it, a finger's height on touch.
    const look = `(() => {
      const input = ${part(lease, "p2")}.querySelector('.akv-ctl form input'), box = input.closest('.comp');
      const px = (c) => { const x = Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d'); x.fillStyle = c; x.fillRect(0, 0, 1, 1); return [...x.getImageData(0, 0, 1, 1).data]; };
      const on = (top, under) => top.slice(0, 3).map((v, i) => v * (top[3] / 255) + under[i] * (1 - top[3] / 255));
      const lum = (c) => { const [r, g, b] = c.map((v) => ((v /= 255) <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
      let opacity = 1; for (let e = input; e; e = e.parentElement) opacity *= Number(getComputedStyle(e).opacity);
      const field = px(getComputedStyle(box).backgroundColor);
      const ph = getComputedStyle(input, '::placeholder'), ink = px(ph.color); ink[3] *= Number(ph.opacity);
      const [a, b] = [lum(on(ink, field)), lum(field.slice(0, 3))].sort((x, y) => y - x);
      return { field: '#' + field.slice(0, 3).map((v) => v.toString(16).padStart(2, '0')).join(''), opacity, contrast: Math.round(((a + 0.05) / (b + 0.05)) * 100) / 100, height: Math.round(input.getBoundingClientRect().height) };
    })()`;
    await shot("g-late-lease-words-open", view(lease), `${part(lease, "p2")}.querySelector('.akv-ctl')`, "center", look);
    const { field: fill1, opacity, contrast, height } = audit.at(-1).more;
    if (fill1 !== (f.mode === "paper" ? "#e7e7e2" : "#1d1e1b") || opacity !== 1 || contrast < 4.5 || (f.finger && height < 44)) audit.at(-1).covered = true;
    if (f.name === "phone") {
      await homeBar(true);
      const send = `${part(lease, "p2")}.querySelector('.akv-ctl form .btn.pri')`;
      await shot("g2-late-lease-words-home-indicator", view(lease), send, "end", aboveFoot(send));
      clear();
      await homeBar(false);
    }

    // A draft edited, then the ask answered under it: the edits can no longer be saved.
    const edited = raise(app.hub, thread, "Tell Dana about sign-in", [{ id: "p2", required: false, ...draft }]);
    await open(app, edited);
    const body = `[...${part(edited, "p2")}.querySelectorAll('textarea')].at(-1)`;
    await app.until(`!!${body}`, 10_000);
    await app.run(`(() => { const t = ${body}; t.focus(); t.setSelectionRange(t.value.length, t.value.length); return true; })()`);
    await app.send("Input.insertText", { text: " Ask me anything." });
    await press(app, barSend(edited));
    await app.until(`${view(edited)}?.dataset.state === 'answered' && (${part(edited, "p2")}?.textContent ?? '').includes("can't be saved now")`, 20_000);
    await shot("h-late-draft-unsaved-edits", view(edited), part(edited, "p2"));

    // Another question changed by the asker while a press waits on the hub's record: nothing goes, and the part says so.
    const EXTRA = { id: "extra", kind: "text", question: "Anything else to know?", required: false };
    const does = (name, args) => {
      const out = cmd(app.hub, name, args);
      if (out.ok === false) throw new Error(J(out).slice(0, 400));
    };
    const moved = raise(app.hub, thread, TITLE, [secretPart(NAME, { required: true, when: undefined }), EXTRA]);
    const extra = `${part(moved, "extra")}?.querySelector('textarea')`;
    await app.run(lag);
    await open(app, moved, `!!${part(moved, "p2")} && !!${extra}`);
    await typeIn(app, extra, "Use the team's phone number");
    await fillSecret(app, part(moved, "p2"));
    await app.run(`window.__held = __pill.the().row('ask', ${J(moved)}); true`);
    does("ask.answer", { ask: moved, part: "p1", value: { kind: "chosen", options: ["app"] } });
    does("ask.update", { ask: moved, replace_parts: [{ ...EXTRA, question: "Anything the team should know?" }], reason: "Asked more plainly." });
    await app.run(hang(moved));
    await press(app, save(part(moved, "p2")));
    await app.until("window.__hung", 10_000);
    await app.run("window.__hear()");
    await app.until(`${errOf(part(moved, "p2"))} !== ''`, 10_000);
    const line = `${part(moved, "p2")}.querySelector('.um-secret-err')`;
    await shot("i-updated-not-sent", view(moved), line, "center", `(() => { const e = ${line}, r = e.getBoundingClientRect(); const over = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); return { said: e.textContent.trim(), whole: e.scrollWidth <= e.clientWidth && r.left >= 0 && r.right <= innerWidth && e.contains(over) }; })()`);
    if (!audit.at(-1).more.whole) audit.at(-1).covered = true;
    does("ask.withdraw", { ask: moved, note: "Shown." });

    // One press, last: it keeps the name the others only propose.
    const one = raise(app.hub, thread, TITLE, [secret]);
    // On a desktop from its row, the Inbox's list beside it, as a member most often opens one.
    const wide = f.name === "desktop";
    await fill(one, wide ? fromList : open);
    if (wide && !(await app.run(`!!document.querySelector('.main.akn button.akr') && !!${view(one)}`))) throw new Error("the ask is not beside the Inbox's list");
    await shot("a1-before-choice", view(one), part(one, "p1"));
    await shot("a2-before-secret", view(one), part(one, "p2"));
    await press(app, save(part(one, "p2")));
    await app.until(sent(part(one, "p2")), 20_000);
    await app.until(`!!${part(one, "p1")}?.querySelector('.akv-o[data-chosen]')`, 20_000);
    await shot("b-after-save", view(one), part(one, "p2"));
    if (f.name === "phone") {
      await homeBar(true);
      const bar = `${part(one, "p2")}.querySelector('.um-secret-bar')`;
      await shot("b2-after-save-home-indicator", view(one), bar, "end", aboveFoot(bar));
      clear();
    }
  } finally {
    await app.close();
  }
  writeFileSync(join(OUT, `audit-${f.tag}.json`), JSON.stringify(audit, null, 2));
  for (const a of audit.filter((x) => x.sideways || x.small.length || x.failed || x.covered || Math.abs(x.badgeOff ?? 0) > 1)) {
    bad++;
    console.log(`✖ ${JSON.stringify(a)}`);
  }
}
process.exit(bad ? 1 : 0);
