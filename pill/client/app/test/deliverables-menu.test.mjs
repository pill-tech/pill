// Deliverables is opened from the "···" menu beside the title, Home's and every project's, whether or not anything was
// delivered there (owner, 22 Dec 2026): never a row of the sidebar, never in the phone's More, and no switch in Settings.
// Off a phone the same menus lead with Overview, the scope's own page (owner, 25 Dec 2026).
// The real app on a hub: a desktop with a mouse, an iPad and a phone under a finger. Then the list itself: a row opened,
// searched, narrowed by kind, what it says when the hub has more than it gave, and when a later read fails.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, rows, seedDeliverables, seedTextDeliverable } from "./deliverables-seed.mjs";

// The Library as a list is what is read here: drawn unasked only on a hub that does not offer its grid
// (`deliverables/DeliverablesIndex.tsx`), so the demo's is told to leave that out.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "-deliverables_library_v2" });

const J = JSON.stringify;
/** The scope's own page off a phone: Home's briefing, and a project's. */
const HOME_PAGE = ".home-th";
const PROJECT_PAGE = ".main.pjo";
/** `DELIVERABLES_SHOTS=<folder>` keeps pictures of the list. */
const SHOTS = process.env.DELIVERABLES_SHOTS ?? "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const TRIGGER = `document.querySelector('.col > .pj [data-slot=menu-trigger]')`;
const ITEMS = `[...document.querySelectorAll('.pj [data-slot=menu-content]:popover-open .mi')]`;

