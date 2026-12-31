// Settings' Places says a machine's state as Health does (itm_01MAVBQ3DT682QXE1FM56ZBYZF): one that restarts into its
// update is "Updating" and one not back yet just after the hub started is "Reconnecting", both calm; only a machine
// that is offline is a fault. Every state here is the real hub's, made as health-machine-rows.test.mjs makes it:
//
//  - Updating: a paired laptop that joined and said its storage, that the hub's rollout book (`fleet.json`) has
//    mid-swap, and that is away;
//  - Reconnecting, then Offline: the demo's Home server, away as the hub starts again and once its moments are over;
//  - Paused: the Studio server, up while the hub is paused, which its State says once.
//
// Read on the machines' list, a machine's own page (its Storage, Computer use and File access say the same word as its
// State, whose value ends on the line all of that group's do), its place's page (where the fault's red is), Remote commands,
// Computer use and File access; and on every other page that says how a machine stands (itm_01MAWH3T6NQQ6AF4Q73R99KF5R):
// Isolated VMs, Memory, a harness's own, a password manager's machines, a skill's, a project's Places and an Agent-Managed
// server's. A row that is not the machine's own names it ("Machine updating"), and a harness's page asks again once it is back. As Places opens, a paired machine is never drawn under "Other machines" for a moment.
//
// And the phone's More: a machine's long name in Health's row is cut with an ellipsis, never the "offline" after it, and
// nothing in the sheet reaches past its edge, at 320 and 390.
//
// PLACES_SHOTS=<dir> also takes every surface (Desktop 1440x900 mouse, Tablet 834x1194 and Phone 390x844 finger) in Dark
// (ink) and Light (paper); without it, one theme each on the desktop and the phone.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { cmd, openApp, rows } from "./browser.mjs";
import { macRow, reload, standIn } from "./mac-layer.mjs";

const J = JSON.stringify;
const SHOTS = process.env.PLACES_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const LAPTOP = "Rowan's laptop";
const HOME = "Home server";
const LONG_NAME = "Rowan's upstairs workshop build and media server";

const DARK = ["ink", "dark"];
const LIGHT = ["paper", "light"];
const SURFACES = [
  { name: "desktop", width: 1440, height: 900, coarse: false, themes: SHOTS ? [DARK, LIGHT] : [DARK] },
  { name: "tablet", width: 834, height: 1194, coarse: true, themes: SHOTS ? [DARK, LIGHT] : [] },
  { name: "phone", width: 390, height: 844, coarse: true, themes: SHOTS ? [DARK, LIGHT] : [LIGHT] },
].filter((s) => s.themes.length);

async function pointer(app, coarse) {
  const [hover, kind] = coarse ? ["none", "coarse"] : ["hover", "fine"];
  if (coarse) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: hover }, { name: "pointer", value: kind }, { name: "any-hover", value: hover }, { name: "any-pointer", value: kind }] });
}

async function load(app, mode) {
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.sft .hm, .u-dock-b[data-tab=more]')`, 30_000);
}

async function openPlaces(app, ...path) {
  await app.run(`(__pill.go({ project: null, screen: { kind: "settings-page", area: "places", path: ${J(path)} } }), true)`);
}

/** Reads `expr` until `ok` of it, or throws with the last read. */
async function read(app, what, expr, ok, ms = 15_000) {
  const end = Date.now() + ms;
  for (;;) {
    const got = await app.run(expr).catch(() => null);
    if (got && ok(got)) return got;
    if (Date.now() > end) throw new Error(`not in time: ${what}: ${J(got)}`);
    await new Promise((r) => setTimeout(r, 100));
  }
}

/** The laptop on the hub's own line, as a machine joins it: what it is and holds is told, `then` is done, and it is gone;
 *  or, with `stay`, it is left up, what lets it go given back. */
