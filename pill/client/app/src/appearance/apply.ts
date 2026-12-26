// Puts the Appearance choices on the page: attributes and three numbers on the root, one stylesheet for a palette or an
// accent (`sheet.ts`), and a snapshot of just that for `public/boot-guard.js`, which draws it before the first paint of
// the next start or of a window popped out. At every default nothing is written and nothing is kept: the page is
// design/unified.css's own.

import { DEVICE_DEFAULTS, scalesOf } from "./device";
import { SHEET_ID, lookOf, sheetCss } from "./sheet";
import type { AppearancePrefs, DevicePrefs, Palette } from "./types";

/** What the boot guard reads. `v` moves whenever what is in it is read another way. */
export const BOOT_KEY = "pill.appearance.boot";
export const BOOT_VERSION = 1;

export interface Drawn {
  palette: Palette;
  prefs: Pick<AppearancePrefs, "accent" | "ui_font" | "reading_font" | "code_font">;
  device: DevicePrefs;
}

/** A short name for a text, the same on every run (FNV-1a). */
export function hashOf(text: string): string {
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) h = Math.imul(h ^ text.charCodeAt(i), 0x01000193);
  return (h >>> 0).toString(36);
}

/** What the root says, by attribute (null: not said) and by custom property. */
export function rootOf(d: Drawn): { attrs: Record<string, string | null>; vars: Record<string, string | null> } {
  const s = scalesOf(d.device);
  const said = <T extends string>(v: T | undefined, not: T): string | null => (v === undefined || v === not ? null : v);
  const css = sheetCss(lookOf(d.palette, d.prefs.accent));
  return {
    attrs: {
      // Its value names the colors, so what watches the root for a mode (a capsule, a Pal, a diagram) sees them change too.
      "data-u-look": css ? hashOf(css) : null,
      // A theme of the member's own says only that: its id is a name of theirs.
      "data-u-theme": d.palette.id === "pill" ? null : d.palette.id.startsWith("custom:") ? "custom" : d.palette.id,
      "data-u-accent": d.prefs.accent ? "" : null,
      "data-u-font": said(d.prefs.ui_font, "instrument_sans"),
      "data-u-font-read": said(d.prefs.reading_font, "same"),
      "data-u-font-code": said(d.prefs.code_font, "jetbrains_mono"),
      "data-u-sized": s.text === 1 ? null : "",
      "data-u-density": said(d.device.density, DEVICE_DEFAULTS.density),
      "data-u-width": said(d.device.readingWidth, DEVICE_DEFAULTS.readingWidth),
      "data-u-motion": said(d.device.motion, DEVICE_DEFAULTS.motion),
    },
    vars: {
      "--u-scale": s.text === 1 ? null : String(s.text),
      // Said only when it is its own size: else it follows the text's (appearance.css).
      "--u-read-scale": d.device.readingScale === null ? null : String(s.read),
      "--u-mono-scale": d.device.codeScale === null ? null : String(s.mono),
    },
  };
}

/** The snapshot for the next start, or null where the page is at its defaults. */
export function bootOf(d: Drawn): string | null {
  const { attrs, vars } = rootOf(d);
  const only = (o: Record<string, string | null>) => Object.fromEntries(Object.entries(o).filter((e): e is [string, string] => e[1] !== null));
  const [a, v, look] = [only(attrs), only(vars), lookOf(d.palette, d.prefs.accent)];
  if (!Object.keys(a).length && !Object.keys(v).length && !look) return null;
  return JSON.stringify({ v: BOOT_VERSION, attrs: a, vars: v, ...(look ? { look } : {}) });
}

let lifting = 0;
/**
 * Holds every transition for the frame the page changes in: a palette or a mode taken on is one step, never a hundred
 * parts fading each at its own pace. Called before the change; the styles are read once so it starts from what is drawn.
 */
export function stillFrame(doc: Document | undefined = typeof document === "undefined" ? undefined : document): void {
  const root = doc?.documentElement;
  if (!root || typeof root.toggleAttribute !== "function" || typeof requestAnimationFrame !== "function") return;
  root.toggleAttribute("data-u-swap", true);
  const mine = ++lifting;
  const lift = () => {
    if (mine !== lifting) return;
    lifting++;
    // On a busy page this may come before any frame has: what changed is styled now, still held, or every part with a
    // fade of its own would start one the moment it is let go of.
    void doc?.body?.offsetHeight;
    root.toggleAttribute("data-u-swap", false);
  };
  // Two frames: the change is styled and painted in the first. A page in the background paints none: a timer lifts it.
  requestAnimationFrame(() => requestAnimationFrame(lift));
  setTimeout(lift, 200);
}

let sheet = "";

/** Draws `d`. Only what differs is written; a palette's colors change in one step (`stillFrame`). */
export function drawOn(d: Drawn, doc: Document = document): void {
  const root = doc.documentElement;
  const css = sheetCss(lookOf(d.palette, d.prefs.accent));
  let el = doc.getElementById(SHEET_ID);
  if (css !== (el?.textContent ?? "") || css !== sheet) {
    if (el || css) stillFrame(doc);
    if (css) {
      if (!el) {
        el = doc.createElement("style");
        el.id = SHEET_ID;
      }
      el.textContent = css;
      // Last in the head, after a sheet that came late; its selectors outweigh the page's anyway.
      doc.head.append(el);
    } else el?.remove();
    sheet = css;
  }
  const { attrs, vars } = rootOf(d);
  for (const [k, v] of Object.entries(attrs)) {
    if (v === null) root.removeAttribute(k);
    else if (root.getAttribute(k) !== v) root.setAttribute(k, v);
  }
  for (const [k, v] of Object.entries(vars)) {
    if (v === null) root.style.removeProperty(k);
    else if (root.style.getPropertyValue(k) !== v) root.style.setProperty(k, v);
  }
}
