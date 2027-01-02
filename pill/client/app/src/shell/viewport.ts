// The window as an app's, not a page's: the shell is exactly as tall as what can be seen, the document itself never
// scrolls, and a pinch or a double tap never zooms it.
//
// iOS gives a page three heights: the large viewport (`100%`, `100vh`), the dynamic one (`100dvh`, which does not
// shrink for the keyboard) and the visual viewport (what is on screen above the keyboard). A shell drawn at `100dvh`
// with the keyboard up is taller than what can be seen, so Safari scrolls the document to keep the field in view, and
// leaves it scrolled once the keyboard goes: the foot of the app pushed up, half a screen of nothing under it. Here the
// shell is drawn at the visual viewport's height (`--app-h`), and the document is put back at its top whenever it moved.
//
// The keyboard is told apart from the window by three heights (spec #18443 3.1): the window at rest in this
// orientation (`fullH`, kept while no keyboard can be up), the layout viewport (`layoutH`, the root's height: iOS keeps
// it, Android's `resizes-content` shrinks it with the keyboard) and the visual one (`visH`). With a field focused and
// more than `KEYBOARD_UP_PX` of the window gone, the keyboard is up (`data-u-kb`); the shell is `visH` tall
// (`--app-h`), it starts where the visual viewport starts (`--vv-top`, when iOS has slid it down) and what stands at
// the window's foot (a sheet, Search) is lifted by what the keyboard covers of the layout viewport (`--kb`): 0 in
// Android's browser, whose layout viewport already ends at the keys. The native apps say the keyboard's height
// themselves (`keyboard.onInset`), which counts when the web view is not resized for it: iOS, and Android 11+, whose
// keys overlay a web view kept at full height (`adjustNothing`; Android 8-10 resizes it, and says 0).
//
// Less than the keyboard, more than nothing: an iPad's Shortcuts Bar (Undo, Redo, Paste and the suggestions, 44-69pt,
// shown with a hardware keyboard or a collapsed one, and grown as soon as there is something to paste) covers the
// window's foot by less than `KEYBOARD_UP_PX`. It is a bar (`data-u-kb-bar`), not the keyboard: the shell is still what
// it leaves (`--app-h`, `--kb`), so the composer stands above it. A bar is what the native app says (no browser chrome
// there: `data-u-kb-bar="native"`, whatever its height, a hovering bar's gap under it included, when the bridge says
// `bar`), or, on a touch screen with a field focused, the visual viewport at least `ACCESSORY_MIN_PX` short of the
// layout one. The phone's dock steps aside for the keys and for the native app's bar (a phone's hardware keyboard),
// never for a bar read off the web's viewport (a 44px Safari toolbar must never move it).
// The native iOS app holds its document at its top (`DocumentScrollLock`): a pan WebKit still reports there is stale,
// so the shell starts at the window's top and the keys' top comes from the bridge alone. Elsewhere the pan is followed,
// but never so far that the shell's foot would go past the layout viewport's.
//
// Otherwise (no field, or a desktop's field with no keyboard at all) the shell is the window's full height (`100dvh`)
// and the root is left as it is: a desktop's focus writes nothing and reads no layout. The visual viewport's height is
// not to be trusted once the field lets go: the keyboard going away does not always say so (iOS fires no resize, or
// fires it before the keyboard has gone), and a home-screen app on iOS can report a height short of the screen. So a
// field let go keeps the keyboard's heights while the viewport still shows the keyboard (the focus moving from one
// field to the next never flashes the full height), and they are taken off once the viewport is whole again, or once
// it has said nothing new for `STALE_MS`.
//
// The page itself can be left taller than the window with no keyboard at all: a home-screen app on an iPad come back to
// from another app, turned, or resized (Stage Manager) keeps the layout viewport, and `100dvh` with it, at the height it
// had. The shell is then clamped to what can be seen (`--app-h` alone: no `data-u-kb`, no `--kb`, no `--vv-top`, no
// slide), until the page is as tall as the window again (`clampOf`). What says how tall the page is (`pageHeight`) is
// never sized by `--app-h`, so the clamp cannot undo what it was measured from. Looked for only as the window or the
// page says it changed (`checkLayout`), never as a desktop's field takes or loses the focus.
//
// Or everything is said too tall at once: Safari 27.3 grows the layout viewport, the window and the visual viewport of a
// home-screen app past the screen itself as a field takes the focus with a hardware keyboard, and may leave them so. A
// window as wide as the screen is never taller than it: such a height is read as the window's own (`onScreen`), so it is
// neither the height at rest nor what the shell is drawn at.
//
// The keyboard arrives on iOS in one or two jumps, not frame by frame: what stands at the foot (the composer with the
// Desk and the background group over it, a sheet) would teleport. Each jump is laid out once and the foot slid from
// where it was to where it is (FLIP, on the compositor, `translate` only, nothing left on it at rest), for as long as
// the native keyboard says it takes (iOS and the Android app alike); a browser's frame-by-frame resize (Android's), and
// a member who asks for less motion, are followed as they come. A thread read to its end stays at its end as the shell shrinks, and a
// field in a pane that scrolls is brought above the keyboard and any foot pinned over the pane (`ensureFieldVisible`).

import { createSignal } from "solid-js";
import { KEYBOARD_UP_PX } from "./dock";
import { cancelFieldScroll, ensureFieldVisible } from "./scrollWithin";
import { getPlatform } from "../platform";
import { wireSheetDrags } from "../kit/sheetDrag";
import { lessMotion } from "../appearance/motion";

const root = document.documentElement;

type Prop = "--app-h" | "--kb" | "--vv-top";

// Written on the root only when it changes: a write to the root's style or data, even of the value it already holds,
// has the browser match every rule in the app's style sheet again (a focus into the composer cost a full restyle of the
// page this way). What is there now is read from the root's own inline style (no layout, no restyle), so a value put
// there by anything else is still put right.
function put(name: Prop, value: string | null): boolean {
  if (root.style.getPropertyValue(name) === (value ?? "")) return false;
  if (value === null) root.style.removeProperty(name);
  else root.style.setProperty(name, value);
  return true;
}

/**
 * The keyboard is up (spec 3.5): the dock steps aside for it. Said by the native app over a web view it does not resize
 * (`native`) it is `data-u-kb="native"`, as its bar is `data-u-kb-bar="native"`: the bridge's word, over anything the
 * library reads off WebKit's viewport (a stale pan under `DocumentScrollLock` marks a host `data-keyboard` with an inset
 * that is not the keys'), so the sheets' hosts read the shell's `--kb` and the shell slides them (`PICKER`).
 */
function keyboard(up: boolean, native = false): void {
  const want = up ? (native ? "native" : "") : undefined;
  if (want === root.dataset.uKb) return;
  if (want === undefined) delete root.dataset.uKb;
  else root.dataset.uKb = want;
}

/** The keyboard, or a bar of its, is on the root (never a clamp to the window: that is `--app-h` alone). */
const kbShown = () => root.hasAttribute("data-u-kb") || root.hasAttribute("data-u-kb-bar");

/** The native app's keys or its bar are on the root (`native`): the bridge's word, not the library's. */
const nativeShown = () => root.dataset.uKb === "native" || root.dataset.uKbBar === "native";

/**
 * A bar short of the keyboard (an iPad's Shortcuts Bar) covers the foot: the composer's safe area folds. Said by the
 * native app (`native`: a hardware keyboard's bar, never browser chrome) it is `data-u-kb-bar="native"`, and the phone's
 * dock steps aside for it as for the keys; a bar read off the web's visual viewport (`""`) leaves the dock where it is.
 */
function accessoryBar(up: boolean, native = false): void {
  const want = up ? (native ? "native" : "") : undefined;
  if (want === root.dataset.uKbBar) return;
  if (want === undefined) delete root.dataset.uKbBar;
  else root.dataset.uKbBar = want;
}

/**
 * The least of the window's foot covered that is a bar over the composer (an iPad's Shortcuts Bar is 44-69pt): less
 * is the visual viewport's own rounding and a browser's hairline, never something the composer has to clear.
 */
export const ACCESSORY_MIN_PX = 24;

/** A field the keyboard comes up for. */
const FIELD = "input:not([type=checkbox],[type=radio],[type=range],[type=button],[type=submit],[type=reset],[type=color],[type=file]),textarea,select,[contenteditable]:not([contenteditable=false])";

/**
 * The field with the focus, the keyboard's reason to be up: through open shadow roots to what has the focus inside
 * them, and anything editable (a block inside a `contenteditable` editor is one). Null when none has it.
 */
export function activeField(): Element | null {
  let a: Element | null = document.activeElement;
  while (a?.shadowRoot?.activeElement) a = a.shadowRoot.activeElement;
  if (!a || a === document.body) return null;
  return (a as HTMLElement).isContentEditable === true || a.matches(FIELD) ? a : null;
}

/** A field let go: its heights are kept no longer than this when the viewport says nothing new (iOS's silent close). */
const STALE_MS = 350;
/** A change of the shell's height this large, or larger, is a jump the foot slides through. */
const JUMP_PX = 40;
/** The visual viewport's height moving again this soon after a small step is the keyboard's own frames (Android): followed. */
const FRAME_MS = 36;
/** A field the focus moves on to, the keys already up: its pane eased to it this long. */
const FIELD_MS = 180;
/** The slide: as long, and eased, as iOS's own keyboard (the native app says its own length, `nativeDuration`). */
const SLIDE_MS = 250;
const SLIDE_EASE = "cubic-bezier(0.38, 0.7, 0.125, 1)";
const SLIDE_ID = "pill-kb";
/**
 * The way of New thread's composer to its thread's foot (thread/composerTravel.ts), named here so the first load needs
 * none of it. On `transform`, so the slide's `translate` adds to it: never a motion the keys leave alone (`moving`).
 */
export const TRAVEL_ID = "cmp-travel";
/**
 * What stands at the foot, slid through a jump. Not the model picker's sheet: it is slid by its host (`PICKER`). Not an
 * ask's answer bar: on the phone it ends the ask in the pane's flow (asks-focus.css `.phn .akv .akb`), and the bars in a
 * thread's ask cards scroll with the transcript.
 */
const FOOT = [
  // The composer and what stands on it (the Desk, the background group): slid as one, none passing through another. On
  // the phone and on a tablet's frame alike (an iPad's on-screen keys, waves/active #26622): a desktop's keys never
  // move the shell, so nothing is slid there.
  ".app.r27 > .th:not([data-parked]) > .desk",
  ".app.r27 > .th:not([data-parked]) > .th-foot",
  ".app.r27 > .th:not([data-parked]) > .cmp",
  ".u-sheet.u-sheet-in",
  // A kit menu presented as a sheet with no driver of the library's yet (drawn inline): it stands on the keys (`--kb`,
  // unified.css). Under the pointer driver it stands in its host and the host is slid (`PICKER`); under the scroll-snap
  // driver the library slides its own.
  ".u-menu.u-menu-sheet:not([data-driver])",
  "dialog.u-sheet[open] > .u-sheet-in",
  ".srp.rfs",
  ".pkp.upop.pksh",
  ".hp.upop.pksh",
  ".u-phone-foot",
  // Dialogs and sheets that stand on the keys (`--kb`) or are what they leave (`--app-h`): Dismiss ask, the board's
  // channel, Places' confirm and its drawer's foot.
  ".akd",
  ".ab-dlg",
  ".pcf",
  ".pdr > .pdf",
  // A deliverable on the phone: its Notes sheet, its bottom nav and its foot (what waits to send, or an ask's or a
  // notice's answers), slid as one.
  ".dlv[data-placement=mobile] > .dlv-body > .dlv-notes",
  ".dlv[data-placement=mobile] > .dlv-bottom",
  ".dlv[data-placement=mobile] > .dlv-foot",
  // A workbook's filter list, a sheet from the foot on the phone: on the keys while its search is typed in.
  ".dlv-filter-pop.pksh",
  // The Terminal's keys and what stands under them: they ride the keyboard up and down. Swapped for the Controls deck,
  // which takes the keyboard's own room, their top does not move, so nothing is slid.
  ".app.r27 > .tm-host .tm-foot",
  // A selection's cite box, its comment being written (dictation.css: on the keys).
  ".slm.cit",
  // Review's note box, its notes and its foot.
  ".rvw .rvx > .rvc",
  ".rvw .rvx > .rvl",
  ".rvw .rvx > .rvft",
].join(", ");
/**
 * The background group's line over the composer, which gives up its room while a cite is written over a comment that
 * records (dictation.css `data-cite-fold`): the keys going down lay it out again, and it comes back on the composer.
 */
