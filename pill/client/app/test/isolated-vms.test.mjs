// Settings, Isolated VMs (wiki design/isolated-vms-settings) against a real hub: one machine opens on its own settings
// (the presets and what they may take of the machine, the exact limits folded behind them, sleep, the network, who may
// use them, the VMs up now and the default for new threads); more machines on an overview, each with its page; none, on
// the way to add one. A machine asked for more than it can give, one that is offline, off, too small or cannot run any
// says so in the same words on its page, the overview, Places' row and the list of settings. A write the hub refuses goes
// back and is said once. At every size no page scrolls sideways and every target is a finger's.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { endCatchUp, holdCatchUp, rowDrawn } from "./catch-up-hold.mjs";
import { cmd, rows } from "./deliverables-seed.mjs";
import { machine, nodeOf, only, open, settle, show, vm } from "./isolated-vms-world.mjs";
import { REFUSED, refuseAll } from "./settings-refusal-world.mjs";

const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const ws = (hub) => rows(hub, "workspace")[0] ?? {};
const PAGE = `document.querySelector('.us-page:not(.us-root)')`;
const TITLE = `(${PAGE}?.querySelector('#us-t')?.textContent.trim() ?? '')`;
const SEC = (name) => `${PAGE}?.querySelector('section[data-sec-name=${J(name)}]')`;
const ROW = (name) => `[...(${PAGE}?.querySelectorAll('.us-row') ?? [])].find((r) => r.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
const SWITCH = (name) => `${ROW(name)}?.querySelector('[role=switch]')`;
const LINE = (name) => `(${ROW(name)}?.querySelector('.us-row-s')?.textContent ?? '')`;
const VALUE = (name) => `(${ROW(name)}?.querySelector('select')?.selectedOptions[0]?.textContent ?? '')`;
const OPTIONS = (name) => `[...(${ROW(name)}?.querySelectorAll('option') ?? [])].map((o) => o.textContent)`;
const FACTS = (row) => `[...(${row}?.querySelectorAll('.ivm-facts > span') ?? [])].map((s) => (s.classList.contains('fault') ? '!' : '') + s.textContent)`;
const TIERS = `[...(${PAGE}?.querySelectorAll('.ivm-seg [role=radio]') ?? [])].map((b) => (b.getAttribute('aria-checked') === 'true' ? '*' : '') + b.textContent)`;
const METERS = `[...(${PAGE}?.querySelectorAll('.ivm-use > div') ?? [])].map((d) => [d.querySelector('dt').textContent, d.querySelector('dd').textContent, d.querySelectorAll('.ivm-bar > span:not([data-rest])').length])`;
const FOLDED = `${ROW("Custom limits")}?.getAttribute('aria-expanded') === 'false'`;
const DIALOG = `document.querySelector('.pcf')`;
const TOASTS = `(document.querySelector('.u-toasts')?.textContent ?? '')`;
const LEAKS = `(() => { const r = ${PAGE}; return [r.textContent, ...[...r.querySelectorAll('option')].map((o) => o.textContent)].filter((t) => /\\u00b7|\\u2014|\\b(vm|node|sandbox):|nod_|node\\.vm_/.test(t)).map((t) => t.slice(0, 160)); })()`;

const click = (app, sel) => app.run(`(${sel}.click(), true)`);
/** No row of the page still waits on what it sent: one that does takes no other choice (K21). */
const idle = (app) => app.until(`!${PAGE}?.querySelector('.us-rows [aria-busy="true"]')`);
const pick = async (app, name, value) => (await idle(app), app.run(`(() => { const s = ${ROW(name)}.querySelector('select'); s.value = ${J(value)}; s.dispatchEvent(new Event('change', { bubbles: true })); return s.value; })()`));
const flip = async (app, name) => (await idle(app), click(app, SWITCH(name)));
const tier = async (app, name) => (await idle(app), click(app, `[...${PAGE}.querySelectorAll('.ivm-seg [role=radio]')].find((b) => b.textContent === ${J(name)})`));
const press = (app, words, root) => click(app, `[...${root}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${J(words)})`);
const says = (app, expr, want, what = "") => app.until(`JSON.stringify(${expr}) === ${J(J(want))}`).catch(async () => assert.deepEqual(await app.run(expr), want, what));
/** The commands the page sends from now on, by name and arguments. */
const listen = (app) => app.run(`(() => { const c = __pill.the(), first = !window.__sent; window.__sent = []; if (!first) return true; const send = c.send.bind(c); c.send = (name, args, ...rest) => (window.__sent.push([name, args]), send(name, args, ...rest)); return true; })()`);

test("one machine: the area is its settings, each write one command, held by the hub", { timeout: 300_000 }, async (t) => {
  const was = process.env.PILL_HUB_TAILSCALE_URL;
  process.env.PILL_HUB_TAILSCALE_URL = "https://test.tailnet.ts.net";
  const app = await openApp({ signal: t.signal, hover: true });
  try {
    const studio = rows(app.hub, "node").find((n) => n.name === "Studio server");
    assert.ok(await settle(() => nodeOf(app.hub, studio.id).microvm?.available === true && !!nodeOf(app.hub, studio.id).capacity, 20_000), "the Studio server said what it has");
    only(app.hub, [studio.id]);
    const held = () => nodeOf(app.hub, studio.id).vm ?? {};
    await show(app, { width: 1440, height: 900 });

    step("untouched: Light, its limits folded away, what it may take of 32 GB and 10 CPUs");
    await open(app, "isolated-vms");
    assert.equal(await app.run(TITLE), "Isolated VMs");
    assert.equal(await app.run(`${PAGE}.querySelector('.us-lead').textContent`), "A small computer inside yours for each thread. It sees the project's folder, not your other files.");
    await says(app, `[...${PAGE}.querySelectorAll('section.us-sec')].map((s) => s.dataset.secName)`, ["Workload", "Network", "Who can use these VMs", "Active VMs"]);
    assert.equal(await app.run(LINE("Isolated VMs")), "Studio server");
    assert.deepEqual(await app.run(`(() => { const h = ${SEC("Active VMs")}.querySelector('h2'), l = h.querySelector('.us-lc'); return [h.textContent, getComputedStyle(h).textTransform, l.textContent, getComputedStyle(l).textTransform]; })()`), ["Active VMs", "uppercase", "s", "none"], "capitals that keep VMs a word");
    await says(app, TIERS, ["*Light", "Balanced", "Heavy"]);
    await says(app, METERS, [["Memory", "Up to 4 of 32 GB", 2], ["CPUs", "Up to 4 of 10", 2]]);
    assert.equal(await app.run(FOLDED), true);
    assert.deepEqual(await app.run(FACTS(ROW("Custom limits"))), ["2 VMs", "2 GB, 2 CPUs each"]);
    assert.equal(await app.run(`!!${ROW("VMs at once")}`), false);
    await says(app, `[...${SEC("Active VMs")}.querySelectorAll('li')].map((l) => [l.querySelector('.us-row-n').textContent, l.querySelector('.us-row-v').textContent])`, [["Proxy client address", "Working"], ["Usage rollups", "Idle"]]);
    assert.deepEqual(await app.run(LEAKS), []);

    step("a preset is one command with all three caps");
    await listen(app);
    await tier(app, "Heavy");
    await says(app, TIERS, ["Light", "Balanced", "*Heavy"]);
    await says(app, METERS, [["Memory", "Up to 24 of 32 GB", 3], ["CPUs", "Up to 6 of 10", 3]]);
    assert.ok(await settle(() => held().max_vms === 3 && held().memory_mb === 8192 && held().cpus === 2), J(held()));
    assert.deepEqual(await app.run(`window.__sent.map(([n, a]) => [n, Object.keys(a).sort()])`), [["node.vm_configure", ["cpus", "max_vms", "memory_mb", "node"]]]);

    step("two presets pressed at once: both sent, the second wins, and nothing drawn goes back");
    await idle(app);
    await app.run(`(() => {
      window.__sent.length = 0;
      const seen = (window.__tiers = []);
      const at = (t) => [...${PAGE}.querySelectorAll('.ivm-seg [role=radio]')].find((b) => b.textContent === t);
      at('Light').click();
      at('Balanced').click();
      const look = () => { const now = ${PAGE}?.querySelector('.ivm-seg [aria-checked=true]')?.textContent ?? 'none'; if (now !== seen.at(-1)) seen.push(now); if (window.__tiers === seen) requestAnimationFrame(look); };
      requestAnimationFrame(look);
      return true;
    })()`);
    assert.ok(await settle(() => held().memory_mb === 4096 && held().max_vms === 2), J(held()));
    await new Promise((r) => setTimeout(r, 600));
    assert.deepEqual(await app.run(`window.__sent.map(([, a]) => [a.max_vms, a.memory_mb, a.cpus])`), [[2, 2048, 2], [2, 4096, 2]], "in the order pressed");
    assert.deepEqual(await app.run(`window.__tiers.splice(0)`), ["Balanced"], "only the last one pressed was ever drawn");
    await app.run(`(window.__tiers = null, true)`);
    await says(app, TIERS, ["Light", "*Balanced", "Heavy"]);
    await tier(app, "Heavy");
    await says(app, TIERS, ["Light", "Balanced", "*Heavy"]);

    step("custom limits: an edit leaves the presets, one that lands on a preset folds nothing");
    await click(app, ROW("Custom limits"));
    await app.until(`!!${ROW("VMs at once")}`);
    assert.deepEqual(await app.run(FACTS(ROW("Custom limits"))), [], "open, its summary is gone");
    const top = `Math.round(${PAGE}.querySelector('.ivm-seg').getBoundingClientRect().top * 10) / 10`;
    const stands = await app.run(top);
    await pick(app, "VMs at once", "1");
    await says(app, TIERS, ["Light", "Balanced", "Heavy"]);
    assert.equal(await app.run(`${SEC("Workload")}.querySelector('.us-sec-note .u-chip')?.textContent`), "Custom");
    assert.equal(await app.run(top), stands, "the presets stand still as Custom comes");
    await pick(app, "VMs at once", "3");
    await says(app, TIERS, ["Light", "Balanced", "*Heavy"]);
    assert.equal(await app.run(FOLDED), false, "the row being used is still there");
    assert.equal(await app.run(`!!${SEC("Workload")}.querySelector('.u-chip')`), false);

    step("sleep, and the network: no Off to choose, the local network, Tailscale beside it");
    await pick(app, "Sleep when idle", "15");
    assert.ok(await settle(() => held().idle_sleep_ms === 900_000), J(held()));
    assert.deepEqual(await app.run(OPTIONS("Sleep when idle")), ["After 2 min", "After 5 min", "After 15 min", "After 30 min"]);
    assert.deepEqual(await app.run(OPTIONS("Network access")), ["Internet only", "Internet & local network"]);
    assert.equal(await app.run(VALUE("Network access")), "Internet & local network");
    await app.until(`!!${SWITCH("Tailscale network")}`);
    await flip(app, "Tailscale network");
    assert.ok(await settle(() => held().network?.tailnet === true && held().network?.lan === true), J(held()));
    await pick(app, "Network access", "internet");
    assert.ok(await settle(() => held().network?.lan === false && held().network?.tailnet === true && held().network?.on === true), J(held()));

    step("two network changes at once: the second is built on the first, not on the row as it was");
    await idle(app);
    await app.run(`(() => { ${SWITCH("Tailscale network")}.click(); const s = ${ROW("Network access")}.querySelector('select'); s.value = 'lan'; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    assert.ok(await settle(() => held().network?.lan === true && held().network?.tailnet === false), J(held()));
    await app.until(`${SWITCH("Tailscale network")}.getAttribute('aria-checked') === 'false' && ${VALUE("Network access")} === 'Internet & local network'`);

    step("set to off some other way: shown, warned of, and left by any choice");
    cmd(app.hub, "node.vm_configure", { node: studio.id, network: { on: false, lan: true, tailnet: false } });
    await app.until(`${VALUE("Network access")} === 'Off'`);
    assert.equal(await app.run(`${SEC("Network")}.querySelector('[role=alert]')?.textContent.trim()`), "Runs in these VMs fail without internet access.");
    assert.equal(await app.run(`!!${ROW("Tailscale network")} || !!${ROW("Use Isolated VMs by default")}`), false);
    await pick(app, "Network access", "lan");
    assert.ok(await settle(() => held().network?.on === true && held().network?.lan === true), J(held()));
    await says(app, OPTIONS("Network access"), ["Internet only", "Internet & local network"]);
    assert.equal(await app.run(`!!${SEC("Network")}.querySelector('[role=alert]')`), false);

    step("the default for new threads, and the one it replaced put back");
    cmd(app.hub, "workspace.set_target", { target: `node:${studio.id}` });
    await app.until(`${LINE("Use Isolated VMs by default")} === 'Current default: Studio server, no VM'`, 15_000);
    await flip(app, "Use Isolated VMs by default");
    assert.ok(await settle(() => ws(app.hub).default_target === `vm:${studio.id}`), J(ws(app.hub).default_target));
    await app.until(`/Default changed/.test(${TOASTS}) && /Was Studio server, no VM/.test(${TOASTS})`);
    await click(app, `[...document.querySelectorAll('.u-toasts .u-toast-a')].find((b) => /Undo/.test(b.textContent))`);
    assert.ok(await settle(() => ws(app.hub).default_target === `node:${studio.id}`), J(ws(app.hub).default_target));
    await app.until(`${SWITCH("Use Isolated VMs by default")}.getAttribute('aria-checked') === 'false'`);
    await flip(app, "Use Isolated VMs by default");
    await app.until(`${SWITCH("Use Isolated VMs by default")}.getAttribute('aria-checked') === 'true' && ${LINE("Use Isolated VMs by default")} === ''`);

    step("who can use them: as the machine, until set apart");
    assert.deepEqual(await app.run(OPTIONS("Access")), ["Same as this machine", "Personal & Home only", "Custom"]);
    await pick(app, "Access", "home");
    assert.ok(await settle(() => !!nodeOf(app.hub, studio.id).vm_reach), "a reach of its own");
    await pick(app, "Access", "inherit");
    assert.ok(await settle(() => !nodeOf(app.hub, studio.id).vm_reach), "the machine's again");

    step("Stop says what stays and what goes; one with a command running, that it is cut off");
    await idle(app);
    await click(app, `${PAGE}.querySelector('[aria-label="Stop Usage rollups"]')`);
    await app.until(`!!${DIALOG}`);
    assert.equal(await app.run(`${DIALOG}.querySelector('h2').textContent`), "Stop the VM for Usage rollups?");
    assert.equal(await app.run(`${DIALOG}.querySelector('p').textContent.trim()`), "The thread and its project files stay. Tools and files only in the VM are removed. The next message starts a new VM.");
    await press(app, "Cancel", DIALOG);
    await app.until(`!${DIALOG}`);
    await click(app, `${PAGE}.querySelector('[aria-label="Stop Proxy client address"]')`);
    await app.until(`!!${DIALOG}`);
    assert.match(await app.run(`${DIALOG}.querySelector('p').textContent.trim()`), /^What it's running now is cut off\. The thread/);
    await press(app, "Stop", DIALOG);
    await app.until(`!${DIALOG} && ${SEC("Active VMs")}.querySelectorAll('li').length === 1`);

    step("turned off with one up: asked first, naming it; then only the switch and who can use them");
    await flip(app, "Isolated VMs");
    await app.until(`!!${DIALOG}`);
    assert.equal(await app.run(`${DIALOG}.querySelector('h2').textContent`), "Turn off Isolated VMs on Studio server?");
    assert.equal(await app.run(`${DIALOG}.querySelector('p').textContent.trim()`), "These VMs stop now. Threads and project files stay. Tools and files only in the VMs are removed. New runs fail until you choose another place.");
    assert.deepEqual(await app.run(`[...${DIALOG}.querySelectorAll('.pcl li')].map((l) => l.textContent.trim())`), ["Usage rollups"]);
    assert.notEqual(held().enabled, false, "nothing changed while it asks");
    await press(app, "Turn off", DIALOG);
    await app.until(`!${DIALOG} && ${SWITCH("Isolated VMs")}.getAttribute('aria-checked') === 'false'`);
    await says(app, `[...${PAGE}.querySelectorAll('section.us-sec')].map((s) => s.dataset.secName)`, ["Who can use these VMs"]);
    assert.equal(await app.run(`${PAGE}.querySelector('[data-vm] [role=status]')?.textContent.trim()`), "New runs fail while Isolated VMs are off.");
    assert.equal(await app.run(`${PAGE}.querySelector('[data-vm] [role=status]').classList.contains('fault')`), true);
    assert.equal(await app.run(`document.querySelector('.us-side [aria-label^="Isolated VMs"]')?.getAttribute('aria-label')`), "Isolated VMs, New runs fail");
    await flip(app, "Use Isolated VMs by default");
    assert.ok(await settle(() => !ws(app.hub).default_target), "a default that cannot run can be let go");
    await app.until(`!${ROW("Use Isolated VMs by default")}`);

    step("on again at once, as it was");
    await flip(app, "Isolated VMs");
    await says(app, TIERS, ["Light", "Balanced", "*Heavy"]);

    step("a preset the hub refuses goes back, said once");
    await app.run(refuseAll);
    await tier(app, "Light");
    await app.until(`${TOASTS}.includes(${J(REFUSED)})`);
    await says(app, TIERS, ["Light", "Balanced", "*Heavy"]);
    await says(app, METERS, [["Memory", "Up to 24 of 32 GB", 3], ["CPUs", "Up to 6 of 10", 3]]);

    step("the presets take the keyboard: one stop, the arrows between them");
    await show(app, { width: 1440, height: 900 });
    await open(app, "isolated-vms");
    assert.equal(await app.run(`[...${PAGE}.querySelectorAll('.ivm-seg [role=radio]')].filter((b) => b.tabIndex === 0).length`), 1);

    step("Places leads here from the machine's page, saying the same");
    await open(app, "places", studio.id);
    await app.until(`!!${ROW("Isolated VMs")}?.querySelector('.ivm-facts')`);
    assert.deepEqual(await app.run(FACTS(ROW("Isolated VMs"))), ["On", "Heavy"]);
    assert.equal(await app.run(`${ROW("Isolated VMs")}.getAttribute('aria-label')`), "Isolated VMs, On, Heavy");
    await click(app, ROW("Isolated VMs"));
    await app.until(`location.hash === '#/settings/isolated-vms' && ${TITLE} === 'Isolated VMs'`);
    // Its own address draws the same page.
    await open(app, "isolated-vms", studio.id);
    assert.equal(await app.run(TITLE), "Studio server");
    assert.equal(await app.run(`!!${ROW("Use Isolated VMs by default")}`), true);
  } finally {
    if (was === undefined) delete process.env.PILL_HUB_TAILSCALE_URL;
    else process.env.PILL_HUB_TAILSCALE_URL = was;
    await app.close();
  }
});

