// What a View asks the app to draw over it (Sidebar Pages S4, Surface 3): `pill.menu`, `pill.confirm` and `pill.select`
// as the app's own sheet and confirm, never drawn inside the frame. One at a time: a second ask while one is open
// answers the first as dismissed. Each resolves the View's promise once (Escape, a press outside and Close dismiss).
//
// A write to a Data Contract slot (F3) is the host's own sheet (`mutation`): one card of what the hub prepared, headed by
// the item's own name, what changes as old → new, the rest of the item quietly under it, and a strip only for a write
// that does more than change data or waits on Inbox. Confirm (or, for one sent to Inbox, Check again) is the only way a write is
// committed; the frame's own asks never draw over it (each is answered dismissed while it shows), and its actions wait
// a moment once it opens, so a press meant for what was there before never lands on it. Taken down with its View
// (`close`) or by the address moving under it (Back, a route switch), a write's sheet is said `away`, never Cancel: one
// waiting on Inbox is kept and shown again on return. For one waiting on Inbox, Close, Escape, a press outside, the
// phone's swipe down and another sheet over it are `away` too: the sheet keeps the page (the Dock, the sidebar) inert,
// so closing it is how the member reaches Inbox at all. Only its Cancel button lets it go. A write confirmed here is
// let go (`cancel`) by any of the member's own ways out, as before, and by another sheet over it.

import { For, Show, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Sheet, Confirm } from "../kit/Sheet";
import { Btn } from "../kit/Button";
import { Ic } from "../ui";
import type { ConfirmOpts, MenuItem, SelectOpts } from "../sidebar-pages/types";
import { effectWord, humanLabel, mutationFields, mutationSummary, type MutationChoice, type MutationConfirm, type MutationPrompt } from "./contracts";

/** How long a write's sheet waits before its actions answer a press (a press meant for what it replaced). */
const ARM_MS = 500;

type Ask =
  | { kind: "menu"; items: MenuItem[]; done: (v: string | null) => void }
  | { kind: "confirm"; opts: ConfirmOpts; done: (v: boolean) => void }
  | { kind: "select"; opts: SelectOpts; done: (v: unknown) => void }
  | { kind: "mutation"; c: MutationConfirm; press: (v: MutationChoice) => void };

/** A write's sheet now: its actions armed yet, a commit out, the Inbox Ask still unanswered after a check. */
interface MutationState {
  armed: boolean;
  busy: boolean;
  checked: boolean;
}

export interface Overlays {
  menu(items: MenuItem[]): Promise<string | null>;
  confirm(opts: ConfirmOpts): Promise<boolean>;
  select(opts: SelectOpts): Promise<unknown>;
  /** The host's own sheet for a prepared write (F3): never asked for by the frame. */
  mutation(c: MutationConfirm): MutationPrompt;
  /** Everything open answered as dismissed (the View went away): a write's sheet as `away`, never Cancel. */
  close(): void;
  view(): JSX.Element;
}

