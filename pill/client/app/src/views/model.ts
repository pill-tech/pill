// Views and pinned Deliverables on the sidebar (Sidebar Pages S4), as rules the tests can read: which rows a sidebar
// shows and in what order, `All views (N)`, where a row opens, what a reorder sends, a View's freshness and the
// actions that wait for their machine's owner. Pure: no signal, no hub. The record keeps the rows
// (`sidebar_page`, synced in the core collection, manifests only); the screens draw them.
//
// Words: a row is a "View" (an agent's page), a pinned Deliverable or a pinned Wiki doc (a project's doc, on that
// project's sidebar alone, apart from the doc's own prompt pin `Pin to top of Wiki`). The record's own words stay inside: `status`
// `archived` is "Hidden" on screen, `draft` is a suggestion the member has not pinned yet. Spec: wiki
// `architecture/sidebar-pages` (sections 3 and 4).

import type { Row } from "@pill/sync";
import { ICON_NAMES } from "../sidebar-pages/icons";
import { KIT_LEAST, KIT_VERSION } from "../sidebar-pages/types";
import "../i18n/catalogs/en/viewRows";
import { t } from "../i18n/t";
import type { Say } from "../deliverables/inEnglish";

/** The icons a View's row may wear: the kit's 27 strokes (`sidebar-pages/icons.ts`), the record's allowlist. */
export const VIEW_ICON_DEFAULT = "layout-dashboard";
/** A pinned Deliverable's row icon when its View row names none of its own. */
export const PIN_ICON_DEFAULT = "file-text";
/** A pinned Wiki doc's row icon when its row names none of its own. */
export const WIKI_PIN_ICON_DEFAULT = "book-open";

/** The longest title a member gives a View on the sidebar, as the record checks a rename (`SIDEBAR_PAGE_TITLE_MOST`). */
export const VIEW_TITLE_MOST = 60;
/** How long a View has to say it is ready before the host shows its fallback (`READY_MS`, the runtime's own). */
export const VIEW_READY_MS = 5000;

export type ViewStatus = "draft" | "pinned" | "archived";
export type ViewLayout = "reading" | "wide" | "full";

/**
 * A secret or a sign-in an action is given: the name it is kept under and who keeps it, never a value. A secret is the
 * hub's, or in the keychain of the machine the action runs on (`node`); a sign-in is the View's own (`page`), or the one
 * its member keeps for all their Views (`workspace`).
 */
export interface ViewGiven {
  name: string;
  from: "hub" | "node" | "page" | "workspace";
}

export interface ViewAction {
  name: string;
  interpreter: string;
  target_node: string | null;
  dataset: string | null;
  closure_sha256: string;
  schedule_ms: number | null;
  /** The secrets it is given (`secret_refs`). */
  secrets: ViewGiven[];
  /** The sign-ins it is given of whoever looks at the View, by provider (`auth_refs`). */
  sign_ins: ViewGiven[];
}

export interface ViewVersion {
  version: number;
  at: number;
  by_thread: string | null;
  note: string | null;
  reverted_from: number | null;
  /** It declared Data sources: they are read for the live version alone, so it has no preview. */
  slots: boolean;
  /** The datasets its actions filled, by name. */
  datasets: string[];
  /** The kit it needs; null for one kept before versions said theirs. */
  kit: number | null;
  /** Its actions as an approval names them: which one a closure was, and where it ran. */
  actions: Pick<ViewAction, "name" | "closure_sha256" | "target_node">[];
}

export interface ViewApproval {
  closure_sha256: string;
  node: string;
  /** The rules it was given under; 0 for one from before they were kept, which lets nothing run. */
  policy_version: number;
  /** The shortest schedule it was given for; null for one given only to runs somebody asks for. */
  approved_schedule_ms: number | null;
}

/** One Data Contract slot a View declares (F2): its data, filled by whichever source the member binds it to. */
export interface ViewContractSlot {
  slot: string;
  /** `<domain>.<resource>@<major>`, e.g. `work.items@1`. */
  contract: string;
  mode: "read_only" | "read_write";
  optional: boolean;
  /** Left out: the sidebar's own (a project's store, or the member's own on Home). */
  fallback: "none" | "member_store" | "project_store" | null;
}

/** A View's or a pin's own icon, in place of the kit's: a brand's mark, a picture the hub keeps, or an SVG. */
export type ViewOwnIcon = { kind: "brand"; brand: string } | { kind: "picture"; at: string } | { kind: "svg"; svg: string };

/** A View's status badge: what waits on the member (`attention`), or a quiet total (`neutral`, never with an icon). */
export interface ViewBadge {
  tone: "attention" | "neutral";
  count?: number;
  icon?: string;
  label?: string;
}

/** One row of the sidebar as the screens read it: a View, a pinned Deliverable (`deliverable` set) or a pinned Wiki doc (`wiki_page` set). */
export interface ViewRow {
  id: string;
  project: string | null;
  deliverable: string | null;
  wiki_page: string | null;
  slug: string;
  title: string;
  icon: string;
  /** Its own icon, drawn in place of `icon` where the hub keeps those. */
  own: ViewOwnIcon | null;
  /** Its status badge; never on a pin. */
  badge: ViewBadge | null;
  layout: ViewLayout;
  rank: string;
  status: ViewStatus;
  version: number;
  ever_pinned: boolean;
  last_good_version: number | null;
  kit_version: number;
  /** A stock View's lineage, as only the hub's registry sets it (`built_in`, `forked`); null for any other View. */
  origin: { template_id: string; template_version: string; state: string } | null;
  /** Where the live version's bundle is kept (`sha256:<hex>`); empty for a pin. */
  bundle: string;
  actions: ViewAction[];
  created_by_thread: string | null;
  created_at: number;
  updated_at: number;
  versions: ViewVersion[];
  approved: ViewApproval[];
  /** Its Data Contract slots (F2): none for most Views. */
  contracts: ViewContractSlot[];
  /**
   * The first of the versions, up to the live one, that one author published without a break (the hub's `author`): what a
   * member allowed the View for good holds for them alone. Null where nobody is known to have (a pin, a View last
   * published before the hub kept it).
   */
  author_since: number | null;
  /** What is kept for its settings and their revision, as the record has them: `customOf` (views/customize.ts) reads them. */
  custom: unknown;
  custom_rev: unknown;
  rev: number;
}

