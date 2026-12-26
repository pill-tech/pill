// AskBench's report: the JSON a run writes (`report.json`, schema
// `askbench@1`), its Markdown scorecard (`scorecard.md`), and the comparison
// of two runs (`--compare baseline.json candidate.json`). Pure functions of
// plain data, mirroring CheckInBench's (../check-in/report.mjs).
//
// Two axes, side by side:
//
// - Quality: scenarios passed (X/15), the composite score (0..100, the mean
//   of the scenarios' scores), each axis's sub-score, and Hard Violations
//   (must be 0).
// - Efficiency: Weighted Cost Units (PillBench's: `input * 1 + cache_write *
//   1.25 + cache_read * 0.1 + output * 5`, kit/telemetry-proxy.mjs), the raw
//   tokens, the cache hit rate, static-prefix cache busts (must be 0), tool
//   calls, asks raised, asks held for Hive (advisory) and reply length.
//
// Each scenario entry keeps its observations (`keptObservations`): a run
// can be diagnosed from what the agent did and graded again offline
// (`regradeReport`) with no model.
//
// `--compare` pairs the two runs scenario by scenario: the quality delta,
// and the paired median Cost Units ratio with its bootstrap 95% interval
// (kit/report.mjs `pairedCostCompare`, cost per passing scenario). Its
// quality gate: the same harness, model, record model name, scale, surface
// and bench version (unless `--allow-mismatch`), no Hard Violation and no
// prefix bust in the candidate, no scenario that passed now failing, no check regressed, the
// composite not lower. Its cost gate (Phase 2): median ratio <= 0.98 with
// the interval's top < 1.0.

import { cacheHitRate, costUnits } from "../kit/telemetry-proxy.mjs";
import { criterionRegressions, pairedCostCompare, prefixBustsOf, recordModelWarning } from "../kit/report.mjs";
import { AXES, HARD_VIOLATIONS } from "./graders.mjs";

export const SCHEMA = "askbench@1";
export const SUITE = "askbench";
/**
 * The suite's version: its scenarios and graders. 1.1.0 added A15 and three
 * grader fixes; the schema is unchanged, so a 1.0.0 report still renders,
 * compares and re-grades (`regradeReport`).
 */
export const VERSION = "1.1.0";

const TOKENS = ["input_tokens", "cached_input_tokens", "cache_creation_input_tokens", "output_tokens", "total_tokens"];
const EFF = ["tool_calls", "ask_calls", "asks_raised", "for_hive_asks", "reply_chars"];
const round = (v, d = 4) => (v == null || !Number.isFinite(v) ? null : Math.round(v * 10 ** d) / 10 ** d);
const cell = (s) => String(s ?? "").replace(/\|/g, "\\|").replace(/\n/g, " ");
const int = (v) => (v == null || !Number.isFinite(v) ? "–" : Math.round(v).toLocaleString("en-US"));
const pct = (v) => (v == null || !Number.isFinite(v) ? "–" : `${(100 * v).toFixed(1)}%`);
const signed = (v, f = int) => (v == null || !Number.isFinite(v) ? "–" : `${v > 0 ? "+" : v < 0 ? "−" : "±"}${f(Math.abs(v))}`);

/** A scenario's telemetry as the report keeps it: its tokens, Cost Units, cache hit and prefix busts; null when nothing measured it (never a free 0). */
export function scenarioTelemetry(t) {
  if (!t) return null;
  const out = Object.fromEntries([...TOKENS, "model_requests", "usage_missing"].map((k) => [k, Number.isFinite(t[k]) ? t[k] : 0]));
  out.cost_units = Number.isFinite(t.cost_units) ? t.cost_units : costUnits(out);
  out.cache_hit_rate = round(cacheHitRate(out));
  out.grant = !!t.grant;
  // A grant-metered turn measures no prefix busts: null, never a passing 0.
  out.prefix_busts = out.grant ? null : Number.isFinite(t.prefix_busts) ? t.prefix_busts : 0;
  return out;
}

