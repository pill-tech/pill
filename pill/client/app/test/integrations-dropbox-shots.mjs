// Pictures of the built-in Dropbox integration in the real app, for the UI quality gate's Layer 3
// (engineering/ui-quality-gate) and the owner's sign-off, at desktop (1440x900, a mouse), tablet (834x1194, a finger)
// and phone (390x844, a finger), in Ink (dark) and Paper (light), against the branch's own hub and stand-in node:
//
//   a-catalog   its row on the Files, Notes & Documents shelf
//   a2-detail   its own page, before Connect is pressed, pointing at Dropbox Sign for signatures (`instead`)
//   a3-sign     where that link goes, pressed: Dropbox Sign's own page
//   b-connect   its Connect sheet, before anything is pressed
//   c-paste     Dropbox's page open: the address to paste back (the manifest pins it)
//
// The hub's hosted sign-in calls are answered in the page, as integrations-remote-mcp-oauth-shots.mjs answers them:
// nothing reaches Dropbox and no tab opens. Exits 1 when a picture is not as asked.
//
//   CHROME=… node test/integrations-dropbox-shots.mjs <folder>     (SHOTS_VIEWS=desktop,tablet,phone)

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";

// The sheet where the member brings the address back: every hub catches it itself now, unless told not to.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "-oauth_loopback_capture" });

const out = resolve(process.argv[2] ?? "/tmp/dropbox-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const REDIRECT = "http://127.0.0.1:51136/callback";
const missed = [];
const notes = [];

const STUB = `(() => {
  window.open = () => null;
  const answers = {
    "integration.remote_mcp_oauth_start": { kind: "integration_remote_mcp_oauth_started", flow_id: "rmf_shots", authorize_url: "https://www.dropbox.com/oauth2/authorize?state=shots", redirect_uri: ${J(REDIRECT)}, callback_mode: "paste", expires_in_secs: 600 },
    "integration.remote_mcp_oauth_poll": { kind: "integration_remote_mcp_oauth", flow_id: "rmf_shots", state: "pending" },
    "integration.remote_mcp_oauth_cancel": { kind: "integration_remote_mcp_oauth_cancelled", flow_id: "rmf_shots", cancelled: true },
  };
  const Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    postMessage(m, ...rest) {
      const output = m && m.op === "cmd" ? answers[m.name] : undefined;
      if (!output) return super.postMessage(m, ...rest);
      setTimeout(() => this.dispatchEvent(new MessageEvent("message", { data: { op: "answer", answer: { id: m.id, ok: true, rev: 0, output } } })), 40);
    }
  };
})();`;

const text = (scope) => `(document.querySelector(${J(scope)})?.innerText ?? '')`;
/** The Dropbox row of the open shelf. */
const ROW = `[...document.querySelectorAll('#um-int-shelf .um-int-row')].find((r) => /^Dropbox\\b/.test((r.innerText || '').trim()))`;

async function shot(app, name, tag, { ready, scope, must }) {
  const file = `${name}-${tag}.png`;
  const late = await app.until(ready, 15_000).then(() => "", () => "not ready in 15s");
  await wait(500);
  const words = String(await app.run(text(scope)));
  const sideways = await app.run(`document.documentElement.scrollWidth - innerWidth`);
  const g = await app.send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(out, file), Buffer.from(g.data, "base64"));
  const bad = [...(late ? [late] : []), ...must.filter((m) => !words.includes(m)).map((m) => `missing "${m}"`), ...(sideways > 0 ? [`sideways ${sideways}px`] : [])];
  notes.push(`${file}: ${bad.length ? `FAIL ${bad.join("; ")}` : "ok"}`);
  if (bad.length) {
    notes.push(`  it said: ${words.replace(/\s+/g, " ").slice(0, 900)}`);
    missed.push(file);
  }
}

async function walk(app, tag, mode) {
  await app.send("Page.navigate", { url: "about:blank" });
  await wait(300);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await app.run(`(__pill.go({ project: null, screen: { kind: "settings-page", area: "integrations" } }), true)`);
  await app.until(`!!document.querySelector('#um-int-tab-files_documents')`, 20_000);
  await app.run(`(document.querySelector('#um-int-tab-files_documents').click(), true)`);
  await app.until(`!!(${ROW})`, 10_000).catch(() => {});
  await app.run(`(() => { (${ROW})?.scrollIntoView({ block: 'center' }); return true; })()`);
  await shot(app, "a-catalog", tag, { ready: `!!(${ROW})`, scope: "#um-int-shelf", must: ["Dropbox", "Files, folders, shared links and file requests"] });

  await app.run(`(__pill.go({ project: null, screen: { kind: "settings-page", area: "integrations", path: ["dropbox"] } }), true)`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 20_000);
  await wait(300);
  await shot(app, "a2-detail", tag, { ready: `!!document.querySelector('.us-page .um-int-about')`, scope: ".us-page", must: ["Files, folders, shared links and file requests.", "brings back earlier versions", "To get documents signed, use Dropbox Sign.", "mcp.dropbox.com"] });
  await app.run(`(document.querySelector('.us-page a[data-k="instead"]')?.click(), true)`);
  await shot(app, "a3-sign", tag, { ready: `document.querySelector('.us-page #us-t')?.textContent?.trim() === 'Dropbox Sign' && location.hash.endsWith('/settings/integrations/dropbox-sign')`, scope: ".us-page", must: ["Dropbox Sign", "Signature requests, templates and signed PDFs"] });
  await app.run(`(__pill.go({ project: null, screen: { kind: "settings-page", area: "integrations", path: ["dropbox"] } }), true)`);
  await app.until(`document.querySelector('.us-page #us-t')?.textContent?.trim() === 'Dropbox'`, 20_000);
  await app.run(`__pill.integrations.openSetup({ integration: "dropbox" })`);
  await shot(app, "b-connect", tag, { ready: `${text(".u-sheet")}.includes('Continue to Dropbox')`, scope: ".u-sheet", must: ["mcp.dropbox.com", "Continue to Dropbox"] });

  // A person's own press (`userGesture`): after a script's bare click() the sheet says the page is still to be opened.
  await app.send("Runtime.evaluate", { expression: `(() => { const b = [...document.querySelectorAll('.u-sheet button')].find((b) => /^Continue to Dropbox$/.test((b.textContent || '').trim())); b?.click(); return !!b; })()`, returnByValue: true, userGesture: true });
  await shot(app, "c-paste", tag, { ready: `!!document.querySelector('.u-sheet input[type=url]')`, scope: ".u-sheet", must: ["Waiting for sign-in", "www.dropbox.com", "Address you were sent to", "Finish", "Stop waiting"] });
  await app.run(`(() => { const b = [...document.querySelectorAll('.u-sheet button')].find((b) => /^Stop waiting$/.test((b.textContent || '').trim())); b?.click(); return !!b; })()`);
  await wait(600);
}

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, plugins: true });
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB });
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of ["ink", "paper"]) await walk(app, `${view}-${mode === "ink" ? "dark" : "light"}`, mode);
  } catch (e) {
    missed.push(`${view}: ${String(e.message ?? e).slice(0, 300)}`);
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, "notes.txt"), `${[...notes, ...missed.map((m) => `not as asked: ${m}`)].join("\n")}\n`);
console.log(notes.join("\n"));
console.log(missed.length ? `shots: not as asked: ${missed.join("; ")}` : "shots: every picture as asked");
process.exit(missed.length ? 1 : 0);
