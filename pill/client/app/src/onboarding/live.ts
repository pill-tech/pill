// The setup guide's live half: the workspace's real rows read through @pill/sync, kept current as the hub (or an agent
// running `pill-hub` commands) changes them, and the guide's own progress on this device.

import { createEffect, createMemo, createSignal, onSettled } from "solid-js";
import type { Accessor } from "solid-js";
import type { Row } from "@pill/sync";
import { send, status, the, useHealth, useRow, useRows, useRowsLoaded } from "../sync";
import { useModel } from "../model";
import { ASSISTANT_NAME, harnessName, str } from "../ui";
import { plainWords } from "../shell/refusals";
import { allLooked, installedHarnesses, known, squash } from "../home/installedHarnesses";
import type { InstalledHarness } from "../home/installedHarnesses";
import { isMobileDevice } from "../home/pair";
import { hadSignIn, harnessOfAccount, harnessSourcesTaken, isMultiSource, severalAuths, signInOf, signedIn, sourcesNow } from "../settings/harnessAuth";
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
import { hubIsThisComputer } from "../shell/link";
import { flowOn } from "./flow/on";
import { lastSaid, listed, macRows, onMac } from "./flow/mac";
import type { MacRow } from "./flow/mac";
import { addsOf, appsLine, appsOf, folderKey, foundRows, lineOf, rowNow, severalMachines } from "../memory/found";
import type { FoundRow, RowNow } from "../memory/found";
import { PROGRESS, freshProgress, readProgress } from "./state";
import type { Done, Progress } from "./state";
import { setCarried } from "./name";
import { useApiSetup } from "./providers";
import type { ApiSetup } from "./providers";
import { shippedHarness } from "./data";
import type { HubCli } from "./data";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/onboarding";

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
  installed: Accessor<InstalledHarness[]>;
  /** Whether `memory.detect` has answered yet. */
  detected: Accessor<boolean>;
  /** Answered, and by every machine: a harness none of them named is on none. */
  allLooked: Accessor<boolean>;
  /** Answered, and no connected machine has any harness Pill supports, one the workspace added included (adding one never turns this). One too old for Pill doesn't count. */
  noneInstalled: Accessor<boolean>;
  accounts: Accessor<Row[]>;
  pillRouter: Accessor<Row | null>;
  /** What OpenCode or Pi runs on now, by the name its row has, where several are offered: a way in joins it. Nothing for any other. */
  sourcesOf: (name: string) => HarnessSources | undefined;
  authOf: ReturnType<typeof useAuthOf>["authOf"];
  /** Its API providers: one added is connected and its models picked here, whatever screen asked (providers.ts). */
  api: ApiSetup;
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
  /** Devices besides this one, computers and phones alike. */
  others: Accessor<Row[]>;
  /** The phones and tablets, this one with them where it is one: what the Phone step is about. */
  phones: Accessor<Row[]>;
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
  /** The past sessions on the machines, to import. */
  memory: MemorySetup;
}

