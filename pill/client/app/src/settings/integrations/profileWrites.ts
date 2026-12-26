// What a try of the setup sheet writes over a profile that is there already (SetupSheet.tsx `profile`), apart so its
// order is tested without a page: one the sheet made and a failed try kept, or one being signed in again.
//
// A profile keeps secrets for the way it signs in with, and the hub takes only that way's. So one the sheet made is
// moved to the way chosen now before anything else is handed over, and never with a secret of the way left behind. Where
// the hub changes no profile in place that far (`provider_switch_ok`, another account's files), it is made again: removed,
// then added as it is typed now.

import type { Answer } from "./api";
import { keptApart, pastesCode } from "./catalog";
import type { Level, RawWay } from "./types";

/** A profile's way in ("" where the integration has one), its name, its level and its non-secret values, as last written. */
export interface Written {
  way: string;
  name: string;
  /** What it may do; none where the integration offers no level. */
  level?: Level;
  fields: Record<string, string>;
}

export interface ProfileWrites {
  update: (a: { profile: string; name?: string; provider?: string; fields?: Record<string, string>; account_label?: string; capability_tier?: Level }) => Promise<Answer<unknown>>;
  /** Forgets every secret the profile keeps on its machine. */
  forget: (profile: string) => Promise<Answer<unknown>>;
}

/** How a profile the sheet made is made again. */
export interface ProfileRemakes {
  /** Removes the profile, its secrets forgotten on its machine first. */
  remove: (profile: string) => Promise<Answer<unknown>>;
  /** Adds one signed in the way given: its id. */
  add: (now: Written) => Promise<Answer<{ id: string }>>;
  /** Counts the whole mend as one call on its way, so no take-back lands between two of its steps. */
  track?: <T>(call: Promise<T>) => Promise<T>;
}

/** What went wrong, in the hub's own words, or "" with nothing said; `null` when all of it was written. */
export type Refused = { reason: string } | null;

/** Whether two profiles' values are the same. */
export const sameValues = (a: Readonly<Record<string, string>>, b: Readonly<Record<string, string>>): boolean => Object.keys(a).length === Object.keys(b).length && Object.entries(a).every(([k, v]) => b[k] === v);

/** A way whose session its machine keeps. Microsoft's is read as the hub's catalog gives it: no built-in here has one yet. */
type KeepsSession = RawWay & { azure_device_code?: unknown };

/**
 * Whether the hub refuses to move a profile between two ways in (`provider_switch_ok`): never to or from one whose
 * session its machine keeps (IAM Identity Center, a Microsoft account), nor one whose program signs itself in with a
 * pasted code, nor between a program's own browser sign-in and a key the profile keeps (Fly.io, GitLab: `keptApart`).
 */
export function providerSwitchForbidden(from: KeepsSession | undefined, to: KeepsSession | undefined): boolean {
  if (from?.id === to?.id) return false;
  return [from, to].some((w) => !!w?.aws_sso || !!w?.azure_device_code || pastesCode(w)) || keptApart(from, to);
}

/**
 * Whether a move to another way in was refused for good, in the hub's own words: by that rule (a newer hub may hold more
 * ways to it), or as the profile has files of its own written for the way it has (`seeded_profile_update_ok`).
 */
export const isProviderSwitchRefusal = (reason: string): boolean => reason.includes("keeps the way it signs in") || reason.includes("Add a new profile to switch providers");

/** What a mend came to: how the profile is written now, what went wrong, and its id ("" where it was removed and none was added). */
export interface Mended {
  written: Written;
  refused: Refused;
  profile: string;
}

/**
 * What is typed that a way in asks for: its fields, and their ports. The sheet keeps what was typed for every way, and
 * the hub refuses a profile a value of another's ("access_key_id is not a field of this way in").
 */
export function valuesFor(way: RawWay, values: Readonly<Record<string, string>>): Record<string, string> {
  const asks = new Set((way.fields ?? []).flatMap((f) => (f.port ? [f.name, f.port.name] : [f.name])));
  return Object.fromEntries(Object.entries(values).filter(([name]) => asks.has(name)));
}

/**
 * What is typed, as the sheet sends it, to the profile and to a sign-in the hub runs alike: nothing left empty, and of a
 * new profile with several ways in only what the chosen one asks for (a form drawn once leaves its defaults behind it).
 */
export function valuesSent(x: { ways: readonly unknown[] | null; again: unknown; way: RawWay }, values: Readonly<Record<string, string>>): Record<string, string> {
  const typed = Object.fromEntries(Object.entries(values).filter(([, v]) => v !== ""));
  return x.ways && !x.again ? valuesFor(x.way, typed) : typed;
}