for (const [name, width, height, finger] of [["desktop", 1440, 900, false], ["iPad", 834, 1194, true], ["phone", 390, 844, true]]) {
  test(`${name}: Home's menu and each project's open Deliverables, with nothing delivered and with something; no row, no switch`, async (t) => {
    const app = await openApp({ bare: true, width, height, hover: !finger, signal: t.signal });
    try {
      if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const at = async (hash) => {
        await app.run(`(location.hash = ${J(hash)}, true)`);
        await app.until(`location.hash === ${J(hash)}`);
      };
      /** The place's menu opened, measured, and Deliverables chosen from it: the screen it opens is the place's own. */
      const through = async (hash, label, items) => {
        await at(hash);
        await app.until(`${TRIGGER}?.getAttribute('aria-label') === ${J(label)}`, 15_000);
        const row = await app.run(`[...document.querySelectorAll('.col li')].some((l) => l.textContent.trim() === 'Deliverables')`);
        assert.equal(row, false, `${hash}: no row in the sidebar`);
        await app.run(`(${TRIGGER}.click(), true)`);
        await app.until(`${ITEMS}.length > 0`);
        const m = await app.run(`(() => { const t = ${TRIGGER}.getBoundingClientRect(); const c = document.querySelector('.pj [data-slot=menu-content]:popover-open').getBoundingClientRect(); const i = ${ITEMS}.find((x) => x.textContent.trim() === 'Deliverables')?.getBoundingClientRect();
          return { said: ${ITEMS}.map((x) => x.textContent.trim()), trigger: [t.width, t.height], item: i?.height ?? 0, inside: c.left >= 0 && c.right <= innerWidth && c.top >= t.bottom && c.bottom <= innerHeight }; })()`);
        assert.deepEqual(m.said, items, hash);
        assert.ok(m.inside, `${hash}: the menu under its button, inside the window ${J(m)}`);
        if (finger) assert.ok(m.trigger[0] >= 43.5 && m.trigger[1] >= 43.5 && m.item >= 43.5, `${hash}: a finger's targets ${J(m)}`);
        await app.run(`(${ITEMS}.find((x) => x.textContent.trim() === 'Deliverables').click(), true)`);
        await app.until(`location.hash === ${J(`${hash}${hash.endsWith("/") ? "" : "/"}deliverables`)}`);
      };
      /** Overview chosen from the same menu, open over the place's Deliverables: the scope's own page, at its own address. */
      const overview = async (hash, label, page) => {
        await app.until(`location.hash === ${J(`${hash}${hash.endsWith("/") ? "" : "/"}deliverables`)} && ${TRIGGER}?.getAttribute('aria-label') === ${J(label)}`, 15_000);
        assert.equal(await app.run(`!!document.querySelector(${J(page)})`), false, `${hash}: not on its Overview yet`);
        await app.run(`(${TRIGGER}.click(), true)`);
        await app.until(`${ITEMS}.length > 0`);
        await app.run(`(${ITEMS}.find((x) => x.textContent.trim() === 'Overview').click(), true)`);
        await app.until(`location.hash === ${J(hash)} && !!document.querySelector(${J(page)}) && !document.querySelector('.dlx')`, 15_000);
        // Chosen again where it already is: nothing moves, and Back has no second entry to cross.
        const before = await app.run(`history.length`);
        await app.run(`(${TRIGGER}.click(), true)`);
        await app.until(`${ITEMS}.length > 0`);
        await app.run(`(${ITEMS}.find((x) => x.textContent.trim() === 'Overview').click(), true)`);
        await app.until(`${ITEMS}.length === 0`);
        await app.run(`new Promise((r) => setTimeout(() => r(true), 200))`);
        assert.deepEqual(await app.run(`[location.hash, history.length]`), [hash, before], `${hash}: Overview from Overview`);
      };
      const OVER = name === "phone" ? [] : ["Overview"];
      // Home's Terminal is in a phone's More instead.
      const HOME = name === "phone" ? ["Deliverables"] : [...OVER, "Deliverables", "Terminal"];
      const PROJECT = [...OVER, "Agent Activity", "Deliverables", "Queue", "Settings", "Message board", "Terminal", "Pause", "Stop"];
      const empty = () => app.until(`document.querySelector('.dlx')?.textContent.includes('Nothing delivered yet')`, 15_000);

      cmd(app.hub, "harness.add", { name: "claude-code", version: "1" });
      cmd(app.hub, "project.create", { name: "Launch" });
      cmd(app.hub, "project.create", { name: "Quiet" });
      const id = (n) => rows(app.hub, "project").find((p) => p.name === n).id;
      await app.until(`__pill.the().status.caughtUp`, 30_000);
      await through("#/", "Home menu", HOME);
      await empty();
      if (name !== "phone") await overview("#/", "Home menu", HOME_PAGE);
      await through(`#/p/${id("Quiet")}`, "Quiet menu", PROJECT);
      await empty();
      if (name !== "phone") await overview(`#/p/${id("Quiet")}/`, "Quiet menu", PROJECT_PAGE);

      const seeded = seedDeliverables(app.hub);
      const at_ = rows(app.hub, "project").find((p) => p.id === seeded.project).name;
      await through("#/", "Home menu", HOME);
      await app.until(`!!document.querySelector('.dlx .dlx-r')`, 25_000);
      await through(`#/p/${seeded.project}`, `${at_} menu`, PROJECT);
      await app.until(`!!document.querySelector('.dlx .dlx-r')`, 25_000);
      // Each kind's name whole inside its own choice, never over the next one's.
      const cut = await app.run(`[...document.querySelectorAll('.dlx-k > button')].filter((b) => b.scrollWidth > b.clientWidth + 1).map((b) => b.textContent)`);
      assert.deepEqual(cut, [], "a kind's name cut");

      await at("#/settings/general");
      await app.until(`document.querySelectorAll('.us-page [role=switch]').length > 0`, 15_000);
      assert.equal(await app.run(`document.querySelector('.us-page').textContent.includes('Deliverables')`), false, "no switch in Settings");
      if (name === "phone") {
        await at("#/");
        await app.until(`!!document.querySelector('nav [data-tab=more]')`, 10_000);
        await app.run(`(document.querySelector('nav [data-tab=more]').click(), true)`);
        await app.until(`!!document.querySelector('.u-more .u-more-b')`);
        assert.equal(await app.run(`document.querySelector('.u-more').textContent.includes('Deliverables')`), false, "not in More");
      }
    } finally {
      await app.close();
    }
  });
}

