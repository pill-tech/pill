#!/usr/bin/env node
// A synced login the hub cannot read the sync of (`provenance_unread`, SEC-7A), on the real app and a real hub: logins its own
// 1Password adapter synced (vault-agent-world.mjs), then their provenance made unreadable in the demo's own `keys.db`, as
// the hub's tests do (`vault_sync/tests.rs`). In the table, on its own page with its source known and not, as it is
// deleted, what its source says of them once synced (the strip, the Sources tab, its page and its list of them, Sync now), alone and beside a change its manager refused, still tried again and then given up on, and
// the composer's `/vault` picker, which leaves both out, and with nothing else kept says so, at Desktop (1440x900, mouse), Tablet (834x1194, finger) and Phone (390x844, finger), Dark (ink) and Light
// (paper). With `--retake`, each of them taken again from its manager (`vault.item_retake`): its page, its source's, the two
// questions, what the hub then keeps of it, and why a Disconnect that keeps its logins is refused meanwhile. What each page says and offers is checked against what the hub takes; any that is wrong fails the run.
//
//   CHROME=… node test/vault-unread-shots.mjs --out /tmp/vault-unread [--tag before-] [--no-check] [--refused | --retake]
//   (`--refused`: only what is said beside a change its manager refused; `--retake`: only a login taken again)
//   (needs target/release/pill-hub, stand_in_node and a vite build)

import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { HOVER_FLAGS } from "./browser.mjs";
import { J, cmd, goTo, openVault, rows, sleep, vaultAt } from "./vault-password-world.mjs";
import { FEATURES, agentVaultApp, stockAgents } from "./vault-agent-world.mjs";

const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const OUT = flag("out", "/tmp/vault-unread");
const TAG = flag("tag", "");
const CHECK = !argv.includes("--no-check");
const REFUSED = argv.includes("--refused");
const RETAKE = argv.includes("--retake");
const FRAMES = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
const FINGER = ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"];
mkdirSync(OUT, { recursive: true });

/** What else its password manager holds, read well: named after the two that are not (`unread` takes the first by name). */
const MORE = [
  { id: "opstatus0001", title: "Statuspage", user: "status@northwind.example", url: "https://manage.statuspage.io" },
  { id: "optypefm0001", title: "Typeform", user: "forms@northwind.example", url: "https://typeform.com" },
  { id: "opzendsk0001", title: "Zendesk", user: "support@northwind.example", url: "https://northwind.zendesk.com" },
];
/** The name a login of its password manager's is kept under, by its id there. */
function named({ hub }, id) {
  const db = new DatabaseSync(join(hub, "keys.db"), { readOnly: true });
  try {
    return db.prepare("SELECT name FROM secret_meta WHERE external_id = ?").get(id).name;
  } finally {
    db.close();
  }
}
/** Makes two logins' provenance unreadable, one's source with it; their names. */
function unread({ hub }) {
  const db = new DatabaseSync(join(hub, "keys.db"));
  try {
    db.exec("PRAGMA busy_timeout = 10000");
    const [known, lost] = db.prepare("SELECT name FROM secret_meta WHERE source_id IS NOT NULL ORDER BY name").all().map((r) => r.name);
    db.prepare("UPDATE secret_meta SET read_only = ? WHERE name = ?").run(new Uint8Array(40).fill(255), known);
    db.prepare("UPDATE secret_meta SET source_id = ? WHERE name = ?").run(new Uint8Array([255]), lost);
    return { known, lost };
  } finally {
    db.close();
  }
}

