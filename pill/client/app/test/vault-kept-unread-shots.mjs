#!/usr/bin/env node
// A kept value that no longer reads as its kind, on the real app and a real hub: a login of the owner's own and a card, each
// with a cut value sealed beneath what is noted of it, and a login of a password manager's two-way source. What Edit login
// and Replace say once the hub refuses, that nothing of them was written, and what Add asks before a login or a card kept
// under its name goes, or a login an agent made moves to its earlier versions. Each at Desktop (1440x900, mouse), Tablet
// (834x1194, finger) and Phone (390x844, finger), in Dark (ink) and Light (paper), and held to its words, their place on
// the screen and the page's width.
//
//   CHROME=… node test/vault-kept-unread-shots.mjs --out /tmp/vault-kept-unread
//   (needs target/release/pill-hub, stand_in_node and a vite build)
//
// Every name and value is made up.

import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { HOVER_FLAGS } from "./browser.mjs";
import { FEATURES, store } from "./vault-agent-world.mjs";
import { J, cmd, connectSource, openVault, press, rows, sleep, stock, vaultApp } from "./vault-password-world.mjs";

const argv = process.argv.slice(2);
const OUT = argv.includes("--out") ? argv[argv.indexOf("--out") + 1] : "/tmp/vault-kept-unread";
mkdirSync(OUT, { recursive: true });

const FRAMES = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
const MODES = [["ink", "dark"], ["paper", "light"]];
const FINGER = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];
const CARD = { cardholder: "A Member", number: ["4242", "4242", "4242", "4242"].join(""), expiry: "1230", cvv: "123" };
const LOGIN = { username: "accounts@example.com", password: "sample-new-0123", url: "portal.example.com" };
const KEPT = "Pill can't read what is saved here, so nothing was changed.";
const CASES = [
  { state: "login", name: "BANK_LOGIN", typed: { password: LOGIN.password }, sheet: ".vt-edit", button: "Save", says: `${KEPT} Delete it, then add it again.` },
  { state: "card", name: "FUEL_CARD", typed: CARD, sheet: ".vt-replace", button: "Replace", says: `${KEPT} Delete it, then add it again.` },
  { state: "synced", name: "NORTHWIND_PORTAL", typed: { password: LOGIN.password }, sheet: ".vt-edit", button: "Save", says: `${KEPT} Change it in Bitwarden, then sync.` },
  { state: "add-login", adds: "Password", label: "Supplier login", typed: LOGIN, asks: "The login kept under this name goes for good. Any notes and one-time code stay." },
  { state: "add-card", adds: "Card", label: "Travel card", typed: CARD, asks: "The card kept under this name goes for good. Any billing details and notes stay." },
  { state: "add-earlier", adds: "Password", label: "Dashboard login", typed: LOGIN, asks: "The value kept under this name moves to Version history." },
];

const file = (hub, use) => {
  const db = new DatabaseSync(join(hub, "keys.db"));
  try {
    db.exec("PRAGMA busy_timeout = 10000");
    return use(db);
  } finally {
    db.close();
  }
};
/** Keeps `text` as plain words, then notes it as `kind`: a login or a card whose value was cut short. */
function cut(hub, name, kind, label, meta, text) {
  cmd(hub, "secret.save", { name, kind: "api_key", label, value: text });
  file(hub, (db) => db.prepare("UPDATE secret_meta SET kind = ?, meta_json = ? WHERE name = ?").run(kind, J(meta), name));
}
const version = (hub, name) => file(hub, (db) => db.prepare("SELECT version FROM secret WHERE name = ?").get(name).version);