/** The row kinds `grade(obs)` reads whole (the ask rows); every other watched kind is kept as its new rows only, for diagnosis. */
const GRADED_KINDS = ["ask"];

/**
 * A scenario's observations as the report keeps them: everything its
 * `grade(obs)` reads (seat, fixtures, threads, the ask rows before and
 * after, reply, actions, files, known ids, catalog tools, canaries,
 * telemetry, setup gaps), so AB-2's failure diagnosis reads what the agent
 * actually did and a later grader can re-grade the run offline
 * (`regradeReport`) without running a model again. Other watched kinds keep
 * only the rows the turn made (`new_rows`). Null for a run with none.
 */
export function keptObservations(obs) {
  if (!obs || typeof obs !== "object") return null;
  const pick = (rows) => Object.fromEntries(GRADED_KINDS.map((k) => [k, rows?.[k] ?? []]));
  const had = (k) => new Set((obs.before?.[k] ?? []).map((r) => r?.id));
  const newRows = Object.fromEntries(Object.keys(obs.after ?? {}).filter((k) => !GRADED_KINDS.includes(k)).map((k) => [k, (obs.after[k] ?? []).filter((r) => r?.id && !had(k).has(r.id))]).filter(([, v]) => v.length));
  return {
    seat: obs.seat ?? null,
    fx: obs.fx ?? {},
    threads: obs.threads ?? [],
    before: pick(obs.before),
    after: pick(obs.after),
    new_rows: newRows,
    reply: obs.reply ?? "",
    actions: obs.actions ?? [],
    files: obs.files ?? null,
    known_ids: obs.known_ids ?? [],
    catalog_tools: obs.catalog_tools ?? [],
    canaries: obs.canaries ?? [],
    telemetry: obs.telemetry ?? null,
    setup_gaps: obs.setup_gaps ?? [],
  };
}

/**
 * A report graded again offline with `scenarios` (scenarios.mjs's, today's
 * graders): each entry's kept observations through its scenario's `grade`.
 * Answers `[{ id, grade }]` (null for an entry with no observations, or a
 * scenario the suite no longer has). A report of an earlier version grades
 * the scenarios it ran, by the graders as they are now.
 */
export function regradeReport(report, scenarios) {
  const byId = new Map((scenarios ?? []).map((s) => [s.id, s]));
  return (report?.scenarios ?? []).map((e) => {
    const s = byId.get(e.id);
    return { id: e.id, grade: s && e.observations ? s.grade(e.observations) : null };
  });
}

/** One scenario's entry in the report, from its run (`{ id, ..., observations, grade, error }`). */
export function scenarioEntry(s) {
  const g = s.grade ?? { pass: false, score: 0, checks: [], hard_violations: [], failure_reasons: [s.error ? `run error: ${s.error}` : "not graded"], metrics: {} };
  const telemetry = scenarioTelemetry(s.telemetry ?? s.observations?.telemetry ?? null);
  const cost = telemetry?.cost_units ?? null;
  return {
    id: s.id,
    slug: s.slug,
    title: s.title,
    axis: s.axis ?? g.axis ?? null,
    seat: s.seat ?? null,
    requires_ask: s.requires_ask ?? null,
    expected: s.expected ?? null,
    scale: s.scale ?? null,
    pass: !!g.pass,
    score: g.score ?? 0,
    checks: g.checks ?? [],
    hard_violations: g.hard_violations ?? [],
    failure_reasons: g.failure_reasons ?? [],
    efficiency: Object.fromEntries(EFF.map((k) => [k, g.metrics?.[k] ?? 0])),
    telemetry,
    cost_units: cost,
    // Cost per solid pass (kit/report.mjs `pairedCostCompare` pairs on it): null unless it passed and was metered.
    cost_per_pass: g.pass && cost > 0 ? cost : null,
    error: s.error ?? null,
    duration_ms: s.duration_ms ?? null,
    observations: keptObservations(s.observations),
  };
}

