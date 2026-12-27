// The Vault password end to end (VP-2): the real app on a real hub that offers it, as every hub does, and on one
// told to leave it out (`-vault_password`). Pinned here:
// - with the feature off, nothing of it is drawn, and Settings' Vault and a card's purchase are as they were;
// - set in Settings, its recovery key told once and kept on the screen until it is said to be saved: Back, a link and the
//   app's own Back stay on it till then; and another hub takes it off the screen;
// - locked, the page says nothing of what the vault holds: no entry, no card's end, no policy, no source, in the page or
//   its title, nor does its line to the hub (but for what the workspace's row names); and a wrong password says so;
// - the line gone while a new recovery key is on its way: said, and only then can the sheet be left;
// - a grant that waits is filled inside its track on a tablet, a phone and a desktop, and in High Contrast;
// - where the keyboard is shows as a tone on the field and every answer beside it, Dark and Light;
// - an ask's item unlocked, a purchase approved with its card unlocked, each in one press; one denied;
// - a link's unlock through a wrong password, an answer lost and too many tries with others, and a link's first setup;
// - no error in the console, none uncaught, on the app's page or a link's;
// - nothing typed, no key and no token is left in the page, its storage or the outbox.
//
//   CHROME=… node --test test/vault-password-e2e.test.mjs   (needs target/release/pill-hub, stand_in_node and a vite build)

import { test } from "node:test";
import assert from "node:assert/strict";
import { J, NEXT, PASSWORD, UNLOCKED, askSpend, askUnlock, cmd, connectSource, focusFaults, goTo, keySaved, lineText, linkFor, lit, openAsk, openInbox, openLock, openVault, partOf, press, rows, setPassword, sleep, stock, type, unlockSettings, vaultApp, vaultAt } from "./vault-password-world.mjs";

const text = (app, sel) => app.run(`document.querySelector(${J(sel)})?.innerText ?? ""`);
const THIRD = "the longest vault password";
const answered = async (app, ask) => {
  for (let i = 0; i < 100; i++) {
    const a = partOf(app, ask)?.answer;
    if (a) return a;
    await sleep(100);
  }
  throw new Error("the ask was not answered");
};

/** The page told it has no line until `UNDROP`, whatever the engine says meanwhile. */
const DROP = `(() => { const p = __pill.the(); const real = [...p.statusListeners]; window.__realListeners = real; p.statusListeners.clear(); const sticky = (s) => { for (const fn of real) fn({ ...s, line: "offline" }); }; p.statusListeners.add(sticky); sticky(p.status); return true; })()`;
const UNDROP = `(() => { const p = __pill.the(); p.statusListeners.clear(); for (const fn of window.__realListeners) { p.statusListeners.add(fn); fn(p.status); } return true; })()`;
/**
 * The names of what the page sends, in `__sent`; and while `__holding`, the next change of the password goes to the hub
 * and its answer is kept back, in `__held`, to be let through later. `__came`: how many the hub has answered.
 */
const HOLD_CHANGES = `(() => { const p = __pill.the(); const send = p.send; window.__sent = []; window.__held = []; window.__came = 0; p.send = function (name, ...rest) { window.__sent.push(name); const sent = send.call(p, name, ...rest); if (!window.__holding || name !== "vault.password_change") return sent; window.__holding = false; void sent.answer.then((a) => (window.__came += a.ok ? 1 : 0)); return { id: sent.id, answer: new Promise((r) => window.__held.push(() => void sent.answer.then(r))) }; }; return true; })()`;

