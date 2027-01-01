// The parts Places and Devices draw over the settings window: a drawer from the
// right edge (a full screen on a phone), a confirmation that asks before a
// node or the hub is paused or turned off, a command block to copy (Cmd.tsx), a
// token's countdown, and the pager of a long list. Each is a ui-sdk dialog or
// control underneath: focus moves in and comes back, Escape and the scrim
// back out, and Tab stays inside while it is open.

import { For, Show, createEffect, createMemo, createSignal, onSettled } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { AlertDialog, AlertDialogBackdrop, AlertDialogContent } from "@ui-sdk/solid/alert-dialog";
import { Dialog, DialogBackdrop, DialogContent } from "@ui-sdk/solid/dialog";
import { Pagination, PaginationEllipsis, PaginationItem, PaginationLink, PaginationList, PaginationNext, PaginationPrevious } from "@ui-sdk/solid/pagination";
import { isImeComposing } from "../kit/ime";
import { Ic } from "../ui";
import { useLeaving } from "../kit/leaving";
import { retryLine } from "../shell/hub";
import { OVER, refocus } from "../shell/refocus";
import { Cmd } from "./Cmd";
import { since } from "./since";
import "../i18n/catalogs/en/fleet";
import { t } from "../i18n/t";
import { Within, asPart } from "./Within";
import { colon, nameComma } from "./commas";

// An id for a part's title, unique in the page (its own count: no import of Form.tsx).
let ids = 0;
const uid = (base: string) => `${base}-o${(++ids).toString(36)}`;

// The control that opened a drawer or a confirmation, outside both: the focused one, or else the button last
// pressed (Safari, and a click made by a script, leave focus on the page itself).
let pressed: HTMLElement | null = null;
let pressedAt = 0;
if (typeof document !== "undefined") {
  document.addEventListener(
    "click",
    (e) => {
      const at = e.target instanceof Element ? e.target.closest<HTMLElement>("button, [role=button], a[href]") : null;
      if (at && !at.closest(OVER)) {
        pressed = at;
        pressedAt = performance.now();
      }
    },
    true,
  );
}
function openerNow(): HTMLElement | null {
  // The press that opened it, when it is that press: focus may still be wherever it was before.
  if (pressed?.isConnected && performance.now() - pressedAt < 1000) return pressed;
  const at = document.activeElement;
  if (at instanceof HTMLElement && at !== document.body && !at.closest(OVER)) return at;
  return pressed?.isConnected ? pressed : null;
}

/** A drawer: its title, its body, and its foot. Closed by Escape, the scrim, Close or `onClose`. */
/** `bare`: the body draws its own scrolling part (`.pdb`) and foot (`.pdf`), as a wizard whose buttons follow its steps. */
export function Drawer(props: { open: boolean; title: string; onClose: () => void; foot?: JSX.Element; label?: string; bare?: boolean; children: JSX.Element }): JSX.Element {
  const tid = uid("dr");
  // Opened by a button of the screen's own, not a trigger part: focus goes back to it on close.
  let opener: HTMLElement | null = null;
  const back = () => {
    const to = opener;
    opener = null;
    refocus(to);
  };
  const closed = () => {
    back();
    props.onClose();
  };
  let win: HTMLElement | undefined;
  useLeaving(
    () => !!props.open,
    () => win,
    () => "drawer",
  );
  // Closed by the screen itself (Done, a move started, a provider added): focus goes back the same way.
  createEffect(
    () => props.open,
    (open) => void (!open && back()),
  );
  // Made with what it holds, inside `Show`: a dialog kept while closed, whose content arrives by the same signal that
  // opens it, can be shown twice by ui-sdk and nest in itself, which never ends (test/dialog-reopen.test.mjs).
  return (
    <Show when={props.open}>
      <Dialog open={props.open} onOpenChange={(o: boolean) => !o && closed()}>
        <DialogBackdrop class="pdk" />
        <DialogContent
          class="pdr"
          ref={(el: HTMLElement) => {
            win = el;
            opener = openerNow();
          }}
          initialFocus=".pdh .ib"
          finalFocus="none"
          aria-labelledby={tid}
          aria-label={props.label}
        >
          <div class="pdh">
            <h2 id={tid}>{props.title}</h2>
            <button type="button" class="ib" aria-label={t("fleet.overlay.close")} onClick={() => closed()}>
              <Ic i="i-x" />
            </button>
          </div>
          <Show when={!props.bare} fallback={props.children}>
            <div class="pdb">{props.children}</div>
          </Show>
          <Show when={props.foot}>
            <div class="pdf">{props.foot}</div>
          </Show>
        </DialogContent>
      </Dialog>
    </Show>
  );
}