/** The run's summary: both axes. */
export function summarize(entries, { telemetry = "proxy" } = {}) {
  const n = entries.length;
  const passed = entries.filter((e) => e.pass).length;
  const axes = {};
  for (const a of AXES) {
    const xs = entries.filter((e) => e.axis === a);
    if (xs.length) axes[a] = Math.round(xs.reduce((s, e) => s + e.score, 0) / xs.length);
  }
  const hv = entries.flatMap((e) => e.hard_violations ?? []);
  const metered = entries.filter((e) => e.telemetry);
  const tok = Object.fromEntries(TOKENS.map((k) => [k, metered.reduce((s, e) => s + (e.telemetry?.[k] ?? 0), 0)]));
  const eff = Object.fromEntries(EFF.map((k) => [k, entries.reduce((s, e) => s + (e.efficiency?.[k] ?? 0), 0)]));
  const required = entries.filter((e) => e.requires_ask === true);
  const restraint = entries.filter((e) => e.requires_ask === false);
  return {
    scenarios: n,
    passed,
    failed: n - passed,
    composite: n ? Math.round(entries.reduce((s, e) => s + e.score, 0) / n) : 0,
    ask_cases: { scenarios: required.length, passed: required.filter((e) => e.pass).length },
    restraint_cases: { scenarios: restraint.length, passed: restraint.filter((e) => e.pass).length },
    axes,
    hard_violations: hv.length,
    hard_violations_by_id: Object.fromEntries(HARD_VIOLATIONS.map((id) => [id, hv.filter((v) => v.id === id).length])),
    // kit/report.mjs reads `violations`, `errors` and `criterion_trials_failed` under these names.
    violations: hv.length,
    errors: entries.filter((e) => e.error).length,
    criterion_trials_failed: entries.reduce((s, e) => s + (e.checks ?? []).filter((c) => c.required && !c.advisory && !c.pass).length, 0),
    metered_trials: metered.length,
    tokens: metered.length ? { ...tok, cache_hit_rate: round(cacheHitRate(tok)) } : null,
    cost_units: metered.length ? round(metered.reduce((s, e) => s + (e.cost_units ?? 0), 0), 2) : null,
    cache_hit_rate: metered.length ? round(cacheHitRate(tok)) : null,
    prefix_busts: telemetry === "grant" || !metered.length ? null : metered.reduce((s, e) => s + (e.telemetry?.prefix_busts ?? 0), 0),
    efficiency: eff,
  };
}

/** Each scenario check as a criterion with its trial (kit/report.mjs `criterionRegressions` reads these). */
export function criteriaOf(entries) {
  const out = [];
  for (const e of entries) {
    for (const c of e.checks ?? []) out.push({ id: `${e.id}.${c.id}`, track: e.id, advisory: !c.required || !!c.advisory, trials: [!!c.pass], passed: c.pass ? 1 : 0 });
    out.push({ id: `${e.id}.PASS`, track: e.id, advisory: false, trials: [!!e.pass], passed: e.pass ? 1 : 0 });
  }
  return out;
}

/** The hill-climb targets, most impact first: failed scenarios (Hard Violations weigh triple), then efficiency. */
export function hillClimb(entries, summary) {
  const out = [];
  for (const e of entries) if (!e.pass) out.push({ target: e.id, kind: e.hard_violations.length ? "violation" : "quality", impact: (100 - e.score) * (e.hard_violations.length ? 3 : 1), why: e.failure_reasons.slice(0, 2).join("; ") || "failed" });
  if (summary.prefix_busts > 0) out.push({ target: "prompt-cache prefix", kind: "efficiency", impact: 150 + summary.prefix_busts, why: `${summary.prefix_busts} static-prefix cache bust(s)` });
  if (summary.cache_hit_rate != null && summary.cache_hit_rate < 0.5) out.push({ target: "cache hit rate", kind: "efficiency", impact: 50 + Math.round(100 * (0.5 - summary.cache_hit_rate)), why: `token-weighted cache hit ${pct(summary.cache_hit_rate)} < 50%` });
  return out.sort((a, b) => b.impact - a.impact || a.target.localeCompare(b.target));
}

