// Pictures of "Use existing sign-in on Studio" (waves/integrations #63974) for the UI quality gate's Layer 3 and the
// owner's visual sign-off: desktop (1440x900, a mouse), tablet (834x1194, a finger) and phone (390x844, a finger), Dark
// and Light, each scene's two side by side in one picture too (`<scene>-<view>.png`):
//
//   1-detected     GitHub's sheet: the CLI's sign-in found on the machine, the usual way in under it
//   2-providers    AWS's: the same over its ways in (IAM Identity Center, Access key)
//   3-verifying    pressed: the machine runs GitHub's check with the copy
//   4-connected    it passed: Connected as whom
//   5-revoked      it did not: why, nothing kept, the usual way in back
//   6-off          a hub that does not offer it: the sheet as it always was
//   7-long-name    on a phone alone: a machine named as people name theirs
//   8-pasted       on a phone alone: over a way that pastes a key (AWS's Access key), its steps and link under the "or".
//                  Netlify's sheet reads the same, and is not opened while the app holds Netlify back
//
// The real app on a real hub and a real `pill-node` (integrations-local-adopt-node.mjs). Exits 1 for a scene it could
// not reach, a page wider than its screen, words cut off, or a finger's target under 44px.
//
//   CHROME=… node test/integrations-local-adopt-shots.mjs <folder>   (SHOTS_VIEWS=desktop,tablet,phone)

import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { cmd, rows, sleep, withHubEnv } from "./integrations-live-node.mjs";
import { FEATURE, FEATURE_OFF, signedInNode } from "./integrations-local-adopt-node.mjs";

const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "integrations-local-adopt-shots");
mkdirSync(out, { recursive: true });
const missed = [];
const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));
const MODES = [["ink", "dark"], ["paper", "light"]];
const SHEET = `(document.querySelector('.u-sheet')?.innerText ?? '')`;
const FOUND = "Use existing sign-in on Studio";

const press = (app, scope, words) =>
  app.run(`(() => { const b = [...document.querySelectorAll(${J(`${scope} button`)})].find((b) => b.getClientRects().length && !b.disabled && b.textContent.trim() === ${J(words)}); if (!b) return false; b.click(); return true; })()`);

