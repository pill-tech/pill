// Pictures of the sign-in sheet when no machine can keep a kind that needs the member at the machine (#40777 Note B):
// WhatsApp (a QR) opened on a connected machine, then every machine that could keep it taken away mid-sheet, so its
// fields give way to nowhere's note, as they do for a member whose last machine goes. The UI quality gate's screenshot
// pack (engineering/ui-quality-gate, Layer 3), with what the note says and where it stands, for the owner's copy and
// visual sign-off. At a desktop's 1440x900 (a mouse), an iPad's 834x1194 and a phone's 390x844 (a finger), in Ink and
// Paper. Not a test: it says what it could not reach and goes on.
//
//   CHROME=… node test/integrations-nowhere-screen-shots.mjs <folder>
//
// The demo's machines: Studio server (connected) and Home server (came and went, so offline). Every machine but the
// Home server is revoked through the hub's own command, as a member removes one: the list keeps one machine, and none
// of it can keep WhatsApp.

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const out = resolve(process.argv[2] ?? "integrations-nowhere-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const missed = [];
const taken = [];
const geometry = {};
let stops = 0;

const cmd = (hub, name, args) => {
  try {
    return JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
  } catch (e) {
    return { ok: false, error: String(e.stderr || e.message).slice(0, 300) };
  }
};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);

const settings = (app, ...path) => app.run(`__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", ...(path.length ? { path } : {}) })} })`);
const TITLE = `(document.querySelector('.us-page #us-t')?.textContent.trim() ?? '')`;
const MAIN = `document.querySelector('.um-int-sheet .um-int-setup-main')`;
const NOTE = `${MAIN}?.querySelector(':scope > .u-note.fault')`;

/** What the sheet says and where its parts stand: the note against the column, the held fields hidden, the foot. */
const GEO = `(() => {
  const R = (e) => (e ? e.getBoundingClientRect() : null);
  const r = (n) => Math.round(n * 10) / 10;
  const sheet = document.querySelector('.um-int-sheet');
  const main = ${MAIN};
  if (!sheet || !main) return null;
  const note = ${NOTE};
  const held = main.querySelector(':scope > .um-int-setup-held');
  const live = document.querySelector('.um-int-setup > [aria-live]');
  const foot = [...sheet.querySelectorAll('.u-sheet-f .u-btn')].map((b) => b.textContent.trim());
  return {
    at: document.documentElement.dataset.uAt ?? null,
    coarse: matchMedia('(pointer: coarse)').matches,
    note: note?.textContent.trim() ?? null,
    noteToColumn: note ? r(R(note).left - R(main).left) : null,
    noteW: note ? r(R(note).width) : null,
    heldHidden: held ? held.hidden && held.inert : null,
    live: live ? { said: live.textContent, drawn: getComputedStyle(live).display !== 'none' } : null,
    foot,
    focusInSheet: sheet.contains(document.activeElement) && !document.activeElement.closest('[hidden]'),
    overflowX: document.scrollingElement.scrollWidth > innerWidth,
  };
})()`;

async function shot(app, name, ready, tag) {
  const key = `${name}-${tag}`;
  try {
    await app.until(ready, 15_000);
    await wait(450);
    const file = join(out, `${key}.png`);
    await app.shot(file);
    taken.push(file);
    geometry[key] = await app.run(GEO);
  } catch (e) {
    missed.push(`${key}: ${String(e.message ?? e).slice(0, 200)}`);
  }
}

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["ipad-port", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));

const open = async (app, mode, wanted) => {
  await app.send("Page.navigate", { url: "about:blank" });
  await wait(300);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await wait(400);
  if (wanted && !(await app.run(`matchMedia('(pointer: coarse)').matches`))) missed.push(`${mode}: no coarse pointer where one was wanted`);
};

// Each view and mode on a hub of its own: a revoked machine never comes back, so the sheet is opened on a fresh one.
for (const [view, width, height, finger] of VIEWS) {
  for (const mode of ["ink", "paper"]) {
    const tag = `${view}-${mode === "ink" ? "dark" : "light"}`;
    const app = await openApp({ width, height, plugins: true, hover: !finger });
    try {
      if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      await open(app, mode, finger);
      await settings(app, "wacli");
      const connect = `document.querySelector('.us-page .um-int-intro .um-int-connect')`;
      try {
        await app.until(`${TITLE} === "WhatsApp" && !!${connect}`, 15_000);
      } catch (e) {
        missed.push(`${tag}: no Connect on WhatsApp's page: ${String(e.message ?? e).slice(0, 160)}`);
        continue;
      }
      await app.run(`${connect}.click()`);
      // Before: the sheet as it opens, on a machine that can keep it.
      // Runs on is drawn once the machines have come, so the picture is never of a sheet still waiting for them.
      await shot(app, "sheet-whatsapp-open", `!!${MAIN} && !${NOTE} && !!document.querySelector('.um-int-sheet .um-int-setup-on')`, tag);
      // Every machine that could keep it goes: only the Home server (offline) is left in the list.
      const nodes = rows(app.hub, "node").filter((n) => !n.revoked && !n.sandbox);
      const kept = nodes.find((n) => /home/i.test(String(n.name)));
      if (!kept) missed.push(`${tag}: no Home server to keep in the list (${nodes.map((n) => n.name).join(", ")})`);
      for (const n of nodes.filter((n) => n !== kept)) {
        const o = cmd(app.hub, "node.revoke", { node: n.id });
        if (o?.ok === false || o?.result?.ok === false) missed.push(`${tag}: revoke ${n.name}: ${J(o).slice(0, 200)}`);
      }
      await shot(app, "sheet-whatsapp-nowhere", `/needs a connected .+ with a screen\\./.test(${NOTE}?.textContent ?? '')`, tag);
      // A revoked Studio server is never started again, and the demo goes on (Review 1 P2-1): never "Stopping the demo".
      await wait(2000);
      if (/Stopping the demo/.test(app.demoLog())) (stops++, missed.push(`${tag}: the demo stopped after the machines were revoked`));
    } catch (e) {
      missed.push(`${tag}: ${String(e.message ?? e).slice(0, 300)}`);
    } finally {
      await app.close();
    }
  }
}

writeFileSync(join(out, "geometry.json"), J({ taken: taken.map((f) => f.slice(out.length + 1)), missed, geometry }, null, 1));
console.log(`shots: ${taken.length} taken in ${out}`);
console.log(`demo stops: ${stops}`);
for (const [k, g] of Object.entries(geometry)) console.log(`geo ${k}: ${J(g)}`);
if (missed.length) console.log(`shots: not taken:\n  ${missed.join("\n  ")}`);
