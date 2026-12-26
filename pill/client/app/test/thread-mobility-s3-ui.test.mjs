// Thread Mobility Slice 3, drawn (a hub, its stand-in Studio server with an Isolated VM, and a headless browser): a
// machine's page sets its Isolated VM's access apart from the machine (Same as machine, Personal & Home only in one
// pick, Custom), and Places' list says it in a token; a sandbox provider's page sets whose work it runs (Everywhere,
// Personal & Home only, Custom) and its row says it as a chip; a thread on a machine offers "Where it runs" mid-thread
// while an Isolated VM's thread shows it locked with a short reason; a task's one-off target is a badge by name; the
// hub's own machine, named by its container, is "Pill hub" in a contact's conversation and page and on a task's row. Each
// surface at Desktop 1440x900 (a mouse), Tablet 834x1194 and Phone 390x844 (a finger), in ink and in paper: nothing
// wider than the screen, never "Node", never an id. @2x screenshots to PILL_S3_SHOTS (default /tmp/mobility-s3-shots).

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp, openComposer } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const FAKE = resolve(here, "fixtures/pill-sandbox-fake");
const SHOTS = process.env.PILL_S3_SHOTS || "/tmp/mobility-s3-shots";
const J = JSON.stringify;
const live = !!process.env.CHROME;
const step = (what) => console.log(`step: ${what}`);
const pause = (ms) => new Promise((r) => setTimeout(r, ms));

const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
  } catch (e) {
    return JSON.parse(String(e.stdout || "{}") || "{}");
  }
};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const settle = async (ok, ms = 15_000) => {
  for (let i = 0; i < ms / 100 && !ok(); i++) await pause(100);
  return ok();
};

const VIEWS = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
const MODES = [
  { name: "dark", mode: "ink" },
  { name: "light", mode: "paper" },
];
/** The task's page: its panel beside the outcome on a wide screen, the page it is pushed to on a phone. */
const TASK = `(document.querySelector('.pn.it') ?? document.querySelector('.tk-target')?.closest('.pn, section, main, [role=main]') ?? document.querySelector('.tk-target')?.parentElement?.parentElement?.parentElement)`;
const RAW_ID = "/\\b[a-z]{2,8}_[0-9A-HJKMNP-TV-Z]{20,}\\b/";