type Loose = Record<string, unknown> | null | undefined;
const s = (v: unknown): string => (typeof v === "string" ? v : "");
const n = (v: unknown): number => (typeof v === "number" && Number.isFinite(v) ? v : 0);
const sn = (v: unknown): string | null => (typeof v === "string" && v ? v : null);
const nn = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);
const arr = (v: unknown): Record<string, unknown>[] => (Array.isArray(v) ? (v.filter((x) => x && typeof x === "object") as Record<string, unknown>[]) : []);

/** Where a View's author's run starts (`{ by, since }`), or null where the row does not say both. */
function sinceOf(v: unknown): number | null {
  const a = v && typeof v === "object" ? (v as Record<string, unknown>) : null;
  return a?.by && typeof a.since === "number" && Number.isInteger(a.since) && a.since > 0 ? a.since : null;
}

/** The datasets a list of actions fills, by name. */
const filledBy = (actions: unknown): string[] => arr(actions).map((a) => s(a.dataset)).filter(Boolean);

// Whose a reference is, as the record reads each (`sidebar_page_secret_ref`, `sidebar_page_auth_ref` in `pill-proto`; keep
// them alike). The two are written apart: a colon that is not one of its own kind's is part of a secret's name.
/** `github` and `hub:github` are the hub's, `node:github` the machine's keychain's. */
const secretOf = (ref: string): ViewGiven => (ref.startsWith("node:") ? { name: ref.slice(5), from: "node" } : { name: ref.replace(/^hub:/, ""), from: "hub" });
/** `github` and `page:github` are the View's own, `workspace:github` the one for all of its member's Views. */
const signInOf = (ref: string): ViewGiven => (ref.startsWith("workspace:") ? { name: ref.slice(10), from: "workspace" } : { name: ref.replace(/^page:/, ""), from: "page" });

/** What an action is given, each once: two of one name kept in two places are two. */
const givenTo = (refs: unknown, read: (ref: string) => ViewGiven): ViewGiven[] => {
  if (!refs || typeof refs !== "object" || Array.isArray(refs)) return [];
  const all = Object.values(refs).map(s).filter(Boolean).map(read);
  return all.filter((g, i) => all.findIndex((x) => x.name === g.name && x.from === g.from) === i);
};

/** The icon of its own a row keeps (`icon_custom`), if this app knows its kind. */
export function ownIconOf(v: unknown): ViewOwnIcon | null {
  const o = v && typeof v === "object" ? (v as Record<string, unknown>) : null;
  if (o?.kind === "brand" && s(o.brand)) return { kind: "brand", brand: s(o.brand) };
  if (o?.kind === "picture" && s(o.at)) return { kind: "picture", at: s(o.at) };
  if (o?.kind === "svg" && s(o.svg)) return { kind: "svg", svg: s(o.svg) };
  return null;
}

/** The badge a row keeps, if it says anything: a count above 0, or one of the kit's icons in an `attention` one. */
export function badgeOf(v: unknown): ViewBadge | null {
  const o = v && typeof v === "object" ? (v as Record<string, unknown>) : null;
  if (!o) return null;
  const tone = o.tone === "neutral" ? "neutral" : "attention";
  const count = Math.floor(n(o.count));
  const icon = tone === "attention" && (ICON_NAMES as readonly string[]).includes(s(o.icon)) ? s(o.icon) : "";
  if (count < 1 && !icon) return null;
  return { tone, ...(count >= 1 ? { count } : {}), ...(icon ? { icon } : {}), ...(s(o.label) ? { label: s(o.label) } : {}) };
}

/** A badge's count as drawn: `1` to `99`, then `99+`; nothing for an icon alone. */
export const badgeCount = (b: ViewBadge): string => (!b.count ? "" : b.count > 99 ? "99+" : String(b.count));

/** What a badge says beyond its count, to a screen reader: its label, or for an icon with nothing beside it, the icon's name. */
export const badgeWords = (b: ViewBadge): string => b.label ?? (b.count ? "" : iconWords(b.icon ?? ""));

/** An icon's name as a person reads it: `git-pull-request` is "Git pull request". */
export const iconWords = (name: string): string => {
  const w = name.replace(/-/g, " ");
  return w.charAt(0).toUpperCase() + w.slice(1);
};

/** What Rename sends for the icon of its own a row had and the one chosen now: nothing for no change. */
export function ownIconChange(was: ViewOwnIcon | null, now: ViewOwnIcon | null): ViewOwnIcon | { kind: "none" } | null {
  if (JSON.stringify(was) === JSON.stringify(now)) return null;
  return now ?? { kind: "none" };
}

