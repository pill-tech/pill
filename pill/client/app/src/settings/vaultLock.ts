// The Vault password as this screen has it (VP-2; wiki `security/vault-password-unlock`): whether one is on, and this
// screen's own unlock of Settings' Vault.
//
// The unlock is a token the hub gave this screen (`settings_token`), a password in all but name while it lasts: held in
// this module's memory alone, never stored, logged, drawn or put in the address, and gone with a reload. It ends at Lock,
// after 15 minutes with nothing read or changed, when the hub says it has ended, and with the hub. Every read and change
// of the vault goes through here (`vaultRead`, `vaultSend`), so each carries it, and each its owner made keeps it open:
// a read the app makes by itself (`passive`: a source synced, a line that came back) does not. The 15 minutes are the
// clock's, a computer asleep or a page set aside counted in.
//
// While the vault is shut (`vaultShut`) nothing of it is drawn: not its entries, not what the workspace's row still says
// of it (who may use what, the managers it syncs from).
//
// All of it stands behind the hub's own word (`feat:vault_password`): a hub that does not say it has no such lock, and
// nothing here changes what is sent to it.

import { createEffect, createSignal, untrack } from "solid-js";
import type { Row } from "@pill/sync";
import { hasFeature } from "../features";
import { read, send, status } from "../sync";
import { onHubSwitch } from "../shell/hubSwitch";
import { plainWords } from "../shell/refusals";
import { vaultLockedBy, vaultLockOn } from "../asks/vaultLocked";
import type { Proof } from "../secret-form/VaultPassword";
import { vaultRefusal } from "../secret-form/vaultWords";

export { vaultLockOn };

/** The hub offers a Vault password: Settings draws where it is set. */
export const vaultPasswordOffered = (): boolean => hasFeature("vault_password");

/** The workspace row's word of the lock: off unless it says on, and links on a channel allowed unless it says not. */
export function vaultLockOf(workspace: Row | Record<string, unknown> | null | undefined): { enabled: boolean; channels_may_unlock: boolean } {
  const v = (workspace?.vault_lock ?? {}) as { enabled?: unknown; channels_may_unlock?: unknown };
  return { enabled: v.enabled === true, channels_may_unlock: v.channels_may_unlock !== false };
}

/**
 * Tells the app whether the lock is on, from the workspace's row (`model.ts`, once). A row kept on the device is
 * believed before the hub's first welcome, so what was locked is never drawn open while the app waits for it.
 */
export function vaultLockFrom(workspace: () => Row | undefined): void {
  vaultLockedBy(() => vaultLockOf(workspace()).enabled && (status()?.features == null || vaultPasswordOffered()));
  createEffect(vaultLockOn, (on, was) => {
    if (on === was) return;
    // The row says it itself now, whatever a read said before it.
    setSaidShut(false);
    // Turned off: nothing to unlock. What was read stands.
    if (!on) return drop();
    // Turned on from another screen: what was read here before it was goes.
    if (!held && !changer) hold("");
  });
}

// ---- This screen's unlock ----

/** How long an unlock lasts with nothing read or changed (`VAULT_SETTINGS_IDLE_MS`). */
export const IDLE_MS = 15 * 60_000;

const [token, setToken] = createSignal("", { ownedWrite: true });
// Said by a read, before the workspace's row is in: the vault is locked all the same.
const [saidShut, setSaidShut] = createSignal(false, { ownedWrite: true });
// The password being set from this screen: the row may say it is on before the hub's answer brings this screen's unlock.
const [setting, setSetting] = createSignal(false, { ownedWrite: true });
// Whose change that is: each attempt lets go of its own alone, so one given up on never ends the next one's.
let changer: symbol | null = null;
// The token beside its signal: a new value is read back from a signal only once its update has run.
let held = "";
let idle: ReturnType<typeof setTimeout> | undefined;
// When the unlock ends by the clock: a timer stands still while the computer sleeps or the page is set aside.
let expiresAt = 0;
// Looked at beside that timer while an unlock lasts, for a wake that tells the page nothing (`lapseVault`).
const LAPSE_CHECK_MS = 30_000;
let watch: ReturnType<typeof setInterval> | undefined;
// Counted up as an unlock ends (Lock, time, the hub's word, another hub), and as the hub changes. What waits for an answer
// reads them first: an answer from before is never taken as this one's, nor is anything typed for one hub sent to the next.
let gen = 0;
let hubs = 0;
const closings = new Set<() => void>();