async function at(app, v, mode, height = v.height) {
  await app.send("Emulation.setTouchEmulationEnabled", v.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Emulation.setEmulatedMedia", { features: v.finger ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [] });
  await app.send("Emulation.setDeviceMetricsOverride", { width: v.width, height, deviceScaleFactor: 2, mobile: v.width <= 600 });
  if (mode) {
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
    await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  }
}

async function openPlaces(app, ...path) {
  await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: "places"${path.length ? `, path: ${J(path)}` : ""} } })`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 20_000);
}

async function openThread(app, thread) {
  await app.run(`__pill.go({ project: ${J(thread.project ?? null)}, screen: { kind: "thread", id: ${J(thread.id)} } })`);
  await app.until(`!!document.querySelector('#th-title') && !!document.querySelector('.comp')`, 25_000);
}

/** The page as a person reads it: never "Node", never an id, never wider than the screen. */
const CLEAN = (root) => `(() => {
  const r = ${root};
  if (!r) return { missing: true };
  const text = r.innerText;
  const words = (text.match(/\\bNodes?\\b/g) ?? []);
  const ids = (text.match(${RAW_ID}g) ?? []);
  const labels = [...r.querySelectorAll('[aria-label],[title]')].flatMap((e) => [e.getAttribute('aria-label') ?? '', e.getAttribute('title') ?? '']).filter((l) => /\\bNodes?\\b/.test(l) || ${RAW_ID}.test(l));
  return { words, ids, labels, wide: document.documentElement.scrollWidth > innerWidth + 1 };
})()`;
function clean(m, what) {
  assert.ok(!m.missing, `${what}: drawn`);
  assert.deepEqual(m.words, [], `${what}: "Node" shown`);
  assert.deepEqual(m.ids, [], `${what}: an id shown`);
  assert.deepEqual(m.labels, [], `${what}: "Node" or an id in a label`);
  assert.equal(m.wide, false, `${what}: wider than the screen`);
}

/**
 * The locked chip at rest (on a phone the open sheet covers the composer): seen, not hidden or faded out; whether its
 * name is cut short; and its padding, from its lock to one edge and from its name to the other.
 */
const REST = `(() => {
  const c = document.querySelector('.comp .pkc-lock'), n = c.querySelector('.u-mp-place-n'), r = c.getBoundingClientRect();
  return {
    seen: c.checkVisibility({ visibilityProperty: true, opacityProperty: true }) && r.width > 0,
    cut: n.scrollWidth > n.clientWidth,
    start: Math.round(c.querySelector('svg').getBoundingClientRect().left - r.left),
    end: Math.round(r.right - n.getBoundingClientRect().right),
  };
})()`;
/** Even: its lock (2px of air of its own) 8 from the edge and its name 10, a phone's 4 wider each side. */
const EVEN = (v) => (v.name === "phone" ? { start: 12, end: 14 } : { start: 8, end: 10 });

/** A ledger choice in a section, set as a person picks it (its native select over the row). */
const choose = (sec, row, value) => `(() => {
  const li = [...document.querySelectorAll(${J(sec)} + ' li')].find((l) => (l.querySelector('.us-row-n')?.textContent ?? '').trim() === ${J(row)});
  const s = li?.querySelector('select');
  if (!s) return false;
  s.scrollIntoView({ block: 'center' });
  s.value = ${J(value)};
  s.dispatchEvent(new Event('change', { bubbles: true }));
  return true;
})()`;
const valueOf = (sec, row) => `(() => {
  const li = [...document.querySelectorAll(${J(sec)} + ' li')].find((l) => (l.querySelector('.us-row-n')?.textContent ?? '').trim() === ${J(row)});
  return li?.querySelector('select')?.value ?? null;
})()`;
/**
 * Picks `value` once the row's last write has answered: a choice waits while one is out (a pick made then is put back,
 * Form.tsx `LChoice`), and the hub's own rows show a write before its answer is back on the page. Picked as soon as it
 * has, before the row's echo, on purpose: the change is still sent. The row keeps the value picked from then on (`kept`).
 */
async function pick(app, sec, row, value) {
  const li = `[...document.querySelectorAll(${J(sec)} + ' li')].find((l) => (l.querySelector('.us-row-n')?.textContent ?? '').trim() === ${J(row)})`;
  return app.run(`new Promise((done) => {
    const t0 = performance.now();
    const look = () => {
      const li = ${li};
      if (li && !li.querySelector('[aria-busy=true]')) {
        const picked = ${choose(sec, row, value)};
        const seen = (window.__picked = []);
        const watch = () => {
          if (window.__picked !== seen) return;
          const now = ${valueOf(sec, row)};
          if (now !== null && now !== seen.at(-1)) seen.push(now);
          requestAnimationFrame(watch);
        };
        requestAnimationFrame(watch);
        done(picked);
      } else if (performance.now() - t0 > 15000) done(false);
      else setTimeout(look, 0);
    };
    look();
  })`);
}
/** The last row picked showed only the value picked since: never the old one again between the hub's answer and its echo. */
const kept = async (app, value) => assert.deepEqual(await app.run(`window.__picked`), [value], `the row keeps what was picked: ${value}`);
const rowNames = (sec) => `[...document.querySelectorAll(${J(sec)} + ' li .us-row-n')].map((e) => e.textContent.trim())`;

/** The whole page in one shot: the frame made as tall as what it scrolls, shot, then put back. */
async function tall(app, v, file, scroller = ".us-page .us-col") {
  const need = await app.run(`(() => {
    let s = document.querySelector(${J(scroller)});
    while (s && !(['auto', 'scroll'].includes(getComputedStyle(s).overflowY) && s.scrollHeight > s.clientHeight + 1)) s = s.parentElement;
    const extra = s ? s.scrollHeight - s.clientHeight : document.documentElement.scrollHeight - innerHeight;
    if (s) s.scrollTop = 0;
    scrollTo(0, 0);
    return Math.ceil(innerHeight + Math.max(0, extra));
  })()`);
  const h = Math.min(Math.max(v.height, need), 6000);
  if (h > v.height) await at(app, v, null, h);
  await pause(350);
  await app.shot(join(SHOTS, file));
  if (h > v.height) await at(app, v, null);
  await pause(200);
}

test("Thread Mobility S3: Isolated VM and provider access, the mid-thread picker and its lock, a task's one-off target; three screens, ink and paper", { skip: !live && "CHROME is not set", timeout: 1_500_000 }, async (t) => {
  mkdirSync(SHOTS, { recursive: true });
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  const dir = mkdtempSync(join(tmpdir(), "pill-s3-"));
  try {
    const studio = rows(app.hub, "node").find((n) => n.name === "Studio server");
    assert.ok(studio, "the demo's Studio server");
    assert.ok(await settle(() => rows(app.hub, "node").find((n) => n.id === studio.id)?.microvm?.available === true, 30_000), "Studio server can run a VM");

    // A provider whose sandboxes take jobs: its page has Access.
    const plugin = join(dir, "pill-sandbox-fake");
    copyFileSync(FAKE, plugin);
    chmodSync(plugin, 0o755);
    assert.equal(cmd(app.hub, "sandbox_provider.add", { kind: "custom", name: "Home Offbox", plugin }).ok, true, "the provider is added");
    const provider = rows(app.hub, "workspace")[0].sandbox_providers.find((p) => p.name === "Home Offbox");
    assert.ok(provider, "the provider row");
    const providerReach = () => rows(app.hub, "workspace")[0].sandbox_providers.find((p) => p.id === provider.id)?.reach ?? null;
    const vmReach = () => rows(app.hub, "node").find((n) => n.id === studio.id)?.vm_reach ?? null;

    // A member's own thread at Home, on Studio: free to move. A project's discussion set to Studio's Isolated VM: locked.
    const hiveRoles = new Set(rows(app.hub, "role").filter((r) => r.project_role === "hive").map((r) => r.id));
    const all = rows(app.hub, "thread").filter((t) => t.state !== "archived" && t.origin?.kind !== "routine");
    const homeThread = all.find((t) => !t.project && !t.parent && t.origin?.kind === "member");
    const discussion = all.find((t) => t.project && hiveRoles.has(t.role) && !t.parent);
    assert.ok(homeThread && discussion, "demo work");
    assert.equal(cmd(app.hub, "thread.set_target", { thread: homeThread.id, target: `node:${studio.id}` }).ok, true);


    const VM = `[data-vm-reach="${studio.id}"]`;
    const PROV = `[data-provider-reach="${provider.id}"]`;

    step("desktop ink: an Isolated VM's access, Same as machine -> Personal & Home only -> Same as machine -> Custom -> Personal & Home: None");
    await at(app, VIEWS[0], "ink");
    await openPlaces(app, studio.id);
    await app.until(`!!document.querySelector(${J(VM)})`, 20_000);
    assert.equal(await app.run(`document.querySelector(${J(VM)}).dataset.secName`), "Isolated VM access");
    // The machine's own Access stays, above it.
    assert.equal(await app.run(`(() => { const a = document.querySelector('.us-page section[data-sec-name="Access"]'), v = document.querySelector(${J(VM)}); return !!a && !!(a.compareDocumentPosition(v) & Node.DOCUMENT_POSITION_FOLLOWING); })()`), true);
    assert.equal(await app.run(valueOf(VM, "Mode")), "inherit");
    assert.deepEqual(await app.run(rowNames(VM)), ["Mode"], "following the machine: only Mode");
    assert.deepEqual(await app.run(`[...document.querySelector(${J(VM)}).querySelectorAll('option')].map((o) => o.textContent.trim())`), ["Same as machine", "Personal & Home only", "Custom"]);
    // Two clicks: the Mode, then Personal & Home only.
    assert.equal(await pick(app, VM, "Mode", "home"), true);
    const said = `(() => ({ asked: document.querySelector('.u-confirm')?.textContent ?? '', toast: [...document.querySelectorAll('[class*=u-toast]')].map((t) => t.textContent.trim()).filter(Boolean).join(' | ') }))()`;
    assert.ok(await settle(() => vmReach()?.projects?.kind === "none" && vmReach()?.threads?.kind === "all_outside"), `kept to Personal & Home: ${J(vmReach())} ${J(await app.run(said))}`);
    await app.until(`${valueOf(VM, "Mode")} === 'home' && ${valueOf(VM, "Projects")} === 'none' && ${valueOf(VM, "Personal & Home")} === 'all_outside'`, 15_000);
    assert.equal(await pick(app, VM, "Mode", "inherit"), true);
    assert.ok(await settle(() => vmReach() === null), `back to the machine's: ${J(vmReach())}`);
    await app.until(`${valueOf(VM, "Mode")} === 'inherit'`, 15_000);
    assert.equal(await pick(app, VM, "Mode", "custom"), true);
    assert.ok(await settle(() => vmReach() !== null && vmReach().projects?.kind === "all"), `its own, starting as the machine's: ${J(vmReach())}`);
    await app.until(`${valueOf(VM, "Mode")} === 'custom' && ${rowNames(VM)}.includes('Projects')`, 15_000);
    // Its own rows, set row by row: Personal & Home: None keeps it to projects' work.
    assert.equal(await pick(app, VM, "Personal & Home", "none"), true);
    assert.ok(await settle(() => vmReach()?.threads?.kind === "none" && vmReach()?.projects?.kind === "all"), `Personal & Home: None: ${J(vmReach())}`);
    clean(await app.run(CLEAN(`document.querySelector('.us-page')`)), "machine page");

    step("a project's discussion stands on the Isolated VM with nowhere isolated to go: narrowing past it asks first, says it stays blocked there, and Cancel changes nothing; three screens, ink and paper");
    assert.equal(cmd(app.hub, "thread.set_target", { thread: discussion.id, target: `vm:${studio.id}` }).ok, true);
    const before = J(vmReach());
    const question = `(() => { const d = document.querySelector('.u-confirm'); return { title: d.querySelector('h2, [id]')?.textContent ?? '', text: d.textContent, buttons: [...d.querySelectorAll('button')].map((b) => b.textContent.trim()) }; })()`;
    const press = (words) => app.run(`[...document.querySelectorAll('.u-confirm button')].find((b) => b.textContent.trim() === ${J(words)}).click(); true`);
    for (const v of VIEWS)
      for (const { name: theme, mode } of MODES) {
        const tag = `${v.name}-${theme}`;
        await at(app, v, mode);
        await openPlaces(app, studio.id);
        await app.until(`!!document.querySelector(${J(VM)}) && ${valueOf(VM, "Mode")} === 'custom'`, 20_000);
        assert.equal(await pick(app, VM, "Mode", "home"), true, `${tag}: Personal & Home only`);
        await app.until(`!!document.querySelector('.u-confirm')`, 15_000).catch(async (e) => assert.fail(`${tag}: ${e.message}: ${J(await app.run(said))}`));
        await pause(400);
        const asked = await app.run(question);
        assert.match(asked.text, /Isolated VM on Studio server is in use/, `${tag}: ${J(asked)}`);
        // N1-b: forcing would take the discussion out of its Isolated VM (nowhere isolated to fall back on), so the hub
        // keeps where it runs, and the question says it stays blocked there rather than going back to its default.
        assert.match(asked.text, /is set to run there and will stay blocked there until moved\./, `${tag}: ${J(asked)}`);
        assert.doesNotMatch(asked.text, /would go back to/, `${tag}: ${J(asked)}`);
        assert.ok(asked.buttons.includes("Cancel") && asked.buttons.includes("Save anyway"), `${tag}: ${J(asked)}`);
        assert.ok(!asked.buttons.includes("Clear where it runs"), `${tag}: ${J(asked)}`);
        assert.doesNotMatch(asked.text, /\b[a-z]{2,8}_[0-9A-HJKMNP-TV-Z]{20,}\b/, `${tag}: the question names no id`);
        clean(await app.run(CLEAN(`document.querySelector('.u-confirm')`)), `${tag} the question`);
        await app.shot(join(SHOTS, `00-vm-access-in-use-${tag}.png`));
        await press("Cancel");
        await app.until(`!document.querySelector('.u-confirm')`, 10_000);
        await app.until(`${valueOf(VM, "Mode")} === 'custom'`, 10_000);
        await pause(500);
        assert.equal(J(vmReach()), before, `${tag}: nothing changed`);
      }
    // Back where the steps after work: Desktop, ink, the machine's page.
    await at(app, VIEWS[0], "ink");
    await openPlaces(app, studio.id);
    await app.until(`!!document.querySelector(${J(VM)}) && ${valueOf(VM, "Mode")} === 'custom'`, 20_000);

    step("the question's yes (Review 1 P2-4, N1-b): Save anyway sends the reach forced; the new reach holds and the discussion keeps where it runs");
    const targetOf = (id) => rows(app.hub, "thread").find((t) => t.id === id)?.target ?? null;
    assert.equal(targetOf(discussion.id), `vm:${studio.id}`, "control: still set to run there");
    assert.equal(await pick(app, VM, "Mode", "home"), true);
    await app.until(`!!document.querySelector('.u-confirm')`, 15_000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(said))}`));
    await press("Save anyway");
    await app.until(`!document.querySelector('.u-confirm')`, 15_000);
    assert.ok(await settle(() => vmReach()?.projects?.kind === "none" && vmReach()?.threads?.kind === "all_outside"), `Personal & Home only holds: ${J(vmReach())}`);
    await pause(500);
    assert.equal(targetOf(discussion.id), `vm:${studio.id}`, "kept, failing closed: clearing it would take it out of its Isolated VM");
    await app.until(`${valueOf(VM, "Mode")} === 'home'`, 15_000);

    step("back to Same as machine past a thread set to run there: inherit:true sent forced on Save anyway; the thread keeps where it runs");
    // A Personal & Home thread set to run in the VM (the VM reaches it now), and the machine kept to projects' work: the
    // VM following the machine again would leave that thread out.
    assert.equal(cmd(app.hub, "thread.set_target", { thread: homeThread.id, target: `vm:${studio.id}` }).ok, true);
    const studioPlace = rows(app.hub, "place").find((pl) => pl.node === studio.id);
    assert.ok(studioPlace, "Studio's place");
    const placeSet = (reach) => cmd(app.hub, "reach.set", { target: { kind: "place", place: studioPlace.id }, reach, force: true });
    assert.equal(placeSet({ projects: { kind: "all" }, threads: { kind: "none" } }).ok, true, "the machine kept to projects' work");
    assert.equal(await pick(app, VM, "Mode", "inherit"), true);
    await app.until(`!!document.querySelector('.u-confirm')`, 15_000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(said))}`));
    assert.match(await app.run(`document.querySelector('.u-confirm').textContent`), /is set to run there and will stay blocked there until moved\./);
    await press("Save anyway");
    await app.until(`!document.querySelector('.u-confirm')`, 15_000);
    assert.ok(await settle(() => vmReach() === null), `follows the machine again (inherit): ${J(vmReach())}`);
    await pause(500);
    assert.equal(targetOf(homeThread.id), `vm:${studio.id}`, "kept, failing closed: clearing it would take it out of its Isolated VM");
    await app.until(`${valueOf(VM, "Mode")} === 'inherit'`, 15_000);

    // Put back for the steps after: the machine everywhere, the home thread on Studio (moved by the member: no reach
    // clears a kept thread), then the VM's own reach All projects with Personal & Home: None, unforced (it leaves out
    // no thread set to run there now), and the discussion, kept above, still in the VM.
    assert.equal(placeSet({ projects: { kind: "all" }, threads: { kind: "all_outside" } }).ok, true);
    assert.equal(cmd(app.hub, "thread.set_target", { thread: homeThread.id, target: `node:${studio.id}` }).ok, true);
    const vmOwn = cmd(app.hub, "reach.set", { target: { kind: "node_vm", node: studio.id }, reach: { projects: { kind: "all" }, threads: { kind: "none" } } });
    assert.equal(vmOwn.ok, true, `the VM's own reach, unforced: ${J(vmOwn)}`);
    assert.equal(targetOf(discussion.id), `vm:${studio.id}`, "the discussion is in the VM still");
    await app.until(`${valueOf(VM, "Mode")} === 'custom' && ${valueOf(VM, "Personal & Home")} === 'none'`, 15_000);

    // A task in an outcome, set once to Studio's Isolated VM (filed now: a project's task set to run there is work the
    // hub keeps the VM's reach covering, which no force answers, so the steps above that narrow it come first).
    const outcome = rows(app.hub, "outcome").find((o) => o.project && o.state !== "closed");
    assert.ok(outcome, "an outcome");
    const filed = cmd(app.hub, "item.file", { project: outcome.project, outcome: outcome.id, title: "Rebuild the index on the VM", target: `vm:${studio.id}`, auto_dispatch: false });
    assert.equal(filed.ok, true, `the task is filed: ${J(filed)}`);
    const item = rows(app.hub, "item").find((i) => i.title === "Rebuild the index on the VM");
    assert.equal(item?.target, `vm:${studio.id}`, "its one-off target");


    step("Places: the machine's row says its Isolated VM's access in a token");
    await openPlaces(app);
    await app.until(`[...document.querySelectorAll('#pl-nodes .pacc[data-acc=vm]')].some((e) => e.textContent.includes('Isolated VM · All projects'))`, 20_000);
    clean(await app.run(CLEAN(`document.querySelector('.us-page')`)), "Places");

    step("a provider's access: Everywhere -> Personal & Home only -> Everywhere -> Personal & Home only");
    await openPlaces(app, "sandboxes", provider.id);
    await app.until(`!!document.querySelector(${J(PROV)})`, 20_000);
    assert.equal(await app.run(valueOf(PROV, "Mode")), "inherit");
    assert.deepEqual(await app.run(`[...document.querySelector(${J(PROV)}).querySelectorAll('option')].map((o) => o.textContent.trim()).slice(0, 3)`), ["Everywhere", "Personal & Home only", "Custom"]);
    assert.equal(await pick(app, PROV, "Mode", "home"), true);
    assert.ok(await settle(() => providerReach()?.projects?.kind === "none"), `the provider kept to Personal & Home: ${J(providerReach())}`);
    await app.until(`!document.querySelector(${J(PROV)} + ' [aria-busy=true]')`, 15_000);
    await pause(300);
    await kept(app, "home");
    // Picked again and again, each as soon as the one before it has answered: the hub ends at the last, every time.
    for (let n = 0; n < 5; n++) {
      assert.equal(await pick(app, PROV, "Mode", "inherit"), true);
      assert.equal(await pick(app, PROV, "Mode", "home"), true);
      assert.equal(await pick(app, PROV, "Mode", "inherit"), true);
      assert.ok(await settle(() => providerReach() === null), `picked back as soon as the pick before it answered (${n}): ${J(providerReach())}`);
      await pause(300);
      await kept(app, "inherit");
      assert.equal(await pick(app, PROV, "Mode", "home"), true);
      assert.ok(await settle(() => providerReach()?.projects?.kind === "none"), `and kept to Personal & Home again (${n}): ${J(providerReach())}`);
    }
    assert.equal(await pick(app, PROV, "Mode", "inherit"), true);
    assert.ok(await settle(() => providerReach() === null), `the provider serves every work again: ${J(providerReach())}`);
    await app.until(`${valueOf(PROV, "Mode")} === 'inherit'`, 15_000);
    // The provider's forced path (Review 1 P2-4, Review 2 R1): now that MOBILITY-S2 landed, setting a project's
    // discussion to run in a thread-capable provider's sandboxes succeeds and narrowing the provider's reach to
    // Personal & Home asks first. With nowhere isolated to fall back on, forcing keeps it there (N1-b): "Save anyway".
    const onProvider = cmd(app.hub, "thread.set_target", { thread: discussion.id, target: `sandbox:${provider.id}` });
    assert.equal(onProvider.ok, true, `setting discussion to provider sandbox must succeed post-S2: ${J(onProvider)}`);
    assert.equal(await pick(app, PROV, "Mode", "home"), true);
    step("the provider's question: Save anyway, sent forced; the discussion keeps where it runs");
    await app.until(`!!document.querySelector('.u-confirm')`, 15_000).catch(async (e) => assert.fail(`${e.message}: ${J(await app.run(said))}`));
    assert.match(await app.run(`document.querySelector('.u-confirm').textContent`), /Home Offbox is in use[\s\S]*is set to run there and will stay blocked there until moved\./);
    await press("Save anyway");
    await app.until(`!document.querySelector('.u-confirm')`, 15_000);
    assert.ok(await settle(() => providerReach()?.projects?.kind === "none"), `the provider kept to Personal & Home: ${J(providerReach())}`);
    await pause(500);
    assert.equal(targetOf(discussion.id), `sandbox:${provider.id}`, "kept, failing closed: clearing it would take it out of its sandbox");
    assert.equal(cmd(app.hub, "thread.set_target", { thread: discussion.id, target: `vm:${studio.id}` }).ok, true, "put back in the VM");
    assert.ok(await settle(() => providerReach()?.projects?.kind === "none"));
    clean(await app.run(CLEAN(`document.querySelector('.us-page')`)), "provider page");
    await openPlaces(app, "sandboxes");
    await app.until(`[...document.querySelectorAll('.sbx-chip')].some((c) => c.textContent.includes('Access') && c.textContent.includes('Personal & Home'))`, 20_000);

    step("the composer: a thread on Studio offers Where it runs mid-thread; the Isolated VM's discussion is locked, with why");
    // The demo's own threads stand on Studio and the others are in reach: the thread is never held to Studio by the page.
    await openThread(app, homeThread);
    await app.until(`!!document.querySelector('.comp .pkc.plc') && !document.querySelector('.comp .pkc-lock')`, 20_000);
    await app.run(`document.querySelector('.comp .pkc.plc').click(); true`);
    await app.until(`[...document.querySelectorAll('.pkp.plp .pkh')].some((h) => h.textContent === 'Where it runs') && !!document.querySelector('.pkp.plp [role=listbox]')`, 15_000);
    await app.run(`document.querySelector('.comp .pkc.plc').click(); true`);
    await app.until(`!document.querySelector('.pkp.plp')`, 10_000);
    await openThread(app, discussion);
    await app.until(`!!document.querySelector('.comp .pkc-lock[data-locked=vm]')`, 20_000);
    const lock = await app.run(`(() => { const c = document.querySelector('.comp .pkc-lock'); return { label: c.getAttribute('aria-label'), text: c.textContent.trim(), icon: c.querySelector('use')?.getAttribute('href') }; })()`);
    assert.equal(lock.text, "Studio server · Isolated VM");
    assert.equal(lock.icon, "#i-lock");
    assert.match(lock.label, /^Where it runs: Studio server · Isolated VM, locked\. Stays in its Isolated VM$/);
    await app.run(`document.querySelector('.comp .pkc-lock').click(); true`);
    await app.until(`!!document.querySelector('.pkp-lock .pklk')`, 10_000);
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.pkp-lock .pklk dd')].map((d) => d.textContent.trim())`), ["Studio server · Isolated VM", "Stays in its Isolated VM"]);
    assert.equal(await app.run(`document.querySelectorAll('.pkp-lock [role=listbox]').length`), 0, "nothing to pick");
    await app.run(`document.querySelector('.comp .pkc-lock').click(); true`);
    await app.until(`!document.querySelector('.pkp-lock')`, 10_000);

    step("the task's one-off target: a badge by name");
    await app.run(`__pill.go({ project: ${J(item.project)}, screen: { kind: "outcome", id: ${J(item.outcome)}, item: ${J(item.id)} } })`);
    await app.until(`!!document.querySelector('.tk-target .exl-t')`, 25_000);
    assert.equal(await app.run(`document.querySelector('.tk-target .exl-t').textContent`), "Studio server · Isolated VM");
    assert.equal(await app.run(`document.querySelector('.tk-target .tk-once').textContent`), "One-off");
    assert.equal(await app.run(`document.querySelector('.tk-target').closest('.tkfd')?.querySelector('dt')?.textContent`), "Where it runs");
    clean(await app.run(CLEAN(TASK)), "task");

    step("every surface on three screens, ink and paper: drawn whole, clean, shot");
    for (const v of VIEWS)
      for (const { name: theme, mode } of MODES) {
        const tag = `${v.name}-${theme}`;
        await at(app, v, mode);

        await openPlaces(app);
        await app.until(`!!document.querySelector('#pl-nodes .pacc[data-acc=vm]')`, 20_000);
        clean(await app.run(CLEAN(`document.querySelector('.us-page')`)), `${tag} Places`);
        await tall(app, v, `01-places-${tag}.png`);

        await openPlaces(app, studio.id);
        await app.until(`!!document.querySelector(${J(VM)}) && ${rowNames(VM)}.includes('Projects')`, 20_000);
        clean(await app.run(CLEAN(`document.querySelector('.us-page')`)), `${tag} machine page`);
        if (v.finger) {
          const small = await app.run(`[...document.querySelectorAll(${J(VM)} + ' li .us-row')].filter((e) => e.getClientRects().length && e.getBoundingClientRect().height < 44).length`);
          assert.equal(small, 0, `${tag}: the Isolated VM's rows are a finger's 44`);
        }
        await tall(app, v, `02-machine-vm-access-${tag}.png`);

        await openPlaces(app, "sandboxes");
        await app.until(`[...document.querySelectorAll('.sbx-chip')].some((c) => c.textContent.includes('Access'))`, 20_000);
        clean(await app.run(CLEAN(`document.querySelector('.us-page, .sbxa')`)), `${tag} Cloud sandboxes`);
        await tall(app, v, `03-sandboxes-${tag}.png`);

        await openPlaces(app, "sandboxes", provider.id);
        await app.until(`!!document.querySelector(${J(PROV)})`, 20_000);
        clean(await app.run(CLEAN(`document.querySelector('.us-page, .sbxa')`)), `${tag} provider page`);
        await tall(app, v, `04-provider-access-${tag}.png`);

        await openThread(app, homeThread);
        await app.until(`!!document.querySelector('.comp .pkc.plc')`, 20_000);
        await openComposer(app);
        await app.run(`document.querySelector('.comp .pkc.plc').click(); true`);
        await app.until(`!!document.querySelector('.pkp.plp [role=listbox]')`, 15_000);
        await pause(300);
        clean(await app.run(CLEAN(`document.querySelector('.pkp.plp')`)), `${tag} Where it runs`);
        await app.shot(join(SHOTS, `05-composer-mobility-${tag}.png`));
        await app.run(`document.querySelector('.comp .pkc.plc').click(); true`);
        await app.until(`!document.querySelector('.pkp.plp')`, 10_000);

        await openThread(app, discussion);
        await app.until(`!!document.querySelector('.comp .pkc-lock')`, 20_000);
        await openComposer(app);
        const fit = await app.run(`(() => { const c = document.querySelector('.comp .pkc-lock'), r = c.getBoundingClientRect(); return { inside: r.left >= 0 && r.right <= innerWidth, h: Math.round(r.height) }; })()`);
        assert.equal(fit.inside, true, `${tag}: the locked chip inside the screen`);
        if (v.finger) assert.ok(fit.h >= 40, `${tag}: the locked chip takes a finger: ${fit.h}`);
        await pause(300);
        await app.shot(join(SHOTS, `06-composer-locked-vm-rest-${tag}.png`));
        assert.deepEqual(await app.run(REST), { seen: true, cut: false, ...EVEN(v) }, `${tag}: the Isolated VM's chip at rest`);
        await app.run(`document.querySelector('.comp .pkc-lock').click(); true`);
        await app.until(`!!document.querySelector('.pkp-lock .pklk')`, 10_000);
        await pause(300);
        clean(await app.run(CLEAN(`document.querySelector('.pkp-lock')`)), `${tag} locked`);
        await app.shot(join(SHOTS, `06-composer-locked-vm-${tag}.png`));
        await app.run(`document.querySelector('.comp .pkc-lock').click(); true`);
        await app.until(`!document.querySelector('.pkp-lock')`, 10_000);

        await app.run(`__pill.go({ project: ${J(item.project)}, screen: { kind: "outcome", id: ${J(item.outcome)}, item: ${J(item.id)} } })`);
        await app.until(`!!document.querySelector('.tk-target .exl-t')`, 25_000);
        await app.run(`document.querySelector('.tk-target').scrollIntoView({ block: 'center' }); true`);
        await pause(300);
        const badge = await app.run(`(() => { const b = document.querySelector('.tk-target'), r = b.getBoundingClientRect(); return { inside: r.left >= 0 && r.right <= innerWidth + 1, oneLineBadge: b.querySelector('.exl').getBoundingClientRect().height <= 24 }; })()`);
        assert.deepEqual(badge, { inside: true, oneLineBadge: true }, `${tag}: the badge`);
        clean(await app.run(CLEAN(TASK)), `${tag} task`);
        await app.shot(join(SHOTS, `07-task-target-${tag}.png`));
      }

    step("a Home thread in the Isolated VM, on a phone: its lock beside the model's chip, the one place the two share a row");
    assert.equal(cmd(app.hub, "reach.set", { target: { kind: "node_vm", node: studio.id }, reach: { projects: { kind: "all" }, threads: { kind: "all_outside" } } }).ok, true, "the VM reaches Home again");
    const intoVm = cmd(app.hub, "thread.set_target", { thread: homeThread.id, target: `vm:${studio.id}` });
    assert.equal(intoVm.ok, true, `the Home thread set to the VM: ${J(intoVm)}`);
    for (const { name: theme, mode } of MODES) {
      const v = VIEWS[2], tag = `${v.name}-${theme}`;
      await at(app, v, mode);
      await openThread(app, homeThread);
      await app.until(`!!document.querySelector('.comp .pkc-lock[data-locked=vm]') && !!document.querySelector('.comp .u-mp-chip')`, 20_000);
      await openComposer(app);
      await pause(300);
      await app.shot(join(SHOTS, `08-composer-locked-vm-beside-model-${tag}.png`));
      const { cut, ...rest } = await app.run(REST);
      assert.deepEqual(rest, { seen: true, ...EVEN(v) }, `${tag}: the lock beside the model's chip`);
      // A long name may end in an ellipsis here, never past the chip's edge: the chip's own name and its sheet say it whole.
      const row = await app.run(`(() => {
        const c = document.querySelector('.comp .pkc-lock'), n = c.querySelector('.u-mp-place-n'), m = document.querySelector('.comp .u-mp-chip'), a = m.getBoundingClientRect(), b = c.getBoundingClientRect();
        return { apart: a.right <= b.left || b.right <= a.left, inside: Math.min(a.left, b.left) >= 0 && Math.max(a.right, b.right) <= innerWidth, ends: getComputedStyle(n).textOverflow, whole: c.getAttribute('aria-label').includes('Studio server · Isolated VM'), shown: n.clientWidth, name: n.scrollWidth, model: m.textContent.trim() };
      })()`);
      step(`${tag}: ${row.shown} of the name's ${row.name}px shown beside ${row.model}${cut ? ", cut short" : ""}`);
      assert.deepEqual([row.apart, row.inside, row.ends, row.whole], [true, true, "ellipsis", true], `${tag}: ${J(row)}`);
    }
  } finally {
    await app.close();
    rmSync(dir, { recursive: true, force: true });
  }
});