test("more machines: the overview, each one's page, and what waits on the member said the same everywhere", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ signal: t.signal, hover: true });
  const made = [];
  try {
    const add = async (...a) => (made.push(await machine(app.hub, ...a)), made.at(-1));
    const over = await add("Old laptop", { gb: 16, cpus: 8, caps: { max_vms: 5, memory_mb: 4096, cpus: 4 }, vms: [vm("Release notes")] });
    const mini = await add("Old mini", { gb: 5940 / 1024, cpus: 4 });
    const spare = await add("Spare laptop", { gb: 16, cpus: 8, caps: { max_vms: 5, memory_mb: 4096, cpus: 4, enabled: false } });
    const lost = await add("Lost laptop", { gb: 16, cpus: 8, caps: { max_vms: 5, memory_mb: 4096, cpus: 4 } });
    lost.leave();
    const small = await add("Tiny box", { gb: 4, cpus: 4 });
    const away = await add("Travel laptop", { gb: 32, cpus: 12, vms: [vm("Old errand")] });
    away.leave();
    const studio = rows(app.hub, "node").find((n) => n.name === "Studio server");
    const home = rows(app.hub, "node").find((n) => n.name === "Home server");
    await show(app, { width: 1440, height: 900 });

    step("the overview: the default, every machine in its words, every VM up with its machine");
    await open(app, "isolated-vms");
    const M = (id) => `${PAGE}.querySelector('li[data-machine=${J(id)}]')`;
    await says(app, FACTS(M(studio.id)), ["On", "Light", "2 active"]);
    await says(app, FACTS(M(over.id)), ["!Over limit"]);
    await says(app, FACTS(M(small.id)), ["Not enough memory"]);
    await says(app, FACTS(M(mini.id)), ["On", "Balanced"], "under 6 GB, untouched: started on memory it has");
    await says(app, FACTS(M(spare.id)), ["Off"]);
    await says(app, FACTS(M(lost.id)), ["Offline"], "over its limit, but it cannot be told until it is back");
    assert.equal(await app.run(`getComputedStyle(${M(studio.id)}.querySelector('.ivm-facts > span'), '::after').content`), '","', "as the list of settings says it");
    await says(app, FACTS(M(away.id)), ["Offline"]);
    await says(app, FACTS(M(home.id)), ["Offline"]);
    assert.deepEqual(await app.run(OPTIONS("Use Isolated VMs by default")), ["Off", "Lost laptop", "Old laptop", "Old mini", "Studio server", "Travel laptop"], "the machines that can run one, by name, one offline too");
    const live = await app.run(`[...${SEC("Active VMs")}.querySelectorAll('li')].map((l) => [l.querySelector('.us-row-n').textContent, l.querySelector('.us-row-s').textContent])`);
    assert.deepEqual(live.sort(), [["Proxy client address", "Studio server"], ["Release notes", "Old laptop"], ["Usage rollups", "Studio server"]], "none of a machine that is offline");
    assert.equal(await app.run(`document.querySelector('.us-side [aria-label^="Isolated VMs"]')?.getAttribute('aria-label')`), "Isolated VMs, Over limit");
    assert.deepEqual(await app.run(LEAKS), []);

    step("the default moves between machines, and off");
    await pick(app, "Use Isolated VMs by default", `vm:${studio.id}`);
    assert.ok(await settle(() => ws(app.hub).default_target === `vm:${studio.id}`));
    await app.until(`${VALUE("Use Isolated VMs by default")} === 'Studio server'`);
    cmd(app.hub, "node.vm_configure", { node: studio.id, enabled: false });
    await says(app, FACTS(M(studio.id)), ["Off", "!New runs fail"]);
    assert.equal(await app.run(VALUE("Use Isolated VMs by default")), "Studio server", "kept, though it cannot run now");
    await app.until(`document.querySelector('.us-side [aria-label^="Isolated VMs"]')?.getAttribute('aria-label') === 'Isolated VMs, 2 need attention'`);
    cmd(app.hub, "node.vm_configure", { node: studio.id, enabled: true });

    step("a default that is offline and off: said in the fault colour on its row, and counted");
    await pick(app, "Use Isolated VMs by default", `vm:${away.id}`);
    assert.ok(await settle(() => ws(app.hub).default_target === `vm:${away.id}`));
    await app.until(`document.querySelector('.us-side [aria-label^="Isolated VMs"]')?.getAttribute('aria-label') === 'Isolated VMs, Over limit'`);
    await says(app, FACTS(M(away.id)), ["Offline"], "offline alone breaks nothing: it runs once it is back");
    cmd(app.hub, "node.vm_configure", { node: away.id, enabled: false });
    await says(app, FACTS(M(away.id)), ["Offline", "!New runs fail"]);
    await app.until(`document.querySelector('.us-side [aria-label^="Isolated VMs"]')?.getAttribute('aria-label') === 'Isolated VMs, 2 need attention'`);
    cmd(app.hub, "node.vm_configure", { node: away.id, enabled: true });
    await says(app, FACTS(M(away.id)), ["Offline"]);
    await pick(app, "Use Isolated VMs by default", "");
    assert.ok(await settle(() => !ws(app.hub).default_target));

    step("a question about a VM that ends by itself goes with it, and does not come back with it");
    await click(app, `${PAGE}.querySelector('[aria-label="Stop Release notes"]')`);
    await app.until(`!!${DIALOG}`);
    over.says([]);
    await app.until(`!${DIALOG} && !${PAGE}.querySelector('[aria-label="Stop Release notes"]')`);
    over.says([vm("Release notes")]);
    await app.until(`!!${PAGE}.querySelector('[aria-label="Stop Release notes"]')`);
    await new Promise((r) => setTimeout(r, 400));
    assert.equal(await app.run(`!!${DIALOG}`), false);

    step("over its limit: what it needs, what the machine can give, and one press that fits it");
    await click(app, `${M(over.id)}.querySelector('button')`);
    await app.until(`${TITLE} === 'Old laptop' && !!${PAGE}.querySelector('.ivm-over')`);
    assert.equal(await app.run(`!!${PAGE}.querySelector('.us-lead') || !!${ROW("Use Isolated VMs by default")}`), false, "said on the overview");
    assert.equal(await app.run(`${PAGE}.querySelector('.ivm-over [role=alert]').textContent.replaceAll('\\u00a0', ' ')`), "VMs can use up to 12 GB and 7 CPUs. This machine keeps the rest.");
    assert.deepEqual(await app.run(`[...${PAGE}.querySelectorAll('.ivm-use dd')].map((d) => d.classList.contains('fault'))`), [true, true]);
    assert.equal(await app.run(FOLDED), false, "its limits are open");
    await listen(app);
    await press(app, "Fit to this machine", PAGE);
    await app.until(`!${PAGE}.querySelector('.ivm-over')`);
    assert.ok(await settle(() => nodeOf(app.hub, over.id).vm?.max_vms === 1 && nodeOf(app.hub, over.id).vm?.memory_mb === 4096), J(nodeOf(app.hub, over.id).vm));
    assert.equal(await app.run(`window.__sent.length`), 1);

    step("left off with limits it cannot give: turned on again with ones it can, in one command");
    await open(app, "isolated-vms", spare.id);
    await listen(app);
    await flip(app, "Isolated VMs");
    assert.ok(await settle(() => nodeOf(app.hub, spare.id).vm?.enabled === true), J(nodeOf(app.hub, spare.id).vm));
    assert.deepEqual([nodeOf(app.hub, spare.id).vm.max_vms, nodeOf(app.hub, spare.id).vm.memory_mb, nodeOf(app.hub, spare.id).vm.cpus], [1, 4096, 4]);
    assert.deepEqual(await app.run(`window.__sent`), [["node.vm_configure", { node: spare.id, enabled: true, max_vms: 1, memory_mb: 4096, cpus: 4 }]]);
    await app.until(`!!${SEC("Workload")} && !${PAGE}.querySelector('.ivm-over')`);

    step("too small, or unable: the reason, a switch that cannot be turned on, nothing else to set");
    await open(app, "isolated-vms", small.id);
    assert.equal(await app.run(LINE("Isolated VMs")), "This machine has 4 GB of memory. Isolated VMs need at least 4.5 GB.");
    const OFF_FOR_GOOD = `(() => { const s = ${SWITCH("Isolated VMs")}; return s.getAttribute('aria-checked') === 'false' && (s.disabled || s.getAttribute('aria-disabled') === 'true' || s.hasAttribute('data-disabled')); })()`;
    const NOTHING_ELSE = `!${PAGE}.querySelector('section.us-sec')`;
    assert.equal(await app.run(OFF_FOR_GOOD), true);
    assert.equal(await app.run(NOTHING_ELSE), true);
    await open(app, "isolated-vms", home.id);
    assert.equal(await app.run(NOTHING_ELSE), true);
    assert.equal(await app.run(LINE("Isolated VMs")), "This machine does not offer hardware virtualization");
    assert.equal(await app.run(OFF_FOR_GOOD), true);

    step("offline: still set, taken once it is back");
    await open(app, "isolated-vms", away.id);
    await says(app, TIERS, ["*Light", "Balanced", "Heavy"]);
    assert.equal(await app.run(`${SEC("Workload")}.querySelector('.us-sec-note')?.textContent.trim()`), "Applies when online");
    assert.equal(await app.run(`!!${SEC("Active VMs")}`), false);
    await tier(app, "Balanced");
    assert.ok(await settle(() => nodeOf(app.hub, away.id).vm?.memory_mb === 4096), J(nodeOf(app.hub, away.id).vm));

    // Over its limit it still says so there, and takes the fit.
    await open(app, "isolated-vms", lost.id);
    await app.until(`!!${PAGE}.querySelector('.ivm-over button')`);
    assert.equal(await app.run(`${SEC("Workload")}.querySelector('.us-sec-note')?.innerText.replace(/\\s+/g, ' ').trim()`), "Custom Applies when online");

    step("an address that names no machine");
    await open(app, "isolated-vms", "nod_01JDAS00000000000000000009");
    assert.equal(await app.run(TITLE), "Not found");

    step("search finds each machine by what its page sets");
    await open(app, "isolated-vms");
    await app.run(`(() => { const i = document.querySelector('.us-side input'); i.value = 'memory'; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
    const found = `[...document.querySelectorAll('.us-side .us-side-g')].filter((g) => g.querySelector('h3')?.textContent === 'Isolated VMs').flatMap((g) => [...g.querySelectorAll('.us-side-row:not(.us-side-more)')].map((b) => b.textContent.trim()))`;
    await app.until(`${found}.length > 0`);
    await app.run(`(document.querySelector('.us-side .us-side-more')?.click(), true)`);
    await app.until(`!document.querySelector('.us-side .us-side-more')`);
    assert.deepEqual((await app.run(found)).sort(), rows(app.hub, "node").filter((n) => !n.revoked && !n.sandbox).map((n) => n.name).sort());
    await click(app, `[...document.querySelectorAll('.us-side .us-side-row')].find((b) => b.textContent.trim() === 'Old laptop')`);
    await app.until(`location.hash === ${J(`#/settings/isolated-vms/${over.id}`)} && ${TITLE} === 'Old laptop'`);

    step("none left: the way to add one");
    only(app.hub);
    await open(app, "isolated-vms");
    await app.until(`${PAGE}.querySelector('.us-none')?.textContent.trim() === 'No machines yet'`, 15_000);
    const apart = await app.run(`(() => { const [a, b] = ['.us-lead', '.us-none'].map((s) => { const g = document.createRange(); g.selectNodeContents(${PAGE}.querySelector(s)); return g.getBoundingClientRect(); }); return Math.round(b.top - a.bottom); })()`);
    assert.ok(apart >= 16, `"No machines yet" stands ${apart} under the page's own sentence`);
    await press(app, "Add machine", PAGE);
    await app.until(`location.hash === '#/settings/places/add'`);
  } finally {
    for (const m of made) m.leave();
    await app.close();
  }
});

