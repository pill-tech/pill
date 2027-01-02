// Settings → Integrations, the sign-in sheet (Surface B; INTEGRATIONS_UNIFIED_SPEC 6.1, the preview's `int-3-setup.js`).
//
// One sheet for every way in, opened the same way from everywhere (`openSetup` in launch.ts) and drawn once, by
// `<SetupHost />`. The frame is the same for each kind; the kind draws its one dominant object (SetupKinds.tsx,
// ExtensionPairSetup.tsx), and what it asks for is drawn from the manifest's lists (SetupFields.tsx).
//
//   div.um-int-setup
//     section.um-int-adopt     a sign-in already on the machine chosen, where one was found (LocalAdoptPanel.tsx)
//     div.um-int-setup-top     the way in, where there are several, before anything waits
//     div.um-int-setup-main    a fault's note, how it is set up (SetupGuide.tsx), then the kind's own body (or the last step)
//     div.um-int-setup-on      "Runs on" (or "Sign-in kept on", where it signs in), and Ruling 36's switch, while nothing waits
//     div.um-int-setup-last    what a kind says under "Runs on", where it turns on the machine chosen
//     p.u-sr[role=status]      what changed, for a screen reader
//
// Stages: idle → working → done | failed | expired. A sign-in runs as the hub's calls allow it: the tool added to the
// machine (`install`), the connection and the profile made, its secrets handed over the sealed channel, the owner's
// step run on the machine (`login`, or `probe` for a machine's own settings), then the profile tested. Every timer
// ends with its stage and with the sheet. Closing the sheet before it is done, or the screen that drew it going away,
// takes back what it made: its secrets forgotten on the machine, then its rows, even those a call still in flight
// makes after the close.

import { isImeComposing } from "../../kit/ime";
import { REVIEW, plays } from "../../kit/pieces";
import { Seal } from "../../kit/Seal";
import { For, Show, createEffect, createMemo, createSignal, flush, onCleanup, onSettled, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Btn, Confirm, Field, Live, Note, Seg, Select, Sheet as KitSheet, Skeleton, Toggle, phone, toast } from "../../kit";
import { go, hashOf, place, settingsAt } from "../../route";
import { clearLeaving } from "../../kit/motion";
import { useModel } from "../../model";
import { asSentence } from "./sentence";
import { linePairsByNode, status } from "../../sync";
import { Ic, str } from "../../ui";
import { pressTime } from "../../asks/focusQueue";
import { FaultNote, IntegrationIcon, LevelRoom, Scopes, permissionsFor } from "./parts";
import { SetupGuide, guideOnSheet } from "./SetupGuide";
import { cleanDetails, copyAs, failureCopy } from "./failureCopy";
import { couldNotFinish } from "./remoteWords";
import type { FailureCopy } from "./failureCopy";
import { closeSetup, openIntegrations, openSetup, setupRequest } from "./launch";
import type { SetupRequest } from "./launch";
import {
  connect as connectCall,
  hereMachine,
  hostBlocked,
  hostConnected,
  install as installCall,
  integrationRows,
  bareExit,
  killed,
  catalogWaits,
  waitsForHubsWay,
  ownerStep,
  ownerStepComplete,
  nodeCapabilities,
  pairPoll,
  profileAdd,
  profileLocalSigninAdopt,
  profileLocalSigninCancel,
  offersProfileImport,
  profileImport,
  profileSecretClear,
  profileSecretImport,
  profileSecretSet,
  removeProfile,
  profileTest,
  profileUpdate,
  profilesOf,
  connectionOf,
  readStepOutput,
  runOwnerStepStream,
  sandboxesIntegrations,
  setAccess,
  telegramLack,
  updateConnection,
  disconnect,
  useCatalog,
  useMachines,
} from "./api";
import { CAN, cap, eachMachine, eligible, entryOf, firstHost, hubName, keptValues, labelStands, levelWord, machineIn, machineName, mayPasteCode, namedEntry, needs, offeredLevels, pastesCode, defaultLevel, policyFor, raiseNeeded, rankOf, startLevel, profileMachine, profileSignsIn, settingsPathOf, signsInWith, slug, vendorOf, authStateOf, unifiedChildrenOf, unifiedParentOf, profilesNow } from "./catalog";
import { BrowserChips } from "./BrowserChips";
import type { BrowserPicking } from "./BrowserChips";
import { fillWords } from "./ExtensionPairSetup";
import { DIA, browserOptions, firstPick, storeNamed } from "./browserPick";
import type { BrowserOption } from "./browserPick";
import { WayLine, WaysChoice, WaysList, quietWay, setupHint, waysMode } from "./SetupFields";
import { LinkScopes } from "./StripeLinkWallet";
import { isLinkScoped } from "./stripeLink";
import { clampOffered, grantsOf, wholeStart } from "./AccessSheet";
import { KindBody } from "./SetupKinds";
import { useLocalAdopt } from "./LocalAdoptPanel";
import { adoptAccount, attemptId } from "./localAdopt";
import { entryLetsIn, triggersOutside } from "./Detail";
import { saveOthers, sheetEnd, asksForServer, testFailWords, testReachFailure } from "./setupEnd";
import { AUTH_KINDS } from "./types";
import { inFlight as creates } from "./inFlight";
import { madeRows } from "./madeRows";
import { addressesOf, goneAlready, mendMade, providerSwitchForbidden, sameValues, swapsAccount, valuesSent, writeAgain } from "./profileWrites";
import type { ProfileWrites, Written } from "./profileWrites";
import { accountWords, againWays, importRefusal, importsLocally, wayForMachine, waysByMachine } from "./localImport";
import { importSources, refusedSignIn } from "./profileImport";
import type { ImportSource } from "./profileImport";
import type { Answer, CatalogList, HostBlocked, OwnerStepEnd, OwnerStepRun, PromptKind, StepFound, TelegramMode } from "./api";
import type { AuthKind, ConnectionRow, Entry, Level, Machine, ProfileRow, RawWay, Stage } from "./types";
import { useParked, whileShown } from "../../thread/parked";
import "../../i18n/catalogs/en/settingsInline";
import { t } from "../../i18n/t";
import { Within, asPart } from "../Within";
import { joined } from "../../i18n/spacing";
import { localeNow } from "../../i18n/current";
import { sentences } from "../commas";
import { bracketed } from "../../i18n/join";

// ------------------------------------------------------------------ what a kind and the frame say to each other

/** A button of the foot: the one primary, or the one plain action beside it. */
export interface Act {
  label: string;
  icon?: string;
  /** Handed the press, for a kind that tells a double press by when it was made (`pressTime`). */
  on: (e?: MouseEvent) => void;
  disabled?: boolean;
  /**
   * On its way (K21): dimmed, said to be busy, and a press ignored, with the focus kept. A kind gives it as a getter, so
   * the button is marked in place; read as `act` is made, the button would be drawn anew and its focus lost.
   */
  busy?: boolean;
  /** Nothing has to be pressed now: the primary's place, drawn as a plain one. */
  quiet?: boolean;
}

/** What a kind gives the frame. Each is read as the stage changes; none is required. */
export interface KindParts {
  /** The one primary, or none (a QR's next move is on the phone). */
  act?: () => Act | null;
  /** One plain way to do the step again ("Open the page again", "Back"). */
  alt?: () => Act | null;
  /** The sentence over the sheet when it failed and the hub said nothing plainer. */
  fail?: () => string;
  /** The sentence when it ran out. */
  expired?: () => string;
  /** A line under "Runs on" about what stays on that machine. */
  kept?: () => string;
  /** While true, what is under way belongs to the machine on show (`Setup.stay`): Runs on shows it, and cannot be changed. */
  holdsHost?: () => boolean;
  /** What the kind says under "Runs on", where it turns on the machine chosen. */
  last?: () => JSX.Element;
  /** The member closed the sheet before it was done. A promise where its step names what the sheet made: that is taken back after it. */
  cancel?: () => void | Promise<unknown>;
  /** While true, the kind's own `alt` ("Stop waiting") stands in for the foot's Cancel; ×, Escape and the backdrop still close. */
  replacesCancel?: () => boolean;
  /** Nothing can be begun from this screen: the foot's one button closes the sheet, there is nothing to cancel. */
  onlyCloses?: () => boolean;
  /** Its tool is gone from the machine: its one press installs it, even where the profile was last seen well. */
  missing?: () => boolean;
  /** What the step waits on, at the foot's start before its buttons ("Waiting for scan…"), where the kind says it there. */
  status?: () => JSX.Element | null;
  /**
   * The sheet turned to something of the kind's own for a while (help with a sign-in that waits), under that title. Then
   * ×, Escape and the backdrop go `back`, and end nothing; leaving the page still closes it.
   */
  over?: () => { title: string; back: () => void } | null;
}

/** What a sign-in that answered hands the frame for its last step. */
export interface Made {
  /** The account that answered, said strong: "Connected as sam@northfield.example." */
  account?: string;
  /** How that sentence begins: "Connected to " where there is a place and no account. */
  lead?: string;
  /** A name the kind gives and the member may change ("Chrome", then "Chrome 2"). */
  called?: string;
  /** A name the kind gives that is not asked (a machine's own tool goes by the machine). */
  given?: string;
  /** Who can use it so far, where the usual sentence would say too much. */
  reach?: string;
  /** What a sheet that only closes says: a tool with no account, a second sign-in, an unlock. */
  toast?: string;
  /** It ends here, with the toast: nothing to name. */
  closes?: boolean;
  profile?: string;
  connection?: string;
  /** The hub kept the account with the check that passed (a sign-in already on the machine): the sheet writes none. */
  accountKept?: boolean;
}

/** The parts of a run a kind may want to know of (`Flow.phase`). */
export type FlowPhase = "install" | "import" | "login" | "test";

/**
 * How long an install goes before it is said to be slow. A tool the machine already has answers well within it, so
 * "may take a few minutes" is never flashed for one.
 */
export const INSTALL_SLOW_MS = 650;

/** A sign-in run through the hub's calls, as a kind asks for it. */
export interface Flow {
  /** The owner's step on the machine: `login` (a browser, a code, a QR, a vault), `probe` (a machine's settings). */
  step?: "login" | "probe";
  /**
   * The `login` runs as a live session (§15.3): what it shows (a code, its page, a QR that refreshes) reaches `found`
   * while it still waits, and stopping, closing the sheet or choosing another way ends it on the machine. A hub or a
   * machine from before live sign-ins runs the one-shot step instead.
   */
  stream?: boolean;
  /** How a live Telegram sign-in begins. */
  mode?: TelegramMode;
  /**
   * The sign-in's page shows a code the member pastes back (`pastesCode`): called once the sign-in can take it, with
   * how to hand it over. That answers "" where it was taken, else why not, and the code may be pasted again; what
   * comes of a code taken is the run's own end. With `stream` alone. A sign-in that may also finish by itself
   * (`mayPasteCode`) goes on doing so until a code is given.
   */
  code?: (send: (code: string) => Promise<string>) => void;
  /** No profile: a tool with nothing to sign in to is only added. */
  noProfile?: boolean;
  /** Not tested after (a tool with no account). */
  noTest?: boolean;
  /**
   * A one-time token to check the sign-in with once it is tested (OpenBao, NI-W4): read once, handed to the machine's
   * check alone, never kept. Empty: none.
   */
  verify?: () => string;
  /** Each secret's value, by name, read from its sealed field at this moment. */
  secrets?: () => Record<string, string>;
  /**
   * The way's one secret is read by the machine itself from an app signed in there (`local_secret_import`), once the
   * profile is made: nothing secret is sent or shown, and the app's account name, where it says one, is the account.
   */
  imports?: boolean;
  /**
   * The way's secrets are copied from another integration's connected profile (`import_from`), once the profile is made:
   * nothing secret is sent or shown. A try that fails after it leaves no profile behind, so the next, by hand or not,
   * starts clean; where the vendor refused what was copied, the source's own hint says why.
   */
  copies?: ImportSource;
  /**
   * Where the run has got to, as each part begins: the tool added to the machine (`install`; never for a
   * profile signed in again, nor a hosted server), the app read or another profile's secrets copied (`import`), the
   * owner's step (`login`: only from here can a code, a page or a QR come), then the test.
   */
  phase?: (p: FlowPhase) => void;
  /**
   * The machine copies a sign-in its own CLI keeps into the profile, and checks it live before it does (`localAdopt.ts`):
   * `way`, the way in the profile signs in with ("" for the integration's own, or the one kept from before its ways);
   * `node`, the machine it was found on and the press named: every step is there or none is, whatever connects meanwhile.
   */
  adopts?: {
    way: string;
    node: string;
    verifying: () => void;
    /** It is the profile's: what follows is drawn as after any other sign-in of its way. */
    kept: () => void;
    /** Why it was not used, said beside it: the ways in are back as they were, never as a try of theirs that failed. */
    missed: (why: string, details: string) => void;
  };
  /** Empties every sealed field, once the secrets are handed over. */
  clear?: () => void;
  /** Non-secret values the profile keeps, by input name (6.6 rule 9). */
  fields?: () => Record<string, string>;
  /** The new profile's name, where the kind gives it (a machine's own tool goes by the machine). */
  name?: () => string;
  account?: () => string;
  /** What the step's output showed: a code, an address, a QR in text (and, live, its number and the code's time). */
  found?: (f: StepFound) => void;
  /** The sentence for a failure the hub did not say plainly. */
  fail?: () => string;
  /** The one for a program that was killed, where `fail` points at something of the member's to check. */
  killed?: () => string;
  /** What more is said where the sign-in itself went through and only the check after it did not. */
  untested?: () => string;
  /** The last step's words. */
  made?: (account: string) => Made;
}

/** What the frame gives a kind (the preview's `x`). */
export interface Setup {
  request: SetupRequest;
  entry: Entry;
  catalog: () => Entry[];
  kind: AuthKind;
  /** The way in: the manifest's `auth`, and over it the chosen provider's own. */
  way: RawWay;
  /** The chosen way's id, where there are several. */
  provider: string;
  ways: readonly RawWay[] | null;
  /** The ways the member may change to now (a profile signed in again: its own, and a one-click way keeping the same). */
  open: () => readonly RawWay[];
  /** Changes the way in, as the member's own pick does. */
  pick: (id: string) => void;
  /** The connected profiles this way is set up from in one press: none for a profile signed in again, nor on a hub that does not. */
  imports: () => ImportSource[];
  /** Puts what is not secret of one in the form, and the profile on the machine that keeps it. */
  take: (s: ImportSource) => void;
  /** Whose sign-in it is: the provider's name where there are several, else the integration's. */
  who: string;
  again: ProfileRow | undefined;
  conn: () => ConnectionRow | undefined;
  stage: () => Stage;
  why: () => string;
  to: (stage: Stage, why?: string) => void;
  level: () => Level | undefined;
  host: () => string;
  hostName: () => string;
  /**
   * Keeps the sheet on the machine it shows now, as the member's own pick of it would, and gives its id: work begun there
   * is never said to be on another because the sheet's own choice moved on (that machine dropped for a moment).
   */
  stay: () => string;
  machine: () => Machine | undefined;
  /** The member is at the chosen machine (never on a phone: its screen is somewhere else). */
  here: () => boolean;
  /** A vendor's servers run it: only the sign-in is kept on a machine. */
  remote: boolean;
  /** Who the member signs in with: the vendor's own name. */
  vendor: string;
  values: () => Readonly<Record<string, string>>;
  setValue: (name: string, value: string) => void;
  /** The clock, a tick a second while the sheet is open. */
  now: () => number;
  say: (text: string) => void;
  after: (ms: number, fn: () => void) => void;
  every: (ms: number, fn: () => void) => void;
  use: (parts: KindParts) => void;
  /**
   * A press of the kind's own, not the foot's, begins or moves on a step (Enter in a field, a button in the body). Said
   * before the step is: the press's other half is then held back from what the step puts in the foot, as the primary's is.
   */
  pressed: (e?: Event) => void;
  /** "Can do": the level and what it lets it do. `label` and `lines` for a key's permissions step; `note` under them. */
  Can: (p?: { label?: string; lines?: (l: Level) => string[]; always?: boolean; note?: LevelNote }) => JSX.Element;
  /** Adds the tool to the chosen machine: "" when it is there, else why not. */
  install: () => Promise<string>;
  /**
   * The tool is on its way to the machine: nothing of the sign-in has begun, so nothing of it may be said (no code on
   * its way, no page to approve, nothing to scan). `SettingUp` draws it.
   */
  installing: () => boolean;
  /**
   * An install comes next in this stage: `installing` from now, before `install` is called (a take-back may have to end
   * first). `install` ends it, as does any move to another stage. Nothing for a hosted server, which installs nothing.
   */
  settingUp: () => void;
  /** It has taken `INSTALL_SLOW_MS`: a first setup, which may take minutes. */
  installSlow: () => boolean;
  /** Runs an install of the kind's own (a companion tool, an extension's helper) as `install` runs: `name` is what is set up. */
  whileInstalling: <T>(name: string, work: () => Promise<T>) => Promise<T>;
  /** The connection, made where there is none: its id, or why not. */
  connection: () => Promise<{ id: string } | { reason: string }>;
  /** A profile for this sign-in, made where it is a new one: its id, or why not. */
  profile: (o?: { name?: string; account?: string; node?: string; fields?: Record<string, string> }) => Promise<{ id: string } | { reason: string }>;
  /** Runs a whole sign-in through the hub's calls, from "working" to done or failed. */
  run: (f: Flow) => Promise<void>;
  /** Answers what the live sign-in asks for now (`StepFound.prompt`): "" once handed over, else why not. */
  answer: (kind: PromptKind, value: string) => Promise<string>;
  /** Hands a done sign-in to the last step (or closes it, with a toast). */
  finish: (made: Made) => Promise<void>;
  /**
   * Takes back the connection and profile this sheet made, so a sign-in that failed, ran out or was stopped before it
   * was done never leaves a new profile behind it reading as Connected. A create still on its way lands first and goes
   * with the rest. It ends once they are gone and every take-back before it has ended too (a new try waits for it), so
   * Stop, Continue, Stop, Continue never builds on a row about to go. A profile signed in again, and a connection that
   * was there before, are never taken back.
   */
  takeBack: () => Promise<void>;
  /**
   * A first try stopped ("Stop waiting") or run out before it was done: what the sheet made goes behind it, as a failed
   * try's does (a create still on its way lands first and goes too), so no row is left behind the idle sheet. A profile
   * already handed its secrets stays for the next try (it reads Unchecked, never Connected, until a check passes). A
   * profile signed in again is never taken back. Never waits; the next try waits for it.
   */
  fall: () => void;
  /** A refusal in one plain line (`failureCopy`): the hub's sentence where it is plain, else `fallback`. */
  words: (reason: string, fallback: string) => string;
  /**
   * A tool's own install or check failure in one plain line (`failureCopy`): its first plain sentence, with a CLI's
   * frames, logs, JSON and terminal sign-in hints left out, else `fallback`.
   */
  toolWords: (reason: string, fallback: string) => string;
  /** `said`, the line already chosen for a refusal, with what the hub said in full kept for its Details. Gives `said`. */
  saidAs: (reason: string, said: string) => string;
  /** What a failure said in full, by the line `words`, `toolWords` or `saidAs` gave for it: empty where it said no more. */
  detailsOf: (line: string) => string;
  /** Closes the sheet, then opens an entry's page (a link out of the sheet). */
  goTo: (id: string) => void;
  /** Whether a call that began at `gen` still counts (the stage has not moved on and the sheet is open). */
  live: (gen: number) => boolean;
  gen: () => number;
  /**
   * Your Browser's sheet, Dia among its browsers (`Unified`): the browser chosen, the browsers the chosen machine has,
   * and the choice's options there. Left out for every other sheet, whose browser (where it has one) is its own.
   */
  unified?: {
    pick: () => string;
    choose: (id: string) => void;
    detected: () => string[];
    options: () => BrowserOption[];
    /** The machines' browsers are read by the sheet: the kind never reads them for itself. */
    polls: true;
  };
}

