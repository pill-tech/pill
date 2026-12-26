// What the app reads and does of pill.link cards (PC-3): a card as the In-app chat draws it (`cards.get`), a project's
// or the Assistant's shared links (`cards.list`), and the member's own Share as pill.link, Revoke and a mini-app's
// action (`cards.share`, `cards.revoke`, `cards.action`): the member's app's own reads, never a thread's. One copy of
// each card read for the page, by its id and version, so a bubble and the ledger never read the same card twice; a card
// the member changed here is told to every screen that shows it (`changedOf`), which reads it again.
//
// Cards are drawn, and any of these reads sent, only on a hub whose welcome names them (`cardsOnHub`): any other hub, one
// from before cards or one that keeps them hidden, is never asked anything of them.
//
// The tests and the screenshots put in a stand-in (`__pill.inApp.cards`, never in a shipped build): the cards and their
// contents, the member's changes applied to them, with no hub behind them.

import { createSignal, untrack } from "solid-js";
import { lineDown, read, status } from "../sync";
import { hasFeatureIn } from "../features";
import { isCardApprovalPart, readTerms } from "../asks/cardApproval";
import type { ShareTerms } from "../asks/cardApproval";
import { live, readContent, readView } from "./cards";
import type { CardContent, CardView } from "./cards";

export interface Got {
  view: CardView;
  content: CardContent | null;
}

// ------------------------------------------------------------------ the stand-in

interface StandIn {
  cards: Map<string, Got>;
  relay: boolean;
  /** The terms of shares' approval asks, by ask, as `cards.approval` says them, with `card_known` and `used` among them (or a
   *  promise of them, or of a refusal). */
  approvals: Map<string, unknown>;
  /** The cards whose files were let go after they expired, which the hub draws no more. */
  released: Set<string>;
  /** The threads each card may be drawn in (PC-3b), as the hub's `cards::app::shown_in` holds them; none: any. */
  shownIn: Map<string, string[]>;
  /** The actions the stand-in's mini-apps posted, newest last (with the thread they were drawn in): what the tests read. */
  actions: Array<{ card: string; payload: Record<string, unknown>; thread?: string }>;
}
let standIn: StandIn | null = null;
/** Counts each stand-in put in or taken out, so what reads `cardsOnHub` follows it. */
const [standIns, setStandIns] = createSignal(0, { ownedWrite: true });

/** Puts in (or takes out) stand-in cards: `{ cards: [{ card, content }], relay }`. The tests' and screenshots' only. */
export function standInCards(s: { cards?: Array<{ card: unknown; content?: unknown }>; relay?: boolean; shownIn?: Record<string, string[]>; approvals?: Record<string, unknown>; released?: string[] } | null): void {
  if (!s) {
    standIn = null;
  } else {
    const cards = new Map<string, Got>();
    for (const c of s.cards ?? []) {
      const view = readView(c.card);
      if (view) cards.set(view.id, { view, content: readContent(c.content) });
    }
    standIn = { cards, relay: s.relay !== false, actions: [], shownIn: new Map(Object.entries(s.shownIn ?? {})), approvals: new Map(Object.entries(s.approvals ?? {})), released: new Set(s.released ?? []) };
  }
  kept.clear();
  passed.clear();
  setStandIns((n) => n + 1);
  setChanged((n) => ({ ...n, all: (n.all ?? 0) + 1 }));
}
/** What the stand-in's mini-apps posted. */
export const standInActions = (): Array<{ card: string; payload: Record<string, unknown>; thread?: string }> => [...(standIn?.actions ?? [])];

// ------------------------------------------------------------------ whether this hub has cards

/**
 * What this screen's hub said of its cards: `unknown` until its first welcome (opened from its kept copy, or offline),
 * then `on` or `off`. Never asked by a read. Words that name a card are held as a quiet placeholder while it is
 * `unknown` (`CardWaiting`): neither the card, which no read may fetch yet, nor its bare token.
 */