const FOOT_LINE = ".app.r27 > .th:not([data-parked]) > .th-foot";
const unseenLine = (el: Element) => el.matches(FOOT_LINE) && !(el.getBoundingClientRect().height > 0);
/** The Desk, which mostly has no height of its own: what it draws is laid over the thread's foot, the fade the words pass
 *  under (thread-reading.css) and the way back to the latest (thread-unified.css `.desk-band.over`). */
const DESK = ".app.r27 > .th:not([data-parked]) > .desk";
/** Matched by FOOT but never slid: parts of the transcript, and a foot that is laid out in its pane, not pinned. */
const NOT_FOOT = ".msgs *, .fx-r.phone > .u-phone-foot";
/**
 * The model picker's phone sheet. The library stands its host (`[popover]`) on the keys and slides it there itself while
 * it sees them (`data-keyboard` on the host, @ui-sdk/core keyboard.js), on every jump of theirs (a second one too: the
 * host reads the library's own inset then, kit/model-picker.css); where it sees none it never slides, and the host moves
 * with the shell's own reading instead (`--kb`): the keys going down in Safari (the library saw them go before the shell
 * did), and both ways in an iOS home-screen app or under the native app's keys (`data-u-kb="native"`, whatever WebKit
 * has the library mark). Those moves are the shell's to slide, the host's (the sheet stands inside it, the host's own
 * top never moves) from where the sheet stood, as the library's own slide is (@ui-sdk/core sheet.js `followKeyboard`),
 * and the pointer driver's spring for the sheet's new size is finished as it starts (`holdSprings`).
 *
 * The kit menu's sheet under the library's pointer driver is hosted the same way (app.css): the driver owns the sheet's
 * own `translate`, and a sheet pinned `fixed` to the keys inside a host the library slides was lifted twice for the slide
 * (a translated host is the containing block of what is fixed in it: 336px past its rest, itm_01MA5VY7PV0YMF07E4EFJAN3RH).
 */
const PICKER = ".u-mp.u-mp-sheet, .u-mp[data-presentation=sheet], .u-menu.u-menu-sheet[data-driver=pointer]";
/** The thread's transcript: kept at its end as the shell shrinks, and slid with the composer (phone and tablet). */
const MSGS = ".app.r27 > .th:not([data-parked]) > .msgs";
/** The thread read to its end stays there: within this of its foot is at its end. */
const AT_END_PX = 64;
/** Fields never scrolled for here: the composer stands at the shell's foot already, and the model picker's sheet brings
 * its own field into sight (@ui-sdk/core sheet.js `revealFocused`). */
const AT_FOOT = ".th > .cmp, .u-mp";

/** The window's height at rest (no keyboard) in this orientation, the width it was measured at, and each width's. */
let fullH = 0;
let fullW = 0;
const restAt = new Map<number, number>();
/** The shell's height with no keyboard up, the way the device is held now. */
export const restHeight = (): number => fullH;

/** The keyboard as last written on the root: whether it is up, and how much of the shell at rest it covers. */
export interface Keys {
  up: boolean;
  covers: number;
}
const keysHeard = new Set<(k: Keys) => void>();
/** Told each time the keyboard comes, goes or changes its height (the Controls deck stands in its place). Its undo. */
export function onKeys(fn: (k: Keys) => void): () => void {
  keysHeard.add(fn);
  return () => void keysHeard.delete(fn);
}

/** What the native app says its keyboard covers (0 on the web, on Android 8-10's resized window, or when it is down). */
let nativeKb = 0;
/** The native app said what covers the foot is a bar of the keys' (`KeyboardInsetMeta.bar`), however tall: an iPadOS
 * Shortcuts Bar hovering over the foot says the gap under it too, past `KEYBOARD_UP_PX`. */
let saidBar = false;
/** The native iOS app: its document is held at its top (`DocumentScrollLock`), so any pan the visual viewport reports
 * is stale (never followed). */
let docLocked = false;
/**
 * The Android app (11+): its keys overlay a web view kept at its full height, and its bridge measures them from the
 * web view's own foot (0 when the web view was resized for them, Android 8-10), so its word is believed whatever the
 * height at rest says: a window made shorter at the same width (split screen, a freeform window) keeps a taller one.
 */
let nativeOverlay = false;
/** The native keyboard's own animation length for the change being measured now (ms; 0: none, so no slide), once. */
let nativeDuration: number | undefined;
/** This measure is the native keyboard's own jump, said by the bridge: never a frame of a motion already under way. */
let nativeJump = false;
/**
 * The native keyboard said it is going (its height to 0) over a web view it does not resize: the shell is whole at
 * once, for as long as the keyboard says it takes, though WebKit's visual viewport still shows the keys until its own
 * update lands (a stale viewport never brings them back). Off once the viewport is whole, the keys come back, or
 * after `NATIVE_CLOSE_MS`.
 */
let nativeClosing = false;
let nativeCloseEnd: ReturnType<typeof setTimeout> | undefined;
const NATIVE_CLOSE_MS = 600;
/** The short side of the largest phone's screen, and under the smallest iPad's (744). */
const PHONE_SCREEN_PX = 600;
/**
 * The visual viewport alone this short of a page the window agrees with is iOS's own misreading: never clamped to. On a
 * phone 20-24px left after the keys (WebKit 297779), or the status bar's 59-62px; on an iPad the 24px alone, and its
 * sidebar's foot (61px) would go under a window short by more. A page really left too tall is off by far more.
 */
const VV_SHORT_PX = 64;
const VV_SHORT_IPAD_PX = 32;
function endNativeClose(): void {
  nativeClosing = false;
  clearTimeout(nativeCloseEnd);
}
/** When a field last let go with none taking the focus after it (0: a field has it, or nothing let go). */
let blurAt = 0;
/**
 * A frame begun since the field was let go (its animation frame run, or the page shown again). Its STALE_MS run from
 * that frame, not from the focusout: letting go of a field restyles the page before the next frame (`:focus-within`,
 * `:has(:focus)`), and on a large one (a workbook behind its Notes) that can take longer than STALE_MS, so the keys went
 * in the first frame anyone saw.
 */
let blurDrawn = true;
let blurFrame = 0;
/**
 * The native keyboard (or its bar) said to be up before any field has the focus: UIKit says so a tick before WebKit
 * hands the focus to a `contenteditable`. Held, not dropped for want of a field, until a field has the focus, one is let
 * go, or the keyboard says it is gone.
 */
let nativeEarly = false;
/** The visual viewport as last measured with the keyboard kept: unchanged since, it is stale. */
let lastVv = "";
/** When the visual viewport last moved with a field let go, and the check for its going stale. */
let movedAt = 0;
let staleCheck: ReturnType<typeof setTimeout> | undefined;
/** The visual viewport's height as last seen, when it last changed and by how much: tells the keyboard's own frames
 * from a jump. A pan (`offsetTop` alone) is none of these: it changes no height. */
let lastVvH = 0;
let lastVvAt = -Infinity;
let lastStep = Infinity;
/** This measure is one frame of the keyboard's own animation (Android): followed as it comes, never slid. */
let inFrames = false;
/** The transcript as last measured: its height, and how far it was from its end (a resized window, Android's browser or
 * Android 8-10's app, shrinks it before we look). */
let msgsSeen: { el: Element; height: number } | null = null;
/** Takes the transcript's slide off as a finger lands on it (one at a time). */
let msgsHold: AbortController | null = null;

/**
 * The page left taller than the window with no keyboard up, and the shell clamped for it: the page's height as read
 * (`page`) and what can be seen of it (`seen`, the shell's). Null when the page is no taller than the window.
 */
let clamped: { page: number; seen: number } | null = null;
/** The window or the page said it changed (a resize, a turn, the app come back to): the next measure reads the layout. */
let checkLayout = false;
/**
 * The viewport as it read when the keyboard's heights were taken off with it still short (iOS's silent close, or the
 * native keyboard on its way): the keys' height, not the window's. What it is short of the window by is no reason to
 * clamp while it reads the same; until the app is come back to, or its window resized with no field focused.
 */
let keysVv = "";
/**
 * `keysVv` was read with the focus in a frame: letting go of a field in it hands the window the focus back, which reads
 * as the app come back to while its keys are only going. The next `shown` keeps their height, once.
 */
let keysFramed = false;
/** The stale pan (`offsetTop`) last put back, so one that stays is not put back again on the scroll that makes. */
let homedPan = 0;

const now = () => performance.now();
const touch = () => typeof navigator !== "undefined" && (navigator.maxTouchPoints ?? 0) > 0;
const reduced = () => lessMotion();

/** The heights the keyboard leaves the shell: its height, what it covers at the layout viewport's foot, and where the
 * visual viewport starts; whether that is the keyboard (`fullKb`, `data-u-kb`) or a bar short of it (`bar`,
 * `data-u-kb-bar`). `key` names the viewport they were measured from. */
interface Heights {
  appH: number;
  kb: number;
  top: number;
  fullKb: boolean;
  bar: boolean;
  /** The bar is the native app's word (`data-u-kb-bar="native"`), not read off the visual viewport. */
  fromNative: boolean;
  /** The keyboard is the native app's word over a web view it does not resize (`data-u-kb="native"`). */
  kbNative: boolean;
  key: string;
}

/** A field, or a frame (a field inside it), has the focus: the keys may be up. */
function keysMayBeUp(field: Element | null): boolean {
  return !!field || document.activeElement?.tagName === "IFRAME" || nativeKb > 0;
}

/**
 * The window's height at rest where `h` cannot be one, as it is taller than the screen (a WebKit that grows the viewport
 * past it); null where `h` may be right. Told only of a touch screen's window as wide as the screen the way it is held:
 * one of another width can truly be taller than the screen said (a page zoomed out, whose width grows with it; an iPad's
 * window on a display beside it), and so can a desktop's on its second display.
 */
function pastScreen(h: number): number | null {
  if (!touch()) return null;
  const screenH = screenHeight();
  if (!screenH || h <= screenH + 1) return null;
  const screenW = screen.width + screen.height - screenH;
  // Within a hundredth: the first of a pinch makes the width shorter too.
  if (Math.abs(window.innerWidth - screenW) > screenW / 100) return null;
  // As it was last seen at rest at this width (a status bar may stand over it), or the screen's.
  return Math.min(restAt.get(window.innerWidth) || screenH, screenH);
}

/** A height the window or its visual viewport says, never past the screen (`pastScreen`). */
const onScreen = (h: number) => pastScreen(h) ?? h;

/** The taller of the window and its visual viewport, as they read now. */
const tallestNow = (vv: VisualViewport | null) => onScreen(Math.max(window.innerHeight, vv?.height ?? 0));

/** The height at rest, set: never lowered by more than the keyboard's floor while the keys may be up. */
function setRest(h: number, field: Element | null): void {
  if (h < fullH - KEYBOARD_UP_PX && (keysMayBeUp(field) || kbShown())) return;
  fullH = h;
  if (fullW) restAt.set(fullW, h);
}

/** A new orientation, or a window of another width: the height at rest is that width's, when it was seen at rest. */
function rest(vv: VisualViewport, field: Element | null): void {
  const turned = Math.abs(window.innerWidth - fullW) > 2;
  // The keyboard never makes the window taller: a clamp to less than is seen now, or of another width, is an old one.
  if (clamped && (turned || onScreen(Math.min(window.innerHeight, vv.height)) > clamped.seen + 1)) clamped = null;
  if (turned) {
    fullW = window.innerWidth;
    fullH = restAt.get(fullW) ?? 0;
    // Turned with the keys up: what is seen now is the height at rest only with nothing better known.
    if (!fullH || !keysMayBeUp(field)) fullH = Math.max(fullH, tallestNow(vv));
  }
  // Nor taller than it was: the tallest seen is the height at rest.
  const tallest = tallestNow(vv);
  if (tallest > fullH) setRest(tallest, field);
}