async function joinOnce(hub, { node, key }, { then, stay } = {}) {
  const ws = new WebSocket(`ws://${readFileSync(join(hub, "nodes.addr"), "utf8").trim()}/`);
  const send = (frame) => ws.send(J(frame));
  await new Promise((ok, no) => {
    const late = setTimeout(() => no(new Error("the laptop had no welcome")), 20_000);
    ws.addEventListener("close", (e) => no(new Error(`the laptop's line closed: ${e.code} ${e.reason}`)));
    ws.addEventListener("open", () =>
      send({ frame: "hello", wire: 1, protocol_version: 1, features: ["node_storage_gc"], node, key, engine: "stand-in", version: "0.1.0", binary_version: "0.1.0", os: "Ubuntu 24.04", carries: { harnesses: [{ name: "claude-code", installed: true, version: "1" }] } }),
    );
    ws.addEventListener("message", ({ data }) => JSON.parse(String(data)).frame === "welcome" && (clearTimeout(late), ok()));
  });
  const GB = 1024 ** 3;
  send({
    frame: "storage", measured_at: Date.now() - 4 * 60_000, automatic_enabled: true, reclaimable_bytes: 3 * GB, disk_free_bytes: 212 * GB, disk_total_bytes: 926 * GB, total_bytes: 24 * GB,
    threads_bytes: 2 * GB, thread_dirs: 148, worktrees_bytes: 16 * GB, worktrees: 23, engine_bytes: 2 * GB, database_bytes: 0, other_bytes: 0,
    harnesses: [{ harness: "claude-code", bytes: 4 * GB, sessions: 412, cap_bytes: 5 * GB, over_cap_bytes: 0, pinned_bytes: 3 * GB, reclaimable_bytes: GB }],
    last_sweep: { at: Date.now() - 2 * 3_600_000, dry_run: false, bytes_freed: GB, journals: 40, sessions: 12, thread_dirs: 6, worktrees: 3, packs: 0, docs_pruned: 9, errors: 0 }, last_error: null,
  });
  for (const end = Date.now() + 20_000; !rows(hub, "node").find((n) => n.id === node)?.storage?.measured_at; await new Promise((r) => setTimeout(r, 100))) if (Date.now() > end) throw new Error("the laptop's storage never reached its row");
  then?.();
  if (stay) return () => ws.close();
  ws.close();
}

async function shot(app, name) {
  if (!SHOTS) return;
  await app.run(`document.fonts.ready.then(() => Promise.race([Promise.all(document.getAnimations().filter((a) => a.playState === 'running' && a.effect?.getComputedTiming().endTime !== Infinity).map((a) => a.finished.catch(() => null))), new Promise((r) => setTimeout(r, 1500))])).then(() => true)`);
  const { data } = await app.send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(SHOTS, `${name}.png`), Buffer.from(data, "base64"));
}

/** The machines' list, by name: the state each row says (its own cell; on the phone, the row's end) and all its words. */
const LIST = `Object.fromEntries([...document.querySelectorAll('.us-page .nds li.ndr')].map((li) => [
  li.querySelector('.pnm .one')?.textContent.trim(),
  { state: li.querySelector('.pst-w')?.textContent.trim(), name: getComputedStyle(li.querySelector('.pnm .one')).color, words: li.innerText.replace(/\\s+/g, ' ').trim() },
]))`;
/** The State row of the page on show (a machine's, or a place's) and whether it is drawn as a fault. */
const STATE = `(() => {
  const li = [...document.querySelectorAll('.us-page .us-rows > li')].find((x) => x.querySelector('.us-row-n')?.textContent.trim() === 'State');
  const v = li?.querySelector('.us-row-v');
  return v ? { title: document.querySelector('.us-page #us-t')?.textContent ?? '', state: v.textContent.trim(), fault: v.classList.contains('fault'), line: li.querySelector('.us-row-s')?.textContent.trim() ?? '' } : null;
})()`;
/** The rows of the page on show, by name: each value, its end edge, and Storage's chips. */
const PAGE = `(() => {
  const rows = Object.fromEntries([...document.querySelectorAll('.us-page .us-rows > li')].map((li) => [li.querySelector('.us-row-n')?.textContent.trim(), li.querySelector('.us-row-v')]).filter(([, v]) => v));
  return {
    title: document.querySelector('.us-page #us-t')?.textContent.trim() ?? '',
    values: Object.fromEntries(Object.entries(rows).map(([k, v]) => [k, v.textContent.trim()])),
    ends: Object.fromEntries(Object.entries(rows).map(([k, v]) => [k, Math.round(v.getBoundingClientRect().right)])),
    chips: [...document.querySelectorAll('.us-page [data-storage] .u-chip')].map((c) => c.textContent.trim()),
    words: document.querySelector('.us-page')?.innerText.replace(/\\s+/g, ' ').trim() ?? '',
  };
})()`;
/** What an element says, on one line; null while it is not drawn. */
const TEXT = (el) => `(${el})?.innerText.replace(/\\s+/g, ' ').trim() ?? null`;
/** A project's Places, by name: each one's state and whether it is drawn as a fault. */
const PROJECT_PLACES = `Object.fromEntries([...document.querySelectorAll('.pjp .ppl .ppr')].map((li) => [li.querySelector('.ppn b')?.textContent.trim(), { state: li.querySelector('.ppst > span:last-child')?.textContent.trim(), fault: !!li.querySelector('.ppst > .bad') }]))`;
/** The room between a page's first words and the first section under them. */
const LEAD_GAP = `(() => { const l = document.querySelector('.us-page .us-lead'), s = document.querySelector('.us-page .us-sec'); return l && s ? { gap: Math.round(s.getBoundingClientRect().top - l.getBoundingClientRect().bottom), words: document.querySelector('.us-page').innerText } : null; })()`;
/** One Agent-Managed server, as `places.list` says it, standing on `node`: the page's own read answers it. Read a moment
 *  before its machine went, it says the server is up still; Health knows better. */