test("a page open as a machine is added stays, with what is open on it: the only machine's, one of several's, and the overview", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ signal: t.signal, hover: true });
  const made = [];
  try {
    const studio = rows(app.hub, "node").find((n) => n.name === "Studio server");
    assert.ok(await settle(() => nodeOf(app.hub, studio.id).microvm?.available === true && !!nodeOf(app.hub, studio.id).capacity, 20_000), "the Studio server said what it has");
    only(app.hub, [studio.id]);
    await show(app, { width: 1440, height: 900 });
    // Watched, not only looked at after: a page put away and drawn again would be back by then.
    const watch = (el) => app.run(`(() => { const el = ${el}; window.__watch?.disconnect(); window.__gone = window.__blank = 0; (window.__watch = new MutationObserver(() => { if (!el.isConnected) window.__gone++; if (document.querySelector('.us-page .ivm > .u-sk')) window.__blank++; })).observe(document.body, { subtree: true, childList: true }); return !!el; })()`);
    const seen = (key) => app.run(`window.${key}`);
    const MACHINE = `${PAGE}.querySelector('[data-vm=${J(studio.id)}]')`;
    const M = (id) => `${PAGE}?.querySelector('li[data-machine=${J(id)}]')`;
    const unfold = async () => {
      await click(app, ROW("Custom limits"));
      await app.until(`!!${ROW("VMs at once")}`);
    };

    step("the only machine's settings give way to the overview, with no blank between");
    await open(app, "isolated-vms");
    await unfold();
    assert.equal(await watch(MACHINE), true);
    made.push(await machine(app.hub, "Old laptop", { gb: 16, cpus: 8 }));
    await app.until(`!!${M(studio.id)} && !!${M(made[0].id)}`);
    assert.equal(await seen("__blank"), 0);

    step("a machine's own page, its limits unfolded");
    await open(app, "isolated-vms", studio.id);
    await unfold();
    assert.equal(await watch(MACHINE), true);
    made.push(await machine(app.hub, "Spare laptop", { gb: 16, cpus: 8 }));
    await rowDrawn(app, "node", made[1].id);
    assert.deepEqual([await seen("__gone"), await seen("__blank")], [0, 0], "never drawn again");
    assert.equal(await app.run(`!!${ROW("VMs at once")}`), true, "its limits as they were left");

    step("the overview takes the new machine in place");
    await open(app, "isolated-vms");
    assert.equal(await watch(M(studio.id)), true);
    made.push(await machine(app.hub, "Travel laptop", { gb: 16, cpus: 8 }));
    await app.until(`!!${M(made[2].id)}`);
    assert.deepEqual([await seen("__gone"), await seen("__blank")], [0, 0], "never drawn again");
  } finally {
    for (const m of made) m.leave();
    await app.close();
  }
});

