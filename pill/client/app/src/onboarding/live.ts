// The setup guide's live half: the workspace's real rows read through @pill/sync, kept current as the hub (or an agent
// running `pill-hub` commands) changes them, and the guide's own progress on this device.

import { createEffect, createMemo, createSignal, onSettled } from "solid-js";
import type { Accessor } from "solid-js";
import type { Row } from "@pill/sync";
import { send, status, the, useHealth, useRow, useRows } from "../sync";
import { useModel } from "../model";
import { ASSISTANT_NAME, harnessName, str } from "../ui";
import { plainWords } from "../shell/refusals";
import { installedHarnesses, known, squash } from "../home/installedHarnesses";
import { hadSignIn, harnessOfAccount, harnessSourcesTaken, isMultiSource, runsNow, severalAuths, signInOf, signedIn, sourcesNow } from "../settings/harnessAuth";
import type { HarnessSources } from "../settings/harnessAuth";
import { useSettings } from "../settings/Settings";
import { routingRead, sourcesOn } from "../settings/sourcesOn";
import { useAuthOf } from "../settings/Auth";
import { connectionOf, relayWord, selfDevice, useRelayStatus } from "../settings/Devices";
import { useSecond } from "../settings/Overlay";
import { REVIEW, samplePaired } from "../kit/pieces";
import { answerOf, useFresh } from "../cua/fresh";
import { macOf } from "../cua/access";
import { hasFeature } from "../features";
import { getPlatform } from "../platform";
import type { PermissionState } from "../platform/types";
import { inDesktop } from "../shell/link";
import { flowOn } from "./flow/on";
import { lastSaid, listed, macRows, onMac } from "./flow/mac";
import type { MacRow } from "./flow/mac";
import { PROGRESS, freshProgress, readProgress } from "./state";
import type { Done, Progress } from "./state";
import { setCarried } from "./name";
import { shippedHarness } from "./data";
import type { HubCli } from "./data";

// ------------------------------------------------------------ progress, kept on this device

const [progress, setProgressNow] = createSignal<Progress>(readProgress(safeGet(PROGRESS)), { ownedWrite: true });
export { progress };