/**
 * Your Browser's sheet, Dia among its browsers (wiki `architecture/integrations/your-browser-and-dia-unification` 3.2):
 * one sheet whose body is Your Browser's own (an extension paired, `your-browser`) or Dia's (a local permission, `dia`)
 * by the browser chosen. Each backend keeps its own frame, connection and profiles; what the sheet keeps across them is
 * here: the browser chosen, what each machine has (read before anything is connected there), and the machine and the
 * level carried from one body to the other.
 */
interface Unified {
  /** Your Browser: the entry the sheet is titled by. */
  parent: Entry;
  /** The backend drawn: the parent's, or Dia's. */
  backend: () => string;
  pick: () => string;
  choose: (id: string, carry: { node: string; level?: Level }) => void;
  /** `undefined` while the machine has not answered yet. */
  detected: (host: string) => string[] | undefined;
  setDetected: (host: string, list: string[]) => void;
  /** Dia is offered on that machine: a Mac, with Dia in the catalog. */
  offersDia: (host: string) => boolean;
  /** The sheet was opened to sign one profile in again: no other browser is offered. */
  fixed: boolean;
  /** Dia's profile on a machine, where it is connected there already: its sheet allows it again there. */
  diaOn: (node: string | undefined) => ProfileRow | undefined;
  /**
   * The take-back of what a body gave way with (another browser chosen after it made rows, a failed Continue): the
   * next body's first create waits for it, and never builds on a connection it took back (`gone`). Review 1 P1-1.
   */
  settle: (p: Promise<unknown>) => void;
  settled: () => Promise<void>;
  /** Connections a body took back (or is taking back): never built on by the other body, nor this one drawn again. */
  gone: Set<string>;
  /** The body drawn now, by its key: a body that is no longer it gave way (another browser, or Dia drawn again). */
  drawn: () => string;
  /**
   * Dia's body drawn again for another machine chosen under Runs on, where Dia is (or is not) connected already: its
   * Allow again there, or a new one (Review 1 M8).
   */
  redraw: (carry: { node: string; level?: Level }) => void;
}

/** What an embedded frame hands its sheet: its title, its foot, its close and whether a press outside may close it now. */
interface Slot {
  title: () => JSX.Element;
  foot: () => JSX.Element;
  close: () => void;
  canPressOut: (e?: Event) => boolean;
  /** The browser choice over the body, while nothing is begun; else none. */
  browser: () => BrowserPicking | null;
}

/** What each machine was last found to have, so a sheet opened again draws it at once and reads it again behind. */
const foundOn: Record<string, string[]> = {};

/** The kinds that need the member at the machine (Ruling 5): a machine with no screen is listed disabled for them. */
export const SCREEN_KINDS: ReadonlySet<AuthKind> = new Set(["qr_code", "browser_session", "extension_pair", "local_permission"]);
/** Whether a way in needs the member at the machine's own screen. A Telegram sign-in's QR is drawn here alone: a server with no screen will do. */
export const needsScreen = (w: RawWay | undefined): boolean => SCREEN_KINDS.has(kindOf(w)) && !w?.telegram_auth;
/** A line said under "Can do" at one level alone. */
export interface LevelNote {
  level: Level;
  draw: () => JSX.Element;
}
/**
 * Whether "Can do" is one row, its one plain line beside the choice: only where every level offered says no more than a
 * line. Asked of all of them at once, never of the chosen one, so a choice never swaps the control it was made on for
 * another (its focus would go with it).
 */
export const oneLineEach = (levels: readonly Level[], lines: (l: Level) => readonly string[]): boolean => levels.every((l) => lines(l).length <= 1);
/**
 * How the last step says it went: "Connected as sam@northfield.example", "Connected to Chrome". Where the sign-in named
 * no account there is nobody to be connected as, so it is "Connected" alone: never "as" the integration's own name.
 */
const LEADS = { "Connected as ": "settingsInline.setupSheet.leadAs", "Connected to ": "settingsInline.setupSheet.leadTo", "Added to ": "settingsInline.setupSheet.leadAdded" } as const;
export function madeSays(m: Pick<Made, "lead" | "account" | "given">, name: string): { lead: string; who: string } {
  const lead = m.lead ?? "Connected as ";
  const who = m.account || m.given || "";
  const said = Object.hasOwn(LEADS, lead) ? t(LEADS[lead as keyof typeof LEADS]) : lead;
  // The space before the name is the language's: English has its own, Chinese takes one before a Latin name alone.
  const before = (name: string) => (localeNow() === "en" ? said : joined(said, name).slice(0, -name.length));
  if (who) return { lead: before(who), who };
  return / as $/.test(lead) ? { lead: t("settingsInline.devices.connected"), who: "" } : { lead: before(name), who: name };
}
/** The names a new profile is offered, in turn. */
export const NAMES = () => [t("settingsInline.setupSheet.personal"), t("settingsInline.places.work"), t("settingsInline.setupSheet.client"), t("settingsInline.setupSheet.clientB"), t("settingsInline.setupSheet.clientC")];

/** What a step of making a profile again answers once the sheet is closed: nothing was sent, and nobody reads why. */
const CALLED_OFF = { ok: false as const, reason: "" };

/** A way's flow, as one of the ten kinds: a flow the catalog does not know is read as the catalog reads it, `none`. */
export const kindOf = (w: RawWay | undefined): AuthKind => {
  const f = String(w?.flow ?? "none") as AuthKind;
  return AUTH_KINDS.includes(f) ? f : "none";
};

/**
 * The level a sheet opened on a profile raises it to: the one asked for (`asked`) where that is over the one it is kept
 * at, else the lowest offered where the kept one is under them all; undefined where it stays.
 */
const raisesTo = (e: Entry, again: ProfileRow | undefined, asked: Level | undefined): Level | undefined => {
  if (!again) return undefined;
  const kept = again.capability_tier ?? "standard";
  const to = asked ? startLevel(e, asked) : raiseNeeded(e, kept);
  return to && rankOf(to) > rankOf(kept) ? to : undefined;
};

/**
 * The sheet's title (6.1). `level`: the one a profile opened again is raised to, where it is. `picking`: among several
 * ways in none is chosen, or known, yet, so `kind` says nothing: the entry has no flow of its own then.
 */
export function titleOf(o: { name: string; kind: AuthKind; again?: { name: string }; more: boolean; picking?: boolean; level?: Level }): string {
  if (o.again) {
    // Nothing to sign in to: what it is opened for is its level (the profile's, as its page asks), or its own values.
    if (o.kind === "none" && !o.picking) return o.level ? t("settingsInline.setupSheet.raise3", { name: o.again.name, levelWord: levelWord(o.level) }) : t("settingsInline.setupSheet.update", { name: o.name });
    if (o.kind === "local_permission") return t("settingsInline.setupSheet.allowAgain", { name: o.name });
    if (o.kind === "extension_pair") return t("settingsInline.setupSheet.pairAgain", { name: o.again.name });
    return t("settingsInline.setupSheet.signAgain", { name: o.name });
  }
  if (o.more) return o.kind === "extension_pair" ? t("settingsInline.setupSheet.pairAnotherBrowser") : t("settingsInline.setupSheet.newProfile", { name: o.name });
  // The list of ways (`picking`) has no kind of its own yet: named as the sheet each way opens, so a pick never renames it.
  return o.kind === "none" && !o.picking ? t("settingsInline.deviceConnections.add", { name: o.name }) : t("settingsInline.sandboxes.connect", { name: o.name });
}

/**
 * The title while the catalog is waited on: a profile opened again is named by the way it took, where the ways listed so
 * far have it. A way not listed yet is not known, and is never read as nothing to sign in to.
 */
export function waitTitle(e: Entry, again: ProfileRow | undefined, more: boolean, asked?: Level): string {
  const ways = e.setup.providers ?? [];
  const id = again && (again.provider || e.setup.legacy_provider);
  const way = id ? ways.find((w) => w.id === id) : undefined;
  return titleOf({ name: e.name, kind: kindOf(way ?? e.setup), again, more, picking: !way && (ways.length > 1 || !!again?.provider), level: raisesTo(e, again, asked) });
}

/**
 * Your Browser's sheet's title, the same whichever browser's body is drawn: "Connect Your Browser" the first time,
 * "Add a browser" once any is connected; a profile signed in again keeps its own ("Pair Chrome again", "Allow Dia
 * again").
 */
export function unifiedTitle(o: { parent: string; kind: AuthKind; again?: { name: string }; dia: boolean; more: boolean }): string {
  if (o.again) return o.dia ? t("settingsInline.setupSheet.allowAgain", { name: DIA.name }) : titleOf({ name: o.parent, kind: o.kind, again: o.again, more: false });
  return o.more ? t("settingsInline.setupSheet.addBrowser") : t("settingsInline.setupSheet.connect", { parent: o.parent });
}

/**
 * What the member agrees to with Dia: `first`, Your Browser's own first sentence, then how Dia is worked in as Dia's
 * manifest says it (`about`, its "Debug mode" tip; held to them by your-browser-unified.test.mjs). Not their text: the
 * windows and tabs are left alone at Read-only alone (Standard may quit and reopen Dia), and the machine is named, never
 * "this Mac", as the sheet may be read on a phone or on another machine.
 */
export function diaConsent(o: { first?: string; machine: string; standard: boolean }): string[] {
  return [
    ...(o.first ? [fillWords(o.first, { browser: DIA.name, machine: o.machine })] : []),
    ...(o.standard
      ? [t("settingsInline.setupSheet.theyWorkBackgroundWindowTheir"), t("settingsInline.setupSheet.standardCanQuitReopenDia", { machine: o.machine })]
      : [t("settingsInline.setupSheet.theyWorkBackgroundWindowTheir2")]),
  ];
}

/** A name not yet taken: the base, then "Chrome 2", "Chrome 3". */
export function freeName(base: string, taken: readonly string[]): string {
  const low = taken.map((t) => t.toLowerCase());
  for (let n = 1; n < 100; n++) {
    const name = n === 1 ? base : `${base} ${n}`;
    if (!low.includes(name.toLowerCase())) return name;
  }
  return base;
}

/** The name a new profile starts with: the kind's own, the way's, then "Personal", "Work", "Client A". */
export function profileNameFor(o: { given?: string; called?: string; way?: string; taken: readonly string[] }): string {
  if (o.given) return o.given;
  if (o.called) return freeName(o.called, o.taken);
  if (o.way) return freeName(o.way, o.taken);
  const low = o.taken.map((t) => t.toLowerCase());
  return NAMES().find((n) => !low.includes(n.toLowerCase())) ?? t("settingsInline.setupSheet.profile", { n: o.taken.length + 1 });
}

/** Why a profile's name cannot be kept, in words; "" when it can. */
export function nameMiss(name: string, others: readonly string[]): string {
  const said = name.trim();
  if (!said) return t("settingsInline.setupSheet.giveProfileName");
  if (others.some((o) => o.toLowerCase() === said.toLowerCase())) return t("settingsInline.setupSheet.anotherProfileHasName");
  return "";
}

// ------------------------------------------------------------------ the host

const [hosts, setHosts] = createSignal<number[]>([], { ownedWrite: true });
let hostSeq = 0;

/**
 * Draws the sign-in sheet for `setupRequest()`. The area and a thread may both mount one: only the first that is on
 * the page draws, so the sheet is never on screen twice.
 */
export function SetupHost(): JSX.Element {
  const me = ++hostSeq;
  // Never a host in a thread kept out of sight: the first on the page draws the sheet, and that one would draw it unseen.
  whileShown(useParked(), () => {
    setHosts((h) => [...h, me]);
    return () => setHosts((h) => h.filter((x) => x !== me));
  });
  const mine = () => hosts()[0] === me;
  const shown = () => {
    const r = setupRequest();
    return mine() && r ? [r] : [];
  };
  return <For each={shown()}>{(r) => <SetupSheet request={r} />}</For>;
}

// ------------------------------------------------------------------ the sheet

function SetupSheet(props: { request: SetupRequest }): JSX.Element {
  const req = props.request;
  const catalog = useCatalog();
  const rows = integrationRows();
  const machines = useMachines();
  let model: ReturnType<typeof useModel> | null = null;
  try {
    model = useModel();
  } catch {
    model = null;
  }
  // A profile signed in again may be of one held back since it was connected; a new sign-in never is.
  const entry = () => (req.again ? namedEntry(catalog(), req.integration) : entryOf(catalog(), req.integration));
  const [open, setOpen] = createSignal(true, { ownedWrite: true });
  // The frame reads the rows once, as it opens (is it the first sign-in, which profile signs in again): it waits for
  // them, and for no more than a moment where the hub is slow to say there are none.
  const [waited, setWaited] = createSignal(false, { ownedWrite: true });
  const wait = setTimeout(() => setWaited(true), 1500);
  onCleanup(() => clearTimeout(wait));
  const rowsIn = () => rows.profilesLoaded() || waited();
  /** The wait's sheet is on its way up (`--_sheet-t` on a phone): it comes to rest before the frame takes its place. */
  const [rising, setRising] = createSignal(false, { ownedWrite: true });
  /** The wait was drawn, so the frame's sheet opens where one already stands. */
  let stood = false;
  const rise = (is: boolean) => {
    stood = true;
    setRising(is);
  };
  const profiles = () => profilesOf(rows.profiles(), entry()?.id ?? "");
  /** The profile signed in again. */
  const again = (): ProfileRow | undefined => (req.again ? profiles().find((x) => x.id === req.again || x.slug === req.again) : undefined);
  /** It has a profile already, so this one is another: read as the frame reads it, for the same title. */
  const more = () => !req.again && !!connectionOf(rows.connections(), entry()?.id ?? "") && profiles().length > 0;
  /**
   * Whether the ways in are not known yet: no hub's catalog has come, and the bundled entry may lack some (Telegram's
   * has only its one way from before), or does not list the way asked for among several. The frame reads the ways once
   * too: drawn now, it would keep the old form, or say this Pill no longer offers that way. A profile signed in again
   * waits for its own way alone: one from before the ways has the old one, which is there.
   */
  const waiting = (): boolean => {
    const e = entry();
    if (!e || !rowsIn()) return false;
    const ways = e.setup.providers ?? [];
    const unlisted = (way?: string) => !!way && !(ways.length > 1 && ways.some((w) => w.id === way));
    const way = req.again ? again()?.provider : req.provider;
    // One this hub may not sign in as the bundled entry says waits for its word, whoever signs in.
    if (!catalog.loaded() && waitsForHubsWay(e.id)) return true;
    if (req.again && !way) return rising();
    return rising() || (!catalog.loaded() && (unlisted(way) || (!req.again && catalogWaits(e.id))));
  };
  // Once the frame is drawn it stays, on the entry it was drawn with: a list that reloads as the sign-in makes its rows,
  // or a catalog read again, must never take the frame down, which would take back what it made.
  let drawn: Entry[] = [];
  const framed = createMemo((): Entry[] => {
    const e = entry();
    if (!drawn.length && e && rowsIn() && !waiting()) drawn = [e];
    return drawn;
  });
  /** What stands in the frame's stead: the wait for the catalog, or nothing by that name in it. */
  const instead = createMemo(() => (framed().length ? "" : !entry() ? "none" : waiting() ? "wait" : ""));

  let ended = false;
  const close = () => {
    if (ended) return;
    ended = true;
    setOpen(false);
    queueMicrotask(() => setupRequest() === req && closeSetup());
    req.onCancel?.();
  };
  // The wait gives way to the frame, or goes with the screen that drew it: then it ends as a close would, as the frame does.
  // The frame's sheet stands where the wait's did, so the picture of the wait leaving (kit/leaving.ts) is not shown.
  const gone = () => (drawn.length ? queueMicrotask(clearLeaving) : close());
  return (
    <>
      <Show when={instead() === "none"}>
        <SheetShell open={open()} title={t("settingsInline.pillRouter.connect")} onClose={close} foot={<Btn onClick={close}>{t("settingsInline.setupSheet.close")}</Btn>}>
          <Note fault>{t("settingsInline.setupSheet.integrationNotCatalog")}</Note>
        </SheetShell>
      </Show>
      <Show when={instead() === "wait"}>
        <CatalogWait entry={entry()!} again={again()} level={req.level} more={more()} catalog={catalog} open={open()} onClose={close} onRise={rise} onGone={gone} />
      </Show>
      <For each={framed()}>
        {(e) => {
          const both = untrack(() => unifiedOf(catalog(), e));
          const x: FrameProps = { request: req, entry: e, catalog, rows, machines, model, open, setOpen, inPlace: stood };
          return both ? <UnifiedSheet {...x} {...both} /> : <Frame {...x} />;
        }}
      </For>
    </>
  );
}