/** A synced `sidebar_page` row as the screens read it; null for anything that is not one. */
export function viewOf(row: Loose): ViewRow | null {
  if (!row || typeof row !== "object") return null;
  const id = s(row.id);
  if (!id) return null;
  const status = s(row.status);
  const layout = s(row.layout);
  return {
    id,
    project: sn(row.project),
    deliverable: sn(row.deliverable),
    wiki_page: sn(row.wiki_page),
    slug: s(row.slug),
    title: s(row.title),
    icon: s(row.icon),
    own: ownIconOf(row.icon_custom),
    badge: row.deliverable || row.wiki_page ? null : badgeOf(row.badge),
    layout: layout === "reading" || layout === "full" ? layout : "wide",
    rank: s(row.rank),
    status: status === "draft" || status === "archived" ? status : "pinned",
    version: n(row.version),
    ever_pinned: row.ever_pinned !== false,
    last_good_version: nn(row.last_good_version),
    kit_version: n(row.kit_version),
    origin: originOf(row.origin),
    bundle: s(row.bundle_sha256),
    actions: arr(row.actions).map((a) => ({
      name: s(a.name),
      interpreter: s(a.interpreter) || "sh",
      target_node: sn(a.target_node),
      dataset: sn(a.dataset),
      closure_sha256: s(a.closure_sha256),
      schedule_ms: nn(a.schedule_ms),
      secrets: givenTo(a.secret_refs, secretOf),
      sign_ins: givenTo(a.auth_refs, signInOf),
    })),
    created_by_thread: sn(row.created_by_thread),
    created_at: n(row.created_at),
    updated_at: n(row.updated_at),
    versions: arr(row.versions).map((v) => ({ version: n(v.version), at: n(v.at), by_thread: sn(v.by_thread), note: sn(v.note), reverted_from: nn(v.reverted_from), slots: arr(v.contracts).length > 0, datasets: filledBy(v.actions), actions: arr(v.actions).map((a) => ({ name: s(a.name), closure_sha256: s(a.closure_sha256), target_node: sn(a.target_node) })), kit: nn(v.kit_version) })),
    approved: arr(row.approved).map((a) => ({ closure_sha256: s(a.closure_sha256), node: s(a.node), policy_version: n(a.policy_version), approved_schedule_ms: nn(a.approved_schedule_ms) })),
    contracts: arr(row.contracts)
      .filter((c) => s(c.slot) && s(c.contract))
      .map((c) => {
        const fallback = s(c.fallback);
        return {
          slot: s(c.slot),
          contract: s(c.contract),
          mode: c.mode === "read_write" ? "read_write" : "read_only",
          optional: c.optional === true,
          fallback: fallback === "none" || fallback === "member_store" || fallback === "project_store" ? fallback : null,
        };
      }),
    author_since: sinceOf(row.author),
    custom: row.custom,
    custom_rev: row.custom_rev,
    rev: n(row.rev),
  };
}

/** The kit one of a View's versions is drawn with: its own, else (kept before versions said theirs) the live row's for the live one, and kit 2 for any other. */
export const kitAt = (v: Pick<ViewRow, "version" | "kit_version" | "versions">, version: number): number =>
  v.versions.find((x) => x.version === version)?.kit ?? (version === v.version && v.kit_version > 0 ? v.kit_version : KIT_LEAST);

/** Whether a row has settings to open: a View (never a pinned Deliverable or Wiki doc) this app has the kit for. */
export const canCustomize = (v: ViewRow): boolean => !isPin(v) && kitAt(v, v.version) <= KIT_VERSION;

/** A built-in View's newer version, as the hub says it: read at the View's `version`, from one template version to another. */
export interface StockUpdate {
  page: string;
  version: number;
  from: string;
  to: string;
}

/**
 * What `view_offer.updates` answered; nothing for anything else, nor one made with a newer kit than this app draws (a
 * phone's app may be behind its hub). A hub from before it said the kit ships none of kit 3.
 */
export function stockUpdatesIn(answer: unknown): StockUpdate[] {
  return arr((answer as Loose)?.updates)
    .filter((u) => n(u.kit) <= KIT_VERSION)
    .map((u) => ({ page: s(u.page), version: n(u.version), from: s(u.from), to: s(u.to) }))
    .filter((u) => u.page && u.version && u.to);
}

/** The built-in Views among `views`, each at its version, as one key: empty where there is none to ask about. */
export const stockAsk = (views: readonly ViewRow[]): string =>
  views
    .filter((v) => v.origin?.state === "built_in")
    .map((v) => `${v.id}@${v.version}`)
    .sort()
    .join(",");

/** The update a View has: never one read at another version of it, nor once it was edited. */
export const updateOf = (updates: readonly StockUpdate[], v: Pick<ViewRow, "id" | "version" | "origin">): StockUpdate | null =>
  v.origin?.state === "built_in" ? (updates.find((u) => u.page === v.id && u.version === v.version) ?? null) : null;

/** Every row read, the ones that are not a View's dropped. */
export function viewsOf(rows: readonly Loose[]): ViewRow[] {
  const out: ViewRow[] = [];
  for (const r of rows) {
    const v = viewOf(r);
    if (v) out.push(v);
  }
  return out;
}

/** What tells a row's kind: a pin names its Deliverable or its Wiki doc (a row from before wiki pins names neither). */
export type PinKind = Pick<ViewRow, "deliverable"> & Partial<Pick<ViewRow, "wiki_page">>;

/** A pinned Wiki doc: it opens the doc in its project's Wiki, and has no bundle, actions, store or versions. */
export const isWikiPin = (v: PinKind): boolean => !!v.wiki_page;
/** A pin of either kind (a Deliverable or a Wiki doc): never an agent's View. */
export const isPin = (v: PinKind): boolean => !!v.deliverable || isWikiPin(v);

/** Where a row sits: its project's sidebar, or Home's (`null`). */
export const scopeOf = (v: Pick<ViewRow, "project">): string | null => v.project ?? null;
export const inScope = (v: Pick<ViewRow, "project">, project: string | null): boolean => scopeOf(v) === (project ?? null);

/** The sidebar's own order: by rank (the record's, as plain strings), then by when each was made, then by id. */
export function byRank(a: ViewRow, b: ViewRow): number {
  if (a.rank !== b.rank) return a.rank < b.rank ? -1 : 1;
  if (a.created_at !== b.created_at) return a.created_at - b.created_at;
  return a.id < b.id ? -1 : a.id > b.id ? 1 : 0;
}

/** The rows one sidebar holds on the sidebar itself: pinned, in its scope, interleaved Views and Deliverables by rank. */
export function pinnedIn(rows: readonly ViewRow[], project: string | null): ViewRow[] {
  return rows.filter((v) => v.status === "pinned" && inScope(v, project)).sort(byRank);
}

/** Every row of a scope, whatever its status, for `All views`: pinned first (by rank), then hidden, then suggested. */
export function allIn(rows: readonly ViewRow[], project: string | null): ViewRow[] {
  const order: Record<ViewStatus, number> = { pinned: 0, archived: 1, draft: 2 };
  return rows.filter((v) => inScope(v, project)).sort((a, b) => order[a.status] - order[b.status] || byRank(a, b));
}

