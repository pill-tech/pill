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
import { Btn, Chip, Facts, Field, IconBtn, Note, Seg, Spin, StateWord, phone, toast } from "../../kit";
import { CopyButton } from "../../kit/Code";
import { PLACE_WORDS } from "../../kit/permission";
import { qrSvg } from "../../qr";
import { Ic } from "../../ui";
import { asSentence } from "../../shell/refusals";
import { hubSaidFeatures, hubTakesSignInCodes } from "../../sync";
import { LRow, LRows } from "../DetailParts";
import { Apart, FaultNote, ToolSays } from "./parts";
import { checkFailedAfterSignIn } from "./setupEnd";
import { REMOTE_MCP_CALLBACK_PATH, REMOTE_MCP_PASTE_REDIRECT, connect, connectionOf, disconnect, hubCallbackOrigin, install, integrationRows, onRemoteMcpCallback, openPrivacyPane, ownerStep, profileTest, readStepOutput, remoteMcpOauthCancel, remoteMcpOauthStart, telegramLack, updateConnection, waitRemoteMcpOauth } from "./api";
import type { PrivacyPane, RemoteMcpOauthStarted, RemoteMcpOauthWait, StepFound, StepPrompt, TelegramMode } from "./api";
import { AUTH_STATE_WORD, VAULT_UNLOCKS, brokered, cap, cliRedirect, eachMachine, entryOf, fillUrl, hubSignIn, licenseSays, linkLabel, mayPasteCode, osWord, pastesCode, pinnedSubdomain, selectVars, serverHost, serverRow, versionSays } from "./catalog";
import { valuesSent } from "./profileWrites";
import { LINK_ID } from "./stripeLink";
import { NOT_APPROVED, couldNotFinish, membersApp, pasteMissWords, remoteFinishWords, remoteStartWords } from "./remoteWords";
import { Inputs, SettingUp, SlowSetup, Wait, WayLine, an, asksAnything, clock, noun, openOut, permissionsOf, secsLeft, useWay, waitsOn } from "./SetupFields";
import type { InputsHandle } from "./SetupFields";
import { ExtensionPairSetup } from "./ExtensionPairSetup";
import { IMPORT_SOURCES, appOf, importsLocally, wayFits, waySystems } from "./localImport";
import { SealedSecretField } from "./secretField";
import type { SealedSecretFieldHandle } from "./secretField";
import type { Act, FlowPhase, Setup } from "./SetupSheet";
import type { Entry, RawWay, SetupStepItem } from "./types";
import { hasFeature } from "../../features";
import { getPlatform } from "../../platform";
import { NotWorking, PasteHelp, helpTitle } from "../CaptureStatus";
import { browsesElsewhere, captureOffered, onFlowCapture } from "../accountCapture";
import { FOLLOW_MOST_MS, STARTING_MOST_MS, captureStands, caughtSteps, catchReturn, chipOf, finishedElsewhere, helpClock, linkMiss, linkRefused, loopbackOf, offersHelp, pageIsUp, portFor, returnedTo } from "../oauthCapture";
import type { CaptureView, Catcher, Loopback, OwnWord } from "../oauthCapture";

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
 */