/** The layout viewport's height, or what the window shows of it at rest while it is left too tall (`clamped`, or past the
 * screen): what the keyboard is told from, so a page left too tall never reads as one. */
function windowOf(layoutH: number): number {
  return clamped && Math.abs(layoutH - clamped.page) <= 1 ? Math.min(layoutH, clamped.seen) : onScreen(layoutH);
}

/** The heights the keyboard leaves, or null when it is not up. */
function heights(vv: VisualViewport): Heights | null {
  const layoutH = root.clientHeight || window.innerHeight;
  const windowH = windowOf(layoutH);
  // The height at rest, never one kept from the page left too tall.
  const restH = windowH < layoutH ? Math.min(fullH, windowH) : fullH;
  if (nativeClosing) {
    if (nativeKb > 0 || vv.height >= windowH - 1) endNativeClose();
    else return null;
  }
  const native = nativeKb > 0 && (nativeOverlay || windowH >= restH - 2);
  // A native keyboard over a web view it does not resize: the keys' top is `windowH - nativeKb` on screen, and the
  // visual viewport (slid down by `offsetTop` when WebKit pans to the field) is no taller than what is above them.
  const seenH = onScreen(vv.height);
  const visH = native ? Math.min(seenH, windowH - nativeKb) : seenH;
  // The window short of its height at rest counts only on a touch screen: a desktop window made shorter is no keyboard.
  const gone = Math.max(windowH - visH, touch() ? restH - visH : 0, nativeKb);
  // The native app's bar is a bar, the gap under a hovering one included (`saidBar`): never the keyboard.
  const fullKb = !saidBar && gone > KEYBOARD_UP_PX;
  // Short of the keyboard: a bar over the foot (an iPad's Shortcuts Bar). The native app's word is always one (no
  // browser chrome is in it); on the web, the visual viewport short of the layout one on a touch screen (a toolbar
  // shrinks both together, and a desktop's window resized is no bar).
  const bar = !fullKb && (nativeKb > 0 || (touch() && windowH - visH >= ACCESSORY_MIN_PX));
  if (!fullKb && !bar) return null;
  // Where the shell starts: at the window's top where the document is held there (a pan reported is stale: followed,
  // it pushed the whole app, composer first, under the keys), the bridge's keys said yet or not; elsewhere at the pan,
  // never so far that the shell's foot goes past the layout viewport's.
  // The room is what the shell drawn (`appH`, rounded) leaves: `visH` ending in .5 never lets it go a pixel past. The
  // keys' share is taken from the same whole pixels, so `--vv-top`, `--app-h` and `--kb` add up to the layout's.
  const appH = Math.round(visH);
  const room = Math.max(0, layoutH - appH);
  const top = docLocked ? 0 : vv.offsetTop > 0 ? Math.min(Math.round(vv.offsetTop), room) : 0;
  // What stands at the foot is fixed to the page's own, wherever that was left (`pageHeight`).
  const kb = Math.max(0, Math.max(layoutH, Math.round(pageHeight())) - top - appH);
  return {
    appH,
    kb,
    top,
    fullKb,
    bar,
    fromNative: bar && nativeKb > 0,
    kbNative: fullKb && native,
    key: `${vv.height}|${vv.offsetTop}|${layoutH}|${nativeKb}|${saidBar ? 1 : 0}`,
  };
}

/** The visual viewport is the whole window, as it was at rest: no keyboard can be up. Over a window said past the screen,
 * wherever it was panned to: the page has room to pan only for being too tall. */
function wholeNow(vv: VisualViewport): boolean {
  if (nativeKb) return false;
  const h = onScreen(vv.height);
  return Math.abs(h - onScreen(window.innerHeight)) <= 1 && Math.abs(h - fullH) <= 1 && (vv.offsetTop === 0 || pastScreen(window.innerHeight) !== null);
}

/** The visual viewport and the window as they read now: the same while iOS says nothing new. */
const vvKey = (vv: VisualViewport) => `${vv.height}|${window.innerHeight}`;

/** An unseen element of no size, fixed to the window's foot: where all that is fixed there stands. `body` cannot say (it
 * is laid out in the root, `design/app.css`), and WebKit sizes the two apart. Never as large as the window: Safari 26 and
 * later would draw its bar from it. */
let footMark: HTMLElement | null = null;

function markFoot(): () => void {
  // A page that makes no elements (a unit test's stand-in) is measured by its root alone.
  if (typeof document.createElement !== "function" || !document.body?.append) return () => {};
  const mark = document.createElement("div");
  mark.setAttribute("aria-hidden", "true");
  mark.style.cssText = "position:fixed;left:0;bottom:0;width:0;height:0;visibility:hidden;pointer-events:none";
  document.body.append(mark);
  footMark = mark;
  return () => {
    mark.remove();
    if (footMark === mark) footMark = null;
  };
}

/** How tall the page is laid out, what is fixed to its foot included: the root, or where the foot's mark stands,
 * whichever was left the taller. Never sized by `--app-h`. The mark is read from the root's own top: Safari's pan under
 * the keys moves the two up together, and from the window's top the page would read short by the pan. */
function pageHeight(): number {
  const foot = footMark ? footMark.getBoundingClientRect().bottom - root.getBoundingClientRect().top : 0;
  return Math.max(root.clientHeight || 0, foot);
}

/** The screen's height the way it is held now (iOS says its screen upright whichever way that is); 0: not known. */
function screenHeight(): number {
  const s = typeof screen === "undefined" ? undefined : screen;
  if (!s?.width || !s.height) return 0;
  // Told by the screen where it can be: a window beside another can be upright on a screen on its side. Else by the
  // window, on its side when as tall as wide: an iPad turned, its height still the one it had upright.
  const held = s.orientation?.type;
  const upright = held ? held.startsWith("portrait") : window.innerWidth < window.innerHeight;
  return upright ? Math.max(s.width, s.height) : Math.min(s.width, s.height);
}

/** On a phone, by the short side of its screen (of its window, the screen not known). */
function onPhone(): boolean {
  const s = typeof screen === "undefined" ? undefined : screen;
  return (Math.min(s?.width || 0, s?.height || 0) || Math.min(window.innerWidth, window.innerHeight)) <= PHONE_SCREEN_PX;
}

/**
 * A phone's page that fills its screen (all of it, or all under the status bar) is right, whatever the window and the
 * visual viewport say: a phone's home-screen app is never less, and iOS says both short of it, by the status bar or by
 * keys gone without a word. An iPad's window can be less than its screen.
 */
function fillsPhone(pageH: number): boolean {
  const h = screenHeight();
  return h > 0 && onPhone() && pageH <= h + 1 && pageH >= h - VV_SHORT_PX;
}

/**
 * The page left taller than the window with no keyboard up: what the shell is clamped to, null when it is not. The
 * layout is read only when asked (`check`: the window or the page said it changed, or the keyboard is just going) or
 * while clamped already. `whole`: the visual viewport is the whole window at rest, so no keyboard is up even with a
 * field focused (an iPad's hardware keyboard).
 *
 * The window itself short of the page (`innerHeight`) is a page left too tall, whatever was focused as it came to be.
 * The visual viewport alone short of a window as tall as the page is one only when it is short by more than iOS
 * misreads (`VV_SHORT_PX`, `VV_SHORT_IPAD_PX`), and not by the keys' height it still reads (`keysVv`): unless the
 * window is said taller than the screen, when it is as stale as the page (and never clamped to: `onScreen`). Where a
 * window made shorter and keys gone without a word read the same, it is clamped: that leaves room under the shell for a
 * while, the other hides the composer.
 */
function clampOf(vv: VisualViewport | null, field: Element | null, check: boolean, whole: boolean): { page: number; seen: number } | null {
  if (!vv || (!check && !clamped)) return null;
  // Not to be told now, so as it was: a zoom, or the native keys still on their way out (their height, not the window's).
  if (Math.abs(vv.scale - 1) > 0.01) return clamped;
  if (nativeClosing) {
    if (!whole) keysVv = vvKey(vv);
    return clamped;
  }
  // A field that may be bringing its keys up: never clamped to what they have left so far. Looked at once it lets go (a
  // desktop's never is: its page is its window).
  if (!whole && (field || nativeKb > 0)) {
    if (check && touch()) checkLayout = true;
    return clamped;
  }
  if (keysVv !== vvKey(vv)) keysVv = "";
  // At the page's own size: the first hundredth of a pinch makes them shorter, not the window.
  const said = (window.innerHeight || vv.height) * vv.scale;
  const inner = onScreen(said);
  const visual = Math.min(vv.height * vv.scale, inner);
  const page = pageHeight();
  if (fillsPhone(page)) return null;
  const screenH = screenHeight();
  const keys = keysVv !== "" && (!screenH || said <= screenH + 1);
  // Under the keys' height, the window is what it was clamped to before them, or what it says since, the less of the two.
  const before = clamped && Math.abs(page - clamped.page) <= 1 ? Math.min(clamped.seen, inner) : inner;
  // The window, or the page where it is the shorter; the visual viewport only when it is short of that by more than iOS
  // misreads, the page left too tall or not.
  const own = Math.min(page, inner);
  const seen = Math.round(keys ? before : own - visual > (onPhone() ? VV_SHORT_PX : VV_SHORT_IPAD_PX) ? visual : own);
  return seen > 0 && page > seen + 1 ? { page, seen } : null;
}

/** Measured: the shell's heights written (or taken off), the foot slid through a jump, the field kept in sight. */
function measure(): void {
  const vv = window.visualViewport;
  const field = activeField();
  // The keyboard going leaves the page to be looked at too: iOS can leave it as it was before the keys came.
  // So does a window said past its screen, with or without a resize (a field's focus alone reads no layout).
  const check = checkLayout || kbShown() || pastScreen(window.innerHeight) !== null;
  checkLayout = false;
  // The native keyboard gone and WebKit's viewport whole again: nothing left to hold (read only while closing).
  if (nativeClosing && vv && vv.height >= windowOf(root.clientHeight || window.innerHeight) - 1) endNativeClose();
  // A change of the visual viewport's height this soon after a small one is a frame of a motion already under way:
  // followed, never slid (spec 3.2, `|prevDelta| < 40px`). Only its height counts: a pan (WebKit nudging `offsetTop`
  // as the field takes the focus) just before the keyboard's jump never makes that jump a frame (#22178), and the
  // native keyboard's own jump never is one.
  if (vv && vv.height !== lastVvH) {
    const t = now();
    inFrames = !nativeJump && t - lastVvAt < FRAME_MS && lastStep > 0 && lastStep < JUMP_PX;
    lastStep = Math.abs(vv.height - lastVvH);
    lastVvH = vv.height;
    lastVvAt = t;
  } else inFrames = false;
  // A desktop (or a phone with its keyboard down): the visual viewport is the whole window, as it was at rest. Nothing
  // more is read (no layout, but for a page that may be left too tall: `clampOf`), and nothing written that is not there
  // already.
  if (!vv || wholeNow(vv)) {
    down(field, clampOf(vv, field, check, true));
    return;
  }
  rest(vv, field);
  // A zoom is not the keyboard; with no field, nothing on the root and no word from the native app, no keyboard can be
  // up. The native keyboard said a tick before WebKit hands the focus to the field (a `contenteditable`) counts.
  const h = Math.abs(vv.scale - 1) > 0.01 || (!keysMayBeUp(field) && !kbShown()) ? null : heights(vv);
  if (!h) {
    // No keyboard: the window's height now is its height at rest (a toolbar come or gone).
    if (!keysMayBeUp(field)) setRest(tallestNow(vv), field);
    down(field, clampOf(vv, field, check, wholeNow(vv)));
    return;
  }
  // Let go with the keyboard still showing: kept while it goes (or the focus moves on to another field), taken off
  // once the viewport has said nothing new for STALE_MS, or at once when no field was let go (a height left by
  // anything else). The native keyboard said before the focus landed is kept (`nativeEarly`).
  if (!field && !nativeEarly) {
    const t = now();
    if (h.key !== lastVv) movedAt = t;
    if (!blurAt || (blurDrawn && t - Math.max(blurAt, movedAt) >= STALE_MS)) {
      // What the visual viewport still reads is the keys' height: only the window's own is clamped to.
      keysVv = vvKey(vv);
      keysFramed = document.activeElement?.tagName === "IFRAME";
      down(null, clampOf(vv, null, true, false));
      return;
    }
    // Looked at again once it has had time to go stale.
    clearTimeout(staleCheck);
    staleCheck = setTimeout(later, STALE_MS);
  }
  write(h, field);
  home();
}