/** The page's workspace row naming `node` as the hub's own machine, as a hub in a container with its own node says it. */
const LOCAL_NODE = (node) => `(() => {
  const subs = new Set();
  const note = (sub, what) => { if (what?.row?.kind === 'workspace') subs.add(sub); };
  const Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    constructor(...a) {
      super(...a);
      this.addEventListener('message', (ev) => {
        const d = ev.data;
        if (d?.op !== 'values' || !Array.isArray(d.values)) return;
        for (const v of d.values) if (subs.has(v.sub) && v.value && typeof v.value === 'object' && !Array.isArray(v.value)) v.value.local_node = ${J(node)};
      });
    }
    postMessage(m, ...rest) {
      if (m?.op === 'sub') note(m.sub, m.what);
      if (m?.op === 'subs') for (const x of m.subs ?? []) note(x.sub, x.what);
      return super.postMessage(m, ...rest);
    }
  };
})()`;

test("a contact on the hub's own machine, named by its container: their conversation is locked as Pill hub, Where it runs says Pill hub, and so does a task to run there; three screens, ink and paper", { skip: !live && "CHROME is not set", timeout: 600_000 }, async (t) => {
  mkdirSync(SHOTS, { recursive: true });
  const RAW = "box-node-04518fd945048e5b";
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const studio = rows(app.hub, "node").find((n) => n.name === "Studio server");
    assert.ok(studio, "the demo's Studio server");
    // Noor's conversation: set to a place on that machine (`place:`), which its lock says by the machine it lives on.
    // The hub writes where a contact's runs on the row with their first message, a little after its first turn.
    const noor = rows(app.hub, "contact").find((c) => c.name === "Noor");
    const talk = () => rows(app.hub, "thread").find((t) => t.origin?.kind === "channel" && t.origin.contact === noor?.id);
    assert.ok(await settle(() => talk()?.node === studio.id && /^place:/.test(talk()?.runs_at ?? ""), 60_000), `Noor's conversation lives there, set to a place: ${J(talk())}`);
    assert.equal(cmd(app.hub, "node.rename", { node: studio.id, name: RAW }).ok, true);
    // The hub names a machine's place after the machine, and renames it with it: Noor is set to that place.
    const own = rows(app.hub, "place").find((p) => p.node === studio.id);
    assert.equal(own?.name, RAW, "the machine's place is named by its container too");
    const place = own.id;
    const moved = cmd(app.hub, "assistant.contact.update", { contact: noor.id, runs_at: `place:${place}` });
    assert.equal(moved.ok, true, `Noor is set to run there: ${J(moved)}`);
    // A task no thread has claimed, to run at that place, alone in an outcome of its own: its row says where.
    const project = rows(app.hub, "project")[0].id;
    assert.equal(cmd(app.hub, "outcome.create", { project, title: "Move the nightly backup" }).ok, true);
    const outcome = rows(app.hub, "outcome").find((o) => o.title === "Move the nightly backup");
    const filed = cmd(app.hub, "item.file", { project, outcome: outcome.id, title: "Copy the backups over", place, auto_dispatch: false });
    assert.equal(filed.ok, true, `the task is filed: ${J(filed)}`);
    const task = rows(app.hub, "item").find((i) => i.title === "Copy the backups over");
    assert.equal(task?.place, place, "to run at that place");
    const CHOICE = `document.getElementById(${J(`place-${noor.id}-sel`)})`;
    const openNoor = async () => {
      await app.run(`__pill.go({ project: null, screen: { kind: "assistant", tab: "approved", sel: ${J(noor.id)} } })`);
      await app.until(`!!${CHOICE} && !${CHOICE}.disabled`, 25_000);
    };
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: LOCAL_NODE(studio.id) });
    // A blank page first: the app's own address again would only change its hash, and load nothing anew.
    await app.send("Page.navigate", { url: "about:blank" });
    for (const v of VIEWS)
      for (const { name: theme, mode } of MODES) {
        const tag = `${v.name}-${theme}`;
        await at(app, v, mode);
        await openThread(app, talk());
        await app.until(`!!document.querySelector('.comp .pkc-lock[data-locked=contact]')`, 20_000);
        await openComposer(app);
        // At rest first: on a phone the open sheet covers the composer.
        await pause(300);
        await app.shot(join(SHOTS, `08-composer-locked-contact-rest-${tag}.png`));
        assert.deepEqual(await app.run(REST), { seen: true, cut: false, ...EVEN(v) }, `${tag}: the chip at rest`);
        await app.run(`document.querySelector('.comp .pkc-lock').click(); true`);
        await app.until(`!!document.querySelector('.pkp-lock .pklk')`, 10_000);
        await pause(300);
        await app.shot(join(SHOTS, `08-composer-locked-contact-${tag}.png`));
        const said = await app.run(`(() => { const c = document.querySelector('.comp .pkc-lock'), r = c.getBoundingClientRect(); return { chip: c.textContent.trim(), label: c.getAttribute('aria-label'), rows: [...document.querySelectorAll('.pkp-lock .pklk dd')].map((d) => d.textContent.trim()), inside: r.left >= 0 && r.right <= innerWidth }; })()`);
        assert.deepEqual(said, { chip: "Pill hub", label: "Where it runs: Pill hub, locked. Set by the contact", rows: ["Pill hub", "Set by the contact"], inside: true }, tag);
        clean(await app.run(CLEAN(`document.querySelector('.pkp-lock')`)), `${tag} locked`);

        // Their page's Where it runs: the place they are set to, and every choice on that machine, by the same name.
        await openNoor();
        await app.run(`${CHOICE}.scrollIntoView({ block: 'center' }); true`);
        await pause(300);
        await app.shot(join(SHOTS, `09-contact-where-it-runs-${tag}.png`));
        const where = await app.run(`(() => {
          const s = ${CHOICE}, r = s.getBoundingClientRect(), say = (v) => [...s.options].find((o) => o.value === v)?.textContent ?? null;
          return { set: s.value, says: s.selectedOptions[0]?.textContent ?? null, machine: say(${J(`node:${studio.id}`)}), vm: say(${J(`vm:${studio.id}`)}), raw: document.querySelector('.asx [data-sec=place]').textContent.includes(${J(RAW)}), seen: s.checkVisibility({ visibilityProperty: true, opacityProperty: true }) && r.width > 0, inside: r.left >= 0 && r.right <= innerWidth };
        })()`);
        assert.deepEqual(where, { set: `place:${place}`, says: "Pill hub", machine: "Pill hub", vm: "Pill hub, Isolated VM", raw: false, seen: true, inside: true }, `${tag}: Where it runs`);
        clean(await app.run(CLEAN(`document.querySelector('.asx [data-sec=place]')`)), `${tag} Where it runs`);

        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "outcome", id: ${J(outcome.id)} } })`);
        // A task no one holds is under Queued, drawn folded: opened, as a person opens it.
        await app.until(`!!document.querySelector('#og-next-b')`, 25_000);
        await app.run(`(() => { const b = document.querySelector('#og-next-b'); if (b.getAttribute('aria-expanded') !== 'true') b.click(); return true; })()`);
        const ROW = `document.querySelector('[data-item=${J(task.id)}] .exl')`;
        await app.until(`!!${ROW}`, 25_000);
        const row = await app.run(`(() => { const e = ${ROW}; return { word: e.querySelector('.exl-t').textContent, tip: e.title, label: e.getAttribute('aria-label') }; })()`);
        assert.deepEqual(row, { word: "Local", tip: "Local (Pill hub)", label: "Local (Pill hub)" }, `${tag}: the task's row`);
      }

    // Set to the machine itself, and to its Isolated VM, as picked in that select: the closed select says each.
    await at(app, VIEWS[0], "ink");
    for (const [target, says] of [[`node:${studio.id}`, "Pill hub"], [`vm:${studio.id}`, "Pill hub, Isolated VM"]]) {
      await openNoor();
      await app.run(`(() => { const s = ${CHOICE}; s.value = ${J(target)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
      assert.ok(await settle(() => rows(app.hub, "contact").find((c) => c.id === noor.id)?.access?.runs_at === target), `${target}: ${J(rows(app.hub, "contact").find((c) => c.id === noor.id)?.access)}`);
      await app.until(`${CHOICE}?.value === ${J(target)} && ${CHOICE}.selectedOptions[0].textContent === ${J(says)}`, 15_000);
    }
  } finally {
    await app.close();
  }
});
