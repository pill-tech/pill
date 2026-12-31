// A review build's samples (`VITE_PILL_REVIEW=on`): a sign-in finished, a phone paired, an agent at work, as the guide
// would show the real ones, on a machine that has Claude Code and Codex. Nothing is signed in and no device is made. In any other build `sampled` is what it was given.

import { createMemo, createSignal } from "solid-js";
import type { Row } from "@pill/sync";
import { REVIEW, samplePaired, setSamplePaired } from "../../kit/pieces";
import type { MacSetup, MemorySetup, Setup } from "../live";
import { keepResume, memoryOf } from "../live";
import type { MacPermission } from "../../kit/permission";
import type { PermissionState } from "../../platform/types";
import { macRows } from "./mac";
import { squash } from "../../home/installedHarnesses";
import { str } from "../../ui";

const [signedIn, setSignedIn] = createSignal<readonly string[]>([], { ownedWrite: true });
const [relay, setRelay] = createSignal(false, { ownedWrite: true });
export const sampleSignIn = (harness: string): void => void setSignedIn((x) => (x.includes(harness) ? x : [...x, harness]));
/** A review build's sample sign-in is done: Home goes by it too. */
export const sampledReady = (): boolean => REVIEW && signedIn().length > 0;
export const sampleRelay = (on: boolean): void => void setRelay(on);
export function clearSamples(): void {
  setSignedIn([]);
  setRelay(false);
  setSamplePaired(null);
  setMac(MAC);
  setMemory(MEMORY);
}

// ── The Mac Pill runs on: a review's hub runs on Linux, whose machine looks at no permissions ──

/** The sample Mac. `held`: what is pressed waits, rather than coming on by itself. */
export interface SampleMac {
  mac: boolean;
  /** Pill's own window, whose notifications are a row; else a browser on that Mac. */
  app: boolean;
  macos: string;
  on: readonly MacPermission[];
  asked: readonly MacPermission[];
  pressed: readonly MacPermission[];
  some: boolean;
  answers: boolean;
  push: PermissionState;
  unknown: readonly MacPermission[];
  hint: string;
  fails: string;
  held: boolean;
}
const MAC: SampleMac = { mac: true, app: true, macos: "27.2", on: [], asked: [], pressed: [], some: false, answers: true, push: "prompt", unknown: [], hint: "", fails: "", held: false };
const [mac, setMac] = createSignal<SampleMac>(MAC, { ownedWrite: true });
export { mac as sampledMac };
export const sampleMac = (to: Partial<SampleMac>): void => void setMac((was) => ({ ...was, ...to }));
export const ALL_MAC: readonly MacPermission[] = ["notifications", "screen_recording", "accessibility", "full_disk_access"];
export const sampleAllow = (ids: readonly MacPermission[]): void => void setMac((was) => ({ ...was, on: [...new Set([...was.on, ...ids])], some: was.some && !ids.includes("accessibility") }));
/** How long macOS takes to be answered, in a sample. */
const ANSWER_MS = 2000;

/** The sample Mac's row, as its node would say it: the rules that read a real one read this. */
function sampleNode(m: SampleMac): Row {
  const one = (name: MacPermission, more: Record<string, unknown> = {}) => {
    const state = m.unknown.includes(name) ? "unknown" : m.on.includes(name) ? "granted" : "denied";
    return { name, state, can_open_settings: true, ...(state !== "granted" && name !== "full_disk_access" ? { can_request: true, asked: m.asked.includes(name) } : {}), ...more };
  };
  const items = [one("accessibility", { required: true, ...(m.hint ? { detail: m.hint } : {}) }), one("screen_recording", { required: true }), one("full_disk_access")];
  const extra = { macos: m.macos, ...(m.some && !m.on.includes("accessibility") ? { accessibility: "some_apps" } : {}) };
  return { id: "sample-mac", kind: "node", os: "macOS 27", cua: { enabled: true }, computer_use: { available: true, host_app_name: m.app ? "Pill" : "Pill Node", host_bundle_id: "dev.pill.app", permissions: { items, checked_at: 1, extra } } } as unknown as Row;
}

