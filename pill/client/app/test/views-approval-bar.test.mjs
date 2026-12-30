// What a View asks its owner to approve (`ApprovalBar`), on the real app and a real hub. The owner's words for the one
// before it: "Make it more user friendly to know whats being approved. Plus less messy and take up less space". So: one
// slim bar however many wait, the View under it never moved by reading what is asked, every action said in plain words
// with where it runs, and an Approve only for who may give it. Live alone (CHROME and a built pill-hub).

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { openApp } from "./browser.mjs";
import { HUB, cmd, rows } from "./deliverables-seed.mjs";
import { APPROVAL_VIEWS, seedApprovals, viewHtml } from "./views-seed.mjs";

const J = JSON.stringify;
const live = !!process.env.CHROME && existsSync(HUB);
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false, mobile: false, tall: 44 },
  { name: "tablet", width: 834, height: 1194, touch: true, mobile: false, tall: 56 },
  { name: "phone", width: 390, height: 844, touch: true, mobile: true, tall: 56 },
];

const BAR = `(() => {
  const bar = document.querySelector(".vw-approve");
  if (!bar) return null;
  const box = (e) => e.getBoundingClientRect();
  const seen = [...bar.querySelectorAll(".vw-approve-t > b, .vw-approve-t > span > span")].filter((e) => box(e).width > 0);
  const button = bar.querySelector("button");
  return {
    words: seen.map((e) => e.textContent.trim()),
    cut: seen.filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => e.textContent.trim()),
    lines: new Set(seen.map((e) => Math.round(box(e).bottom))).size,
    h: Math.round(box(bar.firstElementChild).height),
    button: { says: button.textContent.trim(), h: Math.round(box(button).height), clear: Math.max(...seen.map((e) => box(e).right)) <= box(button).left },
    canvas: Math.round(box(document.querySelector(".vw-canvas")).top),
    over: document.documentElement.scrollWidth - innerWidth,
  };
})()`;
const SHEET = `(() => {
  const s = document.querySelector(".vw-approval");
  if (!s) return null;
  const facts = (e) => Object.fromEntries([...e.querySelectorAll(".u-facts > div")].map((d) => [d.querySelector("dt").textContent.trim(), d.querySelector("dd").textContent.trim()]));
  const body = s.querySelector(".u-sheet-b");
  return {
    title: s.querySelector("h2").textContent.trim(),
    asks: [...s.querySelectorAll(".vw-set")].map((e) => ({ name: e.querySelector("h3")?.textContent.trim() ?? null, facts: facts(e), approve: [...e.querySelectorAll("button")].map((b) => b.textContent.trim()), says: e.querySelector(".vw-ask-s")?.textContent.trim() ?? null })),
    clear: Math.round(s.getBoundingClientRect().bottom - [...s.querySelectorAll(".vw-set")].at(-1).getBoundingClientRect().bottom),
    foot: [...s.querySelectorAll(".u-sheet-f button")].map((b) => b.textContent.trim()),
    small: [...s.querySelectorAll("button")].map((b) => Math.round(b.getBoundingClientRect().height)),
    over: body.scrollWidth - body.clientWidth,
    under: body.scrollHeight - body.clientHeight,
  };
})()`;

/** Presses Refresh: whether what needs approval is open by the time the press is over. */
const REFRESH = `(async () => {
  document.querySelector('.vw-screen [aria-label="Refresh"]').click();
  for (let i = 0; i < 50; i++) await null;
  return !!document.querySelector(".vw-approval .u-facts");
})()`;