export type CardsState = "unknown" | "on" | "off";
export function cardsFeatureState(): CardsState {
  standIns();
  const s = status();
  if (standIn || hasFeatureIn(s, "pill_link_cards")) return "on";
  return s?.features === undefined ? "unknown" : "off";
}

/**
 * Whether cards are drawn here: what its hub's welcome said. Followed by the screens that show them, so they come in as
 * a welcome that names cards arrives, and go as one that names none does.
 */
export const cardsOnHub = (): boolean => cardsFeatureState() === "on";

/** Cards are off on this hub: no read of them may be sent, whoever asks. */
const cardsOff = (): boolean => !standIn && !untrack(cardsOnHub);
const refused = (): Promise<never> => Promise.reject(new Error("Cards are not enabled on this hub"));

// ------------------------------------------------------------------ changes made here

/** How many times each card was changed here (and `all`, when every card was): read by the screens that show it. */
const [changed, setChanged] = createSignal<Record<string, number>>({}, { ownedWrite: true });
export const changedOf = (id: string): number => (changed()[id] ?? 0) + (changed().all ?? 0);
/** Every change made here so far, counted: what a list of cards reads again on. */
export const changes = (): number => Object.values(changed()).reduce((a, b) => a + b, 0);
function told(view: CardView): void {
  kept.delete(view.id);
  setChanged((n) => ({ ...n, [view.id]: (n[view.id] ?? 0) + 1 }));
}

// ------------------------------------------------------------------ reads

/** Each card's read, by its id: the version it was read at, and the read. */
const kept = new Map<string, { version: number; got: Promise<Got> }>();

/** A card as the chat draws it: read once a version (`version`: what the feed says it is now; 0, whatever it is). */
export function getCard(id: string, version = 0): Promise<Got> {
  if (cardsOff()) return refused();
  const had = kept.get(id);
  if (had && (version === 0 || had.version >= version)) return had.got;
  const got = (async (): Promise<Got> => {
    if (standIn) {
      const s = standIn.cards.get(id);
      if (!s) throw new Error(`${id} names no card`);
      if (standIn.released.has(id)) throw new Error(`${id} expired, files let go`);
      return s;
    }
    const a = (await read("cards.get", { card: id })) as Record<string, unknown>;
    const view = readView(a.card);
    if (!view) throw new Error("The hub said no card");
    return { view, content: readContent(a.content) };
  })();
  kept.set(id, { version, got });
  got.then((g) => kept.set(id, { version: Math.max(version, g.view.version), got }), () => kept.get(id)?.got === got && kept.delete(id));
  return got;
}

/**
 * A card as a thread or a discussion draws it (PC-3b, a `[[pill:card:crd_…]]` in its messages): read with the thread it
 * is drawn in, so the hub answers only a card that thread may show (its project's; with no project, one it made), and
 * read afresh (the caller asks again once its thread's turn settles, when an agent's change has landed). Kept for the
 * card's own reads of that version, so the bubble drawn after it reads nothing past the thread's wall.
 */
export function readCardIn(id: string, thread: string, opts: { fresh?: boolean; atLeast?: number; project?: string } = {}): Promise<Got> {
  if (cardsOff()) return refused();
  // Drawn again (a thread scrolled back to it, a turn drawn anew): from what this thread already read past its wall,
  // never the whole card (a mini-app's page can be megabytes) again, unless a newer version is asked for. The pass is
  // the thread's in its project (`project`, "" for none): a thread moved to another project passes the wall anew.
  const key = `${id}\u0000${thread}\u0000${opts.project ?? ""}`;
  const had = kept.get(id);
  if (!opts.fresh && had && passed.has(key) && had.version >= (opts.atLeast ?? 0)) return had.got;
  const got = (async (): Promise<Got> => {
    if (standIn) {
      const s = standIn.cards.get(id);
      if (!s) throw new Error(`${id} names no card`);
      const only = standIn.shownIn.get(id);
      if (only && !only.includes(thread)) throw new Error(`${id} is no card of this thread`);
      if (standIn.released.has(id)) throw new Error(`${id} expired, files let go`);
      return s;
    }
    const a = (await read("cards.get", { card: id, thread })) as Record<string, unknown>;
    const view = readView(a.card);
    if (!view) throw new Error("The hub said no card");
    return { view, content: readContent(a.content) };
  })();
  got.then(
    (g) => {
      passed.add(key);
      const now = kept.get(id);
      if (!now || now.version <= g.view.version) kept.set(id, { version: g.view.version, got });
    },
    () => void passed.delete(key),
  );
  return got;
}

