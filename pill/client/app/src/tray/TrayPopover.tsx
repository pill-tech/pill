// The desktop app's Menu Bar popover (`#/tray`, 380×520, its own window: `pill/desktop/src/tray.rs`): the agents'
// pulse at a glance and a place to drop a thought without opening Pill. No sidebar, rail or dock, and no lines but
// the footer's: a header (the mark and "Pill", Open Pill, Settings), Quick-Capture (one borderless surface, as the
// thread composer: the words, where they go, a round Send; to the Personal Assistant on its In-app line when it is
// on, Home, or any project), the asks waiting (three, the count and All in their heading; each row opens its ask in
// the Inbox, and carries a one-press answer only when its Inbox row would tick it, `rowAnswer` and `sendRow`, and it
// neither goes outside, deletes nor spends (`noUndo`: there is no Undo here), and only once its row has stood still
// under the pointer for a moment (the Inbox's guard, `focusQueue.ts`); nothing else is ever sent unseen), the threads
// running (two, each row opens its thread), "All clear" when neither, and a footer (Inbox, Quit). Escape hides it.
// Quick-Capture's unsent words are kept (`DRAFT_KEY`) and its caret put after them, so the window going after a minute
// hidden never loses or types over a thought; a destination gone since it was chosen falls back to the default.
//
// Loaded only in the popover's window (`main.tsx` imports it there alone); the main window's half is `CompanionSync.tsx`.