function sampleMacSetup(): MacSetup {
  const pressed = createMemo((): ReadonlySet<string> => new Set(mac().pressed));
  const rows = createMemo(() => macRows(sampleNode(mac()), !mac().app ? null : mac().on.includes("notifications") ? "granted" : mac().push));
  return {
    listed: () => mac().mac,
    rows,
    app: () => (mac().app ? "Pill" : "Pill Node"),
    macos: () => mac().macos,
    answers: () => mac().answers,
    pressed,
    press: async (id) => {
      const one = id as MacPermission;
      if (mac().fails) return mac().fails;
      if (mac().app && one !== "notifications") keepResume();
      setMac((was) => ({ ...was, pressed: [...was.pressed, one] }));
      if (!mac().held) setTimeout(() => sampleAllow([one]), ANSWER_MS);
      return "";
    },
    watch: () => {},
  };
}

// ── The past sessions on its machines: a review's hub has none ──

/** The sample machines, and what the hub and they answer. `held`: what is imported stays being read until `sampleRead`. */
export interface SampleMemory {
  set: "usual" | "every" | "two" | "one" | "none";
  /** The apps whose sessions some of them are. */
  wrappers: boolean;
  /** The machines have said what they have. */
  answered: boolean;
  /** An import is not taken. */
  refuses: boolean;
  /** What is imported cannot be read. */
  unread: boolean;
  /** The hub answers a press only as this is turned off. */
  waits: boolean;
  held: boolean;
  sources: readonly Row[];
}
const MEMORY: SampleMemory = { set: "usual", wrappers: true, answered: true, refuses: false, unread: false, waits: false, held: false, sources: [] };
const [memory, setMemory] = createSignal<SampleMemory>(MEMORY, { ownedWrite: true });
export { memory as sampledMemory };
/** Changes the sample from what it is; `fresh`: from the usual one, with nothing imported. */
export const sampleMemory = (to: Partial<SampleMemory>, fresh = false): void => void setMemory((was) => ({ ...(fresh ? MEMORY : was), ...to }));

const folder = (folder: string, count: number, more: Record<string, string> = {}) => ({ folder, exists: true, count, bytes: count * 40_000, ...more });
const CLAUDE = { harness: "Claude Code", installed: true, sessions: folder("~/.claude/projects", 412) };
const CODEX = { harness: "Codex", installed: true, sessions: folder("~/.codex/sessions", 112), sessions_extra: [folder("~/.codex/archived_sessions", 26, { label: "archive" })] };
const OPENCODE = { harness: "OpenCode", installed: true, sessions: folder("~", 9) };
const FOUND: Readonly<Record<SampleMemory["set"], ReadonlyArray<readonly [node: string, name: string, harnesses: readonly object[]]>>> = {
  usual: [["sample-mac", "MacBook Pro", [CLAUDE, CODEX, OPENCODE]]],
  every: [
    [
      "sample-mac",
      "MacBook Pro",
      [
        { ...CLAUDE, sessions_extra: [folder("~/.claude-work/projects", 57, { via: "~/.claude-work" })] },
        { ...CODEX, sessions_extra: [...CODEX.sessions_extra, folder("~/Library/Application Support/orca/codex-runtime-home/home/sessions", 38, { via: "Orca" })] },
        { harness: "Antigravity", installed: true, sessions: folder("~/.gemini/antigravity-cli/conversations", 40), sessions_extra: [folder("~/.gemini/antigravity-acp/conversations", 24, { label: "ACP" })] },
        OPENCODE,
      ],
    ],
  ],
  two: [
    ["sample-mac", "MacBook Pro", [CLAUDE, CODEX]],
    ["sample-mini", "Mac mini", [{ ...CLAUDE, sessions: folder("~/.claude/projects", 86) }, { ...CODEX, sessions: folder("~/.codex/sessions", 21), sessions_extra: [] }]],
  ],
  one: [["sample-mac", "MacBook Pro", [CLAUDE]]],
  none: [["sample-mac", "MacBook Pro", [{ ...CLAUDE, sessions: folder("~/.claude/projects", 0) }]]],
};
const RECORD = ["claude-code", "codex", "antigravity", "opencode", "pi"].map((name) => ({ id: name, kind: "harness", name, state: "available" }) as unknown as Row);
const sampleMachines = (m: SampleMemory): Row[] => FOUND[m.set].map(([node, name, harnesses]) => ({ node, name, connected: true, harnesses, ...(m.wrappers ? { apps: ["T3 Code", "Orca"] } : {}) }) as unknown as Row);
let revs = 0;
const sampleSource = (args: Record<string, unknown>, kind: string): Row => ({ ...args, id: `sample-${++revs}`, state: { kind }, rev: revs }) as unknown as Row;
/** Every one imported so far is read now, or stands so. */
export const sampleRead = (kind: "ready" | "failed" | "offline" | "indexing" = "ready"): void => sampleMemory({ sources: memory().sources.map((x) => ({ ...x, state: { kind }, rev: ++revs }) as Row) });

