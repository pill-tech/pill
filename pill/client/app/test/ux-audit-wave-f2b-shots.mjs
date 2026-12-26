// Pictures and measures for UI/UX Audit Wave F2b, Ink (dark) and Paper (light), at a desktop (1440×900, a mouse), an
// iPad upright (834×1194, a finger) and a phone (390×844, a finger). Not a test (ux-audit-wave-f2b.test.mjs is): what
// each picture measured is written to notes.json beside it, any fault to faults[] (the run exits 1 when there are any).
//   UX-47  A peer's answer that came back as a message, queued behind a running turn (folded, then opened) and then
//          delivered into the flow (folded, then opened): its words alone, never the framing or the question's id; open,
//          drawn as an agent's reply (bold, a numbered list, inline code, an entity chip, 44px under a finger).
//   UX-32  An approval's Ask detail: Does, Where and Undo said once; nothing over the answer bar repeats Does.
//   UX-35  Lineage: two queued threads of fourteen under "Active 2"; two running threads of three under "Running 2";
//          no sentence above the groups (.lnb-sum is gone).
//   UX-20  An ask in its thread: Dismiss ends its row, Copy ID in its head, each 44×44 under a finger and apart.
//          The phone's Integrations list keeps "dev-sam" and "ops-bot" as they are written; a row with no profile still
//          reads "On <machine>".
// Every picture is taken with the toasts put away (an Update ready toast never covers what is shown).
//
//   CHROME=… node test/ux-audit-wave-f2b-shots.mjs <folder> [--only desktop,tablet,phone]
//
// Writes <folder>/png/*.png, <folder>/sheet-*.png (a contact sheet per item) and <folder>/notes.json.

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { PHONE_MAX, openAppWithRoom as openApp } from "./browser.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";

const argv = process.argv.slice(2);
const onlyAt = argv.indexOf("--only");
const ONLY = onlyAt >= 0 ? argv[onlyAt + 1].split(",").filter(Boolean) : [];
// `--items ux35,ux20`: those items alone (the seed is the same); every item otherwise.
const itemsAt = argv.indexOf("--items");
const ITEMS = itemsAt >= 0 ? argv[itemsAt + 1].split(",").filter(Boolean) : [];
const wants = (item) => !ITEMS.length || ITEMS.includes(item);
const root = resolve(argv.find((a, i) => !a.startsWith("--") && argv[i - 1] !== "--only" && argv[i - 1] !== "--items") ?? "shots/ux-audit-wave-f2b");
const out = join(root, "png");
mkdirSync(out, { recursive: true });

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
/** A command to the hub, as the member or (`as`) from a thread's seat; a refusal is its answer, never a throw. */
const cmd = (hub, name, args, as = null) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub, ...(as ? ["--as-thread-id", as] : [])], { stdio: ["ignore", "pipe", "pipe"] }).toString());
  } catch (e) {
    return { ok: false, refused: `${e.stdout ?? ""}${e.stderr ?? ""}`.slice(0, 500) };
  }
};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const madeId = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? o?.result?.row?.id ?? o?.row?.id ?? null;

const DEVICES = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
].filter((d) => !ONLY.length || ONLY.includes(d.name));
const MODES = [
  ["ink", "dark"],
  ["paper", "light"],
];

// demo/seed.mjs: a turn of live work held open for LIVE_HOLD_MS (20s).
const LIVE_ASK = "show me live work";
/** The model nothing serves (demo/realistic.mjs): a thread sent a message on it waits in the queue, so it is live. */
const UNSERVED = "Opus 5.5";
const QUESTION_ID = "01MA7WKKAB3CD4EF5GH6JK7MN8";
const ULID = /\b[0-9A-HJKMNP-TV-Z]{26}\b/;
/** The answer, as the other thread wrote it: Markdown with a list, inline code and the thread it checked. */
const answerBody = (peer) =>
  [
    "**Yes.** The gateway sends `network_tag` on every withdrawal now.",
    "",
    "1. Since yesterday at 14:02, after the **v4.12** rollout.",
    "2. Older withdrawals keep an empty tag; the backfill is `scripts/tag-backfill.sh`.",
    "3. The details are in " + peer + ".",
  ].join("\n");
