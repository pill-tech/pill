// Whose Pill this window shows, in the desktop app (`pill/desktop/src/workspace.rs`): the one on this computer
// (`local`), another device's (`connected`), or neither yet (`choosing`). The shell says so on
// `window.__PILL_DESKTOP__.workspace`, as constants: it makes the window again at each change, so they are never stale.
// Anywhere else, and in a shell from before it, there is none and every rule here reads as it did before.
//
// Pure of the page's rows and signals: `link.ts` and the platform's rules read it as the app starts.

import type { Config } from "../home/pair";

/** Where the other device is and which it is, as the shell keeps it: never a token. */
export type HubEntry = Omit<Config, "token">;
export type DesktopMode = "local" | "connected" | "choosing";
export type LocalUse = "used" | "unused";
/** How a change went. Done, the shell makes the window again: nothing here needs to follow it. */
export type Done = { ok: true } | { ok: false; why: "key_store" | "page" | "start" | "busy" };

export interface DesktopWorkspace {
  readonly version: 1;
  readonly mode: DesktopMode;
  /** This computer's name: what the other device shows as it is approved. */
  readonly computer: string;
  /** Whether the Pill on this computer had been used when it was left. */
  readonly local: LocalUse;
  /** The other computer, as last heard. */
  readonly name: string | null;
  readonly entry: HubEntry | null;
  /** Connected, but the key store did not give the sign-in back. */
  readonly fault: "key_store" | null;
  connect(r: { entry: HubEntry; token: string; name?: string; local: LocalUse; theme?: string }): Promise<Done>;
  /** Connected to choosing. */
  disconnect(): Promise<Done>;
  /** Choosing to local: answers once the Pill here is up, or why not. */
  useThisComputer(): Promise<Done>;
  /** The key store asked again for the sign-in it did not give. */
  retry(): Promise<Done>;
  rename(name: string): Promise<void>;
}

const MODES: readonly string[] = ["local", "connected", "choosing"];
const METHODS = ["connect", "disconnect", "useThisComputer", "retry", "rename"] as const;

/** The shell's part, when this window has one that knows of it. */
export function desktopWorkspace(g: unknown = globalThis): DesktopWorkspace | null {
  let w: Partial<DesktopWorkspace> | undefined;
  try {
    w = (g as { __PILL_DESKTOP__?: { workspace?: Partial<DesktopWorkspace> } } | null)?.__PILL_DESKTOP__?.workspace;
  } catch {
    return null;
  }
  if (!w || typeof w !== "object" || w.version !== 1 || !MODES.includes(String(w.mode))) return null;
  return METHODS.every((m) => typeof w[m] === "function") ? (w as DesktopWorkspace) : null;
}

/** The mode this window is in; `local` wherever no shell says another. */
export const desktopMode = (g: unknown = globalThis): DesktopMode => desktopWorkspace(g)?.mode ?? "local";

/** A change asked of the shell, which never throws: a shell that refused the call is as one that could not. */
export async function changed(ask: Promise<Done> | undefined, why: "page" | "start" = "page"): Promise<Done> {
  try {
    const done = await ask;
    return done?.ok === true || done?.ok === false ? done : { ok: false, why };
  } catch {
    return { ok: false, why };
  }
}

/**
 * Whether the screens come with this app rather than from the hub it shows: a reload brings the same ones again. The
 * desktop app's while no hub of its own serves them.
 */
export const screensBundled = (g: unknown = globalThis): boolean => desktopMode(g) !== "local";

/** What this device is called in a sentence: `this Mac`, `this PC`, `this computer`; a browser is `this browser`. */
export function thisWord(shell: boolean = desktopWorkspace() !== null, nav: { userAgent?: string; platform?: string } = globalThis.navigator ?? {}): "this Mac" | "this PC" | "this computer" | "this browser" {
  if (!shell) return "this browser";
  const says = `${nav.platform ?? ""} ${nav.userAgent ?? ""}`;
  return /Mac/.test(says) ? "this Mac" : /Win/.test(says) ? "this PC" : "this computer";
}
/** The same as it begins a sentence. */
export const capital = (words: string): string => words.charAt(0).toUpperCase() + words.slice(1);

/** What letting go of `other` means, in one paragraph, so all of it is read aloud. `waiting`: changes not sent to it yet. */
export function leaveWords(other: string, waiting: number, here: string = thisWord()): string {
  const lost = waiting === 1 ? "1 change not sent yet is lost. " : waiting > 1 ? `${waiting} changes not sent yet are lost. ` : "";
  return `${lost}Everything ${lost ? "else " : ""}stays on ${other}. ${capital(here)} has to be paired again to reconnect.`;
}

/** The other computer as Settings names it: never blank, whatever was heard. */
export const otherName = (w: Pick<DesktopWorkspace, "name"> | null): string => w?.name?.trim() || "Another device";

/**
 * Whether the Pill here is in use, so leaving it stops something: it can run something, or it holds a thread, a project
 * or another device. What is not known yet counts as in use: a person is asked once too often, never too seldom.
 */
export interface Use {
  ready: boolean | undefined;
  threads: number | undefined;
  projects: number | undefined;
  /** Other devices signed in to it. */
  others: number | undefined;
}
export const inUse = (u: Use): boolean => u.ready !== false || u.threads !== 0 || u.projects !== 0 || u.others !== 0;
