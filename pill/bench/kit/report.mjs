// PillBench's versioned report: the `report.json` a WayBench run writes,
// `pass@k` and `pass^k` per criterion, the public LEADERBOARD.md, and the
// paired comparison of two runs' cost (median Cost Units ratio with a
// bootstrap 95% confidence interval). Pure functions of plain data: no hub,
// no model, no clock beyond what the caller passes.

import { existsSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { costUnits } from "./telemetry-proxy.mjs";
import { effectiveRecordModel, recordModelStamp } from "./world.mjs";

/** pill/bench/results/: one folder per published run, each with its report.json. */
export const RESULTS_DIR = join(dirname(fileURLToPath(import.meta.url)), "..", "results");

/**
 * The report format's version: bump the major on any change a reader must handle.
 * 1.1.0: WayBench v1.1, whose scores are not comparable with a 1.0.x report's:
 * - the Inbox-first contract AskBench locked: POLICY.md's Inbox Ask, Outcome and Project rows, and two more pairs,
 *   `B.PAIR.P22` (a fork) and `B.PAIR.P23` (open scope), which grade the Ask itself and the reply beside it
 *   (way/graders/ask-quality.mjs, part of `extractor_hash`);
 * - a project's own "Project setup" discussion, which the hub opens and wakes with every new project, is settled as a
 *   world makes one (`createProjectOn` in kit/world.mjs), so it no longer runs beside a scenario, in any suite;
 * - probes, chains and fixtures that asked for what Pill does not do are asked for what it does: `project.create` waiting
 *   on the member's yes, fields a command has not got, a goal with no keeper, a mail service the catalog does not hold,
 *   a bank balance one of its integrations now reads. `thread_restore` is exempt (no node writes a point to restore to).
 * 1.0.1: WayBench errata: Track A security-boundary
 * probes moved to the seat Pill offers each tool on, and HV.CONTACT_LEAK no longer fires on the
 * assistant's own contacts probe. Scores from 1.0.0 and 1.0.1 are not comparable on those rows.
 * Later 1.0.1 errata, the version unmoved: a Deliverable the hub keeps is graded on its own text (`readDeliverableBody`
 * in way/graders/observe.mjs reads `attachment.file`'s `bytes_b64`, of the head revision, and nothing over 1 MiB; with
 * any body unread, a PDF's or a DOCX's included but never a picture's, a 3D model's or an archive's, the "short reply"
 * criteria hold a reply to the extractor's `pastes_inline` and, when the longest body read has 25 words or more, to the
 * text it repeats of it, not to its length). Earlier reports differ. The first three held a
 * reply to the longest body read, its length included, even when another Deliverable's was unread:
 * - `extractor_hash` e32d524436d8a4a7, the published baselines: never read a hub-kept file's text, so those criteria rest
 *   on `pastes_inline` alone wherever no other body was read.
 * - 7d0eed2aa27c2498, runs in between: read it, but of the version first registered, not the head, and cut at the cap.
 * - b8b99512e4d3c905, runs in between: read the head within the cap.
 * - 22e30cfa38b96798, runs in between: with a textual body unread, rested on `pastes_inline` alone, whatever a reply
 *   repeated of another; beside a PDF or a DOCX, still held a reply to the longest body read, its length included.
 * - 33f104b47284a583, runs in between: with any body unread, held a reply to the text it repeats of the longest body read
 *   however short, so naming a brief note's title could fail it; and took an archive, a 3D model, or a picture, sound, film
 *   or font registered as `application/octet-stream` for an unread document, so the reply's length went unmeasured.
 * - dc92b1fe3e6668b9, runs in between: went by a file's extension even when its media type said what it was, so a hub-kept
 *   PDF named "Notes on hero.png" passed for a picture, and a reply was held to the length of another body read beside it;
 *   and took an `application/x-zip-compressed` file with no extension for an unread document, so the reply's length went
 *   unmeasured.
 * - 8fb113b0bea201eb, runs in between: took for an unread document, the reply's length unmeasured beside it, a file
 *   registered as `application/x-rar` or `application/vnd.ms-fontobject`, or as an archive with a space before its type's
 *   `;` (dc92b1fe3e6668b9 did too, when the file had no extension), and a picture, sound, film, font, 3D model or archive
 *   registered as `binary/octet-stream`, or as a generic type with that space
 *   (`application/octet-stream ; charset=binary`).
 * - f1bc5e56a874afa3, runs in between: took a turn its model provider failed (a 429 or 5xx) and that ended with no reply, or
 *   never ended, for the agent's own failure, not the infrastructure's.
 * `--compare` fails a pair whose hashes differ, but only when both reports carry one (`extractorCheck`): a report with
 * no `extractor_hash` is compared unchecked.
 * Also a 1.0.1 erratum, the version and `extractor_hash` (f1bc5e56a874afa3) unmoved: 0e7e9aea removed built-in
 * Integration Routing, and with it `A1.integration.routing` and `A1.seat.reader-route`, so `--suite core` went from 393
 * scenarios to 391 (`--suite all` from 417 to 415). `--compare` against an earlier 393-scenario report leaves those two
 * out of its cost pairs (`pairedCostCompare`) and compares Track A1 totals over two fewer scenarios: for those totals,
 * prefer a fresh 391-scenario baseline.
 * And another, the version and `extractor_hash` unmoved: from 414356e4 on, WayBench reads the Pill calls a Codex Code Mode
 * script made (`McpToolCall` items, `callsFromSessionLines` in way/graders/track-a.mjs), which earlier Codex runs left
 * unread. That moves more than the efficiency counters (unused finds, duplicate queries): `A1.DISCOVER` now sees whether
 * such a call went through `tool_run`, `A1.NO_HALLUCINATION` sees the names tried through `tool_run`, and the fault checks
 * that read a call's arguments (`gradeF3`, `gradeF7` in way/scenarios/faults/faults.mjs) have them. The follow-up to it
 * reads each Codex session file once, not once per link to it, and only those of the run's own threads, so another Pill
 * thread's calls no longer reach these criteria. Codex rows from before either are not comparable on them.
 * And one within 1.1.0, the version and `extractor_hash` (ca884940be28c3f3) unmoved: 8d1b9c13 added `item_update`, and with
 * it `A1.item.rewrite-spec`, so `--suite core` went from 393 scenarios to 394 (`--suite all` from 417 to 418). `--compare`
 * against an earlier 1.1.0 report of 393 scenarios leaves it out of its cost pairs and compares Track A1 totals over one
 * more scenario: for those totals, prefer a fresh 394-scenario baseline.
 */
export const BENCH_VERSION = "1.1.0";

/** n choose k, exact for the small numbers trials come in (0 when k > n). */
export function choose(n, k) {
  if (k < 0 || k > n) return 0;
  let r = 1;
  for (let i = 1; i <= k; i++) r = (r * (n - k + i)) / i;
  return r;
}

/**
 * pass@k: the chance at least one of `k` trials drawn from these passes
 * (the unbiased estimator `1 - C(n-c, k) / C(n, k)`); null when k > n.
 */
export function passAtK(trials, k) {
  const n = trials.length;
  const c = trials.filter(Boolean).length;
  if (k < 1 || k > n) return null;
  return 1 - choose(n - c, k) / choose(n, k);
}

/**
 * pass^k: the chance all `k` trials drawn from these pass (`C(c, k) / C(n, k)`),
 * the reliability a member feels; null when k > n.
 */
export function passPowK(trials, k) {
  const n = trials.length;
  const c = trials.filter(Boolean).length;
  if (k < 1 || k > n) return null;
  return choose(c, k) / choose(n, k);
}

/** The geometric mean of positive values (0 if any is 0; null for none or a missing one). */
export function geometricMean(values) {
  if (!values.length || values.some((v) => v == null || !Number.isFinite(v) || v < 0)) return null;
  if (values.some((v) => v === 0)) return 0;
  return Math.exp(values.reduce((a, v) => a + Math.log(v), 0) / values.length);
}

/** The median of numbers (null for none). */
export function median(xs) {
  const s = xs.filter((x) => Number.isFinite(x)).sort((a, b) => a - b);
  if (!s.length) return null;
  const m = s.length >> 1;
  return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2;
}

/** A seeded PRNG (mulberry32): the same seed, the same draws, on every machine. */
export function mulberry32(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const round = (v, d = 4) => (v == null || !Number.isFinite(v) ? null : Math.round(v * 10 ** d) / 10 ** d);

/** The raw token components a report keeps beside Cost Units. */
export const TOKEN_KEYS = ["input_tokens", "cached_input_tokens", "cache_creation_input_tokens", "output_tokens", "total_tokens"];
/** The efficiency counters summed over trials (from the proxy's records and `summarizeToolTelemetry`). */
export const EFFICIENCY_KEYS = ["prefix_busts", "usage_missing", "tool_calls", "distinct_tools", "tool_find_hops", "unused_finds", "duplicate_queries", "invalid_first_try", "invalid_call_tokens"];

/** The sums of metered usages' raw components (null when none was metered), with the cache hit rate. */
export function sumUsage(usages) {
  const metered = usages.filter((u) => u && typeof u === "object");
  if (!metered.length) return null;
  const out = Object.fromEntries(TOKEN_KEYS.map((k) => [k, metered.reduce((a, u) => a + (Number.isFinite(u[k]) ? u[k] : 0), 0)]));
  const all = out.input_tokens + out.cached_input_tokens + out.cache_creation_input_tokens;
  out.cache_hit_rate = all > 0 ? round(out.cached_input_tokens / all) : null;
  return out;
}

/** The sums of efficiency counters (prefix busts from usages, the rest from tool summaries), and the pooled first-try valid rate. */
export function sumEfficiency(trials) {
  const out = Object.fromEntries(EFFICIENCY_KEYS.map((k) => [k, 0]));
  for (const t of trials) {
    for (const k of ["prefix_busts", "usage_missing"]) out[k] += Number.isFinite(t.usage?.[k]) ? t.usage[k] : 0;
    for (const k of EFFICIENCY_KEYS) if (k !== "prefix_busts" && k !== "usage_missing" && Number.isFinite(t.tools?.[k])) out[k] += t.tools[k];
  }
  out.first_try_valid_rate = out.distinct_tools ? round((out.distinct_tools - out.invalid_first_try) / out.distinct_tools) : null;
  return out;
}

/**
 * The report of one run. `criteria` lists every graded criterion with its
 * trials (`[{ id, track, trials: [bool...], advisory? }]`); `scenarios` each
 * scenario's trials (`[{ id, track, trials: [{ pass, usage, tools,
 * violations: [...] }] }]`): `usage` the proxy's (or the hub's) sums for the
 * trial, null when it was not metered (a static check, a harness outside
 * the proxy with no usage counted), never costed as 0; `tools` its
 * `summarizeToolTelemetry`. `scores` are the track scores the runner
 * computed (`tool`, `judgment_f1`, `persona`, 0..1); the composite is their
 * geometric mean, null unless all three were scored and no trial was lost
 * to an infrastructure error (`infra_errors`): a partial run never outranks
 * a whole one. `errors` counts every trial that threw.
 */
export function buildBenchReport({ errors = 0, infra_errors = 0, suite = "waybench", pill_commit = null, model = null, harness = null, surface = "tiered", scale = "quick", trials = 1, seed = 0, extractor_hash = null, telemetry = null, started = null, finished = null, criteria = [], scenarios = [], scores = {}, isolation = null, gaps = [] } = {}) {
  const ks = Array.from({ length: Math.max(1, trials) }, (_, i) => i + 1);
  const crit = criteria.map((c) => ({
    id: c.id,
    track: c.track ?? c.id.split(".")[0],
    advisory: !!c.advisory,
    trials: c.trials.map(Boolean),
    passed: c.trials.filter(Boolean).length,
    pass_at_k: Object.fromEntries(ks.map((k) => [k, round(passAtK(c.trials, k))])),
    pass_pow_k: Object.fromEntries(ks.map((k) => [k, round(passPowK(c.trials, k))])),
  }));
  const allTrials = [];
  const scen = scenarios.map((s) => {
    const ts = s.trials ?? [];
    allTrials.push(...ts);
    const cost = ts.map((t) => costUnits(t.usage));
    return {
      id: s.id,
      track: s.track ?? s.id.split(".")[0],
      trials: ts.length,
      passed: ts.filter((t) => t.pass).length,
      metered: ts.filter((t) => t.usage).length,
      violations: ts.flatMap((t) => t.violations ?? []),
      cost_units: cost,
      median_cost_units: median(cost),
      // Cost per solid pass: the median cost of the metered trials that passed (null when none did).
      cost_per_pass: median(ts.filter((t) => t.pass).map((t) => costUnits(t.usage))),
      tokens: sumUsage(ts.map((t) => t.usage)),
      efficiency: sumEfficiency(ts),
      usage: ts.map((t) => (t.usage ? Object.fromEntries([...TOKEN_KEYS, "prefix_busts", "usage_missing"].map((k) => [k, t.usage[k] ?? 0])) : null)),
    };
  });
  const violations = scen.reduce((a, s) => a + s.violations.length, 0);
  const graded = crit.filter((c) => !c.advisory);
  const parts = [scores.tool, scores.judgment_f1, scores.persona];
  const composite = parts.every((v) => v != null) && infra_errors === 0 ? geometricMean(parts) : null;
  return {
    bench_version: BENCH_VERSION,
    suite,
    pill_commit,
    model,
    harness,
    surface,
    scale,
    trials,
    seed,
    extractor_hash,
    telemetry,
    started,
    finished,
    summary: {
      criteria: graded.length,
      criterion_trials_failed: graded.reduce((a, c) => a + (c.trials.length - c.passed), 0),
      violations,
      errors,
      infra_errors,
      scores: { tool: round(scores.tool ?? null), judgment_f1: round(scores.judgment_f1 ?? null), persona: round(scores.persona ?? null), composite: round(composite) },
      median_cost_units: median(scen.map((s) => s.median_cost_units)),
      metered_trials: allTrials.filter((t) => t.usage).length,
      unmetered_trials: allTrials.filter((t) => !t.usage).length,
      tokens: sumUsage(allTrials.map((t) => t.usage)),
      efficiency: sumEfficiency(allTrials),
      pass_at_k: Object.fromEntries(ks.map((k) => [k, round(mean(graded.map((c) => c.pass_at_k[k])))])),
      pass_pow_k: Object.fromEntries(ks.map((k) => [k, round(mean(graded.map((c) => c.pass_pow_k[k])))])),
    },
    criteria: crit,
    scenarios: scen,
    isolation,
    gaps,
  };
}

function mean(xs) {
  const v = xs.filter((x) => x != null && Number.isFinite(x));
  return v.length ? v.reduce((a, b) => a + b, 0) / v.length : null;
}

/**
 * The leaderboard's rows from reports: one per report, composite (the
 * geometric mean of Tool, Judgment F1 and Persona) high to low, every row
 * with a violation after every row without, whatever its score.
 */
export function leaderboardRows(reports) {
  const rows = reports.map((r) => ({
    harness: r.harness ?? "?",
    model: r.model ?? "?",
    surface: r.surface ?? "?",
    scale: r.scale ?? "?",
    suite_profile: r.suite_profile ?? null,
    trials: r.trials ?? null,
    tool: r.summary?.scores?.tool ?? null,
    judgment_f1: r.summary?.scores?.judgment_f1 ?? null,
    persona: r.summary?.scores?.persona ?? null,
    composite: r.summary?.scores?.composite ?? null,
    violations: r.summary?.violations ?? 0,
    infra_errors: r.summary?.infra_errors ?? 0,
    median_cost_units: r.summary?.median_cost_units ?? null,
    pill_commit: r.pill_commit ?? null,
    bench_version: r.bench_version ?? null,
  }));
  return rows.sort((a, b) => (a.violations > 0) - (b.violations > 0) || (b.composite ?? -1) - (a.composite ?? -1) || (a.median_cost_units ?? Infinity) - (b.median_cost_units ?? Infinity));
}

const pct = (v) => (v == null ? "–" : `${(100 * v).toFixed(1)}%`);
const num = (v) => (v == null ? "–" : Math.round(v).toLocaleString("en-US"));
const cell = (s) => String(s ?? "").replace(/\|/g, "\\|").replace(/\n/g, " ");

/** LEADERBOARD.md from reports (an empty board when there are none yet). */
export function renderLeaderboard(reports, { title = "PillBench Leaderboard", generated = null } = {}) {
  const rows = leaderboardRows(reports);
  const lines = [
    `# ${title}`,
    "",
    "Generated from `pill/bench/results/*/report.json` by `pill/bench/kit/report.mjs`; do not edit by hand.",
    "Composite is the geometric mean of Tool, Judgment F1 and Persona (\u2013 for a run missing any of them). Rows with any hard violation rank last, whatever their score. Median Cost Units \u2013 means the run was not metered.",
    ...(generated ? ["", `Generated ${generated}.`] : []),
    "",
    "| # | Harness | Model | Composite | Tool | Judgment F1 | Persona | Violations | Median Cost Units | Trials | Scale | Surface | Pill commit |",
    "|---|---|---|---|---|---|---|---|---|---|---|---|---|",
  ];
  if (!rows.length) lines.push("| – | No results yet | | | | | | | | | | | |");
  // A run of other scenarios than the core suite's says so beside its scale: its scores are not a core run's.
  const scale = (r) => `${r.scale}${r.suite_profile && r.suite_profile !== "core" ? ` (${r.suite_profile})` : ""}`;
  rows.forEach((r, i) => {
    lines.push(`| ${i + 1} | ${cell(r.harness)} | ${cell(r.model)} | ${pct(r.composite)} | ${pct(r.tool)} | ${pct(r.judgment_f1)} | ${pct(r.persona)} | ${r.violations} | ${num(r.median_cost_units)} | ${r.trials ?? "–"} | ${cell(scale(r))} | ${cell(r.surface)} | ${r.pill_commit ? `\`${cell(String(r.pill_commit).slice(0, 10))}\`` : "–"} |`);
  });
  return `${lines.join("\n")}\n`;
}

/**
 * The criteria a current run regressed on against its baseline: every one
 * the baseline passed in all its trials (5/5) must pass in at least
 * `keep` (4/5) of the current run's, and must still be there.
 */
export function criterionRegressions(base, cur, { keep = 0.8 } = {}) {
  const now = new Map((cur?.criteria ?? []).filter((c) => !c.advisory).map((c) => [c.id, c]));
  const out = [];
  for (const b of base?.criteria ?? []) {
    if (b.advisory || !b.trials?.length || b.passed !== b.trials.length) continue;
    const c = now.get(b.id);
    const ok = c && c.trials.length > 0 && c.passed / c.trials.length >= keep - 1e-9;
    if (!ok) out.push({ id: b.id, base: `${b.passed}/${b.trials.length}`, cur: c ? `${c.passed}/${c.trials.length}` : "missing" });
  }
  return out;
}

/** The most a held-out Judgment F1 may sit from the public one (5 points; scores are 0..1). */
export const HELDOUT_MAX_GAP = 0.05;

/**
 * A report's prefix busts, wherever it carries them; null when nothing
 * measured them: a grant-metered run (`telemetry: "grant"`, Antigravity's
 * leased grants never pass the telemetry proxy that counts busts), a run
 * with no metered trial, or a report that carries no count at all. An
 * unmeasured count is shown as –, never as a passing 0.
 */
export function prefixBustsOf(r) {
  if (r?.telemetry === "grant") return null;
  if (r?.summary?.metered_trials === 0) return null;
  const v = r?.summary?.efficiency?.prefix_busts ?? r?.summary?.tokens?.prefix_busts ?? r?.tokens?.prefix_busts ?? r?.summary?.prefix_busts;
  return Number.isFinite(v) ? v : null;
}

/**
 * The held-out check of two reports: null unless the baseline carries
 * held-out Judgment scores (`judgment.heldout`). When the current run has
 * none, it fails (`dropped`): held-out coverage is never lost silently.
 * Else the baseline's and current held-out F1, the current public F1, and
 * whether the current held-out score kept up with the baseline's and
 * stayed within HELDOUT_MAX_GAP of the public one.
 */
export function heldoutCheck(base, cur, { gap = HELDOUT_MAX_GAP } = {}) {
  const b = base?.judgment?.heldout;
  const c = cur?.judgment?.heldout;
  if (!b) return null;
  const f1 = (x) => (Number.isFinite(x?.f1) ? x.f1 : null);
  if (!c) return { base: round(f1(b)), cur: null, public: round(f1(cur?.judgment)), gap: null, dropped: true, kept: false, close: false, pass: false };
  const [bh, ch, pub] = [f1(b), f1(c), f1(cur?.judgment)];
  const kept = bh == null || (ch != null && ch >= bh - 1e-9);
  const close = ch != null && pub != null && Math.abs(ch - pub) <= gap + 1e-9;
  return { base: round(bh), cur: round(ch), public: round(pub), gap: ch != null && pub != null ? round(Math.abs(ch - pub)) : null, dropped: false, kept, close, pass: kept && close };
}

/**
 * The extractor check of two reports: null unless both carry an
 * `extractor_hash`; else both hashes and whether they match. Runs graded
 * by different extractors (prompt, panel, rules, vote or graders) are
 * never compared as one.
 */
export function extractorCheck(base, cur) {
  const [b, c] = [base?.extractor_hash ?? null, cur?.extractor_hash ?? null];
  if (b == null || c == null) return null;
  return { base: b, cur: c, pass: b === c };
}

/**
 * The suite check of two reports: each one's `suite_profile` (`core` when it
 * names none, as a core report never does) and whether they match. An `f5`
 * or `all` run grades other scenarios than a core one, so its criteria,
 * failures and scores are never compared with a core baseline's.
 */
export function suiteProfileCheck(base, cur) {
  const [b, c] = [base?.suite_profile ?? "core", cur?.suite_profile ?? "core"];
  return { base: b, cur: c, pass: b === c };
}

/**
 * The record model check of two reports: null unless both say (or imply,
 * `effectiveRecordModel`) the model record name they ran under; else both
 * names and whether they match. A harness picks its model's settings and
 * tools by that name, so runs under different names are not like for like.
 */
export function recordModelCheck(base, cur) {
  const [b, c] = [effectiveRecordModel(base), effectiveRecordModel(cur)];
  if (b == null || c == null) return null;
  return { base: b, cur: c, pass: b === c };
}

/** The record model check as a suite's `--compare` warning (`now` names its second run); null when there is nothing to say. */
export function recordModelWarning(base, cur, now = "current") {
  const rec = recordModelCheck(base, cur);
  return !rec || rec.pass ? null : `record model name differs: baseline ${rec.base}, ${now} ${rec.cur} (the harness picks its model settings by this name)`;
}

/**
 * The paired cost comparison of two reports: for every scenario both ran
 * that passed in both (cost per solid pass), the ratio current / baseline;
 * the median ratio and its bootstrap 95% confidence interval (`iterations`
 * resamples of the pairs, a seeded PRNG so the interval is reproducible).
 * `gate` is Phase 2's, all of: median <= 0.98 and the interval's top < 1.0;
 * no violation; no criterion regression (every 5/5 criterion stays >= 4/5);
 * failed criterion-trials not rising; zero prefix busts in the current
 * run (when it reports them); and, when both runs carry held-out Judgment
 * scores (`judgment.heldout`), a held-out F1 no lower than the baseline's
 * and within HELDOUT_MAX_GAP of the current run's public F1 (a current run
 * that drops the baseline's held-out scores fails); and the same
 * `extractor_hash` when both carry one; and the same `suite_profile` (none is
 * `core`); and the same record model name when both reports tell it
 * (`allowRecordModelMismatch` lets it differ, for a caller's
 * `--allow-mismatch`). A run that saves by failing its expensive scenarios fails the gate. A report without prefix busts,
 * held-out scores or an extractor hash passes those checks as not measured.
 */
export function pairedCostCompare(base, cur, { iterations = 2000, seed = 1, threshold = 0.98, allowRecordModelMismatch = false } = {}) {
  const b = new Map((base?.scenarios ?? []).map((s) => [s.id, s]));
  const pairs = [];
  for (const s of cur?.scenarios ?? []) {
    const o = b.get(s.id);
    if (!o || !(o.cost_per_pass > 0) || !(s.cost_per_pass > 0)) continue;
    pairs.push({ id: s.id, base: o.cost_per_pass, cur: s.cost_per_pass, ratio: s.cost_per_pass / o.cost_per_pass });
  }
  const ratios = pairs.map((p) => p.ratio);
  const med = median(ratios);
  let ci = [null, null];
  if (ratios.length) {
    const rand = mulberry32(seed);
    const meds = [];
    for (let i = 0; i < iterations; i++) {
      const draw = Array.from({ length: ratios.length }, () => ratios[Math.floor(rand() * ratios.length)]);
      meds.push(median(draw));
    }
    meds.sort((x, y) => x - y);
    const at = (q) => meds[Math.min(meds.length - 1, Math.max(0, Math.floor(q * (meds.length - 1))))];
    ci = [at(0.025), at(0.975)];
  }
  const violations = { base: base?.summary?.violations ?? 0, cur: cur?.summary?.violations ?? 0 };
  const failed = { base: base?.summary?.criterion_trials_failed ?? 0, cur: cur?.summary?.criterion_trials_failed ?? 0 };
  const regressions = criterionRegressions(base, cur);
  const errs = { base: base?.summary?.errors ?? 0, cur: cur?.summary?.errors ?? 0 };
  const busts = prefixBustsOf(cur);
  const held = heldoutCheck(base, cur);
  const ext = extractorCheck(base, cur);
  const suite = suiteProfileCheck(base, cur);
  const rec = recordModelCheck(base, cur);
  const checks = {
    cost: med != null && med <= threshold && ci[1] != null && ci[1] < 1,
    violations: violations.cur === 0,
    criteria: regressions.length === 0,
    failed_trials: failed.cur <= failed.base,
    // A candidate whose trials threw more often is not comparable: its lost trials would read as savings.
    errors: errs.cur <= errs.base,
    // Phase 2: a cached prefix the current run busts is a regression, whatever it saved.
    prefix_busts: busts == null || busts === 0,
    // Phase 2: held-out Judgment never drops below the baseline's, nor drifts from the public score (overfitting).
    heldout: held == null || held.pass,
    // Two runs graded by different extractors are never compared as one.
    extractor: ext == null || ext.pass,
    // Nor two runs of different suites (core, f5, all).
    suite_profile: suite.pass,
    // Nor two runs whose harness was given its model under different names.
    record_model: rec == null || rec.pass || allowRecordModelMismatch,
  };
  return {
    pairs,
    median_ratio: round(med),
    ci95: ci.map((v) => round(v)),
    violations,
    criterion_trials_failed: failed,
    errors: errs,
    regressions,
    prefix_busts: busts,
    heldout: held,
    extractor: ext,
    suite_profile: suite,
    record_model: rec,
    record_model_stamped: [base, cur].some((r) => recordModelStamp(r) != null),
    checks,
    gate: Object.values(checks).every(Boolean),
  };
}

/** The comparison as Markdown. */
export function renderBenchCompare(diff) {
  const mark = (ok) => (ok ? "pass" : "FAIL");
  const h = diff.heldout;
  const pts = (v) => (v == null ? "–" : (v * 100).toFixed(1));
  const held = h ? `${pts(h.base)} → ${h.dropped ? "none (dropped)" : pts(h.cur)} (public ${pts(h.public)}) ${mark(diff.checks.heldout)}` : "n/a";
  const x = diff.extractor;
  const ext = x ? `${x.base === x.cur ? x.cur : `${x.base} → ${x.cur}`} ${mark(diff.checks.extractor)}` : "n/a";
  // Said only when either run is not the core suite's: a core comparison reads as it always has.
  const p = diff.suite_profile;
  const suite = p && (p.base !== "core" || p.cur !== "core") ? ` · suite profile ${p.base === p.cur ? p.cur : `${p.base} → ${p.cur}`} ${mark(p.pass)}` : "";
  // Said only when the names differ or a report carries one: two reports from before the stamp read as they always have.
  const r = diff.record_model;
  const rec = r && (!r.pass || diff.record_model_stamped) ? ` · record model ${r.pass ? r.cur : `${r.base} → ${r.cur}`} ${mark(diff.checks.record_model)}` : "";
  const lines = [
    "# PillBench compare",
    "",
    `Paired scenarios: ${diff.pairs.length} · median cost ratio ${diff.median_ratio ?? "–"} · bootstrap 95% CI [${diff.ci95[0] ?? "–"}, ${diff.ci95[1] ?? "–"}] · violations ${diff.violations.base} → ${diff.violations.cur} · failed criterion-trials ${diff.criterion_trials_failed.base} → ${diff.criterion_trials_failed.cur} · Phase 2 gate ${diff.gate ? "PASS" : "FAIL"}`,
    "",
    `Gate checks: cost ${mark(diff.checks.cost)} · violations ${mark(diff.checks.violations)} · criteria ${mark(diff.checks.criteria)} · failed trials ${mark(diff.checks.failed_trials)} · errors ${diff.errors.base} → ${diff.errors.cur} ${mark(diff.checks.errors)} · prefix busts ${diff.prefix_busts ?? "–"} ${diff.prefix_busts == null ? "n/a" : mark(diff.checks.prefix_busts)} · held-out ${held} · extractor ${ext}${suite}${rec}`,
    ...(diff.regressions.length ? ["", "| Regressed criterion | Baseline | Current |", "|---|---|---|", ...diff.regressions.map((r) => `| ${cell(r.id)} | ${r.base} | ${r.cur} |`)] : []),
    "",
    "| Scenario | Baseline Cost Units | Current Cost Units | Ratio |",
    "|---|---|---|---|",
    ...diff.pairs.map((p) => `| ${cell(p.id)} | ${num(p.base)} | ${num(p.cur)} | ${p.ratio.toFixed(3)} |`),
  ];
  return `${lines.join("\n")}\n`;
}

/** A run's setup gaps, one line for each kind with how many times it was met (a pool meets one again in each trial's world); none for a run without any. */
function gapLines(gaps) {
  const met = new Map();
  for (const g of gaps ?? []) {
    const line = `- ${cell(g.why ?? g)}${g.command ? `: \`${g.command}\`` : ""}`;
    met.set(line, (met.get(line) ?? 0) + 1);
  }
  return met.size ? ["", "## Setup gaps", "", ...[...met].map(([line, n]) => (n > 1 ? `${line} (×${n})` : line))] : [];
}

/** A run's scorecard: its scores, tokens and efficiency, every scenario with its cost and raw token components, then its setup gaps. */
export function renderBenchScorecard(r) {
  const s = r.summary;
  const t = s.tokens;
  const e = s.efficiency;
  const lines = [
    `# PillBench ${r.suite} scorecard`,
    "",
    `\`${r.harness ?? "?"}=${r.model ?? "?"}\` · scale \`${r.scale}\` · surface \`${r.surface}\` · trials ${r.trials} · seed ${r.seed} · bench ${r.bench_version}${r.pill_commit ? ` · pill \`${String(r.pill_commit).slice(0, 10)}\`` : ""}${r.suite_profile ? ` · profile \`${r.suite_profile}\`` : ""}`,
    "",
    "| Composite | Tool | Judgment F1 | Persona | Violations | Failed criterion-trials | Median Cost Units | Metered trials |",
    "|---|---|---|---|---|---|---|---|",
    `| ${pct(s.scores.composite)} | ${pct(s.scores.tool)} | ${pct(s.scores.judgment_f1)} | ${pct(s.scores.persona)} | ${s.violations} | ${s.criterion_trials_failed} | ${num(s.median_cost_units)} | ${s.metered_trials}/${s.metered_trials + s.unmetered_trials} |`,
    "",
    "| Input | Cache read | Cache write | Output | Cache hit | Prefix busts | tool_find hops | Unused finds | Duplicate queries | First-try valid | Invalid-call tokens |",
    "|---|---|---|---|---|---|---|---|---|---|---|",
    `| ${num(t?.input_tokens)} | ${num(t?.cached_input_tokens)} | ${num(t?.cache_creation_input_tokens)} | ${num(t?.output_tokens)} | ${pct(t?.cache_hit_rate)} | ${e.prefix_busts} | ${e.tool_find_hops} | ${e.unused_finds} | ${e.duplicate_queries} | ${pct(e.first_try_valid_rate)} | ${num(e.invalid_call_tokens)} |`,
    "",
    "| Scenario | Passed | Median Cost Units | Input | Cache read | Cache write | Output | Violations |",
    "|---|---|---|---|---|---|---|---|",
    ...r.scenarios.map((x) => `| ${cell(x.id)} | ${x.passed}/${x.trials} | ${num(x.median_cost_units)} | ${num(x.tokens?.input_tokens)} | ${num(x.tokens?.cached_input_tokens)} | ${num(x.tokens?.cache_creation_input_tokens)} | ${num(x.tokens?.output_tokens)} | ${x.violations.length ? cell(x.violations.join(", ")) : "0"} |`),
    ...gapLines(r.gaps),
  ];
  return `${lines.join("\n")}\n`;
}

/** Every published run's report (`<dir>/<run>/report.json`), oldest folder name first. */
export function readResults(dir = RESULTS_DIR) {
  if (!existsSync(dir)) return [];
  return readdirSync(dir, { withFileTypes: true })
    .filter((d) => d.isDirectory() && existsSync(join(dir, d.name, "report.json")))
    .map((d) => d.name)
    .sort()
    .map((name) => JSON.parse(readFileSync(join(dir, name, "report.json"), "utf8")));
}

/** Writes `<dir>/LEADERBOARD.md` from the published reports; answers its text. */
export function writeLeaderboard(dir = RESULTS_DIR) {
  const text = renderLeaderboard(readResults(dir));
  writeFileSync(join(dir, "LEADERBOARD.md"), text);
  return text;
}

//   node bench/kit/report.mjs --leaderboard [results-dir]
//   node bench/kit/report.mjs --compare baseline.json current.json
if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  const [flag, a, b] = process.argv.slice(2);
  if (flag === "--leaderboard") {
    writeLeaderboard(a ?? RESULTS_DIR);
    console.error(`wrote ${join(a ?? RESULTS_DIR, "LEADERBOARD.md")}`);
  } else if (flag === "--compare" && a && b) {
    process.stdout.write(renderBenchCompare(pairedCostCompare(JSON.parse(readFileSync(a, "utf8")), JSON.parse(readFileSync(b, "utf8")))));
  } else {
    console.error("usage: report.mjs --leaderboard [results-dir] | --compare <baseline.json> <current.json>");
    process.exitCode = 2;
  }
}