const DOES = "Merges the release branch into main and starts the signed build.";

const notes = [];
const faults = [];
const taken = [];
const step = (what) => console.log(`step: ${what}`);

/** The toasts put away (an Update ready toast never covers a picture): each closed, then the stack hidden. */
const NO_TOASTS = `(() => {
  const seen = [...document.querySelectorAll('.u-toast-item:not([data-leaving])')].map((t) => t.textContent.trim().slice(0, 60));
  for (const x of document.querySelectorAll('.u-toast-item .u-toast-x')) x.click();
  if (!document.getElementById('f2b-no-toasts')) {
    const s = document.createElement('style');
    s.id = 'f2b-no-toasts';
    s.textContent = '.u-toasts,.u-toast-stack,.u-toast-item{display:none!important}';
    document.head.append(s);
  }
  return seen;
})()`;
const frames = `new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`;
const OVERFLOW = `(() => { const d = document.documentElement; return Math.max(0, d.scrollWidth - innerWidth); })()`;

for (const d of DEVICES) {
  const app = await openApp({ width: d.width, height: d.height, hover: !d.finger });
  const hub = app.hub;
  const base = `http://127.0.0.1:${app.port}/`;
  const tryStep = async (what, fn) => {
    try {
      await fn();
    } catch (e) {
      faults.push(`${d.name} ${what}: ${String(e?.message ?? e).slice(0, 240)}`);
    }
  };
  /** A picture, with what it measured and the checks it was held to (each [what, ok]). */
  const shot = async (name, mode, measured = {}, checks = []) => {
    const toasts = await app.run(NO_TOASTS);
    await app.run(frames);
    await sleep(350);
    const file = `${d.name}-${mode === "ink" ? "dark" : "light"}-${name}.png`;
    await app.shot(join(out, file));
    const over = await app.run(OVERFLOW);
    const failed = checks.filter(([, ok]) => !ok).map(([what]) => what);
    if (over > 0) failed.push(`${over}px sideways`);
    for (const f of failed) faults.push(`${file}: ${f}`);
    taken.push({ file, item: name.split("-")[0], device: d.name, mode, measured, toasts, failed });
    console.log(`shot ${file} ${J(measured)}${failed.length ? ` FAIL ${J(failed)}` : ""}`);
  };
  const frame = async () => {
    if (d.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const media = d.finger ? ["none", "coarse"] : ["hover", "fine"];
    await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: media[0] }, { name: "pointer", value: media[1] }, { name: "any-hover", value: media[0] }, { name: "any-pointer", value: media[1] }] });
    await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: d.width <= PHONE_MAX });
  };
  const load = async (mode) => {
    await app.send("Page.navigate", { url: `${base}?mode=${mode}` });
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col, .app') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
    await app.run(NO_TOASTS);
  };
  const go = async (place, ready, ms = 20_000) => {
    await app.run(`(__pill.go(${J(place)}), true)`);
    await app.until(ready, ms);
    await sleep(500);
  };
  const make = (args, as = null) => {
    const id = madeId(cmd(hub, "thread.create", { harness: "claude-code", ...args }, as));
    if (!id) throw new Error(`thread.create refused: ${J(args)}`);
    return id;
  };
  const threadState = (id) => app.run(`__pill.the().row('thread', ${J(id)})?.state ?? null`);

  try {
    await frame();
    await load("ink");

    // ── The seed, once per window ───────────────────────────────────────────────────────────────────────────────────
    step(`${d.name}: seed`);
    const project = app.world.projects[0] ?? null;
    const peer = make({ project, title: "Gateway rollout" });
    // UX-35: fourteen threads started from one, two of them queued (on a model nothing serves), the rest idle; and three
    // started from another, two of which run a turn of live work when the picture is taken.
    // At Home, as approved-block-lineage-shots seeds its lineage: the idle helpers with no harness named.
    const plain = (args) => {
      const id = madeId(cmd(hub, "thread.create", args));
      if (!id) throw new Error(`thread.create refused: ${J(args)}`);
      return id;
    };
    const queuedParent = plain({ title: "Ship the billing export" });
    for (let i = 0; i < 14; i++) {
      const queued = i === 3 || i === 7;
      const id = plain({ title: queued ? `Backfill invoices, batch ${i}` : `Check export part ${i + 1}`, parent: { thread: queuedParent, as: "helper" }, ...(queued ? { harness: "claude-code", model: UNSERVED } : {}) });
      if (queued) cmd(hub, "thread.send", { thread: id, text: "Backfill the invoices." });
      await sleep(40);
    }
    const runParent = plain({ title: "Prepare the release notes" });
    const runKids = [];
    for (const title of ["Draft the highlights", "Collect the fixes", "Check the links"]) {
      runKids.push(plain({ title, harness: "claude-code", parent: { thread: runParent, as: "helper" } }));
      await sleep(40);
    }
    // UX-32 and UX-20(2): an approval, opened as its Ask detail; a choice, shown in the thread that raised it.
    const askThread = make({ project, title: "Release train" });
    cmd(hub, "ask.raise", { thread: askThread, title: "Merge the release branch", context: "The release branch passed its checks.", parts: [{ id: "ok", kind: "approve", action: "Merge the release branch", does: DOES, where: "pill-tech/pill, main", undo: "Revert the merge commit." }] });
    const approve = rows(hub, "ask").find((a) => a.title === "Merge the release branch" && a.state === "open")?.id;
    if (!approve) faults.push(`${d.name}: the approval was not raised`);
    const cardThread = make({ project, title: "Launch planning" });
    cmd(hub, "ask.raise", { thread: cardThread, title: "Pick the release day", context: "The events team closes bookings on Friday.", parts: [{ id: "day", kind: "choice", question: "Which day do we ship?", options: [{ id: "fri", label: "Friday", consequence: "Before the weekend." }, { id: "mon", label: "Monday", consequence: "A quieter start." }], recommended: "fri" }] });
    // UX-20(3): Git logins as profile names, lowercase as written; a machine's own profile, said once as "On …".
    const studio = rows(hub, "node").filter((n) => !n.revoked && !n.sandbox)[0];
    const seeded = [
      cmd(hub, "integration.connect", { integration_id: "github", default_node: studio?.id }),
      cmd(hub, "integration.profile_add", { integration_id: "github", name: "dev-sam", account_label: "dev-sam", capability_tier: "standard", git: { forge: "github", clone_mode: "ssh", prs_enabled: true } }),
      cmd(hub, "integration.connect", { integration_id: "gitlab", default_node: studio?.id }),
      cmd(hub, "integration.profile_add", { integration_id: "gitlab", name: "ops-bot", account_label: "ops-bot", capability_tier: "read_only", git: { forge: "gitlab", clone_mode: "https", prs_enabled: false } }),
      cmd(hub, "integration.connect", { integration_id: "docker", default_node: studio?.id }),
      cmd(hub, "integration.profile_add", { integration_id: "docker", name: studio?.name ?? "Mac Studio", node: studio?.id, capability_tier: "standard" }),
    ];
    for (const s of seeded) if (s?.ok === false) notes.push(`${d.name}: seed refused: ${s.refused}`);
    const signed = signInSeeded(HUB, hub);
    if (signed.refused.length) notes.push(`${d.name}: sign in refused: ${J(signed.refused)}`);

    for (const [mode] of MODES) {
      await load(mode);

      // ── UX-47: a peer's answer, queued behind a running turn, then delivered ────────────────────────────────────
      if (wants("ux47"))
        await tryStep(`${mode} UX-47`, async () => {
        step(`${d.name} ${mode}: UX-47`);
        const T = make({ project, title: `Withdrawal tags (${mode})` });
        await go({ project, screen: { kind: "thread", id: T } }, `!!document.querySelector('#th-title')`);
        const sent = await app.run(`__pill.the().send("thread.send", { thread: ${J(T)}, text: ${J(LIVE_ASK)} }).answer`);
        if (!sent?.ok) throw new Error(`the live turn was refused: ${J(sent)}`);
        await app.until(`__pill.the().row('thread', ${J(T)})?.state === 'running' && !!document.querySelector('.th .msgs > .live')`, 30_000);
        await sleep(800);
        const text = `Thread ${peer} answered your question \`${QUESTION_ID}\`:\n\n${answerBody(peer)}`;
        const q = cmd(hub, "thread.send", { thread: T, text }, peer);
        if (q?.ok === false) throw new Error(`the peer's answer was refused: ${q.refused}`);
        await app.until(`!!document.querySelector('.th .th-qnext')`, 10_000);
        await app.run(`(() => { const h = document.querySelector('.th .th-qnext-h'); if (h && h.getAttribute('aria-expanded') !== 'true') h.click(); return true; })()`);
        await app.until(`!!document.querySelector('.th .th-qnext .sys-ag')`, 5_000);
        const ROW = (scope) => `(() => {
          const e = document.querySelector(${J(scope)});
          if (!e) return { missing: true };
          const t = e.textContent;
          const body = e.querySelector('.sys-body');
          const ech = body ? [...body.querySelectorAll('.ech')].map((c) => { const r = c.getBoundingClientRect(); const a = getComputedStyle(c, '::after'); const aw = parseFloat(a.width) || 0, ah = parseFloat(a.height) || 0; return { w: Math.round(Math.max(r.width, aw)), h: Math.round(Math.max(r.height, ah)) }; }) : [];
          const head = e.querySelector('.sys-h')?.getBoundingClientRect();
          return {
            preview: e.querySelector('.sys-pv')?.textContent.trim() ?? null,
            who: e.querySelector('.sys-who')?.textContent.trim() ?? null,
            ulid: ${ULID}.test(t), framing: /answered your question|came back:/.test(t), stars: /\\*\\*/.test(t), midDot: t.includes('\\u00b7'),
            strong: body ? body.querySelectorAll('strong').length : 0, ol: body ? body.querySelectorAll('ol > li').length : 0, code: body ? body.querySelectorAll('code').length : 0,
            ech, headH: head ? Math.round(head.height) : null,
          };
        })()`;
        const folded = await app.run(ROW(".th .th-qnext .sys-ag"));
        await shot("ux47-queued-folded", mode, folded, [
          ["queued row drawn", !folded.missing],
          ["folded line is the answer's words", (folded.preview ?? "").startsWith("Yes. The gateway sends network_tag on every withdrawal")],
          ["no question id", !folded.ulid],
          ["no framing", !folded.framing],
          ["no ** marks", !folded.stars],
          ["no mid-dot", !folded.midDot],
        ]);
        await app.run(`(() => { const b = document.querySelector('.th .th-qnext .sys-ag .sys-btn'); b?.click(); return !!b; })()`);
        await app.until(`!!document.querySelector('.th .th-qnext .sys-ag[data-open] .sys-body')`, 5_000);
        await app.run(`(document.querySelector('.th .th-qnext .sys-ag .sys-body')?.scrollIntoView({ block: 'center' }), true)`);
        const opened = await app.run(ROW(".th .th-qnext .sys-ag"));
        const reach = d.finger ? 44 : 0;
        await shot("ux47-queued-open", mode, opened, [
          ["bold drawn", opened.strong >= 2],
          ["numbered list drawn", opened.ol === 3],
          ["inline code drawn", opened.code >= 2],
          ["an entity chip", opened.ech.length >= 1],
          ["chips reach 44px under a finger", opened.ech.every((c) => c.h >= reach && c.w >= reach)],
          ["no question id", !opened.ulid],
          ["no framing", !opened.framing],
          ["no ** marks", !opened.stars],
        ]);
        // The turn ends (LIVE_HOLD_MS) and the queued answer is taken into the flow: the same row, drawn in the turns.
        // Kept apart (`demoflow-…`, its own sheet): the demo's turn teller (demo/seed.mjs reply) writes every turn's opening
        // message as the member's, so the flow also shows the raw text as a bubble the hub never writes for another
        // thread's message (runner/context.rs from_of: Actor::Thread → MessageFrom::Thread).
        // Extra evidence beside the queued frames the spec asks for: when it never comes, a note says what the flow held.
        const delivered = await app.until(`!!document.querySelector('.th .msgs .sys-ag')`, 120_000).then(() => true, () => false);
        if (!delivered) {
          const seen = await app.run(`(() => { const row = __pill.the().row('thread', ${J(T)}); return { state: row?.state ?? null, queued: (row?.queued ?? []).length, flow: [...document.querySelectorAll('.th .msgs [data-k], .th .msgs [data-q]')].slice(-8).map((e) => e.className + ' k=' + (e.dataset.k ?? '') + ' q=' + (e.dataset.q ?? '')), qnext: !!document.querySelector('.th .th-qnext') }; })()`);
          notes.push(`${d.name} ${mode} UX-47: the delivered row never came into the flow: ${J(seen)}`);
        } else {
          await sleep(1500);
          await app.run(`(() => { const e = document.querySelector('.th .msgs .sys-ag'); if (e?.hasAttribute('data-open')) e.querySelector('.sys-btn')?.click(); e?.scrollIntoView({ block: 'center' }); return true; })()`);
          const inFlow = await app.run(ROW(".th .msgs .sys-ag"));
          await shot("demoflow-ux47-delivered-folded", mode, inFlow, [
            ["folded line is the answer's words", (inFlow.preview ?? "").startsWith("Yes. The gateway sends network_tag")],
            ["no question id", !inFlow.ulid],
            ["no framing", !inFlow.framing],
          ]);
          await app.run(`(() => { const e = document.querySelector('.th .msgs .sys-ag'); e?.querySelector('.sys-btn')?.click(); return true; })()`);
          await app.until(`!!document.querySelector('.th .msgs .sys-ag[data-open] .sys-body')`, 5_000);
          await app.run(`(document.querySelector('.th .msgs .sys-ag .sys-body')?.scrollIntoView({ block: 'center' }), true)`);
          const flowOpen = await app.run(ROW(".th .msgs .sys-ag"));
          await shot("demoflow-ux47-delivered-open", mode, flowOpen, [
            ["bold, list and code drawn", flowOpen.strong >= 2 && flowOpen.ol === 3 && flowOpen.code >= 2],
            ["an entity chip", flowOpen.ech.length >= 1],
            ["chips reach 44px under a finger", flowOpen.ech.every((c) => c.h >= reach && c.w >= reach)],
            ["no question id", !flowOpen.ulid],
            ["no framing", !flowOpen.framing],
            ["no ** marks", !flowOpen.stars],
          ]);
        }
      });

      // ── UX-32: an approval's Does, said once ─────────────────────────────────────────────────────────────────────
      if (approve && wants("ux32"))
        await tryStep(`${mode} UX-32`, async () => {
          step(`${d.name} ${mode}: UX-32`);
          await go({ project, screen: { kind: "needs", ask: approve } }, `!!document.querySelector('.main.akv .akv-kv') && !!document.querySelector('.main.akv .akb')`);
          const m = await app.run(`(() => {
            const v = document.querySelector('.main.akv');
            const t = v.innerText;
            const count = t.split(${J(DOES)}).length - 1;
            const kv = [...v.querySelectorAll('.akv-kv dt')].map((x) => x.textContent.trim());
            return { does: count, kv, next: v.querySelector('.akb-next')?.textContent.trim() ?? null };
          })()`);
          await shot("ux32-approve-detail", mode, m, [
            ["Does, Where and Undo listed", J(m.kv) === J(["Does", "Where", "Undo"])],
            ["Does said once", m.does === 1],
            ["no line over the bar repeats it", m.next === null || m.next !== DOES],
          ]);
        });

      // ── UX-35: Active while threads only wait, Running while they run ───────────────────────────────────────────
      if (wants("ux35"))
        await tryStep(`${mode} UX-35`, async () => {
        step(`${d.name} ${mode}: UX-35`);
        const LIN = `(() => {
          const g = document.querySelector('.lnb-grp[data-group=running]');
          return {
            head: g?.querySelector('.lnb-gh > span[id]')?.textContent.trim() ?? null,
            count: g?.querySelector('.lnb-gn')?.textContent.trim() ?? null,
            states: g ? [...g.querySelectorAll(':scope > .lnl > .lnr')].map((r) => r.dataset.state) : [],
            idle: document.querySelector('.lnb-grp[data-group=idle] .lnb-gh > span[id]')?.textContent.trim() ?? null,
            sum: !!document.querySelector('.lnb-sum'),
          };
        })()`;
        // The lineage with every row read in, the idle ones too: a panel whose read came back without them is closed and
        // opened again (each time noted, for the desk's panel), never shot with a group missing.
        const lineage = async (id, live) => {
          for (let i = 0; i < 4; i++) {
            await go({ project: null, screen: { kind: "thread", id } }, `!!document.querySelector('#th-title')`);
            await go({ project: null, screen: { kind: "thread", id, lineage: true } }, live);
            if (await app.until(`!!document.querySelector('.lnb-grp[data-group=idle]')`, 12_000).then(() => true, () => false)) return;
            notes.push(`${d.name} ${mode}: lineage of ${id} opened without its idle rows (try ${i + 1}); the page loaded again`);
            await load(mode);
          }
          faults.push(`${d.name} ${mode}: lineage of ${id} never drew its idle rows`);
        };
        await lineage(queuedParent, `!!document.querySelector('.lnb-grp[data-group=running]')`);
        const q = await app.run(LIN);
        await shot("ux35-lineage-active", mode, q, [
          ["queued rows under Active", q.head === "Active" && q.states.every((s) => s === "queued")],
          ["Active counts 2", q.count === "2"],
          ["no sentence above the groups", q.sum === false],
          ["Idle as it was", q.idle === "Idle"],
        ]);
        // Read in whole first (all three idle), then two start a turn of live work (LIVE_HOLD_MS) and move to Running.
        await lineage(runParent, `!!document.querySelector('.lnb-grp')`);
        for (const k of runKids.slice(0, 2)) cmd(hub, "thread.send", { thread: k, text: LIVE_ASK });
        await app.until(`(() => { const g = document.querySelector('.lnb-grp[data-group=running]'); return !!g && [...g.querySelectorAll(':scope > .lnl > .lnr')].filter((r) => r.dataset.state === 'running').length === 2; })()`, 30_000);
        await sleep(400);
        const r = await app.run(LIN);
        await shot("ux35-lineage-running", mode, r, [
          ["running rows under Running", r.head === "Running" && r.states.every((s) => s === "running")],
          ["Running counts 2", r.count === "2"],
          ["no sentence above the groups", r.sum === false],
        ]);
        // Both turns end before the next mode starts them again.
        for (let i = 0; i < 60 && (await Promise.all(runKids.slice(0, 2).map(threadState))).some((s) => s === "running"); i++) await sleep(500);
      });

      // ── UX-20(2): an ask's Dismiss in its thread, its ID copied from its head ─────────────────────────────────────
      if (wants("ux20"))
        await tryStep(`${mode} UX-20(2)`, async () => {
        step(`${d.name} ${mode}: UX-20(2)`);
        await go({ project, screen: { kind: "thread", id: cardThread } }, `!!document.querySelector('.th article.ask .ask-dms')`);
        await app.run(`(document.querySelector('.th article.ask .ask-dms')?.scrollIntoView({ block: 'center' }), true)`);
        await sleep(300);
        const m = await app.run(`(() => {
          const card = document.querySelector('.th article.ask');
          const box = (e) => { const r = e.getBoundingClientRect(); const a = getComputedStyle(e, e.matches('.cpi') ? '::before' : '::after'); const aw = parseFloat(a.width) || 0, ah = parseFloat(a.height) || 0; return { x: r.left, y: r.top, w: r.width, h: r.height, hw: Math.max(r.width, aw), hh: Math.max(r.height, ah) }; };
          const cpy = card.querySelector('.ask-copy'), dms = card.querySelector('.ask-dms');
          const a = cpy && box(cpy), b = dms && box(dms);
          const apart = a && b && (a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y);
          return {
            last: !!dms && dms.closest('.acts')?.lastElementChild?.contains(dms) === true,
            copy: a ? [Math.round(a.hw), Math.round(a.hh)] : null, dismiss: b ? [Math.round(b.hw), Math.round(b.hh)] : null, apart: !!apart,
          };
        })()`);
        const reach = d.finger ? 44 : 0;
        await shot("ux20-ask-card-trail", mode, m, [
          ["Dismiss ends the row of answers", m.last],
          ["44×44 under a finger", !!m.copy && !!m.dismiss && m.copy.every((v) => v >= reach) && m.dismiss.every((v) => v >= reach)],
          ["their boxes apart", m.apart],
        ]);
      });

      // ── UX-20(3): the phone's Integrations list keeps a login's case ─────────────────────────────────────────────
      if (d.name === "phone" && wants("ux20"))
        await tryStep(`${mode} UX-20(3)`, async () => {
          step(`${d.name} ${mode}: UX-20(3)`);
          await go({ project: null, screen: { kind: "settings-page", area: "integrations" } }, `!!document.querySelector('.um-int-conn-rows')`);
          await app.run(`(document.querySelector('.um-int-conn-rows')?.scrollIntoView({ block: 'start' }), true)`);
          const m = await app.run(`(() => { const t = document.querySelector('.um-int-conn-rows').innerText; return { text: t.replace(/\\s+/g, ' ').slice(0, 400), devSam: t.includes('dev-sam'), opsBot: t.includes('ops-bot'), capped: /Dev-sam|Ops-bot/.test(t), on: /(^|\\n)On /.test(t) }; })()`);
          await shot("ux20-integrations-phone", mode, m, [
            ["dev-sam as written", m.devSam],
            ["ops-bot as written", m.opsBot],
            ["never capitalized", !m.capped],
            ["a row with no profile reads On …", m.on],
          ]);
        });
    }
  } catch (e) {
    faults.push(`${d.name}: ${String(e?.message ?? e).slice(0, 300)}`);
  } finally {
    // A contact sheet per item, drawn by the same browser from the pictures this run took (the last window only).
    if (d === DEVICES[DEVICES.length - 1]) {
      try {
        const items = [...new Set(taken.map((t) => t.item))];
        for (const item of items) {
          const list = taken.filter((t) => t.item === item);
          const html = `<!doctype html><meta charset="utf-8"><style>body{margin:0;padding:24px;background:#111;color:#ddd;font:13px/1.4 system-ui}h1{font-size:16px;margin:0 0 16px}div{display:flex;flex-wrap:wrap;gap:16px;align-items:flex-start}figure{margin:0}img{display:block;height:520px;border:1px solid #333}figcaption{margin-top:6px}</style><h1>${item}</h1><div>${list.map((t) => `<figure><img src="png/${t.file}"><figcaption>${t.file}${t.failed.length ? " FAIL" : ""}</figcaption></figure>`).join("")}</div>`;
          const page = join(root, `sheet-${item}.html`);
          writeFileSync(page, html);
          await app.send("Emulation.setDeviceMetricsOverride", { width: 2400, height: 1200, deviceScaleFactor: 1, mobile: false });
          await app.send("Page.navigate", { url: pathToFileURL(page).href });
          await app.until(`document.readyState === 'complete' && [...document.images].every((i) => i.complete)`, 15_000);
          const g = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: true });
          writeFileSync(join(root, `sheet-${item}.png`), Buffer.from(g.data, "base64"));
        }
      } catch (e) {
        notes.push(`contact sheets: ${String(e?.message ?? e).slice(0, 200)}`);
      }
    }
    await app.close();
  }
}

writeFileSync(join(root, "notes.json"), J({ taken, notes, faults }, null, 2));
console.log(`${taken.length} pictures, ${faults.length} faults`);
for (const f of faults) console.log(`FAULT ${f}`);
process.exit(faults.length ? 1 : 0);