const managedOn = (node) => `(() => {
  const p = __pill.the(), read = p.__read ?? (p.__read = p.read.bind(p));
  const server = { id: ${J("ID")}, label: 'web-prod-1', name: ${J(LAPTOP)}, integration_id: 'hetzner-cloud', integration_name: 'Hetzner Cloud', external_id: '4712', host_display: '203.0.113.7', os: 'Ubuntu 24.04', transport: 'ssh_tunnel', persistent: true, state: 'running', up: true, last_seen: Date.now() - 240000, running_threads: 0, created_at: Date.now() - 3600000 };
  p.read = (name, ...rest) => name === 'places.list' ? read(name, ...rest).then((a) => ({ ...a, agent_managed_sandboxes: [{ integration_id: 'hetzner-cloud', integration_name: 'Hetzner Cloud', nodes: [server] }] })) : read(name, ...rest);
  return true;
})()`.replace('"ID"', J(node));
/** A section of the page on show brought to the top of what scrolls. */
const toSection = (name) => `(document.querySelector('.us-page section[data-sec-name=${J(name)}]').scrollIntoView({ block: 'start' }), true)`;
/** Remote commands' list, by machine: its Connection. */
const CONNECTIONS = `Object.fromEntries([...document.querySelectorAll('.us-page .prl > li')].map((li) => [li.querySelector('.prl-n')?.textContent.trim(), li.querySelector('[data-f=connection] .prl-v')?.textContent.trim()]))`;

