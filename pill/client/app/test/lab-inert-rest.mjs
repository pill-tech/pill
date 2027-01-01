// What fills in a lab's stand-in for one of the app's modules.

import { existsSync, readFileSync } from "node:fs";
import { resolve } from "node:path";

/**
 * Every value the real module (`key`, its path under `src`) exports that its stand-in `stub` does not, as an inert
 * function (never called by what the lab draws): the app's modules grow exports the lab need not know of, and a module
 * whose import names one missing would stop the lab from loading at all.
 */
export function inertRest(src, key, stub) {
  const file = ["ts", "tsx"].map((x) => resolve(src, `${key}.${x}`)).find((f) => existsSync(f));
  if (!file) return "";
  const real = readFileSync(file, "utf8");
  const names = new Set();
  for (const m of real.matchAll(/^export\s+(?:async\s+)?(?:function\*?|const|let|var|class)\s+([A-Za-z_$][\w$]*)/gm)) names.add(m[1]);
  for (const m of real.matchAll(/^export\s*\{([^}]*)\}(?!\s*from)/gm))
    for (const part of m[1].split(",")) {
      const t = part.trim();
      if (!t || t.startsWith("type ")) continue;
      names.add(t.split(/\s+as\s+/).pop().trim());
    }
  const have = new Set([...stub.matchAll(/export\s+(?:const|function|let)\s+([A-Za-z_$][\w$]*)/g)].map((m) => m[1]));
  const missing = [...names].filter((n) => !have.has(n) && n !== "default");
  return missing.length ? `\n${missing.map((n) => `export const ${n} = () => undefined;`).join("\n")}\n` : "";
}
