// Tags in a message: the roles of a project (in its discussions) or the models (in a thread outside any project) the
// member tags with @, and in either the projects the thread can see. A tag is the words `@Name` in the text and, beside them, what it names, sent as `mentions`.
// What the text says decides: a tag whose words are edited away is gone, and words typed or kept in a draft that
// name a role or a model are its tag.

import type { Row } from "@pill/sync";
import { cap, str } from "../ui";
import { couldRun, harnessLabel } from "./modelHarnesses";
import type { Auth } from "../settings/harnessAuth";

export type Mention =
  | { kind: "role"; role: string; name: string }
  | { kind: "model"; model: string; harness?: string; effort?: string; label?: string }
  | { kind: "project"; project: string; name?: string };

/** One thing the @ list offers. `key` is unique in the list; `label` is what `@` is followed by. */
export interface Candidate {
  key: string;
  label: string;
  mention: Mention;
  /** Its second line: a role's model, a model's harness, a project's state when it is not active. */
  hint: string;
  /** A model's harness, for its mark. */
  harness: string | null;
  /** A role's hue, one of the ten. */
  hue: number;
  /** The group it is listed under (a model's harness, or Projects). */
  group: string;
  /** A role's own name, as its Pill Pal is drawn from it. */
  pal?: string;
  /** A project's icon, as its row keeps it. */
  icon?: unknown;
}

/** One of ten hues for a key, the same every time. */
export function hueOf(key: string): number {
  let h = 0;
  for (let i = 0; i < key.length; i++) h = (h * 31 + key.charCodeAt(i)) >>> 0;
  return h % 10;
}

/** The roles a project's discussion may tag: its own and the workspace's that do a thread's work. */
export function roleCandidates(roles: Row[], project: string | null): Candidate[] {
  if (!project) return [];
  return roles
    .filter((r) => {
      const scope = (r.scope ?? {}) as Row;
      return !r.built_in && (scope.kind === "workspace" || scope.project === project) && str(r.name);
    })
    .map((r) => ({
      key: `role:${str(r.id)}`,
      // As a role's name reads everywhere: the two a project starts with are kept lower case.
      label: cap(str(r.name)),
      mention: { kind: "role" as const, role: str(r.id), name: cap(str(r.name)) },
      hint: str(r.model),
      harness: str(r.harness) || null,
      hue: hueOf(str(r.id)),
      group: "",
      pal: str(r.name),
    }));
}

/**
 * The models a thread outside any project may tag: each once in every harness the workspace has added that runs it,
 * as the hub decides it (a harness on an API provider or pill-router runs only what that serves it). A model no added harness runs
 * is not offered: no thread could run on it. Nor is one that is off, one served only by accounts that are off, or one
 * whose only harnesses have no sign-in or provider that is on.
 */
export function modelCandidates(models: Row[], harnesses: Row[], accounts: readonly Row[], authOf: (harness: string) => Auth, pillRouter: Row | null = null, routing: unknown = null): Candidate[] {
  const added = harnesses.filter((h) => h.state !== "available").map((h) => str(h.name));
  const out: Candidate[] = [];
  for (const m of models) {
    const name = str(m.name);
    if (!name) continue;
    for (const h of couldRun(m, added, accounts, authOf, pillRouter, routing)) {
      out.push({
        key: `model:${h}\u0001${name}`,
        label: name,
        mention: { kind: "model", model: name, harness: h },
        hint: harnessLabel(h),
        harness: h,
        hue: 0,
        group: h,
      });
    }
  }
  return out;
}

/**
 * The sealed compartment a project is kept in, "" for open work (no compartment, or one that is not sealed), or null
 * while its compartment is not read yet: such a project is offered nowhere, so a sealed one never flashes in.
 */
function sealedOf(project: Row | undefined, sealed: ReadonlyMap<string, boolean>): string | null {
  const c = str(project?.compartment);
  if (!c) return "";
  const s = sealed.get(c);
  return s === undefined ? null : s ? c : "";
}

/**
 * The projects a thread may tag, in a project's discussion or outside any project: every project but an archived one,
 * on the thread's side of a sealed wall as the hub reads it (`sees_thread`). Open work (a thread outside projects, an
 * open project's) tags open projects; sealed work tags only its own compartment's. A paused or stopped one says so.
 */
export function projectCandidates(projects: Row[], compartments: Row[], currentProject: string | null): Candidate[] {
  const sealed = new Map(compartments.map((c) => [str(c.id), c.sealed === true] as const));
  const mine = currentProject ? sealedOf(projects.find((p) => str(p.id) === currentProject), sealed) : "";
  if (mine === null) return [];
  return projects
    .filter((p) => str(p.id) && str(p.name) && p.state !== "archived" && sealedOf(p, sealed) === mine)
    .map((p) => {
      const id = str(p.id);
      const name = str(p.name);
      return {
        key: `project:${id}`,
        label: name,
        mention: { kind: "project" as const, project: id, name },
        hint: p.state === "paused" ? "Paused" : p.state === "stopped" ? "Stopped" : "",
        harness: null,
        hue: hueOf(id),
        group: "Projects",
        icon: p.icon ?? undefined,
      };
    });
}

const word = /[\p{L}\p{N}_]/u;
/** What may stand before `@` for it to open a tag: what ui-sdk's trigger menu takes (a space, or an opener). */
const opener = new Set(["(", "[", "{", '"', "'", "\uFFFC"]);
const leads = (before: string) => before === "" || /\s/.test(before) || opener.has(before);

/**
 * Where `@label` stands in `text` as a whole tag, its letters in any case: at the start or after a space or an opener,
 * and not run on into a word.
 */