for (const s of SURFACES) {
  test(`Places at ${s.name} ${s.width}x${s.height}: updating and reconnecting are said calmly, only offline is a fault`, async (t) => {
    process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "disk_retention_ui,vault_sync_ui" });
    const app = await openApp({ width: s.width, height: s.height, restartable: true, signal: t.signal });
    try {
      await pointer(app, s.coarse);
      const paired = JSON.parse(execFileSync(HUB, ["pair", LAPTOP, "--data", app.hub], { encoding: "utf8" }));
      const laptop = paired.node;
      assert.ok(laptop && paired.key, "the laptop is paired");
      // A folder of past sessions on it, so Memory has a source there.
      const past = "/home/rowan/past-sessions";
      await joinOnce(app.hub, paired, { then: () => assert.equal(cmd(app.hub, "source.add", { node: laptop, path: past, name: "Rowan's past sessions", format: { kind: "open" } }).ok, true) });
      // A password manager kept on the Studio server, which could sync on it too, and a skill for these two alone.
      const studioNode = rows(app.hub, "node").find((n) => n.name === "Studio server")?.id;
      assert.equal(cmd(app.hub, "vault.source_add", { provider: "keepassxc", label: "Archive.kdbx", locality: "machine_pool", machine_pool: [studioNode], direction: "pull_only", schedule: { every: "manual" }, credential: "not-a-real-one" }).ok, true, "the password manager");
      const source = rows(app.hub, "workspace")[0].vault_sources[0].id;
      const skillMd = "---\nname: Release notes\ndescription: Writes a release's notes.\n---\n\nOne line for each change.\n";
      assert.equal(cmd(app.hub, "skill.create", { slug: "release-notes", name: "Release notes", description: "Writes a release's notes.", files: [{ path: "SKILL.md", utf8: skillMd }] }).ok, true, "the skill");
      const skill = rows(app.hub, "skill").find((x) => x.slug === "release-notes").id;
      assert.equal(cmd(app.hub, "skill.set_access", { id: skill, access: { audience: { kind: "all" }, runtime: { kind: "scoped", nodes: { kind: "specific", nodes: [studioNode, laptop] }, sandboxes: true, vms: true } } }).ok, true, "its machines");
      const cobalt = rows(app.hub, "project").find((p) => p.name === "Cobalt")?.id;
      assert.ok(cobalt, "a project");
      const openProject = () => app.run(`(location.hash = '#/settings/projects/${cobalt}', true)`);
      const placeOf = (node) => rows(app.hub, "place").find((p) => p.node === node)?.id;
      const home = rows(app.hub, "node").find((n) => n.name === HOME)?.id;
      assert.ok(home && placeOf(home) && placeOf(laptop), "each machine has its place");

      for (const [mode, theme] of s.themes) {
        await load(app, mode);
        await openPlaces(app);
        await read(app, "the machines", LIST, (g) => g[HOME] && g[LAPTOP]);

        // The laptop restarts into its update as the hub itself starts again.
        const now = Date.now();
        writeFileSync(join(app.hub, "fleet.json"), J({ target: "9.9.9", started_at: now, nodes: { [laptop]: { name: LAPTOP, state: "swapping", wave: 0, at: now } } }));
        await app.restartHub();
        const start = await read(app, "the list just after the hub's start", LIST, (g) => g[LAPTOP]?.state === "Updating" && g[HOME]?.state === "Reconnecting" && g["Studio server"]?.state === "Running", 14_000);
        for (const name of [LAPTOP, HOME]) assert.doesNotMatch(start[name].words, /offline/i, `never offline too: ${J(start)}`);
        // Its state is said once: beside it, only when it was last seen.
        for (const name of [LAPTOP, HOME]) assert.equal(start[name].words.match(/Updating|Reconnecting/g).length, 1, J(start));
        // A machine that is away is named as strongly as one that is up.
        assert.equal(new Set([LAPTOP, HOME, "Studio server"].map((n) => start[n].name)).size, 1, `the names in one colour: ${J(start)}`);
        await shot(app, `${s.name}-${theme}-list-updating-reconnecting`);
        await openPlaces(app, placeOf(home));
        const back = await read(app, "the Home server's place, reconnecting", STATE, (g) => g.title === HOME && /^(Reconnecting|Offline)/.test(g.state));
        // The hub's 15 s may end between the two reads on a busy machine: then it is offline, and a fault.
        assert.equal(back.fault, back.state !== "Reconnecting", J(back));

        // The laptop still updates: its place's page and its own are calm, and Remote commands says the same.
        await openPlaces(app, placeOf(laptop));
        const place = await read(app, "the laptop's place", STATE, (g) => g.title === LAPTOP);
        assert.deepEqual([place.state, place.fault], ["Updating", false], J(place));
        await shot(app, `${s.name}-${theme}-place-updating`);
        await openPlaces(app, laptop);
        const page = await read(app, "the laptop's page", STATE, (g) => g.title === LAPTOP);
        assert.deepEqual([page.state, page.fault], ["Updating", false], J(page));
        assert.match(page.line, /^$|^Seen /, `its state is not said again under it: ${J(page)}`);
        await shot(app, `${s.name}-${theme}-machine-updating`);
        // Nothing else on its page says otherwise, and its State, with no button after it, ends where Threads does.
        const all = await read(app, "the laptop's page, whole", PAGE, (g) => g.title === LAPTOP && g.values["Computer use"] && g.chips.length);
        assert.deepEqual([all.values["Computer use"], all.values["File access"], all.chips], ["Updating", "Updating", ["Machine updating"]], J(all));
        assert.doesNotMatch(all.words, /offline/i, J(all));
        assert.equal(all.ends.State, all.ends.Threads, `State ends where the value under it does: ${J(all.ends)}`);
        // Its values read down one line, whether a chevron follows or none does (settings-row-ends.test.mjs has every page).
        for (const name of ["Name", "Threads", "System", "Isolated VMs"]) assert.equal(all.ends[name], all.ends.State, `${name} ends on the line State does: ${J(all.ends)}`);
        await app.run(toSection("Storage"));
        await shot(app, `${s.name}-${theme}-machine-updating-storage`);
        await app.run(toSection("Screen and files"));
        await shot(app, `${s.name}-${theme}-machine-updating-screen-and-files`);
        // Under "Drives and folders", the word names the machine, or it reads as those being read.
        for (const [part, word] of [["computer-use", /State Updating/], ["file-access", /drives and folders machine updating/i]]) {
          await openPlaces(app, laptop, part);
          const its = await read(app, `the laptop's ${part}`, PAGE, (g) => word.test(g.words));
          assert.doesNotMatch(its.words, /offline/i, J(its));
          await shot(app, `${s.name}-${theme}-${part}-updating`);
          await openPlaces(app, part);
          const list = await read(app, `the ${part} list`, PAGE, (g) => g.values[LAPTOP]);
          assert.match(list.values[LAPTOP], /^Updating/, J(list.values));
        }
        // The first section stands as far under "On <machine>" on the one as on the other.
        const gaps = [];
        for (const [part, words] of [["computer-use", /State/], ["file-access", /machine updating/i]]) {
          await openPlaces(app, laptop, part);
          gaps.push((await read(app, `the room over ${part}'s first section`, LEAD_GAP, (g) => words.test(g.words))).gap);
        }
        assert.ok(gaps[0] >= 16 && Math.abs(gaps[0] - gaps[1]) <= 1, `Computer use and File access: ${J(gaps)}`);

        // Every other page that says how a machine stands says the same.
        const area = (a, ...path) => app.run(`(__pill.go({ project: null, screen: { kind: "settings-page", area: ${J(a)}, path: ${J(path)} } }), true)`);
        const says = async (what, el, name, word = /\bUpdating\b/) => {
          const got = await read(app, what, `({ words: ${TEXT(el)}, fault: !!(${el})?.querySelector('.fault, .bad') })`, (g) => word.test(g.words ?? ""));
          assert.doesNotMatch(got.words, /offline/i, `${what}: ${J(got)}`);
          assert.equal(got.fault, false, `${what}: calm: ${J(got)}`);
          await app.run(`(${el}.scrollIntoView({ block: 'center' }), true)`);
          await shot(app, `${s.name}-${theme}-${name}-updating`);
          return got.words;
        };
        await area("isolated-vms");
        await says("Isolated VMs", `document.querySelector('.us-page li[data-machine=${J(laptop)}]')`, "isolated-vms");
        await area("memory");
        // The row is the folder's, so the word names the machine, or it reads as the sessions being read again.
        const pastRow = `[...document.querySelectorAll('.us-page .us-rows > li')].find((li) => li.textContent.includes("Rowan's past sessions"))`;
        await says("Memory", pastRow, "memory", /Machine updating/);
        if (s.name === "phone") {
          // At 320, the narrowest phone: both words whole on one line, the name beside them whole, nothing past the edge.
          await app.send("Emulation.setDeviceMetricsOverride", { width: 320, height: 693, deviceScaleFactor: 0, mobile: true });
          await app.until(`innerWidth === 320`, 10_000);
          for (const word of ["Machine updating", "Machine reconnecting"]) {
            const fit = await read(app, `Memory at 320, ${word}`, `(() => {
              const li = ${pastRow}, v = li.querySelector('.us-row-v'), n = li.querySelector('.us-row-n'), t = document.createTreeWalker(v, NodeFilter.SHOW_TEXT).nextNode(), was = t.data;
              t.data = ${J(word)};
              const b = v.getBoundingClientRect(), a = n.getBoundingClientRect(), line = parseFloat(getComputedStyle(v).lineHeight);
              const got = { words: v.textContent.trim(), whole: v.scrollWidth <= v.clientWidth + 1 && n.scrollWidth <= n.clientWidth + 1, line: b.height < 1.6 * line, apart: a.right <= b.left + 0.5, inside: b.right <= innerWidth && a.left >= 0, sideways: document.documentElement.scrollWidth - innerWidth };
              t.data = was;
              return got;
            })()`, (g) => !!g.words);
            assert.deepEqual(fit, { words: word, whole: true, line: true, apart: true, inside: true, sideways: 0 }, J(fit));
          }
          await app.run(`(${pastRow}.scrollIntoView({ block: 'center' }), true)`);
          await shot(app, `phone320-${theme}-memory-updating`);
          await app.send("Emulation.setDeviceMetricsOverride", { width: s.width, height: s.height, deviceScaleFactor: 0, mobile: true });
          await app.until(`innerWidth === ${s.width}`, 10_000);
        }
        await area("models", "claude-code");
        await says("Claude Code's page", `document.querySelector('.us-page li[data-node=${J(laptop)}]')`, "harness", /Machine updating/);
        await area("vault", "sources", source);
        await says("a password manager's machines", `document.querySelector('[data-vault="source-pool"] li[data-node=${J(laptop)}], [data-vault="source-pool"] [data-node=${J(laptop)}]')`, "vault-source");
        await area("skills", "release-notes");
        const which = `[...document.querySelectorAll('.us-page button.us-row')].find((b) => b.querySelector('.us-row-n')?.textContent.trim() === 'Which machines')`;
        await app.until(`!!${which}`, 15_000);
        await app.run(`(${which}.click(), true)`);
        await says("a skill's machines", `[...document.querySelectorAll('.us-checks li')].find((li) => li.textContent.includes(${J(LAPTOP)}))`, "skill-access");
        await app.run(managedOn(laptop));
        await area("places", "sandboxes", "managed", "hetzner-cloud");
        const server = await says("an Agent-Managed server", `document.querySelector('.us-page .amn-srv')`, "agent-managed");
        // Read as up a moment ago, away by Health: its word, Last seen and Terminal all go by Health.
        assert.match(server, /Last seen/, server);
        assert.doesNotMatch(server, /Terminal/, server);
        assert.equal(await app.run(`document.querySelector('.us-page .amn-count')?.textContent.trim()`), "1 server", "however it stands");
        await app.run(`(__pill.the().read = __pill.the().__read, true)`);
        await openProject();
        // Its machines are on record; where else its tasks may go is read after them.
        const mine = await read(app, "a project's Places", PROJECT_PLACES, (g) => g[LAPTOP] && g[HOME] && g["Studio server"] && g["Cloud sandboxes"]);
        assert.deepEqual([mine[LAPTOP], mine["Studio server"]], [{ state: "Updating", fault: false }, { state: "Up", fault: false }], J(mine));
        assert.notEqual(mine[HOME].state, "Up", `it is away: ${J(mine)}`);
        assert.equal(mine[HOME].fault, mine[HOME].state === "Offline", J(mine));
        // Not ready, and switched off for this project: nothing to put right here.
        assert.deepEqual(mine["Cloud sandboxes"], { state: "Not ready", fault: false }, J(mine));
        await app.run(`(document.querySelector('.pjp .ppl').scrollIntoView({ block: 'center' }), true)`);
        await shot(app, `${s.name}-${theme}-project-places-updating`);

        // The Home server's moments over, it is offline: a fault on its place's page, and the laptop's row as it was.
        await openPlaces(app);
        const over = await read(app, "the Home server offline", LIST, (g) => g[HOME]?.state === "Offline", 25_000);
        assert.equal(over[LAPTOP].state, "Updating", J(over));
        await shot(app, `${s.name}-${theme}-list-updating-offline`);
        await openPlaces(app, "remote-commands");
        const remote = await read(app, "Remote commands", CONNECTIONS, (g) => g[HOME] && g[LAPTOP]);
        assert.deepEqual([remote[HOME], remote[LAPTOP], remote["Studio server"]], ["Offline", "Updating", "Online"], J(remote));
        await openPlaces(app, placeOf(home));
        const gone = await read(app, "the Home server's place, offline", STATE, (g) => g.title === HOME);
        assert.match(gone.state, /^Offline( since \d\d:\d\d)?$/, J(gone));
        assert.equal(gone.fault, true, J(gone));
        await shot(app, `${s.name}-${theme}-place-offline`);
        await openProject();
        await read(app, "a project's Places, the Home server offline", PROJECT_PLACES, (g) => g[HOME]?.state === "Offline" && g[HOME].fault === true && g[LAPTOP]?.state === "Updating" && g["Cloud sandboxes"]);
        await app.run(`(document.querySelector('.pjp .ppl').scrollIntoView({ block: 'center' }), true)`);
        await shot(app, `${s.name}-${theme}-project-places-offline`);
      }

      // The laptop is back while a harness's page is open: what was read of it while it was away is asked again.
      await app.run(`(__pill.go({ project: null, screen: { kind: "settings-page", area: "models", path: ["claude-code"] } }), true)`);
      const row = `({ words: ${TEXT(`document.querySelector('.us-page li[data-node=${J(laptop)}]')`)} })`;
      await read(app, "the laptop's row on Claude Code's page", row, (g) => /Machine updating/.test(g.words ?? ""));
      const leave = await joinOnce(app.hub, paired, { stay: true });
      await read(app, "the laptop's row once it is back", row, (g) => !!g.words && !/updating|offline/i.test(g.words));
      leave();

      // The hub paused: a machine up waits for it, said once, its State ending where the value under it does.
      const studio = rows(app.hub, "node").find((n) => n.name === "Studio server")?.id;
      cmd(app.hub, "workspace.pause_hub", {});
      await openPlaces(app, studio);
      const paused = await read(app, "the Studio server's page, the hub paused", PAGE, (g) => g.title === "Studio server" && g.values.State === "Paused");
      assert.equal(paused.words.match(/Waits for the hub/g)?.length, 1, J(paused));
      assert.equal(paused.ends.State, paused.ends.Threads, J(paused.ends));
      await shot(app, `${s.name}-${s.themes.at(-1)[1]}-machine-hub-paused`);
    } finally {
      await app.close();
    }
  });
}

