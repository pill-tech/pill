// The app's own stylesheets as a whole, for a page of a test's that is drawn under them all at once: main.tsx's, in its
// order, with those only later screens are drawn by (`src/design/late.ts`) back where each stands among them
// (`chunks.ts` puts them there in a build).

import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const importsOf = (file, from) => [...readFileSync(resolve(SRC, file), "utf8").matchAll(/^import "\.\/([^"]+\.css)";/gm)].map((m) => `${from}${m[1]}`);

/** The first of main.tsx's sheets that each run of late ones stands ahead of; none, after them all. */
const AHEAD_OF = [
  ["design/fonts.css", ["design/oauth-capture.css"]],
  ["design/screens.css", ["design/ask.css"]],
  ["design/first-under-settings.css", ["design/memory.css", "design/accounts.css", "design/places2.css"]],
  ["design/r5a-pal.css", ["design/settings2.css", "design/settings-fix.css"]],
  ["design/r5a-core.css", ["design/outcome-ledger.css", "design/r5a-settings.css", "design/r5a-assistant.css"]],
  ["design/first-over-settings.css", ["design/r5b-ops.css"]],
  ["design/r5c-polish.css", ["design/r5b-accounts-usage.css"]],
  ["design/picker-fixes.css", ["design/thread-tools.css"]],
  ["design/slot-wait.css", ["design/high-contrast-later.css", "design/asks-fixes.css", "design/asks-pages.css", "design/asks-blocks.css"]],
  ["design/copy-id.css", ["design/roles.css", "design/roles-ux.css", "design/stepper.css"]],
  ["design/structured-content.css", ["design/sender-name.css"]],
  ["design/entity-hover.css", ["design/whats-new.css"]],
  ["design/views.css", ["design/entity-card.css", "design/vault.css", "design/vault-password.css", "design/card-share.css", "design/integrations.css", "design/vault-list.css", "design/vault-item.css"]],
  ["design/in-app.css", ["design/connections.css"]],
  ["design/context-menu.css", ["design/cards.css", "design/cards2.css"]],
  [null, ["design/high-contrast-rings-later.css", "design/appimage.css"]],
];

/** Each by its path under `src/`. */
export function appSheets() {
  const all = importsOf("main.tsx", "");
  for (const [next, late] of AHEAD_OF) {
    if (next && !all.includes(next)) throw new Error(`app-sheets.mjs: main.tsx no longer imports ${next}`);
    all.splice(next ? all.indexOf(next) : all.length, 0, ...late);
  }
  const lost = importsOf("design/late.ts", "design/").filter((s) => !all.includes(s));
  if (lost.length || new Set(all).size !== all.length) throw new Error(`app-sheets.mjs: say where ${lost.join(", ") || "a sheet named twice"} stands`);
  return all;
}

/** The same as main.tsx would import them. */
export const appSheetImports = () => appSheets().map((s) => `import "./${s}";`).join("\n");