export function makeOverlays(): Overlays {
  const [ask, setAsk] = createSignal<Ask | null>(null, { ownedWrite: true });
  const [picked, setPicked] = createSignal<string[]>([], { ownedWrite: true });
  const [mut, setMut] = createSignal<MutationState>({ armed: false, busy: false, checked: false }, { ownedWrite: true });
  /**
   * Closed by the member (`cancel`: Cancel; for a write confirmed on the sheet, and any other sheet, Close, Escape, a
   * press outside, a swipe and another sheet over it too), or left (`away`): taken down with the View, Back, or for a
   * write waiting on Inbox its Close, Escape, a press outside, a swipe or another sheet over it. Only Cancel lets an
   * Inbox write go.
   */
  const dismissAs = (why: "cancel" | "away") => {
    const a = ask();
    setAsk(null);
    if (!a) return;
    if (a.kind === "menu") a.done(null);
    else if (a.kind === "confirm") a.done(false);
    else if (a.kind === "mutation") a.press(why);
    else a.done(a.opts.multiple ? [] : null);
  };
  const dismiss = () => dismissAs("cancel");
  /** The open write waits on Inbox: leaving it keeps it. */
  const inboxOpen = () => mutationOf()?.c.gate === "inbox";
  /** The write's sheet closed by Close, Escape, a press outside or a swipe: kept when it waits on Inbox. */
  const closeMutation = () => (inboxOpen() ? dismissAs("away") : dismiss());
  const open = (a: Ask) => {
    // Another sheet over a write waiting on Inbox keeps the write; anything else open is answered dismissed.
    if (inboxOpen()) dismissAs("away");
    else dismiss();
    setPicked([]);
    setAsk(a);
  };
  const answer = (fn: (a: Ask) => void) => {
    const a = ask();
    if (!a) return;
    setAsk(null);
    fn(a);
  };
  const menuOf = () => (ask()?.kind === "menu" ? (ask() as Extract<Ask, { kind: "menu" }>) : null);
  const confirmOf = () => (ask()?.kind === "confirm" ? (ask() as Extract<Ask, { kind: "confirm" }>) : null);
  const selectOf = () => (ask()?.kind === "select" ? (ask() as Extract<Ask, { kind: "select" }>) : null);
  const mutationOf = () => (ask()?.kind === "mutation" ? (ask() as Extract<Ask, { kind: "mutation" }>) : null);
  /** The frame's own asks never draw over a write's sheet: each is answered dismissed while it shows. */
  const held = () => ask()?.kind === "mutation";

  const mutation = (c: MutationConfirm): MutationPrompt => {
    let over = false;
    let wake: ((v: MutationChoice) => void) | null = null;
    let kept: MutationChoice | null = null;
    // How it ended: Cancel, or taken down with its View.
    let end: MutationChoice = "cancel";
    const press = (v: MutationChoice) => {
      if (over) return;
      if (v !== "approve") {
        over = true;
        end = v;
      }
      if (wake) {
        const w = wake;
        wake = null;
        w(v);
      } else kept = v;
    };
    const a: Ask = { kind: "mutation", c, press };
    open(a);
    setMut({ armed: false, busy: false, checked: false });
    const arm = setTimeout(() => ask() === a && setMut((m) => ({ ...m, armed: true })), ARM_MS);
    return {
      next: () =>
        new Promise((r) => {
          if (kept) {
            const k = kept;
            kept = over ? end : null;
            return r(k);
          }
          if (over) return r(end);
          wake = r;
        }),
      busy: (on) => void (ask() === a && setMut((m) => ({ ...m, busy: on }))),
      waiting: () => void (ask() === a && setMut((m) => ({ ...m, busy: false, checked: true }))),
      done: () => {
        over = true;
        clearTimeout(arm);
        if (ask() === a) setAsk(null);
        const w = wake;
        wake = null;
        w?.(end);
      },
    };
  };
  /** Confirm or Check again: only once armed, and never twice while a commit is out. */
  const approve = () => {
    const a = mutationOf();
    if (!a || !mut().armed || mut().busy) return;
    a.press("approve");
  };
  const fields = () => {
    const a = mutationOf();
    return a ? mutationFields(a.c.before, a.c.after) : [];
  };
  const summary = () => {
    const a = mutationOf();
    return a ? mutationSummary(a.c) : { heading: "", headingField: null, sub: [] };
  };
  // The strip over the card: only for a write that is more than a change of data, or one waiting on Inbox.
  const flag = () => {
    const a = mutationOf();
    if (!a) return null;
    const words = [...(a.c.effect !== "write" ? [effectWord(a.c.effect)] : []), ...(a.c.gate === "inbox" ? [mut().checked ? "Still waiting" : "Waiting in Inbox"] : [])];
    if (!words.length) return null;
    const icon = a.c.effect === "destructive" || a.c.effect === "costly" ? "i-warn" : a.c.effect === "external" ? "i-out" : a.c.effect === "sensitive" ? "i-shield" : "i-clock";
    return { words: words.join(" \u00b7 "), icon, danger: a.c.effect === "destructive" };
  };
  const changed = () => fields().filter((f) => f.changed);
  // What did not change, less the field the heading already says.
  const context = () => fields().filter((f) => !f.changed && f.field !== summary().headingField);

  return {
    menu: (items) => (held() ? Promise.resolve(null) : new Promise((done) => open({ kind: "menu", items, done }))),
    confirm: (opts) => (held() ? Promise.resolve(false) : new Promise((done) => open({ kind: "confirm", opts, done }))),
    select: (opts) => (held() ? Promise.resolve(opts.multiple ? [] : null) : new Promise((done) => open({ kind: "select", opts, done }))),
    mutation,
    close: () => dismissAs("away"),
    view: () => (
      <>
        <Sheet open={!!menuOf()} title="Choose" onClose={dismiss} class="vw-sheet vw-ov-menu">
          <ul class="u-list vw-ledger" aria-label="Choices">
            <For each={menuOf()?.items ?? []}>
              {(it) => (
                <li>
                  <button type="button" class={it.danger ? "vw-lrow vw-pick danger" : "vw-lrow vw-pick"} disabled={it.disabled} onClick={() => answer((a) => (a as Extract<Ask, { kind: "menu" }>).done(it.id))}>
                    <span class="vw-lt">
                      <span class="vw-ln">{it.label}</span>
                    </span>
                  </button>
                </li>
              )}
            </For>
          </ul>
        </Sheet>
        <Confirm
          open={!!confirmOf()}
          title={confirmOf()?.opts.title ?? ""}
          lead={confirmOf()?.opts.body ?? ""}
          ok={confirmOf()?.opts.confirm || "OK"}
          danger={confirmOf()?.opts.danger}
          onOk={() => answer((a) => (a as Extract<Ask, { kind: "confirm" }>).done(true))}
          onCancel={dismiss}
        />
        <Sheet
          open={!!selectOf()}
          title={selectOf()?.opts.title ?? "Choose"}
          onClose={dismiss}
          class="vw-sheet vw-ov-select"
          foot={
            <Show when={selectOf()?.opts.multiple}>
              <Btn onClick={dismiss}>Cancel</Btn>
              <Btn kind="pri" onClick={() => answer((a) => (a as Extract<Ask, { kind: "select" }>).done(picked()))}>
                Done
              </Btn>
            </Show>
          }
        >
          <ul class="u-list vw-ledger" aria-label="Options">
            <For each={selectOf()?.opts.options ?? []}>
              {(o) => (
                <li>
                  <Show
                    when={selectOf()?.opts.multiple}
                    fallback={
                      <button type="button" class="vw-lrow vw-pick" onClick={() => answer((a) => (a as Extract<Ask, { kind: "select" }>).done(o.id))}>
                        <span class="vw-lt">
                          <span class="vw-ln">{o.label}</span>
                        </span>
                      </button>
                    }
                  >
                    <label class="vw-lrow vw-pick">
                      <input type="checkbox" checked={picked().includes(o.id)} onChange={(e) => setPicked((p) => (e.currentTarget.checked ? [...p, o.id] : p.filter((x) => x !== o.id)))} />
                      <span class="vw-lt">
                        <span class="vw-ln">{o.label}</span>
                      </span>
                    </label>
                  </Show>
                </li>
              )}
            </For>
          </ul>
        </Sheet>
        <Sheet
          open={!!mutationOf()}
          title={mutationOf()?.c.gate === "inbox" ? "Approve in Inbox" : "Confirm change"}
          onClose={closeMutation}
          onAway={() => dismissAs("away")}
          class="vw-sheet vw-ov-mutation"
          foot={
            <>
              <Btn onClick={dismiss}>Cancel</Btn>
              <Btn
                kind={mutationOf()?.c.effect === "destructive" ? "danger" : "pri"}
                aria-disabled={!mut().armed || mut().busy ? "true" : undefined}
                aria-busy={mut().busy ? "true" : undefined}
                onClick={approve}
              >
                {mutationOf()?.c.gate === "inbox" ? "Check again" : "Confirm"}
              </Btn>
            </>
          }
        >
          <div class="vw-mcard">
            <Show when={flag()}>
              {(f) => (
                <div class="vw-mflag" role="status" data-danger={f().danger ? "" : undefined}>
                  <Ic i={f().icon} class="u-ic" />
                  <span>{f().words}</span>
                </div>
              )}
            </Show>
            <div class="vw-mhead">
              <div class="vw-mtitle">{summary().heading}</div>
              <Show when={summary().sub.length}>
                <div class="vw-msub">{summary().sub.join(" \u00b7 ")}</div>
              </Show>
            </div>
            <Show when={changed().length}>
              <ul class="u-list vw-mdiff" aria-label="Changes">
                <For each={changed()}>
                  {(f) => (
                    <li class="vw-mrow">
                      <span class="vw-mk">{humanLabel(f.field)}</span>
                      <span class="vw-mv">
                        <Show when={f.before !== null}>
                          <del class="vw-mold">{f.before || "Empty"}</del>
                          <Ic i="i-go" class="ic s vw-marr" />
                        </Show>
                        <ins class="vw-mnew">{f.after || "Empty"}</ins>
                      </span>
                    </li>
                  )}
                </For>
              </ul>
            </Show>
            <Show when={context().length}>
              <ul class="u-list vw-mctx" aria-label="Also on this item">
                <For each={context()}>
                  {(f) => (
                    <li class="vw-mrow">
                      <span class="vw-mk">{humanLabel(f.field)}</span>
                      <span class="vw-mv">{f.after || "Empty"}</span>
                    </li>
                  )}
                </For>
              </ul>
            </Show>
          </div>
        </Sheet>
      </>
    ),
  };
}
