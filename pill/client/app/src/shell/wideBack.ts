// When a desktop or an iPad shows a screen's own Back in its pane (the phone always does). The sidebar's header carries
// the app's one Back (`.sh-back`) at every width whenever the sidebar stands beside the pane and this session has a screen
// behind the shown one (`canGoBackHistory`); a pane's own Back beside it would be the same button twice (#38479, #53300).
//
// - A pushed screen (a thread, an outcome, a wiki doc, a view) shows its Back only with somewhere to go back to and the
//   sidebar folded away (`.sb-off`), its Back gone with it (`wideBack`).
// - A detail screen pushed from its list (an ask, a notice, a routine, a Settings page, a run, a channel chat) shows it
//   then too, and when opened cold with nothing of this session behind it (a reload, a deep link), where its own Back
//   goes up to its list (`detailBack`, `wideDetailBack`).
// - Top-level lists with the sidebar on screen never do: the sidebar is their way around (`listBack`).
// - A pop-out window (`?popout=1`) has no sidebar to hold a Back, folded or not: gone on from the screen it was opened on,
//   each of these shows its own (`wentOn`). As narrow as a phone it has no dock either, so there a root shows one too
//   (`rootBack`).
//
// `wideBack` and `wideDetailBack` are read from the screen shown (`shownPlace`), never the live address: a screen still
// drawn while a move waits on its thread keeps its Back as it was.

import { back, phone } from "../route";
import { isPopoutWindow } from "./popoutDesktop";
import { sidebarOff } from "./SidebarResize";
import { backTarget, liveNames, placeLabel } from "./backLabel";
import { shownPreviousPlace, shownUpOf } from "./shownPlace";

/** The screen shown has one of this session behind it, so the sidebar's header holds its Back. */
const behind = (): boolean => !!shownPreviousPlace();
/** The screen shown has somewhere to go back to: the one behind it, else the one above. */
const somewhere = (): boolean => behind() || !!shownUpOf();
/** A pop-out gone on from the screen it was opened on: no sidebar there to hold its Back. */
const wentOn = (): boolean => isPopoutWindow() && behind();

/**
 * A pushed screen (a thread, an outcome, a wiki doc) shows its Back on a desktop or an iPad: the sidebar is folded away,
 * or this is a pop-out gone on from its first screen.
 */
export function wideBack(): boolean {
  return !phone() && somewhere() && (sidebarOff() || wentOn());
}

/**
 * A detail screen's Back on a desktop or an iPad: with somewhere to go, and the sidebar's own Back not on screen (the
 * sidebar folded away, nothing of this session behind the screen, or a pop-out, which has no sidebar).
 */
export function wideDetailBack(): boolean {
  return !phone() && somewhere() && (sidebarOff() || !behind() || isPopoutWindow());
}

/** A detail screen shows its Back: always on a phone; on a desktop or an iPad as `wideDetailBack` says. */
export function detailBack(): boolean {
  return phone() || wideDetailBack();
}

/** A screen's Back shows: on a phone always, on a desktop or an iPad as `wideBack` says. */
export function paneBack(): boolean {
  return phone() || wideBack();
}

/**
 * A project's or Home's own list (Agent Activity, All views, Roles, Queue) on a desktop or an iPad: no Back while the
 * sidebar stands beside it (its arrows and its rows are the way around, and the list's title keeps the edge its filters
 * line up on); with the sidebar folded away, or in a pop-out come to it (Search), its Back. Read from the screen shown,
 * as `wideBack` is.
 */
export function listBack(): boolean {
  return !phone() && (sidebarOff() || wentOn()) && !!backTarget();
}

const goBackNow = (): void => void back();
/**
 * What the Back of a phone's root (the Inbox, Settings, what More opens) does, or none: a phone's is a root with the dock
 * under it. Only a pop-out as narrow as a phone, gone on to it from another screen (Search, a shortcut), has one.
 */
export function rootBack(): (() => void) | undefined {
  return phone() && wentOn() ? goBackNow : undefined;
}
/** Where that Back goes, by name ("Inbox", a thread's title): empty with none. */
export function rootBackTo(): string {
  const to = rootBack() && backTarget();
  return to ? placeLabel(to, liveNames) : "";
}