const lapsed = (): boolean => !!held && Date.now() >= expiresAt;

/** Whether the vault is shut on this screen: nothing of it is drawn. */
export const vaultShut = (): boolean => (vaultLockOn() || saidShut()) && (!token() || lapsed()) && !setting();

/** Runs `fn` each time this screen's unlock ends: what was read with it is let go. */
export const onVaultShut = (fn: () => void): void => void closings.add(fn);

function hold(next: string): void {
  held = next;
  setToken(next);
  clearTimeout(idle);
  clearInterval(watch);
  if (next) {
    setSaidShut(false);
    arm();
    watch = setInterval(lapseVault, LAPSE_CHECK_MS);
    // Where it is a node test's, it keeps no process alive.
    (watch as { unref?: () => void }).unref?.();
  } else {
    gen++;
    for (const fn of closings) fn();
  }
}
/** Its time starts (over). */
function arm(): void {
  clearTimeout(idle);
  expiresAt = Date.now() + IDLE_MS;
  idle = setTimeout(lockVault, IDLE_MS);
}
/** Lets the token go, and nothing that was read with it. */
function drop(): void {
  held = "";
  setToken("");
  clearTimeout(idle);
  clearInterval(watch);
}
/** It was used: its time starts over, as the hub's does. */
function used(by: string): void {
  if (!by || by !== held) return;
  if (lapsed()) return lockVault();
  arm();
}
/**
 * The hub said the unlock `by` has ended. One given since, while that answer was on its way, stands; and while the
 * password is being changed from here, which ends it, the change brings its own.
 */
function ended(by: string): void {
  if (by !== held || changer) return;
  if (held) hold("");
  if (!untrack(vaultLockOn)) setSaidShut(true);
}
onHubSwitch(() => {
  hubs++;
  setSaidShut(false);
  changer = null;
  setSetting(false);
  hold("");
});

/** Locks Settings' Vault: shut here at once, and at the hub. */
export function lockVault(): void {
  const by = held;
  // One on its way is not to open it after this.
  gen++;
  if (!by) return;
  changer = null;
  setSetting(false);
  hold("");
  giveBack(by);
}
/** Ends an unlock at the hub. The line down, nothing is sent now or later: the hub ends it by itself. */
function giveBack(by: string): void {
  if (by && untrack(status)?.line === "open") void send("vault.settings_lock", { settings_token: by }).answer.catch(() => {});
}
/** Locks it where its time ran out by the clock and no timer has said so yet. */
export function lapseVault(): void {
  if (lapsed()) lockVault();
}
// Awake again, or looked at again: before anything is drawn from it or read with it.
globalThis.document?.addEventListener?.("visibilitychange", lapseVault);
for (const back of ["pageshow", "focus"]) globalThis.window?.addEventListener?.(back, lapseVault);

const SHUT = /vault is locked: unlock it/i;
// Only a hub that offers the lock ever gives one: with none held, what is sent is as it always was.
const withToken = (args: Record<string, unknown>): Record<string, unknown> => (held ? { ...args, settings_token: held } : args);

/** `send`, for a change to the vault: with this screen's unlock, kept open by it, and shut where the hub says it ended. */
export function vaultSend(name: string, args: Record<string, unknown>): ReturnType<typeof send> {
  lapseVault();
  const by = held;
  const h = hubs;
  const going = send(name, withToken(args));
  going.answer.then(
    (a) => {
      if (h !== hubs) return;
      if (a.ok) used(by);
      else if (SHUT.test(String((a as { reason?: unknown }).reason ?? ""))) ended(by);
    },
    () => {},
  );
  return going;
}

/**
 * What the vault holds (`secrets.list`), read with this screen's unlock: `shut` when the hub keeps it locked. `passive`: a
 * read nobody asked for, which leaves the unlock's time as it was.
 */
