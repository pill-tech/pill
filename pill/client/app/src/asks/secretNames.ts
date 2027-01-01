// The saved secrets a `secret` part may offer, and who a secret saved for it will reach (Secret ask, "How to answer and
// the saved ones", "Who can use it"), as the hub reads them for that very part: `secrets.list { ask, part }` gives each
// name (never a value) with whether an answer to the part may pick it (`reachable`), and where one answered to it goes
// (`target`: the asked name, its owner, whether the work is sealed, and whether that name is one the part can never save
// or use, `name_blocked`). The hub reads both by the check `ask.answer` makes (`way_in.rs` `secret_ask_reach`), so what
// is offered is what an answer is let do: a sealed project's own ask-saved secrets are offered to its asks, nothing
// kept outside a wall or lent across projects ever is. Never one the hub keeps for itself (`hub_owned`).
//
// Held in memory only (never on the device), one read per (ask, part) drawn, shared by every place it is drawn at once,
// read again when its name, scope or revision changes and after a refusal that names a saved one. A read that fails
// leaves what was read last (nothing, before the first): no name is offered on a guess.
//
// `askReach` stays for the words drawn before the hub's answer is in, and for a part answered already (no read): who a
// new secret is kept for, worked out from the copy as the hub does (`secret_ask_reach`).

import { read } from "../sync";
import type { ReachAt } from "./secretWords";
import type { Row } from "@pill/sync";
export { keyHolds } from "./keyHolds";
export type { KeyHolds } from "./keyHolds";

/** One saved secret as the hub lists it: its name, never a value. */
export interface SavedSecret {
  name: string;
  version?: number;
  hub_owned?: boolean;
  /** An answer to the part it was read for may pick it (the hub's reach): only ever true when the hub said so. */
  reachable?: boolean;
  /** Its kind as the hub lists it (`card`, `password`…), when it says one (VC-3); none is a plain secret. */
  kind?: string;
  /** What a person knows it by, where the hub said it: its label, its safe metadata (username, websites, last four), the
   *  manager it came from, that an agent made it. These fields alone, whatever else an answer holds: never a value. */
  told?: Record<string, unknown>;
}

/** Who a secret is kept for, as the hub says it. */
export type SecretOwner = { kind: "workspace" } | { kind: "project"; project: string };

/** Where an answer to a `secret` part goes, as the hub reads it (`secrets.list { ask, part }`'s `target`). */
export interface SecretAskTarget {
  /** The part's asked name, trimmed. */
  name: string;
  /** Who a new secret saved for the part is kept for. */
  owner: SecretOwner;
  /** A side of the work is sealed. */
  sealed: boolean;
  /** The asked name is one this part can never save or use (not a name a secret is kept under, the hub's own, or one
   *  kept for work this ask does not reach). */
  name_blocked: boolean;
}

/** What the hub said of one part: the saved ones with their reach, and where an answer goes (null: not said). */
export interface PartSecrets {
  secrets: SavedSecret[];
  target: SecretAskTarget | null;
  /** The hub has the vault locked for whoever asked (`vault_locked`): names and kinds alone, or to its own bare key nothing. */
  locked: boolean;
}

/** One side of the work an ask is for: a project, and whether it is in a sealed compartment. */
export interface ReachSide {
  /** The project's id, or null for work of no project. */
  project: string | null;
  /** Its project is in a sealed compartment. */
  sealed: boolean;
}

/** Where an ask's work stands, as the hub reads it for a secret answered to it. */
export interface AskReach {
  /** The work's own project (null: work of no project). */
  own: string | null;
  /** A side is sealed: the asker's chain, or the task's project. */
  sealed: boolean;
  /** Every side, the asker's own first (deduplicated by project). */
  sides: ReachSide[];
  /** Who a new secret saved for this part is kept for (null: no one, sealed with no project of its own known). */
  newOwner: SecretOwner | null;
}

const text = (v: unknown): string => (typeof v === "string" ? v.trim() : "");

/** The most threads `askerChain` walks up an asking thread's parents. */
export const CHAIN_MOST = 12;

/**
 * An asking thread's chain as `askReach` reads it: its project, then each parent's (`parent.thread`), nearest first, at
 * most `CHAIN_MOST`, as `rowOf` holds them. `parents`: the parents read or still wanted on the way, for the caller to
 * watch, so the walk goes on as each one comes.
 */
export function askerChain(thread: Row | null | undefined, rowOf: (id: string) => Row | null | undefined): { projects: Array<string | null>; parents: string[] } {
  const projects: Array<string | null> = [];
  const parents: string[] = [];
  let at: Row | null | undefined = thread;
  const seen = new Set<string>();
  while (at && projects.length < CHAIN_MOST) {
    const id = typeof at.id === "string" ? at.id : "";
    if (seen.has(id)) break;
    seen.add(id);
    projects.push(typeof at.project === "string" && at.project ? at.project : null);
    const up = (at.parent as Row | null | undefined)?.thread;
    const parent = typeof up === "string" ? up : "";
    if (!parent || seen.has(parent) || projects.length >= CHAIN_MOST) break;
    parents.push(parent);
    at = rowOf(parent);
  }
  return { projects, parents };
}