/** Which (card, thread, project) reads passed the thread's wall: a card drawn there again is drawn from `kept`. */
const passed = new Set<string>();

/** A thread opened anew: its cards' passes forgotten, so each is read again once (a change another thread made shows). */
export function forgetThread(thread: string): void {
  for (const key of [...passed]) if (key.split("\u0000")[1] === thread) passed.delete(key);
}

/** A card past its end whose files the hub let go to make room (`cards::app::page_gone`): there is nothing to load again. */
export const FILES_RELEASED = "Expired \u00b7 files removed";

/** Why a card is not drawn, in a few words: not this thread's, gone, its files let go, the line down, or a failure. */
export function whyNotDrawn(e: unknown): string {
  const words = String((e as Error)?.message ?? e ?? "");
  if (lineDown(e)) return "Offline";
  if (/no card of this thread/.test(words)) return "Not a card of this thread";
  if (/names no card/.test(words)) return "This card is no longer kept";
  if (/^crd_[0-9A-HJKMNP-TV-Z]{26} expired, files let go$/.test(words)) return FILES_RELEASED;
  return "Couldn't load this card";
}

export type Scope = { project: string } | { assistant: true };

/** The ledger's counts: every open and every ended public link of the scope, whatever the list's limit cut. */
export interface LinkCounts {
  open: number;
  ended: number;
}

/**
 * A project's or the Assistant's public links, for the ledger, live ones first; `counts` as the hub counts them (never
 * worked out from a list it held to its limit); `relay` false while pill.link is off on the hub.
 */
export async function listLinks(scope: Scope): Promise<{ cards: CardView[]; counts: LinkCounts; relay: boolean }> {
  if (cardsOff()) return refused();
  if (standIn) {
    const now = Date.now();
    const mine = [...standIn.cards.values()].map((g) => g.view).filter((v) => v.visibility === "public_link" && ("project" in scope ? v.project === scope.project : v.project === null));
    const open = mine.filter((v) => live(v, now)).length;
    return { cards: mine, counts: { open, ended: mine.length - open }, relay: standIn.relay };
  }
  const a = (await read("cards.list", { ...scope, public: true })) as Record<string, unknown>;
  return readListed(a);
}

/** What `cards.list` answered, read: its cards, its counts (counted from the cards an older hub sent alone), its relay. */
export function readListed(a: Record<string, unknown>): { cards: CardView[]; counts: LinkCounts; relay: boolean } {
  const cards = (Array.isArray(a.cards) ? a.cards : []).map(readView).filter((v): v is CardView => !!v);
  const c = (a.counts && typeof a.counts === "object" ? a.counts : null) as Record<string, unknown> | null;
  const n = (v: unknown) => (typeof v === "number" && Number.isFinite(v) && v >= 0 ? Math.floor(v) : null);
  const now = Date.now();
  const open = n(c?.open) ?? cards.filter((v) => live(v, now)).length;
  const ended = n(c?.ended) ?? cards.length - cards.filter((v) => live(v, now)).length;
  return { cards, counts: { open, ended }, relay: a.relay !== false };
}

// ------------------------------------------------------------------ the member's own changes

const DAY = 86_400_000;
let stood = 0;

