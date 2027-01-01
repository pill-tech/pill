// "Move to" (UNIFIED_SPEC 7.2; R10; T11): the head's More holds this one item however many projects there are, and it
// opens one window on both frames, the kit's sheet. It lists Home first and then every open project by name, each with
// its mark; the place the thread is in stays in its place, as a line that reads "Here now" and cannot be picked. Past
// eight rows, Home counted, a find field ("Find a project") sits above the list, and nothing found reads "No match". The
// list is the window's one scroller, so the title and the field stay in sight.
//
// Picking moves at once, with no second step and no wait (OPT-1), and the screen goes with the thread, as a moved View's
// does (`views/MoveSheet.tsx`): the thread is drawn in its new place before the hub answers, the window closes, and the
// address becomes the thread's in that place (`#/p/<project>/t/<id>`, or `#/t/<id>` for Home), written over the entry
// so Back never lands on the address it had. The thread stays open as it was (the pane is keyed by the thread alone),
// and the rail, the sidebar and a phone's drawer are the new place's. A toast says "Moved to Shop", the thread's title
// under it, with Undo (⌘Z: the same move back, drawn at once too, and the screen back with it while it still shows the
// thread where it went); it needs no Open, as the thread is open already. A refusal turns that toast to a fault, saying
// why, as the thread goes back where it was, and the screen with it unless it has gone elsewhere since. It sends the
// shipped `thread.move { thread, project }`, `project` left out for Home.
//
// A thread stopped before it finished (Stop pressed, or its last turn interrupted: `moveResume.ts`), once the hub has
// taken the move and while the screen still shows it where it went, asks "Continue in Shop?": Resend last message (its
// words, files and the tags that reach the new place, as they were sent), Resume where left off ("Resume where you left
// off."), or Not now. Undo, another thread or another screen puts the question away; a send refused says why in it.

import { For, Show, createEffect, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Btn, Search, Sheet, onAddressChange, toast } from "../kit";
import type { ToastAction } from "../kit";
import { go, openThread, phone, place } from "../route";
import type { Place } from "../route";
import { send } from "../sync";
import { Ic, ProjectIcon, str } from "../ui";
import { RAW_ID, plainWords } from "../shell/refusals";
import { MOVE_FIND_AT, findMoveRows, moveRefusedLead, moveRows } from "./blocks";
import type { MoveRow, Turn } from "./blocks";
import { RESUME_PROMPT, buildResendCommand, interruptedMoveContext, sendResume } from "./moveResume";
import type { LastMessage, MoveResume, ResendCommand } from "./moveResume";
import { droppedHere } from "./pending";
import { useSharedRows } from "./sharedRows";
import { t } from "../i18n/t";
import { fullStop } from "../i18n/join";
import "../i18n/catalogs/en/composer";
import "../i18n/catalogs/en/thread";
import "./move-resume.css";

let made = 0;

/** Sends `thread.move`: `project` null for Home. Says whether it moved and, if not, why in plain words. */
function moveThread(thread: string, project: string | null, fallback: string): Promise<{ ok: boolean; reason: string }> {
  const args: Record<string, unknown> = { thread };
  if (project) args.project = project;
  return send("thread.move", args)
    .answer.then((a) => ({ ok: !!a.ok, reason: a.ok ? "" : plainWords((a as { reason?: unknown }).reason, fallback) }))
    .catch((e: unknown) => ({ ok: false, reason: plainWords(e, fallback) }));
}

/**
 * The thread's own screen in a place (Home, `null`, or a project), with whatever it shows of the thread now carried
 * along (its lineage, a run opened in it), read as the screen stands when it is asked.
 */
function threadIn(project: string | null, thread: string): Place {
  const now = place().screen;
  const sub = now.kind === "thread" && now.id === thread ? { ...(now.lineage ? { lineage: true } : {}), ...(now.run ? { run: now.run } : {}) } : {};
  return { project, screen: { kind: "thread", id: thread, ...sub } };
}

/** Whether the screen shows this thread in this place now, whatever of it it shows (its lineage, a run). */
function showingThread(project: string | null, thread: string): boolean {
  const p = place();
  return p.project === project && p.screen.kind === "thread" && p.screen.id === thread;
}

/**
 * Undo: the same move back to where the thread was, drawn at once and sent behind the first, said by a toast either way.
 * A screen still on the thread where it went (`went`) goes back with it at once, and forward again if the way back is
 * refused while it still shows it, whatever of the thread it shows kept; a screen gone elsewhere is left where it is,
 * and the toast offers Open. The first move refused (it never moved), nothing is said of the way back.
 */
