// The PDF view's own tools beyond page and zoom steps: the zoom readout as a menu of presets (Fit width, Fit page, 50%
// to 200%, as Acrobat's and Preview's), and the Thumbnails rail beside the page (collapsed until asked for, so the page
// keeps the room). Both read and edit use them.

import { For, Show, createEffect, createMemo, createSignal, flush, onCleanup, onSettled, untrack, type Accessor } from "solid-js";
import { Portal, type JSX } from "@solidjs/web";
import type { PDFDocumentProxy } from "pdfjs-dist";
import { Ic } from "../../ui";
import { ANNOT_KINDS, OUTLINE_INDENT_MOST, ZOOM_PRESETS, annotationGroups, cssOf, currentOutlineRow, outlineRows, type PdfAnnotRow } from "./pdfEditModel";
import type { OutlineItem } from "../adapters/types";
import { thumbDrawer } from "./pdfThumbs";
import { yieldToMenu } from "../../kit/Toast";

export type ZoomPick = "width" | "page" | number;

export const PDF_VIEW_WORDS = {
  zoom: "Zoom",
  fitWidth: "Fit width",
  fitPage: "Fit page",
  thumbnails: "Thumbnails",
  pages: "Pages",
  outline: "Outline",
  annotations: "Annotations",
  page: (n: number) => `Page ${n}`,
  remove: "Delete",
  removeRow: (kind: string, n: number) => `Delete ${kind.toLowerCase()}, page ${n}`,
} as const;

type RailPanel = "pages" | "outline" | "annotations";
const RAIL_TABS: readonly { id: RailPanel; label: string }[] = [
  { id: "pages", label: PDF_VIEW_WORDS.pages },
  { id: "outline", label: PDF_VIEW_WORDS.outline },
  { id: "annotations", label: PDF_VIEW_WORDS.annotations },
];

const RAIL_THUMB_W = 96;

/**
 * The zoom readout (`100%` and a caret): pressed, a menu of presets under it. Keys as a menu's: arrows, Home and End
 * move, Enter or Space chooses, Escape or Tab closes and gives the keys back to the readout. The menu is drawn in
 * `host` (the PDF view's root), never inside a row that scrolls or fades at its edge.
 */