test("what a View asks to approve", { skip: !live && "needs CHROME and target/release/pill-hub", timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  t.after(() => app.close());
  const project = rows(app.hub, "project").find((p) => p.name === "Cobalt")?.id;
  const seeded = seedApprovals(app.hub, project);
  assert.deepEqual(seeded.said, []);
  const press = (sel, name) => app.run(`(() => { const b = [...document.querySelectorAll(${J(`${sel} button`)})].find((x) => x.textContent.trim() === ${J(name)}); b?.focus(); b?.click(); return !!b; })()`);
  const stand = async (d) => {
    await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 0, mobile: d.mobile });
    await app.send("Emulation.setTouchEmulationEnabled", d.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    await app.run("(window.__left = true)");
    await app.send("Page.reload", {});
    await app.until("!window.__left && typeof __pill !== 'undefined' && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp === true", 30_000);
  };
  const view = async (slug) => {
    await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
    await app.run(`(__pill.go({ project: ${J(project)}, screen: { kind: "view", slug: ${J(slug)} } }), true)`);
    await app.until(`!!document.querySelector(".vw-stage[data-state=ready] .vw-canvas > iframe") && !!document.querySelector(".vw-approve")`, 20_000);
    return app.run(BAR);
  };
  const review = async (name) => {
    assert.ok(await press(".vw-approve", name), `the bar's ${name}`);
    await app.until(`!!document.querySelector(".vw-approval .u-facts") && document.querySelector(".vw-approval").getAnimations().length === 0`, 10_000);
    return app.run(SHEET);
  };
  const close = async () => {
    await app.run(`(document.querySelector(".vw-approval .u-sheet-x").click(), true)`);
    await app.until(`!document.querySelector(".vw-approval .u-facts")`, 5_000);
  };

  for (const d of DEVICES)
    await t.test(d.name, async () => {
      await stand(d);
      const narrow = d.name !== "desktop";
      const slim = (m) => {
        const said = J(m);
        assert.ok(m.h <= d.tall, `one slim bar: ${said}`);
        assert.equal(m.lines, narrow ? 2 : 1, said);
        assert.deepEqual(m.cut, [], `whole words: ${said}`);
        assert.ok(m.button.clear && m.button.h >= (d.touch ? 44 : 32), said);
        assert.ok(m.over <= 0, said);
      };

      const one = await view("signups");
      slim(one);
      assert.deepEqual(one.words, ["Sync signups", "Needs approval", "Studio server", ...(narrow ? [] : ["Every hour"])]);
      const alone = await review("Review");
      assert.equal(alone.title, "Sync signups");
      assert.deepEqual(alone.asks, [{ name: null, facts: { Updates: "Signups by channel", "Runs on": "Studio server · Shell script", Schedule: "Every hour", Secrets: "analytics · Hub" }, approve: [], says: null }]);
      assert.deepEqual(alone.foot, ["Approve"]);
      await close();

      const two = await view("growth");
      slim(two);
      assert.equal(two.h, one.h, "as tall for two as for one");
      assert.deepEqual(two.words, ["2 actions need approval", narrow ? "Refresh growth metrics +1 more" : "Refresh growth metrics, Publish weekly summary"]);
      const both = await review("Review");
      assert.deepEqual(both.asks.map((a) => [a.name, a.facts["Runs on"], a.facts.Schedule, a.facts.Reason ?? null, a.approve]), [
        ["Refresh growth metrics", "Studio server · Shell script", "Every day", "Changed since approved", ["Approve"]],
        ["Publish weekly summary", "Cloud sandbox · Shell script", "Only when asked", null, ["Approve"]],
      ]);
      assert.deepEqual(both.foot, ["Approve all"]);
      assert.ok(both.over <= 0 && both.under <= 0, `both fit unscrolled: ${J(both)}`);
      if (d.touch) assert.ok(both.small.every((h) => h >= 44), J(both.small));
      assert.equal((await app.run(BAR)).canvas, two.canvas, "the View under it did not move");
      await close();

      // Another member's machine: the same facts, who approves, and no Approve anywhere.
      const theirs = await view("field-visits");
      slim(theirs);
      assert.equal(theirs.words[1], "Owner approves");
      const read = await review("Details");
      assert.deepEqual(Object.entries(read.asks[0].facts)[0], ["Approver", "Field laptop's owner"], "read first");
      assert.ok(read.clear >= 16, `its last fact stands off the sheet's edge: ${read.clear}`);
      assert.deepEqual([read.asks[0].approve, read.foot], [[], []]);
      await close();
    });

  // Two that are the reader's, over more that wait for somebody else than the sheet shows at once.
  // Each has a script of its own, as a yes is to a script on a machine; `twins` share one, so a yes to either is to both.
  const long = (words, twins) => {
    const node = (name) => rows(app.hub, "node").find((n) => n.name === name && !n.revoked).id;
    const action = (name, target_node) => ({ name, interpreter: "sh", script: `echo ${twins ? "" : `${name} `}${words}\n`, target_node });
    const actions = [...["import-orders", "import-refunds"].map((n) => action(n, node("Studio server"))), ...Array.from({ length: 10 }, (_, i) => action(`sync-visits-${i + 1}`, node("Field laptop")))];
    cmd(app.hub, "workspace.set_asks_first", { asks_first: "commands" });
    cmd(app.hub, "sidebar_page.upsert", { project, slug: "imports", title: "Imports", icon: "activity", html: viewHtml("Imports", [["Orders", "1,284"]]), actions });
    cmd(app.hub, "workspace.set_asks_first", { asks_first: "nothing" });
  };
  /** The middle of `sel`, once nothing (a toast) is over it. */
  const middle = (sel) =>
    app.until(`(() => { const e = document.querySelector(${J(sel)}); const r = e.getBoundingClientRect(); const at = { x: r.left + r.width / 2, y: r.top + r.height / 2 }; return e.contains(document.elementFromPoint(at.x, at.y)) && at; })()`, 15_000);
  // Real input, as the app tells a key from a press by the events themselves.
  const by = {
    key: async (sel) => {
      await app.run(`(document.querySelector(${J(sel)}).focus({ preventScroll: true }), true)`);
      const key = { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 };
      await app.send("Input.dispatchKeyEvent", { type: "keyDown", ...key, text: "\r" });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...key });
    },
    mouse: async (sel) => {
      const at = await middle(sel);
      for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at, button: type === "mouseMoved" ? "none" : "left", clickCount: type === "mouseMoved" ? 0 : 1 });
    },
    touch: async (sel) => {
      const at = await middle(sel);
      await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [at] });
      await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    },
  };
  /** Where the focus is, whether it can be seen, and how far down the sheet is scrolled. */
  const SEEN = `(() => {
    const body = document.querySelector(".vw-approval .u-sheet-b");
    const [e, b] = [document.activeElement, body.getBoundingClientRect()];
    const r = e.getBoundingClientRect();
    return { on: e.dataset.action ?? null, seen: r.top >= b.top - 1 && r.bottom <= b.bottom + 1, top: Math.round(body.scrollTop) };
  })()`;
  /** Presses `sel` in the open sheet, then at once sends the other kind of event and runs `also`, as the hub is still to answer. */
  const pressBy = async (how, sel, also = "") => {
    const after = how === "key" ? `new PointerEvent("pointerdown", { bubbles: true, pointerType: "mouse" })` : `new KeyboardEvent("keydown", { key: "Shift", bubbles: true })`;
    await app.run(`(window.addEventListener("click", () => document.querySelector(".vw-approval h2").dispatchEvent(${after}), { once: true }), true)`);
    if (also) await app.run(`(window.addEventListener("click", () => { ${also} }, { once: true }), true)`);
    await by[how](sel);
  };
  /** Where the focus is left once `n` say Approved. */
  const settled = async (n) => {
    await app.until(`document.querySelectorAll(".vw-approval .vw-ask-s").length === ${n}`, 10_000);
    await app.until(`document.activeElement?.matches(".vw-approval [data-action]") === true`, 3_000);
    // Two frames on, so nothing scrolled after it is missed.
    await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
    return app.run(SEEN);
  };
  const approveBy = async (how, sel, n, also) => {
    await pressBy(how, sel, also);
    return settled(n);
  };
  /** Import refunds approved from somewhere else, the focus here on nothing but the sheet's own box, as a press on its blank space leaves it. */
  const elsewhere = async () => {
    await app.run(`(document.querySelector(".vw-approval").focus({ preventScroll: true }), true)`);
    const v = rows(app.hub, "sidebar_page").find((x) => x.project === project && x.slug === "imports");
    const a = v.actions.find((x) => x.name === "import-refunds");
    cmd(app.hub, "sidebar_page.action_approve", { page: v.id, action: a.name, expected_closure_sha256: a.closure_sha256, expected_schedule_ms: a.schedule_ms ?? null });
  };
  /** Makes Studio server another member's in the record alone, so the page still offers Approve and the hub refuses it. Returns how to undo it. */
  const refusing = () => {
    const studio = rows(app.hub, "node").find((n) => n.name === "Studio server" && !n.revoked);
    const pairedBy = (member) => {
      const db = new DatabaseSync(join(app.hub, "record.db"));
      try {
        db.exec("PRAGMA busy_timeout = 10000");
        assert.equal(Number(db.prepare("UPDATE r_node SET body = json_set(body, '$.paired_by', ?) WHERE id = ?").run(member, studio.id).changes), 1);
      } finally {
        db.close();
      }
    };
    pairedBy("mem_01JD0000000000000000000009");
    return () => pairedBy(studio.paired_by);
  };

  for (const d of DEVICES)
    await t.test(`${d.name}: the focus is on what was pressed, scrolled to for a key alone, and on nothing refused or closed since`, async () => {
      await stand(d);
      const finger = d.touch ? "touch" : "mouse";
      const [FOOT, SECOND] = [".vw-approval .u-sheet-f .u-btn", '[aria-label="Approve Import refunds"]'];
      const open = async (how, words, twins = false) => {
        long(`${d.name} ${words}`, twins);
        await view("imports");
        await opened(how);
      };
      const opened = async (how) => {
        await app.until(`document.querySelector(".vw-approve b")?.textContent === "12 actions need approval"`, 10_000);
        await by[how](".vw-approve .u-btn");
        await app.until(`!!document.querySelector(".vw-approval .u-facts") && document.querySelector(".vw-approval").getAnimations().length === 0`, 10_000);
        assert.deepEqual((await app.run(SHEET)).foot, ["Approve 2"]);
      };
      const toEnd = async () => {
        const end = await app.run(`(() => { const b = document.querySelector(".vw-approval .u-sheet-b"); b.scrollTop = b.scrollHeight; const last = [...b.querySelectorAll("[data-action]")][1].getBoundingClientRect(); return { top: Math.round(b.scrollTop), away: last.bottom < b.getBoundingClientRect().top }; })()`);
        assert.ok(end.away, `both of the reader's are scrolled away: ${J(end)}`);
        return end.top;
      };
      const mine = ["import-orders", "import-refunds"];

      // Opened by a press, then worked by a key: the key that approves is what counts.
      await open(finger, "one");
      await toEnd();
      const keyed = await approveBy("key", FOOT, 2);
      assert.ok(mine.includes(keyed.on) && keyed.seen, `the focus can be seen: ${J(keyed)}`);
      assert.deepEqual((await app.run(SHEET)).foot, ["Done"]);
      await close();

      // Opened by a key, then pressed.
      await open("key", "two");
      const end = await toEnd();
      const pressed = await approveBy(finger, FOOT, 2);
      assert.ok(mine.includes(pressed.on), J(pressed));
      assert.deepEqual([pressed.seen, pressed.top], [false, end], "the sheet stays where it was scrolled");
      await close();

      // Its own Approve, by a key: its name is on the button's line, in sight already.
      await open("key", "three");
      const toSecond = () => app.run(`(() => { const b = document.querySelector(${J(SECOND)}); b.scrollIntoView({ block: "start" }); return Math.round(b.closest(".u-sheet-b").scrollTop); })()`);
      const was = await toSecond();
      assert.ok(was > 0, "scrolled a little");
      assert.deepEqual(await approveBy("key", SECOND, 1), { on: "import-refunds", seen: true, top: was }, "nothing moves");
      await close();

      // The same where that yes is to the one above too, scrolled away: the focus is on the one pressed.
      await open("key", "four", true);
      const there = await toSecond();
      assert.deepEqual(await approveBy("key", SECOND, 2), { on: "import-refunds", seen: true, top: there }, "the one pressed, not the first");
      await close();

      // So for a press, whose focus scrolls nothing: here the reader has scrolled on before the hub answers.
      await open(finger, "five", true);
      await toSecond();
      const on = await approveBy(finger, SECOND, 2, `const b = document.querySelector(".vw-approval .u-sheet-b"); b.scrollTop = b.scrollHeight;`);
      assert.deepEqual(on, { on: "import-refunds", seen: false, top: await toEnd() }, "the one pressed, and the sheet stays where it was scrolled");
      await close();

      // Refused to a key, then approved from somewhere else: that press has no say in it any more.
      await open("key", "six", true);
      await toSecond();
      const restore = refusing();
      try {
        await pressBy("key", SECOND);
        await app.until(`!document.querySelector(".vw-approval [aria-busy]")`, 10_000);
      } finally {
        restore();
      }
      assert.equal(await app.run(`document.querySelectorAll(".vw-approval .vw-ask-s").length`), 0, "refused");
      const far = await toEnd();
      await elsewhere();
      assert.deepEqual(await settled(2), { on: "import-orders", seen: false, top: far }, "the first of the two, and nothing scrolls");
      await close();

      // Approved by a key, the sheet closed before the hub answers. Published anew, then approved from somewhere else.
      await open("key", "seven");
      await toSecond();
      await pressBy("key", SECOND, `document.querySelector(".vw-approval .u-sheet-x").click();`);
      await app.until(`!document.querySelector(".vw-approval .u-facts") && document.querySelector(".vw-approve b")?.textContent === "11 actions need approval"`, 10_000);
      // Without leaving the View, whose bar would then be a new one.
      long(`${d.name} eight`, true);
      await opened("key");
      const last = await toEnd();
      await elsewhere();
      assert.deepEqual(await settled(2), { on: "import-orders", seen: false, top: last }, "the first of the two, and nothing scrolls");
      await close();
    });

  await t.test("Refresh pressed on what is not approved opens what it needs", async () => {
    await view("growth");
    assert.equal(await app.run(`document.querySelector(".vw-approve").dataset.asked ?? null`), null, "nothing was tried yet");
    // Under the press itself: no answer of the hub's is read before a microtask, so none of its runs has ended yet.
    assert.equal(await app.run(REFRESH), true, "open before anything has run");
    assert.equal((await app.run(SHEET)).asks[0].name, "Refresh growth metrics");
    assert.equal(await app.run(`document.querySelector(".vw-approve").dataset.asked ?? null`), "", "the bar says it was tried");
    await close();
  });

  // The owner's choice: "Open on Refresh only when I can approve". Another member's machine, and one that was removed.
  await t.test("Refresh pressed by who cannot approve opens nothing: the bar names it, and Details is there", async () => {
    const stays = async (says) => {
      await view("field-visits");
      assert.equal(await app.run(REFRESH), false, "nothing opens under the press");
      await app.until(`document.querySelector(".vw-approve").dataset.asked === "" && !!document.querySelector('.vw-screen [aria-label="Refresh"]:not([disabled])')`, 20_000);
      assert.equal(await app.run(`!!document.querySelector(".vw-approval .u-facts")`), false, "nor once the hub refused it");
      assert.deepEqual((await app.run(BAR)).words.slice(0, 2), ["Sync visits", says]);
      const read = await review("Details");
      assert.deepEqual([read.asks[0].approve, read.foot], [[], []]);
      await close();
    };
    await stays("Owner approves");
    const laptop = rows(app.hub, "node").find((n) => n.name === "Field laptop").id;
    cmd(app.hub, "node.revoke", { node: laptop });
    await app.until(`[...document.querySelectorAll(".vw-approve-t > span > span")].some((e) => e.textContent.trim() === "Machine removed")`, 10_000);
    await stays("Machine removed");
  });

  const approved = (page) => rows(app.hub, "sidebar_page").find((v) => v.id === page).approved?.length ?? 0;
  await t.test("a script published under the open sheet is not approved by a press meant for the one before it", async () => {
    await view("signups");
    const before = await review("Review");
    const version = `__pill.the().row("sidebar_page", ${J(seeded.page.one)}).version`;
    const was = await app.run(version);
    seeded.again();
    await app.until(`${version} > ${was}`, 10_000);
    assert.deepEqual((await app.run(SHEET)).asks, before.asks, "its facts read the same");
    // The focus leaves Approve for its facts, so a key still held presses nothing; and a second tap, meant for the one
    // before it, comes too soon to be a yes to what nobody has read. In one go, as the wait for either is short.
    const left = await app.run(`(async () => {
      const button = () => [...document.querySelectorAll(".vw-approval .u-sheet-f button")].find((b) => b.textContent.trim() === "Approve");
      const on = () => document.activeElement?.matches(".vw-approval [data-action]") === true;
      button().focus();
      button().click();
      for (let i = 0; i < 30 && !on(); i++) await new Promise(requestAnimationFrame);
      const left = on();
      button().click();
      return left;
    })()`);
    assert.equal(left, true, "the focus left Approve");
    await app.until(`document.body.innerText.includes("Sync signups was just published. Review it again.")`, 5_000);
    await app.until(`!document.querySelector(".vw-approval .u-sheet-f [aria-disabled]")`, 5_000);
    assert.equal(approved(seeded.page.one), 0, "nothing was approved");
    assert.ok(await press(".vw-approval .u-sheet-f", "Approve"));
    await app.until(`!document.querySelector(".vw-approval .u-facts") && !document.querySelector(".vw-approve")`, 10_000);
    assert.equal(approved(seeded.page.one), 1);
  });

  await t.test("approved one by one: nothing moves, the focus stays on what was approved, and goes to the View's menu at the end", async () => {
    const at = `(() => { const e = document.activeElement; return e.getAttribute("aria-label") ?? e.textContent.trim(); })()`;
    const next = `(({ x, y, width, height }) => [x, y, width, height].map(Math.round))(document.querySelector('[aria-label="Approve Publish weekly summary"]').getBoundingClientRect())`;
    await view("growth");
    await review("Review");
    const before = approved(seeded.page.two);
    const was = await app.run(next);
    assert.ok(await press(".vw-approval .vw-asks > li", "Approve"));
    await app.until(`document.querySelectorAll(".vw-approval .vw-ask-s").length === 1`, 10_000);
    await app.until(`${at} === "Refresh growth metrics"`, 3_000);
    const half = await app.run(SHEET);
    assert.deepEqual([half.title, half.asks.map((a) => [a.name, a.approve, a.says]), half.foot], [
      "1 action needs approval",
      [["Refresh growth metrics", [], "Approved"], ["Publish weekly summary", ["Approve"], null]],
      ["Approve all"],
    ]);
    assert.deepEqual(await app.run(next), was, "the next Approve is where it was");
    assert.ok(await press(".vw-approval .vw-asks > li", "Approve"));
    await app.until(`!document.querySelector(".vw-approval .u-facts") && !document.querySelector(".vw-approve")`, 10_000);
    await app.until(`${at} === "View actions"`, 3_000);
    assert.equal(approved(seeded.page.two), before + 2);
  });

  await t.test("an approval of another leaves what was tried named, and one taken out of the View says so in its place", async () => {
    const tried = `document.querySelector(".vw-approve")?.dataset.asked ?? null`;
    const studio = rows(app.hub, "sidebar_page").find((v) => v.id === seeded.page.two).actions[0].target_node;
    const action = (name, more) => ({ name, interpreter: "sh", script: `echo ${name} anew\n`, target_node: studio, ...more });
    const all = [action("refresh-growth-metrics", { dataset: "growth-metrics" }), action("publish-weekly-summary"), action("sync-prs")];
    const publish = (actions) => {
      const { slug, title, icon } = APPROVAL_VIEWS.two;
      cmd(app.hub, "workspace.set_asks_first", { asks_first: "commands" });
      cmd(app.hub, "sidebar_page.upsert", { project, slug, title, icon, html: viewHtml(title, [["Signups", "1,284"]]), actions });
      cmd(app.hub, "workspace.set_asks_first", { asks_first: "nothing" });
    };
    publish(all);
    assert.equal((await view("growth")).words[0], "3 actions need approval");
    assert.equal(await app.run(REFRESH), true);
    await app.until(`document.querySelector(".vw-approval").getAnimations().length === 0`, 10_000);
    // The sheet takes the focus on its own box in a timer once the button that held it goes, before or after the next
    // frame. Here always before: no frame's work runs while nothing has the focus.
    const kept = await app.run(`(async () => {
      const box = document.querySelector(".vw-approval");
      const frame = window.requestAnimationFrame;
      let boxed = false;
      const onBox = (e) => e.target === box && (boxed = true);
      box.addEventListener("focusin", onBox);
      window.requestAnimationFrame = (then) => frame(function wait(at) {
        const gone = !document.activeElement || document.activeElement === document.body;
        gone ? setTimeout(() => frame(wait)) : then(at);
      });
      try {
        const button = document.querySelector('[aria-label="Approve Publish weekly summary"]');
        button.focus();
        button.click();
        const on = () => document.activeElement?.dataset?.action ?? null;
        const until = async (is, ms) => {
          for (const end = performance.now() + ms; !is() && performance.now() < end; ) await new Promise((r) => setTimeout(r, 20));
        };
        await until(() => box.querySelector(".vw-ask-s"), 10_000);
        await until(() => on() !== null, 3_000);
        return { boxed, on: on(), box: document.activeElement === box };
      } finally {
        window.requestAnimationFrame = frame;
        box.removeEventListener("focusin", onBox);
      }
    })()`);
    assert.deepEqual(kept, { boxed: true, on: "publish-weekly-summary", box: false }, "the focus is on what was approved, not left on the sheet's box");
    await app.until(`document.querySelectorAll(".vw-approval .vw-ask-s").length === 1`, 10_000);
    assert.equal(await app.run(tried), "", "Refresh is still what was tried");
    publish(all.slice(0, 2));
    await app.until(`document.querySelectorAll(".vw-approval .vw-ask-s").length === 2`, 10_000);
    const now = await app.run(SHEET);
    assert.deepEqual([now.asks.map((a) => [a.name, a.approve, a.says]), now.foot], [
      [["Refresh growth metrics", ["Approve"], null], ["Publish weekly summary", [], "Approved"], ["Sync PRs", [], "Removed"]],
      ["Approve all"],
    ]);
    assert.ok(await press(".vw-approval .vw-asks > li", "Approve"));
    await app.until(`!document.querySelector(".vw-approval .u-facts") && !document.querySelector(".vw-approve")`, 10_000);
  });
});