function places(text: string, label: string): number[] {
  const at: number[] = [];
  const want = label.toLowerCase();
  const n = label.length + 1;
  for (let i = text.indexOf("@"); i >= 0; i = text.indexOf("@", i + 1)) {
    if (text.slice(i + 1, i + n).toLowerCase() !== want) continue;
    const before = i === 0 ? "" : text[i - 1]!;
    const after = text[i + n] ?? "";
    if (leads(before) && !word.test(after)) at.push(i);
  }
  return at;
}

type Span = { s: number; e: number; label: string };

/**
 * Each tag of `labels` that `text` holds, where it stands: the longest names first, so `@GPT-6 Sol` is never read as
 * `@GPT-6`. A name picked from the @ list (`picked`, its label) is read before the rest, so a longer name not picked
 * that it starts (`@Security report` after a picked `@Security`) never takes it over; where it also stands on its own it keeps to
 * that, and the longer name keeps its own (`@GPT-6 Sol` beside a picked `@GPT-6`).
 */
function spans(text: string, labels: string[], picked: string[] = []): Span[] {
  const out: Span[] = [];
  const seen = new Set<string>();
  const byLength = (xs: string[]) => [...xs].sort((a, b) => b.length - a.length);
  const mine = new Set(picked.map((p) => p.toLowerCase()));
  const all = byLength(labels.filter(Boolean));
  const free = (i: number, label: string) => !out.some((x) => i < x.e && i + label.length + 1 > x.s);
  // Where a longer name not picked also stands: a picked name keeps off it while it stands anywhere else.
  const longer = (i: number, label: string) =>
    all.some((l) => l.length > label.length && !mine.has(l.toLowerCase()) && places(text, l).some((j) => i < j + l.length + 1 && i + label.length + 1 > j));
  const take = (label: string, at: number[]) => {
    for (const i of at) if (free(i, label)) out.push({ s: i, e: i + label.length + 1, label });
  };
  for (const label of byLength(all.filter((l) => mine.has(l.toLowerCase())))) {
    const key = label.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    const at = places(text, label).filter((i) => free(i, label));
    const alone = at.filter((i) => !longer(i, label));
    take(label, alone.length ? alone : at);
  }
  for (const label of all) {
    const key = label.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    take(label, places(text, label));
  }
  return out.sort((a, b) => a.s - b.s);
}

/**
 * The tags `text` holds: each `@label` of a candidate, typed in any case, the longest names first, save that one
 * picked from the list is never taken over by a longer name not picked that it starts. Of two candidates with one label (a model two
 * harnesses run), the one picked from the list wins, else the first. Each tag once, in the order the text has them,
 * under its own name as it reads.
 */
export function mentionsIn(text: string, all: Candidate[], picked: string[] = []): { mention: Mention; key: string; at: number; label: string }[] {
  const byLabel = new Map<string, Candidate[]>();
  for (const c of all) byLabel.set(c.label.toLowerCase(), [...(byLabel.get(c.label.toLowerCase()) ?? []), c]);
  const pickedLabels = all.filter((c) => picked.includes(c.key)).map((c) => c.label);
  const found: { mention: Mention; key: string; at: number; label: string }[] = [];
  for (const sp of spans(text, all.map((c) => c.label), pickedLabels)) {
    const options = byLabel.get(sp.label.toLowerCase())!;
    if (found.some((f) => f.label.toLowerCase() === sp.label.toLowerCase())) continue;
    const c = options.find((o) => picked.includes(o.key)) ?? options[0]!;
    found.push({ mention: c.mention, key: c.key, at: sp.s, label: c.label });
  }
  return found;
}

/**
 * The picks (`picked`, candidate keys) whose `@label` `text` still holds: one whose tag the member has since deleted
 * or edited away goes, so a longer name typed where it stood (`@Security report` after a picked `@Security` was
 * backspaced) is read longest first again. A key no candidate has (yet: a draft brought back before the candidates
 * load) is kept.
 */
export function prunePicks(text: string, all: Candidate[], picked: string[]): string[] {
  return picked.filter((key) => {
    const c = all.find((x) => x.key === key);
    return !c || places(text, c.label).length > 0;
  });
}

/** Where each tag of `text` stands, every one of them (a role tagged twice is two places), for drawing it in the field. */
export function tagPlaces(text: string, all: Candidate[], picked: string[] = []): { start: number; end: number }[] {
  if (!text.includes("@")) return [];
  const labels = all.filter((c) => picked.includes(c.key)).map((c) => c.label);
  return spans(text, all.map((c) => c.label), labels).map((sp) => ({ start: sp.s, end: sp.e }));
}

/** What a tag reads as, without the @. */
export function shownOf(m: Row | Mention): string {
  const r = m as Row;
  if (r.kind === "role") return cap(str(r.name));
  if (r.kind === "project") return str(r.name);
  return str(r.label) || str(r.model);
}

export type Piece = { text: string } | { tag: string; mention: Row };

/** A sent message's words cut into its plain runs and its tags, for drawing each tag as a chip. */
export function piecesOf(text: string, mentions: Row[]): Piece[] {
  const out: Piece[] = [];
  let at = 0;
  for (const sp of spans(text, mentions.map(shownOf).filter(Boolean))) {
    if (sp.s > at) out.push({ text: text.slice(at, sp.s) });
    out.push({ tag: sp.label, mention: mentions.find((m) => shownOf(m) === sp.label)! });
    at = sp.e;
  }
  if (at < text.length) out.push({ text: text.slice(at) });
  return out;
}

/** The tags of `mentions` that `text` does not show, so none goes unseen. */
export function unshown(text: string, mentions: Row[]): Row[] {
  return mentions.filter((m) => !places(text, shownOf(m)).length);
}
