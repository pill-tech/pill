// The cloud sandboxes a terminal can be opened in. A thread's sandbox is never a machine of the workspace (it has no
// node row): the hub's `sandboxes.list` alone says it, to the workspace's owner, by its link's own id (`node_id`, what
// `#/terminal/<node>` and every terminal ask take) and whether a terminal can be opened over it now (`terminal_pty`).
// That id is all a sandbox is found by, never its name. Settings' list and page and the Terminal's picker read the same
// rule here. Pure: what asks the hub is passed in, so a test stands one in.

import type { Row } from "@pill/sync";
import { sandboxDisplayName } from "../settings/sandboxNames";
import { NODE_TOO_OLD, isAway, reasonOf, wordOf } from "./reasons";

const str = (v: unknown): string => (typeof v === "string" ? v : "");

/**
 * Whether a terminal can be opened in a listed sandbox now: `open`; `away`, it runs and its link is down (a dropped
 * line, a hub started again: it is dialled again with its thread's next turn), or its Pill Node is from before terminals
 * (`awayWord` tells the two apart); or null, none is spoken of (asleep, starting, a job's, one the hub names no link of).
 * One falling asleep may say `terminal_pty` a moment longer: only one that runs is ever open.
 */
export function sandboxStand(s: Row): "open" | "away" | null {
  if (s.state !== "running" || !str(s.node_id)) return null;
  if (s.terminal_pty === true) return "open";
  return s.can_wake === true ? null : "away";
}

/** What of `Pill` tells a link that is down from an older build. */
export interface SandboxAsker {
  terminalList(node?: string): Promise<unknown>;
}

/** A sandbox whose link is down. */
export const DISCONNECTED = "Disconnected";

/**
 * How each sandbox that is `away` stands, as a token, by `node_id`. Its row says the same of a link that is down and of
 * an older build; the hub refuses a list of that one link's terminals at once, with which of the two it is. One that
 * answers has come back since it was listed: its word is empty, and it can be opened.
 */
export async function awayWords(items: readonly Row[], hub: SandboxAsker): Promise<Map<string, string>> {
  const out = new Map<string, string>();
  const asked = items
    .filter((s) => sandboxStand(s) === "away")
    .map((s) => str(s.node_id))
    .map((node) =>
      hub.terminalList(node).then(
        () => void out.set(node, ""),
        (err: unknown) => {
          const reason = reasonOf(err);
          out.set(node, reason.includes(NODE_TOO_OLD) ? wordOf(reason, DISCONNECTED) : DISCONNECTED);
        },
      ),
    );
  await Promise.all(asked);
  return out;
}

/**
 * Of `nodes`, those whose machine is away now. A list of every terminal leaves out a sandbox whose link is down as it
 * does one that has none open, and a sandbox's row may be a minute old: asked of its link alone, the hub refuses the one
 * at once and answers for the other.
 */
export async function nodesAway(nodes: readonly string[], hub: SandboxAsker): Promise<string[]> {
  const said = await Promise.all(nodes.map((node) => hub.terminalList(node).then(() => "", (err: unknown) => (isAway(reasonOf(err)) ? node : ""))));
  return said.filter(Boolean);
}

/**
 * How a sandbox's row stands for a terminal, `away` its words (`awayWords`): opened by its `node`, or a `word` for why
 * not. One that is away and not asked about yet is Disconnected: never offered on a guess.
 */
export function sandboxTerminal(s: Row, away: ReadonlyMap<string, string>): { node: string; word?: undefined } | { node?: undefined; word: string } | null {
  const stand = sandboxStand(s);
  if (!stand) return null;
  const node = str(s.node_id);
  const word = stand === "away" ? (away.get(node) ?? DISCONNECTED) : "";
  return word ? { word } : { node };
}

/** A sandbox that runs or is starting, as the picker and the tabs name it. */
export interface TerminalSandbox {
  node: string;
  name: string;
  /** A terminal could be opened in it as it was read. */
  open: boolean;
  /** Its thread's project, and its provider where several list theirs: what tells two of one name apart. */
  facts: string[];
}

/** What `sandboxes.list` gave: the sandboxes to name and pick, every link it named (asleep ones too), and whether that is all there are. */
export interface SandboxesRead {
  sandboxes: TerminalSandbox[];
  nodes: ReadonlySet<string>;
  whole: boolean;
}

/**
 * Which of the sandboxes a list of terminals could not reach are gone for good. The hub refuses a destroyed one as it
 * does one whose link is down, but its row is gone: one missing from a whole read asked for since it went is no longer
 * kept Reconnecting. Pure; times are `Date.now()`'s.
 */
export class LostSandboxes {
  private since = new Map<string, number>();
  private last: { at: number; nodes: ReadonlySet<string> } | null = null;

  /** A whole read, `at` when it was asked for. */
  read(at: number, nodes: ReadonlySet<string>): void {
    if (!this.last || at >= this.last.at) this.last = { at, nodes };
  }

  /** Of `nodes`, not reached at `now`: those still `away`, and whether a whole read is wanted (`ask`) to tell. */
  sort(nodes: readonly string[], now: number): { away: string[]; ask: boolean } {
    for (const n of [...this.since.keys()]) if (!nodes.includes(n)) this.since.delete(n);
    for (const n of nodes) if (!this.since.has(n)) this.since.set(n, now);
    const told = (n: string) => !!this.last && this.last.at >= this.since.get(n)!;
    return { away: nodes.filter((n) => !told(n) || this.last!.nodes.has(n)), ask: nodes.some((n) => !told(n)) };
  }

  /** Whether any was not reached as last sorted: the next read is a whole one. */
  get any(): boolean {
    return this.since.size > 0;
  }
}

/** The most of a list the hub gives on one page, and the most pages read. */
const PER_PAGE = 50;
const PAGES_MOST = 10;

/**
 * Every thread's sandbox the hub names a link of, as `sandboxes.list` says them (`read`): running ones come first, so
 * pages are read while they last, or to the end (`all`: to know which are there no longer). `project` names a project by
 * its id. Rejects where the first page does.
 */
export async function readSandboxes(read: (args: Record<string, unknown>) => Promise<Row>, project: (id: string) => string, all = false): Promise<SandboxesRead> {
  const out = new Map<string, TerminalSandbox>();
  const nodes = new Set<string>();
  let whole = false;
  for (let page = 1; page <= PAGES_MOST; page++) {
    const got = await read({ list: "live", page, per_page: PER_PAGE });
    const items = (got.items as Row[] | undefined) ?? [];
    const providers = (got.providers as Row[] | undefined) ?? [];
    for (const s of items) {
      const node = str(s.node_id);
      if (node) nodes.add(node);
      if (!node || s.state === "sleeping") continue;
      const provider = providers.length > 1 ? str(providers.find((p) => p.id === s.provider)?.name) : "";
      out.set(node, { node, name: sandboxDisplayName(s, "Cloud sandbox"), open: sandboxStand(s) === "open", facts: [project(str(s.project)), provider].filter(Boolean) });
    }
    // A provider that gave no list, or one cut at its most: what is missing may be there all the same.
    if (got.capped === true || providers.some((p) => p.error)) all = false;
    else if (page >= Number(got.pages ?? 1)) whole = true;
    if (page >= Number(got.pages ?? 1) || (!all && items.at(-1)?.state !== "running")) break;
  }
  return { sandboxes: [...out.values()], nodes, whole };
}