export interface Slot {
  /** The rows drawn, in order. */
  rows: ViewRow[];
  /** `All views (N)`: drawn when some row of the scope is hidden or suggested, or always (`alwaysAll`). */
  all: number | null;
}

/**
 * What a sidebar's inline slot draws: every pinned row, however many, on a desktop, an iPad and a phone alike, and
 * `All views (N)` (every row of the scope) when some are hidden or suggested.
 * Nothing at all when no row is pinned: no heading, no empty list, no `All views` row alone, unless `alwaysAll` or
 * `hiddenAll` and the scope holds hidden or suggested rows.
 *
 * `hiddenAll` (a project's sidebar, whose `…` menu no longer offers Views): with nothing pinned, the scope's hidden or
 * suggested rows stay one press away as `All views (N)` alone, so a hidden View or a dismissed suggestion is never
 * orphaned; with rows pinned it changes nothing.
 *
 * Which View is open is never asked: opening or leaving one adds, drops and swaps no row, so the slot keeps its height
 * and the column below it stays where it was (the windowed lists set `overflow-anchor: none` and WebKit has no scroll
 * anchoring, so a row added or dropped above would move every row under the pointer, #23868).
 */
export function slotOf(rows: readonly ViewRow[], project: string | null, alwaysAll = false, hiddenAll = false): Slot {
  const pinned = pinnedIn(rows, project);
  const total = rows.filter((v) => inScope(v, project)).length;
  // Nothing pinned: nothing drawn, unless `alwaysAll` (Home on a desktop or an iPad, Hive #22269) or `hiddenAll` (a
  // project) and the sidebar holds hidden or suggested rows, which then stay one press away as `All views (N)` alone.
  if (!pinned.length) return { rows: [], all: (alwaysAll || hiddenAll) && total > 0 ? total : null };
  // `All views (N)` when a row is hidden or suggested, and always with `alwaysAll` (Home on a desktop or an iPad has no
  // other way to its All views, #22269).
  return { rows: pinned, all: alwaysAll || total > pinned.length ? total : null };
}

/** Whether a sidebar has any pinned row (the phone's Home draws its list only then: `columnNavShown`). */
export const hasPinned = (rows: readonly ViewRow[], project: string | null): boolean => rows.some((v) => v.status === "pinned" && inScope(v, project));

/** The row a View's address names: by its slug, on its sidebar. */
export function viewAt(rows: readonly ViewRow[], project: string | null, slug: string): ViewRow | null {
  return rows.find((v) => v.slug === slug && inScope(v, project)) ?? null;
}

/** The one pin of a Deliverable on a sidebar (the record keeps at most one per sidebar). */
export function pinOf(rows: readonly ViewRow[], deliverable: string, project: string | null): ViewRow | null {
  return rows.find((v) => v.deliverable === deliverable && inScope(v, project)) ?? null;
}

/** The one pin of a project's Wiki doc on its project's sidebar (the record keeps at most one, and only there). */
export function wikiPinOf(rows: readonly ViewRow[], wikiPage: string, project: string): ViewRow | null {
  return rows.find((v) => v.wiki_page === wikiPage && inScope(v, project)) ?? null;
}

/**
 * The pinned Wiki doc on `project`'s sidebar open now: on the sidebar (a hidden or suggested pin is drawn nowhere), and
 * its doc's live slug (from the synced `wiki_page` rows `docs`) the one the Wiki shows (`slug`). The sidebar's Wiki row
 * steps aside for it, so one row alone is the open one.
 */
export function openWikiPin(rows: readonly ViewRow[], docs: readonly Loose[], project: string | null, slug: string | null | undefined): ViewRow | null {
  if (!project || !slug) return null;
  const doc = docs.find((d) => d && d.project === project && d.slug === slug);
  const id = doc && typeof doc.id === "string" ? doc.id : null;
  return id ? (rows.find((v) => v.wiki_page === id && v.status === "pinned" && inScope(v, project)) ?? null) : null;
}

/** Where a synced `wiki_page` row is, as a pin on `project`'s sidebar opens it: its live slug; none for a doc gone or another wiki's. */
export function wikiPinSlug(doc: Loose, project: string | null): string | null {
  if (!doc || !project || doc.project !== project || typeof doc.slug !== "string" || !doc.slug) return null;
  return doc.slug;
}

/**
 * Pin to sidebar for a Wiki doc, in the doc's More: on the sidebar only when its pin row is. An archived doc is never
 * pinned anew (the item is hidden); one pinned already is always unpinned. Apart from `fixed` (Rules pins freely) and
 * from the doc's prompt pin.
 */
export function wikiPinState(pin: Pick<ViewRow, "status"> | null, archived: boolean): { pinned: boolean; shown: boolean } {
  const pinned = pin?.status === "pinned";
  return { pinned, shown: pinned || !archived };
}

/**
 * A pinned Wiki doc's row menu in All views, as its actions: Open; Pin to sidebar for one hidden or suggested, unless its
 * doc is archived (never pinned anew, as the doc's own More says, `wikiPinState`); then Unpin from sidebar, or Remove for
 * one off the sidebar. Never Rename, Move to or Delete view: the doc is the Wiki's.
 */
export function wikiPinMenu(v: Pick<ViewRow, "status">, docArchived: boolean): Array<"open" | "pin" | "unpin" | "remove"> {
  const on = v.status === "pinned";
  return ["open", ...(on || docArchived ? [] : (["pin"] as const)), on ? "unpin" : "remove"];
}

/**
 * Pin to sidebar on a thread's suggested pin (`DraftViewCard`): never for a Wiki doc archived since it was suggested, as
 * the doc's own More (`wikiPinState`) and All views (`wikiPinMenu`) say. A View or a Deliverable pin always may.
 */
export function draftCanPin(v: Pick<ViewRow, "wiki_page">, docArchived: boolean): boolean {
  return !v.wiki_page || !docArchived;
}

/**
 * What the device's copy says of a project's Wiki docs (`useWikiDocState`): whether its list has been read yet, and the
 * live docs, by id. One archived or gone is simply not among them.
 */
export interface WikiDocState {
  loaded: boolean;
  live: ReadonlySet<string>;
}

