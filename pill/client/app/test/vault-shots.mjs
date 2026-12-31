#!/usr/bin/env node
// The vault's contact sheet (VC-3, VS-3; UI Quality Gate, layer 3): the `pill.link/secret` form (a card, a password, a
// one-time code, a custom secret, an API key; filled, refused, confirmed, saved), a `secret` part asking for a typed
// secret on its Inbox page and in its thread's card, a `spend` part's card badge (Inbox and thread), and Settings >
// Vault with a project's Cards (VS-3R: the list under each tab with its search and its strip over 530 entries, an entry's
// page of each kind, five sources' pages, the conflict sheet, Disconnect, Add, Edit, and connecting each of the seven
// managers in three steps), at Desktop
// (1440x900, mouse), Tablet (834x1194, finger) and Phone (390x844, finger), in Dark (ink) and Light (paper). Drawn by
// the lab (test/vault-lab.mjs: the real components and the app's stylesheets, the hub stood in), so no hub is needed.
// Each frame is measured: no sideways scroll; no panel within 8px of the viewport's sides; on a finger every control
// at least 44px tall; no mid-dot; no status dot; no orange outside the logo; no error said by the page.
// The findings go to `audit.json` beside the shots; any is a failure (exit 1).
//
//   CHROME=/path/to/chrome node test/vault-shots.mjs --out /tmp/vault-shots [--frames desk,tablet,phone]
//     [--modes ink,paper] [--only form-card,vault-list]

import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { mkdtemp } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { freePort, HOVER_FLAGS, evalInSession } from "./browser.mjs";
import { vaultLabServer } from "./vault-lab.mjs";

