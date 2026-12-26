// Where an ask comes from, wherever it is drawn (Asks v2, slice 4; board #2836, #3058): its project, by its own icon
// and name (Home for an ask of no project), beside the line `AskOrigin` draws (who asked, in which thread, about which
// task); and one plain action that opens where it was raised: its thread, else its task, else the routine it holds.
// Never a link back to the thread it is already drawn in.

import { Show, createMemo } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { go } from "../route";
import type { Place } from "../route";
import { useModel } from "../model";
import { useRow, useRows, warm } from "../sync";
import { Ic, ProjectIcon, str } from "../ui";
import { linkedTask, sourceThread } from "./lead";

/** An ask's project as the list and the open ask show it: its icon and name, or Home. */
export function ProjectTag(props: { project: string | null | undefined; class?: string }): JSX.Element {
  const m = useModel();
  const row = createMemo(() => (props.project ? m.projects().find((p) => str(p.id) === props.project) : undefined));
  return (
    <span class={`akp${props.class ? ` ${props.class}` : ""}`}>
      <Show
        when={props.project}
        fallback={
          <>
            <Ic i="i-home" class="ic s akp-i" />
            <span class="akp-n">Home</span>
          </>
        }
      >
        <ProjectIcon name={str(row()?.name) || "Project"} icon={row()?.icon} class="akp-i" />
        <span class="akp-n">{str(row()?.name) || "Project"}</span>
      </Show>
    </span>
  );
}

/**
 * Leaves an ask's own screen for a place it points to, keeping the ask's entry in the browser's history: Back returns
 * to it, with what was typed and picked there kept (`held.ts`). Where Back would go anyway (the thread it was opened
 * from), it goes there as Back does.
 */
export function leaveAsk(to: Place): void {
  // `go` puts the place in an entry of its own after the ask's, and steps back over the ask's entry when `to` is where
  // it was opened from.
  go(to);
}

/** Where an ask was raised, and what opens it: its thread; with none, its task; with neither, the routine it holds. */
export function useSource(ask: () => Row | null | undefined) {
  const m = useModel();
  const thread = useRow("thread", () => str(ask()?.thread) || null);
  const role = useRow("role", () => str(thread()?.role) || null);
  const item = useRow("item", () => str(ask()?.item) || null);
  // A routine held on what it waits for raises its own ask, with no thread and no task: the routine names it.
  const routines = useRows("routine", () => (ask() && !str(ask()?.thread) && !str(ask()?.item) ? { kind: "routine" } : null));
  const routine = createMemo(() => routines().find((r) => str(((r.held ?? {}) as Row).ask) === str(ask()?.id)));
  const askProject = () => {
    const a = ask();
    return a ? m.projectOf(a) || null : null;
  };
  // The thread's own project once it is read (a Home thread opens at Home), and the task on its outcome (`lead.ts`).
  const threadPlace = (): Place | null => {
    const s = sourceThread(ask(), thread());
    return s ? { project: s.project, screen: { kind: "thread", id: s.id } } : null;
  };
  const itemPlace = (): Place | null => linkedTask(ask(), item());
  const routinePlace = (): Place | null => {
    const r = routine();
    if (!r) return null;
    return { project: str(((r.scope ?? {}) as Row).project) || null, screen: { kind: "runs", id: str(r.id) } };
  };
  /** The one action that opens where it was raised, with its words. */
  const opens = (): { label: string; to: Place } | null => {
    const t = threadPlace();
    if (t) return { label: "Open thread", to: t };
    const i = itemPlace();
    if (i) return { label: "Open task", to: i };
    const r = routinePlace();
    if (r) return { label: "Open routine", to: r };
    return null;
  };
  return { thread, role, item, routine, threadPlace, itemPlace, routinePlace, opens, askProject };
}

/** What opens where an ask was raised, with its words: none in the thread it is drawn in. */
export function opensFrom(src: ReturnType<typeof useSource>, inThread?: boolean): { label: string; to: Place } | null {
  const o = src.opens();
  return o && !(inThread && o.label === "Open thread") ? o : null;
}

/**
 * The plain action that opens where an ask was raised, beside Copy ID: none in the thread it is drawn in. `bare` draws
 * the icon alone, named for a screen reader and by its title, where a header has no room for the words.
 */
export function OpenSource(props: { ask: Row; inThread?: boolean; class?: string; bare?: boolean }): JSX.Element {
  const src = useSource(() => props.ask);
  const opens = () => opensFrom(src, props.inThread);
  const warmIt = () => {
    const id = str(props.ask.thread);
    if (id) warm(id);
  };
  return (
    <Show when={opens()}>
      {(o) => (
        <button
          type="button"
          class={props.class ?? "btn aks-o"}
          aria-label={o().label}
          title={o().label}
          onPointerEnter={warmIt}
          onPointerDown={warmIt}
          onClick={() => leaveAsk(o().to)}
        >
          <Ic i={o().label === "Open thread" ? "i-open" : o().label === "Open task" ? "i-check" : "i-clock"} class={props.bare ? undefined : "ic s"} />
          <Show when={!props.bare}>
            <span class="akv-al">{o().label}</span>
          </Show>
        </button>
      )}
    </Show>
  );
}