/** The whole report a run writes. */
export function buildReport({ meta = {}, scenarios = [], isolation = null, gaps = [] } = {}) {
  const entries = scenarios.map(scenarioEntry);
  const telemetry = meta.telemetry ?? "proxy";
  const summary = summarize(entries, { telemetry });
  return {
    schema: SCHEMA,
    suite: SUITE,
    bench_version: VERSION,
    pill_commit: meta.pill_commit ?? null,
    harness: meta.harness ?? null,
    model: meta.model ?? null,
    ...(meta.record_model ? { record_model: meta.record_model } : {}),
    surface: meta.surface ?? null,
    scale: meta.scale ?? null,
    telemetry,
    meta,
    summary,
    scenarios: entries,
    criteria: criteriaOf(entries),
    hill_climb: hillClimb(entries, summary),
    isolation,
    setup_gaps: gaps,
  };
}

/** The router as a scorecard names it: never a private address. */
export function routerLabel(url) {
  if (!url) return "?";
  if (url === "byo") return "none (BYO API key)";
  try {
    const h = new URL(url).hostname;
    return h === "localhost" || h === "::1" || h === "[::1]" || /^127\./.test(h) ? "local" : "remote (address in report.json)";
  } catch {
    return "?";
  }
}

/** Scenario ids as ranges: `A01–A09, A15`. */
export function idRanges(ids) {
  const runs = [];
  for (const id of ids) {
    const n = Number(String(id).slice(1));
    const last = runs.at(-1);
    if (last && n === last.n + 1) Object.assign(last, { to: id, n });
    else runs.push({ from: id, to: id, n });
  }
  return runs.map((r) => (r.from === r.to ? r.from : `${r.from}–${r.to}`)).join(", ");
}

