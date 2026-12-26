// The Terminal (`#/terminal`): real shells on the member's machines, Agent-Managed cloud nodes and sandboxes, on one
// screen of their own (Wave 2 of `architecture/standalone-terminal`). Home's, under no project, as Files are.
//
// - Addresses: `#/terminal` (the last terminal shown, or the first); `#/terminal/<node>` opens a new shell there (in
//   `?cwd=` when given) and the address becomes its own, or, where remote commands are off and none can start, shows a
//   terminal already open there, else where they are turned on; `#/terminal/<node>/<session>` shows that one.
// - Tabs: every terminal open on any machine, as tokens (machine, program, folder). Closing one that runs a program
//   asks first, naming the program (`terminalStatus`); an idle or ended one closes at once. `+` opens a new one on any
//   machine, cloud node or cloud sandbox online. A thread's sandbox is no machine of the workspace: it is read off the
//   hub's `sandboxes.list` and opened by its link's own id (`sandboxes.ts`), its thread's title its name.
// - Tools, all pills: Find (⌘F on an Apple device, Ctrl+Shift+F elsewhere, so the shell keeps Ctrl+F), Split
//   (two side by side, 960px wide or more), Clear and type size (− / 100% / +, kept on this device).
// - A finger (phone and tablet): the session is a pill that opens a sheet of them, with the tools its bar has no room for; the touch keys (Esc, Tab, Ctrl
//   and Alt held for the next key, the arrows, / - | ~ and Paste, 44px each) stand on the screen's foot, which the
//   shell keeps over the keyboard (`--app-h`); the dock steps aside (`dock.ts`).
// - States as tokens, never sentences: none online (Places, Sandboxes), none open (each place a pill to start one),
//   and each pane's own (`TerminalView.tsx`).