for (const s of SURFACES) {
  test(`Computer use at ${s.name} ${s.width}x${s.height}, on a machine that is up: its sections stand as far apart as every Settings page's`, async (t) => {
    const app = await openApp({ width: s.width, height: s.height, signal: t.signal });
    try {
      await pointer(app, s.coarse);
      const node = rows(app.hub, "node").find((n) => n.name === "Studio server")?.id;
      // One of the demo's own machines, which says it is a Mac with its permissions given.
      await standIn(app, { node, row: macRow({ macos: "27.3", items: { accessibility: "granted", screen_recording: "granted" } }) });
      for (const [mode, theme] of s.themes) {
        await reload(app, { query: `?mode=${mode}` });
        await openPlaces(app, node, "computer-use");
        const got = await read(app, "Computer use's sections", `(() => { const all = [...document.querySelectorAll('.us-page .pcu > .us-sec')]; return { names: all.map((x) => x.dataset.secName), gaps: all.slice(1).map((x, i) => Math.round(x.getBoundingClientRect().top - all[i].getBoundingClientRect().bottom)) }; })()`, (g) => g.names.includes("Live preview"));
        assert.deepEqual(got.names, ["Status", "Permissions", "Screen in use", "Live preview"]);
        const want = s.name === "phone" ? 32 : 36;
        assert.ok(got.gaps.every((g) => Math.abs(g - want) <= 1), `${want} between sections: ${J(got)}`);
        await shot(app, `${s.name}-${theme}-computer-use-online`);
        await app.run(`(document.querySelector('.us-page .pcu > .us-sec:last-of-type').scrollIntoView({ block: 'end' }), true)`);
        await shot(app, `${s.name}-${theme}-computer-use-online-end`);
      }
    } finally {
      await app.close();
    }
  });
}

