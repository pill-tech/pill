// Views and pinned Deliverables on the sidebar (Sidebar Pages S4), as rules the tests can read: which rows a sidebar
// shows and in what order, the cap and the open-item invariant, `All views (N)`, where a row opens, what a reorder
// sends, a View's freshness and the actions that wait for their machine's owner. Pure: no signal, no hub. The record
// keeps the rows (`sidebar_page`, synced in the core collection, manifests only); the screens draw them.
//
// Words: a row is a "View" (an agent's page), a pinned Deliverable or a pinned Wiki doc (a project's doc, on that
// project's sidebar alone, apart from the doc's own prompt pin `Pin to top of Wiki`). The record's own words stay inside: `status`
// `archived` is "Hidden" on screen, `draft` is a suggestion the member has not pinned yet. Spec: wiki
// `architecture/sidebar-pages` (sections 3 and 4).

/** The icons a View's row may wear: the kit's 24 strokes (`sidebar-pages/icons.ts`), the record's allowlist. */
export const VIEW_ICON_DEFAULT = "layout-dashboard";
/** A pinned Deliverable's row icon when its View row names none of its own. */
export const PIN_ICON_DEFAULT = "file-text";
/** A pinned Wiki doc's row icon when its row names none of its own. */
export const WIKI_PIN_ICON_DEFAULT = "book-open";

/** How many rows the sidebar keeps before `All views (N)`: five at desktop and iPad width, three on a phone. */
export const VIEW_CAP_DESK = 5;
export const VIEW_CAP_PHONE = 3;
export const viewCap = (phone: boolean): number => (phone ? VIEW_CAP_PHONE : VIEW_CAP_DESK);

/** The longest title a member gives a View on the sidebar, as the record checks a rename (`SIDEBAR_PAGE_TITLE_MOST`). */
export const VIEW_TITLE_MOST = 60;
/** How long a View has to say it is ready before the host shows its fallback (`READY_MS`, the runtime's own). */
export const VIEW_READY_MS = 5000;

export type ViewStatus = "draft" | "pinned" | "archived";
export type ViewLayout = "reading" | "wide" | "full";

export interface ViewAction {
  name: string;
  interpreter: string;
  target_node: string | null;
  dataset: string | null;
  closure_sha256: string;
  schedule_ms: number | null;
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
}

export interface ViewApproval {
  closure_sha256: string;
  node: string;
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

/** One row of the sidebar as the screens read it: a View, a pinned Deliverable (`deliverable` set) or a pinned Wiki doc (`wiki_page` set). */
export interface ViewRow {
  id: string;
  project: string | null;
  deliverable: string | null;
  wiki_page: string | null;
  slug: string;
  title: string;
  icon: string;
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
  rev: number;
}

type Loose = Record<string, unknown> | null | undefined;
const s = (v: unknown): string => (typeof v === "string" ? v : "");
const n = (v: unknown): number => (typeof v === "number" && Number.isFinite(v) ? v : 0);
const sn = (v: unknown): string | null => (typeof v === "string" && v ? v : null);
const nn = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);
const arr = (v: unknown): Record<string, unknown>[] => (Array.isArray(v) ? (v.filter((x) => x && typeof x === "object") as Record<string, unknown>[]) : []);

/** The datasets a list of actions fills, by name. */
const filledBy = (actions: unknown): string[] => arr(actions).map((a) => s(a.dataset)).filter(Boolean);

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
    })),
    created_by_thread: sn(row.created_by_thread),
    created_at: n(row.created_at),
    updated_at: n(row.updated_at),
    versions: arr(row.versions).map((v) => ({ version: n(v.version), at: n(v.at), by_thread: sn(v.by_thread), note: sn(v.note), reverted_from: nn(v.reverted_from), slots: arr(v.contracts).length > 0, datasets: filledBy(v.actions) })),
    approved: arr(row.approved).map((a) => ({ closure_sha256: s(a.closure_sha256), node: s(a.node) })),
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
    rev: n(row.rev),
  };
}