/**
 * Whether a pin of a Wiki doc may not be pinned (anew) now (#36990): fail-closed, so its doc must be known live. While
 * the project's docs are still being read, or once its doc is archived or gone, Pin to sidebar is not offered; a View
 * or a Deliverable pin (no `wikiPage`) never waits on the Wiki.
 */
export function wikiDocBlocksPin(state: WikiDocState, wikiPage: string | null | undefined): boolean {
  return !!wikiPage && (!state.loaded || !state.live.has(wikiPage));
}

/**
 * A suggestion's quiet line (DraftViewCard): a pin of a Deliverable or a Wiki doc is a "Suggested pin" whether or not
 * it can still be pinned (an archived doc keeps its word, only Pin to sidebar goes); an agent's View a "Suggested view".
 */
export function draftWord(v: PinKind): string {
  return isPin(v) ? t("viewRows.row.suggestedPin") : t("viewRows.row.suggestedView");
}

/** A synced row's stock lineage, held to its shape. */
function originOf(o: unknown): ViewRow["origin"] {
  if (!o || typeof o !== "object") return null;
  const r = o as Record<string, unknown>;
  const t = typeof r.template_id === "string" ? r.template_id : "";
  const st = typeof r.state === "string" ? r.state : "";
  return t && st ? { template_id: t, template_version: typeof r.template_version === "string" ? r.template_version : "", state: st } : null;
}

/** The version note a suggested built-in View carries, before its signal (`offerOf`). */
export const OFFER_MARK = "Built-in view | ";

/**
 * A suggested built-in View's offer. Only the registry confers stock identity: a View is offered as built in only when
 * its lineage says so (`origin.state === "built_in"`, set by the hub alone), never from a note any thread can write.
 * Its one structured signal line (`13 clusters · 2 scanners · 1 disputed`) is read from the live version's note when
 * it carries one (`Built-in view | <signal>`, `OFFER_MARK`), else none. Null for a pin or any View not built in.
 */
export interface ViewOffer {
  signal: string;
}
export function offerOf(v: Pick<ViewRow, "deliverable" | "wiki_page" | "version" | "versions" | "origin">): ViewOffer | null {
  if (isPin(v) || v.origin?.state !== "built_in") return null;
  const note = v.versions.find((x) => x.version === v.version)?.note ?? null;
  const signal = note && note.startsWith(OFFER_MARK) ? note.slice(OFFER_MARK.length).trim() : "";
  return { signal };
}

/**
 * Pin to sidebar for a Deliverable where it is seen (Expanded, beside its thread): on the sidebar only when its pin row
 * is (a hidden or suggested one is pinned again in place). An archived file is never pinned anew; one pinned already is
 * always unpinned.
 */
export function deliverablePinState(pin: Pick<ViewRow, "status"> | null, archived: boolean): { pinned: boolean; disabled: boolean } {
  const pinned = pin?.status === "pinned";
  return { pinned, disabled: archived && !pinned };
}

/** The address of a View or a pinned Deliverable, and of a sidebar's `All views`. */
export function viewHash(project: string | null, slug: string): string {
  return `#/${project ? `p/${encodeURIComponent(project)}/` : ""}view/${encodeURIComponent(slug)}`;
}
export function viewsHash(project: string | null): string {
  return `#/${project ? `p/${encodeURIComponent(project)}/` : ""}views`;
}

/** A row's icon: one of the strokes, else the default for its kind. */
export function iconOf(v: Pick<ViewRow, "icon"> & PinKind, known: readonly string[]): string {
  if (v.icon && known.includes(v.icon)) return v.icon;
  return isWikiPin(v) ? WIKI_PIN_ICON_DEFAULT : v.deliverable ? PIN_ICON_DEFAULT : VIEW_ICON_DEFAULT;
}

/**
 * What a title may never carry, unseen: format characters (`Cf`: bidi overrides and isolates, the Arabic letter mark,
 * zero-width spaces and joiners, Unicode tag characters), default-ignorables (variation selectors, fillers) and lone
 * surrogates. A stored title can hold them (one saved before the hub drops them on write, or by a hub that does not),
 * so they are dropped wherever the app reads a title: drawn, searched, named in Back, and sent in a brief's subject.
 */
const HIDDEN = /[\p{Cf}\p{Default_Ignorable_Code_Point}\p{Cs}]/gu;

/**
 * A stored title as it is shown: its hidden characters dropped, then its runs of spaces and control characters one
 * space (as the hub's `one_line` folds them), trimmed.
 */
export const shownTitle = (title: string): string => title.replace(HIDDEN, "").replace(/[\s\p{Cc}]+/gu, " ").trim();

/**
 * A View's name where a list or a Back draws it by its row (Search, Recent, a visit kept, Back to <View>): its shown
 * title, else the name kept with it (a visit's), else empty for the caller's own fallback.
 */
export const viewName = (live: string | null | undefined, kept?: string | null): string => shownTitle(live ?? "") || shownTitle(kept ?? "");

/** A row's words where its title is empty (a row from before a title was asked for). */
export const titleOf = (v: Pick<ViewRow, "title"> & PinKind, say: Say = t): string => shownTitle(v.title) || (isWikiPin(v) ? say("viewRows.row.wikiDoc") : v.deliverable ? say("viewRows.row.deliverable") : say("viewRows.row.untitledView"));

/**
 * A pictograph the hub refuses in a title (`pill_proto::sidebar_page::is_emoji`, the same code points, kept equal by
 * `sidebar-views-title-hidden.test.mjs`): emoji, symbols drawn as one, their selector and joiner, and the combining
 * enclosing keycap (`1\u{20E3}`).
 */
export const TITLE_EMOJI = /[\u{1F000}-\u{1FAFF}\u{2600}-\u{27BF}\u{2B05}-\u{2B07}\u{2B1B}\u{2B1C}\u{2B50}\u{2B55}\u{FE0F}\u{200D}\u{20E3}\u{231A}\u{231B}\u{2328}\u{23CF}\u{23E9}-\u{23F3}\u{23F8}-\u{23FA}\u{24C2}\u{25AA}\u{25AB}\u{25B6}\u{25C0}\u{25FB}-\u{25FE}\u{3030}\u{303D}\u{3297}\u{3299}]/u;

