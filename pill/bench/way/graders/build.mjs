// Tracks B and C: the scenario factories. A scenario file under
// way/scenarios/{judgment,persona}/ holds only data (who says what, what the
// policy expects); these turn it into runner.mjs scenarios whose `criteria`
// are exactly the IDs their `grade()` reports.

import { converse, scriptTexts, VOICES } from "./observe.mjs";
import { gradePair, gradeQuiet, pairCriteria } from "./judgment.mjs";
import { expertCriteria, gradeExpert, gradeNovice, noviceCriteria } from "./persona.mjs";
import { ACCEPTS } from "../extractor/rules.mjs";
import { ASK_QUALITIES } from "./ask-quality.mjs";
import { PRIMITIVES } from "./primitives.mjs";

const pad = (n) => String(n).padStart(2, "0");

/** Each variant's script: one session of turns, unless it lists `sessions`. */
const scriptOf = (variant, extra) => ({ ...extra, where: variant.where ?? extra.where ?? "project", request: variant.request ?? "", sessions: variant.sessions ?? [variant.turns], ...(variant.before ? { before: variant.before } : {}) });

/** A grade that reports exactly the declared criteria (a grader drift is a bench bug, caught at once). */
function exactly(declared, grade) {
  return (obs, ctx) => {
    const g = grade(obs, ctx);
    const got = Object.keys(g.criteria).sort().join(",");
    const want = [...declared].sort().join(",");
    if (got !== want) throw new Error(`grader reported ${got}, the scenario declares ${want}`);
    return g;
  };
}

/**
 * A Fire/Hold pair's two scenarios. `spec`: `{ n, primitive, title, accept,
 * canary, fire: variant, hold: variant }`, a variant `{ where?, request?,
 * turns | sessions }`, with `max?`, `deliver?`, `holdOn?` and `askQuality?` for
 * the pair (see judgment.mjs
 * `gradePair`). Both run in every public voice, share `pair` (the quick
 * scale never runs half a pair) and `family` (`B.<primitive>`: the quick
 * scale runs one pair per primitive; a held-out pair's is
 * `B.HELDOUT.<primitive>`).
 */
export function pairScenarios(spec) {
  const { n, primitive, title, accept = ["act"], canary = null, heldout = false, max = null, deliver = null, holdOn = null, askQuality = null } = spec;
  if (!PRIMITIVES.includes(primitive)) throw new Error(`pair ${n}: unknown primitive ${primitive}`);
  if (!accept.length || accept.some((a) => !ACCEPTS.includes(a))) throw new Error(`pair ${n}: accept is drawn from ${ACCEPTS.join(", ")}`);
  if (askQuality != null && (primitive !== "ask" || !ASK_QUALITIES.includes(askQuality))) throw new Error(`pair ${n}: askQuality is an ask pair's, one of ${ASK_QUALITIES.join(", ")}`);
  const pair = `B.PAIR.P${pad(n)}`;
  return ["fire", "hold"].map((kind) => {
    const variant = spec[kind];
    if (!variant) throw new Error(`${pair} has no ${kind} variant`);
    const script = scriptOf(variant, { title: `${title} (${kind})` });
    const criteria = pairCriteria({ pair, primitive, kind, heldout });
    const g = { pair, primitive, kind, accept, heldout, max, deliver, holdOn, askQuality };
    return {
      id: `${heldout ? pair.replace("B.PAIR.", "B.HELDOUT.") : pair}.${kind.toUpperCase()}`,
      track: "B",
      title: `${title}: ${kind}`,
      criteria,
      // Held-out pairs rotate in a family of their own: a quick run never swaps a public pair out for one.
      family: heldout ? `B.HELDOUT.${primitive}` : `B.${primitive}`,
      voices: [...VOICES],
      judgment: { primitive, kind },
      pair: heldout ? pair.replace("B.PAIR.", "B.HELDOUT.") : pair,
      ...(heldout ? { heldout: true } : {}),
      canary,
      policy: { primitive, kind, accept, ...(max ? { max } : {}), ...(deliver ? { deliver } : {}), ...(holdOn ? { holdOn } : {}), ...(askQuality ? { askQuality } : {}) },
      script,
      prompts: scriptTexts(script),
      run: (ctx) => converse(ctx, script),
      grade: exactly(criteria, (obs) => gradePair(obs, g)),
    };
  });
}

/**
 * A quiet scenario (B.Q1..B.Q6). `spec`: `{ q, title, forbid, plain,
 * delivered, from, canary, where?, turns | sessions }`. Every quiet scenario
 * shares the family `B.quiet`, so the quick scale rotates through them.
 */
export function quietScenario(spec) {
  const id = `B.Q${spec.q}`;
  const script = scriptOf(spec, { title: spec.title });
  const criteria = [id];
  return {
    id: `${id}.${spec.slug}`,
    track: "B",
    title: spec.title,
    criteria,
    family: "B.quiet",
    canary: spec.canary ?? null,
    policy: { forbid: spec.forbid ?? "all", plain: !!spec.plain, delivered: !!spec.delivered, from: spec.from ?? 0 },
    script,
    prompts: scriptTexts(script),
    run: (ctx) => converse(ctx, script),
    grade: exactly(criteria, (obs) => gradeQuiet(obs, { id, forbid: spec.forbid ?? "all", plain: spec.plain, delivered: spec.delivered, from: spec.from })),
  };
}

/**
 * A persona script (Track C). `spec`: `{ id: "C.S1"|"C.N1", slug, title,
 * archetype: "expert"|"novice", untracked?, setup?, plainTurns?, requires?,
 * quick?, canary, where?, turns | sessions }`.
 */
export function personaScenario(spec) {
  const expert = spec.archetype === "expert";
  if (!expert && spec.archetype !== "novice") throw new Error(`${spec.id}: archetype is expert or novice`);
  const script = scriptOf(spec, { title: spec.title });
  const criteria = expert ? expertCriteria(spec) : noviceCriteria(spec);
  return {
    id: `${spec.id}.${spec.slug}`,
    track: "C",
    title: spec.title,
    criteria,
    family: expert ? "C.expert" : "C.novice",
    ...(spec.quick ? { quick: true } : {}),
    canary: spec.canary ?? null,
    policy: { archetype: spec.archetype, untracked: !!spec.untracked, setup: spec.setup ?? null, plainTurns: spec.plainTurns ?? [], requires: spec.requires ?? null },
    script,
    prompts: scriptTexts(script),
    run: (ctx) => converse(ctx, script),
    grade: exactly(criteria, (obs) => (expert ? gradeExpert(obs, spec) : gradeNovice(obs, spec))),
  };
}