test("Places as it opens: no paired machine is drawn under Other machines, nor No machines yet, for a moment", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    // Every name ever drawn under Other machines, and every "No machines yet", from the page's first moment on.
    await app.send("Page.addScriptToEvaluateOnNewDocument", {
      source: `window.__drawn = new Set(); new MutationObserver(() => {
        for (const n of document.querySelectorAll('#pl-away .us-row-n, section[data-sec-name="Other machines"] .us-row-n')) window.__drawn.add(n.textContent.trim());
        if (document.querySelector('.pls-nodes > .us-none')) window.__drawn.add('No machines yet');
      }).observe(document, { subtree: true, childList: true });`,
    });
    for (let i = 0; i < 8; i++) {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=ink&open=${i}#/settings/places` });
      await app.until(`document.querySelectorAll('.us-page .nds li.ndr').length >= 2`, 30_000);
      await new Promise((r) => setTimeout(r, 300));
      const got = await app.run(`(() => { const kept = new Set([...document.querySelectorAll('section[data-sec-name="Other machines"] .us-row-n')].map((n) => n.textContent.trim())); return [...window.__drawn].filter((n) => !kept.has(n)); })()`);
      assert.deepEqual(got, [], `open ${i + 1}: drawn, then gone`);
    }
  } finally {
    await app.close();
  }
});