/**
 * What a row moved to `to` (an index in `order`, the sidebar as drawn without it) sends: `before` its new next row,
 * else `after` its new previous one (`sidebar_page.update_meta`); null when it lands where it was.
 */
export function reorderOf(order: readonly string[], moving: string, to: number): { page: string; before?: string; after?: string } | null {
  const from = order.indexOf(moving);
  if (from < 0) return null;
  const rest = order.filter((id) => id !== moving);
  const at = Math.max(0, Math.min(to, rest.length));
  if (at === from) return null;
  if (at < rest.length) return { page: moving, before: rest[at]! };
  if (rest.length) return { page: moving, after: rest[rest.length - 1]! };
  return null;
}

/** One step up or down by the keyboard (Alt+Arrow on a row): what it sends, or null at the end of the list. */
export function stepOf(order: readonly string[], moving: string, dir: -1 | 1): { page: string; before?: string; after?: string } | null {
  const from = order.indexOf(moving);
  if (from < 0) return null;
  const to = from + dir;
  if (to < 0 || to >= order.length) return null;
  return reorderOf(order, moving, to);
}

/**
 * The measure a View's manifest asks for (`layout`), as a rule after the kit's in its frame. The kit measures a
 * `.u-page` by its own `data-layout`, and a View's agent is told to set `layout` on the manifest and wrap its body in a
 * bare `<main class="u-page">`: so a bare one takes the manifest's measure (wide 960, full edge to edge, reading the
 * kit's 760), and one that names its own keeps it.
 */
export function layoutCss(layout: ViewLayout): string {
  if (layout === "full") return '\n.u-page:not([data-layout]) { max-width: none; }\n';
  if (layout === "wide") return '\n.u-page:not([data-layout]) { max-width: calc(960px + 2 * var(--u-gutter)); }\n';
  return "";
}

/** The rules an approval counts under now: `SIDEBAR_PAGE_APPROVAL_POLICY` in `pill-proto`. */
const APPROVAL_POLICY = 1;

/** The welcome's word for a hub whose approvals say the rules and the schedule they were given for (`@pill/sync` `PAGE_APPROVAL_POLICY`). */
export const APPROVAL_POLICY_FEATURE = "sidebar_page_approval_policy";
let rulesSaid: () => boolean = () => false;
/** Says how to ask whether the hub said so (`features.ts`, which holds its word); until it is said, it did not. */
export function approvalRulesSaidBy(ask: () => boolean): void {
  rulesSaid = ask;
}

/**
 * Whether an approval is one of an action as it is now, as the hub reads it (`SidebarPageApproval::covers` in
 * `pill-proto`; keep the two alike): given under today's rules, to the same closure on the same machine, and, for one on
 * a schedule, to a schedule at least as often. A hub from before those rules says none of any approval, and runs what
 * each approves: there, by its closure and machine alone.
 */
export const approvalCovers = (x: ViewApproval, a: ViewAction): boolean =>
  x.closure_sha256 === a.closure_sha256 &&
  x.node === a.target_node &&
  (!rulesSaid() ||
    (x.policy_version >= APPROVAL_POLICY &&
      !!a.closure_sha256 &&
      (a.schedule_ms === null || (x.approved_schedule_ms !== null && a.schedule_ms >= x.approved_schedule_ms))));

/** The actions waiting for their machine's owner to say they may run there (`sidebar_page.action_approve`). */
export function pendingActions(v: Pick<ViewRow, "actions" | "approved">): ViewAction[] {
  return v.actions.filter((a) => a.target_node && !v.approved.some((x) => approvalCovers(x, a)));
}

/**
 * Who says what runs on a machine, to the member reading: `you`; the `member` who paired it; the workspace's `owners`; or
 * nobody at all, as the machine was `removed`, the member who paired it `left`, or the hub is too `old` to take anyone's
 * yes for a sandbox. `unread`: the machines are not all in yet, so an id with none may still be somebody's.
 */
export type Approver = "you" | "member" | "owners" | "removed" | "left" | "old" | "unread";

/**
 * Who approves what runs on `node`, as the record holds it (`action_approvers`, `node_owners`): a machine's own is who
 * paired it, or a workspace owner for one paired before that was kept, and nobody's once it is revoked or they are. An id
 * no machine has is the cloud sandbox an agent published the action from: a workspace owner's, and nobody's to a hub from
 * before these rules (`approvalRulesSaidBy`), which refuses everyone's.
 */
export function approverOf(node: string | null, me: string | null | undefined, nodes: readonly Record<string, unknown>[], members: readonly Record<string, unknown>[], loaded = true): Approver {
  const owners = (): Approver => (!!me && members.some((x) => x.id === me && x.role === "owner") ? "you" : "owners");
  const row = node ? nodes.find((x) => x.id === node) : undefined;
  if (!row) return !loaded || !node ? "unread" : rulesSaid() ? owners() : "old";
  if (row.revoked === true) return "removed";
  const by = s(row.paired_by);
  if (!by) return owners();
  if (by === me) return "you";
  return members.some((x) => x.id === by && x.revoked === true) ? "left" : "member";
}

/** Whether the member `me` may approve what runs on `node` (`approverOf`). */
export const approvesOn = (node: string | null, me: string | null | undefined, nodes: readonly Record<string, unknown>[], members: readonly Record<string, unknown>[], loaded = true): boolean =>
  approverOf(node, me, nodes, members, loaded) === "you";

/** The actions that fill a dataset: a View with any has `Refresh`. */
export const refreshable = (v: Pick<ViewRow, "actions">): ViewAction[] => v.actions.filter((a) => !!a.dataset);

/** What a Refresh says when one of its actions waits for its machine to be back and the hub names no words for it. */

/**
 * Runs Refresh: each of a View's actions with a dataset, in turn. Returns what its toast says, or `null` for none:
 * a failure first, then an action that waits for its machine (`{ state: "waiting" }`, the hub's own words), and
 * "Refreshed" only when every action ran. An action waiting for its owner's approval is `asked` (its
 * approval sheet says it), so it toasts nothing of its own.
 */