export function PdfZoomMenu(props: { zoom: Accessor<number>; fit: Accessor<"width" | "page" | null>; onPick: (p: ZoomPick) => void; host: () => HTMLElement | undefined }): JSX.Element {
  const [open, setOpen] = createSignal(false, { ownedWrite: true });
  const [at, setAt] = createSignal<{ left: number; top: number; up: boolean }>({ left: 0, top: 0, up: false }, { ownedWrite: true });
  let button: HTMLButtonElement | undefined;
  let menu: HTMLDivElement | undefined;
  const items = (): HTMLButtonElement[] => (menu ? [...menu.querySelectorAll<HTMLButtonElement>("[role='menuitemradio']")] : []);
  const checked = (p: ZoomPick) => (typeof p === "number" ? props.fit() === null && Math.abs(props.zoom() - p) < 0.005 : props.fit() === p);

  /** Under the readout, kept inside the view; over it when the view has no room below. */
  const place = () => {
    const host = props.host();
    if (!button || !host) return;
    const b = button.getBoundingClientRect();
    const h = host.getBoundingClientRect();
    const mw = menu?.offsetWidth ?? 160;
    const mh = menu?.offsetHeight ?? 320;
    const up = b.bottom + 4 + mh > h.bottom && b.top - 4 - mh >= h.top;
    const left = Math.max(4, Math.min(b.left - h.left, h.width - mw - 4));
    setAt({ left, top: up ? b.top - h.top - 4 - mh : b.bottom - h.top + 4, up });
  };
  const show = (focus: "checked" | "first" | "last") => {
    setOpen(true);
    queueMicrotask(() => {
      place();
      const all = items();
      const to = focus === "last" ? all.at(-1) : focus === "first" ? all[0] : (all.find((b) => b.getAttribute("aria-checked") === "true") ?? all[0]);
      to?.focus({ preventScroll: true });
    });
  };
  const close = (refocus: boolean) => {
    if (!untrack(open)) return;
    setOpen(false);
    if (refocus) button?.focus({ preventScroll: true });
  };
  const pick = (p: ZoomPick) => {
    props.onPick(p);
    close(true);
  };

  // Drawn in the view with no popover: the toasts step aside for it where it meets them, and come back as it closes.
  createEffect(
    () => open() && !!props.host(),
    (shown) => {
      if (!shown || !menu?.isConnected) return;
      return yieldToMenu(menu);
    },
  );

  // A press anywhere else closes it; so does the view going away.
  createEffect(open, (o) => {
    if (!o || typeof document === "undefined") return;
    const away = (e: PointerEvent) => {
      const t = e.target as Node | null;
      if (t && (menu?.contains(t) || button?.contains(t))) return;
      close(false);
    };
    const moved = () => place();
    document.addEventListener("pointerdown", away, true);
    globalThis.addEventListener?.("resize", moved);
    return () => {
      document.removeEventListener("pointerdown", away, true);
      globalThis.removeEventListener?.("resize", moved);
    };
  });

  const onMenuKey = (e: KeyboardEvent) => {
    const all = items();
    const now = all.indexOf(document.activeElement as HTMLButtonElement);
    const to = (i: number) => all[(i + all.length) % all.length]?.focus({ preventScroll: true });
    if (e.key === "ArrowDown") to(now + 1);
    else if (e.key === "ArrowUp") to(now - 1);
    else if (e.key === "Home") to(0);
    else if (e.key === "End") to(all.length - 1);
    else if (e.key === "Escape") close(true);
    else if (e.key === "Tab") return close(true);
    else return;
    e.preventDefault();
    e.stopPropagation();
  };

  const presets: { p: ZoomPick; label: string }[] = [
    { p: "width", label: PDF_VIEW_WORDS.fitWidth },
    { p: "page", label: PDF_VIEW_WORDS.fitPage },
    ...ZOOM_PRESETS.map((z) => ({ p: z as ZoomPick, label: `${Math.round(z * 100)}%` })),
  ];

  return (
    <>
      <button
        type="button"
        class="dla-tool dla-zoom pdfe-zoom-pick"
        aria-label={`${PDF_VIEW_WORDS.zoom} ${Math.round(props.zoom() * 100)}%`}
        title={PDF_VIEW_WORDS.zoom}
        aria-haspopup="menu"
        aria-expanded={open() ? "true" : "false"}
        ref={(el) => (button = el)}
        onClick={() => (untrack(open) ? close(false) : show("checked"))}
        onKeyDown={(e) => {
          if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
          e.preventDefault();
          e.stopPropagation();
          show(e.key === "ArrowDown" ? "first" : "last");
        }}
      >
        <span class="pdfe-zoom-val">{`${Math.round(props.zoom() * 100)}%`}</span>
        <Ic i="i-down" class="pdfe-ic" />
      </button>
      <Show when={open() && props.host()}>
        {(host) => (
          <Portal mount={host()}>
            <div class="pdfe-menu" role="menu" aria-label={PDF_VIEW_WORDS.zoom} data-up={at().up ? "" : undefined} style={{ left: `${at().left}px`, top: `${at().top}px` }} ref={(el) => (menu = el)} onKeyDown={onMenuKey}>
              <For each={presets}>
                {(x, i) => (
                  <>
                    <Show when={i() === 2}>
                      <span class="pdfe-menu-sep" role="separator" />
                    </Show>
                    <button type="button" role="menuitemradio" class="pdfe-menu-item" aria-checked={checked(x.p) ? "true" : "false"} tabindex="-1" onClick={() => pick(x.p)}>
                      <span class="pdfe-menu-tick" aria-hidden="true">
                        <Ic i="i-check" class="pdfe-ic" />
                      </span>
                      {x.label}
                    </button>
                  </>
                )}
              </For>
            </div>
          </Portal>
        )}
      </Show>
    </>
  );
}

