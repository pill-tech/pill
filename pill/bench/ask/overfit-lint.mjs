// AskBench's anti-overfit lint: no AskBench fixture text may leak into what
// Pill tells its agents, where a hill-climb could otherwise "pass" a
// scenario by quoting it. It reuses WayBench's lint (../way/overfit-lint.mjs
// `lintOverfit`, `unescapeRust`: distinctive word 6-grams, Rust string
// escapes undone) over every text the fifteen scenarios seed or send
// (member turns, the worker's task, wiki pages, decisions, the open ask),
// against the sources an ask is told from: the system prompt and tool docs
// (`hub/src/prompt.rs`, `tools.rs`), the command and read descriptions
// (`proto/src/command.rs`, `reads.rs`) and the ask and row schemas agents
// read as tool docs (`proto/src/ask.rs`, `rows.rs`), with the modules
// `command.rs` and `rows.rs` declare.
//
// It also keeps the suites apart: no AskBench n-gram may appear in another
// PillBench suite's texts (WayBench's Track B/C member texts, WikiBench's
// seeded texts, CheckInBench's seeded texts), so one suite's hill-climb
// never moves another's score by shared wording (`--no-cross` skips it).
//
//   node pill/bench/ask/overfit-lint.mjs [--n 6] [--target <file>]... [--no-cross]
//
// Exits 0 when clean, 1 on any hit (each listed with its scenario, the
// n-gram, and the file and line), 2 when a target is missing.
// ask-bench.test.mjs runs it too, so `npm --prefix pill/bench test` and CI
// enforce it.

import { existsSync, readFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { DEFAULT_N, lintOverfit, protoDomainFiles } from "../way/overfit-lint.mjs";
import { SCENARIOS, seedTexts } from "./scenarios.mjs";

export { lintOverfit, unescapeRust } from "../way/overfit-lint.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const REPO = join(here, "..", "..", "..");

/** What an agent deciding whether to ask is told from: the system prompt, the tool, command and read docs, the ask and row schemas. */
export const ASK_TARGETS = [
  join(REPO, "pill", "crates", "hub", "src", "prompt.rs"),
  join(REPO, "pill", "crates", "hub", "src", "tools.rs"),
  join(REPO, "pill", "crates", "proto", "src", "command.rs"),
  ...protoDomainFiles("command"),
  join(REPO, "pill", "crates", "proto", "src", "reads.rs"),
  join(REPO, "pill", "crates", "proto", "src", "ask.rs"),
  join(REPO, "pill", "crates", "proto", "src", "rows.rs"),
  ...protoDomainFiles("rows"),
];

/** Every text AskBench seeds or sends, as `[{ id, text }]` (`scenarios` defaults to all fifteen). */
export function askTexts(scenarios = SCENARIOS) {
  return scenarios.flatMap((s) => seedTexts(s).map((text) => ({ id: s.id, text })));
}

/** The lint over `paths` (default ASK_TARGETS): `{ hits, texts, targets }`; throws naming a missing target. */
export function lintAsk({ paths = ASK_TARGETS, n = DEFAULT_N, texts = askTexts() } = {}) {
  const missing = paths.filter((p) => !existsSync(p));
  if (missing.length) {
    const err = new Error(`overfit-lint: missing target(s): ${missing.join(", ")}`);
    err.missing = missing;
    throw err;
  }
  const hits = lintOverfit({ texts, targets: paths.map((p) => ({ path: p, text: readFileSync(p, "utf8") })), n });
  return { hits, texts: texts.length, targets: paths.length };
}

/** Every other PillBench suite's seeded texts, as lint targets `[{ path, text }]` (one per suite). */
export async function otherSuiteTargets() {
  const { scenarioTexts } = await import("../way/overfit-lint.mjs");
  const { checkInTexts } = await import("../check-in/overfit-lint.mjs");
  const way = await scenarioTexts();
  return [
    { path: "suite:waybench+wikibench", text: way.map((t) => t.text).join("\n\n") },
    { path: "suite:checkinbench", text: checkInTexts().map((t) => t.text).join("\n\n") },
  ];
}

/** The cross-suite lint: AskBench n-grams found in another suite's texts. `{ hits, texts, targets }`. */
export async function lintCrossSuite({ n = DEFAULT_N, texts = askTexts(), targets = null } = {}) {
  const t = targets ?? (await otherSuiteTargets());
  return { hits: lintOverfit({ texts, targets: t, n }), texts: texts.length, targets: t.length };
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  const args = process.argv.slice(2);
  const nAt = args.indexOf("--n");
  const n = nAt >= 0 ? Number(args[nAt + 1]) : DEFAULT_N;
  const extra = args.flatMap((a, i) => (a === "--target" ? [args[i + 1]] : []));
  let r;
  try {
    r = lintAsk({ paths: extra.length ? extra : ASK_TARGETS, n });
  } catch (e) {
    console.error(e.message);
    process.exit(e.missing ? 2 : 1);
  }
  const cross = args.includes("--no-cross") ? { hits: [], targets: 0 } : await lintCrossSuite({ n });
  const where = (p) => (String(p).startsWith("suite:") ? p : relative(process.cwd(), p) || p);
  const hits = [...r.hits, ...cross.hits];
  if (hits.length) {
    for (const h of hits) console.error(`${where(h.path)}:${h.line}: "${h.ngram}" is AskBench fixture text (${h.id})`);
    console.error(`ask overfit-lint: ${hits.length} benchmark n-gram(s) found in what the agent is told or in another suite's texts`);
    process.exit(1);
  }
  console.log(`ask overfit-lint: clean (${r.texts} fixture texts, ${r.targets} target(s), ${cross.targets} other suite(s), ${n}-grams)`);
}
