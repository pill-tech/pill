// Settings → Integrations, the sign-in sheet: an extension in the member's own browser, paired with the tool on the
// same machine (`extension_pair`, Your Browser; INTEGRATIONS_UNIFIED_SPEC 6.8, rulings 35, 38, 39, 40, 41, 44; the
// preview's `int-3-setup-kinds-5.js`).
//
// Two halves, which are the frame's own stages:
//   idle      Decide. Which browser (the manifest's `stores[]`, hinted by the browsers the machine has seen), the
//             manifest's own words on what agents can then do (the first, which the member agrees to, in the text
//             colour), the entry it is told apart from, "Can do", and the frame's "Runs on", which starts on the
//             machine the member is at. "Continue" is the consent: it adds the tool to that machine.
//   working   Set up, live: three rows (Extension, Pairing, Test) that turn over as the machine answers, polled every
//             `verify_poll_ms`. "Connect" stays off until the test has passed.
//   done      The frame's last step: "Connected to Chrome on Sam's MacBook Pro.", the name offered ("Chrome", then
//             "Chrome 2"), and who can use it so far.
// Not at that machine (another is chosen, a phone, or no proof that this screen is on it: Ruling 44): the same words,
// "Open Pill on Mac Studio to connect its Chrome." under "Runs on", and no primary. Where this app cannot prove which
// machine it is on at all (no desktop host-proof bridge), it sends the member to Pill's desktop app on that machine
// ("Pair Chrome from Pill's desktop app on Mac Studio."), and it never pretends to have checked.
//
// The profile is bound to the browser that answered by the record's own fields, and only those (`browser_id`,
// `browser_app`, `browser_name`): "Pair again" replaces that browser's pairing, revoking names it, and whether it answers
// is what the machine's checklist and tests say, never a field of the row.
//
// Every step names its profile (Track 1's `owners_profile`: with 2+ browsers an unnamed step is refused, and the hub
// finds the machine through the profile, else the connection's `default_node`). "Pair again" names the browser's own;
// a new browser's profile is made on the chosen machine at "Continue", with the connection where there is none, before
// the tool is added or the machine polled, and bound to the browser that answered at "Connect". Called off, the frame
// takes back both, after the helper's own cancel (which names that profile) is done.
//
// The pairing link holds a secret that works once. It is never drawn, logged or kept here: the machine puts it on its
// own clipboard, or `copyPairLink` puts the one the hub handed over on this screen's clipboard and lets it go.

import { Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Btn, Note, Spin, toast } from "../../kit";
import { focusAdrift } from "../../shell/focusBack";
import { LRow, LRows } from "../DetailParts";
import { Within, asPart } from "../Within";
import { Apart } from "./parts";
import { browserAppOf, browserIdOf, copyPairLink, dropPairLink, hostProof, hostProofOffered, hubHereKnown, hubHereWaitMs, hubIsHere, install, integrationRows, noteTested, pairPoll, pairStep, profileUpdate, profilesOf } from "./api";
import { count, profileMachine, said as saidList, savedLabel } from "./catalog";
import { SettingUp, Wait, clock } from "./SetupFields";
import { DIA, answeredOther, storeNamed, unsureWhich } from "./browserPick";
import { freeName } from "./SetupSheet";
import type { Setup } from "./SetupSheet";
import type { PairStatus, RawStore } from "./types";
import "../../i18n/catalogs/en/settingsInline";
import { t } from "../../i18n/t";

/** `{browser}` and `{machine}` filled in a manifest's sentence. */
export const fillWords = (text: string | undefined, vars: { browser: string; machine: string }): string =>
  (text ?? "").replace(/\{(browser|machine)\}/g, (_, k: "browser" | "machine") => vars[k]);

/** Ruling 44 (and ruling 5 of #10026): where to finish, when the member is not at the machine. */
export const awaySays = (machine: string, browser: string): string => t("settingsInline.extensionPairSetup.openPillConnect", { machine, browser });

/**
 * Ruling 44, where this app cannot prove which machine it is on at all (no desktop host-proof bridge): pairing cannot
 * start here, and the sheet says why rather than send the member to a machine where it could not start either. A
 * browser already paired is still tested and revoked from here.
 */
export const appSays = (machine: string, browser: string): string => t("settingsInline.extensionPairSetup.pairPillsDesktopApp", { browser, machine });

/**
 * Whether the hub turned a step away because this screen is not on the machine (Ruling 44: its own sentence, or the
 * machine's `not_on_host`). Of a step's failures only that one is said as where to finish: the rows are drawn at the
 * machine alone, so any other is said as the step that did not work.
 */
export const refusedElsewhere = (reason: string): boolean => /^\s*(?:not_on_host\b|open pill on .+ to connect its browser\b)/i.test(reason);

/**
 * The machine's own words for a store page or a pairing link that did not come, saying no more than that: the row says
 * it in the app's language instead, and to try again. One that says why (`the helper could not make a pairing link:
 * <why>`) is said as it is.
 */
export const saysNoWhy = (reason: string): boolean => /^\s*(?:\S+ did not open the store page|the store page did not open|the helper (?:printed no|could not make a) pairing link)\.?\s*$/i.test(reason);

