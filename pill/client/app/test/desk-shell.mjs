// A stand-in for the desktop app's shell (`pill/desktop/src/workspace.rs`, `script.rs`), for a page in a browser: the
// built app served on an address of its own, as the shell serves it while no hub runs here, and the bridge each page
// starts with, its facts constants read as the page loads. What it is asked it does in the shell's order: it answers,
// then the window opens in the mode that comes of it. The token is held here and handed over in memory alone.

import { createServer } from "node:http";
import { readFileSync, statSync } from "node:fs";
import { extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const DIST = resolve(fileURLToPath(new URL(".", import.meta.url)), "../dist");
const KIND = { ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".json": "application/json", ".wasm": "application/wasm", ".woff2": "font/woff2", ".webmanifest": "application/manifest+json" };

/** `home`: the address of the Pill on this computer (its own hub's page). `state.slow`: how long (ms) `connect` takes to answer. */
export async function deskShell(home, { computer = "Maya's MacBook", dist = DIST } = {}) {
  const state = { mode: "local", local: "used", name: null, entry: null, fault: null, token: null, refuse: null, slow: 0 };
  /** Every command, in order, its token never among them. */
  const asked = [];
  let page = "";
  const at = () => (state.mode === "local" ? home : page);
  const run = (cmd, args) => {
    asked.push([cmd, args.entry ? { entry: args.entry, name: args.name, local: args.local, theme: args.theme } : (args.name ?? null)]);
    if (state.refuse) return { ok: false, why: state.refuse };
    if (cmd === "rename") return (state.name = args.name), { ok: true, stay: true };
    if (cmd === "connect") Object.assign(state, { mode: "connected", entry: args.entry, token: args.token, local: args.local, name: args.name ?? null, fault: null });
    if (cmd === "disconnect") Object.assign(state, { mode: "choosing", entry: null, token: null, name: null, fault: null });
    if (cmd === "useThisComputer") state.mode = "local";
    if (cmd === "retry") return state.token ? ((state.fault = null), { ok: true }) : { ok: false, why: "key_store" };
    return { ok: true };
  };
  const server = createServer((req, res) => {
    const path = req.url.split("?")[0];
    const say = (code, kind, body) => res.writeHead(code, { "content-type": kind, "access-control-allow-origin": "*", "cache-control": "no-store" }).end(body);
    if (path === "/__shell/state") {
      const { token, refuse, slow, ...facts } = state;
      return say(200, "application/json", JSON.stringify({ facts: { ...facts, computer }, token: state.mode === "connected" && !state.fault ? token : null, local: state.mode === "local" }));
    }
    if (path.startsWith("/__shell/")) {
      let body = "";
      req.on("data", (d) => (body += d));
      return void req.on("end", async () => {
        if (path === "/__shell/connect" && state.slow) await new Promise((r) => setTimeout(r, state.slow));
        const { stay, ...done } = run(path.slice(9), JSON.parse(body || "{}"));
        say(200, "application/json", JSON.stringify({ done, next: done.ok && !stay ? `${at()}/` : null }));
      });
    }
    if (["/pill.json", "/healthz", "/whats-new.json"].includes(path)) return say(404, "text/plain", "");
    let file = join(dist, path);
    try {
      if (!statSync(file).isFile()) throw 0;
    } catch {
      if (extname(path)) return say(404, "text/plain", "");
      file = join(dist, "index.html");
    }
    say(200, KIND[extname(file)] ?? "application/octet-stream", readFileSync(file));
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  page = `http://127.0.0.1:${server.address().port}`;
  /** What each page runs first, as the shell's own script does. */
  const script = `(() => {
    if (window.top !== window || ![${JSON.stringify(home)}, ${JSON.stringify(page)}].includes(location.origin)) return;
    const x = new XMLHttpRequest();
    x.open("GET", "${page}/__shell/state", false);
    x.send();
    const { facts, token, local } = JSON.parse(x.responseText);
    // The hub's own page is handed its token by the demo's address, as before.
    if (!local) {
      let t = token;
      window.__pillTakeDeviceToken = () => { const was = t; t = null; return was; };
      // The other device's address, made where none is kept. Taking it away again is the app's.
      if (facts.entry && !localStorage.getItem("pill.hub")) localStorage.setItem("pill.hub", JSON.stringify(facts.entry));
    }
    const call = (cmd, args) => fetch("${page}/__shell/" + cmd, { method: "POST", body: JSON.stringify(args ?? {}) }).then((r) => r.json()).then(({ done, next }) => { if (next) setTimeout(() => location.replace(next), 60); return done; });
    const workspace = Object.freeze({ version: 1, ...facts, connect: (r) => call("connect", r), disconnect: () => call("disconnect"), useThisComputer: () => call("useThisComputer"), retry: () => call("retry"), rename: (name) => call("rename", { name }).then(() => {}) });
    window.__PILL_DESKTOP__ = Object.freeze({ version: 2, workspace });
  })();`;
  return { state, asked, script, page: () => page, at, close: () => new Promise((r) => (server.closeAllConnections(), server.close(r))) };
}