/** The keyboard down: the shell at the window's full height, or clamped to it (`clamp`) where the page is taller. */
function down(field: Element | null, clamp: { page: number; seen: number } | null): void {
  clamped = clamp;
  write(null, field);
  if (!field) blurAt = 0;
  home();
}

/**
 * The document is never scrolled on purpose: anything that moved it (the keyboard, a focus) is undone. So is a pan the
 * visual viewport is left with once the keyboard is gone, or the app is come back to (not a field's, whose keys may be
 * on their way, unless the window is whole and said past its screen; nor a zoom's): once for each place it is left at,
 * as putting it back is a scroll that measures again.
 */
function home(): void {
  const vv = window.visualViewport;
  const still = () => !keysMayBeUp(activeField()) || (!!vv && pastScreen(window.innerHeight) !== null && wholeNow(vv));
  const pan = vv && vv.offsetTop > 0 && !kbShown() && Math.abs(vv.scale - 1) <= 0.01 && still() ? vv.offsetTop : 0;
  const panned = pan > 0 && pan !== homedPan;
  homedPan = pan;
  if (window.scrollY !== 0 || window.scrollX !== 0 || panned) window.scrollTo(0, 0);
}

/** A slide from `dy` above or below where the part now stands to where it stands, on the compositor, `ms` long. */
function slideFrom(el: Element, dy: number, ms: number): Animation {
  // `translate`, not `transform`: it composes with the part's own transform (a centred sheet's -50%), and leaves
  // nothing on the part once it ends.
  const anim = el.animate([{ translate: `0 ${Math.round(dy)}px` }, { translate: "0 0" }], { duration: ms, easing: SLIDE_EASE });
  anim.id = SLIDE_ID;
  sliding = [...sliding.filter(onItsWay), anim];
  return anim;
}

/**
 * The slides of one change on one clock. The browser starts each when it is ready to draw it, and a part that draws
 * nothing just then (the Desk with no room for its fade) can start a frame before the rest and lead them all the way.
 */
function inStep(anims: Animation[]): void {
  if (anims.length < 2) return;
  // Settled, not all ready: one stopped before it began (a finger on the transcript) leaves the rest to be put in step.
  void Promise.allSettled(anims.map((a) => a.ready)).then(() => {
    const on = anims.filter((a) => a.playState === "running");
    const start = Math.max(...on.map((a) => Number(a.startTime)));
    for (const a of on) if (a.startTime !== start) a.startTime = start;
  });
}

/** The slides last started, while any is on its way. */
let sliding: Animation[] = [];
const onItsWay = (a: Animation) => a.playState !== "finished" && a.playState !== "idle";

/**
 * Runs `fn` once what the keys slide has come to rest, however long the keyboard said it takes (the native app's own
 * length) and whatever slid anew meanwhile; the next frame, where nothing slides. Returns its undo.
 */
export function afterSlide(fn: () => void): () => void {
  let frame = 0;
  const look = () => {
    sliding = sliding.filter(onItsWay);
    if (sliding.length) frame = requestAnimationFrame(look);
    else fn();
  };
  frame = requestAnimationFrame(look);
  return () => cancelAnimationFrame(frame);
}

/** The slide the shell is marked for now: a later one's mark is its own to take off. */
let slideOn = 0;
/**
 * The shell marked as its foot slides (`data-kb-slide`): it is already as short as the keys will leave it while the
 * composer is still on its way up from under that, so for the slide neither it nor the thread clips (app.css; the body
 * still does, at the window). Written with the batch, before the layout it changes is read. Returns what is told of the
 * slides once they run: the mark goes with the last of them, and at once with none.
 */
function markSlide(): (slides: readonly Animation[]) => void {
  const shell = document.querySelector<HTMLElement>(".app.r27");
  if (typeof shell?.setAttribute !== "function") return () => {};
  const on = ++slideOn;
  shell.setAttribute("data-kb-slide", "");
  const off = () => void (on === slideOn && shell.removeAttribute("data-kb-slide"));
  return (slides) => (slides.length ? void Promise.allSettled(slides.map((a) => a.finished)).then(off) : off());
}

/** Any slide of ours still running on `el`, stopped where it is (its box then reads where it is laid out). */
function stopSlide(el: Element): void {
  for (const a of el.getAnimations()) if (a.id === SLIDE_ID) a.cancel();
}

/** The parts of a thread that move with its composer alone, and are all that moves as the keys come and go under it. */
const THREAD_FOOT = ".app.r27 > .th:not([data-parked]) > :is(.desk, .th-foot, .cmp)";
/**
 * The slide begun before the heights are written (`lead`). A write to the root has the whole page's style matched again
 * (a custom property or an attribute there is every element's: 85 ms of a slowed phone's for New thread, 200 ms for a long
 * thread, twice), and nothing moves until it is done: the keys were well up before the composer followed. So on the
 * native keyboard's word the composer is sent on its way first, which costs the page next to nothing, and the heights are
 * written the frame after, the slide running on under them (the compositor's); they then take it over where it is, on the
 * same curve and clock (`write`), so nothing is seen of it.
 */
interface Lead {
  /** What is to be written: said again meanwhile, it is on its way already. */
  key: string;
  appH: string | null;
  ms: number;
  anims: Animation[];
  /** The mark on the shell for these slides (`markSlide`), let go of with nothing to follow. */
  unmark: () => void;
  frame: number;
  timer: ReturnType<typeof setTimeout> | undefined;
}
let lead: Lead | null = null;
/** The room under the composer that the keys folded (`--u-safe-b`), given back as they go. */
let folded = 0;

/** The slide begun early called off, or taken over: its write never comes from it now. */
function endLead(): void {
  if (!lead) return;
  const { anims, unmark, frame: f, timer } = lead;
  lead = null;
  cancelAnimationFrame(f);
  clearTimeout(timer);
  for (const a of anims) a.cancel();
  unmark();
}

/** `feet` sent `dy` from where they stand, and the heights (`then`) written once that has been drawn. */
function startLead({ key, appH, ms }: Pick<Lead, "key" | "appH" | "ms">, feet: readonly Element[], dy: number, then: () => void): void {
  const mark = markSlide();
  // On the keys' own clock, from their word: left to begin once a frame has drawn it, the heights' long task would come
  // between, and the slide begin again from nothing after it.
  const from = now();
  const anims = feet.map((el) => {
    const anim = el.animate([{ translate: "0 0" }, { translate: `0 ${Math.round(dy)}px` }], { duration: ms, easing: SLIDE_EASE, fill: "both" });
    anim.id = SLIDE_ID;
    anim.startTime = from;
    return anim;
  });
  sliding = [...sliding.filter(onItsWay), ...anims];
  const own: Lead = { key, appH, ms, anims, unmark: () => mark([]), frame: 0, timer: undefined };
  lead = own;
  // A task after the frame that starts it: written within the frame, the page would hold that frame back too.
  own.frame = requestAnimationFrame(() => {
    own.timer = setTimeout(() => lead === own && then());
  });
}

/** The transcript's distance from its end, as it was before the window shrank under it (a resized window shrinks first). */
function msgsGap(m: HTMLElement): number {
  const gap = m.scrollHeight - m.scrollTop - m.clientHeight;
  const shrunk = msgsSeen?.el === m ? Math.max(0, msgsSeen.height - m.clientHeight) : 0;
  return gap - shrunk;
}

/** The transcript's height noted, for telling later how much of a shrink it had not seen (`msgsGap`). */
function noteMsgs(m: HTMLElement | null): void {
  msgsSeen = m ? { el: m, height: m.clientHeight } : null;
}

/**
 * The keyboard's heights written in one batch (null: taken off, down to the clamp of a page left too tall, `clamped`),
 * only what differs (spec #18443 Step 4 F3), in order: where each foot (and the transcript) stands on screen, slides of ours included; those slides stopped; the batch
 * written; the transcript kept at its end; the field brought into sight against the settled layout (pinned bars where
 * they come to rest); then each foot slid from where it stood.
 */
function write(h: Heights | null, field: Element | null, due = false): void {
  const key = h?.key ?? `down|${clamped?.seen ?? ""}`;
  // On its way already (`startLead`): written the frame after it starts, not before.
  if (!due && lead?.key === key) return;
  const appH = h ? `${h.appH}px` : clamped ? `${clamped.seen}px` : null;
  // Its write, or one sooner that leaves the shell as tall (a pan as the field takes the focus): the slide goes on.
  const led = lead && lead.appH === appH ? lead : null;
  // The native keyboard's length, for this change only.
  const ms = led?.ms ?? nativeDuration ?? SLIDE_MS;
  nativeDuration = undefined;
  lastVv = h?.key ?? "";
  const kb = h ? `${h.kb}px` : null;
  const top = h?.top ? `${h.top}px` : null;
  const s = root.style;
  const was = { appH: s.getPropertyValue("--app-h"), kb: s.getPropertyValue("--kb"), top: s.getPropertyValue("--vv-top") };
  const fullKb = h?.fullKb ?? false;
  const bar = h?.bar ?? false;
  const nativeBarUp = h?.fromNative ?? false;
  const nativeKbUp = h?.kbNative ?? false;
  if (
    was.appH === (appH ?? "") &&
    was.kb === (kb ?? "") &&
    was.top === (top ?? "") &&
    (fullKb ? (nativeKbUp ? "native" : "") : undefined) === root.dataset.uKb &&
    (bar ? (nativeBarUp ? "native" : "") : undefined) === root.dataset.uKbBar
  )
    return endLead();
  // The native app's keys or bar, before this write or after it: its hosts are the shell's to move, whatever the library
  // marks on them (`ours`).
  const native = nativeShown() || nativeKbUp || nativeBarUp;
  // Slid only when the shell's height jumps: a pan alone (`--vv-top`, and `--kb` with it) moves the page and its feet
  // together, at once, and so does a native keyboard that says it does not animate (0ms: a hardware keyboard, the
  // end of an interactive dismissal).
  const step = Math.abs((h?.appH ?? clamped?.seen ?? fullH) - (was.appH ? parseFloat(was.appH) : fullH));
  // A clamp to the window coming or going is no keyboard: laid out at once.
  const slide = (!!h || kbShown()) && step >= JUMP_PX && ms > 0 && !inFrames && !reduced();
  // 1. Where each part stands on screen now (one layout read, a running slide of ours included).
  const feet = slide ? foot(native) : [];
  // The native keyboard under a thread's composer: it starts at once, the heights after it (`Lead`).
  if (!lead && nativeJump && was.top === (top ?? "") && feet.length > 0 && feet.every(({ el }) => el.matches(THREAD_FOOT) && !el.getAnimations().length)) {
    const at = feet.find(({ el }) => el.matches(AT_FOOT))?.el;
    if (at) {
      const up = fullKb && !kbShown();
      if (up) folded = parseFloat(getComputedStyle(at).getPropertyValue("--u-safe-b")) || 0;
      const dy = (h?.appH ?? clamped?.seen ?? fullH) - (was.appH ? parseFloat(was.appH) : fullH) + (up ? folded : !h && kbShown() ? -folded : 0);
      const m = document.querySelector<HTMLElement>(MSGS);
      const words = up && !h?.top && m && msgsGap(m) <= AT_END_PX ? [m] : [];
      startLead({ key, appH, ms }, [...feet.filter(({ el }) => !unseenLine(el)).map(({ el }) => el), ...words], dy, () => write(h, field, true));
      return;
    }
  }
  // How far along its way a slide begun early is, and its clock: the slides below go on from there.
  const ahead = led?.anims[0];
  const way = ahead ? { done: Number(ahead.effect?.getComputedTiming().progress ?? 0), start: ahead.startTime, now: ahead.currentTime } : null;
  const msgs = step > 0 || was.appH !== (appH ?? "") ? document.querySelector<HTMLElement>(MSGS) : null;
  const gap = msgs ? msgsGap(msgs) : Infinity;
  const atEnd = !!msgs && gap <= AT_END_PX;
  const msgsFrom = msgs && slide && atEnd ? msgs.getBoundingClientRect().bottom : null;
  // 2. Our running slides stopped.
  if (slide) {
    for (const f of feet) {
      stopSlide(f.el);
      if (f.inset !== undefined) f.held = f.top - f.at.getBoundingClientRect().top;
    }
    if (msgs) stopSlide(msgs);
  }
  endLead();
  const goOn = (el: Element, dy: number): Animation => {
    if (!way) return slideFrom(el, dy, ms);
    const anim = slideFrom(el, dy / Math.max(0.02, 1 - way.done), ms);
    if (way.start !== null) anim.startTime = way.start;
    else anim.currentTime = way.now;
    return anim;
  };
  // 3. The batch, the pointer driver's own spring for what it does to a sheet in a host of ours held to it.
  const slid = feet.length ? markSlide() : null;
  if (was.appH !== (appH ?? "") || was.kb !== (kb ?? "")) holdSprings(native);
  put("--app-h", appH);
  put("--kb", kb);
  put("--vv-top", top);
  keyboard(fullKb, nativeKbUp);
  accessoryBar(bar, nativeBarUp);
  if (was.appH !== (appH ?? "")) markPanes?.();
  for (const fn of keysHeard) fn({ up: fullKb, covers: fullKb && h ? Math.max(0, fullH - h.appH) : 0 });
  // 4. The thread read to its end stays at its end.
  if (msgs && atEnd) {
    const to = Math.max(0, msgs.scrollHeight - msgs.clientHeight - Math.max(0, gap));
    if (Math.abs(msgs.scrollTop - to) >= 1) msgs.scrollTop = to;
  }
  noteMsgs(msgs);
  // 5. The field in sight, against the layout as it comes to rest.
  if (h && field) seen(field, h, slide ? ms : 0);
  // 6. Each foot slid from where it stood. The transcript slides with the composer as the keys come up, its end on the
  // composer all the way (going down, the composer uncovers it as it goes). All measured before any slides: a line is
  // measured at the composer, which reads where it slid from once its own slide is on.
  const slides = feet
    .filter(({ el }) => !unseenLine(el))
    .map(({ el, at, top, on, inset, held }) => {
      if (inset !== undefined) return { el, dy: (held ?? 0) + insetOf(el) - inset };
      const by = on && on.el.getBoundingClientRect().height > 0 ? on : { el: at, top };
      return { el, dy: by.top - by.el.getBoundingClientRect().top };
    });
  const begun = slides.filter(({ dy }) => Math.abs(dy) >= 2).map(({ el, dy }) => goOn(el, dy));
  slid?.([...begun]);
  if (msgs && msgsFrom !== null && !h?.top) {
    const dy = msgsFrom - msgs.getBoundingClientRect().bottom;
    if (dy >= 2) {
      begun.push(goOn(msgs, dy));
      // A finger on the transcript takes it from the slide at once.
      msgsHold?.abort();
      msgsHold = new AbortController();
      const stop = () => {
        stopSlide(msgs);
        msgsHold?.abort();
      };
      for (const type of ["pointerdown", "wheel"]) msgs.addEventListener(type, stop, { passive: true, signal: msgsHold.signal });
    }
  }
  inStep(begun);
}

