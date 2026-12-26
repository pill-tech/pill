// The Appearance choices as the app holds them (wiki design/appearance-and-theming): the member's, synced by their hub,
// and this device's own. One way in for each (`changeAppearance`, `changeDevice`), one place they are drawn from (`draw`).
//
// The synced half comes through an adapter (`connectAppearance`) that knows the member's hub: what the hub keeps, how to
// change it, and whether this hub offers it at all (`hub.ts` joins the app's own). Until one is connected the choices
// are held here, on this device. So a screen reads and writes the same functions either way.
//
// `prefs` says two things apart. The member's record not here yet is `undefined`: what this device last knew stays. The
// record here is whatever it holds, and one with no choices in it (null, or {}) is every choice at its default: that is
// how a hub says a reset made on another device, as it keeps no field for it.
//
// A hub that does not offer it (older than this app) is sent nothing, and the page is at its defaults: with no screen
// to change a choice, none may stay in force. It is remembered (`OFF_KEY`), so the next start on it is at its defaults
// from its first frame, never the kept choices until the hub answers. So is a hub that does (`ON_KEY`): started with that
// hub out of reach, the choices still have their page, and this device's half can be changed there.

import { createEffect, createRoot, createSignal, untrack } from "solid-js";
import { setGrounds } from "../theme";
import { setActive, setSizesDrawn } from "./active";
import { BOOT_KEY, bootOf, drawOn, hashOf } from "./apply";
import { clearDrafts } from "./drafts";
import { DEVICE_DEFAULTS, DEVICE_KEY, cleanDevice, keptDevice, readDevice } from "./device";
import { metrics, metricsDrawn, setMetrics } from "./metrics";
import { motionChanged } from "./motion";
import { PILL, paletteFor } from "./palettes";
import { SYNCED_KEY, cleanPrefs, isDefault, patched } from "./prefs";
import type { AppearancePatch, AppearancePrefs, DevicePrefs, Palette } from "./types";

/** The member's choices as their hub keeps them. `offered` and `prefs` are read in an effect: signals, followed. */
export interface AppearanceSync {
  /** Whether this hub keeps them; null before it has said. */
  offered(): boolean | null;
  /** What it keeps. Undefined only before the member's record is here; a record with no choices in it is null or {}. */
  prefs(): unknown;
  /** Sends a change. Refused, it throws or rejects, and what was drawn at once goes back. */
  save(patch: AppearancePatch): unknown;
}

const read = (key: string): string | null => {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
};
/** Null takes the key away. A storage that refuses (private mode, full) holds for this page only. */
const keep = (key: string, value: string | null): void => {
  try {
    if (value === null) localStorage.removeItem(key);
    else if (localStorage.getItem(key) !== value) localStorage.setItem(key, value);
  } catch {
    /* for this page only */
  }
};
/** Whether a `storage` event is of the storage the choices are in: naming it throws where it is refused. */
const ofThisStorage = (e: StorageEvent): boolean => {
  try {
    return e.storageArea === localStorage;
  } catch {
    return false;
  }
};
const parsed = (text: string | null): unknown => {
  try {
    return text ? JSON.parse(text) : null;
  } catch {
    return null;
  }
};

// Both as last set, read back at once: a signal shows a new value only once Solid flushes its writes.
let deviceNow: DevicePrefs = readDevice(read(DEVICE_KEY));
let syncedNow: AppearancePrefs = cleanPrefs(parsed(read(SYNCED_KEY)));
let sync: AppearanceSync | null = null;
/** Kept while the hub this device is on is known not to offer the choices. */
export const OFF_KEY = "pill.appearance.off";
let off = read(OFF_KEY) !== null;
/** Kept while it is known to. */
export const ON_KEY = "pill.appearance.on";
/** What the hub said of it, read back at once: null before it has said. */
let on: boolean | null = null;

