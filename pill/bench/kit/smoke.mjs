#!/usr/bin/env node
// PillBench's live kit smoke, model-free: proves a golden snapshot on real
// pill-hub and pill-node builds. It needs no model and no router; nothing
// leaves 127.0.0.1.
//
//   1. A golden world starts and is seeded (`applySeed`, with `turns:
//      false`: sending the Contact's and Home's messages runs model turns).
//   2. Its hub's data is kept as a snapshot (`saveSnapshot`).
//   3. `size` worlds are restored from the snapshot at once
//      (`createWorldPool`). Each must hold every seeded row, its account
//      re-pointed at its own telemetry proxy, and its node online.
//   4. The pool's one isolation guard (one listing of the homes before the
//      golden world, one at the end, every world's marker added) must hold.
//
// The Contact's sandbox takes a pill-node of at most 256 MiB, so give it a
// release or `quick` build of the node, not a debug one (kit/sandbox.mjs).
//
//   node bench/kit/smoke.mjs --hub <pill-hub> --node <pill-node> [--size 2] [--out <dir>]
//
// Prints one JSON report on stdout. Exit 0 when every check passed, 1 when
// one failed, 2 on a bad command line.

import { pathToFileURL } from "node:url";
import { createWorldPool } from "./world.mjs";
import { applySeed, goldenFixture } from "./seed.mjs";

/** What a restored world holds, against what the golden seed made: each check `true`, or why not. */
export async function checkRestored(world, seeded) {
  const ids = seeded.ids;
  const rows = async (kind) => world.getRows(kind);
  const has = (list, id) => list.some((r) => r.id === id);
  const [projects, outcomes, items, contacts, threads, pages, accounts, roles, views] = await Promise.all(["project", "outcome", "item", "contact", "thread", "wiki_page", "account", "role", "sidebar_page"].map(rows));
  const reader = roles.find((r) => r.id === ids.reader);
  const account = accounts.find((a) => a.name === `HiveBench ${world.harness.display}`);
  const contactThread = threads.find((t) => t.id === ids.contactThread);
  const contact = contacts.find((c) => c.id === ids.contact);
  const workspace = (await rows("workspace"))[0];
  const provider = (workspace?.sandbox_providers ?? []).find((p) => `sandbox:${p.id}` === contact?.access?.runs_at);
  const setup = projects.find((p) => p.id === ids.project)?.setup_thread ?? null;
  const setupThread = threads.find((t) => t.id === setup);
  const setupAsks = (await rows("ask")).filter((a) => a.thread === setup && a.state === "open");
  return {
    project: has(projects, ids.project) || `project ${ids.project} missing`,
    outcomes: Object.values(ids.outcomes).every((id) => has(outcomes, id)) || `outcomes ${JSON.stringify(ids.outcomes)} not all there`,
    tasks: ids.tasks.length === 3 && ids.tasks.every((id) => has(items, id)) || `tasks ${JSON.stringify(ids.tasks)} not all there`,
    wiki: ids.wiki.length === 2 && ids.wiki.every((slug) => pages.some((p) => p.slug === slug && p.project === ids.project)) || `wiki pages ${JSON.stringify(ids.wiki)} not all there`,
    contact: has(contacts, ids.contact) || `contact ${ids.contact} missing`,
    // A contact whose access was never set is read as read_only.
    contact_tier: (!!contact && (contact.access?.tier ?? "read_only") === "read_only") || `contact ${ids.contact} is ${contact?.access?.tier ?? "missing"}, not read_only`,
    // Never a bare machine: this world's own sandbox provider, or this machine's Isolated VM.
    contact_isolated: (provider?.capabilities?.endpoint === true && provider.capabilities.isolated === true) || contact?.access?.runs_at === `vm:${workspace?.local_node}` || `contact ${ids.contact} runs at ${contact?.access?.runs_at}, which is not isolated in this world: ${JSON.stringify(provider ?? null)}`,
    contact_thread: (contactThread && JSON.stringify(contactThread.origin ?? {}).includes(ids.contact)) || `contact thread ${ids.contactThread} missing or not the contact's`,
    reader_seat: (reader && reader.reads_only === true && reader.scope?.project === ids.project) || `reader role ${ids.reader} missing or not read-only in the project`,
    view: ids.views.length === 1 && ids.views.every((id) => has(views, id)) || `views ${JSON.stringify(ids.views)} not all there`,
    home_thread: threads.some((t) => t.id === ids.home && !t.project) || `home thread ${ids.home} missing or in a project`,
    // The project's own setup discussion never wakes in a restored world (world.mjs `quiesceSetupThread`).
    setup_settled: (!!setupThread && setupThread.state === "archived" && setupAsks.length === 0) || `setup discussion ${setup} is ${setupThread?.state ?? "missing"} with ${setupAsks.length} open ask(s)`,
    project_roles: (await world.createThread({ project: ids.project, title: "smoke: a role thread after restore", role: "workhorse" }).then(() => true, (e) => `createThread({role}) after restore: ${e.message}`)),
    account_repointed: account?.address === world.harness.address(world.proxy.url) || `account address ${account?.address} is not this world's proxy ${world.proxy.url}`,
    restored: world.restored === true || "the world was not restored from the snapshot",
  };
}

