// Themes being made or changed, kept on this device as they are edited so leaving loses nothing. An edit writes here
// alone: a drag over a color picker tells the hub nothing, and only Save does (`settings/appearance/acts.ts`).
//
// Every window of the app keeps the same ones. An edit changes its own theme's alone, over what storage holds by then,
// and what another window writes is followed. A key comes from an address or from storage, so it is never looked up on
// an object that has names of its own (`constructor`), and one that could be no theme's is no draft's.

import { createSignal } from "solid-js";
import type { ThemeDraft } from "./importExport";
import { DRAFTS_KEY, cleanTheme } from "./prefs";

/** The draft of a theme not saved yet; any other is the id of the theme it changes. An id is never this: it has no `+`. */
export const NEW = "+new";

/** Whether a theme may have this id: what the hub takes (`uiPrefs.ts`). */
export const isThemeId = (id: string): boolean => /^[a-z0-9_-]{1,32}$/.test(id);
const isKey = (key: string): boolean => key === NEW || isThemeId(key);

type Drafts = Readonly<Record<string, ThemeDraft>>;
const none = (): Record<string, ThemeDraft> => Object.create(null) as Record<string, ThemeDraft>;

/** Drafts as storage has them, read as untrusted. */
function readDrafts(text: string | null): Drafts {
  const out = none();
  try {
    const v: unknown = JSON.parse(text ?? "null");
    if (typeof v !== "object" || v === null || Array.isArray(v)) return out;
    for (const [key, d] of Object.entries(v)) {
      if (!isKey(key) || typeof d !== "object" || d === null || Array.isArray(d)) continue;
      const t = cleanTheme({ ...(d as object), id: "draft" });
      if (t) out[key] = { name: t.name, ...(t.base ? { base: t.base } : {}), dark: t.dark, light: t.light };
    }
  } catch {
    // Not what this app writes: no drafts.
  }
  return out;
}

/** What storage held as `now` was last read from it or written to it. */
let seen: string | null = null;
let now: Drafts = none();
/** Takes what another window has written since. A storage that refuses to be read holds for this page only. */
function catchUp(): boolean {
  let text: string | null;
  try {
    text = localStorage.getItem(DRAFTS_KEY);
  } catch {
    return false;
  }
  if (text === seen) return false;
  seen = text;
  now = readDrafts(text);
  return true;
}
catchUp();
const [drafts, setDrafts] = createSignal<Drafts>(now, { ownedWrite: true });

const at = (all: Drafts, key: string): ThemeDraft | null => (Object.hasOwn(all, key) ? all[key]! : null);
export const draftOf = (key: string): ThemeDraft | null => at(drafts(), key);
/** The draft as it is now, read at once (a signal shows a write only once Solid has flushed it). */
export const draftNow = (key: string): ThemeDraft | null => at(now, key);

export function putDraft(key: string, draft: ThemeDraft | null): void {
  if (!isKey(key)) return;
  catchUp();
  const next = none();
  for (const [k, d] of Object.entries(now)) if (k !== key) next[k] = d;
  if (draft) next[key] = draft;
  now = next;
  setDrafts(now);
  const text = Object.keys(now).length ? JSON.stringify(now) : null;
  try {
    if (text === null) localStorage.removeItem(DRAFTS_KEY);
    else localStorage.setItem(DRAFTS_KEY, text);
    seen = text;
  } catch {
    // For this page only.
  }
}

let wipes = 0;
/** How often every draft was let go of (`clearDrafts`): what was taken out before the last one is not to be put back. */
export const draftsWiped = (): number => wipes;
/** Every draft gone, here and in storage: they were the member's who signed out. */
export function clearDrafts(): void {
  wipes++;
  now = none();
  setDrafts(now);
  seen = null;
  try {
    localStorage.removeItem(DRAFTS_KEY);
  } catch {
    // For this page only.
  }
}

// Told of the app's other windows' writes alone, never of this one's.
if (typeof window !== "undefined" && typeof window.addEventListener === "function")
  window.addEventListener("storage", (e) => {
    if ((e.key === DRAFTS_KEY || e.key === null) && catchUp()) setDrafts(now);
  });
