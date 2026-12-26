// What Appearance's screens do: each change drawn at once and sent once, a refusal said in the usual toast, and what
// takes something away put back by Undo. A choice made while the hub is away is sent when it is back, so no control
// waits on its answer.

import { createSignal, untrack } from "solid-js";
import { copyName, themeId } from "../../appearance/importExport";
import type { ThemeDraft } from "../../appearance/importExport";
import { DEVICE_DEFAULTS } from "../../appearance/device";
import { NEW, draftNow, draftsWiped, putDraft } from "../../appearance/drafts";
import { THEMES_MOST } from "../../appearance/prefs";
import { appearanceOffered, changeAppearance, changeDevice, device, synced } from "../../appearance/store";
import type { AppearancePatch, AppearancePrefs, CustomTheme, DevicePrefs } from "../../appearance/types";
import { dismissToast, isToastOpen, toast, updateToast } from "../../kit/Toast";
import { keepFontPct, keptFontPct } from "../../terminal/theme";
import { setTheme, theme } from "../../theme";
import type { Theme } from "../../theme";

const [terminal, setTerminal] = createSignal<number | null>(keptFontPct(), { ownedWrite: true });
/** The Terminal's own zoom, percent, while it has one: it is kept outside the choices (`terminal/theme.ts`). */
export const terminalSize = terminal;
/** Read again: the Terminal may have been zoomed since. */
export const readTerminal = (): void => void setTerminal(keptFontPct());
function keepTerminal(pct: number | null, code = 100): void {
  keepFontPct(pct, code);
  readTerminal();
}
export const matchCode = (): void => keepTerminal(null);

const refused = (): void => void toast({ text: "Not saved", tone: "fault" });
const full = (): void => void toast({ text: `${THEMES_MOST} of ${THEMES_MOST} themes`, tone: "fault" });

/** Whether a synced choice can be made now: the hub has said it keeps them. Until then their controls are off. */
export const syncedLive = (): boolean => appearanceOffered() === true;

/** Changes synced choices; false when they are not taken: refused, and then said in a toast, or let go of with their hub. */
export function choose(patch: AppearancePatch): Promise<boolean> {
  // Turned off between the press and here (its hub gone, or one that keeps none): said, never passed over.
  if (!untrack(syncedLive)) return refused(), Promise.resolve(false);
  return changeAppearance(patch).catch(() => (refused(), false));
}
/** What a toast says was done, taken back when it was not: "Not saved" never stands beside it. */
const unless = (done: Promise<boolean>, said: string): void => void done.then((ok) => ok || dismissToast(said));

export const themesNow = (): CustomTheme[] => untrack(synced).custom_themes ?? [];
export const themesFull = (): boolean => (synced().custom_themes?.length ?? 0) >= THEMES_MOST;
const refOf = (id: string): string => `custom:${id}`;
const plain = ({ id: _, ...t }: CustomTheme): ThemeDraft => t;

const undo = (run: () => void) => ({ label: "Undo", undo: true, run });

/** A name none of the member's themes has: as it is, else as a copy's. */
const freeName = (name: string, taken: readonly string[]): string => (taken.includes(name) ? copyName(name, taken) : name);

/** Adds a theme, first in the list. `use`: the page takes it on. Its id, or null when there is no room. */
export function addTheme(t: ThemeDraft, use: boolean): { id: string; done: Promise<boolean> } | null {
  const had = themesNow();
  if (had.length >= THEMES_MOST) return null;
  const name = freeName(t.name, had.map((x) => x.name));
  const id = themeId(name, had.map((x) => x.id));
  return { id, done: choose({ custom_themes: [{ id, ...t, name }, ...had], ...(use ? { theme: refOf(id) } : {}) }) };
}

/**
 * Saves the builder's theme: a new one (`key` is `NEW`) added and taken on, one of the list written over. Its draft goes
 * with it, and comes back if it is not taken. False when it is not even sent: the reason is said, the draft stays, and so
 * does the page.
 */
export function saveTheme(key: string, t: ThemeDraft): boolean {
  if (!untrack(syncedLive)) return refused(), false;
  let done: Promise<boolean>;
  if (key === NEW) {
    const added = addTheme(t, true);
    if (!added) return full(), false;
    done = added.done;
  } else {
    const had = themesNow();
    const next: CustomTheme = { id: key, ...t };
    // Deleted on another device while it was open here: saved as a theme again, under the id it had, while there is room.
    // Never in the place of another theme.
    const there = had.some((x) => x.id === key);
    if (!there && had.length >= THEMES_MOST) return full(), false;
    done = choose({ custom_themes: there ? had.map((x) => (x.id === key ? next : x)) : [next, ...had] });
  }
  const wiped = draftsWiped();
  putDraft(key, null);
  void done.then((ok) => {
    // Not once the member has signed out since: it was theirs.
    if (!ok && wiped === draftsWiped() && !draftNow(key)) putDraft(key, t);
  });
  return true;
}