function safeGet(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

/** Changes the progress and keeps it: the tour's sample state and the steps passed, never a key or a code. */
export function setProgress(change: (p: Progress) => Progress): void {
  setProgressNow((was) => {
    const next = change(was);
    try {
      localStorage.setItem(PROGRESS, JSON.stringify({ ...next, tour: { ...next.tour, plugDraft: "" } }));
    } catch {
      // Private mode: kept for this page only.
    }
    return next;
  });
}
/** macOS may quit Pill to apply a permission: the guide opens at its step again (`resumeStep`). */
export const keepResume = (): void => setProgress((p) => ({ ...p, resume: { step: "permissions", at: Date.now() } }));
export function forgetResume(): void {
  if (progress().resume) setProgress(({ resume: _, ...p }) => p);
}
/** The tour started over: its sample state and the steps passed, forgotten. */
export const resetProgress = () => setProgress(() => freshProgress());

// ------------------------------------------------------------ the workspace, as setup reads it

export interface Setup {
  /** The assistant's name as the workspace carries it. */
  name: Accessor<string>;
  /** Where the workspace keeps the assistant's picture; none while it has none (the default). */
  picture: Accessor<string | null>;
  /** The harnesses added to the workspace. */
  added: Accessor<Row[]>;
  /** The added harnesses that can run now: signed in, or on an API provider. */
  ready: Accessor<Row[]>;
  /** Harnesses a connected machine has installed and the workspace has not added, each once. */
  installed: Accessor<Array<{ harness: string; signedIn: boolean }>>;
  /** Whether `memory.detect` has answered yet. */
  detected: Accessor<boolean>;
  /** Answered, and no connected machine has any harness Pill supports, one the workspace added included (adding one never turns this). */
  noneInstalled: Accessor<boolean>;
  accounts: Accessor<Row[]>;
  pillRouter: Accessor<Row | null>;
  /** What OpenCode or Pi runs on now, by the name its row has, where several are offered: a way in joins it. Nothing for any other. */
  sourcesOf: (name: string) => HarnessSources | undefined;
  authOf: ReturnType<typeof useAuthOf>["authOf"];
  isReady: (harness: string) => boolean;
  rowOf: (harness: string) => Row | undefined;
  /** `harness.add`, one at a time, with the hub's words on a refusal: true once the hub took it. */
  addHarness: (harness: string) => Promise<boolean>;
  /** The added harnesses that cannot run yet (no sign-in or provider), by canonical id. */
  unready: Accessor<string[]>;
  busy: Accessor<string | null>;
  whyFor: (harness: string) => string | null;
  /** The harnesses (canonical ids) whose sign-in waits on the person now (waiting, or being checked). */
  signInHarnesses: Accessor<string[]>;
  conn: Accessor<ReturnType<typeof connectionOf>>;
  relay: Accessor<{ word: string; tone: string }>;
  /** The devices signed in now, this one first. */
  devices: Accessor<Row[]>;
  self: Accessor<string>;
  /** Devices besides this one, by name. */
  others: Accessor<Row[]>;
  /** Devices waiting on a member's approval now. */
  waiting: Accessor<Row[]>;
  done: Accessor<Done>;
  /** The assistant has a name of its own: named here, or anywhere else (an agent, Settings, another device). */
  named: Accessor<boolean>;
  /** How a shell on the hub's machine reaches it (`hub.status`'s `cli`, the member's alone), once read. */
  cli: Accessor<HubCli | null>;
  /** The name of the computer the hub runs on, once read. */
  machine: Accessor<string>;
  /** What Pill may do on this Mac. */
  mac: MacSetup;
}

/** The Permissions step's side of setup: this Mac's rows, and what a press on one does. */
export interface MacSetup {
  /** Whether the step is in the guide (flow/mac.ts `listed`); undefined until that is known. */
  listed: Accessor<boolean | undefined>;
  /** The rows as they last stood. */
  rows: Accessor<MacRow[]>;
  /** The app macOS lists them under, and its version by number, as the machine says them. */
  app: Accessor<string>;
  macos: Accessor<string>;
  /** Pill on this Mac answers now. */
  answers: Accessor<boolean>;
  /** Those pressed on this visit. */
  pressed: Accessor<ReadonlySet<string>>;
  /** Asks for one: "" once it was taken, else why not. */
  press: (id: string) => Promise<string>;
  /** Kept fresh while `on`, by the screen that shows them. */
  watch: (on: Accessor<boolean>) => void;
}

/** This Mac's permissions, live. Its rows are the ones Settings, Places lists; the notifications are this app's own. */
function useMac(): MacSetup {
  // The screen's own width says nothing of the computer: a window made narrow is on the same Mac (`useThisComputer`
  // takes one for a phone).
  const here = inDesktop(location.origin, globalThis);
  const mac = onMac(globalThis.navigator);
  const app = getPlatform().kind === "desktop";
  const workspaces = useRows("workspace", () => ({ kind: "workspace" }));
  // Whether what is not in this device's copy is truly not there: before it has caught up, a row missing is only late.
  const whole = () => !!status()?.caughtUp;
  const localNode = createMemo(() => (workspaces()[0] ? str(workspaces()[0]!.local_node) : undefined));
  const row = useRow("node", () => (here && mac ? localNode() || null : null));
  // As it last stood: a machine starting again says nothing of its permissions until its first look ends.
  const node = createMemo((was: Row | null | undefined) => lastSaid(was, row()) as Row | null | undefined);
  const health = useHealth();
  const [push, setPush] = createSignal<PermissionState | null | undefined>(app ? undefined : null, { ownedWrite: true });
  const readPush = () => {
    if (app && here && mac) void getPlatform().push.permission(false).then((p) => void setPush(p));
  };
  onSettled(readPush);
  const offered = () => (status()?.features ? flowOn() && hasFeature("onboarding_permissions") : undefined);
  const is = createMemo(() => listed({ offered: offered(), here, mac, localNode: localNode() || (whole() ? localNode() : undefined), node: node() ?? (whole() ? node() : undefined), push: push() }));
  const rows = createMemo(() => macRows(node(), push()));
  const answers = () => {
    const places = (health()?.places as Row[] | undefined) ?? null;
    return status()?.line === "open" && (!places || places.some((x) => x.kind === "node" && str(x.id) === localNode() && x.up === true));
  };
  const [pressed, setPressed] = createSignal<ReadonlySet<string>>(new Set(), { ownedWrite: true });
  let look: (within: number) => void = () => {};
  const press = async (id: string): Promise<string> => {
    const row = rows().find((r) => r.id === id);
    if (!row?.press) return "";
    setPressed((was) => new Set([...was, id]));
    if (row.press === "notify") {
      // Answered only when the person answers macOS: never waited for here.
      void getPlatform().push.permission(true).then((p) => void setPush(p));
      return "";
    }
    const fallback = row.press === "node.cua_permission_open" ? "Couldn't open System Settings" : "Couldn't ask macOS";
    try {
      const a = await answerOf(row.press, { node: localNode() ?? "", permission: id });
      if (!a.ok) return plainWords(str(a.reason), fallback);
      // macOS may quit Pill to apply it: this app alone, never a browser on the same Mac.
      if (app) keepResume();
      look(1000);
      return "";
    } catch {
      return fallback;
    }
  };
  const says = createMemo(() => macOf(node()));
  return {
    listed: is,
    rows,
    app: () => says().app || "Pill",
    macos: () => says().macos,
    answers,
    pressed,
    press,
    // Each look starts a process on the Mac: none while this app's notifications are all that is left.
    watch: (on) => void (look = useFresh({ on, node: () => localNode() ?? "", said: () => !!row()?.computer_use && rows().some((r) => r.id !== "notifications" && r.state !== "on"), also: readPush })),
  };
}

/** What setup reads, live: every row it shows is the workspace's own. */
export function useSetup(): Setup {
  const m = useModel();
  const harnesses = useRows("harness", () => ({ kind: "harness", order: [{ field: "name" }] }));
  const accounts = useRows("account", () => ({ kind: "account", order: [{ field: "name" }] }));
  const signIns = useRows("sign_in", () => ({ kind: "sign_in" }));
  const deviceRows = useRows("device", () => ({ kind: "device", order: [{ field: "name" }] }));
  const [machines, setMachines] = createSignal<Row[]>([], { ownedWrite: true });
  const [detected, setDetected] = createSignal(false, { ownedWrite: true });
  const [busy, setBusy] = createSignal<string | null>(null, { ownedWrite: true });
  const [why, setWhy] = createSignal<{ key: string; text: string } | null>(null, { ownedWrite: true });
  const [hub, setHub] = createSignal<Row | null>(null, { ownedWrite: true });
  onSettled(() => {
    let p: ReturnType<typeof the>;
    try {
      p = the();
    } catch {
      return;
    }
    p.read<Row>("hub.status", {})
      .then((a) => setHub(() => a))
      .catch(() => {});
    p.read<Row>("memory.detect", {})
      .then((a) => setMachines((a.machines as Row[] | undefined) ?? []))
      .catch(() => setMachines([]))
      .finally(() => setDetected(true));
  });
  const added = createMemo(() => harnesses().filter((h: Row) => h.state !== "available"));
  const rowOf = (harness: string) => added().find((h) => squash(str(h.name)) === squash(harness));
  // Only harnesses Pill supports: the workspace's (available or added) and those it ships.
  const installed = createMemo(() => installedHarnesses(machines(), (name) => !!rowOf(name), known(harnesses())));
  const noneInstalled = createMemo(() => detected() && !installedHarnesses(machines(), () => false, known(harnesses())).length);
  const ws = () => m.workspace();
  const pillRouter = () => (ws()?.pill_router as Row | undefined) ?? null;
  const routing = () => routingRead(ws()?.routing);
  const { authOf } = useAuthOf(accounts, routing, pillRouter);
  const runs = (name: string) => runsNow(name, accounts(), routing(), authOf(name), pillRouter());
  const settings = useSettings();
  const sourcesOf = (name: string) => {
    if (!isMultiSource(name) || !sourcesOn() || !harnessSourcesTaken(settings())) return undefined;
    const now = sourcesNow(name, accounts(), routing(), authOf(name));
    if (severalAuths(name, accounts(), routing())) return now;
    // Not on several yet: its own account stays only where it was ever signed in, or one that never was is tried first.
    const own = signInOf(name, accounts());
    return { ...now, account: now.account && !!own && (signedIn(own) || hadSignIn(own)) };
  };
  const isReady = (harness: string) => !!rowOf(harness) && runs(str(rowOf(harness)!.name));
  const ready = createMemo(() => added().filter((h) => runs(str(h.name))));
  let adding = false;
  const addHarness = (harness: string): Promise<boolean> => {
    if (adding) return Promise.resolve(false);
    adding = true;
    setBusy(harness);
    setWhy(null);
    return send("harness.add", { name: harness, version: "latest" })
      .answer.catch((e: unknown) => ({ ok: false, reason: e }) as const)
      .then((a) => {
        if (!a.ok) setWhy({ key: harness, text: plainWords((a as { reason?: unknown }).reason, `Couldn't add ${harnessName(harness)}`) });
        setBusy(null);
        adding = false;
        return a.ok;
      });
  };
  const unready = createMemo(() => added().filter((h) => !runs(str(h.name))).map((h) => shippedHarness(str(h.name))?.id ?? str(h.name)));
  // A sign-in being checked is still the person's (as AccountPanel shows it): its panel stays open.
  const signInHarnesses = createMemo(() => {
    const out = new Set<string>();
    for (const x of signIns()) {
      if (x.state !== "waiting" && x.state !== "checking") continue;
      const a = accounts().find((r) => str(r.name) === str(x.account));
      const h = a ? harnessOfAccount(a) : null;
      if (h) out.add(h);
    }
    return [...out];
  });
  const conn = createMemo(() => connectionOf(ws()));
  const live = useRelayStatus(() => conn().relayOn);
  const relay = () => relayWord(live(), conn().relayOn);
  const self = createMemo(selfDevice);
  const devices = createMemo(() => {
    const shown = deviceRows().filter((d) => !d.revoked);
    // A review build's sample phone counts as the real one would: Continue opens, the preview shows it.
    if (REVIEW && samplePaired()) shown.push({ ...samplePaired()! } as unknown as Row);
    return [...shown.filter((d) => d.id === self()), ...shown.filter((d) => d.id !== self())];
  });
  const others = createMemo(() => devices().filter((d) => d.id !== self()));
  const now = useSecond();
  const waiting = createMemo(() => (((ws()?.pairing_requests as Row[] | undefined) ?? []) as Row[]).filter((r) => r.state === "waiting" && Number(r.expires_at) > now()));
  const name = () => str(ws()?.assistant_name) || ASSISTANT_NAME;
  const picture = () => str(ws()?.assistant_picture) || null;
  // What the name step saves against is the workspace's name, whether or not the step is on screen.
  createEffect(name, (n) => void setCarried(n));
  const named = () => progress().nameDone || (!!str(ws()?.assistant_name).trim() && str(ws()?.assistant_name).trim() !== ASSISTANT_NAME);
  const done = createMemo<Done>(() => {
    const p = progress();
    return { how: p.tourDone, assistant: named(), harnesses: ready().length > 0, devices: others().length > 0, ready: false };
  });
  const cli = (): HubCli | null => {
    const c = hub()?.cli as Row | undefined;
    return c && (str(c.data) || str(c.bin)) ? { bin: str(c.bin) || null, data: str(c.data) || null } : null;
  };
  const machine = () => str((hub()?.machine as Row | undefined)?.name);
  const mac = useMac();
  return {
    name,
    picture,
    added,
    ready,
    installed,
    detected,
    noneInstalled,
    accounts,
    pillRouter,
    sourcesOf,
    authOf,
    isReady,
    rowOf,
    addHarness,
    busy,
    whyFor: (key) => (why()?.key === key ? why()!.text : null),
    unready,
    signInHarnesses,
    conn,
    relay,
    devices,
    self,
    others,
    waiting,
    done,
    named,
    cli,
    machine,
    mac,
  };
}