/** Whether a removal was refused because `profile` is gone already: one before it went through, its answer lost. */
export const goneAlready = (reason: string, profile: string): boolean => reason.includes(profile) && /does not exist|not found/i.test(reason);

/**
 * Whether this try is for another account than the one a profile this sheet made was written for, where the integration
 * keeps files of its own for each profile (`account_fields`): another way in, or another value that names the account.
 * The hub never changes those in place, so such a profile goes and a new one is made. A value it did not have yet, and an
 * address with or without the slash at its end, are no other account.
 */
export function swapsAccount(accountFields: Readonly<Record<string, readonly string[]>> | undefined, was: Pick<Written, "way" | "fields">, now: Pick<Written, "way" | "fields">): boolean {
  if (!accountFields) return false;
  if (was.way && now.way !== was.way) return true;
  const said = (v: string | undefined): string => (v ?? "").trim().replace(/\/+$/, "");
  return (accountFields[was.way] ?? []).some((k) => said(was.fields[k]) !== "" && said(was.fields[k]) !== said(now.fields[k]));
}

/**
 * Brings a profile this sheet made to what this try signs in with: the way and the level chosen and what is typed now.
 * `was` is what it was last written as; what it is written as now is given back beside what went wrong. Another way chosen
 * since: its secrets go first, while they are still ones its way keeps, then the way, its values and the name that goes
 * with it in one update. Either refused, nothing after it is sent and `was` stands, so the next try starts over from there.
 * A level lowered between tries is written before this try signs in: never one the sheet shows and the profile is over.
 *
 * With `remove` and `add`, what the hub never changes in place is a new profile instead: at once where `recreate` says so
 * (`providerSwitchForbidden`, `swapsAccount`), else once a move is refused for it (`isProviderSwitchRefusal`). Any other
 * refusal keeps the profile, as before.
 */
export async function mendMade(d: ProfileWrites & Partial<ProfileRemakes>, profile: string, was: Written, now: Written, o: { recreate?: boolean } = {}): Promise<Mended> {
  if (now.way === was.way && (now.level ?? was.level) === was.level && sameValues(now.fields, was.fields)) return { written: was, refused: null, profile };
  const mending = mend(d, profile, was, now, o.recreate ?? false);
  return d.track ? d.track(mending) : mending;
}

async function mend(d: ProfileWrites & Partial<ProfileRemakes>, profile: string, was: Written, now: Written, recreate: boolean): Promise<Mended> {
  const moved = now.way !== was.way;
  const { remove, add } = d;
  const remake = remove && add ? () => makeAgain({ remove, add }, profile, was, now) : undefined;
  if (recreate && remake) return remake();
  if (moved) {
    const gone = await d.forget(profile);
    if (!gone.ok) return { written: was, refused: { reason: gone.reason }, profile };
  }
  const named = moved && now.name !== was.name;
  const typed = moved || !sameValues(now.fields, was.fields);
  const level = now.level !== was.level ? now.level : undefined;
  const a = await d.update({ profile, ...(named ? { name: now.name } : {}), ...(moved && now.way ? { provider: now.way } : {}), ...(level ? { capability_tier: level } : {}), ...(typed ? { fields: now.fields } : {}) });
  if (a.ok) return { written: { ...now, name: named ? now.name : was.name }, refused: null, profile };
  if (moved && remake && isProviderSwitchRefusal(a.reason)) return remake();
  return { written: was, refused: { reason: a.reason }, profile };
}

/** Removes the profile, then adds one as `now`. Not removed, nothing is added: it is still the sheet's, as `was`. */
async function makeAgain(d: Pick<ProfileRemakes, "remove" | "add">, profile: string, was: Written, now: Written): Promise<Mended> {
  const gone = await d.remove(profile);
  if (!gone.ok) return { written: was, refused: { reason: gone.reason }, profile };
  const a = await d.add(now);
  return a.ok ? { written: now, refused: null, profile: a.output.id } : { written: was, refused: { reason: a.reason }, profile: "" };
}

/**
 * Writes what a profile signed in again is given now, where there is anything to write. Refused, the sign-in ends there:
 * no secret of it is touched, so a profile that works goes on working. `provider`: the way in of a profile from before its
 * ways were given, which has none yet.
 */
export async function writeAgain(d: Pick<ProfileWrites, "update">, profile: string, w: { fields?: Record<string, string>; provider?: string; account?: string }): Promise<Refused> {
  if (!w.fields && !w.account) return null;
  const a = await d.update({ profile, ...(w.provider ? { provider: w.provider } : {}), ...(w.fields ? { fields: w.fields } : {}), ...(w.account ? { account_label: w.account } : {}) });
  return a.ok ? null : { reason: a.reason };
}
