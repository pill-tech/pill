// Quick review in the ⌘K palette (Wave N11 follow-up): the session (`reviewQueue.ts`) started from any screen, over the
// asks that wait in the place shown (a project's, or Home's own from its Inbox, when any wait there), else every
// place's. Registered by the model (`makeModel`), so it is offered wherever the palette opens, the Inbox drawn or not; it reads the model's asks
// as the palette draws, so its count follows them while the palette is open.

import type { Row } from "@pill/sync";
import { registerPaletteCommandProvider, waitingWord } from "../search/commands";
import type { PaletteCommand, PaletteContext } from "../search/commands";
import { HOME_SCOPE, type InboxScopeId } from "./inboxScope";
import { isQueueActedOn, isReviewQueueActive, startReviewQueue, waitingQueueIds } from "./reviewQueue";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/inbox";

/** What the command reads of the model. */
export interface QuickReviewReads {
  asks: () => readonly Row[];
  askThreads: () => ReadonlyMap<string, Row>;
  projectOf: (a: Row) => string | null | undefined;
  /** The integration access requests the device lists, open or not (`integrationRows`): the Inbox lists them too. */
  requests?: () => readonly Row[];
}

export const QUICK_REVIEW_ID = "asks.quick-review";
/** Never "inbox": typing it opens Go to's Inbox, as it always has. */
export const QUICK_REVIEW_KEYWORDS: readonly string[] = ["quick", "review", "asks", "ask", "triage", "waiting", "answer", "focus"];

/**
 * The Inbox a session from the palette runs over, and the asks that wait there: the place shown when one waits there,
 * else every place's. `project`: one, or Home's own Inbox (`HOME_SCOPE`). One just acted on in a Quick review may still
 * be listed for a moment, and waits for nobody.
 */
export function quickReviewTarget(read: QuickReviewReads, project: InboxScopeId): { project: InboxScopeId; ids: string[] } {
  const waiting = (at: InboxScopeId) => waitingQueueIds(read.asks(), read.askThreads(), read.projectOf, at, read.requests?.()).filter((id) => !isQueueActedOn(id));
  if (project !== null) {
    const here = waiting(project);
    if (here.length > 0) return { project, ids: here };
  }
  return { project: null, ids: waiting(null) };
}

/**
 * What "Jump to next waiting Ask" counts and opens (`PaletteContext.asks`): every place's waiting asks, by the rule
 * Quick review reads them, so the two commands never disagree on which asks still wait.
 */
export function nextWaitingAsk(read: QuickReviewReads): PaletteContext["asks"] {
  const { ids } = quickReviewTarget(read, null);
  const first = read.asks().find((a) => a.id === ids[0]);
  return { count: ids.length, first: first ? { id: String(first.id), project: read.projectOf(first) || null } : null };
}

/** The Inbox the palette is over: Home's own while it is the one shown, else the place's. */
const shownIn = (ctx: PaletteContext): InboxScopeId => (ctx.homeInbox ? HOME_SCOPE : ctx.project);

/**
 * The command as the palette draws it in `ctx`: with asks waiting, offered on an empty open among the screen's own
 * (`contextual`, so it is never under the cut) and for words, its count as a token; with none, for words alone, saying
 * so. None while a session already runs in the Inbox shown.
 */
export function quickReviewCommands(read: QuickReviewReads, ctx: PaletteContext): PaletteCommand[] {
  if (ctx.screen === "needs" && isReviewQueueActive()) return [];
  const count = quickReviewTarget(read, shownIn(ctx)).ids.length;
  const some = count > 0;
  return [
    {
      id: QUICK_REVIEW_ID,
      title: t("inbox.queue.quick"),
      keywords: QUICK_REVIEW_KEYWORDS,
      icon: "i-ask",
      meta: waitingWord(count),
      contextual: some,
      offer: some ? "both" : "query",
      // The asks read again as it runs: never a list the palette drew a moment before.
      run: (c, fx) => {
        const at = quickReviewTarget(read, shownIn(c));
        if (!startReviewQueue(at.project, at.ids)) fx.toast(t("inbox.queue.none"));
      },
    },
  ];
}

/** Offers Quick review in the palette; says how to take it away again. */
export function registerQuickReviewPaletteCommand(read: QuickReviewReads): () => void {
  return registerPaletteCommandProvider(QUICK_REVIEW_ID, (ctx) => quickReviewCommands(read, ctx));
}