/** How long a sign-in waits on the catalog before it offers to try again: a read the hub never answers has no end. */
const CATALOG_WAIT_MS = 8000;

/** A sign-in until the hub's catalog says which ways in there are: the wait, or that it did not come. */
function CatalogWait(props: { entry: Entry; again?: ProfileRow; level?: Level; more: boolean; catalog: CatalogList; open: boolean; onClose: () => void; onRise: (rising: boolean) => void; onGone: () => void }): JSX.Element {
  const [late, setLate] = createSignal(false, { ownedWrite: true });
  const stuck = createMemo(() => late() || props.catalog.failed());
  // Once offered, Try again stays: busy, with the focus it had (K21), while the catalog is read anew, pressed or not.
  const offered = createMemo((was?: boolean): boolean => !!was || stuck());
  createEffect(stuck, (is) => {
    if (is) return;
    const t = setTimeout(() => setLate(true), CATALOG_WAIT_MS);
    return () => clearTimeout(t);
  });
  props.onRise(true);
  const up = setTimeout(() => props.onRise(false), phone() ? 320 : 160);
  onCleanup(() => clearTimeout(up));
  onCleanup(() => props.onGone());
  const title = () => waitTitle(props.entry, props.again, props.more, props.level);
  const lost = () => t("settingsInline.setupSheet.signOptionsDidNotLoad");
  const again = () => {
    if (!stuck()) return;
    setLate(false);
    props.catalog.reload();
  };
  return (
    <SheetShell
      open={props.open}
      title={
        <span class="um-int-sheet-t">
          <IntegrationIcon id={props.entry.id} size={26} />
          <span>{title()}</span>
        </span>
      }
      onClose={props.onClose}
      foot={
        <>
          <Btn onClick={props.onClose}>{t("settingsInline.form.cancel")}</Btn>
          <Show when={offered()}>
            <Btn kind="pri" aria-busy={stuck() ? undefined : "true"} aria-disabled={stuck() ? undefined : "true"} onClick={again}>
              {t("settingsInline.settings.tryAgain")}
            </Btn>
          </Show>
        </>
      }
    >
      <div class="um-int-setup">
        <div class="um-int-setup-main">
          {/* Read anew, one bar: as tall as the note it stands in for, so the sheet keeps its height. */}
          <Show when={stuck()} fallback={<Skeleton lines={offered() ? 1 : 3} />}>
            <Note fault>{lost()}</Note>
          </Show>
        </div>
        <Live text={stuck() ? lost() : t("settingsInline.setupSheet.loadingSignOptions")} />
      </div>
    </SheetShell>
  );
}

/** The entry Your Browser's sheet is titled by and the one shown under it (Dia), where `entry` is either; else none. */
function unifiedOf(catalog: readonly Entry[], entry: Entry): { parent: Entry; child: Entry } | undefined {
  const id = unifiedParentOf(entry.id) ?? (unifiedChildrenOf(entry.id).length ? entry.id : "");
  const parent = id ? entryOf(catalog, id) : undefined;
  const child = parent ? entryOf(catalog, unifiedChildrenOf(parent.id)[0]) : undefined;
  return parent && child ? { parent, child } : undefined;
}

/** Your Browser's sheet, Dia among its browsers: one sheet that stays open as the browser chosen swaps its body. */
function UnifiedSheet(props: FrameProps & { parent: Entry; child: Entry }): JSX.Element {
  const { request: req, entry, catalog, rows, machines, model, open, setOpen, parent, child } = props;
  const [pick, setPick] = createSignal(entry.id === child.id ? DIA.id : "", { ownedWrite: true });
  const [carry, setCarry] = createSignal<{ node?: string; level?: Level }>({}, { ownedWrite: true });
  const [seen, setSeen] = createSignal<Record<string, string[]>>({ ...foundOn }, { ownedWrite: true });
  const [slot, setSlot] = createSignal<Slot | null>(null, { ownedWrite: true });
  const backend = createMemo(() => (pick() === DIA.id ? child.id : parent.id));
  const [round, setRound] = createSignal(0, { ownedWrite: true });
  const body = createMemo(() => `${backend()}#${round()}`);
  const isMac = (host: string) => machines().find((m) => m.id === host)?.os === "macOS";
  /** Dia's profile on `node`, where it is connected there already. */
  const diaOn = (node: string | undefined) => {
    if (!node) return undefined;
    const k = connectionOf(rows.connections(), child.id);
    return profilesOf(rows.profiles(), child.id).find((p) => profileMachine(k, p) === node);
  };
  let backs: Promise<unknown> = Promise.resolve();
  const u: Unified = {
    parent,
    backend,
    pick,
    choose: (id, c) => {
      setCarry({ node: c.node || undefined, level: c.level });
      setPick(id);
    },
    detected: (host) => seen()[host],
    setDetected: (host, list) => {
      foundOn[host] = list;
      setSeen((was) => ({ ...was, [host]: list }));
    },
    offersDia: (host) => isMac(host),
    fixed: !!req.again,
    diaOn,
    settle: (p) => {
      backs = Promise.allSettled([backs, p.catch(() => undefined)]);
    },
    settled: async () => {
      await backs;
    },
    gone: new Set(),
    drawn: body,
    redraw: (c) => {
      setCarry({ node: c.node || undefined, level: c.level });
      setRound((n) => n + 1);
    },
  };
  /** The request each backend's frame is drawn for: the one asked for, or the other's, on the machine carried over. */
  const requestFor = (id: string): SetupRequest => {
    const c = untrack(carry);
    const at = { ...(c.node ?? req.node ? { node: c.node ?? req.node } : {}), ...(c.level ?? req.level ? { level: c.level ?? req.level } : {}) };
    const base: SetupRequest = id === entry.id ? req : { ...req, integration: id, again: undefined, provider: undefined, stage: undefined };
    // Dia already connected on that Mac: its sheet allows it again there, never a second profile beside it.
    const there = id === child.id && !base.again ? untrack(() => diaOn(at.node)) : undefined;
    return { ...base, ...at, ...(there ? { again: there.id } : {}) };
  };
  /** The entry a backend's frame is drawn for: Dia by its browser's name in every sentence of it, never "Dia Browser". */
  const entryFor = (id: string): Entry => {
    const x = entryOf(catalog(), id) ?? entry;
    // Its English name too: the label saved on the hub is made of that one (`savedLabel`).
    return x.id === child.id ? { ...x, name: DIA.name, ...(x.en ? { en: { ...x.en, name: DIA.name } } : {}) } : x;
  };
  return (
    <SheetShell open={open()} inPlace={props.inPlace} title={slot()?.title() ?? ""} onClose={() => slot()?.close()} canPressOut={(e) => slot()?.canPressOut(e) ?? true} foot={slot()?.foot() ?? null}>
      <div class="um-int-uni">
        <Show when={slot()?.browser()}>{(b) => <BrowserChips x={b()} />}</Show>
        <For each={[body()]}>
          {(key) => <Frame request={requestFor(key.split("#")[0] ?? "")} entry={entryFor(key.split("#")[0] ?? "")} catalog={catalog} rows={rows} machines={machines} model={model} open={open} setOpen={setOpen} unified={u} embed={setSlot} />}
        </For>
      </div>
    </SheetShell>
  );
}

/** The kit's sheet, marked as this pass's. */
function SheetShell(props: { open: boolean; title: JSX.Element; onClose: () => void; onAway?: () => void; canDrag?: () => boolean; canPressOut?: (e?: Event) => boolean; foot: JSX.Element; inPlace?: boolean; children: JSX.Element }): JSX.Element {
  return (
    <KitSheet open={props.open} title={props.title} onClose={props.onClose} onAway={props.onAway} canDrag={props.canDrag} canPressOut={props.canPressOut} class={props.inPlace ? "um-int-sheet um-int-setup-sheet um-int-in-place" : "um-int-sheet um-int-setup-sheet"} foot={props.foot}>
      {props.children}
    </KitSheet>
  );
}

interface FrameProps {
  request: SetupRequest;
  entry: Entry;
  catalog: () => Entry[];
  rows: ReturnType<typeof integrationRows>;
  /** `loaded`: the machines have come, so one not listed is gone (`useMachines`). */
  machines: (() => Machine[]) & { loaded?: () => boolean };
  model: ReturnType<typeof useModel> | null;
  open: () => boolean;
  setOpen: (v: boolean) => void;
  /** Its sheet takes the place of the wait's, already up. */
  inPlace?: boolean;
  /** Your Browser's sheet, Dia among its browsers: the frame is one of its two bodies. */
  unified?: Unified;
  /** Drawn inside a sheet its parent keeps (`unified`): its title, foot and close are handed up, not drawn here. */
  embed?: (slot: Slot) => void;
}

/**
 * The focus is on something in the sheet the member can still reach: never on the page, nor under a part hidden under
 * a note (the fields held under nowhere's, whose focus a browser may keep, and WebKit does). Review 1 #40777 P2-1.
 */
const focusIn = (sheet: HTMLElement, at: Element | null): boolean => !!at && at !== document.body && sheet.contains(at) && !at.closest("[hidden]");
/**
 * Whether the focus is to be handed on: out of reach (`focusIn`), or on the sheet's own box with a button to go to. No
 * member put it on the box: a wait does (`to`), and the window itself, a moment after the control that held it goes
 * (`focusAdrift`, shell/focusBack.ts).
 */
const focusLeft = (sheet: HTMLElement, at: Element | null, to: HTMLElement | null): boolean => !focusIn(sheet, at) || (at === sheet && !!to);

