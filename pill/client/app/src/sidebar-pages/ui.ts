// `window.pill.ui`: the kit's few helpers that need a script. Numbers with a true minus; a virtual table for a long
// ledger (rows of one height, drawn only near the screen, columns by priority); a Kanban board's wiring (drag between
// columns on a desk, one column at a time on a phone, switched by a `.u-seg`; and, for keys, touch and assistive tech,
// `Move to…` on any card: a `[data-kanban-move]` control in it asks the app's own picker, `pill.select`, where to). Then
// Kit 2's layout and interactive helpers, and Kit 3's workbench: a grouped list, tabs, a split button, checks, an agent's
// activity, a patch, and a short time.
//
// `makeUi` (and `makeUi3`, kit 3's part) runs inside the Page's frame (serialized into its bootstrap), so it names nothing outside itself.

export interface Column {
  key: string;
  label: string;
  /** 1 always shows; 2 hides under 720px of table; 3 under 960px. A phone frame shows only 1. */
  prio?: 1 | 2 | 3;
  num?: boolean;
  /** A grid track (`minmax(0, 2fr)`, `96px`). */
  width?: string;
  decimals?: number;
}

export interface VirtualOpts {
  columns: Column[];
  rows: Record<string, unknown>[];
  /** What a cell shows; a string is set as text, never as markup. */
  render?: (row: Record<string, unknown>, col: Column) => string | Node;
  onRow?: (row: Record<string, unknown>, index: number) => void;
  overscan?: number;
  label?: string;
}

export interface VirtualHandle {
  update(rows: Record<string, unknown>[]): void;
  scrollTo(index: number): void;
  /** The rows drawn now, as `[start, end)`. */
  range(): [number, number];
  destroy(): void;
}

export interface KanbanOpts {
  /**
   * A card moved: its `data-id`, the column's `data-col` it went to, and the card it now sits before (or null: the
   * end of the column). Dragging and `Move to…` both say it this way.
   */
  onMove?: (card: string, to: string, before: string | null) => void;
}

export interface KanbanHandle {
  /** Shows one column (a phone shows one at a time). */
  show(col: string): void;
  /**
   * `Move to…` for a card: the app's picker offers every other column; the one chosen is told to `onMove` (the card
   * goes to that column's end). Answers the column chosen, or null when nothing was.
   */
  moveTo(card: string): Promise<string | null>;
  destroy(): void;
}

// Kit 2 (wiki `architecture/built-in-views-foundations-spec` §3): layout and interactive helpers, each
// `pill.ui.<name>(element, options)` answering `{ update, focus, destroy }`. Words are always set as text, never as
// markup; every control is labelled; nothing is drag-only.

/** The handle every Kit 2 helper answers. */
export interface Kit2Handle<O> {
  /** Draws it again with these options over the ones it has. */
  update(opts: Partial<O>): void;
  focus(): void;
  destroy(): void;
}

export interface FilterTab {
  id: string;
  label: string;
  count?: number;
}

export interface FilterBarOpts {
  /** What the search box and the tabs are called, for assistive tech. */
  label: string;
  placeholder?: string;
  query?: string;
  tabs?: FilterTab[];
  /** The tab chosen; the first when left out. */
  active?: string | null;
  /** The live result count, as words (`13 clusters`). */
  count?: string;
  /** A key that puts the search box in focus from anywhere in the View (`/`), shown in the box on a desk. */
  shortcut?: string;
  onChange?: (state: { query: string; tab: string | null }) => void;
}

export interface DataGridOpts {
  columns: (Column & { sub?: string })[];
  rows: Record<string, unknown>[];
  /** Which field keys a row (`id` when left out). */
  key?: string;
  selected?: string | null;
  label: string;
  render?: (row: Record<string, unknown>, col: Column) => string | Node;
  onSelect?: (row: Record<string, unknown>) => void;
  /** What an empty grid says. */
  empty?: string;
}

export interface SplitPaneOpts {
  label: string;
  /** The list pane's share of the width, in percent (40 when left out). */
  size?: number;
  min?: number;
  max?: number;
  /**
   * The detail pane's own width in px instead (an inspector): the list takes the rest, and `min`/`max` and the
   * separator's value are the detail's px (320 to 560 when left out).
   */
  detail?: number;
  /** On a desk, the split fills the frame down to its foot and each pane scrolls on its own. */
  fill?: boolean;
  /**
   * Under this many px of its own width the split shows one pane at a time, as on a phone (a tablet beside the app's
   * sidebar): marked `data-stack`. A phone frame always does.
   */
  stack?: number;
  /** What a phone shows: the list or the detail. */
  show?: "list" | "detail";
  back?: string;
  /**
   * The kit's own Back on a phone (true when left out); false when the detail draws its own bar. A `.u-bar-back` in the
   * detail (kit 3) is its Back, whenever it is drawn: wired here, and the kit's own not shown.
   */
  backButton?: boolean;
  onBack?: () => void;
}

export interface DiffSide {
  label: string;
  text: string;
}

export interface DiffViewerOpts {
  label: string;
  before: DiffSide;
  after: DiffSide;
}

export interface TimelineEvent {
  id: string;
  at: string;
  title: string;
  detail?: string;
  /** Kit 3: what happened, as an icon before its words. */
  icon?: { name: string; tone?: Tone; label: string };
}

export interface TimelineOpts {
  label: string;
  events: TimelineEvent[];
  /** Kit 3: a narrow column of times, for `pill.ui.ago`'s. */
  compact?: boolean;
}

// Kit 3 (wiki `architecture/sidebar-pages/kit-3-workbench`): the workbench's list, tabs, split button and an inspector's
// parts. As Kit 2's: `pill.ui.<name>(element, options)` answering `{ update, focus, destroy }`, words set as text and never
// as markup. An `update` keeps the keyboard where it is; `destroy` lets every listener, timer and feed go.

/** What a hue means. It is never the only thing that says it: an icon, a word or a sign says it too. */
export type Tone = "ok" | "warn" | "fault" | "info" | "merged" | "muted";

export interface GroupedRow {
  id: string;
  title: string;
  icon: { name: string; tone?: Tone; label: string; spin?: boolean };
  /** Its second line: the first gives way when short of room. */
  meta?: (string | { text: string; tone?: Tone })[];
  diff?: { add: number; del: number };
  /** `image`: a `data:` URI alone. */
  avatar?: { name: string; initials?: string; image?: string; icon?: string };
  /** Drawn as {@link Ui3.ago}, and kept current. */
  at?: number | string;
  unread?: boolean;
}

export interface RowGroup {
  id: string;
  label: string;
  /** Its rows' number when left out; `false`: none said. */
  count?: number | false;
  /** True when left out. A fold the person made wins. */
  open?: boolean;
  /** Drawn with no rows too. */
  keep?: boolean;
  rows: GroupedRow[];
}

export interface GroupedListOpts {
  label: string;
  groups: RowGroup[];
  selected?: string | null;
  /** The arrows choose as they walk (a list beside its detail). */
  follow?: boolean;
  empty?: string;
  onSelect?: (id: string) => void;
  onFold?: (group: string, open: boolean) => void;
}

export interface TabsOpts {
  label: string;
  /** At most 5. With no `panel` they are a filter. */
  tabs: { id: string; label: string; count?: number; panel?: Element }[];
  active?: string;
  onChange?: (id: string) => void;
}

/** A menu's line, as `pill.menu` takes it; `"-"` parts two groups. */
export type SplitItem = { id: string; label: string; danger?: boolean; disabled?: boolean; checked?: boolean; hint?: string } | "-";

export interface SplitButtonOpts {
  label: string;
  icon?: string;
  /** The one strong button of a View, and only when it is the next thing to do. */
  kind?: "pri";
  /** Stills the first half alone: the menu may still hold what can be done. */
  disabled?: boolean;
  menuLabel: string;
  items: SplitItem[];
  onPress?: () => void;
  onChoose?: (id: string) => void;
}

export type CheckState = "failed" | "running" | "queued" | "passed" | "cancelled" | "skipped";
export interface Check {
  name: string;
  state: CheckState;
  ms?: number;
  url?: string;
}

export interface ChecksLedgerOpts {
  label: string;
  checks: Check[];
  /** Past this many (8 when left out) the passed and skipped rows fold into one. */
  most?: number;
  /** A row with a `url` is a button only with this. */
  onOpen?: (check: Check) => void;
}

export interface AgentActivityOpts {
  label: string;
  /** Followed by the helper itself; null: the empty state. */
  thread?: string | null;
  /** In place of `Working`. */
  verb?: string;
  /** At most 4. */
  facts?: [string, string][];
  /** What stands where there is no thread; left out, nothing does. With `text` it is one row: `icon` (a quiet clock when left out), the words, the button. */
  empty?: { text?: string; icon?: { name: string; tone?: Tone }; action: string; onStart: () => void };
  /** Offers `Discuss`, with this brief (`pill.discuss`). */
  discuss?: Record<string, unknown>;
}

export interface PatchFile {
  path: string;
  status?: "added" | "removed" | "modified" | "renamed";
  from?: string;
  additions: number;
  deletions: number;
  /** The file's hunks as Git and GitHub give them (`@@ … @@` and its lines); none for a binary, or one too large. */
  patch?: string;
  open?: boolean;
}

export interface PatchViewerOpts {
  label: string;
  files: PatchFile[];
  /** `unified` when left out; `split` is drawn from 880px of its own width. */
  view?: "unified" | "split";
  /** Draws Unified / Split where there is room. */
  switcher?: boolean;
  onView?: (view: "unified" | "split") => void;
}

export interface Ui {
  num(v: number | null | undefined, opts?: { decimals?: number; unit?: string; sign?: boolean }): string;
  windowOf(scrollTop: number, viewH: number, rowH: number, count: number, overscan?: number): { start: number; end: number; top: number; total: number };
  shownColumns(cols: Column[], width: number, phone: boolean): Column[];
  virtualTable(el: Element, opts: VirtualOpts): VirtualHandle;
  kanban(root: Element, opts?: KanbanOpts): KanbanHandle;
  filterBar(el: Element, opts: FilterBarOpts): Kit2Handle<FilterBarOpts>;
  dataGrid(el: Element, opts: DataGridOpts): Kit2Handle<DataGridOpts>;
  splitPane(el: Element, opts: SplitPaneOpts): Kit2Handle<SplitPaneOpts> & { show(which: "list" | "detail"): void };
  diffViewer(el: Element, opts: DiffViewerOpts): Kit2Handle<DiffViewerOpts> & { changes(): number };
  timeline(el: Element, opts: TimelineOpts): Kit2Handle<TimelineOpts>;
}

/** What kit 3 adds to `pill.ui`. */
export interface Ui3 {
  groupedList(el: Element, opts: GroupedListOpts): Kit2Handle<GroupedListOpts>;
  tabs(el: Element, opts: TabsOpts): Kit2Handle<TabsOpts>;
  splitButton(el: Element, opts: SplitButtonOpts): Kit2Handle<SplitButtonOpts>;
  checksLedger(el: Element, opts: ChecksLedgerOpts): Kit2Handle<ChecksLedgerOpts>;
  agentActivity(el: Element, opts: AgentActivityOpts): Kit2Handle<AgentActivityOpts>;
  patchViewer(el: Element, opts: PatchViewerOpts): Kit2Handle<PatchViewerOpts> & { goTo(path: string): void };
  /** A short time since `at` (ms, or a date as text): `now`, `25m`, `3h`, `2d`, `1w`, `1y`; `–` when either is no time. */
  ago(at: number | string, now?: number): string;
}

/** What the kit says itself, where a Page gives no words of its own. */
export interface UiWords {
  moveTo: string;
  clear: string;
  search: string;
  /** Each with the Page's own `label` in it. */
  searchIn: string;
  resize: string;
  empty: string;
  back: string;
  removed: string;
  added: string;
}

/** What Kit 3's helpers say themselves. */
export interface Kit3Words {
  failed: string;
  running: string;
  queued: string;
  passed: string;
  cancelled: string;
  skipped: string;
  noChecks: string;
  working: string;
  waiting: string;
  finished: string;
  stopped: string;
  openThread: string;
  discuss: string;
  unified: string;
  split: string;
  view: string;
  line: string;
  lines: string;
  noPreview: string;
  renamedFrom: string;
}

/** The parts of `window.pill` these helpers ask, each of which an older app may lack. */
interface PillLike {
  menu?(opts: { items: SplitItem[]; anchor?: Element }): Promise<string | null>;
  open?(target: { kind: string; id: string }): Promise<unknown>;
  discuss?(brief: Record<string, unknown>): Promise<unknown>;
  data?: { subscribe?(collection: string, query: Record<string, unknown>, cb: (said: unknown) => void): () => void };
}

