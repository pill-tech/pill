// The app's entity resolver: the device's copy first (`@pill/sync`, no
// asking), then at most one batched read of the hub's (`entities.resolve`)
// for the rest, kept a minute either way. What a chip of an entity shows (its
// icon and title) and where a press on one goes.

import { createSignal } from "solid-js";
import type { Row } from "@pill/sync";
import { go, onLeave, place, taskPlace, type Place } from "../route";
import { read, the } from "../sync";
import { itemOrFetched, latestGen, readLocalRow, threadOrFetched } from "../paging";
import { noticeSheetParts, noticeThreadOf } from "../asks/mobileInbox";
import { noticeRefOffered } from "./noticeRef";
import { viewRefOffered } from "./viewRef";
import { createResolver, inBatches, kindOfId, nextAsk, rowKindOf } from "./entityIds";
import { setTitles } from "./userText";
import { heldWikiPage } from "../wiki/pages";
import type { Entity, EntityKind, Resolver } from "./entityIds";
import { ICON_NAMES, ICON_SYMBOLS } from "../sidebar-pages/icons";
import { iconOf, ownIconOf, titleOf, viewOf, type ViewOwnIcon } from "../views/model";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/threadBoot";

const s = (v: unknown) => (typeof v === "string" ? v : "");

/** A row of the device's copy as an entity: its title, name or slug, as each kind keeps it; a notice's first line. */
export function entityOfRow(kind: EntityKind, row: Row): Entity {
  if (kind === "notice") return { kind, id: s(row.id), title: noticeSheetParts(s(row.text)).title || t("threadBoot.entity.kind.notice"), project: s(row.project) || null, state: row.past ? "dismissed" : "active" };
  if (kind === "view") {
    const v = viewOf(row);
    if (v) return { kind, id: v.id, title: titleOf(v), project: v.project, state: v.status, slug: v.slug || null, icon: iconOf(v, ICON_NAMES), icon_custom: v.own, deliverable: v.deliverable, wiki_page: v.wiki_page };
  }
  const title = s(row.title) || s(row.name) || s(row.slug);
  return {
    kind,
    id: s(row.id),
    title,
    project: s(row.project) || null,
    state: s(row.state) || null,
    slug: s(row.slug) || null,
  };
}

/**
 * Whether the device's row of an entity says what a chip may: a contact's wiki doc (in no project) is never a chip, as
 * the hub has it, though the copy holds its row.
 */
export const namedByRow = (kind: string, row: Row): boolean => kind !== "wiki" || !!s(row.project);

function local(kind: EntityKind, id: string): Entity | null | undefined {
  // Never a chip on a hub that takes no message naming one: its ID stays the words it is, nothing asked of the hub and
  // nothing kept from another hub drawn.
  if ((kind === "notice" && !noticeRefOffered()) || (kind === "view" && !viewRefOffered())) return null;
  let row: Row | null | undefined;
  try {
    // A wiki doc nobody watches whole: as the sidebar's list of this project's docs names it.
    row = the().row(rowKindOf(kind), id) ?? (kind === "wiki" ? heldWikiPage(place().project, id) : undefined);
  } catch {
    return undefined;
  }
  if (!row || !namedByRow(kind, row)) return undefined;
  // A thread kept out of sight (a hub check-in) is no chip.
  if (kind === "thread" && (row.origin as Row | undefined)?.hidden) return undefined;
  return entityOfRow(kind, row);
}

/** The most ids one `entities.resolve` read takes (the hub's `ENTITIES_RESOLVE_MOST`). */
export const RESOLVE_MOST = 50;

async function remote(ids: string[]): Promise<Record<string, Entity | null>> {
  return inBatches(ids, RESOLVE_MOST, async (batch) => (await read<{ entities?: Record<string, Entity | null> }>("entities.resolve", { ids: batch }))?.entities ?? {});
}

// Bumped when an answer comes: what draws a chip reads it, so a title read late is drawn when it comes.
const [epoch, setEpoch] = createSignal(0, { ownedWrite: true });

const resolver: Resolver = createResolver({ local, remote, ttlMs: 60_000 });

/** What is known of an id now (reactive to answers that come later). `null`: it does not resolve. */
export function entityOf(id: string): Entity | null | undefined {
  epoch();
  return resolver.peek(id);
}

// Ids asked for in one task (every chip drawn at once): gathered and resolved together, one read for them all.
let waiting: Set<string> | null = null;
let gathered: Promise<Map<string, Entity>> | null = null;