/**
 * A sheet's own rise from the foot (unified.css `@keyframes u-up`): a `transform` the slide's `translate` composes with,
 * so a sheet still rising when the keys jump (they come up within its 320ms) is slid with them, not left to teleport.
 */
const WAY_IN = "u-up";
/** `el`'s rise from the foot still running. */
const rising = (el: Element) => el.getAnimations().some((a) => (a as Partial<CSSAnimation>).animationName === WAY_IN && a.playState === "running");
/**
 * A motion not ours running on `el` (its own way out, a fade, a finger's drag, the library's slide); never its rise, nor
 * a composer's way to the foot (`TRAVEL_ID`).
 */
const moving = (el: Element) =>
  el.getAnimations().some((a) => a.id !== SLIDE_ID && a.id !== TRAVEL_ID && a.playState === "running" && (a as Partial<CSSAnimation>).animationName !== WAY_IN);

/**
 * A part that stands at the foot: `el` slid, `at` measured, `top` where `at` stood on screen. The host of a picker
 * under the scroll-snap driver also keeps the inset it stood on (`inset`) and what a slide of ours still added to it
 * (`held`, once stopped): that driver places the sheet inside the host as the host's size changes, after this frame's
 * script (a resize observer, before paint), so the host's move is its inset's change, not what its sheet shows yet; so
 * does the host of a pointer-driver sheet its driver still moves (its retarget keeps the sheet's extent from the host's
 * foot). A pointer-driver sheet at rest, its spring held, is laid out in its host's flow at once and is measured by its
 * top as any foot is. `on`: the line the Desk stands on, where it is drawn, and where that stood: what the Desk is
 * measured by while the line is still drawn after the write (`at`, the composer, once it is not).
 */
interface Foot {
  el: HTMLElement;
  at: HTMLElement;
  top: number;
  on?: { el: HTMLElement; top: number };
  inset?: number;
  held?: number;
}

/**
 * The inset the library's host stands on (`--keyboard-inset`, in pixels): the shell's `--kb` under `data-u-kb` or
 * `data-u-kb-bar` on a host the library sees no keys under, or on any under the native app's (app.css,
 * kit/model-picker.css); the library's own reading on a host it marks `data-keyboard` on the web.
 */
const insetOf = (host: Element) => parseFloat(getComputedStyle(host).getPropertyValue("--keyboard-inset")) || 0;

/**
 * A picker's host the shell moves (`PICKER`): one the library sees no keys under (no `data-keyboard`), or any under the
 * native app's keys or bar (`native`), whose word is the bridge's whatever WebKit's viewport has the library read. A host
 * the library marks on the web is its own: it slides it itself, on every jump (a second one too). Since 0.1.0-beta.26 it
 * marks a host whenever keys are up, and still moves it by its own reading alone: marked with that at 0 (an iOS
 * home-screen app) it sees none under it, and the host is the shell's (the same split in kit/model-picker.css, app.css).
 */
const ours = (host: HTMLElement, native: boolean) => !host.hasAttribute("data-keyboard") || host.style.getPropertyValue("--keyboard-inset").trim() === "0px" || native;

/** A motion a sheet's driver runs on it (the library's WAAPI): not our slide, not a style's animation or transition. */
const driven = (a: Animation) => a.id !== SLIDE_ID && !("animationName" in a) && !("transitionProperty" in a);

/** A sheet its driver is still moving (its rise, a snap, a settle): read before the write, by `holdSprings` and `foot`. */
const driverMoving = (sheet: Element) => sheet.getAnimations().some((a) => a.playState === "running" && driven(a));

/**
 * The pointer driver's spring for a sheet in a host of ours, finished as it starts. The shell's write moves the host (and
 * sizes the sheet: `--app-h`); the library lays the sheet out again by its resize observer after this frame's script
 * and, for a sheet of a new size, springs it there (@ui-sdk/core sheet-pointer.js `relayout(false)`, a `content-resize`
 * snap, ~400ms with `fill: backwards`) on top of the host's slide: past its rest, then back. A resize observer made
 * now is called after the library's in the same frame, before it is painted (observers are called in the order they
 * were made): every animation new on the sheet then, not ours and not a style's, is finished at its end, where the
 * driver already put the sheet (`finish`, not `cancel`: the driver's own `onfinish` settles it to rest). It looks once,
 * and is let go of in two frames at most, so a later change of the sheet's own content still springs as it should.
 */
function holdSprings(native: boolean): void {
  if (typeof ResizeObserver !== "function") return;
  const held: [HTMLElement, Set<Animation>][] = [];
  for (const sheet of document.querySelectorAll<HTMLElement>(PICKER)) {
    const host = sheet.parentElement;
    if (sheet.getAttribute("data-driver") !== "pointer" || !host?.matches("[popover]") || !ours(host, native)) continue;
    // A sheet its driver is still moving (its rise, a snap, a settle): the library retargets that motion for the new
    // size (cancels it, starts another from where it is), which is the sheet's own way there, never finished at once.
    if (driverMoving(sheet)) continue;
    held.push([sheet, new Set(sheet.getAnimations())]);
  }
  if (!held.length) return;
  let done = false;
  const stop = () => {
    if (done) return;
    done = true;
    ro.disconnect();
  };
  const ro = new ResizeObserver(() => {
    stop();
    for (const [sheet, before] of held) {
      for (const a of sheet.getAnimations()) {
        if (before.has(a) || !driven(a)) continue;
        try {
          a.finish();
        } catch {
          // One with no end (an endless effect) is not a spring.
        }
      }
    }
  });
  for (const [sheet] of held) ro.observe(sheet);
  requestAnimationFrame(() => requestAnimationFrame(stop));
}

/** What the library's scroll-snap host runs past the foot of the screen (@ui-sdk/core sheet-driver.js `toolbarBleed`). */
const BLEED_PX = 120;
/** The scroll-snap hosts' `scrollend`s said again by `restOnceLaid`: heard as they are. */
const saidAgain = new WeakSet<Event>();

/**
 * A scroll-snap sheet's host said to have come to rest (`scrollend`) before the library has laid the sheet out in the
 * height the host has now. A host made taller outside a frame (the native app's keys going down) has its scroll
 * clamped by the browser, which says so ahead of the library's resize observer: since 0.1.0-beta.26 the library takes
 * that for a sheet knocked off its snap point, springs it back by the heights it had, and its layout then finds a
 * motion on its way to the right point and never puts the scroll back (sheet-scroll-snap.js `onRest`, `relayout`): the
 * sheet is left open under the foot of the screen. So it is kept from the library until its layout is done (after this
 * frame's script, before its paint), then said again. The height it last laid out is its own `--available-height`; were
 * that or the bleed to change, a rest would only be heard two frames late.
 */
function restOnceLaid(e: Event): void {
  const host = e.target as HTMLElement | null;
  if (saidAgain.has(e) || !host || typeof host.matches !== "function" || !host.matches("[popover]")) return;
  const sheet = host.querySelector<HTMLElement>(':scope > [data-driver="scroll-snap"]');
  const laid = sheet ? parseFloat(sheet.style.getPropertyValue("--available-height")) : NaN;
  if (!Number.isFinite(laid) || Math.abs(laid + BLEED_PX - host.clientHeight) < 1) return;
  e.stopImmediatePropagation();
  requestAnimationFrame(() =>
    requestAnimationFrame(() => {
      if (!host.isConnected) return;
      const again = new Event("scrollend");
      saidAgain.add(again);
      host.dispatchEvent(again);
    }),
  );
}

/** What stands at the foot and shows, with where it is now; one a finger holds, or still sliding in, is left alone. */
function foot(native: boolean): Foot[] {
  const out: Foot[] = [];
  const layoutH = root.clientHeight || window.innerHeight;
  const add = (el: HTMLElement, at: HTMLElement, inset?: number, on?: Foot["on"]) => {
    const r = at.getBoundingClientRect();
    // Not drawn, or off the screen: nothing to see slide. One still under the screen as its rise starts (its first
    // frames, `translateY(100%)`) comes into sight on its way up: slid, or it would rise from where the keys put it.
    if (r.height > 0 && r.bottom > 0 && (r.top < layoutH || rising(at))) out.push({ el, at, top: r.top, on, inset });
  };
  for (const el of document.querySelectorAll<HTMLElement>(FOOT)) {
    if (el.matches(NOT_FOOT) || el.closest("[data-settled]") || moving(el)) continue;
    // Measured at the composer it stands on, or will, whose move is its own: the Desk's fade, left where it comes to rest,
    // would cut across the composer on its way there.
    const desk = el.matches(DESK);
    const cmp = desk || unseenLine(el) ? el.parentElement?.querySelector<HTMLElement>(":scope > .cmp") : null;
    // Over a line drawn between the two (Queued, the background group) it goes with that line: an open list is as tall as
    // the keys leave it room for (thread-unified.css), so its top goes further than the composer's.
    const line = desk ? el.parentElement?.querySelector<HTMLElement>(":scope > .th-foot") : null;
    const r = line?.getBoundingClientRect();
    add(el, cmp ?? el, undefined, line && r && r.height > 0 ? { el: line, top: r.top } : undefined);
  }
  for (const sheet of document.querySelectorAll<HTMLElement>(PICKER)) {
    const host = sheet.parentElement;
    // The library slides a host it sees the keys under on the web; one it does not, or any under the native app's keys,
    // is ours (`ours`). The sheet's own motions inside the host (its drivers' snaps, which the library starts as it lays
    // the sheet out again for the keys) do not count: the sheet is read before and after the write in one task, at one
    // point of them, so only the host's move is measured.
    if (!host?.matches("[popover]") || !ours(host, native) || moving(host)) continue;
    // A pointer driver's sheet at rest stands in its host's flow, laid out at once as the shell writes, and its driver's
    // spring for a new size is held (`holdSprings`): measured where its top is (as the library's own slide is, sheet.js
    // `followKeyboard`), so a sheet the keys also resize (taller than they leave) is slid from where its top stood, never
    // jumping by its change of height. One its driver still moves is left to the driver's retarget, which keeps its
    // extent from the host's foot: the host's move is then its inset's change, as for the scroll-snap driver, which
    // places its sheet after this frame's script (a resize observer).
    const still = sheet.getAttribute("data-driver") === "pointer" && !driverMoving(sheet);
    add(host, sheet, still ? undefined : insetOf(host));
  }
  return out;
}

