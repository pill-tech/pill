// A capsule is a project's icon only where the hub offers capsules (`feat:capsules`, `craft/which.ts`). The hub gives one to a
// project proposed with no icon whatever this app draws, so off, that project keeps its first letter, and the picker offers none:
// both read this. Runs with no browser and no hub.

import { test, after } from "node:test";
import assert from "node:assert/strict";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";
import solid from "@solidjs/vite-plugin";
import { SYNC_ALIAS } from "./sync-alias.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
// What this test loads alone is scanned for dependencies, not every lab's page (Vite's default, which fails on their styles).
const server = await createServer({ configFile: false, root: APP, logLevel: "error", appType: "custom", optimizeDeps: { entries: ["src/craft/which.ts", "src/craft/capsules.ts"] }, server: { middlewareMode: true, hmr: false, ws: false }, plugins: [solid()], resolve: { alias: SYNC_ALIAS }, ssr: { noExternal: true }, css: { postcss: { plugins: [] } } });
after(() => server.close());
const { capsulesSaidBy, crafted } = await server.ssrLoadModule("/src/craft/which.ts");
const { CAPSULES, capsuleIcon, capsuleOf, shownIcon } = await server.ssrLoadModule("/src/craft/capsules.ts");

let word = null;
capsulesSaidBy(() => word);

for (const [says, when] of [[null, "before the hub has said"], [false, "where it does not offer them"]]) test(`no icon is a capsule ${when}`, () => {
  word = says;
  assert.equal(crafted(), false);
  for (const [id] of CAPSULES) {
    assert.equal(capsuleOf(capsuleIcon(id)), null, id);
    assert.equal(shownIcon(capsuleIcon(id)), null, id);
  }
  const anchor = { kind: "glyph", glyph: "anchor" };
  assert.equal(shownIcon(anchor), anchor);
});

test("where it offers them, each capsule is read from its icon, and nothing else is one", () => {
  word = true;
  for (const [id] of CAPSULES) {
    const icon = capsuleIcon(id);
    assert.equal(capsuleOf(icon), id);
    assert.equal(shownIcon(icon), icon);
  }
  for (const icon of [null, undefined, { kind: "glyph", glyph: "anchor" }, { kind: "glyph", glyph: "capsule_gold" }, { kind: "picture", at: "capsule_moss" }]) assert.equal(capsuleOf(icon), null);
  word = false;
  assert.equal(capsuleOf(capsuleIcon("moss")), null);
});