/** The window at a size, under a finger or a mouse, in High Contrast or not; the page stays loaded (a reload locks the vault). */
async function frame(app, { width, height, finger = false, forced = false }) {
  await app.send("Emulation.setTouchEmulationEnabled", finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  const coarse = [["hover", "none"], ["pointer", "coarse"], ["any-hover", "none"], ["any-pointer", "coarse"]].map(([name, value]) => ({ name, value }));
  await app.send("Emulation.setEmulatedMedia", { features: [...(finger ? coarse : []), ...(forced ? [{ name: "forced-colors", value: "active" }] : [])] });
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
  await app.until(`innerWidth === ${width} && matchMedia("(pointer: coarse)").matches === ${finger} && matchMedia("(forced-colors: active)").matches === ${forced} && (document.documentElement.dataset.uAt === "phone") === ${width <= 600}`);
}

/** Where a choice's track and the fill of the one taken are painted, their transparent edges left out where the ground is clipped to them; and the fill. */
async function painted(app, sel) {
  await app.until(`!!document.querySelector(${J(`${sel} > button[aria-checked="true"]`)})?.getClientRects().length`, 20_000);
  await app.run(`(document.querySelector(${J(sel)}).scrollIntoView({ block: "center" }), true)`);
  await sleep(400);
  return app.run(`(() => {
    const track = document.querySelector(${J(sel)});
    const of = (e) => { const r = e.getBoundingClientRect(); const s = getComputedStyle(e); const cut = s.backgroundClip === "border-box" ? [0, 0] : [parseFloat(s.borderTopWidth), parseFloat(s.borderBottomWidth)]; const [top, bottom] = [r.top + cut[0], r.bottom - cut[1]]; return { top, bottom, high: Math.round(bottom - top) }; };
    const fill = track.querySelector(':scope > [aria-checked="true"]');
    return { track: of(track), fill: of(fill), ground: getComputedStyle(fill).backgroundColor };
  })()`);
}

/** Every string the page keeps on the device: both storages, every IndexedDB store, and the address. */
const KEPT = `(async () => {
  const out = [location.href, J(localStorage), J(sessionStorage)];
  for (const { name } of await indexedDB.databases()) {
    const db = await new Promise((res, rej) => { const r = indexedDB.open(name); r.onsuccess = () => res(r.result); r.onerror = () => rej(r.error); });
    for (const store of db.objectStoreNames) {
      const all = await new Promise((res, rej) => { const r = db.transaction(store).objectStore(store).getAll(); r.onsuccess = () => res(r.result); r.onerror = () => rej(r.error); });
      out.push(J(all));
    }
    db.close();
  }
  return out.join("\\n");
  function J(v) { return JSON.stringify(v, (k, x) => (x instanceof ArrayBuffer ? new TextDecoder("latin1").decode(x) : ArrayBuffer.isView(x) ? new TextDecoder("latin1").decode(x) : x)) ?? ""; }
})()`;

test("a hub that does not offer it: nothing of it is drawn, and a card's purchase is approved as it was", { timeout: 180_000 }, async (t) => {
  const app = await vaultApp({ offered: false, signal: t.signal });
  try {
    const { thread } = stock(app);
    await openVault(app);
    await app.until("document.querySelectorAll('.vt-r').length >= 4", 20_000);
    assert.equal(await app.run("document.querySelectorAll('.vt-lock, .vt-lock-b, .vt-gear, .vt-gate, .vt-lk, .vt-paused, .vpf').length"), 0);
    await openVault(app, "TRAVEL_CARD");
    await app.until("!!document.querySelector('[data-vault=access]')", 20_000);
    assert.equal(await app.run("document.querySelectorAll('.vt-paused').length"), 0);
    const spend = askSpend(app, thread);
    await openAsk(app, spend);
    assert.equal(await app.run("document.querySelectorAll('.akv .vpf, .akv [data-vault-card]').length"), 0);
    await app.until("[...document.querySelectorAll('.akv button')].some((b) => b.textContent.trim() === 'Approve')");
  } finally {
    await app.close();
  }
});

test("set, locked, unlocked, changed and turned off in Settings; asks and links answered with it", { timeout: 600_000 }, async (t) => {
  const app = await vaultApp({ signal: t.signal });
  await app.listen();
  let key = "";
  try {
    const { thread } = stock(app);
    const source = connectSource(app);

    await t.test("set in Settings: the recovery key is told once, and held until it is said to be saved", async () => {
      await openVault(app);
      await app.until("document.querySelectorAll('.vt-r').length >= 4", 20_000);
      // Never over the list: behind the gear.
      assert.equal(await app.run("document.querySelectorAll('.vt-lock').length"), 0);
      await openLock(app, false);
      // What the hub would refuse is said before it is sent.
      await app.run(press(".vt-lock", "Set password"));
      await app.until("!!document.querySelector('#vt-lk-np-new')");
      await app.run(type("#vt-lk-np-new", "short"));
      await app.run(type("#vt-lk-np-again", "short"));
      await sleep(50);
      await app.run(press(".vt-lk", "Set password"));
      await app.until("document.querySelector('#vt-lk-np-new-h')?.innerText.includes('At least 8 characters')");
      await app.run(press(".vt-lk", "Cancel"));
      await app.until("!document.querySelector('.vt-lk .vpf-in')");
      key = await setPassword(app);
      assert.match(key, /^PRK1(-[0-9A-HJKMNP-TV-Z]{4}){13}$/);
      // Not left before it is said to be saved: no Close is drawn, and Escape says why.
      assert.equal(await app.run("document.querySelectorAll('.vt-lk .u-sheet-x').length"), 0);
      for (const kind of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type: kind, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await app.until("/Save the recovery key first/.test(document.querySelector('.vt-lk')?.innerText ?? '')", 5_000);
      await app.run("(document.querySelector('#vt-lk-key-saved').click(), true)");
      await app.until("!!document.querySelector('.vt-lk .u-sheet-x')", 5_000);
      await app.run("(document.querySelector('#vt-lk-key-saved').click(), true)");
      await app.until("!document.querySelector('.vt-lk .u-sheet-x')", 5_000);
      // Nor by the browser's Back, the app's, or a link: each stays, with the key where it was.
      for (const away of ["history.back()", "__pill.nav.back()", `__pill.go(${J({ project: null, screen: { kind: "needs" } })})`]) {
        // Ticked and unticked: what the last try said goes, so this one's is its own.
        for (let i = 0; i < 2; i++) await app.run("(document.querySelector('#vt-lk-key-saved').click(), true)").then(() => sleep(50));
        assert.doesNotMatch(await text(app, ".vt-lk"), /Save the recovery key first/);
        await app.run(`(${away}, true)`);
        await app.until("/Save the recovery key first/.test(document.querySelector('.vt-lk')?.innerText ?? '')", 5_000);
        await sleep(400);
        assert.match(await app.run("location.hash"), /settings\/vault/, `${away} stays`);
        assert.equal(await app.run("document.querySelector('.vt-lk .vpf-key-c')?.textContent"), key, away);
      }
      // Said to be saved, Back goes, and the key with it.
      await app.run("(document.querySelector('#vt-lk-key-saved').click(), true)");
      await sleep(50);
      await app.run("(history.back(), true)");
      await app.until("!/settings\\/vault/.test(location.hash) && !document.querySelector('.vpf-key-c')", 10_000);
      await openVault(app);
      assert.equal(await app.run("document.querySelectorAll('.vpf-key-c').length"), 0);
      await app.until(UNLOCKED, 20_000);
      await app.until("document.querySelectorAll('.vt-r').length >= 4", 20_000);
      assert.equal(rows(app.hub, "workspace")[0].vault_lock?.enabled, true);
    });

    await t.test("on: a grant that does nothing says so", async () => {
      await openVault(app, "TRAVEL_CARD");
      await app.until("document.querySelectorAll('[data-vault=access] li[data-paused]').length === 2", 20_000);
      // Why is said once for them all, on a line of its own: under no name, and nothing of the list is set in.
      assert.equal(await app.run("document.querySelectorAll('[data-vault=access] .vt-paused').length"), 1);
      assert.equal(await app.run("document.querySelectorAll('[data-vault=access] li[data-paused] .vt-set-l').length"), 0);
      const edges = (sel, side) => app.run(`[...new Set([...document.querySelectorAll(${J(sel)})].filter((e) => e.getClientRects().length).map((e) => Math.round(e.getBoundingClientRect().${side})))]`);
      for (const page of ["[data-vault=access]", "[data-vault=project]"]) {
        if (page === "[data-vault=project]") {
          await app.run(`(location.hash = ${J(`#/settings/projects/${app.world.projects[0]}`)}, true)`);
          await app.until("!!document.querySelector('[data-vault=project] li[data-paused]')", 20_000);
        }
        assert.equal((await edges(`${page} .vt-set-n`, "left")).length, 1, `${page}: every name on one edge`);
        assert.equal((await edges(`${page} :is(.vt-seg, .vt-cap-in)`, "left")).length, 1, `${page}: every choice and limit starts on one edge`);
        assert.equal((await edges(`${page} :is(.vt-seg, .vt-cap-in, .vt-cur)`, "right")).length, 1, `${page}: and ends on one`);
      }
      // Unlocked, the manager it syncs from is there to see: what the locked page is held to below.
      await openVault(app, "sources", source.id);
      await app.until(`!!document.querySelector("[data-vault=source-head]") && document.querySelector(".us-page, .main").innerText.includes(${J(source.label)})`, 20_000);
    });

    await t.test("a paused grant's choice is filled inside its track, as one in use is: a tablet, a phone, a mouse, High Contrast", async () => {
      const as = { login: ["SUPPLIER_LOGIN", "[data-vault=access] li:not([data-paused]) .vt-seg"], card: ["TRAVEL_CARD", "[data-vault=access] li[data-paused] .vt-seg"] };
      const project = "[data-vault=project] li[data-paused] .vt-seg";
      const faults = [];
      try {
        for (const [at, width, height, finger, forced] of [["tablet", 834, 1194, true, false], ["tablet, High Contrast", 834, 1194, true, true], ["phone", 390, 844, true, false], ["desktop", 1440, 900, false, false]]) {
          await frame(app, { width, height, finger, forced });
          const seen = {};
          for (const [name, [entry, sel]] of Object.entries(as)) {
            await openVault(app, entry);
            seen[name] = await painted(app, sel);
          }
          await app.run(`(location.hash = ${J(`#/settings/projects/${app.world.projects[0]}`)}, true)`);
          seen.project = await painted(app, project);
          for (const [name, { track, fill, ground }] of Object.entries(seen)) {
            if (track.high !== (finger ? 36 : 32)) faults.push(`${at}, ${name}: a track ${track.high} high`);
            if (fill.top < track.top - 0.1 || fill.bottom > track.bottom + 0.1) faults.push(`${at}, ${name}: the fill ${J(fill)} is out of its track ${J(track)}`);
            if (fill.high !== seen.login.fill.high) faults.push(`${at}, ${name}: filled ${fill.high} high, one in use ${seen.login.fill.high}`);
            // Paused is said by the fill's tone; High Contrast has the system's one for both.
            if (name !== "login" && (ground === seen.login.ground) !== forced) faults.push(`${at}, ${name}: its fill ${ground}, one in use ${seen.login.ground}`);
          }
        }
      } finally {
        await frame(app, { width: 1440, height: 900 });
      }
      assert.deepEqual(faults, []);
    });

    await t.test("Lock: the page says nothing of what the vault holds", async () => {
      await openVault(app);
      await app.until(UNLOCKED);
      await app.run("(document.querySelector('.vt-lock-b').click(), true)");
      await app.until("!!document.querySelector('[data-vault=gate]')");
      const LEAK = /TRAVEL|Travel card|4242|Visa|SUPPLIER|Supplier portal|GITHUB|GitHub|DEPLOY|Deploy key|accounts@|Household|Bitwarden|\b\d+ (card|secret|password)s?\b/i;
      assert.equal(rows(app.hub, "workspace")[0].vault_sources?.[0]?.label, source.label, "the row names it still");
      for (const path of [[], ["TRAVEL_CARD"], ["sources", "vs_none"], ["sources", source.id], ["sources"]]) {
        await openVault(app, ...path);
        await app.until("!!document.querySelector('[data-vault=gate]')");
        await sleep(300);
        const shown = await app.run("document.querySelector('.us-page, .main')?.innerText + '\\n' + document.title + '\\n' + [...document.querySelectorAll('.us-page [aria-label], .us-page [title]')].map((e) => (e.getAttribute('aria-label') ?? '') + ' ' + (e.getAttribute('title') ?? '')).join('\\n')");
        assert.doesNotMatch(shown, LEAK, `#/settings/vault/${path.join("/")}`);
        assert.equal(await app.run("document.querySelectorAll('.vt-root, .vt-col, .vt-table, .vt-lock, .vt-lock-b, .vt-gear, .vt-tab, [data-vault^=source]').length"), 0);
        assert.ok(!(await app.run("document.documentElement.outerHTML")).includes(source.label), `#/settings/vault/${path.join("/")}: the manager's label is nowhere in the page`);
      }
    });

    await t.test("locked, its line to the hub says nothing of what the vault holds either", async () => {
      await app.watchFrames();
      await app.send("Page.reload", {});
      await app.until("!!document.querySelector('[data-vault=gate]')", 30_000);
      for (const path of [["DEPLOY_KEY"], ["sources", "vs_none"], ["sources", source.id], []]) {
        await openVault(app, ...path);
        await app.until("!!document.querySelector('[data-vault=gate]')");
      }
      // Something of the workspace's comes down the line meanwhile, so what is read below is what the line says.
      cmd(app.hub, "thread.create", { title: "Seen on the line", harness: "claude-code" });
      const until = Date.now() + 15_000;
      while (!lineText(app.wsFrames.filter((f) => !f.sent)).includes("Seen on the line") && Date.now() < until) await sleep(100);
      await sleep(300);
      const line = lineText(app.wsFrames);
      assert.ok(line.includes("Seen on the line"), "the line is heard");
      // Every value, label and user name, and every name the workspace's row does not give for a grant it holds
      // (`vault_policies`: TRAVEL_CARD's) or a manager it syncs from (`vault_sources`: its label and scope), which the hub
      // syncs to its owner's screens, and the gate never draws.
      const VALUES = ["4242 4242", "4242424242424242", '"last4":"4242"', '"987"', '"A Member"', "hunter2", "hunter3", "sk-live-", "accounts@example.com", '"a-member"', "vsu_", PASSWORD, key];
      const NAMES = ["Travel card", "Supplier portal", "Deploy key", "SUPPLIER_LOGIN", "GITHUB_LOGIN", "DEPLOY_KEY"];
      assert.deepEqual(VALUES.filter((x) => line.includes(x)), []);
      const told = lineText(app.wsFrames.filter((f) => !f.sent));
      assert.deepEqual(NAMES.filter((x) => told.includes(x)), []);
      const page = await app.run("document.documentElement.outerHTML");
      assert.deepEqual([...VALUES, ...NAMES, "TRAVEL_CARD", source.label].filter((x) => page.includes(x)), []);
    });

    await t.test("where the keyboard is shows as a tone on the field, its Show and every answer, Dark and Light", async () => {
      await app.run(type("[data-vault=gate] .vpf-in", "something typed"));
      await app.until("!!document.querySelector('[data-vault=gate] .vpf-eye')");
      for (const mode of ["ink", "paper"]) {
        await lit(app, mode);
        assert.deepEqual(await focusFaults(app, ["[data-vault=gate] .vpf-in", "[data-vault=gate] .vpf-eye", "[data-vault=gate] .vpf-pri", "[data-vault=gate] .vpf-alt"]), [], mode);
      }
    });

    await t.test("a wrong password is said, the field emptied; the recovery key opens it", async () => {
      await openVault(app);
      await app.run(type("[data-vault=gate] .vpf-in", "not the password"));
      await sleep(50);
      await app.run(press("[data-vault=gate]", "Unlock"));
      await app.until("document.querySelector('[data-vault=gate] .vpf-why')?.innerText.includes('Wrong password')", 20_000);
      assert.equal(await app.run("document.querySelector('[data-vault=gate] .vpf-in').value"), "");
      await app.run(press("[data-vault=gate]", "Use recovery key"));
      await app.run(type("[data-vault=gate] .vpf-in", key.toLowerCase()));
      await sleep(50);
      await app.run(press("[data-vault=gate]", "Unlock"));
      await app.until(UNLOCKED, 20_000);
      await app.until("document.querySelectorAll('.vt-r').length >= 4", 20_000);
      // A change goes with this screen's unlock.
      cmd(app.hub, "thread.create", { title: "Something else", harness: "claude-code" });
      await openVault(app, "TRAVEL_CARD");
      await app.until("!!document.querySelector('[data-grant=assistant] .u-seg')", 20_000);
      await app.run("([...document.querySelectorAll('[data-grant=assistant] .u-seg button')].find((b) => /ask/i.test(b.textContent)).click(), true)");
      for (let i = 0; i < 100 && rows(app.hub, "workspace")[0].vault_policies.find((p) => p.secret === "TRAVEL_CARD").assistant.mode !== "ask_each_time"; i++) await sleep(50);
      assert.equal(rows(app.hub, "workspace")[0].vault_policies.find((p) => p.secret === "TRAVEL_CARD").assistant.mode, "ask_each_time");
    });

    await t.test("an item unlocked for its thread in one press, a wrong password first; then its one word", async () => {
      const ask = askUnlock(app, thread);
      await openAsk(app, ask);
      const part = `.akv [data-kind=vault_unlock]`;
      assert.match(await text(app, part), /portal\.supplier\.example[\s\S]*December invoices/);
      await app.run(type(`${part} .vpf-in`, "wrong wrong"));
      await sleep(50);
      await app.run(press(part, "Unlock & Allow"));
      await app.until(`document.querySelector(${J(`${part} .vpf-why`)})?.innerText.includes("Wrong password")`, 20_000);
      assert.equal(partOf(app, ask).answer ?? null, null, "a wrong one answers nothing");
      await app.run(type(`${part} .vpf-in`, PASSWORD));
      await sleep(50);
      await app.run(press(part, "Unlock & Allow"));
      const a = await answered(app, ask);
      assert.equal(a.value.kind, "yes");
      assert.equal(a.through, "vault_password");
      await app.until(`document.querySelector(${J(part)})?.dataset.state === "allowed"`, 10_000);
      assert.match(await text(app, part), /Allowed[\s\S]*Vault locked/);
      assert.equal(await app.run("document.querySelectorAll('.akv .vpf-in').length"), 0);
    });

    await t.test("a purchase on a vault card: approved and its card unlocked in one press, never by a plain yes", async () => {
      const ask = askSpend(app, thread);
      assert.throws(() => cmd(app.hub, "ask.answer", { ask, part: "s", value: { kind: "yes" } }), "the hub takes no plain yes");
      await openAsk(app, ask);
      const part = `.akv [data-vault-card]`;
      assert.match(await text(app, part), /149/);
      // The unlock carries no comment, so none is offered.
      assert.doesNotMatch(await text(app, ".akv"), /Add a comment/);
      await app.run(type(`${part} .vpf-in`, PASSWORD));
      await sleep(50);
      await app.run(press(part, "Unlock & Approve"));
      assert.equal((await answered(app, ask)).through, "vault_password");
    });

    await t.test("denied with nothing typed", async () => {
      const ask = askUnlock(app, thread, "Download them again");
      await openAsk(app, ask);
      await app.run(press(".akv [data-kind=vault_unlock]", "Deny"));
      assert.equal((await answered(app, ask)).value.kind, "no");
      await app.until("document.querySelector('.akv [data-kind=vault_unlock]')?.dataset.state === 'denied'", 10_000);
    });

    await t.test("on the ask's card in its thread, and no row of Inbox ticks one", async () => {
      const ask = askUnlock(app, thread, "One more download");
      await openInbox(app);
      await app.until(`!!document.querySelector('[data-ask-id="${ask}"]')`, 20_000);
      assert.match(await text(app, `[data-ask-id="${ask}"]`), /Vault password/);
      await goTo(app, { project: rows(app.hub, "ask").find((a) => a.id === ask).project, screen: { kind: "thread", id: thread } });
      await app.until("!!document.querySelector('article.ask [data-kind=vault_unlock] .vpf-in')", 20_000);
      await app.run(type("article.ask [data-kind=vault_unlock] .vpf-in", PASSWORD));
      await sleep(50);
      await app.run(press("article.ask [data-kind=vault_unlock]", "Unlock & Allow"));
      assert.equal((await answered(app, ask)).value.kind, "yes");
    });

    await t.test("a link: a wrong password leaves it good with fewer tries, the right one unlocks", async () => {
      const ask = askUnlock(app, thread, "From the phone");
      const page = await app.page(linkFor(app, { mode: "vault_unlock", ask, part: "u" }, thread), { width: 390, height: 844 });
      try {
        await page.until("!!document.querySelector('.vf-card[data-mode=vault_unlock] .vpf-in')", 20_000);
        assert.equal(await page.run("location.hash"), "", "the token left the address");
        await page.run(type(".vf-card .vpf-in", "not it at all"));
        await sleep(50);
        await page.run(press(".vf-card", "Unlock & Allow"));
        await page.until("document.querySelector('.vf-card .vpf-why')?.innerText.includes('2 tries left')", 20_000);
        await page.run(type(".vf-card .vpf-in", PASSWORD));
        await sleep(50);
        await page.run(press(".vf-card", "Unlock & Allow"));
        await page.until("document.querySelector('.vf-card')?.dataset.state === 'done'", 20_000);
        assert.match(await page.run("document.querySelector('.vf-card').innerText"), /Unlocked for this request/);
      } finally {
        await page.close();
      }
      assert.equal((await answered(app, ask)).value.kind, "yes");
    });

    await t.test("a link's last wrong password spends it", async () => {
      const ask = askUnlock(app, thread, "From the phone, badly");
      const page = await app.page(linkFor(app, { mode: "vault_unlock", ask, part: "u" }, thread), { width: 390, height: 844 });
      try {
        for (const left of ["2 tries left", "1 try left"]) {
          await page.until("!!document.querySelector('.vf-card .vpf-in') && !document.querySelector('.vf-card .vpf-box[data-busy]')", 20_000);
          await page.run(type(".vf-card .vpf-in", "not it at all"));
          await sleep(50);
          await page.run(press(".vf-card", "Unlock & Allow"));
          await page.until(`document.querySelector('.vf-card .vpf-why')?.innerText.includes(${J(left)})`, 40_000);
        }
        await page.run(type(".vf-card .vpf-in", "not it at all"));
        await sleep(50);
        await page.run(press(".vf-card", "Unlock & Allow"));
        await page.until("document.querySelector('.vf-card')?.dataset.state === 'fault'", 40_000);
        assert.match(await page.run("document.querySelector('.vf-card').innerText"), /No tries left/);
      } finally {
        await page.close();
      }
      assert.equal(partOf(app, ask).answer ?? null, null);
    });

    await t.test("changed, and this screen stays unlocked; a reload locks it", async () => {
      // The wrong tries on the links wait on their own; Settings' are the app's.
      await openVault(app);
      if (await app.run("!!document.querySelector('[data-vault=gate]')")) await unlockSettings(app);
      await openLock(app, true);
      await app.run(press(".vt-lock", "Change"));
      await app.until("!!document.querySelector('#vt-lk-pw')");
      for (const mode of ["ink", "paper"]) {
        await lit(app, mode);
        // Its primary waits here, nothing typed; the gate's was ready.
        assert.deepEqual(await focusFaults(app, ["#vt-lk-pw", ".vt-lk .u-btn.vpf-pri", ".vt-lk .u-btn:not(.pri):not(.u-sheet-x)"]), [], mode);
      }
      await app.run(type("#vt-lk-pw", PASSWORD));
      await app.run(type("#vt-lk-np-new", NEXT));
      await app.run(type("#vt-lk-np-again", NEXT));
      await sleep(50);
      await app.run(press(".vt-lk", "Change"));
      await app.until("!document.querySelector('.vt-lk .vpf-in')", 30_000);
      await sleep(300);
      assert.equal(await app.run("!!document.querySelector('[data-vault=gate]')"), false);
      await app.until("document.querySelectorAll('.vt-r').length >= 4", 20_000);
      await app.send("Page.reload", {});
      await app.until("!!document.querySelector('[data-vault=gate]')", 30_000);
      await unlockSettings(app, NEXT);
    });

    await t.test("the line gone while a new recovery key is on its way: said, and Cancel leaves; what the hub did all the same opens nothing", async () => {
      const note = "document.querySelector('.vt-lk [role=alert]:not([hidden])')?.innerText ?? ''";
      const waiting = "!!document.querySelector('.vt-lk .vpf-pri[aria-busy=true]')";
      const gate = "!!document.querySelector('[data-vault=gate]')";
      const unlocks = () => app.run("window.__sent.filter((n) => n === 'vault.settings_unlock').length");
      /** A change with a new key, made at the hub, its answer kept from the page. */
      const change = async (from, to, came) => {
        await openLock(app, true);
        await app.run(press(".vt-lock", "Change"));
        await app.until("!!document.querySelector('#vt-lk-rk')");
        await app.run(type("#vt-lk-pw", from));
        await app.run(type("#vt-lk-np-new", to));
        await app.run(type("#vt-lk-np-again", to));
        await app.run("(document.querySelector('.vt-lk .u-switch').click(), true)");
        await sleep(100);
        await app.run("(window.__holding = true)");
        await app.run(press(".vt-lk", "Change"));
        await app.until(`${waiting} && window.__came === ${came}`, 30_000);
      };
      const staysOnCancel = async (when) => {
        await app.run(press(".vt-lk", "Cancel"));
        await sleep(300);
        assert.equal(await app.run(waiting), true, when);
        assert.equal(await app.run(note), "", when);
      };
      await app.run(HOLD_CHANGES);
      await change(NEXT, THIRD, 1);
      await staysOnCancel("with the line up it waits for its key");
      await app.run(DROP);
      await app.until(`/Connection dropped while waiting for your recovery key/.test(${note})`, 10_000);
      assert.equal(await app.run(waiting), true, "nothing is left by itself");
      await app.run(UNDROP);
      await app.until(`(${note}) === ""`, 10_000);
      await staysOnCancel("the line back, it waits again");
      await app.run(DROP);
      await app.until(`/Your new password may still be saved[\\s\\S]*press Cancel and make a new key later/.test(${note})`, 10_000);
      await app.run(press(".vt-lk", "Cancel"));
      await app.until("!document.querySelector('.vt-lk .vpf-in')", 10_000);
      await app.run(UNDROP);
      // The hub changed it, which ended this screen's unlock: the next read says so, and the vault is not held open.
      await openInbox(app);
      await openVault(app);
      await app.until(gate, 20_000);
      assert.equal(await unlocks(), 0);

      // Unlocked with the password that was saved, and changed again, before the first answer has come.
      await unlockSettings(app, THIRD);
      assert.equal(await unlocks(), 1);
      await change(THIRD, NEXT, 2);
      await app.run("(window.__held[0](), true)");
      await sleep(1_500);
      assert.deepEqual([await app.run(waiting), await app.run(gate), await app.run("document.querySelectorAll('.vpf-key-c').length")], [true, false, 0], "the first one's answer ends nothing of the second's, and shows no key");
      assert.equal(await unlocks(), 1, "nor is the vault unlocked with a password given up on");
      await app.run("(window.__held[1](), true)");
      await app.until("/^PRK1-/.test(document.querySelector('.vt-lk .vpf-key-c')?.textContent ?? '')", 20_000);
      assert.equal(await unlocks(), 2);
      await keySaved(app);
      assert.equal(await app.run(gate), false);
    });

    let turned = "";
    await t.test("a new recovery key: Done once it is saved; and it goes from the screen with its hub", async () => {
      const rotate = async (from, to) => {
        await openLock(app, true);
        await app.run(press(".vt-lock", "Change"));
        await app.until("!!document.querySelector('#vt-lk-rk')");
        await app.run(type("#vt-lk-pw", from));
        await app.run(type("#vt-lk-np-new", to));
        await app.run(type("#vt-lk-np-again", to));
        await app.run("(document.querySelector('.vt-lk .u-switch').click(), true)");
        await sleep(100);
        await app.run(press(".vt-lk", "Change"));
        await app.until("!!document.querySelector('.vt-lk .vpf-key-c')", 30_000);
        return app.run("document.querySelector('.vt-lk .vpf-key-c').textContent");
      };
      turned = await rotate(NEXT, THIRD);
      assert.notEqual(turned, key);
      await keySaved(app);
      assert.equal(await app.run("!!document.querySelector('[data-vault=gate]')"), false);
      assert.notEqual(await rotate(THIRD, NEXT), turned);
      await app.run("(__pill.line.hubSwitched(), true)");
      await app.until("!document.querySelector('.vpf-key-c') && !!document.querySelector('[data-vault=gate]')", 10_000);
      // Nothing holds the screen any more.
      await openInbox(app);
      await unlockSettings(app, NEXT);
    });

    await t.test("nothing typed, no key and no token is kept on the device or left in the page", async () => {
      const kept = await app.run(KEPT);
      for (const secret of [PASSWORD, NEXT, THIRD, key, key.slice(5, 30), turned, turned.slice(5, 30), "vsu_"]) assert.ok(!kept.includes(secret), `kept on the device: ${secret.slice(0, 4)}…`);
      const page = await app.run("document.documentElement.outerHTML + [...document.querySelectorAll('input, textarea')].map((e) => e.value).join('\\n')");
      for (const secret of [PASSWORD, NEXT, THIRD, key, turned, "vsu_"]) assert.ok(!page.includes(secret));
    });

    await t.test("turned off: the vault is as it was", async () => {
      await openLock(app, true);
      await app.run(press(".vt-lock", "Turn off"));
      await app.until("!!document.querySelector('#vt-lk-pw')");
      await app.run(type("#vt-lk-pw", NEXT));
      await sleep(50);
      await app.run(press(".vt-lk", "Turn off"));
      await app.until("!document.querySelector('.vt-lk .vpf-in') && !document.querySelector('.vt-lock-b')", 30_000);
      await openLock(app, false);
      await app.until("document.querySelectorAll('.vt-r').length >= 4", 20_000);
    });

    await t.test("a link that sets it for the first time gives its recovery key on its page alone", async () => {
      const page = await app.page(linkFor(app, { mode: "vault_password_setup" }), { width: 390, height: 844 });
      try {
        await page.until("!!document.querySelector('#vf-np-new')", 20_000);
        await page.run(type("#vf-np-new", PASSWORD));
        await page.run(type("#vf-np-again", PASSWORD));
        await sleep(50);
        await page.run(press(".vf-card", "Enable Vault password"));
        await page.until("/^PRK1-/.test(document.querySelector('.vpf-key-c')?.textContent ?? '')", 30_000);
        await page.run("(document.querySelector('#vf-rk-saved').click(), true)");
        await sleep(50);
        await page.run(press(".vf-card", "Done"));
        await page.until("document.querySelector('.vf-card')?.dataset.state === 'done'");
      } finally {
        await page.close();
      }
      // Set elsewhere: this screen, open on the vault, is shut.
      await goTo(app, vaultAt());
      await app.until("!!document.querySelector('[data-vault=gate]')", 20_000);
    });

    await t.test("a link's answer lost, and too many tries with other links: it is as good as it was", async () => {
      const ask = askUnlock(app, thread, "On a poor line");
      const url = linkFor(app, { mode: "vault_unlock", ask, part: "u" }, thread);
      const page = await app.page(url, { width: 390, height: 844 });
      // Ten links that never were, from the same address: the hub hears no more from it for a minute.
      const bad = await app.page(`http://127.0.0.1:${app.port}/secret`, { width: 390, height: 844 });
      try {
        await page.until("!!document.querySelector('.vf-card[data-mode=vault_unlock] .vpf-in')", 20_000);
        const press_ = async () => {
          await page.run(type(".vf-card .vpf-in", PASSWORD));
          await sleep(50);
          await page.run(press(".vf-card", "Unlock & Allow"));
        };
        await page.run("(globalThis.__ws = WebSocket, globalThis.WebSocket = class extends EventTarget { constructor() { super(); setTimeout(() => this.onclose?.()); } close() {} }, true)");
        await press_();
        await page.until("/No answer from your hub\\. Check Pill, or try again/.test(document.querySelector('.vf-card .vpf-why')?.innerText ?? '')", 10_000);
        assert.doesNotMatch(await page.run("document.querySelector('.vf-card').innerText"), /Not sent/);
        await page.run("(globalThis.WebSocket = globalThis.__ws, true)");
        for (let i = 0; i < 10; i++) {
          await bad.run(`(location.href = "about:blank", true)`).catch(() => {});
          await bad.until("location.href === 'about:blank'");
          await bad.run(`(location.href = ${J(url.replace(/sit_[0-9a-f]{64}/, `sit_${"0".repeat(63)}${i}`))}, true)`).catch(() => {});
          await bad.until("document.querySelector('.vf-card')?.dataset.state === 'fault'", 20_000);
        }
        await press_();
        await page.until("/Too many tries\\. Try again in a minute/.test(document.querySelector('.vf-card .vpf-why')?.innerText ?? '')", 20_000);
        assert.equal(await page.run("document.querySelector('.vf-card').dataset.state"), "form", "the link stays usable");
        await sleep(61_000);
        await press_();
        await page.until("document.querySelector('.vf-card')?.dataset.state === 'done'", 20_000);
      } finally {
        await bad.close();
        await page.close();
      }
      assert.equal((await answered(app, ask)).value.kind, "yes");
    });

    const errors = app.said.filter((s) => s.level === "error").map((s) => s.text).filter((e) => !/favicon|ResizeObserver|net::ERR/.test(e));
    assert.deepEqual(errors, []);
  } finally {
    await app.close();
  }
});