/** `words`: the app's own, in its language (`frameWords.ts`); any left out is said in English. */
export function makeUi(words?: Partial<UiWords> | null): Ui {
  const MINUS = "−";
  const W: UiWords = { moveTo: "Move to", clear: "Clear", search: "Search", searchIn: "Search {label}", resize: "Resize {label}", empty: "Nothing here", back: "Back to list", removed: "Removed", added: "Added", ...words };
  // A Page's label in the kit's words, a space where Chinese meets a Latin letter or a digit (as `i18n/spacing.ts` sets
  // it): `搜索 Orders`, `搜索订单`.
  const meets = (a: string, b: string) => {
    const x = Array.from(a).pop() ?? "";
    const y = Array.from(b)[0] ?? "";
    const han = /\p{Script=Han}/u;
    const latin = /[\p{Script=Latin}\p{Nd}]/u;
    return (han.test(x) && latin.test(y)) || (latin.test(x) && han.test(y)) ? `${a} ${b}` : a + b;
  };
  const named = (said: string, label: string) => said.split("{label}").reduce((a, b) => meets(meets(a, label), b));
  const fail = (why: string): never => {
    throw new Error(`pill.ui: ${why}`);
  };

  const num = (v: number | null | undefined, opts: { decimals?: number; unit?: string; sign?: boolean } = {}): string => {
    if (v === null || v === undefined || !Number.isFinite(v)) return "–";
    const d = typeof opts.decimals === "number" ? Math.max(0, Math.min(6, Math.floor(opts.decimals))) : Number.isInteger(v) ? 0 : 2;
    const s = Math.abs(v).toLocaleString("en-US", { minimumFractionDigits: d, maximumFractionDigits: d });
    const zero = s.replace(/[0.,]/g, "") === "";
    const lead = v < 0 && !zero ? MINUS : opts.sign && v > 0 && !zero ? "+" : "";
    return lead + s + (opts.unit ?? "");
  };

  const windowOf = (scrollTop: number, viewH: number, rowH: number, count: number, overscan = 8) => {
    const h = Math.max(1, rowH);
    const total = Math.max(0, count) * h;
    const first = Math.floor(Math.max(0, scrollTop) / h);
    const last = Math.ceil((Math.max(0, scrollTop) + Math.max(0, viewH)) / h);
    const start = Math.max(0, Math.min(count, first - overscan));
    const end = Math.max(start, Math.min(count, last + overscan));
    return { start, end, top: start * h, total };
  };

  const shownColumns = (cols: Column[], width: number, phone: boolean) =>
    cols.filter((c) => {
      const p = c.prio ?? 1;
      if (phone) return p <= 1;
      if (width <= 720) return p <= 1;
      if (width <= 960) return p <= 2;
      return true;
    });

  const virtualTable = (el: Element, opts: VirtualOpts): VirtualHandle => {
    if (!el || !opts || !Array.isArray(opts.columns) || !opts.columns.length) fail("virtualTable(element, { columns, rows })");
    const host = el as HTMLElement;
    const doc = host.ownerDocument;
    const win = doc.defaultView as Window & typeof globalThis;
    let rows = Array.isArray(opts.rows) ? opts.rows : [];
    let drawn: [number, number] = [0, 0];
    let drawnH = 0;
    /** The row `scrollTo` is on its way to, for as long as nobody else has moved the page. */
    let goal: number | null = null;
    let cols: Column[] = [];
    host.classList.add("u-vt");
    host.setAttribute("role", "table");
    if (opts.label) host.setAttribute("aria-label", opts.label);
    host.textContent = "";
    const head = doc.createElement("div");
    head.className = "u-vt-head";
    head.setAttribute("role", "row");
    const body = doc.createElement("div");
    body.className = "u-vt-body";
    body.setAttribute("role", "rowgroup");
    host.append(head, body);
    const rowH = () => {
      const v = parseFloat(win.getComputedStyle(host).getPropertyValue("--u-row"));
      return Number.isFinite(v) && v > 0 ? v : 36;
    };
    const phone = () => doc.documentElement.getAttribute("data-frame") === "phone";
    const track = () => cols.map((c) => c.width ?? (c.num ? "minmax(64px, auto)" : "minmax(0, 1fr)")).join(" ");
    const cell = (row: Record<string, unknown>, c: Column) => {
      const d = doc.createElement("div");
      d.className = c.num ? "u-vt-cell u-num" : "u-vt-cell";
      d.setAttribute("role", "cell");
      const v = opts.render ? opts.render(row, c) : row[c.key];
      if (v && typeof v === "object" && "nodeType" in (v as object)) d.append(v as Node);
      else d.textContent = c.num && typeof v === "number" ? num(v, { decimals: c.decimals }) : v === null || v === undefined ? "" : String(v);
      return d;
    };
    const drawHead = () => {
      head.textContent = "";
      head.style.gridTemplateColumns = track();
      for (const c of cols) {
        const d = doc.createElement("div");
        d.className = c.num ? "u-vt-cell u-num" : "u-vt-cell";
        d.setAttribute("role", "columnheader");
        d.textContent = c.label;
        head.append(d);
      }
    };
    let frame = 0;
    const draw = () => {
      frame = 0;
      const next = shownColumns(opts.columns, host.clientWidth || 1024, phone());
      if (next.map((c) => c.key).join("\u0000") !== cols.map((c) => c.key).join("\u0000")) {
        cols = next;
        drawHead();
        drawn = [0, 0];
        body.textContent = "";
      }
      const h = rowH();
      const top = host.getBoundingClientRect().top + head.offsetHeight;
      const w = windowOf(-top, win.innerHeight, h, rows.length, opts.overscan ?? 8);
      body.style.height = `${w.total}px`;
      if (w.start === drawn[0] && w.end === drawn[1] && h === drawnH && body.childElementCount === w.end - w.start) return arrived();
      body.textContent = "";
      for (let i = w.start; i < w.end; i++) {
        const row = rows[i]!;
        const r = doc.createElement("div");
        r.className = "u-vt-row";
        r.setAttribute("role", "row");
        r.setAttribute("aria-rowindex", String(i + 2));
        r.style.top = `${i * h}px`;
        r.style.height = `${h}px`;
        r.style.gridTemplateColumns = track();
        for (const c of cols) r.append(cell(row, c));
        if (opts.onRow) {
          r.tabIndex = 0;
          r.addEventListener("click", () => opts.onRow!(row, i));
          r.addEventListener("keydown", (e) => {
            if ((e as KeyboardEvent).key === "Enter") opts.onRow!(row, i);
          });
        }
        body.append(r);
      }
      drawn = [w.start, w.end];
      drawnH = h;
      // Under a finger a row that holds a control is taller, and one with a switch taller still (kit.css, [data-held]).
      // Said from the first one drawn and kept, so the rows' one height does not come and go as they scroll; the row at
      // the top stays there.
      const was = host.getAttribute("data-held");
      const holds = was === "seg" ? was : body.querySelectorAll(".u-seg").length ? "seg" : body.querySelectorAll(".u-btn, .u-input, .u-select").length ? "" : was;
      if (holds === null || holds === was) return arrived();
      host.setAttribute("data-held", holds);
      const now = rowH();
      if (now === h) return arrived();
      body.style.height = `${rows.length * now}px`;
      // At once, whatever `scroll-behavior` the Page sets: the rows have moved already. It ends a scroll under way, so one
      // of `scrollTo`'s is set off again, to where its row is now.
      if (top < 0) win.scrollBy({ top: (-top / h) * (now - h), behavior: "instant" });
      if (goal !== null) go(goal);
      draw();
    };
    /** How far the page is from where `scrollTo` puts a row: under the head, or as near as the page's end lets it. */
    const off = (index: number) => {
      const by = host.getBoundingClientRect().top + Math.max(0, Math.min(rows.length - 1, index)) * rowH();
      const left = doc.documentElement.scrollHeight - win.innerHeight - win.scrollY;
      return left >= 0 ? Math.min(by, left) : by;
    };
    const go = (index: number) => {
      const by = host.getBoundingClientRect().top + Math.max(0, Math.min(rows.length - 1, index)) * rowH();
      win.scrollTo({ top: win.scrollY + by });
    };
    const arrived = () => {
      if (goal !== null && Math.abs(off(goal)) <= 2) goal = null;
    };
    const letGo = () => {
      goal = null;
    };
    // A hand's, and the app's as it puts the page back where it was left (frame.ts `restore`).
    const HANDS = ["wheel", "touchstart", "pointerdown", "keydown", "pill-restore"];
    // Heard first, on the way down: a Page that calls `scrollTo` from its own key or press sets the goal after this.
    for (const t of HANDS) win.addEventListener(t, letGo, { capture: true, passive: true });
    const soon = () => {
      if (!frame) frame = win.requestAnimationFrame(draw);
    };
    win.addEventListener("scroll", soon, { passive: true });
    win.addEventListener("resize", soon);
    const ro = win.ResizeObserver ? new win.ResizeObserver(soon) : null;
    if (ro) ro.observe(host);
    host.setAttribute("aria-rowcount", String(rows.length + 1));
    draw();
    return {
      update(next) {
        rows = Array.isArray(next) ? next : [];
        host.setAttribute("aria-rowcount", String(rows.length + 1));
        drawn = [0, 0];
        draw();
      },
      scrollTo(index) {
        // Kept until it is there, or a hand moves the page: rows grown on the way (above) would leave it short.
        goal = host.getAttribute("data-held") === "seg" || Math.abs(off(index)) <= 2 ? null : index;
        go(index);
      },
      range: () => [drawn[0], drawn[1]],
      destroy() {
        win.removeEventListener("scroll", soon);
        win.removeEventListener("resize", soon);
        for (const t of HANDS) win.removeEventListener(t, letGo, { capture: true });
        if (ro) ro.disconnect();
        if (frame) win.cancelAnimationFrame(frame);
        host.removeAttribute("data-held");
        host.textContent = "";
      },
    };
  };

  const kanban = (root: Element, opts: KanbanOpts = {}): KanbanHandle => {
    const host = root as HTMLElement;
    const cols = () => Array.from(host.querySelectorAll<HTMLElement>(".u-kcol"));
    const segs = () => Array.from(host.querySelectorAll<HTMLElement>(".u-kanban-seg [data-col]"));
    const cardsOf = () => Array.from(host.querySelectorAll<HTMLElement>(".u-kcard[data-id]"));
    const show = (col: string) => {
      for (const c of cols()) c.setAttribute("data-active", String(c.getAttribute("data-col") === col));
      for (const b of segs()) b.setAttribute("aria-pressed", String(b.getAttribute("data-col") === col));
    };
    const first = cols()[0];
    if (first && !cols().some((c) => c.getAttribute("data-active") === "true")) show(first.getAttribute("data-col") || "");
    // What a column is called: its switcher button's words, its `data-label`, its header, else its `data-col`.
    const nameOf = (col: HTMLElement) => {
      const id = col.getAttribute("data-col") || "";
      const seg = segs().find((b) => b.getAttribute("data-col") === id);
      const head = Array.from(col.children).find((c) => c.tagName === "HEADER");
      const text = (seg && seg.textContent) || col.getAttribute("data-label") || (head && head.textContent) || id;
      return text.replace(/\s+/g, " ").trim().slice(0, 200) || id;
    };
    // The app's picker, looked up when asked: `window.pill` is made after this helper.
    const pick = (o: { title: string; options: { id: string; label: string }[] }): Promise<unknown> => {
      const view = host.ownerDocument && host.ownerDocument.defaultView;
      const p = view && (view as unknown as { pill?: { select?: (o: unknown) => Promise<unknown> } }).pill;
      if (!p || typeof p.select !== "function") return Promise.reject(new Error("pill.ui: Move to needs pill.select"));
      return Promise.resolve(p.select(o));
    };
    const chosen = (v: unknown): string | null => {
      const one = Array.isArray(v) ? v[0] : v;
      if (typeof one === "string") return one;
      if (one && typeof one === "object" && typeof (one as { id?: unknown }).id === "string") return (one as { id: string }).id;
      return null;
    };
    const moveTo = (cardId: string): Promise<string | null> => {
      const card = cardsOf().find((c) => c.getAttribute("data-id") === cardId);
      if (!card) return Promise.reject(new Error(`pill.ui: no card with data-id "${String(cardId)}"`));
      const from = card.closest(".u-kcol") as HTMLElement | null;
      const here = from ? from.getAttribute("data-col") : null;
      const options = cols()
        .filter((c) => c.getAttribute("data-col") && c.getAttribute("data-col") !== here)
        .map((c) => ({ id: c.getAttribute("data-col") || "", label: nameOf(c) }));
      if (!options.length) return Promise.resolve(null);
      return pick({ title: W.moveTo, options }).then((v) => {
        const to = chosen(v);
        if (!to || !options.some((o) => o.id === to)) return null;
        if (opts.onMove) opts.onMove(cardId, to, null);
        return to;
      });
    };
    const moveOf = (e: Event) => {
      const t = e.target as Element | null;
      const ctl = t && t.closest ? (t.closest("[data-kanban-move]") as HTMLElement | null) : null;
      const card = ctl && ctl.closest ? (ctl.closest(".u-kcard[data-id]") as HTMLElement | null) : null;
      return ctl && card && host.contains(card) ? { ctl, id: card.getAttribute("data-id") || "" } : null;
    };
    // A failed pick (no picker, the person closed it) moves nothing; it is not the Page's error to see.
    const ask = (id: string) => void moveTo(id).catch(() => null);
    const onClick = (e: Event) => {
      const mv = moveOf(e);
      if (mv) {
        e.preventDefault();
        ask(mv.id);
        return;
      }
      const b = (e.target as Element).closest?.(".u-kanban-seg [data-col]");
      if (b) show(b.getAttribute("data-col") || "");
    };
    // A <button> turns Enter and Space into a click itself; any other control is given the keys here.
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Enter" && e.key !== " " && e.key !== "Spacebar") return;
      const mv = moveOf(e);
      if (!mv || mv.ctl.tagName === "BUTTON") return;
      e.preventDefault();
      ask(mv.id);
    };
    for (const c of host.querySelectorAll<HTMLElement>("[data-kanban-move]")) {
      if (c.tagName === "BUTTON") continue;
      if (!c.hasAttribute("role")) c.setAttribute("role", "button");
      if (!c.hasAttribute("tabindex")) c.setAttribute("tabindex", "0");
    }
    let dragging: HTMLElement | null = null;
    const colOf = (e: Event) => (e.target as Element).closest?.(".u-kcol") as HTMLElement | null;
    const clear = () => cols().forEach((c) => c.removeAttribute("data-drop"));
    const onStart = (e: DragEvent) => {
      const card = (e.target as Element).closest?.(".u-kcard[data-id]") as HTMLElement | null;
      if (!card) return;
      dragging = card;
      card.setAttribute("data-dragging", "true");
      if (e.dataTransfer) e.dataTransfer.effectAllowed = "move";
    };
    const onOver = (e: DragEvent) => {
      const col = colOf(e);
      if (!dragging || !col) return;
      e.preventDefault();
      clear();
      col.setAttribute("data-drop", "true");
    };
    const onDrop = (e: DragEvent) => {
      const col = colOf(e);
      const card = dragging;
      clear();
      // Read, then let go: a card drawn anew by the move ends its drag on a node no longer in the board, whose
      // `dragend` never reaches `host` (and a lift called off sends none), so this drag never stays the board's.
      if (card) card.removeAttribute("data-dragging");
      dragging = null;
      if (!card || !col) return;
      e.preventDefault();
      const cards = Array.from(col.querySelectorAll<HTMLElement>(".u-kcard[data-id]")).filter((c) => c !== card);
      const before = cards.find((c) => c.getBoundingClientRect().top + c.getBoundingClientRect().height / 2 > e.clientY) ?? null;
      if (opts.onMove) opts.onMove(card.getAttribute("data-id") || "", col.getAttribute("data-col") || "", before ? before.getAttribute("data-id") : null);
    };
    const onEnd = () => {
      if (dragging) dragging.removeAttribute("data-dragging");
      dragging = null;
      clear();
    };
    // Under a finger or a pen, and where a browser starts no drag of its own: a card drags on its pointer. A mouse or a
    // trackpad after 10px; a finger once held still 350ms (a quick move still scrolls), the card drawn as lifted from
    // then on. The column under the pointer is marked as a drag's is, and the release moves the card there, as a drop
    // does. A drag the browser does start ends this one at once; Escape lets it go. Held near a side of a board wider
    // than its frame, the card scrolls the board that way (`roll`), so a column out of sight can be reached.
    const doc = host.ownerDocument;
    const view = doc ? doc.defaultView : null;
    type Roll = { box: HTMLElement; snaps: boolean; x: number; y: number; free: boolean; last: number; carry: number; frame: number; snap: string | null };
    let press: { id: number; card: HTMLElement; x: number; y: number; touch: boolean; held: boolean; on: boolean; hold: ReturnType<typeof setTimeout> | 0; roll: Roll | null } | null = null;
    const colAt = (x: number, y: number) => {
      const hit = doc && typeof doc.elementFromPoint === "function" ? doc.elementFromPoint(x, y) : null;
      const col = hit && hit.closest ? (hit.closest(".u-kcol") as HTMLElement | null) : null;
      if (col) return host.contains(col) ? col : null;
      // The gap between two columns is a column's too: a board scrolling under a still pointer carries every gap past it,
      // and a card let go over one would go nowhere.
      if (!hit || !host.contains(hit)) return null;
      const by = (c: HTMLElement) => {
        const b = c.getBoundingClientRect();
        return y >= b.top && y <= b.bottom && x > b.left - 8 && x < b.right + 8;
      };
      return cols().find(by) ?? null;
    };
    // Asked first, written only where it changes: this runs on every frame a board scrolls.
    const mark = (x: number, y: number) => {
      const col = colAt(x, y);
      for (const c of cols()) {
        if (c === col) {
          if (!c.hasAttribute("data-drop")) c.setAttribute("data-drop", "true");
        } else if (c.hasAttribute("data-drop")) c.removeAttribute("data-drop");
      }
    };
    /** What scrolls the columns sideways: the board, or what the Page wraps it in; null where they all fit. */
    const rollOf = (card: HTMLElement): Roll | null => {
      if (!view || typeof view.requestAnimationFrame !== "function" || typeof view.getComputedStyle !== "function") return null;
      const col = card.closest(".u-kcol");
      for (let box = col ? col.parentElement : null; box && box !== doc.body; box = box.parentElement) {
        if (box.scrollWidth <= box.clientWidth + 1) continue;
        const css = view.getComputedStyle(box);
        if (!/auto|scroll/.test(css.overflowX)) continue;
        return { box, snaps: (css.scrollSnapType || "none") !== "none", x: 0, y: 0, free: false, last: 0, carry: 0, frame: 0, snap: null };
      }
      return null;
    };
    // How fast the board scrolls, in px a second: 0 away from its sides, faster the nearer one is; below 0 is leftwards.
    // Left and right as the screen has them, which is how `scrollBy` counts in either writing direction.
    const pull = (r: Roll, from: number): number => {
      const b = r.box.getBoundingClientRect();
      const left = Math.max(0, b.left);
      const right = view && view.innerWidth ? Math.min(view.innerWidth, b.right) : b.right;
      const zone = Math.min(64, (right - left) / 4);
      const intoLeft = left + zone - r.x;
      const intoRight = r.x - (right - zone);
      const deep = Math.max(intoLeft, intoRight);
      if (!(deep > 0)) {
        r.free = true;
        return 0;
      }
      const way = intoRight > intoLeft ? 1 : -1;
      // A card picked up beside a side scrolls nothing until it is carried towards it, or away and back.
      if (!r.free && (r.x - from) * way < 8) return 0;
      const near = Math.min(1, deep / zone);
      return way * (60 + 1040 * near * near);
    };
    const onFrame = (now: number) => {
      const p = press;
      const r = p && p.on ? p.roll : null;
      if (!p || !r || !view) return;
      r.frame = 0;
      const speed = pull(r, p.x);
      let going = speed !== 0;
      if (going) {
        r.carry += (speed * (r.last ? Math.min(50, now - r.last) : 16)) / 1000;
        r.last = now;
        const px = Math.trunc(r.carry);
        r.carry -= px;
        if (px) {
          // A board that snaps to its columns would lurch from one to the next: not while it scrolls here.
          if (r.snap === null) {
            r.snap = r.box.style.scrollSnapType || "";
            r.box.style.scrollSnapType = "none";
          }
          const was = r.box.scrollLeft;
          r.box.scrollBy({ left: px, behavior: "instant" });
          // Unmoved: at its end.
          going = r.box.scrollLeft !== was;
          if (going) mark(r.x, r.y);
        }
      }
      if (going) r.frame = view.requestAnimationFrame(onFrame);
      else r.last = r.carry = 0;
    };
    // Its snapping back, a board settles on its nearest column, and that may put the one the card went to out of sight.
    // So that one is brought whole into view first, and the board settles there.
    const reveal = (r: Roll, col: HTMLElement) => {
      const b = r.box.getBoundingClientRect();
      const c = col.getBoundingClientRect();
      const left = c.left - b.left;
      const right = c.right - b.right;
      const px = left > 0 && right > 0 ? Math.min(left, right) : left < 0 && right < 0 ? Math.max(left, right) : 0;
      if (px) r.box.scrollBy({ left: px, behavior: "instant" });
    };
    const eatClick = (e: Event) => {
      e.preventDefault();
      e.stopPropagation();
    };
    const letGo = () => {
      const p = press;
      press = null;
      if (!p) return;
      if (p.hold) clearTimeout(p.hold);
      doc.removeEventListener("pointermove", onPMove as EventListener, true);
      doc.removeEventListener("pointerup", onPUp as EventListener, true);
      doc.removeEventListener("pointercancel", onPCancel as EventListener, true);
      doc.removeEventListener("dragstart", letGo, true);
      doc.removeEventListener("keydown", onPKey as EventListener, true);
      doc.removeEventListener("contextmenu", onPCtx, true);
      if (view && typeof view.removeEventListener === "function") view.removeEventListener("blur", letGo);
      if (p.roll && p.roll.frame && view) view.cancelAnimationFrame(p.roll.frame);
      if (p.roll && p.roll.snap !== null) p.roll.box.style.scrollSnapType = p.roll.snap;
      p.card.removeAttribute("data-press");
      p.card.removeAttribute("data-dragging");
      if (p.on) clear();
    };
    const onPDown = (e: PointerEvent) => {
      if (press || dragging || e.button !== 0 || e.isPrimary === false) return;
      const t = e.target as Element | null;
      if (!t || !t.closest || t.closest("[data-kanban-move], button, a, input, textarea, select, [contenteditable]")) return;
      const card = t.closest(".u-kcard[data-id]") as HTMLElement | null;
      if (!card || !host.contains(card)) return;
      const touch = e.pointerType === "touch";
      press = { id: e.pointerId, card, x: e.clientX, y: e.clientY, touch, held: !touch, on: false, hold: 0, roll: null };
      // A card is `draggable`, and iPadOS and Android start a drag of their own on a long hold of one: it would end this
      // one, and it scrolls no board. So the card is not theirs to drag for this press (kit.css), nor its words theirs to
      // select. A mouse keeps the browser's drag, but for one on a touch device (an iPad's trackpad).
      if (e.pointerType !== "mouse" || doc.documentElement.getAttribute("data-pointer") === "coarse") card.setAttribute("data-press", "true");
      if (touch) {
        const p = press;
        p.hold = setTimeout(() => {
          p.held = true;
          p.card.setAttribute("data-dragging", "true");
        }, 350);
      }
      doc.addEventListener("pointermove", onPMove as EventListener, true);
      doc.addEventListener("pointerup", onPUp as EventListener, true);
      doc.addEventListener("pointercancel", onPCancel as EventListener, true);
      doc.addEventListener("dragstart", letGo, true);
      doc.addEventListener("keydown", onPKey as EventListener, true);
      doc.addEventListener("contextmenu", onPCtx, true);
      // The frame losing the window (a menu, another app) takes the release with it: nothing drags on.
      if (view && typeof view.addEventListener === "function") view.addEventListener("blur", letGo);
    };
    const onPMove = (e: PointerEvent) => {
      const p = press;
      if (!p || e.pointerId !== p.id) return;
      // A mouse whose release was lost (outside the frame): nothing drags, and the next click moves nothing.
      if (!p.touch && e.buttons === 0) return void letGo();
      const far = Math.hypot(e.clientX - p.x, e.clientY - p.y);
      if (!p.on) {
        // A finger that moves before its hold is a scroll; a press that wobbles is still a click.
        if (!p.held) return void (far > 8 && letGo());
        if (e.pointerType !== "touch" && far < 10) return;
        p.on = true;
        p.roll = rollOf(p.card);
        p.card.setAttribute("data-dragging", "true");
        // No words selected along the way (a finger's long hold may have begun a selection).
        const sel = view && typeof view.getSelection === "function" ? view.getSelection() : null;
        if (sel) sel.removeAllRanges();
        try {
          p.card.setPointerCapture(e.pointerId);
        } catch {
          // The document's listeners still hear it.
        }
      }
      e.preventDefault();
      mark(e.clientX, e.clientY);
      const r = p.roll;
      if (!r || !view) return;
      r.x = e.clientX;
      r.y = e.clientY;
      if (!r.frame) r.frame = view.requestAnimationFrame(onFrame);
    };
    const onPUp = (e: PointerEvent) => {
      const p = press;
      if (!p || e.pointerId !== p.id) return;
      const on = p.on;
      const col = on ? colAt(e.clientX, e.clientY) : null;
      if (col && p.roll && p.roll.snaps && p.roll.snap !== null) reveal(p.roll, col);
      letGo();
      if (!on) return;
      // Its release is no click on the card or on what it ended over.
      doc.addEventListener("click", eatClick, { capture: true, once: true });
      setTimeout(() => doc.removeEventListener("click", eatClick, true), 0);
      if (!col || !opts.onMove) return;
      const cards = Array.from(col.querySelectorAll<HTMLElement>(".u-kcard[data-id]")).filter((c) => c !== p.card);
      const before = cards.find((c) => c.getBoundingClientRect().top + c.getBoundingClientRect().height / 2 > e.clientY) ?? null;
      opts.onMove(p.card.getAttribute("data-id") || "", col.getAttribute("data-col") || "", before ? before.getAttribute("data-id") : null);
    };
    // Only the press's own pointer taken away lets it go.
    const onPCancel = (e: PointerEvent) => {
      if (press && e.pointerId === press.id) letGo();
    };
    // A finger held, or a card lifted: the OS's long-press menu never opens over it (it would take the pointer away).
    const onPCtx = (e: Event) => {
      if (press && (press.on || (press.touch && press.held))) e.preventDefault();
    };
    const onPKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || !press || !press.on) return;
      e.preventDefault();
      letGo();
    };
    // Held, a finger's moves drag the card, never the board under it: refused as a pan from its first touch (a browser
    // settles whether it may as the touch starts).
    const onTStart = () => {};
    const onTMove = (e: TouchEvent) => {
      if (press && press.held && e.cancelable) e.preventDefault();
    };
    host.addEventListener("click", onClick);
    host.addEventListener("keydown", onKey as EventListener);
    host.addEventListener("dragstart", onStart as EventListener);
    host.addEventListener("dragover", onOver as EventListener);
    host.addEventListener("drop", onDrop as EventListener);
    host.addEventListener("dragend", onEnd);
    host.addEventListener("pointerdown", onPDown as EventListener);
    host.addEventListener("touchstart", onTStart, { passive: false });
    host.addEventListener("touchmove", onTMove as EventListener, { passive: false });
    for (const c of host.querySelectorAll<HTMLElement>(".u-kcard[data-id]")) c.draggable = true;
    return {
      show,
      moveTo,
      destroy() {
        host.removeEventListener("click", onClick);
        host.removeEventListener("keydown", onKey as EventListener);
        host.removeEventListener("dragstart", onStart as EventListener);
        host.removeEventListener("dragover", onOver as EventListener);
        host.removeEventListener("drop", onDrop as EventListener);
        host.removeEventListener("dragend", onEnd);
        host.removeEventListener("pointerdown", onPDown as EventListener);
        host.removeEventListener("touchstart", onTStart);
        host.removeEventListener("touchmove", onTMove as EventListener);
        letGo();
      },
    };
  };

  // ---------------------------------------------------------------------------------------------- Kit 2
  /** An element of `doc`, its class and its words (always text). */
  const make = (doc: Document, tag: string, cls?: string, text?: string): HTMLElement => {
    const e = doc.createElement(tag);
    if (cls) e.className = cls;
    if (text !== undefined) e.textContent = text;
    return e;
  };
  const docOf = (el: Element, what: string): Document => {
    if (!el || !el.ownerDocument) fail(`${what}(element, options) needs an element`);
    return el.ownerDocument;
  };
  const focusOn = (e: Element | null | undefined) => {
    if (e && typeof (e as HTMLElement).focus === "function") (e as HTMLElement).focus();
  };
  const keyOf = (e: Event) => String((e as KeyboardEvent).key || "");
  const closestOf = (e: Event, sel: string) => {
    const t = e.target as Element | null;
    return t && typeof t.closest === "function" ? (t.closest(sel) as HTMLElement | null) : null;
  };
  /** Moves the one tab stop of a set of items (roving tabindex) by a key; answers the item moved to, or null. */
  const rove = (items: HTMLElement[], at: number, key: string, prev: string, next: string): HTMLElement | null => {
    if (!items.length) return null;
    let to = -1;
    if (key === next) to = Math.min(items.length - 1, at + 1);
    else if (key === prev) to = Math.max(0, at - 1);
    else if (key === "Home") to = 0;
    else if (key === "End") to = items.length - 1;
    if (to < 0) return null;
    items.forEach((it, i) => (it.tabIndex = i === to ? 0 : -1));
    return items[to]!;
  };

  const filterBar = (el: Element, first: FilterBarOpts): Kit2Handle<FilterBarOpts> => {
    const doc = docOf(el, "filterBar");
    if (!first || typeof first.label !== "string" || !first.label) fail("filterBar(element, { label }) needs a label");
    let o: FilterBarOpts = { ...first };
    let query = typeof o.query === "string" ? o.query : "";
    let tab: string | null = o.active ?? (o.tabs && o.tabs[0] ? o.tabs[0].id : null);
    const host = el as HTMLElement;
    host.classList.add("u-filterbar");
    host.setAttribute("role", "search");
    host.textContent = "";
    const field = make(doc, "label", "u-filterbar-q");
    const icon = make(doc, "pill-icon");
    icon.setAttribute("name", "search");
    icon.setAttribute("aria-hidden", "true");
    const input = make(doc, "input", "u-input") as HTMLInputElement;
    input.setAttribute("type", "search");
    input.setAttribute("data-pill-transient", "");
    field.append(icon, input);
    const cap = make(doc, "kbd", "u-filterbar-kbd");
    cap.setAttribute("aria-hidden", "true");
    field.append(cap);
    const tabs = make(doc, "div", "u-filterbar-tabs");
    tabs.setAttribute("role", "tablist");
    const count = make(doc, "output", "u-filterbar-count");
    count.setAttribute("aria-live", "polite");
    const clear = make(doc, "button", "u-btn quiet u-filterbar-clear", W.clear);
    clear.setAttribute("type", "button");
    host.append(field, tabs, count, clear);
    const tabEls = () => tabs.children ? (Array.from(tabs.children) as HTMLElement[]) : [];
    const tell = () => {
      if (o.onChange) o.onChange({ query, tab });
    };
    const draw = () => {
      input.setAttribute("aria-label", named(W.searchIn, o.label));
      input.setAttribute("placeholder", o.placeholder || W.search);
      cap.textContent = o.shortcut || "";
      if (o.shortcut) {
        cap.removeAttribute("hidden");
        input.setAttribute("aria-keyshortcuts", o.shortcut);
      } else {
        cap.setAttribute("hidden", "");
        input.removeAttribute("aria-keyshortcuts");
      }
      if ((input as { value?: string }).value !== query) (input as { value: string }).value = query;
      tabs.setAttribute("aria-label", o.label);
      tabs.textContent = "";
      for (const t of o.tabs || []) {
        const b = make(doc, "button", "u-filterbar-tab");
        b.setAttribute("type", "button");
        b.setAttribute("role", "tab");
        b.setAttribute("data-tab", t.id);
        const on = t.id === tab;
        b.setAttribute("aria-selected", String(on));
        b.tabIndex = on ? 0 : -1;
        b.append(make(doc, "span", "u-filterbar-tl", t.label));
        if (typeof t.count === "number") b.append(make(doc, "span", "u-num", num(t.count)));
        tabs.append(b);
      }
      count.textContent = o.count || "";
      if (query) clear.removeAttribute("hidden");
      else clear.setAttribute("hidden", "");
    };
    const onInput = () => {
      query = String((input as { value?: string }).value ?? "");
      if (query) clear.removeAttribute("hidden");
      else clear.setAttribute("hidden", "");
      tell();
    };
    const onTabs = (e: Event) => {
      const b = closestOf(e, "[data-tab]");
      if (!b) return;
      tab = b.getAttribute("data-tab");
      draw();
      focusOn(tabEls().find((x) => x.getAttribute("data-tab") === tab));
      tell();
    };
    const onTabKey = (e: Event) => {
      const items = tabEls();
      const at = items.findIndex((x) => x.tabIndex === 0);
      const to = rove(items, at, keyOf(e), "ArrowLeft", "ArrowRight");
      if (!to) return;
      e.preventDefault();
      focusOn(to);
    };
    const onClear = () => {
      query = "";
      draw();
      focusOn(input);
      tell();
    };
    // The shortcut, from anywhere in the View but a field: the search box takes it.
    const onDocKey = (e: Event) => {
      if (!o.shortcut || keyOf(e) !== o.shortcut) return;
      const t = e.target as Element | null;
      if (t && typeof t.closest === "function" && t.closest("input, textarea, select, [contenteditable]")) return;
      e.preventDefault();
      focusOn(input);
    };
    doc.addEventListener("keydown", onDocKey);
    input.addEventListener("input", onInput);
    tabs.addEventListener("click", onTabs);
    tabs.addEventListener("keydown", onTabKey);
    clear.addEventListener("click", onClear);
    draw();
    return {
      update(next) {
        o = { ...o, ...next };
        if (typeof next.query === "string") query = next.query;
        if (next.active !== undefined) tab = next.active;
        if (tab !== null && !(o.tabs || []).some((t) => t.id === tab)) tab = o.tabs && o.tabs[0] ? o.tabs[0].id : null;
        draw();
      },
      focus: () => focusOn(input),
      destroy() {
        doc.removeEventListener("keydown", onDocKey);
        input.removeEventListener("input", onInput);
        tabs.removeEventListener("click", onTabs);
        tabs.removeEventListener("keydown", onTabKey);
        clear.removeEventListener("click", onClear);
        host.textContent = "";
      },
    };
  };

  const dataGrid = (el: Element, first: DataGridOpts): Kit2Handle<DataGridOpts> => {
    const doc = docOf(el, "dataGrid");
    if (!first || !Array.isArray(first.columns) || !first.columns.length || !first.label) fail("dataGrid(element, { columns, rows, label })");
    let o: DataGridOpts = { ...first };
    const host = el as HTMLElement;
    host.classList.add("u-dgrid-wrap");
    host.textContent = "";
    const table = make(doc, "table", "u-table u-dgrid");
    table.setAttribute("role", "grid");
    const head = make(doc, "thead");
    const body = make(doc, "tbody");
    table.append(head, body);
    host.append(table);
    const k = () => o.key || "id";
    const rowEls = () => (body.children ? (Array.from(body.children) as HTMLElement[]) : []).filter((r) => r.hasAttribute("data-key"));
    const cellOf = (row: Record<string, unknown>, c: Column & { sub?: string }) => {
      const td = make(doc, "td", c.num ? "u-num" : undefined);
      td.setAttribute("role", "gridcell");
      td.setAttribute("data-prio", String(c.prio ?? 1));
      td.setAttribute("data-col", c.key);
      const v = o.render ? o.render(row, c) : row[c.key];
      if (v && typeof v === "object" && "nodeType" in (v as object)) td.append(v as Node);
      else if (c.sub && row[c.sub] !== undefined && row[c.sub] !== null) {
        td.classList.add("u-dgrid-two");
        td.append(make(doc, "span", "u-dgrid-t", v === null || v === undefined ? "" : String(v)), make(doc, "span", "u-dgrid-s", String(row[c.sub])));
      } else td.textContent = c.num && typeof v === "number" ? num(v, { decimals: c.decimals }) : v === null || v === undefined ? "" : String(v);
      return td;
    };
    const draw = () => {
      table.setAttribute("aria-label", o.label);
      table.setAttribute("aria-rowcount", String((o.rows || []).length + 1));
      head.textContent = "";
      const hr = make(doc, "tr");
      // A column with a plain width (`88px`, `9ch`) holds it; with any, the table lays out fixed and the rest share
      // what is left, so a long cell is cut short with an ellipsis instead of pushing the table past its pane.
      const sized = (c: Column) => typeof c.width === "string" && /^\d+(?:\.\d+)?(?:px|ch|em|rem|%)$/.test(c.width);
      if (o.columns.some(sized)) table.style.setProperty("table-layout", "fixed");
      else table.style.setProperty("table-layout", "auto");
      for (const c of o.columns) {
        const th = make(doc, "th", c.num ? "u-num" : undefined, c.label);
        th.setAttribute("scope", "col");
        th.setAttribute("data-prio", String(c.prio ?? 1));
        th.setAttribute("data-col", c.key);
        if (sized(c)) th.style.setProperty("width", c.width!);
        hr.append(th);
      }
      head.append(hr);
      body.textContent = "";
      const rows = Array.isArray(o.rows) ? o.rows : [];
      if (!rows.length) {
        const tr = make(doc, "tr", "u-dgrid-empty");
        const td = make(doc, "td", undefined, o.empty || W.empty);
        td.setAttribute("colspan", String(o.columns.length));
        tr.append(td);
        body.append(tr);
        return;
      }
      const sel = o.selected ?? null;
      const hasSel = rows.some((r) => String(r[k()]) === sel);
      rows.forEach((row, i) => {
        const id = String(row[k()]);
        const tr = make(doc, "tr");
        tr.setAttribute("data-key", id);
        tr.setAttribute("aria-rowindex", String(i + 2));
        const on = id === sel;
        tr.setAttribute("aria-selected", String(on));
        tr.tabIndex = on || (!hasSel && i === 0) ? 0 : -1;
        for (const c of o.columns) tr.append(cellOf(row, c));
        body.append(tr);
      });
    };
    const choose = (tr: HTMLElement) => {
      const id = tr.getAttribute("data-key");
      const row = (o.rows || []).find((r) => String(r[k()]) === id);
      if (!row) return;
      o = { ...o, selected: id };
      for (const r of rowEls()) {
        const on = r === tr;
        r.setAttribute("aria-selected", String(on));
        r.tabIndex = on ? 0 : -1;
      }
      if (o.onSelect) o.onSelect(row);
    };
    const onClick = (e: Event) => {
      const tr = closestOf(e, "[data-key]");
      if (tr) choose(tr);
    };
    const onKey = (e: Event) => {
      const key = keyOf(e);
      const items = rowEls();
      const here = closestOf(e, "[data-key]");
      if ((key === "Enter" || key === " ") && here) {
        e.preventDefault();
        choose(here);
        return;
      }
      const at = here ? items.indexOf(here) : items.findIndex((x) => x.tabIndex === 0);
      const to = rove(items, at, key, "ArrowUp", "ArrowDown");
      if (!to) return;
      e.preventDefault();
      focusOn(to);
    };
    body.addEventListener("click", onClick);
    body.addEventListener("keydown", onKey);
    draw();
    return {
      update(next) {
        o = { ...o, ...next };
        draw();
      },
      focus: () => focusOn(rowEls().find((r) => r.tabIndex === 0) || rowEls()[0]),
      destroy() {
        body.removeEventListener("click", onClick);
        body.removeEventListener("keydown", onKey);
        host.textContent = "";
      },
    };
  };

  const splitPane = (el: Element, first: SplitPaneOpts): Kit2Handle<SplitPaneOpts> & { show(which: "list" | "detail"): void } => {
    const doc = docOf(el, "splitPane");
    if (!first || !first.label) fail("splitPane(element, { label })");
    const host = el as HTMLElement;
    const kids = host.children ? (Array.from(host.children) as HTMLElement[]) : [];
    const list = kids.find((c) => c.classList.contains("u-split-list"));
    const detail = kids.find((c) => c.classList.contains("u-split-detail"));
    if (!list || !detail) fail("splitPane needs a .u-split-list and a .u-split-detail inside it");
    let o: SplitPaneOpts = { ...first };
    // A fixed inspector measures its own px; else the list's share in percent.
    const fixed = () => typeof o.detail === "number" && o.detail > 0;
    const lo = () => o.min ?? (fixed() ? 320 : 24);
    const hi = () => o.max ?? (fixed() ? 560 : 64);
    const clamp = (v: number) => Math.max(lo(), Math.min(hi(), Math.round(v)));
    let size = clamp(fixed() ? (o.detail as number) : typeof o.size === "number" ? o.size : 40);
    host.classList.add("u-split");
    const sep = make(doc, "div", "u-split-sep");
    sep.setAttribute("role", "separator");
    sep.setAttribute("aria-orientation", "vertical");
    sep.tabIndex = 0;
    const back = make(doc, "button", "u-btn quiet u-split-back");
    back.setAttribute("type", "button");
    if (o.backButton === false) host.append(list!, sep, detail!);
    else host.append(list!, sep, back, detail!);
    let listScroll = 0;
    const win = doc.defaultView;
    const phone = () => doc.documentElement.getAttribute("data-frame") === "phone";
    // A detail that is one wrapper of the Page's own, padded, is given what that leaves short of the pane's 24px alone
    // (kit.css, --_lead). A wrapper with a tone or an edge is a card, which stands clear of the seam itself; a row or a
    // control pads its own words. With anything beside it, words of no element too, the pane's 24px stand.
    const pads = () => {
      const bare = Array.from(detail!.childNodes ?? []).some((n) => n.nodeType === 3 && !!n.textContent?.trim());
      const w = detail!.children?.length === 1 && !bare ? detail!.children[0] : null;
      const cs = w && win && typeof win.getComputedStyle === "function" ? win.getComputedStyle(w) : null;
      const pad = cs ? parseFloat(cs.paddingInlineStart) || 0 : 0;
      const own = !!w && !!cs && pad > 0 && /^(transparent|rgba\(.*, 0\))$/.test(cs.backgroundColor) && !(parseFloat(cs.borderInlineStartWidth) > 0) && !w.matches("a, button, .u-row, .u-chip");
      if (own) detail!.style.setProperty("--_lead", `${Math.max(0, 24 - pad)}px`);
      else detail!.style.removeProperty?.("--_lead");
    };
    // Filling the frame: the split runs from where it starts to the frame's foot; each pane scrolls on its own.
    const fit = () => {
      const width = host.getBoundingClientRect().width;
      const stacked = phone() || (typeof o.stack === "number" && width > 0 && width < o.stack);
      if (stacked) host.setAttribute("data-stack", "");
      else host.removeAttribute("data-stack");
      pads();
      if (!o.fill || !win || stacked) {
        host.style.removeProperty?.("height");
        return;
      }
      const top = host.getBoundingClientRect().top + (win.scrollY || 0);
      host.style.setProperty("height", `${Math.max(240, Math.floor(win.innerHeight - top))}px`);
    };
    /** The kit's Back is for a detail with none of its own (`.u-bar-back`), which may come, or go, after the pane is drawn. */
    const ownBack = () => {
      if (detail!.querySelectorAll(".u-bar-back").length) back.setAttribute("hidden", "");
      else back.removeAttribute("hidden");
    };
    const draw = () => {
      host.setAttribute("data-show", o.show || "list");
      if (fixed()) {
        host.setAttribute("data-detail", "");
        host.style.setProperty("--u-split-detail", `${size}px`);
      } else {
        host.removeAttribute("data-detail");
        host.style.setProperty("--u-split", `${size}%`);
      }
      if (o.fill) host.setAttribute("data-fill", "");
      else host.removeAttribute("data-fill");
      sep.setAttribute("aria-label", named(W.resize, o.label));
      if (list!.id) sep.setAttribute("aria-controls", list!.id);
      else sep.removeAttribute("aria-controls");
      sep.setAttribute("aria-valuemin", String(lo()));
      sep.setAttribute("aria-valuemax", String(hi()));
      sep.setAttribute("aria-valuenow", String(size));
      back.textContent = o.back || W.back;
      ownBack();
    };
    const setSize = (v: number) => {
      size = clamp(v);
      draw();
    };
    const show = (which: "list" | "detail") => {
      if (which === "detail" && win) listScroll = win.scrollY || 0;
      o = { ...o, show: which };
      draw();
      if (win && typeof win.scrollTo === "function") win.scrollTo({ top: which === "list" ? listScroll : 0 });
    };
    // A fixed inspector grows as the separator moves left; a share grows as it moves right.
    const onKey = (e: Event) => {
      const key = keyOf(e);
      const unit = fixed() ? 16 : 4;
      const step = key === "ArrowLeft" ? -unit : key === "ArrowRight" ? unit : 0;
      if (step) setSize(size + (fixed() ? -step : step));
      else if (key === "Home") setSize(lo());
      else if (key === "End") setSize(hi());
      else return;
      e.preventDefault();
    };
    let drag: { id: number; left: number; right: number; width: number } | null = null;
    const onDown = (e: Event) => {
      const p = e as PointerEvent;
      const r = host.getBoundingClientRect();
      drag = { id: p.pointerId, left: r.left, right: r.left + (r.width || 1), width: r.width || 1 };
      try {
        sep.setPointerCapture(p.pointerId);
      } catch {
        // The moves still reach the separator.
      }
      e.preventDefault();
    };
    const onMove = (e: Event) => {
      const p = e as PointerEvent;
      if (!drag || p.pointerId !== drag.id) return;
      setSize(fixed() ? drag.right - p.clientX : ((p.clientX - drag.left) / drag.width) * 100);
    };
    const onUp = () => {
      drag = null;
    };
    const onBack = () => {
      show("list");
      if (o.onBack) o.onBack();
      // The row it came from: a list's own bar may hold tabs, whose chosen one says the same of itself.
      const chosen = Array.from(list!.querySelectorAll('[aria-selected="true"]')) as HTMLElement[];
      focusOn(chosen.find((c) => c.getAttribute("role") !== "tab") ?? chosen[0]);
    };
    // Heard on the pane, so a bar drawn anew with each row keeps its Back.
    const onOwnBack = (e: Event) => {
      if (closestOf(e, ".u-bar-back")) onBack();
    };
    sep.addEventListener("keydown", onKey);
    sep.addEventListener("pointerdown", onDown);
    sep.addEventListener("pointermove", onMove);
    sep.addEventListener("pointerup", onUp);
    sep.addEventListener("pointercancel", onUp);
    back.addEventListener("click", onBack);
    detail!.addEventListener("click", onOwnBack);
    if (win && typeof win.addEventListener === "function") win.addEventListener("resize", fit);
    // Its own width changing (a side panel opening, the pane resized) stacks or splits it as the window's does.
    const RO = (win as (Window & { ResizeObserver?: typeof ResizeObserver }) | null)?.ResizeObserver;
    // A frame later, here and in the diff: redrawn inside the observer's own call, WebKit reports an error to the Page.
    let frame = 0;
    const later = () => {
      if (!frame)
        frame = win!.requestAnimationFrame(() => {
          frame = 0;
          fit();
        });
    };
    const watch = typeof RO === "function" ? new RO(later) : null;
    watch?.observe(host);
    // What the detail shows is drawn again as another row is chosen.
    const MO = (win as (Window & { MutationObserver?: typeof MutationObserver }) | null)?.MutationObserver;
    // A Back of its own is as a rule in a bar of the detail's, not right under it.
    const backs = typeof MO === "function" ? new MO(ownBack) : null;
    backs?.observe(detail!, { childList: true, subtree: true });
    const redrawn = typeof MO === "function" ? new MO(pads) : null;
    redrawn?.observe(detail!, { childList: true });
    draw();
    fit();
    return {
      show,
      update(next) {
        o = { ...o, ...next };
        if (typeof next.detail === "number" || typeof next.size === "number") size = clamp(fixed() ? (o.detail as number) : (o.size as number));
        draw();
        fit();
      },
      focus: () => focusOn(sep),
      destroy() {
        sep.removeEventListener("keydown", onKey);
        sep.removeEventListener("pointerdown", onDown);
        sep.removeEventListener("pointermove", onMove);
        sep.removeEventListener("pointerup", onUp);
        sep.removeEventListener("pointercancel", onUp);
        back.removeEventListener("click", onBack);
        detail!.removeEventListener("click", onOwnBack);
        if (win && typeof win.removeEventListener === "function") win.removeEventListener("resize", fit);
        if (frame) win!.cancelAnimationFrame(frame);
        watch?.disconnect();
        backs?.disconnect();
        redrawn?.disconnect();
        detail!.style.removeProperty?.("--_lead");
        sep.remove();
        back.remove();
        host.classList.remove("u-split");
        // Left as it was found: none of the pane's own marks or sizes stay on its element.
        for (const a of ["data-show", "data-detail", "data-fill", "data-stack"]) host.removeAttribute(a);
        for (const p of ["--u-split", "--u-split-detail", "height"]) host.style.removeProperty?.(p);
      },
    };
  };

  /** Two texts compared line by line (the longest common run kept): each line same, removed or added, in order; a
   *  removal before the addition that replaces it, so the two pair up as one changed row. */
  const diffLines = (a: string[], b: string[]) => {
    const n = a.length;
    const m = b.length;
    const t: number[][] = [];
    for (let i = 0; i <= n; i++) t.push(new Array(m + 1).fill(0));
    for (let i = n - 1; i >= 0; i--) for (let j = m - 1; j >= 0; j--) t[i]![j] = a[i] === b[j] ? t[i + 1]![j + 1]! + 1 : Math.max(t[i + 1]![j]!, t[i]![j + 1]!);
    const out: { kind: "same" | "del" | "add"; text: string }[] = [];
    let i = 0;
    let j = 0;
    while (i < n || j < m) {
      if (i < n && j < m && a[i] === b[j]) {
        out.push({ kind: "same", text: a[i]! });
        i++;
        j++;
      } else if (j < m && (i >= n || t[i]![j + 1]! > t[i + 1]![j]!)) out.push({ kind: "add", text: b[j++]! });
      else out.push({ kind: "del", text: a[i++]! });
    }
    return out;
  };

  const diffViewer = (el: Element, first: DiffViewerOpts): Kit2Handle<DiffViewerOpts> & { changes(): number } => {
    const doc = docOf(el, "diffViewer");
    if (!first || !first.before || !first.after || !first.label) fail("diffViewer(element, { label, before, after })");
    let o: DiffViewerOpts = { ...first };
    const host = el as HTMLElement;
    host.classList.add("u-diff");
    host.setAttribute("role", "group");
    let hunks = 0;
    const lines = (s: string) => String(s ?? "").replace(/\r\n?/g, "\n").replace(/\n$/, "").split("\n").slice(0, 400);
    const side = (kind: "del" | "add" | "same", text: string | null, which: "a" | "b") => {
      const c = make(doc, "div", `u-diff-${which}`);
      if (text === null) {
        c.setAttribute("data-blank", "");
        return c;
      }
      // A gutter sign to scan by (−, +, ·), and the change said in words for assistive tech.
      const g = make(doc, "span", "u-diff-g", kind === "del" ? "\u2212" : kind === "add" ? "+" : "\u00b7");
      g.setAttribute("aria-hidden", "true");
      c.append(g);
      if (kind !== "same") c.append(make(doc, "span", "u-sr", kind === "del" ? W.removed : W.added));
      c.append(make(doc, "span", "u-diff-line", text));
      return c;
    };
    const draw = () => {
      host.setAttribute("aria-label", o.label);
      host.textContent = "";
      const ops = diffLines(lines(o.before.text), lines(o.after.text));
      const headRow = make(doc, "div", "u-diff-head");
      headRow.append(make(doc, "span", "u-diff-a", o.before.label), make(doc, "span", "u-diff-b", o.after.label));
      host.append(headRow);
      hunks = 0;
      let k = 0;
      while (k < ops.length) {
        const op = ops[k]!;
        if (op.kind === "same") {
          const row = make(doc, "div", "u-diff-row");
          row.setAttribute("data-kind", "same");
          row.append(side("same", op.text, "a"), side("same", op.text, "b"));
          k++;
          host.append(row);
        } else {
          // A run of removed lines and the run added in their place: each removed line beside the added one in its
          // place, as changed rows; what one run has more of stands alone.
          const dels: string[] = [];
          const adds: string[] = [];
          while (k < ops.length && ops[k]!.kind === "del") dels.push(ops[k++]!.text);
          while (k < ops.length && ops[k]!.kind === "add") adds.push(ops[k++]!.text);
          for (let i = 0; i < Math.max(dels.length, adds.length); i++) {
            const del = i < dels.length ? dels[i]! : null;
            const add = i < adds.length ? adds[i]! : null;
            const r = make(doc, "div", "u-diff-row");
            r.setAttribute("data-kind", del !== null && add !== null ? "change" : del !== null ? "del" : "add");
            r.setAttribute("data-hunk", String(hunks++));
            r.tabIndex = -1;
            r.append(side("del", del, "a"), side("add", add, "b"));
            host.append(r);
          }
        }
      }
      host.setAttribute("data-changes", String(hunks));
    };
    // Up and Down step from change to change.
    const onKey = (e: Event) => {
      const key = keyOf(e);
      if (key !== "ArrowDown" && key !== "ArrowUp") return;
      const all = (host.children ? (Array.from(host.children) as HTMLElement[]) : []).filter((r) => r.hasAttribute("data-hunk"));
      if (!all.length) return;
      const here = closestOf(e, "[data-hunk]");
      const at = here ? all.indexOf(here) : -1;
      const to = all[key === "ArrowDown" ? Math.min(all.length - 1, at + 1) : Math.max(0, at - 1)];
      e.preventDefault();
      focusOn(to);
    };
    host.addEventListener("keydown", onKey);
    draw();
    return {
      changes: () => hunks,
      update(next) {
        o = { ...o, ...next };
        draw();
      },
      focus: () => focusOn((host.children ? (Array.from(host.children) as HTMLElement[]) : []).find((r) => r.hasAttribute("data-hunk"))),
      destroy() {
        host.removeEventListener("keydown", onKey);
        host.textContent = "";
      },
    };
  };

  const timeline = (el: Element, first: TimelineOpts): Kit2Handle<TimelineOpts> => {
    const doc = docOf(el, "timeline");
    if (!first || !first.label || !Array.isArray(first.events)) fail("timeline(element, { label, events })");
    let o: TimelineOpts = { ...first };
    const host = el as HTMLElement;
    host.textContent = "";
    const list = make(doc, "ol", "u-timeline");
    host.append(list);
    const draw = () => {
      list.setAttribute("aria-label", o.label);
      if (o.compact) list.setAttribute("data-compact", "");
      else list.removeAttribute("data-compact");
      list.textContent = "";
      for (const ev of o.events || []) {
        const li = make(doc, "li", "u-tl-ev");
        li.setAttribute("data-id", String(ev.id));
        const at = make(doc, "time", "u-tl-at u-num", String(ev.at));
        const words = make(doc, "div", "u-tl-w");
        const title = make(doc, "span", "u-tl-t", ev.icon ? undefined : String(ev.title));
        if (ev.icon) {
          const i = make(doc, "pill-icon");
          i.setAttribute("name", ev.icon.name);
          if (ev.icon.tone) i.setAttribute("data-tone", ev.icon.tone);
          i.setAttribute("label", ev.icon.label);
          title.append(i, String(ev.title));
        }
        words.append(title);
        if (ev.detail) words.append(make(doc, "span", "u-tl-d", String(ev.detail)));
        li.append(at, words);
        list.append(li);
      }
    };
    draw();
    return {
      update(next) {
        o = { ...o, ...next };
        draw();
      },
      focus: () => focusOn(list.children ? (list.children[0] as HTMLElement | undefined) : undefined),
      destroy() {
        host.textContent = "";
      },
    };
  };

  return Object.freeze({ num, windowOf, shownColumns, virtualTable, kanban, filterBar, dataGrid, splitPane, diffViewer, timeline });
}