test("a machine paired while the line was down never takes the only one's page before the catch-up ends", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ signal: t.signal, hover: true });
  let laptop;
  try {
    const studio = rows(app.hub, "node").find((n) => n.name === "Studio server");
    assert.ok(await settle(() => nodeOf(app.hub, studio.id).microvm?.available === true && !!nodeOf(app.hub, studio.id).capacity, 20_000), "the Studio server said what it has");
    only(app.hub, [studio.id]);
    await show(app, { width: 1440, height: 900 });
    await open(app, "isolated-vms");
    await click(app, ROW("Custom limits"));
    await app.until(`!!${ROW("VMs at once")}`);
    const DRAWN = `[...${PAGE}.querySelectorAll('[data-vm]')].map((e) => e.dataset.vm)`;
    assert.deepEqual(await app.run(DRAWN), [studio.id]);

    step("still catching up, one whose name comes first already in: the page is the same machine's, as it was left");
    await holdCatchUp(app);
    laptop = await machine(app.hub, "Old laptop", { gb: 16, cpus: 8 });
    await rowDrawn(app, "node", laptop.id);
    assert.deepEqual(await app.run(DRAWN), [studio.id], "whose settings are drawn");
    assert.equal(await app.run(LINE("Isolated VMs")), "Studio server");
    assert.equal(await app.run(`!!${ROW("VMs at once")}`), true, "its limits as they were left");

    step("caught up: the overview, with both");
    await endCatchUp(app);
    await app.until([studio.id, laptop.id].map((id) => `!!${PAGE}?.querySelector('li[data-machine=${J(id)}]')`).join(" && "));
    assert.deepEqual(await app.run(DRAWN), []);
  } finally {
    laptop?.leave();
    await app.close();
  }
});