const failed = [];
let taken = 0;
/** What checks a page and takes its picture, at `f` in `mode`; a check that is wrong is told under `at`. */
function checks(app, f, mode, at) {
  const is = async (what, expr) => {
    if (CHECK && !(await app.run(`!!(${expr})`))) failed.push(`${at}: ${what}`);
  };
  const snap = async (name) => {
    await app.run("document.fonts.ready.then(() => true)");
    await sleep(450);
    await app.run("Promise.race([Promise.allSettled(document.getAnimations().map((a) => a.finished)), new Promise((r) => setTimeout(r, 1500))]).then(() => true)");
    await is(`${name}: scrolls sideways`, "document.documentElement.scrollWidth <= innerWidth + 1");
    const file = `${TAG}${name}-${f.name}-${mode === "ink" ? "dark" : "light"}.png`;
    writeFileSync(join(OUT, file), Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
    taken++;
  };
  return { is, snap };
}
/** How far the words of the button at `sel` stand off its own fill: a contrast ratio. */
const inkOn = (sel) => `(() => { const c = getComputedStyle(document.querySelector(${J(sel)})), lum = (v) => { const [r, g, b] = v.match(/[\\d.]+/g).map((n) => ((n /= 255) <= 0.04045 ? n / 12.92 : ((n + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; }, [hi, lo] = [lum(c.color), lum(c.backgroundColor)].sort((a, b) => b - a); return (hi + 0.05) / (lo + 0.05); })()`;
/** The app opened anew at `f` in `mode`. */
async function drawn(app, f, mode) {
  await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: f.finger });
  if (f.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: mode === "paper" ? "light" : "dark" }] });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);
}

