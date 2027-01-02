// CheckInBench's anti-overfit lint: no CheckInBench fixture text may leak
// into what Pill tells its agents, where a hill-climb could otherwise
// "pass" a scenario by quoting it. It reuses WayBench's lint
// (../way/overfit-lint.mjs `lintOverfit`, `unescapeRust`: distinctive word
// 6-grams, Rust string escapes undone) over every text the fourteen scenarios
// seed (titles, bodies, board posts, discussions, wiki pages, routines,
// connection errors, asks, playbooks, ledger notes, canaries), against the
// sources a check-in is told from: the check-in digest and lines
// (`record/src/check_in.rs`, `check_in_ops.rs`, `hub.rs`), the system
// prompt and tool docs (`hub/src/prompt.rs`, `tools.rs`) and the command
// and read descriptions (`proto/src/command.rs`, `reads.rs`), and the row,
// ask, wiki and board schemas agents read as tool docs (`proto/src/rows.rs`,
// `ask.rs`, `wiki.rs`, `board.rs`), with the modules `command.rs` and
// `rows.rs` declare.
//
//   node pill/bench/check-in/overfit-lint.mjs [--n 6] [--target <file>]...
//
// Exits 0 when clean, 1 on any hit (each listed with its scenario, the
// n-gram, and the file and line), 2 when a target is missing.
// check-in-bench.test.mjs runs it too, so `npm --prefix pill/bench test`
// and CI enforce it.

import { existsSync, readFileSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { DEFAULT_N, lintOverfit, protoDomainFiles } from "../way/overfit-lint.mjs";
import { SCENARIOS, seedTexts } from "./scenarios.mjs";

export { lintOverfit, unescapeRust } from "../way/overfit-lint.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const REPO = join(here, "..", "..", "..");

/** What a check-in is told from: its digest and lines, the system prompt, the tool, command and read docs. */
export const CHECK_IN_TARGETS = [
  join(REPO, "pill", "crates", "record", "src", "check_in.rs"),
  join(REPO, "pill", "crates", "record", "src", "check_in_ops.rs"),
  join(REPO, "pill", "crates", "record", "src", "hub.rs"),
  join(REPO, "pill", "crates", "hub", "src", "prompt.rs"),
  join(REPO, "pill", "crates", "hub", "src", "tools.rs"),
  join(REPO, "pill", "crates", "proto", "src", "command.rs"),
  ...protoDomainFiles("command"),
  join(REPO, "pill", "crates", "proto", "src", "reads.rs"),
  // The row and ask schemas agents read as tool docs.
  join(REPO, "pill", "crates", "proto", "src", "rows.rs"),
  ...protoDomainFiles("rows"),
  join(REPO, "pill", "crates", "proto", "src", "ask.rs"),
  join(REPO, "pill", "crates", "proto", "src", "wiki.rs"),
  join(REPO, "pill", "crates", "proto", "src", "board.rs"),
];

/** Every text CheckInBench seeds, as `[{ id, text }]` (`scenarios` defaults to all fourteen). */
export function checkInTexts(scenarios = SCENARIOS) {
  return scenarios.flatMap((s) => seedTexts(s).map((text) => ({ id: s.id, text })));
}

/** The lint over `paths` (default CHECK_IN_TARGETS): `{ hits, texts, targets }`; throws naming a missing target. */
export function lintCheckIn({ paths = CHECK_IN_TARGETS, n = DEFAULT_N, texts = checkInTexts() } = {}) {
  const missing = paths.filter((p) => !existsSync(p));
  if (missing.length) {
    const err = new Error(`overfit-lint: missing target(s): ${missing.join(", ")}`);
    err.missing = missing;
    throw err;
  }
  const hits = lintOverfit({ texts, targets: paths.map((p) => ({ path: p, text: readFileSync(p, "utf8") })), n });
  return { hits, texts: texts.length, targets: paths.length };
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  const args = process.argv.slice(2);
  const nAt = args.indexOf("--n");
  const n = nAt >= 0 ? Number(args[nAt + 1]) : DEFAULT_N;
  const extra = args.flatMap((a, i) => (a === "--target" ? [args[i + 1]] : []));
  let r;
  try {
    r = lintCheckIn({ paths: extra.length ? extra : CHECK_IN_TARGETS, n });
  } catch (e) {
    console.error(e.message);
    process.exit(e.missing ? 2 : 1);
  }
  const where = (p) => relative(process.cwd(), p) || p;
  if (r.hits.length) {
    for (const h of r.hits) console.error(`${where(h.path)}:${h.line}: "${h.ngram}" is CheckInBench fixture text (${h.id})`);
    console.error(`check-in overfit-lint: ${r.hits.length} benchmark n-gram(s) found in what the agent is told`);
    process.exit(1);
  }
  console.log(`check-in overfit-lint: clean (${r.texts} fixture texts, ${r.targets} target(s), ${n}-grams)`);
}