/** A built-in View's newer version, as the hub says it: read at the View's `version`, from one template version to another. */
export interface StockUpdate {
  page: string;
  version: number;
  from: string;
  to: string;
}

/** What `view_offer.updates` answered; nothing for anything else. */
export function stockUpdatesIn(answer: unknown): StockUpdate[] {
  return arr((answer as Loose)?.updates)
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
  /** `All views (N)`: drawn when some pinned row is past the cap or some row of the scope is hidden or suggested. */
  all: number | null;
}

/**
 * What a sidebar's inline slot draws: its pinned rows up to the cap, the one open now in the cap's last place when it is
 * past the fold (the open item stays in sight), and `All views (N)` (every row of the scope) when anything is left out.
 * Nothing at all when no row is pinned: no heading, no empty list, no `All views` row alone, unless `alwaysAll` or
 * `hiddenAll` and the scope holds hidden or suggested rows.
 *
 * `hiddenAll` (a project's sidebar, whose `…` menu no longer offers Views): with nothing pinned, the scope's hidden or
 * suggested rows stay one press away as `All views (N)` alone, so a hidden View or a dismissed suggestion is never
 * orphaned; with rows pinned it changes nothing.
 *
 * The slot never grows for the open row: it takes the last capped place rather than a row of its own, so opening or
 * leaving a View past the fold keeps the slot the same height and the column below it where it was (the windowed lists
 * set `overflow-anchor: none` and WebKit has no scroll anchoring, so a row added or dropped above would move every row
 * under the pointer, #23868).
 */