function moveBack(thread: string, to: MoveRow, title: string | undefined, first: Promise<{ ok: boolean }>, went: string | null): void {
  const lead = moveRefusedLead(!to.id);
  const fallback = lead.replace(/[.。]$/, "");
  const following = showingThread(went, thread);
  const backMoved = moveThread(thread, to.id, fallback);
  if (following) go(threadIn(to.id, thread), { replace: true });
  void Promise.all([backMoved, first]).then(([{ ok, reason }, moved]) => {
    if (!moved.ok) return;
    if (ok) {
      const action: ToastAction | undefined = showingThread(to.id, thread) ? undefined : { label: t("thread.place.open"), run: () => openThread(thread, to.id, { under: null }) };
      return void toast({ text: t("thread.place.movedBack", { name: to.name }), subtitle: title, ...(action ? { action } : {}) });
    }
    const said = reason && reason !== fallback ? reason : "";
    toast({ text: moveRefused(lead, said), tone: "fault" });
    if (following && showingThread(to.id, thread)) go(threadIn(went, thread), { replace: true });
  });
}

/** A move's refusal: its lead, then why in the hub's words, ended once (two sentences come with their last stop). */
export const moveRefused = (lead: string, said: string): string => (said ? t("thread.place.refused", { lead, why: /[.!?。！？]$/.test(said) ? said : said + fullStop(said) }) : lead);

/** What a move said once the hub answered: whether it moved and, if not, why in plain words. */
export interface MoveAnswer {
  ok: boolean;
  reason: string;
}

/**
 * A thread moved to `to` at once, said in a toast with Undo: the one move of the head's "Move to" and the palette's
 * "Move thread to…" alike. Sent first (`thread.move`, drawn in the new place before the hub answers), then the screen
 * follows it there over the same entry (`follow`, while it shows the thread), and "Moved to Shop" is said, the thread's
 * title under it (never an id), with Undo (⌘Z) where it came from is known (`from`): the same move back (`moveBack`, an
 * Open there once the screen has gone elsewhere). A refusal turns the same toast to a fault, saying why, and takes the
 * screen back to where the thread was (`backTo`) while it still shows it where it went; nothing is said of one taken back
 * meanwhile (`undone`). `sent` runs once it is sent, `onUndo` as Undo is pressed.
 */
export function moveThreadSaid(o: {
  thread: string;
  to: MoveRow;
  from: MoveRow | undefined;
  backTo: string | null;
  title?: string;
  follow: boolean;
  /** Runs once the move is sent, before the screen follows it (a window closed). */
  sent?: () => void;
  onUndo?: () => void;
}): { moved: Promise<MoveAnswer>; undone: () => boolean } {
  const lead = moveRefusedLead(!o.to.id);
  const fallback = lead.replace(/[.。]$/, "");
  const { thread, to, from } = o;
  const title = o.title && !RAW_ID.test(o.title) ? o.title : undefined;
  let undone = false;
  const moved = moveThread(thread, to.id, fallback);
  o.sent?.();
  if (o.follow) go(threadIn(to.id, thread), { replace: true });
  const actions: ToastAction[] = [];
  if (from) actions.push({ label: t("composer.box.undo"), undo: true, run: () => ((undone = true), o.onUndo?.(), moveBack(thread, from, title, moved, to.id)) });
  const tid = toast({ text: t("thread.place.moved", { name: to.name }), subtitle: title, actions });
  void moved.then(({ ok, reason }) => {
    if (ok || undone) return;
    // A reason that is only the fallback (no readable one came back) is said once, by the lead.
    const said = reason && reason !== fallback ? reason : "";
    toast({ id: tid, text: moveRefused(lead, said), subtitle: title, tone: "fault", actions: [] });
    if (showingThread(to.id, thread)) go(threadIn(o.backTo, thread), { replace: true });
  });
  return { moved, undone: () => undone };
}

/** The question asked once an interrupted thread has moved: where it went, and what can be sent again there. */
interface ResumeAsk {
  thread: string;
  project: string | null;
  name: string;
  lastMessage: LastMessage | null;
}

