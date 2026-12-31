// A screen, or a sheet the app's frame mounts, from a chunk of its own: what the first screen does not draw is fetched
// after it (`App.tsx`), so the app starts on what it shows. Not `lazy` and no boundary: once its chunk is here it is
// drawn at once, as if it had come with the app, and reads its rows as it always did.

import { Show, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { adaptersReady } from "../deliverables/ready";
import { lateSheets } from "./lateSheets";
import type { Part } from "../shell/ahead";

/** A component `later` made; its chunk asked for ahead of its first draw (the same promise until it fails), and whether it is in. */
export type Later<C> = C & Part;

/** What stands in for a sheet or a host until its chunk comes: nothing, as when it is closed. */
export const nothing = (): JSX.Element => null;

/**
 * A screen from a chunk of its own, as the component `name` that `load` brings. Loaded, it draws at once, as if it
 * were in the boot chunk: no boundary, nothing async in between, so the screen reads its rows exactly as before. Opened
 * before its chunk has come, the empty pane stands in for the moment it takes (never a spinner), or what `wait` draws. A
 * chunk that fails leaves that: nothing is wedged (the next open asks for it again), but a browser may answer the same
 * failed fetch again, so the real recovery is main.tsx's `vite:preloadError`: it asks the page's own `/healthz`, reloads a
 * page with nothing to lose if that answers, and offers "Update ready" where words would be lost or nothing answers (a
 * failed idle preload can so offer it with no new release behind it; with the hub down, until the line is open again).
 *
 * `asks`: drawing it asks for its chunk; `host`'s wait to be asked for.
 *
 * The deliverables' adapters come with the first of them (`deliverables/ready.ts`): any of these screens may draw a file,
 * and none on the first screen does. So do the sheets only later screens are drawn by (`lateSheets`). `alone`: a screen that
 * draws no file and none of those sheets waits for neither, so a page opened at its address is drawn as its own chunk comes.
 */
export function later<M extends Record<string, unknown>, K extends keyof M & string>(load: () => Promise<M>, name: K, wait: () => JSX.Element = () => <div class="main" />, asks = true, alone = false): Later<M[K]> {
  let got: ((props: Record<string, unknown>) => JSX.Element) | undefined;
  let loading: Promise<unknown> | undefined;
  const [ready, setReady] = createSignal(false, { ownedWrite: true });
  const preload = (): Promise<unknown> =>
    (loading ??= Promise.all(alone ? [load()] : [load(), adaptersReady(), lateSheets()]).then(
      ([m]) => {
        got = m[name] as typeof got;
        setReady(true);
      },
      (e: unknown) => {
        loading = undefined;
        throw e;
      },
    ));
  const draw = (props: Record<string, unknown>): JSX.Element => {
    const C = got!;
    return <C {...props} />;
  };
  const View = (props: Record<string, unknown>): JSX.Element => {
    // Here already: drawn in its own place in the tree's order, as a component that came with the app is, never a step
    // after what stands beside it (Settings' list asks the hub for the catalog, which the page beside it then waits on).
    if (got) return draw(props);
    if (asks) void preload().catch(() => undefined);
    return (
      <Show when={ready()} fallback={wait()}>
        {draw(props)}
      </Show>
    );
  };
  return Object.assign(View, { preload, here: () => !!got }) as unknown as Later<M[K]>;
}

/**
 * What the frame mounts once and draws only when something opens it (a palette, a menu, a sheet): nothing stands in for
 * it, and mounting it fetches nothing. The app asks for them all after its launch, or for one as it is needed (`App.tsx`, `SOON`).
 */
export const host = <M extends Record<string, unknown>, K extends keyof M & string>(load: () => Promise<M>, name: K): Later<M[K]> => later(load, name, nothing, false);
