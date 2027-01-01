// Settings → Integrations on a real hub: Create routine beside a trigger makes a routine the hub keeps as one its trigger
// sets off, watching the profile chosen, among those the place it runs in is given. A hub that does not say
// `integration_trigger_routines` shows the triggers with no button, and nothing in its place. A check is offered, and the
// hub keeps it, on a trigger whose manifest does not say whether it takes one (Linear's).
//
//   CHROME=… node --test test/integrations-trigger-routine-e2e.test.mjs    (needs pill/target/release/pill-hub and the stand-ins)

import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";
import { HUB, cmd, offerQuickBooks, rows, seedLinear, seedUnlisted } from "./integrations-unlisted-seed.mjs";

const STAND_IN = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/examples/stand_in_node");
const J = JSON.stringify;
const why = !process.env.CHROME ? "CHROME is not set" : !existsSync(HUB) || !existsSync(STAND_IN) ? "no release pill-hub and stand-in node (npm -C ../sync run stand-in)" : "";

const SHEET = `document.querySelector('.um-int-sheet')`;
/** A section of the page, by its heading's id. */
const section = (id) => `document.querySelector('section[aria-labelledby="${id}"]')`;
const CREATE = `${section("int-triggers")}?.querySelector('button[aria-label="Create routine: Pull request opened"]')`;
const goTo = `(__pill.go({ project: null, screen: { kind: "settings-page", area: "integrations", path: ["github"] } }), true)`;
const inSheet = (word) => `[...${SHEET}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${J(word)})`;

