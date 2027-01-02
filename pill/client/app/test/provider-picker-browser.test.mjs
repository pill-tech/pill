// The provider and model screens as they are used, in a real headless Chrome: the app's own Settings > Models and setup
// guide, built by Vite as the app builds them, over a stand-in for the hub's copy (its rows, its answers, and when each
// comes). What only shows there (Step 3c's walkthrough, `bugs/triage` #83401):
//
//   - a refusal said in a toast goes as its provider's page is left;
//   - with `Show: On`, a model switched off stays in place until Show or the search changes, though the hub's rows come;
//   - a refused Model ID is tied to its field;
//   - Done leaves the focus on Continue, by mouse and by keyboard, whether the hub's rows come before its answer or
//     after, in the rebuilt guide and the older one;
//   - Ctrl+A with no match of the sources' own clears nothing; a list that failed says so in Settings too;
//   - OpenCode, which has an account of its own besides, is set up on an API provider and has its models picked and
//     switched as Pi does, in the guide and in Settings, on a hub that offers it one source at a time (as it comes).

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, extname, join, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { SYNC_ALIAS } from "./sync-alias.mjs";
import { evalInSession, wordsSaid } from "./browser.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const SRC = resolve(APP, "src");
const SYNC = join(SRC, "sync.ts");
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

/** The app's `sync.ts` with the hub's copy stood in for: an explicit export wins over the ones export-star passes on. */
const STAND = `export * from ${J(SYNC)};
import { createMemo, createSignal } from "solid-js";
type Row = Record<string, any>;
const clone = (v: any) => JSON.parse(JSON.stringify(v));
const names = (n: number) => Array.from({ length: n }, (_, i) => ["atlas", "birch", "cobalt", "delta"][i % 4] + "-" + (1 + Math.floor(i / 4)) + "-chat");
const provider = (name: string, models: string[], wire: string, ok = true, on = true): Row => ({
  id: "acc_" + name, name, kind: "key", state: "ok", credential: "kept", rev: 1,
  api: { preset: "custom", label: name, wire, base_url: "http://127.0.0.1:9", harnesses: [], tested: null }, address: "http://127.0.0.1:9",
  models: Object.fromEntries(models.map((m) => [m, m])),
  catalog: { models: Object.fromEntries(models.map((m) => [m, { id: m, source: "discovered", enabled: on }])), discovery: { ok, found: models.length, at: 1 } },
});
const start = (): Record<string, Row[]> => ({
  workspace: [{ id: "workspace", rev: 1, routing: { harnesses: {}, harness_models: {} } }],
  harness: ["claude-code", "pi"].map((name) => ({ id: name, name, state: "ready", rev: 1 })),
  account: [provider("QA Atlas", names(40), "anthropic"), provider("QA Keyboard", names(12), "anthropic")],
  model: names(40).map((name) => ({ id: name, name, names: { harnesses: [], providers: [] }, accounts: [], rev: 1 })),
});
// The hub's rows, as it has them; and the device's copy, which they reach \`rowsAfter\` ms on, each a new object.
let truth = start();
const [copy, setCopy] = createSignal<Record<string, Row[]>>(clone(truth), { ownedWrite: true });
let rev = 1;
const hub = ((globalThis as any).__hub = {
  sent: [] as Array<{ name: string; args: Row }>,
  rowsAfter: 0,
  answerAfter: 0,
  refuse: "",
  noList: false,
  takes: "",
  reset(change?: (t: Record<string, Row[]>) => void) {
    Object.assign(hub, { sent: [], rowsAfter: 0, answerAfter: 0, refuse: "", noList: false, takes: "" });
    truth = start();
    rev = 1;
    change?.(truth);
    setCopy(clone(truth));
  },
  provider,
  names,
  truth: () => truth,
});
const wrote = (change: (t: Record<string, Row[]>) => Row | void) => {
  const row = change(truth);
  rev++;
  truth.workspace![0]!.rev = rev;
  if (row) row.rev = rev;
  const now = clone(truth);
  setTimeout(() => setCopy(now), hub.rowsAfter);
  return { ok: true, rev };
};
const by = (t: Record<string, Row[]>, name: string) => t.account!.find((a) => a.name === name)!;
function run(name: string, args: Row): any {
  if (hub.refuse && args.model === hub.refuse) return { ok: false, reason: "not today" };
  if (name === "account.set_model") return wrote((t) => ((by(t, args.account).catalog.models[args.model] ??= { id: args.model, source: "custom" }).enabled = args.enabled, by(t, args.account)));
  if (name === "account.discover_models") {
    setTimeout(() => wrote((t) => Object.assign(by(t, args.account), (({ models, catalog }) => ({ models, catalog: { ...catalog, discovery: { ok: true, found: 2, at: 2 } } }))(provider("", ["late-1-chat", "late-2-chat"], "", true, false)))), 300);
    return { ok: true, rev };
  }
  if (name === "harness.set_auth") return wrote((t) => void (t.workspace![0]!.routing.harnesses[args.harness] = { mode: args.mode, provider: args.provider }));
  if (name === "harness.set_model" || name === "harness.set_models")
    return wrote((t) => {
      const all = t.workspace![0]!.routing.harness_models;
      Object.assign(((all[args.harness] ??= {})[args.source] ??= {}), args.models ?? { [args.model]: args.enabled });
    });
  if (name === "api_provider.add") {
    const ids = Object.keys(args.models ?? {});
    if (hub.noList && !ids.length) return { ok: false, reason: "it lists no models", rejected: { why: "key_refused", field: "models" } };
    if (hub.noList && ids.includes(hub.takes)) return wrote((t) => void t.account!.push(provider(args.name, ids, args.wire, false)));
    if (hub.noList) return { ok: false, reason: "model_not_found", rejected: { why: "key_refused", field: "models" } };
    return wrote((t) => void t.account!.push(provider(args.name, names(12), args.wire, true, false)));
  }
  return { ok: false, reason: "no stand-in for " + name };
}
const KNOWN = ["zeta-9", "zeta-9-mini"];
const line = {
  send(name: string, args: Row) {
    hub.sent.push({ name, args: clone(args) });
    const answer = run(name, args);
    return { answer: new Promise((r) => setTimeout(() => r(answer), hub.answerAfter)) };
  },
  read: (name: string, args: Row) => (name === "models.search" ? Promise.resolve({ models: KNOWN.filter((id) => id.includes(args.q)).map((id) => ({ id })) }) : name === "memory.detect" ? Promise.resolve({ machines: [] }) : Promise.reject(new Error("no stand-in for " + name))),
  settings: () => Promise.resolve({ settings: [{ name: "harness_models", commands: [{ name: "harness.set_model", args: { properties: { source: {} } } }] }] }),
};
const said = { features: ["feat:provider_model_picker", "feat:onboarding_flow"], caughtUp: true, whole: true, sync: { phase: "ready" }, member: null, rev: 1 };
export const status = () => said as any;
export const the = () => line as any;
export const send = (name: string, args: Row) => line.send(name, args) as any;
export const read = (name: string, args: Row = {}) => line.read(name, args) as any;
export const useRows = (kind: string) => createMemo(() => copy()[kind] ?? []) as any;
export const useRowsLoaded = (kind: string) => ({ rows: useRows(kind), loaded: () => true }) as any;
export const useRowsIn = (kind: string) => ({ rows: useRows(kind), loaded: () => true }) as any;
export const useRowsOf = () => (() => []) as any;
export const useRow = (kind: string, key: () => string | null | undefined) => createMemo(() => (copy()[kind] ?? []).find((r) => r.id === key())) as any;
export const useHealth = () => (() => null) as any;
export const usePicks = () => (() => ({ keys: [], picked: {} })) as any;
export const usePicksLoaded = () => ({ rows: () => [], loaded: () => true }) as any;
export const useList = () => (() => []) as any;
export const useListLoaded = () => (() => []) as any;
`;