import { For, Match, Show, Switch, createEffect, createMemo, createSignal, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { isMachine } from "@pill/sync";
import type { Row, TerminalSessionInfo } from "@pill/sync";
import { Confirm, Sheet } from "../kit/Sheet";
import { Empty } from "../kit/States";
import { Menu } from "../kit/Menu";
import type { MenuChoice } from "../kit/Menu";
import { toast } from "../kit/Toast";
import type { ToastAction } from "../kit/Toast";
import { go, goBack, phone, place, replacePlace, settingsAt } from "../route";
import { useModel } from "../model";
import { read, the, useHealth, useRowsLoaded } from "../sync";
import { mode } from "../theme";
import { Ic, str } from "../ui";
import { nodeOnline } from "../files/explorer";
import { isApplePlatform } from "../shell/newShortcut";
import { SyncChromeStatus } from "../shell/InitialSync";
import { setSearching } from "../search/Search";
import { TerminalView } from "./TerminalView";
import type { ViewApi } from "./TerminalView";
import { NODE_TOO_OLD, NOT_FOUND, REMOTE_OFF, isAway, reasonOf, wordOf } from "./reasons";
import { LostSandboxes, nodesAway, readSandboxes } from "./sandboxes";
import type { TerminalSandbox } from "./sandboxes";
import { exitOf } from "./pane";
import { createCloser, createSlots, doneWithin, oneAtATime } from "./screen";
import type { CloseAsk } from "./screen";
import { dropLater, dropSession, isNamed, isSandboxNode, listAsked, listed, nameSandboxes, nodeName, nodesHeld, programOf, putSession, sessionLabel, sessionWords, sessionsNow, setNodeNames, terminalNotes, terminalSessions } from "./sessions";
import { fontStep, keepFontPct, keptFontPct } from "./theme";
import { withModifiers } from "./input";
import { terminals } from "./live";
import "../design/terminal.css";
import { scalesOf } from "../appearance/device";
import { deviceInForce } from "../appearance/store";

/** Where a new terminal can start: a machine, an Agent-Managed cloud node, or a sandbox, online now. */
export interface Target {
  node: string;
  name: string;
  kind: "machine" | "cloud" | "sandbox";
  /** A machine with remote commands off: watched, never typed into, so no new shell starts there. */
  watchOnly: boolean;
  /** Its Pill Node is too old for a terminal: updated in Settings. */
  tooOld?: boolean;
  /** What stands in the way of one there, as a token; none, and it is ready. */
  note?: string;
  /** What tells it from another of its name, as tokens (a sandbox's project, its provider). */
  facts?: string[];
}

const KIND_WORD: Record<Target["kind"], string> = { machine: "Machine", cloud: "Cloud node", sandbox: "Cloud sandbox" };
/** Over the places of each kind, where more than one kind is listed. */
const KIND_HEAD: Record<Target["kind"], string> = { machine: "Machines", cloud: "Cloud nodes", sandbox: "Cloud sandboxes" };
const KIND_ICON: Record<Target["kind"], string> = { machine: "i-laptop", cloud: "i-server", sandbox: "i-cloud" };

/**
 * Every place a terminal can start, in the picker's order: the node rows Health says are online, and the threads'
 * sandboxes a terminal can be opened in now, each by its link's own id (one with a node row too is listed once).
 */
export function targetsOf(nodes: readonly Row[], online: (n: Row) => boolean, sandboxes: readonly TerminalSandbox[] = []): Target[] {
  const out: Target[] = sandboxes.filter((s) => s.open).map((s) => ({ node: s.node, name: s.name, kind: "sandbox", watchOnly: false, facts: s.facts }));
  const listed = new Set(sandboxes.map((s) => s.node));
  for (const n of nodes) {
    if (n.revoked || !online(n) || listed.has(str(n.id))) continue;
    const kind: Target["kind"] = isMachine(n) ? "machine" : n.agent_managed ? "cloud" : str(n.sandbox) ? "sandbox" : "machine";
    out.push({ node: str(n.id), name: str(n.name) || KIND_WORD[kind], kind, watchOnly: kind === "machine" && !n.remote_commands });
  }
  const rank = { machine: 0, cloud: 1, sandbox: 2 } as const;
  return out.sort((a, b) => rank[a.kind] - rank[b.kind] || a.name.localeCompare(b.name));
}

/** Each place with what the last list said of its machine (`terminalList`'s notes); one that is ready comes first. */
export function targetsNoted(targets: readonly Target[], notes: readonly { node: string; reason: string }[]): Target[] {
  const said = new Map(notes.map((n) => [n.node, n.reason]));
  const out = targets.map((t): Target => {
    const reason = said.get(t.node);
    if (reason !== undefined) return { ...t, tooOld: reason.includes(NODE_TOO_OLD), note: wordOf(reason, "No answer") };
    return t.watchOnly ? { ...t, note: wordOf(REMOTE_OFF, "") } : t;
  });
  return [...out.filter((t) => !t.note), ...out.filter((t) => t.note)];
}

/** The places of each kind, under its name (`head`: none over machines alone). */
export function targetGroups(targets: readonly Target[]): { kind: Target["kind"]; head: string; targets: Target[] }[] {
  const kinds = (["machine", "cloud", "sandbox"] as const).filter((k) => targets.some((t) => t.kind === k));
  return kinds.map((kind) => ({ kind, head: kinds.length > 1 || kind !== "machine" ? KIND_HEAD[kind] : "", targets: targets.filter((t) => t.kind === kind) }));
}

/** The first `most` places, half of them at least left to the sandboxes where there are both: many machines never hide every sandbox. */
export function startsShown(targets: readonly Target[], most: number): Target[] {
  if (targets.length <= most) return [...targets];
  const boxes = targets.filter((t) => t.kind === "sandbox");
  const rest = targets.filter((t) => t.kind !== "sandbox");
  const room = Math.max(most - rest.length, Math.min(boxes.length, Math.floor(most / 2)));
  return [...rest.slice(0, most - room), ...boxes.slice(0, room)];
}

/** How long a list of terminals is kept before it is asked for again while the screen shows. */
const LIST_EVERY_MS = 15_000;
/** The same of the cloud sandboxes, whose list asks each provider: read again sooner as a picker is reached for (`SANDBOXES_FRESH_MS`). */
const SANDBOXES_EVERY_MS = 60_000;
const SANDBOXES_FRESH_MS = 10_000;
/** The most a refusal waits for the name of the sandbox it is about. */
const NAME_WAIT_MS = 1_500;
/** The last terminal shown, on this device, for `#/terminal`. */
const KEPT_ACTIVE = "pill.terminal.active";
/** The most places to start one that the page with none open shows. */
const STARTS_MOST = 8;
/** Two panes need this much room. */
export const SPLIT_MIN_PX = 960;
/** Under a finger, a bar this wide holds every tool beside the terminal's whole name; a narrower one keeps Find alone. */
const TOOLS_MIN_PX = 680;

const keyOf = (t: { node: string; id: string }) => `${t.node}/${t.id}`;
const kept = (): string => {
  try {
    return sessionStorage.getItem(KEPT_ACTIVE) ?? "";
  } catch {
    return "";
  }
};
const keep = (k: string) => {
  try {
    sessionStorage.setItem(KEPT_ACTIVE, k);
  } catch {
    // Kept for this visit only.
  }
};

/** A touch key: its name and what it sends (`arrow` read off the terminal's cursor mode). */
interface TouchKey {
  k: string;
  label: string;
  send?: string;
  arrow?: "Up" | "Down" | "Left" | "Right";
  sticky?: "ctrl" | "alt";
  paste?: true;
}
/** The touch keys, in order. */
const TOUCH: readonly TouchKey[] = [
  { k: "esc", label: "Esc", send: "\x1b" },
  { k: "tab", label: "Tab", send: "\t" },
  { k: "ctrl", label: "Ctrl", sticky: "ctrl" },
  { k: "alt", label: "Alt", sticky: "alt" },
  { k: "up", label: "↑", arrow: "Up" },
  { k: "down", label: "↓", arrow: "Down" },
  { k: "left", label: "←", arrow: "Left" },
  { k: "right", label: "→", arrow: "Right" },
  { k: "slash", label: "/", send: "/" },
  { k: "dash", label: "-", send: "-" },
  { k: "pipe", label: "|", send: "|" },
  { k: "tilde", label: "~", send: "~" },
  { k: "paste", label: "Paste", paste: true },
];
/** As they stand in their row: the arrows on one track, the signs on another, every other key its own pill. */
const TOUCH_GROUPS: readonly (readonly TouchKey[])[] = [["esc"], ["tab"], ["ctrl"], ["alt"], ["up", "down", "left", "right"], ["slash", "dash", "pipe", "tilde"], ["paste"]].map((g) => TOUCH.filter((t) => g.includes(t.k)));
const ARROW_NAME: Record<string, string> = { up: "Up", down: "Down", left: "Left", right: "Right" };

export function TerminalScreen(): JSX.Element {
  const apple = isApplePlatform();
  const { rows: nodeRows, loaded: nodesLoaded } = useRowsLoaded("node", () => ({ kind: "node", order: [{ field: "name" }] }));
  const health = useHealth();
  const online = (n: Row) => nodeOnline(n, health()?.places as Row[] | undefined);
  const m = useModel();
  // The threads' cloud sandboxes, as the hub last listed them; `null` until it first has (or could not).
  const [sandboxes, setSandboxes] = createSignal<TerminalSandbox[] | null>(null, { ownedWrite: true });
  const hasProviders = () => ((m.workspace()?.sandbox_providers as Row[] | undefined) ?? []).length > 0;
  const targets = createMemo(() => targetsNoted(targetsOf(nodeRows(), online, sandboxes() ?? []), terminalNotes()));
  const nodeOf = (id: string) => nodeRows().find((n) => str(n.id) === id);
  createEffect(
    () => [nodesLoaded(), ...nodeRows().map((n) => `${str(n.id)}=${str(n.name)}`)].join("\u0000"),
    () => setNodeNames(Object.fromEntries(untrack(nodeRows).map((n) => [str(n.id), str(n.name)])), untrack(nodesLoaded)),
  );
  /** A machine lets a terminal be typed into: remote commands on, or a sandbox or cloud node (always). */
  const canType = (node: string) => {
    const n = nodeOf(node);
    if (!n) return true;
    return !isMachine(n) || !!n.remote_commands;
  };

  // ------------------------------------------------------------------ the terminals listed
  const [listedOnce, setListedOnce] = createSignal(false, { ownedWrite: true });
  const [listFailed, setListFailed] = createSignal(false, { ownedWrite: true });
  let alive = true;
  const list = async () => {
    const asked = listAsked();
    try {
      const got = await the().terminalList();
      if (!alive) return;
      // A machine offline now is no part of the hub's list: its terminals run on, and come back with it.
      const away = untrack(() => nodeRows().filter((n) => !n.revoked && !online(n)).map((n) => str(n.id)));
      // Nor is a sandbox whose link is down, which no row here says as it happens: each one with a tab is asked about.
      const named = new Set([...got.sessions, ...got.notes].map((x) => x.node));
      const unsaid = nodesHeld().filter((n) => !named.has(n) && untrack(() => isSandboxNode(n)));
      const unreached = unsaid.length ? await nodesAway(unsaid, the()) : [];
      if (!alive) return;
      // One destroyed is refused as one away is: told apart by the sandboxes' own list, and let go of.
      const { away: still, ask } = lost.sort(unreached, Date.now());
      if (ask) void listSandboxes(SANDBOXES_FRESH_MS);
      listed(got, asked, [...away, ...still]);
      setListFailed(false);
    } catch {
      if (alive) setListFailed(true);
    }
    if (alive) setListedOnce(true);
  };
  const lost = new LostSandboxes();
  let sandboxesAt = 0;
  // One at a time: a provider that hangs takes longer to time out than the terminals' list takes to ask for this again.
  const sandboxesRead = oneAtATime(async () => {
    const at = (sandboxesAt = Date.now());
    try {
      const got = await readSandboxes((args) => read<Row>("sandboxes.list", args), (id) => str(untrack(m.projects).find((p) => p.id === id)?.name), lost.any);
      if (!alive) return;
      if (got.whole) lost.read(at, got.nodes);
      nameSandboxes(Object.fromEntries(got.sandboxes.map((s) => [s.node, s.name])));
      setSandboxes(got.sandboxes);
    } catch {
      if (alive) setSandboxes((was) => was ?? []);
    }
  });
  /** The cloud sandboxes read again, unless they were `fresh` ms ago or less. A read that fails keeps what was read before. */
  const listSandboxes = async (fresh = 0): Promise<void> => {
    if (!alive || Date.now() - sandboxesAt < fresh) return;
    // No provider left: no sandbox either.
    if (!untrack(hasProviders)) return void (untrack(m.workspace) && lost.read(Date.now(), new Set()));
    return sandboxesRead.run();
  };
  /** A picker is reached for: what it lists is as it is now. */
  const reach = () => void listSandboxes(SANDBOXES_FRESH_MS);
  onSettled(() => {
    void list();
    const t = setInterval(() => document.visibilityState === "visible" && void list(), LIST_EVERY_MS);
    const s = setInterval(() => document.visibilityState === "visible" && void listSandboxes(), SANDBOXES_EVERY_MS);
    return () => {
      alive = false;
      clearInterval(t);
      clearInterval(s);
    };
  });
  // Read once the workspace says it has a provider of any.
  createEffect(hasProviders, (has) => void (has && listSandboxes()));
  const sessions = createMemo(() => terminalSessions());

  // ------------------------------------------------------------------ the address
  const screen = () => {
    const s = place().screen;
    return s.kind === "terminal" ? s : ({ kind: "terminal" } as { kind: "terminal"; node?: string; session?: string; cwd?: string });
  };
  const addressKey = (t: { node: string; id: string }) => ({ project: null, screen: { kind: "terminal" as const, node: t.node, session: t.id } });
  /** The terminal the address names, or the last shown, or the first. */
  const activeKey = createMemo(() => {
    const s = screen();
    if (s.node && s.session) return `${s.node}/${s.session}`;
    if (s.node) return "";
    const all = sessions();
    const was = kept();
    return all.some((t) => keyOf(t) === was) ? was : all[0] ? keyOf(all[0]) : "";
  });
  const active = createMemo(() => sessions().find((t) => keyOf(t) === activeKey()) ?? null);
  createEffect(activeKey, (k) => {
    if (k) keep(k);
  });

  // A machine named with no session: a new shell there, once per address; the address becomes the shell's own.
  const [opening, setOpening] = createSignal("", { ownedWrite: true });
  let opened = "";
  /** What a machine or sandbox refused: its name over the word for why, as its row in the picker reads. Never the word alone, which the terminal on screen would seem to say. */
  const refused = (node: string, reason: string, action?: ToastAction): void => {
    const [name, word] = [nodeName(node), wordOf(reason, reason)];
    toast({ text: name, subtitle: word, heard: `${name}, ${word}`, tone: "fault", ...(action ? { action } : {}) });
  };
  /**
   * A new shell on `node`, then shown: its address in place of the one it was asked at (`replace`), or after it
   * (`push`); `beside`, the address is left (Split's second pane). A machine may take a while to answer: whoever has
   * gone somewhere else by then, another tab or out of the Terminal, stays there, and the new one is a tab.
   */
  const openOn = async (node: string, cwd?: string, how: "replace" | "push" | "beside" = "replace"): Promise<{ info: TerminalSessionInfo; stayed: boolean } | null> => {
    setOpening(node);
    const at = JSON.stringify(untrack(place));
    const stayed = () => alive && JSON.stringify(untrack(place)) === at;
    try {
      const size = sizeNow();
      const info = await the().terminalOpen({ node, cols: size.cols, rows: size.rows, ...(cwd ? { cwd } : {}) });
      putSession(info);
      const here = stayed();
      if (how !== "beside" && here) (how === "replace" ? replacePlace : go)(addressKey(info));
      return { info, stayed: here };
    } catch (err) {
      const reason = reasonOf(err);
      // A sandbox that fell asleep, or lost its link, since it was listed. One opened by its address may have no name here
      // yet: its refusal waits for the list that has it, but never long on a provider slow to answer.
      if (isAway(reason) && isSandboxNode(node)) {
        const out = sandboxesRead.out;
        const listing = listSandboxes();
        // One already out was asked for before this: the next says how it stands now.
        if (out) void out.then(() => listSandboxes());
        if (!untrack(() => isNamed(node))) await doneWithin(listing, NAME_WAIT_MS);
      }
      // An address that names no terminal has nothing to show once none could start there: it is left behind.
      const bare = stayed() && !untrack(screen).session && !!untrack(screen).node;
      if (!reason.includes(REMOTE_OFF)) {
        refused(node, reason, reason.includes(NODE_TOO_OLD) ? { label: "Updates", run: updates } : undefined);
        if (bare) replacePlace({ project: null, screen: { kind: "terminal" } });
      } else if (stayed() && how !== "beside") remoteSettings(node, bare);
      else refused(node, reason, { label: "Turn on", run: () => remoteSettings(node) });
      return null;
    } finally {
      setOpening("");
    }
  };
  const watchOnlyAt = (node: string) => targets().some((t) => t.node === node && t.watchOnly);
  createEffect(
    () => {
      const s = screen();
      if (!s.node || s.session) return "";
      // Known first: whether a shell may start there, and if not, what is open there.
      if (!nodesLoaded() || (watchOnlyAt(s.node) && !listedOnce())) return "wait";
      return `${s.node}\u0000${s.cwd ?? ""}\u0000${place().screen.kind}`;
    },
    (k) => {
      // Shown under a session (or none named): the next machine named opens a new shell again.
      if (!k) return void (opened = "");
      if (k === "wait" || k === opened) return;
      opened = k;
      const s = untrack(screen);
      if (!s.node) return;
      // Remote commands off, as far as this device knows: what is open there. Nothing open, it is asked all the same (they
      // may have been turned on a moment ago), and a refusal leads to where they are.
      const there = untrack(() => watchOnlyAt(s.node!)) ? sessionsNow().filter((t) => t.node === s.node) : [];
      const shown = there.find((t) => keyOf(t) === kept()) ?? there.at(-1);
      if (shown) replacePlace(addressKey(shown));
      else void openOn(s.node, s.cwd);
    },
  );

  // ------------------------------------------------------------------ panes and their tools
  let root: HTMLElement | undefined;
  const [width, setWidth] = createSignal(0, { ownedWrite: true });
  const [coarse, setCoarse] = createSignal(typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches, { ownedWrite: true });
  onSettled(() => {
    const mq = typeof matchMedia === "function" ? matchMedia("(pointer: coarse)") : null;
    const on = () => setCoarse(!!mq?.matches);
    mq?.addEventListener("change", on);
    const ro = new ResizeObserver(() => setWidth(root?.clientWidth ?? 0));
    if (root) ro.observe(root);
    setWidth(root?.clientWidth ?? 0);
    return () => (mq?.removeEventListener("change", on), ro.disconnect());
  });
  /** The size a new shell starts at: the pane's, as near as can be told before it is drawn. */
  const sizeNow = () => {
    const w = root?.querySelector<HTMLElement>(".tm-panes")?.clientWidth || root?.clientWidth || 960;
    const h = root?.querySelector<HTMLElement>(".tm-panes")?.clientHeight || 520;
    const cell = (13 * fontPct()) / 100;
    return { cols: Math.max(20, Math.min(500, Math.floor((w - 24) / (cell * 0.6)))), rows: Math.max(5, Math.min(200, Math.floor((h - 16) / (cell * 1.2)))) };
  };
  /** The bar holds Clear and the type size; where a finger's is too narrow for them beside its terminal's name, the sheet does. */
  const toolsInBar = () => !phone() && (!coarse() || width() >= TOOLS_MIN_PX);
  const splitFits = () => width() >= SPLIT_MIN_PX && !phone();
  const [splitOn, setSplitOn] = createSignal(false, { ownedWrite: true });
  const [secondKey, setSecondKey] = createSignal("", { ownedWrite: true });
  const [focusPane, setFocusPane] = createSignal<0 | 1>(0, { ownedWrite: true });
  const split = () => splitOn() && splitFits() && sessions().length > 0;
  const second = createMemo(() => {
    if (!split()) return null;
    const all = sessions();
    const want = all.find((t) => keyOf(t) === secondKey() && keyOf(t) !== activeKey());
    return want ?? all.find((t) => keyOf(t) !== activeKey()) ?? null;
  });
  const toggleSplit = () => {
    const on = !splitOn();
    setSplitOn(on);
    if (!on) return void setFocusPane(0);
    // Read from the list itself: `second()` still says split was off until the write settles.
    const other = sessions().find((t) => keyOf(t) !== activeKey());
    if (other) setSecondKey(keyOf(other));
    else {
      // Nothing else open: a second shell beside the first, on the same machine.
      const a = active();
      if (a) void openOn(a.node, undefined, "beside").then((got) => got && setSecondKey(keyOf(got.info)));
    }
  };
  // The tab the keyboard is in is always whole in its strip, its × with it, however many there are.
  createEffect(
    () => `${activeKey()}\u0000${split() ? focusPane() : 0}\u0000${secondKey()}\u0000${sessions().length}\u0000${width()}`,
    () => void requestAnimationFrame(() => root?.querySelector(".tm-tab[data-on]")?.scrollIntoView({ block: "nearest", inline: "nearest" })),
  );
  /** A tab pressed: shown in the pane that has the keyboard. */
  const show = (t: TerminalSessionInfo) => {
    if (split() && focusPane() === 1) return void setSecondKey(keyOf(t));
    go(addressKey(t));
  };

  // Its own zoom, or the code size it follows until it has one.
  const [ownPct, setOwnPct] = createSignal(keptFontPct(), { ownedWrite: true });
  const codePct = () => Math.round(scalesOf(deviceInForce()).mono * 100);
  const fontPct = () => ownPct() ?? codePct();
  const font = (dir: 1 | -1 | 0) => {
    const v = dir === 0 ? null : fontStep(fontPct(), dir);
    setOwnPct(v);
    keepFontPct(v, codePct());
  };

  const apis = createSlots<ViewApi>();
  const api = () => apis.at(split() ? focusPane() : 0) ?? apis.at(0);

  // Find, in the pane with the keyboard. It stands over no terminal: in the page's bar, opened out of its own button; under
  // a finger, whose bar has no room for it, in the touch keys' place at the foot, on the keyboard.
  const findAtFoot = () => coarse() || phone();
  const [finding, setFinding] = createSignal(false, { ownedWrite: true });
  const [findQ, setFindQ] = createSignal("", { ownedWrite: true });
  const [findCase, setFindCase] = createSignal(false, { ownedWrite: true });
  const [findRegex, setFindRegex] = createSignal(false, { ownedWrite: true });
  const [findCount, setFindCount] = createSignal<{ index: number; count: number } | null>(null, { ownedWrite: true });
  let findInput: HTMLInputElement | undefined;
  const openFind = () => {
    setFinding(true);
    requestAnimationFrame(() => (findInput?.focus(), findInput?.select()));
  };
  const closeFind = () => {
    setFinding(false);
    setFindCount(null);
    api()?.clearFind();
    api()?.focus();
  };
  // Searched with what was just set, passed in: under Solid 2 a signal written now is read back only once it settles.
  const findGo = (back = false, now: { q?: string; caseSensitive?: boolean; regex?: boolean } = {}) =>
    api()?.find(now.q ?? findQ(), { caseSensitive: now.caseSensitive ?? findCase(), regex: now.regex ?? findRegex() }, back);

  /** On a phone, two rows: the words with Close, then the rest. */
  const findBar = () => (
    <div class="tm-find" role="search" data-foot={findAtFoot() ? "" : undefined}>
      <span class="tm-find-f">
        <Ic i="i-search" class="u-ic" />
        <input
          ref={(el) => (findInput = el)}
          class="tm-find-i"
          aria-label="Find in terminal"
          placeholder="Find"
          autocomplete="off"
          autocapitalize="off"
          enterkeyhint="search"
          autocorrect="off"
          spellcheck="false"
          value={findQ()}
          onInput={(e) => {
            const q = e.currentTarget.value;
            setFindQ(q);
            if (!q) setFindCount(null);
            findGo(false, { q });
          }}
          onKeyDown={(e) => {
            if (e.key === "Escape") (e.preventDefault(), closeFind());
            else if (e.key === "Enter") (e.preventDefault(), findGo(e.shiftKey));
          }}
        />
        <span class="tm-find-n num" aria-live="polite">
          {findQ() && findCount() ? (findCount()!.count > 0 ? (findCount()!.index >= 0 ? `${findCount()!.index + 1}/${findCount()!.count}` : `${findCount()!.count}`) : "0/0") : ""}
        </span>
      </span>
      <Show when={phone()}>{closeFindB()}</Show>
      <span class="tm-find-g">
        <button type="button" class="tm-find-t" aria-label="Match case" title="Match case" aria-pressed={findCase() ? "true" : "false"} onClick={() => {
            const on = !findCase();
            setFindCase(on);
            findGo(false, { caseSensitive: on });
          }}>
          Aa
        </button>
        <button type="button" class="tm-find-t" aria-label="Regular expression" title="Regular expression" aria-pressed={findRegex() ? "true" : "false"} onClick={() => {
            const on = !findRegex();
            setFindRegex(on);
            findGo(false, { regex: on });
          }}>
          .*
        </button>
        <button type="button" class="tm-find-b" aria-label="Previous match" title="Previous match" onClick={() => findGo(true)}>
          <Ic i="i-upc" class="u-ic" />
        </button>
        <button type="button" class="tm-find-b" aria-label="Next match" title="Next match" onClick={() => findGo(false)}>
          <Ic i="i-down" class="u-ic" />
        </button>
      </span>
      <Show when={!phone()}>{closeFindB()}</Show>
    </div>
  );
  const closeFindB = () => (
    <button type="button" class="tm-find-b" aria-label="Close find" title="Close find" onClick={closeFind}>
      <Ic i="i-x" class="u-ic" />
    </button>
  );
  /** The type size, in the bar or in a finger's sheet. */
  const sizeSeg = () => (
    <span class="tm-seg" role="group" aria-label="Type size">
      <button type="button" class="tm-seg-b" aria-label="Smaller type" title="Smaller type" onClick={() => font(-1)}>
        <Ic i="i-minus" class="u-ic" />
      </button>
      <button type="button" class="tm-seg-b tm-seg-v num" aria-label={`Type size ${fontPct()}%, reset`} title="Reset type size" onClick={() => font(0)}>
        {fontPct()}%
      </button>
      <button type="button" class="tm-seg-b" aria-label="Larger type" title="Larger type" onClick={() => font(1)}>
        <Ic i="i-plus" class="u-ic" />
      </button>
    </span>
  );
  const clearScreen = () => (api()?.clear(), api()?.focus());

  // Sticky Ctrl / Alt for a finger's next key.
  const [sticky, setSticky] = createSignal({ ctrl: false, alt: false }, { ownedWrite: true });
  const touchKey = (t: TouchKey) => {
    const a = api();
    if (!a) return;
    if (t.sticky) return void setSticky((s) => ({ ...s, [t.sticky!]: !s[t.sticky!] }));
    if (t.paste) return void a.paste();
    const s = sticky();
    // With Ctrl or Alt held, an arrow says so as a hardware one does; any other key is folded as a typed one is.
    const keys = t.arrow ? a.arrow(t.arrow, s) : withModifiers(t.send ?? "", s);
    a.send(keys);
    if (s.ctrl || s.alt) setSticky({ ctrl: false, alt: false });
    a.focus();
  };

  const touchB = (t: TouchKey) => (
    <button
      type="button"
      class="tm-key"
      data-k={t.k}
      aria-label={t.arrow ? ARROW_NAME[t.k] : t.label}
      aria-pressed={t.sticky ? (sticky()[t.sticky] ? "true" : "false") : undefined}
      // The keyboard stays up: a key pressed never takes the focus from the terminal.
      onPointerDown={(e) => e.preventDefault()}
      onMouseDown={(e) => e.preventDefault()}
      onClick={() => touchKey(t)}
    >
      {t.label}
    </button>
  );

  // ------------------------------------------------------------------ closing
  const [asking, setAsking] = createSignal<CloseAsk<TerminalSessionInfo> | null>(null, { ownedWrite: true });
  const [closing, setClosing] = createSignal(false, { ownedWrite: true });
  const closeNow = async (t: TerminalSessionInfo) => {
    setClosing(true);
    try {
      await the().terminalClose({ node: t.node, terminalId: t.id });
    } catch (err) {
      const reason = reasonOf(err);
      // Its machine is away: the tab goes all the same, and it is closed there once that is back (`listed`).
      if (isAway(reason)) {
        setClosing(false);
        closer.closed(t);
        return forget(t, true);
      }
      if (!reason.includes(NOT_FOUND)) {
        setClosing(false);
        return refused(t.node, reason);
      }
    }
    setClosing(false);
    closer.closed(t);
    forget(t);
  };
  /** A terminal gone from this screen: its tab, its subscription, and the address moved to a neighbour. `later`: still to be closed on its machine. */
  const forget = (t: TerminalSessionInfo, later = false) => {
    const all = sessionsNow();
    const at = all.findIndex((s) => keyOf(s) === keyOf(t));
    terminals().drop(t.node, t.id);
    (later ? dropLater : dropSession)(t.node, t.id);
    if (secondKey() === keyOf(t)) setSecondKey("");
    if (activeKey() !== keyOf(t)) return;
    const next = all[at + 1] ?? all[at - 1];
    replacePlace(next && keyOf(next) !== keyOf(t) ? addressKey(next) : { project: null, screen: { kind: "terminal" } });
  };
  /** Close, asking first where a program runs in it, or its machine can't say (`screen.ts`). */
  const closer = createCloser<TerminalSessionInfo>({
    status: (t) => the().terminalStatus({ node: t.node, terminalId: t.id }),
    ask: setAsking,
    close: (t) => void closeNow(t),
    ended: (err) => reasonOf(err).includes(NOT_FOUND),
  });
  /** What would end with it, as rows. */
  const askFacts = (): [string, string][] => {
    const a = asking();
    if (!a) return [];
    return [
      ["Program", programOf(a.t)],
      ["Status", a.running ? "Running" : "Unknown"],
      ["Folder", a.t.cwd || "~"],
      [isSandboxNode(a.t.node) ? "Sandbox" : "Machine", nodeName(a.t.node)],
    ];
  };
  /** A new shell in the same folder, in the same pane, in place of one that ended. */
  const restart = async (t: TerminalSessionInfo, index: 0 | 1) => {
    if (opening()) return;
    const beside = index === 1;
    const got = await openOn(t.node, t.cwd, beside ? "beside" : "replace");
    // Gone elsewhere meanwhile: the ended one is kept to read, the new one is a tab.
    if (!got || !got.stayed) return;
    if (beside) setSecondKey(keyOf(got.info));
    terminals().drop(t.node, t.id);
    dropSession(t.node, t.id);
    // Dropped again once it is closed: a list asked for in between still had it.
    void the().terminalClose({ node: t.node, terminalId: t.id }).then(() => dropSession(t.node, t.id), () => undefined);
  };

  // ------------------------------------------------------------------ what can be opened
  const [sessionSheet, setSessionSheet] = createSignal(false, { ownedWrite: true });
  /** What tells a place from another of its name, and what stands in the way there, on one line of tokens. */
  const factsOf = (t: Target) => [...(t.facts ?? []), t.note ?? ""].filter(Boolean).join(" \u00b7 ");
  /** The picker's choices, under their kinds' names as in the sheet and on the page with none open. */
  const pickGroups = () =>
    targetGroups(targets()).map((g) => ({
      head: g.head,
      items: g.targets.map((t): MenuChoice => ({ value: t.node, label: t.name, sub: factsOf(t) || undefined, icon: KIND_ICON[t.kind], disabled: !!opening() })),
    }));
  const pick = (node: string) => {
    const t = targets().find((x) => x.node === node);
    if (t?.tooOld) return updates();
    if (t?.watchOnly) return remoteSettings(node);
    void openOn(node, undefined, "push");
  };
  /** Where a machine's remote commands are turned on (`instead` of the address now, one that has nothing to show). */
  const remoteSettings = (node: string, instead = false) => (instead ? replacePlace : go)(settingsAt("places", node, "remote-commands"));
  /** Where a machine's Pill Node is updated. */
  const updates = () => go(settingsAt("updates"));
  const tabLabel = (t: TerminalSessionInfo) => sessionLabel(t);
  /** Its words on one line: its machine, then what runs there and where, a dot between those two. */
  const tabWords = (t: () => TerminalSessionInfo) => (
    <span class="tm-words">
      <For each={sessionWords(t())} keyed={false}>
        {(w) => <span>{w()}</span>}
      </For>
    </span>
  );
  /** A place to start one, as a pill: its name, what tells it from another, and what stands in the way there. */
  const startB = (t: () => Target, press: () => void) => {
    const words = () => [...(t().facts ?? []), t().note ?? ""].filter(Boolean);
    return (
      <button
        type="button"
        class="tm-pill tm-start"
        data-kind={t().kind}
        data-node={t().node}
        data-note={t().note ? "" : undefined}
        aria-label={[t().kind === "sandbox" ? `New terminal in ${t().name}, ${KIND_WORD.sandbox}` : `New terminal on ${t().name}`, ...words()].join(", ")}
        onClick={press}
      >
        <Ic i={KIND_ICON[t().kind]} class="u-ic" />
        <span class="one">{t().name}</span>
        <Show when={factsOf(t())}>{(w) => <span class="tm-start-q">{w()}</span>}</Show>
      </button>
    );
  };
  /** The places to start one, under their kinds' names. Each by its own id, so a list read again keeps the pill the focus is on. */
  const starts = (list: () => readonly Target[], press: (t: Target) => void) => (
    <div class="tm-groups">
      <For each={targetGroups(list())} keyed={(g) => g.kind}>
        {(g) => (
          <div class="tm-group" role="group" aria-label={KIND_HEAD[g().kind]}>
            <Show when={g().head}>
              <span class="tm-group-h" aria-hidden="true">
                {g().head}
              </span>
            </Show>
            <div class="tm-starts">
              <For each={g().targets} keyed={(t) => t.node}>
                {(t) => startB(t, () => press(t()))}
              </For>
            </div>
          </div>
        )}
      </For>
    </div>
  );

  // The palette's own key over the terminal (Ctrl+Shift+K off Apple devices; ⌘K reaches it unasked on one).
  const palette = () => setSearching(true);

  /** A pane for the terminal keyed `k` (`node/id`), read live from the list as it changes. */
  const paneOf = (k: string, index: 0 | 1) => {
    const t = () => sessions().find((s) => keyOf(s) === k) ?? sessionsNow().find((s) => keyOf(s) === k)!;
    // Read once, untracked: the list changing (a status, a pane's own subscribe) must never make the pane again.
    return untrack(t) ? pane(t, index) : null;
  };
  const pane = (t: () => TerminalSessionInfo, index: 0 | 1) => (
    <TerminalView
      session={t()}
      canType={canType(t().node)}
      mode={mode()}
      fontPct={fontPct()}
      active={!split() || focusPane() === index}
      apple={apple}
      sticky={sticky}
      onStickyUsed={() => setSticky({ ctrl: false, alt: false })}
      onActive={() => setFocusPane(index)}
      onApi={(a, on) => apis.put(index, a, on)}
      onFindKey={openFind}
      onPaletteKey={palette}
      onFindResults={(r) => setFindCount(r)}
      onRestart={() => void restart(t(), index)}
      onClose={() => void closeNow(t())}
      onGone={(reason) => {
        const gone = t() as TerminalSessionInfo | undefined;
        if (gone && reason.includes(NOT_FOUND)) forget(gone);
      }}
      onInputLost={() => toast({ id: "terminal-input", text: "Input not sent", tone: "fault" })}
      onRemoteSettings={() => remoteSettings(t().node)}
      onUpdates={updates}
    />
  );

  return (
    <div class="main tm-host" ref={(el) => (root = el)} data-coarse={coarse() ? "" : undefined} data-phone={phone() ? "" : undefined}>
      <section class="u-page tm-page" data-layout="full" aria-label="Terminal">
        <header class="u-bar tm-bar">
          <Show when={phone()}>
            <button type="button" class="u-ib u-bar-back" aria-label="Back" title="Back" onClick={() => goBack({ project: null, screen: { kind: "none" } })}>
              <Ic i="i-back" class="u-ic" />
            </button>
          </Show>
          <Show
            when={coarse() || phone()}
            fallback={
              <div class="u-bar-who tm-who">
                <h1 class="u-bar-t" tabindex={-1}>
                  Terminal
                </h1>
              </div>
            }
          >
            <div class="u-bar-who tm-who">
              <h1 class="sr">Terminal</h1>
              <button type="button" class="tm-sess" aria-haspopup="dialog" onClick={() => (reach(), setSessionSheet(true))}>
                {/* On a phone a terminal's words stand alone: the mark only took the folder's room. */}
                <Show when={!phone() || !active()}>
                  <Ic i="i-term" class="u-ic" />
                </Show>
                <Show when={active()} fallback={<span class="one">Terminal</span>}>
                  {(t) => tabWords(t)}
                </Show>
                <Show when={sessions().length > 1}>
                  <span class="tm-n num">{sessions().length}</span>
                </Show>
                <Ic i="i-down" class="u-ic" />
              </button>
            </div>
          </Show>
          <div class="u-bar-tools tm-tools">
            <SyncChromeStatus />
            <Show when={active()}>
              {/* First, so it opens into the bar's empty middle and no other tool moves. */}
              <Show
                when={finding() && !findAtFoot()}
                fallback={
                  <button type="button" class="tm-tool" aria-label="Find" title={apple ? "Find (⌘F)" : "Find (Ctrl+Shift+F)"} aria-pressed={finding() ? "true" : "false"} onClick={() => (finding() ? closeFind() : openFind())}>
                    <Ic i="i-search" class="u-ic" />
                  </button>
                }
              >
                {findBar()}
              </Show>
              <Show when={splitFits()}>
                <button type="button" class="tm-tool" aria-label="Split" title="Split" aria-pressed={split() ? "true" : "false"} onClick={toggleSplit}>
                  <Ic i="i-beside" class="u-ic" />
                </button>
              </Show>
              <Show when={toolsInBar()}>
                <button type="button" class="tm-tool tm-tool-w" onClick={clearScreen}>
                  Clear
                </button>
                {sizeSeg()}
              </Show>
            </Show>
          </div>
        </header>
        {/* Tabs: on a desktop and an iPad with a pointer; a finger has the session pill and its sheet. None open, the page
            itself says where one can start, and holds no empty row of them (unless there are more places than it shows). */}
        <Show when={!coarse() && !phone() && (sessions().length > 0 || targets().length > STARTS_MOST)}>
          <nav class="tm-tabs" aria-label="Terminals">
            {/* These, and the touch keys, scroll sideways on purpose (layout-lint's data-scroll-x). */}
            <div class="tm-tabs-l" role="tablist" data-scroll-x="">
              <For each={sessions()} keyed={(t) => keyOf(t)}>
                {(t) => {
                  const inSecond = () => split() && keyOf(t()) === keyOf(second() ?? { node: "", id: "" });
                  /** The tab of the pane the keyboard is in; the other pane's is `shown`. */
                  const on = () => (split() && focusPane() === 1 ? inSecond() : keyOf(t()) === activeKey());
                  const shownToo = () => split() && !on() && (inSecond() || keyOf(t()) === activeKey());
                  return (
                    <span class="tm-tab" data-on={on() ? "" : undefined} data-shown={shownToo() ? "" : undefined} data-exited={t().exited ? "" : undefined}>
                      <button type="button" role="tab" class="tm-tab-b" aria-selected={keyOf(t()) === activeKey() ? "true" : "false"} aria-label={tabLabel(t())} title={tabLabel(t())} onClick={() => show(t())}>
                        <Show when={t().busy && !t().exited}>
                          <Ic i="i-play" class="u-ic tm-tab-busy" />
                        </Show>
                        {tabWords(t)}
                      </button>
                      <button type="button" class="tm-tab-x" aria-label={`Close ${tabLabel(t())}`} title="Close" onClick={() => void closer.want(t())}>
                        <Ic i="i-x" class="u-ic" />
                      </button>
                    </span>
                  );
                }}
              </For>
            </div>
            <Show when={targets().length > 0}>
              <span class="tm-new-w" onPointerEnter={reach} onFocusIn={reach}>
                <Menu label="New terminal" triggerClass="tm-new" trigger={<><Ic i="i-plus" class="u-ic" /><span>New terminal</span></>} groups={pickGroups()} onSelect={pick} align="end" />
              </span>
            </Show>
          </nav>
        </Show>
        <div class="tm-body">
          <Switch>
            {/* With no machine to show, whether there is a sandbox is waited for: never "none online" while it is asked. */}
            <Match when={!nodesLoaded() || (!listedOnce() && !listFailed()) || (!active() && targets().length === 0 && hasProviders() && sandboxes() === null)}>
              <div class="tm-wait" aria-busy="true" />
            </Match>
            <Match when={opening() && !active()}>
              <div class="tm-wait" aria-busy="true">
                <span class="tm-chip" data-tone="busy">
                  <Ic i="i-term" class="u-ic" />
                  <span>{nodeName(opening())}</span>
                  <span class="tm-chip-q">Opening</span>
                </span>
              </div>
            </Match>
            <Match when={!active() && targets().length === 0 && sessions().length === 0}>
              <Empty
                icon="i-term"
                title="No machine online"
                actions={
                  <>
                    <button type="button" class="tm-pill" onClick={() => go(settingsAt("places"))}>
                      Places
                    </button>
                    <button type="button" class="tm-pill" onClick={() => go(settingsAt("places", "sandboxes"))}>
                      Sandboxes
                    </button>
                  </>
                }
              />
            </Match>
            <Match when={!active()}>
              <Empty
                icon="i-term"
                title="No terminal open"
                actions={starts(() => startsShown(targets(), STARTS_MOST), (t) => pick(t.node))}
              />
            </Match>
            <Match when={active()}>
              <div class="tm-panes" data-split={split() ? "" : undefined}>
                <Show when={active() ? keyOf(active()!) : ""} keyed>
                  {(k) => <div class="tm-pane">{paneOf(k, 0)}</div>}
                </Show>
                <Show when={second() ? keyOf(second()!) : ""} keyed>
                  {(k) => <div class="tm-pane">{paneOf(k, 1)}</div>}
                </Show>
              </div>
            </Match>
          </Switch>
        </div>
        {/* A finger's keys, over the keyboard; Find in their place while it is open. */}
        <Show when={active() && finding() && findAtFoot()}>{findBar()}</Show>
        <Show when={coarse() && active() && !finding()}>
          <div class="tm-keys" role="toolbar" aria-label="Terminal keys" data-scroll-x="">
            <For each={TOUCH_GROUPS}>
              {(g) => (
                <Show when={g.length > 1} fallback={touchB(g[0]!)}>
                  <span class="tm-key-g">
                    <For each={g}>{(t) => touchB(t)}</For>
                  </span>
                </Show>
              )}
            </For>
          </div>
        </Show>
      </section>
      <Sheet open={sessionSheet()} title="Terminals" onClose={() => setSessionSheet(false)} class="tm-sheet">
        <ul class="tm-sheet-l" aria-label="Open terminals">
          <For each={sessions()} keyed={(t) => keyOf(t)}>
            {(t) => (
              <li class="tm-sheet-r" data-on={keyOf(t()) === activeKey() ? "" : undefined}>
                <button type="button" class="tm-sheet-b" aria-current={keyOf(t()) === activeKey() ? "true" : undefined} onClick={() => (setSessionSheet(false), show(t()))}>
                  <Ic i={t().busy && !t().exited ? "i-play" : "i-term"} class="u-ic" />
                  {tabWords(t)}
                  <Show when={t().exited}>
                    <span class="tm-chip num">{exitOf({ code: t().exit_code ?? null }).word}</span>
                  </Show>
                </button>
                <button type="button" class="tm-tab-x" aria-label={`Close ${tabLabel(t())}`} onClick={() => void closer.want(t())}>
                  <Ic i="i-x" class="u-ic" />
                </button>
              </li>
            )}
          </For>
        </ul>
        <Show when={targets().length > 0}>
          <h3 class="tm-sheet-h">New terminal</h3>
          {starts(targets, (t) => (setSessionSheet(false), pick(t.node)))}
        </Show>
        <Show when={active() && !toolsInBar()}>
          <h3 class="tm-sheet-h">Screen</h3>
          <div class="tm-sheet-t">
            {sizeSeg()}
            <button type="button" class="tm-pill" onClick={() => (setSessionSheet(false), clearScreen())}>
              Clear
            </button>
          </div>
        </Show>
      </Sheet>
      <Confirm open={!!asking()} title="Close terminal?" lead="" ok="Close" danger busy={closing()} onOk={() => closer.yes()} onCancel={() => closer.cancel()}>
        <dl class="u-facts tm-facts">
          <For each={askFacts()}>
            {([k, v]) => (
              <div>
                <dt>{k}</dt>
                <dd>{v}</dd>
              </div>
            )}
          </For>
        </dl>
      </Confirm>
    </div>
  );
}