export function slotOf(rows: readonly ViewRow[], project: string | null, cap: number, open: string | null, alwaysAll = false, hiddenAll = false): Slot {
  const pinned = pinnedIn(rows, project);
  if (!pinned.length) {
    // Nothing pinned: nothing drawn, unless `alwaysAll` (Home on a desktop or an iPad, Hive #22269) or `hiddenAll` (a
    // project) and the sidebar holds hidden or suggested rows, which then stay one press away as `All views (N)` alone.
    const total = alwaysAll || hiddenAll ? rows.filter((v) => inScope(v, project)).length : 0;
    return { rows: [], all: total > 0 ? total : null };
  }
  const capped = pinned.slice(0, Math.max(0, cap));
  const extra = open && capped.length ? pinned.find((v) => v.id === open && !capped.includes(v)) : undefined;
  const shown = extra ? [...capped.slice(0, -1), extra] : capped;
  const total = rows.filter((v) => inScope(v, project)).length;
  // `All views (N)` when anything is left out, and always with `alwaysAll` (Home on a desktop or an iPad has no other
  // way to its All views, #22269).
  const more = alwaysAll || pinned.length > shown.length || total > pinned.length;
  return { rows: shown, all: more ? total : null };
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
export function draftWord(v: PinKind): "Suggested pin" | "Suggested view" {
  return isPin(v) ? "Suggested pin" : "Suggested view";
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
export const titleOf = (v: Pick<ViewRow, "title"> & PinKind): string => shownTitle(v.title) || (isWikiPin(v) ? "Wiki doc" : v.deliverable ? "Deliverable" : "Untitled view");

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

/** The actions waiting for their machine's owner to say they may run there (`sidebar_page.action_approve`). */
export function pendingActions(v: Pick<ViewRow, "actions" | "approved">): ViewAction[] {
  return v.actions.filter((a) => a.target_node && !v.approved.some((x) => x.closure_sha256 === a.closure_sha256 && x.node === a.target_node));
}

/** The actions that fill a dataset: a View with any has `Refresh`. */
export const refreshable = (v: Pick<ViewRow, "actions">): ViewAction[] => v.actions.filter((a) => !!a.dataset);

/** What a Refresh says when one of its actions waits for its machine to be back and the hub names no words for it. */
export const REFRESH_WAITING = "Will refresh when the machine is back";
export const REFRESH_FAILED = "Some data could not be refreshed. Try again.";
export const REFRESHED = "Refreshed";

/**
 * Runs Refresh: each of a View's actions with a dataset, in turn. Returns what its toast says, or `null` for none:
 * a failure first, then an action that waits for its machine (`{ state: "waiting" }`, the hub's own words), and
 * "Refreshed" only when every action ran. An action waiting for its owner's approval is `asked` (the bar's Needs
 * approval banner says it already), so it toasts nothing of its own.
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
        waiting ||= typeof said === "string" && said.trim() ? said : REFRESH_WAITING;
      }
    } catch (e) {
      if (deps.notApproved(e)) {
        deps.asked(a.name);
        approval = true;
      } else failed = true;
    }
  }
  if (failed) return REFRESH_FAILED;
  if (waiting) return waiting;
  if (approval) return null;
  return REFRESHED;
}

/** How long ago a View was edited, as an All views row says it: `Updated just now`, `Updated 3 min ago`, `Updated yesterday`. */
export function freshnessOf(at: number, now: number): string {
  if (!at) return "";
  const s = Math.max(0, (now - at) / 1000);
  if (s < 60) return "Updated just now";
  if (s < 3600) return `Updated ${Math.round(s / 60)} min ago`;
  if (s < 86_400) return `Updated ${Math.round(s / 3600)} h ago`;
  const d = Math.round(s / 86_400);
  return d === 1 ? "Updated yesterday" : `Updated ${d} days ago`;
}

/** When, in the same words as an All views row's freshness (History, About): `Just now`, `3 min ago`, `Yesterday`, `4 days ago`. */
export function whenWords(at: number, now: number): string {
  const f = freshnessOf(at, now).replace(/^Updated /, "");
  return f ? f.charAt(0).toUpperCase() + f.slice(1) : "";
}

/** A row's state as the `All views` ledger says it: nothing for one on the sidebar, `Hidden`, `Suggested`. */
export function stateWord(v: Pick<ViewRow, "status">): string {
  return v.status === "archived" ? "Hidden" : v.status === "draft" ? "Suggested" : "";
}

/** Its kind as the ledger says it, apart from its title. */
export const kindWord = (v: PinKind): string => (isWikiPin(v) ? "Wiki doc" : v.deliverable ? "Deliverable" : "View");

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
  if (!shownTitle(typed)) return { why: "Give it a name." };
  const title = renamedTitle(typed, was);
  if (title && TITLE_EMOJI.test(typed)) return { why: "No emoji in a name. Pick an icon instead." };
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
export const viaWords = (title: string): string => (title ? `via view “${title}”` : "via a view");

// ---- All views: which rows the sidebar draws, and finding one ----

/** All views' groups, in the order drawn: what the sidebar shows, what is pinned past its fold, suggested, hidden. */
export type ViewGroup = "sidebar" | "more" | "draft" | "archived";

/**
 * A scope's rows as All views groups them. The sidebar draws its first `cap` pinned rows (`slotOf`), so the rest are
 * pinned and yet not in sight: they are told apart here, each still in the sidebar's own order.
 */
export function groupsOf(rows: readonly ViewRow[], project: string | null, cap: number): Array<{ group: ViewGroup; rows: ViewRow[] }> {
  const all = allIn(rows, project);
  const pinned = all.filter((v) => v.status === "pinned");
  return [
    { group: "sidebar" as const, rows: pinned.slice(0, Math.max(0, cap)) },
    { group: "more" as const, rows: pinned.slice(Math.max(0, cap)) },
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
  return state === "failed" ? "Refresh failed" : state === "stale" ? "Out of date" : state === "refreshing" ? "Refreshing" : state === "never-ran" ? "No data yet" : "Up to date";
}