/**
 * Who a new secret saved for an ask's work is kept for (`way_in.rs` `secret_ask_reach`'s `owner`): the workspace when
 * the part asks for it and no side is sealed; else the work's own project; else, work of no project, the workspace
 * while nothing is sealed. Sealed with no project of its own known: no one (null), never the workspace (the hub keeps
 * no new one and blocks the name).
 */
export function newOwnerOf(args: { scope: string; sealed: boolean; own: string | null }): SecretOwner | null {
  if (args.scope === "workspace" && !args.sealed) return { kind: "workspace" };
  if (args.own) return { kind: "project", project: args.own };
  return args.sealed ? null : { kind: "workspace" };
}

/**
 * The reach of an ask's work (`way_in.rs` `secret_ask_reach`). `chain`: the asking thread's project, then each
 * parent's, nearest first (empty for an ask no thread raised). `askProject`: the project the ask is filed under (null:
 * the workspace's work). `taskProject`: the project of the task it is about, when it is about one. `scope`: the part's
 * own (`workspace` asks for every open project).
 *
 * The sides, as the hub counts them: the asker's reach, then each other side once, the task's first, then the project
 * the ask is filed under (the workspace's work when it is filed outside projects: a helper outside projects under a
 * project's thread never lends that project's credential to all work). The work's own project is a sealed other side's
 * (the task's first) when the asker's own project is open, else the asker's.
 */
export function askReach(args: { chain: ReadonlyArray<string | null>; askProject: string | null; taskProject: string | null; scope: string; sealed: (project: string) => boolean }): AskReach {
  const hasAsker = args.chain.length > 0;
  const chainProjects = args.chain.filter((p): p is string => !!p);
  // The asker's own: the nearest project up its chain; an ask no thread raised is its own project's work.
  const asker = hasAsker ? (chainProjects[0] ?? null) : args.askProject;
  // Its own project sealed (`reaching.own.sealed`), and any sealed side of its chain holding it in (`reaching.sealed()`).
  const askerOwnSealed = !!asker && args.sealed(asker);
  const askerSealed = (hasAsker ? chainProjects : asker ? [asker] : []).some((p) => args.sealed(p));
  const others: ReachSide[] = [];
  const wanted: Array<string | null> = [];
  if (args.taskProject) wanted.push(args.taskProject);
  wanted.push(args.askProject);
  for (const side of wanted) {
    // Each once; the asker's own project is its reach already (the hub's side for it reaches the same).
    if (side === asker || others.some((o) => o.project === side)) continue;
    others.push({ project: side, sealed: !!side && args.sealed(side) });
  }
  const sealed = askerSealed || others.some((o) => o.sealed);
  const sealedOther = others.find((o) => o.sealed);
  const own = sealedOther && !askerOwnSealed ? sealedOther.project : asker;
  const sides: ReachSide[] = [{ project: asker, sealed: askerSealed }, ...others];
  return { own, sealed, sides, newOwner: newOwnerOf({ scope: args.scope, sealed, own }) };
}

/** The fields of a listed secret the finder tells it apart by, and no other. */
const TOLD = ["label", "meta", "source_id", "provider", "origin"] as const;
function toldOf(s: Record<string, unknown>): Pick<SavedSecret, "told"> {
  const told = Object.fromEntries(TOLD.filter((k) => s[k] !== undefined && s[k] !== null).map((k) => [k, s[k]]));
  return Object.keys(told).length ? { told } : {};
}

/** The names a `secrets.list` read gave back, but those the hub keeps for itself (`hub_owned`): each once. */
export function savedOf(listed: unknown): SavedSecret[] {
  const secrets = (listed as { secrets?: unknown } | null)?.secrets;
  if (!Array.isArray(secrets)) return [];
  const seen = new Set<string>();
  const out: SavedSecret[] = [];
  for (const s of secrets as Array<Record<string, unknown> | null>) {
    const name = text(s?.name);
    if (!name || s?.hub_owned === true || seen.has(name)) continue;
    seen.add(name);
    out.push({ name, version: typeof s?.version === "number" ? s.version : undefined, reachable: typeof s?.reachable === "boolean" ? s.reachable : undefined, ...(text(s?.kind) ? { kind: text(s?.kind) } : {}), ...toldOf(s!) });
  }
  return out;
}

