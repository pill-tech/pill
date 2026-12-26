// Cloud thread sandboxes as the member meets them (Wave S4; UNIFIED_SPEC 7.12, Cloud sandboxes), against a real hub
// and a stand-in plugin that runs threads (`capabilities.endpoint`, `resume`): a provider's page in Settings lists each
// thread's sandbox (Running, or Sleeping though the provider lists only what runs) with its project and state, beside
// a job's sandbox; a sandbox's page names its thread with a link to it, and Wake, Stop and Destroy (asked first) act
// on it; Warm bases sit in their own section; two providers show their order and move by Priority
// (`sandbox_provider.reorder`). No thread's sandbox is ever a machine
// under Nodes. A thread waiting on its sandbox says calmly that it is starting, waking or updating it, beside where it
// runs; an updating one is marked so in the sidebar. While Pill itself rolls out, the health mark and its panel say so.
// Each view in Ink and in Paper; never a raw id in what a person reads.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { DatabaseSync } from "node:sqlite";
import { openApp } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const J = JSON.stringify;

const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, JSON.stringify(args), "--data", hub]).toString());
  } catch (e) {
    return JSON.parse(String(e.stdout || "{}") || "{}");
  }
};
const madeId = (out) => out?.result?.output?.row?.id ?? out?.output?.row?.id ?? null;
/** Rows of a kind, as the hub keeps them. */
const rowsOf = (hub, kind) => {
  const out = JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString());
  return (Array.isArray(out) ? out : (out?.result ?? [])).map((r) => r?.row ?? r);
};

// A provider that runs threads in sandboxes of their own. Each sandbox is a folder under `boxes/` with its state;
// `list` names those that run (a sleeping one is not in it), `warm list` one base. `create-wait` / `resume-wait`: the
// seconds those take, so a test can see a turn wait on them. While `old-image` is there it makes sandboxes whose
// `pill-node` is an older release, and the push of a newer one waits `push-wait` seconds. Every call is noted in `calls`.
const PLUGIN = `#!/bin/sh
here=$(dirname "$0"); root="$here/boxes"; mkdir -p "$root"
c="$1"; shift
echo "$c $*" >> "$here/calls"
gone() { echo '{"error":{"code":"not_found","message":"no such sandbox"}}'; exit 1; }
case "$c" in
describe) echo '{"api":1,"name":"Mock Cloud","create":["project","ttl","from","inbound","isolated"],"fields":{"live_sandboxes":true,"stop_action":true,"resources":true,"warm_bases":true},"capabilities":{"endpoint":true,"resume":true}}' ;;
create)
  if [ -f "$here/old-image" ]; then mkdir -p "$root/sb-old"; echo running > "$root/sb-old/state"; echo '{"id":"sb-old","state":"running"}'; exit 0; fi
  sleep "$(cat "$here/create-wait" 2>/dev/null || echo 0)"; echo '{"error":{"code":"unavailable","message":"no room now"}}'; exit 1 ;;
exec) cat > /dev/null
  case "$*" in
  *sandbox-secret*) echo "this sandbox's pill-node is \\"pill-node 0.0.1\\", not release 9.9.9" >&2; exit 2 ;;
  *"uname -s"*) sleep "$(cat "$here/push-wait" 2>/dev/null || echo 0)" ;;
  esac ;;
status) shift; [ -d "$root/$1" ] || gone; echo "{\\"id\\":\\"$1\\",\\"state\\":\\"$(cat "$root/$1/state")\\"}" ;;
resume) shift; sleep "$(cat "$here/resume-wait" 2>/dev/null || echo 0)"; [ -d "$root/$1" ] || gone; echo running > "$root/$1/state"; echo "{\\"id\\":\\"$1\\",\\"state\\":\\"running\\"}" ;;
stop) shift; [ -d "$root/$1" ] || gone; echo stopped > "$root/$1/state"; echo "{\\"id\\":\\"$1\\",\\"state\\":\\"stopped\\"}" ;;
kill|destroy) shift; rm -rf "$root/$1"; echo "{\\"id\\":\\"$1\\",\\"state\\":\\"destroyed\\"}" ;;
endpoint) echo '{"error":{"code":"unavailable","message":"not reachable from here"}}'; exit 1 ;;
list)
  out=""; for d in "$root"/*; do [ -d "$d" ] || continue; [ "$(cat "$d/state")" = running ] || continue
    k=""; case "$(basename "$d")" in job-*) k=",\\"kind\\":\\"job\\"" ;; esac
    out="$out{\\"id\\":\\"$(basename "$d")\\",\\"vcpu\\":2,\\"mem_gb\\":4$k},"; done
  echo "{\\"sandboxes\\":[\${out%,}],\\"next\\":null}" ;;
warm) echo '{"bases":[{"name":"node-24","state":"ready","gb":3.5,"saved_at":1765000000000}],"next":null}' ;;
count) n=0; for d in "$root"/*; do [ -d "$d" ] && [ "$(cat "$d/state")" = running ] && n=$((n+1)); done; echo "{\\"active\\":$n}" ;;
*) echo '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
`;
const JOBS = `#!/bin/sh
case "$1" in describe) echo '{"api":1,"name":"Job Pool","fields":{"active_count":true}}' ;; count) echo '{"active":0}' ;; *) echo '{"error":{"code":"unsupported"}}'; exit 3 ;; esac
`;