function useStoppable(x: Setup, has: () => boolean, onStop?: () => void) {
  const [long, setLong] = createSignal(false, { ownedWrite: true });
  const begin = () => {
    setLong(false);
    x.after(LONG_WAIT_MS, () => !has() && setLong(true));
  };
  createEffect(
    () => working(x),
    (on) => {
      if (!on) setLong(false);
    },
  );
  const stop: Act = {
    label: "Stop waiting",
    on: () => {
      x.to("idle");
      x.fall();
      // What the wait showed goes with it (a QR no phone can use now): never left drawn over the idle sheet.
      onStop?.();
      x.say("Stopped waiting. Try again when you are ready.");
    },
  };
  return { begin, long: () => long() && working(x) && !has(), stop };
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

/** An address that wraps after a dot or a slash, where one has to: never in the middle of a name. */
function Address(props: { text: string }): JSX.Element {
  return (
    <For each={props.text.split(/(?<=[./])(?=[^./])/)}>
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

/** A value the member puts into the vendor's page, whole however narrow the sheet, with its Copy at the end. */
function CopyRow(props: { value: string; label: string; say: (words: string) => void }): JSX.Element {
  return (
    <div class="um-int-copy-row">
      <code dir="ltr">
        <Address text={props.value} />
      </code>
      <CopyButton text={() => props.value} label={props.label} say={props.say} />
    </div>
  );
}

/** A step's `copy` where the value is the redirect address the hub sends for this sign-in: filled in as it is drawn. */
const REDIRECT = "{redirect_uri}";

/** The pages a way's inputs are made on. */
const pagesOf = (w: RawWay): string[] => [...(w.fields ?? []), ...(w.secrets ?? [])].flatMap((d) => (d.create_url ? [d.create_url] : []));

/** A page's address as its link reads: two that read the same are one page to the member (Slack's new app, its list of apps). */
const readsAs = (url: string): string => Object.values(linkLabel(url)).join("");

/**
 * The guide's steps, each with the page it opens. The page the app is made on is the first step's, unless a step names
 * it: a page that follows a choice (PagerDuty's region) cannot be written in the manifest as a step's own.
 */
const guideOf = (x: Setup): SetupStepItem[] => {
  const steps = captureOffered() === true ? caughtSteps(x.entry.setupStepItems, x.entry.name) : x.entry.setupStepItems;
  const page = pagesOf(x.way)[0];
  return !page || steps.some((s) => s.url === page) ? steps : steps.map((s, i) => (i || s.url ? s : { ...s, url: page }));
};

/**
 * What the member does at the vendor before signing in, numbered: the manifest's `setup_steps`, each holding what it
 * asks for, the value to paste there and the page to open. Read and done in one place, with only the fields after it.
 * A step whose words end with its value (for whoever reads the manifest alone) says it once here, in its row.
 */
function SetupGuide(props: { x: Setup; redirects?: readonly string[] }): JSX.Element {
  const x = props.x;
  const values = (s: SetupStepItem): readonly string[] => (s.copy === REDIRECT ? (props.redirects ?? []) : s.copy ? [s.copy] : []);
  const words = (s: SetupStepItem): string => {
    const end = values(s).find((v) => s.text.endsWith(v));
    return end ? s.text.slice(0, -end.length).trimEnd() : s.text;
  };
  return (
    <ol class="um-int-steps um-int-guide">
      <For each={guideOf(x)}>
        {(s) => (
          <li>
            <div>
              <span>{words(s)}</span>
              <For each={values(s)}>{(v) => <CopyRow value={v} label={s.copy === REDIRECT ? "Copy redirect URI" : `Copy ${v}`} say={x.say} />}</For>
              <Show
                when={fillUrl(s.url, x.values(), selectVars(x.way, x.values()))}
                fallback={<Show when={waitsOn(s.url, x.way.fields ?? [], x.values())}>{(says) => <p class="um-int-say">{says()}</p>}</Show>}
              >
                {(href) => (
                  <a class="um-int-link" href={href()} target="_blank" rel="noopener noreferrer">
                    <span dir="ltr">
                      <Address text={readsAs(href()).slice(0, -1)} />
                      {/* The mark is held to the address's last letter: never on a line of its own. */}
                      <span class="um-int-link-end">
                        {readsAs(href()).slice(-1)}
                        <Ic i="i-open" class="u-ic" />
                      </span>
                    </span>
                    <span class="u-sr">, opens in a new tab</span>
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
  if (!way || !entry.setupStepItems.length) return false;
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
 * address (Google's), or an app pre-filled with the address pinned (Slack's manifest, carried in the link).
 */
const readyMade = (url: string, redirect: string | undefined): boolean => {
  if (/[?&]clientType=desktop(?:&|$)/.test(url)) return true;
  try {
    return !!redirect && decodeURIComponent(url).includes(redirect);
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
    return { ...d, create_url: url, create_label: url && `Your app in ${who}` };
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
        guided={opts.guided}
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
        onEnter={opts.onEnter}
        ref={(h) => (form = h)}
      />
    </Show>
  );
  return {
    el,
    has,
    /** "Can do" after the inputs, only where they do not draw it themselves: asked once, never twice. */
    can: () => (perms ? null : x.Can()),
    check: () => !form || form.check(),
    secrets: () => form?.secrets() ?? {},
    clear: () => form?.clear(),
    account: () => form?.account() ?? "",
    host: () => form?.host() ?? "",
    testSays: () => form?.testSays() ?? `Testing the sign-in with ${x.who}.`,
    failSays: () => form?.failSays() ?? `${x.who} did not accept that sign-in.`,
  };
}

// ------------------------------------------------------------------ none: a tool with no account, only added

function NoneKind(p: { x: Setup }): JSX.Element {
  const x = p.x;
  const name = x.entry.name;
  const hosted = x.entry.tier === "remote";
  // An entry that keeps a machine for each profile (Docker, Tailscale) has one for this machine even with nothing to
  // sign in to: the profile is what says it is on that machine. It goes by the machine's name, and is not asked.
  const perOne = eachMachine(x.entry);
  const go = () => {
    if (!f.check()) return;
    // A vendor's hosted server with nothing to sign in to (CoinGecko, Kiwi) is still reached before it reads as
    // connected: a profile is made and tested (the hub's handshake: initialize, then its tools). One that does not
    // answer says so here, and what the sheet made is taken back (`run`'s `fell`): never left reading Connected.
    if (hosted) {
      void x.run({
        secrets: f.secrets,
        clear: f.clear,
        fail: () => `${name} did not answer. Check it is up, then try again.`,
        made: () => ({ closes: true, toast: `${name} added` }),
      });
      return;
    }
    void x.run({
      noProfile: !makes,
      noTest: !f.has,
      secrets: f.secrets,
      clear: f.clear,
      fail: () => `${name} could not be added to ${x.hostName()}.`,
      ...(perOne && !f.has ? { name: () => x.hostName() } : {}),
      made: () => (perOne && !f.has ? { lead: "Added to ", given: x.hostName() } : { closes: true, toast: `${name} added to ${x.hostName()}` }),
    });
  };
  const f = useInputs(x, { onEnter: go });
  /** A profile is made, and it is held to a level: the level is asked. A tool only added has neither. */
  const makes = hosted || perOne || f.has;
  x.use({
    fail: () => (hosted ? `${name} did not answer. Check it is up, then try again.` : `${name} could not be added to ${x.hostName()}.`),
    act: () => (working(x) ? null : { label: "Add", on: go }),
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
                { k: "Server", v: server.address ? <code>{server.says}</code> : server.says },
                { k: "Source", v: "Pill cannot inspect it" },
              ]
            : [
                {
                  k: "Tool",
                  v: (
                    <>
                      <ToolSays entry={x.entry} />
                      {by() ? `, by ${by()}` : ""}
                    </>
                  ),
                },
                { k: "Source", v: licenseSays(x.entry) || "Open source" },
                { k: "Version", v: ver.value, ...(ver.line ? { help: ver.line } : {}) },
              ]
        }
      />
      {f.el()}
      <Show when={makes}>{f.can()}</Show>
      <Show when={working(x)}>
        <SettingUp x={x} own>
          <Wait>{hosted ? `Reaching ${name}.` : `Adding ${name} to ${x.hostName()}.`}</Wait>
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
  // The program says only that it ended, or nothing plain: a page closed, turned down or never reached, or a machine or a
  // network gone, all read alike here, so none of them is named.
  const failSays = () => couldNotFinish(x.who);
  const go = () => {
    if (!f.check()) return;
    setFound({});
    // Live (§15.3): the page comes while the step still waits for the approval, and again for a second one.
    void x.run({ step: "login", stream: true, secrets: f.secrets, clear: f.clear, account: f.account, found: setFound, fail: failSays });
  };
  const hasGuide = showsInlineSetupGuide(x.entry, x.way);
  const guided = !wasConnected(x) && hasGuide;
  const guide = () => (
    <Show when={!working(x)}>
      <SetupGuide x={x} />
    </Show>
  );
  const f = useInputs(x, { guided: hasGuide, guide: guided ? guide : undefined, onEnter: go });
  const at = () => f.host() || siteOf(found().url) || `${x.who}'s sign-in page`;
  // A page that ends on the machine it runs on is opened again only there: approved on this device it could not finish.
  const reopens = () => !!found().url && (x.here() || !endsOnItsMachine(found().url));
  x.use({
    fail: failSays,
    act: () => (working(x) ? null : { label: "Continue in browser", icon: "i-open", on: go }),
    alt: () => (working(x) && reopens() ? { label: "Open the page again", on: () => void openOut(found().url) } : null),
  });
  return (
    <>
      {f.el()}
      <Show when={working(x)} fallback={f.can()}>
        <SettingUp x={x}>
          <Wait>{`Waiting for you to approve at ${at()}.`}</Wait>
        </SettingUp>
      </Show>
    </>
  );
}

// ------------------------------------------------------------------ oauth_pkce, finished with a code pasted back

/** Why a pasted code cannot be the page's, in words; "" where it may be. The machine checks it again. */
export const codeMiss = (code: string): string =>
  !code ? "Paste the code first." : /\s/.test(code) ? "Copy the code alone, with no spaces." : code.startsWith("-") || code.length > 4096 ? "That is not the code from the page." : "";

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
  const failSays = () => (sent() ? "That code did not work. Try again for a new one." : `${x.entry.name}'s sign-in did not start.`);
  const waits = useStoppable(x, () => true, clear);
  const take = (f: Found) => {
    const first = !found().url && !!f.url;
    setFound(f);
    if (!first) return;
    // Opened once, by itself; a browser that holds it back leaves "Open the page again" beside the field.
    openOut(f.url);
    x.say("Sign-in page open");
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
    const t = taker();
    if (!asks() || !t) return;
    const given = code().trim();
    const wrong = codeMiss(given);
    if (wrong) return void setMiss(wrong);
    // Emptied before it goes: the one copy left is the one sent.
    setCode("");
    setMiss("");
    setSent(true);
    const gen = x.gen();
    x.say("Checking code");
    const said = await t.send(given);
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
      toast("Session ID copied");
    } catch {
      x.say("The session ID could not be copied. Select it, then copy it.");
    }
  };
  x.use({
    fail: failSays,
    expired: () => "This sign-in ran out.",
    act: () =>
      working(x)
        ? asks()
          ? { label: "Finish", on: () => void finish(), disabled: !code().trim() }
          : null
        : behind()
          ? null
          : x.stage() === "failed" || x.stage() === "expired"
            ? { label: "Try again", on: go, disabled: !hubTakesSignInCodes() }
            : { label: "Continue in browser", icon: "i-open", on: go, disabled: !hubTakesSignInCodes() },
    // While it waits, it can always be stopped: the sign-in ends on the machine too. It stands in for Cancel then.
    alt: () => (working(x) ? waits.stop : null),
    replacesCancel: () => working(x),
  });
  return (
    <Show
      when={working(x)}
      fallback={
        <Show when={!behind()} fallback={<Note>This hub cannot finish this sign-in yet. Update Pill on it, then try again.</Note>}>
          {f.el()}
          {f.can()}
        </Show>
      }
    >
      {/* What it waits on, and on the end edge the site the code comes from: a row of the sheet's ledger, as Runs on is. */}
      <SettingUp x={x}>
        <div class="um-int-paste-now">
          <Wait label={sent() ? "Checking" : "Waiting"}>{sent() ? "Checking code" : asks() ? "Waiting for code" : "Waiting for sign-in page"}</Wait>
          <Show when={asks() && siteOf(found().url)}>{(site) => <span class="um-int-paste-at">{site()}</span>}</Show>
        </div>
      </SettingUp>
      <Show when={asks()}>
        <div class="um-int-paste" data-k="code" ref={(el: HTMLElement) => (field = el)}>
          {/* Enter finishes, as the primary does. Never a form: a browser offers to keep what one submits. */}
          <div
            onKeyDown={(ev: KeyboardEvent) => {
              if (ev.key !== "Enter" || ev.isComposing) return;
              ev.preventDefault();
              void finish();
            }}
          >
            <Field
              label="Verification code"
              value={code()}
              onInput={(v) => {
                setCode(v);
                setMiss("");
              }}
              mono
              placeholder="Paste the code from the page"
              error={miss() || undefined}
            />
          </div>
          <div class="um-int-paste-row">
            <Btn icon="i-open" onClick={() => void openOut(found().url)}>
              Open the page again
            </Btn>
            <Show when={found().session}>
              {(id) => (
                <span class="um-int-session" role="group" aria-label="Session ID">
                  <span class="um-int-session-k">Session ID</span>
                  <code>{id()}</code>
                  <IconBtn icon="i-copy" label="Copy session ID" onClick={() => void copy(id())} />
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
    const t = taker();
    if (!asks() || !t) return;
    const given = code().trim();
    const wrong = codeMiss(given);
    if (wrong) return void setMiss(wrong);
    setCode("");
    setMiss("");
    setSent(true);
    const gen = x.gen();
    x.say("Checking code");
    const said = await t.send(given);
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
    act: (): Act | null => (asks() && code().trim() ? { label: "Finish sign-in", on: () => void finish() } : null),
    el: () => (
      <>
        <Show when={asks()}>
          <div class="um-int-paste" data-k="code">
            {/* Enter finishes, as the primary does. Never a form: a browser offers to keep what one submits. */}
            <div
              onKeyDown={(ev: KeyboardEvent) => {
                if (ev.key !== "Enter" || ev.isComposing) return;
                ev.preventDefault();
                void finish();
              }}
            >
              <Field
                label={`If ${x.vendor} shows a code, paste it here`}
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
          <Wait label="Checking">Checking code</Wait>
        </Show>
      </>
    ),
  };
}

function DeviceKind(p: { x: Setup }): JSX.Element {
  const x = p.x;
  const who = x.vendor;
  // Stripe Link signs in with a short phrase approved in the Link app: its words, not a code's.
  const link = x.entry.id === LINK_ID;
  // Fly.io, Netlify and Heroku give a page to approve on and no code to type there: the link's words, not a code's.
  const page = x.way.login_url_only === true;
  // Heroku takes the approval only from the network its machine is on: said to a member who may not be on it.
  const away = () => x.way.login_same_network === true && !x.here();
  const opens = (again: boolean) => (link ? (again ? "Open in Link again" : "Open in Link") : again ? `Open ${who} again` : `Open ${who}`);
  const word = link ? "phrase" : page ? "sign-in link" : "code";
  const [found, setFound] = createSignal<Found>({}, { ownedWrite: true });
  /** The page's address has the code in it already (Railway's `?user_code=`): the member only checks it there. */
  const filled = () => !!found().code && (found().url ?? "").toUpperCase().includes(found().code!.toUpperCase());
  /** What the member does with it: a Link phrase is approved, a link opened, a code entered, or confirmed where filled in. */
  const does = () => (link ? "approve" : page ? "open" : filled() ? "confirm" : "enter");
  /** The code its page may show instead (Fly.io's), pasted here. */
  const paste = usePastedCode(x, () => found().url);
  /** What the member needs has come: a code, or a page alone. */
  const ready = () => !!(found().code || found().url);
  /** A page came with no code beside it, whatever the way said it would give. */
  const linkOnly = () => page || (!!found().url && !found().code);
  const out = () => (link ? "This verification phrase expired." : linkOnly() ? "This sign-in link expired." : "This code ran out.");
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
      x.say(link ? "Phrase ready" : "Code ready");
    } else if (now.url && !now.code && now.url !== was.url) {
      setSeen(Date.now());
      setWent(false);
      x.say("Sign-in link ready");
    }
  };
  const waits = useStoppable(x, ready);
  const failSays = () => (link ? `${who} turned the request down.` : "The sign-in was not approved.");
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
      toast(link ? "Phrase copied" : "Code copied");
    } catch {
      x.say(link ? "Could not copy. Select the phrase, then copy it." : "The code could not be copied. Select it, then copy it.");
    }
  };
  const copyLink = async () => {
    const u = found().url;
    if (!u) return;
    try {
      await navigator.clipboard.writeText(u);
      toast("Link copied");
    } catch {
      x.say("Could not copy. Select the link, then copy it.");
    }
  };
  x.use({
    fail: failSays,
    expired: out,
    act: () =>
      x.stage() === "expired"
        ? {
            label: link ? "Get a new phrase" : linkOnly() ? "Get a new link" : "Get a new code",
            on: open,
          }
        : working(x)
          ? paste.sent() || !found().url
            ? null
            : (paste.act() ?? { label: opens(went()), icon: "i-open", on: visit })
          : x.stage() === "failed"
            ? { label: "Try again", on: open }
            : { label: link ? "Get a phrase" : page ? "Get sign-in link" : "Get a code", on: open },
    // While it waits, it can always be stopped: the sign-in ends on the machine too. It stands in for Cancel then.
    alt: () => (working(x) ? waits.stop : null),
    replacesCancel: () => working(x),
    // As a QR's sheet does: once the code or the link is shown, what it waits on sits at the foot's start (desktop and iPad),
    // across from Stop waiting; a phone says it under the code.
    // Short there: it shares the line with Stop waiting and Open again, and never wraps or is cut.
    status: () => (working(x) && ready() && !paste.sent() && !phone() ? <span class="um-int-foot-status">{waiting("Waiting…")}</span> : null),
  });
  /** What the sheet waits on once the code or the link is shown: the member, at the vendor's page. */
  const waiting = (words = "Waiting for approval…") => (
    <>
      <Spin label="Waiting for approval" />
      <span>{words}</span>
    </>
  );
  /** The page to enter the code on, as a link: it opens outside Pill, `https` alone. */
  const site = () => siteOf(found().url);
  /** How long it lasts, on the end edge of the line under it: only where the sign-in said, never a guess (Heroku's is 10 minutes). */
  const lasts = () => (
    <Show when={found().expiresIn !== undefined}>
      <p class="um-int-say">
        Expires in <span class="um-int-clock">{clock(left())}</span>
      </p>
    </Show>
  );
  return (
    <Show when={x.stage() !== "expired"} fallback={x.Can()}>
      {/* What the way asks for, until its code or link is shown: then that is the one thing to look at. */}
      <Show when={!ready()}>{f.el()}</Show>
      <Show when={waits.long()}>
        <Note>{`${cap(x.hostName())} has not handed the ${word} over yet. If ${who} shows it on ${x.hostName()}'s own screen, ${does()} it there, or stop waiting and try again.`}</Note>
      </Show>
      <Show when={found().code}>
        {(c) => (
          <>
            <div class="um-int-code" role="group" aria-label={link ? `Phrase for ${x.entry.name}` : `Code for ${x.entry.name}`}>
              <code class="um-int-code-v">{c()}</code>
              <Btn icon="i-copy" onClick={() => void copy()}>
                {link ? "Copy phrase" : "Copy code"}
              </Btn>
            </div>
            {/* Where it goes on the start edge, how long it lasts on the end edge: two facts, never one sentence. */}
            <div class="um-int-code-m">
              <p class="um-int-say">
                <Show when={site()} fallback={`${cap(does())} it on ${x.entry.name}'s sign-in page`}>
                  {cap(does())} it at{" "}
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
                    {site()}
                  </a>
                </Show>
              </p>
              {lasts()}
            </div>
          </>
        )}
      </Show>
      {/* A page and no code: its address where a code would be, whose site it is told whole and the rest cut to fit. */}
      <Show when={linkOnly() && found().url}>
        {(u) => (
          <>
            <div class="um-int-code" role="group" aria-label={`Sign-in link for ${x.entry.name}`}>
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
                Copy link
              </Btn>
            </div>
            <div class="um-int-code-m">
              <p class="um-int-say">{away() ? `Approve access on ${x.hostName()}'s network` : "Approve access in your browser"}</p>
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
              <p class="um-int-say">{link ? `Pill asks ${who} for a verification phrase, which you approve on its sign-in page.` : `${who} only accepts approval from the same network as ${x.hostName()}.`}</p>
            </Show>
            {f.can()}
          </>
        }
      >
        {/* Until it comes, the wait is the stage's one object; once it is shown, the foot says it (a phone: here). */}
        <Show when={ready()} fallback={<SettingUp x={x}><Wait>{link ? `Getting a verification phrase from ${who}.` : page ? `Getting a sign-in link from ${who}.` : `Getting a code from ${who}.`}</Wait></SettingUp>}>
          <Show when={phone() && !paste.sent()}>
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
  const test = () => {
    if (!f.check()) return;
    void x.run({ secrets: f.secrets, clear: f.clear, account: f.account, fail: f.failSays });
  };
  const f = useInputs(x, { onEnter: test });
  x.use({
    fail: f.failSays,
    act: () => (working(x) ? null : { label: f.has ? "Test and connect" : "Connect", on: test }),
  });
  return (
    <>
      {f.el()}
      <Show when={working(x)} fallback={f.can()}>
        <SettingUp x={x}>
          <Wait label="Testing">{f.testSays()}</Wait>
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
const machineWord = (os: string): string => (os === "macOS" ? "Mac" : `${os} machine`);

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
  const where = () => (fits() ? x.hostName() || `this ${needs()}` : `a ${needs()}`);
  /** The pasted way, where the member may change to it and it works on the machine chosen. */
  const other = () => x.open().find((w) => w.id !== x.provider && !importsLocally(w) && wayFits(w, os()));
  const connect = () => {
    if (!fits() || working(x)) return;
    setPhase("import");
    void x.run({ imports: true, phase: setPhase, fail: () => `${app} did not connect.` });
  };
  x.use({
    fail: () => `${app} did not connect.`,
    act: () => (working(x) ? null : { label: x.again ? `Refresh from ${app} app` : `Connect from ${app} app`, on: connect, disabled: !fits() }),
    // The pasted way, one press away where this one cannot run or did not: never while it reads.
    alt: () => {
      const o = other();
      return o && !working(x) && (!fits() || x.stage() === "failed") ? { label: `Use ${o.name ?? "another way"}`, on: () => x.pick(o.id ?? "") } : null;
    },
  });
  return (
    <>
      <div class="um-int-group um-int-import" inert={working(x) || undefined}>
        <Facts
          label={`What ${x.entry.name} reads`}
          facts={[
            { k: "Source", v: `${app} app on ${where()}` },
            { k: "Stored", v: `Sealed on ${where()}` },
            { k: "Access", v: "Read-only", ...(reads ? { help: reads } : {}) },
            ...(x.again?.account_label ? [{ k: "Account", v: x.again.account_label }] : []),
            ...(fits()
              ? []
              : [{ k: "Status", v: <Chip class="um-int-needs">{`Needs a ${needs()}`}</Chip>, help: other() ? `Pick a ${needs()} in ${x.remote ? "Sign-in kept on" : "Runs on"}, or use ${other()!.name}` : `Pick a ${needs()} in Runs on` }]),
          ]}
        />
      </div>
      <Show when={working(x)}>
        <SettingUp x={x}>
          <Wait label={phase() === "test" ? "Testing" : "Reading"}>{phase() === "test" ? `Syncing your ${app} account, read-only` : `Reading your sign-in from ${app} on ${where()}`}</Wait>
        </SettingUp>
      </Show>
    </>
  );
}

// ------------------------------------------------------------------ session_vault: signed in, unlocked per lease in Inbox

/** What unlocks a vault, in words: an unlock token where it hands back a token (`BAO_TOKEN`), else its master password. */
export const vaultWord = (sessionEnv: string | undefined): string => (/TOKEN/i.test(sessionEnv ?? "") ? "Unlock token" : "Master password");

/** What the sheet says where the hub does not offer the unlock per lease (`vault_lease`): as it did before there was one. */
export const vaultCannot = (name: string, word: string): string => `Pill never keeps your ${word.toLowerCase()}, and cannot unlock ${name} from here yet. Until it can, agents cannot read from it.`;

/**
 * A vault's sign-in (6.2): only what the manifest declares (Bitwarden's server, its API key's client_id and its
 * client_secret; OpenBao's address and namespace), handed over as any other key is, then its own login and its test.
 * Nothing is sent that the manifest does not name: no unlock time among its fields, and no master password at all.
 * How the vault opens after is one fact: `Unlocks`, `Per lease in Inbox`. OpenBao may be given a token to check the
 * address with, once: `Not saved`, emptied as the sign-in starts (and when the sheet goes), sent once to its machine's
 * check, never kept. Both wait for the hub's word (`vault_lease`); without it the sheet says it cannot unlock yet.
 */
function VaultKind(p: { x: Setup }): JSX.Element {
  const x = p.x;
  const vault = (x.way.vault ?? {}) as { session_env?: string };
  const word = vaultWord(vault.session_env);
  // Where it is not offered the verify token is never asked for, nor read: a hub from before would drop it and say the
  // check passed.
  const offered = () => hasFeature("vault_lease");
  const tokenVault = word === "Unlock token";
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
    // Signing in again is the sign-in; a vault is never unlocked here: it unlocks per lease in Inbox.
    act: () => (working(x) || (x.again && x.again.auth_state === "locked") ? null : { label: x.again ? "Sign in again" : "Sign in", on: signIn }),
  });
  const server = () => x.values().server ?? x.values().address ?? "";
  const verifyId = `um-int-vt-${x.entry.id}`;
  return (
    <>
      <div class="um-int-group" inert={working(x) || undefined}>
        <Show when={x.again} fallback={f.el()}>
          <Facts facts={[...(server() ? [{ k: "Server", v: <code>{server()}</code> }] : []), ...(x.again?.account_label ? [{ k: "Account", v: x.again.account_label }] : [])]} />
          <Show when={x.again?.auth_state !== "locked"}>{f.el()}</Show>
        </Show>
        <Show when={tokenVault && offered() && x.again?.auth_state !== "locked"}>
          <div class="um-int-f um-secret um-int-vt">
            <span class="um-int-k" id={verifyId}>
              Verify token (optional) <span class="u-chip">Not saved</span>
            </span>
            <SealedSecretField name={`Verify token for ${x.entry.name}`} id={`${verifyId}-f`} busy={working(x)} handleRef={(h) => (verify = h)} />
          </div>
        </Show>
        <Show when={offered()} fallback={<Note>{vaultCannot(x.entry.name, word)}</Note>}>
          <Facts facts={[{ k: VAULT_UNLOCKS.k, v: VAULT_UNLOCKS.v }]} />
        </Show>
        {f.can()}
      </div>
      <Show when={working(x)}>
        <SettingUp x={x}>
          <Wait label="Testing">{f.testSays()}</Wait>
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
 * The loopback port a hosted sign-in or a program's own comes back to, as far as the sheet can tell before it starts:
 * the one its manifest pins, else the one an address is pasted back from (`any`: the hub moves it where the vendor's
 * client may be sent to another). None where the hub takes the return itself, or a port the hub lets no caller name.
 */
export function listenAt(way: RawWay, cli: boolean, hubOrigin: string | undefined): { host: "127.0.0.1" | "localhost"; port: number; any?: boolean } | null {
  const pinned = cli ? undefined : way.remote_mcp_oauth?.redirect_uri;
  const to = pinned ?? (cli ? cliRedirect(way, hubOrigin, REMOTE_MCP_CALLBACK_PATH) : hubOrigin ? "" : REMOTE_MCP_PASTE_REDIRECT);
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
 */
export function RemoteKind(p: { x: Setup; cli?: boolean }): JSX.Element {
  const x = p.x;
  const cli = !!p.cli;
  // A program's own sign-in names the way chosen (Google, Outlook); a hosted server, its vendor.
  const who = cli ? x.who : x.vendor;
  const out = "The sign-in ran out.";
  const lost = "Pill could not reach the hub. Try again.";
  const [started, setStarted] = createSignal<RemoteMcpOauthStarted | null>(null, { ownedWrite: true });
  const [pasting, setPasting] = createSignal(false, { ownedWrite: true });
  const [pasted, setPasted] = createSignal("", { ownedWrite: true });
  const [miss, setMiss] = createSignal("", { ownedWrite: true });
  const [sending, setSending] = createSignal(false, { ownedWrite: true });
  let field: HTMLElement | undefined;
  let flow: RemoteMcpOauthWait | undefined;
  let unlisten: (() => void) | undefined;
  /** Whether the hub catches returns (`feat:oauth_loopback_capture`): without it the sheet is as it was before. */
  const auto = () => captureOffered() === true;
  const [catching, setCatching] = createSignal<Catching | null>(null, { ownedWrite: true });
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
  /** The vendor's page was opened: only then is there something to approve. */
  const [opened, setOpened] = createSignal(false, { ownedWrite: true });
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
  /** Ends the sign-in waited on, on the hub too, and stops listening for the callback. */
  const drop = () => {
    const f = flow;
    flow = undefined;
    unlisten?.();
    unlisten = undefined;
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
    x.to("failed", words === lost || words === NOT_APPROVED ? words : x.saidAs(reason, words));
    takeBack();
  };
  /**
   * Hands this device's own catch to the hub, as a pasted address is. Refused, the sign-in is over: a code goes to the
   * vendor once. One finished by another way back meanwhile is no refusal, and the poll says how it ends, in time.
   */
  const handOver = async (w: RemoteMcpOauthWait, address: string) => {
    note({ finishing: true });
    const said = await w.finish(address);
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
    failed(said, said === lost ? lost : undefined);
  };
  /** A catcher that is only starting is waited on for so long, each time one starts. */
  const boundStarting = () => {
    note({ slow: false });
    clearTimeout(slowly);
    slowly = setTimeout(() => note({ slow: true }), STARTING_MOST_MS);
  };
  /** What the hub says of the member's machines, on its feed or, `again` each time it is asked, in a poll. */
  const hearHub = (w: RemoteMcpOauthWait, hub: string | undefined, again: boolean) => {
    if (flow !== w || (again && catching()?.hub === hub)) return;
    note({ hub, slow: false });
    if (hub === "starting") boundStarting();
    if (hub === "listening" && !browsesElsewhere()) clock.begin();
    // Caught by one of the member's machines: the poll finishes it.
    if (hub === "caught" && !again) w.poke();
  };
  /** Listens on this device, where it can. True once the device has opened the vendor's page itself. */
  const catchHere = async (w: RemoteMcpOauthWait, at: Loopback, s: RemoteMcpOauthStarted): Promise<boolean> => {
    const say = (word: OwnWord, query?: string) => {
      if (flow !== w) return;
      note({ own: word });
      if (word === "listening") clock.begin();
      // Its page closed under it: there is nothing to wait a minute for.
      if (word === "cancelled") clock.now();
      if (query) void handOver(w, returnedTo(at, query));
      // Its time is the hub's own: asked at once, the sheet goes to where one that ran out does.
      if (word === "timeout") w.poke();
    };
    catcher = catchReturn(getPlatform(), at, s.expires_in_secs * 1000, say, s.authorize_url);
    boundStarting();
    return pageIsUp(await catcher.started) && getPlatform().oauthCaptureOpens === true;
  };
  /** The vendor's page once more: over the app, listening afresh, where the device opens it itself. */
  let opening = false;
  const openAgain = async () => {
    // A second press while the first is on its way: one catcher at a time has the port.
    if (opening) return;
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
    if (s && c && w && getPlatform().oauthCaptureOpens === true) {
      const was = catcher;
      catcher = undefined;
      await was?.stop();
      if (flow !== w) return;
      if ((await catchHere(w, c.at, s)) || flow !== w) return;
    }
    openOut(s?.authorize_url);
  };
  const go = async () => {
    if (!f.check()) return;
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
      setCatching(null);
      setLanded(false);
      setLate(false);
      setOpened(false);
      x.to("working");
      const gen = x.gen();
      // Setting up from the press on, a take-back still going included, as the sheet's own run is.
      if (cli) x.settingUp();
      await back;
      if (!x.live(gen)) return;
      // A program's own sign-in: the program on the chosen machine (found there already, or added), every time, so a
      // profile moved over from a hosted server's sign-in (no machine, no program) is put right by "Sign in again".
      if (cli) {
        const added = await x.install();
        if (!x.live(gen)) return;
        if (added) return void x.to("failed", added);
      }
      const k = await x.connection();
      if (!x.live(gen)) return;
      if ("reason" in k) return void x.to("failed", k.reason);
      if (cli && !x.conn()?.default_node_id && x.host()) {
        const placed = await updateConnection({ connection: k.id, default_node: x.host() });
        if (!x.live(gen)) return;
        if (!placed.ok) return void x.to("failed", x.words(placed.reason, `${x.entry.name} could not be kept on ${x.hostName()}.`));
      }
      const made = await x.profile();
      if (!x.live(gen)) return;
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
      const wants = auto() ? listenAt(x.way, cli, hubCallbackOrigin()) : null;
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
      const sent = remoteMcpOauthStart({ integration: x.entry.id, profile: made.id, provider: x.provider || undefined, fields, secrets: startSecrets, tier: x.level(), origin: hubCallbackOrigin(), redirectPort });
      const a = await sent;
      if (!x.live(gen)) return void (a.ok && remoteMcpOauthCancel(a.output.flow_id));
      if (!a.ok) {
        x.to("failed", remoteStartWords(a.reason, { who, ownClient: !!x.way.remote_mcp_oauth?.client_id, subdomain: subdomain() }, `${who}'s sign-in could not start.`));
        return takeBack();
      }
      const s = a.output;
      const at = auto() && s.callback_mode === "paste" ? loopbackOf(s.authorize_url, s.redirect_uri) : null;
      if (at) setCatching({ at, own: without });
      setStarted(s);
      setPasting(s.callback_mode === "paste");
      const w: RemoteMcpOauthWait = waitRemoteMcpOauth(s.flow_id, undefined, s.expires_in_secs, (hub) => hearHub(w, hub, true));
      flow = w;
      unlisten = onRemoteMcpCallback(w.poke);
      if (at) unlisten = both(unlisten, onFlowCapture(s.flow_id, (said) => hearHub(w, said.state, false)));
      // Listening, or known not to be, before the page opens.
      const up = !!at && !without && (await catchHere(w, at, s));
      if (!x.live(gen)) return;
      if (!up) openOut(s.authorize_url);
      setOpened(true);
      clock.again();
      const end = await w.done;
      if (flow === w) drop();
      if (!x.live(gen) || end.state === "cancelled") return;
      if (end.state === "expired" || end.state === "failed") {
        if (end.state === "expired") x.to("expired");
        // Their own no needs no Details: the hub's words only say it again.
        else return failed(end.reason, end.away ? lost : undefined);
        return takeBack();
      }
      // Signed in, by the address pasted or the vendor's own way back: nothing is left to paste while it is finished,
      // and an address refused before it is put right.
      setSending(true);
      setMiss("");
      setLanded(true);
      if (cli) {
        // The hub handed the machine its token: the program's own test, there.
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
    }
  };
  const toField = () => field?.querySelector("input")?.focus({ preventScroll: true });
  const paste = async () => {
    const url = pasted().trim();
    const wrong = auto() ? linkMiss(url, started()?.redirect_uri) : url ? "" : "Paste the whole address from the address bar.";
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
      const at = document.activeElement;
      if (!at || at === document.body) toField();
    });
  };
  // As PasteKind's: the address is pasted at once, and a phone's keyboard is not raised over the page it leaves for.
  // As it comes to be asked for, never each time how the return stands is said again: an effect never compares.
  let wasAsking = false;
  createEffect(asks, (now) => {
    const comes = now && !wasAsking;
    wasAsking = now;
    if (comes && !phone()) requestAnimationFrame(toField);
  });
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
      <SetupGuide x={x} redirects={redirects()} />
      <Show when={!x.entry.setupStepItems.some((s) => s.copy === REDIRECT)}>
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
   * Where the client the member makes must let the vendor send them back: the address the manifest pins, which is the
   * one the hub sends; else the hub's own callback on a line straight to it, and the loopback address pasted back from
   * anywhere else. None where the member makes no client (the hub registers its own, or the vendor hands its one out:
   * Personio, ShipHero): there is nowhere to put it. Nor where the page makes the app with nothing left to register
   * (`readyMade`), or the app is made already with the address pinned on it. One the hub works out (Zoho Cliq, Email)
   * changes with the screen the member signs in from, so it is shown each time.
   */
  const redirects = (): string[] => {
    if (made && hasGuide && !cli && !!x.way.remote_mcp_oauth?.redirect_uri) return [];
    // A Desktop client takes any loopback address as it is: Google's page has no field to put one in (`readyMade`).
    if (cli && pagesOf(x.way).some((u) => readyMade(u, undefined))) return [];
    // A program's own sign-in: the one address the hub sends (`oauth_pkce::redirect_for`), never one it does not.
    if (cli) return brokered(x.way) ? [] : [cliRedirect(x.way, hubCallbackOrigin(), REMOTE_MCP_CALLBACK_PATH)];
    const spec = x.way.remote_mcp_oauth;
    const pages = pagesOf(x.way);
    if (!spec?.client_id || !pages.length || pages.some((u) => readyMade(u, spec.redirect_uri))) return [];
    if (spec.redirect_uri) return [spec.redirect_uri];
    const hub = hubCallbackOrigin();
    return [...(hub ? [`${hub}${REMOTE_MCP_CALLBACK_PATH}`] : []), REMOTE_MCP_PASTE_REDIRECT];
  };
  const Redirects = () => (
    <Show when={redirects().length}>
      <div class="um-int-f" data-k="redirect">
        <span class="um-int-k">{redirects().length === 1 ? "Redirect URI" : "Redirect URIs"}</span>
        <For each={redirects()}>{(r) => <CopyRow value={r} label={redirects().length === 1 ? "Copy redirect URI" : `Copy redirect URI ${r}`} say={x.say} />}</For>
        <Show when={redirects().length > 1}>
          <p class="u-field-h">Allow each in your app's settings.</p>
        </Show>
        <Show when={made && hasGuide}>
          <p class="u-field-h">Add it to your app if it is not listed there.</p>
        </Show>
      </div>
    </Show>
  );
  x.use({
    fail: () => couldNotFinish(who),
    expired: () => out,
    cancel: drop,
    act: () => {
      if (working(x)) {
        const s = started();
        if (!s) return null;
        // A bounce has nothing to paste: its page once more is the one next step.
        if (helping() && bounces()) return { label: "Open the page again", icon: "i-open", on: () => void openAgain() };
        // While the address is asked for, handing it over is the one next step; the page is one press away under the field.
        if (asks() || helping())
          return {
            label: "Finish",
            on: () => void paste(),
            get busy() {
              return sending();
            },
          };
        // Its return is here: there is nothing left to do at the vendor.
        const { phase } = view();
        if (phase === "finishing") return null;
        if (phase === "ended") return { label: "Try again", on: () => void go() };
        // While one listens, the page is open and nothing has to be pressed here.
        return { label: "Open the page again", icon: "i-open", quiet: phase === "starting" || phase === "listening", on: () => void openAgain() };
      }
      if (x.stage() === "failed" || x.stage() === "expired") return { label: "Try again", on: () => void go() };
      return { label: auto() ? `Connect ${who}` : `Continue to ${who}`, icon: "i-open", on: () => void go() };
    },
    // While it waits, it can always be stopped: the sign-in ends on the hub too. It stands in for Cancel then.
    alt: () => {
      if (!working(x)) return null;
      if (helping()) return { label: "Keep waiting", on: turnBack };
      return {
        label: "Stop waiting",
        on: () => {
          drop();
          setSending(false);
          x.to("idle");
          // A create still on its way lands first and goes with the rest (`Setup.takeBack`).
          takeBack();
          x.say("Stopped waiting");
        },
      };
    },
    replacesCancel: () => working(x),
    over: () => (working(x) && helping() ? { title: helpTitle(bounces()), back: turnBack } : null),
  });
  /** Whether a return may still be caught: nothing is asked of the member meanwhile. */
  const waits = () => view().phase === "starting" || view().phase === "listening";
  /** The address pasted by hand, and the vendor's page once more. */
  const address = () => (
    <>
      {/* Enter finishes, as the primary does. */}
      <div
        ref={(el: HTMLElement) => (field = el)}
        onKeyDown={(ev: KeyboardEvent) => {
          if (ev.key !== "Enter" || ev.isComposing) return;
          ev.preventDefault();
          void paste();
        }}
      >
        <Field
          label={auto() ? "Link you landed on" : "Address you were sent to"}
          value={pasted()}
          onInput={(v) => {
            setPasted(v);
            setMiss("");
          }}
          type="url"
          mono
          placeholder={siteOf(started()?.redirect_uri) ? `Starts with ${siteOf(started()?.redirect_uri)}` : undefined}
          // Asked for by the hub, the browser is sent where nothing may answer: its error page is no failure.
          // While a return may still be caught, nothing has to be copied.
          hint={waits() ? undefined : started()?.callback_mode === "paste" ? `After you approve, the page may not load. Copy its ${auto() ? "link" : "address"} from the address bar.` : "Copy it from the address bar after you approve."}
          error={miss() || undefined}
          disabled={sending()}
        />
      </div>
      <div class="um-int-f">
        <Btn icon="i-open" onClick={() => void openAgain()}>
          Open the page again
        </Btn>
      </div>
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
                This server runs outside Pill
                <Show when={host()} fallback={subdomain() ? " at your company's own address" : ""}>
                  {" at "}
                  <code>{host()}</code>
                </Show>
                , so Pill cannot inspect its code.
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
            {f.can()}
            {/* A profile signed in again draws no Can do row, so nothing here for the line to qualify. */}
            <Show when={!cli && !x.again && toolAnnotationsReadOnly(x.way) && x.level() === "read_only"}>
              <p class="u-field-h um-int-ro-note">Sign-in may ask for write access. Pill blocks writes.</p>
            </Show>
          </div>
        </>
      }
    >
      {/* Until the vendor's page is open (a take-back still going, the start on its way) there is nothing to approve. */}
      <Show when={!auto()}>
        <SettingUp x={x}>
          <Wait>{started() ? `Waiting for you to approve in ${who}.` : `Waiting for ${who}.`}</Wait>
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
          }}
          error={miss()}
          busy={sending()}
          onOpen={() => void openAgain()}
          onFinish={() => void paste()}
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
                  <Wait quiet>{view().phase === "finishing" ? `Connecting to ${who}` : opened() ? "Waiting for sign-in" : `Waiting for ${who}`}</Wait>
                </Show>
                <Show when={chipOf(view())}>{(word) => <Chip>{word()}</Chip>}</Show>
              </div>
              <Show when={offersHelp(view())}>
                <NotWorking shown={late() && !asks()} onClick={() => setTurned(true)} />
              </Show>
            </div>
            <Show when={asks()}>{address()}</Show>
          </div>
        </SettingUp>
      </Show>
      <Show when={started() && !auto()}>
        <Show
          when={pasting()}
          fallback={
            <div class="um-int-f" data-k="paste">
              <WayLine words="Paste address instead" onPick={() => setPasting(true)} />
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
    setAdding(true);
    setWhy("");
    x.say(`Adding ${tool.name}`);
    const a = await x.whileInstalling(tool.name, () => install(tool.id, x.host()));
    const made = a.ok ? await connect({ integration_id: tool.id, default_node: x.host() }) : undefined;
    const k = made ?? a;
    // Made by this press (none was there as it began): this sheet's to take back if it is called off.
    if (made?.ok && asked) addedHere = made.output.id;
    if (!x.live(gen)) return;
    setAdding(false);
    // The install's failure is the tool's own (npm's reason); a refused connect is the hub's.
    if (!k.ok) return void setWhy((a.ok ? x.words : x.toolWords)(k.reason, `${tool.name} could not be added to ${x.hostName()}.`));
    x.say(`${tool.name} added to ${x.hostName()}`);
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
    expired: () => "This sign-in ran out.",
    kept: () => "Your session is kept there, encrypted. The key never leaves that machine.",
    last: () => (away() && x.host() ? <Note>{`Open Pill on ${x.hostName()} to sign in to ${x.who}.`}</Note> : null),
    // Not over a sign-in or an add begun before the window was narrowed to a phone's width: closing calls that off.
    onlyCloses: () => away() && !working(x) && !adding(),
    // Called off before it was done: the companion added for it goes first, then what the sheet made for itself.
    cancel: () => takeBackAdded(addedHere, disconnect),
    act: () => (working(x) || adding() || away() ? null : !has() && tool ? { label: `Add ${tool.name}`, on: () => void add() } : { label: "Open sign-in window", icon: "i-open", on: open }),
  });
  return (
    <Show when={!working(x)} fallback={<SettingUp x={x}><Wait>{x.here() ? "Waiting for you to finish in the browser window." : `Waiting for you to sign in on ${x.hostName()}.`}</Wait></SettingUp>}>
      <Show when={!away() && asked && tool}>
        {(t) => (
          <LRows label="What it needs first">
            <LRow name={t().name} line="Opens the window and keeps the session" value={has() ? "Added" : adding() && !x.installSlow() ? <Spin label="Adding" /> : undefined} fault={!!why()} />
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
          <p class="um-int-say">{x.here() ? "A browser window opens here. Sign in as you would in any browser." : `A browser window opens on ${x.hostName()}'s screen. Sign in there as you would in any browser.`}</p>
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
              <Spin label="Setting up" />
              <span>Setting up…</span>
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
  const dead = "The code stopped refreshing.";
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
        if (f.qr && (f.qr !== was.qr || f.qrSeq !== was.qrSeq)) x.say("New code");
      },
      fail: () => `${app} did not finish linking.`,
    });
  };
  /** What to do with it, said once under the plate: a phone cannot scan its own screen (Ruling 6). */
  const scan = () => (phone() ? `Open this on another screen to scan with ${app}` : `Scan with ${app} on your phone`);
  /** Where the code goes on the phone, where the manifest names a fixed place for it (`auth.scan_hint`). No line else. */
  const where = (x.way.scan_hint ?? "").trim();
  const waiting = () => (
    <>
      <Spin label="Waiting" />
      <span>Waiting for scan…</span>
    </>
  );
  x.use({
    fail: () => `${app} did not finish linking.`,
    expired: () => dead,
    act: () => (working(x) ? null : x.stage() === "expired" ? { label: "Show a new code", on: show } : { label: "Show a QR code", on: show }),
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
                <span>Stopped waiting.</span>
              </div>
            </Show>
            <p class="um-int-say">{phone() ? `Open this on another screen to scan the QR code with ${app}.` : `Scan a QR code with ${app} on your phone to link your account.`}</p>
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
                  <Spin label="Waiting" />
                  <span>Generating QR code…</span>
                </div>
              }
            >
              {(q) => <QrPlate qr={q()} label={`QR code to link ${app}`} />}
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
        <Note>{`${cap(x.hostName())} has not handed the code over yet. If it shows on ${x.hostName()}'s own screen, scan it there, or stop waiting and try again.`}</Note>
      </Show>
    </>
  );
}

// ------------------------------------------------------------------ Telegram: a QR, or a phone number and code

/** What stops a phone number before it is sent, as the hub checks it (`owner_step_input_check`); "" when it is fine. */
export function phoneMiss(v: string): string {
  const said = v.trim();
  if (!said) return "Type your phone number.";
  const digits = said.replace(/\D/g, "").length;
  return /^\+?[\d ().-]+$/.test(said) && digits >= 5 && digits <= 20 ? "" : "Type your number with its country code.";
}

/** What stops an answer to a prompt before it is sent; "" when it is fine. */
export const promptMiss = (kind: StepPrompt["kind"], v: string): string => (kind === "phone" ? phoneMiss(v) : /[\r\n]/.test(v.trim()) ? "That is more than one line." : v.trim() ? "" : kind === "code" ? "Type the code." : "Type your password.");

/** What is said over a password: why it is asked for, and the account's own hint, which stays there when one is wrong. */
export const passwordSays = (hint: string | undefined): string => (hint ? `Two-step verification. Your hint: ${hint}` : "Two-step verification is on for this account.");

/** Where Telegram's own scanner is, on the phone: one step after another. */
const SCANNER = ["Settings", "Devices", "Link Desktop Device"];

/** What to do on the phone, then where: the same two lines before the QR is drawn and under it. */
function ScanWith(p: { lead: string }): JSX.Element {
  return (
    <div class="um-int-tg-how">
      <p class="um-int-qr-lead">{p.lead}</p>
      <p class="um-int-tg-path">
        <For each={SCANNER}>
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
      ? { lead: `Update Pill on ${x.hostName()}`, sub: `QR code and phone sign-in need a newer version there.${pasted ? ` ${cap(an(pasted))} ${pasted} works now.` : ""}` }
      : { lead: `Not available on ${x.hostName()}`, sub: `Pill there was built without ${app} sign-in. Install an official build${pasted ? `, or use ${an(pasted)} ${pasted}` : ""}.` };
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
  const waits = useStoppable(x, () => !!found().qr || !!found().prompt || checking(), () => {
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
    void send(q, value);
  };
  const says: Readonly<Record<StepPrompt["kind"], string>> = { phone: "Enter your phone number", code: "Enter the code", password: "Enter your cloud password" };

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
      phase: (at) => at === "test" && setChecking(true),
      // A new profile goes back when its check fails, and its session is left in Telegram; one signed in again keeps it.
      untested: x.again ? undefined : () => `${app} still lists this sign-in: to end it, open Settings, Devices in ${app}.`,
      found: (next) => {
        const was = found();
        setFound(next);
        const fresh = !!next.qr && (next.qr !== was.qr || next.qrSeq !== was.qrSeq);
        if (fresh || next.expiresIn !== was.expiresIn) setBorn(Date.now());
        if (fresh) x.say("New code");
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

  const fail = () => `${app} did not finish signing in.`;
  x.use({
    fail,
    expired: () => (mode() === "qr" ? "The code stopped refreshing." : "The sign-in ran out of time."),
    act: () => {
      // Nothing to sign in with there: the other way in is the one thing to do.
      if (without()) return other() ? { label: useWay(other()!), on: () => x.pick(other()!.id!) } : null;
      const q = prompt();
      if (q) return { label: q.kind === "phone" ? "Send code" : "Continue", on: submit, disabled: busy() };
      if (working(x)) return null;
      return mode() === "phone" ? { label: "Send code", on: () => start() } : { label: x.stage() === "expired" ? "Show a new code" : "Show a QR code", on: () => start() };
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
    return w ? <WayLine words={`${useWay(w)} instead`} onPick={() => x.pick(w.id!)} /> : null;
  };

  /** What it waits on now, in a word or two; "" while it waits on the member's typing. */
  const waitsOn = () => (!working(x) || checking() ? "" : x.installing() ? (mode() === "phone" && !x.installSlow() ? "Setting up" : "") : live() ? "Waiting for scan" : busy() && asked() !== "phone" ? "Checking" : numberShown() && (!prompt() || busy()) ? "Asking for a code" : "");
  const waiting = () => (
    <>
      <Spin label="Waiting" />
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
            if (k.key !== "Enter" || k.isComposing) return;
            k.preventDefault();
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
          <span>Stopped waiting.</span>
        </div>
      </Show>
      <Show when={modes.length > 1 && !without() && !checking() && asked() !== "password"}>
        <Seg
          label="Sign in with"
          value={mode()}
          options={modes.map((m) => ({ value: m, name: m === "qr" ? "QR code" : "Phone & code" }))}
          onChange={swap}
        />
      </Show>
      <Show when={checking()}>
        <Wait>Signed in. Checking your account.</Wait>
      </Show>
      <Show when={mode() === "qr" && !working(x) && !without()}>
        <Show when={phone()} fallback={<ScanWith lead={`Open ${app} on your phone`} />}>
          <div class="um-int-tg-how">
            <p class="um-int-qr-lead">{`Scan with ${app} on another device`}</p>
            <p class="um-int-tg-sub">{"To sign in on this one, use Phone & code."}</p>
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
                  <Spin label="Waiting" />
                  <span>Getting a code…</span>
                </div>
              }
            >
              {(q) => <QrPlate qr={q()} label={`QR code to link ${app}`} />}
            </Show>
          }
          words={() => (
            <>
              <ScanWith lead={phone() ? `Scan with ${app} on another device` : `Scan with ${app} on your phone`} />
              {/* Its place is kept from the start, so the sheet never grows as the first QR lands. */}
              <p class="um-int-tg-next">{!live() || !found().expiresIn ? "" : left() ? `New code in ${left()}s` : "Getting a new code…"}</p>
            </>
          )}
        />
      </Show>
      <Show when={numberShown()}>
        <Ask label="Phone number" value={number()} onInput={setNumber} error={wrong()} placeholder="+1 555 555 0100" hint="Include your country code." type="tel" inputmode="tel" autocomplete="tel" />
      </Show>
      <Show when={mode() === "phone" && x.installSlow()}>
        <SlowSetup x={x} />
      </Show>
      <Show when={asked() === "code"}>
        <Ask label="Code" value={typed()} onInput={setTyped} error={wrong()} hint={prompt()?.delivery} inputmode={/word|phrase/.test(prompt()?.delivery ?? "") ? "text" : "numeric"} autocomplete="one-time-code" />
      </Show>
      <Show when={asked() === "password"}>
        <div
          class="um-int-f um-secret"
          data-k="password"
          ref={(el) =>
            // One line: Enter does what the primary does.
            el.addEventListener("keydown", (ev) => {
              const k = ev as KeyboardEvent;
              if (k.key !== "Enter" || k.isComposing || (k.target as HTMLElement).tagName !== "TEXTAREA") return;
              k.preventDefault();
              submit();
            })
          }
        >
          <div class="um-int-tg-how">
            <span class="um-int-k">Cloud password</span>
            <p class="um-int-tg-sub">{passwordSays(prompt()?.hint)}</p>
          </div>
          <SealedSecretField
            name={`Cloud password for ${app}`}
            placeholder="Type your password"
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
            {wrong() || (phone() && busy() ? "Checking…" : "")}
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
  full_disk_access: { name: "Full Disk Access", pane: "Privacy & Security, Full Disk Access" },
  automation: { name: "Automation", pane: "Privacy & Security, Automation" },
  accessibility: { name: "Accessibility", pane: "Privacy & Security, Accessibility" },
  screen_recording: { name: "Screen Recording", pane: "Privacy & Security, Screen & System Audio Recording" },
  contacts: { name: "Contacts", pane: "Privacy & Security, Contacts" },
  calendars: { name: "Calendars", pane: "Privacy & Security, Calendars" },
  reminders: { name: "Reminders", pane: "Privacy & Security, Reminders" },
  photos: { name: "Photos", pane: "Privacy & Security, Photos" },
  camera: { name: "Camera", pane: "Privacy & Security, Camera" },
  microphone: { name: "Microphone", pane: "Privacy & Security, Microphone" },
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
  const probeFailed = () => `Couldn't check permissions for ${name} on ${x.hostName()}. Check again, or open ${name} there first.`;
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
    setAnswered(a.ok || isPermissionReason(a.reason));
    setNotAsked(false);
    setRefusal(a.ok ? "" : a.reason);
    if (!a.ok) {
      setAllowed(none());
      if (isNotInstalledReason(a.reason)) {
        setNotInstalled(true);
        setProbeError("");
        // Installed a moment ago and still not found: said once, never checked again in a loop.
        if (o.afterInstall) x.to("failed", `${name} was installed, but still could not be found on ${x.hostName()}.`);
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
    if (turned.length) x.say(turned.map((id) => `${permWords(id).name}, allowed`).join(". "));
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
    if (err) {
      setNotInstalled(true);
      x.to("failed", err);
      return;
    }
    if (x.stage() === "failed") x.to("idle");
    setNotInstalled(false);
    x.say(`${name} installed on ${x.hostName()}. Checking permissions.`);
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
      const plain = `System Settings did not open on ${x.hostName()}.`;
      return void setPaneError(/^Update Pill\b/.test(a.reason) ? x.words(a.reason, plain) : plain);
    }
    if (x.here()) x.say("System Settings is open.");
    else toast(`System Settings is open on ${x.hostName()}`);
  };
  const connectIt = () =>
    void x.run({
      step: "probe",
      account: () => (x.entry.local ? `${name} on ${x.hostName()}` : ""),
      fail: () => `${name} did not answer on ${x.hostName()}.`,
      // What is the machine's own has no account to name a profile after: it goes by the machine, and is not asked.
      made: () => ({ ...(x.entry.local ? { lead: "Connected to ", given: x.hostName() } : {}), ...(x.again ? { toast: `${name} is allowed again` } : {}) }),
    });
  // A press is never dropped for a check of the sheet's own on its way: only the press has macOS ask.
  const press = () => void probe({ ask: true, force: !asking() });
  const checkAgain: Act = { label: "Check again", on: press };
  const openIt = (): Act => ({ label: "Open Privacy & Security", on: () => void openPane(), disabled: opening() });
  /** Its check failed, and nothing is allowed or missing that the member could act on instead. */
  const stuck = () => !!probeError() && !ready() && !notInstalled();
  x.use({
    fail: () => `${name} did not answer on ${x.hostName()}.`,
    // A check that failed puts Check again first (the one thing that can move it on), never under a Connect held off.
    // Where macOS refused, its settings come before that, the one place the answer can be changed, until they did not
    // open from here (an older Mac's never do).
    act: () => (working(x) || installing() ? null : notInstalled() ? { label: "Install & check", on: () => void installAndCheck() } : notAsked() ? { label: "Allow access", on: press, disabled: asking() } : pane() ? (paneError() ? checkAgain : openIt()) : stuck() ? checkAgain : { label: "Connect", on: connectIt, disabled: !ready() }),
    alt: () => (working(x) || installing() || notAsked() || (stuck() && !pane()) ? null : notInstalled() ? checkAgain : ready() ? null : pane() && paneError() ? openIt() : checkAgain),
    // A phone's foot stacks: two buttons there. ×, a swipe and Escape still close.
    replacesCancel: () => phone() && !!pane(),
  });
  /** The check failed and said nothing of a permission: how they stand is not known, and the fault says what went wrong. */
  const unknown = () => stuck() && !answered();
  const where = () => {
    if (ready() || unknown()) return "";
    if (notInstalled()) return `Install ${name} on ${x.hostName()} to check its permissions.`;
    if (notAsked()) return asking() || x.here() ? "" : `macOS will ask on ${x.hostName()}.`;
    if (bare()) return `Change this on ${x.hostName()} itself, then check again.`;
    // A phone has a pane of the same name: from elsewhere, whose screen it opens on; and where it is, once it did not.
    if (pane()) return paneError() ? `On ${x.hostName()}: System Settings › Privacy & Security › ${permWords(pane()!).name}` : x.here() ? "" : `Opens System Settings on ${x.hostName()}.`;
    if (!x.here()) return `These are ${x.hostName()}'s own settings. Allow each one on its screen, in System Settings.`;
    return "Allow each one in System Settings. The sheet checks again by itself.";
  };
  /**
   * A permission's state, said on its row in a word. Only the one macOS refused needs access; another beside it was
   * never looked at. Never red: needing a permission is no fault (kit/permission.ts).
   */
  const permSays = (id: string) =>
    pane() && !allowed()[id] ? (PANES[id] === pane() || !refusal() ? <StateWord word={PLACE_WORDS.needs_permission} stands /> : AUTH_STATE_WORD.unchecked) : notAsked() ? PLACE_WORDS.unasked : notInstalled() ? "Install first" : allowed()[id] ? "Allowed" : unknown() ? AUTH_STATE_WORD.unchecked : answered() ? "Not allowed yet" : undefined;
  /** Its second line: what to do about the one refused; none where the pane does not list Pill Node yet. */
  const permLine = (id: string, at: string) => (notAsked() || pane() ? (PANES[id] === pane() ? step() || at : "") : at) || undefined;
  return (
    <Show when={!working(x)} fallback={<Wait>{`Checking ${name} on ${x.hostName()}.`}</Wait>}>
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
      <LRows label={`What ${name} needs on ${x.hostName()}`}>
        <Show when={notInstalled()}>
          <LRow name={name} line={`Tool on ${x.hostName()}`} value="Not installed" />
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
          <Wait label="Installing">{`Installing ${name} on ${x.hostName()}.`}</Wait>
        </SettingUp>
      </Show>
      {/* Said for a press, or before the first answer: a line that came and went at each 5s look moved the sheet. */}
      <Show when={checking() && !installing() && (asking() || !(answered() || notAsked() || probeError()))}>
        <Show when={asking() && notAsked()} fallback={<Wait label="Checking">{`Checking ${x.hostName()}.`}</Wait>}>
          <Wait label="Waiting">{`Waiting for your answer on ${x.hostName()}.`}</Wait>
        </Show>
      </Show>
      {x.Can()}
    </Show>
  );
}