const [device, setDeviceNow] = createSignal<DevicePrefs>(deviceNow, { ownedWrite: true });
const [synced, setSyncedNow] = createSignal<AppearancePrefs>(syncedNow, { ownedWrite: true });
const [offered, setOffered] = createSignal<boolean | null>(null, { ownedWrite: true });
/** Whether the choices have a page: the hub offers them, or has not said yet and last did. */
const [listed, setListed] = createSignal(!off && read(ON_KEY) !== null, { ownedWrite: true });
const [prefsInForce, setPrefsInForce] = createSignal<AppearancePrefs>(off ? {} : syncedNow, { ownedWrite: true });
const [deviceInForce, setDeviceInForce] = createSignal<DevicePrefs>(off ? DEVICE_DEFAULTS : deviceNow, { ownedWrite: true });

/** This device's own choices, and the member's synced ones, as they are kept: signals, for the screen that changes them. */
export { device, synced };
/**
 * The same as the page is drawn with them now: every one at its default on a hub that does not offer them. What draws
 * itself (the Terminal, a View's frame) reads these, never the kept ones.
 */
export { deviceInForce, prefsInForce };
/** Whether the hub this screen is on keeps the member's choices: null before it has said, or with no hub joined. */
export const appearanceOffered = offered;
/**
 * Whether the choices have a page: on a hub that offers them, and on one not heard from yet that last did. This device's
 * half is changed there either way; the synced half waits for `appearanceOffered`, as nothing would be sent before.
 */
export const appearanceListed = listed;

const coarse = (): boolean => typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches;

/** A preset is its id; a member's own theme its colors too, as it may be edited in place. */
const keyOf = (p: Palette): string => (p.id.startsWith("custom:") ? `custom-${hashOf(JSON.stringify([p.style, p.dark, p.light]))}` : p.id);

/** What is in force where the hub offers none. */
const NONE: AppearancePrefs = {};

/** Draws the choices as they are now, and keeps the snapshot the next start is drawn from. */
function draw(): void {
  const prefs = off ? NONE : syncedNow;
  const at = off ? DEVICE_DEFAULTS : deviceNow;
  const palette = paletteFor(prefs);
  const drawn = { palette, prefs, device: at };
  setMetrics(at, coarse(), prefs.code_wrap === true);
  setActive({ palette, key: keyOf(palette), accent: prefs.accent ?? null, terminal: prefs.terminal_sync === false ? PILL : palette });
  if (typeof document !== "undefined" && document.documentElement) drawOn(drawn);
  setGrounds(palette.id === "pill" ? null : { ink: palette.dark.ground, paper: palette.light.ground });
  setPrefsInForce(prefs);
  setDeviceInForce(at);
  setSizesDrawn(metrics().revision);
  metricsDrawn();
  motionChanged();
  keep(BOOT_KEY, bootOf(drawn));
}

/** Changes choices of this device alone, at once, here and in every window of the app. */
export function changeDevice(patch: Partial<DevicePrefs>): void {
  deviceNow = cleanDevice({ ...deviceNow, ...patch });
  setDeviceNow(deviceNow);
  keep(DEVICE_KEY, keptDevice(deviceNow));
  draw();
}

/** Both as `cleanPrefs` writes them: the same fields in the same order. */
const same = (a: AppearancePrefs, b: AppearancePrefs): boolean => JSON.stringify(a) === JSON.stringify(b);

function takeSynced(next: AppearancePrefs): void {
  if (same(next, syncedNow)) return;
  syncedNow = next;
  setSyncedNow(next);
  keep(SYNCED_KEY, isDefault(next) ? null : JSON.stringify(next));
  draw();
}

/** What the hub last said it holds, and the changes sent since, oldest first. What is drawn is the one with the others over it. */
let hubHas: AppearancePrefs = syncedNow;
interface Change {
  patch: AppearancePatch;
  /** Taken by the hub, and waiting on one sent before it. */
  taken: boolean;
}
let going: Change[] = [];
/** How often what was on its way was let go of: a change sent before the last of them has nothing more to say. */
let drops = 0;

function takeHub(next: AppearancePrefs): void {
  hubHas = next;
  takeSynced(going.reduce((now, c) => patched(now, c.patch), next));
}

