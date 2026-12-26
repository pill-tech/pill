// Wave AMN-3's pictures for the UI Quality Gate's Step 3 (itm_01MA0AZD8MY2HKFNEXYYJHGFQP): Agent-Managed servers in
// Settings, Places (none, then two integrations' rows under Cloud sandboxes and never under Machines), Cloud
// sandboxes, an integration's own page (a running persistent server and a paused ephemeral one, the Disconnect
// confirm, the page once its last server is disconnected), a thread on one (its header and composer: the pill, never a
// place picker), and a Cloud/VPS profile's "Agent-managed sandboxes" choice. At the desktop (1440x900, a mouse), a
// tablet (834x1194, a finger) and a phone (390x844, a finger), each in Ink (dark) and Paper (light).
//
// Against a real hub, seeded as an agent and the member make it: a project and its thread, Hetzner Cloud and Proxmox
// connected with a profile each, `agent_node.attach` (outbound join) asked by the thread's seat (PILL_HUB_DEMO_SEATS=1),
// the member's yes, and a stand-in node joining with the one-use token it gave. Each view's geometry and words are
// measured too (nothing past the screen, no mid-dot, no raw id, no retired word, 44px targets under a finger): it exits 1
// when any is wrong. Needs the release `pill-hub` and stand-in node (`npm -C ../sync run stand-in`) and the built app.
//   CHROME=… node test/amn3-visual-qa.mjs <folder>     (SHOTS_VIEWS=desktop,phone to take fewer)

import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { HUB } from "./deliverables-seed.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const NODE = resolve(here, "../../../target/release/examples/stand_in_node");
const out = resolve(process.argv[2] ?? "amn3-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([v]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(v));
const MODES = [
  ["ink", "dark"],
  ["paper", "light"],
];
const IDS = /\b(?:nod|thr|prj|sbx|plc)_[0-9A-HJKMNP-TV-Z]{10,}|\bnode:\S/;
const RETIRED = /\bNodes?\b/;

let failed = 0;
const results = [];
const check = (what, ok, got) => {
  console.log(`${ok ? "ok" : "FAIL"} ${what}${got === undefined || ok ? "" : `: ${J(got)}`}`);
  results.push({ what, ok: !!ok, got });
  if (!ok) failed++;
};
const taken = [];

/** A command as the member, or as a thread's seat. Its answer, or `{ ok: false, said }`. */
function cmd(hub, name, args, thread) {
  try {
    const o = JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...(thread ? ["--as-thread-id", thread] : []), "--data", hub], { stdio: ["ignore", "pipe", "pipe"], timeout: 30_000 }).toString());
    return o;
  } catch (e) {
    const said = `${e.stdout ?? ""}${e.stderr ?? ""}`;
    try {
      return { ok: false, said, ...JSON.parse(String(e.stdout || "{}")) };
    } catch {
      return { ok: false, said };
    }
  }
}
const outputOf = (o) => o?.result?.output ?? o?.output ?? null;
const idIn = (v, prefix) => J(v).match(new RegExp(`"(${prefix}_[0-9A-HJKMNP-TV-Z]{26})"`))?.[1] ?? null;
const rows = (hub, kind) => {
  const o = JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub], { timeout: 20_000 }).toString());
  return (Array.isArray(o) ? o : (o?.result ?? [])).map((r) => r?.row ?? r);
};
const CROCKFORD = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const newNodeId = () => `nod_01JD${Array.from({ length: 22 }, () => CROCKFORD[Math.floor(Math.random() * 32)]).join("")}`;

/**
 * One server attached as an agent attaches it: asked by the thread, answered yes by the member, then joined by a
 * stand-in node with the token. Its node id, once its row says it is Agent-Managed.
 */
