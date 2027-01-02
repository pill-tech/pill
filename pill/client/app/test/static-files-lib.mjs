// The files of one folder, answered by the small servers the browser tests and the shot scripts start on 127.0.0.1:
// a request's path decoded, and the file it names only when that is a file inside the folder. For every such server in
// this folder, each with routes of its own between the two calls:
//
//   const path = requestPath(req, res);
//   if (path === null) return;
//   …the server's own routes…
//   sendFile(res, outDir, path);

import { readFileSync, statSync } from "node:fs";
import { extname, join, resolve, sep } from "node:path";

const TYPES = {
  ".html": "text/html",
  ".js": "text/javascript",
  ".mjs": "text/javascript",
  ".css": "text/css",
  ".json": "application/json",
  ".svg": "image/svg+xml",
  ".wasm": "application/wasm",
  ".woff2": "font/woff2",
};

/** The request's path, decoded and without its query; null when an escape in it is malformed (`/%zz`), answered 400 here. */
export function requestPath(req, res) {
  try {
    return decodeURIComponent((req.url ?? "/").split("?")[0]);
  } catch {
    res.writeHead(400).end();
    return null;
  }
}

/** The file a decoded path names under `root` (`/` is its index.html), or null: outside it, a folder, or not there. */
export function fileUnder(root, path) {
  const base = resolve(root);
  const file = join(base, path === "/" ? "index.html" : path);
  if (!file.startsWith(base + sep)) return null;
  try {
    return statSync(file).isFile() ? file : null;
  } catch {
    return null; // not there, or a name no file can have (a NUL, one too long)
  }
}

/** Answers with the file `path` names under `root`, or 404 (with `missing` as its headers). */
export function sendFile(res, root, path, missing = {}) {
  const file = fileUnder(root, path);
  if (!file) return void res.writeHead(404, missing).end();
  res.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" }).end(readFileSync(file));
}