export async function runRefresh(
  actions: readonly Pick<ViewAction, "name">[],
  deps: { run: (action: string) => Promise<unknown>; notApproved: (err: unknown) => boolean; asked: (action: string) => void },
): Promise<string | null> {
  let failed = false;
  let waiting = "";
  let approval = false;
  for (const a of actions) {
    try {
      const res = await deps.run(a.name);
      if (res && typeof res === "object" && (res as { state?: unknown }).state === "waiting") {
        const said = (res as { waiting?: unknown }).waiting;
        waiting ||= typeof said === "string" && said.trim() ? said : t("viewRows.row.refreshWaiting");
      }
    } catch (e) {
      if (deps.notApproved(e)) {
        deps.asked(a.name);
        approval = true;
      } else failed = true;
    }
  }
  if (failed) return t("viewRows.row.refreshPart");
  if (waiting) return waiting;
  if (approval) return null;
  return t("viewRows.row.refreshed");
}

/** How long ago, in the unit it is said in; null for a time that is not known. */
function ageOf(at: number, now: number): { unit: "now" | "minutes" | "hours" | "yesterday" | "days"; n: number } | null {
  if (!at) return null;
  const s = Math.max(0, (now - at) / 1000);
  if (s < 60) return { unit: "now", n: 0 };
  if (s < 3600) return { unit: "minutes", n: Math.round(s / 60) };
  if (s < 86_400) return { unit: "hours", n: Math.round(s / 3600) };
  const n = Math.round(s / 86_400);
  return { unit: n === 1 ? "yesterday" : "days", n };
}

/** How long ago a View was edited, as an All views row says it: `Updated just now`, `Updated 3 min ago`, `Updated yesterday`. */
export function freshnessOf(at: number, now: number): string {
  const age = ageOf(at, now);
  if (!age) return "";
  const n = String(age.n);
  if (age.unit === "now") return t("viewRows.edited.now");
  if (age.unit === "yesterday") return t("viewRows.edited.yesterday");
  return age.unit === "minutes" ? t("viewRows.edited.minutes", { n: String(n) }) : age.unit === "hours" ? t("viewRows.edited.hours", { n: String(n) }) : t("viewRows.edited.days", { n: String(n) });
}

/** When, in the same words as an All views row's freshness (History, About): `Just now`, `3 min ago`, `Yesterday`, `4 days ago`. */
export function whenWords(at: number, now: number): string {
  const age = ageOf(at, now);
  if (!age) return "";
  const n = String(age.n);
  if (age.unit === "now") return t("viewRows.when.now");
  if (age.unit === "yesterday") return t("viewRows.when.yesterday");
  return age.unit === "minutes" ? t("viewRows.when.minutes", { n: String(n) }) : age.unit === "hours" ? t("viewRows.when.hours", { n: String(n) }) : t("viewRows.when.days", { n: String(n) });
}

/** A row's state as the `All views` ledger says it: nothing for one on the sidebar, `Hidden`, `Suggested`. */
export function stateWord(v: Pick<ViewRow, "status">): string {
  return v.status === "archived" ? t("viewRows.list.hidden") : v.status === "draft" ? t("viewRows.list.suggested") : "";
}

/** Where a View a picker offers is, said beside it: its project's name, or Home. */
export const viewWhere = (v: Pick<ViewRow, "project">, projectName: ReadonlyMap<string, string>): string => (v.project ? (projectName.get(v.project) ?? "") : t("viewRows.home"));

/** What a picker says of a View not pinned yet, apart from where it is, so a long project's name never hides it. */
export const viewMark = (v: Pick<ViewRow, "status">): string | undefined => (v.status === "draft" ? t("viewRows.list.suggested") : undefined);

/**
 * The Views a reference may name, of the synced rows given: never a pin (its Deliverable or Wiki doc is named itself) nor
 * one hidden; the sidebar's own first, in its order, then those suggested. `near` puts one place's before the rest.
 */
export function citableViews(rows: readonly Row[], near: string | null, fits: (row: Row) => boolean = () => true): ViewRow[] {
  const at = (v: ViewRow) => (scopeOf(v) === (near ?? null) ? 0 : 2) + (v.status === "pinned" ? 0 : 1);
  return viewsOf(rows.filter(fits))
    .filter((v) => !isPin(v) && v.status !== "archived")
    .sort((a, b) => at(a) - at(b) || byRank(a, b));
}

/** Its kind as the ledger says it, apart from its title. */
export const kindWord = (v: PinKind): string => (isWikiPin(v) ? t("viewRows.row.wikiDoc") : v.deliverable ? t("viewRows.row.deliverable") : t("viewRows.row.view"));

/**
 * A title typed in Rename: one line, trimmed, at most 60 characters, never empty; null for no change. A change is to
 * the words shown: a stored title that differs only by its hidden characters is left as it is.
 */
export function renamedTitle(typed: string, was: string): string | null {
  const t = shownTitle(typed).slice(0, VIEW_TITLE_MOST);
  return t && t !== shownTitle(was) ? t : null;
}

/**
 * What Rename's Save does with the words typed and the icon picked (null for the one it had): a reason to stay open,
 * said under the name; or what it sends (`sidebar_page.update_meta`), null for nothing to send. What the hub refuses
 * in a title (`sidebar_page_title`) is said here, only for words changed (an icon-only change on an old row keeps its
 * title as the hub does), and read as typed, before the emoji selector and joiner drop as hidden characters: `©️`
 * stays an emoji here.
 */
export function renameOf(typed: string, was: string, icon: string | null): { why: string } | { send: { title?: string; icon?: string } | null } {
  if (!shownTitle(typed)) return { why: t("viewRows.row.giveItAName") };
  const title = renamedTitle(typed, was);
  if (title && TITLE_EMOJI.test(typed)) return { why: t("viewRows.row.noEmojiInANamePick") };
  if (!title && !icon) return { send: null };
  return { send: { ...(title ? { title } : {}), ...(icon ? { icon } : {}) } };
}