/** The `target` of a `secrets.list { ask, part }` answer, or null when it is missing or not as the hub writes it. */
function targetOf(listed: unknown): SecretAskTarget | null {
  const t = (listed as { target?: unknown } | null)?.target as Record<string, unknown> | null | undefined;
  if (!t || typeof t !== "object") return null;
  const name = text(t.name);
  const o = t.owner as Record<string, unknown> | null | undefined;
  const owner: SecretOwner | null = o?.kind === "workspace" ? { kind: "workspace" } : o?.kind === "project" && text(o.project) ? { kind: "project", project: text(o.project) } : null;
  if (!name || !owner || typeof t.sealed !== "boolean" || typeof t.name_blocked !== "boolean") return null;
  return { name, owner, sealed: t.sealed, name_blocked: t.name_blocked };
}

/** A `secrets.list { ask, part }` answer: the saved ones (as `savedOf`), where an answer goes, and whether the vault is locked. */
export const partSecretsOf = (listed: unknown): PartSecrets => ({ secrets: savedOf(listed), target: targetOf(listed), locked: (listed as { vault_locked?: unknown } | null)?.vault_locked === true });

/** Whether a secret of this name is kept already (by the hub's list, before any reach is weighed). */
export const savedHas = (saved: readonly SavedSecret[], name: string): boolean => saved.some((s) => s.name === name);

/** Names the hub refused for one part, held in memory while the part is drawn. */
export interface Refused {
  /** It will never take them for this part (one the hub keeps for itself; one kept for work this ask does not share):
   *  not offered, and the asked name among them reads as one this ask cannot save or use. */
  blocked: ReadonlySet<string>;
  /** No longer saved: not offered to pick. A value may still be pasted under such a name. */
  missing: ReadonlySet<string>;
}

/** No name refused yet. */
export const NONE_REFUSED: Refused = { blocked: new Set(), missing: new Set() };

/**
 * The saved secrets to offer this part, by name: those the hub says an answer to it may pick (`reachable`), but names
 * it refused for the part since; the asked one first when it is among them, the rest by the alphabet. A name with no
 * word of its reach (`reachable` false or left out) is never offered: erring closed.
 */
export function offeredSaved(saved: readonly SavedSecret[], refused: Refused, asked: string, kind = "generic"): string[] {
  // A typed part offers only what the hub would take for it: a card for a card, a password for a password (VC-1 refuses
  // a saved answer of another kind); an API key's part, a plain secret or an API key; a plain part, anything.
  const fits = (s: SavedSecret) => kind === "generic" || (kind === "api_key" ? !s.kind || s.kind === "generic" || s.kind === "api_key" : s.kind === kind);
  const names = saved
    .filter((s) => s.reachable === true && fits(s) && !refused.missing.has(s.name) && !refused.blocked.has(s.name))
    .map((s) => s.name)
    .sort((a, b) => a.localeCompare(b));
  return names.includes(asked) ? [asked, ...names.filter((n) => n !== asked)] : names;
}

/**
 * Who can use a secret saved for this part, by project name (`nameOf`): the hub's `target` when it is for the name
 * asked now (in `way_in.rs` a project owner is always the work's own project), else the copy's own reading of the
 * work (`askReach`): before the hub's answer is in, for a part answered already, or a target read for an older name.
 * A project owner the copy has no row for yet (the hub's, or the copy's own) is `ownerPending`: never "every project
 * that is not sealed", never another project's name, never its id. The work's own project with no row yet is
 * `ownPending` likewise: a saved one used or replaced still adds "this project", never reads as work of no project.
 */
export function reachAtOf(target: SecretAskTarget | null, localReach: AskReach, nameOf: (id: string | null) => string | null, askedName: string): ReachAt {
  // The copy's own project for the work: named, or pending while its row is not in yet.
  const localOwn = nameOf(localReach.own);
  const ownLocal = { own: localOwn, ownPending: !!localReach.own && !localOwn };
  if (target && target.name === askedName.trim()) {
    // Sealed, the hub keeps none for the workspace: it writes "kept for no one" so (`reads.rs`, the name blocked).
    if (target.owner.kind === "workspace" && target.sealed) return { owner: null, ownerPending: true, ...ownLocal };
    if (target.owner.kind === "workspace") return { owner: null, ownerPending: false, ...ownLocal };
    // The hub's project owner is the work's own project: named once its row is in, until then neither name is guessed.
    const name = nameOf(target.owner.project);
    return { owner: name, ownerPending: !name, own: name, ownPending: !name };
  }
  // Kept for no one (sealed, no project of its own known): never said as the workspace's every project.
  if (!localReach.newOwner) return { owner: null, ownerPending: true, ...ownLocal };
  if (localReach.newOwner.kind === "workspace") return { owner: null, ownerPending: false, ...ownLocal };
  const name = nameOf(localReach.newOwner.project);
  return { owner: name, ownerPending: !name, ...ownLocal };
}