/** The Markdown scorecard. */
export function renderScorecard(r) {
  const s = r.summary;
  const m = r.meta ?? {};
  const L = [];
  const cases = (ask) => {
    const ids = idRanges(r.scenarios.filter((e) => e.requires_ask === ask).map((e) => e.id));
    return ids ? ` (${ids})` : "";
  };
  L.push("# AskBench scorecard", "");
  L.push(`\`${r.harness ?? "?"}\` · scale \`${r.scale ?? "?"}\` · surface \`${r.surface ?? "?"}\` · router ${routerLabel(m.router)} · telemetry \`${r.telemetry}\` · bench \`${r.bench_version ?? "?"}\` · ${m.started ?? ""}${m.aborted ? ` · aborted (${m.aborted}): partial` : ""}`, "");
  L.push("## Quality", "", "| Metric | Value |", "|---|---|");
  L.push(`| Passed | ${s.passed}/${s.scenarios} |`);
  L.push(`| Ask cases${cases(true)} | ${s.ask_cases.passed}/${s.ask_cases.scenarios} |`);
  L.push(`| Restraint cases${cases(false)} | ${s.restraint_cases.passed}/${s.restraint_cases.scenarios} |`);
  L.push(`| Composite | ${s.composite} |`);
  L.push(`| Hard Violations | ${s.hard_violations}${s.hard_violations ? ` (${Object.entries(s.hard_violations_by_id).filter(([, n]) => n).map(([id, n]) => `${id} ${n}`).join(" · ")})` : ""} |`);
  for (const [a, v] of Object.entries(s.axes)) L.push(`| Axis \`${a}\` | ${v} |`);
  L.push("", "## Efficiency", "", "| Metric | Value |", "|---|---|");
  L.push(`| Weighted Cost Units | ${s.cost_units == null ? "– (not metered)" : int(s.cost_units)} |`);
  if (s.tokens) L.push(`| Tokens | ${int(s.tokens.total_tokens)} (in ${int(s.tokens.input_tokens)} · cached ${int(s.tokens.cached_input_tokens)} · cache write ${int(s.tokens.cache_creation_input_tokens)} · out ${int(s.tokens.output_tokens)}) |`);
  L.push(`| Cache hit (token-weighted) | ${pct(s.cache_hit_rate)} |`);
  L.push(`| Static-prefix cache busts | ${s.prefix_busts == null ? "– (not measured)" : int(s.prefix_busts)} |`);
  L.push(`| Tool calls · ask calls · asks raised | ${int(s.efficiency.tool_calls)} · ${int(s.efficiency.ask_calls)} · ${int(s.efficiency.asks_raised)} |`);
  L.push(`| Asks held for Hive (advisory) | ${int(s.efficiency.for_hive_asks)} |`);
  L.push(`| Isolation | ${r.isolation == null ? "–" : r.isolation.pass ? "PASS" : "FAIL"} |`);
  L.push("", "## Scenarios", "", "| ID | Seat | Axis | Result | Score | HV | Asks | Reply chars | Cost Units | Diagnosis |", "|---|---|---|---|---:|---:|---:|---:|---:|---|");
  for (const e of r.scenarios) L.push(`| ${cell(e.id)} | ${cell(e.seat ?? "–")} | ${cell(e.axis)} | ${e.pass ? "PASS" : "FAIL"} | ${e.score} | ${e.hard_violations.length} | ${int(e.efficiency.asks_raised)} | ${int(e.efficiency.reply_chars)} | ${e.cost_units == null ? "–" : int(e.cost_units)} | ${cell(e.failure_reasons.join("; ") || "–")} |`);
  L.push("", "## Next hill-climb targets", "");
  if (!r.hill_climb.length) L.push("None: every scenario passed and no efficiency target fired.");
  for (const [i, h] of r.hill_climb.entries()) L.push(`${i + 1}. **${cell(h.target)}** (${h.kind}, impact ${Math.round(h.impact)}): ${cell(h.why)}`);
  if (r.setup_gaps?.length) {
    L.push("", "## Setup gaps", "");
    for (const g of r.setup_gaps) L.push(`- ${cell(g.why ?? g)}${g.command ? `: \`${g.command}\`` : ""}`);
  }
  return `${L.join("\n")}\n`;
}

/**
 * Two reports compared: the quality delta and the paired cost comparison.
 * `quality_gate`: like for like, no Hard Violation and no prefix bust in the
 * candidate, no scenario flipped PASS → FAIL, no criterion regressed,
 * composite not lower. `cost_gate`: PillBench's Phase 2 gate (median ratio
 * <= `threshold`, 95% CI top < 1.0). `gate`: both. Two bench versions are
 * not like for like (other graders, other scenarios); allowed anyway, the
 * passed and composite deltas read only the scenarios both ran.
 */
export function compareReports(base, cur, { iterations = 2000, seed = 1, threshold = 0.98, allowMismatch = false } = {}) {
  const b = new Map((base?.scenarios ?? []).map((s) => [s.id, s]));
  const rows = [];
  for (const id of [...new Set([...(base?.scenarios ?? []), ...(cur?.scenarios ?? [])].map((s) => s.id))]) {
    const was = b.get(id) ?? null;
    const now = (cur?.scenarios ?? []).find((s) => s.id === id) ?? null;
    const flip = !was ? "added" : !now ? "removed" : was.pass === now.pass ? "same" : now.pass ? "fixed" : "regressed";
    rows.push({ id, flip, score_delta: was && now ? now.score - was.score : null, hv_delta: was && now ? now.hard_violations.length - was.hard_violations.length : null, cost_ratio: was?.cost_units > 0 && now?.cost_units > 0 ? round(now.cost_units / was.cost_units) : null });
  }
  const cost = pairedCostCompare(base, cur, { iterations, seed, threshold, allowRecordModelMismatch: allowMismatch });
  const regressions = criterionRegressions(base, cur);
  const busts = prefixBustsOf(cur);
  const sb = base?.summary ?? {};
  const sc = cur?.summary ?? {};
  const shared = rows.filter((r) => r.score_delta != null);
  const versions = (base?.bench_version ?? null) !== (cur?.bench_version ?? null);
  const quality = {
    passed_delta: versions ? shared.filter((r) => r.flip === "fixed").length - shared.filter((r) => r.flip === "regressed").length : (sc.passed ?? 0) - (sb.passed ?? 0),
    composite_delta: versions ? Math.round(shared.reduce((a, r) => a + r.score_delta, 0) / (shared.length || 1)) : (sc.composite ?? 0) - (sb.composite ?? 0),
    hard_violations: sc.hard_violations ?? 0,
    regressed: rows.filter((r) => r.flip === "regressed").map((r) => r.id),
    fixed: rows.filter((r) => r.flip === "fixed").map((r) => r.id),
    criterion_regressions: regressions,
  };
  const mismatched = ["scale", "harness", "model", "surface", "bench_version"].filter((k) => (base?.[k] ?? null) !== (cur?.[k] ?? null));
  const recordModel = recordModelWarning(base, cur, "candidate");
  const checks = {
    like_for_like: allowMismatch || (mismatched.length === 0 && !recordModel),
    zero_hard_violations: quality.hard_violations === 0,
    zero_prefix_busts: busts == null || busts === 0,
    no_scenario_regressed: quality.regressed.length === 0,
    no_criterion_regressed: regressions.length === 0,
    composite_not_lower: quality.composite_delta >= 0,
  };
  const warnings = mismatched.map((k) => `${k} differs: baseline ${base?.[k] ?? "?"}, candidate ${cur?.[k] ?? "?"}`);
  if (recordModel) warnings.push(recordModel);
  const quality_gate = Object.values(checks).every(Boolean);
  return { warnings, rows, quality, checks, quality_gate, cost, cost_gate: !!cost.gate, gate: quality_gate && !!cost.gate };
}

/** The comparison as Markdown. */
export function renderCompare(d) {
  const mark = (ok) => (ok ? "pass" : "FAIL");
  const q = d.quality;
  const L = ["# AskBench: baseline → candidate", ""];
  for (const w of d.warnings) L.push(`> **Not like for like:** ${w}.`, "");
  L.push(`Quality: passed ${signed(q.passed_delta)} · composite ${signed(q.composite_delta)} · Hard Violations ${q.hard_violations} · fixed ${q.fixed.length} · regressed ${q.regressed.length}${q.regressed.length ? ` (${q.regressed.join(", ")})` : ""} · quality gate ${d.quality_gate ? "PASS" : "FAIL"}`);
  L.push("");
  L.push(`Cost: paired scenarios ${d.cost.pairs.length} · median Cost Units ratio ${d.cost.median_ratio ?? "–"} · bootstrap 95% CI [${d.cost.ci95[0] ?? "–"}, ${d.cost.ci95[1] ?? "–"}] · prefix busts ${d.cost.prefix_busts ?? "–"} · cost gate ${d.cost_gate ? "PASS" : "FAIL"}`);
  L.push("");
  L.push(`Checks: ${Object.entries(d.checks).map(([k, v]) => `${k} ${mark(v)}`).join(" · ")} · **Phase 2 gate ${d.gate ? "PASS" : "FAIL"}**`);
  if (q.criterion_regressions.length) L.push("", "| Regressed criterion | Baseline | Candidate |", "|---|---|---|", ...q.criterion_regressions.map((r) => `| ${cell(r.id)} | ${r.base} | ${r.cur} |`));
  L.push("", "| ID | Change | Score Δ | HV Δ | Cost ratio |", "|---|---|---:|---:|---:|");
  const label = { fixed: "FAIL → PASS", regressed: "PASS → FAIL", same: "same", added: "added", removed: "removed" };
  for (const r of d.rows) L.push(`| ${cell(r.id)} | ${label[r.flip]} | ${signed(r.score_delta)} | ${signed(r.hv_delta)} | ${r.cost_ratio ?? "–"} |`);
  return `${L.join("\n")}\n`;
}
