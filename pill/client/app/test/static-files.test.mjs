// The guards of static-files-lib.mjs, over a real server: a malformed escape is a 400, and a path out of the folder, into
// a sibling whose name starts with the folder's, or onto a folder is a 404, none of them a throw. Then that every server
// in this folder that decodes a request's path does it through the lib, or catches the throw itself.

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { createServer, request } from "node:http";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { fileUnder, requestPath, sendFile } from "./static-files-lib.mjs";

const here = dirname(fileURLToPath(import.meta.url));
let top, root, server;
const threw = [];

before(async () => {
  top = mkdtempSync(join(tmpdir(), "pill-static-files-"));
  root = join(top, "out");
  mkdirSync(join(root, "assets"), { recursive: true });
  mkdirSync(join(top, "out-sibling"));
  writeFileSync(join(root, "index.html"), "<p>index</p>");
  writeFileSync(join(root, "assets/a b.js"), "1;");
  writeFileSync(join(root, "data.bin"), "bin");
  writeFileSync(join(top, "out-sibling/secret.txt"), "secret");
  writeFileSync(join(top, "above.txt"), "above");
  server = createServer((req, res) => {
    try {
      const path = requestPath(req, res);
      if (path === null) return;
      if (path === "/own") return void res.writeHead(200).end("own");
      sendFile(res, root, path, { "cache-control": "no-store" });
    } catch (e) {
      threw.push(`${req.url}: ${e.message}`);
      res.destroy();
    }
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
});

after(async () => {
  await new Promise((r) => (server ? server.close(r) : r()));
  if (top) rmSync(top, { recursive: true, force: true });
});

/** The path sent as it stands: fetch() would resolve its `..` and its `//` first. */
const get = (path) =>
  new Promise((done, fail) => {
    request({ host: "127.0.0.1", port: server.address().port, path, agent: false }, (res) => {
      let body = "";
      res.setEncoding("utf8").on("data", (d) => (body += d)).on("end", () => done({ status: res.statusCode, headers: res.headers, body }));
    }).on("error", fail).end();
  });

test("a file in the folder is served with its type, and a server's own routes stand", async () => {
  for (const path of ["/", "/?a=1", "/index.html", "//index.html"]) {
    const r = await get(path);
    assert.deepEqual([r.status, r.headers["content-type"], r.body], [200, "text/html", "<p>index</p>"], path);
  }
  const js = await get("/assets/a%20b.js?v=%zz");
  assert.deepEqual([js.status, js.headers["content-type"], js.body], [200, "text/javascript", "1;"]);
  assert.equal((await get("/data.bin")).headers["content-type"], "application/octet-stream");
  assert.equal((await get("/own")).body, "own");
});

test("a malformed escape is a 400", async () => {
  for (const path of ["/%zz", "/%", "/%E0%A4%A", "/assets/%ff"]) assert.equal((await get(path)).status, 400, path);
  assert.deepEqual(threw, []);
});

test("outside the folder, a sibling sharing its prefix, a folder and a missing file are each a 404", async () => {
  const paths = [
    "/../out-sibling/secret.txt", "/..%2fout-sibling%2fsecret.txt", "/%2e%2e/out-sibling/secret.txt", "/../above.txt", "/assets/../../above.txt", "/..",
    "//", "///", "/.", "/assets", "/assets/", "/index.html/", "/missing.js", "/%00", `/${"a".repeat(5000)}`,
  ];
  for (const path of paths) {
    const r = await get(path);
    assert.deepEqual([r.status, r.body, r.headers["cache-control"]], [404, "", "no-store"], path.slice(0, 60));
  }
  assert.deepEqual(threw, []);
});

test("the folder may be named with a trailing slash", () => {
  assert.equal(fileUnder(`${root}/`, "/"), join(root, "index.html"));
  assert.equal(fileUnder(`${root}/`, "/../out-sibling/secret.txt"), null);
});

test("every server in this folder decodes a request's path through the lib, or catches the throw", () => {
  const bare = [];
  for (const name of readdirSync(here, { recursive: true })) {
    if (!/\.m?js$/.test(name) || /(^|[\\/])node_modules[\\/]/.test(name)) continue;
    const src = readFileSync(join(here, name), "utf8");
    for (const m of src.matchAll(/decodeURIComponent\(\(?req\.url/g)) {
      if (!/\btry \{\s*(?:return |(?:const |let )?\w+ = )?$/.test(src.slice(0, m.index))) bare.push(`${name}:${src.slice(0, m.index).split("\n").length}`);
    }
  }
  assert.deepEqual(bare, [], "these throw on `/%zz`: take the path from static-files-lib.mjs's requestPath");
});