/**
 * The names refused as no longer saved, weighed again against an answer the hub gave since (`got`): one it lists
 * again is saved again, and offered again. `only`: that name alone is weighed (an answer read after one refusal says
 * nothing of a name refused after it started). The same `refused` when nothing changes (no write, no loop).
 */
export function reconcileMissing(refused: Refused, got: PartSecrets | null, only?: string): Refused {
  if (!got || !refused.missing.size) return refused;
  const still = [...refused.missing].filter((n) => (only !== undefined && n !== only) || !savedHas(got.secrets, n));
  return still.length === refused.missing.size ? refused : { ...refused, missing: new Set(still) };
}

// ---- What the hub said of each part drawn: in memory, by (ask, part) ----

type Listener = (got: PartSecrets | null) => void;

interface Entry {
  /** The last answer taken (null: none yet). */
  got: PartSecrets | null;
  /** The last read started. */
  seq: number;
  /** The read whose answer `got` is. */
  done: number;
  /** No answer of a read started before this one is taken (one forced after a refusal or a rewrite). */
  floor: number;
  /** The read in flight, for a read not forced to join. */
  reading: Promise<PartSecrets | null> | null;
  listeners: Set<Listener>;
}

const parts = new Map<string, Entry>();

/** One part of one ask, as a key: what is said of it is held under it, and never read for another. */
export const partKeyOf = (ask: string, part: string): string => `${ask}\0${part}`;
const keyOf = partKeyOf;

/** What the hub said of a part, held with the key of the part it was said of. */
export interface HeldPartSecrets {
  key: string;
  data: PartSecrets;
}

/** What was held, if it was said of the part `key` names; else nothing (it was said of another ask or part). */
export const heldFor = (held: HeldPartSecrets | null, key: string): PartSecrets | null => (held && held.key === key ? held.data : null);

/**
 * Watches what the hub said of one part: `listener` is told the last answer at once (null: none yet) and each one taken
 * after. Every place drawing the same part shares one entry; the entry goes once the last one stops watching. Returns
 * the stop. Reads nothing by itself: `refreshPartSecrets` reads.
 */
export function watchPartSecrets(ask: string, part: string, listener: Listener): () => void {
  const key = keyOf(ask, part);
  let e = parts.get(key);
  if (!e) parts.set(key, (e = { got: null, seq: 0, done: 0, floor: 0, reading: null, listeners: new Set() }));
  const entry = e;
  // A function of its own each time: the same listener watching twice is stopped twice.
  const one: Listener = (got) => listener(got);
  entry.listeners.add(one);
  one(entry.got);
  let stopped = false;
  return () => {
    if (stopped) return;
    stopped = true;
    entry.listeners.delete(one);
    if (!entry.listeners.size && parts.get(key) === entry) parts.delete(key);
  };
}

/** The last answer taken for a part watched now (null: none, or no one watches it). */
export const partSecretsNow = (ask: string, part: string): PartSecrets | null => parts.get(keyOf(ask, part))?.got ?? null;

/**
 * Reads the hub's `secrets.list { ask, part }` again. A read in flight is joined unless `force`, which starts one of its
 * own and takes no answer of a read started before it (a refusal or a rewrite made those stale). Answers are taken in
 * the order their reads started, never an older over a newer. A read that fails leaves the last answer. Resolves to
 * the part's answer as of this read or a newer one, or null when none was taken since it started (it failed, or a
 * forced read came after it); for a part no one watches, this read's alone, kept nowhere.
 */
export function refreshPartSecrets(ask: string, part: string, opts: { force?: boolean } = {}): Promise<PartSecrets | null> {
  const key = keyOf(ask, part);
  const entry = parts.get(key);
  if (!entry) {
    return read("secrets.list", { ask, part }).then(partSecretsOf, () => null);
  }
  if (entry.reading && !opts.force) return entry.reading;
  const seq = ++entry.seq;
  if (opts.force) entry.floor = seq;
  const live = () => parts.get(key) === entry;
  const reading: Promise<PartSecrets | null> = read("secrets.list", { ask, part })
    .then(
      (listed) => {
        if (!live() || seq < entry.floor || seq <= entry.done) return;
        entry.done = seq;
        entry.got = partSecretsOf(listed);
        for (const l of [...entry.listeners]) l(entry.got);
      },
      () => undefined,
    )
    .then(() => {
      if (entry.reading === reading) entry.reading = null;
      return entry.done >= seq && seq >= entry.floor ? entry.got : null;
    });
  entry.reading = reading;
  return reading;
}

// For the tests only: what the hub last said of a part drawn now (a browser test waits on the hub's answer, never a
// fixed time).
if ((globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__) {
  (globalThis as { __pillSecretNames?: unknown }).__pillSecretNames = { partSecretsNow };
}