/** Share as pill.link: the member's own press (`cards.share`). Answers the card as it is now. */
export async function shareCard(args: Record<string, unknown>): Promise<{ view: CardView; note: string }> {
  if (cardsOff()) return refused();
  const id = String(args.card ?? "");
  if (standIn) {
    const s = standIn.cards.get(id);
    if (!s) throw new Error(`${id} names no card`);
    const now = Date.now();
    const days = typeof args.expires_in_days === "number" ? args.expires_in_days : args.no_expiry ? 0 : 7;
    const view: CardView = {
      ...s.view,
      visibility: "public_link",
      url: s.view.url ?? (standIn.relay ? `https://pill.link/c/0123456789abcdef/stand-in-${++stood}/` : null),
      expires_at: days ? now + days * DAY : null,
      password: s.view.password || typeof args.password === "string",
      og_mode: args.hide_preview_metadata === true ? "minimal" : s.view.og_mode,
      version: s.view.version + 1,
      updated_at: now,
    };
    standIn.cards.set(id, { ...s, view });
    told(view);
    return { view, note: view.url ? "" : "pill.link is off on this hub" };
  }
  const a = (await read("cards.share", args)) as Record<string, unknown>;
  const view = readView(a.card);
  if (!view) throw new Error("The hub said no card");
  told(view);
  return { view, note: typeof a.note === "string" ? a.note : "" };
}

/** Whether a part is drawn as a share's approval (`CardApprovalPart.tsx`): only while the hub says its cards are on;
 *  else it is the plain choice it always was. */
export const drawsCardApproval = (part: unknown): boolean => isCardApprovalPart(part) && cardsOnHub();

/** A share's approval as the hub keeps it: its link's terms (null: kept before they were). Refused for any other ask. */
export async function shareTerms(ask: string): Promise<ShareTerms | null> {
  if (cardsOff()) return refused();
  if (standIn?.approvals.has(ask)) {
    const said = (await standIn.approvals.get(ask)) as Record<string, unknown> | null;
    return readTerms(said, said ?? {});
  }
  const said = (await read("cards.approval", { ask })) as Record<string, unknown>;
  return readTerms(said.terms, said);
}

/**
 * A share's approval ask answered yes with the password its link gets (`cards.approve`): the hub keeps the password's
 * hash for the card and answers the ask. An answer with no password is a plain `ask.answer`.
 */
export async function approveShare(args: { ask: string; choice: "allow_once" | "always"; password: string; expect_rev?: number }): Promise<void> {
  if (cardsOff()) return refused();
  await read("cards.approve", args);
}

/** Revoke: the link and every unlock stop at once (`cards.revoke`). */
export async function revokeCard(id: string): Promise<CardView> {
  if (cardsOff()) return refused();
  if (standIn) {
    const s = standIn.cards.get(id);
    if (!s) throw new Error(`${id} names no card`);
    const now = Date.now();
    const view: CardView = { ...s.view, status: "revoked", revoked_at: now, version: s.view.version + 1, updated_at: now };
    standIn.cards.set(id, { ...s, view });
    told(view);
    return view;
  }
  const view = readView(((await read("cards.revoke", { card: id })) as Record<string, unknown>).card);
  if (!view) throw new Error("The hub said no card");
  told(view);
  return view;
}

/** A mini-app's action, from its frame in the chat, to the card's thread (`cards.action`). */
/** A mini-app's action, to the thread or discussion it is drawn in (`thread`, behind its wall), else its card's own. */
export async function cardAction(id: string, payload: Record<string, unknown>, thread?: string): Promise<void> {
  if (cardsOff()) return refused();
  if (standIn) {
    const only = thread ? standIn.shownIn.get(id) : undefined;
    if (only && !only.includes(thread!)) throw new Error(`${id} is no card of this thread`);
    standIn.actions.push(thread ? { card: id, payload, thread } : { card: id, payload });
    return;
  }
  await read("cards.action", thread ? { card: id, payload, thread } : { card: id, payload });
}
