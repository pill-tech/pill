// Settings → Integrations, the sign-in sheet's kinds (INTEGRATIONS_UNIFIED_SPEC 6.2; the preview's
// `int-3-setup-kinds.js` to `-4.js`): each draws its one dominant object for the frame's stage and gives the frame its
// primary. An extension in the member's own browser has a file of its own (ExtensionPairSetup.tsx).
//
// What each runs is the hub's calls as the frame strings them (`x.run`): the tool added, the connection and the profile
// made, the secrets handed over the sealed channel, then the owner's step on the machine (`login`; `probe` for a
// machine's own settings) and the test. A device code's, a QR's and a browser window's `login` runs as a live session
// (§15.3, `stream: true`): the code, its page and its time, or the QR and each one that replaces it, are drawn while
// the step still waits, and "Stop waiting" (or closing the sheet) ends the step on the machine. Elsewhere (and with a
// hub or a machine from before live sign-ins) the step answers only once it has ended, so what its output holds is
// shown only then. A wait that may not end can always be stopped and tried again. Addresses outside Pill open only
// through `openOut`, and only where they are `https`.

import { For, Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { isImeComposing } from "../../kit/ime";
import { Btn, Chip, Facts, Field, IconBtn, Note, Seg, Spin, StateWord, phone, toast } from "../../kit";
import { CopyButton } from "../../kit/Code";
import { PLACE_WORDS } from "../../kit/permission";
import { pressTime } from "../../asks/focusQueue";
import { focusAdrift } from "../../shell/focusBack";
import { qrSvg } from "../../qr";
import { Ic } from "../../ui";
import { asSentence } from "./sentence";
import { hubConnectsRedirects, hubHeard, hubSaidFeatures, hubTakesSignInCodes } from "../../sync";
import { LRow, LRows } from "../DetailParts";
import { Apart, FaultNote, IntegrationIcon, ToolSays } from "./parts";
import { checkFailedAfterSignIn } from "./setupEnd";
import { REMOTE_MCP_CALLBACK_PATH, REMOTE_MCP_PASTE_REDIRECT, SETUP_CALL_TIMEOUT_MS, connect, connectionOf, disconnect, hubCallbackOrigin, hubOffline, install, integrationRows, onRemoteMcpCallback, openPrivacyPane, ownerStep, profileTest, readStepOutput, remoteMcpOauthCancel, remoteMcpOauthStart, telegramLack, updateConnection, waitRemoteMcpOauth, within } from "./api";
import type { PrivacyPane, RemoteMcpOauthStarted, RemoteMcpOauthWait, StepFound, StepPrompt, TelegramMode } from "./api";
import { AUTH_STATE_WORD, savedLabel, VAULT_UNLOCKS, brokered, cap, cliRoute, connectedRoute, eachMachine, entryOf, fillUrl, hubSignIn, inEnglishName, licenseSays, linkLabel, mayPasteCode, osWord, pastesCode, pinnedSubdomain, rankOf, selectVars, serverHost, serverRow, versionSays } from "./catalog";
import { valuesSent } from "./profileWrites";
import { LINK_ID } from "./stripeLink";
import { APP_ORIGIN, OAUTH_BOUNCE_PATH, connectedBounceOrigin } from "./oauthBounce";
import { NOT_APPROVED, couldNotFinish, membersApp, pasteMissWords, remoteFinishWords, remoteStartWords } from "./remoteWords";
import { Inputs, SettingUp, SlowSetup, Wait, WayLine, an, asksAnything, clock, noun, openOut, permissionsOf, secsLeft, useWay, waitsOn, withAn } from "./SetupFields";
import type { InputsHandle } from "./SetupFields";
import { ExtensionPairSetup } from "./ExtensionPairSetup";
import { IMPORT_SOURCES, appOf, importsLocally, wayFits, waySystems } from "./localImport";
import { SealedSecretField } from "./secretField";
import type { SealedSecretFieldHandle } from "./secretField";
import { sameSources } from "./profileImport";
import type { ImportSource } from "./profileImport";
import type { Act, FlowPhase, LevelNote, Setup } from "./SetupSheet";
import type { Entry, RawWay, SetupStepItem } from "./types";
import type { ConnectedBy, ConnectedRoute } from "./catalog";
import { hasFeature } from "../../features";
import { getPlatform } from "../../platform";
import { NotWorking, PasteHelp, helpTitle } from "../CaptureStatus";
import { browsesElsewhere, captureOffered, onFlowCapture } from "../accountCapture";
import { FOLLOW_MOST_MS, STARTING_MOST_MS, captureStands, caughtSteps, catchReturn, chipOf, finishedElsewhere, helpClock, linkMiss, linkRefused, loopbackOf, offersHelp, opensUnpressed, pageIsUp, portFor, returnedTo } from "../oauthCapture";
import type { CaptureView, Catcher, Loopback, OwnWord } from "../oauthCapture";
import "../../i18n/catalogs/en/fleet";
import "../../i18n/catalogs/en/settingsInline";
import { t } from "../../i18n/t";
import { Within, asPart } from "../Within";
import { sentences } from "../commas";

/** What a step's output showed. */
type Found = StepFound;

/**
 * The kind's body, one for each of the ten kinds (6.2). Each is drawn from the manifest: there is no form of its own
 * for a kind the catalog does not list, and no key field that a manifest did not ask for.
 */
export function KindBody(props: { x: Setup }): JSX.Element {
  const x = props.x;
  switch (x.kind) {
    case "none":
      return <NoneKind x={x} />;
    case "oauth_pkce":
      return <OauthKind x={x} />;
    case "device_code":
      return <DeviceKind x={x} />;
    case "api_key_guided":
      return <ApiKeyKind x={x} />;
    case "session_vault":
      return <VaultKind x={x} />;
    case "remote_mcp_oauth":
      return <RemoteKind x={x} />;
    case "browser_session":
      return <BrowserKind x={x} />;
    case "qr_code":
      return <QrKind x={x} />;
    case "local_permission":
      return <LocalKind x={x} />;
    case "extension_pair":
      return <ExtensionPairSetup x={x} />;
  }
}

const working = (x: Setup) => x.stage() === "working";

/** How long a wait for a code goes before the sheet says where the code is: the step answers only once it ends. */
export const LONG_WAIT_MS = 45_000;

/**
 * A wait for a step whose code, page or QR may be slow to come (a device code, a QR): it can be stopped at any time and
 * tried again, and after a while the sheet says plainly that the code is on the machine. That while is counted from
 * `begin`, called as the step itself starts (`Flow.phase`'s "login"): the tool's install before it may take minutes, and
 * no machine is holding back a code meanwhile. A try that is over takes its long wait with it, so the next one ("Try
 * again", "Get a new code") says nothing of it while its own tool is put on the machine. Stopping ends a live sign-in
 * on the machine (the stage moves on, and the frame calls it off), and what the sheet made for a first sign-in goes
 * with it (`Setup.fall`), so no new profile is left behind the idle sheet; the next try waits for that.
 *
 * A step that asks again may `begin` its wait again: the time then runs from there alone. `over` ends a long wait at
 * once, for a try let go and the next begun in one press, which never shows the stage as stopped.
 */
function useStoppable(x: Setup, has: () => boolean, onStop?: () => void) {
  const [long, setLong] = createSignal(false, { ownedWrite: true });
  /** The wait counted now: the timer of one before it, still to come, says nothing. */
  let nth = 0;
  const over = () => {
    nth++;
    setLong(false);
  };
  const begin = () => {
    over();
    const mine = nth;
    x.after(LONG_WAIT_MS, () => mine === nth && !has() && setLong(true));
  };
  createEffect(
    () => working(x),
    (on) => {
      if (!on) setLong(false);
    },
  );
  const stop: Act = {
    label: t("settingsInline.setupKinds.stopWaiting"),
    on: () => {
      x.to("idle");
      x.fall();
      // What the wait showed goes with it (a QR no phone can use now): never left drawn over the idle sheet.
      onStop?.();
      x.say(t("settingsInline.setupKinds.stoppedWaitingTryAgainWhen"));
    },
  };
  return { begin, over, long: () => long() && working(x) && !has(), stop };
}
/** The host of an address, for "Waiting for you to approve at accounts.google.com." */
const siteOf = (url: string | undefined): string => {
  try {
    return url ? new URL(url).host : "";
  } catch {
    return "";
  }
};

/**
 * Whether a sign-in page sends the browser back to a loopback address (its `redirect_uri`): a program that waits on its
 * own machine, so only a browser there can finish it. A page with a code of its own (GitLab's) can be approved anywhere.
 */
export const endsOnItsMachine = (url: string | undefined): boolean => {
  try {
    const back = url ? new URL(url).searchParams.get("redirect_uri") : null;
    return !!back && ["127.0.0.1", "localhost", "[::1]"].includes(new URL(back).hostname);
  } catch {
    return false;
  }
};

/**
 * Where an address may wrap: after a slash, and after a dot in its host alone. A name with dots in its path
 * (`caldav.googleapis.com`, in Google's API library) stays whole on the next line.
 */
export const addressParts = (text: string): string[] => text.split(/(?<=\/)(?=[^/])|(?<=^(?:[a-z][a-z\d+.-]*:\/\/)?[^/]*\.)(?=[^./])/i);

/** An address that wraps where one has to (`addressParts`): never in the middle of a name. */
function Address(props: { text: string }): JSX.Element {
  return (
    <For each={addressParts(props.text)}>
      {(part, i) => (
        <>
          <Show when={i() > 0}>
            <wbr />
          </Show>
          {part}
        </>
      )}
    </For>
  );
}

/** An address up to its host's own slash, and its path; one with no path, or that is none, whole. */
export const addressHalves = (text: string): [string, string] => {
  const m = /^([a-z][a-z\d+.-]*:\/\/[^/]+\/)(.+)$/i.exec(text);
  return m ? [m[1]!, m[2]!] : [text, ""];
};

/**
 * A value the member puts into the vendor's page, whole however narrow the sheet, with its Copy at the end. An address
 * that takes two lines breaks after its host, as it is read against the vendor's page. `held`: which value it is, is not
 * known yet: the row keeps its room, and shows none.
 */
function CopyRow(props: { value: string; label: string; say: (words: string) => void; held?: boolean }): JSX.Element {
  return (
    <div class="um-int-copy-row" data-held={props.held ? "" : undefined} aria-busy={props.held ? "true" : undefined}>
      <code dir="ltr">
        <Address text={addressHalves(props.value)[0]} />
        <Show when={addressHalves(props.value)[1]}>
          {(path) => (
            <span class="um-int-addr-p">
              <Address text={path()} />
            </span>
          )}
        </Show>
      </code>
      <CopyButton text={() => props.value} label={props.label} say={props.say} />
    </div>
  );
}

/** A row for each address an older hub may send, which does not say which (`redirectsUnsaid`). */
const unsaidRows = (uris: () => readonly string[], say: (words: string) => void): JSX.Element => (
  <For each={uris()}>{(uri) => <CopyRow value={uri} label={uris().length === 1 ? t("settingsInline.setupKinds.copyRedirectUri") : t("settingsInline.setupKinds.copyRedirectUri2", { uri })} say={say} />}</For>
);

/** A step's `copy` where the value is the redirect address the hub sends for this sign-in: filled in as it is drawn. */
const REDIRECT = "{redirect_uri}";

/** A page that makes the member's app with that address on it (Slack's manifest, carried in the link): put in as it is opened. */
const carrying = (url: string | undefined, redirect: string | undefined): string | undefined => (redirect ? url?.replaceAll(encodeURIComponent(REDIRECT), encodeURIComponent(redirect)) : url);

/** The pages a way's inputs are made on. */
const pagesOf = (w: RawWay): string[] => [...(w.fields ?? []), ...(w.secrets ?? [])].flatMap((d) => (d.create_url ? [d.create_url] : []));

/** A page's address as its link reads: two that read the same are one page to the member (Slack's new app, its list of apps). */
const readsAs = (url: string): string => Object.values(linkLabel(url)).join("");

/** The steps at the vendor a way is set up by: its own where it has some, else the integration's. */
const stepsOf = (entry: Pick<Entry, "setupStepItems">, way: RawWay): readonly SetupStepItem[] => (way.setup_steps?.length ? way.setup_steps : entry.setupStepItems);

/**
 * The guide's steps, each with the page it opens. The page the app is made on is the first step's, unless a step names
 * it: a page that follows a choice (PagerDuty's region) cannot be written in the manifest as a step's own.
 */
const guideOf = (x: Setup): readonly SetupStepItem[] => {
  const own = stepsOf(x.entry, x.way);
  const steps = captureOffered() === true ? caughtSteps(own, x.entry.name) : own;
  const page = pagesOf(x.way)[0];
  return !page || steps.some((s) => s.url === page) ? steps : steps.map((s, i) => (i || s.url ? s : { ...s, url: page }));
};

/**
 * What the member does at the vendor before signing in, numbered: the manifest's `setup_steps`, each holding what it
 * asks for, the value to paste there and the page to open. Read and done in one place, with only the fields after it.
 * A step whose words end with its value (for whoever reads the manifest alone) says it once here, in its row. `held`: the
 * redirect address is not settled yet, so its row shows none, and a page that carries it does not open. `unsaid`: the
 * addresses it may be, where the hub does not say which (`redirectsUnsaid`).
 */
function SetupGuide(props: { x: Setup; redirect?: string; held?: boolean; unsaid?: readonly string[] }): JSX.Element {
  const x = props.x;
  const value = (s: SetupStepItem): string | undefined => (s.copy === REDIRECT ? props.redirect : s.copy);
  const words = (s: SetupStepItem): string => {
    const end = value(s);
    return end && s.text.endsWith(end) ? s.text.slice(0, -end.length).trimEnd() : s.text;
  };
  return (
    <ol class="um-int-steps um-int-guide">
      <For each={guideOf(x)}>
        {(s) => (
          <li>
            <div>
              <span>{words(s)}</span>
              <Show when={value(s)} fallback={<Show when={s.copy === REDIRECT}>{unsaidRows(() => props.unsaid ?? [], x.say)}</Show>}>
                {(v) => <CopyRow value={v()} label={s.copy === REDIRECT ? t("settingsInline.setupKinds.copyRedirectUri") : t("settingsInline.setupKinds.copy", { v: v() })} say={x.say} held={props.held && s.copy === REDIRECT} />}
              </Show>
              <Show
                when={fillUrl(carrying(s.url, props.redirect), x.values(), selectVars(x.way, x.values()))}
                fallback={<Show when={waitsOn(s.url, x.way.fields ?? [], x.values())}>{(says) => <p class="um-int-say">{says()}</p>}</Show>}
              >
                {(href) => (
                  <a class="um-int-link" href={props.held && s.url?.includes(encodeURIComponent(REDIRECT)) ? undefined : href()} target="_blank" rel="noopener noreferrer">
                    <span dir="ltr">
                      <Address text={readsAs(href()).slice(0, -1)} />
                      {/* The mark is held to the address's last letter: never on a line of its own. */}
                      <span class="um-int-link-end">
                        {readsAs(href()).slice(-1)}
                        <Ic i="i-open" class="u-ic" />
                      </span>
                    </span>
                    <span class="u-sr">{t("settingsInline.setupKinds.opensNewTab")}</span>
                  </a>
                )}
              </Show>
            </div>
          </li>
        )}
      </For>
    </ol>
  );
}

/**
 * Whether a way's own body draws the manifest's `setup_steps` as its numbered guide: where the member brings an OAuth
 * client of their own (a hosted server's, or a program's own sign-in). The one rule for it, for the kinds here and for
 * a sheet that would otherwise say `setup_note` or the steps itself. A profile that has signed in before
 * (`wasConnected`) has its client: its sheet draws no guide, and says none of the steps elsewhere either.
 */
export function showsInlineSetupGuide(entry: Pick<Entry, "setupStepItems">, way: RawWay | undefined): boolean {
  if (!way || !stepsOf(entry, way).length) return false;
  if (way.flow === "remote_mcp_oauth") return !!way.remote_mcp_oauth?.client_id;
  return way.flow === "oauth_pkce" && !brokered(way) && (hubSignIn(way) || asksAnything(way));
}

/**
 * Whether the sheet's profile has signed in before, so its app at the vendor is made. `again` alone says only that the
 * sheet is for a profile already there: one an agent added, or whose setup was left halfway, never signed in. Read from
 * the last check that passed, never from `auth_state`: a setup left halfway turns `expired` too.
 */
const wasConnected = (x: Setup): boolean => !!x.again?.health_last_ok_at;

/**
 * Whether a page makes the member's app with nothing left to register on it: a Desktop client, which takes any loopback
 * address (Google's), or an app pre-filled with it (Slack's manifest, carried in the link: `REDIRECT`, or one pinned).
 */
const readyMade = (url: string, redirect: string | undefined): boolean => {
  if (/[?&]clientType=desktop(?:&|$)/.test(url)) return true;
  try {
    const page = decodeURIComponent(url);
    return page.includes(REDIRECT) || (!!redirect && page.includes(redirect));
  } catch {
    return false;
  }
};

/**
 * A guided way's inputs for a profile that has signed in before: its app is made, so its page is where to find that app,
 * never where to create one. A page that only makes another (`readyMade`) gives way to the one that lists it (Slack's),
 * or is left out (Google's).
 */
const madeAlready = (w: RawWay, who: string): RawWay => {
  // Or a page that is only a form for a new one (Zoom's `/develop/create`).
  const makes = (url: string) => readyMade(url, w.remote_mcp_oauth?.redirect_uri) || /\/create\/?$/.test(url.split(/[?#]/)[0]!);
  const page = pagesOf(w).find((u) => !makes(u));
  const found = <T extends { create_url?: string; create_label?: string }>(d: T): T => {
    if (!d.create_url) return d;
    const url = makes(d.create_url) ? page : d.create_url;
    return { ...d, create_url: url, create_label: url && t("settingsInline.setupKinds.app", { who }) };
  };
  return { ...w, fields: w.fields?.map(found), secrets: w.secrets?.map(found) };
};

/** A guided way's inputs under its guide: a page a step opens is not named again over them. */
const underGuide = (w: RawWay, steps: readonly SetupStepItem[]): RawWay => {
  const opened = new Set(steps.flatMap((s) => (s.url ? [readsAs(s.url)] : [])));
  const bare = <T extends { create_url?: string; create_label?: string }>(d: T): T =>
    d.create_url && opened.has(readsAs(d.create_url)) ? { ...d, create_url: undefined, create_label: undefined } : d;
  return { ...w, fields: w.fields?.map(bare), secrets: w.secrets?.map(bare) };
};

/** A way whose steps are said by its guide: its inputs' own notes on the vendor's page would say them a second time. */
const unnoted = (w: RawWay): RawWay => {
  const bare = <T extends { create_note?: string }>(d: T): T => ({ ...d, create_note: undefined });
  return { ...w, fields: w.fields?.map(bare), secrets: w.secrets?.map(bare) };
};

/**
 * The inputs a way asks for, drawn over the kind, and their handle once drawn. `guided`: the way's guide says its steps.
 * `guide`: that guide, drawn among them: after a choice its pages follow (a region), before what they give.
 */
function useInputs(x: Setup, opts: { secrets?: boolean; guided?: boolean; guide?: () => JSX.Element; onEnter: () => void }) {
  let form: InputsHandle | undefined;
  const steps = guideOf(x);
  const way = !opts.guided ? x.way : wasConnected(x) ? madeAlready(unnoted(x.way), x.who) : underGuide(unnoted(x.way), steps);
  const first = opts.guide && (x.way.fields ?? []).filter((d) => steps.some((s) => new RegExp(`\\{${d.name}[.}]`).test(s.url ?? ""))).map((d) => d.name);
  const has = asksAnything(x.way, opts.secrets !== false);
  /** The manifest names a key's (or an app's) permissions by level: "Can do" is drawn among the inputs. */
  const perms = !!permissionsOf([...(opts.secrets === false ? [] : (x.way.secrets ?? [])), ...(x.way.fields ?? [])]);
  const el = () => (
    <Show when={has} fallback={opts.guide?.()}>
      <Inputs
        way={way}
        first={first}
        guide={opts.guide}
        ways={x.ways}
        name={x.entry.name}
        who={x.who}
        server={x.entry.runs.host}
        values={x.values}
        setValue={x.setValue}
        level={x.level}
        can={(label, lines) => x.Can({ label, lines, always: true })}
        secrets={opts.secrets}
        busy={working(x)}
        onEnter={(e) => {
          x.pressed(e);
          opts.onEnter();
        }}
        ref={(h) => (form = h)}
      />
    </Show>
  );
  return {
    el,
    has,
    /** "Can do" after the inputs, only where they do not draw it themselves: asked once, never twice. Its note stands here either way. */
    can: (note?: LevelNote) => (!perms ? x.Can({ note }) : note ? <Show when={x.level() === note.level}>{note.draw()}</Show> : null),
    check: () => !form || form.check(),
    secrets: () => form?.secrets() ?? {},
    clear: () => form?.clear(),
    account: () => form?.account() ?? "",
    host: () => form?.host() ?? "",
    testSays: () => form?.testSays() ?? t("settingsInline.setupKinds.testingSign", { who: x.who }),
    failSays: () => form?.failSays() ?? t("settingsInline.setupKinds.didNotAcceptSign", { who: x.who }),
  };
}

/**
 * The connected profiles this way is set up from in one press (`Setup.imports`), over the form for doing it by hand:
 * each by its account, the integration it is from, and the machine that keeps it where there is more than one. Nothing
 * is copied before the press. None there, nothing is drawn.
 */
function ImportFrom(p: { x: Setup; onUse: (s: ImportSource) => void }): JSX.Element {
  // The machines' list is made anew at each beat of their health: the rows stay as drawn while they say the same, so a
  // press that straddles a beat is never lost.
  const list = createMemo(() => p.x.imports(), { equals: sameSources });
  return (
    <Show when={!working(p.x) && list().length}>
      <div class="um-int-f um-int-from" data-k="import">
        <span class="um-int-k">{t("settingsInline.setupKinds.useConnectedAccount")}</span>
        <LRows label={t("settingsInline.setupKinds.connectedAccounts")}>
          <For each={list()}>
            {(s) => (
              <LRow
                lead={<IntegrationIcon id={s.from.id} size={26} />}
                name={s.account}
                line={s.from.name}
                value={s.machine ? <Chip>{s.machine}</Chip> : undefined}
                end={
                  <Btn aria-label={t("settingsInline.setupKinds.use", { account: s.account, name: s.from.name })} onClick={(e?: MouseEvent) => (p.x.pressed(e), p.onUse(s))}>
                    {t("settingsInline.dictation.use")}
                  </Btn>
                }
              />
            )}
          </For>
        </LRows>
      </div>
    </Show>
  );
}

// ------------------------------------------------------------------ none: a tool with no account, only added

function NoneKind(p: { x: Setup }): JSX.Element {
  const x = p.x;
  const name = x.entry.name;
  const hosted = x.entry.tier === "remote";
  // An entry that keeps a machine for each profile (Docker, Tailscale) has one for this machine even with nothing to
  // sign in to: the profile is what says it is on that machine. It goes by the machine's name, and is not asked.
  const perOne = eachMachine(x.entry);
  const failed = () => t(x.again ? "settingsInline.setupKinds.couldNotUpdated" : "settingsInline.setupKinds.couldNotAdded", { name, hostName: x.hostName() });
  /** Its one press: a raise agreed to before the sheet opened is said by name; one agreed to in it is only saved. */
  const label = () => t(!x.again ? "settingsInline.form.add" : x.request.level && rankOf(x.level()) > rankOf(x.again.capability_tier ?? "standard") ? "settingsInline.setupSheet.raise2" : "settingsInline.settings.save");
  const go = () => {
    if (!f.check()) return;
    // A vendor's hosted server with nothing to sign in to (CoinGecko, Kiwi) is still reached before it reads as
    // connected: a profile is made and tested (the hub's handshake: initialize, then its tools). One that does not
    // answer says so here, and what the sheet made is taken back (`run`'s `fell`): never left reading Connected.
    if (hosted) {
      void x.run({
        secrets: f.secrets,
        clear: f.clear,
        fail: () => t("settingsInline.setupKinds.didNotAnswerCheckUp", { name }),
        made: () => ({ closes: true, ...(x.again ? {} : { toast: t("settingsInline.deviceConnections.added", { name }) }) }),
      });
      return;
    }
    void x.run({
      noProfile: !makes,
      noTest: !f.has,
      secrets: f.secrets,
      clear: f.clear,
      fail: failed,
      ...(perOne && !f.has ? { name: () => x.hostName() } : {}),
      // Opened on a profile it has, the sheet's own end says what changed.
      made: () => (x.again ? { closes: true } : perOne && !f.has ? { lead: "Added to ", given: x.hostName() } : { closes: true, toast: t("settingsInline.setupKinds.added", { name, hostName: x.hostName() }) }),
    });
  };
  const f = useInputs(x, { onEnter: go });
  /** A profile is made, and it is held to a level: the level is asked. A tool only added has neither. */
  const makes = hosted || perOne || f.has;
  x.use({
    fail: () => (hosted ? t("settingsInline.setupKinds.didNotAnswerCheckUp", { name }) : failed()),
    act: () => (working(x) ? null : { label: label(), on: go }),
  });
  const by = () => x.entry.runs.by;
  const ver = versionSays(x.entry);
  const server = serverRow(x.entry);
  return (
    <>
      <Apart entry={x.entry} catalog={x.catalog()} onGo={x.goTo} />
      <Facts
        facts={
          hosted
            ? [
                // Where it runs, never who runs it, as its page says it.
                { k: t("settingsInline.git.server"), v: server.address ? <code>{server.says}</code> : server.says },
                { k: t("settingsInline.harnesses.source"), v: t("settingsInline.setupKinds.pillCannotInspect") },
              ]
            : [
                {
                  k: t("settingsInline.setupKinds.tool"),
                  v: (
                    <>
                      <ToolSays entry={x.entry} />
                      {by() ? t("settingsInline.setupKinds.by", { by: by()! }) : ""}
                    </>
                  ),
                },
                { k: t("settingsInline.harnesses.source"), v: licenseSays(x.entry) || t("settingsInline.setupKinds.openSource") },
                { k: t("settingsInline.updates.version"), v: ver.value, ...(ver.line ? { help: ver.line } : {}) },
              ]
        }
      />
      {f.el()}
      <Show when={makes}>{f.can()}</Show>
      <Show when={working(x)}>
        <SettingUp x={x} own>
          <Wait>{hosted ? t("settingsInline.setupKinds.reaching", { name }) : x.again ? t("settingsInline.setupKinds.updating", { name, hostName: x.hostName() }) : t("settingsInline.setupKinds.adding", { name, hostName: x.hostName() })}</Wait>
        </SettingUp>
      </Show>
    </>
  );
}

// ------------------------------------------------------------------ oauth_pkce: the vendor's page, in the browser

function OauthKind(p: { x: Setup }): JSX.Element {
  // A way the hub signs in itself (`oauth_pkce` with a `token_env`): its own sign-in, as a hosted server's, then the
  // program's test on its machine. Else the program's own browser sign-in, run on the machine.
  if (hubSignIn(p.x.way)) return <RemoteKind x={p.x} cli />;
  if (pastesCode(p.x.way)) return <PasteKind x={p.x} />;
  const x = p.x;
  const [found, setFound] = createSignal<Found>({}, { ownedWrite: true });
  const hasGuide = showsInlineSetupGuide(x.entry, x.way);
  const guided = !wasConnected(x) && hasGuide;
  /** Its program was killed: no step of the member's is to be checked. */
  const killed = () => couldNotFinish(x.who);
  // The program says only that it ended, or nothing plain: a page closed, turned down or never reached, or a machine or a
  // network gone, all read alike here, so none of them is named. A way with steps of its own first (Google's two APIs)
  // fails for want of one as often.
  const failSays = () => (guided && x.way.setup_steps?.length ? t("settingsInline.setupKinds.didNotFinishSignCheck", { who: x.who }) : killed());
  /** What this try is set up from: the form has nothing to ask then, and would show its secret as missing. */
  const [copied, setCopied] = createSignal<ImportSource | null>(null, { ownedWrite: true });
  /** Where such a sign-in has got to: its client copied, then the page. */
  const [copying, setCopying] = createSignal<ImportSource | null>(null, { ownedWrite: true });
  const go = () => {
    if (!f.check()) return;
    setFound({});
    setCopying(null);
    setCopied(null);
    // Live (§15.3): the page comes while the step still waits for the approval, and again for a second one.
    void x.run({ step: "login", stream: true, secrets: f.secrets, clear: f.clear, account: f.account, found: setFound, fail: failSays, killed });
  };
  /** The same with another profile's OAuth client: its ID copied here, its secret by the hub, then straight to the page. */
  const use = (s: ImportSource) => {
    setFound({});
    setCopying(s);
    setCopied(s);
    x.take(s);
    void x.run({ step: "login", stream: true, copies: s, phase: (at) => at === "login" && setCopying(null), fields: () => s.fields, account: f.account, found: setFound, fail: failSays, killed });
  };
  const guide = () => (
    <Show when={!working(x)}>
      <SetupGuide x={x} />
    </Show>
  );
  const f = useInputs(x, { guided: hasGuide, guide: guided ? guide : undefined, onEnter: go });
  const at = () => f.host() || siteOf(found().url) || t("settingsInline.setupKinds.sSignPage", { who: x.who });
  // A page that ends on the machine it runs on is opened again only there: approved on this device it could not finish.
  const reopens = () => !!found().url && (x.here() || !endsOnItsMachine(found().url));
  x.use({
    fail: failSays,
    act: () => (working(x) ? null : { label: t("settingsInline.setupKinds.continueBrowser"), icon: "i-open", on: go }),
    alt: () => (working(x) && reopens() ? { label: t("settingsInline.captureStatus.openPageAgain"), on: () => void openOut(found().url) } : null),
  });
  // Its page comes back to the machine it runs on: away from it, which one is said.
  const where = () => (!x.here() && endsOnItsMachine(found().url) ? t("settingsInline.setupKinds.onHost", { host: x.hostName() }) : "");
  return (
    <>
      <ImportFrom x={x} onUse={use} />
      <Show when={f.has}>
        <div hidden={working(x) && !!copied()}>{f.el()}</div>
      </Show>
      <Show when={working(x)} fallback={f.can()}>
        <SettingUp x={x}>
          <Show
            when={copying()}
            fallback={
              <>
                <Wait>{t("settingsInline.setupKinds.waitingApprove", { at: at(), where: where() })}</Wait>
                {/* A client that takes one account alone (Google's personal one) refuses any other on its own page: nothing of
                    that comes back here, so it is said while the page waits. */}
                <Show when={copied()?.hint}>{(hint) => <Note>{hint()}</Note>}</Show>
              </>
            }
          >
            {(s) => <Wait label={t("settingsInline.setupKinds.copying")}>{t("settingsInline.setupKinds.copyingClient", { name: s().from.name })}</Wait>}
          </Show>
        </SettingUp>
      </Show>
    </>
  );
}

// ------------------------------------------------------------------ oauth_pkce, finished with a code pasted back

/** Why a pasted code cannot be the page's, in words; "" where it may be. The machine checks it again. */
export const codeMiss = (code: string): string =>
  !code ? t("settingsInline.setupKinds.pasteCodeFirst") : /\s/.test(code) ? t("settingsInline.setupKinds.copyCodeAloneNoSpaces") : code.startsWith("-") || code.length > 4096 ? t("settingsInline.setupKinds.notCodePage") : "";

/**
 * A program's own sign-in from any browser, with nothing listening on its machine (gcloud, Firebase): its page opens
 * here, the member approves there, and pastes the code it shows. The program either waits for that code (`gcloud`, on
 * its standard input) or takes it in a second step (`firebase login <code>`); the sheet is the same for both
 * (`Flow.code`). The code is held only in its field: read once as Finish is pressed, and the field emptied
 * before it is sent. Stopping, closing or running out takes back what the sheet made, as any live sign-in does.
 *
 * A hub that takes no such code (`hubTakesSignInCodes`) is asked for nothing: the sheet says to update it, with no
 * primary. One not heard from yet is neither: the primary waits. A sign-in under way is never cut short by either.
 */
function PasteKind(p: { x: Setup }): JSX.Element {
  const x = p.x;
  const [found, setFound] = createSignal<Found>({}, { ownedWrite: true });
  /** How to hand the code over, once the sign-in can take it (kept in an object: a setter would call a function). */
  const [taker, setTaker] = createSignal<{ send: (code: string) => Promise<string> } | null>(null, { ownedWrite: true });
  const [code, setCode] = createSignal("", { ownedWrite: true });
  const [miss, setMiss] = createSignal("", { ownedWrite: true });
  /** The code is on its way, or taken and being checked: the field is gone until the sign-in says how it went. */
  const [sent, setSent] = createSignal(false, { ownedWrite: true });
  let field: HTMLElement | undefined;
  const clear = () => {
    setFound({});
    setTaker(null);
    setCode("");
    setMiss("");
    setSent(false);
  };
  /** The page is open and its code can be handed over. */
  const asks = () => working(x) && !!found().url && !!taker() && !sent();
  const failSays = () => (sent() ? t("settingsInline.setupKinds.codeDidNotWorkTry") : t("settingsInline.setupKinds.sSignDidNotStart", { name: x.entry.name }));
  const waits = useStoppable(x, () => true, clear);
  const take = (f: Found) => {
    const first = !found().url && !!f.url;
    setFound(f);
    if (!first) return;
    // Opened once, by itself; a browser that holds it back leaves "Open the page again" beside the field.
    openOut(f.url);
    x.say(t("settingsInline.setupKinds.signPageOpen"));
    // Held as long as a live session runs. A second step (`firebase login <code>`) waits on no session of the
    // machine's, so its end is kept here too.
    x.after(DEVICE_CODE_SECS * 1000, () => {
      if (!working(x) || sent()) return;
      x.to("expired");
      x.fall();
    });
  };
  const go = () => {
    if (!hubTakesSignInCodes() || !f.check()) return;
    clear();
    void x.run({ step: "login", stream: true, secrets: f.secrets, clear: f.clear, account: f.account, found: take, code: (send) => setTaker({ send }), fail: failSays });
  };
  const f = useInputs(x, { onEnter: () => !working(x) && go() });
  const behind = () => !working(x) && hubSaidFeatures() && !hubTakesSignInCodes();
  const finish = async () => {
    const to = taker();
    if (!asks() || !to) return;
    const given = code().trim();
    const wrong = codeMiss(given);
    if (wrong) return void setMiss(wrong);
    // Emptied before it goes: the one copy left is the one sent.
    setCode("");
    setMiss("");
    setSent(true);
    const gen = x.gen();
    x.say(t("settingsInline.setupKinds.checkingCode"));
    const said = await to.send(given);
    if (!said || !x.live(gen)) return;
    setSent(false);
    setMiss(asSentence(said));
  };
  // A sign-in that failed, ran out or was stopped has spent its page and its code: neither is left on the idle sheet.
  // Not `sent`: the failure's own sentence turns on it, until the next try.
  createEffect(
    () => x.stage() === "failed" || x.stage() === "expired" || x.stage() === "idle",
    (over) => {
      if (!over) return;
      setFound({});
      setTaker(null);
      setCode("");
      setMiss("");
    },
  );
  // The field takes the focus as it comes, so a code copied from the page is pasted at once; a phone's keyboard is not
  // raised over the page it is about to leave for.
  createEffect(asks, (now) => {
    if (now && !phone()) requestAnimationFrame(() => field?.querySelector("input")?.focus({ preventScroll: true }));
  });
  onCleanup(() => setCode(""));
  const copy = async (session: string) => {
    try {
      await navigator.clipboard.writeText(session);
      toast(t("settingsInline.setupKinds.sessionIdCopied"));
    } catch {
      x.say(t("settingsInline.setupKinds.sessionIdCouldNotCopied"));
    }
  };
  x.use({
    fail: failSays,
    expired: () => t("settingsInline.setupKinds.signRanOut"),
    act: () =>
      working(x)
        ? asks()
          ? { label: t("settingsInline.auth.finish"), on: () => void finish(), disabled: !code().trim() }
          : null
        : behind()
          ? null
          : x.stage() === "failed" || x.stage() === "expired"
            ? { label: t("settingsInline.settings.tryAgain"), on: go, disabled: !hubTakesSignInCodes() }
            : { label: t("settingsInline.setupKinds.continueBrowser"), icon: "i-open", on: go, disabled: !hubTakesSignInCodes() },
    // While it waits, it can always be stopped: the sign-in ends on the machine too. It stands in for Cancel then.
    alt: () => (working(x) ? waits.stop : null),
    replacesCancel: () => working(x),
  });
  return (
    <Show
      when={working(x)}
      fallback={
        <Show when={!behind()} fallback={<Note>{t("settingsInline.setupKinds.hubCannotFinishSignYet")}</Note>}>
          {f.el()}
          {f.can()}
        </Show>
      }
    >
      {/* What it waits on, and on the end edge the site the code comes from: a row of the sheet's ledger, as Runs on is. */}
      <SettingUp x={x}>
        <div class="um-int-paste-now">
          <Wait label={sent() ? t("settingsInline.updates.checking") : t("settingsInline.places.waiting")}>{sent() ? t("settingsInline.setupKinds.checkingCode") : asks() ? t("settingsInline.setupKinds.waitingCode") : t("settingsInline.setupKinds.waitingSignPage")}</Wait>
          <Show when={asks() && siteOf(found().url)}>{(site) => <span class="um-int-paste-at">{site()}</span>}</Show>
        </div>
      </SettingUp>
      <Show when={asks()}>
        <div class="um-int-paste" data-k="code" ref={(el: HTMLElement) => (field = el)}>
          {/* Enter finishes, as the primary does. Never a form: a browser offers to keep what one submits. */}
          <div
            onKeyDown={(ev: KeyboardEvent) => {
              if (ev.key !== "Enter" || isImeComposing(ev)) return;
              ev.preventDefault();
              x.pressed(ev);
              void finish();
            }}
          >
            <Field
              label={t("settingsInline.setupKinds.verificationCode")}
              value={code()}
              onInput={(v) => {
                setCode(v);
                setMiss("");
              }}
              mono
              placeholder={t("settingsInline.setupKinds.pasteCodePage")}
              error={miss() || undefined}
            />
          </div>
          <div class="um-int-paste-row">
            <Btn icon="i-open" onClick={() => void openOut(found().url)}>
              {t("settingsInline.captureStatus.openPageAgain")}
            </Btn>
            <Show when={found().session}>
              {(id) => (
                <span class="um-int-session" role="group" aria-label={t("settingsInline.setupKinds.sessionId")}>
                  <span class="um-int-session-k">{t("settingsInline.setupKinds.sessionId")}</span>
                  <code>{id()}</code>
                  <IconBtn icon="i-copy" label={t("settingsInline.setupKinds.copySessionId")} onClick={() => void copy(id())} />
                </span>
              )}
            </Show>
          </div>
        </div>
      </Show>
    </Show>
  );
}

// ------------------------------------------------------------------ device_code: a code typed on the vendor's site

/** How long a device code works, where the step does not say: GitHub's and Microsoft's 15 minutes. */
export const DEVICE_CODE_SECS = 900;

/**
 * The code a sign-in's page may show to a member approving anywhere but on its machine (`mayPasteCode`, Fly.io), pasted
 * here: it finishes the sign-in that would otherwise go on waiting for that machine's own browser. Drawn once the page
 * has come, on a hub that takes one, and never the only way on. Held as `PasteKind` holds its own: read once, and the
 * field emptied before it is sent. One turned down is said at the field, and may be pasted again.
 */
function usePastedCode(x: Setup, url: () => string | undefined) {
  const [taker, setTaker] = createSignal<{ send: (code: string) => Promise<string> } | null>(null, { ownedWrite: true });
  const [code, setCode] = createSignal("", { ownedWrite: true });
  const [miss, setMiss] = createSignal("", { ownedWrite: true });
  /** The code is on its way, or taken and being checked. */
  const [sent, setSent] = createSignal(false, { ownedWrite: true });
  const clear = () => {
    setTaker(null);
    setCode("");
    setMiss("");
    setSent(false);
  };
  const asks = () => working(x) && !!url() && !!taker() && !sent();
  const finish = async () => {
    const one = taker();
    if (!asks() || !one) return;
    const given = code().trim();
    const wrong = codeMiss(given);
    if (wrong) return void setMiss(wrong);
    setCode("");
    setMiss("");
    setSent(true);
    const gen = x.gen();
    x.say(t("settingsInline.setupKinds.checkingCode"));
    const said = await one.send(given);
    if (!said || !x.live(gen)) return;
    setSent(false);
    setMiss(said);
  };
  // A code half typed goes with the wait it was for, one that ran out included.
  createEffect(
    () => working(x),
    (on) => {
      if (!on) clear();
    },
  );
  onCleanup(() => setCode(""));
  return {
    clear,
    sent: () => working(x) && sent(),
    /** What the run is given, where this way may take a code. */
    flow: (): { code?: (send: (code: string) => Promise<string>) => void } => (mayPasteCode(x.way) && hubTakesSignInCodes() ? { code: (send) => setTaker({ send }) } : {}),
    /** The primary while a code is typed: null leaves the kind's own. */
    act: (): Act | null => (asks() && code().trim() ? { label: t("settingsInline.setupKinds.finishSign"), on: () => void finish() } : null),
    el: () => (
      <>
        <Show when={asks()}>
          <div class="um-int-paste" data-k="code">
            {/* Enter finishes, as the primary does. Never a form: a browser offers to keep what one submits. */}
            <div
              onKeyDown={(ev: KeyboardEvent) => {
                if (ev.key !== "Enter" || isImeComposing(ev)) return;
                ev.preventDefault();
                x.pressed(ev);
                void finish();
              }}
            >
              <Field
                label={t("settingsInline.setupKinds.ifShowsCodePasteHere", { vendor: x.vendor })}
                value={code()}
                onInput={(v) => {
                  setCode(v);
                  setMiss("");
                }}
                mono
                error={miss() || undefined}
              />
            </div>
          </div>
        </Show>
        <Show when={working(x) && sent()}>
          <Wait label={t("settingsInline.updates.checking")}>{t("settingsInline.setupKinds.checkingCode")}</Wait>
        </Show>
      </>
    ),
  };
}

/**
 * The page a code is entered on, as a person types it on another device: its host and path, with no scheme, query or
 * slash at its end ("github.com/login/device", "device.sso.eu-central-1.amazonaws.com"). A route after the `#` is part
 * of the page and stays, as in AWS's access portal ("d-1234567890.awsapps.com/start/#/device"); any other fragment
 * goes. "" where it is not `https`.
 */
export const pageOf = (url: string | undefined): string => {
  try {
    const u = new URL(url ?? "");
    if (u.protocol !== "https:") return "";
    const route = /^#\/[^?]*[^?/]/.exec(u.hash)?.[0];
    return route ? `${u.host}${u.pathname}${route}` : `${u.host}${u.pathname.replace(/\/+$/, "")}`;
  } catch {
    return "";
  }
};

function DeviceKind(p: { x: Setup }): JSX.Element {
  const x = p.x;
  const who = x.vendor;
  // Stripe Link signs in with a short phrase approved in the Link app: its words, not a code's.
  const link = x.entry.id === LINK_ID;
  // Fly.io, Netlify and Heroku give a page to approve on and no code to type there: the link's words, not a code's.
  const page = x.way.login_url_only === true;
  // Heroku takes the approval only from the network its machine is on: said to a member who may not be on it.
  const away = () => x.way.login_same_network === true && !x.here();
  const opens = (again: boolean) => (link ? (again ? t("settingsInline.setupKinds.openLinkAgain") : t("settingsInline.setupKinds.openLink")) : again ? t("settingsInline.setupKinds.openAgain", { who }) : t("settingsInline.setupKinds.open", { who }));
  const word = () => t(link ? "settingsInline.setupKinds.wordPhrase" : page ? "settingsInline.setupKinds.wordLink" : "settingsInline.setupKinds.wordCode");
  const [found, setFound] = createSignal<Found>({}, { ownedWrite: true });
  /** The page's address has the code in it already (Railway's `?user_code=`): the member only checks it there. */
  const filled = () => !!found().code && (found().url ?? "").toUpperCase().includes(found().code!.toUpperCase());
  /** What the member does with it: a Link phrase is approved, a link opened, a code entered, or confirmed where filled in. */
  const does = () => t(link ? "settingsInline.setupKinds.doApprove" : page ? "settingsInline.setupKinds.doOpen" : filled() ? "settingsInline.setupKinds.doConfirm" : "settingsInline.setupKinds.doEnter");
  /** The code its page may show instead (Fly.io's), pasted here. */
  const paste = usePastedCode(x, () => found().url);
  /** What the member needs has come: a code, or a page alone. */
  const ready = () => !!(found().code || found().url);
  /** A page came with no code beside it, whatever the way said it would give. */
  const linkOnly = () => page || (!!found().url && !found().code);
  const out = () => (link ? t("settingsInline.setupKinds.verificationPhraseExpired") : linkOnly() ? t("settingsInline.setupKinds.signLinkExpired") : t("settingsInline.setupKinds.codeRanOut"));
  const [seen, setSeen] = createSignal(0, { ownedWrite: true });
  /** The page was opened for this code: only then is it opened "again". */
  const [went, setWent] = createSignal(false, { ownedWrite: true });
  const visit = () => void (openOut(found().url) && setWent(true));
  /** How long the code works: what the step said, else a device code's usual 15 minutes; never past the session's end. */
  const secs = () => Math.min(found().expiresIn ?? DEVICE_CODE_SECS, DEVICE_CODE_SECS);
  const left = () => (seen() ? secsLeft(seen(), secs(), x.now()) : secs());
  // Live (§15.3): the code comes while the step still waits; a new code starts its own time.
  const take = (f: Found) => {
    const was = found();
    // A way that gives a page alone has no code: a word of its output that reads as one is never shown.
    const now = page ? { ...f, code: undefined } : f;
    setFound(now);
    if (now.code && now.code !== was.code) {
      setSeen(Date.now());
      setWent(false);
      x.say(link ? t("settingsInline.setupKinds.phraseReady") : t("settingsInline.setupKinds.codeReady"));
    } else if (now.url && !now.code && now.url !== was.url) {
      setSeen(Date.now());
      setWent(false);
      x.say(t("settingsInline.setupKinds.signLinkReady"));
    }
  };
  const waits = useStoppable(x, ready);
  const failSays = () => (link ? t("settingsInline.setupKinds.turnedRequestDown", { who }) : t("settingsInline.setupKinds.signWasNotApproved"));
  const open = () => {
    // A way that asks for something first (AWS IAM Identity Center's portal, region, account and role): checked, and
    // saved on the profile before the sign-in starts.
    if (!f.check()) return;
    setFound({});
    setSeen(0);
    // A page this run gives before its code is one not opened yet.
    setWent(false);
    paste.clear();
    void x.run({
      step: "login",
      stream: true,
      secrets: f.secrets,
      clear: f.clear,
      account: f.account,
      phase: (p) => p === "login" && waits.begin(),
      found: take,
      ...paste.flow(),
      fail: failSays,
    });
  };
  const f = useInputs(x, { onEnter: () => !working(x) && open() });
  createEffect(
    () => !!seen() && left() === 0 && x.stage() !== "expired" && x.stage() !== "done",
    (ran) => {
      if (!ran) return;
      x.to("expired", out());
      // Ran out before it was approved: a first sign-in's rows go with it (Setup.fall).
      x.fall();
    },
  );
  // A sign-in that failed, or was stopped (Stop waiting ends it on the machine), has spent its code: it is taken off
  // the sheet (no Copy, no clock), never left reading as live, and the way asks again from the start.
  createEffect(
    () => x.stage() === "failed" || x.stage() === "idle",
    (spent) => {
      if (!spent) return;
      setFound({});
      setSeen(0);
    },
  );
  const copy = async () => {
    const c = found().code;
    if (!c) return;
    try {
      await navigator.clipboard.writeText(c);
      toast(link ? t("settingsInline.setupKinds.phraseCopied") : t("settingsInline.auth.codeCopied"));
    } catch {
      x.say(link ? t("settingsInline.setupKinds.couldNotCopySelectPhrase") : t("settingsInline.setupKinds.codeCouldNotCopiedSelect"));
    }
  };
  const copyLink = async () => {
    const u = found().url;
    if (!u) return;
    try {
      await navigator.clipboard.writeText(u);
      toast(t("settingsInline.setupKinds.linkCopied"));
    } catch {
      x.say(t("settingsInline.setupKinds.couldNotCopySelectLink"));
    }
  };
  x.use({
    fail: failSays,
    expired: out,
    act: () =>
      x.stage() === "expired"
        ? {
            label: link ? t("settingsInline.setupKinds.getNewPhrase") : linkOnly() ? t("settingsInline.setupKinds.getNewLink") : t("settingsInline.setupKinds.getNewCode"),
            on: open,
          }
        : working(x)
          ? paste.sent() || !found().url
            ? null
            : (paste.act() ?? { label: opens(went()), icon: "i-open", on: visit })
          : x.stage() === "failed"
            ? { label: t("settingsInline.settings.tryAgain"), on: open }
            : { label: link ? t("settingsInline.setupKinds.getPhrase") : page ? t("settingsInline.setupKinds.getSignLink") : t("settingsInline.auth.getCode"), on: open },
    // While it waits, it can always be stopped: the sign-in ends on the machine too. It stands in for Cancel then.
    alt: () => (working(x) ? waits.stop : null),
    replacesCancel: () => working(x),
    // A code says what it waits on itself, beside its clock. A link alone does as a QR's sheet does: at the foot's start
    // (desktop and iPad), across from Stop waiting; a phone says it under the link.
    // Short there: it shares the line with Stop waiting and Open again, and never wraps or is cut.
    status: () => (working(x) && ready() && !found().code && !paste.sent() && !phone() ? <span class="um-int-foot-status">{waiting(t("settingsInline.setupKinds.waiting"))}</span> : null),
  });
  /** What the sheet waits on once a link is shown: the member, at the vendor's page. */
  const waiting = (words = t("settingsInline.setupKinds.waitingApproval")) => (
    <>
      <Spin label={t("settingsInline.nodeSignIn.waitingApproval")} />
      <span>{words}</span>
    </>
  );
  /**
   * The page to enter the code on, as a link: it opens outside Pill, `https` alone. Whole, so it can be typed on another
   * device; a Link phrase is approved in the app, never typed, so its site is enough.
   */
  const site = () => (link ? siteOf(found().url) : pageOf(found().url));
  /** How long it lasts, on the end edge of the line under it: only where the sign-in said, never a guess (Heroku's is 10 minutes). */
  const lasts = () => (
    <Show when={found().expiresIn !== undefined}>
      <p class="um-int-say">
        <Within words={t("settingsInline.setupKinds.expiresIn", { clock: asPart(clock(left())) })} draw={(v) => <span class="um-int-clock">{v}</span>} />
      </p>
    </Show>
  );
  return (
    <Show when={x.stage() !== "expired"} fallback={x.Can()}>
      {/* What the way asks for, until its code or link is shown: then that is the one thing to look at. */}
      <Show when={!ready()}>{f.el()}</Show>
      <Show when={waits.long()}>
        <Note>{t("settingsInline.setupKinds.hasNotHandedOverYet", { hostName: cap(x.hostName()), word: word(), who, hostName2: x.hostName(), does: does() })}</Note>
      </Show>
      <Show when={found().code}>
        {(c) => (
          <>
            <div class="um-int-code" role="group" aria-label={link ? t("settingsInline.setupKinds.phrase", { name: x.entry.name }) : t("settingsInline.setupKinds.code", { name: x.entry.name })}>
              <code class="um-int-code-v">{c()}</code>
              <Btn icon="i-copy" onClick={() => void copy()}>
                {link ? t("settingsInline.setupKinds.copyPhrase") : t("settingsInline.nodeSignIn.copyCode")}
              </Btn>
            </div>
            <p class="um-int-say">
              <Show when={site()} fallback={t("settingsInline.setupKinds.sSignPage2", { does: cap(does()), name: x.entry.name })}>
                <Within
                  words={t("settingsInline.setupKinds.doItAt", { does: cap(does()), site: asPart(site()) })}
                  draw={(v) => (
                    <a
                      class="um-int-link"
                      href={found().url}
                      target="_blank"
                      rel="noopener noreferrer"
                      onClick={(ev) => {
                        ev.preventDefault();
                        visit();
                      }}
                    >
                      {v}
                    </a>
                  )}
                />
              </Show>
            </p>
            {/* Whom it waits on, on the start edge, and how long it lasts, on the end edge: one line, on every screen. */}
            <div class="um-int-code-wait">
              <Show when={working(x) && !paste.sent()}>
                <Wait>{t("settingsInline.setupKinds.waiting2", { who })}</Wait>
              </Show>
              {lasts()}
            </div>
          </>
        )}
      </Show>
      {/* A page and no code: its address where a code would be, whose site it is told whole and the rest cut to fit. */}
      <Show when={linkOnly() && found().url}>
        {(u) => (
          <>
            <div class="um-int-code" role="group" aria-label={t("settingsInline.setupKinds.signLink", { name: x.entry.name })}>
              <a
                class="um-int-link um-int-approve"
                href={u()}
                target="_blank"
                rel="noopener noreferrer"
                onClick={(ev) => {
                  ev.preventDefault();
                  visit();
                }}
              >
                <span class="um-int-link-t" dir="ltr">
                  <span class="um-int-link-h">{linkLabel(u()).host}</span>
                  <span class="um-int-link-p">{linkLabel(u()).path}</span>
                </span>
              </a>
              <Btn icon="i-copy" onClick={() => void copyLink()}>
                {t("settingsInline.places.copyLink")}
              </Btn>
            </div>
            <div class="um-int-code-m">
              <p class="um-int-say">{away() ? t("settingsInline.setupKinds.approveAccessSNetwork", { hostName: x.hostName() }) : t("settingsInline.setupKinds.approveAccessBrowser")}</p>
              {lasts()}
            </div>
          </>
        )}
      </Show>
      {paste.el()}
      <Show
        when={working(x)}
        fallback={
          <>
            <Show when={!ready() && (away() || (link && x.stage() !== "failed"))}>
              <p class="um-int-say">{link ? t("settingsInline.setupKinds.pillAsksVerificationPhraseWhich", { who }) : t("settingsInline.setupKinds.onlyAcceptsApprovalSameNetwork", { who, hostName: x.hostName() })}</p>
            </Show>
            {f.can()}
          </>
        }
      >
        {/* Until it comes, the wait is the stage's one object; once it is shown, the code's own line says it, and a link's foot (a phone: here). */}
        <Show when={ready()} fallback={<SettingUp x={x}><Wait>{link ? t("settingsInline.setupKinds.gettingVerificationPhrase", { who }) : page ? t("settingsInline.setupKinds.gettingSignLink", { who }) : t("settingsInline.setupKinds.gettingCode", { who })}</Wait></SettingUp>}>
          <Show when={phone() && !found().code && !paste.sent()}>
            <p class="um-int-qr-wait">{waiting()}</p>
          </Show>
        </Show>
      </Show>
    </Show>
  );
}

// ------------------------------------------------------------------ api_key_guided: what the member makes, and a test

function KeyKind(p: { x: Setup }): JSX.Element {
  const x = p.x;
  /** This try is set up from another profile: the form has nothing to ask, and would show its secret as missing. */
  const [copied, setCopied] = createSignal(false, { ownedWrite: true });
  /** The profile a secret is being copied from, until it is. */
  const [copying, setCopying] = createSignal<ImportSource | null>(null, { ownedWrite: true });
  const test = () => {
    if (!f.check()) return;
    setCopying(null);
    setCopied(false);
    void x.run({ secrets: f.secrets, clear: f.clear, account: f.account, fail: f.failSays });
  };
  /** Set up from another profile: its address is in the form from here on, so a password refused is typed under it. */
  const use = (s: ImportSource) => {
    setCopying(s);
    setCopied(true);
    x.take(s);
    void x.run({ copies: s, phase: (at) => at === "test" && setCopying(null), fields: () => s.fields, account: f.account, fail: f.failSays });
  };
  const f = useInputs(x, { onEnter: test });
  x.use({
    fail: f.failSays,
    act: () => (working(x) ? null : { label: f.has ? t("settingsInline.setupKinds.testConnect") : t("settingsInline.pillRouter.connect"), on: test }),
  });
  return (
    <>
      <ImportFrom x={x} onUse={use} />
      <Show when={f.has}>
        <div hidden={working(x) && copied()}>{f.el()}</div>
      </Show>
      <Show when={working(x)} fallback={f.can()}>
        <SettingUp x={x}>
          <Show when={copying()} fallback={<Wait label={t("settingsInline.deviceConnections.testing")}>{f.testSays()}</Wait>}>
            {(s) => <Wait label={t("settingsInline.setupKinds.copying")}>{t("settingsInline.setupKinds.copyingPassword", { name: s().from.name })}</Wait>}
          </Show>
        </SettingUp>
      </Show>
    </>
  );
}

// ------------------------------------------------------------------ api_key_guided, one click: read from an app

/** An API key: pasted (`KeyKind`), or read in one click from an app on the machine (`ImportKind`). */
function ApiKeyKind(p: { x: Setup }): JSX.Element {
  return importsLocally(p.x.way) ? <ImportKind x={p.x} /> : <KeyKind x={p.x} />;
}

/** "Mac" for a way that reads on macOS alone: what a machine it does not work on is told it needs. */
const machineWord = (os: string): string => (os === "macOS" ? "Mac" : t("settingsInline.setupKinds.machine", { os }));

/**
 * A built-in's one-click way in (`auth.local_secret_import`, #26461): the machine chosen reads the account's token from
 * the app signed in there (the Flighty app on a Mac), read-only, and keeps it sealed; it never reaches this screen.
 * The consent is the press itself, so what it reads, where it is kept and what it may do are said as facts beside it,
 * never as a paragraph. A machine the way does not work on (a Linux one for the Flighty app) disables the press and
 * says what it needs, with the pasted way one press away. Then the frame's run: the profile made, the app read, the
 * account synced once read-only, and "Connected as" the account's name the app gives.
 */
function ImportKind(p: { x: Setup }): JSX.Element {
  const x = p.x;
  const app = appOf(x.way, x.entry.name);
  const reads = IMPORT_SOURCES[x.way.local_secret_import ?? ""]?.reads ?? "";
  const [phase, setPhase] = createSignal<FlowPhase>("import", { ownedWrite: true });
  const os = () => x.machine()?.os ?? "";
  const fits = () => wayFits(x.way, os());
  /** What the way needs, where the machine chosen is not it: "Mac". */
  const needs = () => machineWord(waySystems(x.way)[0] ?? "macOS");
  /** Where it reads and keeps: the machine chosen, by its name. */
  const where = () => (fits() ? x.hostName() || t("settingsInline.setupKinds.this", { needs: needs() }) : t("settingsInline.setupKinds.a", { needs: needs() }));
  /** The pasted way, where the member may change to it and it works on the machine chosen. */
  const other = () => x.open().find((w) => w.id !== x.provider && !importsLocally(w) && wayFits(w, os()));
  const connect = () => {
    if (!fits() || working(x)) return;
    setPhase("import");
    void x.run({ imports: true, phase: setPhase, fail: () => t("settingsInline.setupKinds.didNotConnect", { app }) });
  };
  x.use({
    fail: () => t("settingsInline.setupKinds.didNotConnect", { app }),
    act: () => (working(x) ? null : { label: x.again ? t("settingsInline.setupKinds.refreshApp", { app }) : t("settingsInline.setupKinds.connectApp", { app }), on: connect, disabled: !fits() }),
    // The pasted way, one press away where this one cannot run or did not: never while it reads.
    alt: () => {
      const o = other();
      return o && !working(x) && (!fits() || x.stage() === "failed") ? { label: t("settingsInline.setupKinds.use2", { name: o.name ?? t("settingsInline.setupKinds.anotherWay") }), on: () => x.pick(o.id ?? "") } : null;
    },
  });
  return (
    <>
      <div class="um-int-group um-int-import" inert={working(x) || undefined}>
        <Facts
          label={t("settingsInline.setupKinds.whatReads", { name: x.entry.name })}
          facts={[
            { k: t("settingsInline.harnesses.source"), v: t("settingsInline.setupKinds.app2", { app, where: where() }) },
            { k: t("settingsInline.setupKinds.stored"), v: t("settingsInline.setupKinds.sealed", { where: where() }) },
            { k: t("settingsInline.detailParts.access"), v: t("settingsInline.setupKinds.readOnly"), ...(reads ? { help: reads } : {}) },
            ...(x.again?.account_label ? [{ k: t("settingsInline.harnesses.account"), v: x.again.account_label }] : []),
            ...(fits()
              ? []
              : [{ k: t("settingsInline.updates.status"), v: <Chip class="um-int-needs">{t("settingsInline.setupKinds.needs", { needs: needs() })}</Chip>, help: other() ? t(x.remote ? "settingsInline.setupKinds.pickSignKeptUse.yes" : "settingsInline.setupKinds.pickSignKeptUse.no", { needs: needs(), name: other()!.name! }) : t("settingsInline.setupKinds.pickRuns", { needs: needs() }) }]),
          ]}
        />
      </div>
      <Show when={working(x)}>
        <SettingUp x={x}>
          <Wait label={phase() === "test" ? t("settingsInline.deviceConnections.testing") : t("settingsInline.setupKinds.reading")}>{phase() === "test" ? t("settingsInline.setupKinds.syncingAccountReadOnly", { app }) : t("settingsInline.setupKinds.readingSign", { app, where: where() })}</Wait>
        </SettingUp>
      </Show>
    </>
  );
}

// ------------------------------------------------------------------ session_vault: signed in, unlocked each time in Inbox

/** What unlocks a vault, in words: an unlock token where it hands back a token (`BAO_TOKEN`), else its master password. */
export const vaultWord = (sessionEnv: string | undefined): string => (/TOKEN/i.test(sessionEnv ?? "") ? t("settingsInline.setupKinds.unlockToken") : t("settingsInline.setupKinds.masterPassword"));

/** What the sheet says where the hub does not offer the unlock per lease (`vault_lease`): as it did before there was one. */
export const vaultCannot = (name: string, word: string): string => t("settingsInline.setupKinds.pillNeverKeepsCannotUnlock", { word: word.toLowerCase(), name });

/** One of a vault's rows, drawn as Runs on under them is: its name on the start edge, its value on the end edge. */
function VaultRow(p: { k: "server" | "account" | "unlocks"; name: string; children: JSX.Element }): JSX.Element {
  return (
    <div class="um-int-f" data-k={p.k} data-row="inline">
      <span class="um-int-k">{p.name}</span>
      <p class="um-int-v">{p.children}</p>
    </div>
  );
}

/**
 * A vault's sign-in (6.2): only what the manifest declares (Bitwarden's server, its API key's client_id and its
 * client_secret; OpenBao's address and namespace), handed over as any other key is, then its own login and its test.
 * Nothing is sent that the manifest does not name: no unlock time among its fields, and no master password at all.
 * How the vault opens after is one row, as Runs on under it is: `Unlocks`, `Each time in Inbox`. One signed in to again
 * has its account in the same row, and a locked one its server too: with no form there, no field says the address.
 * OpenBao may be given a token to check the address with, once:
 * `Not saved`, emptied as the sign-in starts (and when the sheet goes), sent once to its machine's check, never kept.
 * Both wait for the hub's word (`vault_lease`); without it the sheet says it cannot unlock yet.
 */
function VaultKind(p: { x: Setup }): JSX.Element {
  const x = p.x;
  const vault = (x.way.vault ?? {}) as { session_env?: string };
  const word = vaultWord(vault.session_env);
  // Where it is not offered the verify token is never asked for, nor read: a hub from before would drop it and say the
  // check passed.
  const offered = () => hasFeature("vault_lease");
  const tokenVault = word === t("settingsInline.setupKinds.unlockToken");
  const declares = !!x.way.secrets?.length;
  // The one-time verify token (OpenBao): in its sealed field alone, never in a signal; emptied at the press.
  let verify: SealedSecretFieldHandle | undefined;
  onCleanup(() => verify?.clear(false));
  const signIn = () => {
    if (!f.check()) return;
    // Read once at the press and the field emptied at once; handed to the sign-in's check alone, then dropped.
    let token = tokenVault && offered() ? (verify?.read() ?? "") : "";
    verify?.clear(false);
    void x.run({
      verify: () => {
        const once = token;
        token = "";
        return once;
      },
      // The vault's own login uses the key just kept; a vault with no key of its own is only tested.
      ...(declares ? { step: "login" as const } : {}),
      secrets: f.secrets,
      clear: f.clear,
      account: f.account,
      fail: f.failSays,
      ...(offered() ? {} : { made: () => ({ reach: vaultCannot(x.entry.name, word) }) }),
    });
  };
  const f = useInputs(x, { onEnter: signIn });
  x.use({
    fail: f.failSays,
    // Signing in again is the sign-in; a vault is never unlocked here: it unlocks each time in Inbox.
    act: () => (working(x) || (x.again && x.again.auth_state === "locked") ? null : { label: x.again ? t("settingsInline.deviceConnections.signAgain") : t("settingsInline.harnesses.sign2"), on: signIn }),
  });
  const server = () => x.values().server ?? x.values().address ?? "";
  const verifyId = `um-int-vt-${x.entry.id}`;
  return (
    <>
      <div class="um-int-group" inert={working(x) || undefined}>
        <Show when={x.again} fallback={f.el()}>
          <Show when={x.again?.auth_state === "locked" && server()}>
            <VaultRow k="server" name={t("settingsInline.git.server")}>
              <code>{server()}</code>
            </VaultRow>
          </Show>
          <Show when={x.again?.account_label}>
            <VaultRow k="account" name={t("settingsInline.harnesses.account")}>
              {x.again?.account_label}
            </VaultRow>
          </Show>
          <Show when={x.again?.auth_state !== "locked"}>{f.el()}</Show>
        </Show>
        <Show when={tokenVault && offered() && x.again?.auth_state !== "locked"}>
          <div class="um-int-f um-secret um-int-vt">
            <span class="um-int-k" id={verifyId}>
              {t("settingsInline.setupKinds.verifyTokenOptional")}{" "}<span class="u-chip">{t("settingsInline.settings.notSaved")}</span>
            </span>
            <SealedSecretField name={t("settingsInline.setupKinds.verifyToken", { name: x.entry.name })} id={`${verifyId}-f`} busy={working(x)} handleRef={(h) => (verify = h)} />
          </div>
        </Show>
        <Show when={offered()} fallback={<Note>{vaultCannot(x.entry.name, word)}</Note>}>
          <VaultRow k="unlocks" name={VAULT_UNLOCKS.k}>
            {VAULT_UNLOCKS.v}
          </VaultRow>
        </Show>
        {f.can()}
      </div>
      <Show when={working(x)}>
        <SettingUp x={x}>
          <Wait label={t("settingsInline.deviceConnections.testing")}>{f.testSays()}</Wait>
        </SettingUp>
      </Show>
    </>
  );
}

// ------------------------------------------------------------------ remote_mcp_oauth: the vendor's own server

/**
 * Whether a hosted server's Read-only is held by Pill alone (`tool_annotations`, the hub's own default): Pill asks the
 * vendor for the same access at every level, and what the vendor's page then asks for, or lets the member choose, is its
 * own. `oauth_scopes` and `both` ask the vendor for less.
 */
export const toolAnnotationsReadOnly = (way: RawWay | undefined): boolean =>
  way?.flow === "remote_mcp_oauth" && (way.remote_mcp_oauth?.read_only_enforcement ?? "tool_annotations") === "tool_annotations";

/** How long a page tried with no fresh press is watched for: opened after all, it takes the member from this one. */
const OPENED_WATCH_MS = 2000;
/** Two presses closer than this are one double press. */
const DOUBLE_PRESS_MS = 500;

/** Two things to undo, as one. */
const both = (a: (() => void) | undefined, b: () => void) => () => (a?.(), b());

/** What a waiting sign-in knows of its catchers: this device's own, and the member's machines by the hub's word. */
interface Catching {
  at: Loopback;
  own?: OwnWord;
  hub?: string;
  slow?: boolean;
  finishing?: boolean;
}

/**
 * How a way's sign-in comes back, by how this screen is connected: a program's own, or a hosted server's through a client
 * the member made. None for a hosted server's any other (one the hub registers, or an address its manifest pins), nor on
 * an older hub for one whose manifest names no address: that hub does not say which it will send.
 */
export function routeOf(way: RawWay, cli: boolean, by: ConnectedBy): ConnectedRoute | null {
  if (cli) return brokered(way) ? null : cliRoute(way, by, REMOTE_MCP_CALLBACK_PATH);
  const spec = way.remote_mcp_oauth;
  if (by.older && !spec?.fallback_redirect_uri) return null;
  return spec?.client_id && !spec.redirect_uri ? connectedRoute(by, spec.fallback_redirect_uri, REMOTE_MCP_CALLBACK_PATH) : null;
}

/**
 * `read`, kept while the hub is not `heard`: what it last gave when it was, or gives now where it never was. `since`: put
 * right by what changed on this device meanwhile.
 */
export function lastHeard<T>(heard: () => boolean, read: () => T, since: (was: T) => T): () => T {
  let last: { was: T } | undefined;
  return () => {
    if (heard() || !last) last = { was: read() };
    return since(last.was);
  };
}

/**
 * The addresses the member's own client may be sent back to on an older hub, for a hosted server whose manifest names
 * none (a plugin of their own): that hub does not say which it will send, so each is to be allowed. Its own callback, on a
 * line straight to it, and the loopback address pasted back. None anywhere else (`routeOf`, or the address pinned).
 */
export function redirectsUnsaid(way: RawWay, cli: boolean, by: ConnectedBy): string[] {
  const spec = way.remote_mcp_oauth;
  if (cli || !by.older || !spec?.client_id || spec.redirect_uri || spec.fallback_redirect_uri) return [];
  const pages = pagesOf(way);
  if (!pages.length || pages.some((u) => readyMade(u, undefined))) return [];
  return [...(by.hub ? [`${by.hub}${REMOTE_MCP_CALLBACK_PATH}`] : []), REMOTE_MCP_PASTE_REDIRECT];
}

/**
 * The redirect address a sheet shows by itself, under the fields (`Redirects`, which says when), for a sign-in that comes
 * back by `route`: `made`, the profile has signed in before; `hasGuide`, its way has steps; `moved`, the address changed as
 * they signed in.
 */
export function redirectShown(way: RawWay, cli: boolean, route: ConnectedRoute | null, at: { made: boolean; hasGuide: boolean; moved: boolean }): string | undefined {
  const pages = pagesOf(way);
  if (route && at.moved) return route.uri;
  // A Desktop client takes any loopback address as it is: Google's page has no field to put one in (`readyMade`).
  if (route) return (cli || pages.length) && !(pages.some((u) => readyMade(u, undefined)) && (cli || !at.made)) ? route.uri : undefined;
  const pinned = cli ? undefined : way.remote_mcp_oauth?.redirect_uri;
  if (!pinned || (at.made && at.hasGuide)) return undefined;
  return way.remote_mcp_oauth?.client_id && pages.length && !pages.some((u) => readyMade(u, pinned)) ? pinned : undefined;
}

/**
 * The loopback port a hosted sign-in or a program's own comes back to, as far as the sheet can tell before it starts:
 * the one its manifest names, else the one an address is pasted back from (`any`: the hub moves it where the vendor's
 * client may be sent to another). None where the hub or the app's own page takes the return, or a port the hub lets no
 * caller name.
 */
export function listenAt(way: RawWay, cli: boolean, by: ConnectedBy): { host: "127.0.0.1" | "localhost"; port: number; any?: boolean } | null {
  const route = routeOf(way, cli, by);
  const pinned = (cli ? undefined : way.remote_mcp_oauth?.redirect_uri) ?? (route?.mode === "paste" && route.uri !== REMOTE_MCP_PASTE_REDIRECT ? route.uri : undefined);
  const to = pinned ?? (route ? (route.mode === "paste" ? route.uri : "") : by.hub ? "" : REMOTE_MCP_PASTE_REDIRECT);
  const m = /^http:\/\/(127\.0\.0\.1|localhost):(\d{4,5})(?:\/|$)/.exec(to);
  if (!m || Number(m[2]) < 1024 || to.endsWith(REMOTE_MCP_CALLBACK_PATH)) return null;
  return { host: m[1] as "127.0.0.1" | "localhost", port: Number(m[2]), ...(pinned ? {} : { any: true }) };
}

/**
 * A hosted MCP server's sign-in, run by the hub itself (Bridge 2): no machine runs anything. The way's own inputs (a
 * region, the member's own OAuth client and its secret, with the links to make one) are asked first; the hub then
 * finds the server's sign-in, and the vendor's page opens. The vendor sends the member back to the hub, which wakes the
 * sheet (`onRemoteMcpCallback`); the sheet also asks every moment. Where the vendor only sends back to a fixed address
 * (`callback_mode: "paste"`), the member pastes it here; elsewhere pasting stays one press away. The secret is read
 * from its sealed field as Continue is pressed, before "working" takes the field off the page (its cleanup empties it),
 * the field is emptied at once, and the one copy goes into the start alone: a try that ends before it sends nothing.
 *
 * A sign-in that could not start, failed, ran out or was stopped says so at once, then takes back the connection and
 * profile it made (`x.takeBack`), so no new profile is left reading as Connected behind it; a profile signed in again
 * is kept, and a new try waits for the take-back first. Why it could not start is said plainly (`remoteStartWords`):
 * the vendor's server down or not reached, its refusal to register Pill, never only "could not start". So is why it
 * could not finish once the vendor sent the member back (`remoteFinishWords`): "The sign-in was not approved" is
 * said only of one they turned down there.
 *
 * `cli`: a program on a machine the hub signs in itself (`oauth_pkce` with a `token_env`: Email's Google and Microsoft
 * ways, Zoho Cliq; Google Analytics and Search Console). The same sign-in, with the program added to the machine first
 * and tested there once the hub has handed it what it signs in with (a short-lived access token, or Google's
 * credentials file). The member's own client is shown the address to allow, but for a Desktop client made ready.
 *
 * A browser opens the vendor's page by itself only while the member's press is fresh, a few seconds, which an install
 * outlasts (`opensUnpressed`). One it may have held back is the member's to open (`opened`): the sheet asks for that
 * press alone, nothing spinning. One that opened after all takes the member from this page, which is watched for a
 * moment, or gives them an address to paste, or comes back. So it is whether or not anything catches the return (`auto`);
 * a page the device opens itself, over the app, waits on no press.
 */
export function RemoteKind(p: { x: Setup; cli?: boolean }): JSX.Element {
  const x = p.x;
  const cli = !!p.cli;
  // A program's own sign-in names the way chosen (Google, Outlook); a hosted server, its vendor.
  const who = cli ? x.who : x.vendor;
  const out = () => t("settingsInline.setupKinds.signRanOut2");
  const lost = () => t("settingsInline.setupKinds.pillCouldNotReachHub");
  /** Under Read-only, where Pill alone holds it. A profile signed in again draws no Can do row, so has nothing for it to qualify. */
  const readOnlyNote: LevelNote | undefined =
    !cli && !x.again && toolAnnotationsReadOnly(x.way) ? { level: "read_only", draw: () => <p class="u-field-h um-int-ro-note">{t("settingsInline.setupKinds.signMayAskWriteAccess")}</p> } : undefined;
  const [started, setStarted] = createSignal<RemoteMcpOauthStarted | null>(null, { ownedWrite: true });
  const [pasting, setPasting] = createSignal(false, { ownedWrite: true });
  const [pasted, setPasted] = createSignal("", { ownedWrite: true });
  const [miss, setMiss] = createSignal("", { ownedWrite: true });
  const [sending, setSending] = createSignal(false, { ownedWrite: true });
  /** `cli`: approved, and the program is being checked on its machine. */
  const [testing, setTesting] = createSignal(false, { ownedWrite: true });
  /** Counts the tries, so one that was stopped never ends the check of the try after it. */
  let tries = 0;
  let field: HTMLElement | undefined;
  let flow: RemoteMcpOauthWait | undefined;
  let unlisten: (() => void) | undefined;
  /** Stops watching for a page that opened with no press; there only while it is watched for. */
  let unwatch: (() => void) | undefined;
  /** When the member last pressed the page open (`pressTime`). */
  let pressed = -Infinity;
  /**
   * Whether the hub catches returns (`feat:oauth_loopback_capture`): without it the sheet is as it was before. Kept, so it
   * is told of only as it changes: read off the hub's status, which is anew at each beat, the foot was drawn again with it,
   * and the button pressed lost its focus.
   */
  const auto = createMemo(() => captureOffered() === true);
  const [catching, setCatching] = createSignal<Catching | null>(null, { ownedWrite: true });
  /**
   * The app can open a sign-in's page itself and take its return by the page's own link (a phone's `oauthLink`); null until
   * it has said whether it can.
   */
  const link = getPlatform().oauthLink;
  const [linked, setLinked] = createSignal<boolean | null>(link ? null : false, { ownedWrite: true });
  const linkSaid: Promise<unknown> = link ? link.ready().then(setLinked, () => setLinked(false)) : Promise.resolve();
  /** That page could not be opened, so the address is this device's loopback now, not the one the member registered. */
  const [moved, setMoved] = createSignal(false, { ownedWrite: true });
  /** The page this app opened so was closed with no return. */
  const [shut, setShut] = createSignal(false, { ownedWrite: true });
  /**
   * How this screen is connected, which the hub picks the address by. While the line is dialled again it is as it last was:
   * the address the member is copying never turns to another for a moment, nor does one sent then.
   */
  const by = lastHeard(hubHeard, (): ConnectedBy => ({ hub: hubCallbackOrigin(), bounce: connectedBounceOrigin(linked() !== false), ...(hubConnectsRedirects() ? {} : { older: true }) }), (was) => (link && linked() === false ? { ...was, bounce: undefined } : was));
  /** The address goes by what the app has not said yet: none is shown, or put in a link, until it has. */
  const held = (): boolean => linked() === null && routeOf(x.way, cli, by())?.mode === "bounce";
  /** Its return is taken, by whichever way it came: only the end of it is waited on. */
  const [landed, setLanded] = createSignal(false, { ownedWrite: true });
  const note = (more: Partial<Catching>) => void setCatching((was) => was && { ...was, ...more });
  const view = (): CaptureView => {
    if (!auto()) return { phase: "off", word: "" };
    if (landed()) return captureStands({ finishing: true });
    const s = started();
    if (!s) return captureStands({ own: "starting" });
    const c = catching();
    if (c) return captureStands({ ...c, port: c.at.port, elsewhere: browsesElsewhere() });
    if (shut()) return captureStands({ own: "cancelled" });
    // Come back to the hub itself or to the app's own page, it is waited on as one listened for; to a fixed address that
    // nothing here can listen on, it is pasted.
    return captureStands({ own: s.callback_mode === "paste" ? "unavailable" : "listening" });
  };
  /** The return came to the app's own page (`oauthBounce.ts`), which leaves nothing to paste. */
  const bounces = () => started()?.callback_mode === "bounce";
  /** "Not working?" has come, and was pressed: the sheet is turned to how the link is pasted instead. */
  const [late, setLate] = createSignal(false, { ownedWrite: true });
  const [turned, setTurned] = createSignal(false, { ownedWrite: true });
  const clock = helpClock(() => setLate(true));
  const helping = () => {
    const { phase } = view();
    return turned() && phase !== "off" && phase !== "finishing" && phase !== "ended";
  };
  /** Back to waiting, with nothing called off. */
  const turnBack = () => {
    setTurned(false);
    setPasted("");
    setMiss("");
  };
  /** The vendor's page was opened by the member: help is offered a while from here. Opened again is what helps a bounce. */
  const pageOpened = () => {
    if (bounces()) (turnBack(), setLate(false));
    clock.again(bounces());
  };
  /** Whether the link is asked for in the sheet itself. */
  const asks = (): boolean => {
    const { phase } = view();
    if (phase === "off") return pasting();
    if (phase === "paste") return !helping();
    // Its return is here, or it is over: there is no link to ask for. One begun is not taken away.
    return phase !== "finishing" && phase !== "ended" && !helping() && !!pasted();
  };
  /** The vendor's page is open, as far as can be told: only then is there something to approve; until it is, opening it is the next step. */
  const [opened, setOpened] = createSignal(false, { ownedWrite: true });
  /** The page has been tried, by the browser or the device: not while a catcher is still starting. */
  const [tried, setTried] = createSignal(false, { ownedWrite: true });
  /** Tried, and not open as far as can be told: the browser may have held it back, so opening it is the member's. */
  const unopened = () => tried() && !opened();
  /** Taken to be open while the device that opens it was still at it: nothing but that says so yet. */
  let guessed = false;
  let catcher: Catcher | undefined;
  let slowly: ReturnType<typeof setTimeout> | undefined;
  let following: ReturnType<typeof setTimeout> | undefined;
  /** This device's last catcher stopped: its port is free once this is done. */
  let freed: Promise<void> = Promise.resolve();
  /**
   * The last take-back of what a try made, still on its way: the stage moves on at once (a hub gone quiet never holds
   * the sheet on "Waiting…"), and the next try waits for it, so it never builds on a connection about to go.
   */
  let back: Promise<void> = Promise.resolve();
  const takeBack = () => void (back = x.takeBack().catch(() => undefined));
  /** A step before the vendor's page opens, null where the hub leaves it unanswered: never waited on for good. */
  const step = <T,>(p: Promise<T>) => within(p, SETUP_CALL_TIMEOUT_MS);
  /** Such a step went unanswered: said, and what it makes if it lands after all is taken back. */
  const unanswered = () => {
    x.to("failed", lost());
    takeBack();
  };
  /** Ends the sign-in waited on, on the hub too, and stops listening for the callback. */
  const drop = () => {
    const f = flow;
    flow = undefined;
    unlisten?.();
    unlisten = undefined;
    unwatch?.();
    clearTimeout(slowly);
    clearTimeout(following);
    clock.stop();
    setTurned(false);
    if (catcher) freed = catcher.stop();
    catcher = undefined;
    f?.cancel();
  };
  onCleanup(drop);
  /** The sign-in waited on failed after its return: said on the failed screen, as one its poll says failed is. */
  const failed = (reason: string, words = remoteFinishWords(reason, who, membersApp(x.way))) => {
    x.to("failed", words === lost() || words === NOT_APPROVED() ? words : x.saidAs(reason, words));
    takeBack();
  };
  /**
   * Hands this device's own catch to the hub, as a pasted address is. Refused, the sign-in is over: a code goes to the
   * vendor once. One finished by another way back meanwhile is no refusal, and the poll says how it ends, in time.
   */
  const handOver = async (w: RemoteMcpOauthWait, address: string) => {
    // It came back, so its page was open, whoever opened it.
    nowOpen();
    note({ finishing: true });
    const said = await w.finish(address, true);
    if (!said || flow !== w) return;
    if (finishedElsewhere({ ok: false, reason: said })) {
      following = setTimeout(() => {
        if (flow !== w) return;
        drop();
        failed("");
      }, FOLLOW_MOST_MS);
      return;
    }
    drop();
    failed(said, said === lost() ? lost() : undefined);
  };
  /** A catcher that is only starting is waited on for so long, each time one starts. */
  const boundStarting = () => {
    note({ slow: false });
    clearTimeout(slowly);
    slowly = setTimeout(() => note({ slow: true }), STARTING_MOST_MS);
  };
  /**
   * What the hub says of the member's machines, on its feed or, `again` each time it is asked, in a poll. A poll says
   * nothing of them once the hub is finishing the sign-in: what was heard before stands, so no link is asked for then.
   */
  const hearHub = (w: RemoteMcpOauthWait, hub: string | undefined, again: boolean) => {
    if (flow !== w || (again && (!hub || catching()?.hub === hub))) return;
    note({ hub, slow: false });
    if (hub === "starting") boundStarting();
    if (hub === "listening" && !browsesElsewhere()) clock.begin();
    // Caught by one of the member's machines: the poll finishes it.
    if (hub === "caught" && !again) w.poke();
  };
  /** Listens on this device, where it can. Where the device opens the vendor's page itself, how that stands; false where it does not. */
  const catchHere = async (w: RemoteMcpOauthWait, at: Loopback, s: RemoteMcpOauthStarted): Promise<OwnWord | false> => {
    const say = (word: OwnWord, query?: string) => {
      if (flow !== w) return;
      note({ own: word });
      if (word === "listening") clock.begin();
      if (word !== "starting" && guessed) {
        guessed = false;
        // It could not after all, and opened nothing: the page goes the way it does where that is known at once.
        if (!pageIsUp(word) && word !== "caught" && word !== "timeout") tryPage(s.authorize_url, () => flow === w);
      }
      // Its page closed under it: there is nothing to wait a minute for.
      if (word === "cancelled") clock.now();
      if (query) void handOver(w, returnedTo(at, query));
      // Its time is the hub's own: asked at once, the sheet goes to where one that ran out does.
      if (word === "timeout") w.poke();
    };
    catcher = catchReturn(getPlatform(), at, s.expires_in_secs * 1000, say, s.authorize_url);
    boundStarting();
    const word = await catcher.started;
    return getPlatform().oauthCaptureOpens === true && pageIsUp(word) && word;
  };
  /** The vendor's page over the app, where its return is the app's own page's link: true, for this app opens it itself. */
  const linkHere = (w: RemoteMcpOauthWait, s: RemoteMcpOauthStarted): boolean => {
    const link = getPlatform().oauthLink;
    if (s.callback_mode !== "bounce" || !linked() || !link) return false;
    setShut(false);
    void link.open(s.authorize_url).then((end) => {
      if (flow !== w) return;
      if (end.status === "caught") return void handOver(w, `${APP_ORIGIN}${OAUTH_BOUNCE_PATH}?${end.query}`);
      if (end.status === "cancelled") return void (setShut(true), clock.now());
      // It could not be opened so: the next try comes back to this device's loopback, and the sheet says that address.
      setLinked(false);
      setMoved(true);
      drop();
      x.to("failed", t("settingsInline.setupKinds.sPageCouldNotOpened", { who }));
      takeBack();
    });
    return true;
  };
  /** The vendor's page once more: over the app, listening afresh, where the device opens it itself. */
  let opening = false;
  const openAgain = async (e?: Event) => {
    // A second press while the first is on its way: one catcher at a time has the port. Or the first's other half.
    if (opening || twice(e)) return;
    pressed = pressTime(e);
    opening = true;
    try {
      await openOnce();
    } finally {
      opening = false;
    }
  };
  const openOnce = async () => {
    const [s, c, w] = [started(), catching(), flow];
    pageOpened();
    if (s && w && linkHere(w, s)) return nowOpen();
    // A device that could not listen is not asked again: its answer would come after the press, which WebKit opens
    // nothing for, and the page would never open. One that listened and lost it is, but once.
    const listens = !!c?.own && (pageIsUp(c.own) || (c.own === "error" && !unopened()));
    if (s && c && w && listens && getPlatform().oauthCaptureOpens === true) {
      const was = catcher;
      catcher = undefined;
      await was?.stop();
      if (flow !== w) return;
      const up = await catchHere(w, c.at, s);
      if (flow !== w) return;
      // The press is behind it by now, as at the start.
      return up ? wasOpened(up) : tryPage(s.authorize_url, () => flow === w);
    }
    if (openOut(s?.authorize_url)) nowOpen();
  };
  const nowOpen = () => {
    guessed = false;
    unwatch?.();
    // What was said of a page to open goes with it: a screen reader never finds that over the wait for an approval.
    if (unopened()) x.say("");
    setOpened(true);
  };
  /** Tried, and open: nothing was asked of the member, so nothing said is let go. `word`: how the device that opens it stands. */
  const wasOpened = (word?: OwnWord) => {
    nowOpen();
    guessed = word === "starting";
    setTried(true);
  };
  /**
   * Tries the vendor's page in the browser with the member's press some way behind. Tried either way: a browser told to
   * allow Pill's pages, or the Android app, opens it with no press. One it may have held back is asked for.
   */
  const tryPage = (url: string, live: () => boolean) => {
    // Read before the page is tried, which uses the press up. The desktop app needs none, whatever its web view is.
    const heldBack = getPlatform().opensOutside?.() !== true && !opensUnpressed();
    if (heldBack) watchOpening(live);
    openOut(url);
    // No longer watched for: it opened at once. (`opened` reads as it was until the next flush.)
    if (!heldBack || !unwatch) return wasOpened();
    setOpened(false);
    setTried(true);
    // Where returns are caught, the line is read out where it stands (`.oac-says`).
    if (!auto()) x.say(asksToOpen());
    requestAnimationFrame(toOpen);
  };
  /** Told before the page is tried: it is open if the member is taken from this one within `OPENED_WATCH_MS`. */
  const watchOpening = (live: () => boolean) => {
    unwatch?.();
    const left = () => {
      if (live()) nowOpen();
      else unwatch?.();
    };
    const hid = () => document.hidden && left();
    const timer = setTimeout(() => unwatch?.(), OPENED_WATCH_MS);
    window.addEventListener("blur", left);
    document.addEventListener("visibilitychange", hid);
    unwatch = () => {
      unwatch = undefined;
      clearTimeout(timer);
      window.removeEventListener("blur", left);
      document.removeEventListener("visibilitychange", hid);
    };
  };
  /**
   * The other half of a double press on the button that opened the page. That button has shrunk to "Finish" by then, or
   * moved from under the pointer, which may be on "Stop waiting": it is no press of its own. Told by when each press was
   * made, not handled, as the sheet's own (`twice` there). With no event, it is made now.
   */
  const twice = (e?: Event) => pressTime(e) - pressed < DOUBLE_PRESS_MS;
  const reopen = (e?: Event) => {
    if (auto()) return void openAgain(e);
    if (twice(e)) return;
    pressed = pressTime(e);
    if (openOut(started()?.authorize_url)) nowOpen();
  };
  /** The primary's press, and Enter's in the address field: the page while it is still to be opened, then the address. */
  const next = (e?: Event) => {
    if (!asks() || unopened()) reopen(e);
    else if (!twice(e)) void paste();
  };
  const openSays = () => (unopened() ? t("settingsInline.setupKinds.open", { who }) : t("settingsInline.captureStatus.openPageAgain"));
  const asksToOpen = () => t("settingsInline.setupKinds.openApprove", { who });
  /** The site it is approved on, across from the wait as under a pasted code (`PasteKind`); "" until its page is open. */
  const approvedAt = () => (opened() ? siteOf(started()?.authorize_url) : "");
  const checks = () => t("settingsInline.setupKinds.checking", { name: x.entry.name, hostName: x.hostName() });
  /** Approved, and its program being tested: said as that, with nothing left to open or paste. */
  const saysCheck = () => {
    setTesting(true);
    x.say(checks());
    // The field and Finish go as the check begins: the focus one of them had is the sheet's, never the page's behind it.
    requestAnimationFrame(() => {
      const at = document.activeElement;
      if (!at || at === document.body) document.querySelector<HTMLElement>(".um-int-sheet")?.focus({ preventScroll: true });
    });
  };
  const go = async () => {
    const mine = ++tries;
    if (!f.check()) return;
    // Said before anything is read or sent: what was typed stays in its fields, and nothing waits in the outbox.
    if (hubOffline() === true) {
      // From a try still waited on (its catch ran out): that one ends here, as "Stop waiting" ends it.
      const waited = !!flow;
      if (waited) drop();
      x.to("failed", lost());
      if (waited) takeBack();
      return;
    }
    // Read now, while the sealed field is on the page: "working" takes it off, and its cleanup empties it. Emptied here
    // at once, so a try that ends before the start leaves nothing to send again; the one copy is let go however it ends.
    let secrets: Record<string, string> | undefined = f.secrets();
    f.clear();
    try {
      drop();
      setStarted(null);
      setPasting(false);
      setPasted("");
      setMiss("");
      setSending(false);
      setTesting(false);
      setCatching(null);
      setShut(false);
      setLanded(false);
      setLate(false);
      setOpened(false);
      setTried(false);
      guessed = false;
      x.to("working");
      const gen = x.gen();
      // Setting up from the press on, a take-back still going included, as the sheet's own run is.
      if (cli) x.settingUp();
      const cleared = await step(back);
      if (!x.live(gen)) return;
      // Still on its way: the next try waits for it again.
      if (!cleared) return void x.to("failed", lost());
      // A program's own sign-in: the program on the chosen machine (found there already, or added), every time, so a
      // profile moved over from a hosted server's sign-in (no machine, no program) is put right by "Sign in again".
      if (cli) {
        const added = await x.install();
        if (!x.live(gen)) return;
        if (added) return void x.to("failed", added);
      }
      const connected = await step(x.connection());
      if (!x.live(gen)) return;
      if (!connected) return unanswered();
      const k = connected.v;
      if ("reason" in k) return void x.to("failed", k.reason);
      if (cli && !x.conn()?.default_node_id && x.host()) {
        const placed = await step(updateConnection({ connection: k.id, default_node: x.host() }));
        if (!x.live(gen)) return;
        if (!placed) return unanswered();
        if (!placed.v.ok) return void x.to("failed", x.words(placed.v.reason, t("settingsInline.setupKinds.couldNotKept", { name: x.entry.name, hostName: x.hostName() })));
      }
      const profiled = await step(x.profile());
      if (!x.live(gen)) return;
      if (!profiled) return unanswered();
      const made = profiled.v;
      if ("reason" in made) {
        x.to("failed", made.reason);
        return takeBack();
      }
      const fields = valuesSent(x, x.values());
      // Tried before the start, which alone gives the `state` to listen for: a port taken here is never asked for, and
      // no client is registered twice for it.
      let redirectPort: number | undefined;
      /** Why this device is not to listen: its port is taken here, or it has no catcher. Never asked of it twice. */
      let without: OwnWord | undefined;
      if (linked() === null) {
        await linkSaid;
        if (!x.live(gen)) return;
      }
      const at = by();
      const wants = auto() ? listenAt(x.way, cli, at) : null;
      if (wants) {
        await freed;
        const found = await portFor(getPlatform(), wants);
        if (!x.live(gen)) return;
        if (found && "port" in found) redirectPort = found.port;
        else without = found ? "port_in_use" : "unavailable";
      }
      // The one copy goes into the start, and is let go here before the hub has answered.
      const startSecrets = secrets ?? {};
      secrets = undefined;
      const sent = remoteMcpOauthStart({ integration: x.entry.id, profile: made.id, provider: x.provider || undefined, fields, secrets: startSecrets, tier: x.level(), origin: at.hub, redirectPort, ...(routeOf(x.way, cli, at) ? { own: { bounce: at.bounce } } : {}) });
      const a = await sent;
      if (!x.live(gen)) return void (a.ok && remoteMcpOauthCancel(a.output.flow_id));
      if (!a.ok) {
        // No reason: the hub was not reached, or did not answer. Nothing is said of the vendor.
        x.to("failed", !a.reason ? lost() : remoteStartWords(a.reason, { who, ownClient: !!x.way.remote_mcp_oauth?.client_id, subdomain: subdomain() }, t("settingsInline.setupKinds.sSignCouldNotStart", { who })));
        return takeBack();
      }
      const s = a.output;
      const loop = auto() && s.callback_mode === "paste" ? loopbackOf(s.authorize_url, s.redirect_uri) : null;
      if (loop) setCatching({ at: loop, own: without });
      setStarted(s);
      setPasting(s.callback_mode === "paste");
      const w: RemoteMcpOauthWait = waitRemoteMcpOauth(s.flow_id, undefined, s.expires_in_secs, (hub) => hearHub(w, hub, true));
      flow = w;
      unlisten = onRemoteMcpCallback(w.poke);
      if (loop) unlisten = both(unlisten, onFlowCapture(s.flow_id, (said) => hearHub(w, said.state, false)));
      // Listening, or known not to be, before the page opens.
      const up = linkHere(w, s) ? "listening" : !!loop && !without && (await catchHere(w, loop, s));
      if (!x.live(gen)) return;
      if (up) wasOpened(up);
      else tryPage(s.authorize_url, () => x.live(gen));
      if (auto()) clock.again();
      const end = await w.done;
      if (flow === w) drop();
      if (!x.live(gen) || end.state === "cancelled") return;
      if (end.state === "expired" || end.state === "failed") {
        if (end.state === "expired") x.to("expired");
        // Their own no needs no Details: the hub's words only say it again.
        else return failed(end.reason, end.away ? lost() : undefined);
        return takeBack();
      }
      // Signed in, by the address pasted or the vendor's own way back: nothing is left to paste while it is finished,
      // and an address refused before it is put right.
      setSending(true);
      setMiss("");
      setLanded(true);
      // Approved there, so it was open, whoever opened it.
      nowOpen();
      if (cli) {
        // The hub handed the machine its token: the program's own test, there.
        if (!auto()) saysCheck();
        const t = await profileTest(x.entry.id, made.id, x.host());
        if (!x.live(gen)) return;
        if (!t.ok) {
          // Its sign-in finished: a check that failed is said as one, as the sheet's own device-code sign-in says it (#45188).
          x.to("failed", x.words(t.reason, checkFailedAfterSignIn(x.entry.name)));
          // Its test did not pass: never a new profile left behind the failure (a profile signed in again is kept).
          return takeBack();
        }
        const account = f.account();
        return void (await x.finish({ lead: "Connected as ", account: account || undefined, profile: made.id, connection: k.id }));
      }
      await x.finish({ lead: "Connected to ", profile: made.id, connection: k.id });
    } finally {
      secrets = undefined;
      if (mine === tries) setTesting(false);
    }
  };
  const toField = () => field?.querySelector("input")?.focus({ preventScroll: true });
  /** The focus the wait left on the sheet, or that was dropped, given to the button that opens the page. */
  const toOpen = () => {
    if (opened()) return;
    const sheet = document.querySelector<HTMLElement>(".um-int-sheet");
    const at = document.activeElement;
    if (sheet && (!at || at === document.body || at === sheet)) sheet.querySelector<HTMLElement>(".u-sheet-f .u-btn.pri:not(:disabled)")?.focus({ preventScroll: true });
  };
  const paste = async () => {
    const url = pasted().trim();
    const wrong = auto() ? linkMiss(url, started()?.redirect_uri) : url ? "" : t("settingsInline.setupKinds.pasteWholeAddressAddressBar");
    if (wrong) {
      setMiss(wrong);
      return void toField();
    }
    if (!flow || sending()) return;
    const gen = x.gen();
    setSending(true);
    setMiss("");
    const said = await flow.finish(url);
    // Taken: on its way until the sign-in ends (a program is tested on its machine first). Or stopped, over or begun
    // again meanwhile: this answer is not the new try's.
    if (!said || !x.live(gen)) return;
    setSending(false);
    // Gone back to waiting meanwhile: the link and what was wrong with it went with the field.
    if (!asks() && !helping()) return;
    setMiss((auto() && linkRefused(said)) || asSentence(pasteMissWords(said, who, membersApp(x.way))));
    // The field was held while the address was out, which drops a caret in it: given back, never taken from a control
    // the member has moved to.
    requestAnimationFrame(() => {
      // The sheet's own box counts as dropped: the sheet takes the focus there as the field is held.
      if (focusAdrift(field)) toField();
    });
  };
  // As PasteKind's: the address is pasted at once, and a phone's keyboard is not raised over the page it leaves for.
  // As it comes to be asked for, never each time how the return stands is said again: an effect never compares. Only once
  // that page is open: there is no address before it.
  let wasAsking = false;
  createEffect(
    () => asks() && opened(),
    (now) => {
      const comes = now && !wasAsking;
      wasAsking = now;
      if (comes && !phone()) requestAnimationFrame(toField);
    },
  );
  // The sheet turned to help, and back: what had the focus went with it. Into the field, but on a phone, whose keyboard
  // would cover the steps; back to "Not working?" where it still stands.
  let wasHelping = false;
  createEffect(helping, (now) => {
    if (now === wasHelping) return;
    wasHelping = now;
    requestAnimationFrame(() => {
      if (now && !phone() && !bounces()) return toField();
      const sheet = document.querySelector(".um-int-setup-sheet");
      const at = document.activeElement;
      // Handed on already, with the stage it moved to.
      if (!now && at && at !== sheet && sheet?.contains(at)) return;
      const to = (!now && sheet?.querySelector<HTMLElement>(".oac-late[data-on] button")) || sheet?.querySelector<HTMLElement>(".u-sheet-x");
      to?.focus({ preventScroll: true });
    });
  });
  /** The steps at the vendor are drawn where the member brings a client of their own, and has not yet signed in with it. */
  const hasGuide = showsInlineSetupGuide(x.entry, x.way);
  const made = wasConnected(x);
  const guided = !made && hasGuide;
  /** The steps, then the address where none of them holds it. */
  const guide = () => (
    <>
      <SetupGuide x={x} redirect={routeOf(x.way, cli, by())?.uri ?? redirect()} held={held()} unsaid={unsaid()} />
      <Show when={!stepsOf(x.entry, x.way).some((s) => s.copy === REDIRECT)}>
        <Redirects />
      </Show>
    </>
  );
  const f = useInputs(x, { guided: hasGuide, guide: guided ? guide : undefined, onEnter: () => void go() });
  /** The vendor's server, as the way's choices fill it in (`{environment.host}`: `mcp.sandbox.paypal.com` for the sandbox). */
  const host = (): string => serverHost(x.entry.runs.host, x.way, x.values());
  /** What the sheet calls the input a company's own subdomain is typed in ("company subdomain"); "" for any other server. */
  const subdomain = (): string => {
    const pinned = pinnedSubdomain(x.entry.runs.host, x.way);
    const d = pinned && x.way.fields?.find((f) => f.name === pinned.input);
    return d ? noun(d.label ?? d.name) : "";
  };
  /**
   * Where the client the member makes must let the vendor send them back: the one address the hub sends, which the
   * manifest pins, or which goes by how this screen is connected (`routeOf`). None where the member makes no client (the
   * hub registers its own, or the vendor hands its one out: Personio, ShipHero): there is nowhere to put it. Nor where the page makes the app with nothing left to register
   * (`readyMade`), or the app is made already with the address pinned on it. One that goes by the screen the member signs
   * in from is shown each time, an app made ready with another's included; so is one that changed as they
   * signed in (`moved`), which their app does not have yet.
   */
  const redirect = (): string | undefined => redirectShown(x.way, cli, routeOf(x.way, cli, by()), { made, hasGuide, moved: moved() });
  const unsaid = (): string[] => redirectsUnsaid(x.way, cli, by());
  const Unsaid = () => (
    <Show when={unsaid().length}>
      <div class="um-int-f" data-k="redirect">
        <span class="um-int-k">{unsaid().length === 1 ? t("settingsInline.setupKinds.redirectUri") : t("settingsInline.setupKinds.redirectUris")}</span>
        {unsaidRows(unsaid, x.say)}
        <Show when={unsaid().length > 1}>
          <p class="u-field-h">{t("settingsInline.setupKinds.allowEachAppsSettings")}</p>
        </Show>
        <Show when={made && hasGuide}>
          <p class="u-field-h">{t("settingsInline.setupKinds.addAppIfNotListed")}</p>
        </Show>
      </div>
    </Show>
  );
  const Redirects = () => (
    <Show when={redirect()} fallback={<Unsaid />}>
      {(uri) => (
        <div class="um-int-f" data-k="redirect">
          <span class="um-int-k">{t("settingsInline.setupKinds.redirectUri")}</span>
          <CopyRow value={uri()} label={t("settingsInline.setupKinds.copyRedirectUri")} say={x.say} held={held()} />
          <Show when={made && hasGuide}>
            <p class="u-field-h">{t("settingsInline.setupKinds.addAppIfNotListed")}</p>
          </Show>
        </div>
      )}
    </Show>
  );
  x.use({
    fail: () => couldNotFinish(who),
    expired: out,
    cancel: drop,
    act: () => {
      if (working(x)) {
        // Nothing to open before the sign-in has started, nor once it is approved.
        if (!started() || testing()) return null;
        if (!auto()) {
          // The one next step: the page, until it is open; then, where the address is asked for, handing it over, with the
          // page one press away under the field. Each part is read by the button alone: the one pressed is renamed in
          // place, never drawn anew, so it keeps the focus.
          const asked = pasting();
          return {
            get label() {
              return asked && opened() ? t("settingsInline.auth.finish") : openSays();
            },
            get icon() {
              return asked && opened() ? undefined : "i-open";
            },
            on: next,
            get busy() {
              return asked && sending();
            },
          };
        }
        // A bounce has nothing to paste: its page once more is the one next step.
        if (helping() && bounces())
          return {
            get label() {
              return openSays();
            },
            icon: "i-open",
            on: (e) => void openAgain(e),
          };
        // While the address is asked for, the page is the one next step until it is open, then handing the address over,
        // with the page one press away under the field. Read by the button alone, as above.
        if (asks())
          return {
            get label() {
              return unopened() ? openSays() : t("settingsInline.auth.finish");
            },
            get icon() {
              return unopened() ? "i-open" : undefined;
            },
            on: next,
            get busy() {
              return sending();
            },
          };
        if (helping())
          return {
            label: t("settingsInline.auth.finish"),
            on: () => void paste(),
            get busy() {
              return sending();
            },
          };
        // Its return is here: there is nothing left to do at the vendor.
        const { phase } = view();
        if (phase === "finishing") return null;
        if (phase === "ended") return { label: t("settingsInline.settings.tryAgain"), on: () => void go() };
        // While one listens and the page is open, nothing has to be pressed here. Held back, it is the one next step.
        return {
          get label() {
            return openSays();
          },
          icon: "i-open",
          get quiet() {
            return !unopened() && (phase === "starting" || phase === "listening");
          },
          on: (e) => void openAgain(e),
        };
      }
      if (x.stage() === "failed" || x.stage() === "expired") return { label: t("settingsInline.settings.tryAgain"), on: () => void go() };
      return { label: auto() ? t("settingsInline.setupKinds.connect", { who }) : t("settingsInline.setupKinds.continue", { who }), icon: "i-open", on: () => void go() };
    },
    // While it waits, it can always be stopped: the sign-in ends on the hub too. It stands in for Cancel then.
    alt: () => {
      if (!working(x)) return null;
      if (helping()) return { label: t("settingsInline.auth.keepWaiting"), on: turnBack };
      return {
        label: t("settingsInline.setupKinds.stopWaiting"),
        on: (e) => {
          if (twice(e)) return;
          drop();
          setSending(false);
          setTesting(false);
          x.to("idle");
          // A create still on its way lands first and goes with the rest (`Setup.takeBack`).
          takeBack();
          x.say(t("settingsInline.setupKinds.stoppedWaiting"));
        },
      };
    },
    replacesCancel: () => working(x),
    over: () => (working(x) && helping() ? { title: bounces() ? openSays() : helpTitle(false), back: turnBack } : null),
  });
  /** Whether a return may still be caught: nothing is asked of the member meanwhile. */
  const waits = () => view().phase === "starting" || view().phase === "listening";
  /** The address pasted by hand, and the vendor's page once more. */
  const address = () => (
    <>
      {/* Enter does what the primary does. */}
      <div
        ref={(el: HTMLElement) => (field = el)}
        onKeyDown={(ev: KeyboardEvent) => {
          if (ev.key !== "Enter" || isImeComposing(ev)) return;
          ev.preventDefault();
          x.pressed(ev);
          next(ev);
        }}
      >
        <Field
          label={auto() ? t("settingsInline.captureStatus.linkLanded") : t("settingsInline.setupKinds.addressWereSent")}
          value={pasted()}
          onInput={(v) => {
            setPasted(v);
            setMiss("");
            // An address came from the page, however it was opened. Cleared again, it stays open.
            if (v.trim()) nowOpen();
          }}
          type="url"
          mono
          placeholder={siteOf(started()?.redirect_uri) ? t("settingsInline.setupKinds.starts", { siteOf: siteOf(started()?.redirect_uri) }) : undefined}
          // Asked for by the hub, the browser is sent where nothing may answer: its error page is no failure.
          // While a return may still be caught, nothing has to be copied.
          hint={waits() ? undefined : started()?.callback_mode === "paste" ? t(auto() ? "settingsInline.setupKinds.afterApprovePageMayNot.yes" : "settingsInline.setupKinds.afterApprovePageMayNot.no") : t("settingsInline.setupKinds.copyAddressBarAfterApprove")}
          error={miss() || undefined}
          disabled={sending()}
        />
      </div>
      <Show when={opened()}>
        <div class="um-int-f">
          <Btn icon="i-open" onClick={reopen}>
            {t("settingsInline.captureStatus.openPageAgain")}
          </Btn>
        </div>
      </Show>
    </>
  );
  return (
    <Show
      when={working(x)}
      fallback={
        <>
          <Show when={!cli}>
            <div class="um-int-f" data-k="whose">
              {/* Where it runs, never who runs it: an integration's name is not always its operator's (Frame.io is Adobe's). */}
              <p class="um-int-say">
                <Within
                  words={host() ? t("settingsInline.setupKinds.runsOutsideAt", { host: asPart(host()) }) : subdomain() ? t("settingsInline.setupKinds.runsOutsideCompany") : t("settingsInline.setupKinds.runsOutside")}
                  draw={(v) => <code>{v}</code>}
                />
              </p>
            </div>
          </Show>
          {/* The steps are among the fields (`useInputs`), each with what it asks for. With no steps drawn (Email's fields
              say "shown below" in their own note; an app made already), the address follows the fields. */}
          {f.el()}
          <Show when={!guided}>
            <Redirects />
          </Show>
          <div class="um-int-can-wrap">
            {f.can(readOnlyNote)}
          </div>
        </>
      }
    >
      {/* Until the vendor's page is open (a take-back still going, the start on its way) there is nothing to approve. */}
      <Show when={!auto()}>
        <SettingUp x={x}>
          <Show when={!started() || testing() || opened()} fallback={<p class="um-int-say um-int-now">{asksToOpen()}</p>}>
            <Show
              when={testing()}
              fallback={
                <div class="um-int-paste-now">
                  <Wait>{started() ? t("settingsInline.setupKinds.waitingApprove2", { who }) : t("settingsInline.setupKinds.waiting2", { who })}</Wait>
                  <Show when={approvedAt()}>{(at) => <span class="um-int-paste-at">{at()}</span>}</Show>
                </div>
              }
            >
              <Wait label={t("settingsInline.updates.checking")}>{checks()}</Wait>
            </Show>
          </Show>
        </SettingUp>
      </Show>
      <Show when={auto() && helping()}>
        <PasteHelp
          bounce={bounces()}
          site={siteOf(started()?.redirect_uri)}
          value={pasted()}
          onInput={(v) => {
            setPasted(v);
            setMiss("");
            // As in the sheet's own field: a link came from the page.
            if (v.trim()) nowOpen();
          }}
          error={miss()}
          busy={sending()}
          onOpen={(e) => void openAgain(e)}
          openLabel={openSays()}
          onFinish={(e) => {
            x.pressed(e);
            void paste();
          }}
          field={(el) => (field = el)}
        />
      </Show>
      <Show when={auto() && !helping()}>
        <SettingUp x={x}>
          <div class="oac" data-k="paste">
            <div class="oac-wait">
              {/* One place is read out as it changes: the wait's line and what stands in its way, together. */}
              <div class="oac-says" role="status">
                <Show when={view().phase !== "idle" && view().phase !== "ended"}>
                  <Show when={!unopened() || view().phase === "finishing"} fallback={<p class="um-int-say um-int-now">{asksToOpen()}</p>}>
                    <Wait quiet>{view().phase === "finishing" ? t("settingsInline.setupKinds.connecting", { who }) : opened() ? t("settingsInline.oauthCapture.waitingSign") : t("settingsInline.setupKinds.waiting3", { who })}</Wait>
                  </Show>
                </Show>
                <Show when={chipOf(view())}>{(word) => <Chip>{word()}</Chip>}</Show>
              </div>
              {/* One place at the line's end: the site, until "Not working?" comes where it stood. */}
              <Show when={offersHelp(view())}>
                <div class="oac-end">
                  <Show when={waits() && !late() && approvedAt()}>{(at) => <span class="um-int-paste-at">{at()}</span>}</Show>
                  <NotWorking shown={late() && !asks()} onClick={() => setTurned(true)} />
                </div>
              </Show>
            </div>
            <Show when={asks()}>{address()}</Show>
          </div>
        </SettingUp>
      </Show>
      <Show when={started() && !testing() && !auto()}>
        <Show
          when={pasting()}
          fallback={
            <div class="um-int-f" data-k="paste">
              <WayLine
                words={t("settingsInline.setupKinds.pasteAddressInstead")}
                onPick={() => {
                  setPasting(true);
                  // Asked for by the member, whose field it is even before the page is open.
                  if (!opened() && !phone()) requestAnimationFrame(toField);
                }}
              />
            </div>
          }
        >
          <div class="um-int-group" data-k="paste">{address()}</div>
        </Show>
      </Show>
    </Show>
  );
}

// ------------------------------------------------------------------ browser_session: a window on the machine

/**
 * A companion's connection a sheet added for its sign-in, taken back as the sheet is called off (`addedHere`): removed
 * where one was added, nothing done otherwise. Never throws; a refusal is left (the member can disconnect it).
 */
export async function takeBackAdded(id: string | undefined, remove: (connection: string) => Promise<{ ok: boolean }>): Promise<boolean> {
  if (!id) return false;
  try {
    return (await remove(id)).ok;
  } catch {
    return false;
  }
}

function BrowserKind(p: { x: Setup }): JSX.Element {
  const x = p.x;
  const rows = integrationRows();
  const need = x.way.requires_integrations?.[0];
  const tool = need ? entryOf(x.catalog(), need) : undefined;
  const has = () => !tool || !!connectionOf(rows.connections(), tool.id);
  const asked = !x.again && !has(); // the row stays once it is added here, as the answer to the press
  const [adding, setAdding] = createSignal(false, { ownedWrite: true });
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  /**
   * The companion's connection this sheet added for the sign-in (Uber's Web Browser), never one there before: taken
   * back with the rest when the sheet is called off before it is done, so a cancelled Connect leaves nothing behind.
   * Its program stays installed (nothing reads as connected for it).
   */
  let addedHere: string | undefined;
  // The program says only that it ended, or nothing plain: a window closed, turned down or never opened, or a machine
  // or network gone, all read alike here, so none of them is named.
  const failSays = () => couldNotFinish(x.who);
  // Ruling 5: the window opens on a machine with a screen, in front of the member. A phone is never that machine.
  const away = () => phone();
  const add = async () => {
    if (!tool) return;
    const gen = x.gen();
    // One machine from the press to its end: the tool is installed, connected and spoken of there, and Runs on holds it.
    const [at, hostName] = [x.stay(), x.hostName()];
    setAdding(true);
    setWhy("");
    x.say(t("settingsInline.setupKinds.adding2", { name: tool.name }));
    const a = await x.whileInstalling(tool.name, () => install(tool.id, at));
    const made = a.ok ? await connect({ integration_id: tool.id, default_node: at }) : undefined;
    const k = made ?? a;
    // Made by this press (none was there as it began): this sheet's to take back if it is called off.
    if (made?.ok && asked) addedHere = made.output.id;
    if (!x.live(gen)) return;
    setAdding(false);
    // The install's failure is the tool's own (npm's reason); a refused connect is the hub's.
    if (!k.ok) return void setWhy((a.ok ? x.words : x.toolWords)(k.reason, t("settingsInline.setupKinds.couldNotAdded", { name: tool.name, hostName })));
    x.say(t("settingsInline.setupKinds.added", { name: tool.name, hostName }));
  };
  const open = () => {
    if (away() || !f.check()) return;
    // A live sign-in (§15.3): the window may take minutes, more than a one-shot step waits, and closing the sheet ends it.
    void x.run({ step: "login", stream: true, fail: failSays });
  };
  const f = useInputs(x, { secrets: false, onEnter: open });
  x.use({
    fail: failSays,
    // Only Pill's own time limit ends here, never the vendor.
    expired: () => t("settingsInline.setupKinds.signRanOut"),
    kept: () => t("settingsInline.setupKinds.sessionKeptThereEncryptedKey"),
    last: () => (away() && x.host() ? <Note>{t("settingsInline.setupKinds.openPillSign", { hostName: x.hostName(), who: x.who })}</Note> : null),
    // Not over a sign-in or an add begun before the window was narrowed to a phone's width: closing calls that off.
    onlyCloses: () => away() && !working(x) && !adding(),
    holdsHost: adding,
    // Called off before it was done: the companion added for it goes first, then what the sheet made for itself.
    cancel: () => takeBackAdded(addedHere, disconnect),
    act: () => (working(x) || adding() || away() ? null : !has() && tool ? { label: t("settingsInline.deviceConnections.add", { name: tool.name }), on: () => void add() } : { label: t("settingsInline.setupKinds.openSignWindow"), icon: "i-open", on: open }),
  });
  return (
    <Show when={!working(x)} fallback={<SettingUp x={x}><Wait>{x.here() ? t("settingsInline.setupKinds.waitingFinishBrowserWindow") : t("settingsInline.setupKinds.waitingSign", { hostName: x.hostName() })}</Wait></SettingUp>}>
      <Show when={!away() && asked && tool}>
        {(one) => (
          <LRows label={t("settingsInline.setupKinds.whatNeedsFirst")}>
            <LRow name={one().name} line={t("settingsInline.setupKinds.opensWindowKeepsSession")} value={has() ? t("settingsInline.nodeSpotlightModel.added") : adding() && !x.installSlow() ? <Spin label={t("settingsInline.desktopIntegrationSection.adding")} /> : undefined} fault={!!why()} />
          </LRows>
        )}
      </Show>
      <Show when={why()}>
        <FaultNote text={why()} details={x.detailsOf(why())} />
      </Show>
      {f.el()}
      {/* A phone starts no sign-in: nothing to add first (above), no window to promise, and no level to choose for one. */}
      <Show when={!away()}>
        {/* The companion on its way: what the window will do waits until there is one to open. */}
        <SettingUp x={x} name={tool?.name} own>
          <p class="um-int-say">{x.here() ? t("settingsInline.setupKinds.browserWindowOpensHereSign") : t("settingsInline.setupKinds.browserWindowOpensSScreen", { hostName: x.hostName() })}</p>
        </SettingUp>
        {f.can()}
      </Show>
    </Show>
  );
}

// ------------------------------------------------------------------ qr_code: a phone scans the machine's code

/** A QR drawn in text (half blocks, as a terminal prints it) read back into modules. Dark is the ink. */
export function artMatrix(art: string): boolean[][] {
  const lines = art.split("\n").filter((l) => /[▀-▟█]/.test(l));
  const rows: boolean[][] = [];
  for (const line of lines) {
    const top: boolean[] = [];
    const bottom: boolean[] = [];
    for (const ch of line) {
      top.push(ch === "█" || ch === "▀");
      bottom.push(ch === "█" || ch === "▄");
    }
    rows.push(top, bottom);
  }
  // A code printed for a dark terminal draws its light modules: its quiet edge is then all "ink", and is turned over.
  const edge = rows[0] ?? [];
  const inverted = edge.length > 0 && edge.filter(Boolean).length > edge.length * 0.8;
  return inverted ? rows.map((r) => r.map((m) => !m)) : rows;
}

/** The SVG of a QR read from text: one path of dark modules on the light plate. Only numbers go into it. */
export function artSvg(art: string, label: string): string {
  const m = artMatrix(art);
  const w = Math.max(0, ...m.map((r) => r.length));
  let d = "";
  m.forEach((row, y) => row.forEach((on, x) => on && (d += `M${x} ${y}h1v1h-1z`)));
  const safe = label.replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="-2 -2 ${w + 4} ${m.length + 4}" shape-rendering="crispEdges" role="img" aria-label="${safe}"><rect x="-2" y="-2" width="${w + 4}" height="${m.length + 4}" fill="#F4F4F1"/><path d="${d}" fill="#121311"/></svg>`;
}

/**
 * How wide a QR of `modules` across (its quiet zone too) is drawn: a whole number of pixels a module, at least 3 and
 * about 200px in all, so each module's edge falls on a pixel at 1x (crisp, for a phone's camera). A sheet narrower than
 * that scales it down (`.um-int-qr`).
 */
export const qrSide = (modules: number): number => (modules > 0 ? modules * Math.max(3, Math.ceil(200 / modules)) : 216);

/** The QR's plate: ink on paper in both modes, so a camera reads it. A new one replaces the old in place. */
export function QrPlate(props: { qr: string; label: string }): JSX.Element {
  // Built once for each QR the machine draws, read twice below (its drawing, its size): never encoded twice.
  const svg = createMemo(() => (/[▀-▟█]/.test(props.qr) ? artSvg(props.qr, props.label) : qrSvg(props.qr, { label: props.label })));
  /** Its modules across, read off the drawing's own box. */
  const modules = () => Number(/viewBox="[-\d.]+ [-\d.]+ ([\d.]+)/.exec(svg())?.[1] ?? 0);
  return <div class="um-int-qr" style={{ "--um-int-qr-side": `${qrSide(modules())}px` }} innerHTML={svg()} />;
}

/**
 * A QR's stage: the plate (or its place, until the first QR comes) over the words that go with it, one size from the
 * press to the code. While the tool is being put on the machine there is no code yet and nothing is said of one: its
 * words are laid out unseen, so the room they take is their own at any width, and a slow setup is drawn over it all.
 */
function QrStage(p: { x: Setup; plate: JSX.Element; words: () => JSX.Element }): JSX.Element {
  const unseen = () => (
    <div class="um-int-qr-unseen" aria-hidden="true">
      {p.words()}
    </div>
  );
  return (
    <div class="um-int-qr-stage">
      <SettingUp
        x={p.x}
        quiet={
          <>
            <div class="um-int-qr-loading">
              <Spin label={t("settingsInline.harnesses.settingUp")} />
              <span>{t("settingsInline.setupKinds.settingUp")}</span>
            </div>
            {unseen()}
          </>
        }
      >
        {p.plate}
        {p.words()}
      </SettingUp>
      <Show when={p.x.installSlow()}>
        <span class="um-int-qr-place" aria-hidden="true" />
        {unseen()}
      </Show>
    </div>
  );
}

function QrKind(p: { x: Setup }): JSX.Element {
  // Telegram's is the machine's own sign-in, not a program's: it asks for more than a scan.
  if (p.x.way.telegram_auth) return <TelegramKind x={p.x} />;
  const x = p.x;
  const app = x.entry.name;
  const dead = () => t("settingsInline.setupKinds.codeStoppedRefreshing");
  const [found, setFound] = createSignal<Found>({}, { ownedWrite: true });
  /** "Stop waiting" pressed, and no new try since: said plainly over the primary. */
  const [stopped, setStopped] = createSignal(false, { ownedWrite: true });
  const waits = useStoppable(x, () => !!found().qr, () => {
    setFound({});
    setStopped(true);
  });
  /** The QR as it stands: drawn only while its step waits for the phone, never once it stopped, ran out or failed. */
  const live = () => (working(x) ? found().qr : undefined);
  const show = () => {
    setStopped(false);
    setFound({});
    void x.run({
      step: "login",
      stream: true,
      phase: (p) => p === "login" && waits.begin(),
      // Live (§15.3): each QR the machine draws replaces the last in place while the step waits for the phone.
      found: (f) => {
        const was = found();
        setFound(f);
        if (f.qr && (f.qr !== was.qr || f.qrSeq !== was.qrSeq)) x.say(t("settingsInline.setupKinds.newCode"));
      },
      fail: () => t("settingsInline.setupKinds.didNotFinishLinking", { app }),
    });
  };
  /** What to do with it, said once under the plate: a phone cannot scan its own screen (Ruling 6). */
  const scan = () => (phone() ? t("settingsInline.setupKinds.openAnotherScreenScan", { app }) : t("settingsInline.setupKinds.scanPhone", { app }));
  /** Where the code goes on the phone, where the manifest names a fixed place for it (`auth.scan_hint`). No line else. */
  const where = (x.way.scan_hint ?? "").trim();
  const waiting = () => (
    <>
      <Spin label={t("settingsInline.places.waiting")} />
      <span>{t("settingsInline.setupKinds.waitingScan")}</span>
    </>
  );
  x.use({
    fail: () => t("settingsInline.setupKinds.didNotFinishLinking", { app }),
    expired: dead,
    act: () => (working(x) ? null : x.stage() === "expired" ? { label: t("settingsInline.setupKinds.showNewCode"), on: show } : { label: t("settingsInline.setupKinds.showQrCode"), on: show }),
    // While it waits, it can always be stopped: the sign-in ends on the machine too. It stands in for Cancel then.
    alt: () => (working(x) ? waits.stop : null),
    replacesCancel: () => working(x),
    // Desktop and iPad: what it waits on sits at the foot's start, across from Stop waiting. A phone says it under the copy.
    status: () => (working(x) && !!live() && !phone() ? <span class="um-int-foot-status">{waiting()}</span> : null),
  });
  return (
    <>
      <Show
        when={working(x)}
        fallback={
          <>
            <Show when={stopped()}>
              {/* Said once, by Stop waiting's own announcement (`useStoppable`): shown here, never read twice. */}
              <div class="um-int-status">
                <svg aria-hidden="true" class="u-ic">
                  <use href="#i-pause" />
                </svg>
                <span>{t("settingsInline.setupKinds.stoppedWaiting2")}</span>
              </div>
            </Show>
            <p class="um-int-say">{phone() ? t("settingsInline.setupKinds.openAnotherScreenScanQr", { app }) : t("settingsInline.setupKinds.scanQrCodePhoneLink", { app })}</p>
            {x.Can()}
          </>
        }
      >
        {/* One centred column: the plate (or its place, the same size, until the first QR comes), then what to do. */}
        <QrStage
          x={x}
          plate={
            <Show
              when={live()}
              fallback={
                <div class="um-int-qr-loading">
                  <Spin label={t("settingsInline.places.waiting")} />
                  <span>{t("settingsInline.setupKinds.generatingQrCode")}</span>
                </div>
              }
            >
              {(q) => <QrPlate qr={q()} label={t("settingsInline.setupKinds.qrCodeLink", { app })} />}
            </Show>
          }
          words={() => (
            <>
              <div class="um-int-qr-copy">
                <p class="um-int-qr-lead">{scan()}</p>
                <Show when={where}>
                  <p class="um-int-qr-sub">{where}</p>
                </Show>
              </div>
              {/* A phone's: its place is kept until there is a QR to wait on. */}
              <Show when={phone()}>
                <p class={live() ? "um-int-qr-wait" : "um-int-qr-wait um-int-qr-later"}>{waiting()}</p>
              </Show>
            </>
          )}
        />
      </Show>
      <Show when={waits.long()}>
        <Note>{t("settingsInline.setupKinds.hasNotHandedCodeOver", { hostName: cap(x.hostName()), hostName2: x.hostName() })}</Note>
      </Show>
    </>
  );
}

// ------------------------------------------------------------------ Telegram: a QR, or a phone number and code

/** What stops a phone number before it is sent, as the hub checks it (`owner_step_input_check`); "" when it is fine. */
export function phoneMiss(v: string): string {
  const said = v.trim();
  if (!said) return t("settingsInline.setupKinds.typePhoneNumber");
  const digits = said.replace(/\D/g, "").length;
  return /^\+?[\d ().-]+$/.test(said) && digits >= 5 && digits <= 20 ? "" : t("settingsInline.setupKinds.typeNumberCountryCode");
}

/** What stops an answer to a prompt before it is sent; "" when it is fine. */
export const promptMiss = (kind: StepPrompt["kind"], v: string): string => (kind === "phone" ? phoneMiss(v) : /[\r\n]/.test(v.trim()) ? t("settingsInline.setupKinds.moreThanOneLine") : v.trim() ? "" : kind === "code" ? t("settingsInline.setupKinds.typeCode") : t("settingsInline.setupKinds.typePassword"));

/** What is said over a password: why it is asked for, and the account's own hint, which stays there when one is wrong. */
export const passwordSays = (hint: string | undefined): string => (hint ? t("settingsInline.setupKinds.twoStepVerificationHint", { hint }) : t("settingsInline.setupKinds.twoStepVerificationAccount"));

/** Where Telegram's own scanner is, on the phone: one step after another. */
const SCANNER = () => [t("settingsInline.settings.settings"), t("settingsInline.devices.devices2"), t("settingsInline.setupKinds.linkDesktopDevice")];

/** What to do on the phone, then where: the same two lines before the QR is drawn and under it. */
function ScanWith(p: { lead: string }): JSX.Element {
  return (
    <div class="um-int-tg-how">
      <p class="um-int-qr-lead">{p.lead}</p>
      <p class="um-int-tg-path">
        <For each={SCANNER()}>
          {(step, i) => (
            <span>
              <Show when={i() > 0}>
                <span class="u-sr">, </span>
                <Ic i="i-chev" class="u-ic" />
              </Show>
              {step}
            </span>
          )}
        </For>
      </p>
    </div>
  );
}

/**
 * Telegram's own sign-in (`auth.telegram_auth`): the machine signs in itself, and this sheet shows its QR or asks for
 * the phone number, the code Telegram sent and the account's cloud password, each as the machine asks for it. What is
 * typed is handed over once and let go. A phone starts on its number, since it cannot scan its own screen. QR or phone is
 * the sheet's one switch: the other way in is a quiet line under it. What it waits on is said where something already
 * stands (the foot; on a phone, the line under the field), so nothing moves as an answer is sent and comes back.
 */
function TelegramKind(p: { x: Setup }): JSX.Element {
  const x = p.x;
  const app = x.entry.name;
  const offered = x.way.telegram_auth?.modes ?? [];
  const modes = (["qr", "phone"] as const).filter((m) => offered.includes(m));
  const [mode, setMode] = createSignal<TelegramMode>(modes.includes("phone") && (phone() || !modes.includes("qr")) ? "phone" : "qr", { ownedWrite: true });
  const [found, setFound] = createSignal<Found>({}, { ownedWrite: true });
  const [stopped, setStopped] = createSignal(false, { ownedWrite: true });
  /** Signed in: the machine now reads the member's own profile, to prove it. */
  const [checking, setChecking] = createSignal(false, { ownedWrite: true });
  const [number, setNumber] = createSignal("", { ownedWrite: true });
  /** The code being typed: let go as soon as its prompt is over. The password is never here: it lives in its sealed field. */
  const [typed, setTyped] = createSignal("", { ownedWrite: true });
  const [miss, setMiss] = createSignal("", { ownedWrite: true });
  /** The prompt answered last, by its number: its field waits until the machine says what came of it. */
  const [sent, setSent] = createSignal(0, { ownedWrite: true });
  /** The prompt whose own error no longer stands: something was typed since. */
  const [edited, setEdited] = createSignal(0, { ownedWrite: true });
  let field: HTMLInputElement | HTMLTextAreaElement | undefined;
  let sealed: SealedSecretFieldHandle | undefined;

  /** Why nobody can sign in on the machine chosen (an older Pill there, or a build with no Telegram app); "" where they can. */
  const without = createMemo(() => (working(x) ? "" : telegramLack(x.host())));
  /** What is said there: the machine, then what it needs and, where there is one, the other way in. */
  const lacks = () => {
    const w = other();
    const pasted = w ? noun(w.name ?? "") : "";
    return without() === "update"
      ? { lead: t("settingsInline.setupKinds.updatePill", { hostName: x.hostName() }), sub: t("settingsInline.setupKinds.qrCodePhoneSignNeed", { v: pasted ? t("settingsInline.setupKinds.worksNow", { pasted: cap(withAn(pasted)) }) : "" }) }
      : { lead: t("settingsInline.setupKinds.notAvailable", { hostName: x.hostName() }), sub: t("settingsInline.setupKinds.pillThereWasBuiltWithout", { app, v: pasted ? t("settingsInline.setupKinds.use3", { pasted: withAn(pasted) }) : "" }) };
  };
  /** A way in that needs none, where the member may change to it. */
  const other = () => x.open().find((w) => w.id !== x.provider && !w.telegram_auth);

  const prompt = () => (working(x) && !checking() ? found().prompt : undefined);
  const live = () => (working(x) && !checking() ? found().qr : undefined);
  const busy = () => !!prompt() && sent() === prompt()!.seq;
  /** When the QR on show came: Telegram ends each after a short while, and the machine draws the next. */
  const [born, setBorn] = createSignal(0, { ownedWrite: true });
  const left = () => {
    const secs = found().expiresIn ?? 0;
    return Math.min(secs, Math.max(0, Math.ceil((born() + secs * 1000 - x.now()) / 1000)));
  };
  // A number handed over is still a wait: Telegram sends its code only then, and its prompt stands until the next one.
  const waits = useStoppable(x, () => !!found().qr || (!!found().prompt && !(busy() && prompt()?.kind === "phone")) || checking(), () => {
    setFound({});
    setTyped("");
    setStopped(true);
  });
  /** The field on show takes the focus, once it is drawn. */
  const focus = () => requestAnimationFrame(() => requestAnimationFrame(() => (asked() === "password" ? sealed?.focus() : field?.isConnected && field.focus({ preventScroll: true }))));

  const send = async (q: StepPrompt, value: string) => {
    setMiss("");
    setSent(q.seq);
    const why = await x.answer(q.kind, value);
    if (!why) {
      if (q.kind === "password") sealed?.clear(false);
      return;
    }
    // Not taken: the same prompt still waits, with what was typed.
    if (prompt()?.seq !== q.seq) return;
    setSent(0);
    setMiss(why);
    focus();
  };
  const submit = () => {
    const q = prompt();
    if (!q || busy()) return;
    const value = q.kind === "phone" ? number() : q.kind === "code" ? typed() : (sealed?.read() ?? "");
    const no = promptMiss(q.kind, value);
    if (no) {
      setMiss(no);
      focus();
      return;
    }
    // A number put right: its code is waited for from here, however long the one before it took.
    if (q.kind === "phone") waits.begin();
    void send(q, value);
  };
  const says: Readonly<Record<StepPrompt["kind"], string>> = { get phone() { return t("settingsInline.setupKinds.enterPhoneNumber"); }, get code() { return t("settingsInline.setupKinds.enterCode"); }, get password() { return t("settingsInline.setupKinds.enterCloudPassword"); } };

  const start = (how: TelegramMode = mode()) => {
    if (without()) return;
    if (how === "phone" && phoneMiss(number())) {
      setMiss(phoneMiss(number()));
      field?.focus({ preventScroll: true });
      return;
    }
    setMiss("");
    setStopped(false);
    setFound({});
    setTyped("");
    setSent(0);
    setChecking(false);
    // The number is typed before the machine asks for it: handed over as it first does.
    let first = how === "phone";
    void x.run({
      step: "login",
      stream: true,
      mode: how,
      fields: () => ({}),
      // The wait for a code is counted from the sign-in's own start, never from the install before it.
      phase: (at) => (at === "login" ? waits.begin() : at === "test" && setChecking(true)),
      // A new profile goes back when its check fails, and its session is left in Telegram; one signed in again keeps it.
      untested: x.again ? undefined : () => t("settingsInline.setupKinds.stillListsSignEndOpen", { app }),
      found: (next) => {
        const was = found();
        setFound(next);
        const fresh = !!next.qr && (next.qr !== was.qr || next.qrSeq !== was.qrSeq);
        if (fresh || next.expiresIn !== was.expiresIn) setBorn(Date.now());
        if (fresh) x.say(t("settingsInline.setupKinds.newCode"));
        const q = next.prompt;
        if (!q || q.seq === was.prompt?.seq) return;
        if (q.kind === "phone" && first) {
          first = false;
          void send(q, number());
          return;
        }
        setTyped("");
        setMiss("");
        x.say(q.error ?? says[q.kind]);
        focus();
      },
      fail,
    });
  };
  /** The other way to sign in: a sign-in under way ends on the machine first; a QR then comes at once. */
  const swap = (to: TelegramMode) => {
    const was = x.stage();
    setMode(to);
    setMiss("");
    setStopped(false);
    if (was !== "idle") x.to("idle");
    if (was !== "working") return;
    waits.over();
    x.fall();
    setFound({});
    setTyped("");
    if (to === "qr") start(to);
  };
  // Over, however it ended: nothing typed for it stays on the sheet.
  createEffect(
    () => x.stage() !== "working",
    (over) => {
      if (!over) return;
      setTyped("");
      setChecking(false);
    },
  );

  const fail = () => t("settingsInline.setupKinds.didNotFinishSigning", { app });
  x.use({
    fail,
    expired: () => (mode() === "qr" ? t("settingsInline.setupKinds.codeStoppedRefreshing") : t("settingsInline.setupKinds.signRanOutTime")),
    act: () => {
      // Nothing to sign in with there: the other way in is the one thing to do.
      if (without()) return other() ? { label: useWay(other()!), on: () => x.pick(other()!.id!) } : null;
      const q = prompt();
      // A number on its way to Telegram leaves nothing to press: Stop waiting stands alone, as beside a QR. One refused
      // is asked for again, and Send code comes back with it.
      if (q?.kind === "phone" && busy()) return null;
      if (q) return { label: q.kind === "phone" ? t("settingsInline.setupKinds.sendCode") : t("settingsInline.places.continue"), on: submit, disabled: busy() };
      if (working(x)) return null;
      return mode() === "phone" ? { label: t("settingsInline.setupKinds.sendCode"), on: () => start() } : { label: x.stage() === "expired" ? t("settingsInline.setupKinds.showNewCode") : t("settingsInline.setupKinds.showQrCode"), on: () => start() };
    },
    // While it waits, it can always be stopped: the sign-in ends on the machine too. It stands in for Cancel then.
    alt: () => (working(x) ? waits.stop : null),
    replacesCancel: () => working(x),
    // The foot's start: what it waits on, else the other way in. A phone's foot is its buttons alone: both are in its body.
    status: () => (phone() ? null : waitsOn() ? <span class="um-int-foot-status">{waiting()}</span> : otherLine()),
  });
  /** The other way in, before it waits; never where it is the primary already. */
  const otherLine = () => {
    const w = working(x) || without() ? undefined : other();
    return w ? <WayLine words={t("settingsInline.setupKinds.instead", { useWay: useWay(w) })} onPick={() => x.pick(w.id!)} /> : null;
  };

  /** What it waits on now, in a word or two; "" while it waits on the member's typing. */
  const waitsOn = () => (!working(x) || checking() ? "" : x.installing() ? (mode() === "phone" && !x.installSlow() ? t("settingsInline.harnesses.settingUp") : "") : live() ? t("settingsInline.setupKinds.waitingScan2") : busy() && asked() !== "phone" ? t("settingsInline.updates.checking") : numberShown() && (!prompt() || busy()) ? t("settingsInline.setupKinds.askingCode") : "");
  const waiting = () => (
    <>
      <Spin label={t("settingsInline.places.waiting")} />
      <span>{`${waitsOn()}…`}</span>
    </>
  );
  /** What stands under the field, a sentence: this sheet's own check, else what Telegram said of the last answer. */
  const wrong = () => {
    const q = prompt();
    return asSentence(miss() || (q && edited() !== q.seq && !busy() ? (q.error ?? "") : ""));
  };
  /** The one thing asked for now. Enter does what the primary does. */
  function Ask(o: { label: string; value: string; onInput: (v: string) => void; error: string; hint?: string; placeholder?: string; type?: "tel"; inputmode?: string; autocomplete: string }): JSX.Element {
    return (
      <Field
        label={o.label}
        value={o.value}
        hint={phone() && waitsOn() ? `${waitsOn()}…` : o.hint}
        error={o.error || undefined}
        placeholder={o.placeholder}
        type={o.type ?? "text"}
        disabled={working(x) && (!prompt() || busy())}
        required
        ref={(el) => {
          field = el;
          el.setAttribute("autocomplete", o.autocomplete);
          if (o.inputmode) el.setAttribute("inputmode", o.inputmode);
          el.addEventListener("keydown", (ev) => {
            const k = ev as KeyboardEvent;
            if (k.key !== "Enter" || isImeComposing(k)) return;
            k.preventDefault();
            x.pressed(k);
            if (prompt()) submit();
            else if (!working(x)) start();
          });
        }}
        onInput={(v) => {
          o.onInput(v);
          setMiss("");
          setEdited(prompt()?.seq ?? 0);
        }}
      />
    );
  }
  const asked = () => prompt()?.kind;
  /** The number, until Telegram takes it: before the sign-in, and while the machine is on its way to asking for it. */
  const numberShown = () => mode() === "phone" && !without() && (!working(x) || (!checking() && (!asked() || asked() === "phone")));

  return (
    <div class="um-int-group um-int-tg">
      <Show when={without()}>
        <div class="um-int-tg-none">
          <p class="um-int-qr-lead">{lacks().lead}</p>
          <p class="um-int-tg-sub">{lacks().sub}</p>
        </div>
      </Show>
      <Show when={stopped() && !working(x) && !without()}>
        {/* Said once, by Stop waiting's own announcement (`useStoppable`): shown here, never read twice. */}
        <div class="um-int-status">
          <svg aria-hidden="true" class="u-ic">
            <use href="#i-pause" />
          </svg>
          <span>{t("settingsInline.setupKinds.stoppedWaiting2")}</span>
        </div>
      </Show>
      <Show when={modes.length > 1 && !without() && !checking() && asked() !== "password"}>
        <Seg
          label={t("settingsInline.setupKinds.sign")}
          value={mode()}
          options={modes.map((m) => ({ value: m, name: m === "qr" ? t("settingsInline.setupKinds.qrCode") : t("settingsInline.setupKinds.phoneCode") }))}
          onChange={swap}
        />
      </Show>
      <Show when={checking()}>
        <Wait>{t("settingsInline.setupKinds.signedCheckingAccount")}</Wait>
      </Show>
      <Show when={mode() === "qr" && !working(x) && !without()}>
        <Show when={phone()} fallback={<ScanWith lead={t("settingsInline.setupKinds.openPhone", { app })} />}>
          <div class="um-int-tg-how">
            <p class="um-int-qr-lead">{t("settingsInline.setupKinds.scanAnotherDevice", { app })}</p>
            <p class="um-int-tg-sub">{t("settingsInline.setupKinds.signOneUsePhoneCode")}</p>
          </div>
        </Show>
      </Show>
      <Show when={mode() === "qr" && working(x) && !checking() && !asked()}>
        <QrStage
          x={x}
          plate={
            <Show
              when={live()}
              fallback={
                <div class="um-int-qr-loading">
                  <Spin label={t("settingsInline.places.waiting")} />
                  <span>{t("settingsInline.setupKinds.gettingCode2")}</span>
                </div>
              }
            >
              {(q) => <QrPlate qr={q()} label={t("settingsInline.setupKinds.qrCodeLink", { app })} />}
            </Show>
          }
          words={() => (
            <>
              <ScanWith lead={phone() ? t("settingsInline.setupKinds.scanAnotherDevice", { app }) : t("settingsInline.setupKinds.scanPhone", { app })} />
              {/* Its place is kept from the start, so the sheet never grows as the first QR lands. */}
              <p class="um-int-tg-next">{!live() || !found().expiresIn ? "" : left() ? t("settingsInline.setupKinds.newCodeS", { left: left() }) : t("settingsInline.setupKinds.gettingNewCode")}</p>
            </>
          )}
        />
      </Show>
      <Show when={numberShown()}>
        <Ask label={t("settingsInline.setupKinds.phoneNumber")} value={number()} onInput={setNumber} error={wrong()} placeholder="+1 555 555 0100" hint={t("settingsInline.setupKinds.includeCountryCode")} type="tel" inputmode="tel" autocomplete="tel" />
      </Show>
      <Show when={mode() === "phone" && x.installSlow()}>
        <SlowSetup x={x} />
      </Show>
      {/* Never "on its own screen", as another tool's QR may be: the machine signs in itself, and shows nothing there. */}
      <Show when={waits.long()}>
        <Note>{t("settingsInline.setupKinds.stillGettingCode", { hostName: cap(x.hostName()), app })}</Note>
      </Show>
      <Show when={asked() === "code"}>
        <Ask label={t("settingsInline.setupKinds.codeField")} value={typed()} onInput={setTyped} error={wrong()} hint={prompt()?.delivery} inputmode={/word|phrase/.test(prompt()?.delivery ?? "") ? "text" : "numeric"} autocomplete="one-time-code" />
      </Show>
      <Show when={asked() === "password"}>
        <div
          class="um-int-f um-secret"
          data-k="password"
          ref={(el) =>
            // One line: Enter does what the primary does.
            el.addEventListener("keydown", (ev) => {
              const k = ev as KeyboardEvent;
              if (k.key !== "Enter" || isImeComposing(k) || (k.target as HTMLElement).tagName !== "TEXTAREA") return;
              k.preventDefault();
              x.pressed(k);
              submit();
            })
          }
        >
          <div class="um-int-tg-how">
            <span class="um-int-k">{t("settingsInline.setupKinds.cloudPassword")}</span>
            <p class="um-int-tg-sub">{passwordSays(prompt()?.hint)}</p>
          </div>
          <SealedSecretField
            name={t("settingsInline.setupKinds.cloudPassword2", { app })}
            placeholder={t("settingsInline.setupKinds.typePassword2")}
            preserveWhitespace
            busy={busy()}
            handleRef={(h) => (sealed = h)}
            onMetaChange={(meta) => {
              if (meta.empty) return;
              setMiss("");
              setEdited(prompt()?.seq ?? 0);
            }}
          />
          {/* Said as a field's own error is. Its line is kept while there is nothing to say, so nothing moves when there is. */}
          <p class="u-field-h um-int-tg-line" data-state={wrong() ? "error" : undefined} role={wrong() ? "alert" : undefined}>
            <Show when={wrong()}>
              <Ic i="i-fault" class="u-ic" />
            </Show>
            {wrong() || (phone() && busy() ? t("settingsInline.nodeSpotlight.checking") : "")}
          </p>
        </div>
      </Show>
      {phone() ? otherLine() : null}
      <div class="um-int-setup-held" hidden={working(x) || !!without()} inert={working(x) || without() ? true : undefined}>
        {x.Can()}
      </div>
    </div>
  );
}

// ------------------------------------------------------------------ local_permission: what the machine itself allows

/** The machine's settings a manifest names, in words: its name, and the pane it is under. */
const PERMS: Readonly<Record<string, { name: string; pane: string }>> = {
  full_disk_access: { get name() { return t("settingsInline.setupKinds.fullDiskAccess"); }, get pane() { return t("settingsInline.setupKinds.privacySecurityFullDiskAccess"); } },
  automation: { get name() { return t("settingsInline.setupKinds.automation"); }, get pane() { return t("settingsInline.setupKinds.privacySecurityAutomation"); } },
  accessibility: { get name() { return t("settingsInline.setupKinds.accessibility"); }, get pane() { return t("settingsInline.setupKinds.privacySecurityAccessibility"); } },
  screen_recording: { get name() { return t("settingsInline.setupKinds.screenRecording"); }, get pane() { return t("settingsInline.setupKinds.privacySecurityScreenSystemAudio"); } },
  contacts: { get name() { return t("settingsInline.setupKinds.contacts"); }, get pane() { return t("settingsInline.setupKinds.privacySecurityContacts"); } },
  calendars: { get name() { return t("settingsInline.setupKinds.calendars"); }, get pane() { return t("settingsInline.setupKinds.privacySecurityCalendars"); } },
  reminders: { get name() { return t("settingsInline.setupKinds.reminders"); }, get pane() { return t("settingsInline.setupKinds.privacySecurityReminders"); } },
  photos: { get name() { return t("settingsInline.setupKinds.photos"); }, get pane() { return t("settingsInline.setupKinds.privacySecurityPhotos"); } },
  camera: { get name() { return t("settingsInline.setupKinds.camera"); }, get pane() { return t("settingsInline.setupKinds.privacySecurityCamera"); } },
  microphone: { get name() { return t("settingsInline.setupKinds.microphone"); }, get pane() { return t("settingsInline.setupKinds.privacySecurityMicrophone"); } },
};
/** A permission the list above does not know, by its id: `files_and_folders` is "Files and folders". */
export const permWords = (id: string): { name: string; pane: string } => PERMS[id] ?? { name: id.charAt(0).toUpperCase() + id.slice(1).replace(/_/g, " "), pane: "" };

/**
 * Which permissions a probe's output says are allowed, where it says (`{ "permissions": { "full_disk_access": true } }`,
 * `{ "checks": [{ "id", "ok" }] }`, or the ids at its top). `null` where the output says nothing that can be read.
 */
export function readChecks(stdout: string | undefined, ids: readonly string[]): Record<string, boolean> | null {
  let j: unknown;
  try {
    j = JSON.parse(stdout ?? "");
  } catch {
    return null;
  }
  if (!j || typeof j !== "object") return null;
  const o = j as Record<string, unknown>;
  const out: Record<string, boolean> = {};
  const list = Array.isArray(o.checks) ? (o.checks as Array<Record<string, unknown>>) : [];
  const map = (o.permissions && typeof o.permissions === "object" ? o.permissions : o) as Record<string, unknown>;
  for (const id of ids) {
    const c = list.find((x) => x.id === id);
    const v = c ? c.ok : map[id];
    if (typeof v === "boolean") out[id] = v;
    else if (v && typeof v === "object" && typeof (v as { ok?: unknown }).ok === "boolean") out[id] = (v as { ok: boolean }).ok;
    else if (typeof v === "string") out[id] = /^(granted|allowed|ok|yes|true)$/i.test(v);
  }
  return Object.keys(out).length ? out : null;
}

/**
 * A probe's refusal that says the tool is not on the machine yet: the machine's own words ("pill-dia-mcp is not
 * installed on this machine") or the hub's ("Dia Browser is not installed on that machine").
 */
export const isNotInstalledReason = (reason: string | undefined): boolean => /\bis not installed on (this|that) machine\b/i.test(reason ?? "");

/**
 * A probe's refusal that says macOS keeps something from Pill: the machine's guidance (`… System Settings › Privacy &
 * Security › Calendars …`), macOS's restriction of it, or a CLI's own words for it (`Not authorized to send Apple events
 * (-1743)`). The words are the node's (`REFUSED`, node/src/integrations/local_permission.rs), never a bare "permission",
 * which a file's own error says too. Anything else (a timeout, an app not open) says nothing of a permission.
 */
export const isPermissionReason = (reason: string | undefined): boolean =>
  /access ?denied|not authorized|authorization denied|not determined|privacy (?:&|and) security|full disk access|operation not permitted|allow terminal|remindctl authorize|-1743|apple events|\btcc\b|write[- ]only|macos restricts access/i.test(reason ?? "");

/**
 * Whether macOS has not asked for it yet (the node's `not_asked`): nothing was refused, and Privacy & Security does not
 * list Pill Node there until it has.
 */
export const isNotAskedReason = (reason: string | undefined): boolean => /\bhas not asked for\b/i.test(reason ?? "");

/** The panes of Privacy & Security this app may open, by the permission a manifest names. No other is offered. */
const PANES: Readonly<Record<string, PrivacyPane>> = { calendars: "calendars", reminders: "reminders", full_disk_access: "full_disk_access", automation: "automation" };

/**
 * The pane that was refused: the one the machine's own reason names (`… Privacy & Security › Full Disk Access …`:
 * iMessage needs two), else the first permission not allowed that has one. None where the named one is no permission of
 * this integration's (the hub opens no other), nor where macOS restricts it (Screen Time, a device profile): no switch
 * in Privacy & Security lifts that.
 */
export function deniedPane(reason: string | undefined, ids: readonly string[], allowed: Readonly<Record<string, boolean>>): PrivacyPane | undefined {
  if (/macos restricts access/i.test(reason ?? "")) return undefined;
  const said = /privacy & security\s*›\s*(calendars|reminders|full disk access|automation)\b/i.exec(reason ?? "")?.[1];
  if (said) return ids.map((i) => (Object.hasOwn(PANES, i) ? PANES[i] : undefined)).find((p) => p === said.toLowerCase().replace(/ /g, "_"));
  const id = ids.find((i) => !allowed[i] && Object.hasOwn(PANES, i));
  return id ? PANES[id] : undefined;
}

/**
 * What to do in that pane, from the machine's own refusal, as the permission's row says it: "Set Pill Node to Full
 * Access", "Turn on Pill Node to read your messages". "" where the reason gives no such step (a CLI's own words).
 */
export function refusalStep(reason: string | undefined): string {
  const step = /privacy & security\s*›\s*[^,]+,\s*(.+?),\s*then check again\b/i.exec(reason ?? "")?.[1]?.replace(/\s*\(not [^)]*\)/i, "");
  if (!step) return "";
  const why = /\bneeds full disk access (to [^:]+):/i.exec(reason ?? "")?.[1];
  return cap(step) + (why ? ` ${why}` : "");
}

/** How close together two returns to the app count as one: its window's focus and its page's visibility come in pairs. */
export const RETURN_MS = 500;

export function LocalKind(p: { x: Setup }): JSX.Element {
  const x = p.x;
  const name = x.entry.name;
  const ids = x.way.os_permissions ?? [];
  const [allowed, setAllowed] = createSignal<Record<string, boolean>>({}, { ownedWrite: true });
  const [checking, setChecking] = createSignal(false, { ownedWrite: true });
  // The tool is not on the machine yet: nothing can be allowed until it is, so the sheet offers to install it (with
  // the member's yes, never on open: "Runs on" and "Can do" are still theirs to choose) and stops checking by itself.
  const [notInstalled, setNotInstalled] = createSignal(false, { ownedWrite: true });
  // Its install went through and the check after it still did not find it: "Not found", where one never put there (an
  // install that failed, too) is "Not installed".
  const [notFound, setNotFound] = createSignal(false, { ownedWrite: true });
  const [installing, setInstalling] = createSignal(false, { ownedWrite: true });
  const [probeError, setProbeError] = createSignal("", { ownedWrite: true });
  // Whether the last check said how the permissions stand: it passed, or macOS refused it. Until one does, or where one
  // failed for a reason of its own (a timeout, an app not open), no permission is said to be refused.
  const [answered, setAnswered] = createSignal(false, { ownedWrite: true });
  // macOS has not asked yet, and asks only at the member's press; what it refused, as the machine said it; and the
  // press that opens its settings there.
  const [notAsked, setNotAsked] = createSignal(false, { ownedWrite: true });
  const [asking, setAsking] = createSignal(false, { ownedWrite: true });
  const [refusal, setRefusal] = createSignal("", { ownedWrite: true });
  const [opening, setOpening] = createSignal(false, { ownedWrite: true });
  const [paneError, setPaneError] = createSignal("", { ownedWrite: true });
  /** The hub opens a Mac's Privacy & Security: said by the hub, never guessed. */
  const native = () => hasFeature("macos_native_permissions");
  /** A check that failed with nothing plain to say: said as such, never left blank. */
  const probeFailed = () => t("settingsInline.setupKinds.couldntCheckPermissionsCheckAgain", { name, hostName: x.hostName() });
  const ready = () => ids.every((id) => allowed()[id]);
  const bare = () => x.machine()?.screen === false;
  const none = () => Object.fromEntries(ids.map((id) => [id, false]));
  // Plain counters, read at once (a signal's write is seen only once it is flushed): the newest probe alone answers,
  // checks in flight are counted so one ending never lets go of another, and an install is one at a time.
  let probes = 0;
  let inFlight = 0;
  let installs = 0;
  let opens = 0;
  let busy = false;
  // `afterInstall`: the check right after an install. `force`: the first check of a machine just chosen; a check of
  // the last one still in flight is already counted past, so it never holds this one up. `ask`: the member's press,
  // which has macOS ask where it has not yet; the sheet's own checks (on open, each 5s, on return) never do.
  const probe = async (o: { afterInstall?: boolean; force?: boolean; ask?: boolean } = {}) => {
    const targetHost = x.host();
    if (!targetHost || (!o.afterInstall && !o.force && (inFlight > 0 || busy))) return;
    const gen = x.gen();
    const my = ++probes;
    inFlight++;
    setChecking(true);
    setAsking(!!o.ask);
    let a: Awaited<ReturnType<typeof ownerStep>>;
    try {
      a = await ownerStep({ integration: x.entry.id, step: "probe", node: targetHost, ask: !!o.ask });
    } finally {
      // Always let the check go, even when the stage moved on meanwhile: a latched check stops both the polling and
      // "Check again" for good.
      inFlight--;
      setChecking(inFlight > 0);
      if (my === probes) setAsking(false);
    }
    // A probe of a machine no longer chosen, of a stage gone by, or overtaken by a newer probe or an install says
    // nothing about this one.
    if (my !== probes || !x.live(gen) || x.host() !== targetHost) return;
    // A call that never reached the machine (the hub or the line away: no reason) says nothing of the tool: what was
    // found stands, and the next check asks again.
    if (!a.ok && !a.reason) return;
    // Found now after an install that failed (or one made by hand on the machine): that failure no longer stands.
    const found = a.ok || !isNotInstalledReason(a.reason);
    if (found && notInstalled() && x.stage() === "failed") x.to("idle");
    if (found) setNotFound(false);
    setAnswered(a.ok || isPermissionReason(a.reason));
    setNotAsked(false);
    setRefusal(a.ok ? "" : a.reason);
    if (!a.ok) {
      setAllowed(none());
      if (isNotInstalledReason(a.reason)) {
        setNotInstalled(true);
        setProbeError("");
        // Installed a moment ago and still not found: said once, never checked again in a loop.
        if (o.afterInstall) {
          setNotFound(true);
          x.to("failed", t("settingsInline.setupKinds.toolWasInstalledButStill", { name, hostName: x.hostName() }));
        }
        return;
      }
      setNotInstalled(false);
      // Nothing was refused: the sheet says what to press, never a fault. A newer machine says it to any hub.
      if (isNotAskedReason(a.reason)) {
        setAnswered(false);
        setNotAsked(true);
        setProbeError("");
        return;
      }
      // Never quiet: a check that failed in words of its own says them in one plain line (its whole output under
      // Details); one that said nothing plain ("its check did not pass", a stack, JSON) says plainly that the check
      // failed, and Check again stays offered beside the Connect it holds off.
      const generic = /^its check did not pass\.?$/i.test(a.reason.trim());
      setProbeError(generic ? probeFailed() : x.toolWords(a.reason, probeFailed()));
      return;
    }
    setNotInstalled(false);
    setProbeError("");
    setPaneError("");
    const was = allowed();
    const read = readChecks(a.output.stdout, ids);
    const next = Object.fromEntries(ids.map((id) => [id, read ? !!read[id] : true]));
    setAllowed(next);
    const turned = ids.filter((id) => next[id] && !was[id]);
    if (turned.length) x.say(turned.map((id) => t("settingsInline.setupKinds.allowed", { name: permWords(id).name })).reduce(sentences));
  };
  const installAndCheck = async () => {
    const targetHost = x.host();
    if (!targetHost || busy) return;
    busy = true;
    const mine = ++installs;
    // A probe from before the install would answer "not installed" over it.
    probes++;
    setInstalling(true);
    setProbeError("");
    const gen = x.gen();
    let err: string;
    try {
      err = await x.install();
    } finally {
      // A switch of machine meanwhile has already let it go (and counted past it).
      if (mine === installs) {
        busy = false;
        setInstalling(false);
      }
    }
    if (mine !== installs || !x.live(gen) || x.host() !== targetHost) return;
    // "Not found" stands while it installs again, under the line that says so; how this install went settles it.
    setNotFound(false);
    if (err) {
      setNotInstalled(true);
      x.to("failed", err);
      return;
    }
    if (x.stage() === "failed") x.to("idle");
    setNotInstalled(false);
    x.say(t("settingsInline.setupKinds.toolInstalledCheckingPermissions", { name, hostName: x.hostName() }));
    void probe({ afterInstall: true });
  };
  // The sheet checks again by itself while the member changes the settings: it stops with the stage and the sheet,
  // and while the tool is not on the machine (nothing there can change until it is).
  let poll: ReturnType<typeof setInterval> | undefined;
  // An effect runs again whenever what it reads is read again (Solid 2 effects never compare): a stage turned from
  // idle to failed and back, or the machines' health beating every few seconds, would each wipe what was found and
  // count past an install in flight. The memo lets through only a new value: a machine chosen, or a stage come back.
  const watched = createMemo(() => (x.stage() === "idle" || x.stage() === "failed" ? x.host() : ""));
  let last = "";
  createEffect(watched, (h) => {
    if (poll) clearInterval(poll);
    poll = undefined;
    // Another machine: what was found of the last one is let go, and anything in flight for it is counted past. The
    // same machine back after a step (a Connect that failed) keeps what was found and checks again.
    const switched = !!h && h !== last;
    if (switched) {
      last = h;
      probes++;
      installs++;
      opens++;
      busy = false;
      setAllowed({});
      setNotInstalled(false);
      setNotFound(false);
      setProbeError("");
      setAnswered(false);
      setNotAsked(false);
      setAsking(false);
      setRefusal("");
      setOpening(false);
      setPaneError("");
      setInstalling(false);
    }
    if (!h) return;
    void probe({ force: switched });
    poll = setInterval(() => !ready() && !notInstalled() && !installing() && void probe(), 5000);
  });
  onCleanup(() => poll && clearInterval(poll));
  // Back from System Settings: checked at once, never left to the next 5s. Focus and visibility come together, so the
  // second within `RETURN_MS` is the same return; one while a check is on its way asks nothing more.
  let returned = Number.NEGATIVE_INFINITY;
  const onReturn = () => {
    if (document.visibilityState !== "visible" || inFlight > 0 || ready() || notInstalled() || installing()) return;
    if (x.stage() !== "idle" && x.stage() !== "failed") return;
    const now = performance.now();
    if (now - returned < RETURN_MS) return;
    returned = now;
    void probe();
  };
  if (typeof window !== "undefined") {
    window.addEventListener("focus", onReturn);
    document.addEventListener("visibilitychange", onReturn);
    onCleanup(() => {
      window.removeEventListener("focus", onReturn);
      document.removeEventListener("visibilitychange", onReturn);
    });
  }
  // The pane to open on that Mac, where macOS refused something and it can be opened from here. A memo: the foot reads
  // it, and the machine is a new row at every health beat, which would rebuild the foot's buttons under a press.
  const pane = createMemo((): PrivacyPane | undefined =>
    native() && !ready() && !notInstalled() && answered() && !bare() && osWord(x.machine()?.os) === "macOS" ? deniedPane(refusal(), ids, allowed()) : undefined,
  );
  // What to do there, on the row of the permission refused: it stands in for the refusal's own long sentence.
  const step = createMemo(() => (pane() ? refusalStep(refusal()) : ""));
  const openPane = async () => {
    const which = pane();
    const target = x.host();
    if (!which || !target || opening()) return;
    const gen = x.gen();
    const my = ++opens;
    setOpening(true);
    setPaneError("");
    const a = await openPrivacyPane(x.entry.id, target, which);
    // Another machine chosen meanwhile, and this one again even, has already let the press go.
    if (my !== opens) return;
    setOpening(false);
    if (!x.live(gen)) return;
    if (!a.ok) {
      const plain = t("settingsInline.setupKinds.systemSettingsDidNotOpen", { hostName: x.hostName() });
      return void setPaneError(/^Update Pill\b/.test(a.reason) ? x.words(a.reason, plain) : plain);
    }
    if (x.here()) x.say(t("settingsInline.setupKinds.systemSettingsOpen"));
    else toast(t("settingsInline.setupKinds.systemSettingsOpen2", { hostName: x.hostName() }));
  };
  const connectIt = () =>
    void x.run({
      step: "probe",
      // Allowed again, a label it has stays: it may be the member's own ("Client work").
      account: () => (x.entry.local ? x.again?.account_label?.trim() || savedLabel(inEnglishName(x.entry), x.hostName()) : ""),
      fail: () => t("settingsInline.setupKinds.didNotAnswer", { name, hostName: x.hostName() }),
      // What is the machine's own has no account to name a profile after: it goes by the machine, and is not asked.
      made: () => ({ ...(x.entry.local ? { lead: "Connected to ", given: x.hostName() } : {}), ...(x.again ? { toast: t("settingsInline.setupKinds.allowedAgain", { name }) } : {}) }),
    });
  // A press is never dropped for a check of the sheet's own on its way: only the press has macOS ask.
  const press = () => void probe({ ask: true, force: !asking() });
  const checkAgain: Act = { get label() { return t("settingsInline.places.checkAgain"); }, on: press };
  const openIt = (): Act => ({ label: t("settingsInline.setupKinds.openPrivacySecurity"), on: () => void openPane(), disabled: opening() });
  /** Its check failed, and nothing is allowed or missing that the member could act on instead. */
  const stuck = () => !!probeError() && !ready() && !notInstalled();
  x.use({
    fail: () => t("settingsInline.setupKinds.didNotAnswer", { name, hostName: x.hostName() }),
    // A check that failed puts Check again first (the one thing that can move it on), never under a Connect held off.
    // Where macOS refused, its settings come before that, the one place the answer can be changed, until they did not
    // open from here (an older Mac's never do).
    act: () => (working(x) || installing() ? null : notInstalled() ? { label: t("settingsInline.setupKinds.installCheck"), on: () => void installAndCheck() } : notAsked() ? { label: t("settingsInline.setupKinds.allowAccess"), on: press, disabled: asking() } : pane() ? (paneError() ? checkAgain : openIt()) : stuck() ? checkAgain : { label: t("settingsInline.pillRouter.connect"), on: connectIt, disabled: !ready() }),
    alt: () => (working(x) || installing() || notAsked() || (stuck() && !pane()) ? null : notInstalled() ? checkAgain : ready() ? null : pane() && paneError() ? openIt() : checkAgain),
    // A phone's foot stacks: two buttons there. ×, a swipe and Escape still close.
    replacesCancel: () => phone() && !!pane(),
    missing: notInstalled,
  });
  /** The check failed and said nothing of a permission: how they stand is not known, and the fault says what went wrong. */
  const unknown = () => stuck() && !answered();
  const where = () => {
    // Its tool missing: the rows and Install & check say all of it.
    if (ready() || unknown() || notInstalled()) return "";
    if (notAsked()) return asking() || x.here() ? "" : t("settingsInline.setupKinds.macosWillAsk", { hostName: x.hostName() });
    if (bare()) return t("settingsInline.setupKinds.changeItselfThenCheckAgain", { hostName: x.hostName() });
    // A phone has a pane of the same name: from elsewhere, whose screen it opens on; and where it is, once it did not.
    if (pane()) return paneError() ? t("settingsInline.setupKinds.systemSettingsPrivacySecurity", { hostName: x.hostName(), name: permWords(pane()!).name }) : x.here() ? "" : t("settingsInline.setupKinds.opensSystemSettings", { hostName: x.hostName() });
    if (!x.here()) return t("settingsInline.setupKinds.theseSOwnSettingsAllow", { hostName: x.hostName() });
    return t("settingsInline.setupKinds.allowEachOneSystemSettings");
  };
  /**
   * A permission's state, said on its row in a word. Only the one macOS refused needs access; another beside it was
   * never looked at. Never red: needing a permission is no fault (kit/permission.ts).
   */
  const permSays = (id: string) =>
    pane() && !allowed()[id] ? (PANES[id] === pane() || !refusal() ? <StateWord word={PLACE_WORDS.needs_permission} stands /> : AUTH_STATE_WORD.unchecked) : notAsked() ? PLACE_WORDS.unasked : notInstalled() ? (notFound() ? AUTH_STATE_WORD.unchecked : t("settingsInline.setupKinds.installFirst")) : allowed()[id] ? t("settingsInline.setupKinds.allowed2") : unknown() ? AUTH_STATE_WORD.unchecked : answered() ? t("settingsInline.setupKinds.notAllowedYet") : undefined;
  /** Its second line: what to do about the one refused; none where the pane does not list Pill Node yet. */
  const permLine = (id: string, at: string) => (notAsked() || pane() ? (PANES[id] === pane() ? step() || at : "") : at) || undefined;
  return (
    <Show when={!working(x)} fallback={<Wait>{t("settingsInline.setupKinds.checking", { name, hostName: x.hostName() })}</Wait>}>
      {/* What went wrong comes first, over what it is about: as every sheet's fault does. */}
      <Show
        when={paneError() && pane()}
        fallback={
          <Show when={!notInstalled() && !ready() && probeError() && !step() && x.stage() !== "failed"}>
            <FaultNote text={probeError()} details={x.detailsOf(probeError())} />
          </Show>
        }
      >
        <FaultNote text={paneError()} />
      </Show>
      <LRows label={t("settingsInline.setupKinds.whatNeeds", { name, hostName: x.hostName() })}>
        <Show when={notInstalled()}>
          <LRow find={`Tool for ${name}`} name={t("settingsInline.setupKinds.tool2", { name })} line={t("settingsInline.setupKinds.on2", { hostName: x.hostName() })} value={notFound() ? t("fleet.shared.notFound") : t("settingsInline.harnesses.notInstalled")} />
        </Show>
        <For each={ids}>
          {(id) => {
            const w = permWords(id);
            return <LRow name={w.name} line={permLine(id, w.pane)} value={permSays(id)} />;
          }}
        </For>
      </LRows>
      <Show when={installing()} fallback={<Show when={where()}><p class="um-int-say">{where()}</p></Show>}>
        <SettingUp x={x} own>
          <Wait label={t("settingsInline.setupKinds.installing")}>{t("settingsInline.setupKinds.installingTool", { name, hostName: x.hostName() })}</Wait>
        </SettingUp>
      </Show>
      {/* Said for a press, or before the first answer: a line that came and went at each 5s look moved the sheet. */}
      <Show when={checking() && !installing() && (asking() || !(answered() || notAsked() || probeError()))}>
        <Show when={asking() && notAsked()} fallback={<Wait label={t("settingsInline.updates.checking")}>{t("settingsInline.setupKinds.checking2", { hostName: x.hostName() })}</Wait>}>
          <Wait label={t("settingsInline.places.waiting")}>{t("settingsInline.setupKinds.waitingAnswer", { hostName: x.hostName() })}</Wait>
        </Show>
      </Show>
      {x.Can()}
    </Show>
  );
}
