// What fills in a lab's stand-in for one of the app's modules.

import { existsSync, readFileSync } from "node:fs";
import { resolve } from "node:path";

/**
 * The names of the values a module's text exports, never its types: what it declares (`export const`, `function`,
 * `async function`, `class`, …, and each name of a flat `export const [a, b] =`) and what it lists (`export { a, b as c }`,
 * its own or another module's with `from`, and `export * as d`). Not seen, and in none of the app's sources but the
 * first: what a bare `export *` passes on, `export const { a } =`, and the second name of `export const a = 1, b = 2`.
 * `lines`: only an `export` that starts a line, as the app's own sources are written, so none a comment there speaks
 * of; a stand-in may hold several on one line.
 */
export function valueExports(text, { lines = false } = {}) {
  const at = lines ? "^" : "(?<![\\w$.])";
  const names = new Set();
  const declared = new RegExp(`${at}export\\s+(?:(?:async\\s+)?function\\b\\s*\\*?|(?:const|let|var|class)\\b|\\*\\s*as\\b)\\s*([A-Za-z_$][\\w$]*)`, "gm");
  for (const m of text.matchAll(declared)) names.add(m[1]);
  const parts = (list) => list.replace(/\/\*[\s\S]*?\*\/|\/\/.*$/gm, "").split(",").map((part) => part.trim());
  for (const m of text.matchAll(new RegExp(`${at}export\\s+(?:const|let|var)\\s*\\[([^\\]]*)\\]`, "gm")))
    for (const t of parts(m[1])) {
      // A place left empty (`[, b]`) names nothing; `...rest` and `b = 1` name `rest` and `b`.
      const name = /^(?:\.{3}\s*)?([A-Za-z_$][\w$]*)/.exec(t);
      if (name) names.add(name[1]);
    }
  for (const m of text.matchAll(new RegExp(`${at}export\\s*\\{([^}]*)\\}`, "gm")))
    for (const t of parts(m[1])) {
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
