// Pictures of the Pull requests View (demo/views/pull-requests) in the real app on a demo hub, each held to the checks of its
// spec (wiki `architecture/sidebar-pages/kit-3-workbench/pull-requests`, section 8): Desktop 1440×900 with a mouse, and with a
// finger Tablet 834×1194 and 1194×834 and Phone 390×844, Dark and Light. Of each: the list, Overview, Guide and Diff, nothing
// matching, loading, failed, not connected, the triage alone, names as long as real ones, nothing open and nothing at all; at
// the desktop the split diff, the Merge menu, its question, a suggested drop and each state of a review's card; at the phone the
// Merge sheet; and Tokyo Night and High Contrast. A finger's are opened by a tap, as a person's are.
//
//   CHROME=… node test/pull-requests-view-shots.mjs [--out <folder>] [--only desktop,tablet,landscape,phone]
//
// First the View is published with its three actions on a real node, which the hub's preflight asks, and two of them are run
// there against a stand-in GitHub on this machine (`liveOne`). That needs `pill-node` built beside the hub (`cargo build
// --release --manifest-path crates/node/Cargo.toml --bin pill-node --target-dir target`) and `uv` on the PATH. Any miss is said
// as CHECK, and the run exits 1. `timings.json` keeps how long each device took to open the View (from the press
// until a pull request's row is drawn and the app shows it, whichever comes last) and to show another's detail once read.

