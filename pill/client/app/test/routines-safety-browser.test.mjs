// What Routines promises about a live routine, in the app on a real hub: Test run is one run and the routine is put back
// as it was (on, or paused), a refused one too; it stays on test only when asked to, and says so until it is resumed. A
// form's changes are not lost: Cancel asks, a form left another way goes on where it was, never over a newer routine.
// A live routine a program sets off (a watcher, an integration's trigger) is never restarted for a test. Nothing is sent
// with no line, nor run for real when the routine is resumed or paused under the test, nor just before its next run.
// And a row's own menu: pause, resume, duplicate. On a hub that offers all of it (`feat:routines_ux_v2`); what one that
// does not has instead is routines-gate.test.mjs's.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { HUB, cmd, rows } from "./deliverables-seed.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";
import { triggerRoutine } from "./integrations-unlisted-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
/** A button, a menu's row or a choice that says `words` (or is named so), in sight. */
const find = (words, within = "body") => `[...document.querySelectorAll(${J(`${within} :is(button, [role=menuitem], [role=radio])`)})].find((b) => b.getClientRects().length && (b.textContent.trim() === ${J(words)} || b.getAttribute('aria-label') === ${J(words)}))`;
const HOME = { kind: "workspace" };
process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "routines_ux_v2" });

