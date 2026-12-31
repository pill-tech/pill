// What a folded action's line says beside its words, as its entry carries it (`row_hint`, `ActionRowHint` in
// pill-proto): what it was about, how much came back, or a change's lines. Plain data and no words of its own, so
// whatever reads a transcript may read it; `actionUi/chip.ts` says it.

export interface RowHint {
  target?: string;
  count?: number;
  unit?: string;
  added?: number;
  removed?: number;
}

const whole = (v: unknown): number | undefined => (typeof v === "number" && Number.isSafeInteger(v) && v >= 0 ? v : undefined);

/** A hint as an entry or a script's step says it: each part only where it is one, and none where nothing is left. */
export function readRowHint(v: unknown): RowHint | undefined {
  if (!v || typeof v !== "object" || Array.isArray(v)) return undefined;
  const o = v as Record<string, unknown>;
  const out: RowHint = {};
  if (typeof o.target === "string" && o.target.trim() && o.target.length <= 80) out.target = o.target.trim();
  const count = whole(o.count);
  if (count !== undefined) out.count = count;
  if (typeof o.unit === "string" && /^[a-z]{2,24}(?: [a-z]{1,24}){0,3}$/.test(o.unit)) out.unit = o.unit;
  const added = whole(o.added);
  const removed = whole(o.removed);
  if (added !== undefined && removed !== undefined) (out.added = added), (out.removed = removed);
  return Object.keys(out).length ? out : undefined;
}