/** Resolves ids, the device's copy first, the rest in reads of the hub's: one for all asked in the same task. */
export function resolveIds(ids: string[]): Promise<Map<string, Entity>> {
  if (!ids.length) return Promise.resolve(new Map());
  if (!waiting) {
    const asked = (waiting = new Set());
    gathered = new Promise<void>((done) => queueMicrotask(done)).then(() => {
      waiting = null;
      return resolver.resolve([...asked]).then((m) => {
        // The hub said these do not resolve (gone, or no longer the member's): what the copy last said of them is
        // never drawn or opened again. A read that failed says nothing, so what was seen stays.
        for (const id of asked) if (resolver.peek(id) === null) seen.delete(id);
        setEpoch(epoch() + 1);
        return m;
      });
    });
  }
  for (const id of ids) waiting.add(id);
  return gathered!.then((all) => new Map(ids.flatMap((id) => (all.has(id) ? [[id, all.get(id)!] as const] : []))));
}

/**
 * Forgets what the hub said of an id and any read of it still out (its row just left the copy): the next
 * `resolveIds` asks the hub what it is now.
 */
export function forgetEntity(id: string): void {
  resolver.forget(id);
}

// What a hover card reads of an entity: always the hub's answer (the device's row has no counts of closed tasks, no
// board post, nothing of another project), kept 30 s and asked once however many cards open on it meanwhile.
const DETAIL_TTL = 30_000;
/** A read that failed (the line down, the hub away) is asked again this soon: a card never shows a failure for long. */
const DETAIL_FAIL_TTL = 3_000;
const DETAIL_MOST = 500;
/**
 * `at`: when it was last kept (its `ttl` counts from then); `asked`: the number of the read whose answer `entity` is
 * (`nextAsk`; a failed read keeps the answer before it, with that answer's number, or 0 when there was none).
 */
type Detail = { at: number; ttl: number; entity: Entity | null; asked: number };
const details = new Map<string, Detail>();
const detailAsking = new Map<string, Promise<Entity | null>>();
const [detailEpoch, setDetailEpoch] = createSignal(0, { ownedWrite: true });

/**
 * The hub's last answer for an id's card, fresh or not: a card draws it while a fresher one is asked
 * (`resolveEntityDetail`). Reactive to answers that come later; `undefined` when none came yet.
 */
export function entityDetail(id: string): Entity | null | undefined {
  detailEpoch();
  const kept = details.get(id);
  return kept ? kept.entity : undefined;
}

/** Keeps an answer as the newest (the oldest leaves first once there are too many). */
function keep(id: string, entry: Detail): void {
  details.delete(id);
  details.set(id, entry);
  if (details.size > DETAIL_MOST) details.delete(details.keys().next().value!);
}

/**
 * Reads an id's card from the hub, unless one is on its way or a fresh answer is kept. `again` (a card open on what may
 * have changed since): a new read even so. Never rejects: a read that fails keeps the last answer (or none) and is
 * asked again after `DETAIL_FAIL_TTL`; an answer that lands after one asked later is never kept over it.
 */
export function resolveEntityDetail(id: string, nowMs = Date.now(), again = false): Promise<Entity | null> {
  // Nothing is asked about a View on a hub that takes no reference to one, whatever still names it (`local`).
  if (kindOfId(id) === "view" && !viewRefOffered()) return Promise.resolve(null);
  const asking = detailAsking.get(id);
  if (asking && !again) return asking;
  const kept = details.get(id);
  if (kept && !again && nowMs - kept.at < kept.ttl) return Promise.resolve(kept.entity);
  const asked = nextAsk();
  const one: Promise<Entity | null> = remote([id])
    .then(
      (got): Detail | null => {
        const e = got[id];
        return { at: 0, ttl: DETAIL_TTL, entity: e && typeof e === "object" && e.id === id ? e : null, asked };
      },
      () => null,
    )
    .then((got) => {
      if (detailAsking.get(id) === one) detailAsking.delete(id);
      const before = details.get(id);
      if (before && before.asked > asked) return before.entity;
      // A failed read keeps the last answer as old as it was: it never reads as newer than the resolver's.
      const entry = got ?? { at: 0, ttl: DETAIL_FAIL_TTL, entity: before?.entity ?? null, asked: before?.asked ?? 0 };
      keep(id, { ...entry, at: Date.now() });
      setDetailEpoch(detailEpoch() + 1);
      return entry.entity;
    });
  detailAsking.set(id, one);
  return one;
}