for (const [view, width, height] of [["desktop", 1440, 900], ["phone", 390, 844]])
  test(`Create routine beside a trigger makes one that trigger sets off (${view})`, { skip: why || false }, async (t) => {
    offerQuickBooks({ PILL_HUB_FEATURES: "integration_trigger_routines" });
    const app = await openApp({ width, height, plugins: true, signal: t.signal });
    try {
      const { project } = seedUnlisted(app.hub);
      // A second profile, which the project is not given: a routine there may watch Work alone.
      cmd(app.hub, "integration.profile_add", { integration_id: "github", name: "Personal", slug: "personal", capability_tier: "read_only" });
      signInSeeded(HUB, app.hub);
      const work = rows(app.hub, "integration_profile").find((p) => p.integration_id === "github" && p.slug === "work");
      cmd(app.hub, "integration.set_access", { place: { kind: "project", project: project.id }, integration_id: "github", all_profiles: false, max_capability_tier: "read_only", profiles: [{ profile: work.id, max_capability_tier: "read_only" }] });

      await app.run(goTo);
      await app.until(`!!${CREATE}`, 15_000);
      await app.run(`(${CREATE}.click(), true)`);
      await app.until(`!!${SHEET}?.querySelector('.um-int-says textarea')`, 10_000);
      const says = await app.run(`${SHEET}.innerText`);
      for (const w of [/Pull request opened on GitHub/, /Checked every 60 seconds/, /Profile\s+Work/]) assert.match(says, w);
      assert.doesNotMatch(says, /Personal\b(?! & Home)|cannot start/, "never a profile its place is not given");

      // One form: the trigger's mark, the fields' names and the choices' names start on one edge, in one weight, and the
      // choices end where the fields do.
      const edges = await app.run(`(() => {
        const sheet = ${SHEET}, box = (q) => sheet.querySelector(q).getBoundingClientRect(), rows = [...sheet.querySelectorAll('.us-row')];
        const names = [...sheet.querySelectorAll('.u-field > label, .us-row-n')].map((e) => getComputedStyle(e).fontWeight);
        return { starts: [box('.um-int-ic').left, box('.u-field > label').left, rows.at(-1).querySelector('.us-row-n').getBoundingClientRect().left].map(Math.round), ends: [box('textarea').right, rows.at(-1).querySelector('.us-row-e').getBoundingClientRect().right].map(Math.round), weights: [...new Set(names)] };
      })()`);
      assert.deepEqual([new Set(edges.starts).size, new Set(edges.ends).size, edges.weights.length], [1, 1, 1], J(edges));
      const type = (sel, v) => `(() => { const e = ${SHEET}.querySelector(${J(sel)}); e.focus(); e.value = ${J(v)}; e.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
      assert.equal(await app.run(`${SHEET}.querySelector('input').value`), "Pull request opened", "named after its trigger, to start");
      await app.run(type("input", "Read new ones"));
      await app.run(type(".um-int-says textarea", "Review it and tell me what needs me."));
      await app.run(`(${inSheet("Create routine")}.click(), true)`);
      await app.until(`!${SHEET}?.checkVisibility() && document.body.innerText.includes('Routine created')`, 15_000);
      const made = rows(app.hub, "routine").find((r) => r.name === "Read new ones");
      const { kind, integration_id, profile_id, trigger_id } = made.when;
      assert.deepEqual({ kind, integration_id, profile_id, trigger_id }, { kind: "integration_trigger", integration_id: "github", profile_id: work.id, trigger_id: "prs.opened" });
      assert.deepEqual([made.state, made.scope, made.does.text], ["on", { kind: "project", project: project.id }, "Review it and tell me what needs me."]);
      // The page finds it as one its trigger wakes.
      await app.until(`${section("int-wakes")}?.innerText.includes('Read new ones')`, 10_000);
    } finally {
      await app.close();
    }
  });

test("a trigger whose manifest does not say whether it takes a check is offered one, and the hub keeps it", { skip: why || false }, async (t) => {
  offerQuickBooks({ PILL_HUB_FEATURES: "integration_trigger_routines" });
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  try {
    const { project } = seedUnlisted(app.hub);
    seedLinear(app.hub, project);
    const create = `${section("int-triggers")}?.querySelector('button[aria-label="Create routine: New issue"]')`;
    await app.run(goTo.replace('"github"', '"linear"'));
    await app.until(`!!${create}`, 15_000);
    await app.run(`(${create}.click(), true)`);
    await app.until(`!!${SHEET}?.querySelector('[role="switch"]')`, 10_000);
    assert.match(await app.run(`${SHEET}.innerText`), /New issue on Linear[\s\S]*Check before each run/);
    await app.run(`(${SHEET}.querySelector('[role="switch"]').click(), true)`);
    await app.until(`${SHEET}.innerText.includes("Goes ahead when")`, 5_000);
    const type = (el, v) => `(() => { const e = ${el}; e.focus(); e.value = ${J(v)}; e.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
    await app.run(type(`${SHEET}.querySelector('input')`, "Sort what comes in"));
    await app.run(type(`${SHEET}.querySelector('.um-int-says textarea')`, "Sort it and tell me what needs me."));
    await app.run(type(`[...${SHEET}.querySelectorAll('textarea')].at(-1)`, "#!/usr/bin/env bash\ncat"));
    await app.run(`(${inSheet("Create routine")}.click(), true)`);
    await app.until(`!${SHEET}?.checkVisibility() && document.body.innerText.includes('Its check waits for your approval')`, 15_000);
    const made = rows(app.hub, "routine").find((r) => r.name === "Sort what comes in");
    assert.deepEqual([made.when.integration_id, made.when.trigger_id, made.gate.script.content], ["linear", "issues.created", "#!/usr/bin/env bash\ncat"]);
  } finally {
    await app.close();
  }
});

for (const [view, width, height, finger] of [["desktop", 1440, 900, false], ["tablet", 834, 1194, true], ["phone", 390, 844, true]])
  test(`a check turned on brings what it asks into sight (${view})`, { skip: why || false }, async (t) => {
    offerQuickBooks({ PILL_HUB_FEATURES: "integration_trigger_routines" });
    const app = await openApp({ width, height, plugins: true, hover: !finger, signal: t.signal });
    try {
      if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      seedUnlisted(app.hub);
      cmd(app.hub, "integration.profile_add", { integration_id: "github", name: "Personal", slug: "personal", capability_tier: "read_only" });
      signInSeeded(HUB, app.hub);
      await app.run(goTo);
      await app.until(`!!${CREATE}`, 15_000);
      await app.run(`(${CREATE}.click(), true)`);
      await app.until(`!!${SHEET}?.querySelector('[role="switch"]')`, 10_000);
      await app.run(`(${SHEET}.querySelector('[role="switch"]').click(), true)`);
      await app.until(`${SHEET}.innerText.includes("Goes ahead when")`, 5_000);
      const seen = `(() => {
        const body = ${SHEET}.querySelector('.u-sheet-b'), b = body.getBoundingClientRect();
        const parts = [[...body.querySelectorAll('textarea')].at(-1), [...body.querySelectorAll('.us-row')].at(-1)].map((e) => e.getBoundingClientRect());
        return { whole: parts.every((r) => r.top >= b.top && r.bottom <= b.bottom - 16), scrolls: body.scrollHeight > body.clientHeight };
      })()`;
      await app.until(`${seen}.whole`, 5_000);
      if (view !== "phone") assert.equal(await app.run(`${seen}.scrolls`), false, "read whole, nothing scrolled");
    } finally {
      await app.close();
    }
  });

test("a hub that does not offer it lists the triggers alone", { skip: why || false }, async (t) => {
  offerQuickBooks({ PILL_HUB_FEATURES: "-integration_trigger_routines" });
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  try {
    seedUnlisted(app.hub);
    await app.run(goTo);
    await app.until(`${section("int-triggers")}?.innerText.includes('Pull request opened')`, 15_000);
    assert.equal(await app.run(`${section("int-triggers")}.querySelectorAll('button').length`), 0);
    assert.doesNotMatch(await app.run(`document.querySelector('.us-col').innerText`), /cannot start/);
  } finally {
    await app.close();
  }
});