/**
 * `read` done against the layout as it comes to rest: every slide of ours held at its end while it reads (a pinned bar,
 * or the sheet a field is in, where it will stand, not where it is on its way), then let go on from where it was, in the
 * same task (nothing painted between). The field is brought into sight against this whatever the step that asks it (a
 * small one, or a focus, while a jump's slide still runs: #18443 Review 2 M3).
 */
function atRest<T>(read: () => T): T {
  const held: [Animation, number][] = [];
  for (const a of document.getAnimations?.() ?? []) {
    if (a.id !== SLIDE_ID || a.playState !== "running") continue;
    held.push([a, Number(a.currentTime ?? 0)]);
    // Just short of its end, so it never finishes (and is never let go of) while held.
    const end = Number(a.effect?.getComputedTiming().endTime);
    a.currentTime = (Number.isFinite(end) ? end : SLIDE_MS) - 0.01;
  }
  try {
    return read();
  } finally {
    for (const [a, t] of held) a.currentTime = t;
  }
}

/**
 * A field brought above the keyboard and any foot pinned over its pane (not one in `AT_FOOT`): its pane eased there
 * over `ms` (the keyboard's slide, so the field rises with the keys), or at once.
 */
function seen(field: Element, h?: Heights, ms = 0): void {
  if (field.closest(AT_FOOT)) return;
  const vv = window.visualViewport;
  if (!vv) return;
  const visH = h?.appH ?? (parseFloat(root.style.getPropertyValue("--app-h")) || vv.height);
  // Where the shell was drawn from (`h.top`, or `--vv-top` as written: a stale pan in the native app, or one past the
  // layout viewport's foot, is not where the page is).
  const viewTop = h ? h.top : parseFloat(root.style.getPropertyValue("--vv-top")) || 0;
  atRest(() => ensureFieldVisible(field, { viewTop, viewBottom: viewTop + visH, duration: ms }));
}

let frame = 0;
function later(): void {
  if (frame) return;
  frame = requestAnimationFrame(() => {
    frame = 0;
    measure();
  });
}

// Checks after a focus or a field let go: iOS can drop the visual viewport's resize (often for a `contenteditable`),
// or send it before the keyboard has moved. Each new focus or blur cancels the ones before.
let checks: ReturnType<typeof setTimeout>[] = [];
function settle(times: number[]): void {
  for (const c of checks) clearTimeout(c);
  checks = times.map((ms) => setTimeout(later, ms));
}

/** The window or the page changed (a resize, a turn, a pan, the app come back to): the layout is read as it is measured. */
function changed(): void {
  checkLayout = true;
  later();
}

/** Nothing of a keyboard's nor of a clamp's on the root, on no touch screen: told without reading the page's layout. */
const quiet = () => !touch() && !kbShown() && !nativeKb && !clamped && !root.style.getPropertyValue("--app-h");
/** No keyboard here to follow the focus: a desktop's, its viewport as last measured. Its height read lays the page out. */
const noKeys = () => quiet() && (window.visualViewport?.height ?? 0) === lastVvH;

/** A field took the focus: measured now, and again as the keyboard settles; a field already up is kept in sight. */
function focused(): void {
  if (noKeys()) return;
  const f = activeField();
  later();
  // Only a field keeps the keys: the focus handed back to a button (a sheet closing) is still a field let go, its
  // heights kept until the keys are gone or stale.
  if (!f) return;
  blurAt = 0;
  nativeEarly = false;
  // The transcript's height before any keyboard shrinks it (a touch screen's only: nothing is read on a desktop).
  const m = touch() ? document.querySelector<HTMLElement>(MSGS) : null;
  if (m && !root.hasAttribute("data-u-kb")) noteMsgs(m);
  settle([120, 300, 550]);
  // The keys, or their bar, already up (the focus moved on to the next field): its pane eased to it, briefly.
  if (root.hasAttribute("data-u-kb") || root.hasAttribute("data-u-kb-bar")) requestAnimationFrame(() => activeField() === f && seen(f, undefined, reduced() ? 0 : FIELD_MS));
}

/**
 * A desktop's blur: its height is looked at a moment later, never in the blur. A button taken off the page while it holds
 * the focus (an ask answered, the next drawn in its place) blurs in the middle of that change, and a height read there
 * laid the whole page out half changed, then again whole: 9 to 25 ms of the press.
 */
let heightCheck: ReturnType<typeof setTimeout> | undefined;
const HEIGHT_MS = 120;
function heightLater(): void {
  heightCheck ??= setTimeout(() => {
    heightCheck = undefined;
    if (!noKeys()) later();
  }, HEIGHT_MS);
}

/** A field let go: kept while the keyboard may still be up, checked as it goes. */
function blurred(): void {
  if (quiet()) return heightLater();
  // The focus moving to another field says so in its own focusin, right after.
  const at = (blurAt = now());
  blurDrawn = false;
  nativeEarly = false;
  settle([80, 250, 450]);
  // Asked for now, so it runs ahead of any measure the checks above ask for in that same frame.
  if (blurFrame && typeof cancelAnimationFrame === "function") cancelAnimationFrame(blurFrame);
  blurFrame = requestAnimationFrame(() => {
    blurFrame = 0;
    blurDrawn = true;
    // Nothing of the keyboard's left on the root (a desktop, a blur with the whole viewport): no check to come back to.
    if (blurAt !== at || !kbShown()) return;
    blurAt = now();
    clearTimeout(staleCheck);
    staleCheck = setTimeout(later, STALE_MS);
  });
}

/**
 * With the keys up on a touch screen, a tap on nothing in particular in the thread (its turns' empty room, the Desk)
 * puts them away, as a messaging app does. Never a press on anything that does something (a link, a button, a chip, a
 * field, code), a scroll (the finger moved), a long press (words being selected), or with words selected.
 */
const TAP_AWAY = ".app.r27 > .th > .msgs, .app.r27 > .th > .desk";
const TAP_KEEPS =
  "a[href], button, input, textarea, select, label, summary, details, video, audio, iframe, img, canvas, pre, code, [contenteditable]:not([contenteditable=false]), [role=button], [role=link], [role=menuitem], [role=tab], [role=checkbox], [role=switch], [role=option], [tabindex]:not([tabindex='-1']), .chip, .ich, .ech, .u-btn, .ib, .btn";
const TAP_PX = 10;
const TAP_MS = 500;
let tapFrom: { x: number; y: number; t: number; id: number } | null = null;
function tapDown(e: Event): void {
  tapFrom = null;
  const p = e as PointerEvent;
  if (p.pointerType !== "touch" || p.isPrimary === false || !root.hasAttribute("data-u-kb")) return;
  const t = p.target as Element | null;
  if (!t || typeof t.closest !== "function" || !t.closest(TAP_AWAY) || t.closest(TAP_KEEPS)) return;
  tapFrom = { x: p.clientX, y: p.clientY, t: now(), id: p.pointerId };
}
function tapUp(e: Event): void {
  const from = tapFrom;
  tapFrom = null;
  const p = e as PointerEvent;
  if (!from || p.type !== "pointerup" || p.pointerId !== from.id || !root.hasAttribute("data-u-kb")) return;
  if (Math.hypot(p.clientX - from.x, p.clientY - from.y) > TAP_PX || now() - from.t > TAP_MS) return;
  const sel = typeof getSelection === "function" ? getSelection() : null;
  if (sel && !sel.isCollapsed) return;
  const f = activeField() as HTMLElement | null;
  if (f && typeof f.blur === "function") f.blur();
}

/** The checks after the app is come back to: apart from a field's own (`checks`), which its focus put back would cancel. */
let returns: ReturnType<typeof setTimeout>[] = [];
/**
 * Back to the page (another app, the page restored, the window taking the focus): the keyboard may have gone, or come,
 * unsaid, and iOS can take most of a second to say the window's height, or leave it panned.
 */
function shown(): void {
  blurDrawn = true;
  if (!keysFramed) keysVv = "";
  keysFramed = false;
  const look = () => {
    homedPan = 0;
    changed();
  };
  look();
  for (const c of returns) clearTimeout(c);
  returns = [120, 300, 550, 900].map((ms) => setTimeout(look, ms));
}

/** A finger on the screen, now or once it is said: the media a touch screen answers to. */
const COARSE = "(any-pointer: coarse)";
/**
 * The drags of the sheets the kit does not draw (kit/sheetDrag.ts `wireSheetDrags`), wired only where a finger can
 * pull them: a touch screen. A desktop with a mouse runs no observer over the body's subtree and no `toggle` listener
 * for sheets it never shows; a window that comes to have a finger (a test's emulation, a tablet's pointer, a first
 * touch) is wired as it says so, and one whose coarse pointer goes (and was never touched) is let go of. Returns its
 * stop.
 */
function sheetDragsOnTouch(): () => void {
  let off: (() => void) | null = null;
  /** A finger has touched the screen here: wired from then on, that first press included (its sheets are wired as it
   * goes down to them, in the document's capture phase). */
  let fingered = false;
  const mq = typeof matchMedia === "function" ? matchMedia(COARSE) : null;
  const sync = () => {
    const want = touch() || fingered || !!mq?.matches;
    if (want && !off) {
      try {
        off = typeof KeyboardEvent !== "undefined" ? wireSheetDrags(document) : null;
      } catch {
        // No page to wire (a test's stand-in document).
        off = null;
      }
    } else if (!want && off) {
      off();
      off = null;
    }
  };
  const finger = () => {
    // Noted even when wired already (by a coarse pointer): a touched screen stays wired if that pointer goes.
    fingered = true;
    if (!off) sync();
  };
  mq?.addEventListener?.("change", sync);
  // (Optional calls: a test's stand-in document may have neither.)
  document.addEventListener?.("touchstart", finger, { capture: true, passive: true });
  sync();
  return () => {
    mq?.removeEventListener?.("change", sync);
    document.removeEventListener?.("touchstart", finger, { capture: true });
    off?.();
    off = null;
  };
}

/**
 * Follows the keyboard from now on. Returns its stop: every listener off and every timer cleared (for tests; the app
 * keeps it running).
 */
