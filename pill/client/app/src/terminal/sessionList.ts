// The terminals open, as this device knows them, between two sources that cross: the hub's list, which waits for the
// slowest machine and so may be seconds old as it comes, and what was opened, changed or closed here meanwhile. What
// happened here since a list was asked for wins over it. Pure.

import type { TerminalSessionInfo } from "@pill/sync";

const keyOf = (node: string, id: string) => `${node}/${id}`;

const sameInfo = (a: TerminalSessionInfo, b: TerminalSessionInfo) => {
  const ka = Object.keys(a) as (keyof TerminalSessionInfo)[];
  return ka.length === Object.keys(b).length && ka.every((k) => a[k] === b[k]);
};

export class SessionList {
  /** Oldest first: the tabs, in order. */
  now: TerminalSessionInfo[] = [];
  private clock = 0;
  /** When each was last opened, changed or closed here. */
  private touched = new Map<string, number>();
  /** The newest list taken: one asked for before it is old news. */
  private heard = -1;
  /** Machines the last list said nothing of at all. */
  private missed = new Set<string>();
  /** Those that ended while this device had them: kept to read until closed here. */
  private ended = new Set<string>();

  private changed: (list: TerminalSessionInfo[]) => void;

  constructor(changed: (list: TerminalSessionInfo[]) => void) {
    this.changed = changed;
  }

  /** Said as a list is asked for, and given back with its answer (`listed`). */
  asking(): number {
    return ++this.clock;
  }

  /**
   * Every terminal of every machine a list heard from; those of a machine it did not (`silent`: one that did not answer,
   * or is offline) are kept, Reconnecting until it is back. The hub's list leaves an offline machine out as it does one
   * with no terminal, and this device may hear that it went only after: so a machine a list says nothing of keeps its
   * terminals once, and loses them if the next says nothing either. A machine the list does name was heard from, however
   * this device has it (`silent` may be older): what it no longer names is gone.
   *
   * One that ended while this device had it stays, whatever a list says: closed on another device, or let go of by its
   * machine a while after it ended, it is still being read here, until it is closed here.
   */
  listed(got: readonly TerminalSessionInfo[], silent: ReadonlySet<string>, asked: number): boolean {
    if (asked < this.heard) return false;
    this.heard = asked;
    const since = (t: { node: string; id: string }) => (this.touched.get(keyOf(t.node, t.id)) ?? 0) > asked;
    const theirs = got.filter((t) => !since(t));
    const has = new Set(theirs.map((t) => keyOf(t.node, t.id)));
    const said = new Set(got.map((t) => t.node));
    const unsaid = new Set(this.now.map((t) => t.node).filter((n) => !said.has(n) && !silent.has(n)));
    const kept = (t: TerminalSessionInfo) => since(t) || this.ended.has(keyOf(t.node, t.id)) || (silent.has(t.node) && !said.has(t.node)) || (unsaid.has(t.node) && !this.missed.has(t.node));
    this.put([...theirs, ...this.now.filter((t) => !has.has(keyOf(t.node, t.id)) && kept(t))]);
    this.missed = unsaid;
    for (const [k, at] of this.touched) if (at <= asked) this.touched.delete(k);
    return true;
  }

  /** The machines with a terminal here that a list could still say something of: not those whose every one ended here. */
  nodes(): string[] {
    return [...new Set(this.now.filter((t) => !this.ended.has(keyOf(t.node, t.id))).map((t) => t.node))];
  }

  /** One terminal whole, added or in its place: a program it no longer names has ended, and would stay on its tab. */
  set(t: TerminalSessionInfo): void {
    this.touch(t.node, t.id);
    const at = this.now.findIndex((s) => s.node === t.node && s.id === t.id);
    this.put(at < 0 ? [...this.now, t] : this.now.map((s, i) => (i === at ? t : s)));
  }

  patch(node: string, id: string, patch: Partial<TerminalSessionInfo>): void {
    if (!this.has(node, id)) return;
    this.touch(node, id);
    if (patch.exited) this.ended.add(keyOf(node, id));
    this.put(this.now.map((s) => (s.node === node && s.id === id ? { ...s, ...patch } : s)));
  }

  drop(node: string, id: string): void {
    this.touch(node, id);
    this.ended.delete(keyOf(node, id));
    if (this.has(node, id)) this.put(this.now.filter((s) => s.node !== node || s.id !== id));
  }

  private has(node: string, id: string): boolean {
    return this.now.some((s) => s.node === node && s.id === id);
  }

  private touch(node: string, id: string): void {
    this.touched.set(keyOf(node, id), ++this.clock);
  }

  /** The list, in order; said only when something in it changed (a pane's subscribe says what is already held). */
  private put(list: TerminalSessionInfo[]): void {
    const next = [...list].sort((a, b) => a.created_at - b.created_at || a.id.localeCompare(b.id));
    if (next.length === this.now.length && next.every((t, i) => t === this.now[i] || sameInfo(t, this.now[i]!))) return;
    this.now = next;
    this.changed(next);
  }
}
