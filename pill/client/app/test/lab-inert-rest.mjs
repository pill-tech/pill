// What fills in a lab's stand-in for one of the app's modules.

import { existsSync, readFileSync } from "node:fs";
import { resolve } from "node:path";

/**
 * The names of the values a module's text exports, never its types: what it declares (`export const`, `function`,
 * `async function`, `class`, …) and what it lists (`export { a, b as c }`, its own or another module's with `from`, and
 * `export * as d`). A bare `export *` names nothing, and is not followed. `lines`: only an `export` that starts a line, as the app's own sources
 * are written, so none a comment there speaks of; a stand-in may hold several on one line.
 */
export function valueExports(text, { lines = false } = {}) {
  const at = lines ? "^" : "(?<![\\w$.])";
  const names = new Set();
  const declared = new RegExp(`${at}export\\s+(?:(?:async\\s+)?function\\b\\s*\\*?|(?:const|let|var|class)\\b|\\*\\s*as\\b)\\s*([A-Za-z_$][\\w$]*)`, "gm");
  for (const m of text.matchAll(declared)) names.add(m[1]);
  for (const m of text.matchAll(new RegExp(`${at}export\\s*\\{([^}]*)\\}`, "gm")))
    for (const part of m[1].replace(/\/\*[\s\S]*?\*\/|\/\/.*$/gm, "").split(",")) {
      const t = part.trim();
      if (!t || /^type\s/.test(t)) continue;
      names.add(t.split(/\s+as\s+/).pop().trim());
    }
  return names;
}

/**
 * Every value the real module (`key`, its path under `src`) exports that its stand-in `stub` does not, as an inert
 * function (never called by what the lab draws): the app's modules grow exports the lab need not know of, and a module
 * whose import names one missing would stop the lab from loading at all. One the stub exports itself, in any form, is
 * left to it: a name exported twice would stop the lab as surely.
 */
export function inertRest(src, key, stub) {
  const file = ["ts", "tsx"].map((x) => resolve(src, `${key}.${x}`)).find((f) => existsSync(f));
  if (!file) return "";
  const have = valueExports(stub);
  const missing = [...valueExports(readFileSync(file, "utf8"), { lines: true })].filter((n) => !have.has(n) && n !== "default");
  return missing.length ? `\n${missing.map((n) => `export const ${n} = () => undefined;`).join("\n")}\n` : "";
}