/** A row of the Memory step as it stands now. */
export interface MemoryRow extends FoundRow {
  now: RowNow;
  /** Pressed, and the hub has not answered yet. */
  pressed: boolean;
  /** What it says under its name, fact by fact. */
  line: string[];
}
/** The Memory step's side of setup: the sessions found on the machines, and what a press on them does. */
export interface MemorySetup {
  /** The hub offers it. */
  offered: Accessor<boolean>;
  /** Whether there is anything to import, imported already or not; undefined until that is known. */
  listed: Accessor<boolean | undefined>;
  /** The rows and their order as first found; how each stands, as it is now. */
  rows: Accessor<MemoryRow[]>;
  /** The rows are from more than one machine. */
  several: Accessor<boolean>;
  /** The line for the apps whose sessions these are; "" for none. */
  apps: Accessor<string>;
  /** How many of their sessions Memory has, by the counts on screen: told once for all that is pressed together. */
  taken: Accessor<number>;
  /** The hub took something on this visit. */
  took: Accessor<boolean>;
  /** Imports these rows: every folder of each that Memory has not. */
  add: (rows: readonly MemoryRow[]) => Promise<void>;
  /** Reads again what could not be read. */
  again: (row: MemoryRow) => Promise<void>;
  /** Why a row's press did not go through, until the next one; "" for none. */
  whyFor: (row: MemoryRow) => string;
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
  const here = hubIsThisComputer();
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
    const fallback = row.press === "node.cua_permission_open" ? t("onboarding.mac.notOpened") : t("onboarding.mac.notAsked");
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

/** What the Memory step is made from: the workspace's own rows, or a review's samples of them (flow/sample.ts). */
export interface MemoryFacts {
  offered: Accessor<boolean | undefined>;
  /** What `memory.detect` said; null until it has answered. */
  machines: Accessor<readonly Row[] | null>;
  harnesses: Accessor<readonly Row[]>;
  sources: Accessor<readonly Row[]>;
  /** This device's copy is the workspace's: a harness or a source not in it is not there. */
  whole: Accessor<boolean>;
  /** The computer in front of the person; "" where that is none of them. */
  first: Accessor<string>;
  send: (name: string, args: Record<string, unknown>) => Promise<{ ok: boolean; rejected?: { why?: unknown } }>;
}
/** How long a folder asked to be read again may say nothing before its row says again that it could not be. */
const AGAIN_MS = 10_000;

export function memoryOf(f: MemoryFacts): MemorySetup {
  // Fixed once there is anything: what is added on a machine later waits for the next visit.
  type Found = { rows: FoundRow[]; apps: string; many: boolean; several: boolean };
  const found = createMemo((was: Found | null | undefined): Found | null => {
    if (was?.rows.length) return was;
    const machines = f.machines();
    if (!f.offered() || !machines || !f.whole()) return null;
    const up = machines.filter((m) => m.connected !== false);
    const rows = foundRows(up, f.harnesses(), { extra: true, first: f.first() }).filter((r) => r.known && !r.usageOnly);
    return { rows, apps: appsLine(appsOf(up, rows)), many: severalMachines(machines), several: new Set(rows.map((r) => r.node)).size > 1 };
  });
  // Pressed and not answered yet, by row: what each said as it was pressed.
  const [pressed, setPressed] = createSignal<ReadonlyMap<string, string[]>>(new Map(), { ownedWrite: true });
  const [why, setWhy] = createSignal<ReadonlySet<string>>(new Set(), { ownedWrite: true });
  // Taken by the hub, until its source is in this device's copy.
  const [taken, setTaken] = createSignal<ReadonlySet<string>>(new Set(), { ownedWrite: true });
  const [took, setTook] = createSignal(false, { ownedWrite: true });
  const [sending, setSending] = createSignal(0, { ownedWrite: true });
  // Asked to be read again: the source as it stood then, until it says anything new.
  const [again, setAgain] = createSignal<ReadonlyMap<string, string>>(new Map(), { ownedWrite: true });
  const stands = (key: string): string => {
    const x = f.sources().find((r) => folderKey(str(r.node), str(r.path)) === key);
    return x ? JSON.stringify([x.state, x.last_read, x.rev]) : "";
  };
  createEffect(f.sources, (now) => {
    const in_ = new Set(now.map((r) => folderKey(str(r.node), str(r.path))));
    setTaken((was) => ([...was].some((k) => in_.has(k)) ? new Set([...was].filter((k) => !in_.has(k))) : was));
  });
  const rows = createMemo(() =>
    (found()?.rows ?? []).map((r): MemoryRow => {
      const now = rowNow(r, f.sources(), true, taken());
      const held = pressed().get(r.key);
      const waits = now.failed.length > 0 && now.failed.every((p) => again().get(folderKey(r.node, p)) === stands(folderKey(r.node, p)));
      return { ...r, now, pressed: !!held || waits, line: held ?? lineOf(r, { machine: found()!.several, more: now.state === "new" && now.had > 0 ? now.left : 0 }) };
    }),
  );
  const sum = createMemo((was: number | undefined): number => (sending() > 0 ? (was ?? 0) : rows().reduce((n, r) => n + r.now.had, 0)));
  const busy = new Set<string>();
  const without = (key: string) => (was: ReadonlySet<string>) => new Set([...was].filter((k) => k !== key));
  /** One row's press: held until every answer it asked for is in. */
  const hold = async (r: MemoryRow, work: () => Promise<void>) => {
    if (busy.has(r.key)) return;
    busy.add(r.key);
    setWhy(without(r.key));
    setPressed((was) => new Map([...was, [r.key, r.line]]));
    try {
      await work();
    } finally {
      busy.delete(r.key);
      setPressed((was) => new Map([...was].filter(([k]) => k !== r.key)));
    }
  };
  /** What the hub answered; null where it was never reached, or the command could not be sent at all. */
  const answer = async (name: string, args: Record<string, unknown>) => {
    try {
      return await f.send(name, args);
    } catch {
      return null;
    }
  };
  const add = async (which: readonly MemoryRow[]) => {
    setSending((n) => n + 1);
    try {
      await Promise.all(
        which.map((r) =>
          hold(r, async () => {
            const sent = await Promise.all(
              addsOf(r, r.now.missing, found()?.many ?? false).map(async (a) => {
                const got = await answer("source.add", a);
                // There already: another device was first.
                return { key: folderKey(a.node, a.path), ok: got?.ok === true || got?.rejected?.why === "exists" };
              }),
            );
            const ok = sent.filter((x) => x.ok).map((x) => x.key);
            if (ok.length) {
              setTook(true);
              setTaken((was) => new Set([...was, ...ok.filter((k) => !stands(k))]));
            }
            if (ok.length < sent.length) setWhy((was) => new Set([...was, r.key]));
          }),
        ),
      );
    } finally {
      setSending((n) => n - 1);
    }
  };
  return {
    offered: () => f.offered() === true,
    listed: () => (f.offered() === false ? false : found() ? found()!.rows.length > 0 : undefined),
    rows,
    several: () => found()?.several ?? false,
    apps: () => found()?.apps ?? "",
    taken: sum,
    took,
    add,
    again: (r) =>
      hold(r, async () => {
        await Promise.all(
          r.now.failed.map(async (path) => {
            const key = folderKey(r.node, path);
            const stood = stands(key);
            const got = await answer("source.rescan", { node: r.node, path });
            if (!got?.ok) return;
            setAgain((was) => new Map([...was, [key, stood]]));
            setTimeout(() => setAgain((was) => new Map([...was].filter(([k, v]) => k !== key || v !== stood))), AGAIN_MS);
          }),
        );
      }),
    whyFor: (r) => (why().has(r.key) ? t("onboarding.memory.failed") : ""),
  };
}

/** The past sessions on the workspace's machines, live. */
function useMemory(machines: Accessor<readonly Row[] | null>): MemorySetup {
  // Read with whether each has loaded: a list not in yet would say there is nothing here, and that is kept for the visit.
  const harnesses = useRowsLoaded("harness", () => ({ kind: "harness", order: [{ field: "name" }] }));
  const sources = useRowsLoaded("source", () => ({ kind: "source", order: [{ field: "name" }] }));
  // (it says which machine is this computer, whose rows are first, and the order is kept too)
  const workspaces = useRowsLoaded("workspace", () => ({ kind: "workspace" }));
  const here = hubIsThisComputer();
  return memoryOf({
    offered: () => (status()?.features ? flowOn() && hasFeature("onboarding_memory_import") : undefined),
    machines,
    harnesses: harnesses.rows,
    sources: sources.rows,
    whole: () => harnesses.loaded() && sources.loaded() && (!here || workspaces.loaded()),
    first: () => (here ? str(workspaces.rows()[0]?.local_node) : ""),
    send: (name, args) => send(name, args).answer as Promise<{ ok: boolean; rejected?: { why?: unknown } }>,
  });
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
  // One too old for Pill is not one to start with: the two suggested still stand beside it.
  const noneInstalled = createMemo(() => detected() && !installedHarnesses(machines(), () => false, known(harnesses())).some((h) => !h.outdated));
  const ws = () => m.workspace();
  const pillRouter = () => (ws()?.pill_router as Row | undefined) ?? null;
  const routing = () => routingRead(ws()?.routing);
  const { authOf } = useAuthOf(accounts, routing, pillRouter);
  const settings = useSettings();
  const sourcesOf = (name: string) => {
    // A hub that offers several sources takes them: while its settings are still on their way it is not asked for one
    // alone, which would drop the rest.
    if (!isMultiSource(name) || !sourcesOn() || (settings() !== null && !harnessSourcesTaken(settings()))) return undefined;
    const now = sourcesNow(name, accounts(), routing(), authOf(name));
    if (severalAuths(name, accounts(), routing())) return now;
    // Not on several yet: its own account stays only where it was ever signed in, or one that never was is tried first.
    const own = signInOf(name, accounts());
    return { ...now, account: now.account && !!own && (signedIn(own) || hadSignIn(own)) };
  };
  const api = useApiSetup({ accounts, routing, authOf, pillRouter, sourcesOf });
  const runs = api.runs;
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
        if (!a.ok) setWhy({ key: harness, text: plainWords((a as { reason?: unknown }).reason, t("onboarding.harness.notAdded", { name: harnessName(harness) })) });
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
  const phones = createMemo(() => devices().filter((d) => isMobileDevice(d)));
  const now = useSecond();
  const waiting = createMemo(() => (((ws()?.pairing_requests as Row[] | undefined) ?? []) as Row[]).filter((r) => r.state === "waiting" && Number(r.expires_at) > now()));
  const name = () => str(ws()?.assistant_name) || ASSISTANT_NAME;
  const picture = () => str(ws()?.assistant_picture) || null;
  // What the name step saves against is the workspace's name, whether or not the step is on screen.
  createEffect(name, (n) => void setCarried(n));
  const named = () => progress().nameDone || (!!str(ws()?.assistant_name).trim() && str(ws()?.assistant_name).trim() !== ASSISTANT_NAME);
  const done = createMemo<Done>(() => {
    const p = progress();
    return { how: p.tourDone, assistant: named(), harnesses: ready().length > 0, devices: phones().length > 0, ready: false };
  });
  const cli = (): HubCli | null => {
    const c = hub()?.cli as Row | undefined;
    return c && (str(c.data) || str(c.bin)) ? { bin: str(c.bin) || null, data: str(c.data) || null } : null;
  };
  const machine = () => str((hub()?.machine as Row | undefined)?.name);
  const mac = useMac();
  const memory = useMemory(() => (detected() ? machines() : null));
  return {
    name,
    picture,
    added,
    ready,
    installed,
    detected,
    allLooked: () => allLooked(machines()),
    noneInstalled,
    accounts,
    pillRouter,
    sourcesOf,
    authOf,
    api,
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
    phones,
    waiting,
    done,
    named,
    cli,
    machine,
    mac,
    memory,
  };
}