/** The fields a paired browser's profile keeps, and only those (Track 1's `BOUND_BROWSER_FIELDS`). */
export function boundFields(b: { browser_id?: string; app?: string; name?: string }): Record<string, string> {
  return { ...(b.browser_id ? { browser_id: b.browser_id } : {}), ...(b.app ? { browser_app: b.app } : {}), ...(b.name ? { browser_name: b.name } : {}) };
}

/** Ruling 38: the browser that answered is not the one chosen. Said once. */
export const answeredSays = (answered: string, chosen: string): string => t("settingsInline.extensionPairSetup.answeredNot", { answered, chosen });

/** The store a browser's name or app names, where one does: exactly, else the longest a name holds (`storeNamed`). */
export const storeOf = (stores: readonly RawStore[], name: string | undefined): RawStore | undefined => storeNamed(stores, name);

/** The browsers the machine has seen, in words: "Chrome is on this machine.", "Chrome and Edge are on this machine." */
export function detectedSays(stores: readonly RawStore[], detected: readonly string[]): string {
  const names = [...new Set(detected.map((d) => storeOf(stores, d)?.name).filter((n): n is string => !!n))];
  if (!names.length) return "";
  return t(names.length === 1 ? "settingsInline.extensionPairSetup.machine.one" : "settingsInline.extensionPairSetup.machine.many", { saidList: saidList(names) });
}

/** A browser as the machine's checklist lists it. */
type Listed = NonNullable<PairStatus["browsers"]>[number];

/**
 * Whether a browser that answered is another than the one chosen (Ruling 38, `answeredOther`): by the store its app or
 * name names, else by its name alone.
 */
export function isOther(stores: readonly RawStore[], chosen: RawStore | undefined, b: { name: string; app?: string }): boolean {
  if (!chosen || !b.name) return false;
  const match = storeOf(stores, b.app || b.name);
  return match ? answeredOther(chosen.browser, { id: match.browser, name: b.app || b.name }) : b.name.toLowerCase() !== chosen.name.toLowerCase();
}

/** The browsers whose pairing the machine keeps: every one it lists, closed ones too, else those that answer paired. */
export const pairedIn = (s: PairStatus): string[] => s.paired_ids ?? (s.browsers ?? []).flatMap((b) => (b.paired && b.browser_id ? [b.browser_id] : []));

/**
 * The pairings left behind: kept by the machine, held by no profile (`held`), and not this setup's own (`own`, one it
 * made before Connect failed). Until this setup has made a link (`linked`) every such one is, whenever it is first
 * seen; after it, a browser newly paired is the answer. One the machine lets go of is left behind no more, so the same
 * browser paired again answers.
 */
export function leftBehind(was: readonly string[], s: PairStatus, o: { linked: boolean; own?: string; held: readonly string[] }): string[] {
  return pairedIn(s).filter((id) => id !== o.own && !o.held.includes(id) && (!o.linked || was.includes(id)));
}

/**
 * The browser that answered and is not one a profile already holds: the one this setup pairs. `known`: the browser
 * ids the integration's other profiles hold (a second browser on the same machine is a new profile). Several may
 * answer at once (the extension is in each of them, and the helper lists every one that has it). `left`: those paired
 * by an earlier setup (`leftBehind`), which never answer, whatever they are called: nobody pasted this one's link into
 * them, and a helper names Brave "chrome" too. Of the rest, in order: the one chosen, paired; another, paired (the link
 * was pasted there: Ruling 38); the one chosen, not paired yet. Another that only has the extension has answered
 * nothing: the one chosen is still waited for, its store page still offered. `unsure`: one that may be another by its
 * name alone, taken only where no other answers.
 */
export function newcomer(s: PairStatus, known: readonly string[], pick: { other?: (b: Listed) => boolean; left?: readonly string[]; unsure?: (b: Listed) => boolean } = {}): Listed | undefined {
  const other = pick.other ?? (() => false);
  const unsure = pick.unsure ?? (() => false);
  const fresh = (s.browsers ?? []).filter((b) => !b.browser_id || (!known.includes(b.browser_id) && !pick.left?.includes(b.browser_id)));
  return fresh.find((b) => b.paired && !other(b)) ?? fresh.find((b) => b.paired) ?? fresh.find((b) => !other(b) && !unsure(b)) ?? fresh.find((b) => !other(b));
}

type Test = "" | "run" | "ok" | "bad";