const argv = process.argv.slice(2);
const flag = (name, fallback) => (argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : fallback);
const OUT = flag("out", "/tmp/vault-shots");
const ONLY_FRAMES = flag("frames", "desk,tablet,phone").split(",");
const ONLY_MODES = flag("modes", "ink,paper").split(",");
const ONLY = flag("only", "").split(",").filter(Boolean);
mkdirSync(OUT, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;

const FRAMES = [
  { name: "desk", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
const MODES = ["ink", "paper"].filter((m) => ONLY_MODES.includes(m));
const SHOTS = [
  // (a) the `/secret` form
  ["form-card", { surface: "form", kind: "card", state: "form" }],
  ["form-card-filled", { surface: "form", kind: "card", state: "filled" }],
  ["form-card-errors", { surface: "form", kind: "card", state: "errors" }],
  ["form-password-filled", { surface: "form", kind: "password", state: "filled" }],
  ["form-totp-filled", { surface: "form", kind: "totp", state: "filled" }],
  ["form-custom", { surface: "form", kind: "custom", state: "form" }],
  ["form-api-key", { surface: "form", kind: "api_key", state: "form" }],
  ["form-relay-confirm", { surface: "form", state: "confirm" }],
  ["form-done", { surface: "form", state: "done" }],
  ["form-link-expired", { surface: "form", state: "fault" }],
  // (b) Inbox and thread: a typed `secret` part, a `spend` part's card
  ["inbox-secret-card", { surface: "ask", kind: "card", at: "inbox", fill: "1" }],
  ["inbox-secret-totp", { surface: "ask", kind: "totp", at: "inbox" }],
  ["thread-secret-password", { surface: "ask", kind: "password", at: "card" }],
  ["thread-secret-custom", { surface: "ask", kind: "custom", at: "card" }],
  ["inbox-spend-card", { surface: "spend", at: "inbox" }],
  ["thread-spend-card", { surface: "spend", at: "card" }],
  // (c) Settings > Vault: the list under each tab (530 entries, a page of 100), its search, one source's entries, and the
  // strip over it (three sources that need their owner, one, a vault with no source yet).
  ["vault-list", { surface: "vault" }],
  ["vault-list-one-need", { surface: "vault", need: "one" }],
  ["vault-list-well", { surface: "vault", need: "none" }],
  ["vault-list-no-sources", { surface: "vault", nosources: "1" }],
  ["vault-passwords", { surface: "vault", tab: "passwords" }],
  ["vault-cards", { surface: "vault", tab: "cards" }],
  ["vault-keys", { surface: "vault", tab: "keys" }],
  ["vault-sources", { surface: "vault", tab: "sources" }],
  ["vault-search", { surface: "vault", q: "github" }],
  ["vault-search-none", { surface: "vault", q: "no-such-login" }],
  ["vault-one-source", { surface: "vault", source: "vs_kpx01" }],
  ["vault-empty", { surface: "vault", empty: "1" }],
  ["vault-empty-sources", { surface: "vault", empty: "1", tab: "sources" }],
  ["vault-read-failed", { surface: "vault", fault: "1" }],
  ["vault-line-down", { surface: "vault", offline: "1", line: "offline" }],
  // A hub with password manager sync off (`feat:vault_sync_ui` not in its welcome): the vault as it is without it.
  ["vault-sync-off", { surface: "vault", gate: "off" }],
  ["login-sync-off", { surface: "vault", gate: "off", path: "GITHUB_LOGIN" }],
  ["vault-add-menu", { surface: "vault", menu: "add" }],
  ["vault-add-card", { surface: "vault", add: "card", fill: "1" }],
  ["vault-add-password", { surface: "vault", add: "password", fill: "1" }],
  ["vault-add-code", { surface: "vault", add: "totp" }],
  ["vault-replace-confirm", { surface: "vault", add: "card", fill: "1", save: "1" }],
  // An entry's page: a card always allowed under a limit, one that asks, a password kept by hand, a code, an API key.
  ["entry-card-allowed", { surface: "vault", path: "TRAVEL_CARD" }],
  ["entry-card-asks", { surface: "vault", path: "OPS_AMEX" }],
  ["entry-password", { surface: "vault", path: "GITHUB_LOGIN" }],
  ["entry-code", { surface: "vault", path: "AWS_ROOT_TOTP" }],
  ["entry-api-key", { surface: "vault", path: "STRIPE_SECRET_KEY" }],
  ["project-cards", { surface: "project" }],
  // "Available to projects" off: the one always allowed stands, set back to asking it still does; one that waits for the
  // Vault password.
  ["project-cards-unlisted", { surface: "project", unlisted: "1" }],
  ["project-cards-kept", { surface: "project", unlisted: "1", asks: "1" }],
  ["project-cards-paused", { surface: "project", unlisted: "1", lock: "1" }],
  // A synced login's: in conflict, following its source, with a policy of its own; Edit; a conflict of a pull-only one.
  ["login-synced", { surface: "vault", path: "1p/github" }],
  ["login-from-source", { surface: "vault", path: "apw/stripe-0" }],
  ["login-own-policy", { surface: "vault", path: "apw/stripe-0", own: "1" }],
  ["login-reset-to-default", { surface: "vault", path: "apw/stripe-0", own: "1", unset: "1" }],
  ["login-edit", { surface: "vault", path: "kpx/stripe-0", edit: "1" }],
  ["login-edit-apple", { surface: "vault", path: "apw/stripe-0", edit: "1" }],
  ["login-edit-by-hand", { surface: "vault", path: "GITHUB_LOGIN", edit: "1" }],
  ["login-conflict-sheet", { surface: "vault", path: "1p/github", resolve: "1" }],
  ["login-pull-only", { surface: "vault", path: "kpx/bank-portal", pull: "1" }],
  ["login-conflict-pull-only", { surface: "vault", path: "kpx/bank-portal", resolve: "1", pull: "1" }],
  // (d) A source's page: two-way with changes to send and a conflict; a Mac; held; behind on two machines; paused.
  ["source-1password", { surface: "vault", src: "vs_1p01" }],
  ["source-1password-held", { surface: "vault", src: "vs_1p01", held: "1" }],
  ["source-1password-remove", { surface: "vault", src: "vs_1p01", held: "1", remove: "1" }],
  ["source-apple", { surface: "vault", src: "vs_apw01" }],
  ["source-bitwarden-halted", { surface: "vault", src: "vs_bw01" }],
  ["source-keepassxc-behind", { surface: "vault", src: "vs_kpx01" }],
  ["source-proton-paused", { surface: "vault", src: "vs_pp01" }],
  // Its conflicts: one the manager takes a change for, as the hub tells it; one gone from its source; one compared with
  // the manager's own metadata (drawn when the hub sends it, which it does not yet).
  // Kept where its manager does not run: what moves it, from its page and from the list's strip.
  ["source-misplaced-cloud", { surface: "vault", src: "vs_bw01", mis: "vs_bw01" }],
  ["source-misplaced-mac", { surface: "vault", src: "vs_apw01", mis: "vs_apw01" }],
  ["source-move-cloud", { surface: "vault", src: "vs_bw01", mis: "vs_bw01", move: "1" }],
  ["source-move-mac", { surface: "vault", src: "vs_apw01", mis: "vs_apw01", move: "1" }],
  ["source-move-no-mac", { surface: "vault", src: "vs_apw01", mis: "vs_apw01", move: "1", nomac: "1" }],
  ["source-move-file", { surface: "vault", src: "vs_kpx01", mis: "vs_kpx01", move: "1" }],
  ["vault-list-misplaced", { surface: "vault", need: "one", mis: "vs_bw01" }],
  ["vault-sources-misplaced", { surface: "vault", tab: "sources", mis: "vs_apw01" }],
  ["source-conflict-sheet", { surface: "vault", src: "vs_kpx01", resolve: "1" }],
  ["source-conflict-gone", { surface: "vault", src: "vs_kpx01", resolve: "1", gone: "1" }],
  ["source-conflict-compared", { surface: "vault", src: "vs_kpx01", resolve: "1", upstream: "1" }],
  ["source-conflict-alike", { surface: "vault", src: "vs_kpx01", resolve: "1", upstream: "same" }],
  ["source-conflict-paths", { surface: "vault", src: "vs_kpx01", resolve: "1", upstream: "path" }],
  ["source-disconnect", { surface: "vault", src: "vs_kpx01", disconnect: "1" }],
  ["source-disconnect-live-fetch", { surface: "vault", src: "vs_pp01", disconnect: "1" }],
  ["source-credential-bitwarden", { surface: "vault", src: "vs_bw01", cred: "1" }],
  ["source-credential-keepassxc", { surface: "vault", src: "vs_kpx01", cred: "1" }],
  // Connect a password manager: each one offered, each one's connect step, and the sync step.
  ["wizard-1-pick", { surface: "vault", wizard: "1" }],
  ["wizard-2-1password", { surface: "vault", wizard: "1", provider: "onepassword", step: "2", fill: "1" }],
  ["wizard-2-1password-mac", { surface: "vault", wizard: "1", provider: "onepassword", step: "2", way: "op_desktop" }],
  ["wizard-2-bitwarden", { surface: "vault", wizard: "1", provider: "bitwarden", step: "2" }],
  ["wizard-2-bitwarden-secrets", { surface: "vault", wizard: "1", provider: "bitwarden", step: "2", way: "bw_secrets", fill: "1" }],
  ["wizard-2-proton", { surface: "vault", wizard: "1", provider: "proton_pass", step: "2" }],
  ["wizard-2-keeper", { surface: "vault", wizard: "1", provider: "keeper", step: "2" }],
  ["wizard-2-dashlane", { surface: "vault", wizard: "1", provider: "dashlane", step: "2" }],
  ["wizard-2-dashlane-mac", { surface: "vault", wizard: "1", provider: "dashlane", step: "2", way: "dashlane_touch" }],
  ["wizard-2-dashlane-no-mac", { surface: "vault", wizard: "1", provider: "dashlane", step: "2", way: "dashlane_touch", nomac: "1" }],
  ["wizard-2-keepassxc", { surface: "vault", wizard: "1", provider: "keepassxc", step: "2", fill: "1" }],
  ["wizard-2-errors", { surface: "vault", wizard: "1", provider: "bitwarden", step: "3" }],
  ["wizard-3-sync", { surface: "vault", wizard: "1", provider: "onepassword", step: "3", fill: "1" }],
  ["wizard-3-two-way-limits", { surface: "vault", wizard: "1", provider: "onepassword", step: "3", fill: "1", twoway: "1", limit: "1" }],
  // Right to left: the ledger, the picker's chevrons, a source's page and the two versions.
  ["rtl-list", { surface: "vault", dir: "rtl" }],
  ["rtl-wizard-1", { surface: "vault", wizard: "1", dir: "rtl" }],
  ["rtl-source", { surface: "vault", src: "vs_1p01", dir: "rtl" }],
  ["rtl-move", { surface: "vault", src: "vs_apw01", mis: "vs_apw01", move: "1", dir: "rtl" }],
  ["rtl-conflict", { surface: "vault", src: "vs_kpx01", resolve: "1", dir: "rtl" }],
];

const chrome = process.env.CHROME;
if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");
const port = await freePort();
const server = await vaultLabServer({ port });
await server.listen();
const base = `http://127.0.0.1:${port}/test/fixtures/vault-lab/index.html`;

/** A headless Chrome with a mouse that hovers, or a finger (coarse, no hover), spoken to over its own protocol. */
async function browser(finger) {
  const profile = await mkdtemp(join(tmpdir(), "pill-vault-lab-"));
  const pointer = finger ? ["--blink-settings=primaryHoverType=1,availableHoverTypes=1,primaryPointerType=2,availablePointerTypes=2"] : HOVER_FLAGS;
  const proc = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--hide-scrollbars", ...pointer, ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  const url = await new Promise((res, rej) => {
    let text = "";
    proc.stderr.on("data", (d) => {
      text += d;
      const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
      if (m) res(m[1]);
    });
    proc.on("exit", (c) => rej(new Error(`the browser stopped (${c})`)));
  });
  const ws = new WebSocket(url);
  await new Promise((r) => (ws.onopen = r));
  let n = 0;
  const waiting = new Map();
  const said = [];
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    if (m.method === "Runtime.exceptionThrown") said.push(m.params.exceptionDetails?.exception?.description ?? m.params.exceptionDetails?.text ?? "exception");
    if (m.method === "Runtime.consoleAPICalled" && m.params.type === "error") said.push((m.params.args ?? []).map((a) => a.value ?? a.description ?? "").join(" "));
    const w = waiting.get(m.id);
    if (!w) return;
    waiting.delete(m.id);
    m.error ? w.reject(new Error(m.error.message)) : w.resolve(m.result);
  };
  const raw = (method, params = {}, sessionId) =>
    new Promise((resolve, reject) => {
      const id = ++n;
      waiting.set(id, { resolve, reject });
      ws.send(J({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
    });
  const { targetId } = await raw("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await raw("Target.attachToTarget", { targetId, flatten: true });
  const send = (method, params = {}) => raw(method, params, sessionId);
  await send("Page.enable");
  await send("Runtime.enable");
  // The page's own exception reads as no value, as it always has here; a promise is held by the page till it settles.
  const run = (expr) => evalInSession(send, sessionId, expr).catch((e) => (e?.exceptionDetails ? undefined : Promise.reject(e)));
  return { send, run, said, close: () => proc.kill() };
}

// What each frame is measured by, in the page.
const MEASURE = `(() => {
  const out = [];
  const vw = innerWidth;
  const de = document.documentElement;
  if (de.scrollWidth > vw + 1) out.push("sideways scroll: " + de.scrollWidth + " > " + vw);
  // What this wave draws: the form, a typed secret part, a card's badge, Settings > Vault and a project's Cards, and
  // the sheet it opens. The ask's page and thread around them are the lab's frame, measured by their own sheets.
  const SCOPE = ".vf-band, .vf-card, .vf-foot, .um-secret-wrap, .vt-spend, .us-sec, .vt-pj, .u-sheet, .vt-root, .vt-col";
  const scope = [...document.querySelectorAll(SCOPE)].filter((el) => el.getClientRects().length);
  if (!scope.length) out.push("nothing drawn");
  const phoneWide = vw <= 600;
  for (const el of scope) {
    const r = el.getBoundingClientRect();
    // A phone's sheet runs the screen's width by design; a section's hairline runs the column's.
    if (phoneWide && el.matches(".u-sheet, .us-sec, .vt-root, .vt-col")) continue;
    if (r.width && (r.left < 8 || vw - r.right < 8)) out.push("edge: " + el.className + " " + Math.round(r.left) + "/" + Math.round(vw - r.right));
  }
  const coarse = matchMedia("(pointer: coarse)").matches;
  const visible = (el) => { const r = el.getBoundingClientRect(); const s = getComputedStyle(el); return r.width > 0 && r.height > 0 && s.visibility !== "hidden" && !el.closest("[hidden]"); };
  if (coarse) {
    const targets = new Set();
    for (const el of scope) for (const c of el.querySelectorAll("button, input:not([type=hidden]):not([type=radio]):not([type=checkbox]), select, textarea, a[href]")) targets.add(c);
    for (const c of targets) {
      if (!visible(c) || c.matches("[role=switch], .u-switch, .u-switch *")) continue;
      // A segmented choice is pressed over its whole track (unified.css: \`.u-seg > button::after\`), the track's height.
      const r = (c.parentElement?.matches(".u-seg") ? c.parentElement : c).getBoundingClientRect();
      if (r.height < 43.5) out.push("target under 44px: " + (c.getAttribute("aria-label") || c.textContent.trim().slice(0, 30) || c.id || c.className) + " " + Math.round(r.height));
    }
  }
  for (const chip of document.querySelectorAll(".u-chip")) if (visible(chip) && chip.textContent.includes("\\u00b7")) out.push("mid-dot in a chip: " + chip.textContent.trim());
  for (const el of document.querySelectorAll(".vt-area, .u-sheet")) if (visible(el) && el.innerText.includes("\\u00b7")) out.push("mid-dot in the vault");
  // A name in a ledger, a strip or a figure is never cut to a stub: it shows whole, or at least 14 of its letters' room.
  for (const n of document.querySelectorAll(".vt-name-n, .vt-stat-t, .vt-strip-n, .vt-head-n")) if (visible(n) && n.scrollWidth > n.clientWidth + 1 && n.clientWidth < 100) out.push("a name cut short: " + n.textContent.trim() + " in " + n.clientWidth);
  // Columns: every cell of one column of a ledger starts on one line down the page.
  for (const t of document.querySelectorAll(".vt-table")) for (let i = 0; i < 9; i++) {
    const cells = [...t.querySelectorAll("tr > :nth-child(" + (i + 1) + ")")].filter((c) => c.getClientRects().length && !c.matches(".num, .end"));
    if (new Set(cells.map((c) => Math.round(c.getBoundingClientRect().left))).size > 1) out.push("a column off its line: " + i);
  }
  for (const el of scope) if (el.querySelector("[class*=dot]:not(.u-ic)")) out.push("a status dot in " + el.className);
  // No orange outside the logo: any colour, fill or border whose hue is orange and saturated.
  const orange = (c) => { const m = c.match(/rgba?\\(([\\d.]+),\\s*([\\d.]+),\\s*([\\d.]+)(?:,\\s*([\\d.]+))?/); if (!m || (m[4] !== undefined && Number(m[4]) < 0.2)) return false; const [r, g, b] = [m[1], m[2], m[3]].map((x) => Number(x) / 255); const max = Math.max(r, g, b), min = Math.min(r, g, b); if (max - min < 0.25 || max < 0.4) return false; let h = max === r ? ((g - b) / (max - min)) % 6 : max === g ? (b - r) / (max - min) + 2 : (r - g) / (max - min) + 4; h *= 60; if (h < 0) h += 360; return h >= 15 && h <= 45; };
  for (const el of scope) for (const x of [el, ...el.querySelectorAll("*")]) {
    if (x.closest(".wmk") || !visible(x)) continue;
    const s = getComputedStyle(x);
    for (const p of ["color", "background-color", "border-top-color"]) if (orange(s[p]) && (p !== "border-top-color" || parseFloat(s.borderTopWidth) > 0)) { out.push("orange " + p + " on " + (x.className || x.tagName)); break; }
  }
  return [...new Set(out)];
})()`;

const audit = [];
let count = 0;
for (const finger of [false, true]) {
  const frames = FRAMES.filter((x) => x.finger === finger && ONLY_FRAMES.includes(x.name));
  if (!frames.length) continue;
  const b = await browser(finger);
  for (const f of frames) {
    await b.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: f.finger });
    if (f.finger) await b.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of MODES) {
      for (const [name, at] of SHOTS.filter(([n]) => !ONLY.length || ONLY.includes(n))) {
        const url = `${base}?${new URLSearchParams({ mode, ...at })}`;
        b.said.length = 0;
        await b.send("Page.navigate", { url });
        const t0 = Date.now();
        while (!(await b.run("!!window.__vaultLab").catch(() => false))) {
          if (Date.now() - t0 > 45_000) throw new Error(`${name}: the lab did not draw (${b.said.join(" | ").slice(0, 2000)})`);
          await sleep(100);
        }
        await b.run("document.fonts.ready.then(() => true)");
        await sleep(at.line === "offline" ? 1600 : 300);
        const found = await b.run(MEASURE);
        const errors = [...b.said];
        const file = join(OUT, `${String(++count).padStart(3, "0")}-${mode}-${f.name}-${name}.png`);
        const { contentSize } = await b.send("Page.getLayoutMetrics");
        const height = Math.min(Math.max(f.height, Math.ceil(contentSize.height)), 3200);
        const shot = await b.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: true, clip: { x: 0, y: 0, width: f.width, height, scale: 1 } });
        writeFileSync(file, Buffer.from(shot.data, "base64"));
        const findings = [...(found ?? ["not measured"]), ...errors.map((e) => `page error: ${e.slice(0, 300)}`)];
        audit.push({ file, frame: f.name, mode, shot: name, findings });
        console.log(`shot: ${file}${findings.length ? `  FINDINGS: ${findings.join("; ")}` : ""}`);
      }
    }
  }
  b.close();
}
await server.close();
const issues = audit.reduce((n, a) => n + a.findings.length, 0);
writeFileSync(join(OUT, "audit.json"), J({ shots: audit.length, issues, frames: audit }, null, 2));
console.log(`vault shots: ${audit.length} shots, ${issues} issues`);
process.exit(issues ? 1 : 0);
