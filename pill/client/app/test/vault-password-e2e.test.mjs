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
// - a locked login replaced from its ask with the password typed there, on its page and on its card, after a wrong one
//   and with the line down, before it is sent and after; on a hub from before that, refused in the ask as it was;
//   under a finger nothing of its question moves at the press, and a long name wraps clear of Close;
// - a link's unlock through a wrong password, its item changed meanwhile, an answer lost and many tries with others, and a
//   link's first setup;
// - a card saved on file: allowed in one press with no password, and with it; its risk there word for word and over its
//   answers on a phone too, whatever its merchant is called; locked, no card's end; on a link, the same, and again after a
//   wrong password;
// - no error in the console, none uncaught, on the app's page or a link's;
// - nothing typed, no key and no token is left in the page, its storage or the outbox.
//
//   CHROME=… node --test test/vault-password-e2e.test.mjs   (needs target/release/pill-hub, stand_in_node and a vite build)

import { test } from "node:test";
import assert from "node:assert/strict";
import { DROP, HOLD, J, LET_GO, LONG, NEXT, PASSWORD, UNDROP, UNLOCKED, askCardSave, askLogin, askSpend, askUnlock, cmd, connectSource, focusFaults, goTo, keepLong, keySaved, lineText, linkFor, lit, openAsk, openInbox, openLock, openVault, partOf, press, replaceLogin, rows, saveOver, setPassword, sleep, stock, type, unlockSettings, vaultApp, vaultAt } from "./vault-password-world.mjs";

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

/**
 * The names of what the page sends, in `__sent`; and while `__holding`, the next change of the password goes to the hub
 * and its answer is kept back, in `__held`, to be let through later. `__came`: how many the hub has answered.
 */
const HOLD_CHANGES = `(() => { const p = __pill.the(); const send = p.send; window.__sent = []; window.__held = []; window.__came = 0; p.send = function (name, ...rest) { window.__sent.push(name); const sent = send.call(p, name, ...rest); if (!window.__holding || name !== "vault.password_change") return sent; window.__holding = false; void sent.answer.then((a) => (window.__came += a.ok ? 1 : 0)); return { id: sent.id, answer: new Promise((r) => window.__held.push(() => void sent.answer.then(r))) }; }; return true; })()`;