test("the list of a hub from before pages of it: a row opens, search and kind narrow it, a cut list says so, and a failed refresh says so until one lands", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ bare: true, width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    cmd(app.hub, "harness.add", { name: "claude-code", version: "1" });
    cmd(app.hub, "project.create", { name: "Launch" });
    const sheet = seedDeliverables(app.hub);
    const text = seedTextDeliverable(app.hub, { name: "launch-plan.md", mime: "text/markdown", text: "# Launch plan\n" });
    await app.until(`__pill.the().status.caughtUp`, 30_000);
    // The hub as one from before `deliverables_paged`: its status never says it.
    await app.run(`(() => {
      const c = __pill.the(), told = [...c.statusListeners];
      const before = (s) => ({ ...s, features: (s.features ?? []).filter((f) => f !== "deliverables_paged") });
      c.statusListeners.clear();
      for (const fn of told) c.statusListeners.add((s) => fn(before(s)));
      for (const fn of [...c.statusListeners]) fn(c.status);
      return true;
    })()`);
    // The hub's own answers, but: `more`, topped up to the limit asked for with older files; `fail`, refused.
    await app.run(`(() => {
      const c = __pill.the(), read = c.read.bind(c);
      window.__list = "";
      window.__limits = [];
      c.read = async (name, args) => {
        if (name !== "deliverables.list" || args?.thread || args?.node) return read(name, args);
        window.__limits.push(args.limit);
        if (window.__list === "fail") throw new Error("refused");
        const res = await read(name, args);
        if (window.__list !== "more") return res;
        const like = res.deliverables[0];
        const rest = Array.from({ length: args.limit - res.deliverables.length }, (_, i) => ({ ...like, id: "del_older" + i, name: "older-" + i + ".txt", media_type: "text/plain", updated_at: like.updated_at - 60_000 * (i + 1) }));
        return { ...res, deliverables: [...res.deliverables, ...rest], count: args.limit, more: true };
      };
      return true;
    })()`);
    const names = `[...document.querySelectorAll('.dlx .dlx-n')].map((n) => n.textContent)`;
    const notes = `[...document.querySelectorAll('.dlx .dlx-note')].map((n) => n.textContent.trim())`;
    const open = async (count) => {
      await app.run(`__pill.go({ project: null, screen: { kind: "deliverables" } })`);
      await app.until(`${names}.length === ${count}`, 25_000);
    };
    const away = async () => {
      await app.run(`__pill.go({ project: null, screen: { kind: "new" } })`);
      await app.until(`!document.querySelector('.dlx') && !!document.querySelector('.th.fresh')`, 10_000);
    };
    const search = (q) => app.run(`(() => { const i = document.querySelector('.dlx .dlx-q input') ?? document.querySelector('.dlx input'); i.focus(); i.value = ${J(q)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    const choose = (kind) => app.run(`([...document.querySelectorAll('.dlx .dlx-k > button')].find((b) => b.textContent.trim() === ${J(kind)}).click(), true)`);

    await open(2);
    assert.deepEqual(await app.run(notes), [], "a whole list says nothing of itself");
    assert.equal(await app.run(`window.__limits.at(-1)`), 500, "the most the hub gives");
    assert.equal(await app.run(`!!document.querySelector('.dlx .dlx-more')`), false, "no Load more it could not answer");

    await search("PLAN");
    await app.until(`JSON.stringify(${names}) === ${J(J(["launch-plan.md"]))}`, 5_000);
    await search("nothing like it");
    await app.until(`document.querySelector('.dlx .nil')?.textContent === 'No match'`, 5_000);
    await search("");
    await app.until(`${names}.length === 2`, 5_000);

    await choose("Data");
    await app.until(`JSON.stringify(${names}) === ${J(J(["Q4 budget.xlsx"]))}`, 5_000);
    await choose("Documents");
    await app.until(`JSON.stringify(${names}) === ${J(J(["launch-plan.md"]))}`, 5_000);
    await choose("All");
    await app.until(`${names}.length === 2`, 5_000);

    for (const [name, id] of [["launch-plan.md", text.deliverable], ["Q4 budget.xlsx", sheet.deliverable]]) {
      await app.run(`([...document.querySelectorAll('.dlx .dlx-r')].find((r) => r.querySelector('.dlx-n').textContent === ${J(name)}).click(), true)`);
      await app.until(`location.hash.includes(${J(id)})`, 10_000);
      await open(2);
    }

    await away();
    await app.run(`(window.__list = "more", true)`);
    await open(500);
    assert.deepEqual(await app.run(notes), ["Showing the newest 500"]);
    if (SHOTS) await app.shot(join(SHOTS, "list-newest-500.png"));
    await search("launch");
    await app.until(`${names}.length === 1`, 5_000);
    assert.deepEqual(await app.run(notes), ["From the newest 500"]);
    await search("nothing like it");
    await app.until(`document.querySelector('.dlx .nil')?.textContent === 'No match in the newest 500'`, 5_000);
    assert.deepEqual(await app.run(notes), [], "said once");
    if (SHOTS) await app.shot(join(SHOTS, "list-no-match.png"));
    await search("");

    // The next look at it fails (30 s apart): the list stays, and says it is not refreshed, until one lands.
    await app.run(`(window.__list = "fail", true)`);
    await app.until(`${notes}.includes("Couldn't refresh this list")`, 45_000);
    assert.equal(await app.run(`${names}.length`), 500, "what was read stays");
    if (SHOTS) await app.shot(join(SHOTS, "list-not-refreshed.png"));
    assert.equal(await app.run(`document.querySelector('.dlx .dlx-note').getAttribute('role')`), "status", "said aloud");
    await app.run(`(window.__list = "", true)`);
    await app.until(`${names}.length === 2 && ${notes}.length === 0`, 45_000);
  } finally {
    await app.close();
  }
});