test("a routine is never left on test unasked, and a form's changes are never lost", { timeout: 900_000 }, async (t) => {
  const app = await openApp({ hover: true, quiet: true, plugins: true, signal: t.signal });
  t.after(() => app.close());
  const make = (name) => cmd(app.hub, "routine.create", { scope: HOME, name, when: { kind: "every", interval: 86_400_000 }, does: { kind: "turn", text: "Go.", to: { kind: "new_thread" } } }).result.output.row.id;
  const of = (id) => rows(app.hub, "routine").find((r) => r.id === id);
  const runs = (id) => rows(app.hub, "run").filter((r) => r.routine === id);
  const settled = async (what, ok, ms = 15_000) => {
    const till = Date.now() + ms;
    while (Date.now() < till) {
      if (ok()) return;
      await sleep(150);
    }
    assert.fail(`not in time: ${what}`);
  };
  const press = async (words, within) => {
    await app.until(`!!(${find(words, within)})`, 10_000).catch(() => assert.fail(`nothing to press: ${words}`));
    await app.run(`(${find(words, within)}).click()`);
    await sleep(250);
  };
  const page = async (id, project = null) => {
    await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "runs"${id ? `, id: ${J(id)}` : ""} } })`);
    await app.until(id ? `location.hash.endsWith(${J(`/runs/${id}`)}) && !!document.querySelector('.main .rt-pg .rt-acts')` : `!!document.querySelector('.main .rt-listpg .rt-row')`, 20_000);
    await sleep(250);
  };
  const testRun = async () => {
    await press("More", ".rt-pg");
    await press("Test run");
    await app.until(`!!document.querySelector('.rt-test .rt-test-go')`, 10_000);
  };
  const go = () => press("Test run", ".rt-test");
  const gone = () => app.until(`!document.querySelector('.rt-test .rt-test-go')`, 15_000);

  await t.test("on: one test run, then on again", async () => {
    const id = make("On one");
    await settled("on", () => of(id)?.state === "on" || (cmd(app.hub, "routine.turn_on", { routine: id }), false));
    await page(id);
    await testRun();
    assert.equal(of(id).state, "on", "asking changes nothing");
    await go();
    await gone();
    assert.deepEqual(runs(id).map((r) => r.result), ["test"]);
    assert.equal(of(id).state, "on");
    // Again within the minute: the hub refuses the run; it is said, and the routine is still on.
    await testRun();
    await go();
    await app.until(`/once a minute/.test(document.querySelector('.rt-test [role=alert]')?.textContent ?? '')`, 10_000);
    assert.equal(of(id).state, "on", "a refused test run leaves it on");
    await press("Cancel", ".rt-test");
  });

  await t.test("paused: tested, and still paused", async () => {
    const id = make("Paused one");
    cmd(app.hub, "routine.turn_on", { routine: id });
    cmd(app.hub, "routine.turn_off", { routine: id });
    await page(id);
    await testRun();
    await go();
    await gone();
    assert.deepEqual(runs(id).map((r) => r.result), ["test"]);
    assert.equal(of(id).state, "off");
  });

  await t.test("an answer lost on the way: put back all the same; what could not be put back is said", async () => {
    // The hub takes `name` and the page never hears so (`lost`), or it is never sent (`cut`); once.
    const once = (name, how) => app.run(`(() => { const p = __pill.the(); const o = p.send; p.send = function (n, a, x) { if (n !== ${J(name)}) return o.call(p, n, a, x); p.send = o; const s = ${how === "lost"} ? o.call(p, n, a, x) : { id: 'cut', answer: Promise.resolve() }; return { ...s, answer: Promise.resolve(s.answer).then(() => { throw new Error('the line dropped'); }) }; }; return true; })()`);
    const id = make("Line drops");
    cmd(app.hub, "routine.turn_on", { routine: id });
    await page(id);
    await testRun();
    await once("routine.test", "lost");
    await go();
    await app.until(`!!document.querySelector('.rt-test [role=alert]')`, 10_000);
    assert.equal(of(id).state, "on", "it had gone on test, and is put back");
    assert.deepEqual(runs(id), [], "and nothing ran");
    await once("routine.turn_on", "cut");
    await go();
    await app.until(`/Resume it/.test(document.querySelector('.rt-test [role=alert]')?.textContent ?? '')`, 10_000);
    assert.equal(of(id).state, "test");
    await press("Cancel", ".rt-test");
    await press("Resume", ".rt-trouble");
    await settled("resumed", () => of(id).state === "on");
  });

  /** The page's routine commands from here on, each with the revision it is meant for; `hold`: that command's answer waits for `letGo`. */
  const watchSent = (hold = "") => app.run(`(() => { const p = __pill.the(); window.__plain ??= p.send; const o = window.__plain; window.__sent = []; window.__letGo = null; p.send = function (n, a, x) { const s = o.call(p, n, a, x); if (!String(n).startsWith('routine.')) return s; window.__sent.push([n, x?.expect?.[0]?.rev ?? null]); if (n !== ${J(hold)}) return s; return { ...s, answer: new Promise((res, rej) => { window.__letGo = () => { s.answer.then(res, rej); return true; }; }) }; }; return true; })()`);
  const sent = () => app.run("window.__sent");
  const unwatch = () => app.run("(() => { __pill.the().send = window.__plain; return true; })()");
  const said = () => app.run(`document.querySelector('.rt-test [role=alert]')?.textContent.trim() ?? ''`);

  await t.test("a live watcher, a live integration trigger: no one-shot test, which would start its program again; paused, it is tested and never started", async () => {
    const project = app.world.projects[0];
    const node = rows(app.hub, "node").find((n) => n.name === "Studio server" && !n.revoked);
    cmd(app.hub, "integration.connect", { integration_id: "github", default_node: node.id });
    cmd(app.hub, "integration.profile_add", { integration_id: "github", name: "Work", slug: "work", capability_tier: "read_only" });
    cmd(app.hub, "integration.set_access", { place: { kind: "project", project }, integration_id: "github", all_profiles: true, max_capability_tier: "read_only" });
    assert.deepEqual(signInSeeded(HUB, app.hub).refused, []);
    const watcher = cmd(app.hub, "routine.create", { scope: { kind: "project", project }, name: "Follows a log", when: { kind: "watch", script: { kind: "inline", interpreter: "bash", content: "echo started; sleep 600" }, runs_on: { kind: "node", node: node.id } }, does: { kind: "turn", text: "Go.", to: { kind: "new_thread" } } }).result.output.row.id;
    const trigger = triggerRoutine(app.hub, { id: project }, "Follows pull requests", "github", "work", "prs.opened");
    for (const [id, copy] of [[watcher, true], [trigger, false]]) {
      if (of(id).state !== "on") cmd(app.hub, "routine.turn_on", { routine: id });
      const kind = of(id).when.kind;
      const real = () => runs(id).filter((r) => r.result !== "test").length;
      await page(id, project);
      await app.until(`document.querySelector('.rt-pg .rt-top [role=switch]')?.getAttribute('aria-checked') === 'true'`, 10_000);
      await watchSent();
      await press("More", ".rt-pg");
      await app.until(`!!(${find("Test without running")})`, 10_000);
      assert.equal(await app.run(`!!(${find("Test run")})`), false, `${kind}: on, no one-shot test`);
      assert.equal(await app.run(`!!(${find("Duplicate")})`), copy, `${kind}: a copy only of what the form holds`);
      assert.deepEqual([await sent(), of(id).state, real()], [[], "on", 0], `${kind}: nothing sent, still on`);
      // What there is instead: on test until it is resumed, its program stopped and nothing run.
      await press("Test without running");
      await settled("on test", () => of(id).state === "test");
      assert.deepEqual((await sent()).map(([n]) => n), ["routine.test"]);
      cmd(app.hub, "routine.turn_off", { routine: id });
      await app.until(`document.querySelector('.rt-pg .rt-top [role=switch]')?.getAttribute('aria-checked') === 'false' && !document.querySelector('.rt-trouble')`, 10_000);
      // Paused, nothing of it runs: one test, and it is paused still.
      await watchSent();
      await testRun();
      await go();
      await gone();
      assert.deepEqual((await sent()).map(([n]) => n), ["routine.test", "routine.run_now", "routine.turn_off"], `${kind}: never turned on`);
      assert.deepEqual([runs(id).filter((r) => r.result === "test").length, real(), of(id).state], [1, 0, "off"], kind);
      assert.ok(!["starting", "running"].includes(of(id).watch?.status?.state), `${kind}: its program was never started`);
      // Resumed elsewhere with the sheet up: it goes, as what it offers is no longer safe.
      await testRun();
      cmd(app.hub, "routine.turn_on", { routine: id });
      await gone();
      assert.equal(of(id).state, "on");
      cmd(app.hub, "routine.turn_off", { routine: id });
      await unwatch();
    }
  });

  await t.test("each command goes by the revision the last one answered with; resumed or paused elsewhere meanwhile, nothing runs for real and theirs stands", async () => {
    const plain = make("Goes by revision");
    if (of(plain).state !== "on") cmd(app.hub, "routine.turn_on", { routine: plain });
    await page(plain);
    await watchSent("routine.test");
    await testRun();
    const table = () => app.run(`[...document.querySelectorAll('.rt-test .rt-cmp tr')].map((r) => [...r.children].map((c) => c.textContent).join('|'))`);
    const before = await table();
    assert.ok(before.some((r) => /^Every 24 h\|Goes on\|Starts over$/.test(r)) && before.some((r) => /^Next run\|/.test(r)), J(before));
    await go();
    await app.until("typeof window.__letGo === 'function'", 10_000);
    // On test under it by now, and the sheet says what it said: no row comes or goes while the test is out.
    await settled("on test", () => of(plain).state === "test");
    await sleep(400);
    assert.deepEqual((await table()).map((r) => r.split("|")[0]), before.map((r) => r.split("|")[0]));
    // Sent, it cannot be cancelled; the answer's revision is the routine's own.
    assert.equal(await app.run(`(${find("Cancel", ".rt-test")}).disabled`), true);
    const onTest = of(plain).rev;
    await app.run("window.__letGo()");
    await gone();
    const [, ranAt, backAt] = await sent();
    assert.deepEqual(ranAt, ["routine.run_now", onTest]);
    assert.equal(backAt[0], "routine.turn_on");
    assert.ok(backAt[1] > onTest, "put back for the routine as its run left it");
    assert.equal((await sent()).length, 3, "none refused and sent again");
    assert.deepEqual([runs(plain).map((r) => r.result), of(plain).state], [["test"], "on"]);
    for (const [name, elsewhere, state] of [["Resumed under it", "routine.turn_on", "on"], ["Paused under it", "routine.turn_off", "off"]]) {
      const id = make(name);
      if (of(id).state !== "on") cmd(app.hub, "routine.turn_on", { routine: id });
      await page(id);
      await watchSent("routine.test");
      await testRun();
      await go();
      await app.until("typeof window.__letGo === 'function'", 10_000);
      await settled("on test", () => of(id).state === "test");
      cmd(app.hub, elsewhere, { routine: id });
      await app.run("window.__letGo()");
      await app.until(`!!document.querySelector('.rt-test [role=alert]')`, 10_000);
      assert.equal(await said(), "Changed elsewhere. Try again.");
      assert.deepEqual([runs(id), of(id).state], [[], state], name);
      await press("Cancel", ".rt-test");
    }
    await unwatch();
  });

  await t.test("with no line to the hub: said, and nothing left on the device to be sent later", async () => {
    const id = make("No line");
    if (of(id).state !== "on") cmd(app.hub, "routine.turn_on", { routine: id });
    await page(id);
    await testRun();
    await watchSent();
    // The page told there is no line, whatever the engine says meanwhile (ask-dismiss.test.mjs's own).
    await app.run(`(() => { const p = __pill.the(); const real = [...p.statusListeners]; window.__real = real; p.statusListeners.clear(); const away = (s) => { for (const fn of real) fn({ ...s, line: 'offline' }); }; p.statusListeners.add(away); away(p.status); return true; })()`);
    await go();
    await app.until(`!!document.querySelector('.rt-test [role=alert]')`, 10_000);
    assert.equal(await said(), "Not tested. Check the connection and try again.");
    assert.deepEqual([await sent(), of(id).state, runs(id)], [[], "on", []]);
    await app.run(`(() => { const p = __pill.the(); p.statusListeners.clear(); for (const fn of window.__real) { p.statusListeners.add(fn); fn(p.status); } return true; })()`);
    await go();
    await gone();
    assert.deepEqual([runs(id).map((r) => r.result), of(id).state], [["test"], "on"], "the line back, it is tested");
    await unwatch();
  });

  await t.test("a minute before its next run: not tested, and that run is not missed", async () => {
    // Every minute of the next few, in whatever zone the hub reads them: made with half a minute at least to go.
    if (new Date().getSeconds() > 25) await sleep((61 - new Date().getSeconds()) * 1000);
    const at = new Date(Date.now() + 60_000);
    const zones = [at.getUTCHours() * 60 + at.getUTCMinutes(), ...Array.from({ length: 96 }, (_, q) => (q * 15 + (at.getUTCMinutes() % 15)) % 1440)];
    const id = cmd(app.hub, "routine.create", { scope: HOME, name: "Due soon", when: { kind: "at", at: { times: [...new Set(zones)], days: [] } }, does: { kind: "turn", text: "Go.", to: { kind: "new_thread" } } }).result.output.row.id;
    if (of(id).state !== "on") cmd(app.hub, "routine.turn_on", { routine: id });
    const due = of(id).next_at;
    assert.ok(due - Date.now() < 60_000 && due > Date.now(), `due in under a minute: ${due - Date.now()}`);
    await page(id);
    await watchSent();
    await testRun();
    await go();
    await app.until(`!!document.querySelector('.rt-test [role=alert]')`, 10_000);
    assert.equal(await said(), "Its next run is about to start. Test it after that one.");
    assert.deepEqual([await sent(), of(id).state], [[], "on"]);
    await settled("its run", () => runs(id).some((r) => r.ended), 75_000);
    assert.deepEqual(runs(id).map((r) => r.result), ["ok"], "it ran at its time");
    await press("Cancel", ".rt-test");
    cmd(app.hub, "routine.turn_off", { routine: id });
    await unwatch();
  });

  await t.test("a time typed and saved without leaving its field is read as the field reads it", async () => {
    await page();
    await press("New routine", ".rt-listpg");
    const type = (field, v) => app.run(`(() => { const e = document.querySelector('.rt-formpg [data-field="${field}"] :is(textarea, input)'); e.focus(); e.value = ${J(v)}; e.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    await app.until(`!!document.querySelector('.rt-formpg [data-field=times] input')`, 10_000);
    await type("name", "At nine");
    await type("says", "Go.");
    await type("times", "9");
    assert.equal(await app.run(`document.activeElement === document.querySelector('.rt-formpg [data-field=times] input')`), true, "still in the field");
    await press("Make routine", ".rt-formpg");
    await settled("made", () => rows(app.hub, "routine").some((r) => r.name === "At nine"));
    assert.deepEqual(rows(app.hub, "routine").find((r) => r.name === "At nine").when.at.times, [540]);
  });

  await t.test("a routine the hub's reader runs has no one-shot test: it would be put back before its run began", async () => {
    const id = cmd(app.hub, "routine.create", { scope: HOME, name: "Reports a check", when: { kind: "manual" }, does: { kind: "check", name: "health" } }).result.output.row.id;
    await page(id);
    await press("More", ".rt-pg");
    await app.until(`!!(${find("Test without running")})`, 10_000);
    assert.equal(await app.run(`!!(${find("Test run")}) || !!(${find("Duplicate")})`), false);
    await press("Test without running");
    await settled("on test", () => of(id).state === "test");
    assert.equal(await app.run(`!!document.querySelector('.rt-test .rt-test-go')`), false, "no sheet");
  });

  await t.test("Stay on test is asked for, said on the page and in the list, and undone by Resume", async () => {
    const id = make("Kept on test");
    cmd(app.hub, "routine.turn_on", { routine: id });
    await page(id);
    await testRun();
    await app.run(`document.querySelector('.rt-test .u-switch').click()`);
    await sleep(200);
    await go();
    await gone();
    assert.equal(of(id).state, "test");
    await app.until(`document.querySelector('.rt-trouble[data-trouble=testing] b')?.textContent === 'On test'`, 10_000);
    await page();
    assert.ok(await app.run(`[...document.querySelectorAll('.rt-grp[data-group=attention] .rn')].some((n) => n.textContent === 'Kept on test')`), "it needs a look");
    await page(id);
    await press("Resume", ".rt-trouble");
    await settled("resumed", () => of(id).state === "on");
    await app.until(`!document.querySelector('.rt-trouble')`, 10_000);
  });

  await t.test("a run goes to the thread it woke; a test run goes to none", async () => {
    const id = make("Wakes a thread");
    cmd(app.hub, "routine.turn_on", { routine: id });
    await page(id);
    await press("Run now", ".rt-pg");
    await settled("ran", () => runs(id).some((r) => r.ended && r.result === "ok"));
    const woke = rows(app.hub, "thread").find((x) => x.origin?.routine === id);
    assert.ok(woke, "it woke a thread");
    await press("Open thread", ".rt-led");
    await app.until(`location.hash.includes(${J(woke.id)})`, 10_000);
    const tested = make("Only tested");
    await page(tested);
    await testRun();
    await go();
    await gone();
    await app.until(`!!document.querySelector('.rt-led .rt-run')`, 10_000);
    assert.equal(await app.run(`!!(${find("Open thread", ".rt-led")})`), false, "a test run woke nobody");
  });

  await t.test("a row's menu: pause, resume, duplicate, its note with it", async () => {
    const id = make("From the list");
    cmd(app.hub, "routine.update", { routine: id, note: "Asked for by Sam" });
    cmd(app.hub, "routine.turn_on", { routine: id });
    await page();
    const group = (key) => `[...document.querySelectorAll('.rt-grp[data-group=${key}] .rn')].some((n) => n.textContent === 'From the list')`;
    await app.until(group("on"), 10_000);
    await press("Actions for From the list");
    await press("Pause");
    await settled("paused", () => of(id).state === "off");
    await app.until(group("paused"), 10_000);
    await press("Actions for From the list");
    await press("Resume");
    await settled("on again", () => of(id).state === "on");
    await press("Actions for From the list");
    await press("Duplicate");
    await app.until(`document.querySelector('.rt-formpg [data-field=name] input')?.value === 'From the list copy'`, 10_000);
    await press("Make routine", ".rt-formpg");
    await settled("copied", () => rows(app.hub, "routine").some((r) => r.name === "From the list copy" && r.does.text === "Go."));
    assert.equal(rows(app.hub, "routine").find((r) => r.name === "From the list copy").note, "Asked for by Sam");
    // One with programs is made from the review step: its note goes with it there too.
    const project = app.world.projects[0];
    const script = { kind: "inline", interpreter: "bash", content: "true" };
    const checked = cmd(app.hub, "routine.create", { scope: { kind: "project", project }, name: "With a check", note: "Only when the log grew", when: { kind: "manual" }, does: { kind: "turn", text: "Go.", to: { kind: "new_thread" } }, gate: { script, runs_on: { kind: "node", node: rows(app.hub, "node").find((n) => n.name === "Studio server" && !n.revoked).id } }, settings: { ends: { kind: "never" }, limits: { per_day: 24 } } }).result.output.row.id;
    await page(checked, project);
    await press("More", ".rt-pg");
    await press("Duplicate");
    await app.until(`document.querySelector('.rt-formpg [data-field=name] input')?.value === 'With a check copy'`, 10_000);
    await press("Review 1 program", ".rt-formpg");
    await press("Approve and turn on", ".rt-review");
    const copy = () => rows(app.hub, "routine").find((r) => r.name === "With a check copy");
    await settled("copied by its review", () => !!copy());
    assert.deepEqual([copy().note, copy().gate.script.content], ["Only when the log grew", "true"]);
  });

  await t.test("changes: Cancel asks; a form left goes on where it was, never over a newer routine", async () => {
    const id = make("Edited");
    cmd(app.hub, "routine.turn_on", { routine: id });
    const says = `document.querySelector('.rt-formpg [data-field=says] textarea')`;
    const type = (v) => app.run(`(() => { const e = ${says}; e.focus(); e.value = ${J(v)}; e.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
    const edit = async () => {
      await page(id);
      await press("Edit", ".rt-pg");
      await app.until(`!!${says}`, 10_000);
    };
    // Nothing changed: Cancel closes at once.
    await edit();
    await press("Cancel", ".rt-formpg");
    await app.until(`!document.querySelector('.rt-formpg')`, 5_000);
    await edit();
    await type("Half a thought");
    await press("Cancel", ".rt-formpg");
    await press("Keep editing");
    assert.equal(await app.run(`${says}.value`), "Half a thought");
    // Left by the address: kept.
    await page();
    await edit();
    assert.equal(await app.run(`${says}.value`), "Half a thought");
    assert.ok(await app.run(`!!document.querySelector('.rt-kept')`), "and says so");
    // Changed elsewhere meanwhile: the newer one is shown.
    await page();
    cmd(app.hub, "routine.update", { routine: id, name: "Edited elsewhere" });
    await sleep(800);
    await edit();
    assert.equal(await app.run(`${says}.value`), "Go.");
    assert.equal(await app.run(`document.querySelector('.rt-formpg [data-field=name] input').value`), "Edited elsewhere");
    await type("Another");
    await press("Cancel", ".rt-formpg");
    await press("Discard");
    await app.until(`!document.querySelector('.rt-formpg')`, 5_000);
    await edit();
    assert.equal(await app.run(`${says}.value`), "Go.", "discarded is discarded");
    assert.equal(of(id).does.text, "Go.");
  });
});