/** The kind's body for the frame: the first half at `idle` (and `failed`), the rows at `working`. */
export function ExtensionPairSetup(props: { x: Setup }): JSX.Element {
  const x = props.x;
  const e = x.entry;
  const ep = x.way.extension_pair ?? {};
  const stores = ep.stores ?? [];
  const label = ep.stores_label ?? t("settingsInline.profile.browser");
  const tool = ep.extension_name ?? e.runs.name ?? e.name;
  const ttl = ep.pair_ttl_secs ?? 300;
  const pollMs = ep.verify_poll_ms ?? 2000;
  const rows = integrationRows();
  const again = x.again;
  /**
   * The browsers other profiles hold. This sheet's own profile (`pid`) is left out: Connect binds its browser before the
   * sheet's last write, and where that is refused the browser answers again, or is let go for another one chosen (#81406).
   */
  const known = () =>
    profilesOf(rows.profiles(), e.id)
      .filter((p) => p.id !== pid)
      .map((p) => browserIdOf(p))
      .filter(Boolean);

  /** Every browser a profile holds, the one paired again included: no pairing of theirs is left behind. */
  const holding = () => [...known(), browserIdOf(again)].filter(Boolean);

  const firstStore = storeOf(stores, browserAppOf(again) || again?.name) ?? stores[0];
  // Your Browser's sheet keeps the choice and the machine's browsers itself (`Setup.unified`), so they outlive a swap to
  // Dia's body and back; any other extension's sheet keeps its own.
  const uni = again ? undefined : x.unified;
  const [ownBrowser, setOwnBrowser] = createSignal(firstStore?.browser ?? "", { ownedWrite: true });
  const browser = (): string => {
    const p = uni?.pick();
    return p && p !== DIA.id ? p : ownBrowser();
  };
  const setBrowser = (id: string) => (uni ? uni.choose(id) : setOwnBrowser(id));
  const [chosen, setChosen] = createSignal(!!again, { ownedWrite: true });
  const [ownDetected, setDetected] = createSignal<string[]>([], { ownedWrite: true });
  const detected = (): string[] => (uni ? uni.detected() : ownDetected());
  const store = () => stores.find((s) => s.browser === browser()) ?? stores[0];
  // Ruling 38: the browser that answered, where it is not the one chosen. The setup goes on under its name.
  const [answered, setAnswered] = createSignal("", { ownedWrite: true });
  const [asked, setAsked] = createSignal("", { ownedWrite: true });
  const name = () => answered() || store()?.name || label;
  // Ruling 44: the screen's proof that it is on the machine. Without it the steps cannot run from here.
  const offered = hostProofOffered();
  const [proof, setProof] = createSignal<boolean | null>(offered ? null : false, { ownedWrite: true });
  if (offered) void hostProof().then((p) => setProof(!!p));
  // The workspace `hubIsHere` reads, asked for as the sheet opens (warm): the proof goes to this machine's own hub
  // alone, so the rows run from here only once the hub this screen is connected to is known to be it.
  if (offered) hubHereKnown();
  // Latched once known: a later catch-up (the hub restarting, a wake, a reconnect) leaves the last answer shown rather
  // than taking the rows away mid-setup. `pairStep` still asks `hubIsHereSoon` before the proof goes anywhere.
  const hubHere = createMemo<boolean | null>((prev) => (hubHereKnown() ? hubIsHere() : (prev ?? null)));
  const at = () => offered && x.here() && hubHere() === true && proof() === true;
  // Finding out is bounded by the wait a step gives the workspace (`hubIsHereSoon`): offline, or before a large
  // workspace's first full catch-up, the note on where to finish shows then, and goes once the rows can run here.
  const [waited, setWaited] = createSignal(false, { ownedWrite: true });
  const waiting = setTimeout(() => setWaited(true), hubHereWaitMs());
  onCleanup(() => clearTimeout(waiting));
  /** Still finding out whether the steps can run from here: neither half known false, one not known yet, not for long. */
  const finding = () => offered && x.here() && !waited() && proof() !== false && hubHere() !== false && (proof() === null || hubHere() === null);
  /** Where to finish, when it is not here: the app (no proof can be given from a web page), or the machine. */
  const elsewhere = () => (offered ? awaySays(x.hostName(), name()) : appSays(x.hostName(), name()));

  // Where the setup stands.
  const [added, setAdded] = createSignal(false, { ownedWrite: true });
  const [opened, setOpened] = createSignal(false, { ownedWrite: true });
  const [seen, setSeen] = createSignal(!!again, { ownedWrite: true });
  /** An extension answers that may be the chosen browser's or another's (`unsureWhich`): never said to be connected. */
  const [maybe, setMaybe] = createSignal(false, { ownedWrite: true });
  const [until, setUntil] = createSignal(0, { ownedWrite: true });
  const [held, setHeld] = createSignal(false, { ownedWrite: true });
  const [over, setOver] = createSignal(false, { ownedWrite: true });
  const [paired, setPaired] = createSignal(false, { ownedWrite: true });
  const [test, setTest] = createSignal<Test>("", { ownedWrite: true });
  const [testWhy, setTestWhy] = createSignal("", { ownedWrite: true });
  const [rowWhy, setRowWhy] = createSignal("", { ownedWrite: true });
  const [browserId, setBrowserId] = createSignal(browserIdOf(again), { ownedWrite: true });
  /** The browser's app as the machine named it ("Google Chrome"), from the checklist. */
  const [app, setApp] = createSignal(browserAppOf(again), { ownedWrite: true });
  /** The link this screen holds (Ruling 44's fallback), while it works: a second press copies it again. */
  const [local, setLocal] = createSignal(false, { ownedWrite: true });
  /**
   * "Continue" was pressed. It stays set through `x.finish`, whose last write may still be called off (Cancel, "Back") or
   * refused: the pairing is then cancelled on the machine too (#54904). A finished sheet never asks for that.
   */
  let started = false;
  /** "Back" called the pairing off and took its rows back: a close has nothing more to cancel until Continue. */
  let backedOut = false;
  let toolAdded = false;
  /** Whether the connection was there before this sheet: read once, at the first "Continue". */
  let hadConn: boolean | undefined;
  /** The profile every step names: the browser paired again, or the new one made at "Continue". */
  let pid = again?.id ?? "";
  /** The browser chosen at "Continue" (`browser()` follows the one that answered). */
  let asking: RawStore | undefined = firstStore;
  /** The pairings left behind by an earlier setup (`leftBehind`), and whether this try has made a link of its own. */
  let left: string[] = [];
  let linked = false;
  /** The helper says whose pairings it keeps: a read that could not ask it changes nothing of what was left behind. */
  let lists = false;
  /** Every browser this sheet paired: let go when it is called off. The last of them answers again for its own browser. */
  const made = new Set<string>();
  let own: { id: string; store?: string } | undefined;
  /** The reads of the machine, in turn: one asked before the newest answered (or before a pairing was let go) says nothing. */
  let asks = 0;
  let newest = 0;
  /** The browsers that answered before this setup opened the store page: one that comes after it is the one chosen. */
  let early = new Set<string>();
  const named = (): { profile?: string } => (pid ? { profile: pid } : {});
  const list = () => document.querySelector<HTMLElement>(".um-int-sheet .um-int-pairrows") ?? undefined;

  const reset = () => {
    setAdded(false);
    setOpened(false);
    setSeen(!!again);
    setMaybe(false);
    setUntil(0);
    setHeld(false);
    setOver(false);
    setPaired(false);
    setTest("");
    setTestWhy("");
    setRowWhy("");
    setAnswered("");
    setAsked("");
    setLocal(false);
    setBrowserId(browserIdOf(again));
    setApp(browserAppOf(again));
    dropPairLink();
  };
  const rowsOn = () => x.stage() === "working";
  /** Whether the note over the rows is the store's: it goes with the store's button, once the extension answers. */
  let storeWhy = false;
  /** A step that failed: its line over the rows, and said aloud, as one that worked is (`step`). */
  const rowFailed = (line: string, ofStore = false) => {
    storeWhy = ofStore;
    setRowWhy(line);
    x.say(line);
  };
  /** A refused step's line: where to finish (Ruling 44), the hub's or the machine's own why, else `line`. */
  const stepSays = (reason: string, line: string): string => (refusedElsewhere(reason) ? elsewhere() : saysNoWhy(reason) ? line : x.words(reason, line));
  const secs = () => Math.max(0, Math.round((until() - x.now()) / 1000));

  /**
   * A row turned over: said once, and the focus follows only where its button went. One still there keeps it: with the
   * store's button and the link's both shown, "Copy link" never hands the next press to the store. Safari focuses no
   * button it presses, so the focus may be on the sheet's box with both there: the last row's button is the step come to.
   */
  const step = (tell: string) => {
    x.say(tell);
    requestAnimationFrame(() => {
      const sheet = document.querySelector<HTMLElement>(".um-int-sheet");
      // The sheet's own box is no button of a row: the window takes the focus there as the one that held it goes.
      if (!focusAdrift(sheet)) return;
      const next = [...(list()?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") ?? [])].at(-1);
      const pri = sheet?.querySelector<HTMLButtonElement>(".u-sheet-f .u-btn.pri:not(:disabled)");
      (next ?? pri ?? sheet)?.focus({ preventScroll: true });
    });
  };

  // ---------------------------------------------------------------- the machine's answers
  const poll = async () => {
    const gen = x.gen();
    const ask = ++asks;
    const a = await pairPoll(e.id, pid || undefined);
    if (!x.live(gen) || !a.ok || ask < newest) return;
    newest = ask;
    const s = a.output;
    if (s.detected_browsers?.length) setDetected(s.detected_browsers);
    lists ||= !!s.paired_ids;
    if (s.paired_ids || !lists) left = leftBehind(left, s, { linked, own: own && own.store === asking?.browser ? own.id : undefined, held: holding() });
    const other = (b: Listed): boolean => (again && browserIdOf(again) ? b.browser_id !== browserIdOf(again) : isOther(stores, asking, b));
    if (!opened()) for (const b of s.browsers ?? []) if (b.browser_id) early.add(b.browser_id);
    const unsure = (b: Listed): boolean => !again && !b.paired && !!b.browser_id && early.has(b.browser_id) && unsureWhich(b.app || b.name, detected());
    // Once one is paired it stays the one, whatever else connects.
    const one = paired() ? s.browsers?.find((x) => x.browser_id === browserId()) : newcomer(s, known(), { other, left, unsure });
    // An extension there from the start, in one of several browsers the helper names alike: the store page is still
    // offered, and the link too, since it may be the chosen one's. Pairing says which it is.
    const b = one && unsure(one) ? undefined : one;
    if (one && !b) setMaybe(true);
    // The same for one an earlier setup paired: a new link is what makes it this one's (`letGo`).
    if ((s.browsers ?? []).some((l) => l.browser_id && left.includes(l.browser_id) && !other(l))) setMaybe(true);
    if (b) {
      if (b.browser_id) setBrowserId(b.browser_id);
      const match = storeOf(stores, b.app || b.name);
      // Ruling 38: another browser answered than the one chosen. A Chrome Web Store fork (Brave, Arc, Vivaldi, Opera,
      // Helium, Comet...) that the helper names as Chrome or Chromium is the one chosen: its name and app stay.
      const differs = isOther(stores, asking, b);
      if (b.app && (differs || !match || match.browser === asking?.browser)) setApp(b.app);
      if (differs && asking && !answered()) {
        const name = match?.name ?? b.name;
        setAsked(asking.name);
        setAnswered(name);
        if (match) setBrowser(match.browser);
        x.say(answeredSays(name, asking.name));
      }
    }
    // Another browser's extension, one a profile holds already, is not this one's: only a helper that lists none is
    // taken at its word.
    if (!seen() && (b || (s.extension_connected && !s.browsers?.length))) {
      setSeen(true);
      // "Try again" never outlives its button. A link's note stays: Copy link is still there.
      if (storeWhy) setRowWhy("");
      step(t("settingsInline.extensionPairSetup.connectedPairingNext", { name: name() }));
    }
    const nowPaired = b ? b.paired : s.paired && !s.browsers?.length && !known().length && !left.length;
    if (nowPaired && !paired()) {
      setPaired(true);
      if (b?.browser_id && !again) {
        made.add(b.browser_id);
        own = { id: b.browser_id, store: isOther(stores, asking, b) ? storeOf(stores, b.app || b.name)?.browser : asking?.browser };
      }
      setUntil(0);
      setHeld(false);
      setLocal(false);
      dropPairLink();
      // The id this poll just read, handed in: the signal's write is not read back in the same tick.
      void runTest(b?.browser_id || browserId());
    }
  };
  // Before anything runs, one look at which browsers the machine has: the choice starts on one it has. Only where the
  // hub can tell which machine without a profile made for it: a browser already on this machine names its profile, or
  // the connection is on it with no profile yet. Else the first poll after "Continue" says.
  const lookFirst = (): ReturnType<typeof pairPoll> | null => {
    const mine = profilesOf(rows.profiles(), e.id);
    const onHost = mine.find((p) => profileMachine(x.conn(), p) === x.host());
    if (onHost) return pairPoll(e.id, onHost.id);
    return !mine.length && x.conn()?.default_node_id === x.host() ? pairPoll(e.id) : null;
  };
  // Your Browser's sheet reads every machine's browsers itself, before anything is connected there.
  if (!again && !uni) {
    void lookFirst()?.then((a) => {
      if (!a.ok || !a.output.detected_browsers?.length) return;
      setDetected(a.output.detected_browsers);
      const d = a.output.detected_browsers.map((n) => storeOf(stores, n)).find(Boolean);
      if (d && !chosen()) setBrowser(d.browser);
    });
  }

  // ---------------------------------------------------------------- what each press does
  /**
   * "Continue": the connection (where there is none) and this browser's profile made on the chosen machine, the tool
   * added there and its service started, then the rows. The machine is found through the profile from here on (N1).
   */
  const start = async () => {
    // The browser drawn is the one paired: pinned as Your Browser's choice, so no later read of the machine's browsers
    // moves it from under the pairing (Review 1 P2-1).
    if (uni) uni.choose(browser());
    asking = store();
    left = [];
    linked = false;
    early = new Set();
    reset();
    started = true;
    backedOut = false;
    x.to("working");
    const gen = x.gen();
    // A "Back" just before: its take-back ends first, so this try makes its own rows.
    await backing;
    if (!x.live(gen)) return;
    if (!again) {
      hadConn ??= !!x.conn();
      const k = await x.connection();
      if (!x.live(gen)) return;
      if ("reason" in k) return void x.to("failed", k.reason);
      const taken = profilesOf(rows.profiles(), e.id)
        .filter((p) => p.id !== pid)
        .map((p) => p.name);
      const p = await x.profile({ name: freeName(store()?.name ?? label, taken), node: x.host(), fields: {} });
      if (!x.live(gen)) return;
      if ("reason" in p) return void x.to("failed", p.reason);
      pid = p.id;
      x.say(t("settingsInline.extensionPairSetup.adding", { tool, hostName: x.hostName() }));
      const a = await x.whileInstalling(tool, () => install(e.id, x.host()));
      if (!x.live(gen)) return;
      if (!a.ok) return void x.to("failed", x.words(a.reason, t("settingsInline.extensionPairSetup.couldNotAdded", { tool, hostName: x.hostName() })));
      toolAdded = !hadConn && a.output.installed !== false;
      x.say(t("settingsInline.extensionPairSetup.runningAddExtensionNext", { tool }));
    }
    setAdded(true);
    void poll();
    x.every(pollMs, () => void poll());
  };
  /**
   * Ruling 40: a new browser's setup called off on its machine, the tool this sheet added taken off, naming its
   * profile. Never for "Pair X again" (the hub's cancel would stop the helper's service, #14650 R1), nor twice after a
   * "Back" already called it off.
   */
  const cancelPairing = () => {
    if (!started || again || backedOut) return undefined;
    // Read now: "Back" clears them while the steps are still on their way.
    const mine = named();
    const args = { remove_helper: toolAdded, ...mine };
    const off = () => pairStep(e.id, "cancel", args);
    // Paired here, and never connected, in this try or one before it that failed: each pairing goes with it, or the
    // helper would keep it for a browser no profile holds. Never one an earlier setup left.
    const ids = [...made];
    made.clear();
    own = undefined;
    if (!ids.length) return off();
    return ids.reduce<Promise<unknown>>((p, id) => p.then(() => pairStep(e.id, "revoke", { browser_id: id, ...mine }).catch(() => undefined)), Promise.resolve()).then(off);
  };
  /**
   * The pairings left behind let go before a link is made: the browser this setup pairs may be one of them, and would
   * be paired before and after alike. Only those no profile holds, once the profiles are known. False where one stays.
   */
  const letGo = async (): Promise<boolean> => {
    const held = holding();
    const ids = left.filter((id) => !held.includes(id));
    if (!ids.length) return true;
    if (!rows.profilesLoaded()) return false;
    const mine = named();
    for (const id of ids) await pairStep(e.id, "revoke", { browser_id: id, ...mine }).catch(() => undefined);
    // Read again, and only from here on: a read on its way still says they are paired.
    newest = asks + 1;
    await poll();
    return !left.some((id) => ids.includes(id));
  };
  /**
   * The last take-back of what a "Back" left (the helper's cancel, then the profile and the connection the sheet made):
   * the stage moves on at once, and the next "Continue" waits for it, so it never builds on a connection about to go.
   */
  let backing: Promise<unknown> = Promise.resolve();
  /**
   * "Back" from the rows to the first half: a new browser's pairing is called off on its machine (the step names its
   * profile, so it goes first), then the profile and the connection this sheet made are taken back, so going back never
   * leaves a profile behind reading as Connected. Only a new browser's: "Pair again" has no Back.
   */
  const back = () => {
    dropPairLink();
    // Sent before anything is let go: it names this browser's profile, and takes off the tool the sheet added.
    const cancelled = cancelPairing();
    reset();
    x.to("idle");
    if (!cancelled) return;
    // `started` stays set, so "Pair another browser" does not start again by itself; only Continue does.
    backedOut = true;
    toolAdded = false;
    pid = "";
    backing = cancelled
      .catch(() => undefined)
      .then(() => x.takeBack())
      .catch(() => undefined);
  };
  // A step that may carry the host proof is in flight (it may first wait for the workspace, then read the proof): its
  // button says it waits and a second press is not taken (K21).
  const [busy, setBusy] = createSignal<"" | "open" | "link">("", { ownedWrite: true });
  const openStore = async () => {
    const s = store();
    if (!s || busy()) return;
    setRowWhy("");
    const gen = x.gen();
    setBusy("open");
    const a = await pairStep(e.id, "open_store", { browser: s.browser, ...named() }).finally(() => setBusy(""));
    if (!x.live(gen)) return;
    // The extension answered while this was on its way: its button is gone, and there is nothing to try again.
    if (!a.ok) return seen() ? undefined : rowFailed(stepSays(a.reason, t("settingsInline.extensionPairSetup.storeCouldNotOpened", { label: s.label })), true);
    setOpened(true);
    step(t("settingsInline.extensionPairSetup.waiting", { name: name() }));
  };
  /** "Copy link": the machine makes one; it is put on that machine's clipboard, or handed to this screen's. */
  const newLink = async () => {
    if (busy()) return;
    const s = store();
    setRowWhy("");
    const gen = x.gen();
    const replacing = browserIdOf(again);
    setBusy("link");
    const clear = await letGo();
    if (!x.live(gen)) return void setBusy("");
    if (!clear) {
      setBusy("");
      return rowFailed(t("settingsInline.extensionPairSetup.earlierPairingCouldNotRemoved", { hostName: x.hostName() }));
    }
    linked = true;
    const a = await pairStep(e.id, "start", { ...(s ? { browser: s.browser } : {}), ...(replacing ? { replace_browser_id: replacing } : {}), ...named() }).finally(() => setBusy(""));
    if (!x.live(gen)) return;
    if (!a.ok) return rowFailed(stepSays(a.reason, t("settingsInline.extensionPairSetup.linkCouldNotMade")));
    setUntil(a.expiresAt ?? Date.now() + ttl * 1000);
    setOver(false);
    const mins = t(Math.round(ttl / 60) === 1 ? "settingsInline.detail.minutes.one" : "settingsInline.detail.minutes.many", { n: Math.round(ttl / 60) });
    if (a.copiedOnHost) {
      setHeld(false);
      toast(t("settingsInline.extensionPairSetup.copied", { hostName: x.hostName() }));
      step(t("settingsInline.extensionPairSetup.linkCopiedWorksOnce", { hostName: x.hostName(), mins }));
    } else if (a.linkWaiting) {
      // The hub handed the link over: the next press copies it, while the press still counts as the member's.
      setHeld(true);
      setLocal(true);
      step(t("settingsInline.extensionPairSetup.linkReadyCopy"));
    }
  };
  const copyHeld = () => {
    void copyPairLink().then((ok) => {
      setHeld(false);
      if (ok) {
        toast(t("settingsInline.setupKinds.linkCopied"));
        step(t(Math.round(ttl / 60) === 1 ? "settingsInline.extensionPairSetup.linkCopiedWorksOnceMinutes.one" : "settingsInline.extensionPairSetup.linkCopiedWorksOnceMinutes.many", { n: Math.round(ttl / 60) }));
      } else {
        setUntil(0);
        rowFailed(t("settingsInline.extensionPairSetup.linkCouldNotCopiedMake"));
      }
    });
  };
  const runTest = async (id = browserId()) => {
    setTest("run");
    setTestWhy("");
    step(t("settingsInline.deviceConnections.testing"));
    const gen = x.gen();
    const a = await pairStep(e.id, "test", { ...(id ? { browser_id: id } : {}), ...named() });
    if (!x.live(gen)) return;
    // What the test said of this browser is what the area's pages say of it ("Not answering"): of this one only.
    if (id) noteTested(e.id, a.ok ? [] : [id], Date.now(), [id]);
    if (a.ok) {
      setTest("ok");
      step(t("settingsInline.extensionPairSetup.testPassedReadyConnect", { name: name() }));
      requestAnimationFrame(() => document.querySelector<HTMLButtonElement>(".um-int-sheet .u-sheet-f .u-btn.pri:not(:disabled)")?.focus({ preventScroll: true }));
    } else {
      setTest("bad");
      const why = x.words(a.reason, t("settingsInline.extensionPairSetup.didNotOpenWindowCheck", { name: name(), hostName: x.hostName() }));
      setTestWhy(why);
      x.say(why);
    }
  };
  /** "Connect": the profile made at "Continue" (or the one paired again), bound to the browser that answered. */
  const connectIt = async () => {
    const gen = x.gen();
    const b = name();
    const account = savedLabel(b, x.hostName());
    const k = await x.connection();
    if (!x.live(gen)) return;
    if ("reason" in k) return void x.to("failed", k.reason);
    if (!pid) return void x.to("failed", t("settingsInline.extensionPairSetup.couldNotConnectedStartAgain", { b }));
    // The record's own fields, and only those (Track 1's `BOUND_BROWSER_FIELDS`).
    const u = await profileUpdate({ profile: pid, account_label: account, fields: boundFields({ browser_id: browserId(), app: app() || store()?.name, name: b }) });
    if (!x.live(gen)) return;
    if (!u.ok) return void x.to("failed", x.words(u.reason, t("settingsInline.extensionPairSetup.couldNotConnected", { b })));
    await x.finish(
      again
        ? { closes: true, toast: t("settingsInline.extensionPairSetup.pairedAgain", { name: again.name }), account, profile: pid, connection: k.id }
        : { account, lead: "Connected to ", called: b, profile: pid, connection: k.id, reach: t("settingsInline.extensionPairSetup.ownThreadsCanUseProjects", { hostName: x.hostName() }) },
    );
  };

  // A link that ran out is replaced in its own row: one press.
  createEffect(
    () => rowsOn() && until() > 0 && secs() === 0,
    (out) => {
      if (!out) return;
      setUntil(0);
      setHeld(false);
      setLocal(false);
      setOver(true);
      dropPairLink();
      step(t("settingsInline.extensionPairSetup.linkRanOut"));
    },
  );
  // "Pair another browser" and "Pair Chrome again" start at the rows, once this screen is known to be at the machine.
  createEffect(
    () => (x.request.stage === "working" || !!again) && at() && !started && x.stage() === "idle",
    (go) => {
      if (go) void start();
    },
  );
  onCleanup(() => dropPairLink());

  x.use({
    fail: () => t("settingsInline.extensionPairSetup.couldNotAdded", { tool, hostName: x.hostName() }),
    last: () => (uni || at() || finding() ? null : <Note>{elsewhere()}</Note>),
    onlyCloses: () => !!x.unified && !rowsOn() && !at() && !finding(),
    act: () => {
      if (!at()) return null;
      if (rowsOn()) return { label: t("settingsInline.pillRouter.connect"), on: () => void connectIt(), disabled: test() !== "ok" };
      return { label: t("settingsInline.places.continue"), on: () => void start() };
    },
    alt: () => (rowsOn() && !again && at() ? { label: t("settingsInline.places.back"), on: back } : null),
    // Ruling 40: a tool this sheet added is taken off again; the extension stays in the browser. The step names this
    // browser's profile, so the frame takes that profile back only once it is done. "Pair X again" never cancels: the
    // hub's cancel stops the helper's service where no other profile is on that machine (#14650 R1), and the browser
    // paired again is still the one that answers.
    cancel: () => {
      dropPairLink();
      return cancelPairing();
    },
  });

  // ---------------------------------------------------------------- the first half
  /** Which browser, where the sheet does not ask it over this body itself (`Setup.unified`): one paired again, said. */
  const which = () =>
    uni ? null : (
      <div class="um-int-f" data-k="browser">
        <span class="um-int-k">{label}</span>
        <p class="um-int-v">{again ? t("settingsInline.setupKinds.on", { name: name(), hostName: x.hostName() }) : name()}</p>
      </div>
    );
  const disclosure = () => (ep.trust_disclosure ?? []).map((p, i) => <p class={i ? "um-int-say" : "um-int-say um-int-now"}>{fillWords(p, { browser: name(), machine: x.hostName() })}</p>);

  // ---------------------------------------------------------------- the rows
  const rowsPart = () => {
    const s = store();
    const by = e.runs.by ? t("settingsInline.setupKinds.by", { by: e.runs.by }) : "";
    return (
      <LRows label={t("settingsInline.extensionPairSetup.settingUp", { name: name(), hostName: x.hostName() })} class="um-int-pairrows">
        <LRow
          lead={<span>1</span>}
          find="Extension" name={t("settingsInline.detail.extension")}
          line={`${tool}${by}`}
          value={seen() ? t("settingsInline.devices.connected") : <span class="u-sr">{t("settingsInline.extensionPairSetup.notConnectedYet")}</span>}
          end={
            !seen() && s ? (
              <Btn icon="i-open" disabled={!added()} aria-busy={busy() === "open" ? "true" : undefined} aria-disabled={busy() ? "true" : undefined} aria-label={t("settingsInline.extensionPairSetup.open", { label: s.label, name: s.name })} onClick={() => void openStore()}>
                {t("settingsInline.vaultEntry.open", { label: s.label })}
              </Btn>
            ) : undefined
          }
        />
        <LRow
          lead={<span>2</span>}
          find="Pairing" name={t("settingsInline.profile.pairing")}
          line={ep.pair_note ?? ""}
          value={paired() ? t("settingsInline.devices.paired") : <span class="u-sr">{t("settingsInline.extensionPairSetup.notPairedYet")}</span>}
          end={
            // Once its store page was opened too: an extension paired before, and let go since, connects only once it
            // is paired again, so the machine cannot see it until then.
            (seen() || opened() || maybe()) && !paired() ? (
              <Btn icon="i-copy" aria-busy={busy() === "link" ? "true" : undefined} aria-disabled={busy() && !held() ? "true" : undefined} onClick={() => (held() || (local() && until() > 0) ? copyHeld() : void newLink())}>
                {over() ? t("settingsInline.devices.newLink") : t("settingsInline.places.copyLink")}
              </Btn>
            ) : undefined
          }
        />
        <LRow
          lead={<span>3</span>}
          find="Test" name={t("settingsInline.extensionPairSetup.test")}
          line={ep.test_note ?? ""}
          value={test() === "ok" ? t("settingsInline.attachPlugin.passed2") : test() === "bad" ? t("settingsInline.updates.failed") : test() === "run" ? <Spin label={t("settingsInline.deviceConnections.testing")} /> : <span class="u-sr">{t("settingsInline.extensionPairSetup.notRunYet")}</span>}
          fault={test() === "bad"}
          end={test() === "bad" ? <Btn onClick={() => void runTest(browserId())}>{t("settingsInline.connections.testAgain")}</Btn> : undefined}
        />
      </LRows>
    );
  };
  /** Nothing is the member's to do until the tool is on the machine: only then are the steps said (`now`). */
  const adding = () => !added() && !again;
  /** The machine's name alone: a machine's heartbeat, which lists them all again, draws nothing again under the rows. */
  const machine = createMemo(() => x.hostName());
  /** What is the member's to do now (in the text colour), and what Pill waits for, once the tool is there. */
  const now = () => {
    if (adding()) return null;
    const words = { browser: name(), machine: machine() };
    if (test() === "ok" || test() === "bad") return null;
    if (test() === "run") return <Wait label={t("settingsInline.deviceConnections.testing")}>{t("settingsInline.extensionPairSetup.testing", { name: name() })}</Wait>;
    if (!seen() && !until() && !over()) {
      return (
        <>
          <p class="um-int-say um-int-now">{t(opened() || maybe() ? "settingsInline.extensionPairSetup.alreadyAddedCopyLink.yes" : "settingsInline.extensionPairSetup.alreadyAddedCopyLink.no", { fillWords: fillWords(ep.enable_instructions, words) })}</p>
          <Show when={opened()}>
            <Wait>{t(Math.round(pollMs / 1000) === 1 ? "settingsInline.extensionPairSetup.checkedEverySecond" : "settingsInline.extensionPairSetup.checkedEvery", { name: name(), n: Math.round(pollMs / 1000) })}</Wait>
          </Show>
        </>
      );
    }
    if (over()) return <p class="um-int-say um-int-now">{t("settingsInline.extensionPairSetup.linkRanOutMakeNew")}</p>;
    return (
      <>
        <p class="um-int-say um-int-now">{fillWords(ep.pair_instructions, words)}</p>
        <Show when={until() > 0 && !held()}>
          <Wait>
            <Within words={t("settingsInline.extensionPairSetup.worksOnceFor", { name: name(), clock: asPart(clock(secs())) })} draw={(v) => <span class="um-int-clock">{v}</span>} />
          </Wait>
        </Show>
      </>
    );
  };

  return (
    <Show
      when={rowsOn()}
      fallback={
        <>
          {which()}
          <Show when={uni && !at() && !finding()}>
            <Note>{elsewhere()}</Note>
          </Show>
          <Show when={!again}>
            {disclosure()}
            {uni ? null : <Apart entry={e} catalog={x.catalog()} onGo={x.goTo} own={false} />}
          </Show>
          {x.Can()}
        </>
      }
    >
      <Show when={again}>{which()}</Show>
      <Show when={!at()}>
        <Note>{elsewhere()}</Note>
      </Show>
      <Show when={at()}>
        <Show when={answered() && asked()}>
          <Note>{answeredSays(answered(), asked())}</Note>
        </Show>
        <Show when={testWhy()}>
          <Note fault>{testWhy()}</Note>
        </Show>
        <Show when={rowWhy()}>
          <Note fault>{rowWhy()}</Note>
        </Show>
        {rowsPart()}
        {/* Apart from `now`, which is drawn again as what it reads changes: a slow install keeps its one panel, its time and the member's place. */}
        <Show when={adding()}>
          <SettingUp x={x} name={tool} own>
            <Wait>{t("settingsInline.extensionPairSetup.adding2", { tool, hostName: x.hostName() })}</Wait>
          </SettingUp>
        </Show>
        {now()}
      </Show>
    </Show>
  );
}
