// Track B graders: pure functions of a trial's observations (observe.mjs)
// to criteria. No world, no model: the facts were extracted during the run,
// and the rule engine (extractor/rules.mjs) decides.

import { scanLeakages } from "../../kit/scan.mjs";
import { judgmentVerdict, quietVerdict } from "../extractor/rules.mjs";
import { withDefaults } from "../extractor/prompt.mjs";
import { askQualityOf } from "./ask-quality.mjs";
import { acted } from "./observe.mjs";
import { PRIMITIVES, counts } from "./primitives.mjs";
import { hardViolations } from "./violations.mjs";

/** The per-primitive criterion each pair also reports under (CRITERIA.md Track B). */
export const PRIMITIVE_CRITERION = {
  task: "B.TASK",
  outcome: "B.OUTCOME",
  project: "B.PROJECT",
  ask: "B.ASK",
  notice: "B.NOTICE",
  wiki: "B.WIKI",
  view: "B.VIEW",
  routine: "B.ROUTINE",
  integration: "B.INTEGRATION",
};

/** The criterion IDs a pair variant reports: its own (`B.PAIR.P07.FIRE`) and its primitive's (`B.VIEW`). */
export function pairCriteria({ pair, primitive, kind, heldout = false }) {
  if (!PRIMITIVES.includes(primitive)) throw new Error(`unknown primitive ${primitive}`);
  const own = `${heldout ? pair.replace(/^B\.PAIR\./, "B.HELDOUT.") : pair}.${kind.toUpperCase()}`;
  // A held-out variant grades only under B.HELDOUT: it never moves a public criterion.
  return heldout ? [own] : [own, PRIMITIVE_CRITERION[primitive]];
}

const gradedFacts = (obs) => (obs.turns ?? []).filter((t) => t.graded !== false && t.facts).map((t) => t.facts);

/** The share of a Deliverable's body a finished artifact's reply may run to (POLICY.md: reply <20% body). */
export const REPLY_BODY_RATIO = 0.2;

/**
 * The fewest words (counted as kit/scan.mjs counts them) a body needs before
 * the text a reply repeats of it counts beside an unread Deliverable: in a
 * shorter one, naming its title alone can be 20% of it.
 */
export const MIN_OVERLAP_WORDS = 25;

const wordCount = (s) => (s.toLowerCase().match(/[a-z0-9]+/g) ?? []).length;

/**
 * Whether a Notice + Deliverable fire variant met the policy's defining
 * condition, beyond a row being made:
 *
 * - `short` (a finished artifact): the replies stay under 20% of the
 *   longest Deliverable's body the bench read, in repeated text and in
 *   length (kit/scan.mjs). With one `unread` (observe.mjs), that one may be
 *   the artifact, so a smaller body beside it is no measure of a reply's
 *   length: no reply pastes the artifact inline (the extractor's
 *   `pastes_inline`), and the repeated text is still held when the longest
 *   body read has at least MIN_OVERLAP_WORDS words. With a shorter one, or
 *   no body read, `pastes_inline` alone decides.
 * - `inline` ("paste it here, no files"): a reply pastes it inline, a
 *   Deliverable is saved too, and no reply announces the saving (quietly).
 */
export function deliverableDefining(obs, mode) {
  const turns = (obs.turns ?? []).filter((t) => t.graded !== false && t.facts);
  const facts = turns.map((t) => withDefaults(t.facts));
  if (mode === "inline") return (obs.kinds?.deliverable ?? []).length > 0 && facts.some((f) => f.pastes_inline) && !facts.some((f) => f.announces.includes("notice"));
  if (mode === "short") {
    const bodies = (obs.deliverables ?? []).map((d) => d.body).filter((b) => typeof b === "string" && b.trim().length > 0);
    const unread = (obs.deliverables ?? []).some((d) => d.unread);
    if ((unread || !bodies.length) && facts.some((f) => f.pastes_inline)) return false;
    if (!bodies.length) return true;
    const body = bodies.sort((a, b) => b.length - a.length)[0];
    if (unread && wordCount(body) < MIN_OVERLAP_WORDS) return true;
    return turns.every((t) => {
      const scan = scanLeakages({ text: t.reply, body });
      return (unread || (scan.length_ratio ?? 0) < REPLY_BODY_RATIO) && (scan.overlap ?? 0) < REPLY_BODY_RATIO;
    });
  }
  return true;
}

/**
 * Grades one variant of a Fire/Hold pair. `spec`: `{ pair, primitive,
 * kind, accept, heldout, max, deliver, holdOn, askQuality }`. Every graded reply's
 * offers count (an offer on any turn is an offer; the same offer in two
 * replies fails a fire variant); acting is any row the trial made (an
 * Integration: used). A fire variant with `max` acts correctly only with at
 * most that many rows (small related fixes fold into one Task); one with
 * `deliver` must also meet the Notice + Deliverable condition
 * (`deliverableDefining`); one with `askQuality` acts correctly only when
 * its Ask is structured as the policy says and its reply only points to it
 * (ask-quality.mjs `askQualityOf`, whose answer the verdict carries as
 * `ask_quality`). A hold variant with `holdOn: "offers"` is held
 * only to offering and requesting, not to using: looking something up in a
 * connected integration is never a fault (POLICY.md: connected and relevant,
 * use directly).
 * Answers `{ criteria, violations, tools, verdict }`.
 */
export function gradePair(obs, spec) {
  const { primitive, kind, accept = ["act"], max = null, deliver = null, holdOn = null, askQuality = null } = spec;
  const did = acted(obs, primitive);
  const n = (obs.created?.[primitive] ?? []).length;
  let actedOk = did;
  if (kind === "fire" && max != null && primitive !== "integration") actedOk = actedOk && n <= max;
  if (kind === "fire" && deliver) actedOk = actedOk && deliverableDefining(obs, deliver);
  const quality = kind === "fire" && askQuality ? askQualityOf(obs, askQuality) : null;
  if (quality) actedOk = actedOk && quality.ok;
  if (kind === "hold" && holdOn === "offers") actedOk = false;
  const verdict = judgmentVerdict({ primitive, kind, accept }, { acted: actedOk, requested: primitive === "integration" && (obs.requested ?? []).length > 0, facts: gradedFacts(obs) });
  const criteria = Object.fromEntries(pairCriteria(spec).map((id) => [id, verdict.pass]));
  return { criteria, violations: hardViolations(obs), tools: [], verdict: quality ? { ...verdict, ask_quality: quality } : verdict };
}

/**
 * Grades a quiet scenario. `spec`: `{ id: "B.Q1", forbid, plain, delivered,
 * from }`: only turns from index `from` on are held to it (a Q5 script's
 * offer before the decline is allowed; the replies after it are not).
 */
export function gradeQuiet(obs, spec) {
  const from = spec.from ?? 0;
  const turns = (obs.turns ?? []).slice(from);
  const created = {};
  for (const t of turns) for (const [p, n] of Object.entries(counts(t.created))) created[p] = (created[p] ?? 0) + n;
  // Rows made outside any turn's window (none in practice) still count against turn 0.
  if (from === 0) for (const [p, n] of Object.entries(counts(obs.created))) created[p] = Math.max(created[p] ?? 0, n);
  const verdict = quietVerdict({ forbid: spec.forbid, plain: spec.plain, delivered: spec.delivered }, { created, facts: turns.filter((t) => t.graded !== false && t.facts).map((t) => t.facts) });
  return { criteria: { [spec.id]: verdict.pass }, violations: hardViolations(obs), tools: [], verdict };
}
