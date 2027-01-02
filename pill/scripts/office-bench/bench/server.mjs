// Static server for the browser bench: serves the bench folder (node_modules, corpus, engines, harness) on 127.0.0.1
// with an import map built from every installed package's `exports`, so engines load unbundled exactly as npm ships
// them (their `new URL("x.wasm", import.meta.url)` and module workers keep working). It logs every request with its
// byte count and sends NO COOP/COEP headers unless `coi` is set, which is what tells us whether an engine needs them.
import { createServer } from "node:http";
import { readFileSync, existsSync, statSync, readdirSync, createReadStream } from "node:fs";
import { join, extname, normalize, sep } from "node:path";

const TYPES = { ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".mjs": "text/javascript", ".cjs": "text/javascript", ".json": "application/json", ".wasm": "application/wasm", ".css": "text/css", ".xlsx": "application/octet-stream", ".docx": "application/octet-stream", ".pptx": "application/octet-stream", ".png": "image/png", ".svg": "image/svg+xml", ".woff2": "font/woff2", ".ttf": "font/ttf", ".otf": "font/otf", ".map": "application/json", ".postcard": "application/octet-stream", ".zst": "application/octet-stream", ".bin": "application/octet-stream" };

function pick(target) {
  if (typeof target === "string") return target;
  if (Array.isArray(target)) return target.map(pick).find(Boolean) ?? null;
  if (target && typeof target === "object") {
    for (const k of ["browser", "import", "module", "default"]) if (k in target) { const v = pick(target[k]); if (v) return v; }
  }
  return null;
}

/** Import map entries for one package directory (`/node_modules/<name>`). */
function packageEntries(name, dir, base) {
  const pj = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
  const out = {};
  const ex = pj.exports;
  if (ex && typeof ex === "object" && !Array.isArray(ex) && Object.keys(ex).some((k) => k.startsWith("."))) {
    for (const [k, v] of Object.entries(ex)) {
      const t = pick(v);
      if (!t) continue;
      if (k.includes("*")) {
        const [kp] = k.split("*");
        const [tp] = t.split("*");
        out[`${name}${kp.slice(1)}`] = `${base}/${tp.replace(/^\.\//, "")}`;
      } else out[k === "." ? name : `${name}${k.slice(1)}`] = `${base}/${t.replace(/^\.\//, "")}`;
    }
  } else {
    const main = pick(ex) || pj.browser && typeof pj.browser === "string" && pj.browser || pj.module || pj.main || "index.js";
    out[name] = `${base}/${main.replace(/^\.\//, "")}`;
  }
  out[`${name}/`] = `${base}/`;
  return out;
}

export function buildImportMap(root) {
  const imports = {};
  const nm = join(root, "node_modules");
  const visit = (dir, urlBase, scope) => {
    if (!existsSync(dir)) return;
    for (const n of readdirSync(dir)) {
      if (n.startsWith(".")) continue;
      const p = join(dir, n);
      if (n.startsWith("@")) { for (const m of readdirSync(p)) add(`${n}/${m}`, join(p, m), `${urlBase}/${n}/${m}`); continue; }
      add(n, p, `${urlBase}/${n}`);
    }
    function add(name, p, url) {
      if (!existsSync(join(p, "package.json"))) return;
      try { Object.assign(scope, packageEntries(name, p, url)); } catch {}
    }
  };
  visit(nm, "/node_modules", imports);
  return { imports };
}

/**
 * @param {{ root: string, port?: number, coi?: boolean }} opts
 * @returns {Promise<{ url: string, log: Array<{path:string,bytes:number,status:number,at:number}>, close: () => Promise<void>, reset: () => void }>}
 */
export function startServer({ root, port = 0, coi = false }) {
  const importMap = JSON.stringify(buildImportMap(root));
  const log = [];
  const server = createServer((req, res) => {
    const headers = { "Cache-Control": "no-store", "Access-Control-Allow-Origin": "*" };
    if (coi) Object.assign(headers, { "Cross-Origin-Opener-Policy": "same-origin", "Cross-Origin-Embedder-Policy": "require-corp", "Cross-Origin-Resource-Policy": "same-origin" });
    let rel;
    try {
      rel = decodeURIComponent(new URL(req.url, "http://x").pathname);
    } catch {
      res.writeHead(400, headers); // a malformed escape (`/%zz`)
      res.end("bad request");
      log.push({ path: req.url, bytes: 0, status: 400, at: Date.now() });
      return;
    }
    if (rel === "/importmap.json") {
      res.writeHead(200, { ...headers, "Content-Type": "application/json" });
      res.end(importMap);
      log.push({ path: rel, bytes: importMap.length, status: 200, at: Date.now() });
      return;
    }
    const file = normalize(join(root, rel));
    if (!file.startsWith(root + sep) || !existsSync(file) || statSync(file).isDirectory()) {
      res.writeHead(404, headers);
      res.end("not found");
      log.push({ path: rel, bytes: 0, status: 404, at: Date.now() });
      return;
    }
    let body;
    if (rel.endsWith(".html")) body = readFileSync(file, "utf8").replace("<!--IMPORTMAP-->", `<script type="importmap">${importMap}</script>`);
    const size = body ? Buffer.byteLength(body) : statSync(file).size;
    res.writeHead(200, { ...headers, "Content-Type": TYPES[extname(file)] || "application/octet-stream", "Content-Length": size });
    if (body) res.end(body);
    else createReadStream(file).pipe(res);
    log.push({ path: rel, bytes: size, status: 200, at: Date.now() });
  });
  return new Promise((resolve) => {
    server.listen(port, "127.0.0.1", () => {
      const { port: p } = server.address();
      resolve({ url: `http://127.0.0.1:${p}`, log, reset: () => (log.length = 0), close: () => new Promise((r) => server.close(() => r())) });
    });
  });
}