const ENTRY = `import { render } from "@solidjs/web";
import { createSignal } from "solid-js";
import ${J(join(SRC, "design/unified.css"))};
import ${J(join(SRC, "onboarding/onboarding.css"))};
import ${J(join(SRC, "onboarding/flow/flow.css"))};
import { useRows } from ${J(SYNC)};
import { ModelContext } from ${J(join(SRC, "model.ts"))};
import { ModelsArea } from ${J(join(SRC, "settings/Harnesses.tsx"))};
import { useSetup } from ${J(join(SRC, "onboarding/live.ts"))};
import { SetupContext } from ${J(join(SRC, "onboarding/context.ts"))};
import { GuidePick } from ${J(join(SRC, "onboarding/ApiSources.tsx"))};
import { Connect } from ${J(join(SRC, "onboarding/flow/Connect.tsx"))};
import { HarnessesStep } from ${J(join(SRC, "onboarding/HarnessesStep.tsx"))};

const none = () => [] as any[];
function World(props: { children: any }) {
  const ws = useRows("workspace", () => null);
  const model: any = { projects: none, asks: none, asksAway: () => ({ snoozed: [], settled: [] }), askThreads: () => new Map(), needs: () => new Map(), projectOf: () => "", needsThread: () => new Set(), models: none, places: none, workspace: () => ws()[0], seen: {} };
  return <ModelContext value={model}>{props.children}</ModelContext>;
}
const [path, setPath] = createSignal<string[]>([]);
// In what Settings draws an area in: a section's count and its button stand apart by its rules.
const Settings = () => <World><div class="us-page"><ModelsArea path={path()} go={(_area: string, to: string[]) => void setPath(to)} /></div></World>;
function Setup(props: { flow: boolean }) {
  const s = useSetup();
  return (
    <SetupContext value={s}>
      <GuidePick s={s} />
      <div class={props.flow ? "onb ofl" : "onb"}>{props.flow ? <Connect s={s} onNext={() => {}} /> : <HarnessesStep s={s} />}</div>
    </SetupContext>
  );
}
let drop = () => {};
const draw = (what: () => any) => {
  drop();
  const el = document.createElement("div");
  document.body.append(el);
  const off = render(what, el);
  drop = () => (off(), el.remove(), (drop = () => {}));
  return true;
};
(window as any).__t = {
  settings: (to: string[]) => (setPath(to), draw(() => <Settings />)),
  go: (to: string[]) => (setPath(to), true),
  guide: (flow: boolean) => draw(() => <World><Setup flow={flow} /></World>),
  drop: () => (drop(), true),
};
(window as any).__ready = true;
`;

