// A stream address that ran out (`#13256` P2-4) is minted again by the host (`remintFileUrl`), but at most once per view
// of a file (its deliverable and revision), and only for an error a fresh ticket could cure (`#14990` P1-N1): a file the
// browser can't play, or an address the hub refuses for good, is never minted again and again.

/** `MediaError.MEDIA_ERR_NETWORK`: the read broke off, as when a ticket ran out mid-file. */
export const MEDIA_ERR_NETWORK = 2;

/** Whether a media element's error could be a ticket that ran out: a network error only (never a format or decode one). */
export function mediaErrorRemints(code: number | null | undefined): boolean {
  return code === MEDIA_ERR_NETWORK;
}

/** Whether an HTTP answer could be a ticket that ran out: the hub says 404 (or 410) for a ticket it no longer has. */
export function statusRemints(status: number): boolean {
  return status === 404 || status === 410;
}

/**
 * Whether a read (a `fetch`, of the whole file or a part) that failed with `status` could be a ticket that ran out, so
 * one fresh address is worth asking for: one rule for the readers below. `status` is undefined when no answer came to
 * say one.
 * A 404 or 410 always is (`statusRemints`). What else counts is the reader's to say, as each has its own reason:
 *
 *   - a PDF (`PdfAdapter`): nothing else. A read that broke off fails as it is, said by whoever asked for the bytes;
 *   - a PDF's part (`pdfRange.ts`) or a long text's window (`longText.ts`): nothing else. Each asks only of an answer
 *     that came; one that never did is theirs to try again or say;
 *   - an SVG (`ImageAdapter`), `brokenOff`: no answer at all too, as a raster's failed `<img>` (which never says why) is
 *     minted again.
 *
 * Any other refusal (401, 403, 500) never is.
 */
export function readRanOut(status: number | undefined, also: { brokenOff?: boolean } = {}): boolean {
  return status === undefined ? !!also.brokenOff : statusRemints(status);
}

/** Whether an address is a ticket's (one that can run out), never bytes held on this device. */
export function isTicketAddress(url: string | null | undefined): boolean {
  return !!url && !/^(?:blob|data|local):/.test(url);
}

/** The view a re-mint is counted against: the file and the revision drawn, never its address (which a re-mint changes). */
export function viewKey(deliverable: { id: string }, revision: { id: string } | null | undefined): string {
  return `${deliverable.id}|${revision?.id ?? ""}`;
}

/**
 * The most re-mints in a row one view asks for when each address failed soon after it was minted (within
 * `TICKET_IDLE_MS`): a backstop against a fast loop. An address that lived past that before failing ran out as tickets
 * do, and starts the count again, so a long film or a long pause is never cut off by it.
 */
export const REMINT_MOST = 3;
/** The hub's idle time-to-live for a stream ticket: one idle this long may have run out. */
export const TICKET_IDLE_MS = 120_000;
/** How far past the point it resumed at a fresh address must play to have proven itself, in seconds. */
export const REARM_PAST_S = 1;

/**
 * Whether a fresh address has proven itself, so the guard may be armed again (`#18969` R2-P2-1): it played on past the
 * point it resumed at (`at`, plus `REARM_PAST_S`), or it loaded and has lived past the hub's idle time-to-live (a
 * pause past two minutes runs out a ticket that worked). Loading alone proves nothing: a file whose start decodes but
 * whose next part can't be read would load, fail at `at`, and be minted again and again.
 */
export function remintRearms(p: { at: number; time: number; loaded: boolean; ageMs: number }): boolean {
  return p.time > p.at + REARM_PAST_S || (p.loaded && p.ageMs >= TICKET_IDLE_MS);
}

/**
 * The guard an adapter keeps: `take(view)` says yes once per view, then no until another view is shown. An address
 * changed by the re-mint itself leaves the view, and so the guard, as it was. `reset(view)` arms it again for that view
 * once the fresh address has proven itself (`remintRearms`), so a ticket that runs out again much later is minted again
 * too; an address that never does never resets it, and stops after one re-mint. However often it is armed again, a
 * view is minted at most `most` times in a row for addresses that failed `fast` (`#19143` P2-1: within `TICKET_IDLE_MS`
 * of being minted); one that failed later (`fast: false`) starts the count again.
 */
export function remintGuard(most = REMINT_MOST): { take(view: string, fast?: boolean): boolean; spent(view: string): boolean; reset(view: string): void } {
  let viewOf: string | null = null;
  let armed = true;
  let taken = 0;
  return {
    take(view, fast = true) {
      if (viewOf !== view) {
        viewOf = view;
        armed = true;
        taken = 0;
      }
      if (!fast) taken = 0;
      if (!armed || taken >= most) return false;
      armed = false;
      taken += 1;
      return true;
    },
    spent: (view) => viewOf === view && (!armed || taken >= most),
    reset(view) {
      if (viewOf === view) armed = true;
    },
  };
}

/**
 * One re-mint of an address for everyone reading from it (a PDF's parts, and Edit's whole read): `ask(stale, mint)` mints
 * a fresh address for the one that ran out, or gives the re-mint already asked for it; `of(stale)` is that re-mint, in
 * flight or landed, and null when there is none, so a reader refused second waits on it and never spends the guard. One
 * that gave nothing (null, a throw, the same address again) is forgotten: the guard says whether another may be asked.
 */
export function sharedRemint(): { ask(stale: string, mint: () => Promise<string | null>): Promise<string | null>; of(stale: string): Promise<string | null> | null } {
  let last: { stale: string; fresh: Promise<string | null> } | null = null;
  const of = (stale: string) => (last?.stale === stale ? last.fresh : null);
  return {
    of,
    ask(stale, mint) {
      const asked = of(stale);
      if (asked) return asked;
      const mine: { stale: string; fresh: Promise<string | null> } = {
        stale,
        fresh: (async () => mint())()
          .catch(() => null)
          .then((url) => {
            if (url && url !== stale) return url;
            if (last === mine) last = null;
            return null;
          }),
      };
      last = mine;
      return mine.fresh;
    },
  };
}

/**
 * Whether a PDF read by range (`pdfRange.ts`), or whole for Edit, may mint its address again, `ageMs` after the address
 * that ran out was taken. One read from past the hub's idle time ran out as tickets do: the guard is armed again first, so a second, a
 * third idle pause on the same document is minted again too (`#26567` P1-2). One refused at once (soon after it was
 * minted) never arms it: it stops after one re-mint.
 */
export function rangeMayRemint(guard: ReturnType<typeof remintGuard>, view: string, ageMs: number): boolean {
  const idle = ageMs >= TICKET_IDLE_MS;
  if (idle) guard.reset(view);
  return guard.take(view, !idle);
}
