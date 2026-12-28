// The secret intake form's own build (VC-3, Spec Addendum): `secrets/index.html` and what it imports alone (the form,
// the typed fields, the end-to-end client of `@pill/sync/secretIntake` and the checks of `@pill/sync/vault`), into
// `dist-secrets/`, with `secrets/public/_headers` (a strict policy of its own) beside it. Deployed as its own Pages
// project at https://secrets.pill.link, with every stable release (.github/workflows/deploy-app-pages.yml), which reads
// what it was built from in `pill-build.json`, as the app's says it, and never publishes that file.
// test/secret-bundle.test.mjs builds it and checks it holds nothing of the app.
//
//   npx vite build -c vite.secrets.config.ts

import solid from "@solidjs/vite-plugin";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig, type Plugin } from "vite";
import { buildStamp } from "./vite.config.ts";

const here = (p: string) => fileURLToPath(new URL(p, import.meta.url));

/** The app's sprite with the form's own icons alone, each a name its modules say: the rest is none of the form's to send. */
function ownSprite(): Plugin {
  return {
    name: "pill-own-sprite",
    enforce: "pre",
    load(id) {
      if (!id.replaceAll("\\", "/").endsWith("/design/sprite.svg?raw")) return null;
      const dir = here("./src/secret-form");
      const said = readdirSync(dir).filter((f) => /\.tsx?$/.test(f)).map((f) => readFileSync(join(dir, f), "utf8")).join("\n");
      const own = new Set([...said.matchAll(/["'`]([ih]-[a-z][a-z0-9-]*)["'`]/g)].map((m) => m[1]));
      const sprite = readFileSync(here("./src/design/sprite.svg"), "utf8");
      return `export default ${JSON.stringify(sprite.replace(/<symbol id="([^"]+)"[\s\S]*?<\/symbol>/g, (all, name: string) => (own.has(name) ? all : "")))};`;
    },
  };
}

export default defineConfig({
  root: here("./secrets"),
  publicDir: here("./secrets/public"),
  plugins: [ownSprite(), solid(), buildStamp()],
  resolve: {
    alias: [
      { find: /^@pill\/sync\/(.+)$/, replacement: `${here("../sync/src/")}$1.ts` },
      // The package as a whole is never taken here: only its modules, one by one.
      { find: /^@pill\/sync$/, replacement: here("./secrets/no-sync-index.ts") },
    ],
  },
  build: { target: "es2022", outDir: here("./dist-secrets"), emptyOutDir: true, sourcemap: false, modulePreload: { polyfill: false } },
  server: { fs: { allow: [here(".."), here("../sync")] } },
});