/** Lets go of a draft, with Undo. `back`: opens the builder on it again. */
export function discardDraft(key: string, back: () => void): void {
  const was = draftNow(key);
  if (!was) return;
  putDraft(key, null);
  toast({ text: "Draft discarded", actions: [undo(() => (putDraft(key, was), back()))] });
}

/** Adds a copy of a theme as it is saved; of `open`, as the builder has it, once it was deleted elsewhere. */
export function duplicateTheme(id: string, open: ThemeDraft | null = null): void {
  const saved = themesNow().find((x) => x.id === id);
  const t = saved ? plain(saved) : open;
  if (!t) return;
  addTheme({ ...t, name: copyName(t.name, themesNow().map((x) => x.name)) }, false);
}

/** Takes a theme out of the list, with Undo; in use, Pill Default comes back. */
export function deleteTheme(id: string): void {
  if (!untrack(syncedLive)) return refused();
  const had = themesNow();
  const at = had.findIndex((x) => x.id === id);
  if (at < 0) return;
  const gone = had[at]!;
  const used = untrack(synced).theme === refOf(id);
  const draft = draftNow(id);
  const wiped = draftsWiped();
  putDraft(id, null);
  const done = choose({ custom_themes: had.filter((x) => x.id !== id), ...(used ? { theme: null } : {}) });
  void done.then((ok) => {
    if (!ok && draft && wiped === draftsWiped()) putDraft(id, draft);
  });
  const said = toast({
    text: `${gone.name} deleted`,
    actions: [
      undo(() => {
        // Into the list as it is by now, where it stood.
        const now = themesNow().filter((x) => x.id !== id);
        if (now.length >= THEMES_MOST) return full();
        if (draft) putDraft(id, draft);
        void choose({ custom_themes: [...now.slice(0, at), gone, ...now.slice(at)], ...(used && !untrack(synced).theme ? { theme: refOf(id) } : {}) });
      }),
    ],
  });
  unless(done, said);
}

// ------------------------------------------------------------------------------------------------ Reset

/** The synced half's fields a reset puts back: all but the themes the member made. */
const FIELDS = ["theme", "accent", "ui_font", "reading_font", "code_font", "code_wrap", "terminal_sync"] as const satisfies ReadonlyArray<keyof AppearancePrefs>;

export const syncedIsDefault = (p: AppearancePrefs): boolean => FIELDS.every((k) => p[k] === undefined);
/** The mode Pill comes with (`theme.ts`). */
const MODE: Theme = "dark";
export const deviceIsDefault = (d: DevicePrefs, mode: Theme, terminal: number | null): boolean =>
  mode === MODE && terminal === null && (Object.keys(DEVICE_DEFAULTS) as Array<keyof DevicePrefs>).every((k) => d[k] === DEVICE_DEFAULTS[k]);

/** Puts this device's half at its defaults; the way back. */
function clearDevice(): () => void {
  const was = { device: untrack(device), mode: untrack(theme), terminal: keptFontPct() };
  changeDevice(DEVICE_DEFAULTS);
  setTheme(MODE);
  keepTerminal(null);
  return () => {
    changeDevice(was.device);
    setTheme(was.mode);
    keepTerminal(was.terminal, was.device.codeScale ?? was.device.fontScale);
  };
}
function clearSynced(): { back: () => void; done: Promise<boolean> } {
  const was = untrack(synced);
  const done = choose(Object.fromEntries(FIELDS.map((k) => [k, null])) as AppearancePatch);
  const back = () => {
    // A theme deleted since is not named again: the hub refuses a name of none.
    const gone = was.theme?.startsWith("custom:") && !themesNow().some((t) => refOf(t.id) === was.theme);
    void choose(Object.fromEntries(FIELDS.map((k) => [k, (k === "theme" && gone ? undefined : was[k]) ?? null])) as AppearancePatch);
  };
  return { back, done };
}

export function resetDevice(): void {
  const back = clearDevice();
  toast({ text: "Reset on this device", actions: [undo(back)] });
}
export function resetSynced(): void {
  const { back, done } = clearSynced();
  unless(done, toast({ text: "Reset on all your devices", actions: [undo(back)] }));
}
/** Settings search's `Reset appearance`: both halves, one Undo; this device's alone while the hub is out of reach. */
export function resetAll(): void {
  if (!untrack(syncedLive)) return resetDevice();
  const device = clearDevice();
  const { back, done } = clearSynced();
  const said = toast({ text: "Appearance reset", actions: [undo(() => (device(), back()))] });
  void done.then((ok) => {
    // This device's half was reset all the same: that is what stays said, with its Undo. Undone already, there is nothing to say.
    if (!ok && isToastOpen(said)) updateToast(said, { text: "Reset on this device", actions: [undo(device)] });
  });
}
