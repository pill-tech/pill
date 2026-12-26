// A pill.link card in a project thread or a discussion (PC-3b): a `[[pill:card:crd_…]]` on its own line in an agent's
// reply or the member's own message, drawn as the In-app chat draws one (`InAppCard`: the templates, a mini-app in its
// sandboxed frame with Expand, previews, the strip with Share or Copy link and Revoke).
// Read with the thread it is drawn in (`readCardIn`): the hub answers only a card that thread may show, its project's
// or, with no project, one it made; past that wall it says why in a line, and draws nothing of the card. Every read of
// it is walled, the card's own too (after a Share or a Revoke). Drawn again (the thread scrolled back to it), from what
// this thread already read; read again only when the thread's turn ends (an agent's change lands in its turn; a card
// row never syncs, it carries its link's token). A mini-app's press goes to this thread (`drawnIn`).

import { Match, Switch, createEffect, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { useRow } from "../sync";
import { InAppCard } from "./InAppCard";
import { FILES_RELEASED, readCardIn, whyNotDrawn } from "./cardsData";
import type { Got } from "./cardsData";
import type { CardView } from "./cards";

/** Whether a refusal means the card is not to be drawn here at all (past the wall, or no longer kept), not a hiccup. */
const refused = (why: string) => why === "Not a card of this thread" || why === "This card is no longer kept";

/** A card's place while it is read, or until the hub's first welcome says whether it draws cards at all: its title and
 *  what it holds as quiet bars, laid as `InAppCard` lays them while its content comes in, so nothing under it moves then. */
function Shapes(): JSX.Element {
  return (
    <div class="iac-card" aria-busy="true">
      <div class="iac-card-hd" aria-hidden="true">
        <i class="iac-card-pt" />
      </div>
      <div class="iac-card-ph" aria-hidden="true">
        <i />
        <i />
        <i />
      </div>
    </div>
  );
}

/** Where words name a card and no welcome has come yet (`cardsFeatureState`): its place, held as it is while a card is
 *  read, so nothing jumps as it comes. It reads nothing. */
export function CardWaiting(props: { id: string }): JSX.Element {
  return (
    <div class="tcard" data-card-waiting={props.id}>
      <Shapes />
    </div>
  );
}

/** `messageable`: whether the thread takes messages (`canMessageThread`); a press goes to it only then, else to the card's own. */
export function ThreadCard(props: { id: string; thread: string; messageable?: boolean; onLoad?: () => void }): JSX.Element {
  const row = useRow("thread", () => props.thread);
  // The thread's project, once its row is here ("" for none): the wall it passes is the thread's in that project.
  const project = (): string | null => {
    const r = row() as Record<string, unknown> | null | undefined;
    return r ? String(r.project ?? "") : null;
  };
  const [view, setView] = createSignal<CardView | null>(null, { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  const take = (g: Got) => {
    setWhy("");
    setView(g.view);
  };
  // A refusal takes the card away (its Share, Revoke and actions with it); offline, what was drawn stays.
  const fail = (e: unknown) => {
    const w = whyNotDrawn(e);
    if (refused(w)) setView(null);
    setWhy(w);
  };
  // The card's own reads (its version moved on, the member shared or revoked it here): walled to this thread too.
  const read = (id: string, version: number): Promise<Got> =>
    readCardIn(id, props.thread, { atLeast: version, project: project() ?? "" }).then(
      (g) => g,
      (e: unknown) => {
        fail(e);
        throw e;
      },
    );

  // Drawn: once its thread's row is here (the open view watches it already), from what this thread already read past
  // its wall in its project when it can; read anew when the thread moves to another project.
  createEffect(
    () => {
      const p = project();
      return p === null ? null : `${props.id} ${props.thread} ${p}`;
    },
    (key) => {
      if (!key) return;
      const [id, thread, p] = key.split(" ");
      if (!id || !thread) return;
      let left = false;
      readCardIn(id, thread, { project: p ?? "" }).then(
        (g) => !left && take(g),
        (e: unknown) => !left && fail(e),
      );
      return () => {
        left = true;
      };
    },
  );
  // Read again when the thread's turn ends (running, then not): never as the row first arrives, nor on an idle bump.
  let was: string | null = null;
  createEffect(
    () => {
      const r = row() as Record<string, unknown> | null | undefined;
      return r ? (r.state === "running" ? "running" : "settled") : null;
    },
    (phase) => {
      const ended = was === "running" && phase === "settled";
      if (phase) was = phase;
      if (!ended) return;
      let left = false;
      readCardIn(props.id, props.thread, { fresh: true, project: project() ?? "" }).then(
        (g) => !left && take(g),
        (e: unknown) => !left && fail(e),
      );
      return () => {
        left = true;
      };
    },
  );
  return (
    <div class="tcard" data-card-in={props.id}>
      <Switch>
        <Match when={view()}>
          {(v) => <InAppCard card={{ id: props.id, title: v().title, view: v(), gone: false }} thread={props.thread} drawnIn={props.messageable === false ? undefined : props.thread} read={read} onLoad={props.onLoad} />}
        </Match>
        <Match when={why()}>
          {(w) => (
            <div class="iac-card">
              <p class="iac-card-gone">{w() === FILES_RELEASED ? "Card expired \u00b7 files removed" : w()}</p>
            </div>
          )}
        </Match>
        <Match when={true}>
          <Shapes />
        </Match>
      </Switch>
    </div>
  );
}