/**
 * What the hub last said of an entity whose row the device does not keep (a closed task, another project's thread):
 * of a card's answer and the resolver's newest (kept past its minute), the one asked later, even when it says the id
 * no longer resolves (`null`: gone, or out of the member's sight), else what the resolver knows now. A card that only
 * ever failed (`asked` 0) said nothing. A chip's state falls back to it, and so does an id-only chip's title.
 */
export function remoteOf(id: string): Entity | null | undefined {
  const now = entityOf(id);
  detailEpoch();
  const card = details.get(id);
  const said = card && card.asked > 0 ? card : undefined;
  const hub = resolver.latest(id);
  const newer = !said || (hub && hub.asked > said.asked) ? hub : said;
  return newer ? newer.entity : now;
}

/**
 * A task's or thread's row just left the device (a task closed or dropped leaves its copy): `entityLeft` with its card,
 * so a chip named by its id alone, and its card, both say how it ended. Settles once the card has the answer.
 */
export function rowLeft(id: string): Promise<void> {
  return entityLeft(id, true);
}

/**
 * An entity's row just left the device's copy (an ask answered or withdrawn, a task closed or dropped, a thread removed
 * or out of the member's sight): what the hub said of it before, and any read of it still out, is forgotten, and the
 * hub is asked again in one read. `detail` (a task or a thread): its card takes that same answer, even over a fresh one
 * from while it was open (asked before it left), so its chips say how it ended, with no second read. Settles once that
 * answer is kept.
 */
export function entityLeft(id: string, detail: boolean): Promise<void> {
  leftAsked.add(id);
  if (leftAsked.size > SEEN_MOST) leftAsked.delete(leftAsked.values().next().value!);
  forgetEntity(id);
  const asked = resolveIds([id]);
  if (!detail) return asked.then(() => undefined);
  return asked.then(() => {
    const kind = kindOfId(id);
    // Back in the copy meanwhile: the row says what it is, and the card asks for itself when it opens.
    if (kind && local(kind, id)) return;
    // Forgotten as it left: only an answer asked since is kept here.
    const said = resolver.latest(id);
    const before = details.get(id);
    // A card read asked after this one (a card opened since) already says more.
    if (said && before && before.asked > said.asked) return;
    // A read that failed says nothing: the card keeps its last answer, as old as it was, asked again soon.
    keep(
      id,
      said === undefined
        ? { at: Date.now(), ttl: DETAIL_FAIL_TTL, entity: before?.entity ?? null, asked: before?.asked ?? 0 }
        : { at: Date.now(), ttl: DETAIL_TTL, entity: said.entity, asked: said.asked },
    );
    setDetailEpoch(detailEpoch() + 1);
  });
}

/** Titles of entities this page put in a chip itself (a drag, the picker): a draft read back shows them at once. */
const named = new Map<string, string>();

/** The most titles kept; the oldest goes first. */
const NAMED_MOST = 1000;

export function rememberTitle(id: string, title: string): void {
  if (!title) return;
  named.delete(id);
  named.set(id, title);
  if (named.size > NAMED_MOST) named.delete(named.keys().next().value!);
}

// What the plain reading of a message (`userText.plainOf`) calls an id.
setTitles((id) => titleNow(id));

/** The best title known now, without asking. */
export function titleNow(id: string): string {
  return resolver.peek(id)?.title || named.get(id) || "";
}

/** The icon a chip of this kind is drawn with. */
export function entityIcon(kind: string): string {
  switch (kind) {
    case "project":
      return "i-folder";
    case "outcome":
      return "i-flag";
    case "item":
    case "task":
      return "i-allow";
    case "ask":
      return "i-ask";
    case "page":
      return "i-doc";
    case "wiki":
      return "i-book";
    case "routine":
      return "i-loop";
    case "board_post":
      return "i-list";
    case "notice":
      return "i-tip";
    case "view":
      return "i-layers";
    default:
      return "i-bubble";
  }
}

/** The sprite's symbol for a View's icon, by its name in the kit; the Views' own for one not known. */
export const viewSymbol = (icon: string | null | undefined): string => (icon && Object.hasOwn(ICON_SYMBOLS, icon) ? ICON_SYMBOLS[icon]! : entityIcon("view"));

/** The icon this one reference is drawn with: a View's own once it is known, else its kind's (and where none is offered). */
export const refSymbol = (kind: string, id: string): string => (kind === "view" && viewRefOffered() ? viewSymbol(chipEntity(id)?.icon) : entityIcon(kind));