export async function vaultRead(opts: { passive?: boolean } = {}): Promise<{ shut: boolean; answer: unknown }> {
  // Its time over already: it is ended, and nothing is asked.
  if (lapsed()) return lockVault(), { shut: true, answer: null };
  const by = held;
  const g = gen;
  const h = hubs;
  const answer = await read("secrets.list", withToken({}));
  // Another hub's by now: nothing of it is this one's, nor says whether this one's is shut.
  if (h !== hubs) return { shut: true, answer: null };
  lapseVault();
  if ((answer as { vault_locked?: unknown } | null)?.vault_locked === true) {
    // Unlocked (again) while it was on its way: asked with the unlock there is now.
    if (held && by !== held) return vaultRead(opts);
    ended(by);
    return { shut: true, answer: null };
  }
  if (g === gen) setSaidShut(false);
  if (!opts.passive) used(by);
  // Locked while it was on its way: what it brings is let go, as what was read before it was.
  return g !== gen && !held ? { shut: true, answer: null } : { shut: false, answer };
}

const WAS_SHUT = "the vault was shut meanwhile";

/**
 * A read about one item of the vault (`secret.history`), with this screen's unlock: kept open by it, and shut where the
 * hub says it ended. It fails as `read` does. `passive` as for `vaultRead`.
 */
export async function vaultReadOne(name: string, args: Record<string, unknown>, opts: { passive?: boolean } = {}): Promise<unknown> {
  // Its time over already: it is ended, and nothing is asked.
  if (lapsed()) {
    lockVault();
    throw new Error(WAS_SHUT);
  }
  const by = held;
  const g = gen;
  const h = hubs;
  try {
    const answer = await read(name, withToken(args));
    lapseVault();
    // Another hub's by now, or locked while it was on its way: what it brings is let go.
    if (h !== hubs || (g !== gen && !held)) throw new Error(WAS_SHUT);
    if (!opts.passive) used(by);
    return answer;
  } catch (e) {
    if (h === hubs && SHUT.test(e instanceof Error ? e.message : String(e))) ended(by);
    throw e;
  }
}

// ---- The password's own commands ----

export type Did<T = object> = ({ ok: true } & T) | { ok: false; why: string; wrong: boolean };

const NOT_REACHED = "Not sent. Enter it again";

async function ask<T extends object>(name: string, args: Record<string, unknown>, fallback: string, took: (out: Record<string, unknown>) => T): Promise<Did<T>> {
  try {
    const a = await send(name, args).answer;
    if (a.ok) return { ok: true, ...took(((a as { output?: unknown }).output ?? {}) as Record<string, unknown>) };
    const reason = (a as { reason?: unknown }).reason;
    const no = vaultRefusal(reason);
    return { ok: false, why: no.words || plainWords(reason, fallback) || fallback, wrong: no.why === "wrong" };
  } catch {
    return { ok: false, why: NOT_REACHED, wrong: false };
  }
}
const text = (v: unknown): string => (typeof v === "string" ? v : "");
/** The hub it was asked of is not this screen's any more: nothing of its answer is taken, and nothing is said of it. */
const GONE = { ok: false, why: "", wrong: false } as const;

/** Unlocks Settings' Vault on this screen. `stop`: given up on; an unlock that still comes is given back. */
export async function unlockVault(proof: Proof, stop?: AbortSignal): Promise<Did> {
  const g = gen;
  const h = hubs;
  const did = await ask("vault.settings_unlock", { ...proof }, "Not unlocked", (out) => ({ token: text(out.settings_token) }));
  if (h !== hubs) return GONE;
  if (!did.ok) return did;
  // Locked while it was on its way, or given up on: it stays locked, here and at the hub.
  const late = g !== gen || !!stop?.aborted;
  if (late) giveBack(did.token);
  if (late || !did.token) return { ok: false, why: "Not unlocked", wrong: false };
  hold(did.token);
  return { ok: true };
}

/**
 * Runs a change of the password itself: a vault open as it starts stays drawn till its answer brings this screen's new
 * unlock. One that is shut stays shut, what the workspace's row says of it with it. Given up on (`stop`), it holds the
 * vault open no longer, whenever its answer comes.
 */