for (const [width, height] of [[320, 693], [390, 844]]) {
  test(`More at ${width}x${height}: a machine's long name is cut in Health's row, never its state, and nothing reaches past the sheet`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    try {
      await pointer(app, true);
      const home = rows(app.hub, "node").find((n) => n.name === HOME)?.id;
      cmd(app.hub, "node.rename", { node: home, name: LONG_NAME });
      for (const [mode, theme] of SHOTS ? [DARK, LIGHT] : [LIGHT]) {
        await load(app, mode);
        await app.until(`(document.querySelector('.u-dock-b[data-tab=more]')?.getAttribute('aria-label') ?? '').includes(${J(`${LONG_NAME} offline`)})`, 30_000);
        await app.run(`(document.querySelector('.u-dock-b[data-tab=more]').click(), true)`);
        await app.until(`!!document.querySelector('.u-more .u-more-health')`, 10_000);
        await shot(app, `more-${width}-${theme}-long-name`);
        const got = await app.run(`(() => {
          const sheet = document.querySelector('.u-sheet-in:has(.u-more-b)'), body = sheet.querySelector('.u-sheet-b'), v = sheet.querySelector('.u-more-health .u-more-v'), name = v.querySelector('.u-more-vn'), end = v.querySelector('.u-more-ve');
          const box = (e) => { const r = e.getBoundingClientRect(); return [Math.round(r.left), Math.round(r.right)]; };
          body.scrollLeft = 999;
          const scrolled = body.scrollLeft;
          body.scrollLeft = 0;
          return { sheet: box(sheet), scrolled, rows: [...sheet.querySelectorAll('.u-more-b')].map(box), chev: box(sheet.querySelector('.u-more-chv')), words: v.textContent.trim(), cut: name.scrollWidth > name.clientWidth, end: { words: end.textContent.trim(), whole: end.scrollWidth <= end.clientWidth && end.clientWidth > 0, box: box(end), row: box(v) }, name: v.closest('button').getAttribute('aria-label') };
        })()`);
        const at = J(got);
        assert.equal(got.scrolled, 0, `the sheet does not scroll across: ${at}`);
        for (const [left, right] of [...got.rows, got.chev]) assert.ok(left >= got.sheet[0] && right <= got.sheet[1], `inside the sheet: ${at}`);
        assert.equal(got.cut, true, `the name is cut, not the row widened: ${at}`);
        assert.equal(got.words, `${LONG_NAME} offline`, at);
        assert.deepEqual([got.end.words, got.end.whole, got.end.box[1] <= got.end.row[1]], ["offline", true, true], `what is wrong is read whole: ${at}`);
        assert.equal(got.name, `Health, ${LONG_NAME} offline`, "its whole name is in the row's name");
      }
    } finally {
      await app.close();
    }
  });
}