import { For, Show, createEffect, createMemo, createSignal, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { ModelContext, makeModel, useModel } from "../model";
import { status, the, useRow, useRows } from "../sync";
import { hashOf, settingsAt } from "../route";
import { mode } from "../theme";
import { ASSISTANT_NAME, Ic, str } from "../ui";
import { answerOf } from "../asks/answerRows";
import { sendRow } from "../asks/sendRow";
import { clickStart, moved, pressCounts } from "../asks/focusQueue";
import { sendInApp, useInAppChannel, useInAppOn } from "../chat/inAppData";
import { captureRuns, captureTargets, noUndo, oneTap, readDraft, resolveDest, rowSignature, shiftedRows, targetOf, writeDraft } from "./trayModel";
import type { CaptureTarget, SaidRuns } from "./trayModel";
import { projectHiveRole } from "../thread/execLocation";
import { SETTINGS_ROUTE, companionApi, validRoute } from "../shell/desktopCompanion";
import type { CompanionApi } from "../shell/desktopCompanion";
import "../design/desktop-companion.css";

/** The asks the popover lists (All, in their heading, opens the rest in the Inbox). */
const SHOWN_ASKS = 3;
/** The threads it lists. Three asks and two threads stand whole in 380×520 under Quick-Capture, no row cut at the fold. */
const SHOWN_RUNNING = 2;

/** The popover's page: its own model, as the app has one. */
export function TrayApp(): JSX.Element {
  const model = makeModel();
  return (
    <ModelContext value={model}>
      <TrayPopover />
    </ModelContext>
  );
}

/** A tiny stand-in when no shell is there (a test, a browser opened at `#/tray`): every call does nothing. */
const NO_SHELL: Pick<CompanionApi, "openMain" | "hide" | "quit" | "onFocusComposer"> = {
  openMain: () => Promise.resolve(),
  hide: () => Promise.resolve(),
  quit: () => Promise.resolve(),
  onFocusComposer: () => () => {},
};

/** The Pill mark: a capsule on the diagonal, its two halves apart. */
function Mark(): JSX.Element {
  return (
    <svg class="tpop-mark" viewBox="0 0 24 24" aria-hidden="true">
      <path d="M7.2 16.8a4.2 4.2 0 0 1 0-5.94l2.97-2.97 5.94 5.94-2.97 2.97a4.2 4.2 0 0 1-5.94 0Z" fill="currentColor" />
      <path d="M11.02 7.04l2.97-2.97a4.2 4.2 0 0 1 5.94 5.94l-2.97 2.97Z" fill="currentColor" opacity="0.45" />
    </svg>
  );
}

export function TrayPopover(): JSX.Element {
  const m = useModel();
  const shell = companionApi() ?? NO_SHELL;
  const running = useRows("thread", () => ({ kind: "thread", where: { state: "running" }, order: [{ field: "last_at", desc: true }] }));
  const asks = () => m.asks();
  const projects = createMemo(() => m.projects().filter((p) => !p.archived && str(p.state) !== "archived"));
  const projectName = (id: string | null | undefined) => (id ? str(projects().find((p) => str(p.id) === id)?.name) || "Project" : "Home");
  const assistant = () => str(m.workspace()?.assistant_name) || ASSISTANT_NAME;
  const open = (route: string) => void shell.openMain(validRoute(route) ? route : null).catch(() => {});
  // Where a thought goes: the Personal Assistant on its In-app line while that is on, Home, each project.
  const inAppOn = useInAppOn();
  const inApp = useInAppChannel();
  const targets = createMemo(() => captureTargets(inAppOn(), assistant(), projects().map((p) => ({ id: str(p.id), name: str(p.name) }))));

  // ------------------------------------------------------------------ Quick-Capture
  let field: HTMLTextAreaElement | undefined;
  const [dest, setDest] = createSignal<string | null>(null);
  /** The destination chosen while still offered, else the first (the Assistant while its In-app line is on, else Home). */
  const destValue = () => resolveDest(targets(), dest());
  // A destination chosen and then gone (its project archived, the In-app line turned off): back to the default.
  createEffect(
    () => dest() !== null && !targets().some((t) => t.value === dest()),
    (gone) => void (gone && setDest(null)),
  );
  /** Where the unsent words are kept, when the page may touch it: the window goes after a minute hidden. */
  const store = (() => {
    try {
      return globalThis.localStorage ?? null;
    } catch {
      return null;
    }
  })();
  const [text, setText] = createSignal(readDraft(store));
  /** The words changed: kept, or let go once empty. */
  const keep = (words: string) => (setText(words), writeDraft(store, words));
  const [busy, setBusy] = createSignal(false);
  const [sent, setSent] = createSignal<{ name: string; route: string } | null>(null);
  const [fault, setFault] = createSignal("");
  /** Where a model is picked, when the thought was held back for want of one. */
  const [pickAt, setPickAt] = createSignal("");
  const roles = useRows("role", () => ({ kind: "role", where: { project_role: "hive" } }));
  const assistantThread = useRow("thread", () => str(m.workspace()?.assistant_thread) || null);
  /** Whether it has a model to run on. The line down, its row not read yet, or no answer: it goes, as ever, and the hub has the last word. */
  const runs = async (target: CaptureTarget): Promise<boolean> => {
    if (status()?.line !== "open" || (target.kind === "in-app" && str(m.workspace()?.assistant_thread) && !assistantThread())) return true;
    const said = await the()
      .read<SaidRuns>("settings.defaults", {})
      .catch(() => null);
    const hive = target.kind === "thread" ? projectHiveRole(roles(), target.project) : null;
    return !said || captureRuns(target, said, m.workspace(), hive, assistantThread() ?? null);
  };
  /** Its Hive's model in the project's composer, the Assistant's in its header, any other's in Settings. */
  const modelAt = (target: CaptureTarget): string =>
    target.kind === "in-app" ? "#/assistant" : hashOf(target.project ? { project: target.project, screen: { kind: "new" } } : settingsAt("models"));
  /** The focus in the field, the caret after its words: a draft kept from before is carried on, never typed over. */
  const focusComposer = () => {
    if (!field) return;
    field.focus();
    const n = field.value.length;
    field.setSelectionRange(n, n);
  };
  /** Sent: the words go, unless more was typed as they were on their way. */
  const letGo = (words: string) => {
    if (text().trim() !== words) return;
    keep("");
    if (field) field.value = "";
  };
  const capture = async () => {
    const words = text().trim();
    if (!words || busy()) return;
    const target = targetOf(targets(), destValue());
    if (!target) return;
    setBusy(true);
    setSent(null);
    setFault("");
    setPickAt("");
    try {
      // Never a thread or a message that can only fail: the words stay, and where to pick a model is a press away.
      if (!(await runs(target))) return void (setFault("No model"), setPickAt(modelAt(target)));
      if (target.kind === "in-app") {
        // The member's own line to their assistant, as the In-app chat sends it.
        const why = await sendInApp(str(inApp()?.name), words, [], null);
        if (why) return void setFault("Not sent");
        letGo(words);
        return void setSent({ name: target.name, route: "#/in-app" });
      }
      const project = target.project;
      const name = target.name;
      const p = the();
      const id = p.newId("thr_");
      // As the composer starts a thread: made, then its first message (`Composer.tsx`).
      const created = p.send("thread.create", { id, project, title: "" });
      const said = p.send("thread.send", { thread: id, text: words });
      const [c, s] = await Promise.all([created.answer, said.answer]);
      if (!c.ok || !s.ok) {
        setFault("Not sent");
        return;
      }
      letGo(words);
      setSent({ name, route: hashOf({ project, screen: { kind: "thread", id } }) });
    } catch {
      setFault("Not sent");
    } finally {
      setBusy(false);
    }
  };
  const onComposerKey = (e: KeyboardEvent) => {
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      void capture();
    }
  };

  // ------------------------------------------------------------------ asks
  const [answering, setAnswering] = createSignal<ReadonlySet<string>>(new Set());
  const [refused, setRefused] = createSignal<ReadonlySet<string>>(new Set());
  const inbox = (id: string) => open(`#/inbox/${encodeURIComponent(id)}`);
  const answer = async (a: Row, e: MouseEvent) => {
    const id = str(a.id);
    // Never a row that just moved under the pointer (an ask above it answered, a new one landed): the Inbox's guard.
    if (!pressCounts(`row:${id}`, clickStart(e))) return;
    const r = answerOf(a);
    // Only what its Inbox row would tick, and nothing that goes outside, deletes or spends: anything else opens in the Inbox.
    if (!oneTap(r.ok ? { ok: true, label: r.label } : r, noUndo(a)) || !r.ok) return inbox(id);
    setAnswering((was) => new Set([...was, id]));
    try {
      const got = await sendRow(id, r.parts);
      // Refused: opened in the Inbox, where it says why.
      if (!got.ok) (setRefused((was) => new Set([...was, id])), inbox(id));
    } catch {
      setRefused((was) => new Set([...was, id]));
      inbox(id);
    } finally {
      setAnswering((was) => new Set([...was].filter((x) => x !== id)));
    }
  };
  // Each shown row's place and button words: a row whose either changed is held a moment before it takes a press.
  const shown = () => asks().slice(0, SHOWN_ASKS);
  let placed: Map<string, string> | null = null;
  createEffect(
    () =>
      new Map(
        shown().map((a, i) => {
          const r = answerOf(a);
          return [str(a.id), rowSignature(i, r.ok && oneTap({ ok: true, label: r.label }, noUndo(a)) ? r.label : "Open")];
        }),
      ),
    (now) => {
      const keys = shiftedRows(placed, now);
      placed = now;
      if (keys.length) moved(keys);
    },
  );

  onSettled(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !e.defaultPrevented) {
        e.preventDefault();
        void shell.hide().catch(() => {});
      }
    };
    window.addEventListener("keydown", onKey);
    const off = shell.onFocusComposer(() => (setSent(null), focusComposer()));
    focusComposer();
    return () => {
      window.removeEventListener("keydown", onKey);
      off();
    };
  });

  const openThread = (t: Row) => open(hashOf({ project: str(t.project) || null, screen: { kind: "thread", id: str(t.id) } }));

  return (
    <div class="pd tpop" data-mode={mode()} data-tray="">
      <header class="tpop-h">
        <Mark />
        <span class="tpop-name">Pill</span>
        <span class="tpop-h-acts">
          <button type="button" class="u-ib tpop-ib" aria-label="Open Pill" title="Open Pill" onClick={() => open("#/")}>
            <Ic i="i-full" class="u-ic" />
          </button>
          <button type="button" class="u-ib tpop-ib" aria-label="Settings" title="Settings" onClick={() => open(SETTINGS_ROUTE)}>
            <Ic i="i-gear" class="u-ic" />
          </button>
        </span>
      </header>

      <div class="tpop-body">
        <section class="tpop-cap" aria-label="Quick Capture">
          <textarea
            ref={(el: HTMLTextAreaElement) => (field = el)}
            class="tpop-field"
            rows={2}
            placeholder="Ask or capture…"
            aria-label="Quick Capture"
            value={text()}
            onInput={(e) => (keep(e.currentTarget.value), setSent(null), setFault(""), setPickAt(""))}
            onKeyDown={onComposerKey}
          />
          <div class="tpop-cap-f">
            <Show
              when={sent()}
              fallback={
                <span class="tpop-cap-s">
                  <span class="tpop-dest-wrap">
                    <span class="tpop-dest-v" aria-hidden="true">
                      {targetOf(targets(), destValue())?.name ?? "Home"}
                    </span>
                    <Ic i="i-down" class="u-ic tpop-sel-ic" />
                    <select class="tpop-sel" aria-label="Destination" value={destValue()} onChange={(e) => (setDest(e.currentTarget.value), setFault(""), setPickAt(""))}>
                      <For each={targets()}>{(t) => <option value={t.value}>{t.name}</option>}</For>
                    </select>
                  </span>
                  <Show when={fault()}>
                    <span class="tpop-say fault">
                      <span role="alert">{fault()}</span>
                      <Show when={pickAt()}>
                        <button type="button" class="tpop-act" onClick={() => open(pickAt())}>
                          Pick one
                        </button>
                      </Show>
                    </span>
                  </Show>
                </span>
              }
            >
              {(s) => (
                <span class="tpop-say ok">
                  <span class="tpop-say-w">Sent to {s().name}</span>
                  <button type="button" class="tpop-act" onClick={() => open(s().route)}>
                    Open
                  </button>
                </span>
              )}
            </Show>
            <button
              type="button"
              class="tpop-send"
              aria-label="Send"
              title="Send"
              data-ready={text().trim() ? "" : undefined}
              disabled={!text().trim() || busy()}
              aria-busy={busy() ? "true" : undefined}
              onClick={() => void capture()}
            >
              <Ic i="i-up" class="u-ic" />
            </button>
          </div>
        </section>

        <Show when={asks().length}>
          <section class="tpop-sec" aria-labelledby="tpop-asks">
            <h2 class="tpop-sec-h">
              <span id="tpop-asks">
                Waiting <span class="tpop-n">{asks().length}</span>
              </span>
              <Show when={asks().length > SHOWN_ASKS}>
                <button type="button" class="tpop-all" aria-label="View all waiting" onClick={() => open("#/inbox")}>
                  All
                </button>
              </Show>
            </h2>
            <ul class="tpop-rows">
              <For each={shown()}>
                {(a) => {
                  const r = createMemo(() => answerOf(a));
                  const tap = () => r().ok && oneTap(r() as { ok: true; label: string }, noUndo(a));
                  const id = () => str(a.id);
                  const one = () => tap() && !refused().has(id());
                  return (
                    <li class="tpop-row" data-ask={id()}>
                      <button type="button" class="tpop-row-hit" onClick={() => inbox(id())}>
                        <span class="tpop-row-t">
                          <span class="tpop-row-n">{str(a.title) || "Ask"}</span>
                          <span class="tpop-row-m">
                            {projectName(m.projectOf(a) || null)}
                            <Show when={refused().has(id())}>
                              <span class="tpop-fault">Not sent</span>
                            </Show>
                          </span>
                        </span>
                        <Show when={!one()}>
                          <Ic i="i-chev" class="u-ic tpop-chev" />
                        </Show>
                      </button>
                      <Show when={one()}>
                        <span class="tpop-row-e">
                          <button type="button" class="tpop-act" data-answer="" disabled={answering().has(id())} aria-busy={answering().has(id()) ? "true" : undefined} onClick={(e) => void answer(a, e)}>
                            {(r() as { label: string }).label}
                          </button>
                        </span>
                      </Show>
                    </li>
                  );
                }}
              </For>
            </ul>
          </section>
        </Show>

        <Show when={running().length}>
          <section class="tpop-sec" aria-labelledby="tpop-run">
            <h2 class="tpop-sec-h">
              <span id="tpop-run">
                Running <span class="tpop-n">{running().length}</span>
              </span>
            </h2>
            <ul class="tpop-rows">
              <For each={running().slice(0, SHOWN_RUNNING)}>
                {(t) => (
                  <li class="tpop-row tpop-run" data-thread={str(t.id)}>
                    <button type="button" class="tpop-row-hit" onClick={() => openThread(t)}>
                      <span class="tpop-row-n">{str(t.title) || "New thread"}</span>
                      <span class="tpop-row-p">{projectName(str(t.project) || null)}</span>
                      <Ic i="i-chev" class="u-ic tpop-chev" />
                    </button>
                  </li>
                )}
              </For>
            </ul>
          </section>
        </Show>

        <Show when={!asks().length && !running().length}>
          <div class="tpop-empty">
            <span class="tpop-empty-t">All clear</span>
            <span class="tpop-empty-s">Nothing running or waiting</span>
          </div>
        </Show>
      </div>

      <footer class="tpop-f">
        <button type="button" class="tpop-f-b" onClick={() => open("#/inbox")}>
          Inbox
        </button>
        <button type="button" class="tpop-f-b" aria-label="Quit Pill" onClick={() => void shell.quit().catch(() => {})}>
          Quit
        </button>
      </footer>
    </div>
  );
}
