// The owner's review bar: each moment, over whatever is on screen: the second wave of motion's (N9e, with a switch
// between it and what it replaces) and the capsule's. Drawn only by a build made for a review (`VITE_PILL_REVIEW=on`);
// any other leaves it out whole.

import { For, Show, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { ListSpec, Row } from "@pill/sync";
import { REVIEW, crafted, setCrafted } from "./which";
import { film, running } from "./clock";
import { draw } from "./engine";
import { finishOf } from "./finishes";
import { lin } from "./math";
import { RAIL } from "./flight";
import { mode, setTheme } from "../theme";
import { playLaunch } from "./LaunchLayer";
import { openNewProject } from "../project/newProjectState";
import { isProjectSetup } from "../asks/askEdits";
import { playShip } from "./ShipLayer";
import { the } from "../sync";
import { go, place } from "../route";
import { str } from "../ui";

import { setPlays, plays, setSamplePaired, setSampleReady } from "../kit/pieces";
import type { Piece } from "../kit/pieces";
import { showAllClear } from "../asks/cleared";
import { openIntegrations, openSetup } from "../settings/integrations/launch";
import { setViaPick } from "../onboarding/pick";
import { openOnboarding } from "../onboarding/parts";
import { forgetVisit } from "../onboarding/host";

import { reviewed } from "../onboarding/flow/ReviewFlow";
import { flowOn } from "../onboarding/flow/on";
import { sampleAllow, sampleImport, sampleMac, sampleMemory, sampleRead, sampleRelay, sampleSignIn } from "../onboarding/flow/sample";

export { REVIEW };

/** Every row of a kind this device holds: asked, and waited for (the first answer can take a moment). */
const rows = (kind: "outcome" | "ask" | "thread", where?: ListSpec["where"]): Promise<Row[]> =>
  new Promise((res) => {
    const p = the();
    let keys: string[] = [];
    let waited = 0;
    const stops: Array<() => void> = [];
    // A row is held only while something watches it: one no list on screen draws (a phone's Home) is watched here.
    stops.push(p.watchList(where ? { kind, where } : { kind }, (k) => {
      if (where) for (const id of k) if (!keys.includes(id)) stops.push(p.watchRow(kind, id, () => undefined));
      keys = k;
    }));
    const stop = () => stops.forEach((s) => s());
    const look = () => {
      waited += 80;
      const held = keys.map((id) => p.row(kind, id)).filter((r): r is Row => !!r);
      if ((held.length && held.length === keys.length && waited > 240) || waited > 4000) return stop(), res(held);
      setTimeout(look, 80);
    };
    setTimeout(look, 80);
  });
let turn = 0;
/** Plays an outcome's moment as if it had just shipped: nobody's outcome is closed. The project on show first. */
async function shipOne(): Promise<void> {
  const here = place().project;
  const os = (await rows("outcome")).filter((o) => o.state === "open" && !o.parent).sort((a, b) => Number(b.project === here) - Number(a.project === here));
  const o = os[turn++ % Math.max(1, Math.min(3, os.length))];
  if (o) playShip({ id: str(o.id), project: str(o.project), title: str(o.title) });
}
/** A project an agent has proposed and nobody has answered yet, where it was asked. */
async function proposed(where: "thread" | "inbox"): Promise<void> {
  const a = (await rows("ask")).find((x) => x.state === "open" && ((x.parts as Row[] | undefined) ?? []).some((p) => isProjectSetup(p) && !p.answer));
  if (!a) return;
  if (where === "thread") go({ project: str(a.project) || null, screen: { kind: "thread", id: str(a.thread) } });
  else go({ project: null, screen: { kind: "needs", ask: str(a.id) } });
}
// ---- The second wave of motion ----

const PIECES: readonly Piece[] = ["handoff", "seal", "files"];
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const named = async (title: string): Promise<Row | undefined> => {
  for (let i = 0; i < 4; i++) {
    const t = (await rows("thread", { title }))[0];
    if (t) return t;
  }
  return undefined;
};
/** Looks for `sel` for up to `ms`. */
async function until(sel: string, ms = 6000): Promise<HTMLElement | null> {
  for (const end = performance.now() + ms; ; await wait(60)) {
    const el = document.querySelector<HTMLElement>(sel);
    if (el || performance.now() > end) return el;
  }
}
/** A Quick review of the review's own small project, whose Inbox can be cleared: these asks are answered for real. */
async function quickReview(): Promise<void> {
  const project = str((await named(FILES_THREAD))?.project) || null;
  go({ project, screen: { kind: "needs" } });
  await wait(300);
  (await until(".main.akn .rq-go, .mbi .mbi-rq", 3000))?.click();
}
/** All clear over the Inbox as it is: nobody's ask is answered. */
async function allClear(): Promise<void> {
  showAllClear(false);
  go({ project: null, screen: { kind: "needs" } });
  await wait(320);
  showAllClear(true);
}
/** An integration connected, in its own sheet: nothing is signed in. */
async function connect(id: string, account: string): Promise<void> {
  openIntegrations(id);
  await wait(900);
  openSetup({ integration: id, sample: account });
}
/** A phone paired while its code is on screen: none is made. */
async function openPairing(): Promise<void> {
  setSamplePaired(null);
  openOnboarding("devices");
  await wait(200);
  setViaPick("local");
  await until(".onb .pqr svg");
}
async function pairPhone(): Promise<void> {
  await openPairing();
  await wait(1200);
  setSamplePaired({ id: "sample", name: "Maya's iPhone", os: "iOS 27" });
}
async function finishSetup(): Promise<void> {
  setSampleReady(false);
  // Its end plays once a visit: pressed again, it is a new one.
  forgetVisit();
  openOnboarding("devices");
  await wait(500);
  setSampleReady(true);
  openOnboarding("ready");
}
const toThread = (t: Row | undefined): void => void (t && go({ project: str(t.project) || null, screen: { kind: "thread", id: str(t.id) } }));
/** The thread the review's own files are in (demo/polish-review.mjs). */
const files = async (): Promise<void> => toThread(await named(FILES_THREAD));
const FILES_THREAD = "Spring launch poster";

/** What would still be lost as a small icon on a dark page, a black one's own colour: seen, and no more. */
const SEEN: Record<string, { cap?: [number, number, number]; body?: string }> = { ink: { body: "#62645c" }, butter: { cap: [0.17, 0.17, 0.168] } };
/**
 * A capsule as an icon, for the pictures in art/. It stands at 16px in a list: on a dark page its metal mirrors the lit
 * room, not the page, and its body has the colour it keeps for small sizes. `lit` false: as the drawn ones are.
 */
function art(id: string, dark: boolean, px: number, lit = dark): string {
  const own = finishOf(id);
  const seen = SEEN[id] ?? {};
  const finish = lit ? { ...own, cap: { ...own.cap, rgb: seen.cap ?? own.cap.rgb }, body: { ...own.body, rgb: lin(seen.body ?? own.flat.body) } } : own;
  const c = document.createElement("canvas");
  c.width = c.height = px;
  draw(c, { caps: [{ finish, at: [0, 0, 0], q: RAIL }], cam: { far: 14, lens: 10.6, down: 0.04 }, shade: 0 }, { ground: dark ? "#121311" : "#f4f4f1", dark, lit }, 24);
  return c.toDataURL("image/webp", 0.92);
}

export function ReviewBar(): JSX.Element {
  const [open, setOpen] = createSignal(false, { ownedWrite: true });
  if (new URLSearchParams(location.search).has("film")) {
    (globalThis as { __film?: unknown }).__film = { ...film, setCrafted, playLaunch, running, shipOne, proposed, art, quickReview, allClear, connect, openPairing, pairPhone, finishSetup, files, setPlays, showAllClear, setSamplePaired, setSampleReady, onboarding: reviewed, openOnboarding, sampleSignIn, sampleRelay, sampleMac, sampleAllow, sampleMemory, sampleImport, sampleRead, flowOn };
    return null;
  }
  const Act = (p: { name: string; on: () => void }) => (
    <button type="button" onClick={() => (setOpen(false), p.on())}>
      {p.name}
    </button>
  );
  // In this review the setup guide is what is looked at: from anywhere else, one press runs it again from the start.
  if (flowOn())
    return (
      <Show when={place().screen.kind !== "onboarding"}>
        <div class="cft-bar ofl-again">
          <button type="button" class="cft-bar-b" onClick={() => void reviewed.startOver()}>
            Run setup again
          </button>
        </div>
      </Show>
    );
  const now = () => PIECES.every(plays);
  const Pick = <T extends string>(p: { label: string; at: () => T; options: ReadonlyArray<readonly [T, string]>; pick: (v: T) => void }) => (
    <div class="cft-bar-s" role="radiogroup" aria-label={p.label}>
      <For each={p.options}>
        {(o) => (
          <button type="button" role="radio" aria-checked={p.at() === o[0] ? "true" : "false"} onClick={() => p.pick(o[0])}>
            {o[1]}
          </button>
        )}
      </For>
    </div>
  );
  return (
    <div class="cft-bar">
      <button type="button" class="cft-bar-b" aria-expanded={open() ? "true" : "false"} onClick={() => setOpen(!open())}>
        {now() ? "New motion" : "As it is today"}
      </button>
      <Show when={open()}>
        <div class="cft-bar-m">
          <Pick label="Motion" at={() => (now() ? "new" : "today")} options={[["new", "New"], ["today", "As it is today"]]} pick={(v) => PIECES.forEach((x) => setPlays(x, v === "new"))} />
          <div class="cft-bar-p">
            <b>1 Inbox</b>
            <Act name="Start Quick review" on={() => void quickReview()} />
            <Act name="All clear" on={() => void allClear()} />
            <b>2 Connected</b>
            <Act name="Connect Notion" on={() => void connect("notion", "maya@northwind.example")} />
            <Act name="Pair an iPhone" on={() => void pairPhone()} />
            <Act name="Finish setup" on={() => void finishSetup()} />
            <b>3 Files</b>
            <Act name="Open the poster's thread" on={() => void files()} />
          </div>
          <div class="cft-bar-p">
            <Act name={mode() === "paper" ? "Dark" : "Light"} on={() => setTheme(mode() === "paper" ? "dark" : "light")} />
          </div>
        </div>
      </Show>
    </div>
  );
}
