// Dark, Light or the system's: chosen in Settings, kept on this device (Dark until one is chosen, as before). The page's own address can still ask for
// one (`?mode=paper` is Light, `?mode=ink` Dark), as the tests and shared links do; the CSS reads `data-mode`.

import { createSignal } from "solid-js";
import { getPlatform, isConnectOnly } from "./platform";
import { type Mode, type Theme, resolveMode, shownThemeFor } from "./themeChoice";
import { syncDesktopWindowTheme } from "./shell/popoutDesktop";

export type { Mode, Theme };

const KEY = "pill.theme";
export const THEMES: ReadonlyArray<readonly [Theme, string]> = [
  ["dark", "Dark"],
  ["light", "Light"],
  ["system", "System"],
];

const held = (): Theme => {
  try {
    const v = localStorage.getItem(KEY);
    return v === "dark" || v === "light" || v === "system" ? v : "dark";
  } catch {
    return "dark";
  }
};
const asked = (): Mode | null => {
  const m = new URLSearchParams(location.search).get("mode");
  return m === "paper" ? "paper" : m === "ink" ? "ink" : null;
};
const light = window.matchMedia("(prefers-color-scheme: light)");
const deviceMode = (): Mode => (light.matches ? "paper" : "ink");
// What the device asks for, as a signal: a picker's System reads true when the device flips under an address's `?mode=`.
const [systemMode, setSystemMode] = createSignal<Mode>(deviceMode(), { ownedWrite: true });
/** Reads the device's scheme into `systemMode` again, wherever it is read: WebKit may change it with no `change` (below). */
const syncDeviceMode = () => setSystemMode(deviceMode());
const resolve = (t: Theme): Mode => resolveMode(t, deviceMode());

const [theme, setThemeNow] = createSignal<Theme>(held(), { ownedWrite: true });
const [mode, setModeNow] = createSignal<Mode>(asked() ?? resolve(held()), { ownedWrite: true });
export { mode, theme };

/** The choice that names what the page shows, for a Theme picker (Settings' Appearance, onboarding's Theme): see `shownThemeFor`. */
export const shownTheme = (): Theme => shownThemeFor(theme(), mode(), systemMode());

// The theme and mode last set, read back at once: a signal shows a new value only once Solid flushes its writes.
let chosen: Theme = held();
let shown: Mode = mode();

/** Whether the page follows the device's own Light or Dark: System chosen, and no mode asked for in the address. */
const followsSystem = () => chosen === "system" && !asked();

/**
 * The iOS / Android app's own chrome (status bar, window behind the page) follows the page's mode; nothing elsewhere.
 * Following the device, iOS stops pinning its style, so the page reads the device's scheme again: once it has, the
 * mode is resolved again, as WebKit may not say so with a `change`.
 */
function syncNative(m: Mode) {
  if (!isConnectOnly()) return;
  const follows = followsSystem();
  void getPlatform()
    .appearance?.setMode(m, follows, ...(grounds ? [grounds[m]] : []))
    .then(() => {
      // iOS unpinning its style may change the device's scheme with no `change`: a picker's System reads it either way.
      syncDeviceMode();
      if (!follows || !followsSystem()) return;
      const next = resolve("system");
      if (next !== shown) apply(next);
    });
}

/** The browser's chrome over the page (a PWA's title bar, a phone browser's address bar): the page's own ground. */
export const THEME_COLOR: Readonly<Record<Mode, string>> = { ink: "#121311", paper: "#f4f4f1" };

/** A palette's grounds where one is chosen over Pill Default (`appearance/store.ts`); null, the two above. */
let grounds: Readonly<Record<Mode, string>> | null = null;
/** The page's ground in `m`: what the chrome around it is drawn in. */
export const groundOf = (m: Mode): string => (grounds ?? THEME_COLOR)[m];

/** Takes a palette's grounds, or null for Pill Default's: the title bar and the native window follow at once. */
export function setGrounds(next: Readonly<Record<Mode, string>> | null): void {
  if (next?.ink === grounds?.ink && next?.paper === grounds?.paper) return;
  grounds = next;
  syncThemeColor(shown);
  syncNative(shown);
}

/** Called before the page takes on another mode: `main.tsx` has every transition held for that frame. */
let beforeMode: () => void = () => {};
export const onBeforeMode = (f: () => void): void => void (beforeMode = f);

/** Sets the page's `theme-color` to the mode's ground, everywhere (index.html ships Dark's, the mode until one is chosen). */
export function syncThemeColor(m: Mode, doc: Document = document): void {
  if (typeof doc.querySelectorAll !== "function") return;
  const metas = [...doc.querySelectorAll<HTMLMetaElement>('meta[name="theme-color"]')];
  if (!metas.length && doc.head) {
    const meta = doc.createElement("meta");
    meta.name = "theme-color";
    doc.head.append(meta);
    metas.push(meta);
  }
  const ground = groundOf(m);
  for (const meta of metas) if (meta.content !== ground) meta.content = ground;
}

function apply(m: Mode) {
  syncDeviceMode();
  if (m !== shown) beforeMode();
  shown = m;
  setModeNow(m);
  document.documentElement.dataset.mode = m;
  syncThemeColor(m);
  syncNative(m);
}

/** The theme taken on in this page: from a choice made here, or in another window of the app (`storage`). */
function take(t: Theme): void {
  chosen = t;
  setThemeNow(t);
  apply(resolve(t));
}

/** Sets the theme on this device, at once (over what the address asked for). */
export function setTheme(t: Theme): void {
  try {
    localStorage.setItem(KEY, t);
  } catch {
    // Private mode: it holds for this page only.
  }
  take(t);
  // The desktop app's windows (the main one and every pop-out) take it in their own title bars too.
  syncDesktopWindowTheme(t);
}

// Another window of the app (a pop-out, another tab) chose a theme: this one follows at once. `storage` is told only to
// the other windows of the origin, never to the one that wrote it. (A page with no window events, a unit test's
// stand-in, has no other window to follow.)
if (typeof window.addEventListener === "function") {
  window.addEventListener("storage", (e) => {
    if (e.key !== KEY || e.storageArea !== localStorage) return;
    const v = e.newValue;
    take(v === "light" || v === "system" || v === "dark" ? v : "dark");
  });
}

light.addEventListener("change", () => {
  syncDeviceMode();
  if (followsSystem()) apply(resolve("system"));
});
document.documentElement.dataset.mode = shown;
syncThemeColor(shown);
syncNative(shown);
syncDesktopWindowTheme(chosen);
