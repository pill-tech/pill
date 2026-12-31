// An outcome ships, in passing: a card at the top corner while the member goes on with what they were doing. The
// project's own capsule comes in shut, turning once as it is set down, says what shipped, and goes home to its project.
// It takes nothing from the page and leaves nothing behind.

import { Show, createEffect, createMemo, createSignal, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Stage, prepare } from "./stage";
import { finishOf } from "./finishes";
import { capsuleArt, capsuleOf } from "./capsules";
import type { CapsuleId } from "./capsules";
import { canDraw } from "./engine";
import { after, less, springy } from "./clock";
import { RAIL, sendCapsule } from "./flight";
import type { Leg } from "./flight";
import { axis, mul } from "./math";
import { crafted, markCrafted } from "./which";
import { homePlace, nod } from "./rail";
import { the, useRowsLoaded } from "../sync";
import { go, place } from "../route";
import { appLocked } from "../shell/appLockState";
import { str } from "../ui";
import "../i18n/catalogs/en/platform";
import { t } from "../i18n/t";

export interface Ship {
  id: string;
  project: string;
  title: string;
}
const [now, setNow] = createSignal<Ship | null>(null, { ownedWrite: true });
const waiting: Ship[] = [];
/** Shows it, after any already up; behind the App lock it is not said at all, as a toast is not. */
export function playShip(s: Ship): void {
  if (appLocked()) return;
  if (now()) return void waiting.push(s);
  setNow(s);
}
const next = (): void => void setNow(waiting.shift() ?? null);
/** The one up and those after it, gone for good. */
const drop = (): void => {
  waiting.length = 0;
  setNow(null);
};

/** Hears an outcome finish. */
function Hears(): JSX.Element {
  const { rows: done, loaded } = useRowsLoaded("outcome", () => ({ kind: "outcome", where: { state: "done" } }));
  let known: Set<string> | null = null;
  createEffect(
    () => (loaded() ? done().map((o) => str(o.id)) : null),
    (ids) => {
      if (!ids) return;
      const was = known;
      known = new Set(ids);
      // only what finishes while the app is open and in front: what was done before is not news
      if (!was || document.visibilityState !== "visible") return;
      const fresh = ids.filter((id) => !was.has(id));
      if (fresh.length !== 1) return;
      const o = untrack(() => done().find((x) => str(x.id) === fresh[0]));
      if (o && !o.parent) playShip({ id: str(o.id), project: str(o.project), title: str(o.title) });
    },
  );
  return null;
}
/** Mounted once with the frame: hears an outcome finish, where capsules are on, and shows it. */
export function ShipHost(): JSX.Element {
  createEffect(crafted, (on) => markCrafted(on));
  // As the App lock engages, what is up is taken down with what waits, and none comes back as it opens (a toast's rule).
  createEffect(appLocked, (on) => void (on && drop()));
  // Never while the Terminal is on screen: what it measures holds the page for as long as it draws (seconds, with no GPU),
  // and a key typed meanwhile waits. It is made ready once that is left.
  createEffect(createMemo(() => crafted() && place().screen.kind !== "terminal"), (on) => {
    // Once the app is up and still, so the first capsule asked for is there at once.
    if (!on || less()) return;
    const idle = globalThis.requestIdleCallback as typeof requestIdleCallback | undefined;
    const t = setTimeout(() => (idle ? idle(prepare, { timeout: 4000 }) : prepare()), 2500);
    return () => clearTimeout(t);
  });
  return (
    <Show when={crafted()}>
      <Hears />
      <Show when={!appLocked() && now()} keyed>
        {(s) => <Card {...s} />}
      </Show>
    </Show>
  );
}

const into = (at: Leg | null): Leg | null => at && { ...at, into: true };
const SIZE = 92;
/** How long it is drawn: a little over twice what it is on the rail. */
const LEN = 74;
const FAR = 14;
const STAY_MS = 2700;
function Card(s: Ship): JSX.Element {
  const [beat, setBeat] = createSignal<"in" | "out">("in", { ownedWrite: true });
  const row = (): Row | undefined => the().row("project", s.project) ?? undefined;
  // a project with another kind of icon ships in porcelain, which is seen on dark and on light
  const finish = finishOf(capsuleOf(untrack(row)?.icon) ?? "porcelain");
  const come = springy(0, 0.72, 0.16);
  const spin = springy(-1, 1.25, 0);
  const light = springy(-1.3, 1.5, 0);
  const live = !less() && canDraw();
  let stage: Stage | null = null;
  let gone = false;
  let ended = false;
  let wait: (() => void) | null = null;
  const mount = (cv: HTMLCanvasElement) => {
    if (ended) return;
    come.to = 1;
    spin.to = 0;
    light.to = 1.3;
    stage = new Stage(
      cv,
      SIZE,
      SIZE,
      (dt) => {
        const moving = [come, spin, light].map((x) => x.step(dt)).some(Boolean);
        const c = come.x;
        return {
          moving,
          scene: {
            caps: [{ finish, at: [0, (1 - c) * 1.5, 0], q: mul(RAIL, axis(0, 1, 0, spin.x * Math.PI * 2)), fade: Math.min(1, Math.max(0, c * 2)) }],
            cam: { far: FAR, lens: 2 * (180 / Math.PI) * Math.atan(SIZE / (2 * (LEN / 2.5) * FAR)), down: 0.04 },
            sweep: light.x,
            shade: 0,
          },
        };
      },
      { surface: () => "--u-panel" },
    );
    wait = after(STAY_MS, home);
  };
  /** Off to its project, the same capsule all the way. */
  const home = () => {
    if (gone || !stage) return;
    gone = true;
    wait?.();
    const r = stage.cv.getBoundingClientRect();
    stage.cv.style.visibility = "hidden";
    setBeat("out");
    sendCapsule({ finish, lean: RAIL, from: { x: r.left + r.width / 2, y: r.top + r.height / 2, len: LEN }, to: () => into(homePlace(s.project)), secs: 0.86, landed: () => nod(s.project) });
    wait = after(420, next);
  };
  onSettled(() => {
    if (!live) wait = after(STAY_MS + 600, next);
    return () => ((ended = true), wait?.(), stage?.dispose());
  });
  return (
    <div class="cft-pass" data-beat={beat()} role="status">
      <button type="button" onClick={() => (go({ project: s.project, screen: { kind: "outcome", id: s.id } }), stage && !gone ? home() : gone || next())}>
        <Show when={live} fallback={<span class="pic cap" style={capsuleArt(finish.id as CapsuleId)} aria-hidden="true" />}>
          <canvas ref={(el) => queueMicrotask(() => mount(el))} aria-hidden="true" style={{ width: `${SIZE}px`, height: `${SIZE}px` }} />
        </Show>
        <span class="cft-2">
          <span>{t("platform.ship.shipped")}</span>
          <b>{s.title}</b>
        </span>
      </button>
    </div>
  );
}