async function attach(app, kids, thread, a) {
  const asked = cmd(app.hub, "agent_node.attach", { integration_id: a.integration, profile: "work", label: a.label, purpose: a.purpose, transport: "outbound_join", host_display: a.host, external_id: a.external, persistent: a.persistent }, thread);
  const ask = outputOf(asked)?.ask;
  let token = outputOf(asked)?.token ?? null;
  if (!token && ask?.id) {
    const part = ask.parts?.[0]?.id;
    const yes = cmd(app.hub, "ask.answer", { ask: ask.id, part, value: { kind: "yes" } });
    token = outputOf(yes)?.token ?? null;
    if (!token) throw new Error(`${a.label}: no token on yes: ${J(yes).slice(0, 600)}`);
  }
  if (!token) throw new Error(`${a.label}: not attached: ${J(asked).slice(0, 800)}`);
  const id = newNodeId();
  const key = `${"k".repeat(24)}${id.slice(-16)}`;
  const nodesAt = readFileSync(join(app.hub, "nodes.addr"), "utf8").trim();
  const kid = spawn(NODE, ["--hub", nodesAt, "--node", id, "--key", key, "--join", token, "--machine", a.machine, "--os", a.os], { stdio: ["pipe", "ignore", "ignore"] });
  kids.push(kid);
  for (let i = 0; i < 100; i++) {
    const n = rows(app.hub, "node").find((x) => x.agent_managed?.label === a.label && !x.revoked);
    if (n) return n.id;
    await wait(200);
  }
  throw new Error(`${a.label}: never joined`);
}

const go = (app, screen, project = null) => app.run(`__pill.go({ project: ${J(project)}, screen: ${J(screen)} })`);
const settings = (app, area, ...path) => go(app, { kind: "settings-page", area, ...(path.length ? { path } : {}) });
const PAGE = `!!document.querySelector('.us-page #us-t')?.textContent`;
const setMode = async (app, m) => {
  await app.run(`(() => { document.documentElement.dataset.mode = ${J(m)}; document.querySelectorAll('.scr').forEach((s) => (s.dataset.mode = ${J(m)})); return true; })()`);
  await wait(300);
};
async function shoot(app, name) {
  await wait(450);
  const file = join(out, `${name}.png`);
  await app.shot(file);
  taken.push(file);
}

/** What a screen shows, measured in the page: overflow, its words, and finger targets in a scope. */
const MEASURE = (scope) => `(() => {
  const root = document.querySelector(${J(scope)}) ?? document.body;
  const text = root.innerText ?? '';
  const targets = [...root.querySelectorAll('button, a[href], [role="button"], select')].filter((e) => e.getClientRects().length && getComputedStyle(e).visibility !== 'hidden');
  // As layout-lint measures a finger's target: its box, or the press area around it (a probe 22px from its centre each
  // way still lands on it), at least 44 square.
  const hits = (e, x, y) => { const at = document.elementFromPoint(x, y); return !!at && (at === e || e.contains(at)); };
  const small = targets
    .map((e) => {
      const r = e.getBoundingClientRect();
      const cx = r.left + r.width / 2, cy = r.top + r.height / 2;
      const ok = (r.height >= 44 || (hits(e, cx, cy - 21.5) && hits(e, cx, cy + 21.5))) && (r.width >= 44 || (hits(e, cx - 21.5, cy) && hits(e, cx + 21.5, cy)));
      return { t: (e.getAttribute('aria-label') || e.textContent || '').trim().slice(0, 40), h: Math.round(r.height * 10) / 10, w: Math.round(r.width * 10) / 10, ok };
    })
    .filter((x) => !x.ok);
  return { over: document.documentElement.scrollWidth - innerWidth, text, small };
})()`;

async function measure(app, tag, scope, finger, { targets = true } = {}) {
  const g = await app.run(MEASURE(scope));
  check(`${tag}: nothing past the screen`, g.over <= 1, g.over);
  check(`${tag}: no mid-dot`, !/·/.test(g.text), (g.text.match(/.{0,24}·.{0,24}/) ?? [])[0]);
  check(`${tag}: no raw id`, !IDS.test(g.text), (g.text.match(IDS) ?? [])[0]);
  check(`${tag}: no retired word`, !RETIRED.test(g.text), (g.text.match(/.{0,24}\bNodes?\b.{0,24}/) ?? [])[0]);
  check(`${tag}: no (default)`, !/\(default\)/i.test(g.text));
  if (finger && targets) check(`${tag}: finger targets 44px or more`, g.small.length === 0, g.small.slice(0, 6));
  return g;
}

