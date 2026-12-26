// Where an ask comes from, as a way back to it: its project (`tag`, by its icon), who asked, in which thread (its name
// opens it), about which task (its title opens it on its outcome). And Open thread, the same way back as a button.
// Shared by the card, the ask's own screen and the quick view, so every ask opens where it was raised.

import { Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { go, hashOf, openThread, type Place } from "../route";
import { warm } from "../sync";
import { Ic, cap, str } from "../ui";
import { linkedTask, originOf, sourceThread } from "./lead";
import { useViews, viewPlace } from "../views/data";
import { pageAttribution, viaWords } from "../views/model";
import "./ask-origin.css";

/**
 * A link in the line: a real address (a new tab, a copied link), the app's own way there on a plain click. A link, not
 * a button, as it goes somewhere and reads as words in the line (a button is never inline in Chrome).
 */
export function To(props: { to: Place; onNear?: () => void; children: JSX.Element }): JSX.Element {
  return (
    <a
      class="ask-from-l"
      href={hashOf(props.to)}
      onPointerEnter={() => props.onNear?.()}
      onPointerDown={() => props.onNear?.()}
      onFocus={() => props.onNear?.()}
      onClick={(e) => {
        if (e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
        e.preventDefault();
        go(props.to);
      }}
    >
      {props.children}
    </a>
  );
}

/** The line under an ask's title: `<who> in <thread>, about <task>`, the thread and the task each opening. */
export function AskOrigin(props: { ask: Row; thread?: Row | null; role?: Row | null; item?: Row | null; inThread?: boolean; class?: string; tag?: JSX.Element }): JSX.Element {
  const src = () => sourceThread(props.ask, props.thread);
  const task = () => linkedTask(props.ask, props.item);
  // Who asked: the role of the thread that raised it, or Hive in a project.
  const o = () => originOf({ who: cap(str(props.role?.name)) || (props.thread?.project ? "Hive" : ""), thread: src()?.id, item: str(props.item?.title), inThread: props.inThread });
  const near = () => {
    const s = src();
    if (s) warm(s.id);
  };
  // Raised by a View the member was viewing (`raised.by.kind == "page"`, Sidebar Pages S4): said as the View, never a
  // thread, with the View's title opening it where it is still there.
  const views = useViews();
  const viaPage = () => pageAttribution(props.ask.raised as Row | null | undefined, views());
  return (
    <Show when={o().shown || props.tag || viaPage()}>
      {/* One element, so a row it sits in (the ask's screen: Copy ID, More) keeps its own controls together. */}
      <p class={`${props.class ?? "q"} ask-from${viaPage() ? " ask-from-view" : ""}`}>
        {/* Its project, by its icon and name (Asks v2, slice 4), before who asked. */}
        {props.tag}
        <Show when={viaPage()}>
          {(a) => (
            <Show when={a().view} fallback={<span class="ask-from-v">{viaWords("")}</span>}>
              {(v) => (
                <span class="ask-from-v">
                  {"via view “"}
                  <To to={viewPlace(v())}>{a().title}</To>
                  {"”"}
                </span>
              )}
            </Show>
          )}
        </Show>
        <Show when={!viaPage() && o().who}>
          <span class="ask-from-w">{o().who}</span>
        </Show>
        <Show when={!viaPage() && o().thread && src()}>
          {(s) => (
            <>
              <span>{o().who ? " in " : ""}</span>
              <To to={{ project: s().project, screen: { kind: "thread", id: s().id } }} onNear={near}>
                {str(props.thread?.title).trim() || "its thread"}
              </To>
            </>
          )}
        </Show>
        <Show when={o().item && o().item!.trim() !== str(props.ask.title).trim()}>
          <span>{o().who || o().thread || viaPage() ? ", about " : ""}</span>
          <Show when={task()} fallback={<span class="ask-from-i">{o().item}</span>}>
            {(t) => <To to={t()}>{o().item}</To>}
          </Show>
        </Show>
        {/* A Home View's ask is the member's own: no project, no one else sees it. Its own line, in the same element. */}
        <Show when={viaPage() && !str(props.ask.project)}>
          <span class="ask-from-note">Raised from a Home view, visible only to you</span>
        </Show>
      </p>
    </Show>
  );
}

/**
 * Open thread: to the thread the ask was raised in, warmed as the pointer comes. `bare` draws the icon alone, named for
 * a screen reader and by its title, where a header has no room for the words.
 */
export function OpenThread(props: { thread: string; project: string | null; class: string; bare?: boolean }): JSX.Element {
  const near = () => warm(props.thread);
  return (
    <button
      type="button"
      class={props.class}
      aria-label={props.bare ? "Open thread" : undefined}
      title={props.bare ? "Open thread" : undefined}
      onPointerEnter={near}
      onPointerDown={near}
      onFocus={near}
      onClick={() => openThread(props.thread, props.project)}
    >
      <Show when={props.bare} fallback={<Ic i="i-open" class="ic s" />}>
        <Ic i="i-open" />
      </Show>
      <Show when={!props.bare}>Open thread</Show>
    </button>
  );
}

/** Raised in a thread that started on a channel (ruling 7): kept in `focusQueue.ts`, pure, for the list, the open ask and the Quick review. */
export { fromChannel } from "./focusQueue";