async function sheet(app, mode, integration, node, more = {}) {
  await app.send("Page.navigate", { url: "about:blank" });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: [integration] })} }), true)`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 20_000);
  await app.run(`__pill.integrations.openSetup(${J({ integration, node, ...more })})`);
  await app.until(`!!document.querySelector('.u-sheet .um-int-setup')`, 15_000);
}

async function shot(app, scene, view, tone, finger, { says = [], never = [] }) {
  const name = `${scene}-${view}-${tone}`;
  const late = await app.until(`${J(says)}.every((w) => ${SHEET}.includes(w))`, 30_000).then(() => "", () => "never said it");
  await sleep(700);
  const words = String(await app.run(SHEET));
  const seen = await app.run(`(() => {
    const drawn = (e) => { const r = e.getBoundingClientRect(); return e.getClientRects().length && r.width > 2 && r.height > 2; };
    const hidden = (e) => { for (let n = e; n && n !== document.body; n = n.parentElement) { const c = getComputedStyle(n); if (c.clipPath !== 'none' || c.visibility === 'hidden') return true; } return false; };
    const all = (q) => [...document.querySelectorAll(q)].filter((e) => drawn(e) && !hidden(e));
    return {
      wide: document.documentElement.scrollWidth - innerWidth,
      cut: all('.u-sheet :is(p, dt, dd, button, label, span, h2)').filter((e) => e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).overflow !== 'visible').map((e) => e.textContent.trim().slice(0, 40)),
      small: all('.u-sheet :is(button, select, [role=switch])').map((e) => [e.textContent.trim().slice(0, 30), Math.round(e.getBoundingClientRect().height)]).filter(([, h]) => h < 44),
    };
  })()`);
  const bad = [
    ...(late ? [`${late}: ${says.filter((w) => !words.includes(w)).join(" · ")}`] : []),
    ...never.filter((w) => words.includes(w)).map((w) => `says "${w}"`),
    ...(seen.wide > 0 ? [`${seen.wide}px too wide`] : []),
    ...(seen.cut.length ? [`cut off ${J(seen.cut)}`] : []),
    ...(finger && seen.small.length ? [`under 44px ${J(seen.small)}`] : []),
  ];
  if (bad.length) missed.push(`${name}: ${bad.join("; ")} | ${words.replace(/\s+/g, " ").slice(0, 400)}`);
  const png = await app.send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(out, `${name}.png`), Buffer.from(png.data, "base64"));
  console.log(`${name}: ${bad.length ? `FAIL ${bad.join("; ")}` : "ok"}`);
}

/** Dark beside Light, as one picture. */
async function beside(app, scene, view, width, height) {
  const img = (tone) => `<img src="data:image/png;base64,${readFileSync(join(out, `${scene}-${view}-${tone}.png`)).toString("base64")}" style="width:${width}px;height:${height}px;display:block">`;
  await app.send("Page.navigate", { url: "about:blank" });
  await sleep(150);
  await app.run(`(async () => { document.body.style.cssText = 'margin:0;display:flex;gap:24px;background:#808080'; document.body.innerHTML = ${J(img("dark") + img("light"))}; await Promise.all([...document.images].map((i) => i.decode())); return true; })()`);
  const png = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: true, clip: { x: 0, y: 0, width: width * 2 + 24, height, scale: 1 } });
  writeFileSync(join(out, `${scene}-${view}.png`), Buffer.from(png.data, "base64"));
}

function clear(app) {
  for (const p of rows(app.hub, "integration_profile").filter((p) => ["github", "aws"].includes(p.integration_id))) cmd(app.hub, "integration.profile_remove", { profile: p.id });
  for (const c of rows(app.hub, "integration_connection").filter((c) => ["github", "aws"].includes(c.integration_id))) cmd(app.hub, "integration.disconnect", { connection: c.id });
}

async function walk([view, width, height, finger], env, scenes, name = "Studio") {
  const app = await withHubEnv(env, () => openApp({ width, height, plugins: true }));
  let live;
  try {
    live = await signedInNode(app, name);
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const names = new Set();
    for (const [mode, tone] of MODES) {
      clear(app);
      await scenes({ app, live, mode, shot: (scene, o) => (names.add(scene), shot(app, scene, view, tone, finger, o)) });
    }
    for (const scene of names) await beside(app, scene, view, width, height);
  } catch (e) {
    missed.push(`${view}: ${String(e.stack ?? e).slice(0, 600)}`);
  } finally {
    await live?.stop();
    await app.close();
  }
}

for (const at of VIEWS) {
  await walk(at, FEATURE, async ({ app, live, mode, shot }) => {
    const mark = (name) => join(live.dir, name);
    await sheet(app, mode, "github", live.id);
    await shot("1-detected", { says: ["Found on", "GitHub CLI", "octocat-e2e", "Isolated on Studio", FOUND, "Get a code"] });
    await sheet(app, mode, "aws", live.id);
    await shot("2-providers", { says: ["AWS CLI", "Isolated on Studio", FOUND, "IAM Identity Center", "Access key"], never: ["AKIA"] });
    writeFileSync(mark("revoked"), "");
    await sheet(app, mode, "github", live.id);
    await app.until(`${SHEET}.includes(${J(FOUND)})`, 15_000);
    await press(app, ".um-int-adopt", FOUND);
    await shot("5-revoked", { says: ["expired or was revoked", "Check again", "Get a code"], never: [FOUND, "Connected", "HTTP 401", "Try again"] });
    rmSync(mark("revoked"));
    writeFileSync(mark("hold"), "");
    await sheet(app, mode, "github", live.id);
    await app.until(`${SHEET}.includes(${J(FOUND)})`, 15_000);
    await press(app, ".um-int-adopt", FOUND);
    await shot("3-verifying", { says: ["Verifying with GitHub"], never: ["Connected", "Get a code"] });
    rmSync(mark("hold"));
    await shot("4-connected", { says: ["octocat-e2e", "Connected", "Done"], never: [FOUND] });
    await press(app, ".u-sheet-f", "Done");
    await sleep(500);
  });
  await walk(at, FEATURE_OFF, async ({ app, live, mode, shot }) => {
    await sheet(app, mode, "github", live.id);
    await sleep(1200);
    await shot("6-off", { says: ["Get a code"], never: ["existing sign-in", "Found on"] });
  });
  if (at[0] !== "phone") continue;
  const LONG = "Abdullah’s MacBook Pro";
  await walk(at, FEATURE, async ({ app, live, mode, shot }) => {
    await sheet(app, mode, "github", live.id);
    await shot("7-long-name", { says: [`Found on ${LONG}`, `Isolated on ${LONG}`, `Use existing sign-in on ${LONG}`, "Get a code"] });
  }, LONG);
  await walk(at, FEATURE, async ({ app, live, mode, shot }) => {
    await sheet(app, mode, "aws", live.id, { provider: "access_key" });
    await shot("8-pasted", { says: ["AWS CLI", FOUND, "Access key ID", "Secret access key"], never: ["AKIA"] });
  });
}
console.log(missed.length ? `not as asked:\n  ${missed.join("\n  ")}` : "every picture as asked");
process.exit(missed.length ? 1 : 0);