async function changing<T>(run: () => Promise<T>, stop?: AbortSignal): Promise<T> {
  const mine = Symbol();
  const release = () => {
    if (changer !== mine) return;
    changer = null;
    setSetting(false);
    // Locked meanwhile, with no unlock of this screen's: what was read before it was goes.
    if (!held && untrack(vaultLockOn)) hold("");
  };
  if (!untrack(vaultShut)) {
    changer = mine;
    setSetting(true);
  }
  stop?.addEventListener("abort", release, { once: true });
  try {
    return await run();
  } finally {
    stop?.removeEventListener("abort", release);
    release();
  }
}

/**
 * Sets the Vault password; gives the recovery key, which the hub tells this once. This screen stays unlocked; locked
 * while the answer was on its way, it stays locked, and the key is told all the same: nobody else has it. Given up on
 * (`stop`) with the answer on its way, the hub may set it still: its unlock is given back.
 */
export const setVaultPassword = (password: string, stop?: AbortSignal): Promise<Did<{ recoveryKey: string }>> =>
  changing(async () => {
    const g = gen;
    const h = hubs;
    const did = await ask("vault.password_enable", { password }, "Not set", (out) => ({ recoveryKey: text(out.recovery_key), token: text(out.settings_token) }));
    if (h !== hubs) return GONE;
    if (!did.ok) return did;
    if (g === gen && !stop?.aborted) hold(did.token);
    else giveBack(did.token);
    return { ok: true, recoveryKey: did.recoveryKey };
  }, stop);

/**
 * Changes the Vault password; with `rotate`, gives the new recovery key. The hub ends every unlock with it, so this
 * screen's is taken again with the new password at once; where that fails the vault is shut, and is unlocked anew. Locked
 * meanwhile, it is not taken again (a new recovery key is told all the same); and on another hub by then, the new password
 * is not sent there. Nor is it once the change is given up on (`stop`): the hub may have made it, and this screen's old
 * unlock ended with it.
 */
export const changeVaultPassword = (current: Proof, next: string, rotate: boolean, stop?: AbortSignal): Promise<Did<{ recoveryKey: string }>> =>
  changing(async () => {
    const by = "password" in current ? { current_password: current.password } : { recovery_key: current.recovery_key };
    const g = gen;
    const h = hubs;
    const was = held;
    const did = await ask("vault.password_change", { ...by, new_password: next, rotate_recovery_key: rotate }, "Not changed", (out) => ({ recoveryKey: text(out.recovery_key) }));
    if (h !== hubs) return GONE;
    if (!did.ok || g !== gen) return did;
    const again = stop?.aborted ? null : await unlockVault({ password: next }, stop);
    if (h !== hubs) return GONE;
    // Given up on, only what this one ended is let go: never what a later try holds.
    if (stop?.aborted) ended(was);
    else if (!again?.ok) hold("");
    return did;
  }, stop);

/** Turns the Vault password off: every item is as it was before one was set. */
export const turnOffVaultPassword = (proof: Proof): Promise<Did> => ask("vault.password_disable", { ...proof }, "Not turned off", () => ({}));

/** Whether a link on a channel may unlock an item. */
export async function allowChannelUnlock(on: boolean): Promise<true | string> {
  try {
    const a = await vaultSend("vault.password_set_options", { channels_may_unlock: on }).answer;
    return a.ok ? true : plainWords((a as { reason?: unknown }).reason, "Not saved") || "Not saved";
  } catch {
    return "Not saved";
  }
}

/** One ask's part answered with the password (`vault.unlock_for_ask`), or said no to: unlocked for its thread, once. */
export async function unlockForAsk(ask_: string, part: string, how: Proof | { deny: true }, rev: { expect_rev?: number }): Promise<Did & { changed?: boolean }> {
  const fallback = "deny" in how ? "Not sent" : "Not unlocked";
  try {
    const a = await send("vault.unlock_for_ask", { ask: ask_, part, ...how, ...rev }).answer;
    if (a.ok) return { ok: true };
    const reason = (a as { reason?: unknown }).reason;
    const no = vaultRefusal(reason);
    return { ok: false, why: no.words || plainWords(reason, fallback) || fallback, wrong: no.why === "wrong", changed: no.why === "changed" };
  } catch {
    return { ok: false, why: "deny" in how ? "Not sent" : NOT_REACHED, wrong: false };
  }
}