export function startViewport(): () => void {
  const vv = window.visualViewport;
  fullW = window.innerWidth;
  fullH = tallestNow(vv);
  if (fullW) restAt.set(fullW, fullH);
  lastVvH = vv?.height ?? 0;
  clamped = null;
  keysVv = "";
  keysFramed = false;
  homedPan = 0;
  checkLayout = true;
  const offs: (() => void)[] = [markFoot()];
  measure();
  const on = (target: EventTarget | undefined | null, type: string, fn: (e: Event) => void, opts?: AddEventListenerOptions) => {
    if (!target) return;
    target.addEventListener(type, fn, opts);
    offs.push(() => target.removeEventListener(type, fn, opts));
  };
  on(vv, "resize", changed);
  on(vv, "scroll", changed);
  on(window, "resize", () => {
    if (!activeField()) keysVv = "";
    changed();
  });
  on(window, "orientationchange", () => {
    // Turned: the height at rest is the new orientation's.
    fullW = 0;
    changed();
  });
  // A field taking the focus brings the keyboard; one letting go sends it away, which some iOS versions never say with
  // a resize: measured again as the focus lands, and as the keyboard settles or slides away.
  on(document, "focusin", focused);
  on(document, "focusout", blurred);
  on(document, "visibilitychange", () => document.visibilityState === "visible" && shown());
  on(document, "pointerdown", tapDown, { passive: true });
  on(document, "pointerup", tapUp, { passive: true });
  on(document, "pointercancel", tapUp, { passive: true });
  on(document, "scrollend", restOnceLaid, { capture: true });
  // A sheet the kit does not draw (Dismiss ask's, the boards' picker sheets) pulled down from its grab is dismissed.
  offs.push(sheetDragsOnTouch());
  on(window, "pageshow", shown);
  on(window, "focus", shown);
  on(window, "scroll", () => {
    if (window.scrollY !== 0 || window.scrollX !== 0) later();
  });
  // The native apps say their keyboard's height: what covers a web view the keyboard does not resize. The web's own
  // bridge reads the visual viewport, as this does already, and is not asked. Measured at once, not a frame later:
  // the keyboard has started to move as it is said, and the foot slides with it, for as long as it says it takes.
  const inset = (height: number, meta?: { duration?: number; bar?: boolean }) => {
    const isBar = height > 0 && meta?.bar === true;
    if (height === nativeKb && isBar === saidBar) return;
    const was = nativeKb;
    nativeKb = height;
    saidBar = isBar;
    // Said before any field has the focus (none let go either): the focus is still on its way.
    nativeEarly = height > 0 && (nativeEarly || (!blurAt && !activeField()));
    if (height > 0) endNativeClose();
    else if (was > 0) {
      // The Android app's keys gone from over a web view they never resized: the window now is its height at rest,
      // even one made shorter while a field held the focus (a taller height at rest kept from before would hold the
      // keys' heights on with the keys gone).
      const whole = nativeOverlay ? tallestNow(window.visualViewport) : 0;
      if (whole > 0) {
        fullH = whole;
        if (fullW) restAt.set(fullW, whole);
      }
      if ((root.clientHeight || window.innerHeight) >= fullH - 2) {
        nativeClosing = true;
        clearTimeout(nativeCloseEnd);
        nativeCloseEnd = setTimeout(() => {
          nativeClosing = false;
          later();
        }, NATIVE_CLOSE_MS);
      }
    }
    const d = meta?.duration;
    nativeDuration = typeof d === "number" && Number.isFinite(d) && d >= 0 ? Math.min(1000, Math.round(d)) : undefined;
    if (frame) {
      if (typeof cancelAnimationFrame === "function") cancelAnimationFrame(frame);
      frame = 0;
    }
    nativeJump = true;
    try {
      measure();
    } finally {
      nativeJump = false;
      nativeDuration = undefined;
    }
  };
  docLocked = false;
  nativeOverlay = false;
  try {
    const p = getPlatform();
    docLocked = p.kind === "ios";
    nativeOverlay = p.kind === "android";
    // The shell the app runs in, for what CSS cannot tell from a width or a pointer: an Android tablet's 3-button bar or
    // taskbar is a 48dp inset under the frame that an iPad's home indicator is not (sidebar-ux.css, the foot). Written
    // before the keyboard is asked for, so a bridge without one still says what it is.
    root.dataset.uPlatform = p.kind;
    if (p.kind === "ios" || p.kind === "android") offs.push(p.keyboard.onInset(inset));
  } catch {
    // No bridge to ask: the visual viewport alone.
  }
  // A test harness stands in for the native bridge (`__pillKeyboardInset(336)`, `__pillKeyboardInset(0, { duration: 0 })`).
  const g = globalThis as { __PILL_TEST__?: boolean; __pillKeyboardInset?: (h: number, meta?: { duration?: number; bar?: boolean }) => void };
  if (g.__PILL_TEST__) g.__pillKeyboardInset = inset;
  // Safari on iOS ignores `user-scalable=no` in a tab: its pinch is a gesture event, refused here, but in a picture or
  // a PDF open in Review (`allowZoom`). A home-screen app honours the viewport already.
  for (const type of ["gesturestart", "gesturechange"]) {
    on(document, type, (e) => (zoomable && (e.target as Element | null)?.closest?.(".rvx") ? undefined : e.preventDefault()), { passive: false });
  }
  return () => {
    clearTimeout(heightCheck);
    heightCheck = undefined;
    delete root.dataset.uPlatform;
    for (const off of offs.splice(0)) off();
    for (const c of [...checks.splice(0), ...returns.splice(0)]) clearTimeout(c);
    clearTimeout(staleCheck);
    endNativeClose();
    cancelFieldScroll();
    msgsHold?.abort();
    endLead();
    if (frame && typeof cancelAnimationFrame === "function") cancelAnimationFrame(frame);
    if (blurFrame && typeof cancelAnimationFrame === "function") cancelAnimationFrame(blurFrame);
    frame = blurFrame = 0;
    blurDrawn = true;
  };
}

let zoomable = false;
/** The page is held at its own size while a field is typed in, though the file open may be pinched (`guardFieldZoom`). */
let held = false;
let unguard: (() => void) | null = null;
const FIXED = "maximum-scale=1, user-scalable=no";
const SCALABLE = "maximum-scale=5, user-scalable=yes";
/** What is typed in: a field iOS would zoom the page into on focus, were the page free to scale. */
const TYPED = "input:not([type=checkbox],[type=radio],[type=range],[type=color],[type=file],[type=button]),textarea,select,[contenteditable]:not([contenteditable=false])";
/** How long after a tap or a key the page stays held for a field one of them opens (a cell's editor, a note's box). */
const HOLD_MS = 700;

/** The viewport as `zoomable` and `held` have it, written only when it changes. */
function drawScale(): void {
  const meta = document.querySelector<HTMLMetaElement>('meta[name="viewport"]');
  if (!meta) return;
  const rest = meta.content.replace(/,?\s*maximum-scale=[^,]*/g, "").replace(/,?\s*user-scalable=[^,]*/g, "");
  const next = `${rest}, ${zoomable && !held ? SCALABLE : FIXED}`;
  if (meta.content !== next) meta.content = next;
}

/**
 * While a file that may be pinched is open: iOS zooms the page into a field under 16px as it takes focus, wherever the
 * page may scale, and fields keep their own type (design/app.css). It reads the viewport as the focus lands, before the
 * page hears of it, so the page is held from what comes first: a press on a field, a tap let go, a key. It is let go once
 * no field has the focus. A page already pinched closer is left as it is, never thrown back to its own size.
 */
function guardFieldZoom(): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const typing = () => !!document.activeElement?.matches(TYPED);
  const pinched = () => (window.visualViewport?.scale ?? 1) > 1.01;
  const settle = () => {
    clearTimeout(timer);
    timer = setTimeout(() => {
      if (typing()) return;
      held = false;
      drawScale();
    }, HOLD_MS);
  };
  const hold = () => {
    if (!held && pinched()) return;
    held = true;
    drawScale();
    settle();
  };
  const onDown = (e: Event) => {
    if ((e.target as Element | null)?.closest?.(TYPED)) hold();
  };
  const o = { capture: true, passive: true } as const;
  document.addEventListener("pointerdown", onDown, o);
  document.addEventListener("pointerup", hold, o);
  document.addEventListener("keydown", hold, o);
  document.addEventListener("focusin", onDown, o);
  document.addEventListener("focusout", settle, o);
  return () => {
    clearTimeout(timer);
    document.removeEventListener("pointerdown", onDown, o);
    document.removeEventListener("pointerup", hold, o);
    document.removeEventListener("keydown", hold, o);
    document.removeEventListener("focusin", onDown, o);
    document.removeEventListener("focusout", settle, o);
    held = false;
  };
}

/**
 * A picture or a PDF open in Review can be pinched closer; nothing else in the app zooms. Off again, the page is put
 * back at its own size.
 */
export function allowZoom(on: boolean): void {
  zoomable = on;
  unguard?.();
  unguard = on && typeof document.addEventListener === "function" ? guardFieldZoom() : null;
  drawScale();
  if (!on) later();
}

/**
 * The pane's width inside the desktop frame (spec 3.2; ruling 4): the main pane beside the sidebar, which changes as the
 * sidebar is dragged or folded while the window stays as it is. Written on the app as `--pane-w`, and read here by a
 * screen that has to decide in code; a layout rule reads its own root's container instead. 0 until a pane is measured.
 */
const [paneWidth, setPaneWidth] = createSignal(0, { ownedWrite: true });
export { paneWidth };

/**
 * The widths the thread pane (`.th`, on every surface, a phone's included) and the sidebar's head (`.sh`, beside a
 * sidebar) are read at, where neither is a query container any more (WebKit restyles a query container's whole subtree
 * each time it resizes: every frame of a drag of the sidebar's edge, waves/active #30331; and clamps its scroller upward
 * while a turn streams in, itm_01MADGC702TKDTENNP4TVFYRE7). Each token holds while its content box's width is as it
 * says (`lt` under, `le` at most, `ge` at least, `gt` over that many px), as the container query it stands for read it;
 * the CSS names them in `[data-pw~="..."]`. A rule's own step lives in its sheet: one added there is added here. Inbox's
 * pane (`.main.akn`) and its list (`.akn-l`) are read the same way beside a sidebar (`ge600`, `ge900`, `le639.98`,
 * `le899.98`, `ge640`).
 */
export const PANE_TOKENS = ["le460", "le520", "ge640", "lt212", "lt236", "ge600", "ge900", "le639.98", "le899.98", "le359.98", "le389.98", "le479.98", "le499.98"] as const;

/** The tokens that hold at a content box `w` px wide, in `PANE_TOKENS` order, space separated. */
export function paneTokens(w: number): string {
  return PANE_TOKENS.filter((t) => {
    const n = Number(t.slice(2));
    const op = t.slice(0, 2);
    return op === "lt" ? w < n : op === "le" ? w <= n : op === "gt" ? w > n : w >= n;
  }).join(" ");
}

/**
 * The heights a thread pane is read at under its header (one or two lines of title, as measured), as `PANE_TOKENS` are its
 * widths: a phone's with the keys up, where what stands at its foot no longer fits over the composer (thread-unified.css
 * `.th-foot`, whose sums they are). `[data-ph~="..."]`.
 */
export const PANE_HEIGHTS = ["lt205", "lt250", "lt297", "lt342"] as const;

/** The tokens that hold with `h` px under the header, in `PANE_HEIGHTS` order, space separated. */
export function paneHeights(h: number): string {
  return PANE_HEIGHTS.filter((t) => h < Number(t.slice(2))).join(" ");
}

/** Where a thread pane stands, for the marks it was last given there: its place in a split, and the side region beside it. */
type PanePlace = { split?: string | null; dl?: string | null; lin?: string | null };
const placeKey = (p: PanePlace) => `${p.split ?? ""}|${p.dl ?? ""}|${p.lin ?? ""}`;
/** The marks each place's thread pane had last (`watchPane`), for the next one drawn there (`seedPane`). */
const lastMarks = new Map<string, { pw: string; ph: string; h: string; top: string }>();
/** Every pane marked as it stands now (`watchPane`): the keys' own write asks it, or what they slide would be measured in
 * a layout its marks change a moment later, at the ResizeObserver's step. */
let markPanes: (() => void) | undefined;
const marksHeard = new Set<(panes: readonly Element[]) => void>();
/** Told each time panes' marks are read again (which), once they are written: what draws by the room they leave (thread/footRoom.ts)
 * is brought up to date there, before the open lists are measured and before anything slides. Its undo. */
export function onPaneMarks(fn: (panes: readonly Element[]) => void): () => void {
  marksHeard.add(fn);
  return () => void marksHeard.delete(fn);
}

/**
 * Gives a thread pane the marks the last one in its place had, as it is made (its `ref`, before it is in the page), so
 * its turns are styled once: a pane that mounts without them is styled whole when it is first measured, and whole again
 * once `watchPane` has written them (some 4,000 elements on a long thread). `watchPane` still measures it before the
 * frame is drawn, and writes only what differs: after a resize, or the first pane drawn, which has nothing to go by.
 */