/** The Thumbnails rail's toggle: a glyph in the view's row, pressed while the rail is open. */
export function PdfRailToggle(props: { open: boolean; onToggle: () => void }): JSX.Element {
  return (
    <button type="button" class="dla-tool is-icon pdfe-rail-toggle" aria-label={PDF_VIEW_WORDS.thumbnails} title={PDF_VIEW_WORDS.thumbnails} aria-pressed={props.open ? "true" : "false"} aria-controls="pdfe-rail" onClick={() => props.onToggle()}>
      <Ic i="i-thumbs" class="pdfe-ic" />
    </button>
  );
}

/**
 * The Thumbnails rail: every page small, its number under it, the page shown marked; a press goes there. Thumbnails
 * are drawn only as they scroll into view (a 2,000-page PDF draws the dozen in sight). Escape closes it.
 *
 * A PDF with bookmarks (its outline) or annotations gets Acrobat's panels at the rail's head as one flat segmented
 * switch: Pages, Outline (where there are bookmarks) and Annotations (where there is a mark at all). Outline lists the
 * bookmarks by depth, the chapter being read marked; a press goes to its page. Annotations lists every mark by page
 * (`p. 2`), its kind and its words: a press goes to its page and, while editing, chooses it; `onDelete` (editing)
 * deletes one. A PDF with neither draws no switch at all.
 */