/** A View's own icon (a brand's mark, a picture, an SVG), once it is known; none for one that has none, or anything else. */
export const refOwn = (kind: string, id: string): ViewOwnIcon | null => (kind === "view" && viewRefOffered() ? ownIconOf(chipEntity(id)?.icon_custom) : null);

/**
 * The last of each entity a chip drew from the device's copy, newest last. Once its row leaves the copy (an ask
 * answered or withdrawn, the answer drawn ahead of the hub included), a chip of it shows this and opens where it was,
 * until the hub says what it is, rather than falling back to the id its message was written with. One the hub says does
 * not resolve is forgotten (`resolveIds`).
 */
const seen = new Map<string, Entity>();
/** The most entities kept in `seen`; the one seen longest ago goes first. */
const SEEN_MOST = 500;

/** Keeps what the copy says of an entity, for when its row leaves the copy. */
export function sawEntity(e: Entity): Entity {
  seen.delete(e.id);
  seen.set(e.id, e);
  leftAsked.delete(e.id);
  if (seen.size > SEEN_MOST) seen.delete(seen.keys().next().value!);
  return e;
}

/**
 * Ids whose leaving the copy was asked of the hub (`entityLeft`) since a chip last drew them from it. A chip drawn anew
 * once its row has gone (the one that saw it leave was drawn again first, or was not drawn then) asks for one not here.
 */
const leftAsked = new Set<string>();

/** Whether an entity a chip drew from the copy has left it with nothing asked of the hub since (see `leftAsked`). */
export function leftUnasked(id: string): boolean {
  return seen.has(id) && !leftAsked.has(id);
}

/** The last the copy said of an entity a chip drew, if it is still kept. */
export function lastSeen(id: string): Entity | undefined {
  return seen.get(id);
}

/**
 * What a chip with no row of its entity in the copy draws: what the hub said, else (not asked or not answered yet, or
 * its answer past the resolver's minute) the last the copy held, else what the hub last said (a row the copy never
 * held: another project's thread, a task closed before it was drawn). `null` only while the hub's fresh answer says it
 * does not resolve; past that minute such an id is `undefined`, never its old title: an id-only chip of it stays hidden.
 */
export function chipEntity(id: string): Entity | null | undefined {
  const e = entityOf(id);
  return e === undefined ? (lastSeen(id) ?? remoteOf(id) ?? undefined) : e;
}

/** Presses of `openEntity` whose answer comes late (an item asked of the hub): only the latest may move the screen. */
const opens = latestGen();

/** A reference opened from where it is named (a thread, a doc, a notice): a jump across the app. */
const jump = (to: Place): void => go(to, { via: "jump", under: null });