/** A headless Chrome on one page, spoken to over its debugging protocol: a real mouse and real keys. */
async function openChrome(url) {
  const chrome = process.env.CHROME;
  if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");
  const profile = await mkdtemp(join(tmpdir(), "pill-chrome-"));
  const proc = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--window-size=1440,900", ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  const wsUrl = await new Promise((res, rej) => {
    let text = "";
    proc.stderr.on("data", (d) => {
      text += d;
      const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
      if (m) res(m[1]);
    });
    proc.on("exit", (c) => rej(new Error(`the browser stopped (${c})`)));
  });
  const ws = new WebSocket(wsUrl);
  await new Promise((r) => (ws.onopen = r));
  let n = 0;
  const waiting = new Map();
  const said = [];
  const hear = wordsSaid(said);
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    hear(m);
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
  const send = (method, params) => raw(method, params, sessionId);
  await send("Runtime.enable");
  await send("Page.enable");
  await send("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
  await send("Emulation.setFocusEmulationEnabled", { enabled: true });
  await send("Page.navigate", { url });
  // The page's own exception says the expression too, as any other failure of evalInSession's does.
  const run = (expression) =>
    evalInSession(send, sessionId, expression).catch((e) => {
      throw e?.exceptionDetails ? Object.assign(new Error(`${expression.slice(0, 300)}: ${J(e.exceptionDetails).slice(0, 900)}`), { exceptionDetails: e.exceptionDetails }) : e;
    });
  const until = async (expression, ms = 10_000) => {
    for (const end = Date.now() + ms; ; await wait(40)) {
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expression}\nthe page: ${await run("document.body.innerText.slice(0, 1500)")}\nit said: ${said.join("\n") || "(nothing)"}`);
    }
  };
  const click = async (el) => {
    await until(`!!(${el})`);
    // Where it is once it stands still (a row opening moves what is in it), and what a hand would press there.
    const at = await run(`(async () => {
      const frame = () => new Promise((r) => requestAnimationFrame(r));
      const mid = (e) => { const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; };
      (${el}).scrollIntoView({ block: "center" });
      let was = null;
      for (let still = 0, n = 0; still < 3 && n < 120; n++) {
        await frame();
        const now = ${el} && mid(${el});
        still = now && was && Math.abs(now.x - was.x) + Math.abs(now.y - was.y) < 0.5 ? still + 1 : 0;
        was = now;
      }
      const e = ${el};
      const top = document.elementFromPoint(was.x, was.y);
      return { ...was, over: top && (e.contains(top) || top.contains(e)) ? "" : (top?.outerHTML ?? "nothing").slice(0, 300) };
    })()`);
    if (at.over) throw new Error(`${el.slice(0, 200)} is covered by ${at.over}`);
    delete at.over;
    await send("Input.dispatchMouseEvent", { type: "mouseMoved", ...at });
    await send("Input.dispatchMouseEvent", { type: "mousePressed", ...at, button: "left", buttons: 1, clickCount: 1 });
    await send("Input.dispatchMouseEvent", { type: "mouseReleased", ...at, button: "left", buttons: 0, clickCount: 1 });
  };
  const KEYS = { Enter: [13, "\r"], " ": [32, " "], ArrowDown: [40], Escape: [27], a: [65] };
  const key = async (k, modifiers = 0) => {
    const [code, text] = KEYS[k];
    const o = { key: k, code: k === " " ? "Space" : k === "a" ? "KeyA" : k, windowsVirtualKeyCode: code, modifiers };
    await send("Input.dispatchKeyEvent", { type: text && !modifiers ? "keyDown" : "rawKeyDown", ...o, ...(text && !modifiers ? { text } : {}) });
    await send("Input.dispatchKeyEvent", { type: "keyUp", ...o });
  };
  const type = async (el, text) => {
    await until(`!!(${el})`);
    await run(`(() => { const e = ${el}; e.focus(); e.select(); return true; })()`);
    await send("Input.insertText", { text });
  };
  const close = async () => {
    ws.close();
    proc.kill("SIGKILL");
    await wait(200);
    await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }).catch(() => {});
  };
  return { run, until, click, key, type, said, close };
}

const btn = (words, within = "document") => `[...${within}.querySelectorAll("button")].find((b) => b.textContent.trim() === ${J(words)} && b.getClientRects().length)`;
const labelled = (words, of = "input") => `(() => { const l = [...document.querySelectorAll(".kl")].find((e) => e.textContent.trim() === ${J(words)}); return l && document.querySelector('${of}[aria-labelledby="' + l.id + '"]'); })()`;
const model = (name) => `document.querySelector('li[data-model="${name}"]')`;
const SHEET = `document.querySelector(".am-sh .am")`;
const DONE = btn("Done", 'document.querySelector(".am-sh")');
const toasts = `[...document.querySelectorAll(".u-toast-item:not([data-leaving])")].map((e) => e.textContent).join("|")`;
/** OpenCode added to the stand-in's harnesses, in a change to its rows (`t`). */
const WITH_OPENCODE = `t.harness.push({ id: "opencode", name: "opencode", state: "ready", rev: 1 })`;
const focus = `(document.activeElement === document.body ? "BODY" : document.activeElement.textContent.trim())`;

describe("the provider and model screens, used", () => {
  let page;
  let server;
  const dirs = [];
  before(async () => {
    const dir = mkdtempSync(join(APP, ".provider-picker-"));
    const out = mkdtempSync(join(tmpdir(), "pill-provider-picker-"));
    dirs.push(dir, out);
    const stand = join(dir, "sync-stand.ts");
    writeFileSync(stand, STAND);
    writeFileSync(join(dir, "entry.tsx"), ENTRY);
    writeFileSync(join(dir, "index.html"), '<!doctype html><html lang="en" data-u-at="desk"><head><meta charset="utf-8"><style>html:root,:root>body{height:auto;overflow:visible}:root>body{position:static}</style></head><body><script type="module" src="./entry.tsx"></script></body></html>');
    const swap = {
      name: "hub-stand-in",
      enforce: "pre",
      async resolveId(source, importer, opts) {
        if (!importer || importer === stand || !/(^|\/)sync(\.ts)?$/.test(source)) return null;
        const r = await this.resolve(source, importer, { ...opts, skipSelf: true });
        return r?.id === SYNC ? stand : r;
      },
    };
    const { build } = await import("vite");
    const solid = (await import("@solidjs/vite-plugin")).default;
    await build({ root: dir, configFile: false, logLevel: "error", plugins: [swap, solid()], define: { __PILL_APP_VERSION__: J("") }, resolve: { alias: SYNC_ALIAS }, worker: { format: "es" }, build: { outDir: out, emptyOutDir: true, target: "es2022", sourcemap: false, minify: false }, publicDir: false });
    const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css" };
    server = createServer((req, res) => {
      let path;
      try {
        path = decodeURIComponent((req.url ?? "/").split("?")[0]);
      } catch {
        return void res.writeHead(400).end(); // a malformed escape (`/%zz`)
      }
      const file = join(out, path === "/" ? "index.html" : path);
      if (!file.startsWith(out + sep) || !existsSync(file)) return void res.writeHead(404).end();
      res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" }).end(readFileSync(file));
    });
    await new Promise((r) => server.listen(0, "127.0.0.1", r));
    page = await openChrome(`http://127.0.0.1:${server.address().port}/`);
    await page.until("window.__ready === true", 30_000);
  }, { timeout: 170_000 });
  after(async () => {
    await page?.close();
    server?.closeAllConnections?.();
    server?.close();
    for (const d of dirs) rmSync(d, { recursive: true, force: true });
  });

  test("a refusal said away from its row goes as its provider's page is left", async () => {
    await page.run(`(__hub.reset(), __hub.refuse = "atlas-10-chat", __hub.answerAfter = 700, __t.settings(["provider", "QA Atlas"]))`);
    await page.click(`${model("atlas-10-chat")}.querySelector("[role=switch]")`);
    // The list's second row, and on to the page's end: well out of sight as the answer comes.
    await page.run(`(${model("delta-9-chat")}.scrollIntoView({ block: "end" }), scrollTo(0, document.documentElement.scrollHeight), true)`);
    await page.until(`${toasts}.includes("atlas-10-chat not turned off")`);
    await page.run(`__t.go(["provider", "QA Keyboard"])`);
    await page.until(`document.querySelectorAll("li[data-model]").length === 12`);
    assert.equal(await page.run(toasts), "", "nothing of QA Atlas over QA Keyboard");
  });

  for (const [harness, label] of [["claude-code", "Claude"], ["opencode", "OpenCode"]]) test(`${label}, with Show: On: a model switched off stays until Show or the search changes, though the hub's rows come at once`, async () => {
    await page.run(`(__hub.reset((t) => (${WITH_OPENCODE}, t.workspace[0].routing.harnesses[${J(harness)}] = { mode: "api", provider: "QA Atlas" })), __hub.answerAfter = 600, __t.settings([${J(harness)}]))`);
    const show = `document.querySelector('.u-set-bar [aria-label="Show"], .u-set-bar select')`;
    const pickShow = async (name) => {
      const native = await page.until(`!!${show} && (${show}.matches("select") ? "select" : "button")`);
      if (native === "select") return page.run(`(() => { const e = ${show}; e.value = ${J(name.toLowerCase())}; e.dispatchEvent(new Event("change", { bubbles: true })); return true; })()`);
      await page.click(show);
      await page.click(`[...document.querySelectorAll("[role=option], [role=menuitemradio]")].find((e) => e.textContent.trim() === ${J(name)})`);
    };
    const off = async (name) => {
      await page.click(`${model(name)}.querySelector("[role=switch]")`);
      // The rows come before the answer, then the answer; a moment past both.
      for (const ms of [150, 900]) {
        await wait(ms);
        assert.equal(await page.run(`${model(name)}?.querySelector("[role=switch]")?.getAttribute("aria-checked")`), "false", `${name} is there, off, ${ms} ms on`);
      }
    };
    await pickShow("On");
    await off("atlas-1-chat");
    await off("birch-1-chat");
    assert.equal(await page.run(`!!${model("atlas-1-chat")}`), true, "the first as well");
    await page.type(`document.querySelector(".u-set-bar input")`, "chat");
    await page.until(`!${model("atlas-1-chat")} && !!${model("cobalt-1-chat")}`);
    await off("cobalt-1-chat");
    await pickShow("All");
    await pickShow("On");
    await page.until(`!${model("cobalt-1-chat")} && !!${model("delta-1-chat")}`);
  });

  /** A harness's own row in the guide: another's has an `Add` too. */
  const rowOf = (harness) => `document.querySelector('.onb-hr[data-harness="${harness}"]')`;
  const ADD = btn("Add", rowOf("pi"));
  /** A custom provider's form, filled in from the presets on. */
  const fill = async (press, name) => {
    await press(`document.querySelector('.acx-preset[data-preset="custom"] button')`);
    await page.type(labelled("Name"), name);
    await page.type(labelled("Base URL"), "http://127.0.0.1:9");
    await page.type(labelled("API key"), "demo-key");
  };
  /** A harness's row in the guide, open. */
  const opened = async (flow, press, harness) => {
    await page.run(`__t.guide(${flow})`);
    await page.until(`!!${rowOf(harness)}`);
    if (!(await page.run(`${rowOf(harness)}.classList.contains("open")`))) await press(`${rowOf(harness)}.querySelector(".onb-hb")`);
  };
  /** The setup guide up to a custom provider's form for Pi, filled in; `press` presses what an expression names. */
  const custom = async (flow, press) => {
    await opened(flow, press, "pi");
    await press(btn("Add provider", rowOf("pi")));
    await fill(press, "QA Pi");
  };
  const mouse = (el) => page.click(el);
  const keyboard = async (el) => {
    await page.until(`!!(${el})`);
    // Enter presses a button; one of a set (a way in) is picked with the space bar.
    const one = await page.run(`(() => { const e = ${el}; e.focus(); return e.getAttribute("role") === "radio" || e.type === "radio"; })()`);
    await page.key(one ? " " : "Enter");
  };

  test("a refused Model ID is tied to its field, beside its hint, until it is typed again", async () => {
    await page.run(`(__hub.reset(), __hub.noList = true)`);
    await custom(true, mouse);
    await mouse(ADD);
    const id = labelled("Model ID");
    const tied = `(() => { const e = ${id}; return { invalid: e.getAttribute("aria-invalid"), by: (e.getAttribute("aria-describedby") ?? "").split(" ").filter(Boolean).map((x) => document.getElementById(x)?.textContent.trim() ?? "(no such element)") }; })()`;
    await page.until(`document.activeElement === ${id}`);
    const HINT = "This provider doesn't list its models. Name one to check the key.";
    assert.deepEqual(await page.run(tied), { invalid: null, by: [HINT] });
    await page.type(id, "bad-model");
    await mouse(ADD);
    await page.until(`!!document.querySelector(".acx-fw[role=alert]")`);
    assert.deepEqual(await page.run(tied), { invalid: "true", by: [HINT, "The provider didn't take this model"] });
    await page.type(id, "bad-model-2");
    await page.until(`!document.querySelector(".acx-fw[role=alert]")`);
    assert.deepEqual(await page.run(tied), { invalid: null, by: [HINT] });
  });

  for (const [guide, flow] of [["the rebuilt guide", true], ["the older guide", false]])
    for (const [how, press] of [["mouse", mouse], ["keyboard", keyboard]])
      for (const rowsAfter of [0, 500])
        test(`${guide}, by ${how}, rows ${rowsAfter ? "after the answer" : "at once"}: Done leaves the focus on Continue`, async () => {
          // As long as a real key check takes: the press on Add is no longer what "just opened" the sheet.
          await page.run(`(__hub.reset(), __hub.answerAfter = 1100, true)`);
          await custom(flow, press);
          await press(ADD);
          await page.until(`document.querySelectorAll(".am-row").length === 12`);
          await page.run(`(__hub.answerAfter = 60, __hub.rowsAfter = ${rowsAfter}, true)`);
          if (how === "mouse") for (const n of [0, 1]) await mouse(`document.querySelectorAll(".am-row")[${n}]`);
          else for (const k of ["ArrowDown", " ", "ArrowDown", " "]) await page.key(k);
          await page.until(`document.querySelector(".am-counts").textContent.trim() === "2 selected"`);
          await press(DONE);
          await page.until(`!${SHEET}`);
          await page.until(`${focus} === "Continue"`, 3000).catch(async () => assert.equal(await page.run(focus), "Continue"));
          // And it stays there, with the rows in and every hand-off over.
          await wait(rowsAfter + 700);
          assert.deepEqual(await page.run(`[${focus}, document.activeElement.getAttribute("aria-disabled")]`), ["Continue", null]);
        });

  test("Ctrl+A where only models.dev answers changes no tick; where the source's own do, it ticks them", async () => {
    await page.run(`__hub.reset()`);
    await custom(true, mouse);
    await mouse(ADD);
    await page.until(`document.querySelectorAll(".am-row").length === 12`);
    for (const n of [0, 1]) await mouse(`document.querySelectorAll(".am-row")[${n}]`);
    const count = `document.querySelector(".am-counts").textContent.trim()`;
    await page.until(`${count} === "2 selected"`);
    await page.type(`document.querySelector(".am-q")`, "zeta-9");
    await page.until(`[...document.querySelectorAll(".am-sec-n")].some((e) => e.textContent === "models.dev")`);
    await page.key("ArrowDown");
    await page.until(`document.activeElement.getAttribute("role") === "option"`);
    await page.key("a", 2);
    await wait(150);
    assert.equal(await page.run(count), "2 selected");
    await page.type(`document.querySelector(".am-q")`, "atlas");
    await page.until(`document.querySelectorAll(".am-row").length > 0 && !document.querySelector(".am-row")?.textContent.includes("zeta")`);
    await page.key("ArrowDown");
    await page.key("a", 2);
    await page.until(`${count} === "3 selected"`);
  });

  test("in Settings a list that failed says so, and Refresh models brings it in", async () => {
    await page.run(`__hub.reset((t) => { t.account.push(__hub.provider("Blind", [], "openai_compatible", false)); t.workspace[0].routing.harnesses.pi = { mode: "api", provider: "Blind" }; })`);
    await page.run(`__t.settings(["pi"])`);
    await mouse(btn("Add models"));
    await page.until(`!!${SHEET}`);
    const none = `document.querySelector(".am-none")?.textContent.trim()`;
    assert.equal(await page.until(none), "Couldn't list models");
    assert.ok(await page.run(`!!${btn("Cancel", 'document.querySelector(".am-sh")')} && !${DONE}`), "still Settings' own sheet");
    await mouse(btn("Refresh models", 'document.querySelector(".am-list")'));
    await page.until(`document.querySelectorAll(".am-row").length === 2`);
    assert.equal(await page.run(`!!${none}`), false);
  });

  // What was sent to the hub, OpenCode's and Pi's told alike.
  const SENT = `__hub.sent.filter((c) => c.name !== "accounts.list").map((c) => JSON.parse(JSON.stringify(c).replaceAll('"opencode"', '"<it>"').replaceAll('"pi"', '"<it>"')))`;
  const ROUTING = `__hub.truth().workspace[0].routing`;
  const COUNTS = `document.querySelector(".am-counts").textContent.trim()`;
  const segment = (words) => `[...document.querySelectorAll('[role="radio"], .u-seg button, .onb-seg button')].find((e) => e.textContent.trim() === ${J(words)} && e.getClientRects().length)`;
  const pickTwo = async (press) => {
    await page.until(`document.querySelectorAll(".am-row").length === 12`);
    if (press === mouse) for (const n of [0, 1]) await mouse(`document.querySelectorAll(".am-row")[${n}]`);
    else for (const k of ["ArrowDown", " ", "ArrowDown", " "]) await page.key(k);
    await page.until(`${COUNTS} === "2 selected"`);
  };
  const says = (harness, ...words) => page.until(`${J(words)}.every((w) => ${rowOf(harness)}.textContent.includes(w))`);
  /** A harness with no API provider there: its way to an API key, the presets, a custom one's form, filled in. */
  const fromNothing = async (flow, press, harness) => {
    await page.run(`(__hub.reset((t) => (${WITH_OPENCODE}, t.account.splice(0))), __hub.answerAfter = 300, true)`);
    await opened(flow, press, harness);
    // OpenCode has an account too: an API key is the other way in, and in the rebuilt guide leads to the presets at once.
    if (harness === "opencode") await press(flow ? btn("Use an API key", rowOf(harness)) : segment("API provider"));
    if (harness === "pi" || !flow) await press(btn("Add provider", rowOf(harness)));
    await page.until(`document.querySelectorAll(".acx-preset").length`);
    assert.deepEqual(await page.run(`[...document.querySelectorAll(".acx-preset")].map((e) => e.dataset.preset)`), ["anthropic", "openai", "openrouter", "opencode", "meta", "custom"]);
    await fill(press, "QA House");
    assert.deepEqual(await page.run(`[...${labelled("Format", "select")}.options].map((o) => o.value)`), ["openai_compatible", "anthropic"]);
  };

  for (const [guide, flow] of [["the rebuilt guide", true], ["the older guide", false]])
    for (const [how, press] of [["mouse", mouse], ["keyboard", keyboard]])
      test(`${guide}, by ${how}: OpenCode goes from an API key to Ready and Continue, all as Pi does`, async () => {
        const told = [];
        for (const harness of ["pi", "opencode"]) {
          await fromNothing(flow, press, harness);
          await press(btn("Add", rowOf(harness)));
          await pickTwo(press);
          await press(DONE);
          await page.until(`!${SHEET}`);
          await says(harness, "QA House", "2 models", "Ready");
          await page.until(`${focus} === "Continue"`, 3000).catch(async () => assert.equal(await page.run(focus), "Continue", harness));
          assert.equal(await page.run(`document.activeElement.getAttribute("aria-disabled")`), null);
          assert.deepEqual(await page.run(`Object.keys(${ROUTING}.harnesses)`), [harness], "no other harness is touched");
          told.push(await page.run(SENT));
        }
        assert.deepEqual(told[1], told[0]);
        const [add, auth, ...rest] = told[1];
        assert.deepEqual([add.name, add.args.harnesses, add.args.models, add.args.label, "caps" in add.args], ["api_provider.add", ["<it>"], {}, "QA House", false]);
        assert.deepEqual([auth.name, auth.args.harness, auth.args.mode, auth.args.provider], ["harness.set_auth", "<it>", "api", "QA House"]);
        assert.deepEqual(rest.map((c) => [c.name, c.args.harness, c.args.source, Object.values(c.args.models)]), [["harness.set_models", "<it>", "api:QA House", [true, true]]]);
      });

  test("OpenCode on a provider that lists no models: one is named by its ID, and it is Ready on that, as Pi is", async () => {
    const told = [];
    for (const harness of ["pi", "opencode"]) {
      await fromNothing(true, mouse, harness);
      await page.run(`(__hub.noList = true, __hub.takes = "house-1", true)`);
      await mouse(btn("Add", rowOf(harness)));
      const id = labelled("Model ID");
      await page.until(`document.activeElement === ${id}`);
      await page.type(id, "house-1");
      await mouse(btn("Add", rowOf(harness)));
      await says(harness, "QA House", "1 model", "Ready");
      assert.equal(await page.run(`!!${SHEET}`), false, "nothing to pick from");
      assert.deepEqual(await page.run(`Object.keys(${ROUTING}.harnesses)`), [harness]);
      told.push(await page.run(SENT));
    }
    assert.deepEqual(told[1], told[0]);
    assert.deepEqual(told[1].map((c) => c.name), ["api_provider.add", "api_provider.add", "harness.set_auth"]);
  });

  test("OpenCode signed in, with providers there already: it goes to a new one, back to its account and to a provider again", async () => {
    const HERE = rowOf("opencode");
    await page.run(`(__hub.reset((t) => (${WITH_OPENCODE}, t.account.push({ id: "acc_opencode", name: "opencode", kind: "sign_in", provider: "opencode", state: "ok", credential: "kept", rev: 1, catalog: { models: {} } }))), __hub.answerAfter = 60, true)`);
    await opened(true, mouse, "opencode");
    await says("opencode", "Ready");
    await mouse(btn("Use an API key", HERE));
    // Those there are offered, and nothing is moved by looking.
    const select = `${HERE}.querySelector('select[aria-label="API provider for OpenCode"]')`;
    await page.until(`!!${select}`);
    assert.deepEqual(await page.run(`[...${select}.options].map((o) => o.value).filter(Boolean)`), ["QA Atlas", "QA Keyboard"]);
    assert.deepEqual(await page.run(`Object.keys(${ROUTING}.harnesses)`), []);
    await mouse(btn("Add provider", HERE));
    await fill(mouse, "QA House");
    // It runs already: the button says what else it does.
    await mouse(btn("Add and switch", HERE));
    await pickTwo(mouse);
    await mouse(DONE);
    await page.until(`!${SHEET}`);
    await says("opencode", "QA House", "2 models", "Ready");
    await page.until(`${focus} === "Continue"`, 3000);
    const way = () => page.run(`${ROUTING}.harnesses.opencode`);
    assert.deepEqual(await way(), { mode: "api", provider: "QA House" });
    const again = async (words) => {
      if (!(await page.run(`${HERE}.classList.contains("open")`))) await mouse(`${HERE}.querySelector(".onb-hb")`);
      await mouse(btn(words, HERE));
    };
    await again("Use your OpenCode account");
    await page.until(`${ROUTING}.harnesses.opencode.mode === "account"`);
    await says("opencode", "Signed in", "Ready");
    await again("Use an API key");
    await page.until(`!!${select}`);
    await page.run(`(() => { const e = ${select}; e.value = "QA House"; e.dispatchEvent(new Event("change", { bubbles: true })); return true; })()`);
    await says("opencode", "QA House", "2 models", "Ready");
    assert.deepEqual(await way(), { mode: "api", provider: "QA House" });
    assert.deepEqual(await page.run(`Object.keys(${ROUTING}.harnesses)`), ["opencode"]);
  });

  test("Settings, OpenCode: a provider is added for it, its models picked, and each switched where it stands, as Pi's are", async () => {
    const told = [];
    for (const harness of ["pi", "opencode"]) {
      await page.run(`(__hub.reset((t) => (${WITH_OPENCODE}, t.account.splice(0))), __hub.answerAfter = 200, __t.settings([${J(harness)}]))`);
      if (harness === "opencode") await mouse(segment("API Provider"));
      await mouse(btn("Add provider"));
      await fill(mouse, "QA House");
      await mouse(btn("Add"));
      await pickTwo(mouse);
      await mouse(DONE);
      await page.until(`!${SHEET}`);
      const note = `document.querySelector(".ms-models .u-set-note")?.textContent.trim()`;
      // The page lists what was picked for it; more are picked from its own button, those on ticked there already.
      await page.until(`${note} === "2 of 2 on"`);
      await mouse(btn("Add models"));
      await page.until(`document.querySelectorAll(".am-row").length === 12`);
      const unticked = `[...document.querySelectorAll(".am-row")].filter((e) => e.getAttribute("aria-selected") !== "true")`;
      assert.equal(await page.run(`${unticked}.length`), 10, `${harness}: the two on are ticked`);
      for (let n = 9; n > 5; n--) {
        await mouse(`${unticked}[0]`);
        await page.until(`${unticked}.length === ${n}`);
      }
      await mouse(btn("Apply", 'document.querySelector(".am-sh")'));
      await page.until(`!${SHEET}`);
      await page.until(`${note} === "6 of 6 on"`);
      const rows = `[...document.querySelectorAll("li[data-model]")]`;
      const tops = await page.run(`${rows}.map((e) => e.getBoundingClientRect().top)`);
      assert.deepEqual([...new Set(tops.slice(1).map((t, i) => Math.round(t - tops[i])))], [48], `${harness}: its rows are 48 px apart`);
      const order = await page.run(`${rows}.map((e) => e.dataset.model)`);
      // Three pressed one after another, none waited for: each is off at once, in its place, and none is held.
      const three = order.slice(1, 4);
      for (const name of three) {
        await mouse(`${model(name)}.querySelector("[role=switch]")`);
        assert.equal(await page.run(`${model(name)}.querySelector("[role=switch]").getAttribute("aria-checked")`), "false", `${harness}: ${name} at once`);
      }
      await page.until(`${J(three)}.every((m) => ${ROUTING}.harness_models[${J(harness)}]["api:QA House"][m] === false)`);
      await page.until(`${note} === "3 of 6 on"`);
      assert.deepEqual(await page.run(`${rows}.map((e) => e.dataset.model)`), order, "no row moves");
      assert.deepEqual(await page.run(`Object.keys(${ROUTING}.harnesses)`), [harness]);
      told.push(await page.run(SENT));
    }
    assert.deepEqual(told[1], told[0]);
  });

  test("the page threw nothing", () => assert.deepEqual(page.said, []));
});