/** The rows as the screen last had them: what the Review menu imports from outside it. */
let shownMemory: MemorySetup | undefined;
export const sampleImport = (all: boolean): void => {
  const open = shownMemory?.rows().filter((r) => r.now.state === "new") ?? [];
  const more = (all ? open : open.slice(0, 1)).flatMap((r) => r.now.missing.map((f) => sampleSource({ node: r.node, path: f.path, name: r.name, format: { kind: "harness", harness: r.harness } }, "indexing")));
  sampleMemory({ sources: [...memory().sources, ...more] });
};

function sampleMemorySetup(): MemorySetup {
  /** Read a while after it was taken. */
  const read = (path: unknown, node: unknown) =>
    setTimeout(() => !memory().held && setMemory((was) => ({ ...was, sources: was.sources.map((x) => (x.path === path && x.node === node ? ({ ...x, state: { kind: was.unread ? "failed" : "ready" }, rev: ++revs } as Row) : x)) })), ANSWER_MS * 2);
  return (shownMemory = memoryOf({
    offered: () => true,
    machines: () => (memory().answered ? sampleMachines(memory()) : null),
    harnesses: () => RECORD,
    sources: () => memory().sources,
    whole: () => true,
    first: () => "sample-mac",
    send: async (name, args) => {
      await new Promise((r) => setTimeout(r, ANSWER_MS / 5));
      while (memory().waits) await new Promise((r) => setTimeout(r, 50));
      if (memory().refuses) return { ok: false };
      setMemory((was) => ({ ...was, sources: name === "source.add" ? [...was.sources, sampleSource(args, "indexing")] : was.sources.map((x) => (x.path === args.path && x.node === args.node ? ({ ...x, state: { kind: "indexing" }, rev: ++revs } as Row) : x)) }));
      read(args.path, args.node);
      return { ok: true };
    },
  }));
}

// Installed, not signed in: that is what the review workspace says once one is added, until the sample sign-in.
const ON_IT = [{ harness: "claude-code", signedIn: false }, { harness: "codex", signedIn: false }];

export function sampled(s: Setup): Setup {
  if (!REVIEW) return s;
  const signed = (h: string) => signedIn().some((x) => squash(x) === squash(h));
  const rowOf = (h: string): Row | undefined => s.rowOf(h) ?? (signed(h) ? ({ id: `sample-${h}`, kind: "harness", name: h, state: "ready" } as unknown as Row) : undefined);
  const extra = () => signedIn().filter((h) => !s.rowOf(h)).map((h) => rowOf(h)!);
  const added = () => [...s.added(), ...extra()];
  const isReady = (h: string) => signed(h) || s.isReady(h);
  const ready = () => added().filter((r) => isReady(str(r.name)));
  const conn = () => (relay() ? { ...s.conn(), relayOn: true, relayKeyed: true, relayReady: true } : s.conn());
  return {
    ...s,
    rowOf,
    added,
    isReady,
    ready,
    conn,
    relay: () => (relay() ? { word: "Connected", tone: "ok" } : s.relay()),
    // a Mac with the two most have on it
    machine: () => "MacBook Pro",
    detected: () => true,
    allLooked: () => true,
    noneInstalled: () => false,
    installed: () => ON_IT.filter((i) => !rowOf(i.harness)),
    unready: () => s.unready().filter((h) => !signed(h)),
    signInHarnesses: () => s.signInHarnesses().filter((h) => !signed(h)),
    mac: sampleMacSetup(),
    memory: sampleMemorySetup(),
    done: () => ({ ...s.done(), harnesses: ready().length > 0, devices: s.phones().length > 0 }),
  };
}
export { samplePaired };
