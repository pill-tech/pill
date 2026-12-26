// Move to… (Sidebar Pages S4, Surface 3): another sidebar for a View or a pin, Home or a project's. The hub holds the
// walls (a sealed project, a Deliverable that may not sit there, a pin already on that sidebar) and says why it
// refused; once moved, the screen follows it to its new address: the slug the hub answered with (a pin moved to Home
// or another project is given a new one, S7-f), else the synced row's, never the one it had before.

import { For, Show, createEffect, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Sheet } from "../kit/Sheet";
import { toast } from "../kit/Toast";
import { useModel } from "../model";
import { go, hashOf, place } from "../route";
import { Ic, ProjectIcon, str } from "../ui";
import { Search } from "../kit/Search";
import { moveView, slugIn } from "./commands";
import { the } from "../sync";
import { useViews, viewPlace } from "./data";
import { isPin, isWikiPin, type ViewRow } from "./model";

/** Its slug once moved: as the hub answered, else as the device has it now, else as it was. */
export function movedSlug(view: Pick<ViewRow, "id" | "slug">, output: unknown): string {
  const synced = the().row("sidebar_page", view.id) as { slug?: unknown } | null | undefined;
  return slugIn(output) ?? (typeof synced?.slug === "string" && synced.slug ? synced.slug : view.slug);
}

/** Past how many projects there is a field to find one in. */
const FIND_PAST = 8;

/** Most Views a sidebar holds, of every status (`room_on`). */
const SIDEBAR_MOST = 200;

/**
 * Whether a View can land on `to`'s sidebar as the hub would take it there: room for one more (every status counted),
 * and no other View there at its address (`slug_free`).
 */
export function fitsAt(views: readonly ViewRow[], view: Pick<ViewRow, "id" | "slug">, to: string | null): boolean {
  const there = views.filter((v) => v.id !== view.id && (v.project ?? null) === (to ?? null));
  return there.length < SIDEBAR_MOST && !there.some((v) => v.slug === view.slug);
}

export function MoveSheet(props: { open: boolean; view: ViewRow; onClose: () => void; follow?: boolean }): JSX.Element {
  const m = useModel();
  const views = useViews();
  const [busy, setBusy] = createSignal<string | null>(null);
  const [why, setWhy] = createSignal("");
  const here = () => props.view.project ?? null;
  const [typed, setTyped] = createSignal("");
  // The screens keep the sheet mounted: each opening starts from every project.
  createEffect(
    () => props.open,
    (open) => {
      if (open) setTyped("");
    },
  );
  const targets = createMemo(() => [
    { id: null as string | null, name: "Home", icon: undefined as unknown },
    ...m
      .projects()
      .filter((p) => str(p.state) !== "archived")
      .map((p) => ({ id: str(p.id) as string | null, name: str(p.name) || "Untitled project", icon: p.icon as unknown })),
  ]);
  const found = createMemo(() => targets().filter((t) => t.name.toLowerCase().includes(typed().trim().toLowerCase())));
  const move = async (to: string | null, name: string) => {
    // The View as it was picked: its row may leave this sidebar (and the screen under the sheet) before the hub answers,
    // so nothing after the move reads it from the props again.
    const view = props.view;
    if (to === here()) return props.onClose();
    // A pinned Wiki doc stays on its own project's sidebar (the hub refuses a move): nothing is sent.
    if (isWikiPin(view)) return void setWhy("A wiki doc stays pinned on its own project's sidebar.");
    setWhy("");
    // A View keeps its address where it goes: moved at once (OPT-1), drawn on its new sidebar before the hub answers,
    // and followed there now. A refusal turns the toast to a fault, in plain words, as it goes back, and a screen that
    // followed it goes back with it. A pin may be given a new address (S7-f), and a sidebar that is full or already has
    // a View at that address refuses it (`room_on`, `slug_free`): those wait for the hub, so the screen never shows
    // another View, or none, under the address it would have had.
    if (!isPin(view) && fitsAt(views(), view, to)) {
      const from = here();
      const dest = viewPlace({ project: to, slug: view.slug });
      const sent = moveView(view.id, to);
      props.onClose();
      const id = toast(`Moved to ${name}`);
      if (props.follow) go(dest, { replace: true });
      void sent.then((d) => {
        if (d.ok) return;
        toast({ id, text: d.why, tone: "fault" });
        if (props.follow && hashOf(place()) === hashOf(dest)) go(viewPlace({ project: from, slug: view.slug }), { replace: true });
      });
      return;
    }
    setBusy(to ?? "home");
    const done = await moveView(view.id, to);
    setBusy(null);
    if (!done.ok) return void setWhy(done.why);
    toast(`Moved to ${name}`);
    props.onClose();
    if (props.follow) go(viewPlace({ project: to, slug: movedSlug(view, done.output) }), { replace: true });
  };
  return (
    <Sheet open={props.open} title="Move to" onClose={props.onClose} class="vw-sheet vw-move">
      <Show when={why()}>
        <p class="vw-why" role="alert">
          {why()}
        </p>
      </Show>
      <Show when={targets().length - 1 > FIND_PAST}>
        <Search class="vw-move-find" value={typed()} onInput={setTyped} label="Find a project" controls="vw-move-to" />
      </Show>
      <ul class="u-list vw-ledger" id="vw-move-to" aria-label="Sidebars">
        <For each={found()} fallback={<li class="vw-lrow vw-quiet">No projects found</li>}>
          {(t) => (
            <li>
              <button type="button" class="vw-lrow vw-pick" aria-current={t.id === here() ? "true" : undefined} disabled={busy() !== null} aria-busy={busy() === (t.id ?? "home") ? "true" : undefined} onClick={() => void move(t.id, t.name)}>
                <span class="vw-pi" aria-hidden="true">
                  {t.id ? <ProjectIcon name={t.name} icon={t.icon} class="u-ic" /> : <Ic i="i-home" class="u-ic" />}
                </span>
                <span class="vw-lt">
                  <span class="vw-ln">{t.name}</span>
                </span>
                <Show when={t.id === here()}>
                  <span class="vw-le">
                    <span class="vw-tag">Here now</span>
                  </span>
                </Show>
              </button>
            </li>
          )}
        </For>
      </ul>
    </Sheet>
  );
}