function Frame(props: FrameProps): JSX.Element {
  const req = props.request;
  const e = props.entry;
  const rows = props.rows;
  /** Which of Your Browser's bodies this frame is (`Unified.drawn`), as it was drawn. */
  const drawnAs = props.unified ? untrack(props.unified.drawn) : "";
  /** The connection, unless an earlier body of Your Browser's sheet took it back (`Unified.gone`). */
  const conn = () => {
    const k = connectionOf(rows.connections(), e.id);
    return k && props.unified?.gone.has(k.id) ? undefined : k;
  };
  /** Profiles this sheet made and removed to make again: the rows may still list one for a moment. */
  const removedDrafts = new Set<string>();
  const profiles = () => profilesOf(rows.profiles(), e.id).filter((p) => !removedDrafts.has(p.id));
  // By what its machine is called now: allowed again after a rename, its label then reads as it was, and is left with the name.
  const againRow = req.again ? profilesOf(rows.profiles(), e.id).find((p) => p.id === req.again || p.slug === req.again) : undefined;
  const again = againRow && profilesNow(e, connectionOf(rows.connections(), e.id), [againRow], untrack(props.machines))[0];
  const first = !conn();
  /**
   * Whether the integration had a profile when the sheet opened: read once, so the title stays put while the sheet's own
   * new profile comes and goes (a QR shown, then "Stop waiting") and never jumps from "Connect X" to "New X profile".
   */
  const hadProfiles = profiles().length > 0;

  // ---------------------------------------------------------------- the way in (6.4)
  const ways: readonly RawWay[] | null = (e.setup.providers?.length ?? 0) > 1 ? e.setup.providers! : null;
  const mode = waysMode(ways);
  const wayLabel = () => e.setup.providers_label ?? t("settingsInline.places.provider");
  // Stripe Link's three ways are its two scope switches (`LinkScopes`): one is always chosen, payments alone at first.
  const linkScoped = isLinkScoped(ways);
  // Telegram's QR or phone is a choice of its own, drawn by its kind: the other way is a quiet line there, and the way
  // back a quiet line over its form here.
  const quiet = quietWay(ways);
  // A profile signed in again keeps its way; one from before the ways in, the legacy way.
  const startWay = ways ? (ways.find((w) => w.id === (again ? again.provider || e.setup.legacy_provider : req.provider))?.id ?? (mode === "seg" || linkScoped ? (ways[0]?.id ?? "") : "")) : "";
  const [provider, setProvider] = createSignal(startWay, { ownedWrite: true });
  /** The way a profile signed in again started on (its own, or the legacy way). */
  const ownWay = again ? (again.provider || e.setup.legacy_provider || "") : "";
  /**
   * It signed in a way this hub no longer offers. Either the entry has one way now, with no id (Telegram's QR or phone,
   * once its feature is off), and the hub refuses this profile that one; or it has several and the profile names none of
   * them (the hub clears a way its catalog drops). What is said then, with nothing to type; else "".
   */
  const lostWay = (p: ProfileRow) => t("settingsInline.setupSheet.signedWayPillDoesNot", { name: p.name });
  const wayGone = () => again?.provider && !ways ? lostWay(again) : again && ways && !startWay ? lostWay(again) : "";
  /**
   * The ways the member may change to: a new profile, any; one signed in again, its own and a one-click way that keeps
   * the very same secrets (an older pasted-token profile refreshed from the app on a Mac), else none.
   */
  const openWays = (): readonly RawWay[] => (!ways ? [] : again ? againWays(ways, ownWay) : ways);
  /** Ways that name their systems, or sign in from an app: the sheet starts on the one for the machine chosen. */
  const byMachine = waysByMachine(ways);
  /** The member named the way (a link that names it, or a pick): the machine chosen no longer changes it. */
  const [chosen, setChosen] = createSignal(!!req.provider, { ownedWrite: true });
  const shared: RawWay = (() => {
    const { providers: _p, providers_label: _l, legacy_provider: _lp, ...rest } = e.setup;
    return rest;
  })();
  const wayOf = (id: string): RawWay => {
    const p = ways?.find((w) => w.id === id);
    return p ? { ...shared, ...p } : e.setup;
  };
  const kind = (): AuthKind => kindOf(wayOf(provider()));
  /** Nothing to sign in to: the way is known, and is none. A way gone reads as `none` too, and signed in to something. */
  const signsInToNone = () => kind() === "none" && !wayGone();

  // ---------------------------------------------------------------- a kept level no longer offered (#64359)
  /** The level a profile signed in again is kept at: one that names none reads as the hub's serde default (`Profile.tsx`). */
  const keptLevel: Level | undefined = again ? (again.capability_tier ?? "standard") : undefined;
  /**
   * The level it must be raised to first, where every level offered now is over the one it is kept at. None where the
   * raise was asked for before the sheet opened (`req.level`: the profile page's own confirm), so it is never asked twice.
   */
  const raiseTarget = again && !req.level ? raiseNeeded(e, keptLevel) : undefined;
  /**
   * The raise agreed to before the sheet opened, held to what is offered. None where Your Browser's sheet came upon Dia
   * connected already: the level it carries over was picked for a new profile, and raises no other.
   */
  const askedRaise = req.level && !(props.unified && !props.unified.fixed) ? raisesTo(e, again, req.level) : undefined;
  const [raiseConfirmed, setRaiseConfirmed] = createSignal(false, { ownedWrite: true });
  /**
   * No raise is waited on: until then no kind is drawn, so nothing can sign in, install or write at a level the member
   * has not agreed to. It turns on the member's word alone, never on the machines (as `standing`, the foot reads it).
   */
  const raiseSettled = () => !raiseTarget || raiseConfirmed();
  /** The raise is what the sheet asks now: a machine that is gone, or a way no longer offered, is said first. */
  const needsRaise = () => !raiseSettled() && !nowhere() && !gone() && !wayGone();
  /** Why it asks, as the profile's page says it, and of whom: the sheet opens from the integration's page too. */
  const raiseWhy = (name: string) => t("settingsInline.setupSheet.raiseWhy", { name });

  // ---------------------------------------------------------------- what the sheet holds
  const [stage, setStage] = createSignal<Stage>("idle", { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  const [said, setSaid] = createSignal("", { ownedWrite: true });
  const [now, setNow] = createSignal(Date.now(), { ownedWrite: true });
  // A raise signs in at the level asked for (7.2); a second sign-in otherwise keeps its profile's; a new one starts at
  // the highest offered.
  // One kept under every level offered stays at its own until the member agrees to the raise (`agreeRaise`).
  const [level, setLevel] = createSignal<Level | undefined>(raiseTarget ? keptLevel : startLevel(e, req.level ?? keptLevel), { ownedWrite: true });
  const [values, setValues] = createSignal<Record<string, string>>(keptValues(e, again?.fields), { ownedWrite: true });
  /** Those the way in chosen now asks for: what a vendor's own server is sent, and all its kind is given. */
  const askedNow = (all: Readonly<Record<string, string>> = values()) => keptValues(e, all, wayOf(provider()));
  const [picked, setPicked] = createSignal("", { ownedWrite: true });
  // Other machines and sandboxes: the connection's own word (on by default; one its owner turned off stays off) until
  // the owner flips the switch here. Only a flip is written, at the end (`finish`).
  const [proxyPick, setProxyPick] = createSignal<boolean | null>(null, { ownedWrite: true });
  const proxyOn = () => proxyPick() ?? conn()?.proxy_allowed !== false;
  const setProxyOn = (on: boolean) => setProxyPick(on);
  /**
   * Other machines are let in: the switch is on and the machine holds a call from elsewhere in its own sandbox (Ruling
   * 42), as the switch was drawn. One whose word turns to no while the sheet is open is never let open, nor said to be.
   */
  /**
   * The machine lets a call from elsewhere in (Ruling 42), as the integration's page reads it (`entryLetsIn`): a tool
   * waits on its sandbox, a machine's own MCP server does not, and a machine that is gone never does.
   */
  const letsIn = () => entryLetsIn(e, host(), props.machines(), !!props.machines.loaded?.(), sandboxesIntegrations);
  /** The owner's off, or a raise agreed to, that did not save (P2-5): the step to try again; the sheet stays open until it does. */
  const [proxyRetry, setProxyRetry] = createSignal<Made | null>(null, { ownedWrite: true });
  const proxyMeant = () => proxyOn() && letsIn();
  const [asking, setAsking] = createSignal(false, { ownedWrite: true });
  const [made, setMade] = createSignal<Made | null>(null, { ownedWrite: true });
  /** A row this sheet made (its connection or profile) is on the chosen machine: "Runs on" holds there from then on. */
  const [rowsMade, setRowsMade] = createSignal(false, { ownedWrite: true });
  const [ver, setVer] = createSignal(0, { ownedWrite: true });
  let parts: KindParts = {};
  /** The kind's own "called off" (an extension's helper stopped), kept for a sheet taken down with its screen. */
  let kindCancel: (() => void | Promise<unknown>) | undefined;
  let gen = 0;
  /**
   * Closed (by any way) and finished (the sign-in answered and every write after it did): a close or the screen going away
   * hands on what it made, else calls it off and takes it back (setupEnd.ts).
   */
  const ends = sheetEnd<Made>({
    onDone: (m) => req.onDone?.({ connection: m.connection, profile: m.profile, account: m.account, name: madeName || e.name, integration: e.id }),
    callOff: () => callOff(),
  });
  /** Called off before it was done: a row a call still in flight makes after this is taken back as it lands. */
  let cancelled = false;
  /** Creates on their way to the hub: a rollback waits for them, so it always goes secrets, profile, then connection. */
  const inFlight = creates();
  /**
   * What this sheet made (`ours.profile`, `ours.connection`) and its take-back (`madeRows.ts`): every take-back still
   * on its way is settled together, so a later one, or a new try, waits for all of them, not just the newest.
   */
  const ours = madeRows({
    inFlight,
    removeProfile: (id, at) => removeProfile(e.id, { id, node_id: at }, { node: at }),
    // Your Browser's other body sees a connection this one takes back as gone at once, and again if it was refused.
    disconnect: (id) => {
      props.unified?.gone.add(id);
      return disconnect(id).then((r) => {
        if (r?.ok === false) props.unified?.gone.delete(id);
        return r;
      });
    },
    keepsOtherThan: (id) => profiles().some((x) => x.id !== id),
    host: () => host(),
  });
  /** This sheet sent its profile secrets, taken or with no answer: its machine may keep some. */
  let handed = false;
  let madeName = "";
  /** Ends the live sign-in running on the machine, where one runs (§15.3). */
  let endStream: (() => void) | undefined;
  /** The press being checked on its machine (`f.adopts`), for a cancel to name. */
  let adopting: { integration: string; profile: string; node: string; attempt: string } | undefined;
  /** Answers it, while it runs. */
  let answerStream: OwnerStepRun["answer"] | undefined;
  const stopStream = () => {
    const end = endStream;
    endStream = undefined;
    answerStream = undefined;
    end?.();
  };
  const timers = new Set<ReturnType<typeof setTimeout>>();
  const ticks = new Set<ReturnType<typeof setInterval>>();
  /** An install under way (`Setup.installing`), and one that has proved slow (`Setup.installSlow`). */
  const [installing, setInstalling] = createSignal(false, { ownedWrite: true });
  const [installSlow, setInstallSlow] = createSignal(false, { ownedWrite: true });
  /** Which install is on show: one overtaken (stopped, then tried again) ends with nothing to say. */
  let installNo = 0;
  let slowTimer: ReturnType<typeof setTimeout> | undefined;
  /** The install on show is over, or its stage is. A sheet on its way out keeps what it drew: it has nothing next to say. */
  const installOver = () => {
    installNo++;
    clearTimeout(slowTimer);
    if (ends.closed) return;
    setInstalling(false);
    setInstallSlow(false);
  };
  const stop = () => {
    timers.forEach((t) => clearTimeout(t));
    ticks.forEach((t) => clearInterval(t));
    timers.clear();
    ticks.clear();
    installOver();
  };
  const tick = () => ticks.add(setInterval(() => setNow(Date.now()), 1000));
  tick();
  onCleanup(() => {
    // The screen that drew the sheet went away (a thread closed, the address changed) while it was open: it ends as
    // a close would, and the request goes with it, so no old sheet is drawn again by the next host. Your Browser's
    // other body chosen (another browser, after a failed or stopped try) is no end of the sheet: it stays open and
    // the member is never told it was cancelled (`onCancel`), but what this body began is called off and what it made
    // is taken back, as a close would, so swapping Chrome and Dia never leaves a connection, profile or helper behind.
    // The next body's first create waits for that take-back (`Unified.settled`). Review 1 P1-1.
    const sheet = props.unified;
    if (sheet && untrack(sheet.drawn) !== drawnAs) {
      cancelled = true;
      gen++;
      stopStream();
      stop();
      const ending = (parts.cancel ?? kindCancel)?.();
      sheet.settle(Promise.resolve(ending).catch(() => undefined).then(() => ours.takeBack()));
      return;
    }
    if (ends.cleanup(made())) queueMicrotask(() => setupRequest() === req && closeSetup());
    stop();
  });

  // ---------------------------------------------------------------- machines
  const screen = () => needsScreen(wayOf(provider()));
  /** Each profile keeps its own machine: the one rule (`eachMachine`), with the way in chosen. */
  const each = () => eachMachine({ ...e, auth: kind() });
  // Dia's body in Your Browser's sheet offers every machine Your Browser runs on: one that is no Mac swaps the body to
  // a Chromium browser there (below), rather than being listed as "Needs a Mac" with no way to it.
  const elig = createMemo(() => eligible(props.unified && e.id !== props.unified.parent.id ? props.unified.parent : e, props.machines(), { screen: screen() }));
  const here = hereMachine();
  /** The machine a companion tool is already on: the sign-in goes where its window opens. */
  const tied = (): string => {
    const need = wayOf(provider()).requires_integrations?.[0];
    const c = need ? entryOf(props.catalog(), need) : undefined;
    return (c && connectionOf(rows.connections(), c.id)?.default_node_id) || "";
  };
  const defHost = (): string => {
    if (again) return profileMachine(conn(), again);
    const ok = (id: string | undefined) => !!id && elig().some((n) => n.id === id && n.ok);
    if (ok(req.node)) return req.node!;
    const perOne = each();
    if (!perOne && conn()?.default_node_id) return conn()!.default_node_id!;
    if (ok(tied())) return tied();
    return firstHost(e, props.machines(), { screen: screen(), here: perOne ? here : undefined });
  };
  /**
   * A machine picked for a sign-in not begun is gone (revoked mid-sheet): the effect below lets the pick go, but reads lag
   * writes until the next flush, so `host()` skips it by the same test meanwhile and `gone()` never flips on for one
   * flush (dropping the kind's typed fields and handing the focus on) before it comes back (Review 1 #25097 m1).
   */
  const lostPick = () => !!picked() && !rowsMade() && stage() !== "working" && !!props.machines.loaded?.() && !props.machines().some((m) => m.id === picked());
  const host = () => (picked() && !lostPick() ? picked() : defHost());
  const machine = () => props.machines().find((m) => m.id === host());
  const hostName = () => (host() ? machineIn(props.machines(), host()) : "");
  /** The machine a connection keeps it on is no longer listed, once the machines have come. */
  const hostGone = () => !!host() && !machine() && !!props.machines.loaded?.();
  /**
   * Why the machine is not let open to others (Ruling 42): away, not heard from yet, or its own no (a gone one is said
   * by `gone()`, in the switch's stead). Said by its name where it is listed, else as "that machine": never "a machine
   * that is gone" before the machines have come.
   */
  const hostShut = (): HostBlocked => hostBlocked(nodeCapabilities(host()), hostConnected(machine()));
  const shutName = () => machine()?.name || t("settingsInline.setupSheet.machine");
  /**
   * Its machine cannot hold a call from elsewhere, but its triggers run outside the sandbox: once it is connected, threads
   * elsewhere can use those alone, unless other machines are turned off (`othersCannot`, as its page says it).
   */
  const triggersOnly = () => proxyOn() && !letsIn() && hostShut() === "cannot" && triggersOutside(e);
  const isHere = () => !phone() && !!here && here === host();
  // A new profile of an entry that keeps a machine for each is put on the machine the member picks (Rulings 8, 43).
  // A retry after a failure never moves: the rows this sheet made are on the machine first chosen.
  // Dia allowed again only because it is connected on the machine carried over from Your Browser's other body (not a
  // profile opened to be signed in again): Runs on still moves, and Dia's body is drawn again for the machine chosen.
  const fixedHost = () => (!!again && !(props.unified && !props.unified.fixed)) || rowsMade() || (!first && !each()) || !!tied() || elig().filter((n) => n.ok).length < 2;
  /**
   * No machine can keep it, before a sign-in begins or after one ends: as `gone()`, never while one is on its way or
   * its profile is being named, so the last machine dropping for a moment never takes down a live sign-in or a made
   * profile's name step (a sign-in that then fails says it here). Review 1 #40777 Note A.
   */
  const nowhere = () => !again && stage() !== "working" && stage() !== "done" && props.machines().length > 0 && !elig().some((n) => n.ok);
  /**
   * What the sheet says in its fields' stead where no machine can keep it: the note, and a screen reader's words. A kind
   * that needs the member at the machine says so, as Runs on's "No screen" does: a connected machine with no screen is
   * none either (Review 1 #40777 Note B).
   */
  const nowhereSays = () => t(screen() ? "settingsInline.setupSheet.needsScreenConnectedNone.yes" : "settingsInline.setupSheet.needsScreenConnectedNone.no", { name: e.name, needs: needs(e) });
  /**
   * The machine it would be added on is gone (a connection's machine revoked, or a profile's): the hub refuses any Add
   * there, so none is offered. What is said, and where its button goes, is what the page there offers: a browser paired
   * again, a new profile, the companion it moves with moved, a vendor's sign-in made again, or Move.
   */
  const gone = () => hostGone() && stage() !== "working" && stage() !== "done";
  /**
   * The integration this one signs in through, where it moves with it: Detail's `tied`, read the same way
   * (`signsInWith`, the entry's own setup), so the sheet never says "Move X first" where the page draws no "Moves with".
   */
  const companion = (): Entry | undefined => (e.tier !== "remote" ? signsInWith(props.catalog(), e) : undefined);
  const goneCase = (): "pair" | "each" | "remote" | "tied" | "move" =>
    each() ? (kind() === "extension_pair" ? "pair" : "each") : e.tier === "remote" ? "remote" : companion() ? "tied" : "move";
  /**
   * Gone, and no machine still here can keep it (a profile signed in again counts too, which `nowhere()` leaves out):
   * nothing is promised that needs one. Said as `nowhere()` says it, and its foot offers to add a machine. Never for one
   * with no page (`gonePage`): it cannot be moved to a machine added, so none is asked for.
   */
  const stranded = () => gone() && gonePage() && !elig().some((n) => n.ok);
  const goneSays = (): string => {
    const c = goneCase();
    const lost =
      c === "pair" ? t("settingsInline.setupSheet.machineBrowserWasPairedGone") : c === "each" ? t("settingsInline.setupSheet.machineKeepsProfileGone") : t("settingsInline.setupSheet.machineKeepsGone", { name: e.name });
    if (stranded()) return `${lost} ${nowhereSays()}`;
    if (!gonePage()) return lost;
    switch (c) {
      case "pair":
        return t("settingsInline.setupSheet.pairAnotherBrowserInstead", { lost });
      case "each":
        return t("settingsInline.setupSheet.addNewProfileAnotherMachine", { lost });
      case "remote":
        return t("settingsInline.setupSheet.disconnectPageThenConnectAgain", { lost });
      case "tied":
        return t("settingsInline.setupSheet.moveAnotherMachineFirst", { lost, name: companion()!.name });
      default:
        return t("settingsInline.setupSheet.moveAnotherMachinePageFirst", { lost });
    }
  };
  /** The page that offers it: the companion's where it moves with one, else its own. */
  const goneTo = (): Entry => (goneCase() === "tied" ? companion()! : e);
  /** It has a page: one held back since it was connected has none, so no way on is said or offered. */
  const gonePage = () => settingsPathOf(goneTo()).length > 0;
  /** That page is the one on show (the sheet opened from it): its button never moves the address (M1). */
  const goneHere = () => hashOf(place()) === hashOf(settingsAt("integrations", goneTo().id));

  // ---------------------------------------------------------------- stages
  /** What each failure said in full, by the line it was said as (`keepRaw`). */
  const raws = new Map<string, string>();
  const say = (text: string) => {
    setSaid("");
    requestAnimationFrame(() => !ends.closed && setSaid(text));
  };
  const fault = () => {
    const s = stage();
    if (s !== "failed" && s !== "expired") return "";
    ver();
    return why() || (s === "expired" ? (parts.expired?.() ?? parts.fail?.() ?? "") : (parts.fail?.() ?? ""));
  };
  /** Moves to a stage: every timer of the last one ends, and a screen reader hears what changed. */
  const to = (s: Stage, w = "") => {
    gen++;
    stop();
    if (s !== "done") ends.reopen();
    // A new try, or a stop, lets an earlier one's Try again go: it would finish that one behind this one's failure.
    if (s === "working" || s === "idle") setProxyRetry(null);
    // Whatever the stage moves to ("Stop waiting", a code run out, a new try), a live sign-in still running on the
    // machine is ended there: never left waiting with nobody watching.
    stopStream();
    tick();
    if (s === "working") raws.clear();
    setStage(s);
    setWhy(w);
    say(w || (s === "working" ? t("settingsInline.places.waiting") : s === "failed" || s === "expired" ? (s === "expired" ? (parts.expired?.() ?? parts.fail?.() ?? "") : (parts.fail?.() ?? "")) : ""));
    // A wait takes the focus off the button that began it, onto the sheet's box, so a second press cannot cancel it. A
    // control the member is in keeps the focus; one that went away, or the box once the wait is over, hands it to the
    // primary, or to the sheet where there is none.
    requestAnimationFrame(() => {
      if (ends.closed) return;
      const sheet = document.querySelector<HTMLElement>(".um-int-sheet");
      if (!sheet) return;
      const at = document.activeElement;
      const pri = s === "working" ? null : sheet.querySelector<HTMLButtonElement>(".u-sheet-f .u-btn.pri:not(:disabled)");
      const lost = focusLeft(sheet, at, pri);
      const began = !!at && !!sheet.querySelector(".u-sheet-f")?.contains(at);
      if (s === "working" ? !lost && !began : !lost) return;
      (pri ?? sheet).focus({ preventScroll: true });
    });
  };
  const after = (ms: number, fn: () => void) => {
    const t = setTimeout(() => {
      timers.delete(t);
      if (!ends.closed) fn();
    }, ms);
    timers.add(t);
  };
  const every = (ms: number, fn: () => void) => ticks.add(setInterval(() => !ends.closed && fn(), ms));
  // A refusal or a tool's failure is said in one plain line (`failureCopy`): a CLI's frames, logs, JSON and its own
  // terminal sign-in hints never stand as the sheet's words. What it said in full is kept by the line it was said as,
  // for the fault's Details (`faultDetails`), and let go as the next try begins.
  const keepRaw = (c: FailureCopy): string => {
    if (c.details) raws.set(c.summary, c.details);
    return c.summary;
  };
  const words = (reason: string, fallback: string) => keepRaw(failureCopy(reason, fallback, "hub"));
  // A tool's own install or check failure (npm's reason, a probe's `Error: …`): its sentence kept where it is safe.
  const toolWords = (reason: string, fallback: string) => keepRaw(failureCopy(reason, fallback, "tool"));
  // A refusal whose line is chosen already (`remoteFinishWords`): said as it is, never read for a plainer one.
  const saidAs = (reason: string, said: string) => keepRaw(copyAs(reason, said));
  /** A line of the sheet's own over a failure that says nothing plain: what it did say is kept for Details. */
  const plainly = (line: string, ...raw: string[]): string => {
    const details = cleanDetails(raw.filter(Boolean).join("\n"));
    if (details) raws.set(line, details);
    return line;
  };
  /** What the failure on show said in full, where it said more than its line. */
  const faultDetails = () => raws.get(fault()) ?? "";

  // ---------------------------------------------------------------- the hub's calls, in the order a sign-in needs them
  const whileInstalling = async <T,>(name: string, work: () => Promise<T>): Promise<T> => {
    installOver();
    const mine = installNo;
    const at = hostName();
    setInstalling(true);
    let slow = false;
    slowTimer = setTimeout(() => {
      if (mine !== installNo) return;
      slow = true;
      setInstallSlow(true);
      say(t("settingsInline.setupSheet.settingUp", { name, setupHint: setupHint(at) }));
    }, INSTALL_SLOW_MS);
    try {
      return await work();
    } finally {
      if (mine === installNo) {
        // What was said of a slow one goes with it: a screen reader never finds "Setting up" over a code to scan.
        if (slow) say("");
        installOver();
      }
    }
  };
  /** A kind's own run about to install (`Setup.settingUp`), as `run` says it of its own. */
  const settingUp = () => {
    if (e.tier !== "remote") setInstalling(true);
  };
  const install = async (at = host()): Promise<string> => {
    if (e.tier === "remote") return "";
    const a = await whileInstalling(e.name, () => installCall(e.id, at));
    return a.ok ? "" : toolWords(a.reason, t("settingsInline.setupKinds.couldNotAdded", { name: e.name, hostName: hostName() }));
  };
  const connection = async (way?: string, at?: string): Promise<{ id: string } | { reason: string }> => {
    // Your Browser's other body gave way with rows it is taking back: those go first, so this one never builds on them.
    if (props.unified) await props.unified.settled();
    // One this sheet took back is never built on, even while the rows still list it.
    const k = conn();
    if (k && !ours.tookBack(k.id)) return { id: k.id };
    if (ours.connection) return { id: ours.connection };
    const [by, node] = [way ?? provider(), at ?? host()];
    const a = await inFlight.track(connectCall({ integration_id: e.id, ...(node ? { default_node: node } : {}), ...(by ? { way: by } : {}) }));
    if (!a.ok) {
      if (cancelled) undo();
      return { reason: words(a.reason, t("settingsInline.setupSheet.didNotConnect", { name: e.name })) };
    }
    ours.connection = a.output.id;
    setRowsMade(true);
    // Closed while it was on its way: taken back now that it has landed.
    if (cancelled) undo();
    return { id: ours.connection };
  };
  /** What is typed now, as it is sent. */
  const valuesNow = (): Record<string, string> => valuesSent({ ways, again, way: wayOf(provider()) }, values());
  /** The way in, name, level and values the profile this sheet made was last given. */
  let madeAs: Written = { way: "", name: "", fields: {} };
  /** A new profile's own name, before the member gives one: its way in's, but where that says how it is read or signed in. */
  const ownName = (id: string): string => {
    const way = wayOf(id);
    const taken = profiles().flatMap((p) => (p.id === ours.profile ? [] : [p.name]));
    // Dia chosen from Your Browser: its profile is named after its browser ("Dia"), never "Default".
    if (props.unified && e.id !== props.unified.parent.id) return freeName(DIA.name, taken);
    // Ways that say how to connect ("Browser sign-in", "API token") name no account of the member's.
    if (e.setup.providers_label === "How to connect") return profileNameFor({ taken });
    // A one-click way's name says where it reads ("Flighty app on this Mac"), and Telegram's how it signs in ("QR code
    // or phone"), never a profile's: Personal, Work.
    return profileNameFor({ way: ways && !importsLocally(way) && !way.telegram_auth ? (way.name ?? "") : "", taken });
  };
  const writes: ProfileWrites = {
    update: profileUpdate,
    // Nothing was sent, nothing is kept: a way with no secret of its own (a vendor's sign-in) is asked to forget none.
    forget: (id) => (handed ? profileSecretClear({ integration: e.id, profile: id, node: host() }) : Promise.resolve({ ok: true, output: {} })),
  };
  const profile = async (o: { name?: string; account?: string; node?: string; fields?: Record<string, string>; way?: string } = {}): Promise<{ id: string } | { reason: string }> => {
    const fields = o.fields ?? askedNow(valuesNow());
    // A kind that says which values it uses (`o.fields`) may leave out one the profile kept: that one goes.
    const write = Object.keys(fields).length > 0 || (!!o.fields && !!again && !sameValues(fields, again.fields ?? {}));
    // A profile from before its ways in were given takes the one it signs in with now, with its values.
    const from = again && !again.provider ? provider() : "";
    if (again) {
      const no = await writeAgain(writes, again.id, { ...(write ? { fields, ...(from ? { provider: from } : {}) } : {}), ...(o.account ? { account: o.account } : {}) });
      return no ? { reason: words(no.reason, t("settingsInline.setupSheet.didNotSignAgain", { name: again.name })) } : { id: again.id };
    }
    /** Adds a profile written as `w`: the sheet's own from then on. */
    const add = async (w: Written): Promise<Answer<{ id: string }>> => {
      const { way, name, level: lv, fields } = w;
      const a = await inFlight.track(profileAdd({
        integration_id: e.id,
        name,
        slug: slug(name, profiles().map((p) => p.slug)),
        ...(o.account ? { account_label: o.account } : {}),
        ...(each() ? { node: o.node ?? host() } : {}),
        ...(lv ? { capability_tier: lv } : {}),
        ...(way ? { provider: way } : {}),
        ...(Object.keys(fields).length ? { fields } : {}),
      }));
      if (!a.ok) {
        if (cancelled) undo();
        return a;
      }
      madeAs = w;
      ours.profile = a.output.id;
      setRowsMade(true);
      madeName = name;
      if (cancelled) undo();
      return a;
    };
    const way = o.way ?? provider();
    const now: Written = { way, name: o.name ?? ownName(way), level: level(), fields };
    if (ours.profile) {
      // Kept from a try that failed once its secrets were handed over: this one signs in the way and at the level
      // chosen now, with what is typed now. What the hub never changes in place, a way no profile moves to or files
      // written for another account (a mistyped address, put right), is a new profile: the old one goes first, its
      // secrets with it, and not gone, nothing is made beside it. The form has asked for the secrets again: the sealed
      // fields were emptied as sent.
      const id = ours.profile;
      const remakes = {
        remove: async (old: string): Promise<Answer<unknown>> => {
          if (cancelled) return CALLED_OFF;
          const a = await inFlight.track(removeProfile(e.id, { id: old, node_id: o.node ?? host() }, { node: o.node ?? host() }));
          // Gone already: one before it went through, its answer lost.
          if (!a.ok && !goneAlready(a.reason, old)) return a;
          removedDrafts.add(old);
          ours.profile = "";
          handed = false;
          return { ok: true, output: {} };
        },
        // Closed while the old one was being removed: nothing more is made.
        add: async (w: Written) => (cancelled ? CALLED_OFF : add(w)),
        track: inFlight.track,
      };
      const recreate = o.way !== undefined || providerSwitchForbidden(wayOf(madeAs.way), wayOf(way)) || swapsAccount(e.raw.profiles?.account_fields, madeAs, now, addressesOf(wayOf(madeAs.way)));
      const mended = await mendMade({ ...writes, ...remakes }, id, madeAs, way === madeAs.way ? { ...now, name: madeAs.name } : now, { recreate });
      // Closed meanwhile: what the sheet still holds goes now that nothing is on its way.
      if (cancelled) undo();
      if (mended.refused) return { reason: words(mended.refused.reason, t("settingsInline.setupSheet.didNotConnect", { name: e.name })) };
      madeAs = mended.written;
      madeName = madeAs.name;
      return { id: mended.profile };
    }
    const a = await add(now);
    return a.ok ? { id: a.output.id } : { reason: words(a.reason, t("settingsInline.setupSheet.didNotConnect", { name: e.name })) };
  };

  const run = async (f: Flow): Promise<void> => {
    to("working");
    const my = gen;
    const adds = !again && e.tier !== "remote";
    // Setting up from the press on, a take-back still going included: the sign-in's own words wait for the tool.
    if (adds) setInstalling(true);
    // A take-back an earlier try began (its failure, `fell`) ends first: this try never builds on a connection or a
    // profile about to go (Review 1 P2-1), however fast it follows "Stop waiting".
    await ours.settled();
    if (!live(my)) return;
    const fail = (w: string) => {
      if (!live(my)) return;
      if (!f.adopts) return to("failed", w);
      f.adopts.missed(w, raws.get(w) ?? "");
      to("idle", w);
    };
    const failSays = () => f.fail?.() ?? parts.fail?.() ?? t("settingsInline.setupSheet.didNotConnect", { name: e.name });
    /** Fails with the hub's word, or `w`; `more` is said after it. */
    const no = (r: string, w = failSays(), more = "") => fail(more ? sentences(words(r, w), more) : words(r, w));
    /**
     * A sign-in whose program was killed, which says nothing of the member, their code or the vendor: the kind's own
     * sentence where it gives one, or where its failure is that one already (it may name another: Google's, for a
     * calendar), else by the integration's name, never a way's ("Browser sign-in", "Personal").
     */
    const cutOff = () => f.killed?.() ?? (failSays().endsWith(couldNotFinish("")) ? failSays() : couldNotFinish(e.name));
    /** Fails as a program that ended says: mostly its exit code alone, where the kind's own sentence is the plainer one. */
    const noEnd = (r: string) => no(bareExit(r) ? "" : r, killed(r) ? cutOff() : undefined);
    // A first sign-in that does not finish leaves nothing behind it: what the sheet made is taken back as it says so,
    // never a profile left reading "Connected" behind a failed sheet, and the failure is said at once (a hub gone quiet
    // never holds the sheet on "Waiting…"); the next try waits for the take-back (`ours.settled`). A profile handed its
    // secrets keeps them for every later try of this sheet (the sealed fields are emptied once they are, M1), so trying
    // again never asks for them twice. The machine stays picked (`rowsMade` is never set back, #24889 N3): trying again
    // makes its rows there.
    const fell = (then: () => void): void => {
      if (!again) ours.fall();
      then();
    };
    const at = f.adopts?.node;
    // The machine pressed for is not the one the sheet is on any more: nothing is read from either.
    const strayed = () => at !== undefined && host() !== at;
    const STRAYED = t("settingsInline.setupSheet.machineChangedBeforeFinishedCheck");
    if (strayed()) return void fail(STRAYED);
    if (adds) f.phase?.("install");
    const added = adds ? await install(at) : "";
    if (!live(my)) return;
    if (added) return void fail(added);
    if (strayed()) return void fail(STRAYED);
    const k = await connection(f.adopts?.way, at);
    if (!live(my)) return;
    if ("reason" in k) return void fail(k.reason);
    let id = "";
    let imported = "";
    if (!f.noProfile) {
      const p = await profile({ fields: f.fields?.(), ...(f.name ? { name: f.name() } : {}), ...(f.adopts ? { way: f.adopts.way, node: f.adopts.node } : {}) });
      if (!live(my)) return;
      if ("reason" in p) return void fail(p.reason);
      id = p.id;
      // The secrets are read now, from the sealed fields, handed over once and let go; the fields are emptied.
      const read = f.secrets?.() ?? {};
      if (Object.keys(read).length) {
        handed = true;
        const s = await profileSecretSet({ integration: e.id, profile: id, node: host(), secrets: read });
        if (!live(my)) return;
        // Not handed over: the sealed fields still hold them for the next try.
        if (!s.ok) return fell(() => no(s.reason));
        ours.handed(id);
        f.clear?.();
      }
      // A one-click way: the machine reads the secret from the app itself and keeps it; the sheet is told only which
      // keys were kept and whose account it is. Refused, the machine's own sentence is said as it is (install, allow,
      // sign in, update, or switch to the pasted way).
      if (f.imports) {
        handed = true;
        f.phase?.("import");
        const s = await profileSecretImport({ integration: e.id, profile: id, node: host(), ...(provider() ? { provider: provider() } : {}) });
        if (!live(my)) return;
        if (!s.ok) return fell(() => fail(importRefusal(s.reason).words || words(s.reason, f.fail?.() ?? parts.fail?.() ?? t("settingsInline.setupSheet.didNotConnect", { name: e.name }))));
        ours.handed(id);
        imported = accountWords(s.output.account_label);
      }
      // A sign-in the machine's own CLI keeps: copied and checked there in one step, so a copy that does not pass is never
      // the profile's. What the sheet made for it goes, as any first try's that failed does.
      if (f.adopts) {
        if (strayed()) return fell(() => fail(STRAYED));
        f.adopts.verifying();
        const press = { integration: e.id, profile: id, node: f.adopts.node, attempt: attemptId() };
        adopting = press;
        const s = await profileLocalSigninAdopt(press);
        if (adopting === press) adopting = undefined;
        if (!live(my)) return;
        if (!s.ok) return fell(() => no(s.reason));
        handed = true;
        ours.handed(id);
        imported = adoptAccount(s.output.account_label);
        f.adopts.kept();
      }
      // Another profile's sign-in: copied by its machine or the hub, never through here.
      if (f.copies) {
        handed = true;
        // Never kept by a try that fails, as one typed is: the next copies them again, or is by hand.
        ours.handed("");
        f.phase?.("import");
        const s = await profileImport({ integration: e.id, profile: id, source: f.copies.profile.id, ...(provider() ? { provider: provider() } : {}) });
        if (!live(my)) return;
        if (!s.ok) return fell(() => no(s.reason, t("settingsInline.setupSheet.sSignCouldNotCopied", { name: f.copies!.from.name })));
      }
    }
    if (f.step) {
      f.phase?.("login");
      const args = { integration: e.id, ...(id ? { profile: id } : {}), ...(provider() ? { provider: provider() } : {}), node: host() };
      let oneShot = !(f.stream && f.step === "login");
      if (!oneShot) {
        // The rows this try stands on as its stream starts: what a late end of it may take back, and nothing else.
        const mine = { profile: ours.profile, connection: ours.connection };
        const session = runOwnerStepStream({ ...args, ...(f.mode ? { mode: f.mode } : {}) }, (found) => live(my) && f.found?.(found));
        endStream = session.cancel;
        answerStream = session.answer;
        // Its program waits for the code the page shows: handed over while it runs, and its end says how it went.
        if (f.code && wayOf(provider()).login_stdin_code) {
          f.code(async (code) => {
            const a = await session.input(code);
            return a.ok || !live(my) ? "" : words(a.reason, t("settingsInline.setupSheet.codeWasNotSentPaste"));
          });
        }
        // Its program finishes by itself once approved on its machine, or takes the code its page shows anywhere else:
        // whichever comes first ends the wait. A code given ends the waiting program first (the machine keeps its
        // pending sign-in for the second step); one turned down leaves that sign-in as it was, so it may be pasted again.
        let given = false;
        let over = false;
        let endsIt = session.cancel;
        const byCode =
          f.code && mayPasteCode(wayOf(provider()))
            ? new Promise<OwnerStepEnd>((finished) =>
                f.code!(async (code) => {
                  given = true;
                  session.cancel();
                  // The wait goes on without its program: whatever ends the stage ends it as it would have the program.
                  if (endStream === endsIt) endStream = endsIt = () => finished({ state: "cancelled", found: {}, reason: "" });
                  const s = await ownerStepComplete({ ...args, code });
                  if (over || !live(my)) return "";
                  if (!s.ok) return words(bareExit(s.reason) ? "" : s.reason, killed(s.reason) ? cutOff() : t("settingsInline.setupSheet.codeDidNotWorkCheck"));
                  finished({ state: "done", found: {}, reason: "" });
                  return "";
                }),
              )
            : undefined;
        // Ended by the code given, it says nothing of how the sign-in went: that is the code's to say.
        const byItself = session.done.then((it) => (given && it.state === "cancelled" ? new Promise<OwnerStepEnd>(() => {}) : it));
        const end = await (byCode ? Promise.race([byCode, byItself]) : session.done);
        over = true;
        if (endStream === endsIt) endStream = answerStream = undefined;
        if (!live(my)) {
          session.cancel();
          // Stopped or run out while it streamed (the sheet still open): nothing it made is left behind the next
          // stage. A close takes back through `callOff` instead. Only this try's own rows: a newer try started
          // meanwhile ("Stop waiting", then at once "Show a QR code", or another way chosen) keeps its own
          // (Review 1 P2-1).
          if (!again && !ends.closed) ours.fall(mine);
          return;
        }
        // The one-shot step has nowhere to take a code: a machine from before live sign-ins is updated first.
        if (end.legacy && f.code) return fell(() => fail(t("settingsInline.setupSheet.updatePillThenTryAgain", { hostName: hostName() })));
        if (end.legacy) oneShot = true;
        else if (end.state === "expired") return fell(() => to("expired"));
        else if (end.state === "cancelled") return fell(() => (end.reason ? no(end.reason) : to("idle")));
        // A program that ended by itself mostly says only its exit code: the kind's own sentence is the plainer one, with
        // what the program printed under Details. A reason that says more (the network was gone) is said.
        else if (end.state !== "done") return fell(() => (bareExit(end.reason) ? fail(plainly(killed(end.reason) ? cutOff() : failSays(), end.reason, end.output ?? "")) : noEnd(end.reason)));
        // The program printed its page and ended: its second step takes the code, once the member pastes it.
        else if (f.code && pastesCode(wayOf(provider())) && wayOf(provider()).login_complete_args?.length) {
          if (!end.found.url) return fell(() => no(""));
          const code = await new Promise<string>((given) => f.code!(async (c) => (given(c), "")));
          if (!live(my)) return;
          const s = await ownerStepComplete({ ...args, code });
          if (!live(my)) {
            // Stopped while the machine finished it: what it made goes, as a stopped stream's does.
            if (!again && !ends.closed) ours.fall(mine);
            return;
          }
          if (!s.ok) return fell(() => noEnd(s.reason));
        }
      }
      if (oneShot) {
        const s = await ownerStep({ ...args, step: f.step });
        if (!live(my)) return;
        if (s.ok) f.found?.(readStepOutput(s.output));
        if (!s.ok) return fell(() => noEnd(s.reason));
      }
    }
    if (id && !f.noTest) {
      f.phase?.("test");
      const one = await profileTest(e.id, id, host());
      if (!live(my)) return;
      // Its step answered: a check that failed is never said as the step refused (#45188).
      // A secret copied from another profile that the vendor takes there and not here: made for less than this needs.
      if (!one.ok && f.copies?.hint && refusedSignIn(one.reason)) {
        const from = f.copies;
        setSpent((s) => [...s, from.profile.id]);
        return fell(() => fail(plainly(from.hint, one.reason)));
      }
      // One that never reached its server (its certificate, no connection) is never said as the key refused.
      const hasServer = asksForServer(wayOf(provider()).fields);
      const unreached = (reason: string) => testReachFailure({ reason, name: e.name, step: f.step, hasServer });
      if (!one.ok) {
        const more = f.untested?.();
        const reached = unreached(one.reason);
        if (reached) return fell(() => fail(saidAs(one.reason, more ? sentences(reached, more) : reached)));
        return fell(() => no(one.reason, testFailWords({ step: f.step, name: e.name, fail: failSays() }), more));
      }
      const token = f.verify?.() ?? "";
      if (token) {
        const v = await ownerStep({ integration: e.id, step: "probe", profile: id, node: host(), verifyToken: token });
        if (!live(my)) return;
        if (!v.ok) {
          const reached = unreached(v.reason);
          return fell(() => (reached ? fail(saidAs(v.reason, reached)) : no(v.reason, t("settingsInline.setupSheet.didNotAcceptToken", { name: e.name }))));
        }
      }
    }
    const account = (f.account?.() ?? "") || imported;
    const m: Made = f.made?.(account) ?? {};
    // One browser among Your Browser's keeps the browser's name it was made with ("Dia"): what is a machine's own is
    // else named after the machine, which its row already says under the name.
    await finish({ ...m, ...(props.unified && m.given ? { given: madeName || e.name } : {}), ...(f.adopts ? { accountKept: true } : {}), account: account || undefined, profile: id || undefined, connection: k.id });
  };

  const answer = async (kind: PromptKind, value: string): Promise<string> => {
    const a = await (answerStream?.(kind, value) ?? Promise.resolve({ ok: false as const, reason: t("settingsInline.setupSheet.signHasEndedTryAgain") }));
    return a.ok ? "" : words(a.reason, t("settingsInline.setupSheet.couldNotSentTryAgain"));
  };

  /** What follows a sign-in that answered: Ruling 36's switch, a thread's project, then the last step or a toast. */
  const finish = async (m: Made): Promise<void> => {
    const my = gen;
    // Set again below only by a write that did not save: one left from an earlier try names rows that may be gone.
    setProxyRetry(null);
    const k = m.connection ?? conn()?.id ?? ours.connection;
    // Left as it was, nothing is written (a new connection is open to other machines by default); flipped here, the
    // owner's word: off as `proxy_allowed: false`, or on again over an off kept from before.
    const w = await saveOthers({ connection: k, offered: offerProxy(), pick: proxyPick(), now: conn()?.proxy_allowed !== false, update: updateConnection });
    // Closed or stopped ("Stop waiting", "Back") while it was on its way: taken back already, so nothing more is written
    // or shown, and no Try again is left to write to a connection that is gone.
    if (!live(my)) return;
    // Never closed as if saved: why, and Try again, with the sheet open (P2-5). Not finished meanwhile (P2-B): Cancel,
    // or the screen going away, takes back what it made rather than leaving it open to other machines.
    if (!w.ok) {
      setProxyRetry(m);
      to("failed", words(w.reason, t("settingsInline.setupSheet.otherMachinesSandboxesWasNot")));
      return;
    }
    const id = m.profile ?? ours.profile;
    // The account that answered is kept on the profile, a first sign-in's and one signed in again alike (the account
    // behind a refreshed token may be another, or named now where it was not before).
    if (id && m.account && !m.accountKept && (!again || !labelStands(e, again, m.account))) await profileUpdate({ profile: id, account_label: m.account });
    // Closed or stopped meanwhile: taken back, so its project is never given it.
    if (!live(my)) return;
    // A raise agreed to, here or before the sheet opened, is kept only now that its sign-in has answered. A hosted
    // server's was raised by the hub as it signed in; any other way's is written here. One raised further meanwhile is
    // never lowered.
    const raisedTo = again && (raiseTarget && raiseConfirmed() ? raiseTarget : askedRaise);
    if (again && raisedTo && rankOf(profiles().find((p) => p.id === again.id)?.capability_tier ?? keptLevel) < rankOf(raisedTo)) {
      const a = await profileUpdate({ profile: again.id, capability_tier: raisedTo });
      if (!live(my)) return;
      // Never closed as if raised: agents still could not use it.
      if (!a.ok) {
        setProxyRetry(m);
        to("failed", words(a.reason, t("settingsInline.setupSheet.newLevelWasNotSaved")));
        return;
      }
    }
    // The new profile's first access (open point 4): from a thread, that thread's project at the level chosen.
    if (id && req.project && !again) {
      const place = { kind: "project" as const, project: req.project };
      const had = policyFor(rows.policies(), place, e.id);
      const lv = level() ?? defaultLevel(e) ?? "standard";
      // A project that uses every profile already reaches the new one: its policy is left as it is.
      if (!had?.all_profiles) {
        // Every level sent is one the integration offers: a legacy level a place still holds is held down to one, and
        // dropped where it is under every offered level (it gives nothing), never raised (#14120).
        const offered = offeredLevels(e);
        const kept = grantsOf(had, offered, profiles()).filter((g) => g.profile !== id);
        const mine = clampOffered(offered, lv);
        await setAccess({ place, integration_id: e.id, all_profiles: false, max_capability_tier: clampOffered(offered, had?.max_capability_tier ?? lv) ?? wholeStart(offered), profiles: [...kept, ...(mine ? [{ profile: id, max_capability_tier: mine }] : [])] });
      }
    }
    if (!live(my)) return;
    // Finished only now, its last write answered: closed before this, what it made is taken back, never kept unsaid.
    ends.finishing();
    if (m.closes || again || !id) {
      const name = again?.name ?? e.name;
      done({ connection: k, profile: id || undefined, account: m.account, name });
      // One that signs in to nothing was only raised, or given other values.
      const kept = raisedTo ? t("settingsInline.setupSheet.raised", { name, levelWord: levelWord(raisedTo) }) : t("settingsInline.setupSheet.updated", { name });
      toast(m.toast ?? (again && signsInToNone() ? kept : again ? (m.account ? t("settingsInline.setupSheet.signedAgain", { account: m.account }) : t("settingsInline.setupSheet.signedAgain2", { name })) : t("settingsInline.setupKinds.added", { name: e.name, hostName: hostName() })));
      return;
    }
    setMade({ ...m, profile: id, connection: k });
    to("done");
    const how = madeSays(m, e.name);
    say(`${how.lead}${how.who}`);
  };

  const live = (g: number) => !ends.closed && g === gen;
  // A review build's sample: the last step as a sign-in that answered leaves it, with nothing signed in and nothing made.
  if (REVIEW && req.sample) {
    const t = setTimeout(() => {
      setMade({ account: req.sample!, given: e.name });
      to("done");
    }, 900);
    onCleanup(() => clearTimeout(t));
  }

  // ---------------------------------------------------------------- closing
  /**
   * Takes back what the sheet made: the profile's secrets forgotten on its machine and the profile removed, then the
   * connection where it has no other profile (`madeRows.ts`). Each id is let go as it is taken back, so nothing goes
   * twice; with a create still on its way it takes nothing back and ends at once (`takeBack` waits for the create
   * first). The sheet's own closing never waits.
   */
  const undo = () => ours.undo();
  /**
   * A kind's take-back (`Setup.takeBack`): every create still on its way lands first, then what this sheet made goes,
   * so a row that lands after "Stop waiting" is taken back with the rest rather than left behind the idle sheet. It
   * ends once every take-back before it has ended too: one that finds nothing left to take (an earlier one already let
   * its ids go) still waits for that earlier one's rows to be gone, so a new try never builds on a connection about to
   * go.
   */
  const takeBack = () => ours.takeBack();
  /** A kind's stopped or run-out try (`Setup.fall`). */
  const fall = () => {
    if (!again) ours.fall();
  };
  /**
   * A press of "Use existing sign-in" still being checked on its machine is stopped there: a profile signed in again has
   * no row to take back, and would be given the sign-in once its check passed, after the member had said no. One the
   * machine had kept already is said, never passed over.
   */
  const stopAdopting = () => {
    const press = adopting;
    adopting = undefined;
    if (!press) return;
    void profileLocalSigninCancel(press).then((a) => {
      if (!again || (a.ok && a.output.stopped)) return;
      toast(
        a.ok
          ? { text: t("settingsInline.setupSheet.tooLateCancel"), subtitle: t("settingsInline.setupSheet.signedAgain2", { name: again.name }) }
          : { text: t("settingsInline.setupSheet.cancelNotConfirmed"), subtitle: t("settingsInline.setupSheet.mayHaveSignedAgain", { name: again.name, machineIn: machineIn(props.machines(), press.node) }), tone: "fault" },
      );
    });
  };
  /** The kind ends what it began, and what was made is taken back, a row a call still in flight makes included. */
  const letGo = () => {
    cancelled = true;
    gen++;
    stopStream();
    stopAdopting();
    // The kind's own step may name what the sheet made (a browser's profile): that goes back once the step is done.
    const ending = (parts.cancel ?? kindCancel)?.();
    if (ending instanceof Promise) void ending.catch(() => undefined).finally(undo);
    else undo();
  };
  /** Called off before it was done: let go, and whoever opened it hears so. */
  const callOff = () => {
    letGo();
    req.onCancel?.();
  };
  /** Ends the sheet. Before it is done, what it made is taken back and the kind ends what it began. */
  const close = () => {
    if (!ends.close(made())) return;
    stop();
    props.setOpen(false);
    queueMicrotask(() => setupRequest() === req && closeSetup());
  };
  const done = (m: { connection?: string; profile?: string; account?: string; name: string }) => {
    req.onDone?.({ ...m, integration: e.id });
    ends.done();
    stop();
    props.setOpen(false);
    queueMicrotask(() => setupRequest() === req && closeSetup());
  };
  const goTo = (id: string) => {
    close();
    openIntegrations(id);
  };
  /**
   * The integration recommended over this way in, set up in this sheet's stead. Let go as a close lets go, but said
   * done first and never cancelled: `onCancel` goes on to the new sheet, which gives the focus back when it is closed.
   * The page behind follows only where it is this integration's own; a thread or Inbox stays where it is. `onDone` is
   * left out (a thread's card binds it to this integration), as are the way, the level and the stage, all this one's.
   */
  const switchTo = (id: string) => {
    if (ends.closed) return;
    letGo();
    stop();
    ends.done();
    if (hashOf(place()) === hashOf(settingsAt("integrations", e.id))) openIntegrations(id);
    openSetup({ integration: id, project: req.project, thread: req.thread, remote: req.remote, node: req.node, onCancel: req.onCancel });
  };
  /** Closes, then brings the page's Runs on into view with the focus on its first control (Move's choice). */
  const showRunsOn = () => {
    close();
    // Two frames: after the sheet has gone and given the focus back to what opened it.
    requestAnimationFrame(() =>
      requestAnimationFrame(() => {
        // The section the heading names (LSection puts the id on its heading).
        const s = document.getElementById("int-host")?.closest("section");
        if (!s) return;
        s.scrollIntoView({ block: "center" });
        s.querySelector<HTMLElement>("select:not(:disabled), button:not(:disabled), [role=switch]")?.focus({ preventScroll: true });
      }),
    );
  };

  // ---------------------------------------------------------------- "Can do"
  /**
   * The level and what it lets it do. A second sign-in keeps its profile's level, so it is said, not asked; one raised
   * here says it too. `raise`: the question before that, on the same row (its value the kept level, then the new one),
   * so agreeing changes what the row ends with and moves nothing.
   */
  function Can(p: { label?: string; lines?: (l: Level) => string[]; always?: boolean; raise?: boolean; note?: LevelNote } = {}): JSX.Element {
    const levels = offeredLevels(e);
    const kid = `um-int-can-${++canSeq}`;
    const linesAt = (l: Level): string[] => {
      if (p.lines) return p.lines(l);
      const own = permissionsFor(wayOf(provider()), l);
      return own.length ? own : [CAN[l]];
    };
    const at = () => (p.raise ? raiseTarget : level());
    const lines = () => {
      const l = at();
      return l ? linesAt(l) : [];
    };
    /** The levels there are to choose from here: none where the level is said, so nothing under it can change. */
    const choices = levels.length > 1 && !again && !p.raise ? levels : [];
    const note = p.note && levels.includes(p.note.level) ? p.note : undefined;
    const noteAt = (l: Level | undefined) => <Show when={l === note?.level && note}>{(n) => n().draw()}</Show>;
    /** One plain line of what the level does ("Reads and makes changes"): a ledger row, its choice on the end edge. */
    const inline = () => !p.label && oneLineEach(levels, linesAt);
    const choice = () => (
      <Show when={levels.length > 1 && !again} fallback={p.raise ? <Rise /> : <p class="um-int-v">{levelWord(level())}</p>}>
        <Seg
          label={p.label ?? t("settingsInline.setupSheet.canDo")}
          value={level() ?? levels[0]!}
          disabled={stage() === "working"}
          options={levels.map((l) => ({ value: l, name: levelWord(l) }))}
          onChange={(l) => {
            setLevel(l);
            say(levelWord(l));
          }}
        />
      </Show>
    );
    return (
      <Show when={levels.length && (!again || p.always || p.raise || raiseConfirmed())}>
        <Show
          when={inline()}
          fallback={
            <div class="um-int-f" data-k="can">
              <span class="um-int-k" id={kid}>
                {p.label ?? t("settingsInline.setupSheet.canDo")}
              </span>
              {choice()}
              <LevelRoom
                levels={choices}
                draw={(l) => (
                  <>
                    <Scopes lines={linesAt(l)} />
                    {noteAt(l)}
                  </>
                )}
              >
                <Scopes lines={lines()} label={t("settingsInline.setupSheet.whatLetsDo", { lowLevelOf: lowLevelOf(at()) })} />
                {noteAt(at())}
              </LevelRoom>
            </div>
          }
        >
          <div class="um-int-f" data-k="can" data-row="inline" data-stack={levels.length > 2 && !again ? "" : undefined}>
            <div class="um-int-row-l">
              <span class="um-int-k" id={kid}>
                {t("settingsInline.setupSheet.canDo")}
              </span>
              {/* "Reads only" under "Can do" where the row already ends in "Read-only" says it twice. */}
              <Show when={(levels.length > 1 || lines()[0] !== CAN.read_only) && lines()[0]}>{(line) => <span class="um-int-row-s">{line()}</span>}</Show>
            </div>
            <div class="um-int-row-r">{choice()}</div>
          </div>
          <Show when={note}>
            <LevelRoom levels={choices} draw={noteAt}>
              {noteAt(at())}
            </LevelRoom>
          </Show>
        </Show>
      </Show>
    );
  }

  // ---------------------------------------------------------------- the raise, asked before the sign-in (#64359)
  /** When it was agreed to (`pressTime`): the sign-in's own button then stands where Raise did (`btn`). */
  let raisedAt = -Infinity;
  /** The member agrees to the raise: only now is the sheet at the new level, and only now is the kind drawn. */
  const agreeRaise = (e?: MouseEvent) => {
    if (raiseSettled()) return;
    raisedAt = pressed(e);
    setLevel(raiseTarget);
    setRaiseConfirmed(true);
    say(t("settingsInline.setupSheet.canDo2", { levelWord: levelWord(raiseTarget) }));
    handOn();
  };
  /** The level now, and the one it goes to. */
  function Rise(): JSX.Element {
    return (
      <p class="um-int-v um-int-rise">
        <span>{levelWord(keptLevel)}</span>
        <Ic i="i-go" />
        <span class="u-sr">{t("settingsInline.setupSheet.to")}</span>
        <strong>{levelWord(raiseTarget)}</strong>
      </p>
    );
  }
  /**
   * Why and whose, then what the level goes from and to with what that lets it do: laid out as the hosted sign-in that
   * takes its place (a sentence, then Can do), so agreeing moves nothing. Its two answers are the foot's.
   */
  function Raise(): JSX.Element {
    return (
      <div class="um-int-group">
        <p class="um-int-say um-int-now um-int-raise-why" data-hosted={kind() === "remote_mcp_oauth" ? "" : undefined}>
          <Within words={raiseWhy(asPart(again?.name ?? ""))} draw={(v) => <strong>{v}</strong>} />
        </p>
        <Can raise />
      </div>
    );
  }

  // ---------------------------------------------------------------- set up from another integration's profile
  /** Profiles whose secret the vendor refused here: not offered again, so the form is what is left. */
  const [spent, setSpent] = createSignal<readonly string[]>([], { ownedWrite: true });
  const imports = (id: string) =>
    again || !offersProfileImport()
      ? []
      : importSources({
          way: wayOf(id),
          catalog: props.catalog(),
          profiles: rows.profiles(),
          connections: rows.connections(),
          machines: props.machines(),
          fixed: fixedHost() ? host() : "",
          can: (node) => elig().some((n) => n.id === node && n.ok),
        }).filter((s) => !spent().includes(s.profile.id));
  const take = (s: ImportSource) => {
    setValues((o) => ({ ...o, ...s.fields }));
    if (s.node && s.node !== host()) setPicked(s.node);
    // Read by the run that follows at once: a signal's read lags its write until the flush.
    flush();
  };

  // ---------------------------------------------------------------- the context a kind is given
  const makeSetup = (id: string): Setup => {
    const way = wayOf(id);
    const k = kindOf(way);
    return {
      request: req,
      entry: e,
      catalog: props.catalog,
      kind: k,
      way,
      provider: id,
      ways,
      open: openWays,
      pick: pickWay,
      imports: () => imports(id),
      take,
      who: ways ? (way.name ?? e.name) : e.name,
      again,
      conn,
      stage,
      why,
      to,
      level,
      host,
      hostName,
      stay: () => {
        const at = host();
        setPicked(at);
        return at;
      },
      machine,
      here: isHere,
      remote: e.tier === "remote" || k === "remote_mcp_oauth",
      vendor: vendorOf(e),
      values: () => askedNow(),
      setValue: (name, v) => setValues((o) => ({ ...o, [name]: v })),
      now,
      say,
      after,
      every,
      use(p) {
        parts = p;
        kindCancel = p.cancel;
        setVer((v) => v + 1);
        onCleanup(() => {
          if (parts === p) parts = {};
        });
      },
      pressed,
      Can,
      install,
      installing,
      settingUp,
      installSlow,
      whileInstalling,
      connection,
      profile,
      run,
      answer,
      finish,
      takeBack,
      fall,
      words,
      saidAs,
      toolWords,
      detailsOf: (line: string) => raws.get(line) ?? "",
      goTo,
      live,
      gen: () => gen,
      ...(uni ? { unified: { pick: pickNow, choose: (id: string) => choosePick(id, false), detected: detectedHere, options: browserChoicesHere, polls: true as const } } : {}),
    };
  };

  /** Another way chosen: the sheet under the control changes in place, what was typed that is not secret stays. */
  const choose = (id: string) => {
    if (id === provider()) return;
    gen++;
    stopStream();
    stop();
    tick();
    setProvider(id);
    setStage("idle");
    setProxyRetry(null);
    setWhy("");
    say(ways?.find((w) => w.id === id)?.name ?? "");
  };
  /** The member's own pick of a way: from then on the machine chosen no longer changes it. */
  const pickWay = (id: string) => {
    setChosen(true);
    choose(id);
    // A line or a button that went with the way it was drawn for hands the focus on.
    handOn();
  };

  // A sheet whose ways name their systems starts on the one for the machine chosen, and follows it while the member has
  // not named one: a Mac reads the Flighty app in one click, Linux pastes an account token. Never mid-sign-in.
  createEffect(
    () => (byMachine && !chosen() ? wayForMachine(openWays(), machine()?.os, "") : ""),
    (id) => {
      if (!id || id === provider() || stage() === "working" || stage() === "done") return;
      choose(id);
    },
  );

  // ---------------------------------------------------------------- a sign-in already on the machine (localAdopt.ts)
  const adopt = useLocalAdopt({
    // Your Browser's sheet looks for none: its chips say already which browsers the machine has, Dia among them.
    integration: props.unified ? "" : e.id,
    name: e.name,
    again,
    ownWay,
    legacyWay: ways ? (e.setup.legacy_provider ?? undefined) : undefined,
    host,
    hostName,
    // Nor while a raise is waited on (`raiseSettled`): it signs in at the new level too, so it is offered once that is agreed to.
    idle: () => stage() !== "working" && stage() !== "done" && raiseSettled() && !nowhere() && !gone() && !wayGone(),
    wayOf,
    pressed,
    run: (f, phase, missed) => {
      // The machine pressed for is the sheet's from here on: one that connects meanwhile never takes its place.
      setPicked(f.node);
      // From the list of ways in: on the one it signs in with, so what follows is drawn as after any other sign-in.
      const listed = listing();
      if (listed && f.way) setProvider(f.way);
      return run({
        adopts: {
          // The way a pasted token goes in is left unsaid: a profile naming none signs in that way, and is not asked for
          // the values typed beside a pasted one (AWS's key ID, sealed with its key).
          way: f.way && f.way !== e.setup.legacy_provider ? f.way : "",
          node: f.node,
          verifying: () => phase("verify"),
          // Pressed from inside another way in: the sheet moves to the one it signed in with only now, so a press that
          // was not used leaves what was typed there as it was.
          kept: () => {
            if (f.way && provider() !== f.way) setProvider(f.way);
          },
          missed: (why, details) => {
            if (listed) setProvider("");
            missed(why, details);
          },
        },
        fields: () => ({}),
        noTest: true,
        // A machine's own service goes by the machine, as it does added the usual way.
        ...(kindOf(wayOf(f.way || provider())) === "none" ? { name: hostName, made: () => ({ given: hostName() }) } : {}),
      });
    },
  });

  // ---------------------------------------------------------------- the parts of the column
  /** Its form is on show: nothing waits, nothing is done, and no raise is asked. The way in and Runs on go with it. */
  const idle = () => stage() !== "working" && stage() !== "done" && raiseSettled();
  // ---------------------------------------------------------------- Your Browser's browsers (`Unified`)
  const uni = props.unified;
  /** Your Browser or Dia had a profile when the sheet opened: its title stays put as the bodies swap. */
  const hadAny = !!uni && [uni.parent.id, ...unifiedChildrenOf(uni.parent.id)].some((id) => profilesOf(rows.profiles(), id).length > 0);
  const uniStores = uni?.parent.setup.extension_pair?.stores ?? [];
  /** The browsers offered on the chosen machine: every store's, and Dia on a Mac. */
  const browserChoicesHere = (): BrowserOption[] => browserOptions(uniStores, !!uni && uni.offersDia(host()));
  const detectedHere = (): string[] => uni?.detected(host()) ?? [];
  /** The browsers already connected on the chosen machine, by the store each profile was paired from. */
  const connectedHere = (): string[] => {
    if (!uni) return [];
    const k = connectionOf(rows.connections(), uni.parent.id);
    const mine = profilesOf(rows.profiles(), uni.parent.id).filter((p) => profileMachine(k, p) === host());
    const ids = mine.map((p) => storeNamed(uniStores, str(p.fields?.browser_app) || str(p.fields?.browser_name) || p.name)?.browser ?? "").filter(Boolean);
    return uni.diaOn(host()) ? [...ids, DIA.id] : ids;
  };
  /** The browser chosen, else the one the choice starts on (`firstPick`). */
  const pickNow = (): string => uni?.pick() || firstPick({ options: browserChoicesHere(), detected: detectedHere(), connected: connectedHere(), asked: again ? undefined : req.integration === DIA.id ? DIA.id : undefined });
  /** A browser chosen: the other body where it is the other backend's, the machine and the level carried there. */
  const choosePick = (id: string, tell = true) => {
    if (!uni) return;
    // Another browser lets the last one's failure go, its note and its Try again alike: that would finish the last one,
    // not pair this one (#81406, #88635). Never a pairing under way, whose poll names the browser that answered.
    if (id !== pickNow() && (stage() === "failed" || stage() === "expired")) to("idle");
    uni.choose(id, { node: host(), level: level() });
    if (tell) say(browserChoicesHere().find((o) => o.id === id)?.name ?? "");
  };
  // What the chosen machine has, read as the sheet opens and again each time Runs on changes, before anything is
  // connected there: the newest read alone answers, and one for a machine no longer chosen says nothing. Once the hub has
  // said what it can do: one that reads no machine by name would answer for another, so it is not asked.
  let polls = 0;
  if (uni && !uni.fixed) {
    // Through a memo: an effect runs again on every run of its compute, even for the same machine (the line's status and
    // the machines' health move often), and each run would ask again and drop the answer on its way.
    const asks = createMemo(() => (idle() && machine()?.connected && status()?.features ? host() : ""));
    createEffect(
      asks,
      (h) => {
        if (!h) return;
        const my = ++polls;
        if (!linePairsByNode()) return void (untrack(() => uni.detected(h)) ?? uni.setDetected(h, []));
        void pairPoll(uni.parent.id, undefined, h).then((a) => {
          // A late answer once a try has begun (Continue pressed) never moves the browser under it (Review 1 P2-1).
          if (my !== polls || ends.closed || untrack(host) !== h || !untrack(idle)) return;
          // No answer to read: the choice falls back to Chrome, Edge (and Dia), and stops waiting.
          if (!a.ok) return void (uni.detected(h) ?? uni.setDetected(h, []));
          // By its store's id: a machine from before says a browser's name ("Chrome"), a new one its id ("opera_gx").
          uni.setDetected(h, (a.output.detected_browsers ?? []).map((d) => (d.toLowerCase() === DIA.id ? DIA.id : (storeNamed(uniStores, d)?.browser ?? d))));
        });
      },
    );
    // Dia's body, Runs on moved to a Mac where Dia is connected already (or away from one): drawn again there, so it
    // allows that one again rather than add a second beside it, or adds one where there is none (Review 1 M8).
    createEffect(
      () => (e.id !== uni.parent.id && idle() && !rowsMade() && !!host() && uni.offersDia(host()) ? `${host()}|${uni.diaOn(host())?.id ?? ""}` : ""),
      (now) => {
        if (!now) return;
        const [h = "", there = ""] = now.split("|");
        if (there !== (again?.id ?? "")) uni.redraw({ node: h, level: untrack(level) });
      },
    );
    // Dia's body, Runs on moved to a machine Dia is not offered on (no Mac): the choice goes to the browser it starts
    // on there, Your Browser's body drawn on that machine at the level chosen, and nothing of Dia's is left behind.
    createEffect(
      () => (e.id !== uni.parent.id && idle() && !rowsMade() && !!host() && !!props.machines.loaded?.() && !uni.offersDia(host()) ? host() : ""),
      (h) => {
        if (!h) return;
        const options = browserOptions(uniStores, false);
        uni.choose(firstPick({ options, detected: uni.detected(h) ?? [], connected: untrack(connectedHere) }), { node: h, level: untrack(level) });
      },
    );
    // All the machine has is Dia: the choice starts there, its own body drawn (never once the member has chosen).
    createEffect(
      () => (e.id === uni.parent.id && !uni.pick() && !again && idle() && pickNow() === DIA.id ? host() : ""),
      (h) => {
        if (h) choosePick(DIA.id, false);
      },
    );
  }
  /** The browser choice, drawn by the sheet over either body: while nothing is begun, and there is a machine for it. */
  const picking = (): BrowserPicking | null =>
    uni && !uni.fixed && idle() && !gone() && !nowhere()
      ? { options: browserChoicesHere(), detected: machine()?.connected ? uni.detected(host()) : [], connected: connectedHere(), value: pickNow(), machine: hostName(), onChange: (id) => choosePick(id) }
      : null;
  /**
   * What the member agrees to with Dia, as with any other browser: Your Browser's own first sentence, then how Dia is
   * worked in, and (Standard alone) the debug mode that page control needs, as Dia's manifest says it (`tips`).
   */
  const diaSays = (l: Level | undefined): string[] => {
    if (!uni) return [];
    const first = uni.parent.setup.extension_pair?.trust_disclosure?.[0];
    return diaConsent({ first, machine: hostName(), standard: l === "standard" });
  };
  /**
   * The same, drawn over Dia's body; nothing for any other sheet, which has no `Unified` to read. It stands over the
   * choice of level and says more at Standard, so it takes the tallest level's room too (`LevelRoom`).
   */
  const diaAgree = () => {
    if (!uni || e.id === uni.parent.id || again || !idle() || gone() || nowhere()) return null;
    const at = (l: Level | undefined) => (
      <div class="um-int-group">
        <For each={diaSays(l)}>{(line, i) => <p class={i() ? "um-int-say" : "um-int-say um-int-now"}>{line}</p>}</For>
      </div>
    );
    return (
      <LevelRoom levels={offeredLevels(e)} draw={at}>
        {at(level())}
      </LevelRoom>
    );
  };
  /** Dia already connected on that Mac: said once, over its Allow again. */
  const diaThereSays = () => (uni && e.id !== uni.parent.id && again && !uni.fixed ? t("settingsInline.setupSheet.diaAlreadyConnected", { hostName: hostName() }) : "");

  const listing = () => mode === "list" && !provider() && !again;
  /** What a sheet opened to raise a profile that signs in to nothing is for, from its first draw to its last. */
  const raises = raisesTo(e, again, req.level);
  const title = createMemo(() => (wayGone() ? titleOf({ name: e.name, kind: kind(), again, more: false, picking: true }) : raises && signsInToNone() ? titleOf({ name: e.name, kind: "none", again, more: false, level: raises }) : uni ? unifiedTitle({ parent: uni.parent.name, kind: kind(), again: uni.fixed ? again : undefined, dia: e.id !== uni.parent.id, more: hadAny }) : titleOf({ name: e.name, kind: kind(), again, more: !first && hadProfiles, picking: listing() })));
  /**
   * What the chosen way recommends in its stead (`auth.providers[].instead`: Google Workspace for Gmail), before a new
   * sign-in begins or once a try ended: none where the catalog does not show it, nor for a profile signed in again.
   */
  const wayInstead = createMemo((): { target: Entry; says: string } | null => {
    if (again || !idle() || listing() || gone() || nowhere()) return null;
    const ins = wayOf(provider()).instead;
    const target = ins && entryOf(props.catalog(), ins.id);
    return target ? { target, says: ins.says } : null;
  });
  /** What the kind turned the sheet to, if anything: its title and its body, with nothing else beside them. */
  const over = () => (ver(), parts.over?.() ?? null);
  const runsLabel = () => (e.tier === "remote" || kind() === "remote_mcp_oauth" ? t("settingsInline.setupSheet.signKept") : t("settingsInline.channels.runs"));
  const kept = () => {
    ver();
    // Said once: not here where the sentence in the switch's place, just below, says who may use it.
    if (e.local && !proxyMeant() && !shutSaid()) return triggersOnly() ? t("settingsInline.detail.threadsElsewhereOnlyTriggers", { name: e.name }) : t("settingsInline.setupSheet.onlyThreadsMachineCanUse");
    return parts.kept?.() ?? "";
  };
  /** A hosted server that signs in to nothing (CoinGecko, Kiwi): no sign-in to keep, so no row says where it is kept. */
  const keepsNone = () => e.tier === "remote" && !profileSignsIn(e, { provider: provider() });
  const runsKid = `um-int-on-${++canSeq}`;
  const insteadKid = `um-int-instead-${++canSeq}`;
  const last = () => {
    ver();
    return parts.last?.() ?? null;
  };
  // A thread elsewhere sets up an entry a machine runs: the switch, on by default, for the owner to turn off.
  const offerProxy = () => !!req.remote && e.tier !== "remote" && !again;
  /** The switch gives way to the sentence that says why its machine lets no call from elsewhere in, and who may use it. */
  const shutSaid = () => offerProxy() && !gone() && !letsIn();

  /** The way back to a quiet way's own choice: never to one a profile signed in again cannot take, nor a machine without it. */
  const backTo = () => (quiet && provider() === quiet.other.id && openWays().some((w) => w.id === quiet.main.id) && !telegramLack(host()) ? quiet.main : undefined);
  const top = () =>
    !wayGone() && ways && !listing() && idle() && !gone() ? (
      linkScoped ? (
        // Each Link account keeps its own scope: a new one picks its own, a sign-in again keeps the one it has.
        <LinkScopes value={provider()} fixed={!!again} onPick={choose} />
      ) : quiet ? (
        backTo() ? <WayLine back words={quiet.main.name ?? ""} onPick={() => pickWay(quiet.main.id ?? "")} /> : null
      ) : (
        <WaysChoice
          ways={again && openWays().length > 1 ? openWays() : ways}
          label={wayLabel()}
          value={provider()}
          fixed={again ? openWays().length < 2 : false}
          onPick={pickWay}
        />
      )
    ) : null;

  /**
   * A control went away under the focus (the switch, the kind's fields, the foot's Add): the focus, dropped on the page,
   * or on the sheet's own box, goes to the primary, else the sheet, as a stage's change hands it on. A focus on a control
   * still in the sheet stays; never while a wait is out (`to()` keeps it off the primary then).
   */
  const handOn = () =>
    requestAnimationFrame(() => {
      if (ends.closed || stage() === "working") return;
      const sheet = document.querySelector<HTMLElement>(".um-int-sheet");
      if (!sheet) return;
      const pri = sheet.querySelector<HTMLButtonElement>(".u-sheet-f .u-btn.pri:not(:disabled)");
      if (focusLeft(sheet, document.activeElement, pri)) (pri ?? sheet).focus({ preventScroll: true });
    });
  // The switch gives way to a sentence (a machine's word turns to no mid-sheet): its confirm goes with it, never to come
  // back by itself should the word turn to yes again (N4), and the focus is handed on.
  let switchWas = false;
  createEffect(
    () => offerProxy() && letsIn(),
    (shown) => {
      const was = switchWas;
      switchWas = shown;
      if (shown || !was) return;
      setAsking(false);
      handOn();
    },
  );
  // The machine is gone: on open (the sheet opened on it), or once the sheet is open (the machines came after it opened,
  // or it was revoked). The fields and Add go, so the focus is handed on and why is said (M2), on open as well: a
  // screen reader hears why there is no Add as it would have, had the machines come a moment later.
  // Keyed on what is said too: gone with a live machine left (1) or none (2, `stranded()`), or no machine at all can
  // keep it (3, `nowhere()`, whose note the body draws in gone's stead). The last live machine going, or one coming
  // back, swaps the note and the foot under the focus: said again, and handed on (m2, #38746 N4). Back to the fields
  // (0) nothing is said, but the foot it was on is swapped all the same: handed on.
  // Runs on goes with the fields, and the switch's confirm with it: an open one is let go, never to come back by itself
  // when the fields do (N4, Review 1 #40777 M1), as the switch effect above lets it go.
  let goneWas = 0;
  createEffect(
    () => (nowhere() ? 3 : gone() ? (stranded() ? 2 : 1) : 0),
    (now) => {
      const was = goneWas;
      goneWas = now;
      if (now === was) return;
      if (now) {
        setAsking(false);
        say(now === 3 ? nowhereSays() : goneSays());
      }
      handOn();
    },
  );

  // The raise is said as it is asked, on open too: the focus starts on Close, past the words that say why. A memo, as an
  // effect never compares: read straight off the machines, it would be said again at each beat of their health.
  createEffect(createMemo(needsRaise), (asks) => {
    if (asks) say(raiseWhy(again?.name ?? ""));
  });

  // A machine picked for a sign-in not begun goes away mid-sheet (revoked): the pick goes with it, so Runs on falls back
  // to a machine still here, never a gone one to Move from for an integration not connected yet (N3). Once this sheet
  // has made its rows, or while a create is on its way, the pick holds: a retry, and a take-back (`undo`), go to the
  // machine they were made on, and a gone one there is said by `gone()`.
  // `host()` has skipped it since the machines changed (`lostPick`), so Runs on already shows the machine it falls back to.
  createEffect(lostPick, (lost) => {
    if (lost) setPicked("");
  });

  /** The kind keeps the machine for now (`holdsHost`): Runs on is its name, with no chevron, as nothing opens. */
  const held = () => (ver(), parts.holdsHost?.() ?? false);
  const runsOn = () => (
    <>
      <div class="um-int-f" data-k="on" data-row="inline">
        <span class="um-int-k" id={runsKid}>
          {runsLabel()}
        </span>
        {/* A hosted server's sign-in is kept by the hub, never on the machine the connection names. */}
        <Show when={e.tier !== "remote" && !fixedHost()} fallback={<p class="um-int-v">{e.tier === "remote" ? hubName(props.machines()) : host() ? machineName(props.machines(), host()) : ""}</p>}>
          <Select
            aria-labelledby={runsKid}
            value={host()}
            disabled={held()}
            fixed={held()}
            options={elig().map((n) => ({ value: n.id, name: n.ok ? n.name : bracketed(n.name, n.why ?? ""), disabled: !n.ok }))}
            onChange={(v) => {
              setPicked(v);
              say(machineName(props.machines(), v));
            }}
          />
        </Show>
        <Show when={kept()}>
          <p class="u-field-h">{kept()}</p>
        </Show>
      </div>
      <Show when={offerProxy() && !gone()}>
        <Show
          when={letsIn()}
          fallback={
            <p class="um-int-say">
              {triggersOnly()
                ? t("settingsInline.setupSheet.cannotHoldCallsOnlyTriggers", { shutName: cap(shutName()), name: e.name })
                : hostShut() === "cannot"
                  ? t("settingsInline.setupSheet.cannotHoldCallsOtherMachines", { shutName: cap(shutName()), name: e.name })
                  : hostShut() === "offline"
                    ? t("settingsInline.setupSheet.offlineSoPillCannotConfirm", { shutName: cap(shutName()), name: e.name })
                    : t("settingsInline.setupSheet.pillHasNotHeardYet", { shutName: shutName(), name: e.name })}
            </p>
          }
        >
          <Toggle
            label={t("settingsInline.setupSheet.otherMachinesSandboxes")}
            hint={t("settingsInline.setupSheet.agentsOtherMachinesCloudSandboxes", { hostName: hostName() })}
            checked={proxyOn()}
            disabled={stage() === "working"}
            onChange={(on) => (on ? setAsking(true) : setProxyOn(false))}
          />
          <Confirm
            open={asking()}
            title={t("settingsInline.setupSheet.letOtherMachinesUse")}
            lead={t("settingsInline.setupSheet.agentsOtherMachinesCloudSandboxes2", { name: e.name, hostName: hostName() })}
            ok={t("settingsInline.places.allow3")}
            onOk={() => {
              setProxyOn(true);
              setAsking(false);
              say(t("settingsInline.setupSheet.otherMachinesSandboxes2"));
            }}
            onCancel={() => setAsking(false)}
          />
        </Show>
      </Show>
    </>
  );

  // ---------------------------------------------------------------- the last step
  function Named(): JSX.Element {
    const m = made()!;
    const how = madeSays(m, e.name);
    const others = () => profiles().filter((p) => p.id !== m.profile);
    // The name the kind calls it by ("Chrome", the browser that answered) over the one it was made with at the start.
    const start = m.given ?? (m.called ? profileNameFor({ called: m.called, taken: others().map((p) => p.name) }) : madeName || profileNameFor({ taken: others().map((p) => p.name) }));
    const [name, setName] = createSignal(start, { ownedWrite: true });
    const [miss, setMiss] = createSignal("", { ownedWrite: true });
    const [busy, setBusy] = createSignal(false, { ownedWrite: true });
    const project = () => (req.project ? str(props.model?.projects().find((p) => p.id === req.project)?.name) : "");
    const who = () => {
      if (project()) return t("settingsInline.setupSheet.canUse", { project: project() });
      if (m.reach && !proxyMeant()) return m.reach;
      return t("settingsInline.setupSheet.ownThreadsCanUseProjects");
    };
    const save = async (access: boolean) => {
      if (busy()) return;
      const said = m.given ?? name().trim();
      const no = m.given ? "" : nameMiss(said, others().map((p) => p.name));
      if (no) {
        setMiss(no);
        input?.focus();
        return;
      }
      // Only the name changes: the profile's address part stays the one its secrets and sign-in were kept under on its
      // machine, which keys them by it (P1-3).
      if (m.profile && said !== madeName) {
        setBusy(true);
        const a = await profileUpdate({ profile: m.profile, name: said });
        setBusy(false);
        if (!a.ok) {
          setMiss(asSentence(words(a.reason, t("settingsInline.setupSheet.nameCouldNotSavedTry"))));
          return;
        }
      }
      done({ connection: m.connection, profile: m.profile, account: m.account, name: said });
      const own = profiles().find((p) => p.id === m.profile);
      if (access) openIntegrations(e.id, own?.slug || m.profile || slug(said));
    };
    let input: HTMLInputElement | HTMLTextAreaElement | undefined;
    let saidEl: HTMLParagraphElement | undefined;
    namedSave = save;
    return (
      <>
        {/* Connected, and as whom: its own icon seated beside it as the check that proved it comes back (`kit/lockIn.ts`). */}
        <Show
          when={plays("seal")}
          fallback={
            <Show
              when={how.who}
              fallback={
                <p class="um-int-wait">
                  <Ic i="i-check" class="u-ic s" />
                  <span>{how.lead}</span>
                </p>
              }
            >
              <p class="um-int-say">
                {how.lead}
                <strong>{how.who}</strong>{t("settingsInline.setupSheet.fullStop")}
              </p>
            </Show>
          }
        >
          <div class="seal-row">
            <Seal words={() => [saidEl]}>
              <IntegrationIcon id={e.id} size={32} />
            </Seal>
            <p class="seal-say" ref={(el: HTMLParagraphElement) => (saidEl = el)}>
              <b>{how.who || e.name}</b>
              <span>{t("settingsInline.devices.connected")}</span>
            </p>
          </div>
        </Show>
        <Show when={!m.given}>
          <Field
            label={t("settingsInline.setupSheet.profileName")}
            value={name()}
            error={miss() || undefined}
            ref={(el) => {
              input = el;
              el.setAttribute("maxlength", "40");
              el.addEventListener("keydown", (ev) => {
                const k = ev as KeyboardEvent;
                if (k.key === "Enter" && !isImeComposing(k)) {
                  k.preventDefault();
                  if (!twice(k)) void save(false);
                }
              });
              // On a phone the keyboard would cover "Done": the name waits for a tap.
              if (!phone())
                requestAnimationFrame(() => {
                  el.focus({ preventScroll: true });
                  (el as HTMLInputElement).select?.();
                });
            }}
            onInput={(v) => {
              setName(v);
              setMiss("");
            }}
          />
        </Show>
        <p class="um-int-say">{who()}</p>
      </>
    );
  }
  let namedSave: ((access: boolean) => Promise<void>) | null = null;

  // ---------------------------------------------------------------- the foot
  /** When what begins or swaps a step was last pressed (`pressTime`): the foot's primary, or what does as it does (`pressed`). */
  let primaryAt = -Infinity;
  /** Such a press, and when it was made: the foot's own, Enter in a field, or a button in the body (`Setup.pressed`). */
  function pressed(e?: Event): number {
    return (primaryAt = pressTime(e));
  }
  /**
   * Whether a press now is the second half of a double press on one of those. That goes as a sign-in begins: "Stop waiting"
   * or Cancel moves to where it stood or, the sheet shorter and still centred, the page outside does. Told by when each
   * press was made, not handled: a page held up between the two hears the second late. With no event, it is made now.
   */
  const twice = (e?: Event) => pressTime(e) - primaryAt < DOUBLE_PRESS_MS;
  /** Cancel, where it may stand under a primary just pressed. Escape and the sheet's own Close end it at once. */
  const leave = (e?: MouseEvent) => {
    if (!twice(e)) close();
  };
  /** Done and Set access: a sign-in that answers at once puts them where the primary stood, the name not yet read. */
  const named = (access: boolean) => (e?: MouseEvent) => {
    if (!twice(e)) void namedSave?.(access);
  };
  const btn = (a: Act | null | undefined, pri: boolean) =>
    a ? (
      <Btn
        kind={pri && !a.quiet ? "pri" : ""}
        icon={a.icon}
        disabled={!!a.disabled}
        aria-busy={a.busy ? "true" : undefined}
        aria-disabled={a.busy ? "true" : undefined}
        onClick={(e?: MouseEvent) => {
          // The second half of a double press on Raise: what now stands there was not read yet, so it is not pressed.
          if (pressTime(e) - raisedAt < DOUBLE_PRESS_MS) return;
          if (!pri && twice(e)) return;
          // The other button too: "Keep waiting" gives its place to "Stop waiting", and that to Cancel.
          pressed(e);
          if (a.busy) return;
          a.on(e);
        }}
      >
        {a.label}
      </Btn>
    ) : null;
  /**
   * Whether there is a machine to sign in on, as one word. The machines' list is made anew at each beat of their health:
   * read straight off it, the foot was drawn again every few seconds, and a press that straddled one was lost.
   */
  const standing = createMemo(() => (nowhere() || stranded() ? "nowhere" : gone() ? "gone" : ""));
  /** Dia there already, or opened to be allowed again: its one press says that, never "Connect" under "already connected". */
  const diaAgain = () => !!uni && e.id !== uni.parent.id && !!again;
  // Dia's alone reads the label here: read as the foot is drawn, one renamed in place draws the foot anew, its focus lost.
  const renamed = (a: Act | null | undefined) => (a && diaAgain() && a.label === t("settingsInline.pillRouter.connect") ? { ...a, label: t("settingsInline.setupSheet.allowAgain2") } : a);
  /** Dia there already and well, its tool too: nothing to press, so the foot closes (and checks again while macOS says no). */
  const diaWell = () => !!diaThereSays() && authStateOf(again!) === "ok" && idle() && !parts.missing?.();
  const foot = () => {
    ver();
    if (wayGone()) {
      return (
        <Btn kind="pri" onClick={close}>
          {t("settingsInline.setupSheet.close")}
        </Btn>
      );
    }
    if (standing() === "nowhere") {
      return (
        <>
          <Btn onClick={close}>{t("settingsInline.setupSheet.close")}</Btn>
          <Btn
            onClick={() => {
              close();
              go(settingsAt("places"));
            }}
          >
            {t("settingsInline.setupSheet.addMachine")}
          </Btn>
        </>
      );
    }
    if (standing() === "gone") {
      // Another page offers the way on: open it. On its own page already, Move is in Runs on below the sheet: show it,
      // never moving the address; else there is nothing to open (M1).
      if (gonePage() && !goneHere()) {
        return (
          <>
            <Btn onClick={leave}>{t("settingsInline.form.cancel")}</Btn>
            <Btn kind="pri" onClick={() => goTo(goneTo().id)}>
              {t("settingsInline.setupSheet.open", { name: goneTo().name })}
            </Btn>
          </>
        );
      }
      if (!gonePage() || goneCase() !== "move") {
        return (
          <Btn kind="pri" onClick={close}>
            {t("settingsInline.setupSheet.close")}
          </Btn>
        );
      }
      return (
        <>
          <Btn onClick={leave}>{t("settingsInline.form.cancel")}</Btn>
          <Btn kind="pri" onClick={showRunsOn}>
            {t("settingsInline.setupSheet.showMachine")}
          </Btn>
        </>
      );
    }
    if (adopt.running()) return <Btn onClick={leave}>{t("settingsInline.form.cancel")}</Btn>;
    // The kept level is not offered any more: the raise is agreed to before anything signs in.
    if (!raiseSettled()) {
      return (
        <>
          <Btn onClick={leave}>{t("settingsInline.form.cancel")}</Btn>
          <Btn kind="pri" onClick={agreeRaise}>
            {t("settingsInline.setupSheet.raise", { levelWord: levelWord(raiseTarget) })}
          </Btn>
        </>
      );
    }
    if (listing()) return <Btn onClick={leave}>{t("settingsInline.form.cancel")}</Btn>;
    // The owner's off did not save: the connection is made, the write is tried again from where it stopped.
    const retry = proxyRetry();
    if (retry && stage() === "failed") {
      return (
        <>
          <Btn onClick={leave}>{t("settingsInline.form.cancel")}</Btn>
          <Btn
            kind="pri"
            onClick={(e?: MouseEvent) => {
              pressed(e);
              to("working");
              void finish(retry);
            }}
          >
            {t("settingsInline.settings.tryAgain")}
          </Btn>
        </>
      );
    }
    if (stage() === "done") {
      return (
        <>
          <Btn onClick={named(true)}>{t("settingsInline.setupSheet.setAccess")}</Btn>
          <Btn kind="pri" onClick={named(false)}>
            {t("settingsInline.form.done")}
          </Btn>
        </>
      );
    }
    return (
      <>
        {parts.status?.() ?? null}
        {parts.replacesCancel?.() ? null : <Btn onClick={leave}>{parts.onlyCloses?.() || diaWell() ? t("settingsInline.setupSheet.close") : t("settingsInline.form.cancel")}</Btn>}
        {btn(parts.alt?.(), false)}
        {diaWell() ? null : btn(renamed(parts.act?.()), true)}
      </>
    );
  };

  // The kind is drawn again from the start for each way: a secret typed for one is never carried to another. None is
  // drawn while a raise is waited on.
  const wayKey = () => (listing() ? [] : [`${provider()}|${kind()}`]).filter(raiseSettled);
  // Once drawn, the fields stay drawn, hidden under nowhere's note: the last machine dropping for a moment never loses
  // what was typed (Review 1 #40777 Note A). A sheet opened with nowhere to keep it draws none until a machine comes.
  let fieldsDrawn = false;
  const fieldsHeld = () => fieldsDrawn || (!nowhere() && (fieldsDrawn = true));

  /** The pages the way's own form links to: the guide never links to one of them a second time. */
  const formLinks = () => {
    const w = wayOf(provider());
    return [...(w.fields ?? []), ...(w.secrets ?? [])].flatMap((d) => d.create_url ?? []);
  };

  /** What is drawn of how it is set up: nothing while a raise is waited on, which is the one thing asked then. */
  // Your Browser's sheet draws none: its chips and its consent say it already, naming the machine (its lines say "this
  // Mac", which a phone reading them is not) and what Standard does to Dia (they say it is never restarted).
  const guide = () => (listing() || stage() === "done" || gone() || wayGone() || !raiseSettled() || uni ? "" : guideOnSheet(e, wayOf(provider()), { working: stage() === "working", before: !!again?.health_last_ok_at }, formLinks()));

  const sheetTitle = () => (
    <span class="um-int-sheet-t">
      <IntegrationIcon id={uni ? uni.parent.id : e.id} size={26} />
      <span>{over()?.title ?? title()}</span>
    </span>
  );
  const body = () => (
      <div class="um-int-setup" data-adopting={adopt.running() ? "" : undefined} data-over={over() ? "" : undefined}>
        {/* While a sign-in already on the machine is used the ways in are out of sight, what was typed kept for the way back. */}
        <adopt.Panel />
        <Show when={top()}>
          <div class="um-int-setup-top">{top()}</div>
        </Show>
        <div class="um-int-setup-main">
          <Show when={nowhere()}>
            <Note fault>{nowhereSays()}</Note>
          </Show>
          <Show when={fieldsHeld()}>
            <div class="um-int-setup-held" hidden={nowhere()} inert={nowhere() ? true : undefined}>
              <Show when={listing() && !gone()}>
                <WaysList ways={ways ?? []} label={wayLabel()} onPick={pickWay} />
              </Show>
              <Show when={fault() && !gone()}>
                <FaultNote text={fault()} details={faultDetails()} />
              </Show>
              <Show when={stage() === "done" && made()}>
                <Named />
              </Show>
              <Show when={needsRaise()}>
                <Raise />
              </Show>
              {/* Over the way's own fields, which stay as usable as without it. */}
              <Show when={wayInstead()}>
                {(i) => (
                  <div class="um-int-instead" role="group" aria-labelledby={insteadKid}>
                    <IntegrationIcon id={i().target.id} size={20} />
                    <p class="um-int-instead-t" id={insteadKid}>{t("settingsInline.setupSheet.useInstead", { name: i().target.name })}</p>
                    <p class="um-int-instead-s">{i().says}</p>
                    <Btn aria-label={t("settingsInline.sandboxes.setUp", { name: i().target.name })} onClick={() => switchTo(i().target.id)}>
                      {t("settingsInline.setupSheet.setUp")}
                    </Btn>
                  </div>
                )}
              </Show>
              {/* Not while its tool is gone from the machine: "already connected" over "Not installed" says two things. */}
              <Show when={(ver(), idle()) && !gone() && !parts.missing?.() && diaThereSays()}>
                <Note>{diaThereSays()}</Note>
              </Show>
              {diaAgree()}
              <Show when={gone()}>
                <Note fault>{goneSays()}</Note>
              </Show>
              {/* Under nowhere's note it is hidden with the fields. */}
              <Show when={guide()}>
                <SetupGuide entry={e} formLinks={formLinks()} brief={guide() === "line"} />
              </Show>
              <Show when={wayGone() && !gone()}>
                <Note>{wayGone()}</Note>
              </Show>
              <Show when={stage() !== "done" && !gone() && !wayGone()}>
                <For each={wayKey()}>{(key) => <KindBody x={makeSetup(key.split("|")[0] ?? "")} />}</For>
              </Show>
            </div>
          </Show>
        </div>
        <Show when={!nowhere() && !listing() && idle() && !gone() && !wayGone() && host() && !keepsNone()}>
          <div class="um-int-setup-on">{runsOn()}</div>
        </Show>
        <Show when={!nowhere() && !listing() && idle() && !gone() && !wayGone() && last()}>
          <div class="um-int-setup-last">{last()}</div>
        </Show>
        <Live text={said()} />
      </div>
  );
  /** A press outside that turns the help back (`over`) is a press too: its second half would close the sheet under it. */
  const canPressOut = (e?: Event) => {
    if (twice(e)) return false;
    if (over()) pressed(e);
    return true;
  };
  // Inside Your Browser's sheet: its title, foot and close are the sheet's, which stays open as the bodies swap.
  if (props.embed) {
    props.embed({ title: sheetTitle, foot, close, canPressOut, browser: picking });
    return body();
  }
  return (
    <SheetShell
      open={props.open()}
      inPlace={props.inPlace}
      title={sheetTitle()}
      onClose={() => (over()?.back ?? close)()}
      onAway={close}
      canDrag={() => !over()}
      canPressOut={canPressOut}
      foot={foot()}
    >
      {body()}
    </SheetShell>
  );
}

/** Two presses this close are one double press, as a desktop counts them. */
const DOUBLE_PRESS_MS = 500;
let canSeq = 0;
const lowLevelOf = (l: Level | undefined): string => levelWord(l).toLowerCase() || "it";