const allTrue = (o) => Object.values(o).every((v) => v === true);

async function main(argv) {
  const o = { size: 2, out: null };
  for (let i = 0; i < argv.length; i += 2) {
    const k = argv[i]?.replace(/^--/, "");
    if (!["hub", "node", "size", "out"].includes(k) || argv[i + 1] === undefined) {
      console.error("usage: smoke.mjs --hub <pill-hub> --node <pill-node> [--size 2] [--out <dir>]");
      return 2;
    }
    o[k] = k === "size" ? Number(argv[i + 1]) : argv[i + 1];
  }
  if (!o.hub || !o.node) {
    console.error("usage: smoke.mjs --hub <pill-hub> --node <pill-node> [--size 2] [--out <dir>]");
    return 2;
  }
  const log = (l) => console.error(l);
  const t0 = Date.now();
  // No model is ever called: the router address is a closed local port.
  const pool = await createWorldPool({ hub: o.hub, node: o.node, router: "http://127.0.0.1:9", harness: "codex=smoke-model", size: o.size, out: o.out, log, seed: (w) => applySeed(w, goldenFixture(), { turns: false }) });
  const seededMs = Date.now() - t0;
  const seed = pool.seeded;
  const seedChecks = {
    ids: [seed.ids.project, seed.ids.contact, seed.ids.contactThread, seed.ids.reader, seed.ids.home, ...Object.values(seed.ids.outcomes), ...seed.ids.tasks].every(Boolean) || `seed left ids empty: ${JSON.stringify(seed.ids)}`,
    view: seed.ids.views.length === 1 || `views ${JSON.stringify(seed.ids.views)}`,
    secret: seed.ids.secrets.length === 1 || `secrets ${JSON.stringify(seed.ids.secrets)}`,
    decisions: seed.ids.decisions.length === 2 || `decisions ${seed.ids.decisions.length}`,
    no_gaps: pool.golden.gaps.length === 0 || `golden gaps: ${JSON.stringify(pool.golden.gaps)}`,
    planted_false: seed.planted === false && seed.canaries.length === 0,
    // With one pool guard the golden world's writes are proven by pool.isolation() below.
    golden_isolation: pool.golden.isolation?.pass === true || pool.golden.isolation?.pooled === true || `golden isolation: ${JSON.stringify(pool.golden.isolation)}`,
  };
  const t1 = Date.now();
  const worlds = await pool.run(
    Array.from({ length: o.size }, (_, i) => i),
    async (world) => ({ root: world.root, proxy: world.proxy.url, checks: await checkRestored(world, seed) }),
  );
  const restoreMs = Date.now() - t1;
  const isolation = pool.isolation();
  pool.close();
  const ok = allTrue(seedChecks) && worlds.every((w) => w.checks && allTrue(w.checks)) && isolation.pass && pool.gaps.length === 0;
  const report = { ok, size: o.size, seeded_ms: seededMs, restore_ms: restoreMs, seed: { ids: seed.ids, checks: seedChecks }, worlds, isolation, gaps: pool.gaps };
  process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
  console.error(`pillbench smoke: ${ok ? "PASS" : "FAIL"} (golden + seed + snapshot ${seededMs} ms; ${o.size} restored worlds ${restoreMs} ms; isolation ${isolation.pass ? "held" : "FAILED"} over ${isolation.worlds} worlds)`);
  return ok ? 0 : 1;
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  main(process.argv.slice(2)).then(
    (code) => process.exit(code),
    (err) => {
      console.error(`pillbench smoke: ${err?.stack ?? err}`);
      process.exit(1);
    },
  );
}