/**
 * Changes the member's synced choices: drawn at once, then sent. Refused, that change alone is taken back (what the hub
 * holds is drawn again, with any other change still on its way) and the refusal is the caller's to say. A field left out
 * stays; null puts it back to its default. A hub that does not offer them, or has not said yet that it does, is sent
 * nothing, and nothing is kept here.
 *
 * True once it is taken. False when it is not and there is nothing to say: never sent, or let go of on the way
 * (`dropUnanswered`), so what its hub answers late is no news of the hub this screen is on by then.
 */
export async function changeAppearance(patch: AppearancePatch): Promise<boolean> {
  if (sync ? on !== true : off) return false;
  if (!sync) return takeHub(patched(hubHas, patch)), true;
  const sentAt = drops;
  const mine: Change = { patch, taken: false };
  going.push(mine);
  takeHub(hubHas);
  try {
    await sync.save(patch);
    mine.taken = true;
    return sentAt === drops;
  } catch (e) {
    going = going.filter((c) => c !== mine);
    if (sentAt !== drops) return false;
    throw e;
  } finally {
    // In the order they were sent: one taken early waits for those before it, so an older change never lands over it.
    while (going[0]?.taken) hubHas = patched(hubHas, going.shift()!.patch);
    takeHub(hubHas);
  }
}

/**
 * What was sent and not answered yet is let go of: it was for the hub this screen was on, never for the next. What that
 * hub last said stays drawn until another speaks; an answer still to come changes nothing here.
 */
export function dropUnanswered(): void {
  drops++;
  going = [];
  takeHub(hubHas);
}

/** Joins the choices to the member's hub. Returns the way out, which leaves what the hub last said. */
export function connectAppearance(adapter: AppearanceSync): () => void {
  sync = adapter;
  const stop = createRoot((dispose) => {
    createEffect(
      () => [adapter.offered(), adapter.prefs()] as const,
      ([said, prefs]) => {
        on = said;
        setOffered(on);
        // Not said yet: what this device last knew stays, so a reload never flashes the defaults, nor a hub that
        // offers no choices the kept ones.
        if (on !== null && off === on) {
          off = !on;
          keep(OFF_KEY, off ? "1" : null);
          untrack(draw);
        }
        if (on !== null) {
          keep(ON_KEY, on ? "1" : null);
          setListed(on);
        }
        if (on !== true || prefs === undefined) return;
        const has = cleanPrefs(prefs);
        // The record holds what the hub took, answered or not yet: only what is not in it stands over it. A change seen
        // here is done with, so its answer, come late, is never drawn over what another device chose since.
        going = going.filter((c) => !c.taken);
        while (going[0] && same(patched(has, going[0].patch), has)) going.shift();
        untrack(() => takeHub(has));
      },
    );
    return dispose;
  });
  return () => {
    stop();
    if (sync !== adapter) return;
    sync = null;
    on = null;
    setOffered(null);
    dropUnanswered();
  };
}

/** A sign-out: the member's own choices, and themes they were still making, are not the next member's. This device's stay. */
export function forgetAppearance(): void {
  drops++;
  going = [];
  clearDrafts();
  keep(ON_KEY, null);
  takeHub({});
}

let started = false;

/** Draws the kept choices and follows the app's other windows. Once, as the app starts, before it draws. */
export function startAppearance(): void {
  if (started) return;
  started = true;
  draw();
  if (typeof window === "undefined" || typeof window.addEventListener !== "function") return;
  // `storage` is told only to the origin's other windows, never the one that wrote it: a pop-out follows the main
  // window at once, and the other way.
  window.addEventListener("storage", (e) => {
    if (!ofThisStorage(e)) return;
    if (e.key === DEVICE_KEY || e.key === null) {
      deviceNow = readDevice(read(DEVICE_KEY));
      setDeviceNow(deviceNow);
      draw();
    }
    // A window joined to its hub hears of a change from the hub itself; this is for one that is not yet.
    if ((e.key === SYNCED_KEY || e.key === null) && !sync) {
      hubHas = syncedNow = cleanPrefs(parsed(read(SYNCED_KEY)));
      setSyncedNow(syncedNow);
      draw();
    }
  });
  if (typeof matchMedia === "function") matchMedia("(pointer: coarse)").addEventListener?.("change", draw);
}