export function MoveTo(props: {
  open: boolean;
  thread: string;
  title: string;
  current: string | null;
  projects: Row[];
  onClose: () => void;
  /** The pane's state, read at a pick for whether the thread was stopped before it finished (`moveResume.ts`). */
  row?: Row | null;
  turns?: readonly Turn[];
  stopping?: boolean;
  running?: boolean;
  queued?: boolean;
  messageable?: boolean;
  settled?: boolean;
  /** Something was sent from here: the pane goes to its end, as for a Send of the reader's. */
  onResent?: () => void;
}): JSX.Element {
  const id = `mv-${++made}`;
  // The newest move from this window: an older one's answer never opens the question.
  let moveSeq = 0;
  const [asking, setAsking] = createSignal<ResumeAsk | null>(null, { ownedWrite: true });
  const [sending, setSending] = createSignal<"resend" | "resume" | null>(null, { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  // From the one watch every pane shares: this window is in each of them, closed or not.
  const roles = useSharedRows("role").rows;
  const roleOf = (rid: string) => roles().find((x) => x.id === rid);
  const putAway = () => {
    setAsking(null);
    setSending(null);
    setWhy("");
  };
  // Another screen: the question was this one's, whatever is on its way (the sheet's own close waits for a send).
  onAddressChange(() => asking() && putAway());
  // Another thread opened in this pane: the question was this one's.
  createEffect(
    () => props.thread,
    (_, was) => void (was !== undefined && putAway()),
  );
  const goOn = (how: "resend" | "resume") => {
    const a = asking();
    if (!a || sending()) return;
    setWhy("");
    setSending(how);
    const cmd: ResendCommand = how === "resend" && a.lastMessage ? buildResendCommand(a.thread, a.lastMessage, a.project, roleOf) : { name: "thread.send", args: { thread: a.thread, text: RESUME_PROMPT } };
    void sendResume(cmd, { send, droppedHere }).then(({ ok, reason }) => {
      if (asking() !== a) return;
      setSending(null);
      if (!ok) return void setWhy(plainWords(reason, t("composer.box.notSent")));
      props.onResent?.();
      putAway();
    });
  };
  const rows = createMemo(() => moveRows(props.projects, props.current));
  const finds = () => rows().length > MOVE_FIND_AT;
  const [query, setQuery] = createSignal("", { ownedWrite: true });
  const shown = createMemo(() => (finds() ? findMoveRows(rows(), query()) : rows()));
  // Opened again: a fresh window.
  createEffect(
    () => props.open,
    (open) => {
      if (!open) return;
      setQuery("");
    },
  );
  const keyOf = (r: MoveRow) => r.id ?? "home";
  const here = () => rows().find((r) => r.here);
  let list: HTMLUListElement | undefined;
  const pick = (r: MoveRow) => {
    if (r.here) return;
    // What the toast needs, read now: the window is gone, or showing another thread, when the answer comes.
    const thread = props.thread;
    const from = here();
    // Read before it moves: whether it was stopped before it finished, and what it last said.
    const resume: MoveResume | null = props.turns
      ? interruptedMoveContext({ row: props.row, turns: props.turns, stopping: !!props.stopping, running: !!props.running, queued: !!props.queued, messageable: !!props.messageable, settled: !!props.settled })
      : null;
    const seq = ++moveSeq;
    putAway();
    // Moved at once: the list and the thread's head draw it in its new place already (`@pill/sync`), so the window
    // closes and the screen follows it there now, over the same entry (`moveThreadSaid`).
    const { moved, undone } = moveThreadSaid({ thread, to: r, from, backTo: from ? from.id : props.current, title: props.title, follow: true, sent: () => props.onClose(), onUndo: putAway });
    void moved.then(({ ok }) => {
      if (ok && resume && !undone() && seq === moveSeq && showingThread(r.id, thread)) setAsking({ thread, project: r.id, name: r.name, lastMessage: resume.lastMessage });
    });
  };
  // The arrows, Home and End walk the places that can be picked.
  const onKey = (e: KeyboardEvent) => {
    if (!list) return;
    const all = [...list.querySelectorAll<HTMLButtonElement>("button.mvt-r:not([disabled])")];
    if (!all.length) return;
    const at = all.indexOf(document.activeElement as HTMLButtonElement);
    let next = -1;
    if (e.key === "ArrowDown") next = at < 0 ? 0 : Math.min(all.length - 1, at + 1);
    else if (e.key === "ArrowUp") next = at < 0 ? all.length - 1 : Math.max(0, at - 1);
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = all.length - 1;
    if (next < 0) return;
    e.preventDefault();
    all[next]!.focus();
  };
  // Never an id in a title: a thread not named yet is "this thread".
  const named = () => (props.title && !RAW_ID.test(props.title) ? props.title : "");
  return (
    <>
      <Sheet
        open={props.open}
        title={t("thread.place.moveTo")}
        label={named() ? t("thread.place.moveOf", { name: named() }) : t("thread.place.moveThis")}
        onClose={() => props.onClose()}
        class="mvt-sheet"
        initialFocus={finds() && !phone() ? ".mvt-find input" : undefined}
      >
        <div class="mvt">
          <Show when={finds()}>
            <Search
              class="mvt-find"
              label={t("thread.place.find")}
              value={query()}
              onInput={setQuery}
              controls={`${id}-l`}
              onEnter={(text) => {
                const first = text.trim() ? shown().find((r) => !r.here) : undefined;
                if (first) pick(first);
              }}
            />
          </Show>
          <Show when={here()}>
            {(h) => (
              <p
                class="sr"
                id={`${id}-here`}
                ref={(el) =>
                  // The window itself is described by where the thread is now (the kit's sheet names it by `label`).
                  queueMicrotask(() => el.closest('[role="dialog"]')?.setAttribute("aria-describedby", `${id}-here`))
                }
              >
                {t("thread.place.hereOf", { name: h().name })}
              </p>
            )}
          </Show>
          <ul class="mvt-l" id={`${id}-l`} ref={(el) => (list = el)} onKeyDown={onKey} aria-label={t("thread.place.places")}>
            <For each={shown()} keyed={keyOf}>
              {(r) => (
                <li>
                  <button
                    type="button"
                    class="mvt-r"
                    disabled={r().here}
                    aria-disabled={r().here ? "true" : undefined}
                    data-here={r().here ? "" : undefined}
                    onClick={() => pick(r())}
                  >
                    <Show when={r().project} fallback={<Ic i="i-home" class="ic s mvt-i" />}>
                      {(p) => <ProjectIcon name={str(p().name)} icon={p().icon} class="s mvt-i" />}
                    </Show>
                    <span class="mvt-n one">{r().name}</span>
                    <Show when={r().here}>
                      <span class="mvt-h q">{t("thread.place.here")}</span>
                    </Show>
                  </button>
                </li>
              )}
            </For>
          </ul>
          <Show when={finds() && shown().length === 0}>
            <p class="mvt-none q" role="status">
              {t("thread.box.noMatch")}
            </p>
          </Show>
        </div>
      </Sheet>
      <Sheet
        open={!!asking()}
        title={t("thread.place.goOn", { name: asking()?.name ?? "" })}
        // Close, Escape, the scrim and the grab wait for a send on its way, so its refusal is never dropped unsaid.
        onClose={() => !sending() && putAway()}
        class="mvr-sheet"
        // The safe button first, as Confirm's: a question that comes a moment after the move never takes an Enter
        // meant for the composer.
        initialFocus=".mvr-safe"
        foot={
          <>
            <Btn class="mvr-safe" aria-disabled={sending() ? "true" : undefined} onClick={() => !sending() && putAway()}>
              {t("thread.place.notNow")}
            </Btn>
            <Btn kind={asking()?.lastMessage ? "" : "pri"} aria-disabled={sending() ? "true" : undefined} aria-busy={sending() === "resume" ? "true" : undefined} onClick={() => goOn("resume")}>
              {t("thread.place.resume")}
            </Btn>
            <Show when={asking()?.lastMessage}>
              <Btn kind="pri" aria-disabled={sending() ? "true" : undefined} aria-busy={sending() === "resend" ? "true" : undefined} onClick={() => goOn("resend")}>
                {t("thread.place.resend")}
              </Btn>
            </Show>
          </>
        }
      >
        <div class="mvr">
          <p
            class="u-sheet-d mvr-lead"
            id={`${id}-mvr-lead`}
            ref={(el) =>
              // The window is described by its lead (the kit's sheet names it by its title).
              queueMicrotask(() => el.closest('[role="dialog"]')?.setAttribute("aria-describedby", `${id}-mvr-lead`))
            }
          >
            {t("thread.place.wasStopped")}
          </p>
          <Show when={asking()?.lastMessage}>
            {(m) => (
              <div class="mvr-msg">
                <Show when={m().preview}>
                  <p class="mvr-txt">{m().preview}</p>
                </Show>
                <Show when={m().fileCount > 0}>
                  <span class="mvr-files num">
                    <Ic i="i-clip" class="ic s" />
                    {m().fileCount === 1 ? t("thread.place.file") : t("thread.place.files", { n: String(m().fileCount) })}
                  </span>
                </Show>
              </div>
            )}
          </Show>
          <Show when={why()}>
            <p class="u-note fault mvr-why" role="alert">
              <Ic i="i-fault" class="u-ic" />
              <span>{why()}</span>
            </p>
          </Show>
        </div>
      </Sheet>
    </>
  );
}