/**
 * Asks before something stops: its question, what happens, what it reaches, Cancel and the action. Focus starts on
 * Cancel; Escape or the scrim is Cancel; nothing changes until the action is pressed.
 */
/** One kind of thing a loss takes with it (UNIFIED_SPEC 7.12, "A confirm with what stops"). */
export interface Stop {
  /** The kind: "Threads", "Routines". */
  name: string;
  /** The first few by name (four are said). */
  items?: string[];
  /** How many there are, where `items` holds only the first few. */
  n?: number;
  /** What becomes of them, where that needs saying: "Held until it resumes". */
  note?: string;
}

/** What stops with a thing: the list, how many wakes won't fire, or that it is still being read or could not be. */
export interface Stops {
  groups: Stop[] | null;
  wakes?: number;
  busy?: boolean;
  fail?: string;
  retry?: () => void;
}

/** The words of one kind's row: the first four names and "and {n} more", after its note. */
export function stopLine(g: Stop): string {
  const names = (g.items ?? []).slice(0, 4);
  const n = g.n ?? g.items?.length ?? 0;
  const rest = n - names.length;
  const line = rest > 0 && names.length ? t("fleet.overlay.more", { names: names.join(nameComma()), rest }) : names.length > 1 ? t("fleet.overlay.and", { names: names.slice(0, -1).join(nameComma()), names2: names.at(-1)! }) : (names[0] ?? "");
  return g.note && line ? `${g.note}${colon()}${line}` : g.note || line;
}

/** How long a confirm checks what stops before it says it could not, and lets the action be pressed all the same. */
const CHECK_MS = 5_000;

/**
 * A confirm's list of what stops: a row a kind with how many; wakes as one line; else "Nothing else stops.". One region,
 * there from the check on, so a screen reader hears the answer as it comes; its rows are kept by their place, so one that
 * is counted again and says the same is not read out again.
 */
function StopsList(props: { stops: Stops }): JSX.Element {
  const kinds = () => (props.stops.groups ?? []).filter((g) => (g.n ?? g.items?.length ?? 0) > 0);
  const wakes = () => props.stops.wakes ?? 0;
  return (
    <div class="us-said" role="status" aria-atomic="true">
      <Show when={!props.stops.busy} fallback={<p class="us-none us-stops-wait">{t("fleet.overlay.checkingWhatStops")}</p>}>
        <Show
          when={!props.stops.fail}
          fallback={
            <p class="q why us-stops-fail">
              {props.stops.fail}{" "}
              <Show when={props.stops.retry}>
                <button type="button" class="lk" onClick={() => props.stops.retry!()}>
                  {t("fleet.overlay.tryAgain")}
                </button>
              </Show>
            </p>
          }
        >
          <Show when={kinds().length || wakes()} fallback={<p class="us-none">{t("fleet.overlay.nothingElseStops")}</p>}>
            <ul class="us-rows us-stops" aria-label={t("fleet.overlay.whatStops")}>
              <For each={kinds()} keyed={false}>
                {(g) => (
                  <li>
                    <div class="us-row">
                      <span class="us-row-t">
                        <span class="us-row-n">{g().name}</span>
                        <Show when={stopLine(g())}>
                          <span class="us-row-s">{stopLine(g())}</span>
                        </Show>
                      </span>
                      <span class="us-row-e">
                        <span class="us-row-v num">{String(g().n ?? g().items?.length ?? 0)}</span>
                      </span>
                    </div>
                  </li>
                )}
              </For>
              <Show when={wakes()}>
                <li>
                  <div class="us-row">
                    <span class="us-row-t">
                      <span class="us-row-n">{wakes() === 1 ? t("fleet.overlay.n1WakeWontFire") : t("fleet.overlay.wakesWontFire", { wakes: wakes() })}</span>
                    </span>
                  </div>
                </li>
              </Show>
            </ul>
          </Show>
        </Show>
      </Show>
    </div>
  );
}