export function seedPane(el: HTMLElement, place: PanePlace = {}): void {
  const m = lastMarks.get(placeKey(place));
  if (!m) return;
  el.setAttribute("data-pw", m.pw);
  if (m.ph) el.setAttribute("data-ph", m.ph);
  el.style.setProperty("--th-h", m.h);
  el.style.setProperty("--th-top", m.top);
}

/** A part of a thread pane, by its class: one of its own children (never a search of all its turns hold). */
const partOf = (el: Element, name: string) => {
  for (let c = el.firstElementChild; c; c = c.nextElementSibling) if (c.classList.contains(name)) return c;
  return null;
};

/** An element's content box, as a container query and a ResizeObserver read it (no transforms on these), and how far down
 * a thread pane's header reaches in it: a title takes one line or two. */
function contentBox(el: Element): { width: number; height: number; top?: number } {
  const r = el.getBoundingClientRect();
  const s = getComputedStyle(el);
  const px = (v: string) => parseFloat(v) || 0;
  const head = el.classList.contains("th") ? partOf(el, "thh") : null;
  return {
    width: Math.max(0, r.width - px(s.paddingLeft) - px(s.paddingRight) - px(s.borderLeftWidth) - px(s.borderRightWidth)),
    height: Math.max(0, r.height - px(s.paddingTop) - px(s.paddingBottom) - px(s.borderTopWidth) - px(s.borderBottomWidth)),
    top: head ? Math.max(0, head.getBoundingClientRect().bottom - r.top - px(s.paddingTop) - px(s.borderTopWidth)) : undefined,
  };
}

/**
 * Measures the pane: `app` is the frame; the pane is its `.main` or `.th`, whichever is drawn, and a split (Wave N12)
 * draws two `.th` side by side, each its own: `paneWidth` is the first's. It gives every thread pane, on every surface,
 * and beside a sidebar (not a phone, `.phn`) the sidebar's head, Inbox's pane (`.main.akn`) and Inbox's list (`.akn-l`)
 * too, what their container queries read before: the width as tokens (`data-pw`, `PANE_TOKENS`) and the thread pane's
 * height as `--th-h`, its header's as `--th-top`, what is left under that as tokens (`data-ph`, `PANE_HEIGHTS`) and the
 * height its open foot lists take as `--th-lists`; each written only when it changes, so a drag between two steps writes
 * none. A phone's thread pane is no query container either: WebKit's two-pass container query layout clamps a container's scroller upward
 * while a turn streams in (`.msgs.scrollTop`, unpinning the follow: itm_01MADGC702TKDTENNP4TVFYRE7). A phone's head and
 * Inbox keep their containers and none of these. They land at the ResizeObserver's step: before the frame is painted,
 * but after a script that resizes and measures in the same task (which still sees the previous step). A side region coming
 * or going (`data-dl`, `data-lin`, `--dl-w`: the pane's end padding) marks the pane at once instead: the thread puts it
 * there from its own ResizeObserver on the pane (thread/ThreadLayout.tsx), and a size changed at that step is told only
 * in the next frame, after one drawn with the old tokens. So does the split's share (`--sp-r`, on each pane's style),
 * which its host's own ResizeObserver moves (shell/SplitWorkspace.tsx). Returns its stop.
 */
export function watchPane(app: HTMLElement): () => void {
  if (typeof ResizeObserver === "undefined") return () => undefined;
  // Every pane the frame draws (`.app.r27 > .main`, `> .th`): one, or a thread's two side by side (Wave N12,
  // shell/SplitWorkspace.tsx), each marked from its own box. The first is the one whose width `paneWidth` tells.
  const panes = new Set<Element>();
  let first: Element | null = null;
  let head: Element | null = null;
  let list: Element | null = null;
  // Written only when the whole pixel changes: a drag of the sidebar resizes the pane every frame, and a write of the
  // same width would still restyle the frame and wake every reader of `paneWidth`.
  let prevW = -1;
  let wide = !app.classList.contains("phn");
  // The thread panes whose marks are their own, measured once at least: never those a new one is seeded with (`seedPane`).
  const measured = new WeakSet<Element>();
  // Their headers, feet and composers, watched too: a title goes to two lines, a list opens, a strip comes over the box,
  // and the pane is as tall as it was.
  const parts = new WeakSet<Element>();
  const mark = (el: Element, box: { width: number; height: number; top?: number }) => {
    if (!(el instanceof HTMLElement)) return;
    // A thread pane is marked on a phone too (it is no query container there either, app.css); the head and Inbox's
    // pane and list keep their containers on a phone and carry no marks.
    if (!wide && !el.classList.contains("th")) {
      if (el.hasAttribute("data-pw")) el.removeAttribute("data-pw");
      if (el.style.getPropertyValue("--th-h")) el.style.removeProperty("--th-h");
      return;
    }
    // A main pane is still a query container, but for Inbox's (`.main.akn`) and its list (`.akn-l`, um-needs): two
    // nested containers WebKit restyled whole on every frame of a drag, 21-33 ms against 8 without them
    // (itm_01MABD430GWDPC81YJH8SYYW1D). Every other main pane's steps are still read by its own queries.
    if (el.classList.contains("main") && !el.classList.contains("akn")) return;
    const tokens = paneTokens(box.width);
    if (el.getAttribute("data-pw") !== tokens) el.setAttribute("data-pw", tokens);
    if (el.classList.contains("th")) {
      measured.add(el);
      const h = `${Math.round(box.height * 100) / 100}px`;
      if (el.style.getPropertyValue("--th-h") !== h) el.style.setProperty("--th-h", h);
      const top = `${Math.round((box.top ?? 0) * 100) / 100}px`;
      if (el.style.getPropertyValue("--th-top") !== top) el.style.setProperty("--th-top", top);
      const ph = paneHeights(box.height - (box.top ?? 0));
      if ((el.getAttribute("data-ph") ?? "") !== ph) {
        if (ph) el.setAttribute("data-ph", ph);
        else el.removeAttribute("data-ph");
      }
      lastMarks.set(placeKey({ split: el.getAttribute("data-split-role"), dl: el.getAttribute("data-dl"), lin: el.getAttribute("data-lin") }), { pw: tokens, ph, h, top });
    }
  };
  const width = (px: number) => {
    const w = Math.round(px);
    if (w === prevW) return;
    prevW = w;
    setPaneWidth(w);
    app.style.setProperty("--pane-w", `${w}px`);
  };
  const isThread = (el: Element) => el.classList.contains("th");
  // Read as they stand now, every pane before any is written: two share the room, and the first's `--pane-w` moves on
  // every frame of a divider's drag, so writing it between the reads would cost the second's one more style pass. A pane
  // taken out of the page has no size to tell: `find` lets go of it.
  const measure = (ps: Iterable<Element>) => {
    const read = [...ps].filter((p) => p.isConnected).map((p) => ({ p, box: contentBox(p) }));
    for (const { p, box } of read) {
      mark(p, box);
      if (p === first) width(box.width);
    }
    const threads = read.map(({ p }) => p).filter(isThread);
    if (!threads.length) return;
    for (const p of threads) {
      for (const part of [partOf(p, "thh"), partOf(p, "th-foot"), partOf(p, "cmp")]) {
        if (!part || parts.has(part)) continue;
        parts.add(part);
        ro.observe(part);
      }
    }
    for (const fn of marksHeard) fn(threads);
    for (const p of threads) lists(p as HTMLElement);
  };
  // What an open list in the thread's foot really takes (0: none, or none drawn), for the draft's own cap (app.css): read
  // once the pane's marks have capped it.
  const lists = (el: HTMLElement) => {
    const open = partOf(el, "th-foot")?.querySelectorAll(".th-qnext-l, .tray-l") ?? [];
    let h = 0;
    for (const l of open) h += l.getBoundingClientRect().height;
    const now = h ? `${Math.round(h * 100) / 100}px` : "";
    if (el.style.getPropertyValue("--th-lists") === now) return;
    if (now) el.style.setProperty("--th-lists", now);
    else el.style.removeProperty("--th-lists");
  };
  const ro = new ResizeObserver((entries) => {
    const again = new Set<Element>();
    // WebKit tells the size it saw when it gathered the step's changes. An observer told before this one may have
    // moved the pane's padding since (the thread's own, the split's host): a thread pane is read again.
    measure(entries.map((e) => e.target).filter(isThread));
    for (const e of entries) {
      if (isThread(e.target)) continue;
      // A part of a pane: its pane is read again; one taken out of the page (another drawn in its place), every pane.
      if (parts.has(e.target)) {
        const pane = e.target.parentElement;
        for (const p of pane && panes.has(pane) ? [pane] : pane ? [] : panes) again.add(p);
        continue;
      }
      const box = e.contentBoxSize?.[0] ? { width: e.contentBoxSize[0].inlineSize, height: e.contentBoxSize[0].blockSize } : { width: e.contentRect.width, height: e.contentRect.height };
      mark(e.target, box);
      if (e.target === first) width(e.contentRect.width);
    }
    if (again.size) measure(again);
  });
  // What moves a thread pane's padding, its place in a split or its share of one (`--sp-r`, on its style), without
  // waiting for the ResizeObserver (above). A mark written here changes no padding, so what it tells in turn writes
  // nothing.
  const sides = new MutationObserver((records) => {
    measure([...new Set(records.map((r) => r.target as Element))].filter((p) => panes.has(p)));
  });
  const find = () => {
    const phoneNow = app.classList.contains("phn");
    const turned = wide === phoneNow;
    wide = !phoneNow;
    // Never the Inbox's list kept out of sight (App.tsx `inboxKept`): it has no width to tell, and keeps the tokens it had.
    const now = [...app.querySelectorAll(":scope > .main:not([hidden], [data-parked]), :scope > .th:not([data-parked])")];
    const sh = app.querySelector(":scope > .sh");
    const akn = app.querySelector(":scope > .main.akn:not([hidden]) > .akn-l");
    // Marked at once, before the frame is drawn: a pane or a head drawn anew never shows a frame without its tokens. A
    // thread's put back from out of sight (Thread.tsx `parked`) has its own still: read here, all of it would be laid out
    // now, and once more for the frame. Its observer tells its size once the frame's own layout is done, before it is painted.
    const back = new Set(now.filter((p) => !turned && !panes.has(p) && measured.has(p)));
    for (const p of now) if ((!panes.has(p) || turned) && !back.has(p)) mark(p, contentBox(p));
    if (sh && (sh !== head || turned)) mark(sh, contentBox(sh));
    if (akn && (akn !== list || turned)) mark(akn, contentBox(akn));
    for (const p of panes) {
      if (now.includes(p)) continue;
      ro.unobserve(p);
      panes.delete(p);
    }
    for (const p of now) {
      if (panes.has(p)) continue;
      panes.add(p);
      ro.observe(p);
      if (p.classList.contains("th")) sides.observe(p, { attributes: true, attributeFilter: ["data-dl", "data-lin", "data-split-role", "style"] });
    }
    // The first pane changed (a screen drawn anew, two panes swapped): its width is told now, as its observer may have
    // nothing new to say.
    const lead = now[0] ?? null;
    if (lead !== first) {
      first = lead;
      if (lead && !back.has(lead)) width(contentBox(lead).width);
    }
    if (sh !== head) {
      if (head) ro.unobserve(head);
      head = sh;
      if (sh) ro.observe(sh);
    }
    if (akn !== list) {
      if (list) ro.unobserve(list);
      list = akn;
      if (akn) ro.observe(akn);
    }
  };
  // The pane is drawn anew as the screen changes, or a thread's kept one is put back (`data-screen`, written with each
  // screen: no part of the frame comes or goes then): the one shown is found again. A turn to a phone or from one (the
  // frame's `phn`) takes the head's and Inbox's tokens off or puts them back; a thread pane keeps its own.
  const mo = new MutationObserver(find);
  mo.observe(app, { childList: true, attributes: true, attributeFilter: ["class", "data-screen"] });
  find();
  const all = () => measure(panes);
  markPanes = all;
  return () => {
    if (markPanes === all) markPanes = undefined;
    mo.disconnect();
    sides.disconnect();
    ro.disconnect();
  };
}