/** The next login replaced goes to the hub, and its answer is kept in `__held` once it is in, until `LET_GO` (after `HOLD`). */
const HOLD_ANSWER = `(() => { const p = __pill.the(); const send = p.send; p.send = function (name, ...rest) { const sent = send.call(p, name, ...rest); if (name !== "vault.replace_secret_for_ask") return sent; p.send = send; return { id: sent.id, answer: new Promise((r) => void sent.answer.then((a) => window.__held.push(() => r(a)))) }; }; return true; })()`;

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

    await t.test("a locked login replaced from its ask, a wrong password and a line down first; the vault stays locked", async () => {
      const rs = ".um-secret-rs";
      const login = { username: "billing@example.com", password: "a-replaced-login-0123" };
      const field = (scope, key) => app.run(`document.querySelector(${J(`${scope} [data-key=${key}] input`)})?.value ?? ""`);
      const ask = askLogin(app, thread);
      assert.throws(() => cmd(app.hub, "ask.answer", { ask, part: "l", value: { kind: "given", secret: J({ ...login, urls: [] }), replace: true } }), "refused with no password");
      await openAsk(app, ask);
      await replaceLogin(app, ".akv", login);
      await app.until(`document.activeElement === document.querySelector('${rs} .vpf-in')`, 5_000);
      assert.equal(await app.run(`document.querySelector('${rs} .vpf-pri').getAttribute("aria-disabled")`), "true", "waits for a password");
      // The focus opens past the words over the field, so the dialog is described by them.
      assert.match(await app.run(`(() => { const by = document.querySelector('${rs}[role=dialog]')?.getAttribute("aria-describedby"); const p = by && document.getElementById(by); return p?.matches('${rs} .u-sheet-b > p') ? p.textContent : ""; })()`), /This cannot be undone\.$/);
      for (const mode of ["ink", "paper"]) {
        await lit(app, mode);
        assert.deepEqual(await focusFaults(app, [`${rs} .vpf-in`, `${rs} .vpf-pri`, `${rs} .vpf-alt`, `${rs} .um-secret-keep`]), [], mode);
      }
      await app.run(type(`${rs} .vpf-in`, "wrong wrong"));
      await sleep(50);
      await app.run(press(rs, "Unlock & Replace"));
      await app.until(`document.querySelector('${rs} .vpf-why')?.innerText.includes("Wrong password")`, 20_000);
      assert.equal(await app.run(`document.querySelector('${rs} .vpf-in').value`), "", "emptied");
      assert.deepEqual([await field(".akv", "username"), await field(".akv", "password")], [login.username, login.password], "the login is kept for the next try");
      assert.equal(partOf(app, ask).answer ?? null, null);
      // Closed and asked again, nothing said of the last one is left, nor anything typed.
      await app.run(type(`${rs} .vpf-in`, PASSWORD));
      await app.run(press(rs, "Keep the saved one"));
      await app.until(`!document.querySelector('${rs}')`, 10_000);
      await app.run("(document.querySelector('.akv .um-secret-bar .u-btn.pri').click(), true)");
      await app.until(`!!document.querySelector('${rs} .vpf-in')`, 10_000);
      assert.deepEqual([await app.run(`document.querySelector('${rs} .vpf-in').value`), await text(app, `${rs} .vpf-why:not([hidden])`)], ["", ""]);
      // With no line, nothing goes, now or later.
      await app.run(type(`${rs} .vpf-in`, PASSWORD));
      await app.run(DROP);
      await sleep(50);
      await app.run(press(rs, "Unlock & Replace"));
      await app.until(`!!document.querySelector('${rs} .vpf-why:not([hidden])')?.innerText.trim()`, 10_000);
      assert.equal(await app.run(`document.querySelector('${rs} .vpf-in').value`), PASSWORD, "what was typed stays");
      await app.run(UNDROP);
      await sleep(500);
      assert.equal(partOf(app, ask).answer ?? null, null, "nor once the line is back");
      await app.run(press(rs, "Unlock & Replace"));
      const a = await answered(app, ask);
      assert.deepEqual([a.value.kind, a.value.kept, a.value.how_kept, a.through], ["given", "SUPPLIER_LOGIN", "replaced", "web"]);
      await app.until(`!document.querySelector('${rs}') && !!document.querySelector('.akv .um-secret[data-mode=sealed]')`, 10_000);
      assert.match(await text(app, ".akv"), /Replaced SUPPLIER_LOGIN/);
      const page = await app.run("document.documentElement.outerHTML + [...document.querySelectorAll('input, textarea')].map((f) => f.value).join() + JSON.stringify({ ...localStorage }) + JSON.stringify({ ...sessionStorage })");
      assert.deepEqual([PASSWORD, login.password].filter((x) => page.includes(x)), [], "nothing typed is left");
      assert.equal(rows(app.hub, "workspace")[0].vault_lock.enabled, true);

      // And on its card in the thread.
      const again = askLogin(app, thread, "Sign in to the supplier portal once more");
      await goTo(app, { project: rows(app.hub, "ask").find((x) => x.id === again).project, screen: { kind: "thread", id: thread } });
      const card = `article.ask:has([data-part=l]:not([data-mode=sealed]))`;
      await replaceLogin(app, card, { ...login, password: "a-second-login-0123" });
      await app.run(type(`${rs} .vpf-in`, PASSWORD));
      await sleep(50);
      await app.run(press(rs, "Unlock & Replace"));
      assert.equal((await answered(app, again)).value.how_kept, "replaced");
    });

    await t.test("denied with nothing typed", async () => {
      const ask = askUnlock(app, thread, "Download them again");
      await openAsk(app, ask);
      await app.run(press(".akv [data-kind=vault_unlock]", "Deny"));
      assert.equal((await answered(app, ask)).value.kind, "no");
      await app.until("document.querySelector('.akv [data-kind=vault_unlock]')?.dataset.state === 'denied'", 10_000);
    });

    await t.test("answered before the device's copy ever held the ask: the page reads how it ended", async () => {
      // What a line behind the hub leaves the page with: the hub's record alone, the copy never saying a word of the ask.
      await app.run("(() => { const p = __pill.the(); const real = p.watchRow.bind(p); p.watchRow = (kind, key, fn) => { if (kind !== 'ask') return real(kind, key, fn); queueMicrotask(() => fn(null, false)); return () => {}; }; return true; })()");
      try {
        for (const [word, state] of [["Deny", "denied"], ["Unlock & Allow", "allowed"]]) {
          const ask = askUnlock(app, thread, `Download them unseen, ${state}`);
          await openAsk(app, ask);
          const part = `.main.akv[data-ask="${ask}"] [data-kind=vault_unlock]`;
          await app.until(`!!document.querySelector(${J(`${part} .vpf-in`)})`, 20_000);
          if (state === "allowed") await app.run(type(`${part} .vpf-in`, PASSWORD));
          await sleep(50);
          await app.run(press(part, word));
          await app.until(`document.querySelector(${J(part)})?.dataset.state === ${J(state)}`, 10_000);
        }
      } finally {
        await app.run("delete __pill.the().watchRow");
      }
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

    await t.test("a link open while its item changed: a wrong password shows it as it is now", async () => {
      const ask = askUnlock(app, thread, "Ship the release", { secret: "DEPLOY_KEY", action: "secret_env", reason: "Publish the release", target: "deploy job" });
      const page = await app.page(linkFor(app, { mode: "vault_unlock", ask, part: "u" }, thread), { width: 390, height: 844 });
      const item = () => page.run("[...document.querySelectorAll('.vf-card .vf-item :is(.vf-item-n, .u-chip)')].map((x) => x.textContent)");
      const value = "sk-live-0123456789abcdef";
      try {
        await page.until("!!document.querySelector('.vf-card[data-mode=vault_unlock] .vpf-in')", 20_000);
        assert.deepEqual(await item(), ["Deploy key", "API key", "Give to a job"]);
        saveOver(app, "DEPLOY_KEY", "generic", "Release signing", value);
        await page.run(type(".vf-card .vpf-in", "not it at all"));
        await sleep(50);
        await page.run(press(".vf-card", "Unlock & Allow"));
        await page.until("document.querySelector('.vf-card .vpf-why')?.innerText.includes('2 tries left')", 20_000);
        assert.deepEqual(await item(), ["Release signing", "Secret", "Give to a job"]);
        await page.run(type(".vf-card .vpf-in", PASSWORD));
        await sleep(50);
        await page.run(press(".vf-card", "Unlock & Allow"));
        await page.until("document.querySelector('.vf-card')?.dataset.state === 'done'", 20_000);
      } finally {
        await page.close();
        saveOver(app, "DEPLOY_KEY", "api_key", "Deploy key", value);
      }
      assert.equal((await answered(app, ask)).value.kind, "yes");
    });

    await t.test("a link open while its item became a card with no label: said by the card, and what a yes is for with it", async () => {
      const ask = askUnlock(app, thread, "Whatever it is by then", { secret: "DEPLOY_KEY", action: "use", reason: "Publish the release", target: "deploy job" });
      const page = await app.page(linkFor(app, { mode: "vault_unlock", ask, part: "u" }, thread), { width: 390, height: 844 });
      const item = () => page.run("[...document.querySelectorAll('.vf-card .vf-r:has(.vf-item) :is(dt, .vf-item-n, .u-chip)')].map((x) => x.textContent)");
      try {
        await page.until("!!document.querySelector('.vf-card[data-mode=vault_unlock] .vpf-in')", 20_000);
        assert.deepEqual(await item(), ["Item", "Deploy key", "API key", "Give to a job"]);
        saveOver(app, "DEPLOY_KEY", "card", undefined, J({ cardholder: "A Member", number: "4242 4242 4242 4242", exp_month: 12, exp_year: 2030, cvv: "987" }));
        await page.run(type(".vf-card .vpf-in", "not it at all"));
        await sleep(50);
        await page.run(press(".vf-card", "Unlock & Allow"));
        await page.until("document.querySelector('.vf-card .vpf-why')?.innerText.includes('2 tries left')", 20_000);
        assert.deepEqual(await item(), ["Card", "Visa 4242", "Fill card"]);
        await page.run(press(".vf-card", "Deny"));
        await page.until("document.querySelector('.vf-card')?.dataset.state === 'done'", 20_000);
      } finally {
        await page.close();
        saveOver(app, "DEPLOY_KEY", "api_key", "Deploy key", "sk-live-0123456789abcdef");
      }
      assert.equal((await answered(app, ask)).value.kind, "no");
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

    await t.test("a link's answer lost, and many tries with other links: it is as good as it was", async () => {
      const ask = askUnlock(app, thread, "On a poor line");
      const url = linkFor(app, { mode: "vault_unlock", ask, part: "u" }, thread);
      const page = await app.page(url, { width: 390, height: 844 });
      // Ten links that never were, from the same address: they are told to wait, this one never is.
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

test("the line lost once Unlock & Replace is pressed: never said to be kept, and nothing goes that was not sent when it was left", { timeout: 300_000 }, async (t) => {
  const app = await vaultApp({ signal: t.signal });
  try {
    const { thread } = stock(app);
    cmd(app.hub, "vault.password_enable", { password: PASSWORD });
    const rs = ".um-secret-rs";
    const login = { username: "billing@example.com", password: "a-login-in-flight-0123" };
    const first = [{ id: "how", kind: "choice", question: "How should it sign in?", options: [{ id: "login", label: "With the login", consequence: "It signs in as you do." }, { id: "none", label: "Not at all", consequence: "You download them yourself." }], recommended: "login" }];
    const primary = ".akv .um-secret-bar .u-btn.pri";
    const keep = () => app.run(`(() => { const b = document.querySelector('${rs} .um-secret-keep'); b.click(); return b.getAttribute("aria-disabled"); })()`);
    const escape = async () => {
      for (const kind of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type: kind, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    };
    const up = () => app.run(`!!document.querySelector('${rs} .u-sheet-f')`);
    const typed = () => app.run(`[...document.querySelectorAll('.akv :is([data-key=username], [data-key=password]) input')].map((f) => f.value)`);
    const idle = `!!document.querySelector('${primary}') && !document.querySelector('${primary}').getAttribute("aria-busy")`;
    const went = () => app.run("window.__sent.filter((name) => name === 'ask.answer' || name === 'vault.replace_secret_for_ask')");
    /** The ask on its page, its login typed, the password in its question, and Unlock & Replace pressed, what `held` names kept from the hub. */
    const pressed = async (title, held, more, password = PASSWORD) => {
      const ask = askLogin(app, thread, title, more);
      await openAsk(app, ask);
      await replaceLogin(app, ".akv", login);
      await app.run(type(`${rs} .vpf-in`, password));
      await sleep(50);
      await app.run(`(window.__sent = [], window.__hold = ${J(held)}, true)`);
      await app.run(press(rs, "Unlock & Replace"));
      await app.until("window.__held.length === 1", 20_000);
      return ask;
    };
    await app.run(HOLD);

    await t.test("the login may be written over yet, so it is never said to be kept; closed, the part says Replacing until the hub answers", async () => {
      const ask = await pressed("Sign in, the line lost", "vault.replace_secret_for_ask");
      assert.equal(await app.run(`document.querySelector('${rs} .vpf-in').value`), "", "emptied as it went");
      const caret = () => app.run(`(() => { const box = document.querySelector('${rs} .vpf-box'); return [box.hasAttribute("data-busy"), getComputedStyle(box.querySelector(".vpf-in")).caretColor === "rgba(0, 0, 0, 0)"]; })()`);
      assert.deepEqual(await caret(), [true, true], "no caret in a field that takes nothing");
      // High Contrast paints the field's tones one colour, and puts its own colour for the caret's, so one is drawn after
      // all: dim, and never blinking. The line is what says the keyboard is there.
      const line = () => app.run(`(() => { const box = document.querySelector('${rs} .vpf-box'), s = getComputedStyle(box), i = document.createElement("i"); i.style.color = "Highlight"; box.append(i); const chosen = getComputedStyle(i).color; i.remove(); return [s.outlineStyle, s.outlineWidth, s.outlineOffset, s.outlineColor === chosen]; })()`);
      try {
        await app.run(`(document.querySelector('${rs} .vpf-in').focus(), true)`);
        assert.equal((await line())[0], "none", "no line round it otherwise");
        await frame(app, { width: 1440, height: 900, forced: true });
        assert.deepEqual([(await caret())[0], await line()], [true, ["solid", "2px", "-2px", true]], "focused and out with the hub");
        await app.run(`(document.querySelector('${rs} .vpf-in').blur(), true)`);
        assert.deepEqual((await line()).slice(0, 2), ["solid", "1px"], "its edge alone, without the focus");
      } finally {
        await frame(app, { width: 1440, height: 900 });
        await app.run(`(document.querySelector('${rs} .vpf-in').focus(), true)`);
      }
      assert.equal(await keep(), "true");
      await escape();
      await sleep(300);
      assert.equal(await up(), true, "the line up, the question waits for the hub's word");
      assert.equal(await app.run(`document.querySelectorAll('${rs} .u-sheet-x').length`), 0, "no Close that does nothing");
      await app.run(DROP);
      await app.until(`!!document.querySelector('${rs} .u-sheet-x')`, 10_000);
      assert.equal(await keep(), "true", "still out: it goes again on the next line");
      await sleep(300);
      assert.equal(await up(), true);
      await app.run(`(document.querySelector('${rs} .u-sheet-x').click(), true)`);
      await app.until(`!document.querySelector('${rs}')`, 10_000);
      assert.deepEqual(await app.run(`(() => { const b = document.querySelector('${primary}'); return [b.innerText.trim(), b.getAttribute("aria-busy"), b.getAttribute("aria-disabled")]; })()`), ["Replacing", "true", "true"]);
      assert.equal(partOf(app, ask).answer ?? null, null);
      await app.run(UNDROP);
      await app.run(LET_GO);
      assert.equal((await answered(app, ask)).value.how_kept, "replaced");
      await app.until("!!document.querySelector('.akv .um-secret[data-mode=sealed]')", 10_000);
    });

    await t.test("left, and the Vault password turned off before the hub had it: nothing is written over in its place", async () => {
      const ask = await pressed("Sign in, left with the line down", "vault.replace_secret_for_ask");
      await app.run(DROP);
      await app.until(`!!document.querySelector('${rs} .u-sheet-x')`, 10_000);
      await escape();
      await app.until(`!document.querySelector('${rs}')`, 10_000);
      cmd(app.hub, "vault.password_disable", { password: PASSWORD });
      await app.run(UNDROP);
      await app.run(LET_GO);
      await app.until(idle, 20_000);
      await sleep(500);
      assert.deepEqual(await went(), ["vault.replace_secret_for_ask"], "no plain answer after it");
      assert.equal(partOf(app, ask).answer ?? null, null);
      assert.match(await text(app, ".akv .um-secret-err:not([hidden])"), /Your answer was not sent/);
      assert.deepEqual(await typed(), [login.username, login.password], "the login is still there");
      cmd(app.hub, "vault.password_enable", { password: PASSWORD });
    });

    await t.test("still up as the password is turned off: the same login goes as any other answer", async () => {
      const ask = await pressed("Sign in, the password turned off", "vault.replace_secret_for_ask");
      cmd(app.hub, "vault.password_disable", { password: PASSWORD });
      await app.run(LET_GO);
      assert.equal((await answered(app, ask)).value.how_kept, "replaced");
      assert.deepEqual(await went(), ["vault.replace_secret_for_ask", "ask.answer"]);
      await app.until(`!document.querySelector('${rs}')`, 10_000);
      cmd(app.hub, "vault.password_enable", { password: PASSWORD });
    });

    await t.test("a wrong password, and the Vault password turned off before the answer is in: the login said not to be replaced, on the part, the question closed", async () => {
      await app.run(HOLD_ANSWER);
      const ask = await pressed("Sign in, a wrong password, then none", "", undefined, "wrong wrong");
      cmd(app.hub, "vault.password_disable", { password: PASSWORD });
      await app.until(`!!document.querySelector('${rs} .u-btn.danger') && !document.querySelector('${rs} .vpf-in')`, 10_000);
      await app.run(LET_GO);
      await app.until(`(document.querySelector('.akv .um-secret-err:not([hidden])')?.innerText ?? "").trim() === "The login was not replaced. Try again."`, 10_000);
      await app.until(`!document.querySelector('${rs}') && ${idle}`, 10_000);
      assert.deepEqual(await typed(), [login.username, login.password], "the login is kept for the next try");
      assert.deepEqual(await went(), ["vault.replace_secret_for_ask"], "nothing goes by itself");
      assert.equal(partOf(app, ask).answer ?? null, null);
      cmd(app.hub, "vault.password_enable", { password: PASSWORD });
    });

    await t.test("turned off and on again with the question up: nothing of the last password is said of the next", async () => {
      await openAsk(app, askLogin(app, thread, "Sign in, off and on"));
      await replaceLogin(app, ".akv", login);
      await app.run(type(`${rs} .vpf-in`, "wrong wrong"));
      await sleep(50);
      await app.run(press(rs, "Unlock & Replace"));
      await app.until(`document.querySelector('${rs} .vpf-why')?.innerText.includes("Wrong password")`, 20_000);
      // What was wrong with the last one still said; then one half typed.
      for (const last of ["", "half typed"]) {
        if (last) await app.run(type(`${rs} .vpf-in`, last));
        cmd(app.hub, "vault.password_disable", { password: PASSWORD });
        await app.until(`!!document.querySelector('${rs} .u-btn.danger') && !document.querySelector('${rs} .vpf-in')`, 10_000);
        cmd(app.hub, "vault.password_enable", { password: PASSWORD });
        await app.until(`!!document.querySelector('${rs} .vpf-in')`, 10_000);
        assert.deepEqual(await app.run(`[document.querySelector('${rs} .vpf-in').value, document.querySelector('${rs} .vpf-why:not([hidden])')?.innerText ?? "", document.querySelector('${rs} .vpf-pri').getAttribute("aria-disabled")]`), ["", "", "true"], last);
      }
      await app.run(press(rs, "Keep the saved one"));
      await app.until(`!document.querySelector('${rs}')`, 10_000);
    });

    await t.test("lost while the question before it is answered: the password never goes, now or later", async () => {
      const ask = await pressed("Sign in, a question first", "ask.answer", first);
      await app.run(DROP);
      await app.run(LET_GO);
      await app.until(`/Can't reach your hub/.test(document.querySelector('${rs} .vpf-why:not([hidden])')?.innerText ?? "")`, 30_000);
      assert.deepEqual(await typed(), [login.username, login.password]);
      await app.run(UNDROP);
      await sleep(500);
      assert.ok(!(await went()).includes("vault.replace_secret_for_ask"), "nor once the line is back");
      assert.equal(partOf(app, ask, "l").answer ?? null, null);
      await app.run(type(`${rs} .vpf-in`, PASSWORD));
      await sleep(50);
      await app.run(press(rs, "Unlock & Replace"));
      for (let i = 0; i < 100 && !partOf(app, ask, "l").answer; i++) await sleep(100);
      assert.equal(partOf(app, ask, "l").answer?.value.how_kept, "replaced");
    });

    await t.test("lost and the password turned off while the question before it is answered: said on the part, the login kept", async () => {
      const ask = await pressed("Sign in, a question first, turned off", "ask.answer", first);
      cmd(app.hub, "vault.password_disable", { password: PASSWORD });
      await app.until(`!!document.querySelector('${rs} .u-btn.danger') && !document.querySelector('${rs} .vpf-in')`, 10_000);
      await app.run(DROP);
      await app.run(LET_GO);
      await app.until(`/Can't reach your hub/.test(document.querySelector('.akv .um-secret-err:not([hidden])')?.innerText ?? "")`, 30_000);
      assert.equal(await app.run(`!!document.querySelector('${rs}')`), false, "never under a question that is still up");
      assert.deepEqual(await typed(), [login.username, login.password]);
      await app.run(UNDROP);
      await sleep(500);
      assert.ok(!(await went()).includes("vault.replace_secret_for_ask"));
      assert.equal(partOf(app, ask, "l").answer ?? null, null);
      cmd(app.hub, "vault.password_enable", { password: PASSWORD });
    });

    await t.test("left while the question before it is answered: nothing is written over once the line is back", async () => {
      const ask = await pressed("Sign in, a question first, left", "ask.answer", first);
      await app.run(DROP);
      await app.until(`!!document.querySelector('${rs} .u-sheet-x')`, 10_000);
      await app.run(`(document.querySelector('${rs} .u-sheet-x').click(), true)`);
      await app.until(`!document.querySelector('${rs}')`, 10_000);
      await app.run(UNDROP);
      await app.run(LET_GO);
      await app.until(idle, 30_000);
      await sleep(500);
      assert.ok(!(await went()).includes("vault.replace_secret_for_ask"));
      assert.equal(partOf(app, ask, "l").answer ?? null, null);
      assert.match(await text(app, ".akv .um-secret-err:not([hidden])"), /Your answer was not sent/);
      assert.deepEqual(await typed(), [login.username, login.password]);
    });

    await t.test("a wrong password, and the question closed before the answer is in: the login said not to be replaced, never a wrong password beside its own", async () => {
      await app.run(HOLD_ANSWER);
      const ask = await pressed("Sign in, a wrong password, then closed", "", undefined, "wrong wrong");
      await app.run(DROP);
      await app.until(`!!document.querySelector('${rs} .u-sheet-x')`, 10_000);
      await app.run(`(document.querySelector('${rs} .u-sheet-x').click(), true)`);
      await app.until(`!document.querySelector('${rs}')`, 10_000);
      await app.run(UNDROP);
      await app.run(LET_GO);
      await app.until(idle, 20_000);
      assert.equal((await text(app, ".akv .um-secret-err:not([hidden])")).trim(), "The login was not replaced. Try again.");
      assert.deepEqual(await typed(), [login.username, login.password], "the login is kept for the next try");
      assert.deepEqual(await went(), ["vault.replace_secret_for_ask"], "nothing goes by itself");
      assert.equal(partOf(app, ask).answer ?? null, null);
    });
  } finally {
    await app.close();
  }
});

test("under a finger, the question stays where it is while the hub has the answer, and a long name is read whole", { timeout: 300_000 }, async (t) => {
  const app = await vaultApp({ width: 834, height: 1194, chrome: ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"], signal: t.signal });
  try {
    const { thread } = stock(app);
    keepLong(app);
    cmd(app.hub, "vault.password_enable", { password: PASSWORD });
    const rs = ".um-secret-rs";
    const login = { username: "billing@example.com", password: "a-login-by-finger-0123" };
    const at = async (width, height) => {
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
      await app.send("Page.reload");
      await sleep(500);
      await app.until(`typeof __pill !== "undefined" && (document.documentElement.dataset.uAt === "phone") === ${width < 600} && matchMedia("(pointer: coarse)").matches && !!document.querySelector(".col, .main")`, 30_000);
    };
    /** Where the sheet, its words, its field and its buttons are. */
    const boxes = () => app.run(`Object.fromEntries(["", " .u-sheet-b > p", " .vpf-box", " .um-secret-keep", " .um-secret-unlock"].map((s) => { const r = document.querySelector("${rs}" + s).getBoundingClientRect(); return [s || "sheet", [r.x, r.y, r.width, r.height].map((n) => Math.round(n * 10) / 10)]; }))`);
    for (const [size, width, height] of [["tablet", 834, 1194], ["phone", 390, 844]]) {
      await t.test(`${size}: nothing moves at the press`, async () => {
        await at(width, height);
        const ask = askLogin(app, thread, `Sign in on a ${size}`);
        await openAsk(app, ask);
        await replaceLogin(app, ".akv", login);
        await app.run(type(`${rs} .vpf-in`, PASSWORD));
        await sleep(400);
        const before = await boxes();
        const grab = () => app.run(`(() => { const g = document.querySelector('${rs} .u-grab'); if (!g) return false; const s = getComputedStyle(g); return s.display !== "none" && s.visibility !== "hidden"; })()`);
        assert.equal(await grab(), size === "phone");
        await app.run(HOLD);
        await app.run('(window.__hold = "vault.replace_secret_for_ask", true)');
        await app.run(press(rs, "Unlock & Replace"));
        await app.until("window.__held.length === 1", 20_000);
        await sleep(400);
        assert.equal(await app.run(`document.querySelector('${rs} .um-secret-unlock').textContent.trim()`), "Replacing");
        assert.deepEqual(await boxes(), before);
        assert.equal(await grab(), false, "no handle that does nothing");
        await app.run(LET_GO);
        assert.equal((await answered(app, ask)).value.how_kept, "replaced");
      });
    }
    await t.test("phone: a long name wraps inside the sheet, clear of Close", async () => {
      await openAsk(app, askLogin(app, thread, "Sign in to the billing portal", [], LONG));
      await replaceLogin(app, ".akv", login);
      await sleep(400);
      const h = await app.run(`(() => { const h = document.querySelector('${rs} .u-sheet-h > h2'); const r = document.createRange(); r.selectNodeContents(h); const all = [...r.getClientRects()]; return { said: h.textContent, right: Math.max(...all.map((b) => b.right)), left: Math.min(...all.map((b) => b.left)), lines: new Set(all.map((b) => Math.round(b.bottom))).size, close: document.querySelector('${rs} .u-sheet-x').getBoundingClientRect().left }; })()`);
      assert.ok(h.said.includes(LONG), h.said);
      assert.ok(h.left >= 0 && h.right <= h.close && h.lines > 1, J(h));
    });
  } finally {
    await app.close();
  }
});

test("a hub from before a locked login is replaced in its ask: no password is asked for, and it is refused as it was", { timeout: 300_000 }, async (t) => {
  const app = await vaultApp({ features: "vault_sync_ui,-vault_ask_replace_unlock", signal: t.signal });
  try {
    const { thread } = stock(app);
    cmd(app.hub, "vault.password_enable", { password: PASSWORD });
    const ask = askLogin(app, thread);
    await openAsk(app, ask);
    await replaceLogin(app, ".akv", { username: "billing@example.com", password: "never-kept-0123" });
    assert.equal(await app.run("document.querySelectorAll('.um-secret-rs .vpf-in').length"), 0);
    await app.run(press(".um-secret-rs", "Replace"));
    await app.until("/locked by the Vault password/.test(document.querySelector('.akv .um-secret-err:not([hidden])')?.innerText ?? '')", 20_000);
    assert.equal(partOf(app, ask).answer ?? null, null);
  } finally {
    await app.close();
  }
});

const RISK = "The merchant can charge this card later, for any amount, and Pill can't stop it.";
/** A merchant's name that would turn a sentence it began into its opposite. */
const LIAR = "Bupa only. No one";
const SAVE = ".akv [data-kind=card_save]";
/** The card `stock` keeps, to keep it again under another name. */
const CARD = J({ cardholder: "A Member", number: "4242 4242 4242 4242", exp_month: 12, exp_year: 2030, cvv: "987" });

test("a card saved on file: read with its risk, allowed by its owner's own press, with the Vault password where one is on", { timeout: 300_000 }, async (t) => {
  const app = await vaultApp({ signal: t.signal });
  try {
    await app.listen();
    const { project, thread } = stock(app);
    const risk = (sel) => app.run(`[...document.querySelectorAll(${J(`${sel} .vt-risk`)})].map((e) => e.innerText.trim())`);

    await t.test("with no password: Allow saving, a plain yes; then what was allowed, its risk still there", async () => {
      const ask = askCardSave(app, thread, "Keep the workspace running", { vendor: LIAR });
      await openAsk(app, ask);
      await app.until(`!!document.querySelector(${J(`${SAVE} .nip-acts`)})`, 20_000);
      const shown = await text(app, SAVE);
      for (const said of ["4242", LIAR, "Keep the test workspace running after its trial ends", "Billed monthly for what is used", "Allow saving", "Deny"]) assert.ok(shown.includes(said), `${said}: ${shown}`);
      assert.ok(!/Unlock|[$€]|\b0\b|\bSite\b/.test(shown), shown);
      assert.deepEqual(await risk(SAVE), [RISK], "the same sentence, whoever the merchant says it is");
      assert.equal(await app.run("!!document.querySelector('.akv .vpf-in')"), false);
      await app.run(press(SAVE, "Allow saving"));
      const answer = await answered(app, ask);
      assert.equal(answer.value.kind, "yes");
      assert.equal(answer.approved_for ?? null, null, "its thread's alone");
      await app.until(`document.querySelector(${J(SAVE)})?.dataset.state === "allowed"`, 20_000);
      assert.match(await text(app, SAVE), /Saving allowed/);
      assert.deepEqual(await risk(SAVE), [RISK]);
      assert.ok(!/saved/i.test(await text(app, SAVE)));
    });

    await t.test("denied: no risk to read any more", async () => {
      const ask = askCardSave(app, thread, "Keep a second workspace running");
      await openAsk(app, ask);
      await app.until(`!!document.querySelector(${J(`${SAVE} .nip-acts`)})`, 20_000);
      await app.run(press(SAVE, "Deny"));
      assert.equal((await answered(app, ask)).value.kind, "no");
      await app.until(`document.querySelector(${J(SAVE)})?.dataset.state === "denied"`, 20_000);
      assert.deepEqual(await risk(SAVE), []);
    });

    await t.test("in Inbox it is a row with no tick, and says who keeps the card", async () => {
      const ask = askCardSave(app, thread, "Keep a third workspace running");
      await openInbox(app);
      const row = `[data-ask-id="${ask}"]`;
      await app.until(`document.querySelector(${J(row)})?.innerText.includes("Save card on file with Example Cloud")`, 20_000);
      assert.match(await text(app, `${row} .akr-no`), /^\s*Save card\s*$/);
      cmd(app.hub, "ask.withdraw", { ask });
    });

    cmd(app.hub, "vault.password_enable", { password: PASSWORD });
    await t.test("locked: the card's name alone, and the password with the yes; the risk and the yes on one phone screen", async () => {
      const ask = askCardSave(app, thread, "Keep a fourth workspace running", { vendor: LIAR });
      await openAsk(app, ask);
      await app.until("!!document.querySelector('.akv .vpf-in')", 20_000);
      const shown = await text(app, SAVE);
      assert.ok(shown.includes("Travel card") && shown.includes("Card") && !/4242|12\/30|Visa/.test(shown), shown);
      assert.deepEqual(await risk(SAVE), [RISK]);
      await frame(app, { width: 390, height: 844, finger: true });
      await app.until(`!!document.querySelector(${J(`${SAVE} .vpf-pri`)})?.getClientRects().length`, 20_000);
      const spans = await app.run(`(() => { const [a, b] = [${J(`${SAVE} .vt-risk`)}, ${J(`${SAVE} .vpf-pri`)}].map((s) => document.querySelector(s).getBoundingClientRect()); return { apart: b.bottom - a.top, over: a.bottom <= b.top, high: b.height }; })()`);
      // An on-screen keyboard leaves about 500 of the 844.
      assert.ok(spans.over && spans.apart < 420 && spans.high >= 43.5, J(spans));
      await frame(app, { width: 1440, height: 900 });
      await app.run(type(".akv .vpf-in", PASSWORD));
      await sleep(50);
      await app.run(press(SAVE, "Unlock & Allow saving"));
      const answer = await answered(app, ask);
      assert.deepEqual([answer.value.kind, answer.through], ["yes", "vault_password"]);
      await app.until(`document.querySelector(${J(SAVE)})?.dataset.state === "allowed"`, 20_000);
      assert.match(await text(app, SAVE), /Saving allowed[\s\S]*Vault locked/);
    });

    await t.test("on its thread's card, under a heading of its own", async () => {
      askCardSave(app, thread, "Keep a fifth workspace running");
      await goTo(app, { project, screen: { kind: "thread", id: thread } });
      const card = "article.ask [data-kind=card_save][data-state=open]";
      await app.until(`!!document.querySelector(${J(`${card} .vpf-in`)})`, 20_000);
      assert.equal((await text(app, `${card} .nip-h`)).trim(), "Save card on file?");
      assert.deepEqual(await risk(card), [RISK]);
    });

    await t.test("on a link: its terms, its risk, and the password; after a wrong one, all of it again, its card as it is by then", async () => {
      const ask = askCardSave(app, thread, "Keep a sixth workspace running", { vendor: LIAR });
      const page = await app.page(linkFor(app, { mode: "vault_unlock", ask, part: "c" }, thread));
      try {
        await page.until("!!document.querySelector('.vf-card .vpf-in')", 20_000);
        const told = async (card) => {
          const shown = await text(page, ".vf-card");
          for (const said of ["Save card on file", card, LIAR, "Keep the test workspace running after its trial ends", "Billed monthly for what is used", RISK, "Unlock & Allow saving"]) assert.ok(shown.includes(said), `${said}: ${shown}`);
          assert.ok(!/Fill card|Unlock for one use|Used on/.test(shown), shown);
          assert.equal(shown.split(RISK).length, 2, "once");
          assert.equal(await text(page, ".vf-card .vf-item-n"), card);
        };
        await told("Travel card");
        // Its card renamed while the link is open: what is drawn after the refusal is what came with it.
        saveOver(app, "TRAVEL_CARD", "card", "Workspace card", CARD);
        await page.run(type(".vf-card .vpf-in", "not it at all"));
        await sleep(50);
        await page.run(press(".vf-card", "Unlock & Allow saving"));
        await page.until("document.querySelector('.vf-card .vpf-why')?.innerText.includes('2 tries left')", 20_000);
        assert.match(await text(page, ".vf-card .vpf-why"), /Wrong password/);
        assert.equal(await page.run("document.querySelector('.vf-card').dataset.state"), "form", "the link is still good");
        assert.equal(await page.run("document.querySelector('.vf-card .vpf-in').value"), "", "nothing typed is kept");
        await told("Workspace card");
        assert.equal(partOf(app, ask).answer ?? null, null, "nothing was allowed");
        await page.run(type(".vf-card .vpf-in", PASSWORD));
        await sleep(50);
        await page.run(press(".vf-card", "Unlock & Allow saving"));
        assert.equal((await answered(app, ask)).value.kind, "yes");
        await page.until("document.querySelector('.vf-card')?.dataset.state === 'done'", 20_000);
      } finally {
        await page.close();
        saveOver(app, "TRAVEL_CARD", "card", "Travel card", CARD);
      }
    });

    const errors = app.said.filter((s) => s.level === "error").map((s) => s.text).filter((e) => !/favicon|ResizeObserver|net::ERR/.test(e));
    assert.deepEqual(errors, []);
  } finally {
    await app.close();
  }
});