export function Confirm(props: { open: boolean; title: string; lead: string; ok: string; back?: string; strong?: boolean; busy?: boolean; why?: string; type?: string; stops?: Stops; onOk: () => void; onCancel: () => void; children?: JSX.Element }): JSX.Element {
  const tid = uid("cf");
  // `type`: words to type before the action is offered, for what cannot be taken back with one press.
  const [typed, setTyped] = createSignal("");
  const ready = () => !props.type || typed().trim() === props.type.trim();
  createEffect(
    () => props.open,
    (open) => void (open || setTyped("")),
  );
  let cancel: HTMLButtonElement | undefined;
  // Opened by a button of the screen's own, not a trigger part: focus goes back to it on close.
  let opener: HTMLElement | null = null;
  const back = () => {
    const to = opener;
    opener = null;
    // After the dialog has let go of focus.
    refocus(to);
  };
  const cancelled = () => {
    back();
    props.onCancel();
  };
  let win: HTMLElement | undefined;
  useLeaving(
    () => !!props.open,
    () => win,
    () => "window",
  );
  // Closed once its action is done: focus goes back too.
  createEffect(
    () => props.open,
    (open) => void (!open && back()),
  );
  // Checking what stops: the foot stays where it is now, so the answer grows the window upwards and never moves its buttons.
  createEffect(
    () => props.open && !!props.stops?.busy,
    (busy) => {
      if (!busy || !win || "footStays" in win.dataset) return;
      win.style.setProperty("--pcf-was", `${win.offsetHeight}px`);
      win.dataset.footStays = "";
    },
  );
  // An answer that does not come (the line down, a thread's details never in) is waited for `CHECK_MS`, then said not to
  // have come, with the action offered; one that comes later still takes its place. Timed by a memo: what stops is counted
  // again with every change to a running thread, and none of those may start the wait over.
  const [late, setLate] = createSignal(false, { ownedWrite: true });
  const [again, setAgain] = createSignal(0, { ownedWrite: true });
  const check = createMemo(() => (props.open && props.stops?.busy ? again() + 1 : 0));
  createEffect(check, (n) => {
    setLate(false);
    if (!n) return;
    const timer = setTimeout(() => setLate(true), CHECK_MS);
    return () => clearTimeout(timer);
  });
  const retry = () => {
    setAgain((n) => n + 1);
    retryLine();
  };
  // One fault at a time: why the action was refused is said in the failed check's own line, in its place and its region,
  // without "Try again": the action itself is pressed again.
  const stops = (): Stops | undefined => {
    const said: Stops | undefined = props.stops?.busy && late() ? { groups: null, fail: t("fleet.overlay.couldntCheckStops"), retry } : props.stops;
    return props.why && said?.fail && !said.busy ? { groups: null, fail: props.why } : said;
  };
  const whySaid = () => !!props.why && stops()?.fail === props.why;
  // "Try again" goes as it is pressed, as the answer comes, or as a refusal takes its line: focus it had goes to Cancel,
  // never out of the window.
  const retries = createMemo(() => !!stops()?.retry);
  createEffect(retries, (now) => {
    if (!now && win?.isConnected && !win.contains(document.activeElement)) cancel?.focus({ preventScroll: true });
  });
  // Inside `Show`, as the drawer is.
  return (
    <Show when={props.open}>
      <AlertDialog open={props.open} onOpenChange={(o: boolean) => !o && cancelled()}>
        {/* An alert dialog keeps its scrim by default; here the scrim is Cancel, as Escape is. */}
        <AlertDialogBackdrop class="pdk" onClick={() => cancelled()} />
        <AlertDialogContent
          class="pcf"
          ref={(el: HTMLElement) => {
            win = el;
            opener = openerNow();
          }}
          initialFocus={() => cancel ?? null}
          finalFocus="none"
          aria-labelledby={tid}
          aria-describedby={`${tid}-d`}
        >
          <h2 id={tid}>{props.title}</h2>
          <p class="q" id={`${tid}-d`}>
            {props.lead}
          </p>
          {props.children}
          <Show when={stops()}>{(st) => <StopsList stops={st()} />}</Show>
          <Show when={props.type}>
            <label class="pct">
              <span>
                <Within words={t("fleet.overlay.typeToConfirm", { words: asPart(props.type ?? "") })} draw={(v) => <b>{v}</b>} />
              </span>
              <input
                type="text"
                value={typed()}
                autocomplete="off"
                autocapitalize="off"
                autocorrect="off"
                spellcheck="false"
                onInput={(e) => setTyped(e.currentTarget.value)}
                onKeyDown={(e) => e.key === "Enter" && !isImeComposing(e) && ready() && !props.busy && (e.preventDefault(), props.onOk())}
              />
            </label>
          </Show>
          <Show when={props.why && !whySaid()}>
            <p class="q why" role="alert">
              {props.why}
            </p>
          </Show>
          <div class="pcfb">
            <button type="button" class="btn ton" data-cancel ref={(el) => (cancel = el)} onClick={() => cancelled()}>
              {props.back ?? t("fleet.overlay.cancel")}
            </button>
            <button type="button" class={props.strong ? "btn pri dng" : "btn pri"} disabled={props.busy || !ready() || !!stops()?.busy} onClick={() => props.onOk()}>
              {props.ok}
            </button>
          </div>
        </AlertDialogContent>
      </AlertDialog>
    </Show>
  );
}