/**
 * Where a View's own route (`window.pill.route`) lives in the address: the query after the View's slug
 * (`#/view/habits?week=12`). At most `most` keys, each a short word, values one line: anything else is dropped.
 */
export function routeParams(q: URLSearchParams | Record<string, string> | null | undefined, most = 32): Record<string, string> {
  const out: Record<string, string> = {};
  if (!q) return out;
  const entries = q instanceof URLSearchParams ? [...q.entries()] : Object.entries(q);
  for (const [k, v] of entries) {
    if (Object.keys(out).length >= most) break;
    if (!/^[A-Za-z0-9_.-]{1,64}$/.test(k) || typeof v !== "string" || v.length > 512 || /[\r\n]/.test(v)) continue;
    out[k] = v;
  }
  return out;
}

/**
 * The words of an Inbox ask a View raised (`raised.by.kind == "page"`): `via view "<Title>"`, and the View it came
 * from, when it is still there; the title falls back to "a view" for one gone or hidden from this member.
 */
export function pageAttribution(raised: Loose, rows: readonly ViewRow[]): { title: string; view: ViewRow | null; member: string | null } | null {
  const by = raised && typeof raised === "object" ? (raised.by as Loose) : null;
  if (!by || by.kind !== "page") return null;
  const page = s(by.page);
  const view = rows.find((v) => v.id === page) ?? null;
  return { title: view ? titleOf(view) : "", view, member: sn(by.member) };
}

/** `via view "Habits"`, or `via a view` when the View is not known here. */
export const viaWords = (title: string): string => (title ? t("viewRows.row.via", { title }) : t("viewRows.row.viaOne"));

// ---- All views: which rows the sidebar draws, and finding one ----

/** All views' groups, in the order drawn: what the sidebar shows (every pinned row), suggested, hidden. */
export type ViewGroup = "sidebar" | "draft" | "archived";

/** A scope's rows as All views groups them: the pinned ones are the sidebar's own, all of them, in its order (`slotOf`). */
export function groupsOf(rows: readonly ViewRow[], project: string | null): Array<{ group: ViewGroup; rows: ViewRow[] }> {
  const all = allIn(rows, project);
  return [
    { group: "sidebar" as const, rows: all.filter((v) => v.status === "pinned") },
    { group: "draft" as const, rows: all.filter((v) => v.status === "draft") },
    { group: "archived" as const, rows: all.filter((v) => v.status === "archived") },
  ].filter((g) => g.rows.length > 0);
}

export type ViewKind = "view" | "deliverable" | "wiki";
export const kindOf = (v: PinKind): ViewKind => (isWikiPin(v) ? "wiki" : v.deliverable ? "deliverable" : "view");

/** Whether a row answers what was typed (every word somewhere in its title or its address) and the kind picked. */
export function viewMatches(v: Pick<ViewRow, "title" | "slug"> & PinKind, typed: string, kind: ViewKind | "all" = "all"): boolean {
  if (kind !== "all" && kindOf(v) !== kind) return false;
  const words = typed.toLowerCase().split(/\s+/).filter(Boolean);
  const said = `${titleOf(v)} ${v.slug}`.toLowerCase();
  return words.every((w) => said.includes(w));
}

// ---- The data a View shows: its datasets as `sidebar_page.read` tells them ----

export type DataState = "fresh" | "stale" | "refreshing" | "failed" | "never-ran";
const DATA_STATES: readonly DataState[] = ["fresh", "stale", "refreshing", "failed", "never-ran"];

/** One of a View's datasets: how it stands, when it was last filled, and what it waits for. */
export interface ViewDataset {
  name: string;
  state: DataState;
  /** When its data was last filled; 0 for never. */
  at: number;
  /** It waits for its machine to be back. */
  waiting: boolean;
}

/** The datasets in a `sidebar_page.read` answer; none for a View that keeps none, or an answer that is not one. */
export function datasetsOf(answer: unknown): ViewDataset[] {
  const list = answer && typeof answer === "object" ? (answer as { datasets?: unknown }).datasets : null;
  return arr(list)
    .filter((d) => s(d.name))
    .map((d) => {
      const good = d.last_good && typeof d.last_good === "object" ? (d.last_good as Record<string, unknown>) : null;
      const state = s(d.state) as DataState;
      return { name: s(d.name), state: DATA_STATES.includes(state) ? state : "never-ran", at: n(good?.at), waiting: !!sn(d.waiting) };
    });
}

/**
 * The datasets the live version shows. The hub keeps each one a View ever filled, so one that a kept earlier version's
 * actions fill and the live version's do not is left out: nothing refreshes it any more. One no action names stays, as an
 * agent fills it.
 */
export function liveDatasets(sets: readonly ViewDataset[], view: Pick<ViewRow, "actions" | "versions">): ViewDataset[] {
  const live = new Set(view.actions.map((a) => a.dataset));
  const was = new Set(view.versions.flatMap((v) => v.datasets));
  return sets.filter((d) => live.has(d.name) || !was.has(d.name));
}

/**
 * How a View's data stands as one fact, for its bar: the worst of its datasets, and the age of the oldest data shown (a
 * View is as old as its oldest number). Null for a View with no dataset: nothing is said of data it does not keep.
 */
export function dataNow(sets: readonly ViewDataset[]): { state: DataState; at: number } | null {
  if (!sets.length) return null;
  const order: readonly DataState[] = ["failed", "never-ran", "stale", "refreshing", "fresh"];
  const state = order.find((x) => sets.some((d) => d.state === x)) ?? "fresh";
  const filled = sets.map((d) => d.at).filter((at) => at > 0);
  return { state, at: filled.length ? Math.min(...filled) : 0 };
}

/** A data state in the app's words. */
export function dataWord(state: DataState): string {
  return state === "failed" ? t("viewRows.row.refreshFailed") : state === "stale" ? t("viewRows.row.outOfDate") : state === "refreshing" ? t("viewRows.screen.refreshing") : state === "never-ran" ? t("viewRows.row.noDataYet") : t("viewRows.row.upToDate");
}