/** Opens what an entity names, where the app shows it. */
export async function openEntity(kind: string, id: string): Promise<void> {
  // A View named on a hub that offers no reference to one is words: a press on them goes nowhere.
  if (kind === "view" && !viewRefOffered()) return;
  // What the hub said, else (not said yet) the last the copy held, else asked now. One that does not resolve opens
  // by what the device has of it.
  const said = resolver.peek(id);
  const e = said !== undefined ? said : (seen.get(id) ?? (await resolveIds([id])).get(id) ?? null);
  const project = e?.project ?? null;
  switch (kind) {
    case "project":
      return jump({ project: id, screen: { kind: "none" } });
    case "outcome":
      return jump({ project, screen: { kind: "outcome", id } });
    case "item": {
      // The copy's row, else (a working set) the hub's by id; else its project's page. A press made since, or a screen
      // moved to meanwhile, wins: the late answer moves nothing.
      const n = opens.next();
      // Left meanwhile: `onLeave` says so as the move happens (`place()` read after an await may still lag the move).
      let left = false;
      const off = onLeave(() => void (left = true));
      let row: Row | null = null;
      try {
        row = await itemOrFetched(the(), id);
      } catch {
        // Not started: its project's page.
      } finally {
        off();
      }
      if (!opens.isLatest(n) || left) return;
      // On its outcome's page, or its project's "Other" when it is in none (its project's page when it was not read).
      const target = project ?? (s(row?.project) || null);
      return jump((row ? taskPlace(target, id, s(row.outcome) || null) : null) ?? { project: target, screen: { kind: "none" } });
    }
    case "ask": {
      // The ask itself, answered or not: what it asked and what was answered, in its own project. Resolved, the ask's
      // project is the one it says, none for an ask on Home; only an ask that did not resolve is placed by its row or
      // its thread's on the device, else on the screen it was opened from.
      let where: string | null = e ? (e.project ?? null) : null;
      if (!e) {
        // Read past the copy's watched rows (`the().row` holds an ask or a thread only while some view watches it). When
        // the press above did not just ask the hub (`said`, a "does not resolve" held under the resolver's minute), the
        // resolver is looked at again: it keeps that answer and never asks the hub anew while it is fresh, so this only
        // catches one that lapsed since. Then the ask the copy holds and its thread's row (asked of the hub by id on a
        // working set). A press made since, or a screen moved to meanwhile, wins.
        const n = opens.next();
        let left = false;
        const off = onLeave(() => void (left = true));
        const from = place().project;
        where = from;
        try {
          const again = said === undefined ? null : ((await resolveIds([id])).get(id) ?? null);
          if (again) where = again.project ?? null;
          else {
            const row = await readLocalRow(the(), "ask", id);
            const thread = s(row?.thread);
            where = s(row?.project) || (thread ? s((await threadOrFetched(the(), thread))?.project) : "") || from;
          }
        } catch {
          // Not started: the screen it was opened from.
        } finally {
          off();
        }
        if (!opens.isLatest(n) || left) return;
      }
      return jump({ project: where, screen: { kind: "needs", ask: id } });
    }
    case "notice": {
      // Where the Inbox files it (`noticeProject.ts`): the project it names, as the hub says too, else its thread's, which
      // the copy's row does not say (an active one of the hub's or a member's, about a project's thread). Read past the
      // watched rows, as an ask's is. A press made since, or a screen moved to meanwhile, wins.
      let where = project;
      if (e && !where) {
        const n = opens.next();
        let left = false;
        const off = onLeave(() => void (left = true));
        try {
          const row = await readLocalRow(the(), "notice", id);
          const thread = row ? noticeThreadOf(row) : "";
          if (thread) where = s((await threadOrFetched(the(), thread))?.project) || null;
        } catch {
          // Not started: Home's.
        } finally {
          off();
        }
        if (!opens.isLatest(n) || left) return;
      }
      return jump({ project: where, screen: { kind: "needs", notice: id } });
    }
    case "routine":
      return jump({ project, screen: { kind: "runs", id } });
    case "wiki":
      return jump({ project, screen: e?.slug ? { kind: "wiki", slug: e.slug } : { kind: "wiki" } });
    case "view": {
      // At its own address on its sidebar; one whose slug is not known, on that sidebar's All views. A pinned Wiki doc
      // opens the doc in the Wiki at its live slug, as its sidebar row does: the copy's row of the doc, else the hub's;
      // its own address leads on to the doc while neither says. A press made since, or a screen moved to meanwhile, wins.
      const doc = e?.wiki_page && project ? e.wiki_page : null;
      let slug = "";
      if (doc) {
        const n = opens.next();
        let left = false;
        const off = onLeave(() => void (left = true));
        try {
          slug = s((await readLocalRow(the(), rowKindOf("wiki"), doc))?.slug) || s((await resolveIds([doc])).get(doc)?.slug);
        } catch {
          // Not started: at its own address.
        } finally {
          off();
        }
        if (!opens.isLatest(n) || left) return;
      }
      if (slug) return jump({ project, screen: { kind: "wiki", slug } });
      return jump({ project, screen: e?.slug ? { kind: "view", slug: e.slug } : { kind: "views" } });
    }
    case "board_post":
      return jump({ project, screen: e?.channel ? { kind: "board", channel: e.channel, ...(e.seq ? { post: String(e.seq) } : {}) } : { kind: "board" } });
    case "page": {
      // A page an agent made before the terms were locked: opened as the Markdown deliverable it is, in the Deliverable
      // Overlay over the screen it was named on (it reads the page itself, and says so when it is gone).
      const { openDeliverableOverlay } = await import("../deliverables/overlayStore");
      openDeliverableOverlay({ target: { kind: "page", page: id }, context: "page", ...(e?.title ? { title: e.title } : {}) });
      return;
    }
    default:
      return jump({ project, screen: { kind: "thread", id } });
  }
}

// For the tests only.
if ((globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__) {
  (globalThis as { __pillEntities?: unknown }).__pillEntities = { resolver, resolveIds, entityOf, lastSeen, resolveEntityDetail, entityDetail, forgetDetails: () => details.clear() };
}
