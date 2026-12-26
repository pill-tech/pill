// Where a role's threads run (`Role::target`), in words and as the hub takes it: a place of its own, else what it
// inherits, the project's place ("Project default"), else the workspace's ("Workspace default"). No page here, so
// the unit tests read it.

import { allTargets, targetLabel } from "@pill/sync";
import type { PlaceTargets, Row } from "@pill/sync";
import { failoverCount, failoverWords, offeredChain } from "../thread/failover";
import type { FailoverChain } from "../thread/failover";

const NONE: PlaceTargets = { groups: [], default: null, safest: null };

const str = (v: unknown): string => (typeof v === "string" ? v : "");

/**
 * A target's words as a chip says them. The hub says its auto chain as the order itself (`Home Sandbox → boat.dev`);
 * an older hub's sentence (`In order: Home Sandbox, then boat.dev`) is said the same way. Any other label stands as
 * it is.
 */
export const compactTarget = (label: string): string => {
  const m = /^In order: (.+)$/.exec(label);
  if (!m) return label;
  const names = m[1]!.split(", then ").map((n) => n.trim()).filter(Boolean);
  return names.length ? names.join(" → ") : label;
};

/** What a role that names no place of its own inherits: its word (`Project default`) and, when the targets name it,
 *  where that is (`Home Sandbox → boat.dev`; empty when they don't, as for a list of providers, which they never
 *  name). `chain`: that order in its parts, when it is one. */
export interface Inherited {
  word: string;
  at: string;
  chain?: FailoverChain;
}

/** What a role inherits, in its two parts: the project's place, else the workspace's. */
export function inheritedParts(targets: PlaceTargets | null, project: Row | null | undefined, workspace: Row | null | undefined): Inherited {
  const own = str(project?.target) || null;
  const at = own ?? (str(workspace?.default_target) || null);
  const label = targetLabel(targets ?? NONE, at);
  const chain = offeredChain(allTargets(targets ?? NONE), at);
  return { word: own ? "Project default" : "Workspace default", at: compactTarget(label), ...(chain ? { chain } : {}) };
}

/**
 * The two parts as one phrase: `word`, with where that is when the targets name it: `Project default (Cloud)`; a chain
 * by its first and its count, in the one pair of brackets: `Project default (Home Sandbox, +3 failovers)`; `short`,
 * where the word has no room: `Project default (Home Sandbox, +3)`.
 */
export const inheritedSaid = (i: Inherited, short = false): string => {
  const at = inheritedAt(i, short);
  return at ? `${i.word} (${at})` : i.word;
};

/** Where that is, by itself: `Cloud`, or a chain by its first and its count, `Home Sandbox, +3 failovers`. Empty when the targets don't name it. */
export const inheritedAt = (i: Inherited, short = false): string => (i.chain ? `${i.chain.primary}, ${short ? failoverCount(i.chain.count) : failoverWords(i.chain.count)}` : i.at);

/** What a role that names no place of its own inherits, in words: the project's place, else the workspace's. */
export function inheritedWhere(targets: PlaceTargets | null, project: Row | null | undefined, workspace: Row | null | undefined): string {
  return inheritedSaid(inheritedParts(targets, project, workspace));
}

/** The `role.update` that sets where a role's threads run, or clears it back to what it inherits. */
export const whereArgs = (role: string, target: string | null): Record<string, unknown> => (target ? { role, target } : { role, clear: ["target"] });