/** Opens a Settings address (`#/settings/<area>/<path>`, UNIFIED_SPEC 7.12) and waits for its page's name. */
async function openSettings(app, area, ...path) {
  await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: ${J(area)}${path.length ? `, path: ${J(path)}` : ""} } })`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 15_000);
}
const IDS = /\b(nod|plc|sbx|thr|prj|itm)_[0-9A-Z]{6,}|\bsb-(run|sleep|wake|old)\b|·/;

/** A thread's sandbox the hub keeps, written as it keeps one (sandbox_threads.db), at `state`. */
function bind(hub, thread, provider, sandbox, state, at) {
  const db = new DatabaseSync(join(hub, "sandbox_threads.db"));
  db.exec("PRAGMA busy_timeout = 5000");
  const link = `nod_01JD00000000000000000000${String(Math.floor(Math.random() * 90) + 10)}`;
  db.prepare(
    "INSERT OR REPLACE INTO thread_sandboxes (thread_id, provider_id, sandbox_id, link_id, state, isolated, inbound, last_active_at, created_at, secret_key, closed, fresh) VALUES (?, ?, ?, ?, ?, 1, 'default', ?, ?, ?, 0, 0)",
  ).run(thread, provider, sandbox, link, state, at, at, `sandbox_thread:${thread}`);
  db.close();
}

test("Cloud sandboxes: thread and job sandboxes, Wake, Stop, Destroy, warm bases, order, no ghost nodes, calm wake line", async (t) => {
  const app = await openApp({ width: 1440, height: 1000, signal: t.signal });
  const dir = mkdtempSync(join(tmpdir(), "pill-sbx-life-"));
  try {
    const plugin = join(dir, "cloud", "pill-sandbox-mock");
    mkdirSync(dirname(plugin), { recursive: true });
    writeFileSync(plugin, PLUGIN);
    chmodSync(plugin, 0o755);
    const jobs = join(dir, "jobs", "pill-sandbox-jobs");
    mkdirSync(dirname(jobs), { recursive: true });
    writeFileSync(jobs, JOBS);
    chmodSync(jobs, 0o755);
    const box = (id, state) => (mkdirSync(join(dirname(plugin), "boxes", id), { recursive: true }), writeFileSync(join(dirname(plugin), "boxes", id, "state"), state));
    for (const [name, path] of [["Mock Cloud", plugin], ["Job Pool", jobs]]) assert.equal(cmd(app.hub, "sandbox_provider.add", { kind: "custom", name, plugin: path }).ok, true, name);
    const providers = () => rowsOf(app.hub, "workspace")[0]?.sandbox_providers ?? [];
    const all = providers();
    const cloud = all.find((p) => p.name === "Mock Cloud");
    assert.ok(cloud, `the provider: ${J(all)}`);

    // Two threads with sandboxes there: one running, one asleep; and a job's sandbox the provider runs alone.
    const project = madeId(cmd(app.hub, "project.create", { name: "Launch site" }));
    const runT = madeId(cmd(app.hub, "thread.create", { title: "Build the landing page", harness: "claude-code", project }));
    const sleepT = madeId(cmd(app.hub, "thread.create", { title: "Write release notes", harness: "claude-code", project }));
    const freshT = madeId(cmd(app.hub, "thread.create", { title: "Draft the launch email", harness: "claude-code", project }));
    assert.ok(runT && sleepT && freshT && project);
    box("sb-run", "running");
    box("sb-sleep", "stopped");
    box("job-1", "running");
    const now = Date.now();
    bind(app.hub, runT, cloud.id, "sb-run", "running", now - 60_000);
    bind(app.hub, sleepT, cloud.id, "sb-sleep", "sleeping", now - 3_600_000);

    // Settings is a place (UNIFIED_SPEC 7.12, Places and Cloud sandboxes): Places' page, the page "Cloud sandboxes",
    // a provider's page (`#/settings/places/sandboxes/<provider>`) with its "Active" table, and a sandbox's page under
    // it (`.../<provider>/<sandbox>`) holding Wake, Stop and "Destroy sandbox". In Ink or (reloaded) in Paper.
    const reload = async (mode) => {
      await app.run(`location.href = location.pathname + ${J(`?mode=${mode}`)} + '#/'; true`);
      await app.until(`document.documentElement.dataset.mode === ${J(mode)} && typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
    };
    const title = (words) => app.until(`document.querySelector('.us-page #us-t')?.textContent === ${J(words)}`, 15_000);
    const providersShown = `[...document.querySelectorAll('.us-page .us-rows[aria-label=Providers] > li')].map((li) => [li.querySelector('.us-row-n')?.textContent.trim() ?? '', li.querySelector('.us-row-v')?.textContent.trim() ?? ''])`;
    const openProvider = async (name, id) => {
      await openSettings(app, "places", "sandboxes", id);
      await title(name);
    };
    const active = `document.querySelector('.us-page section.us-sec[data-sec-name="Active"]')`;
    const table = `${active}?.querySelector('table.us-table')`;
    const tableRows = `[...(${table}?.querySelectorAll('tbody tr') ?? [])].map((tr) => [...tr.children].filter((c) => !c.classList.contains('end')).map((c) => c.textContent.trim()))`;
    /** A sandbox's page, opened from its row in the provider's table, as a member opens it. */
    const openSandbox = async (label) => {
      await app.until(`[...${table}.querySelectorAll('tbody th button.us-table-b')].some((b) => b.textContent.trim() === ${J(label)})`, 20_000);
      await app.run(`[...${table}.querySelectorAll('tbody th button.us-table-b')].find((b) => b.textContent.trim() === ${J(label)}).click()`);
      await title(label);
    };
    /** A sandbox's page by its address, once it has read the sandbox (its State row says how it stands). */
    const openSandboxAt = async (sandbox) => {
      await openSettings(app, "places", "sandboxes", cloud.id, sandbox);
      await app.until(`!!${row("State")}?.querySelector('.us-row-v')?.textContent.trim()`, 20_000);
    };
    const row = (name) => `[...document.querySelectorAll('.us-page .us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
    const rowValue = (name) => app.run(`${row(name)}?.querySelector('.us-row-v')?.textContent.trim() ?? ''`);

    await openSettings(app, "places");
    await app.until(`[...document.querySelectorAll('.us-page .sbxs .us-row-n')].map((n) => n.textContent.trim()).filter((n) => n === 'Mock Cloud' || n === 'Job Pool').length === 2`, 20_000);
    // The machines Places lists: paired nodes, machines added by address, VMs; never a cloud provider or its sandboxes.
    const machines = `document.querySelectorAll('#pl-nodes tbody tr, section[aria-labelledby=pl-away] .us-rows > li, section[aria-labelledby=pl-vms] .us-rows > li').length`;
    const machinesBefore = await app.run(machines);

    // Order: the first is primary, the rest fail over in turn; moved, the hub keeps the new order. Any provider the demo
    // seeded comes first, then the two added here.
    const rankOf = (at) => (at === 0 ? "#1 Primary" : `#${at + 1} Failover`);
    const order = all.map((p) => p.name);
    assert.deepEqual(order.slice(-2), ["Mock Cloud", "Job Pool"], J(order));
    await openSettings(app, "places", "sandboxes");
    await title("Cloud sandboxes");
    await app.until(`(${providersShown}).length === ${order.length}`, 20_000);
    assert.deepEqual(await app.run(providersShown), order.map((name, at) => [name, rankOf(at)]));
    // A provider moves by its "Priority" (7.12: "the two move buttons are Priority"), a choice of the ranks: every
    // rank is offered, so the first's "up" and the last's "down" that could not be pressed have nothing to stand for.
    const priority = `${row("Priority")}?.querySelector('select')`;
    const choose = (rank) => app.run(`(() => { const s = ${priority}; const o = [...s.options].find((o) => o.textContent.trim() === ${J(rank)}); s.value = o.value; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
    const swapped = [...order.slice(0, -2), "Job Pool", "Mock Cloud"];
    await openProvider("Job Pool", all.find((p) => p.name === "Job Pool").id);
    await app.until(`!!${priority}`);
    assert.deepEqual(await app.run(`[...${priority}.options].filter((o) => o.value !== '').map((o) => o.textContent.trim())`), order.map((_, at) => rankOf(at)));
    assert.equal(await app.run(`${priority}.selectedOptions[0]?.textContent.trim()`), rankOf(order.length - 1));
    await choose(rankOf(order.length - 2));
    for (let i = 0; i < 100 && providers().map((p) => p.name).join() !== swapped.join(); i++) await new Promise((r) => setTimeout(r, 100));
    assert.deepEqual(providers().map((p) => p.name), swapped, "sandbox_provider.reorder took");
    await openSettings(app, "places", "sandboxes");
    await app.until(`JSON.stringify(${providersShown}) === ${J(J(swapped.map((name, at) => [name, rankOf(at)])))}`, 10_000);
    await openProvider("Mock Cloud", cloud.id);
    await app.until(`${priority}?.selectedOptions[0]?.textContent.trim() === ${J(rankOf(order.length - 1))}`);
    await choose(rankOf(order.length - 2));
    for (let i = 0; i < 100 && providers().map((p) => p.name).join() !== order.join(); i++) await new Promise((r) => setTimeout(r, 100));
    assert.deepEqual(providers().map((p) => p.name), order);
    await openSettings(app, "places", "sandboxes");
    await app.until(`JSON.stringify(${providersShown}) === ${J(J(order.map((name, at) => [name, rankOf(at)])))}`, 10_000);

    // The list ("Active", a table: 7.12): each sandbox once, by Name, Type (a thread's or a job's), State and size; the
    // running first. A thread's sandbox is named by its thread's title; a job's with no name of its own by its place in
    // the list. Its project and last use are on its own page, which names its thread.
    await openProvider("Mock Cloud", cloud.id);
    await app.until(`${table}?.querySelectorAll('tbody tr').length === 3`, 20_000);
    // Its head never says "active" twice ("Active 2 active"): a provider that counts says how many run; this one
    // declares no count, so its head says nothing beside its name.
    assert.match(await app.run(`document.querySelector('.us-page section.us-sec[data-sec-name="Active"] .us-sec-note')?.textContent.trim() ?? ''`), /^(\d+ running)?$/);
    assert.deepEqual(await app.run(`[...${table}.querySelectorAll('thead th')].map((t) => t.textContent.trim())`), ["Name", "Type", "State", "CPU", "RAM"]);
    const [runRow, jobRow, sleepRow] = await app.run(tableRows);
    assert.deepEqual(runRow, ["Build the landing page", "Thread", "Running", "2 vCPU", "4 GB"], "a thread's sandbox by its thread's title");
    assert.deepEqual(jobRow, ["Sandbox 2", "Job", "Running", "2 vCPU", "4 GB"], "a job's sandbox by its place in the list");
    assert.deepEqual(sleepRow, ["Write release notes", "Thread", "Sleeping", "", ""], "asleep, though the provider lists only what runs");
    assert.equal(await app.run(`${table}.querySelector('tbody th button.us-table-b').title`), "Build the landing page", "the whole name on hover");
    assert.doesNotMatch(await app.run(`${active}.textContent`), IDS, "no raw id on screen");
    assert.doesNotMatch(await app.run(`document.querySelector('.us-page').textContent`), /now ago/);

    // Ink and Paper: the table reads in both, each mode's own ink, and the page never runs past the screen. (The old
    // list's badges, solid for Running and dashed for Sleeping, went with it: State is a word in its cell, 7.12.)
    const look = () =>
      app.run(`(() => { const b = ${table}.querySelector('tbody th button'); return { color: getComputedStyle(b).color, h: Math.round(b.closest('tr').getBoundingClientRect().height), mode: document.documentElement.dataset.mode, over: document.documentElement.scrollWidth > innerWidth }; })()`);
    const ink = await look();
    await reload("paper");
    await openProvider("Mock Cloud", cloud.id);
    await app.until(`${table}?.querySelectorAll('tbody tr').length === 3`, 20_000);
    const paper = await look();
    for (const l of [ink, paper]) assert.ok(!l.over && l.h >= 44, J(l));
    assert.equal(paper.mode, "paper");
    assert.notEqual(ink.color, paper.color, "each mode's own ink");

    // Stop: a thread's sandbox on a provider that wakes it sleeps unasked (7.12, Asks first); synced back, it sleeps,
    // and its page offers Wake.
    await openSandbox("Build the landing page");
    assert.equal(await app.run(`${row("Thread")}?.querySelector('.sbxt')?.textContent.trim()`), "Build the landing page", "named by its thread");
    assert.equal(await rowValue("Type"), "Thread");
    assert.equal(await rowValue("Project"), "Launch site");
    assert.match(await rowValue("Last active"), /^(Just now|\d+ min ago)$/, "its last use on its own page, never \"now ago\"");
    assert.equal(await rowValue("State"), "Running");
    assert.equal(await app.run(`!!${row("State")}.querySelector('[aria-label^="Wake"]')`), false, "running: nothing to wake");
    await app.run(`${row("State")}.querySelector('[aria-label="Stop Build the landing page"]').click()`);
    await app.until(`${row("State")}?.querySelector('.us-row-v')?.textContent.trim() === 'Sleeping'`, 20_000);
    assert.equal(await app.run(`!!document.querySelector('.pcf')`), false, "no ask before a thread's sandbox sleeps");
    await app.until(`!!${row("State")}?.querySelector('[aria-label="Wake Build the landing page"]')`, 10_000);
    assert.equal(await app.run(`!!${row("State")}.querySelector('[aria-label^="Stop"]')`), false, "asleep: nothing to stop");
    assert.doesNotMatch(await app.run(`document.querySelector('.us-page').textContent`), IDS);

    // Wake: the press reaches the provider (`resume`), says Waking while it does, and the page comes back. Two sleep
    // now, both Launch site's, so the other is opened by its address (`.../<provider>/<sandbox>`, 7.12) and known by
    // its thread.
    writeFileSync(join(dirname(plugin), "resume-wait"), "2");
    await openSandboxAt("sb-sleep");
    assert.equal(await app.run(`${row("Thread")}?.querySelector('.sbxt')?.textContent.trim()`), "Write release notes");
    assert.equal(await rowValue("State"), "Sleeping");
    await app.run(`${row("State")}.querySelector('[aria-label^="Wake"]').click()`);
    await app.until(`${row("State")}?.querySelector('.us-row-v')?.textContent.trim() === 'Waking'`, 5_000);
    await app.until(`!/Waking/.test(${row("State")}?.querySelector('.us-row-v')?.textContent ?? '')`, 60_000);
    assert.match(execFileSync("cat", [join(dirname(plugin), "calls")]).toString(), /^resume -- sb-sleep$/m);
    writeFileSync(join(dirname(plugin), "resume-wait"), "0");

    // Destroy: asked first ("Destroy {name}?", 7.12 Asks first, the second press); the job's sandbox goes.
    // Opened from its row (the job's: no project), so its page and its ask name it as the list does.
    await openProvider("Mock Cloud", cloud.id);
    await app.until(`${table}?.querySelectorAll('tbody tr').length === 3`, 20_000);
    const jobName = (await app.run(tableRows)).find((r) => r[1] === "Job")?.[0];
    assert.ok(jobName, J(await app.run(tableRows)));
    await openSandbox(jobName);
    assert.equal(await rowValue("Type"), "Job");
    await app.run(`[...document.querySelectorAll('.us-page .us-danger button')].find((b) => b.textContent.trim() === 'Destroy sandbox').click()`);
    await app.until(`document.querySelector('.pcf h2')?.textContent === ${J(`Destroy ${jobName}?`)}`);
    assert.equal(await app.run(`document.querySelector('.pcf p.q').textContent.trim()`), "The job in it ends. Unsynced work is lost.");
    assert.ok(existsSync(join(dirname(plugin), "boxes", "job-1")), "nothing goes before the ask is answered");
    await app.run(`[...document.querySelectorAll('.pcf button')].find((b) => b.textContent.trim() === 'Destroy').click()`);
    await title("Mock Cloud");
    await app.until(`${table}?.querySelectorAll('tbody tr').length === 2`, 20_000);
    assert.equal(existsSync(join(dirname(plugin), "boxes", "job-1")), false, "the job's sandbox is gone at the provider");

    assert.ok(await app.run(`${tableRows}.every((r) => r[1] === 'Thread')`), "only the threads' are left");

    // Warm bases, in their own section of the provider's page.
    await app.until(`document.querySelector('.us-page section.us-sec[data-sec-name="Warm bases"] table[aria-label="Mock Cloud warm bases"] tbody th')?.textContent.trim() === 'node-24'`, 20_000);

    // No ghost nodes: no thread's sandbox is a machine, and Places counts what it did.
    await openSettings(app, "places");
    await app.until(`[...document.querySelectorAll('.us-page .sbxs .us-row-n')].some((n) => n.textContent.trim() === 'Mock Cloud')`, 20_000);
    assert.equal(await app.run(machines), machinesBefore);
    assert.doesNotMatch(await app.run(`[...document.querySelectorAll('#pl-nodes, section[aria-labelledby=pl-away], section[aria-labelledby=pl-vms]')].map((e) => e.textContent).join(' ')`), /sb-run|sb-sleep|Mock Cloud/);
    const nodes = rowsOf(app.hub, "node");
    assert.ok(nodes.every((n) => !n.sandbox || n.sandbox !== cloud.id), `no Node row is a thread's sandbox: ${J(nodes.map((n) => n.name))}`);
    assert.ok(!J(nodes).includes("sb-run") && !J(nodes).includes("sb-sleep"));

    // The thread link opens the thread.
    await openSandboxAt("sb-run");
    assert.equal(await app.run(`${row("Thread")}?.querySelector('.sbxt')?.textContent.trim()`), "Build the landing page");
    await app.run(`${row("Thread")}.querySelector('.sbxt').click()`);
    await app.until(`location.hash.includes(${J(runT)})`, 10_000);

    // A thread waiting on its sandbox says so calmly, beside where it runs: starting one, then waking one.
    cmd(app.hub, "thread.set_target", { thread: freshT, target: `sandbox:${cloud.id}` });
    writeFileSync(join(dirname(plugin), "create-wait"), "25");
    cmd(app.hub, "thread.send", { thread: freshT, text: "Draft it" });
    await app.run(`location.hash = ${J(`#/p/${project}/t/${freshT}`)}; true`);
    const live = `document.querySelector('.th .live .tk[data-sandbox]')`;
    await app.until(`${live}?.dataset.sandbox === 'starting'`, 20_000);
    assert.equal(await app.run(`${live}.querySelector('.pls').textContent.trim()`), "Starting cloud sandbox");
    assert.equal(await app.run(`${live}.querySelector('.pls').getAttribute('role')`), "status");
    assert.ok(await app.run(`!!document.querySelector('.exl[data-exec="sandbox"]')`), "where it runs, beside it");
    assert.doesNotMatch(await app.run(`${live}.textContent`), IDS);
    const line = await app.run(`(() => { const r = ${live}.getBoundingClientRect(); return { h: r.height, over: document.documentElement.scrollWidth > innerWidth, mode: document.documentElement.dataset.mode }; })()`);
    assert.ok(line.h >= 20 && line.h <= 48 && !line.over, J(line));

    cmd(app.hub, "thread.set_target", { thread: sleepT, target: `sandbox:${cloud.id}` });
    box("sb-sleep", "stopped");
    bind(app.hub, sleepT, cloud.id, "sb-sleep", "sleeping", now - 3_600_000);
    writeFileSync(join(dirname(plugin), "resume-wait"), "25");
    cmd(app.hub, "thread.send", { thread: sleepT, text: "One more line" });
    // The icon stands on the middle of its words' first line, however many they take, and inside the line's box.
    const onLine = `(() => { const p = ${live}, w = p.querySelector('.pls'), r = document.createRange(); r.selectNodeContents(w); const mid = (b) => b.top + b.height / 2, lines = [...r.getClientRects()], i = p.querySelector('.tk-i').getBoundingClientRect(), b = p.getBoundingClientRect(); return { lines: new Set(lines.map((l) => Math.round(l.top))).size, off: Math.abs(mid(i) - mid(lines[0])), beside: i.right <= lines[0].left, h: Math.round(b.height), over: document.documentElement.scrollWidth > innerWidth }; })()`;
    const fits = async (lines, what) => {
      const at = await app.run(onLine);
      assert.ok(at.off <= 1 && at.beside && !at.over && at.lines === lines && at.h === 12 + 20 * lines, `${what}: ${J(at)}`);
    };
    await fits(1, "starting");
    // In Ink this time: the same calm line, the same place.
    await app.run(`location.href = location.pathname + '?mode=ink' + ${J(`#/p/${project}/t/${sleepT}`)}; true`);
    await app.until(`document.documentElement.dataset.mode === 'ink' && ${live}?.dataset.sandbox === 'waking'`, 30_000);
    assert.equal(await app.run(`${live}.querySelector('.pls').textContent.trim()`), "Waking cloud sandbox");
    assert.ok(await app.run(`!!document.querySelector('.exl[data-exec="sandbox"]')`));
    assert.doesNotMatch(await app.run(`${live}.textContent`), IDS);

    await fits(1, "waking");

    // One whose sandbox has an older pill-node: updating it, with the download mark, for as long as that takes. Its row
    // in the sidebar says so too, in place of the running mark and of its time.
    const oldT = madeId(cmd(app.hub, "thread.create", { title: "Fix the signup form", harness: "claude-code", project }));
    cmd(app.hub, "thread.set_target", { thread: oldT, target: `sandbox:${cloud.id}` });
    writeFileSync(join(dirname(plugin), "old-image"), "");
    writeFileSync(join(dirname(plugin), "push-wait"), "60");
    cmd(app.hub, "thread.send", { thread: oldT, text: "Fix it" });
    await app.run(`location.hash = ${J(`#/p/${project}/t/${oldT}`)}; true`);
    await app.until(`${live}?.dataset.sandbox === 'updating'`, 20_000);
    const iconOf = (el) => `(${el}?.querySelector('use')?.getAttribute('href') ?? '')`;
    assert.deepEqual(await app.run(`({ said: ${live}.querySelector('.pls').textContent.trim(), role: ${live}.querySelector('.pls').getAttribute('role'), icon: ${iconOf(live)} })`), { said: "Updating cloud sandbox. This may take a few minutes.", role: "status", icon: "#i-dl" });
    assert.equal(await app.run(`getComputedStyle(${live}.querySelector('.pls')).animationName`), "none", "its words never fade");
    assert.doesNotMatch(await app.run(`${live}.textContent`), IDS);
    // It works, so it is in Working, folded until opened.
    await app.until(`(() => { const h = document.querySelector('.col .tfl[aria-label=Working] .fh'); if (h && h.getAttribute('aria-expanded') !== 'true') h.click(); return !!h; })()`, 10_000);
    const side = `[...document.querySelectorAll('.col .tfl[aria-label=Working] li.trw')].find((l) => l.querySelector('.one')?.textContent.trim() === 'Fix the signup form')`;
    const mark = await app.until(`(() => { const m = ${side}?.querySelector('.mk-upd'); return m && { title: ${side}.querySelector('.row').title, own: m.hasAttribute('title'), moves: getComputedStyle(m.querySelector('.ic')).animationName, icon: ${iconOf("m")}, ring: !!${side}.querySelector('.mk .run'), time: !!${side}.querySelector('.tr-at'), said: ${side}.querySelector('.row').textContent }; })()`, 10_000);
    assert.deepEqual({ ...mark, said: undefined }, { title: "Updating cloud sandbox. This may take a few minutes.", own: false, moves: "none", icon: "#i-dl", ring: false, time: false, said: undefined }, J(mark));
    assert.match(mark.said, /, updating cloud sandbox/, J(mark));
    assert.doesNotMatch(mark.said, /, running/, "one state, said once");
    await fits(1, "updating");

    // Phone (390x844): every control on a provider's page and a sandbox's is a 44px tap, the thread link too, and
    // nothing runs past the screen. The table is rows on the phone (7.12, A page is a ledger).
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    // Its words fit one line there; on the narrowest phone they take two, the icon still on the first.
    await app.until(`!!document.querySelector('.phn') && ${live}?.dataset.sandbox === 'updating'`, 10_000);
    await fits(1, "updating, on a phone");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 320, height: 640, deviceScaleFactor: 2, mobile: true });
    await app.until(`innerWidth === 320`, 5_000);
    await fits(2, "updating, on the narrowest phone");
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.until(`innerWidth === 390`, 5_000);
    await app.run(`location.hash = '#/'; true`);
    await app.until(`!!document.querySelector('.phn')`, 10_000);
    const taps = async () =>
      app.run(
        `[...document.querySelectorAll('.us-page :is(button.us-row, .us-row-go, .u-btn, .sbxt, .us-table-b)')].filter((e) => e.getClientRects().length).map((e) => ({ what: (e.getAttribute('aria-label') || e.textContent).trim().slice(0, 40), h: Math.round(e.getBoundingClientRect().height) }))`,
      );
    // What runs past the phone's width: the page's boxes that scroll sideways, and what sticks out past the screen.
    // A control's tap area drawn past its box (a switch's transparent ::before, 44 wide around a 40px track at the row's
    // end) is no content running past: it is left out while the boxes are measured, and only then.
    const overflows = `(() => { const off = document.createElement('style'); off.textContent = '.us-page :is(button, [role=switch], .inf)::before { content: none !important; }'; document.head.append(off); const boxes = [...document.querySelectorAll('.us-page, .us-page .u-body, .us-page .us-col, .us-page .us-sec, .us-page .us-rows')].filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => e.className); off.remove(); const past = [...document.querySelectorAll('.us-page .u-body *')].filter((e) => e.getClientRects().length && e.getBoundingClientRect().right > innerWidth + 1).slice(0, 5).map((e) => e.tagName.toLowerCase() + '.' + String(e.className?.baseVal ?? e.className ?? '').trim().split(/\\s+/).join('.') + ' ' + Math.round(e.getBoundingClientRect().right)); return document.documentElement.scrollWidth > innerWidth || boxes.length || past.length ? { doc: document.documentElement.scrollWidth - innerWidth, boxes, past } : false; })()`;
    await openProvider("Mock Cloud", cloud.id);
    const phoneRows = `[...document.querySelectorAll('.us-page section.us-sec[data-sec-name="Active"] .us-rows > li button.us-row')]`;
    await app.until(`${phoneRows}.length >= 2`, 20_000);
    // The phone's rows say what each is and how it stands as facts a mid-dot parts (design-system-and-ux §1), never a raw id.
    const phoneText = await app.run(`document.querySelector('.us-page section.us-sec[data-sec-name="Active"]').textContent`);
    assert.doesNotMatch(phoneText.replaceAll(" \u00b7 ", " "), IDS);
    assert.match(phoneText, /Thread \u00b7 Sleeping/);
    const onProvider = await taps();
    for (const want of ["Build the landing page", "Remove Mock Cloud"]) assert.ok(onProvider.some((t) => t.what.includes(want)), `${want} is measured: ${J(onProvider)}`);
    assert.deepEqual(onProvider.filter((t) => t.h < 44), [], "every tap is at least 44px on a phone");
    assert.deepEqual(await app.run(overflows), false, "nothing runs past the phone's width");
    // The one stopped above sleeps still: its page, opened from its row, holds Wake, its thread and Destroy.
    const sleeping = await app.run(`${phoneRows}.find((b) => /Sleeping/.test(b.textContent))?.querySelector('.us-row-n')?.textContent.trim() ?? ''`);
    assert.ok(sleeping, "a thread's sandbox asleep, listed");
    await app.run(`${phoneRows}.find((b) => /Sleeping/.test(b.textContent)).click()`);
    await title(sleeping);
    await app.until(`!!${row("Thread")}?.querySelector('.sbxt') && !!${row("State")}?.querySelector('[aria-label^="Wake"]')`, 20_000);
    const link = await app.run(`${row("Thread")}.querySelector('.sbxt').textContent.trim()`);
    const onSandbox = await taps();
    for (const want of ["Wake", "Destroy sandbox", link]) assert.ok(onSandbox.some((t) => t.what.includes(want)), `${want} is measured: ${J(onSandbox)}`);
    assert.deepEqual(onSandbox.filter((t) => t.h < 44), [], "every tap is at least 44px on a phone");
    assert.deepEqual(await app.run(overflows), false, "nothing runs past the phone's width");
  } finally {
    await app.close();
    rmSync(dir, { recursive: true, force: true });
  }
});

test("While Pill rolls out, the health mark and its panel say it is updating: no toast, and nothing once it is over", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    const icon = `document.querySelector('.sft .hm use')?.getAttribute('href')`;
    // A machine that is off is a fault, said before any calm word: the demo's goes, so all is well.
    await app.until(`document.querySelector('.sft .hm.bad')`, 20_000);
    await app.run(`__pill.fleet.fixture({ state: "rolling" })`);
    await app.until(`__pill && ${icon} === '#i-pulse' && document.querySelector('.sft .hm').classList.contains('bad')`, 5_000);
    await app.run(`__pill.fleet.clear()`);
    for (const n of rowsOf(app.hub, "node").filter((n) => n.name === "Home server" && !n.revoked)) assert.equal(cmd(app.hub, "node.revoke", { node: n.id }).ok, true);
    const mark = `document.querySelector('.sft .hm')`;
    await app.until(`${mark}?.title === 'All well'`, 20_000);
    assert.equal(await app.run(icon), "#i-pulse");
    const row = `document.querySelector('.hp li[data-updating]')`;

    await app.run(`__pill.fleet.fixture({ state: "rolling" })`);
    await app.until(`/^Updating Pill to \\d+\\.\\d+\\.\\d+$/.test(${mark}.title)`, 10_000);
    const said = await app.run(`${mark}.title`);
    const to = said.replace("Updating Pill to ", "");
    assert.deepEqual(await app.run(`({ label: ${mark}.getAttribute('aria-label'), bad: ${mark}.classList.contains('bad') })`), { label: `Health: ${said}`, bad: false });
    assert.equal(await app.run(icon), "#i-dl", "seen without hovering");
    assert.equal(await app.run(`!!document.querySelector('.u-toast-item:not([data-leaving]) .u-toast-card[data-update]')`), false, "no toast while it rolls out");
    await app.run(`(${mark}.click(), true)`);
    assert.deepEqual(await app.until(`(() => { const r = ${row}; return r && [...r.children].map((c) => c.textContent.trim()); })()`), ["Pill", `Updating to ${to}`, "View"]);
    await app.run(`(${row}.querySelector('button').click(), true)`);
    await app.until(`location.hash === '#/settings/updates' && !document.querySelector('.hp:popover-open')`, 10_000);

    // Paused, it is not updating now; over, all is well again.
    for (const state of ["paused", "done"]) {
      await app.run(`__pill.fleet.fixture({ state: ${J(state)} })`);
      await app.until(`${mark}?.title === 'All well' && ${icon} === '#i-pulse'`, 10_000);
    }

    // The phone: More's Health row and its panel, from the same words.
    await app.run(`__pill.fleet.fixture({ state: "rolling" })`);
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    await app.run(`location.hash = '#/'; true`);
    await app.until(`!!document.querySelector('.phn') && !!document.querySelector('.u-dock-b[data-tab=more]')`, 10_000);
    await app.run(`(document.querySelector('.u-dock-b[data-tab=more]').click(), true)`);
    await app.until(`document.querySelector('.u-more-health .u-more-v')?.textContent === ${J(said)}`, 10_000);
    await app.run(`(document.querySelector('.u-more-health').click(), true)`);
    const view = await app.until(`(() => { const b = document.querySelector('.u-more .hp li[data-updating] button'); return b && { h: Math.round(b.getBoundingClientRect().height), over: document.documentElement.scrollWidth > innerWidth }; })()`, 10_000);
    assert.ok(view.h >= 44 && !view.over, J(view));
    await app.run(`(document.querySelector('.u-more .hp li[data-updating] button').click(), true)`);
    await app.until(`location.hash === '#/settings/updates' && !document.querySelector('.u-more')`, 10_000);
  } finally {
    await app.close();
  }
});