import { execFile, execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { HTML, MANIFEST, publish, publishWithActions, putAway, seedPullRequests } from "../demo/pull-requests.mjs";
import { cmd, HUB } from "./deliverables-seed.mjs";
import { evalInSession } from "./browser.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
export const DEVICES = [
  { name: "desktop", width: 1440, height: 900, touch: false },
  { name: "tablet", width: 834, height: 1194, touch: true },
  { name: "landscape", width: 1194, height: 834, touch: true },
  { name: "phone", width: 390, height: 844, touch: true },
];
const FINGER = [["pointer", "coarse"], ["hover", "none"], ["any-pointer", "coarse"], ["any-hover", "none"]].map(([name, value]) => ({ name, value }));

/**
 * What a picture is held to, asked in the View's own frame (`touch`: a finger's 44px): each a list of what misses. Words
 * are read against the ground really under them, every see-through layer mixed in.
 */
export const facts = (touch) => `(() => {
  const root = document.documentElement, all = [...document.body.querySelectorAll("*")];
  const box = (e) => e.getBoundingClientRect();
  const seen = (e) => { const r = box(e); return r.width > 0 && r.height > 0 && r.bottom > 0 && r.top < innerHeight && (!e.checkVisibility || e.checkVisibility({ visibilityProperty: true, contentVisibilityAuto: true })); };
  const said = (e) => (e.getAttribute("aria-label") || e.textContent || e.tagName).trim().slice(0, 50);
  const cv = document.createElement("canvas"); cv.width = cv.height = 1;
  const cx = cv.getContext("2d", { willReadFrequently: true });
  const rgba = (c) => { cx.clearRect(0, 0, 1, 1); cx.fillStyle = c; cx.fillRect(0, 0, 1, 1); const d = cx.getImageData(0, 0, 1, 1).data; return [d[0], d[1], d[2], d[3] / 255]; };
  const over = (a, b) => [0, 1, 2].map((i) => a[i] * a[3] + b[i] * (1 - a[3])).concat(1);
  const ground = (e) => { const stack = []; for (let n = e; n; n = n.parentElement) { const c = rgba(getComputedStyle(n).backgroundColor); if (c[3] > 0) stack.push(c); if (c[3] === 1) break; } let g = rgba(getComputedStyle(root).getPropertyValue("--u-ground").trim() || "Canvas"); for (const c of stack.reverse()) g = over(c, g); return g; };
  const lum = (c) => { const [r, g, b] = c.map((v) => { v /= 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
  const ratio = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p); return (x + 0.05) / (y + 0.05); };
  const orange = ([r, g, b]) => { const max = Math.max(r, g, b), min = Math.min(r, g, b), d = max - min; if (max < 90 || d / max < 0.55) return false; const h = max === r ? 60 * (((g - b) / d) % 6) : max === g ? 60 * ((b - r) / d + 2) : 60 * ((r - g) / d + 4); return h >= 14 && h <= 40; };
  const texts = all.filter((e) => [...e.childNodes].some((n) => n.nodeType === 3 && n.data.trim()) && seen(e) && !e.closest(".u-sr, [aria-disabled=true], :disabled"));
  const press = all.filter((e) => e.matches("button, a[href], input, [role=treeitem], [role=tab]") && seen(e));
  const miss = {};
  const put = (name, list) => { if (list.length) miss[name] = list.slice(0, 6); };
  put("overflow", [root, ...all.filter((e) => /auto|scroll/.test(getComputedStyle(e).overflowX) && !e.matches(".u-seg") && seen(e))].filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => e.tagName + "." + e.className + " " + (e.scrollWidth - e.clientWidth)));
  put("wide", all.filter((e) => seen(e) && e.closest(".u-pane-body, .u-bar") && !e.closest(".u-seg, .u-wrow-m, .u-file-p") && (box(e).right > innerWidth + 1 || box(e).left < -1)).map(said));
  if (${!!touch}) put("small", press.filter((e) => { const r = box(e); const tab = e.closest(".u-seg"); return (tab ? box(tab).height : r.height) < 43.5 || r.width < 43.5; }).map((e) => said(e) + " " + Math.round(box(e).width) + "x" + Math.round(box(e).height)));
  put("contrast", texts.map((e) => [e, ratio(over(rgba(getComputedStyle(e).color), ground(e)), ground(e))]).filter(([, r]) => r < 4.495).map(([e, r]) => said(e) + " " + r.toFixed(2)));
  put("orange", all.filter(seen).filter((e) => { const cs = getComputedStyle(e); return orange(rgba(cs.color)) || (rgba(cs.backgroundColor)[3] > 0 && orange(rgba(cs.backgroundColor))); }).map((e) => e.className + " " + said(e)));
  put("raw id", document.body.innerText.match(/\\b(?:spg|del|thr|prj|ask|nod|out|itm|rol)_[0-9A-HJKMNP-TV-Z]{20,}\\b/g) || []);
  put("h1", [...document.querySelectorAll("h1")].map(said));
  put("dot", all.filter(seen).filter((e) => { const r = box(e), cs = getComputedStyle(e); return r.width <= 10 && Math.abs(r.width - r.height) < 1 && parseFloat(cs.borderRadius) >= r.width / 2 - 0.5 && rgba(cs.backgroundColor)[3] > 0; }).map((e) => e.className || e.tagName));
  put("unnamed", press.filter((e) => !(e.getAttribute("aria-label") || e.textContent.trim() || e.placeholder)).map((e) => e.outerHTML.slice(0, 80)));
  return miss;
})()`;

/** The View's frame in the open app: `run` evaluates in it. */
export function frameOf(app) {
  let held = null;
  const attach = async () => {
    const { targetInfos } = await app.cdp("Target.getTargets", {});
    const t = targetInfos.filter((x) => x.type === "iframe" && /\/sandbox\/frame\.html/.test(x.url)).pop();
    if (!t) throw new Error("the View has no frame");
    if (held?.id !== t.targetId) held = { id: t.targetId, session: (await app.cdp("Target.attachToTarget", { targetId: t.targetId, flatten: true })).sessionId };
    return held.session;
  };
  const run = async (expression) => {
    const session = await attach();
    return evalInSession(app.cdp, session, expression, { userGesture: true }).catch((e) => {
      const d = e?.exceptionDetails;
      throw d ? Object.assign(new Error(`in the View: ${J(d.exception?.description ?? d.text).slice(0, 600)}`), { exceptionDetails: d }) : e;
    });
  };
  const until = async (expression, ms = 15_000) => {
    for (const end = Date.now() + ms; ; await sleep(40)) {
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time, in the View: ${expression}`);
    }
  };
  return { run, until };
}

/** Puts away what lies over the View, and waits until it has left. */
export async function clear(app) {
  await app.run("(window.__pill.toasts?.dismissAll?.(), true)");
  await app.until("!document.querySelector('.u-toast-item')", 5_000);
}
/** Sizes the app as `device`, in `theme`, from a fresh page. */
export async function as(app, device, theme) {
  await app.send("Emulation.setTouchEmulationEnabled", device.touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Emulation.setEmulatedMedia", { features: device.touch ? FINGER : [] });
  await app.send("Emulation.setDeviceMetricsOverride", { width: device.width, height: device.height, deviceScaleFactor: 0, mobile: device.width <= 600 });
  await app.run(`(localStorage.setItem("pill.theme", ${J(theme)}), true)`);
  await app.send("Page.reload", { ignoreCache: false });
  await sleep(500);
  await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
  // The demo's hub offers its own newer app a moment after each load, over the View's buttons: put away, once it is there.
  await app.until("!!document.querySelector('.u-toast-item')", 3_000).catch(() => {});
  await clear(app);
}
/**
 * Opens a View of the project's, and answers how long it took from the press: until the app shows it, and with `view` (its
 * `frameOf`) until a row of its list is drawn too, by the View's own mark. Being ready alone would not tell: a View says so
 * after a moment whatever has come.
 */
export async function openView(app, project, slug, view = null) {
  await app.run(`(__pill.go({ project: null, screen: { kind: "none" } }), true)`);
  await sleep(300);
  const [from, shown] = await app.run(`new Promise((ok, no) => {
    const t0 = performance.now(), end = t0 + 30000;
    __pill.go({ project: ${J(project)}, screen: ${J({ kind: "view", slug, })} });
    const look = () => (document.querySelector('.vw-stage[data-state="ready"] iframe') ? requestAnimationFrame(() => ok([performance.timeOrigin + t0, performance.timeOrigin + performance.now()])) : performance.now() > end ? no(new Error("never ready")) : requestAnimationFrame(look));
    look();
  })`);
  if (!view) return Math.round(shown - from);
  const drawn = await view.until(`(() => { const m = performance.getEntriesByName("pull-requests-drawn")[0]; return m && document.querySelector(".u-wrow[data-key]")?.getBoundingClientRect().height > 0 ? performance.timeOrigin + m.startTime : null; })()`);
  return Math.round(Math.max(shown, drawn) - from);
}
export const pick = (key) => `(document.querySelector('.u-wrow[data-key="${key}"]').click(), true)`;
export const tab = (id) => `(document.querySelector('#tabs [data-tab="${id}"]').click(), true)`;

/**
 * The View as a live one: published with its actions on a real node of the demo hub's, then its list and one detail run there,
 * asking a stand-in GitHub on this machine with a made-up token. Answers what missed; the View, the node, the token and the
 * stand-in are gone after it.
 */
export async function liveOne(hub, project) {
  const NODE = join(dirname(HUB), "pill-node"), TOKEN = "github_pat_demo_only", secret = MANIFEST.actions[0].secret_refs.GITHUB_TOKEN;
  if (!existsSync(NODE)) return [`${NODE} is not built`];
  const miss = [], asked = [], held = (ok, why) => { if (!ok) miss.push(why); };
  // Never waited for in this thread: the stand-in answers in it.
  const read = (name, args) => new Promise((ok) => execFile(HUB, ["read", name, J(args), "--data", hub], { timeout: 60_000 }, (_, out, err) => { try { ok(JSON.parse(out)); } catch { ok({ ok: false, error: `${out}${err}`.slice(0, 600) }); } }));
  const github = createServer(async (req, res) => {
    let body = "";
    for await (const part of req) body += part;
    asked.push([req.method, req.url, req.headers.authorization, body]);
    res.writeHead(200, { "content-type": "application/json" }).end(J({ data: { viewer: { repositories: { totalCount: 1, pageInfo: { hasNextPage: false }, nodes: [{ nameWithOwner: "acme/live", isArchived: false, open: { totalCount: 0 }, ended: { nodes: [] } }] } } } }));
  });
  await new Promise((ok) => github.listen(0, "127.0.0.1", ok));
  const data = mkdtempSync(join(tmpdir(), "pull-requests-node-"));
  const paired = JSON.parse(execFileSync(HUB, ["pair", "Actions", "--data", hub], { stdio: ["ignore", "pipe", "pipe"], timeout: 20_000 }).toString());
  const node = spawn(NODE, ["run"], { env: { PATH: process.env.PATH, HOME: data, PILL_NODE_DATA: join(data, "node"), PILL_HUB: `ws://${readFileSync(join(hub, "nodes.addr"), "utf8").trim()}`, NO_COLOR: "1", PILL_NODE_ID: paired.node, PILL_NODE_KEY: paired.key }, stdio: ["ignore", "pipe", "pipe"] });
  let log = "", page = null;
  for (const said of [node.stdout, node.stderr]) said.on("data", (d) => (log = (log + d).slice(-20_000)));
  try {
    cmd(hub, "secret.save", { name: secret, kind: "api_key", value: TOKEN });
    page = publishWithActions(hub, project, paired.node, { GITHUB_API_URL: `http://127.0.0.1:${github.address().port}` });
    const kept = (page.actions ?? []).map((a) => [a.name, a.dataset ?? null, a.schedule_ms ?? null, a.stale_after_ms ?? null, a.secret_refs?.GITHUB_TOKEN, a.target_node === paired.node, /^sha256:/.test(a.closure_sha256 ?? "")]);
    held(J(kept) === J(MANIFEST.actions.map((a) => [a.name, a.dataset ?? null, a.schedule_ms ?? null, a.stale_after_ms ?? null, secret, true, true])) && page.kit_version === 3, `kept as ${J(kept)}, kit ${page.kit_version}`);
    // A node still on its way is "not checked yet": asked again until it has answered for each.
    let checks = [];
    for (const end = Date.now() + 40_000; ; await sleep(500)) {
      const said = await read("sidebar_page.action_preflight", { page: page.id });
      checks = (said.result?.actions ?? []).map((a) => [a.action, a.ok, (a.checks ?? []).filter((c) => !c.ok || c.check === "node" || c.check === "uv").map((c) => `${c.check}: ${c.detail}`)]);
      if (checks.length === 3 && checks.every(([, , c]) => c.includes("node: answering"))) break;
      if (Date.now() > end) { miss.push(`the node did not answer the preflight: ${J(checks.length ? checks : said).slice(0, 900)}; ${log.slice(-600)}`); return miss; }
    }
    held(checks.every(([, ok, c]) => ok && c.some((x) => x.startsWith("uv: /"))), `preflight ${J(checks)}`);
    const ran = await read("sidebar_page.action_run", { page: page.id, action: "pull_requests", args: {} });
    held(ran.result?.state === "fresh" && ran.result.dataset === "pull_requests", `pull_requests: ${J(ran).slice(0, 600)}`);
    const set = await read("sidebar_page.dataset_get", { page: page.id, name: "pull_requests" });
    held(J(set.result?.data?.repos) === J([{ name: "acme/live", short: "live" }]) && J(set.result.data.prs) === "[]", `its dataset: ${J(set).slice(0, 600)}`);
    // Whoever runs it is told only that it failed; its own words are in the View's diagnostics.
    const other = await read("sidebar_page.action_run", { page: page.id, action: "pull_request", args: { repo: "acme/other", number: 1 } });
    const notes = await read("sidebar_page.diagnostics", { page: page.id });
    held(other.ok !== true && J(notes).includes("that repository is not one this token was given"), `a repository it was not given: ${J([other, notes]).slice(0, 900)}`);
    held(asked.length === 2 && asked.every(([method, path, auth, body]) => method === "POST" && path === "/graphql" && auth === `Bearer ${TOKEN}` && !body.includes(TOKEN) && !body.includes("other")), `asked ${J(asked.map(([method, path, , body]) => [method, path, body.slice(-120)]))}`);
    held(!J([ran, set, other, notes, checks, log]).includes(TOKEN), "the token is in what came back");
    console.log(`published with its actions: kit ${page.kit_version}, ${J(kept)}; preflight ${J(checks)}; pull_requests in ${ran.result?.ms} ms, GitHub asked ${asked.length} times`);
  } catch (e) {
    miss.push(`${e.message}; ${log.slice(-600)}`);
  } finally {
    if (page) putAway(hub, page.id);
    node.kill("SIGTERM");
    await Promise.race([new Promise((ok) => node.once("exit", ok)), sleep(8000).then(() => node.kill("SIGKILL"))]);
    github.closeAllConnections();
    github.close();
    cmd(hub, "secret.delete", { name: secret });
    cmd(hub, "node.revoke", { node: paired.node });
    rmSync(data, { recursive: true, force: true });
  }
  return miss;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await main();

async function main() {
  const arg = (name) => { const i = process.argv.indexOf(`--${name}`); return i > 0 ? process.argv[i + 1] : undefined; };
  const out = resolve(arg("out") ?? "pull-requests-shots");
  const only = (arg("only") ?? "").split(",").filter(Boolean);
  mkdirSync(out, { recursive: true });
  process.env.PILL_DEMO_HUB_ENV ??= J({ PILL_HUB_FEATURES: "redpill,views_kit_3" });
  const { openApp } = await import("./browser.mjs");
  const checks = [], timings = {}, pictures = [];
  const check = (who, why) => (checks.push(`${who}: ${why}`), console.log(`CHECK ${who}: ${why}`));
  const app = await openApp({ width: 1440, height: 900, listen: true, quiet: true, room: 20 });
  try {
    const made = seedPullRequests(app.hub);
    console.log(`seeded ${J(made)}`);
    if (made.kit !== 3) check("publish", `kit ${made.kit}, not 3`);
    // Two states no demo hub stays in: a list still on its way, and one whose machine answered with a fault.
    const held = (was, now) => { const html = HTML.replace(was, now); if (html === HTML) throw new Error(`not in the View: ${was}`); return html; };
    publish(app.hub, made.project, { slug: "pull-requests-loading", title: "Pull requests, loading", html: held('Promise.all([cached("pull_requests"),', "Promise.all([new Promise(() => {}),") });
    publish(app.hub, made.project, { slug: "pull-requests-failed", title: "Pull requests, failed", html: held("/has no action|secret|unsupported|not offered/i", "/(?!)/") });
    const view = frameOf(app);
    const settle = async (ms = 450) => { await view.run("document.fonts.ready.then(() => new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(() => ok(true)))))"); await sleep(ms); };
    const shot = async (name, touch, { held = true } = {}) => {
      await settle();
      await clear(app);
      await app.shot(join(out, `${name}.png`));
      pictures.push(name);
      if (!held) return;
      const miss = await view.run(facts(touch));
      // No orange but the logo's is a rule for Pill's own theme: Tokyo Night's own amber says a warning in its own.
      if (name.includes("tokyo-night")) delete miss.orange;
      const wide = await app.run("Math.max(0, document.documentElement.scrollWidth - innerWidth)");
      if (wide) check(name, `${wide}px sideways in the app`);
      for (const [what, list] of Object.entries(miss)) check(name, `${what}: ${J(list)}`);
      console.log(`SHOT ${name} ${Object.keys(miss).length ? "" : "ok"}`);
    };
    /** Presses what `sel` finds in the View where it is, as the device's person does: a click, or a tap. */
    const press = async (sel, touch = false) => {
      const at = await view.run(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return null; e.scrollIntoView({ block: "nearest" }); const r = e.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; })()`);
      if (!at) throw new Error(`nothing to press: ${sel}`);
      const [l, top] = await app.run(`(() => { const f = document.querySelector(".vw-stage iframe").getBoundingClientRect(); return [f.left, f.top]; })()`);
      const [x, y] = [l + at[0], top + at[1]];
      if (touch) {
        await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
        await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      } else for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
      await sleep(120);
    };
    const escape = () => app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
    const row = (key) => `.u-wrow[data-key="${key}"]`;
    const working = () => view.until(`document.querySelector("#agent [role=status]")?.textContent === "Reviewing"`, 20_000);

    // Timed first, in an app just opened and once the hub is at rest: a hub just seeded is busy, and a browser that has taken
    // every picture is slower at everything. `bare` is the same View with nothing to show, opened by turns with it: the app's
    // own share, and how busy the machine is.
    await sleep(5000);
    for (const device of DEVICES.filter((d) => !only.length || only.includes(d.name))) {
      const t = (timings[device.name] = { first: [], open: [], bare: [], detail: [] });
      // `first`, of three loads of the app: the first open after each also reads the View and the app's own code for one.
      for (let i = 0; i < 3; i++) {
        await as(app, device, "dark");
        await sleep(1500);
        t.first.push(await openView(app, made.project, "pull-requests", view));
      }
      for (let i = 0; i < 9; i++) {
        await sleep(400);
        t.bare.push(await openView(app, made.project, "pull-requests-new"));
        await sleep(400);
        t.open.push(await openView(app, made.project, "pull-requests", view));
      }
      await view.until(`document.querySelectorAll(".u-wrow").length >= 13`);
      // Each read once, then timed from the press to its words drawn.
      const three = [["acme/web#198", "web#198"], ["acme/ledger#77", "ledger#77"], ["acme/web#203", "web#203"]];
      for (const [key, name] of three) { await view.run(pick(key)); await view.until(`document.querySelector("#facts").textContent.startsWith("${name}") && !!document.querySelector("#words")`); }
      for (let i = 0; i < 3; i++) for (const [key, name] of three)
        t.detail.push(await view.run(`new Promise((ok) => { const t0 = performance.now(); document.querySelector('.u-wrow[data-key="${key}"]').click(); const look = () => (document.querySelector("#facts").textContent.startsWith("${name}") && document.querySelector("#words") ? ok(Math.round((performance.now() - t0) * 10) / 10) : requestAnimationFrame(look)); look(); })`));
    }
    for (const device of DEVICES.filter((d) => !only.length || only.includes(d.name))) {
      for (const theme of ["dark", "light"]) {
        const at = (what) => `${device.name}-${theme}-${what}`;
        await as(app, device, theme);
        await openView(app, made.project, "pull-requests");
        await view.until(`document.querySelectorAll(".u-wrow").length >= 13`);
        if (device.name === "desktop") {
          const n = await view.run(`(() => { const b = document.querySelector(".u-split-list .u-pane-body").getBoundingClientRect(); return [...document.querySelectorAll(".u-wrow")].filter((e) => { const r = e.getBoundingClientRect(); return r.top >= b.top - 1 && r.bottom <= b.bottom + 1; }).length; })()`);
          if (n < 12) check(at("list"), `${n} pull requests show, not 12`);
          const seam = await view.run(`[...document.querySelectorAll(".u-pane > .u-bar:first-child")].map((e) => Math.round(e.getBoundingClientRect().bottom * 10) / 10)`);
          if (new Set(seam).size !== 1) check(at("list"), `the bars' hairlines are at ${J(seam)}`);
        }
        await shot(at("list"), device.touch);
        const touch = device.touch, phone = device.name === "phone";
        await press(row("acme/web#203"), touch);
        await working().catch((e) => check(at("overview"), `no review at work: ${e.message}`));
        await shot(at("overview"), touch);
        await press('#tabs [data-tab="guide"]', touch);
        await shot(at("guide"), touch);
        await press('#tabs [data-tab="diff"]', touch);
        await view.until(`document.querySelectorAll(".u-file").length === 5`);
        await shot(at("diff"), touch);

        // A phone's Merge menu is the app's sheet.
        if (phone) {
          await openView(app, made.project, "pull-requests");
          await view.until(`document.querySelectorAll(".u-wrow").length >= 13`);
          await press(row("acme/web#198"), touch);
          await view.until(`!!document.querySelector("#words")`);
          await shot(at("ready"), touch);
          await press("#merge .u-btn:last-child", touch);
          await app.until(`document.querySelector(".vw-ov-menu")?.innerText.includes("Squash and merge")`, 5_000).catch(() => check(at("merge-sheet"), "no sheet"));
          await sleep(500);
          await shot(at("merge-sheet"), touch, { held: false });
          await escape();
          await sleep(400);
        }
        // The rest of a review's card, said by the row each stands in.
        if (phone || device.name === "desktop")
          for (const [key, name, word] of [["acme/web#198", "none", "No review yet"], ["acme/native#204", "queued", "Queued"], ["acme/ledger#77", "approved", "Approved"], ["acme/web#199", "changes", "Changes requested"]]) {
            await openView(app, made.project, "pull-requests");
            await view.until(`document.querySelectorAll(".u-wrow").length >= 13`);
            await press(row(key), touch);
            await view.until(`document.querySelector("#agent .u-agent-n")?.textContent.startsWith(${J(word)})`, 8_000).catch(() => check(at(`agent-${name}`), `not ${word}`));
            await view.run(`(document.querySelector("#agent").scrollIntoView({ block: "center" }), true)`);
            await shot(at(`agent-${name}`), touch);
          }
        // Nothing matching, by what is typed in the search.
        await openView(app, made.project, "pull-requests");
        await view.until(`document.querySelectorAll(".u-wrow").length >= 13`);
        await press("#search", touch);
        await view.until(`document.activeElement?.id === "q"`);
        await app.send("Input.insertText", { text: "payroll" });
        await view.until(`document.querySelector("#none").textContent.includes("Nothing matches")`);
        await shot(at("no-match"), touch);
        for (const [slug, name, there] of [
          ["pull-requests-loading", "loading", `!!document.querySelector("#none .u-sk")`],
          ["pull-requests-failed", "failed", `document.querySelector("#none").textContent.includes("Could not load")`],
          ["pull-requests-new", "not-connected", `document.querySelector("#none").textContent.includes("Connect GitHub")`],
          ["pull-requests-triage", "triage", `document.querySelectorAll(".u-wrow").length === 4 && !document.querySelector("#offer").hidden`],
          ["pull-requests-long", "long-list", `document.querySelectorAll(".u-wrow").length === 8`],
          ["pull-requests-sparse", "sparse", `document.querySelectorAll(".u-wrow").length === 2`],
          ["pull-requests-empty", "empty", `document.querySelector("#none").textContent.includes("No pull requests")`],
        ]) {
          await openView(app, made.project, slug);
          await view.until(there).catch((e) => check(at(name), e.message));
          await shot(at(name), touch);
          if (name !== "long-list") continue;
          await press(row("acme/web#203"), touch);
          await view.until(`document.querySelectorAll(".u-lrow").length === 5`);
          await shot(at("long"), touch);
          if (phone) {
            await view.run(`(document.querySelector("#checks").scrollIntoView({ block: "center" }), true)`);
            await shot(at("long-checks"), touch);
          }
        }
        if (device.name !== "desktop") continue;

        await openView(app, made.project, "pull-requests");
        await view.until(`document.querySelectorAll(".u-wrow").length >= 13`);

        await view.run(tab("diff"));
        await view.until(`document.querySelectorAll(".u-file").length === 5`);
        // The split needs 880px of the detail's own: the app's sidebar folded, the list at its narrowest.
        const fold = `(document.activeElement?.blur?.(), window.dispatchEvent(new KeyboardEvent("keydown", { key: "\\\\", code: "Backslash", ctrlKey: true, bubbles: true, cancelable: true })), window.dispatchEvent(new KeyboardEvent("keyup", { key: "\\\\", code: "Backslash", bubbles: true })), true)`;
        await app.run(fold);
        await view.run(`(document.querySelector(".u-split-sep").focus(), document.querySelector(".u-split-sep").dispatchEvent(new KeyboardEvent("keydown", { key: "Home", bubbles: true })), document.activeElement.blur(), true)`);
        await sleep(400);
        const split = await view.run(`(() => { const b = [...document.querySelectorAll('#patch [role="tab"]')].find((e) => e.textContent === "Split"); b?.click(); return [!!b, document.querySelector("#patch").dataset.view, document.querySelector("#patch").clientWidth]; })()`);
        if (split[1] !== "split" && !(await view.run(`document.querySelector("#patch").dataset.view === "split"`))) check(at("diff-split"), `not split: ${J(split)}`);
        await shot(at("diff-split"), false);
        await view.run(`([...document.querySelectorAll('#patch [role="tab"]')].find((e) => e.textContent === "Unified")?.click(), true)`);
        await app.run(fold);
        await as(app, device, theme);
        await openView(app, made.project, "pull-requests");
        await view.until(`document.querySelectorAll(".u-wrow").length >= 13`);
        await view.run(pick("acme/web#198"));
        await view.until(`!!document.querySelector("#words")`);
        await press("#merge .u-btn:last-child");
        const menu = await app.until(`(() => { const m = document.querySelector(".cxm"); return m && m.innerText; })()`, 5_000).catch(() => "");
        for (const want of ["Squash and merge", "Merge commit", "Rebase and merge", "Workflow path", "Rewrite from scratch", "Close PR & drop"]) if (!menu.includes(want)) check(at("merge-menu"), `no ${want} in the menu`);
        await shot(at("merge-menu"), false);
        await escape();
        await sleep(300);
        await press("#merge .u-btn:first-child");
        await app.until(`document.body.innerText.includes("Merge web#198?")`, 5_000).catch(() => check(at("confirm"), "no question"));
        await shot(at("confirm"), false, { held: false });
        await escape();
        await openView(app, made.project, "pull-requests-triage");
        await view.until(`document.querySelectorAll(".u-wrow").length === 4`);
        await view.run(pick("acme/studio#15"));
        await view.run(tab("guide"));
        await shot(at("triage-drop"), false);
      }
    }
    if (!only.length || only.includes("desktop")) {
      const NONE = { accent: null, ui_font: null, reading_font: null, code_font: null, code_wrap: null, terminal_sync: null, custom_themes: null };
      for (const [theme, mode] of [["tokyo-night", "dark"], ["tokyo-night", "light"], ["high-contrast", "dark"], ["high-contrast", "light"]]) {
        await as(app, DEVICES[0], mode);
        await app.run(`__pillAppearance.changeAppearance(${J({ ...NONE, theme })}).then(() => true)`);
        await openView(app, made.project, "pull-requests");
        await view.until(`document.querySelectorAll(".u-wrow").length >= 13`);
        await view.run(pick("acme/web#203"));
        await working().catch((e) => check(theme, e.message));
        await shot(`desktop-${theme}-${mode}-overview`, false);
        await view.run(tab("diff"));
        await view.until(`document.querySelectorAll(".u-file").length === 5`);
        await shot(`desktop-${theme}-${mode}-diff`, false);
      }
      await app.run(`__pillAppearance.changeAppearance(${J({ ...NONE, theme: null })}).then(() => true)`);
    }
    for (const [name, t] of Object.entries(timings)) {
      const mid = (list) => [...list].sort((a, b) => a - b)[Math.floor(list.length / 2)];
      Object.assign(t, { open_mid: mid(t.open), bare_mid: mid(t.bare), detail_mid: mid(t.detail) });
      console.log(`TIMING ${name} first ${J(t.first)}, open ${J(t.open)} mid ${t.open_mid} ms, bare ${J(t.bare)} mid ${t.bare_mid} ms, detail ${J(t.detail)} mid ${t.detail_mid} ms`);
      if (t.open_mid >= 300) check(name, `the View opens in ${t.open_mid} ms, not under 300 (with nothing to show, ${t.bare_mid} ms)`);
      if (t.detail_mid >= 100) check(name, `a read pull request shows in ${t.detail_mid} ms, not under 100`);
    }
    // Last: it brings a machine of its own and takes it away, and a turn still queued as it came could be given to that one and
    // stop with it, the review in the pictures among them.
    for (const why of await liveOne(app.hub, made.project)) check("published with its actions", why);
    // The console of the app and of every View it opened.
    const noise = app.said.filter((s) => s.level === "error" || s.level === "warning");
    if (noise.length) check("console", J(noise.slice(0, 5)).slice(0, 1500));
  } finally {
    writeFileSync(join(out, "timings.json"), J({ timings, checks, pictures }, null, 1));
    await app.close();
  }
  console.log(`${pictures.length} pictures in ${out}; ${checks.length} CHECK`);
  process.exit(checks.length ? 1 : 0);
}
