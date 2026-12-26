// The review's own controls over the guide (`VITE_PILL_REVIEW=on`; no other build has them): any screen, the moments
// that are otherwise waited for (a sign-in finishing, a phone pairing, an agent at work), and the first run again.

import { Show, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { ASSISTANT_NAME, str } from "../../ui";
import { mode, setTheme } from "../../theme";
import { REVIEW, setSamplePaired } from "../../kit/pieces";
import { send, the } from "../../sync";
import { place } from "../../route";
import type { OnboardingStep } from "../data";
import { forgetVisit } from "../host";
import { resetProgress, setProgress } from "../live";
import { film } from "../../craft/clock";
import { openOnboarding } from "../parts";
import { ALL_MAC, clearSamples, sampleAllow, sampleMac, sampleRelay, sampleSignIn, sampledMac } from "./sample";
import { flowOn, setFlow } from "./on";
import { standPairing } from "../../home/usePairing";
import type { PairStage } from "../../home/usePairing";

const [run, setRun] = createSignal(1, { ownedWrite: true });
/** Which first run this is: a new one draws the guide afresh. */
export const flowRun = run;

/** The workspace's harnesses, as this device holds them. */
const held = (): Promise<Row[]> =>
  new Promise((res) => {
    const p = the();
    let keys: string[] = [];
    const stop = p.watchList({ kind: "harness" }, (k) => (keys = k));
    setTimeout(() => (stop(), res(keys.map((id) => p.row("harness", id)).filter((r): r is Row => !!r))), 400);
  });

let timers: ReturnType<typeof setTimeout>[] = [];
const later = (ms: number, f: () => void) => void timers.push(setTimeout(f, ms));
const on = (step: OnboardingStep): number => {
  timers.forEach(clearTimeout);
  timers = [];
  const sc = place().screen;
  if (sc.kind === "onboarding" && sc.step === step) return 0;
  openOnboarding(step);
  return 1300;
};
const SERVER = { relay: "https://pairing-relay.eu-central-1.harbour-studio.example:8443", hub: "k7wq2mxd4tzrn8vbaf3cjy6h5ps9legu" };
export const PHONE = { id: "sample", name: "Maya's iPhone", os: "iOS 27" };
export const reviewed = {
  signIn: () => later(on("harnesses"), () => sampleSignIn("claude-code")),
  pair: () => later(on("devices"), () => (sampleRelay(true), later(500, () => setSamplePaired(PHONE)))),
  agent: () => {
    clearSamples();
    setProgress((p) => ({ ...p, nameDone: false }));
    const from = on("agent") + 500;
    later(from, () => setProgress((p) => ({ ...p, nameDone: true })));
    later(from + 1100, () => sampleSignIn("claude-code"));
    later(from + 2200, () => sampleRelay(true));
    later(from + 3300, () => setSamplePaired(PHONE));
  },
  /** The first of them still not allowed. */
  allowNext: () => {
    const next = ALL_MAC.find((id) => !sampledMac().on.includes(id));
    later(on("permissions"), () => next && sampleAllow([next]));
  },
  allowAll: () => later(on("permissions"), () => sampleAllow(ALL_MAC)),
  /** Another first run: whether the step is in the guide is told once a visit. */
  notMac: () => {
    sampleMac({ mac: !sampledMac().mac });
    on("harnesses");
    setRun((n) => n + 1);
  },
  /** The connect screen, as it stands at any point of a pairing. */
  join: (stage: PairStage) => later(on("join") + 100, () => standPairing(stage)),
  /** This page as a desktop shell opens it (sampleShell.ts). */
  shell: (mode: string) => {
    const at = new URL(location.href);
    at.searchParams.set("shell", mode);
    at.hash = "";
    location.href = at.href;
  },
  /** As the workspace was made: nothing named, added, turned on or paired. */
  async startOver(): Promise<void> {
    on("welcome");
    clearSamples();
    forgetVisit();
    resetProgress();
    void send("workspace.name_assistant", { name: ASSISTANT_NAME }).answer.catch(() => {});
    void send("workspace.set_connection", { relay: false }).answer.catch(() => {});
    for (const h of await held()) if (h.state !== "available") void send("harness.remove", { harness: str(h.name) }).answer.catch(() => {});
    openOnboarding("welcome");
    setRun((n) => n + 1);
  },
};

export function ReviewFlow(): JSX.Element {
  const [open, setOpen] = createSignal(false, { ownedWrite: true });
  if (!REVIEW) return null;
  if (new URLSearchParams(location.search).has("film")) {
    // The app's own bar has the clock in hand; where there is no app (Choosing.tsx), this does.
    (globalThis as { __film?: unknown }).__film ??= { ...film, onboarding: reviewed, openOnboarding };
    return null;
  }
  const Act = (p: { name: string; on: () => void }) => (
    <button type="button" onClick={() => (setOpen(false), p.on())}>
      {p.name}
    </button>
  );
  return (
    <div class="ofl-rv">
      <Show when={open()}>
        <div class="ofl-rv-m">
          <Act name="Start over" on={() => void reviewed.startOver()} />
          <Act name="A sign-in finishes" on={reviewed.signIn} />
          <Act name="A phone pairs" on={reviewed.pair} />
          <Act name="An agent sets it up" on={reviewed.agent} />
          <Act name="Allow the next one" on={reviewed.allowNext} />
          <Act name="Allow all" on={reviewed.allowAll} />
          <hr />
          <Act name="Welcome" on={() => void on("welcome")} />
          <Act name="Connect to another device" on={() => void on("join")} />
          <Act name="Name" on={() => void on("assistant")} />
          <Act name="Connect" on={() => void on("harnesses")} />
          <Act name="Permissions" on={() => void on("permissions")} />
          <Act name="Phone" on={() => void on("devices")} />
          <Act name="Hand it to your agent" on={() => void on("agent")} />
          <Act name="Ready" on={() => void on("ready")} />
          <hr />
          <Act name={sampledMac().macos === "27.3" ? "macOS 27.2" : "macOS 27.3"} on={() => sampleMac({ macos: sampledMac().macos === "27.3" ? "27.2" : "27.3" })} />
          <Act name="Some apps only" on={() => (sampleMac({ macos: "27.3", some: true, on: sampledMac().on.filter((id) => id !== "accessibility") }), void on("permissions"))} />
          <Act name={sampledMac().answers ? "Pill not answering" : "Pill answering"} on={() => sampleMac({ answers: !sampledMac().answers })} />
          <Act name={sampledMac().mac ? "Not a Mac" : "A Mac"} on={reviewed.notMac} />
          <hr />
          <Act name="A link used before" on={() => reviewed.join({ at: "fault", fault: "unpaired" })} />
          <Act name="A link of its own computer" on={() => reviewed.join({ at: "fault", fault: "nearOnly" })} />
          <Act name="Another server" on={() => reviewed.join({ at: "confirm", relay: SERVER })} />
          <Act name="Connecting" on={() => reviewed.join({ at: "connecting" })} />
          <Act name="Waiting for approval" on={() => reviewed.join({ at: "waiting", expiresAt: Date.now() + 162_000 })} />
          <Act name="Connected" on={() => reviewed.join({ at: "paired" })} />
          <Act name="Not saved" on={() => reviewed.join({ at: "fault", fault: "notSaved" })} />
          <hr />
          <Act name="Desktop app, Pill here" on={() => reviewed.shell("local")} />
          <Act name="Desktop app, connected" on={() => reviewed.shell("connected")} />
          <Act name="Choosing again" on={() => reviewed.shell("choosing")} />
          <Act name="Choosing, never used" on={() => reviewed.shell("choosing:unused")} />
          <Act name="Key store locked" on={() => reviewed.shell("connected:locked")} />
          <hr />
          <Act name={mode() === "paper" ? "Dark" : "Light"} on={() => setTheme(mode() === "paper" ? "dark" : "light")} />
          <Act name={flowOn() ? "Show today's" : "Show the new one"} on={() => setFlow(!flowOn())} />
        </div>
      </Show>
      <button type="button" class="ofl-rv-b" aria-expanded={open() ? "true" : "false"} onClick={() => setOpen(!open())}>
        Review
      </button>
    </div>
  );
}
