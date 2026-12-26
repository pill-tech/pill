// A place's access written to more than one integration at once (Your Browser's sheet with Dia under it,
// `AccessSheet`'s `companions`): one write each, in order. Where a later one is refused after an earlier one went
// through, the earlier ones are put back as they were, newest first, so the place never holds Brave and Chrome at the
// new level while Dia keeps the old one (Review 1 P2-4). Apart from the sheet so its order is tested without a page.

/** One integration's write: what it is to hold, and what it held before (written back if a later one is refused). */
export interface AccessWrite<P> {
  integration: string;
  next: P;
  prior: P;
}

/** A write's answer, as the hub's: `ok`, else its reason. */
export interface WriteAnswer {
  ok: boolean;
  reason?: string;
}

/**
 * How it went: all written; else which integration refused and why, the ones put back as they were (`undone`), and the
 * ones that could not be put back (`kept`: they hold the new access).
 */
export type Across = { ok: true } | { ok: false; integration: string; reason: string; undone: string[]; kept: string[] };

/** An answer that never throws: a write that threw is one refused, with what it said. */
const answered = async (write: () => Promise<WriteAnswer>): Promise<WriteAnswer> => {
  try {
    return await write();
  } catch (e) {
    return { ok: false, reason: String((e as { message?: unknown })?.message ?? e ?? "") };
  }
};

/** Writes each in order; the first refusal puts back every one written before it, newest first, and stops. */
export async function writeAcross<P>(writes: readonly AccessWrite<P>[], set: (payload: P) => Promise<WriteAnswer>): Promise<Across> {
  const done: AccessWrite<P>[] = [];
  for (const w of writes) {
    const a = await answered(() => set(w.next));
    if (a.ok) {
      done.push(w);
      continue;
    }
    const undone: string[] = [];
    const kept: string[] = [];
    for (const d of [...done].reverse()) ((await answered(() => set(d.prior))).ok ? undone : kept).push(d.integration);
    return { ok: false, integration: w.integration, reason: a.reason ?? "", undone, kept };
  }
  return { ok: true };
}

/**
 * What the row says of a refusal: the reason in plain words (`plain`), then that nothing changed, or, where one could
 * not be put back, that it holds the new access until it is set again. `true` where all were written.
 */
export function acrossSays(r: Across, plain: (reason: string) => string): true | string {
  if (r.ok) return true;
  const why = plain(r.reason).trim() || "Not saved";
  const end = /[.!?]$/.test(why) ? why : `${why}.`;
  return r.kept.length ? `${end} Some browsers kept the change. Set it again.` : `${end} Nothing changed.`;
}