/**
 * Kit 3's helpers, over kit 2's (`base`). Apart from them so that only a View made for kit 3 is sent them (frame.ts): they
 * are as much script again, and a phone reads it all as the View opens. Runs inside the frame as `makeUi` does, so it too
 * names nothing outside itself.
 */
export function makeUi3(base: Ui, words?: Partial<UiWords & Kit3Words> | null): Ui3 {
  const MINUS = "−";
  const { num, windowOf } = base;
  const EMPTY = words?.empty ?? "Nothing here";
  const fail = (why: string): never => {
    throw new Error(`pill.ui: ${why}`);
  };
  /** An element of `doc`, its class and its words (always text). */
  const make = (doc: Document, tag: string, cls?: string, text?: string): HTMLElement => {
    const e = doc.createElement(tag);
    if (cls) e.className = cls;
    if (text !== undefined) e.textContent = text;
    return e;
  };
  const focusOn = (e: Element | null | undefined) => {
    if (e && typeof (e as HTMLElement).focus === "function") (e as HTMLElement).focus();
  };
  const keyOf = (e: Event) => String((e as KeyboardEvent).key || "");
  const closestOf = (e: Event, sel: string) => {
    const t = e.target as Element | null;
    return t && typeof t.closest === "function" ? (t.closest(sel) as HTMLElement | null) : null;
  };
  /** The kit's own words for these. */
  const K: Kit3Words = {
    failed: "Failed", running: "Running", queued: "Queued", passed: "Passed", cancelled: "Cancelled", skipped: "Skipped", noChecks: "No checks",
    working: "Working", waiting: "Waiting", finished: "Finished", stopped: "Stopped", openThread: "Open thread", discuss: "Discuss",
    unified: "Unified", split: "Split", view: "View", line: "Line", lines: "lines", noPreview: "No preview", renamedFrom: "Renamed from",
    ...words,
  };
  /** Options every one of these needs, refused in the words the publish check refuses them in (sidebar_page_smoke.rs). */
  const needs = (el: Element, o: { label?: unknown } | null | undefined, name: string, list?: string): Document => {
    if (!el || !o || typeof o.label !== "string" || !o.label || (list && !Array.isArray((o as Record<string, unknown>)[list]))) fail(`${name}(element, { label${list ? `, ${list}` : ""} })`);
    return el.ownerDocument;
  };
  /** For the ids one element names another by, unlike any other's on the page. */
  let named3 = 0;
  const idFor = () => `u-k3-${++named3}`;
  const iconOf = (doc: Document, name: string, tone?: string | null, size?: number | null, label?: string) => {
    const i = make(doc, "pill-icon");
    i.setAttribute("name", name);
    if (tone) i.setAttribute("data-tone", tone);
    if (size) i.setAttribute("size", String(size));
    if (label) i.setAttribute("label", label);
    return i;
  };
  const flag = (e: Element, name: string, on: boolean) => (on ? e.setAttribute(name, "") : e.removeAttribute(name));
  /** Sets words only when they are others: a live region says each change, and an unchanged one is none. */
  const say = (e: Element, text: string) => {
    if (e.textContent !== text) e.textContent = text;
  };
  const rtlAt = (e: Element) => e.ownerDocument.defaultView?.getComputedStyle(e).direction === "rtl";
  const ago = (at: unknown, now: unknown = Date.now()): string => {
    const t = typeof at === "number" ? at : Date.parse(at as string);
    if (!Number.isFinite(t) || typeof now !== "number" || !Number.isFinite(now)) return "–";
    const s = Math.max(0, (now - t) / 1000);
    const said = (per: number, unit: string) => `${Math.floor(s / per)}${unit}`;
    return s < 60 ? "now" : s < 3600 ? said(60, "m") : s < 86400 ? said(3600, "h") : s < 604800 ? said(86400, "d") : s < 31536000 ? said(604800, "w") : said(31536000, "y");
  };
  /** How long something took, or has run: `41s`, `4m 12s`, `1h 02m`. */
  const lasted = (ms: number): string => {
    const s = Math.max(0, Math.floor(ms / 1000));
    const two = (n: number) => String(n).padStart(2, "0");
    return s < 60 ? `${s}s` : s < 3600 ? `${Math.floor(s / 60)}m ${two(s % 60)}s` : `${Math.floor(s / 3600)}h ${two(Math.floor((s % 3600) / 60))}m`;
  };
  const diffstat = (doc: Document, add: number, del: number) => {
    const d = make(doc, "span", "u-diffstat");
    const a = make(doc, "span", "u-add", `+${num(add)}`);
    const b = make(doc, "span", "u-del", `${MINUS}${num(del)}`);
    flag(a, "data-zero", !add);
    flag(b, "data-zero", !del);
    d.append(a, b);
    return d;
  };
  /** Counts and facts on a line, a mid-dot between them. */
  const dotted = (doc: Document, parts: Node[]) => parts.flatMap((p, i) => (i ? [make(doc, "span", "u-sep"), p] : [p]));
  /**
   * Makes `parent` hold exactly `nodes`, in order, moving as few as it can: one that stays put keeps the keyboard, the
   * scroll and what a reader was at.
   */
  const place = (parent: Element, nodes: Element[]) => {
    const want = new Set(nodes);
    for (const c of Array.from(parent.childNodes)) if (!want.has(c as Element)) c.remove();
    nodes.forEach((n, i) => {
      if (parent.childNodes[i] !== n) parent.insertBefore(n, parent.childNodes[i] ?? null);
    });
  };
  /**
   * Runs `draw`, then puts the keyboard back if drawing took it from inside `host`: on what had it, or, that being gone, on
   * what `next` names. A node moved loses the focus as one removed does; one folded away loses it a moment later, when the
   * browser next draws.
   */
  const keepingFocus = (host: Element, draw: () => void, next?: () => Element | null | undefined) => {
    const doc = host.ownerDocument;
    const had = doc.activeElement as HTMLElement | null;
    const inside = !!had && had !== host && host.contains(had);
    draw();
    if (!inside) return;
    const shut = had.closest("[hidden]");
    const away = !host.contains(had) || (!!shut && host.contains(shut));
    if (!away && doc.activeElement === had) return;
    const to = !away ? had : (next?.() as HTMLElement | null | undefined);
    to?.focus({ preventScroll: true });
  };
  /** `window.pill`, looked up when it is used: it is made after these helpers. */
  const pillOf = (doc: Document) => (doc.defaultView as unknown as { pill?: PillLike } | null)?.pill;
  /** A call to the app whose refusal is no error of the Page's (a person closed it, an older app has it not). */
  const quietly = (call: () => unknown) => {
    try {
      Promise.resolve(call()).catch(() => null);
    } catch {
      /* the same, said at once */
    }
  };

  const groupedList = (el: Element, first: GroupedListOpts): Kit2Handle<GroupedListOpts> => {
    const doc = needs(el, first, "groupedList", "groups");
    const win = doc.defaultView as Window & typeof globalThis;
    const host = el as HTMLElement;
    /** Past this many rows only those near the screen are drawn. */
    const DRAWN_MOST = 300;
    type Row = { el: HTMLElement; time: HTMLElement | null; said: string; row: GroupedRow };
    type Group = { id: string; h: HTMLElement; label: HTMLElement; n: HTMLElement; b: HTMLElement; g: RowGroup; list: GroupedRow[]; open: boolean; keys: string[] };
    /** A place the arrows stop at: a group's heading (`i` -1), or its row. */
    type Stop = { g: Group; i: number; key: string };
    let o: GroupedListOpts = { ...first };
    let sel: string | null = o.selected ?? null;
    /** The one Tab stop, by its key: `g:<group>` or `r:<row>`. */
    let at: string | null = null;
    /** Where that was among the stops, for the keyboard to stay near when it goes. */
    let atIndex = 0;
    /** Whether anyone has been in the list: until then the Tab stop is the row chosen. */
    let entered = false;
    let shown: Group[] = [];
    let long = false;
    /** A row's height in a long list, read once a paint. */
    let tall = 44;
    let frame = 0;
    let telling: ReturnType<typeof setTimeout> | null = null;
    const groups = new Map<string, Group>();
    const rows = new Map<string, Row>();
    /** The folds the person made, by group: they win over what the Page says. */
    const folds = new Map<string, boolean>();
    const none = make(doc, "p", "u-empty");

    const headOf = (g: RowGroup): Group => {
      const h = make(doc, "div", "u-group-h");
      h.setAttribute("role", "treeitem");
      h.setAttribute("aria-level", "1");
      h.setAttribute("data-group", g.id);
      const t = make(doc, "div", "u-group-t");
      const label = make(doc, "span", "u-clip");
      const n = make(doc, "span", "u-group-n");
      t.append(iconOf(doc, "chevron-down", null, 14), label, n);
      h.append(t);
      const b = make(doc, "div", "u-group-b");
      b.setAttribute("role", "group");
      b.id = idFor();
      h.setAttribute("aria-owns", b.id);
      return { id: g.id, h, label, n, b, g, list: [], open: true, keys: [] };
    };
    const faceOf = (a: NonNullable<GroupedRow["avatar"]>) => {
      const v = make(doc, "span", "u-avatar");
      const name = String(a.name ?? "");
      v.title = name;
      if (typeof a.image === "string" && /^data:image\//i.test(a.image)) {
        const img = make(doc, "img") as HTMLImageElement;
        img.alt = "";
        img.src = a.image;
        v.append(img);
      } else if (a.icon) v.append(iconOf(doc, a.icon));
      else {
        const two = a.initials || name.split(/[\s._-]+/).map((w) => Array.from(w)[0] ?? "").join("");
        const letters = make(doc, "span", undefined, Array.from(two).slice(0, 2).join("").toUpperCase());
        letters.setAttribute("aria-hidden", "true");
        v.append(letters);
      }
      v.append(make(doc, "span", "u-sr", name));
      return v;
    };
    /** Writes a row's words into its element, which stays: the keyboard may be on it. */
    const write = (r: Row, row: GroupedRow) => {
      r.row = row;
      const said = JSON.stringify(row);
      if (said === r.said) return;
      r.said = said;
      const i = iconOf(doc, row.icon?.name ?? "", row.icon?.tone, null, row.icon?.label);
      flag(i, "data-spin", !!row.icon?.spin);
      const end = make(doc, "span", "u-wrow-e");
      if (row.avatar) end.append(faceOf(row.avatar));
      r.time = null;
      if (row.at !== undefined && row.at !== null) {
        r.time = make(doc, "time", "u-ago", ago(row.at));
        end.append(r.time);
      }
      const parts: Node[] = [];
      for (const m of row.meta ?? []) {
        const w = typeof m === "string" ? { text: m, tone: undefined } : m;
        if (!w || !w.text) continue;
        const x = make(doc, "span", parts.length ? "u-tone" : "u-tone u-clip", String(w.text));
        if (w.tone) x.setAttribute("data-tone", w.tone);
        parts.push(x);
      }
      if (row.diff) parts.push(diffstat(doc, row.diff.add, row.diff.del));
      flag(r.el, "data-unread", !!row.unread);
      const title = make(doc, "span", "u-wrow-t", String(row.title ?? ""));
      // It is on one line: whole where it is pointed at.
      title.title = title.textContent!;
      r.el.replaceChildren(i, title, end);
      if (parts.length) {
        const m = make(doc, "span", "u-wrow-m");
        m.append(...dotted(doc, parts));
        r.el.append(m);
      }
    };
    const rowOf = (g: Group, i: number): HTMLElement => {
      const key = g.keys[i]!;
      const row = g.list[i]!;
      let r = rows.get(key);
      if (!r) {
        const d = make(doc, "div", "u-wrow");
        d.setAttribute("role", "treeitem");
        d.setAttribute("aria-level", "2");
        r = { el: d, time: null, said: "", row };
        rows.set(key, r);
      }
      r.el.setAttribute("data-key", row.id);
      r.el.setAttribute("data-at", key);
      r.el.setAttribute("aria-selected", String(row.id === sel));
      r.el.tabIndex = key === at ? 0 : -1;
      if (long) {
        // Those not drawn are counted all the same.
        r.el.setAttribute("aria-setsize", String(g.keys.length));
        r.el.setAttribute("aria-posinset", String(i + 1));
        r.el.style.setProperty("top", `${i * tall}px`);
      } else if (r.el.hasAttribute("aria-setsize")) {
        r.el.removeAttribute("aria-setsize");
        r.el.removeAttribute("aria-posinset");
        r.el.removeAttribute("style");
      }
      write(r, row);
      return r.el;
    };
    const rowH = () => {
      const v = parseFloat(win.getComputedStyle(host).getPropertyValue("--_wrow"));
      return Number.isFinite(v) && v > 0 ? v : 44;
    };
    /** What scrolls the list: the pane's body, or the page where one pane shows at a time. */
    const scroller = (): Element | null => {
      for (let p = host.parentElement; p && p !== doc.body && p !== doc.documentElement; p = p.parentElement) if (/auto|scroll/.test(win.getComputedStyle(p).overflowY)) return p;
      return null;
    };
    const viewOf = (box: Element | null) => {
      const r = box?.getBoundingClientRect();
      return { top: Math.max(0, r ? r.top : 0), bottom: Math.min(win.innerHeight, r ? r.bottom : win.innerHeight) };
    };
    /** Draws a group's rows: all of them, or, in a long list, those near the screen and the one the keyboard is on. */
    const fill = (g: Group, view: { top: number; bottom: number } | null) => {
      if (!view) {
        g.b.removeAttribute("style");
        place(g.b, g.keys.map((_, i) => rowOf(g, i)));
        return;
      }
      g.b.style.setProperty("height", `${g.keys.length * tall + 8}px`);
      if (!g.open) return g.b.replaceChildren();
      const w = windowOf(view.top - g.b.getBoundingClientRect().top, view.bottom - view.top, tall, g.keys.length);
      const want: number[] = [];
      const kept = g.keys.findIndex((k) => k === at);
      if (kept >= 0 && kept < w.start) want.push(kept);
      for (let i = w.start; i < w.end; i++) want.push(i);
      if (kept >= w.end) want.push(kept);
      place(g.b, want.map((i) => rowOf(g, i)));
    };
    const paint = () => {
      frame = 0;
      const view = long ? viewOf(scroller()) : null;
      if (view) tall = rowH();
      for (const g of shown) fill(g, view);
      // Those no longer drawn are let go.
      for (const [key, r] of rows) if (!host.contains(r.el)) rows.delete(key);
    };
    const stops = (): Stop[] => shown.flatMap((g) => [{ g, i: -1, key: `g:${g.id}` }, ...(g.open ? g.keys.map((key, i) => ({ g, i, key })) : [])]);
    /** The Tab stop: where it was, else the row chosen, else the first row, else the first heading. */
    const settle = () => {
      const all = stops();
      const near = all[Math.min(atIndex, all.length - 1)];
      // Its group folded over it, the stop is the heading it is under.
      const shut = shown.find((g) => !g.open && g.keys.includes(at ?? ""));
      const was = entered ? all.find((s) => s.key === (shut ? `g:${shut.id}` : at)) : undefined;
      const to = was ?? (at !== null && host.contains(doc.activeElement) ? near : undefined) ?? all.find((s) => s.i >= 0 && s.g.list[s.i]!.id === sel) ?? all.find((s) => s.i >= 0) ?? all[0];
      at = to ? to.key : null;
      atIndex = to ? all.indexOf(to) : 0;
      for (const g of shown) g.h.tabIndex = at === `g:${g.id}` ? 0 : -1;
    };
    const elementAt = (): HTMLElement | null => {
      const g = shown.find((x) => `g:${x.id}` === at);
      return g ? g.h : at !== null ? (rows.get(at)?.el ?? null) : null;
    };
    const mark = () => {
      for (const g of shown) g.h.tabIndex = at === `g:${g.id}` ? 0 : -1;
      for (const [key, r] of rows) {
        r.el.tabIndex = key === at ? 0 : -1;
        r.el.setAttribute("aria-selected", String(r.row.id === sel));
      }
    };
    const headings = () => {
      for (const g of shown) {
        say(g.label, String(g.g.label ?? ""));
        const n = g.g.count === false ? "" : num(g.g.count ?? g.list.length);
        say(g.n, n);
        if (n) g.n.removeAttribute("hidden");
        else g.n.setAttribute("hidden", "");
        g.h.setAttribute("aria-expanded", String(g.open));
        if (g.open) g.b.removeAttribute("hidden");
        else g.b.setAttribute("hidden", "");
      }
    };
    const draw = () => {
      const seen = new Set<string>();
      shown = (o.groups ?? [])
        .filter((g) => g && (g.rows?.length || g.keep))
        .map((g) => {
          let kept = groups.get(g.id);
          if (!kept) groups.set(g.id, (kept = headOf(g)));
          kept.g = g;
          kept.list = g.rows ?? [];
          kept.open = folds.get(g.id) ?? g.open !== false;
          // A row is known by its id, so one that goes to another group keeps the keyboard; one drawn twice, by its group too.
          kept.keys = kept.list.map((r, i) => {
            const id = `r:${r.id}`;
            const key = !seen.has(id) ? id : !seen.has(`${id}\u0000${g.id}`) ? `${id}\u0000${g.id}` : `${id}\u0000${g.id}\u0000${i}`;
            seen.add(key);
            return key;
          });
          return kept;
        });
      for (const id of Array.from(groups.keys())) if (!shown.some((g) => g.id === id)) groups.delete(id);
      long = shown.reduce((n, g) => n + g.keys.length, 0) > DRAWN_MOST;
      headings();
      if (shown.length) {
        host.setAttribute("role", "tree");
        host.setAttribute("aria-label", o.label);
        settle();
        place(host, shown.flatMap((g) => [g.h, g.b]));
      } else {
        // A tree holds rows alone: with none there is no tree, only what is said.
        host.removeAttribute("role");
        host.removeAttribute("aria-label");
        say(none, o.empty || EMPTY);
        place(host, [none]);
      }
      paint();
    };
    const redraw = () => keepingFocus(host, draw, elementAt);

    const tell = () => {
      if (telling !== null) clearTimeout(telling);
      telling = null;
      if (sel !== null) o.onSelect?.(sel);
    };
    /** The Tab stop goes to `s`; with `focus`, the keyboard too, its row brought in first where it is not drawn. */
    const go = (s: Stop, focus: boolean) => {
      entered = true;
      at = s.key;
      atIndex = Math.max(0, stops().findIndex((x) => x.key === s.key));
      if (s.i >= 0 && !rows.get(s.key)?.el.isConnected) paint();
      mark();
      if (!focus) return;
      elementAt()?.focus();
      // Moving to it scrolled the list: what is near it now is drawn at once, never a blank while a key is held.
      if (long) paint();
    };
    const fold = (g: Group, open: boolean) => {
      if (g.open === open) return;
      folds.set(g.id, open);
      g.open = open;
      headings();
      if (long) paint();
      o.onFold?.(g.id, open);
    };
    const choose = (s: Stop, later: boolean) => {
      sel = s.g.list[s.i]!.id;
      mark();
      if (telling !== null) clearTimeout(telling);
      telling = null;
      // Walked past with the arrows, a row is told once they rest.
      if (later) telling = setTimeout(tell, 120);
      else tell();
    };
    const stopOf = (e: Event): Stop | null => {
      const d = closestOf(e, '[role="treeitem"]');
      if (!d || !host.contains(d)) return null;
      const key = d.hasAttribute("data-group") ? `g:${d.getAttribute("data-group")}` : d.getAttribute("data-at");
      return stops().find((s) => s.key === key) ?? null;
    };
    const onClick = (e: Event) => {
      const s = stopOf(e);
      if (!s) return;
      go(s, false);
      if (s.i < 0) fold(s.g, !s.g.open);
      else choose(s, false);
    };
    const onKey = (e: Event) => {
      const k = e as KeyboardEvent;
      if (k.altKey || k.ctrlKey || k.metaKey) return;
      const s = stopOf(e);
      if (!s) return;
      const all = stops();
      const i = all.findIndex((x) => x.key === s.key);
      const key = keyOf(e);
      const [opens, shuts] = rtlAt(host) ? ["ArrowLeft", "ArrowRight"] : ["ArrowRight", "ArrowLeft"];
      let to: Stop | undefined;
      if (key === "ArrowDown") to = all[i + 1];
      else if (key === "ArrowUp") to = all[i - 1];
      else if (key === "Home") to = all[0];
      else if (key === "End") to = all[all.length - 1];
      else if (key === opens) {
        if (s.i < 0 && !s.g.open) fold(s.g, true);
        else if (s.i < 0 && s.g.keys.length) to = all[i + 1];
      } else if (key === shuts) {
        if (s.i >= 0) to = all.find((x) => x.i < 0 && x.g === s.g);
        else fold(s.g, false);
      } else if (key === "Enter" || key === " ") {
        if (s.i < 0) fold(s.g, !s.g.open);
        else choose(s, false);
      } else return;
      e.preventDefault();
      if (!to) return;
      go(to, true);
      if (o.follow && to.i >= 0) choose(to, true);
    };
    // Focus put on a row from elsewhere (a split pane's Back) is where the arrows go on from.
    const onFocus = (e: Event) => {
      entered = true;
      const s = stopOf(e);
      if (s && s.key !== at) go(s, false);
    };
    const soon = () => {
      if (long && !frame) frame = win.requestAnimationFrame(() => keepingFocus(host, paint, elementAt));
    };
    const clock = setInterval(() => {
      for (const r of rows.values()) if (r.time) say(r.time, ago(r.row.at));
    }, 30_000);
    host.addEventListener("click", onClick);
    host.addEventListener("keydown", onKey);
    host.addEventListener("focusin", onFocus);
    // Whatever scrolls it, heard on the way down: a scroll does not bubble.
    doc.addEventListener("scroll", soon, { capture: true, passive: true });
    win.addEventListener("resize", soon);
    const RO = win.ResizeObserver;
    const watch = typeof RO === "function" ? new RO(soon) : null;
    watch?.observe(host);
    host.textContent = "";
    draw();
    return {
      update(next) {
        o = { ...o, ...next };
        // A row walked to and not yet told is the person's: the Page's older word for it does not take it back.
        if (next.selected !== undefined && telling === null) sel = next.selected;
        redraw();
      },
      focus: () => focusOn(elementAt()),
      destroy() {
        clearInterval(clock);
        if (telling !== null) clearTimeout(telling);
        telling = null;
        if (frame) win.cancelAnimationFrame(frame);
        watch?.disconnect();
        host.removeEventListener("click", onClick);
        host.removeEventListener("keydown", onKey);
        host.removeEventListener("focusin", onFocus);
        doc.removeEventListener("scroll", soon, { capture: true });
        win.removeEventListener("resize", soon);
        rows.clear();
        groups.clear();
        shown = [];
        host.removeAttribute("role");
        host.removeAttribute("aria-label");
        host.textContent = "";
      },
    };
  };

  const tabs = (el: Element, first: TabsOpts): Kit2Handle<TabsOpts> => {
    const doc = needs(el, first, "tabs", "tabs");
    const host = el as HTMLElement;
    let o: TabsOpts = { ...first };
    const ids = () => o.tabs.map((t) => t.id);
    let on: string | null = o.active !== undefined && ids().includes(o.active) ? o.active : (o.tabs[0]?.id ?? null);
    const buttons = new Map<string, { b: HTMLElement; label: HTMLElement; n: HTMLElement }>();
    /** Each panel shown, and what it said of itself before: put back as the tabs go. */
    const panels = new Map<Element, Record<string, string | null>>();
    const PANEL = ["role", "aria-label", "hidden", "id"];
    const letGo = (p: Element) => {
      for (const [k, v] of Object.entries(panels.get(p) ?? {})) if (v === null) p.removeAttribute(k); else p.setAttribute(k, v);
      panels.delete(p);
    };
    const draw = () => {
      host.setAttribute("aria-label", o.label);
      for (const id of Array.from(buttons.keys())) if (!ids().includes(id)) buttons.delete(id);
      const held = new Set<Element>();
      place(
        host,
        o.tabs.map((t) => {
          let x = buttons.get(t.id);
          if (!x) {
            const b = make(doc, "button");
            b.setAttribute("type", "button");
            b.setAttribute("role", "tab");
            b.setAttribute("data-tab", t.id);
            x = { b, label: make(doc, "span"), n: make(doc, "span", "u-group-n") };
            buttons.set(t.id, x);
          }
          say(x.label, String(t.label));
          const counted = typeof t.count === "number";
          say(x.n, counted ? num(t.count) : "");
          place(x.b, counted ? [x.label, x.n] : [x.label]);
          x.b.setAttribute("aria-selected", String(t.id === on));
          x.b.tabIndex = t.id === on ? 0 : -1;
          const p = t.panel;
          if (p) {
            held.add(p);
            if (!panels.has(p)) panels.set(p, Object.fromEntries(PANEL.map((k) => [k, p.getAttribute(k)])));
            if (!p.id) p.id = idFor();
            p.setAttribute("role", "tabpanel");
            p.setAttribute("aria-label", t.label);
            if (t.id === on) p.removeAttribute("hidden");
            else p.setAttribute("hidden", "");
            x.b.setAttribute("aria-controls", p.id);
          } else x.b.removeAttribute("aria-controls");
          return x.b;
        }),
      );
      for (const p of Array.from(panels.keys())) if (!held.has(p)) letGo(p);
    };
    const chosen = () => (on === null ? null : (buttons.get(on)?.b ?? null));
    const pick = (id: string) => {
      const other = id !== on;
      on = id;
      draw();
      focusOn(chosen());
      if (other) o.onChange?.(id);
    };
    const onClick = (e: Event) => {
      const id = closestOf(e, "[data-tab]")?.getAttribute("data-tab");
      if (id !== null && id !== undefined) pick(id);
    };
    const onKey = (e: Event) => {
      const k = e as KeyboardEvent;
      if (k.altKey || k.ctrlKey || k.metaKey) return;
      const all = ids();
      const i = all.indexOf(on ?? "");
      const [next, prev] = rtlAt(host) ? ["ArrowLeft", "ArrowRight"] : ["ArrowRight", "ArrowLeft"];
      const key = keyOf(e);
      const to = key === next ? i + 1 : key === prev ? i - 1 : key === "Home" ? 0 : key === "End" ? all.length - 1 : -1;
      if (to < 0 || to >= all.length) return;
      e.preventDefault();
      pick(all[to]!);
    };
    host.classList.add("u-seg", "u-tabs");
    host.setAttribute("role", "tablist");
    host.textContent = "";
    host.addEventListener("click", onClick);
    host.addEventListener("keydown", onKey);
    draw();
    return {
      update(next) {
        o = { ...o, ...next };
        if (next.active !== undefined) on = next.active;
        if (on === null || !ids().includes(on)) on = o.tabs[0]?.id ?? null;
        keepingFocus(host, draw, chosen);
      },
      focus: () => focusOn(chosen()),
      destroy() {
        host.removeEventListener("click", onClick);
        host.removeEventListener("keydown", onKey);
        for (const p of Array.from(panels.keys())) letGo(p);
        buttons.clear();
        host.classList.remove("u-seg");
        host.classList.remove("u-tabs");
        host.removeAttribute("role");
        host.removeAttribute("aria-label");
        host.textContent = "";
      },
    };
  };

  const splitButton = (el: Element, first: SplitButtonOpts): Kit2Handle<SplitButtonOpts> => {
    const doc = needs(el, first, "splitButton");
    const host = el as HTMLElement;
    let o: SplitButtonOpts = { ...first };
    let gone = false;
    let asking = false;
    const main = make(doc, "button", "u-btn");
    main.setAttribute("type", "button");
    const more = make(doc, "button", "u-btn");
    more.setAttribute("type", "button");
    more.setAttribute("aria-haspopup", "menu");
    more.setAttribute("aria-expanded", "false");
    more.append(iconOf(doc, "chevron-down", null, 14));
    /** What its menu has to choose from: with nothing, it does not open. */
    const choices = () => (Array.isArray(o.items) ? o.items : []).filter((it) => it && typeof it === "object" && !it.disabled);
    const draw = () => {
      for (const b of [main, more]) if (o.kind === "pri") b.classList.add("pri"); else b.classList.remove("pri");
      main.replaceChildren(...(o.icon ? [iconOf(doc, o.icon)] : []), make(doc, "span", undefined, o.label));
      // Said, not `disabled`: a button stilled as it is pressed would drop the keyboard.
      if (o.disabled) main.setAttribute("aria-disabled", "true");
      else main.removeAttribute("aria-disabled");
      more.setAttribute("aria-label", o.menuLabel || o.label);
      if (choices().length) more.removeAttribute("aria-disabled");
      else more.setAttribute("aria-disabled", "true");
    };
    const onMain = () => {
      if (!o.disabled) o.onPress?.();
    };
    const ask = () => {
      const items = Array.isArray(o.items) ? o.items : [];
      const p = pillOf(doc);
      if (asking || !choices().length || typeof p?.menu !== "function") return;
      asking = true;
      more.setAttribute("aria-expanded", "true");
      const done = (id: unknown) => {
        asking = false;
        if (gone) return;
        more.setAttribute("aria-expanded", "false");
        // The menu is the app's, outside this frame: the keyboard comes back to what opened it, unless it went elsewhere.
        if (!doc.activeElement || doc.activeElement === doc.body) focusOn(more);
        if (items.some((it) => typeof it === "object" && it.id === id && !it.disabled)) o.onChoose?.(id as string);
      };
      // Under the whole button, not its second half (frame.ts sends the element's box).
      let said: unknown;
      try {
        said = p.menu({ items, anchor: host });
      } catch {
        said = null;
      }
      void Promise.resolve(said).catch(() => null).then(done);
    };
    const onDown = (e: Event) => {
      if (keyOf(e) !== "ArrowDown") return;
      e.preventDefault();
      ask();
    };
    main.addEventListener("click", onMain);
    more.addEventListener("click", ask);
    more.addEventListener("keydown", onDown);
    host.classList.add("u-split-btn");
    host.textContent = "";
    host.append(main, more);
    draw();
    return {
      update(next) {
        o = { ...o, ...next };
        draw();
      },
      focus: () => focusOn(main),
      destroy() {
        gone = true;
        main.removeEventListener("click", onMain);
        more.removeEventListener("click", ask);
        more.removeEventListener("keydown", onDown);
        host.classList.remove("u-split-btn");
        host.textContent = "";
      },
    };
  };

  /** An inspector's section: a quiet heading that folds what is under it, and a place at the line's end. */
  const section = (host: HTMLElement, doc: Document) => {
    const head = make(doc, "div", "u-isec-h");
    const t = make(doc, "button", "u-isec-t");
    t.setAttribute("type", "button");
    const label = make(doc, "span");
    t.append(label, iconOf(doc, "chevron-down", null, 14));
    const end = make(doc, "span", "u-tally");
    head.append(t, end);
    const body = make(doc, "div");
    body.id = idFor();
    t.setAttribute("aria-controls", body.id);
    let open = true;
    const draw = () => {
      t.setAttribute("aria-expanded", String(open));
      if (open) body.removeAttribute("hidden");
      else body.setAttribute("hidden", "");
    };
    const turn = () => {
      open = !open;
      draw();
    };
    t.addEventListener("click", turn);
    draw();
    host.classList.add("u-isec");
    host.textContent = "";
    return {
      head, t, label, end, body,
      destroy() {
        t.removeEventListener("click", turn);
        host.classList.remove("u-isec");
        host.textContent = "";
      },
    };
  };

  const checksLedger = (el: Element, first: ChecksLedgerOpts): Kit2Handle<ChecksLedgerOpts> => {
    const doc = needs(el, first, "checksLedger", "checks");
    const host = el as HTMLElement;
    let o: ChecksLedgerOpts = { ...first };
    // In the order of the rows: what needs looking at first.
    const STATES: Record<string, [icon: string, tone: Tone, word: string]> = {
      failed: ["x", "fault", K.failed],
      running: ["loader", "warn", K.running],
      queued: ["clock", "muted", K.queued],
      passed: ["check", "ok", K.passed],
      cancelled: ["minus", "muted", K.cancelled],
      skipped: ["skip", "muted", K.skipped],
    };
    const ORDER = Object.keys(STATES);
    /** One it does not know is said as it was given, last and quietly. */
    const looks = (state: string): [string, Tone, string] => (ORDER.includes(state) ? STATES[state]! : ["minus", "muted", String(state)]);
    const rank = (c: Check) => (ORDER.includes(c.state) ? ORDER.indexOf(c.state) : ORDER.length);
    const sec = section(host, doc);
    const ul = make(doc, "ul", "u-ledger");
    const none = make(doc, "p", "u-note", K.noChecks);
    /** Whether the passed and skipped rows, folded into one, were opened. */
    let all = false;
    type Line = { li: HTMLElement; r: HTMLElement; check: Check | null };
    const lines = new Map<string, Line>();
    const lineOf = (key: string, button: boolean) => {
      const was = lines.get(key);
      if (was && (was.r.tagName === "BUTTON") === button) return was;
      const r = make(doc, button ? "button" : "div", "u-lrow");
      if (button) {
        r.setAttribute("type", "button");
        r.setAttribute("data-line", key);
      }
      const li = make(doc, "li");
      li.append(r);
      const x: Line = { li, r, check: null };
      lines.set(key, x);
      return x;
    };
    const draw = () => {
      say(sec.label, o.label);
      ul.setAttribute("aria-label", o.label);
      const checks = (o.checks ?? []).filter(Boolean).slice().sort((a, b) => rank(a) - rank(b));
      const n: Record<string, number> = {};
      for (const c of checks) n[c.state] = (n[c.state] ?? 0) + 1;
      const counted = (s: string) => `${num(n[s])} ${looks(s)[2].toLowerCase()}`;
      const calm = !n.failed && !n.running && !n.queued;
      const quiet = (c: Check) => c.state === "passed" || c.state === "skipped";
      const folds = checks.length > (o.most ?? 8) && checks.filter(quiet).length > 1;
      const tallied = (states: string[]) =>
        dotted(
          doc,
          states.map((s) => {
            const w = make(doc, "span", "u-tone", counted(s));
            if (s === "failed" || s === "running" || (s === "passed" && calm && !folds)) w.setAttribute("data-tone", STATES[s]![1]);
            return w;
          }),
        );
      const foldsAway = (s: string) => folds && (s === "passed" || s === "skipped");
      // Those folded into one row are counted there, and once is enough.
      sec.end.replaceChildren(...tallied(ORDER.filter((s) => n[s] && !foldsAway(s))));
      place(sec.body, checks.length ? [ul] : [none]);
      const seen = new Map<string, number>();
      const used = new Set<string>();
      const nodes: HTMLElement[] = [];
      const add = (c: Check) => {
        const name = `${c.name}\u0000${c.url ?? ""}`;
        const nth = seen.get(name) ?? 0;
        seen.set(name, nth + 1);
        const key = `c:${nth}:${name}`;
        used.add(key);
        const opens = !!c.url && !!o.onOpen;
        const x = lineOf(key, opens);
        const [icon, tone, word] = looks(c.state);
        const i = iconOf(doc, icon, tone);
        flag(i, "data-spin", c.state === "running");
        x.check = c;
        x.r.setAttribute("data-state", c.state);
        // A link for now: a View can copy an address, not open one (rollout-and-lint §6), and this must not promise more.
        x.r.replaceChildren(i, make(doc, "span", "u-clip", c.name), make(doc, "span", "u-lrow-s", word), make(doc, "span", "u-lrow-d", typeof c.ms === "number" && Number.isFinite(c.ms) ? lasted(c.ms) : ""), ...(opens ? [iconOf(doc, "link", null, 14)] : []));
        nodes.push(x.li);
      };
      for (const c of checks) if (!folds || !quiet(c)) add(c);
      if (folds) {
        const x = lineOf("fold", true);
        used.add("fold");
        x.r.setAttribute("aria-expanded", String(all));
        const come = make(doc, "span", "u-tally");
        come.append(...tallied(ORDER.filter((s) => n[s] && foldsAway(s))));
        x.r.replaceChildren(iconOf(doc, n.passed ? "check" : "skip", n.passed ? "ok" : "muted"), come, make(doc, "span"), make(doc, "span"), iconOf(doc, "chevron-down", null, 14));
        nodes.push(x.li);
        if (all) for (const c of checks) if (quiet(c)) add(c);
      }
      for (const key of Array.from(lines.keys())) if (!used.has(key)) lines.delete(key);
      place(ul, nodes);
    };
    const redraw = () => keepingFocus(host, draw, () => sec.t);
    const onClick = (e: Event) => {
      const key = closestOf(e, "[data-line]")?.getAttribute("data-line");
      if (key === null || key === undefined) return;
      if (key === "fold") {
        all = !all;
        redraw();
        return;
      }
      const c = lines.get(key)?.check;
      if (c) o.onOpen?.(c);
    };
    ul.addEventListener("click", onClick);
    host.append(sec.head, sec.body);
    draw();
    return {
      update(next) {
        o = { ...o, ...next };
        redraw();
      },
      focus: () => focusOn(sec.t),
      destroy() {
        ul.removeEventListener("click", onClick);
        lines.clear();
        sec.destroy();
      },
    };
  };

  const agentActivity = (el: Element, first: AgentActivityOpts): Kit2Handle<AgentActivityOpts> => {
    const doc = needs(el, first, "agentActivity");
    const win = doc.defaultView as Window & typeof globalThis;
    const host = el as HTMLElement;
    let o: AgentActivityOpts = { ...first };
    const FIELDS = ["id", "title", "state", "running_since", "last_line", "last_turn", "waiting_on", "holds_work", "waits_on_helpers", "helper_wait_indefinite", "role", "model"];
    type ThreadRow = { state?: string; running_since?: number; last_line?: string; last_turn?: { how?: string; reason?: string | null; at?: number }; waiting_on?: unknown; holds_work?: boolean; waits_on_helpers?: unknown; helper_wait_indefinite?: boolean };
    /** The thread's row: `undefined` until the first answer, null when there is none for this member to see. */
    let row: ThreadRow | null | undefined;
    let followed: string | null = null;
    let stop: (() => void) | null = null;
    /** What the clock counts from (`run`), or how long ago it was (`ago`). */
    let since: { at: number; as: "run" | "ago" } | null = null;
    let timer: ReturnType<typeof setInterval> | null = null;
    const sec = section(host, doc);
    const panel = make(doc, "div", "u-agent");
    panel.setAttribute("role", "region");
    const top = make(doc, "div", "u-agent-h");
    const word = make(doc, "span", "u-agent-n u-clip");
    // A change of state is told; the clock and the step are not, or a reader would never stop.
    word.setAttribute("role", "status");
    const time = make(doc, "span", "u-agent-c");
    let icon = iconOf(doc, "clock", "muted");
    top.append(icon, word, time);
    const step = make(doc, "div", "u-agent-s");
    const facts = make(doc, "dl", "u-agent-k");
    const acts = make(doc, "div", "u-agent-a");
    const button = (cls: string, text: string) => {
      const b = make(doc, "button", cls, text);
      b.setAttribute("type", "button");
      return b;
    };
    const open = button("u-btn", K.openThread);
    const talk = button("u-btn quiet", K.discuss);
    const wait = make(doc, "div", "u-sk");
    const start = button("u-btn", "");
    const tick = () => say(time, !since ? "" : since.as === "run" ? lasted(Date.now() - since.at) : ago(since.at));
    const looks = (r: ThreadRow): { icon: string; tone: Tone; word: string; spin?: boolean; step?: string | null; since: typeof since } => {
      const said = r.last_line;
      // A turn that waits for another thread's answer runs all the while: the wait is what there is to say.
      if (r.waiting_on || r.state === "parked") return { icon: "pause", tone: "info", word: K.waiting, step: said, since: null };
      if (r.state === "running") return { icon: "loader", tone: "warn", word: o.verb || K.working, spin: true, step: said, since: typeof r.running_since === "number" ? { at: r.running_since, as: "run" } : null };
      // At rest with work of its own, or a helper's, still running: it goes on once that ends, as the app's own Waiting says
      // (shell/grouping.ts `isWaiting`; a job or a wake it waits on is not in its row).
      if (r.state !== "queued" && (r.holds_work === true || r.helper_wait_indefinite === true || (Array.isArray(r.waits_on_helpers) && r.waits_on_helpers.length > 0))) return { icon: "pause", tone: "info", word: K.waiting, step: said, since: null };
      const last = r.last_turn;
      if (r.state === "queued" || !last) return { icon: "clock", tone: "muted", word: K.queued, step: said, since: null };
      const ended: typeof since = typeof last.at === "number" ? { at: last.at, as: "ago" } : null;
      return last.how === "completed" ? { icon: "check-circle", tone: "ok", word: K.finished, step: said, since: ended } : { icon: "alert-circle", tone: "fault", word: K.stopped, step: last.reason, since: ended };
    };
    const sign = (name: string, tone: Tone, spin = false) => {
      if (icon.getAttribute("name") === name && icon.getAttribute("data-tone") === tone) return;
      icon = iconOf(doc, name, tone);
      flag(icon, "data-spin", spin);
    };
    const keepTime = () => {
      if (timer !== null) clearInterval(timer);
      timer = since ? setInterval(tick, since.as === "run" ? 1000 : 30_000) : null;
      tick();
    };
    const drawn = (): HTMLElement[] => {
      if (o.thread && row === undefined) {
        host.setAttribute("aria-busy", "true");
        place(panel, [wait]);
        return [panel];
      }
      host.removeAttribute("aria-busy");
      if (!o.thread || !row) {
        since = null;
        if (!o.empty) return [];
        say(start, o.empty.action);
        if (o.empty.text) {
          sign(o.empty.icon?.name || "clock", o.empty.icon?.tone || "muted");
          say(word, o.empty.text);
          place(top, [icon, word, start]);
          place(panel, [top]);
        } else {
          place(acts, [start]);
          place(panel, [acts]);
        }
        return [panel];
      }
      const l = looks(row);
      sign(l.icon, l.tone, !!l.spin);
      place(top, [icon, word, time]);
      say(word, l.word);
      since = l.since;
      // The agent's own words, on one line, as text.
      say(step, String(l.step ?? "").replace(/\s+/g, " ").trim().slice(0, 200));
      facts.replaceChildren(
        ...(o.facts ?? []).slice(0, 4).map(([k, v]) => {
          const d = make(doc, "div");
          d.append(make(doc, "dt", undefined, String(k)), make(doc, "dd", undefined, String(v)));
          return d;
        }),
      );
      place(acts, o.discuss ? [open, talk] : [open]);
      place(panel, [top, ...(step.textContent ? [step] : []), ...(facts.childNodes.length ? [facts] : []), acts]);
      return [panel];
    };
    const draw = () => {
      say(sec.label, o.label);
      panel.setAttribute("aria-label", o.label);
      const parts = drawn();
      place(sec.body, parts);
      // With nothing to say there is no heading either.
      place(host, parts.length ? [sec.head, sec.body] : []);
      keepTime();
    };
    const redraw = () => keepingFocus(host, draw, () => sec.t);
    const follow = () => {
      const id = o.thread || null;
      if (id === followed) return;
      stop?.();
      stop = null;
      followed = id;
      row = undefined;
      if (!id) return;
      const data = pillOf(doc)?.data;
      if (typeof data?.subscribe !== "function") {
        row = null;
        return;
      }
      stop = data.subscribe("threads", { filter: { id }, fields: FIELDS, limit: 1 }, (said) => {
        if (followed !== id) return;
        if (Array.isArray(said)) {
          const rows = said[said.length - 1] as ThreadRow[] | undefined;
          row = (Array.isArray(rows) ? rows[0] : null) ?? null;
        } else if (row === undefined) row = null; // refused: not this member's to see. A row already drawn stands.
        redraw();
      });
    };
    const onOpen = () => quietly(() => o.thread && pillOf(doc)?.open?.({ kind: "thread", id: o.thread }));
    const onTalk = () => quietly(() => o.discuss && pillOf(doc)?.discuss?.(o.discuss));
    const onStart = () => o.empty?.onStart?.();
    const onShow = () => {
      if (!doc.hidden) tick();
    };
    open.addEventListener("click", onOpen);
    talk.addEventListener("click", onTalk);
    start.addEventListener("click", onStart);
    // A timer sleeps in a tab out of sight: the clock is right as it comes back.
    win.addEventListener("focus", onShow);
    follow();
    draw();
    return {
      update(next) {
        o = { ...o, ...next };
        follow();
        redraw();
      },
      focus: () => focusOn(open.isConnected ? open : start.isConnected ? start : sec.t),
      destroy() {
        stop?.();
        stop = null;
        followed = null;
        if (timer !== null) clearInterval(timer);
        timer = null;
        open.removeEventListener("click", onOpen);
        talk.removeEventListener("click", onTalk);
        start.removeEventListener("click", onStart);
        win.removeEventListener("focus", onShow);
        host.removeAttribute("aria-busy");
        sec.destroy();
      },
    };
  };

  /**
   * What a patch may hold that is not seen, or moves what is, and these alone: every control character but a tab and a line
   * feed (a carriage return ends a line for some languages); the two separators that do too (`// note` + U+2028 + `run()`
   * runs); and all that Unicode says is drawn as nothing (Default_Ignorable_Code_Point): the marks that set which way words
   * read (U+202E draws code in another order than it runs in), what has no width, the fillers and the variation selectors
   * a name in code may be made of, and the tag characters, which can spell out words. A joiner between two emoji, and the
   * selector after one or in a keycap, are part of what is seen, and stay. Each is drawn as its name, in ASCII: a mark for
   * one is a box where no font has it. The flags of England, Scotland and Wales are spelt in tag characters: those three
   * are found whole, first, and stay as they are (`nameOf`).
   */
  const UNSEEN =
    /\u{1f3f4}\u{e0067}\u{e0062}(?:\u{e0065}\u{e006e}\u{e0067}|\u{e0073}\u{e0063}\u{e0074}|\u{e0077}\u{e006c}\u{e0073})\u{e007f}|(?![\t\n\u200d\ufe0e\ufe0f])[\p{Cc}\p{Default_Ignorable_Code_Point}\u2028\u2029\ufff9-\ufffb]|\u200d(?!\p{Extended_Pictographic})|(?<!\p{Extended_Pictographic}[\ufe0f\p{Emoji_Modifier}]?)\u200d|(?<!\p{Extended_Pictographic}|[\d#*](?=[\ufe0e\ufe0f]\u20e3))[\ufe0e\ufe0f]/gu;
  /** A flag found whole is longer than any one character, and is its own name. */
  const nameOf = (c: string) => (c.length > 2 ? c : c === "\r" ? "<CR>" : `<U+${c.codePointAt(0)!.toString(16).toUpperCase().padStart(4, "0")}>`);
  /** `text` with each of those named in words alone, for where there is no element to draw one in. */
  const named = (text: string) => text.replace(UNSEEN, nameOf);
  /** `text` put at the end of `el`, each of those as its name in a span of its own (`data-unseen`), told from code that says so. */
  const write = <E extends HTMLElement>(el: E, text: string): E => {
    let from = 0;
    for (const m of text.matchAll(UNSEEN)) {
      const name = nameOf(m[0]);
      if (name === m[0]) continue;
      const mark = make(el.ownerDocument, "span", undefined, name);
      mark.setAttribute("data-unseen", "");
      el.append(text.slice(from, m.index), mark);
      from = m.index + m[0].length;
    }
    el.append(text.slice(from));
    return el;
  };
  /** `text` without the spaces and tabs at its ends, and nothing else of it: what else is not seen there is named. */
  const trimmed = (text: string) => {
    const gap = (i: number) => text[i] === " " || text[i] === "\t";
    let from = 0;
    let to = text.length;
    while (from < to && gap(from)) from++;
    while (to > from && gap(to - 1)) to--;
    return text.slice(from, to);
  };
  type PatchLine = { k: "hunk" | "add" | "del" | "same"; a?: number; b?: number; t: string };
  /** A file's hunks as Git gives them, line by line. A header's own words (`diff --git`, `\ No newline…`) are none. */
  const patchLines = (patch: string): PatchLine[] => {
    const out: PatchLine[] = [];
    let a = 0;
    let b = 0;
    let inside = false;
    // A line ends at a line feed alone, as Git's do: whatever else some language ends one at stays in it, and is named as it
    // is drawn (`write`), but the carriage return a Windows line ends in: nothing a patch holds is left out of what is read.
    const all = String(patch).split("\n").map((l) => l.replace(/\r$/, ""));
    // The text's own end, not an empty line of the file's.
    if (all[all.length - 1] === "") all.pop();
    for (const l of all) {
      const m = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@ ?([^]*)$/.exec(l);
      if (m) {
        a = Number(m[1]);
        b = Number(m[2]);
        inside = true;
        out.push({ k: "hunk", t: trimmed(m[3]!) || `${K.line} ${b}` });
      } else if (!inside) continue;
      else if (l[0] === "+") out.push({ k: "add", b: b++, t: l.slice(1) });
      else if (l[0] === "-") out.push({ k: "del", a: a++, t: l.slice(1) });
      // Some mail and paste tools take the one space off an empty line.
      else if (l[0] === " " || l === "") out.push({ k: "same", a: a++, b: b++, t: l.slice(1) });
    }
    return out;
  };
  /**
   * `said` cut in three, what differs from `than` in the middle, widened to whole words; null where too little is shared to
   * say. Told apart character by character, never by half of one (an emoji and a rare Han are two units each), nor by part
   * of an emoji put together of several (a family, a skin tone, a keycap, a flag).
   */
  const changedIn = (said: string, than: string): [string, string, string] | null => {
    const word = /[\p{L}\p{M}\p{N}_]/u;
    const joined = /[\u200d\ufe0e\ufe0f\u20e3\p{Emoji_Modifier}\u{e0020}-\u{e007f}]/u;
    /** A country's flag is two letters of its own kind: whether `at` is between the two. */
    const letter = /\p{Regional_Indicator}/u;
    const halves = (at: number) => {
      if (!letter.test(t[at]!)) return false;
      let from = at;
      while (from > 0 && letter.test(t[from - 1]!)) from--;
      return (at - from) % 2 === 1;
    };
    /** Whether what is before `at` and what is there are one: of a word, or of an emoji. */
    const holds = (at: number) => at > 0 && at < t.length && ((word.test(t[at - 1]!) && word.test(t[at]!)) || joined.test(t[at]!) || t[at - 1] === "\u200d" || halves(at));
    const t = Array.from(said);
    const other = Array.from(than);
    let i = 0;
    while (i < t.length && i < other.length && t[i] === other[i]) i++;
    let j = 0;
    while (j < t.length - i && j < other.length - i && t[t.length - 1 - j] === other[other.length - 1 - j]) j++;
    while (holds(i)) i--;
    while (holds(t.length - j)) j--;
    return i + j < Math.max(t.length, other.length) * 0.4 || i + j >= t.length ? null : [t.slice(0, i).join(""), t.slice(i, t.length - j).join(""), t.slice(t.length - j).join("")];
  };

  const patchViewer = (el: Element, first: PatchViewerOpts): Kit2Handle<PatchViewerOpts> & { goTo(path: string): void } => {
    const doc = needs(el, first, "patchViewer", "files");
    const win = doc.defaultView as Window & typeof globalThis;
    const host = el as HTMLElement;
    let o: PatchViewerOpts = { ...first };
    /** A file longer than this starts folded; the most lines drawn at once; the width two columns need. */
    const LONG = 400;
    const DRAWN_MOST = 4000;
    const SPLIT_FROM = 880;
    type File = { f: PatchFile; box: HTMLElement; h: HTMLElement; b: HTMLElement; lines: PatchLine[]; open: boolean; drawn: string };
    const files = new Map<string, File>();
    let shown: File[] = [];
    /** The folds the person made, by path. */
    const folds = new Map<string, boolean>();
    let view: "unified" | "split" = o.view === "split" ? "split" : "unified";
    let roomy = false;
    const bar = make(doc, "div");
    const choice = tabs(bar, {
      label: K.view,
      tabs: [{ id: "unified", label: K.unified }, { id: "split", label: K.split }],
      active: view,
      onChange: (id) => {
        view = id === "split" ? "split" : "unified";
        o = { ...o, view };
        draw();
        o.onView?.(view);
      },
    });
    const now = () => (view === "split" && roomy ? "split" : "unified");
    /** Written by a tool, not a person: a lock file, a snapshot, a minified bundle. */
    const generated = (path: string) => /(?:[.-]lockb?|-lock\.(?:json|ya?ml)|\.snap(?:shot)?(?:\.\w+)?|\.min\.\w+(?:\.map)?)$/i.test(path);

    const lineEl = (l: PatchLine | undefined, side: "a" | "b" | null, other?: string) => {
      const r = make(doc, "div", "u-ln");
      if (!l) return r;
      r.setAttribute("data-k", l.k);
      for (const n of side ? [side === "a" ? l.a : l.b] : [l.a, l.b]) r.append(make(doc, "span", "n", n === undefined ? "" : String(n)));
      r.append(make(doc, "span", "s", l.k === "add" ? "+" : l.k === "del" ? MINUS : ""));
      const t = make(doc, "span", "t");
      const cut = other === undefined ? null : changedIn(l.t, other);
      if (cut) {
        write(t, cut[0]).append(write(make(doc, "mark"), cut[1]));
        write(t, cut[2]);
      } else write(t, l.t);
      r.append(t);
      return r;
    };
    const body = (x: File) => {
      const two = now() === "split";
      const out: HTMLElement[] = [];
      const pair = (a: HTMLElement, b: HTMLElement) => {
        const w = make(doc, "div", "u-pair");
        w.append(a, b);
        out.push(w);
      };
      const ls = x.lines;
      for (let i = 0; i < ls.length; ) {
        const l = ls[i]!;
        if (l.k === "hunk") {
          out.push(write(make(doc, "div", "u-hunk"), l.t));
          i++;
        } else if (l.k === "same") {
          if (two) pair(lineEl(l, "a"), lineEl(l, "b"));
          else out.push(lineEl(l, null));
          i++;
        } else {
          // What was removed and what came in its place: as many of each pair up, line by line.
          const dels: PatchLine[] = [];
          const adds: PatchLine[] = [];
          while (ls[i]?.k === "del") dels.push(ls[i++]!);
          while (ls[i]?.k === "add") adds.push(ls[i++]!);
          const even = dels.length === adds.length;
          if (two) for (let k = 0; k < Math.max(dels.length, adds.length); k++) pair(lineEl(dels[k], "a", even ? adds[k]?.t : undefined), lineEl(adds[k], "b", even ? dels[k]?.t : undefined));
          else {
            dels.forEach((d, k) => out.push(lineEl(d, null, even ? adds[k]!.t : undefined)));
            adds.forEach((d, k) => out.push(lineEl(d, null, even ? dels[k]!.t : undefined)));
          }
        }
      }
      x.b.replaceChildren(...out);
    };
    const heading = (x: File) => {
      const { f } = x;
      const cut = f.path.lastIndexOf("/") + 1;
      const p = make(doc, "span", "u-file-p");
      p.append(write(make(doc, "span"), f.path.slice(0, cut)), write(make(doc, "span"), f.path.slice(cut)));
      // Beside the path, not in it: the path's last part is the file's name, which gives way last (kit.css).
      const was = f.status === "renamed" && f.from ? `${K.renamedFrom} ${named(f.from)}` : "";
      p.title = was ? `${named(f.path)}\n${was}` : named(f.path);
      const bare = !x.lines.length;
      const said = bare ? K.noPreview : !x.open && (x.lines.length > LONG || generated(f.path)) ? `${num(x.lines.length)} ${K.lines}` : "";
      x.h.replaceChildren(iconOf(doc, "chevron-down", null, 14), p, ...(was ? [make(doc, "span", "u-sr", was)] : []), ...(said ? [make(doc, "span", "u-dim", said)] : []), diffstat(doc, f.additions, f.deletions));
      if (bare) {
        x.h.setAttribute("aria-disabled", "true");
        x.h.removeAttribute("aria-expanded");
      } else {
        x.h.removeAttribute("aria-disabled");
        x.h.setAttribute("aria-expanded", String(x.open));
      }
    };
    /** Draws a file as it is now: its lines only while it is open, and only anew when they, or the view, are others. */
    const paint = (x: File) => {
      heading(x);
      if (x.open) x.b.removeAttribute("hidden");
      else x.b.setAttribute("hidden", "");
      const want = x.open ? `${now()}\u0000${x.f.patch}` : "";
      if (want === x.drawn) return;
      x.drawn = want;
      if (x.open) body(x);
      else x.b.textContent = "";
    };
    const total = (except?: File) => shown.reduce((n, x) => (x.open && x !== except ? n + x.lines.length : n), 0);
    const draw = () => {
      roomy = host.clientWidth >= SPLIT_FROM;
      host.setAttribute("aria-label", o.label);
      host.setAttribute("data-view", now());
      const seen = new Set<string>();
      let lines = 0;
      shown = (o.files ?? []).filter((f) => f && typeof f.path === "string" && !seen.has(f.path) && !!seen.add(f.path)).map((f) => {
        let x = files.get(f.path);
        if (!x) {
          const box = make(doc, "section", "u-file");
          const h = make(doc, "button", "u-file-h");
          h.setAttribute("type", "button");
          h.setAttribute("data-path", f.path);
          const b = make(doc, "div", "u-file-b");
          b.id = idFor();
          h.setAttribute("aria-controls", b.id);
          box.setAttribute("aria-label", named(f.path));
          box.append(h, b);
          x = { f, box, h, b, lines: patchLines(f.patch ?? ""), open: false, drawn: "" };
          files.set(f.path, x);
        } else if (x.f.patch !== f.patch) x.lines = patchLines(f.patch ?? "");
        x.f = f;
        x.open = x.lines.length > 0 && (folds.get(f.path) ?? (f.open !== undefined ? f.open : x.lines.length <= LONG && !generated(f.path)));
        // Past what is drawn at once, the rest wait folded.
        if (x.open && lines && lines + x.lines.length > DRAWN_MOST) x.open = false;
        if (x.open) lines += x.lines.length;
        return x;
      });
      for (const path of Array.from(files.keys())) if (!seen.has(path)) files.delete(path);
      for (const x of shown) paint(x);
      place(host, [...(o.switcher && roomy ? [bar] : []), ...shown.map((x) => x.box)]);
    };
    const turn = (x: File, open: boolean) => {
      if (!x.lines.length || x.open === open) return;
      // Too many lines for all of them: the others fold as this one opens, one at a time.
      if (open && total(x) + x.lines.length > DRAWN_MOST)
        for (const y of shown)
          if (y !== x && y.open) {
            folds.set(y.f.path, false);
            y.open = false;
            paint(y);
          }
      folds.set(x.f.path, open);
      x.open = open;
      paint(x);
    };
    const fileOf = (e: Event) => {
      const path = closestOf(e, "[data-path]")?.getAttribute("data-path");
      return path === null || path === undefined ? undefined : files.get(path);
    };
    const onClick = (e: Event) => {
      const x = fileOf(e);
      if (!x) return;
      const top = x.h.getBoundingClientRect().top;
      turn(x, !x.open);
      // Folded from a heading that stayed over its lines, or with others folded above it: the heading keeps its place.
      const by = x.h.getBoundingClientRect().top - top;
      if (Math.abs(by) > 1) x.box.scrollIntoView({ block: "nearest" });
    };
    const reach = (x: File) => {
      x.box.scrollIntoView({ block: "start" });
      x.h.focus({ preventScroll: true });
    };
    const onKey = (e: Event) => {
      const k = e as KeyboardEvent;
      const key = keyOf(e);
      if ((key !== "n" && key !== "p") || k.altKey || k.ctrlKey || k.metaKey || closestOf(e, "input, textarea, select, [contenteditable]")) return;
      const here = closestOf(e, ".u-file");
      const i = shown.findIndex((x) => x.box === here);
      const to = shown[key === "n" ? i + 1 : i - 1];
      if (!to) return;
      e.preventDefault();
      reach(to);
    };
    let frame = 0;
    const onSize = () => {
      if (!frame)
        frame = win.requestAnimationFrame(() => {
          frame = 0;
          if (host.clientWidth >= SPLIT_FROM !== roomy) keepingFocus(host, draw, () => shown[0]?.h);
        });
    };
    host.classList.add("u-patch");
    host.setAttribute("role", "group");
    host.textContent = "";
    host.addEventListener("click", onClick);
    host.addEventListener("keydown", onKey);
    const RO = win.ResizeObserver;
    const watch = typeof RO === "function" ? new RO(onSize) : null;
    watch?.observe(host);
    draw();
    return {
      goTo(path) {
        const x = shown.find((y) => y.f.path === path);
        if (!x) return;
        turn(x, true);
        reach(x);
      },
      update(next) {
        o = { ...o, ...next };
        if (next.view !== undefined) {
          view = next.view === "split" ? "split" : "unified";
          choice.update({ active: view });
        }
        keepingFocus(host, draw, () => shown[0]?.h);
      },
      focus: () => focusOn(shown[0]?.h),
      destroy() {
        if (frame) win.cancelAnimationFrame(frame);
        watch?.disconnect();
        choice.destroy();
        host.removeEventListener("click", onClick);
        host.removeEventListener("keydown", onKey);
        files.clear();
        folds.clear();
        shown = [];
        host.classList.remove("u-patch");
        for (const a of ["role", "aria-label", "data-view"]) host.removeAttribute(a);
        host.textContent = "";
      },
    };
  };

  return Object.freeze({ groupedList, tabs, splitButton, checksLedger, agentActivity, patchViewer, ago });
}