const faults = [];
let n = 0;
for (const finger of [false, true]) {
  const frames = FRAMES.filter((f) => f.finger === finger);
  const app = await vaultApp({ offered: false, features: FEATURES, width: frames[0].width, height: frames[0].height, chrome: finger ? FINGER : HOVER_FLAGS });
  try {
    const { thread } = stock(app);
    // An agent's own, kept as it keeps one: written over, its earlier version stays.
    store(app, thread, "DASHBOARD_LOGIN", "password", J({ username: "metrics-bot@example.com", password: "sample-agent-0123", urls: ["https://dashboard.example.com"] }), { label: "Dashboard" });
    cut(app.hub, "BANK_LOGIN", "password", "Bank", { username: LOGIN.username, urls: ["https://bank.example.com"] }, '{"v":2,"kind":"password","password":"sample-kept-0123","notes":"cut sho');
    cut(app.hub, "FUEL_CARD", "card", "Fuel card", { brand: "visa", last4: "4242", exp_month: 12, exp_year: 2030, cardholder: "A Member" }, '{"v":1,"kind":"card","cardholder":"A Member","notes":"cut sho');
    cut(app.hub, "NORTHWIND_PORTAL", "password", "Northwind portal", { username: LOGIN.username, urls: ["https://portal.northwind.example"] }, '{"v":2,"kind":"password","password":"sample-kept-0123","notes":"cut sho');
    // Its manager's, as a sync would have noted it: the source never syncs here, so nothing mends it.
    const { id } = connectSource(app);
    cmd(app.hub, "vault.source_update", { id, direction: "two_way" });
    file(app.hub, (db) => db.prepare("UPDATE secret_meta SET source_id = ?, external_id = 'bwitem0001', external_hash = 'made-up', synced_hash = 'made-up', synced_at = ?, read_only = 0, sync_state = 'synced' WHERE name = 'NORTHWIND_PORTAL'").run(id, Date.now()));
    const was = Object.fromEntries(CASES.filter((c) => c.name).map((c) => [c.name, version(app.hub, c.name)]));
    const fill = async (sheet, typed) => {
      for (const [key, text] of Object.entries(typed)) {
        const field = `document.querySelector(${J(`${sheet} [data-key="${key}"] :is(input, textarea)`)})`;
        await app.until(`!!${field}`, 10_000);
        await app.run(`(${field}.focus(), true)`);
        await app.send("Input.insertText", { text });
      }
    };
    for (const f of frames) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: f.finger });
      if (f.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      // A finger's screen keeps no strip for a scrollbar; a mouse's shows its own.
      await app.send("Emulation.setScrollbarsHidden", { hidden: f.finger });
      for (const [mode, light] of MODES) for (const c of CASES) {
        const at = `${c.state}-${f.name}-${light}`;
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: light }] });
        await app.send("Page.navigate", { url: "about:blank" });
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
        let line;
        if (c.adds) {
          await openVault(app);
          await app.until("document.querySelectorAll('.vt-r').length >= 4 && !!document.querySelector('.vt-add-b')", 20_000);
          await app.run("(document.querySelector('.vt-add-b').click(), true)");
          await app.until("!!document.querySelector('.u-menu-i')", 5_000);
          await app.run(`([...document.querySelectorAll('.u-menu-i')].find((x) => x.textContent.trim() === ${J(c.adds)}).click(), true)`);
          await app.until("!!document.querySelector('.vt-add #vt-label')", 10_000);
          await app.run("(document.querySelector('#vt-label').focus(), true)");
          await app.send("Input.insertText", { text: c.label });
          await fill(".vt-add", c.typed);
          await app.run(press(".vt-add", "Save"));
          await app.until("!!document.querySelector('.u-confirm')", 10_000);
          line = `[...document.querySelectorAll('.u-confirm *')].filter((e) => e.textContent.trim() === ${J(c.asks)}).at(-1)`;
          if (!(await app.run(`!!${line}`))) {
            faults.push(`${at}: asks ${J(await app.run("document.querySelector('.u-confirm').textContent"))}`);
            line = "document.querySelector('.u-confirm')";
          }
        } else {
          await openVault(app, c.name);
          await app.until("!!document.querySelector('.vt-edit-b')", 20_000);
          await app.run("(document.querySelector('.vt-edit-b').click(), true)");
          await fill(c.sheet, c.typed);
          await app.run(press(c.sheet, c.button));
          line = `document.querySelector(${J(`${c.sheet} .u-note.fault:not([hidden])`)})`;
          await app.until(`!!${line}?.textContent.trim()`, 20_000);
          const said = await app.run(`${line}.textContent.trim()`);
          if (said !== c.says) faults.push(`${at}: says ${J(said)}`);
          if (version(app.hub, c.name) !== was[c.name]) faults.push(`${at}: it was written over`);
        }
        await app.run("(document.activeElement?.blur(), document.fonts.ready.then(() => true))");
        await sleep(700);
        const seen = await app.run(`(() => { const e = ${line}; const r = e.getBoundingClientRect(); const on = (y) => { const p = document.elementFromPoint(r.left + r.width / 2, y); return e.contains(p) || p?.contains(e); }; return r.width > 0 && r.top >= 0 && r.bottom <= innerHeight && on(r.top + 3) && on(r.bottom - 3); })()`);
        if (!seen) faults.push(`${at}: its words are not on the screen`);
        if (await app.run("document.documentElement.scrollWidth > innerWidth + 1")) faults.push(`${at}: sideways scroll`);
        await app.shot(join(OUT, `${at}.png`));
        n++;
      }
    }
    if (rows(app.hub, "workspace")[0].vault_sources[0].status.pending_writebacks) faults.push("a change is owed to its manager");
  } finally {
    await app.close();
  }
}
console.log(`vault-kept-unread-shots: ${n} shots in ${OUT}`);
for (const fault of faults) console.log(`  ✖ ${fault}`);
process.exit(faults.length || n !== FRAMES.length * MODES.length * CASES.length ? 1 : 0);