/** The time, every second, while the part that asks for it is on screen. */
export function useSecond(): Accessor<number> {
  const [now, setNow] = createSignal(Date.now(), { ownedWrite: true });
  onSettled(() => {
    const t = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  });
  return now;
}

const pad = (n: number) => String(n).padStart(2, "0"); /* taste-skill-ignore: a countdown clock */
/** A countdown as a clock: `14:59`, or `23:59:59` past an hour. */
export function clock(s: number): string {
  const v = Math.max(0, Math.floor(s));
  return v >= 3600 ? `${Math.floor(v / 3600)}:${pad(Math.floor((v % 3600) / 60))}:${pad(v % 60)}` : `${Math.floor(v / 60)}:${pad(v % 60)}`;
}

// A part the first screen has too, in a file of its own: a launch takes it, and none of this.
export { Cmd };
export { since };


/** A long list's pages: `1–10 of 142`, Previous, the pages with gaps, Next. Pages count from 1. */
export function Pager(props: { label: string; total: number; page: number; per: number; onPage: (p: number) => void }): JSX.Element {
  const from = () => (props.page - 1) * props.per + 1;
  const to = () => Math.min(props.total, props.page * props.per);
  return (
    <Show when={props.total > props.per}>
      <div class="ppg">
        <span class="q num">
          {t("fleet.overlay.of", { from: String(from()), to: String(to()), n: String(props.total) })}
        </span>
        {/* A finger's (settings2.css): where it stands, read out too; the page numbers are the desktop's. */}
        <span class="ppc">
          {t("fleet.overlay.page", { page: String(props.page), n: String(Math.max(1, Math.ceil(props.total / props.per))) })}
        </span>
        <Pagination aria-label={props.label} page={props.page} total={props.total} pageSize={props.per} siblings={1} boundaries={1} onPageChange={(p: number) => props.onPage(p)}>
          <PaginationList class="ppl">
            {(({ items }: { items: Array<number | string> }) => (
              <>
                <PaginationItem>
                  <PaginationPrevious class="btn ton ppn">
                    <Ic i="i-back" class="ic s" />
                    <span class="ppw">{t("fleet.overlay.previous")}</span>
                  </PaginationPrevious>
                </PaginationItem>
                <For each={items}>
                  {(item) => (
                    <PaginationItem>
                      {typeof item === "number" ? <PaginationLink class="ppi num" page={item} aria-label={t("fleet.overlay.page2", { item })} /> : <PaginationEllipsis class="ppe q" />}
                    </PaginationItem>
                  )}
                </For>
                <PaginationItem>
                  <PaginationNext class="btn ton ppn">
                    <span class="ppw">{t("fleet.overlay.next")}</span>
                    <Ic i="i-chev" class="ic s" />
                  </PaginationNext>
                </PaginationItem>
              </>
            )) as never}
          </PaginationList>
        </Pagination>
      </div>
    </Show>
  );
}