test("a phone and a tablet: every target a finger's, nothing past the edge, the longest words whole", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ signal: t.signal });
  const made = [];
  try {
    const long = await machine(app.hub, "Workshop build server on the second floor", { gb: 512, cpus: 128, caps: { max_vms: 16, memory_mb: 16384, cpus: 4 }, vms: [vm("Reconcile the quarterly billing export with every regional ledger"), vm("Nightly index", "sleeping")] });
    made.push(long);
    const over = await machine(app.hub, "Old laptop", { gb: 16, cpus: 8, caps: { max_vms: 5, memory_mb: 4096, cpus: 4 } });
    made.push(over);
    const SMALL = `[...${PAGE}.querySelectorAll('button, [role=radio], [role=switch], select')].filter((e) => e.getClientRects().length).map((e) => { const r = (e.closest('.us-pick, .us-tog') ?? e).getBoundingClientRect(); const after = getComputedStyle(e, '::before'); return [e.getAttribute('aria-label') || e.textContent.trim().slice(0, 40), Math.max(r.height, parseFloat(after.height) || 0)]; }).filter(([n, h]) => h + 0.5 < 44)`;
    // What a row cuts short with an ellipsis (a long machine's name in Access) is inside its box, not past the edge.
    const PAST = `[...${PAGE}.querySelectorAll('.u-body *')].filter((e) => e.getClientRects().length && !e.closest('.sr') && !e.parentElement.closest('.us-row-v') && getComputedStyle(e).opacity !== '0' && (e.getBoundingClientRect().right > innerWidth + 1 || e.getBoundingClientRect().left < -1)).slice(0, 4).map((e) => e.tagName + '.' + e.className)`;
    for (const [name, width, height] of [["phone", 390, 844], ["tablet", 834, 1194]])
      for (const rtl of [false, true]) {
        await show(app, { width, height, finger: true, rtl });
        const tops = [];
        for (const path of [[], [long.id], [over.id]]) {
          await open(app, "isolated-vms", ...path);
          const at = `${name}${rtl ? " rtl" : ""} ${path[0] === long.id ? "longest" : path.length ? "over" : "overview"}`;
          assert.ok((await app.run(`document.documentElement.scrollWidth - innerWidth`)) <= 1, `${at} scrolls sideways`);
          assert.deepEqual(await app.run(PAST), [], `${at}: past the edge`);
          assert.deepEqual(await app.run(SMALL), [], `${at}: under a finger's 44`);
          if (path.length) tops.push(await app.run(`Math.round(${PAGE}.querySelector('.ivm-seg').getBoundingClientRect().top * 10) / 10`));
        }
        assert.equal(tops[0], tops[1], `${name}: the presets stand where they do whether a preset or Custom is set`);
        if (name === "phone" && !rtl) {
          step("the phone's Stop, behind More");
          await open(app, "isolated-vms", long.id);
          await says(app, FACTS(ROW("Custom limits")), ["16 VMs", "16 GB, 4 CPUs each"]);
          // Opened, its mark turns over on the edge every other row's ends on.
          const mark = (name) => app.run(`${ROW(name)}.querySelector('.us-row-e > .ic use').getBoundingClientRect().right`);
          const column = await mark("Sleep when idle");
          assert.ok(Math.abs((await mark("Custom limits")) - column) <= 1, "the folded mark ends off its column");
          await click(app, ROW("Custom limits"));
          await app.until(`!!${ROW("VMs at once")}`);
          assert.ok(Math.abs((await mark("Custom limits")) - column) <= 1, "the opened mark leaves its column");
          await click(app, ROW("Custom limits"));
          await app.until(FOLDED);
          assert.deepEqual((await app.run(METERS)).map(([n, , pills]) => [n, pills]), [["Memory", 1], ["CPUs", 1]], "past eight VMs, one pill for them all");
          await click(app, `${PAGE}.querySelector('[aria-label="More for Nightly index"]')`);
          await app.until(`!!document.querySelector('.u-menu-sheet [role=menuitem]')`);
          await click(app, `document.querySelector('.u-menu-sheet [role=menuitem]')`);
          await app.until(`${DIALOG}?.querySelector('h2')?.textContent === 'Stop the VM for Nightly index?'`);
          await press(app, "Cancel", DIALOG);
          await app.until(`!${DIALOG}`);
          await open(app, "");
          const said = `[...document.querySelectorAll('.us-root .us-row')].find((r) => r.querySelector('.us-row-n')?.textContent === 'Isolated VMs')?.querySelector('.us-row-v')`;
          await app.until(`${said}?.textContent === 'Over limit'`);
          assert.equal(await app.run(`${said}.classList.contains('fault')`), true);
        }
      }
  } finally {
    for (const m of made) m.leave();
    await app.close();
  }
});