export function PdfThumbRail(props: {
  doc: Accessor<PDFDocumentProxy | null>;
  page: Accessor<number>;
  go: (i: number) => void;
  onClose: () => void;
  outline?: Accessor<readonly OutlineItem[]>;
  annotations?: Accessor<readonly PdfAnnotRow[]>;
  /** The mark chosen on the page (its row marked). */
  chosen?: Accessor<string | null>;
  onPick?: (row: PdfAnnotRow) => void;
  /** Deletes a row's mark (one undo step); left out, or `canDelete` false, the list has no delete. */
  onDelete?: (row: PdfAnnotRow) => Promise<unknown>;
  canDelete?: Accessor<boolean>;
}): JSX.Element {
  let list: HTMLOListElement | undefined;
  let tree: HTMLOListElement | undefined;
  let marks: HTMLDivElement | undefined;
  let tablist: HTMLDivElement | undefined;
  const count = () => props.doc()?.numPages ?? 0;
  const thumbs = thumbDrawer(props.doc, RAIL_THUMB_W, () => list ?? null);
  const rows = createMemo(() => outlineRows(props.outline?.() ?? [], count() || Infinity));
  const annots = createMemo(() => props.annotations?.() ?? []);
  const groups = createMemo(() => annotationGroups(annots()));
  // A one-page PDF opened for its marks: Annotations first (Pages has one thumbnail to show).
  const [panel, setPanel] = createSignal<RailPanel>(untrack(() => (count() === 1 && annots().length > 0 ? "annotations" : "pages")), { ownedWrite: true });
  /** The panels there are: Pages always, Outline and Annotations where they have something to list (the same tab
   * each time, so a tab keeps the keys while the lists change). */
  const tabs = createMemo(() => RAIL_TABS.filter((t) => t.id === "pages" || (t.id === "outline" ? rows().length > 0 : annots().length > 0)));
  const showing = createMemo<RailPanel>(() => (tabs().some((t) => t.id === panel()) ? panel() : "pages"));
  const current = createMemo(() => currentOutlineRow(rows(), props.page()));
  const deletable = (r: PdfAnnotRow) => !!props.onDelete && r.deletable && (props.canDelete?.() ?? false);
  /** A row's mark deleted; the keys go to the row now in its place (the one after, else before, else the switch). */
  const remove = (r: PdfAnnotRow, at: number) => {
    void props.onDelete?.(r).then(() => {
      flush();
      const left = marks ? [...marks.querySelectorAll<HTMLElement>(".pdfe-annot-go")] : [];
      // The row now in its place; else the switch (Annotations gone, its tab with it); else the page shown in Pages (the
      // switch gone too). Never nothing: the keys stay in the rail. A rail closed with its last mark gives them to the
      // page (the adapter).
      const to = [left[Math.min(at, left.length - 1)], tablist?.isConnected ? tablist.querySelector<HTMLElement>("[aria-selected='true']") : null, list?.querySelector<HTMLElement>("[data-current] button")].find((el) => el?.isConnected);
      to?.focus({ preventScroll: true });
    });
  };
  onCleanup(() => thumbs.dispose());
  createEffect(props.doc, () => thumbs.redraw());
  // The page shown stays in sight in the rail.
  // Never returned: `scrollIntoView` gives a promise in current browsers, and a lifecycle callback's return is its cleanup.
  const keepInSight = (i: number): void => {
    void list?.querySelector<HTMLElement>(`[data-page="${i}"]`)?.scrollIntoView?.({ block: "nearest" });
  };
  createEffect(props.page, (i) => {
    queueMicrotask(() => keepInSight(i));
  });
  // Back on Pages, the page shown is in sight again (its list kept its place, hidden, while another panel stood).
  createEffect(showing, (v) => {
    const host = v === "outline" ? tree : v === "annotations" ? marks : undefined;
    if (v !== "pages") return void queueMicrotask(() => void host?.querySelector<HTMLElement>("[aria-current]")?.scrollIntoView?.({ block: "nearest" }));
    queueMicrotask(() => keepInSight(untrack(props.page)));
  });
  onSettled(() => {
    keepInSight(untrack(props.page));
  });
  /** The tabs' keys, as a tab list's: the arrows, Home and End move between them and choose. */
  const tabKey = (e: KeyboardEvent) => {
    if (e.isComposing || e.keyCode === 229) return;
    const all = untrack(tabs);
    const at = all.findIndex((t) => t.id === untrack(showing));
    const to = e.key === "ArrowRight" || e.key === "ArrowDown" ? at + 1 : e.key === "ArrowLeft" || e.key === "ArrowUp" ? at - 1 : e.key === "Home" ? 0 : e.key === "End" ? all.length - 1 : null;
    if (to === null) return;
    e.preventDefault();
    const t = all[(to + all.length) % all.length]!;
    setPanel(t.id);
    (e.currentTarget as HTMLElement).querySelector<HTMLElement>(`[data-tab="${t.id}"]`)?.focus();
  };
  const switched = () => tabs().length > 1;
  return (
    <nav
      class="pdfe-rail"
      id="pdfe-rail"
      aria-label={PDF_VIEW_WORDS.thumbnails}
      data-outline={rows().length > 0 ? "" : undefined}
      data-annots={annots().length > 0 ? "" : undefined}
      onKeyDown={(e) => {
        if (e.key !== "Escape" || e.isComposing || e.keyCode === 229) return;
        e.preventDefault();
        e.stopPropagation();
        props.onClose();
      }}
    >
      <Show when={switched()}>
        <div class="pdfe-rail-tabs" role="tablist" aria-label={PDF_VIEW_WORDS.thumbnails} onKeyDown={tabKey} ref={(el) => (tablist = el)}>
          <For each={tabs()}>
            {(t) => (
              <button
                type="button"
                role="tab"
                class="pdfe-chip pdfe-rail-tab"
                id={`pdfe-rail-tab-${t.id}`}
                data-tab={t.id}
                aria-selected={showing() === t.id ? "true" : "false"}
                aria-controls={`pdfe-rail-${t.id}`}
                tabindex={showing() === t.id ? 0 : -1}
                title={t.label}
                onClick={() => setPanel(t.id)}
              >
                {t.label}
              </button>
            )}
          </For>
        </div>
      </Show>
      <ol class="pdfe-rail-list" id="pdfe-rail-pages" role={switched() ? "tabpanel" : undefined} aria-labelledby={switched() ? "pdfe-rail-tab-pages" : undefined} hidden={showing() !== "pages"} ref={(el) => (list = el)}>
        <For each={Array.from({ length: count() }, (_, i) => i)}>
          {(i) => (
            <li class="pdfe-rail-item" data-page={i} data-current={props.page() === i ? "" : undefined}>
              <button type="button" class="pdfe-rail-page" aria-label={`Page ${i + 1}`} aria-current={props.page() === i ? "page" : undefined} onClick={() => props.go(i)}>
                <canvas ref={(el) => thumbs.watch(el.closest(".pdfe-rail-item") ?? el, i, el)} aria-hidden="true" />
              </button>
              <span class="pdfe-rail-n" aria-hidden="true">
                {i + 1}
              </span>
            </li>
          )}
        </For>
      </ol>
      <Show when={rows().length > 0}>
        <ol class="pdfe-outline" id="pdfe-rail-outline" role="tabpanel" aria-labelledby="pdfe-rail-tab-outline" hidden={showing() !== "outline"} ref={(el) => (tree = el)}>
          <For each={rows()}>
            {(r) => (
              <li class="pdfe-outline-item" style={{ "--pdfe-depth": String(Math.min(r.depth, OUTLINE_INDENT_MOST) - 1) }}>
                <button
                  type="button"
                  class="pdfe-outline-go"
                  data-depth={String(r.depth)}
                  aria-current={current() === r.id ? "location" : undefined}
                  disabled={r.page === null}
                  title={r.title}
                  onClick={() => r.page !== null && props.go(r.page)}
                >
                  <span class="pdfe-outline-title">{r.title}</span>
                  <Show when={r.page !== null}>
                    <span class="pdfe-outline-n" aria-hidden="true">
                      {r.page! + 1}
                    </span>
                  </Show>
                </button>
              </li>
            )}
          </For>
        </ol>
      </Show>
      <Show when={annots().length > 0}>
        <div class="pdfe-annots" id="pdfe-rail-annotations" role="tabpanel" aria-labelledby="pdfe-rail-tab-annotations" hidden={showing() !== "annotations"} ref={(el) => (marks = el)}>
          <For each={groups()} keyed={(g) => g.page}>
            {(g) => (
              <section class="pdfe-annots-group" data-page={g().page}>
                <h3 class="pdfe-annots-p">
                  <span class="pdfe-annots-t">{PDF_VIEW_WORDS.page(g().page + 1)}</span>
                  <span class="pdfe-annots-n" aria-hidden="true">
                    {g().rows.length}
                  </span>
                </h3>
                <ul class="pdfe-annots-list">
                  <For each={g().rows} keyed={(r) => r.id}>
                    {(r) => {
                      const k = () => ANNOT_KINDS[r().kind];
                      const chosen = () => props.chosen?.() === r().id;
                      return (
                        <li class="pdfe-annot" data-annot={r().id} data-current={chosen() ? "" : undefined}>
                          <button
                            type="button"
                            class="pdfe-annot-go"
                            data-kind={r().kind}
                            aria-current={chosen() ? "true" : undefined}
                            title={r().words || k().label}
                            onClick={() => (props.onPick ? props.onPick(untrack(r)) : props.go(untrack(r).page))}
                          >
                            <Ic i={k().icon} class="pdfe-ic" />
                            <span class="pdfe-annot-head">
                              <span class="pdfe-annot-kind">{k().label}</span>
                              <Show when={r().color}>{(c) => <span class="pdfe-annot-dot" aria-hidden="true" style={{ "background-color": cssOf(c()) }} />}</Show>
                            </span>
                            <Show when={r().words}>
                              <span class="pdfe-annot-words">{r().words}</span>
                            </Show>
                          </button>
                          <Show when={deletable(r())}>
                            <button
                              type="button"
                              class="pdfe-annot-del"
                              aria-label={PDF_VIEW_WORDS.removeRow(k().label, r().page + 1)}
                              title={PDF_VIEW_WORDS.remove}
                              onClick={(e) => {
                                const all = marks ? [...marks.querySelectorAll(".pdfe-annot")] : [];
                                remove(untrack(r), Math.max(0, all.indexOf(e.currentTarget.closest(".pdfe-annot")!)));
                              }}
                            >
                              <Ic i="i-trash" class="pdfe-ic" />
                            </button>
                          </Show>
                        </li>
                      );
                    }}
                  </For>
                </ul>
              </section>
            )}
          </For>
        </div>
      </Show>
    </nav>
  );
}