/** What the hub notes of a login in its own `keys.db`, each column with what it is stored as; nothing where it has none. */
function noted({ hub }, name) {
  const db = new DatabaseSync(join(hub, "keys.db"), { readOnly: true });
  try {
    return db.prepare("SELECT typeof(source_id) source_kind, typeof(read_only) read_only_kind, typeof(sync_state) state_kind, CASE WHEN typeof(sync_state) = 'text' THEN sync_state END state, external_id FROM secret_meta WHERE name = ?").get(name) ?? null;
  } finally {
    db.close();
  }
}
/** Sets columns of what is noted of a login. */
function note({ hub }, name, columns) {
  const db = new DatabaseSync(join(hub, "keys.db"));
  try {
    db.exec("PRAGMA busy_timeout = 10000");
    db.prepare(`UPDATE secret_meta SET ${Object.keys(columns).map((c) => `${c} = ?`).join(", ")} WHERE name = ?`).run(...Object.values(columns), name);
  } finally {
    db.close();
  }
}
/** Each of the two taken again, at each of `frames`. */
async function retaken(app, frames, source) {
  const broken = new Uint8Array(40).fill(255);
  const policy = (name) => J(rows(app.hub, "workspace")[0].vault_policies?.[name] ?? null);
  const press = (within, words) => app.run(`(() => { const b = [...document.querySelectorAll(${J(`${within} button`)})].find((x) => x.textContent.trim() === ${J(words)}); b?.click(); return !!b; })()`);
  const title = (words) => `document.querySelector('.u-confirm h2')?.textContent.trim().startsWith(${J(words)})`;
  const toast = (words) => `[...document.querySelectorAll('.u-toast, [class*=toast]')].some((x) => x.textContent.includes(${J(words)}))`;
  const open = async (...path) => {
    await openVault(app, ...path);
    await app.run(`(() => { for (let s = document.querySelector(".vt-area"); s; s = s.parentElement) s.scrollTop = 0; return true; })()`);
  };
  const STRIP = '[data-vault="unread"]';
  for (const f of frames) for (const mode of ["ink", "paper"]) {
    const at = `${f.name} ${mode === "ink" ? "dark" : "light"}, retake`;
    const { is, snap } = checks(app, f, mode, at);
    const wait = (what, expr, ms = 20_000) => app.until(expr, ms).catch(() => failed.push(`${at}: ${what}`));
    // No toast of what was just done is left in the next picture, nor taken for the next one's.
    const quiet = () => wait("a toast or a question is still there", "!document.querySelector('.u-toast-item, .u-confirm')");
    const { known, lost } = unread(app);
    // Whether a change made here is still owed is not known either: that is asked about first.
    note(app, known, { sync_state: broken });
    const had = policy(known);
    cmd(app.hub, "vault.source_sync", { id: source, mode: "pull" });
    await drawn(app, f, mode);

    // Why its source is not disconnected with its logins kept.
    await goTo(app, vaultAt("sources", source));
    await app.until("!!document.querySelector('.vt-sync-b')", 20_000);
    await wait("its source's page has a button for each", "document.querySelectorAll('[data-vault=source-unread] [data-unread] .vt-retake').length === 2");
    await is("each button is in its row, one line high", `[...document.querySelectorAll('[data-unread]')].every((li) => { const a = li.querySelector("button").getBoundingClientRect(), b = li.querySelector(".vt-retake"), r = b.getBoundingClientRect(); return r.left >= a.right - 1 && r.right <= li.getBoundingClientRect().right + 1 && b.scrollWidth <= b.clientWidth + 1; })`);
    await app.run("(document.querySelector('[data-vault=source-unread]').scrollIntoView({ block: 'center' }), true)");
    await snap("retake-source-page");
    await press(".vt-area", "Disconnect");
    await app.until("!!document.querySelector('.u-confirm')", 5_000);
    await press(".u-confirm", "Disconnect");
    await wait("Disconnect says why it is refused", "document.querySelector('.u-confirm [role=alert]')?.textContent.trim() === \"Part of a login can't be read, so Pill can't tell if it was already deleted. Nothing was changed. Turn off “Keep its logins in the vault” to disconnect anyway.\"");
    await snap("retake-disconnect-refused");
    await press(".u-confirm", "Cancel");
    await quiet();

    // From its source's page, the change that may be lost agreed to.
    await app.run(`(document.querySelector('[data-unread=${J(known)}] .vt-retake').click(), true)`);
    await wait("asks about a change made here first", title("Sync "));
    if (noted(app, known)?.state_kind !== "blob") failed.push(`${at}: written over before it was agreed to`);
    await snap("retake-change");
    await press(".u-confirm", "Sync again");
    await wait("says it is synced again", toast("synced again"), 30_000);
    await snap("retake-synced");
    const now = noted(app, known);
    if (now?.state !== "synced" || now.read_only_kind !== "integer" || now.source_kind !== "text") failed.push(`${at}: what the hub keeps of it after: ${J(now)}`);
    if (policy(known) !== had) failed.push(`${at}: its access was ${had}, and is ${policy(known)}`);
    await wait("no longer on its source's list", `!document.querySelector('[data-unread=${J(known)}]')`);
    await quiet();

    // From its own page, its source not known: nothing to ask.
    await open(lost);
    await wait("its page offers it", `!!document.querySelector('${STRIP} .vt-retake')`);
    await is("its button's words stand off its fill", `${inkOn(`${STRIP} .vt-retake`)} >= 4.5`);
    await snap("retake-login");
    await app.run(`(document.querySelector('${STRIP} .vt-retake').click(), true)`);
    await wait("its page says it is synced again", toast("synced again"), 30_000);
    await wait("and offers it no more", `!document.querySelector('${STRIP}')`);
    await quiet();
    await wait("its page says Synced", "document.querySelector('.vt-detail').innerText.includes('Synced')");
    await snap("retake-login-synced");
    if (noted(app, lost)?.source_kind !== "text") failed.push(`${at}: its source is still not known: ${J(noted(app, lost))}`);

    // The strip of one changed in both places, beside it: the same place, the same button.
    note(app, lost, { sync_state: "conflict" });
    await drawn(app, f, mode);
    await open(lost);
    await wait("its page says it was changed in both", "!!document.querySelector('[data-vault=\"conflict\"] .vt-resolve')");
    await is("no toast is over it", "!document.querySelector('.u-toast-item')");
    await snap("conflict-login");
    note(app, lost, { sync_state: "synced" });

    // One its manager has no more: removed from Pill only once agreed to.
    const { external_id } = noted(app, known);
    note(app, known, { read_only: broken, external_id: "opgone000001", synced_hash: "gone" });
    await drawn(app, f, mode);
    await open(known);
    await wait("its page offers it, gone from its manager", `!!document.querySelector('${STRIP} .vt-retake')`);
    await app.run(`(document.querySelector('${STRIP} .vt-retake').click(), true)`);
    await wait("asks before it is removed from Pill", title("Remove "), 30_000);
    await snap("retake-not-found");
    if (f === frames.at(-1) && mode === "paper") {
      await press(".u-confirm", "Remove from Pill");
      await wait("says it is removed", toast("removed from Pill"), 30_000);
      await snap("retake-removed");
      if (noted(app, known)) failed.push(`${at}: still kept after it was removed`);
      if (policy(known) !== "null") failed.push(`${at}: its access is still kept after it was removed`);
    } else {
      await press(".u-confirm", "Cancel");
      await quiet();
      if (!noted(app, known)) failed.push(`${at}: removed though it was not agreed to`);
      note(app, known, { external_id });
      const out = cmd(app.hub, "vault.item_retake", { name: known });
      if (!J(out).includes('"outcome":"taken"')) failed.push(`${at}: its id put back, the hub answers ${J(out)}`);
    }
  }
}
for (const finger of [false, true]) {
  const frames = FRAMES.filter((f) => f.finger === finger);
  const app = await agentVaultApp({ width: frames[0].width, height: frames[0].height, webgl: true, threads: 1, synced: MORE, features: `${FEATURES},composer_superpowers${RETAKE ? ",vault_item_retake" : ""}`, chrome: finger ? FINGER : HOVER_FLAGS });
  try {
    await app.listen();
    const { source } = await stockAgents(app, MORE.length);
    if (RETAKE) {
      await retaken(app, frames, source);
      continue;
    }
    const { known, lost } = unread(app);
    // The hub's own word for it, by a real pull: it went well, but for what it could not read.
    cmd(app.hub, "vault.source_sync", { id: source, mode: "pull" });
    const told = rows(app.hub, "workspace")[0].vault_sources.find((s) => s.id === source).status;
    if (told.last_error_code !== "store_failed" || told.halted || told.consecutive_failures) failed.push(`the hub's status after the pull: ${J(told)}`);
    // Those read, and the one known to be its own.
    if (told.item_count !== MORE.length + 1 || !told.unread) failed.push(`the hub's counts after the pull: ${J(told)}`);
    // What the hub itself does with an edit of either, so no Edit is what its page should say.
    for (const name of [known, lost]) {
      let took = true;
      try {
        cmd(app.hub, "secret.save", { name, kind: "password", replace: true, value: J({ username: "x", password: "made-up", urls: [] }) });
      } catch {
        took = false;
      }
      if (took) failed.push(`the hub took an edit of ${name}`);
    }
    for (const f of REFUSED ? [] : frames) for (const mode of ["ink", "paper"]) {
      const at = `${f.name} ${mode === "ink" ? "dark" : "light"}`;
      const { is, snap } = checks(app, f, mode, at);
      await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: f.finger });
      if (f.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await app.send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: mode === "paper" ? "light" : "dark" }] });
      // The words the last picker was opened with are not this one's.
      await app.run(`(localStorage.removeItem(${J(`pill:draft:${app.world.threads[0]}`)}), true)`);
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main')`, 30_000);

      await openVault(app);
      await app.until("document.querySelectorAll('.vt-r').length >= 10", 20_000);
      // The one whose source is known is that source's; the other may be, by its manager, so it is counted too.
      const SAYS = "2 logins can't be read";
      await is("the strip says how many", `document.querySelector('[data-vault=attention] .vt-strip-s.fault')?.textContent === ${J(SAYS)}`);
      await snap("strip");
      await app.run(`(document.querySelector('.vt-tab[data-tab="sources"]').click(), true)`);
      await app.until(`!!document.querySelector('[data-source=${J(source)}]')`, 10_000);
      await is("the Sources tab says how many, never Synced", `((t) => t.includes(${J(SAYS)}) && !t.includes("Synced"))(document.querySelector('[data-source=${J(source)}]').textContent)`);
      await is("the Sources tab: its words are not cut", `[...document.querySelectorAll('[data-source=${J(source)}] *')].every((e) => !e.textContent.includes(${J(SAYS)}) || e.scrollWidth <= e.clientWidth + 1 || getComputedStyle(e).display === "inline")`);
      await snap("sources");
      await app.run(`(document.querySelector('.vt-tab[data-tab="all"]').click(), true)`);
      await goTo(app, vaultAt("sources", source));
      await app.until("!!document.querySelector('.vt-sync-b')", 20_000);
      await is("its page says how many", `document.querySelector('.vt-health.fault')?.textContent === ${J(SAYS)}`);
      await is("its page lists both", `JSON.stringify([...document.querySelectorAll('[data-vault=source-unread] [data-unread]')].map((x) => x.dataset.unread).sort()) === ${J(J([known, lost].sort()))}`);
      await snap("source-page");
      // One of them opened, and back: the keyboard is on its row again.
      await app.run(`(document.querySelector('[data-unread=${J(lost)}] button').click(), true)`);
      await app.until(`document.querySelector('.vt-area .vt-nm')?.textContent === ${J(lost)}`, 20_000).catch(() => failed.push(`${at}: its row does not open ${lost}`));
      await app.run("(history.back(), true)");
      await app.until("!!document.querySelector('[data-vault=source-unread]')", 20_000);
      await app.until(`document.activeElement?.dataset.detailKey === ${J(`vault:${lost}`)}`, 3_000).catch(() => failed.push(`${at}: Back does not return to its row`));
      await app.run("(document.activeElement?.blur(), true)");
      await app.run("(document.querySelector('.vt-sync-b').click(), true)");
      await app.until(`[...document.querySelectorAll('.u-toast, [class*=toast]')].some((x) => x.textContent.includes(${J(SAYS)}))`, 20_000).catch(() => failed.push(`${at}: Sync now does not say how many`));
      await snap("source-synced");
      // Gone before the next picture.
      await app.until("!document.querySelector('.u-toast-item')", 15_000).catch(() => failed.push(`${at}: a toast is still there`));
      await openVault(app);
      await app.until("document.querySelectorAll('.vt-r').length >= 10", 20_000);
      for (const name of [known, lost]) await is(`${name}'s row says its status`, `document.querySelector('.vt-r[data-secret=${J(name)}] .vt-r-st.fault')?.textContent === "Can't be read"`);
      for (const name of [known, lost]) await is(`${name}'s row says nothing of who may use it`, `!document.querySelector('.vt-r[data-secret=${J(name)}] :is(.vt-c-alw, .vt-r-a)')?.textContent.trim()`);
      await app.run(`(document.querySelector('.vt-r[data-secret=${J(lost)}]').scrollIntoView({ block: "center" }), true)`);
      await snap("table");
      for (const [as, name] of [["source-known", known], ["source-unknown", lost]]) {
        await openVault(app, name);
        await app.until(`document.querySelector('.vt-area .vt-nm')?.textContent === ${J(name)}`, 20_000);
        await app.run(`(() => { for (let s = document.querySelector(".vt-area"); s; s = s.parentElement) s.scrollTop = 0; return true; })()`);
        await is(`${as}: its sync is not known`, `document.querySelector('[data-vault=provenance] .fault')?.textContent === "Can't be read"`);
        await is(`${as}: never Synced`, `!document.querySelector('.vt-detail').innerText.includes("Synced")`);
        await is(`${as}: the name agents ask for breaks at a slash alone`, `(() => { const c = document.querySelector('.vt-area .vt-nm'), one = parseFloat(getComputedStyle(c).lineHeight); return c.children.length > 1 && [...c.children].every((p) => p.offsetHeight < one * 1.5); })()`);
        await is(`${as}: Access ${as === "source-known" ? "as set" : "Unknown"}`, as === "source-known" ? `!!document.querySelector('[data-vault=access] [data-grant=assistant]') && !document.querySelector('[data-vault=access-unknown]')` : `document.querySelector('[data-vault=access-unknown]')?.textContent === "AccessUnknown" && !document.querySelector('[data-vault=access]') && !document.querySelector('.vt-detail').innerText.includes("Ask each time")`);
        await is(`${as}: no Edit`, "!document.querySelector('.vt-edit-b')");
        await is(`${as}: its name whole in the table`, `(() => { const n = document.querySelector('.vt-r[data-secret=${J(name)}] .vt-name-n'); return !n?.clientWidth || n.scrollWidth <= n.clientWidth + 1; })()`);
        await snap(as);
        await app.run("(document.querySelector('.vt-more-b')?.click(), true)");
        await sleep(400);
        await is(`${as}: Delete ${as === "source-known" ? "not offered" : "offered"}`, `[...document.querySelectorAll('.u-menu-i')].some((x) => x.textContent.trim() === "Delete login") === ${as === "source-unknown"}`);
        await snap(`${as}-menu`);
        if (as === "source-unknown") {
          await app.run(`([...document.querySelectorAll('.u-menu-i')].find((x) => x.textContent.trim() === "Delete login").click(), true)`);
          await app.until("!!document.querySelector('.u-confirm')", 5_000);
          await snap("source-unknown-delete");
        }
        for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
        await app.until("!document.querySelector('.u-confirm, .u-menu-i')", 5_000);
      }
      // Deleted with one of the owner's own: which of the two may come back.
      await openVault(app);
      await app.until(`!!document.querySelector('.vt-r[data-secret=${J(lost)}]')`, 20_000);
      if (f.name === "phone") {
        await app.run("(document.querySelector('.vt-view').click(), true)");
        await app.until("!!document.querySelector('.u-menu')", 5_000);
        await app.run(`([...document.querySelectorAll('.u-menu button, .u-menu-i')].find((x) => x.textContent.trim() === "Select items").click(), true)`);
        await app.until("!!document.querySelector('.vt-led[data-pick]')", 5_000);
      }
      for (const name of [lost, "GITHUB_LOGIN"]) await app.run(`(document.querySelector('.vt-r[data-secret=${J(name)}] .vt-ck input').click(), true)`);
      await app.until("document.querySelectorAll('.vt-r[data-on]').length === 2", 5_000);
      await app.run(`([...document.querySelectorAll('.vt-bulk button')].find((x) => x.textContent.trim() === "Delete").click(), true)`);
      await app.until("!!document.querySelector('.u-confirm')", 5_000);
      await is("bulk delete: says which may come back", `document.querySelector('.u-confirm').textContent.includes("may add back those that can't be read")`);
      await snap("bulk-delete");
      for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await app.until("!document.querySelector('.u-confirm')", 5_000);
      // The composer's picker: every other entry the hub lists the owner, neither of these.
      await goTo(app, { project: app.world.projects[0], screen: { kind: "thread", id: app.world.threads[0] } });
      await app.until("!!document.querySelector('.th .comp #msg')", 30_000);
      await sleep(500);
      await app.run("(document.querySelector('#msg').focus(), true)");
      await app.send("Input.insertText", { text: "/vault" });
      await app.until("!!document.querySelector('[data-slot=trigger-menu-content][data-open].slp [role=option]:not([hidden])')", 8_000);
      for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
      await app.until("document.querySelectorAll('.vpk .vpk-r[data-secret]').length > 1", 10_000);
      await app.send("Input.insertText", { text: "northwind" });
      await sleep(300);
      await is("picker: others are offered", "document.querySelectorAll('.vpk .vpk-r[data-secret]').length > 1");
      await is("picker: neither is", `![...document.querySelectorAll('.vpk .vpk-r[data-secret]')].some((r) => ${J([known, lost])}.includes(r.dataset.secret))`);
      await snap("picker");
      for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await app.until("!document.querySelector('.vpk')", 5_000);
      // The same with only those two kept, as the page is told it: not an empty vault.
      await app.run(`(() => { const p = __pill.the(), read = p.read.bind(p); p.read = async (n, ...a) => { const out = await read(n, ...a); return n === "secrets.list" ? { ...out, secrets: out.secrets.filter((e) => ${J([known, lost])}.includes(e.name)) } : out; }; return true; })()`);
      await app.run("(document.querySelector('#msg').focus(), true)");
      await app.send("Input.insertText", { text: " /vault" });
      await app.until("!!document.querySelector('[data-slot=trigger-menu-content][data-open].slp [role=option]:not([hidden])')", 8_000);
      for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
      await app.until("document.querySelector('.vpk-x')?.textContent.trim() === 'Vault unavailable'", 10_000).catch(async () => failed.push(`${at}: the picker with none to offer says ${await app.run("document.querySelector('.vpk')?.textContent")}`));
      await snap("picker-none");
      for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await app.until("!document.querySelector('.vpk')", 5_000);
    }
    // A login deleted here, which its manager would not let go: the sync it was refused in says both. It is still owed, as it is tried again.
    const gone = named(app, MORE.at(-1).id);
    cmd(app.hub, "vault.source_update", { id: source, direction: "two_way" });
    cmd(app.hub, "vault.source_sync", { id: source, mode: "pull" });
    cmd(app.hub, "secret.delete", { name: gone });
    cmd(app.hub, "vault.source_sync", { id: source, mode: "both" });
    const both = rows(app.hub, "workspace")[0].vault_sources.find((s) => s.id === source).status;
    if (both.last_error_code !== "store_failed" || !both.unread || both.pending_writebacks !== 1 || both.failed_writebacks) failed.push(`the hub's status after a change was refused: ${J(both)}`);
    const SAYS = "2 logins can't be read";
    // The source's page: how many are not read in its head, and nothing else at fault there; under it, what else is wrong.
    const page = async ({ is, snap }, name, beside, figures) => {
      await goTo(app, vaultAt("sources", source));
      await app.until("!!document.querySelector('.vt-sync-b')", 20_000);
      await app.until(`document.querySelector('.vt-health.fault')?.textContent.trim() === ${J(SAYS)}`, 10_000).catch(() => {});
      await is(`${name}: its head says the one`, `JSON.stringify([...document.querySelectorAll('.vt-health.fault')].map((x) => x.textContent.trim())) === ${J(J([SAYS]))}`);
      await is(`${name}: beside it ${beside ? beside.join(", ") : "nothing"}`, `JSON.stringify([...document.querySelectorAll('[data-vault=source-beside] :is(.vt-strip-n, .vt-strip-s.fault)')].map((x) => x.textContent.trim())) === ${J(J(beside ?? []))}`);
      for (const figure of figures) await is(`${name}: ${figure}`, `[...document.querySelectorAll('.vt-stats > div')].some((x) => x.textContent.replace(/\\s+/g, " ").trim() === ${J(figure)})`);
      await snap(name);
    };
    for (const f of frames) for (const mode of ["ink", "paper"]) {
      const { is, snap } = checks(app, f, mode, `${f.name} ${mode === "ink" ? "dark" : "light"}, refused`);
      await drawn(app, f, mode);
      await openVault(app);
      await app.until("!!document.querySelector('[data-vault=attention]')", 20_000);
      // How many is known once the list is in: until then its place is held, with nothing said.
      await is("the strip says nothing else first", `["\\u00a0", ${J(SAYS)}].includes(document.querySelector('[data-vault=attention] .vt-strip-s.fault')?.textContent)`);
      await app.until("document.querySelectorAll('.vt-r').length >= 10", 20_000);
      await is("the strip still says how many", `document.querySelector('[data-vault=attention] .vt-strip-s.fault')?.textContent === ${J(SAYS)}`);
      await snap("refused-strip");
      await app.run(`(document.querySelector('.vt-tab[data-tab="sources"]').click(), true)`);
      await app.until(`!!document.querySelector('[data-source=${J(source)}]')`, 10_000);
      await is("the Sources tab still says how many", `document.querySelector('[data-source=${J(source)}]').textContent.includes(${J(SAYS)})`);
      await snap("refused-sources");
      await app.run(`(document.querySelector('.vt-tab[data-tab="all"]').click(), true)`);
      await page({ is, snap }, "retrying-source-page", null, ["Pending1"]);
    }
    // Refused until the hub gives it up; and a pull after, which reads those two no better, still has why.
    for (let tries = 1; tries < 5; tries++) cmd(app.hub, "vault.source_sync", { id: source, mode: "both" });
    cmd(app.hub, "vault.source_sync", { id: source, mode: "pull" });
    const over = rows(app.hub, "workspace")[0].vault_sources.find((s) => s.id === source).status;
    if (over.last_error_code !== "needs_permission" || !over.unread || over.failed_writebacks !== 1) failed.push(`the hub's status after a change was given up on: ${J(over)}`);
    for (const f of frames) for (const mode of ["ink", "paper"]) {
      await drawn(app, f, mode);
      await page(checks(app, f, mode, `${f.name} ${mode === "ink" ? "dark" : "light"}, given up on`), "given-up-source-page", ["1 change not sent", "Permission needed"], ["Not sent1"]);
    }
    // The way out it offers is one the hub takes.
    cmd(app.hub, "secret.delete", { name: lost });
    let kept = false;
    try {
      cmd(app.hub, "secret.delete", { name: known });
    } catch {
      kept = true;
    }
    if (!kept) failed.push("the hub deleted one whose source it knows");
  } finally {
    await app.close();
  }
}
console.log(`${taken} shots in ${OUT}, ${failed.length} faults`);
for (const f of failed) console.log(`FAULT ${f}`);
if (failed.length) process.exitCode = 1;
