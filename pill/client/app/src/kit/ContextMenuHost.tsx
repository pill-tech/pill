// Native context menus (Wave N9c), wired to the app: one host, mounted once beside the entity hover card, listening at
// the document for what a right click, the ContextMenu key (or Shift+F10) or a held finger lands on, by the marks the
// surfaces already carry (`contextMenuModel.ts` CTX_TARGETS): an entity chip, a Deliverable's card, a thread's
// row, a project in the rail, a message, an Inbox row (an ask's or a notice's). Each gets its own actions, every one the
// app's real command.
//
// The browser's own menu is left alone with Shift held, in a field or code, over selected words, and on a link inside a
// message or a card. A finger held still on a target gives a little at 160ms and, at 420ms, the device's tap: the menu
// opens beside a lifted preview of what was held, over a blurred scrim. A move past 10px, a second finger, a scroll or a
// lift before then is a scroll, a swipe or a tap as before, never the menu. A message's words are the device's to select:
// a finger held on them, or anywhere while words are selected, is never the menu's (`allowTouchHold`). So are the words
// of a file a notice shows whole (`onFileWords`).

import { Show, createEffect, createSignal, flush, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { getPlatform } from "../platform";
import { go, hashOf, openThread, phone, place } from "../route";
import type { Place } from "../route";
import { the, useRow, useRows } from "../sync";
import "../i18n/catalogs/en/panels";
import "../i18n/catalogs/en/views";
import { t } from "../i18n/t";
import { str } from "../ui";
import { useModel } from "../model";
import { copyEntityId, copyText } from "../clipboard";
import { pin, restore, setAutoSettleSaid, settleSaid, snooze, snoozeSaid, presets, wakeLabel } from "../shell/settle";
import { canSplitPane, openInSplitPane, primary } from "../shell/splitPane";
import { snoozedUntil } from "../shell/grouping";
import { lastTurnAt } from "../shell/threadOrder";
import { MoveTo } from "../thread/MoveTo";
import { openBeside } from "../thread/besideStore";
import { addCite } from "../thread/cites";
import { movedIn } from "../thread/messageable";
import { REF_DRAG_START, menuTookHold, pointerDragging } from "../attach/drag";
import { entityDetail, entityOf, openEntity, resolveEntityDetail, titleNow } from "../attach/entities";
import { KIND_LABEL, agoWords } from "../attach/entityMeta";
import { openView, useViews, viewPlace } from "../views/data";
import { openCustomize } from "../views/openCustomize";
import { pinOf, titleOf } from "../views/model";
import { toggleDeliverablePin } from "../views/pins";
import { copiedWord, copyFailedWord } from "./say";
import { toast } from "./Toast";
import { ContextMenuLayer, POPOVER_MENU, closeContextMenu, contextMenuState, isRtl, openContextMenu, registerSplitOpener, splitOpenerNow, updateContextPreview } from "./ContextMenu";
import type { CtxLine, CtxOpenSpec, CtxPreview } from "./ContextMenu";
import { FILE_VIEW, LINK_ZONE, LONG_PRESS, NATIVE_ZONE, PICTURE, TOUCH_SKIP, allowTouchHold, excerpt, fileKind, findTarget, isMenuKey, mayHijack, menuFromPen, menuFromTouch, movedPast, pressEndsPen, saysTouch, selectable, shortId } from "./contextMenuModel";
import type { CtxHit, CtxKind } from "./contextMenuModel";

type Hit = CtxHit<HTMLElement>;

/** What the menu is built from: its name, its rows, the held finger's preview, and what it is on. */
interface Built {
  label: string;
  lines: CtxLine[];
  preview: CtxPreview | null;
  target: { kind: CtxKind; id: string };
  /** Filled in once the hub answers (a project's counts). */
  later?: () => Promise<CtxPreview | null>;
}

/** A held target taller than this (a long file's card) gives no little shrink: px. */
const PRESS_SHRINK_MAX = 280;
/** How long after a held finger lifts, or the system takes it, the words its long press picked may still come: ms. */
const LATE_PICK_MS = 350;
/** Where a selection is always the person's own: a field they type in. */
const TYPED = 'input, textarea, [contenteditable]:not([contenteditable="false"])';
const urlOf = (p: Place) => `${location.origin}${location.pathname}${location.search}${hashOf(p)}`;
/**
 * The page's selection as it stands, copied: `picked`, words chosen (never a bare caret); `ranges`, what puts it back,
 * a caret too (the composer's, so Quote in reply lands where the person was typing). Nothing at all: no ranges.
 */
interface Sel {
  ranges: Range[];
  picked: boolean;
}
const NO_SEL: Sel = { ranges: [], picked: false };
const selectionNow = (): Sel => {
  const s = typeof window === "undefined" ? null : window.getSelection();
  if (!s || !s.rangeCount) return NO_SEL;
  const picked = !s.isCollapsed && !!s.toString().trim();
  const ranges = Array.from({ length: picked ? s.rangeCount : 1 }, (_, i) => s.getRangeAt(i).cloneRange());
  return { ranges, picked };
};
/** Selected words inside the target: the browser's own menu (Copy) is the one for them. A caret is never words. */
const selectedIn = (el: Element, sel: Sel) => sel.picked && sel.ranges.some((r) => !r.collapsed && r.intersectsNode(el));
/** Puts a selection back as it was (none, a caret, or the words chosen before the press). */
const selectAgain = (sel: Sel) => {
  const s = window.getSelection();
  if (!s) return;
  s.removeAllRanges();
  for (const r of sel.ranges) {
    if (!r.startContainer.isConnected) continue;
    try {
      s.addRange(r);
    } catch {}
  }
};
/** Lets go of words the device's long press picked, with a caret from before the hold put back; what is typed in stays. */
const dropPick = (before: Sel) => {
  const s = window.getSelection();
  if (!s || s.isCollapsed) return;
  const typed = (n: Node | null) => (n instanceof Element ? n : n?.parentElement)?.closest(TYPED);
  if (typed(s.anchorNode) && typed(s.focusNode)) return;
  // Carets alone: words put back would be told as picked again, and again.
  selectAgain({ ranges: before.ranges.filter((r) => r.collapsed), picked: false });
};
const threadOnScreen = (): string | null => {
  const s = place().screen;
  return s.kind === "thread" ? s.id : null;
};

/**
 * A window of its own: the desktop app's, else the browser's (a browser, or a web app installed on a computer). Never
 * the phone app, and never a web app on a phone's or a tablet's home screen: its new window is the browser's, with its
 * own storage, not paired.
 */
type DesktopOpener = { openWindow?: (url: string) => unknown };
const desktopOpener = (): DesktopOpener | undefined => (globalThis as { __PILL_DESKTOP__?: DesktopOpener }).__PILL_DESKTOP__;
const mobileHomeScreen = (): boolean => {
  if (typeof window === "undefined") return false;
  if ((navigator as { standalone?: boolean }).standalone === true) return true;
  const media = (q: string) => typeof window.matchMedia === "function" && window.matchMedia(q).matches;
  return media("(display-mode: standalone)") && media("(pointer: coarse)") && !media("(any-pointer: fine)");
};
function canOpenWindow(): boolean {
  if (typeof desktopOpener()?.openWindow === "function") return true;
  const p = getPlatform();
  return !p.connectOnly && p.kind === "web" && !mobileHomeScreen();
}
function openWindow(url: string): void {
  const d = desktopOpener();
  if (typeof d?.openWindow === "function") return void d.openWindow(url);
  window.open(url, "_blank", "noopener,noreferrer");
}

async function copyLinkOf(p: Place): Promise<void> {
  toast((await copyText(urlOf(p))) ? t("panels.kit.menu.linkCopied") : copyFailedWord());
}

/**
 * A link's rows: Copy link, Copy ID (`also`, a thread's), Open in new window, and Open in split pane: a registered
 * opener's where there is one, else a thread's own split (Wave N12, `shell/splitPane.ts`) where the row's More offers
 * it too: never settled, two panes fit, a thread is on screen and this is another.
 */
function linkRows(p: Place, split?: { kind: "thread" | "deliverable"; id: string; settled?: boolean }, also: CtxLine[] = []): CtxLine[] {
  const rows: CtxLine[] = [{ id: "copy-link", label: t("panels.kit.menu.copyLink"), icon: "i-link", run: () => void copyLinkOf(p) }, ...also];
  if (canOpenWindow()) rows.push({ id: "new-window", label: t("panels.kit.menu.newWindow"), icon: "i-open", run: () => openWindow(urlOf(p)) });
  const opener = split ? splitOpenerNow() : null;
  if (opener && split) rows.push({ id: "split", label: t("panels.kit.menu.split"), icon: "i-beside", run: () => opener({ kind: split.kind, id: split.id, project: p.project }) });
  else if (split?.kind === "thread" && !split.settled && canSplitPane() && !!primary() && primary()!.id !== split.id) {
    const id = split.id;
    rows.push({ id: "split", label: t("panels.kit.menu.split"), icon: "i-beside", run: () => void openInSplitPane(id, p.project) });
  }
  return rows;
}

/** A message's words as it reads, without its header, its time, its buttons or its cards. */
function wordsOf(el: HTMLElement): string {
  const parts = el.matches("article.ag") ? [...el.querySelectorAll<HTMLElement>(":scope > .txb")] : [el];
  const out: string[] = [];
  for (const part of parts) {
    const c = part.cloneNode(true) as HTMLElement;
    // A chip reads as its words (its title, else its id) before buttons go: "See <thread> for the address". Its title
    // alone (`.echt`), never its status word beside it (`.echs`: Running, Done).
    c.querySelectorAll<HTMLElement>("[data-entity]").forEach((n) => {
      const title = (n.querySelector(".echt")?.textContent ?? "").replace(/\s+/g, " ").trim();
      n.querySelectorAll(".sr, .echs, [aria-hidden='true'], svg").forEach((x) => x.remove());
      n.replaceWith(title || (n.textContent ?? "").replace(/\s+/g, " ").trim() || n.dataset.entity || "");
    });
    c.querySelectorAll("h3, .sr, .txs, .ag-tl, button, time, svg, [aria-hidden='true'], .dlc-list, .act, .sys, style, script").forEach((n) => n.remove());
    c.querySelectorAll("p, li, div, pre, h1, h2, h4, h5, h6, tr, blockquote").forEach((n) => n.append("\n"));
    c.querySelectorAll("br").forEach((n) => n.replaceWith("\n"));
    const text = (c.textContent ?? "").replace(/[ \t]+\n/g, "\n").replace(/\n{3,}/g, "\n\n").trim();
    if (text) out.push(text);
  }
  return out.join("\n\n");
}

/** The time an element says (`<time datetime>`), or 0. */
const timeIn = (el: Element): number => {
  const at = Date.parse(el.querySelector("time[datetime]")?.getAttribute("datetime") ?? "");
  return Number.isFinite(at) ? at : 0;
};

export function ContextMenuHost(): JSX.Element {
  const m = useModel();
  const views = useViews();
  // Watched, not peeked: the roles `autoSettles` reads and the thread on screen a message's project comes from.
  const roles = useRows("role", () => ({ kind: "role" }));
  const activeThread = useRow("thread", threadOnScreen);
  // Move to…: the shared sheet, drawn once a thread's Move to is first picked, kept for its close.
  const [moveFor, setMoveFor] = createSignal<{ thread: string; title: string; current: string | null } | null>(null, { ownedWrite: true });
  const [moveOpen, setMoveOpen] = createSignal(false, { ownedWrite: true });
  const projectName = (id: string | null | undefined) => (id ? str(m.projects().find((p) => p.id === id)?.name) : "");
  // Don't auto settle (`thread.set_auto_settle`): offered as the thread's own More offers it (Thread.tsx `autoSettles`),
  // while the workspace settles quiet threads, on one its sweep would settle (`auto_settle::listed`): never a routine's
  // or a channel's, a hidden check-in, a helper, a thread tagged for a contact or the member's assistant thread; in a
  // project, one with no role or Hive's, or the member's own moved in from Home in a workspace role (`movedIn`).
  const autoSettles = (id: string, r: Row | null | undefined): boolean => {
    const ws = m.workspace();
    if (!r || typeof ws?.auto_settle_after_ms !== "number") return false;
    const origin = r.origin as Row | null | undefined;
    const kind = str(origin?.kind);
    if (kind === "routine" || kind === "channel" || !!origin?.hidden || str((r.parent as Row | null | undefined)?.as) === "helper" || r.assistant != null) return false;
    if (str(ws.assistant_thread) === id) return false;
    const roleId = str(r.role);
    const role = roleId ? (roles().find((x) => str(x.id) === roleId) ?? null) : null;
    const hive = !roleId || (str(role?.id) === roleId && role?.project_role === "hive");
    return !str(r.project) || hive || movedIn(kind, r.outcomes, str((role?.scope as Row | null | undefined)?.kind) === "workspace");
  };

  // ── The rows of each kind ──────────────────────────────────────────────────────────────────────────────────────

  const forThread = (el: HTMLElement): Built | null => {
    const id = el.dataset.rowId || el.dataset.threadId || "";
    if (!id) return null;
    const row = the().row("thread", id);
    const title = str(row?.title).trim() || el.querySelector(".tt, .ttl, .name")?.textContent?.trim() || el.textContent?.trim().split("\n")[0] || t("common.thread");
    const project = str(row?.project) || null;
    const settled = str(row?.state) === "archived";
    const pinned = row?.pinned === true;
    const until = snoozedUntil(row, Date.now());
    const working = str(row?.state) === "running";
    const at = threadOnScreen() === id;
    const p: Place = { project, screen: { kind: "thread", id } };
    const lines: CtxLine[] = [];
    // From the sidebar's list, no step down from the screen beside it (`GoOpts.under`).
    const inPane = !!el.closest?.(".main");
    if (!at) lines.push({ id: "open", label: t("common.open"), icon: "i-go", run: () => openThread(id, project, inPane ? undefined : { under: null }) });
    if (!settled) lines.push({ id: "pin", label: pinned ? t("common.unpin") : t("common.pin"), icon: "i-pin", run: () => void pin(id, !pinned) });
    lines.push({
      id: "move",
      label: t("panels.kit.menu.move"),
      icon: "i-swap",
      run: () => {
        setMoveFor({ thread: id, title, current: project });
        setMoveOpen(true);
      },
    });
    if (!settled) {
      // Snooze's times, as the row's More has them: Unsnooze first while it sleeps, then a time to sleep it again.
      const times: CtxLine[] = presets(Date.now()).map((c) => ({ id: `snooze:${c.id}`, label: c.label, hint: wakeLabel(c.until), run: () => snoozeSaid([id], presets(Date.now()).find((x) => x.id === c.id)?.until ?? c.until, title) }));
      const wake: CtxLine[] = until ? [{ id: "unsnooze", label: t("panels.kit.menu.unsnooze"), hint: wakeLabel(until), run: () => void snooze(id, null) }, "-"] : [];
      lines.push({ id: "snooze", label: t("common.snooze"), icon: "i-clock", hint: until ? wakeLabel(until) : undefined, sub: [...wake, ...times] });
      lines.push({ id: "settle", label: t("common.settle"), icon: "i-check", run: () => settleSaid(id, title) });
      if (autoSettles(id, row)) {
        const kept = row?.no_auto_settle === true;
        lines.push({ id: "no-auto-settle", label: t("panels.kit.menu.noAutoSettle"), icon: "i-pause", checked: kept, run: () => setAutoSettleSaid(id, kept) });
      }
    } else lines.push({ id: "restore", label: t("common.restore"), icon: "i-undo", run: () => void restore(id) });
    const copyId: CtxLine = { id: "copy-id", label: t("common.copyId"), icon: "i-copy", run: () => void copyEntityId("thread", id) };
    lines.push("-", ...linkRows(p, { kind: "thread", id, settled }, [copyId]));
    const state = settled ? t("common.settled") : until ? t("common.snoozed") : working ? t("common.working") : pinned ? t("panels.kit.menu.pinned") : "";
    const last = row ? lastTurnAt(row) : 0;
    return {
      label: t("panels.kit.menu.ofThread", { title }),
      lines,
      target: { kind: "thread", id },
      preview: { kind: project ? t("common.discussion") : t("common.thread"), title, chips: [projectName(project), state].filter(Boolean), time: until ? wakeLabel(until) : agoWords(last) },
    };
  };

  const forProject = (el: HTMLElement): Built | null => {
    const id = el.dataset.project ?? "";
    if (!id) return null;
    const name = projectName(id) || el.getAttribute("title") || t("common.project");
    const p: Place = { project: id, screen: { kind: "none" } };
    const counts = (): CtxPreview["counts"] => {
      const c = entityDetail(id)?.counts;
      if (!c) return undefined;
      const n = (v: unknown) => (typeof v === "number" && Number.isFinite(v) ? v : null);
      const cells = [
        { label: t("panels.kit.menu.openOutcomes"), value: n(c.outcomes_open) },
        { label: t("panels.kit.menu.working"), value: n(c.threads_running) },
        { label: t("common.inbox"), value: n(c.asks_open) },
      ].filter((x): x is { label: string; value: number } => x.value !== null);
      return cells.length ? cells : undefined;
    };
    const preview = (): CtxPreview => ({ kind: t("common.project"), title: name, counts: counts() });
    return {
      label: t("panels.kit.menu.ofProject", { name }),
      lines: [
        { id: "open", label: t("panels.kit.menu.openProject"), icon: "i-go", run: () => go(p) },
        { id: "new", label: t("common.newDiscussion"), icon: "i-compose", run: () => go({ project: id, screen: { kind: "new" } }) },
        "-",
        ...linkRows(p),
      ],
      target: { kind: "project", id },
      preview: preview(),
      later: counts() ? undefined : () => resolveEntityDetail(id).then(() => (counts() ? preview() : null)),
    };
  };

  const forDeliverable = (el: HTMLElement): Built | null => {
    const id = el.dataset.deliverable ?? "";
    if (!id) return null;
    const name = el.querySelector(".dlc-name, .dlc-folded-n")?.textContent?.trim() || t("common.deliverable");
    const rev = el.querySelector(".dlc-rev")?.textContent?.trim() || (el.querySelector(".dlc-folded-r") ? t("panels.kit.menu.earlier") : "");
    const notes = el.querySelector(".dlc-notes")?.textContent?.trim() ?? "";
    const thread = threadOnScreen();
    const project = place().project;
    const p: Place = { project, screen: { kind: "deliverable", id } };
    const pinned = pinOf(views(), id, project)?.status === "pinned";
    const lines: CtxLine[] = [];
    if (thread && !phone()) lines.push({ id: "beside", label: t("panels.kit.menu.beside"), icon: "i-beside", run: () => void openBeside(thread, { target: { kind: "deliverable", id } }) });
    lines.push(
      { id: "expanded", label: t("panels.kit.menu.expanded"), icon: "i-full", run: () => go(p) },
      { id: "pin", label: pinned ? t("panels.kit.menu.unpinSidebar") : t("panels.kit.menu.pinSidebar"), icon: "i-pin", run: () => void toggleDeliverablePin(views, id, project, !pinned) },
      "-",
      ...linkRows(p, { kind: "deliverable", id }),
    );
    return {
      label: t("panels.kit.menu.ofFile", { name }),
      lines,
      target: { kind: "deliverable", id },
      preview: { kind: fileKind(name), title: name, chips: [rev, notes].filter(Boolean) },
    };
  };

  const forMessage = (el: HTMLElement): Built | null => {
    const key = el.dataset.k ?? "";
    const thread = threadOnScreen();
    if (!key || !thread) return null;
    const words = wordsOf(el);
    const mine = el.matches("article.me");
    const head = el.querySelector("h3.hd");
    const sender = mine ? t("common.you") : [...(head?.childNodes ?? [])].filter((n) => n.nodeType === 3).map((n) => n.textContent ?? "").join("").trim() || t("panels.kit.menu.agent");
    const project = str(activeThread()?.project) || place().project;
    const p: Place = { project, screen: { kind: "thread", id: thread } };
    // Quote in reply only where the thread takes a message: its composer is on screen.
    const composer = () => el.closest(".th")?.querySelector<HTMLElement>(".cmp [contenteditable='true'], .cmp textarea") ?? null;
    const lines: CtxLine[] = [];
    if (words) lines.push({ id: "copy", label: t("panels.kit.menu.copyMessage"), icon: "i-copy", run: () => void copyText(words).then((ok) => toast(ok ? copiedWord() : copyFailedWord())) });
    if (words && composer())
      lines.push({
        id: "quote",
        label: t("panels.kit.menu.quote"),
        icon: "i-bubble",
        run: () => {
          addCite(thread, excerpt(words, 600), "");
          composer()?.focus({ preventScroll: true });
        },
      });
    lines.push({ id: "copy-link", label: t("panels.kit.menu.copyLink"), icon: "i-link", run: () => void copyLinkOf(p) });
    const at = timeIn(el);
    return {
      label: t("panels.kit.menu.ofMessage", { sender }),
      lines,
      target: { kind: "message", id: key },
      preview: { kind: t("panels.kit.menu.message"), title: sender, time: agoWords(at), excerpt: excerpt(words, 240) },
    };
  };

  const forEntity = (el: HTMLElement): Built | null => {
    const id = el.dataset.entity ?? "";
    const raw = el.dataset.kind ?? "";
    if (!id || !raw) return null;
    const kind = raw === "task" ? "item" : raw;
    const known = entityDetail(id) ?? entityOf(id) ?? null;
    const title = str(known?.title) || titleNow(id) || el.textContent?.trim() || KIND_LABEL[kind] || t("panels.kit.menu.reference");
    const project = known?.project || (kind === "thread" ? str(the().row("thread", id)?.project) || null : null);
    const where: Place | null =
      kind === "project" ? { project: id, screen: { kind: "none" } } : kind === "thread" ? { project, screen: { kind: "thread", id } } : kind === "outcome" && project ? { project, screen: { kind: "outcome", id } } : null;
    const lines: CtxLine[] = [{ id: "open", label: t("common.open"), icon: "i-go", run: () => void openEntity(kind, id) }];
    if (where && canOpenWindow()) lines.push({ id: "new-window", label: t("panels.kit.menu.newWindow"), icon: "i-open", run: () => openWindow(urlOf(where)) });
    lines.push("-", {
      id: "copy-id",
      label: t("common.copyId"),
      icon: "i-copy",
      run: () => {
        const as = kind === "item" ? "task" : kind === "thread" || kind === "outcome" || kind === "ask" || kind === "notice" ? kind : null;
        if (as) void copyEntityId(as, id);
        else void copyText(id).then((ok) => toast(ok ? t("panels.kit.menu.idCopied") : t("common.kit.menu.idNotCopied")));
      },
    });
    if (where) lines.push({ id: "copy-link", label: t("panels.kit.menu.copyLink"), icon: "i-link", run: () => void copyLinkOf(where) });
    return {
      label: t("panels.kit.menu.of", { title }),
      lines,
      target: { kind: "entity", id },
      preview: { kind: KIND_LABEL[kind] ?? t("panels.kit.menu.reference"), title, chips: [str(known?.project_name) || projectName(project)].filter(Boolean), badge: shortId(id) },
    };
  };

  /** An Inbox row, an ask's or a notice's: opened as a press on the row opens it (its page, or its sheet), and its ID. */
  const forInbox = (el: HTMLElement): Built | null => {
    const kind = el.dataset.ask ? "ask" : el.dataset.notice ? "notice" : el.dataset.kind === "ask" || el.dataset.kind === "notice" ? el.dataset.kind : null;
    const id = el.dataset.ask || el.dataset.notice || el.dataset.entry || "";
    if (!kind || !id) return null;
    const title = entityOf(id)?.title || titleNow(id) || KIND_LABEL[kind]!;
    return {
      label: t("panels.kit.menu.of", { title }),
      lines: [
        { id: "open", label: t("common.open"), icon: "i-go", run: () => el.click() },
        "-",
        { id: "copy-id", label: t("common.copyId"), icon: "i-copy", run: () => void copyEntityId(kind, id) },
      ],
      target: { kind: "inbox", id },
      preview: null,
    };
  };

  /** A View's row in the sidebar: opened, customized, and its link. */
  const forView = (el: HTMLElement): Built | null => {
    const v = views().find((x) => x.id === el.dataset.view);
    if (!v) return null;
    const title = titleOf(v);
    return {
      label: t("panels.kit.menu.of", { title }),
      lines: [
        { id: "open", label: t("common.open"), icon: "i-go", run: () => openView(v) },
        { id: "customize", label: t("views.customize.customize"), icon: "i-edit", run: () => openCustomize(v) },
        "-",
        ...linkRows(viewPlace(v)),
      ],
      target: { kind: "view", id: v.id },
      preview: { kind: t("common.view"), title, chips: [projectName(v.project)].filter(Boolean) },
    };
  };

  const build = (hit: Hit): Built | null => {
    switch (hit.kind) {
      case "thread":
        return forThread(hit.el);
      case "project":
        return forProject(hit.el);
      case "deliverable":
        return forDeliverable(hit.el);
      case "message":
        return forMessage(hit.el);
      case "entity":
        return forEntity(hit.el);
      case "inbox":
        return forInbox(hit.el);
      case "view":
        return forView(hit.el);
    }
  };

  /** Opens the menu for a target: at a point, from the keyboard, or under a finger. False when it has no rows. */
  const openFor = (hit: Hit, how: { x: number; y: number; touch?: boolean; keyboard?: boolean }): boolean => {
    const b = build(hit);
    if (!b || !b.lines.some((l) => l !== "-")) return false;
    const r = hit.el.getBoundingClientRect();
    const spec: CtxOpenSpec = {
      label: b.label,
      lines: b.lines,
      x: how.x,
      y: how.y,
      touch: how.touch,
      keyboard: how.keyboard,
      anchor: { left: r.left, top: r.top, width: r.width, height: r.height },
      preview: b.preview,
      target: b.target,
    };
    // One menu at a time: a palm's hold still counting under a pen's or a mouse's menu never opens its own over it.
    unarm();
    const seq = openContextMenu(spec);
    if (how.touch && b.later) void b.later().then((pv) => pv && updateContextPreview(seq, pv), () => undefined);
    return true;
  };

  // ── A held finger ─────────────────────────────────────────────────────────────────────────────────────────────

  /**
   * The finger held now: where it came down (`x`, `y`), on what (`hit`), the element it pressed (`down`: a row's swipe
   * hears its cancel there), and where the target stood then (`top`, `left`: a scroll that moves it lets go).
   */
  let press: {
    id: number;
    x: number;
    y: number;
    hit: Hit;
    down: Element;
    /** The selection before the hold (a composer's caret): put back as the menu opens, for Quote in reply. */
    sel: Sel;
    top: number;
    left: number;
    pre: ReturnType<typeof setTimeout>;
    commit: ReturnType<typeof setTimeout>;
  } | null = null;
  /** The selection before a right click's press: a Mac picks the word under the pointer before it sends the menu. */
  let rightDown: { at: number; sel: Sel } | null = null;
  /**
   * The selection before a pen's press on a target (`el`), and when the pen lifted (ms, Date.now(); null while down):
   * Chromium picks the word under a long press before it sends the menu. Never a message's, nor a notice's file's: a pen
   * selects their words.
   */
  let penDown: { id: number; el: HTMLElement; sel: Sel; lifted: number | null } | null = null;
  /** The pen on the screen now, wherever it came down: a finger beside it is a palm, and holds nothing. */
  let penHeld: number | null = null;
  /** Until when the lifting finger's click, and the OS's own long-press menu, are the menu's (ms, Date.now()). */
  let swallowUntil = 0;
  /**
   * The finger that opened the menu, until it lifts; then until when the click its lift sends is swallowed, wherever it
   * lands: a column moved up to fit puts a row under the finger, and a lift is never a pick (ms, Date.now()).
   */
  let heldFinger: number | null = null;
  let liftClickUntil = 0;
  /** The selection from before the hold, put back again past the device's own long-press pick (its word, after 420ms). */
  let heldSel: Sel | null = null;
  /** A held finger the window lost sight of (`onLeave`): its lift's click is still no pick. */
  let lostFinger: number | null = null;
  /** Until when words picked late by a hold that has ended are let go (`LATE_PICK_MS`; ms, Date.now()). */
  let latePickUntil = 0;
  let lastPointer = "";
  let lastTouchDown = 0;
  let keyedAt = 0;
  let cancelling = false;
  /** For the tests only: why the last right click left the browser its own menu (or "opened"). */
  const TESTING = !!(globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__;
  let why = "";
  const said = (w: () => string) => {
    if (TESTING) why = w();
  };

  /** Whether `t` is among the words of a file a notice shows whole: never its bar or its cells (no selection), nor a picture. */
  const onFileWords = (hit: Hit, t: Element): boolean => {
    if (hit.kind !== "deliverable" || !hit.el.matches(FILE_VIEW) || t.closest(PICTURE)) return false;
    const said: string[] = [];
    for (let n: Element | null = t; n && hit.el.contains(n); n = n.parentElement) {
      const s = getComputedStyle(n);
      said.push(s.userSelect || s.getPropertyValue("-webkit-user-select"));
    }
    return selectable(said);
  };

  /**
   * `<html data-ctx-hold>` while a finger is held on a target, from the moment it lands. It styles nothing: a page
   * restyled there held the finger's own events back past the row's hold (`pointerRefDrag`), and the row never dragged.
   */
  const markHold = () => {
    const root = document.documentElement;
    if (press || heldFinger !== null) root.dataset.ctxHold = "";
    else delete root.dataset.ctxHold;
  };
  // `<html data-ctx-open>` while a held finger's menu is up: nothing on the page is selected or lifted (context-menu.css).
  createEffect(
    () => contextMenuState()?.touch === true,
    (open) => {
      if (!open) return;
      document.documentElement.dataset.ctxOpen = "";
      return () => {
        delete document.documentElement.dataset.ctxOpen;
      };
    },
  );
  /** Whether the finger is the menu's: the device picks no words and lifts no drag of its own. */
  const guarding = () => !!press || heldFinger !== null || contextMenuState()?.touch === true || Date.now() < latePickUntil;

  const unarm = () => {
    if (!press) return;
    clearTimeout(press.pre);
    clearTimeout(press.commit);
    delete press.hit.el.dataset.ctxLock;
    delete press.hit.el.dataset.ctxPressing;
    press = null;
    markHold();
  };
  /** WebKit may show what its long press picked a frame after the finger is taken from it: let go then too. */
  const dropLatePick = (sel: Sel) => {
    latePickUntil = Date.now() + LATE_PICK_MS;
    requestAnimationFrame(() => guarding() && dropPick(sel));
  };

  const commit = () => {
    const p = press;
    if (!p) return;
    // A sweep or a drag that took the same hold has the finger.
    if (document.documentElement.dataset.sweeping !== undefined || pointerDragging() || !p.hit.el.isConnected) {
      said(() => "hold: a sweep or a drag took it");
      return unarm();
    }
    // Held on, from the hold to the menu with no moment between them.
    heldFinger = p.id;
    unarm();
    const ok = openFor(p.hit, { x: p.x, y: p.y, touch: true });
    if (!ok) {
      heldFinger = null;
      markHold();
      return said(() => `hold: nothing to show: ${p.hit.kind}`);
    }
    said(() => `hold opened ${p.hit.kind}`);
    swallowUntil = Date.now() + 900;
    heldSel = p.sel;
    // The finger is the menu's now: whatever else was waiting on it (a row's swipe) lets go. Sent from what it pressed,
    // so a row's own listener hears it on the way up to the window. A row already lifted to drag stays lifted
    // (`menuTookHold`): moved on, it drags and this menu goes (`onRefDrag`), as iOS lifts a drag from a menu's preview.
    cancelling = true;
    try {
      const target = p.down.isConnected ? p.down : window;
      target.dispatchEvent(menuTookHold(new PointerEvent("pointercancel", { pointerId: p.id, pointerType: "touch", isPrimary: true, bubbles: true, composed: true })));
    } catch {}
    cancelling = false;
    // The word the hold picked goes; what was there before (a caret in the composer) comes back.
    selectAgain(p.sel);
    dropLatePick(p.sel);
    void getPlatform().haptics.impact("medium");
    window.dispatchEvent(new CustomEvent("pill:context-menu-haptic", { detail: { kind: p.hit.kind } }));
  };

  const onDown = (e: PointerEvent) => {
    lastPointer = e.pointerType;
    // A new press: whatever the last lift would have sent is gone.
    liftClickUntil = 0;
    heldSel = null;
    lostFinger = null;
    latePickUntil = 0;
    if (penDown && pressEndsPen(e.pointerType, penDown.lifted)) penDown = null;
    // A row's More pressed: its menu comes, this one goes (never both on screen).
    if ((e.target as Element | null)?.closest?.(".row-more")) closeContextMenu(false);
    if (e.pointerType === "mouse") {
      // Ctrl and a click is a Mac's right click.
      if (e.button === 2 || (e.button === 0 && e.ctrlKey)) rightDown = { at: Date.now(), sel: selectionNow() };
      return;
    }
    if (e.pointerType === "pen") {
      // A palm set down before it: its hold never opens a menu ahead of the pen's.
      unarm();
      penHeld = e.pointerId;
      const t = e.target as HTMLElement | null;
      const hit = findTarget(t) as Hit | null;
      if (t && hit && allowTouchHold(hit.kind, onFileWords(hit, t))) penDown = { id: e.pointerId, el: hit.el, sel: selectionNow(), lifted: null };
      return;
    }
    if (e.pointerType !== "touch") return;
    lastTouchDown = Date.now();
    // A second finger (a pinch, a two-finger scroll) is never a hold.
    if (!e.isPrimary) return unarm();
    // The first finger down: one held before it has lifted, heard or not.
    heldFinger = null;
    unarm();
    markHold();
    if (contextMenuState()) return;
    if (penHeld !== null) return said(() => "hold: a pen is down");
    const t = e.target as Element | null;
    // Fields, code, a row's own controls and a live crop (a release's QR code, Install) keep the device's own long press.
    if (!t?.closest || t.closest(TOUCH_SKIP) || t.closest(NATIVE_ZONE) || t.closest(".dlc-live")) return said(() => "hold: the device's own (a control, a field, code)");
    const hit = findTarget(t as HTMLElement) as Hit | null;
    if (!hit) return said(() => "hold: no target");
    // A link inside a message or a card keeps the device's own (Open, Copy link, its preview).
    if ((hit.kind === "message" || hit.kind === "deliverable") && t.closest(LINK_ZONE)) return said(() => "hold: a link");
    // A row swiped open (Home's runs too, whose open state is on the row around the target) or renamed in place.
    if (hit.el.closest('[data-sw]:not([data-sw="close"]), [data-editing]')) return said(() => "hold: swiped open or renamed");
    if (!allowTouchHold(hit.kind, onFileWords(hit, t))) return said(() => (hit.kind === "message" ? "hold: message text stays selectable" : hit.kind === "inbox" ? "hold: an Inbox row's swipe and press" : "hold: a file's words stay selectable"));
    // Words selected: the finger is at their handles, or at the device's own menu for them. A bare caret is not words.
    const sel = selectionNow();
    if (sel.picked) return said(() => "hold: words are selected");
    said(() => `hold: armed on ${hit.kind}`);
    const box = hit.el.getBoundingClientRect();
    press = {
      id: e.pointerId,
      x: e.clientX,
      y: e.clientY,
      hit,
      down: t,
      sel,
      top: box.top,
      left: box.left,
      // Every target is locked (context-menu.css), but a tall one (a long file's card) is not shrunk: the words under the
      // finger would slide away from it.
      pre: setTimeout(() => {
        if (press?.hit !== hit) return;
        const shrinks = hit.el.offsetHeight <= PRESS_SHRINK_MAX;
        hit.el.dataset.ctxLock = "";
        if (shrinks) hit.el.dataset.ctxPressing = "1";
      }, LONG_PRESS.PRE_ARM_MS),
      commit: setTimeout(commit, LONG_PRESS.COMMIT_MS),
    };
    markHold();
  };
  const onMove = (e: PointerEvent) => {
    // A pen that hovers has lifted, whatever became of its lift.
    if (e.pointerId === penHeld && !e.buttons) penHeld = null;
    if (press && e.pointerId === press.id && movedPast(e.clientX - press.x, e.clientY - press.y)) {
      said(() => "hold: moved");
      unarm();
    }
  };
  const onEnd = (e: PointerEvent) => {
    if (cancelling) return;
    if (e.pointerId === penHeld) penHeld = null;
    if (penDown && e.pointerId === penDown.id) penDown.lifted = Date.now();
    if (e.pointerId === lostFinger) {
      lostFinger = null;
      if (e.type === "pointerup") liftClickUntil = Date.now() + 500;
    }
    if (heldFinger !== null && e.pointerId === heldFinger) {
      heldFinger = null;
      markHold();
      dropLatePick(heldSel ?? NO_SEL);
      // Put back now, and again past the lift's own mouse events (its mousedown moves the selection to where it lands).
      if (heldSel) selectAgain(heldSel);
      // A lift sends its click at once; a cancel (the browser took the finger for a scroll) sends none.
      if (e.type === "pointerup") liftClickUntil = Date.now() + 500;
    }
    if (press && e.pointerId === press.id) {
      said(() => `hold: let go (${e.type})`);
      dropLatePick(press.sel);
      unarm();
    }
  };
  // The window left with a finger down (another app, the screen locked): its lift may never be heard, so the hold ends.
  const onLeave = () => {
    unarm();
    if (heldFinger === null) return;
    lostFinger = heldFinger;
    heldFinger = null;
    markHold();
  };
  const onHidden = () => {
    if (document.visibilityState === "hidden") onLeave();
  };
  // Words the device's long press picks (WebKit asks no `selectstart` for them) are let go as they come.
  const onSelection = () => {
    if (guarding()) dropPick(heldSel ?? press?.sel ?? NO_SEL);
  };
  const onSelectStart = (e: Event) => {
    if (guarding()) e.preventDefault();
  };
  // The browser's own drag, lifted by the same hold (WebKit's, Android Chrome's), never starts. Heard first, at the
  // window, and by nobody after: the row's drag on its pointer (`pointerRefDrag`) lets go at any `dragstart`, and a row's
  // own marks what no `dragend` would clear.
  const onNativeDrag = (e: DragEvent) => {
    if (!guarding()) return;
    e.preventDefault();
    e.stopImmediatePropagation();
  };
  // The held finger moved on with its menu open and drags the row it held (`attach/drag.ts`): the menu goes at once,
  // before the drag reads what is under the finger, and the finger is the drag's: its lift and its click are no pick
  // and no tap here (the drag swallows its own).
  const onRefDrag = (e: Event) => {
    const id = (e as CustomEvent<{ pointerId?: number }>).detail?.pointerId;
    if (press && press.id === id) unarm();
    if (heldFinger === null || heldFinger !== id) return;
    said(() => "hold: dragged on");
    heldFinger = null;
    heldSel = null;
    liftClickUntil = 0;
    swallowUntil = 0;
    latePickUntil = 0;
    markHold();
    closeContextMenu(false);
    flush();
  };
  // A scroll lets the hold go only where it moved what is held: a thread streaming at its foot scrolls on every chunk,
  // and a scroll the finger starts arrives as its cancel or a move past 10px anyway.
  const onScroll = (e: Event) => {
    if (!press) return;
    const t = e.target;
    if (t !== document && !(t instanceof Node && t.contains(press.hit.el))) return;
    const box = press.hit.el.getBoundingClientRect();
    if (movedPast(box.left - press.left, box.top - press.top)) {
      said(() => "hold: a scroll moved it");
      unarm();
    }
  };
  const onClick = (e: MouseEvent) => {
    if (liftClickUntil && Date.now() <= liftClickUntil) {
      // The lift's click: the one the hold's window was kept for, so a tap after it (the scrim) is a tap.
      liftClickUntil = 0;
      swallowUntil = 0;
      e.preventDefault();
      e.stopImmediatePropagation();
      if (heldSel) selectAgain(heldSel);
      heldSel = null;
      return;
    }
    liftClickUntil = 0;
    if (Date.now() > swallowUntil) return;
    const t = e.target as Element | null;
    if (t?.closest?.(".cxm, .cxm-pv")) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    swallowUntil = 0;
  };

  // ── A right click, and the keys ───────────────────────────────────────────────────────────────────────────────

  const onMenu = (e: MouseEvent) => {
    // The press this menu came from, taken at once and let go: never read by a later menu (a key's), whatever returns.
    const down = rightDown;
    rightDown = null;
    const t = e.target as Element | null;
    if (!t?.closest) return said(() => "no element");
    // The menu's own: never the browser's over it.
    if (t.closest(".cxm, .cxm-pv, .cxm-scrim")) return void e.preventDefault();
    if (Date.now() < swallowUntil) {
      e.preventDefault();
      // The device's long press picked a word as it sent this: what was selected before the hold comes back.
      const back = heldSel;
      if (back) requestAnimationFrame(() => selectAgain(back));
      return said(() => "a held finger's");
    }
    // The menu the browser sends after Shift+F10 or the Menu key, which opened ours already: swallowed once. A mouse's
    // right click (button 2) is never it, however soon after.
    if (keyedAt && e.button !== 2 && Date.now() - keyedAt < 400) {
      keyedAt = 0;
      e.preventDefault();
      return said(() => "the key's");
    }
    const hit = findTarget(t as HTMLElement) as Hit | null;
    // A finger's long press (Android and Chrome send it as a menu): the hold's own to open, never the OS's callout. Where
    // no hold is armed on this target (a message's words, a field, code, a link, a row's controls), the device's own menu
    // (its selection and Paste) stands, however long the finger was held.
    if (menuFromTouch({ touch: saysTouch(e as PointerEvent), pointerType: (e as PointerEvent).pointerType, button: e.button, x: e.clientX, y: e.clientY, lastTouch: lastPointer === "touch", sinceTouch: Date.now() - lastTouchDown })) {
      // A palm held on under a menu already open (a pen's): no second menu, the device's neither.
      if (contextMenuState()) {
        e.preventDefault();
        return said(() => "touch, a menu is open");
      }
      // A palm's, beside a pen still down: neither ours nor the device's. One that does not say may be the pen's own.
      if (penHeld !== null && (e as PointerEvent).pointerType === "touch") {
        e.preventDefault();
        return said(() => "touch, a pen is down");
      }
      if (!hit || press?.hit.el !== hit.el) return said(() => "touch, the device's");
      e.preventDefault();
      commit();
      return said(() => "touch");
    }
    if (!hit) return said(() => "no target");
    // A Mac selects the word under the pointer before it sends the menu, Chromium the one under a pen's long press: what
    // was selected before the press decides. A pen's is read once too, and only on what it pressed.
    let before = down && Date.now() - down.at < 1500 ? down.sel : null;
    if (penDown && menuFromPen({ pointerType: (e as PointerEvent).pointerType, lifted: penDown.lifted, now: Date.now() })) {
      if (penDown.el === hit.el) before = penDown.sel;
      penDown = null;
    }
    const facts = {
      shift: e.shiftKey,
      native: !!t.closest(NATIVE_ZONE),
      selected: selectedIn(hit.el, before ?? selectionNow()),
      link: (hit.kind === "message" || hit.kind === "deliverable") && !!t.closest(LINK_ZONE),
      taken: e.defaultPrevented,
    };
    if (!mayHijack(facts) || t.closest(".dlc-live")) return said(() => `browser's: ${hit.kind} ${JSON.stringify(facts)}`);
    // A menu at no point (a script's) opens at the target's corner, as the keys' own does (`onKey`).
    const keyboard = e.button !== 2 && e.clientX === 0 && e.clientY === 0;
    const r = hit.el.getBoundingClientRect();
    const at = keyboard ? cornerOf(r) : { x: e.clientX, y: e.clientY };
    if (!openFor(hit, { ...at, keyboard })) return said(() => `nothing to show: ${hit.kind}`);
    e.preventDefault();
    // The word the browser picked for its own menu goes; what was selected before stays.
    if (before) selectAgain(before);
    said(() => `opened ${hit.kind}`);
  };

  // A popover menu opening (a row's More, its Snooze, any kit menu): this one goes, as it closes them as it opens. A
  // hover tip (`.tipp`, a Settings ⓘ, a `.upop` too) is no menu: passed over while this one is open, it leaves it be. Nor
  // is the picture of a menu that closed (kit/motion.ts `leave`, in the top layer as a popover).
  const onToggle = (e: Event) => {
    const t = e.target as Element | null;
    if ((e as ToggleEvent).newState !== "open" || !t?.matches?.(POPOVER_MENU) || t.matches(".tipp") || t.closest(".cxm-layer, [data-u-leave]")) return;
    closeContextMenu(false);
  };

  const cornerOf = (r: DOMRect) => ({ x: isRtl() ? r.right - 12 : r.left + 12, y: Math.min(r.bottom, r.top + 36) });

  const onKey = (e: KeyboardEvent) => {
    if (!isMenuKey(e) || contextMenuState()) return;
    const active = document.activeElement as HTMLElement | null;
    if (!active || active.closest(NATIVE_ZONE)) return;
    const hit = findTarget(active) as Hit | null;
    if (!hit) return;
    if (openFor(hit, { ...cornerOf(hit.el.getBoundingClientRect()), keyboard: true })) {
      e.preventDefault();
      keyedAt = Date.now();
    }
  };

  onSettled(() => {
    document.addEventListener("contextmenu", onMenu, true);
    document.addEventListener("keydown", onKey);
    document.addEventListener("pointerdown", onDown, { capture: true, passive: true });
    window.addEventListener("pointermove", onMove, { capture: true, passive: true });
    window.addEventListener("pointerup", onEnd, true);
    window.addEventListener("pointercancel", onEnd, true);
    window.addEventListener(REF_DRAG_START, onRefDrag);
    window.addEventListener("dragstart", onNativeDrag, true);
    window.addEventListener("blur", onLeave);
    document.addEventListener("visibilitychange", onHidden);
    document.addEventListener("selectstart", onSelectStart, true);
    document.addEventListener("selectionchange", onSelection, true);
    document.addEventListener("scroll", onScroll, { capture: true, passive: true });
    window.addEventListener("click", onClick, true);
    document.addEventListener("toggle", onToggle, true);
    return () => {
      unarm();
      heldFinger = null;
      markHold();
      delete document.documentElement.dataset.ctxOpen;
      closeContextMenu(false);
      document.removeEventListener("contextmenu", onMenu, true);
      document.removeEventListener("keydown", onKey);
      document.removeEventListener("pointerdown", onDown, { capture: true });
      window.removeEventListener("pointermove", onMove, { capture: true });
      window.removeEventListener("pointerup", onEnd, true);
      window.removeEventListener("pointercancel", onEnd, true);
      window.removeEventListener(REF_DRAG_START, onRefDrag);
      window.removeEventListener("dragstart", onNativeDrag, true);
      window.removeEventListener("blur", onLeave);
      document.removeEventListener("visibilitychange", onHidden);
      document.removeEventListener("selectstart", onSelectStart, true);
      document.removeEventListener("selectionchange", onSelection, true);
      document.removeEventListener("scroll", onScroll, { capture: true });
      window.removeEventListener("click", onClick, true);
      document.removeEventListener("toggle", onToggle, true);
    };
  });

  // For the tests only: open a target's menu as a right click, a key or a held finger would, and read what it holds.
  if ((globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__) {
    (globalThis as { __pillContextMenu?: unknown }).__pillContextMenu = {
      LONG_PRESS,
      open(el: Element, how: { x?: number; y?: number; touch?: boolean; keyboard?: boolean } = {}) {
        const hit = findTarget(el as HTMLElement) as Hit | null;
        if (!hit) return false;
        const r = hit.el.getBoundingClientRect();
        return openFor(hit, { x: how.x ?? r.left + 24, y: how.y ?? r.top + r.height / 2, touch: how.touch, keyboard: how.keyboard });
      },
      close: () => closeContextMenu(false),
      preview: (pv: CtxPreview) => updateContextPreview(Number(document.querySelector<HTMLElement>(".cxm-layer:not([data-u-leave])")?.dataset.seq), pv),
      why: () => why,
      words: (el: HTMLElement) => wordsOf(el),
      registerSplitOpener,
      state: () => {
        const s = contextMenuState();
        return s ? { label: s.label, touch: !!s.touch, target: s.target, rows: s.lines.map((l) => (l === "-" ? "-" : l.id)), preview: s.preview ?? null } : null;
      },
    };
  }

  return (
    <>
      <ContextMenuLayer />
      <Show when={moveFor()} keyed>
        {(mv) => <MoveTo open={moveOpen()} thread={mv.thread} title={mv.title} current={mv.current} projects={m.projects()} onClose={() => setMoveOpen(false)} />}
      </Show>
    </>
  );
}