const SERVERS = [
  { integration: "hetzner-cloud", label: "web-prod-1", purpose: "Serve the storefront", host: "203.0.113.7", external: "4712", persistent: true, machine: "cx32", os: "Ubuntu 24.04" },
  { integration: "hetzner-cloud", label: "ci-runner-2", purpose: "Run the storefront's checks", host: "203.0.113.8", external: "4713", persistent: false, machine: "cx22", os: "Debian 12" },
  { integration: "proxmox", label: "lab-vm-3", purpose: "Try the database upgrade", host: "lab-3.lan", external: "103", persistent: false, machine: "lab-3", os: "Ubuntu 24.04" },
];

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, hover: !finger, scale: 1 });
  const kids = [];
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: finger });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });

    // 1a. Places with none: no row, no chrome of its own.
    await settings(app, "places");
    await app.until(PAGE, 20_000);
    await app.until(`!!document.querySelector('section[data-sec-name="Cloud sandboxes"]')`, 15_000);
    check(`${view}: none attached, no Agent Managed row`, (await app.run(`document.querySelectorAll('.amn-row').length`)) === 0);
    for (const [m, word] of MODES) {
      await setMode(app, m);
      await app.run(`(() => { document.querySelector('section[data-sec-name="Cloud sandboxes"]')?.scrollIntoView({ block: 'center' }); return true; })()`);
      await shoot(app, `${view}-${word}-1a-places-none`);
    }

    // The seed: a project, its thread, two integrations with a profile each, three servers attached.
    const project = idIn(cmd(app.hub, "project.create", { name: "Storefront" }), "prj");
    const thread = idIn(cmd(app.hub, "thread.create", { title: "Provision the storefront servers", project, harness: "claude-code" }), "thr");
    if (!project || !thread) throw new Error(`seed: ${J({ project, thread })}`);
    for (const integration of ["hetzner-cloud", "proxmox"]) {
      const c = cmd(app.hub, "integration.connect", { integration_id: integration });
      const p = cmd(app.hub, "integration.profile_add", { integration_id: integration, name: "Work" });
      console.log(`seed ${integration}: connect ${c.ok !== false ? "ok" : c.said?.slice(0, 300)}; profile ${p.ok !== false ? "ok" : p.said?.slice(0, 300)}`);
    }
    // A new profile starts unchecked; these stand for ones already signed in.
    const signed = signInSeeded(HUB, app.hub);
    if (signed.refused.length) throw new Error(`seed: sign in: ${J(signed.refused)}`);
    const ids = {};
    for (const s of SERVERS) ids[s.label] = await attach(app, kids, thread, s);
    const paused = cmd(app.hub, "node.pause", { node: ids["ci-runner-2"] });
    check(`${view}: ci-runner-2 paused`, paused.ok !== false, paused.said);
    const aimed = cmd(app.hub, "thread.set_target", { thread, target: `node:${ids["web-prod-1"]}` }, thread);
    check(`${view}: the thread runs on web-prod-1`, aimed.ok !== false, aimed.said?.slice(0, 400));
    const hetzner = rows(app.hub, "node").find((n) => n.id === ids["web-prod-1"])?.agent_managed?.integration_id ?? "hetzner-cloud";
    const proxmox = rows(app.hub, "node").find((n) => n.id === ids["lab-vm-3"])?.agent_managed?.integration_id ?? "proxmox";

    // 1b. Places: the integrations' rows under Cloud sandboxes, never under Machines.
    await settings(app, "places");
    await app.until(`document.querySelectorAll('section[data-sec-name="Cloud sandboxes"] .amn-row').length === 2`, 30_000);
    const placed = await app.run(`(() => {
      const rows = [...document.querySelectorAll('section[data-sec-name="Cloud sandboxes"] .amn-row')].map((li) => li.innerText.replace(/\\s+/g, ' ').trim());
      const elsewhere = [...document.querySelectorAll('section.us-sec')].filter((s) => s.dataset.secName !== 'Cloud sandboxes').map((s) => s.innerText).join(' ');
      return { rows, elsewhere: /web-prod-1|ci-runner-2|lab-vm-3/.test(elsewhere) };
    })()`);
    check(`${view}: Hetzner Cloud 2 active, Proxmox 1 active, each Agent Managed`, placed.rows.some((r) => /Hetzner Cloud/.test(r) && /Agent Managed/.test(r) && /2 active/.test(r)) && placed.rows.some((r) => /Proxmox/.test(r) && /1 active/.test(r)), placed.rows);
    check(`${view}: no server under Machines`, !placed.elsewhere);
    for (const [m, word] of MODES) {
      await setMode(app, m);
      await measure(app, `${view} ${word} places`, ".us-page", finger, { targets: false });
      // The chip's fill shows on the page in both modes (never the ground's own colour).
      const chip = await app.run(`(() => { const c = document.querySelector('.amn-chip'); const bg = (e) => getComputedStyle(e).backgroundColor; let g = c?.parentElement; while (g && /rgba\\(0, 0, 0, 0\\)|transparent/.test(bg(g))) g = g.parentElement; return c ? { chip: bg(c), ground: g ? bg(g) : '' } : null; })()`);
      check(`${view} ${word}: the Agent Managed chip's fill stands off the ground`, !!chip && chip.chip !== chip.ground && !/rgba\(0, 0, 0, 0\)/.test(chip.chip), chip);
      await app.run(`(() => { document.querySelector('section[data-sec-name="Cloud sandboxes"]')?.scrollIntoView({ block: 'center' }); return true; })()`);
      await shoot(app, `${view}-${word}-1b-places-managed`);
    }

    // 2. Cloud sandboxes.
    await settings(app, "places", "sandboxes");
    await app.until(`document.querySelectorAll('.us-page .amn-row').length === 2`, 20_000);
    for (const [m, word] of MODES) {
      await setMode(app, m);
      await measure(app, `${view} ${word} cloud sandboxes`, ".us-page", finger, { targets: false });
      await shoot(app, `${view}-${word}-2-cloud-sandboxes`);
    }

    // 3. Hetzner Cloud's page: both servers, then the Disconnect confirm.
    await settings(app, "places", "sandboxes", "managed", hetzner);
    await app.until(`document.querySelectorAll('.us-page .amn-srv').length === 2`, 20_000);
    const facts = await app.run(`[...document.querySelectorAll('.us-page .amn-srv')].map((s) => s.innerText.replace(/\\s+/g, ' ').trim())`);
    check(`${view}: web-prod-1's facts, its label as written`, facts.some((f) => /^web-prod-1 /.test(f) && /Running/.test(f) && /Persistent/.test(f) && /Outbound join/.test(f) && /4712/.test(f) && /203\.0\.113\.7/.test(f)) && /Storefront/.test(facts.join(" ")) && /Provision the storefront servers/.test(facts.join(" ")), facts);
    check(`${view}: ci-runner-2 paused, ephemeral, with Resume`, facts.some((f) => /ci-runner-2/.test(f) && /Paused/.test(f) && /Ephemeral/.test(f) && /Resume/.test(f)), facts);
    for (const [m, word] of MODES) {
      await setMode(app, m);
      await app.run(`window.scrollTo(0, 0); document.querySelector('.us-page')?.scrollTo?.(0, 0); true`);
      await measure(app, `${view} ${word} managed page`, ".us-page .amn-srv", finger);
      await measure(app, `${view} ${word} managed page (whole)`, ".us-page", finger, { targets: false });
      await shoot(app, `${view}-${word}-3a-managed-detail`);
      await app.run(`(() => { document.querySelectorAll('.us-page .amn-srv')[1]?.scrollIntoView({ block: 'start' }); return true; })()`);
      await shoot(app, `${view}-${word}-3b-managed-paused`);
      await app.run(`(() => { const b = [...document.querySelectorAll('.us-page .amn-srv button')].find((b) => b.getAttribute('aria-label') === 'Disconnect web-prod-1'); b?.scrollIntoView({ block: 'center' }); b?.click(); return !!b; })()`);
      await app.until(`!!document.querySelector('.pcf')`, 10_000);
      const confirm = await app.run(`document.querySelector('.pcf')?.innerText ?? ''`);
      check(`${view} ${word}: the confirm says the server keeps billing`, /Disconnect web-prod-1\?/.test(confirm) && /keeps running and may still be billed until you delete it in Hetzner Cloud/.test(confirm), confirm);
      // The Confirm opens from scale .97 (places.css `.pcf[data-starting-style]`): measured once it has settled, never
      // mid-transition (a 44px button reads 42.7 while scaled).
      await app.until(`(() => { const d = document.querySelector('.pcf'); return !!d && !d.matches('[data-starting-style],[data-ending-style]') && d.getAnimations({ subtree: true }).every((a) => a.playState !== 'running'); })()`, 10_000);
      await measure(app, `${view} ${word} disconnect confirm`, ".pcf", finger);
      // The shared Confirm's buttons (places.css `.pcf .btn`): 44px under a finger, an iPad's coarse pointer too (AMN-3 FU).
      // What each foot button paints: its box less the transparent border a padding-box fill keeps off (settings2.css #19458).
      const btns = await app.run(`({ coarse: matchMedia('(pointer:coarse)').matches, scale: getComputedStyle(document.querySelector('.pcf')).scale, layout: [...document.querySelectorAll('.pcf .btn')].map((b) => b.offsetHeight), h: [...document.querySelectorAll('.pcf .btn')].map((b) => Math.round(b.getBoundingClientRect().height * 10) / 10), painted: [...document.querySelectorAll('.pcf .pcfb .btn')].map((b) => { const r = b.getBoundingClientRect(), c = getComputedStyle(b); const p = c.backgroundClip === 'padding-box' ? r.height - parseFloat(c.borderTopWidth) - parseFloat(c.borderBottomWidth) : r.height; return Math.round(p * 10) / 10; }) })`);
      console.log(`MEASURE ${view} ${word} .pcf .btn: coarse=${btns.coarse} scale=${btns.scale} layout=${J(btns.layout)} rect=${J(btns.h)} painted=${J(btns.painted)}`);
      if (finger) check(`${view} ${word}: the confirm's buttons 44px or more under a finger`, btns.h.length > 0 && btns.h.every((h) => h >= 44) && btns.layout.every((h) => h >= 44), btns);
      // Cancel and the action paint one pill height side by side, on every frame (AMN-3 FU Step 3: 36 beside 44 on a tablet).
      check(`${view} ${word}: the confirm's foot buttons paint one height`, btns.painted.length >= 2 && Math.max(...btns.painted) - Math.min(...btns.painted) <= 0.5, btns.painted);
      await shoot(app, `${view}-${word}-3c-disconnect-confirm`);
      await app.run(`(() => { const b = [...document.querySelectorAll('.pcf button')].find((b) => b.textContent.trim() === 'Cancel'); b?.click(); return !!b; })()`);
      await app.until(`!document.querySelector('.pcf')`, 10_000);
    }

    // 4. The thread on web-prod-1: the pill in its header and its composer, never a place picker.
    await go(app, { kind: "thread", id: thread }, project);
    await app.until(`!!document.querySelector('.exl-am')`, 20_000);
    const pill = await app.run(`(() => {
      const all = [...document.querySelectorAll('.exl-am')].filter((e) => e.getClientRects().length);
      const chip = document.querySelector('.exl-chip');
      return { n: all.length, words: all.map((e) => e.innerText.replace(/\\s+/g, ' ').trim()), label: all[0]?.getAttribute('aria-label') ?? '', chip: !!chip, chipButton: !!chip?.closest('button'), picker: [...document.querySelectorAll('.u-mp-place')].filter((e) => e.getClientRects().length).length };
    })()`);
    check(`${view}: the thread's pill says Hetzner Cloud, web-prod-1, Agent Managed`, pill.words.some((w) => /Hetzner Cloud/.test(w) && /web-prod-1/.test(w) && /Agent Managed/.test(w)) && !/·/.test(pill.words.join(" ")), pill);
    check(`${view}: the composer shows the pill, no place picker, not a button`, pill.chip && !pill.chipButton && pill.picker === 0, pill);
    // The header's pill: the integration's name whole wherever there is room; on a phone left out (no empty part, no
    // doubled gap), the server's label always there.
    const head = await app.run(`(() => {
      const p = document.querySelector('.thh .exw .exl-am');
      const i = p?.querySelector('.exl-i'), t = p?.querySelector('.exl-t');
      const w = (e) => (e ? Math.round(e.getBoundingClientRect().width * 10) / 10 : null);
      return p ? { shown: getComputedStyle(i).display !== 'none', cut: i.scrollWidth > i.clientWidth + 1, iw: [i.scrollWidth, i.clientWidth], label: t.textContent, labelCut: t.scrollWidth > t.clientWidth + 1, pill: w(p), exw: w(p.parentElement), line: w(p.closest('.th-q')), maxW: getComputedStyle(p).maxWidth } : null;
    })()`);
    check(`${view}: the header pill keeps the label whole and the integration's name ${view === "phone" ? "out" : "whole"}`, !!head && head.label === "web-prod-1" && !head.labelCut && (view === "phone" ? !head.shown : head.shown && !head.cut), head);
    for (const [m, word] of MODES) {
      await setMode(app, m);
      await measure(app, `${view} ${word} thread`, ".thh", finger, { targets: false });
      await shoot(app, `${view}-${word}-4-thread-runtime-pill`);
    }

    // 5. A Cloud/VPS profile: Agent-managed sandboxes, Ask first or Auto-allow.
    await settings(app, "integrations", "hetzner-cloud", "work");
    await app.until(`!!document.querySelector('#int-servers')`, 20_000);
    const seg = await app.run(`(() => { const s = document.querySelector('#int-servers')?.closest('section'); return s ? s.innerText.replace(/\\s+/g, ' ').trim() : ''; })()`);
    check(`${view}: the profile offers Agent-managed sandboxes, Ask first and Auto-allow`, /Agent-managed sandboxes/.test(seg) && /Ask first/.test(seg) && /Auto-allow/.test(seg), seg);
    for (const [m, word] of MODES) {
      await setMode(app, m);
      await app.run(`(() => { document.querySelector('#int-servers')?.closest('section')?.scrollIntoView({ block: 'center' }); return true; })()`);
      await measure(app, `${view} ${word} profile`, ".us-page", finger, { targets: false });
      await shoot(app, `${view}-${word}-5-profile-agent-sandboxes`);
    }
    // Auto-allow, pressed: the hub keeps it.
    await app.run(`(() => { const b = [...document.querySelectorAll('#int-servers ~ * button, section:has(#int-servers) button, section:has(#int-servers) [role="radio"]')].find((b) => b.textContent.trim() === 'Auto-allow'); b?.click(); return !!b; })()`);
    let allowed = false;
    for (let i = 0; i < 40 && !allowed; i++) {
      allowed = rows(app.hub, "integration_profile").some((p) => p.integration_id === "hetzner-cloud" && p.allow_agent_managed_nodes === true);
      if (!allowed) await wait(250);
    }
    check(`${view}: Auto-allow is saved on the profile`, allowed);
    // A profile of an integration whose agents attach no servers offers no such choice.
    cmd(app.hub, "integration.connect", { integration_id: "github" });
    cmd(app.hub, "integration.profile_add", { integration_id: "github", name: "Work" });
    signInSeeded(HUB, app.hub);
    await settings(app, "integrations", "github", "work");
    await app.until(PAGE, 20_000);
    await wait(1200);
    check(`${view}: GitHub's profile offers no Agent-managed sandboxes`, !(await app.run(`!!document.querySelector('#int-servers') || /Agent-managed sandboxes/.test(document.querySelector('.us-page')?.innerText ?? '')`)));

    // 3d. Proxmox's page once its one server is disconnected: the toast, then the empty page.
    await settings(app, "places", "sandboxes", "managed", proxmox);
    await app.until(`document.querySelectorAll('.us-page .amn-srv').length === 1`, 20_000);
    await app.run(`(() => { const b = [...document.querySelectorAll('.us-page .amn-srv button')].find((b) => b.getAttribute('aria-label') === 'Disconnect lab-vm-3'); b?.click(); return !!b; })()`);
    await app.until(`!!document.querySelector('.pcf')`, 10_000);
    await app.run(`(() => { const b = [...document.querySelectorAll('.pcf button')].find((b) => b.textContent.trim() === 'Disconnect'); b?.click(); return !!b; })()`);
    await app.until(`!document.querySelector('.pcf') && !!document.querySelector('.us-page .us-none')`, 20_000);
    // The toast comes with the hub's answer; on a slower frame a moment after the page has emptied.
    const TOAST = `[...document.querySelectorAll('[class*="u-toast"]')].map((t) => t.innerText).join(' ')`;
    await app.until(`/bill/i.test(${TOAST})`, 8_000).catch(() => {});
    const toastText = await app.run(TOAST);
    check(`${view}: the toast reminds the server still bills, with no id`, /bill/i.test(toastText) && !IDS.test(toastText), toastText);
    check(`${view}: lab-vm-3 revoked`, rows(app.hub, "node").some((n) => n.id === ids["lab-vm-3"] && n.revoked));
    for (const [m, word] of MODES) {
      await setMode(app, m);
      await measure(app, `${view} ${word} managed empty`, ".us-page", finger, { targets: false });
      await shoot(app, `${view}-${word}-3d-managed-empty`);
    }
    await settings(app, "places");
    await app.until(`document.querySelectorAll('section[data-sec-name="Cloud sandboxes"] .amn-row').length === 1`, 20_000);
    check(`${view}: Proxmox's row gone once none remain`, !(await app.run(`[...document.querySelectorAll('.amn-row')].some((r) => /Proxmox/.test(r.innerText))`)));
  } catch (e) {
    failed++;
    console.log(`FAIL ${view}: ${String(e.stack || e.message).slice(0, 900)}`);
  } finally {
    for (const k of kids) k.kill("SIGTERM");
    await app.close();
  }
}
writeFileSync(join(out, "checks.json"), J({ results, taken: taken.map((f) => f.slice(out.length + 1)) }, null, 1));
console.log(`shots: ${taken.length} taken in ${out}`);
console.log(failed ? `${failed} failed` : "all ok");
process.exit(failed ? 1 : 0);
