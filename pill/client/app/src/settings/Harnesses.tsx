// A harness's own page in Settings, Harnesses: how it gets in, what its sign-in has left, the version every node
// runs, and removing it. Claude Code, Codex and Antigravity run on their
// official account or on one API provider, chosen with a toggle; Pi runs on an API provider. Any of them may run on
// the workspace's pill-router instead, offered as a third choice while it is connected (or while the harness is on
// it). Muse Code and OpenCode have the same toggle: every account harness signs in once, at the hub (each node is
// granted only what the hub mints), never on each node as well. The choice is the hub's
// (`harness.set_auth`), and the page shows what the hub says it runs on now (`harness_auth` in `accounts.list`,
// harnessAuth.ts). Usage windows and banked resets belong to the account, so
// they are shown while the harness runs on it.

import { For, Show, createEffect, createMemo, createRoot, runWithOwner, createSignal, onCleanup as onCleanupArea } from "solid-js";
import type { JSX } from "@solidjs/web";
import { resetsOf } from "@pill/sync";
import type { Row } from "@pill/sync";
import { Select } from "../Select";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/solid/segmented-control";
import { plainWords } from "../shell/refusals";
import { useModel } from "../model";
import { Why, uid, useAct } from "./Form";
import { whereSays, AccountPanel, AddProviderFlow, ApiPicker, ModelsPanel, ProviderPage, UsageWindows, accountDiscovers, closeModels, links, providerLine, readAccounts, setModelsGo, startSignIn, subFor, useAuthOf } from "./Auth";
import { harnessItems } from "./Settings";
import { useSettings } from "./state";
import { fallbacksOf, fallbacksUpdate, pickFallback, unsent } from "./effortPick";
import type { FallbackSession, Picked } from "./effortPick";
import { autoOf, autoWords, catalogOf, isAuto, modelLabels, modelOf } from "./authModel";
import { choiceOf } from "../roles/Roles";
import { Picker } from "../thread/Picker";
import { chipSpeedWord } from "../kit/modelPick";
import { ModelPricesPart, priceFor } from "../usage/UsageSettings";
import { send, the, useHealth, useRow, useRows, useRowsLoaded } from "../sync";
import { hasFeature } from "../features";
import { onHubSwitch } from "../shell/hubSwitch";
import { Ic, Pg, cap, now, str } from "../ui";
import { Btn } from "../kit/Button";
import { toast } from "../kit/Toast";
import { Sheet as KitSheet } from "../kit/Sheet";
import { SetupWait } from "../kit/States";
import { Code } from "../kit/Code";
import { Row as LRow, Sec } from "../kit/Row";
import { Toggle } from "../kit/Field";
import { couldRun, hiddenFromHarness, nativeBound, offByDefault, pillRouterModelDefaultFor, routedModel, sourceKey } from "../thread/modelHarnesses";
import { PillRouterConnectPage, PillRouterHarnessPanel, PillRouterPage, usePillRouter } from "./PillRouter";
import { BankedRows } from "./Resets";
import { Confirm } from "./Overlay";

import { backgroundCompactionOn, codeModeOn } from "./authModel";
import type { HarnessVersions } from "./authModel";
import { clearsAny, harnessCascade, onlyIn } from "./harnessCascade";
import type { HarnessCascade } from "./harnessCascade";
import { machineAwayWord } from "./nodeStorageModel";
import { awaySaid, awayWord, backUp, machineHealth } from "./placesWords";
import { accountAlone, accountCapable, accountLabel, accountPageHarness, apiProvidersFor, harnessId, hasToggle, isApiProvider, offWords, ownSignInOnly, pillRouterCapable, pillRouterMeta, providerLabel, runsBare, setAuthArgs, signedIn, hadSignIn, isLeased, isLeasedSuperseded, LEASED_PROVIDER_LABEL, LEASED_WORDS, providerOf, namedAsProvider, pillRouterSwitches, pillRouterRoutable, runnable, harnessRowWords } from "./harnessAuth";
import { harnessSourcesTaken, isMultiSource, signInOf, sourceAuths, sourcesNow, waysKey } from "./harnessAuth";
import type { Auth, AuthMode } from "./harnessAuth";
import { SourceCount, SourceWords, SourcedModels, SourcesSection } from "./MultiSource";
import { PickModels } from "./PickModels";
import type { Picking } from "./PickModels";
import { picksModels } from "./picksModels";
import { connectProvider } from "./connectProvider";
import { customWhere } from "./addProvider";
import { SwitchSays, createModelSwitches } from "./modelSwitches";
import { VirtualRows, createFind } from "./virtualList";
import { EntryMeta } from "./EntryMeta";
import { originsOf, routedTo } from "./addModels";
import type { Origin } from "./addModels";
import type { Added } from "./addProvider";
import { routingRead, sourcesOn } from "./sourcesOn";
import "../i18n/catalogs/en/fleet";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import { factComma } from "./commas";
import { fullStop } from "../i18n/join";

/** Whether a sign-in has anything to show under Usage: its windows, or a banked reset still to be had. */
const hasUsage = (a: Row | null | undefined) => !!a && (((a.windows as unknown[] | undefined) ?? []).length > 0 || resetsOf(a, now()).length > 0);

/**
 * The side each harness's page shows while the member's pick waits on the hub: kept here, so a page left to add a
 * provider (the Add a provider flow takes the tab's place) comes back on the side it was on.
 */
const [picked, setPicked] = createSignal<Record<string, AuthMode>>({}, { ownedWrite: true });

/**
 * Each harness's last `harness.versions` entry, by its name lowercased: kept here like `picked`, so a page opened again
 * draws Behavior and Installation at once from the last answer, and never moves Installation and Remove down when the
 * read answers. The read still runs on each visit and its answer takes the place of the last.
 */
const [versionsSeen, setVersionsSeen] = createSignal<Record<string, KnownVersions>>({}, { ownedWrite: true });

/** What removing a harness from its page left, shown on its row in the list once the page has closed. */
const [removed, setRemoved] = createSignal<Record<string, string>>({}, { ownedWrite: true });
export const removedNote = (harness: string): string => removed()[harness] ?? "";
export const clearRemovedNote = (harness: string): void => void setRemoved((r) => (r[harness] === undefined ? r : { ...r, [harness]: "" }));

export function HarnessPage(props: { harness: string; label: string; accounts: Row[]; auth: Auth; pillRouter: Row | null; /** `workspace.routing`: each harness's own model switches, read by the pill-router panel's count. */ routing?: Row | null; row: Row | undefined; onAdd: () => void; onOpenPlaces: () => void; models?: JSX.Element; /** It may run on several sources at once, and the hub takes them (`harness.set_sources`). */ several?: boolean; /** Moves inside Settings (Settings 17's "Needs a newer Pill" leads to Updates); left out, that row leads nowhere. */ go?: ModelsGo }): JSX.Element {
  const auth = () => props.auth;
  const { why, busy, act } = useAct(() => t("settingsInline.form.notChanged"), (r) => plainWords(r, ""));
  // The side shown: the member's pick until the hub's answer agrees, else how it runs now. API with no provider
  // picked yet sends nothing: the picker under it does.
  const shown = () => picked()[props.harness] ?? null;
  const setShown = (mode: AuthMode | null) =>
    setPicked((all) => {
      const next = { ...all };
      if (mode) next[props.harness] = mode;
      else delete next[props.harness];
      return next;
    });
  const runsOn = (): AuthMode => (auth().mode === "pill_router" ? "pill_router" : auth().mode === "api" ? "api" : accountCapable(props.harness) ? "account" : "api");
  // pill-router is offered while it is connected, or while this harness is on it, whatever harness (one a member added
  // and put on it elsewhere included), so it can always be moved off it.
  const routerShown = () => auth().mode === "pill_router" || (pillRouterCapable(props.harness) && !!props.pillRouter);
  // One a member added whose settings never reach the gateway: its own sign-in alone, so no choice to make.
  const ownOnly = () => ownSignInOnly(props.harness, props.row?.settings);
  const stranded = () => ownOnly() && (auth().mode === "api" || auth().mode === "pill_router");
  const segmented = () => !ownOnly() && (hasToggle(props.harness) || routerShown());
  const side = () => shown() ?? runsOn();
  // The hub's answer changed (it took the pick, or another device changed it): what it runs on now is shown again.
  let last: AuthMode | null = null;
  createEffect(runsOn, (on) => {
    if (last !== null && on !== last) setShown(null);
    last = on;
  });
  // One change at a time: a second tap while the first is on its way would land out of order. Checked as plain
  // state too, so two taps in one tick are one.
  let sending = false;
  const choose = (mode: AuthMode) => {
    if (sending || busy() || mode === side()) return;
    // Back to the side it already runs on: nothing to send.
    if (mode === runsOn()) return void setShown(null);
    setShown(mode);
    const args = mode === "account" || mode === "pill_router" ? setAuthArgs(props.harness, mode) : null;
    if (!args) return;
    sending = true;
    void act("harness.set_auth", args)
      .then((ok) => (ok ? void readAccounts() : setShown(null)))
      .finally(() => (sending = false));
  };
  // Back on its own sign-in, from API or pill-router an older hub left it on.
  const ownSignIn = () => {
    const args = setAuthArgs(props.harness, "account");
    if (sending || busy() || !args) return;
    sending = true;
    void act("harness.set_auth", args)
      .then((ok) => ok && void readAccounts())
      .finally(() => (sending = false));
  };
  const pick = (provider: string) => {
    const args = setAuthArgs(props.harness, "api", provider);
    return args ? act("harness.set_auth", args) : Promise.resolve(false);
  };
  const current = () => {
    const a = auth();
    return a.mode === "api" ? a.name : "";
  };
  const account = () => {
    const a = auth();
    return a.mode === "account" ? a.account : null;
  };
  // The sign-in whose windows and resets show: while it runs on it, alone or beside its other sources.
  const usedAccount = () => {
    if (!props.several) return side() === "account" ? account() : null;
    return sourcesNow(props.harness, props.accounts, props.routing ?? null, auth()).account ? (signInOf(props.harness, props.accounts) ?? null) : null;
  };
  // On API with no provider it can run on: its turns are refused until another is chosen.
  // Only once the hub runs it on API: while a pick from pill-router to API waits, the API side says nothing of pill-router.
  const off = () => (stranded() || (side() === "api" && auth().mode === "api") ? offWords(props.harness, props.label, auth(), props.pillRouter, props.row?.settings, props.accounts) : "");
  const onRouter = () => side() === "pill_router" && (routerShown() || auth().mode === "pill_router");
  // On API where no provider can serve it (a harness with an account and no toggle, should one come): no picker, only its account.
  const stuck = () => side() === "api" && accountAlone(props.harness);
  const installed = () => !!props.row && props.row.state !== "available";
  // The harness's own name as the hub has it: what its commands and `harness.versions`' entry go by.
  const runName = () => str(props.row?.name) || props.harness;
  // `harness.versions`, read here once for Behavior and Installation alike, and again whenever its row changes. Answers
  // land in the order asked, and only on the harness they were asked for: a quick move to another harness never lays
  // the last one's answer over it. Kept by harness (`versionsSeen`): the last answer is drawn until this visit's lands.
  const known = () => {
    const name = runName().toLowerCase();
    const k = versionsSeen()[name];
    return k && str(k.harness).toLowerCase() === name ? k : undefined;
  };
  let versionsAsked = 0;
  createEffect(
    () => (installed() ? `${runName()}:${str(props.row?.version)}:${str(props.row?.state)}:${str(props.row?.rev)}` : ""),
    (key) => {
      const seq = ++versionsAsked;
      if (!key) return;
      const harness = runName().toLowerCase();
      try {
        the()
          .read<{ harnesses?: KnownVersions[] }>("harness.versions", {})
          .then((got) => {
            if (seq !== versionsAsked) return;
            const entry = (got.harnesses ?? []).find((h) => str(h.harness).toLowerCase() === harness);
            setVersionsSeen((all) => {
              const next = { ...all };
              if (entry) next[harness] = entry;
              else delete next[harness];
              return next;
            });
          })
          .catch(() => {});
      } catch {
        // No hub yet: Latest and the version set, and no Behavior.
      }
    },
  );
  const ids = { src: uid("hxs"), use: uid("hxu") };
  // Manage account: the account's own page (its account-wide models, usage and resets), where Settings can move.
  const manageAccount = props.go ? (name: string) => props.go!("models", ["provider", name]) : undefined;
  // On API with its provider there but switched off: the way to that provider's own page, where it is turned on again
  // (as a harness on pill-router offers pill-router's). Only while the cue says so.
  const offProvider = () => {
    const a = auth();
    // Not for one stranded there that runs on its own sign-in alone: its way back is Use its own sign-in, never the provider.
    return off() && !stranded() && a.mode === "api" && a.provider?.state === "off" ? str(a.provider.name) : "";
  };
  // Settings 7b: the harness's page is a ledger like every page of Models (section 7.12, "A page is a ledger"): its
  // source, its usage, its own switch for each model, Installation, and Remove last, alone.
  // `hx-page`, never `hx`: `.hx` is an ask's title-line end, drawn inline-flex by the board's sheet, and the page took
  // it whole (Usage shrank to 32px at 390, its reset rows spilling out; Chrome on the lockstep).
  return (
    <div class="u-set-col u-set-models u-set-harness acx hx-page">
      <Show when={props.several}>
        <SourcesSection harness={props.harness} label={props.label} accounts={props.accounts} auth={auth()} routing={props.routing ?? null} pillRouter={props.pillRouter} onAdd={props.onAdd} onManage={manageAccount} />
      </Show>
      <Show when={!props.several}>
      <Sec title={t("settingsInline.harnesses.source")} id={ids.src} class="u-set-sec hx-src">
        <div class="hx-src-b">
          <Show when={segmented()}>
            <div class="u-set-mode">
              <SegmentedControl class="u-seg hx-seg" aria-label={t("settings.harnesses.howGets", { label: props.label })} value={side()} readOnly={busy()} onValueChange={(v: string | null) => v && choose(v as AuthMode)}>
                <Show when={hasToggle(props.harness)}>
                  <SegmentedControlItem value="account">{t("settingsInline.harnesses.account")}</SegmentedControlItem>
                </Show>
                <SegmentedControlItem value="api">{t("settings.harnesses.apiProvider")}</SegmentedControlItem>
                <Show when={routerShown()}>
                  <SegmentedControlItem value="pill_router">{t("settings.harnessAuth.pillRouter")}</SegmentedControlItem>
                </Show>
              </SegmentedControl>
            </div>
          </Show>
          <Why why={why()} />
          <Show when={off()}>
            <p class="u-set-fail hx-off" role="status">
              {off()}
            </p>
          </Show>
          <Show when={manageAccount && offProvider()}>
            {(name) => (
              <div class="u-set-foot hx-off-act">
                <Btn onClick={() => manageAccount?.(name())}>{t("settings.harnesses.openProviderSettings")}</Btn>
              </div>
            )}
          </Show>
          <Show when={ownOnly()}>
            <Show
              when={stranded()}
              fallback={<p class="u-set-lead hx-own">{t("settings.harnesses.runsOwnSignEachMachine")}</p>}
            >
              <div class="u-set-foot hx-alone">
                <Btn disabled={busy()} onClick={ownSignIn}>
                  {t("settings.harnesses.useOwnSign")}
                </Btn>
              </div>
            </Show>
          </Show>
          <Show
            when={!ownOnly() && side() === "account" && accountCapable(props.harness)}
            fallback={
              ownOnly() ? null : onRouter() ? (
                <PillRouterHarnessPanel harness={props.harness} label={props.label} pillRouter={props.pillRouter} routing={props.routing ?? null} />
              ) : stuck() ? (
                <div class="u-set-foot hx-alone">
                  <Btn disabled={busy()} onClick={() => choose("account")}>
                    {t("settings.harnesses.useAccount")}
                  </Btn>
                </div>
              ) : (
                <ApiPicker harness={props.harness} label={props.label} options={apiProvidersFor(props.harness, props.accounts)} current={current()} onPick={pick} onAdd={props.onAdd} />
              )
            }
          >
            {/* Every account harness (Muse Code and OpenCode too): the hub's one sign-in, never a second on each machine.
                Its models are the page's one Models section below (`HarnessModels`), never a second list in Source:
                Manage account opens the account's own page for its account-wide models, usage and resets. */}
            <AccountPanel harness={props.harness} label={props.label} accounts={props.accounts} onManageAccount={manageAccount} />
          </Show>
        </div>
      </Sec>
      </Show>
      <Show when={hasUsage(usedAccount()) ? usedAccount() : null}>
        {(a) => (
          <Sec title={t("settings.harnesses.usage")} id={ids.use} class="u-set-sec hx-use">
            {/* A row for each window, then each banked reset (Resets.tsx's rows, laid on the ledger), flush on its edge. */}
            <ul class="u-list acx-rows acx-usage" aria-labelledby={ids.use}>
              <UsageWindows account={a()} />
            </ul>
            <div class="acx-banked">
              <BankedRows account={a()} />
            </div>
          </Sec>
        )}
      </Show>
      {/* The harness's own switch for each model: after where its models come from, before Installation. */}
      {props.models}
      {/* "Skills & MCP servers" is not carried (section 7.12, Models: narrowed); Remove stays last. */}
      <Show when={installed()}>
        {/* Only where Pill can switch it (the hub says so on `harness.versions`): nothing at all elsewhere. */}
        <Show when={offersBackgroundCompaction(known()) || known()?.code_mode?.supported === true}>
          <BehaviorSection harness={runName()} row={props.row!} known={known()} />
        </Show>
        <InstallationSection harness={runName()} label={props.label} go={props.go} known={known()} />
        <RemoveSection harness={runName()} label={props.label} page={props.harness} />
      </Show>
    </div>
  );
}

// ---- Behavior: the harness's own switches Pill turns for it ----
//
// "Background auto-compact" (`background_compaction`) and "Code mode" (`code_mode`) on the harness's row, each sent by
// `harness.set`: each drawn only where the hub's `harness.versions` says Pill can switch it (background auto-compact only
// where the hub offers it too, `background_compaction`), and the section only where one of them is. The member's tap
// shows at once and stays until the hub's row agrees, the row moves on after the hub took it, or the hub refuses it.

/** Whether "Background auto-compact" is drawn: the hub offers it, and Pill can switch it for this harness. */
const offersBackgroundCompaction = (known: KnownVersions | undefined): boolean =>
  hasFeature("background_compaction") && known?.background_compaction?.supported === true;

/** "Behavior": a harness's background auto-compact and Code mode, each on or off. */
function BehaviorSection(props: { harness: string; row: Row; known: KnownVersions | undefined }): JSX.Element {
  const id = uid("hxb");
  return (
    <Sec title={t("settings.harnesses.behavior")} id={id} class="u-set-sec hx-beh">
      <ul class="u-list" aria-labelledby={id}>
        <Show when={offersBackgroundCompaction(props.known)}>
          <BehaviorSwitch
            harness={props.harness}
            row={props.row}
            setting="background_compaction"
            label={t("settings.harnesses.backgroundAutoCompact")}
            on={() => backgroundCompactionOn(props.row.settings, props.known?.background_compaction)}
          />
        </Show>
        <Show when={props.known?.code_mode?.supported === true}>
          <BehaviorSwitch
            harness={props.harness}
            row={props.row}
            setting="code_mode"
            label={t("settings.harnesses.codeMode")}
            hint={t("settings.harnesses.runsSeveralActionsOneGo")}
            on={() => codeModeOn(props.row.settings, props.known?.code_mode)}
          />
        </Show>
      </ul>
    </Sec>
  );
}

/** A harness switch's own word on its row's settings, trimmed; none said, "". */
const settingWord = (settings: unknown, key: string): string => {
  const said = settings && typeof settings === "object" ? (settings as Record<string, unknown>)[key] : undefined;
  return typeof said === "string" ? said.trim() : "";
};

/** One Behavior row: its switch, sent as `harness.set` with `settings: { [setting]: "true" | "false" }`, and its refusal. */
function BehaviorSwitch(props: {
  harness: string;
  row: Row;
  setting: "background_compaction" | "code_mode";
  label: string;
  hint?: string;
  on: () => boolean;
}): JSX.Element {
  const { why, busy, act } = useAct(() => t("settingsInline.form.notChanged"), (r) => plainWords(r, ""));
  const serverOn = () => props.on();
  const [pending, setPending] = createSignal<boolean | null>(null, { ownedWrite: true });
  const checked = () => pending() ?? serverOn();
  // This switch's own word on the row (`settings[setting]`), in a memo: the row changes for many reasons (the other
  // switch among them), and only this word moving says what the hub holds of this switch now.
  const word = createMemo(() => settingWord(props.row.settings, props.setting));
  // The word the row held when the hub took the tap: the word moving on from it says what the hub holds now.
  let tookWord: string | null = null;
  // Another harness: no tap of the last one's is carried over. Keyed on a memo, as an effect never compares
  // (engineering/solid-2-ui-hazards §1): a row update that names the same harness keeps the tap.
  const harnessKey = createMemo(() => props.harness);
  createEffect(harnessKey, () => {
    tookWord = null;
    setPending(null);
  });
  // The row says what was tapped: it is the row's again.
  createEffect(
    () => pending() !== null && serverOn() === pending(),
    (agrees) => {
      if (!agrees) return;
      tookWord = null;
      setPending(null);
    },
  );
  createEffect(word, (w) => {
    if (tookWord === null || w === tookWord) return;
    tookWord = null;
    setPending(null);
  });
  // One change at a time, checked as plain state too, so two taps in one tick are one.
  let sending = false;
  const toggle = async (next: boolean) => {
    if (sending || busy() || next === checked()) return;
    sending = true;
    setPending(next);
    const harness = props.harness;
    const setting = props.setting;
    const sentWord = word();
    try {
      const ok = await act("harness.set", { harness, settings: { [setting]: next ? "true" : "false" } });
      // Refused, or another harness by now: the row's word stands.
      if (!ok || harness !== props.harness) return void setPending(null);
      if (pending() === null) return;
      // This switch's word moved while the change was on its way: the row holds the hub's word already.
      if (word() !== sentWord) return void setPending(null);
      tookWord = sentWord;
    } finally {
      sending = false;
    }
  };
  return (
    <li>
      <Toggle label={props.label} hint={props.hint} checked={checked()} disabled={busy()} busy={busy()} onChange={(v) => void toggle(v)} />
      <Why why={why()} />
    </li>
  );
}

// ---- Installation, and a harness on each machine (Settings 17; section 7.12, Models, "A harness on each machine") ----
//
// "Installation" holds, where the hub reads each machine's own (`harness.versions` with `nodes`, branch
// `feat/harness-versions-updates`, board #10076), a row for each paired machine with the version installed there and
// what its state calls for, and the action "Check for updates" (no "Version" row above them, #25848). Nothing looks or updates by itself: a machine's
// state is read as last checked (`status`, which asks no one upstream) when the page opens and while one updates;
// "Check for updates" asks every machine that answers; "Update to {version}" asks first only while a thread runs on this
// harness on that machine. A hub without the per-machine read shows no rows; none paired says "No machines yet"; a
// machine whose node cannot check or update a harness yet says "Needs a newer Pill".

/** One machine as the hub reads it for a harness: `harness.versions`' row, and the per-machine read's answer over it. */
export interface MachineUpdate {
  node: string;
  name?: string;
  online?: boolean;
  supported?: boolean;
  installed?: boolean;
  /** As `harness.versions` says it. */
  version?: string | null;
  state?: string;
  installed_version?: string;
  latest_version?: string;
  can_apply?: boolean;
  manual_command?: string;
  checked_at?: number;
  error?: string;
  wait_reason?: string;
}

/** What a machine's row ends with, by the state of the wire. */
export type MachineEnd =
  | { kind: "word"; words: string }
  | { kind: "apply"; version: string }
  | { kind: "manual"; version: string; command: string }
  | { kind: "updating" }
  | { kind: "newer" }
  | { kind: "failed"; why: string };

/** A version as a machine says it, cleaned: its number where it has one (`codex-cli 0.167.1` is `0.167.1`), and a lone
 *  whole number labelled as one (`1` is `v1`), never a bare digit under a machine's name. */
export function shownVersion(said: string | null | undefined): string {
  const t = (said ?? "").trim();
  const n = /\d+(?:\.\d+)+(?:[-+][0-9A-Za-z.-]+)?/.exec(t);
  if (n) return n[0];
  const whole = /^v?(\d+)$/i.exec(t);
  return whole ? `v${whole[1]}` : t;
}

/**
 * The one thing a machine's row ends with (section 7.12, Models, "A harness on each machine"). `away`: why one that is not
 * online is away, as its State on Places says it ("Updating").
 */
export function machineEnd(m: MachineUpdate, away = awaySaid()): MachineEnd {
  const latest = shownVersion(m.latest_version);
  if (m.state === "offline" || m.online === false) return { kind: "word", words: away };
  if (m.state === "unsupported" || m.supported === false) return { kind: "newer" };
  switch (m.state) {
    case "current":
      return { kind: "word", words: t("settings.updates.upDate") };
    case "available":
      if (m.can_apply) return { kind: "apply", version: latest };
      return { kind: "manual", version: latest, command: m.manual_command ?? "" };
    case "manual":
      return { kind: "manual", version: latest, command: m.manual_command ?? "" };
    case "updating":
      return { kind: "updating" };
    case "checking":
      return { kind: "word", words: t("settingsInline.updates.checking") };
    case "not_installed":
      return { kind: "word", words: t("settingsInline.harnesses.notInstalled") };
    case "error":
      return { kind: "failed", why: normalizeLegacyBrand((m.error ?? "").trim()) || t("settings.harnesses.didntSayWhy") };
    default:
      // Not checked yet (`unknown`, or nothing read yet), or a state a newer node says that this page does not know.
      return m.installed === false ? { kind: "word", words: t("settingsInline.harnesses.notInstalled") } : { kind: "word", words: t("settingsInline.harnesses.notCheckedYet") };
  }
}

/** What a machine's way to update a harness by hand says, as its sheet draws it (`manual_command`). */
export type ManualUpdate = { kind: "empty" } | { kind: "needs_pill" } | { kind: "prose"; text: string } | { kind: "command"; command: string };

/**
 * Words a node said, with Pill's engine's old name read as Pill: a node not yet updated still says Zeron. Only a
 * standalone "Zeron" is the name (as the node's `pill_brand_text` reads it), never one inside a path, URL, variable or
 * package's name (`zeron-cli`, `zeron@latest`, `@zeron/cli`, `zeron://`, `$zeron`, `Zeron:x`) or paired `code`; an
 * unpaired backtick is a character, not code (as `inlineCode` draws it), so those words are read whole.
 */
export function normalizeLegacyBrand(text: string): string {
  const legacy = /(?<![A-Za-z0-9_./\\@$-])[Zz]eron(?![A-Za-z0-9_/\\@$-]|[.:][A-Za-z0-9_/])/g;
  const parts = text.split("`");
  if (parts.length % 2 === 0) return text.replace(legacy, "Pill");
  return parts.map((part, i) => (i % 2 ? part : part.replace(legacy, "Pill"))).join("`");
}

/**
 * How a machine says to update a harness by hand: nothing; "Update Pill to install this release" (Pill's own update
 * brings it, so Updates, not a terminal); words for a person (who installed it and with what); or a command to run.
 * Its words read Zeron as Pill (`normalizeLegacyBrand`); a command is kept exactly as said.
 */
export function classifyManualUpdate(raw: string | null | undefined): ManualUpdate {
  const said = (raw ?? "").trim();
  if (!said) return { kind: "empty" };
  const words = normalizeLegacyBrand(said);
  if (/^update\s+pill\s+to\s+install\s+this\s+release\.?$/i.test(words)) return { kind: "needs_pill" };
  // A command starts with its program (`brew`, `npm`, `sudo`, `winget`), a path or `VAR=value`; words for a person start
  // with a capitalised word and a space ("Installed with mise", "Update Codex with its original installer"), then a word,
  // `code`, a quote or a bracket ("Run `brew upgrade codex` on this machine", "Upgrade (as administrator) with choco").
  if (/^(?:Installed (?:with|inside) |The system's package manager|Update Pill\b)/.test(words) || /^[A-Z][a-z]+\s+[A-Za-z`'"(]/.test(said)) return { kind: "prose", text: words };
  return { kind: "command", command: said };
}

/** Words that end as a sentence does: a full stop where they end without one. */
export function sentence(words: string): string {
  const t = words.trim();
  return !t || /[.!?。！？]$/.test(t) ? t : t + fullStop(t);
}

/** Words with `code` in them: each backticked part in the code face, the rest as words. */
function inlineCode(words: string): JSX.Element {
  const parts = words.split("`");
  // An unpaired backtick is a character, not code: the words as said.
  if (parts.length % 2 === 0) return words;
  return parts.map((part, i) => (i % 2 ? <code class="hx-code">{part}</code> : part));
}

/** Threads running on this harness on that machine now: "Update to {version}" asks first only while there are some. */
export function runningOnMachine(threads: readonly Row[], harness: string, node: string): number {
  return threads.filter((t) => str(t.state) === "running" && str(t.node) === node && harnessId(str(t.harness)) === harnessId(harness)).length;
}

/** Each machine's row: `harness.versions`' own, with the per-machine read's answer laid over it by node. */
export function machinesOf(base: readonly MachineUpdate[], got: Readonly<Record<string, MachineUpdate>>, pending: Readonly<Record<string, string>>, unsupported: boolean): MachineUpdate[] {
  return base.map((b) => {
    const m: MachineUpdate = { ...b, ...(got[b.node] ?? {}) };
    if (unsupported && m.online !== false) return { ...m, state: "unsupported" };
    const p = pending[b.node];
    return p && m.online !== false ? { ...m, state: p } : m;
  });
}

/**
 * Whether a refusal says the hub does not know the per-machine read: serde's "unknown variant" for the read's name,
 * or a refusal that names `harness_updates` as unknown or unsupported. Any other failure (a machine that fails, a
 * line that drops) is a fault of its own, never "Needs a newer Pill".
 */
export function unknownRead(e: unknown): boolean {
  const said = e instanceof Error ? e.message : String(e ?? "");
  return /unknown variant/i.test(said) || (/harness_updates/i.test(said) && /unknown|unsupported|not supported|no such/i.test(said));
}

type UpdatesAction = "status" | "check" | "apply" | "cancel";
type UpdatesRead = (harness: string, action: UpdatesAction, node?: string) => Promise<{ nodes?: MachineUpdate[] }>;
/** The per-machine read (`harness_updates`), where this app's line has it; none on an older one. */
function updatesRead(): UpdatesRead | null {
  try {
    const p = the() as unknown as { harnessUpdates?: UpdatesRead };
    return typeof p.harnessUpdates === "function" ? p.harnessUpdates.bind(p) : null;
  } catch {
    return null;
  }
}

/** A harness's entry on `harness.versions`: its versions, its machines where the hub reads them, and what it can switch. */
type KnownVersions = HarnessVersions & { nodes?: MachineUpdate[] };

/** "Installation": a row for each paired machine where the hub reads them, its installed version and any update. */
function InstallationSection(props: { harness: string; label: string; go?: ModelsGo; /** `harness.versions`' entry, read by the page; none yet: no rows. */ known: KnownVersions | undefined }): JSX.Element {
  const id = uid("hxv");
  const known = () => props.known;
  // Each machine (Settings 17): only where the hub's answer carries `nodes`.
  const base = createMemo<MachineUpdate[] | null>(() => {
    const n = known()?.nodes;
    return Array.isArray(n) ? n.map((x) => ({ node: str(x.node), name: str(x.name), online: x.online !== false, installed: x.installed !== false, version: x.version ?? null })) : null;
  });
  const [got, setGot] = createSignal<Record<string, MachineUpdate>>({}, { ownedWrite: true });
  const [pending, setPending] = createSignal<Record<string, string>>({}, { ownedWrite: true });
  const [unsupported, setUnsupported] = createSignal(false);
  const [checking, setChecking] = createSignal(false);
  const [failed, setFailed] = createSignal("");
  const machines = createMemo(() => machinesOf(base() ?? [], got(), pending(), unsupported() || (!!base() && !updatesRead())));
  const running = useRows("thread", () => ({ kind: "thread", where: { state: "running" } }));
  const take = (answer: { nodes?: MachineUpdate[] }) =>
    setGot((all) => {
      const next = { ...all };
      for (const n of answer.nodes ?? []) if (str(n.node)) next[str(n.node)] = n;
      return next;
    });
  // Answers land in the order asked: a slow, older answer never lays an earlier state over a newer one.
  let asked = 0;
  const ask = async (action: UpdatesAction, node?: string): Promise<boolean> => {
    const read = updatesRead();
    if (!read) return false;
    setFailed("");
    const seq = ++asked;
    try {
      const answer = await read(props.harness, action, node);
      if (seq !== asked && action === "status") return true;
      take(answer);
      return true;
    } catch (e) {
      if (unknownRead(e)) setUnsupported(true);
      else setFailed(plainWords(e instanceof Error ? e.message : String(e), t("settings.harnesses.didntAnswerTryAgain")));
      return false;
    }
  };
  // How each machine stands as last checked, read once the machines are known: it asks no one upstream.
  let statusRead = false;
  createEffect(
    () => !!base()?.length,
    (some) => {
      if (!some || statusRead) return;
      statusRead = true;
      void ask("status");
    },
  );
  // A machine read while it was away and up since (its update over) is asked again: its row never stays "Offline".
  const health = useHealth();
  const back = createMemo(() => backUp(health(), machines().filter((m) => m.state === "offline" || m.online === false).map((m) => ({ id: m.node, name: m.name }))));
  createEffect(back, (some) => void (some && ask("status")));
  // While a machine updates or checks, how it goes is read again now and then; nothing is checked or applied by itself.
  // On a memo: an effect's apply runs on every run of its source, and the interval would be armed again at each read.
  const busyNow = createMemo(() => machines().some((m) => m.state === "updating" || m.state === "checking"));
  createEffect(
    busyNow,
    (updating) => {
      if (!updating) return;
      const t = setInterval(() => void ask("status"), 5000);
      return () => clearInterval(t);
    },
  );
  const checkAll = async () => {
    if (checking()) return;
    setChecking(true);
    // A machine already updating stays so (its Cancel with it): only the others say Checking.
    const updating = new Set(machines().filter((m) => m.state === "updating").map((m) => m.node));
    // Only the check's own machines: a machine's update or Cancel on its way (`one`) keeps its own word meanwhile.
    const checked = (base() ?? []).filter((m) => m.online !== false && !updating.has(m.node)).map((m) => m.node);
    setPending((p) => ({ ...p, ...Object.fromEntries(checked.filter((n) => !p[n]).map((n) => [n, "checking"])) }));
    try {
      await ask("check");
    } finally {
      setPending((p) => {
        const left = { ...p };
        for (const n of checked) if (left[n] === "checking") delete left[n];
        return left;
      });
      setChecking(false);
    }
  };
  const one = async (node: string, action: UpdatesAction, shown: string) => {
    setPending((p) => ({ ...p, [node]: shown }));
    try {
      await ask(action, node);
    } finally {
      setPending((p) => {
        const next = { ...p };
        delete next[node];
        return next;
      });
    }
  };
  const [asking, setAsking] = createSignal<MachineUpdate | null>(null);
  const runningThere = (m: MachineUpdate) => runningOnMachine(running(), props.harness, m.node);
  const update = (m: MachineUpdate) => (runningThere(m) > 0 ? setAsking(m) : void one(m.node, "apply", "updating"));
  const [manual, setManual] = createSignal<MachineUpdate | null>(null);
  const machineName = (m: MachineUpdate) => str(m.name) || t("settings.places.machine2");
  // What the sheet's machine says to do: Pill's own update, words for a person, or a command to run.
  const manualSays = createMemo(() => (manual() ? classifyManualUpdate(manual()!.manual_command) : null));
  const manualProse = () => {
    const said = manualSays();
    return said?.kind === "prose" ? said.text : "";
  };
  const manualCommand = () => {
    const said = manualSays();
    return said?.kind === "command" ? said.command : "";
  };
  const checkAgain = () => {
    const m = manual();
    if (m) void one(m.node, "check", "checking");
    setManual(null);
  };
  return (
    <Sec title={t("settings.harnesses.installation")} id={id} class="u-set-sec hx-ver">
      <Show when={base()?.length && updatesRead() && !unsupported()}>
        <div class="u-set-head-act">
          <Btn disabled={checking()} onClick={() => void checkAll()}>
            {t("settings.updates.checkUpdates")}
          </Btn>
        </div>
      </Show>
      {/* Still loading: nothing, so no empty list's hairline; none paired: says so. */}
      <Show when={machines().length} fallback={<Show when={base() !== null}><p class="u-set-none">{t("settings.places.noMachinesYet")}</p></Show>}>
        <ul class="u-list" aria-labelledby={id}>
          <For each={machines()} keyed={(m) => m.node}>
            {(m) => <MachineRow m={m()} away={machineAwayWord(awayWord(machineHealth(health(), { id: m().node, name: m().name })))} label={props.label} sending={!!pending()[m().node]} onUpdate={() => update(m())} onCancel={() => void one(m().node, "cancel", "updating")} onRetry={() => void one(m().node, "check", "checking")} onManual={() => setManual(m())} onNewer={() => props.go?.("updates")} />}
          </For>
        </ul>
      </Show>
      <Why why={failed()} />
      <Confirm
        open={!!asking()}
        title={asking() ? t("settings.harnesses.update", { label: props.label, machineName: machineName(asking()!) }) : ""}
        lead={t("settings.harnesses.waitsRunningThreadsFinishBefore")}
        ok={t("settings.updates.update3")}
        stops={{ groups: asking() ? [{ name: t("settings.updates.runningThreads"), n: runningThere(asking()!) }] : [] }}
        onCancel={() => setAsking(null)}
        onOk={() => {
          const m = asking();
          setAsking(null);
          if (m) void one(m.node, "apply", "updating");
        }}
      />
      <KitSheet open={!!manual()} title={manual() ? t("settings.harnesses.update2", { label: props.label, machineName: machineName(manual()!) }) : ""} onClose={() => setManual(null)} foot={
        <>
          <Btn kind={manualSays()?.kind === "needs_pill" && props.go ? "quiet" : ""} onClick={checkAgain}>
            {t("settingsInline.places.checkAgain")}
          </Btn>
          <Show when={manualSays()?.kind === "needs_pill" && props.go}>
            <Btn onClick={() => {
              setManual(null);
              props.go?.("updates");
            }}>
              {t("settings.harnesses.openUpdates")}
            </Btn>
          </Show>
        </>
      }>
        <Show when={manual()}>
          {(m) => (
            <div class="u-set-lack hx-manual">
              <Show when={manualSays()?.kind === "needs_pill"} fallback={
                <p class="u-set-lead">{manualSays()?.kind === "command" ? t("settings.harnesses.machineUpdatesRunThis", { label: props.label, machine: machineName(m()) }) : t("settings.harnesses.machineUpdatesOwnInstaller", { label: props.label })}</p>
              }>
                <p class="u-set-lead">{t("settings.harnesses.updatePillInstallRelease", { machineName: machineName(m()), label: props.label })}</p>
              </Show>
              <Show when={manualProse()}>{(text) => <p class="u-set-lead hx-manual-say">{inlineCode(sentence(text()))}</p>}</Show>
              <Show when={manualCommand()}>
                {(command) => <Code code={command()} bare label={t("settings.harnesses.update2", { label: props.label, machineName: machineName(m()) })} copyLabel={t("settings.harnesses.copyCommand")} />}
              </Show>
            </div>
          )}
        </Show>
      </KitSheet>
    </Sec>
  );
}

/** One machine under "Installation": its name over the version installed there, and what its state calls for at its end. */
function MachineRow(props: { m: MachineUpdate; away: string; label: string; sending?: boolean; onUpdate: () => void; onCancel: () => void; onRetry: () => void; onManual: () => void; onNewer: () => void }): JSX.Element {
  const end = createMemo(() => machineEnd(props.m, props.away));
  // Updating: why it waits, when it does (Track 2A drains running threads first, never stops them); else how long to
  // expect.
  const second = () => {
    const e = end();
    if (e.kind === "failed") return e.why;
    if (e.kind === "updating") return normalizeLegacyBrand(str(props.m.wait_reason).trim()) || t("settings.harnesses.mayTakeFewMinutes");
    return shownVersion(props.m.installed_version ?? props.m.version);
  };
  const name = () => str(props.m.name) || t("settings.places.machine2");
  // The kit's row is a button or not once, as it is drawn: a row whose end leads somewhere is drawn again as one.
  const leads = createMemo(() => (end().kind === "manual" || end().kind === "newer" ? end().kind : ""));
  // Updating is read again every few seconds, each answer a new one: its end is drawn on the kind alone, so the wait
  // stays the one it was (its spinner never starts over, nor is it announced again).
  const kind = createMemo(() => end().kind);
  const trail = () => {
    if (kind() === "updating")
      return (
        <span class="u-set-acts">
          <SetupWait inline title={t("settings.updates.updating3")} />
          <Btn kind="quiet" disabled={props.sending} onClick={props.onCancel}>
            {t("settingsInline.form.cancel")}
          </Btn>
        </span>
      );
    const e = end();
    if (e.kind === "word") return <span class="u-set-v">{e.words}</span>;
    if (e.kind === "apply") return <Btn onClick={props.onUpdate}>{e.version ? t("settings.harnesses.update3", { version: e.version }) : t("settings.updates.update3")}</Btn>;
    if (e.kind === "manual") return <span class="u-set-v">{e.version ? t("settings.updates.available3", { version: e.version }) : t("settings.updates.updateAvailable")}</span>;
    if (e.kind === "newer") return <span class="u-set-v">{t("settings.harnesses.needsNewerPill")}</span>;
    return (
      <span class="u-set-acts">
        <span class="u-set-v fault">{t("settingsInline.updates.failed")}</span>
        <Btn onClick={props.onRetry}>{t("settingsInline.settings.tryAgain")}</Btn>
      </span>
    );
  };
  return (
    <li data-node={props.m.node} data-state={props.m.state ?? ""}>
      <Show when={leads()} keyed fallback={<LRow name={name()} second={second() || undefined} trail={trail()} />}>
        {(k) => <LRow name={name()} second={second() || undefined} trail={trail()} chevron onClick={() => (k === "manual" ? props.onManual() : props.onNewer())} />}
      </Show>
    </li>
  );
}

/** Removing the harness, the page's last thing: always asked first, with what it clears. */
function RemoveSection(props: { harness: string; label: string; page: string }): JSX.Element {
  const m = useModel();
  const roles = useRows("role", () => ({ kind: "role" }));
  const running = useRows("thread", () => ({ kind: "thread", where: { state: "running" } }));
  const dictation = useRow("dictation", () => "dictation");
  const projectName = (id: string) => str(m.projects().find((p) => p.id === id)?.name) || t("settings.harnesses.project");
  const { why, busy, act } = useAct(() => t("settingsInline.places.notRemoved"));
  const [asking, setAsking] = createSignal<HarnessCascade | null>(null);
  const removeNow = async () => {
    const took = onlyIn(m.models(), props.harness).length;
    if (await act("harness.remove", { harness: props.harness })) {
      setAsking(null);
      setRemoved((r) => ({ ...r, [props.page]: took ? (took === 1 ? t("settings.harnesses.removedOneRan") : t("settings.harnesses.removedOnlyRan", { v: t("settings.harnesses.models", { took }) })) : t("settings.harnesses.removed") }));
      closeModels();
    }
  };
  const remove = () => {
    const c = harnessCascade(props.harness, { models: m.models(), roles: roles(), workspace: m.workspace(), dictation: dictation(), threads: running(), project: projectName });
    // Always asked first (section 7.12, Models: "Remove {harness}?"), whether or not anything is cleared.
    setAsking(c);
  };
  return (
    <div class="u-set-danger hx-rm">
      <Btn kind="danger" disabled={busy()} onClick={remove}>
        {t("settings.settings.remove", { label: props.label })}
      </Btn>
      <Show when={!asking()}>
        <Why why={why()} />
      </Show>
      <Confirm open={!!asking()} title={t("settings.settings.remove2", { label: props.label })} lead={asking() && clearsAny(asking()!) ? t("settings.harnesses.whatRunsCleared") : t("settings.harnesses.nothingElseStops")} ok={t("settingsInline.settings.remove3")} strong busy={busy()} why={asking() ? why() : ""} onCancel={() => setAsking(null)} onOk={() => void removeNow()}>
        <Show when={asking()}>
          {(c) => (
            <div class="stp-b hnpf">
              <Show when={c().cleared.length}>
                <section class="stp-g">
                  <h2>{t("settings.harnesses.cleared")}</h2>
                  <ul>
                    <For each={c().cleared}>{(w) => <li>{w}</li>}</For>
                  </ul>
                </section>
              </Show>
              <Show when={c().running}>
                <section class="stp-g">
                  <h2>
                    {t("settings.updates.runningThreads")}{" "}<span class="num">{c().running}</span>
                  </h2>
                </section>
              </Show>
              <Show when={c().models.length}>
                <section class="stp-g">
                  <h2>{t("settings.harnesses.modelsOnlyRuns")}</h2>
                  <ul>
                    <For each={c().models}>{(w) => <li>{w}</li>}</For>
                  </ul>
                </section>
              </Show>
            </div>
          )}
        </Show>
      </Confirm>
    </div>
  );
}

// ================================================================= Settings > Models, the area (section 7.12, Models)
//
// The harnesses and where each gets its models, the providers, the default model, the model that names new threads,
// and the prices Usage counts with, as pages of the place Settings: `models` (Harnesses, Providers, Defaults, Prices),
// `models/<harness>` (its page), `models/provider/<name>` (an account or an API provider), `models/provider/router`
// (pill-router), `models/provider/add` (with `/router`), `models/naming` and `models/prices`. The shell draws the bar
// from `modelsTitle` and mounts `ModelsArea`; `go` moves inside Settings. A press on a page the window also draws
// (a harness's, a provider's, pill-router's) goes through `openModels`/`closeModels`, which this area points at `go`
// while it is mounted. The window's Harnesses tab stays until the window goes (section 9, Settings 1).

/** How a page of Models moves inside Settings: an area and the path inside it (the shell's `GoTo`). */
export type ModelsGo = (area: string, path?: string[], opts?: { replace?: boolean }) => void;

// Names as the area last read them: the bar's title and the search read them with no hook of their own.
const [harnessLabels, setHarnessLabels] = createSignal<Array<{ name: string; label: string }>>([], { ownedWrite: true });
const [providerNamesRead, setProviderNamesRead] = createSignal<Array<{ name: string; label: string }>>([], { ownedWrite: true });

/** The bar's name for a page of the area. */
export function modelsTitle(path: string[]): string {
  const [a, b, c] = path;
  if (!a) return t("settings.harnesses.models2");
  if (a === "naming") return t("settings.harnesses.namingThreads");
  if (a === "prices") return t("settings.harnesses.modelPrices");
  if (a === "provider") {
    // `models/provider` alone is where Back from a provider's page lands: the page Models itself.
    if (!b) return t("settings.harnesses.models2");
    if (b === "add") return c === "router" ? t("settings.harnesses.connectPillRouter") : t("settings.harnesses.addProvider");
    if (b === "router") return t("settings.harnessAuth.pillRouter");
    return providerNamesRead().find((p) => p.name === b)?.label || b || t("settingsInline.places.provider");
  }
  const label = harnessLabels().find((h) => h.name === a)?.label || a;
  return b === "add" ? t("settings.harnesses.addProviderTo", { label }) : label;
}

/** What the search of Settings finds in the area, area-relative. */
export function modelsIndex(): Array<{ words: string; name: string; path: string[] }> {
  return [
    { name: "Harnesses", path: [], words: "install claude code chatgpt codex codex security opencode antigravity pi muse" },
    ...harnessLabels().map((h) => ({ name: h.label, path: [h.name], words: `${h.name} harness source models behavior background auto-compact compaction code mode script version remove sign in` })),
    { name: "Add provider", path: ["provider", "add"], words: "api key account sign in openrouter anthropic openai gemini custom" },
    { name: "pill-router", path: ["provider", "router"], words: "router connect sync models certificate" },
    ...providerNamesRead().map((p) => ({ name: p.label, path: ["provider", p.name], words: "provider account api key models usage sign out" })),
    { name: "Default model", path: [], words: "personal home threads new project roles" },
    { name: "Naming threads", path: ["naming"], words: "titles name new threads fallbacks" },
    { name: "Model prices", path: ["prices"], words: "price cost usage input output cache tiers" },
  ];
}

/**
 * What stops an installed harness on its own account, never its provider's: no provider set (on API with none, or on a
 * pill-router that is gone) or its provider turned off. A provider's own fault (a sign-in to renew, a key turned down,
 * pill-router unreachable) is the provider's, counted once on its row (review 2 of U5-B, R2-2).
 */
export function harnessFault(auth: Auth, label: string, pillRouter: Row | null): string {
  if (auth.mode === "api") return !auth.provider || auth.provider.state === "off" ? t("settings.harnesses.off", { label }) : "";
  if (auth.mode === "pill_router") return pillRouter ? "" : t("settings.harnesses.off", { label });
  if (auth.mode === "account") return auth.account?.state === "off" ? t("settings.harnesses.off", { label }) : "";
  return "";
}

// What a harness's row ends in (`harnessRowWords`) lives with the rest of its auth words (harnessAuth.ts), so the
// guide's Harnesses step reads the same words without importing this page.
export { harnessRowWords };

/**
 * What waits in Models, in words, from the rows alone (section 7.12, Models): each provider's fault once, each
 * installed harness with no provider set or its provider off, and a missing default model. A harness whose trouble is
 * its provider's fault is not counted a second time.
 */
export function modelsFaults(input: { items: Array<{ name: string; label: string }>; installed: (i: { name: string; label: string }) => boolean; runName: (i: { name: string; label: string }) => string; authOf: (h: string) => Auth; pillRouter: Row | null; accounts: readonly Row[]; defaultModel: unknown; /** Every source a harness is on, for one on several. */ waysOf?: (h: string) => readonly Auth[] }): string[] {
  const out: string[] = [];
  for (const a of input.accounts) {
    // A leased row pill-router takes the place of is not shown, so nothing of it is counted.
    if (isLeasedSuperseded(a, input.pillRouter, input.authOf("antigravity"))) continue;
    const says = providerSays(a);
    if (says.fault) out.push(says.value);
  }
  const pr = input.pillRouter ? pillRouterMeta(input.pillRouter) : null;
  if (pr?.bad) out.push(pr.words);
  for (const i of input.items.filter(input.installed)) {
    // One on several sources is off only where each of them is.
    const ways = input.waysOf?.(input.runName(i)) ?? [];
    const faults = (ways.length > 1 ? ways : [input.authOf(input.runName(i))]).map((a) => harnessFault(a, i.label, input.pillRouter));
    if (faults.every(Boolean)) out.push(faults[0]!);
  }
  if (!input.defaultModel) out.push(t("settings.harnesses.noDefaultModel"));
  return out;
}
/** Models on the list of areas: its one fault, "{n} need attention", or "{n} harnesses" installed. */
export function modelsSaysOf(faults: string[], installed: number): string {
  if (faults.length === 1) return faults[0]!;
  if (faults.length > 1) return t("settings.harnesses.needAttention", { n: String(faults.length) });
  return installed === 1 ? t("settings.harnesses.n1Harness") : t("settings.harnesses.harnesses", { installed });
}

// The rows the list of areas reads Models by, made once, outside any page of Models.
let modelsLook: (() => { faults: string[]; installed: number }) | null = null;
function modelsNow(): { faults: string[]; installed: number } {
  modelsLook ??= runWithOwner(null, () =>
    createRoot(() => {
      const harnesses = useRows("harness", () => ({ kind: "harness", order: [{ field: "name" }] }));
      const accounts = useRows("account", () => ({ kind: "account", order: [{ field: "name" }] }));
      const ws = useRows("workspace", () => ({ kind: "workspace" }));
      const routing = () => routingRead(ws()[0]?.routing);
      const pillRouter = () => (ws()[0]?.pill_router as Row | undefined) ?? null;
      const { authOf } = useAuthOf(accounts, routing, pillRouter);
      return createMemo(() => {
        const items = harnessItems(harnesses());
        const byName = new Map(harnesses().map((h) => [str(h.name).toLowerCase(), h]));
        const rowOf = (i: { name: string; label: string }) => byName.get(i.name.toLowerCase()) ?? byName.get(i.label.toLowerCase());
        const installed = (i: { name: string; label: string }) => !!rowOf(i) && rowOf(i)!.state !== "available";
        const faults = modelsFaults({ items, installed, runName: (i) => str(rowOf(i)?.name) || i.name, authOf, pillRouter: pillRouter(), accounts: accounts(), defaultModel: ws()[0]?.default_model, waysOf: (h) => sourceAuths(h, accounts(), routing(), authOf(h)) });
        return { faults, installed: items.filter(installed).length };
      });
    }),
  )!;
  return modelsLook();
}
/** What Models says of itself on the list of areas. */
export const modelsSays = (): string => modelsSaysOf(modelsNow().faults, modelsNow().installed);
/** What waits for the member in Models: each fault counts one. */
export const modelsWaits = (): number => modelsNow().faults.length;

/** The harnesses, the accounts and providers, and how each harness runs, as every page of the area reads them. */
function useModelsData() {
  const m = useModel();
  const harnesses = useRows("harness", () => ({ kind: "harness", order: [{ field: "name" }] }));
  const { rows: accounts, loaded } = useRowsLoaded("account", () => ({ kind: "account", order: [{ field: "name" }] }));
  const routing = () => routingRead(m.workspace()?.routing);
  const pillRouter = usePillRouter();
  const { authOf } = useAuthOf(accounts, routing, pillRouter);
  const items = createMemo(() => harnessItems(harnesses()));
  const byName = createMemo(() => new Map(harnesses().map((h) => [str(h.name).toLowerCase(), h])));
  const rowOf = (item: { name: string; label: string }) => byName().get(item.name.toLowerCase()) ?? byName().get(item.label.toLowerCase());
  const installed = (item: { name: string; label: string }) => !!rowOf(item) && rowOf(item)!.state !== "available";
  const installedItems = () => items().filter(installed);
  const labelOf = (h: string) => items().find((i) => i.name === h)?.label ?? h;
  const settings = useSettings();
  /** Whether several sources are offered at all here, on a harness's page and on pill-router's. */
  const sourcesOffered = createMemo(() => sourcesOn() && harnessSourcesTaken(settings()));
  /** Whether a harness takes several sources at once here: OpenCode or Pi, where they are offered. */
  const several = (h: string) => isMultiSource(h) && sourcesOffered();
  /** Every source a harness runs on now. */
  const waysOf = (h: string) => sourceAuths(h, accounts(), routing(), authOf(h));
  /** The harnesses running on an API provider now, by their labels. */
  const runningOn = (provider: string) =>
    installedItems()
      .filter((i) => {
        const h = str(rowOf(i)?.name) || i.name;
        return [authOf(h), ...waysOf(h)].some((a) => a.mode === "api" && a.name === provider);
      })
      .map((i) => i.label);
  /** The harnesses put on pill-router now, by their labels. */
  const onPillRouter = () => installedItems().filter((i) => waysOf(str(rowOf(i)?.name) || i.name).some((a) => a.mode === "pill_router")).map((i) => i.label);
  /** The installed harnesses pill-router can serve, and any on it now, each with how it runs: its page's switches. */
  const routable = () =>
    installedItems()
      .map((i) => ({ i, name: str(rowOf(i)?.name) || i.name }))
      .filter(({ i, name }) => pillRouterRoutable(name, rowOf(i)?.settings) || authOf(name).mode === "pill_router")
      .map(({ i, name }) => ({ name, label: i.label, auth: authOf(name), ...(several(name) ? { sources: sourcesNow(name, accounts(), routing(), authOf(name)) } : {}) }));
  createEffect(items, (list) => void setHarnessLabels(list.map((i) => ({ name: i.name, label: i.label }))));
  // A sign-in named only as its provider (`opencode`, `muse`) is said as people know it (OpenCode, Muse).
  createEffect(accounts, (list) => void setProviderNamesRead(list.map((a) => ({ name: str(a.name), label: isApiProvider(a) ? str(a.name) : isLeased(a) ? LEASED_PROVIDER_LABEL() : namedAsProvider(str(a.name)) ? accountLabel(a) : providerLabel(a) }))));
  return { m, harnesses, accounts, loaded, pillRouter, authOf, items, byName, rowOf, installed, labelOf, runningOn, onPillRouter, routable, routing, several, sourcesOffered, waysOf };
}

/** What a provider's row ends in on the page Models: its state, in the fault colour only on a fault. */
function providerSays(a: Row): { value: string; fault: boolean } {
  if (isApiProvider(a)) {
    const l = providerLine(a);
    return { value: l.line || t("settingsInline.devices.connected"), fault: l.bad };
  }
  // Leased turn by turn, it has no sign-in of its own to say.
  if (isLeased(a)) return { value: a.state === "off" ? t("settingsInline.advancedWords.off") : LEASED_WORDS(), fault: false };
  if (a.state === "off") return { value: t("settingsInline.advancedWords.off"), fault: false };
  if (signedIn(a)) return { value: t("settingsInline.devices.signed"), fault: false };
  // A first sign-in that never finished (failed, lapsed, called off) is no fault for Models to count; one with a cause
  // the hub gave it (a node's sign-in it retired) is, as its page says it in the fault colour.
  return hadSignIn(a) || !!str(a.cause).trim() ? { value: t("settingsInline.deviceConnections.signAgain"), fault: true } : { value: t("settingsInline.harnesses.notSigned"), fault: false };
}

/** A harness the hub offers that is not installed: its name and what it is, and Install. */
function InstallRow(props: { item: { name: string; label: string; desc: string }; row: Row | undefined }): JSX.Element {
  const { why, busy, act } = useAct(() => t("settingsInline.form.notChanged"));
  return (
    <li class="u-set-install">
      <LRow
        icon={<Pg harness={props.item.name} />}
        name={props.item.label}
        second={removedNote(props.item.name) || props.item.desc || undefined}
        trail={
          <span class="u-set-acts">
            <Show when={!busy()} fallback={<SetupWait inline title={t("settingsInline.harnesses.settingUp")} />}>
              <Btn onClick={() => (clearRemovedNote(props.item.name), void act("harness.add", { name: str(props.row?.name) || props.item.name, version: str(props.row?.version) || "latest" }))}>{t("settings.updates.install")}</Btn>
            </Show>
          </span>
        }
      />
      <Why why={why()} />
    </li>
  );
}

/** The page "Models": Harnesses, Providers (pill-router first), Defaults and Prices. */
function ModelsPage(props: { go: ModelsGo; d: ReturnType<typeof useModelsData> }): JSX.Element {
  const d = props.d;
  const ws = () => d.m.workspace();
  const dm = () => (ws()?.default_model as Row | null | undefined) ?? null;
  const roles = useRows("role", () => ({ kind: "role" }));
  const models = useRows("model", () => ({ kind: "model", order: [{ field: "name" }] }));
  const pr = () => d.pillRouter();
  // A leased row pill-router takes the place of is not listed: Antigravity has one provider, pill-router.
  const providers = createMemo(() =>
    d
      .accounts()
      .filter((a) => !isLeasedSuperseded(a, pr(), d.authOf("antigravity")))
      .sort((x, y) => Number(isApiProvider(x)) - Number(isApiProvider(y)) || str(x.name).localeCompare(str(y.name))),
  );
  const ids = { h: uid("mh"), p: uid("mp"), d: uid("md"), x: uid("mx") };
  return (
    <div class="u-set-col u-set-models">
      <Sec title={t("settings.harnesses.harnesses2")} id={ids.h} class="u-set-sec">
        <ul class="u-list" aria-label={t("settings.harnesses.harnesses2")}>
          <For each={d.items()} keyed={(i) => i.name.toLowerCase()}>
            {(it) => (
              <Show when={d.installed(it())} fallback={<InstallRow item={it()} row={d.rowOf(it())} />}>
                {(() => {
                  const h = () => str(d.rowOf(it())?.name) || it().name;
                  const auth = () => harnessRowWords(d.authOf(h()), pr(), null, { harness: h(), accounts: d.accounts() });
                  const sourced = () => d.several(h()) && d.waysOf(h()).length > 0;
                  const several = () => ({ harness: h(), label: it().label, accounts: d.accounts(), auth: d.authOf(h()), routing: d.routing(), pillRouter: pr() });
                  // An account that needs signing in again: Sign in stands beside the row, and leads to the harness's
                  // page with the sign-in started, where its link and code are drawn. The row itself still only opens.
                  // On several sources the row says how each stands (`SourceWords`), and its page has the sign-in.
                  const out = () => {
                    const a = d.authOf(h());
                    return !sourced() && a.mode === "account" && a.account && auth().words === t("fleet.harnessAuth.signAgain") ? str(a.account.name) : "";
                  };
                  const signIn = async () => {
                    const account = out();
                    props.go("models", [it().name]);
                    const why = await startSignIn(account);
                    if (why) toast({ text: why, tone: "fault" });
                  };
                  return (
                    <li data-harness={it().name} class={out() ? "us-more-r hx-out" : undefined}>
                      <LRow
                        icon={<Pg harness={it().name} />}
                        name={it().label}
                        second={sourced() ? <SourceWords {...several()} /> : undefined}
                        trail={sourced() ? <SourceCount {...several()} models={models()} /> : <span class={auth().bad ? "u-set-v fault" : "u-set-v"}>{out() ? t("settingsInline.deviceConnections.signedOut") : auth().words}</span>}
                        chevron={!out()}
                        onClick={() => props.go("models", [it().name])}
                      />
                      <Show when={out()}>
                        <Btn aria-label={t("settings.harnesses.sign", { label: it().label })} onClick={() => void signIn()}>
                          {t("settingsInline.harnesses.sign2")}
                        </Btn>
                      </Show>
                    </li>
                  );
                })()}
              </Show>
            )}
          </For>
        </ul>
      </Sec>
      <Sec title={t("settings.sandboxes.providers")} id={ids.p} class="u-set-sec">
        <div class="u-set-head-act">
          <Btn icon="i-plus" onClick={() => props.go("models", ["provider", "add"])}>
            {t("settings.harnesses.addProvider")}
          </Btn>
        </div>
        <ul class="u-list" aria-label={t("settings.sandboxes.providers")}>
          <li>
            <Show
              when={pr()}
              fallback={<LRow name={t("settings.harnessAuth.pillRouter")} trail={<span class="u-set-v">{t("settingsInline.harnesses.notConnected")}</span>} chevron onClick={() => props.go("models", ["provider", "add", "router"])} />}
            >
              <LRow name={t("settings.harnessAuth.pillRouter")} trail={<span class={pillRouterMeta(pr()).bad ? "u-set-v fault" : "u-set-v"}>{pillRouterMeta(pr()).words}</span>} chevron onClick={() => props.go("models", ["provider", "router"])} />
            </Show>
          </li>
          <For each={providers()} keyed={(a) => str(a.name)}>
            {(a) => (
              <li data-provider={str(a().name)}>
                <LRow
                  name={isApiProvider(a()) ? str(a().name) : isLeased(a()) ? LEASED_PROVIDER_LABEL() : providerLabel(a())}
                  second={customWhere(a()).length ? whereSays(a()) : undefined}
                  trail={<span class={providerSays(a()).fault ? "u-set-v fault" : "u-set-v"}>{providerSays(a()).value}</span>}
                  chevron
                  onClick={() => props.go("models", ["provider", str(a().name)])}
                />
              </li>
            )}
          </For>
        </ul>
      </Sec>
      <Sec title={t("settings.nodeStorage.defaults")} id={ids.d} class="u-set-sec">
        <ul class="u-list">
          <li>
            <LRow
              name={t("settings.harnesses.defaultModel")}
              second={t("settings.harnesses.personalHomeThreadsNewProjects")}
              trail={
                <span class="cr mc">
                  <Picker
                    placeless
                    none={t("settings.settings.chooseModel")}
                    label={(v, row) => (dm() ? [t("settings.harnesses.defaultModel2", { model: str(dm()!.model) }), chipSpeedWord(row, v)].filter(Boolean).join(factComma()) : t("settings.harnesses.defaultModelChooseModel"))}
                    value={{ model: dm() ? str(dm()!.model) : null, harness: dm() ? str(dm()!.harness) || null : null, effort: dm() ? str(dm()!.effort) || null : null, speed: dm() ? str(dm()!.speed) || null : null, place: null }}
                    // Left out, the speed is Standard: only the member's own pick of a faster one is said.
                    onChange={(c) => c.model && send("workspace.set_default_model", { model: c.model, harness: c.harness, effort: c.effort, ...(c.speed ? { speed: c.speed } : {}) })}
                  />
                </span>
              }
            />
          </li>
          <li>
            <LRow name={t("settings.harnesses.namingThreads")} trail={<span class="u-set-v">{namingWords(roles())}</span>} chevron onClick={() => props.go("models", ["naming"])} />
          </li>
        </ul>
      </Sec>
      <Sec title={t("settings.harnesses.prices")} id={ids.x} class="u-set-sec">
        <ul class="u-list">
          <li>
            <LRow name={t("settings.harnesses.modelPrices")} chevron onClick={() => props.go("models", ["prices"])} />
          </li>
        </ul>
      </Sec>
    </div>
  );
}

/** What "Naming threads" ends in on the page Models: the naming role's model, or "Auto", read from the role itself. */
export function namingWords(roles: readonly Row[]): string {
  const r = roles.find((x) => str(x.built_in) === "titles");
  return r && !isAuto(r.model) && str(r.model) ? str(r.model) : t("settings.harnesses.auto");
}

/** What the workspace falls back to where nothing is set (`settings.defaults`): the naming model's auto choice. */
function useNamingDefaults() {
  const [got, setGot] = createSignal<{ default_model?: unknown; naming_model?: Parameters<typeof autoWords>[0] } | null>(null, { ownedWrite: true });
  let asked = 0;
  let shown = 0;
  const read = () => {
    const n = ++asked;
    let p: ReturnType<typeof the>;
    try {
      p = the();
    } catch {
      return;
    }
    p.read<{ default_model?: unknown; naming_model?: Parameters<typeof autoWords>[0] }>("settings.defaults", {})
      .then((g) => {
        if (n > shown) (shown = n, setGot(() => g));
      })
      .catch(() => {});
  };
  return { got, read };
}

/** "Naming threads": the model that names new threads (Auto, or one chosen) and the models it falls back to in turn. */
function NamingPage(): JSX.Element {
  const m = useModel();
  const roles = useRows("role", () => ({ kind: "role" }));
  const role = () => roles().find((r) => str(r.built_in) === "titles") ?? null;
  const defaults = useNamingDefaults();
  createEffect(
    // Each harness's auth and its own model toggles (`routing`) move Auto too: the hub passes over a small model its
    // harness turned off for itself.
    () => `${JSON.stringify(role()?.model ?? null)}|${str(role()?.effort)}|${JSON.stringify(m.workspace()?.default_model ?? null)}|${m.models().length}|${JSON.stringify(m.workspace()?.routing ?? null)}|${pillRouterSwitches(m.workspace())}`,
    () => defaults.read(),
  );
  const auto = () => autoWords(defaults.got()?.naming_model, modelOf(defaults.got()?.default_model as Parameters<typeof modelOf>[0]));
  const ids = { m: uid("nm"), f: uid("nf") };
  return (
    <Show when={role()} fallback={<p class="u-set-none">{auto()}</p>}>
      {(r) => (
        <div class="u-set-col u-set-models">
          <Sec title={t("settings.harnesses.model")} id={ids.m} class="u-set-sec">
            <ul class="u-list">
              <li>
                <LRow
                  name={t("settings.harnesses.model")}
                  second={t("settings.harnesses.givesNewThreadsShortName")}
                  trail={
                    <span class="cr mc">
                      {/* Standard only: a built-in role's jobs run at the standard speed (the hub refuses another). */}
                      <Picker
                        placeless
                        allowSpeed={false}
                        none={auto()}
                        clear={t("settings.harnesses.auto")}
                        label={t("settings.harnesses.namingThreads2", { auto: isAuto(r().model) ? auto() : str(r().model) })}
                        harnesses={runsBare}
                        value={isAuto(r().model) ? { ...choiceOf(r()), model: null, harness: null } : choiceOf(r())}
                        onChange={(c) =>
                          void send("role.update", c.model ? { role: str(r().id), model: c.model, ...(c.harness ? { harness: c.harness } : {}), ...(c.effort ? { effort: c.effort } : {}) } : autoOf(str(r().id))).answer.then(() => defaults.read())
                        }
                      />
                    </span>
                  }
                />
              </li>
            </ul>
          </Sec>
          <Sec title={t("settings.harnesses.fallbacks")} id={ids.f} class="u-set-sec">
            <NamingFallbacks role={r()} />
          </Sec>
        </div>
      )}
    </Show>
  );
}

/** The models the naming role falls back to in turn when its own refuses or is down, each at its effort; none: it waits. */
function NamingFallbacks(props: { role: Row }): JSX.Element {
  const list = () => fallbacksOf(props.role);
  const { why, act } = useAct(() => t("settingsInline.settings.notSaved"));
  const put = (next: ReturnType<typeof fallbacksOf>) => act("role.update", fallbacksUpdate(str(props.role.id), next));
  // What the open picker has picked so far: a later model there takes the place of one it added. Gone when it closes.
  let session: FallbackSession | null = null;
  const [shown, setShown] = createSignal<Picked | null>(null);
  return (
    <>
      <Show when={list().length} fallback={<p class="u-set-none">{t("settings.harnesses.noFallbacksWaitsWhileModel")}</p>}>
        <ol class="u-list u-set-num" aria-label={t("settings.harnesses.fallbacks")}>
          <For each={list()}>
            {(f, i) => (
              <li>
                <LRow
                  name={`${i() + 1}. ${f.model}`}
                  second={f.effort ? cap(f.effort) : undefined}
                  trail={
                    <button type="button" class="u-ib" data-tip={t("settingsInline.settings.remove3")} aria-label={t("settings.harnesses.stopFallingBack", { model: f.model })} onClick={() => void put(list().filter((_, j) => j !== i()))}>
                      <Ic i="i-x" />
                    </button>
                  }
                />
              </li>
            )}
          </For>
        </ol>
      </Show>
      <div class="u-set-foot">
        <span class="cr mc">
          {/* Standard only: a built-in role's fallbacks run at the standard speed too. */}
          <Picker
            placeless
            allowSpeed={false}
            none={t("settings.harnesses.addFallback")}
            label={t("settings.harnesses.addFallback")}
            harnesses={runsBare}
            value={{ model: shown()?.model ?? null, harness: shown()?.harness ?? null, effort: shown()?.effort ?? null, place: null }}
            onChange={(c) => {
              const picked = pickFallback(list(), session, c);
              session = picked.session;
              setShown(picked.shown);
              if (picked.next) {
                const sent = picked.session?.sent ?? null;
                // Refused or lost: picking it again sends it again, rather than counting as no change.
                void put(picked.next).then((ok) => {
                  if (!ok) session = unsent(session, sent);
                });
              }
            }}
            onClose={() => {
              session = null;
              setShown(null);
            }}
          />
        </span>
      </div>
      <Why why={why()} />
    </>
  );
}

// ---- a harness's own switch for each model (section 1.5, row 3; gap `harness-models`, its backend on #9980) ----------

/** Whether a JSON schema names a field `name` anywhere: its properties, or any schema nested in it (oneOf, allOf...). */
export function schemaNames(schema: unknown, name: string): boolean {
  if (!schema || typeof schema !== "object") return false;
  const o = schema as Record<string, unknown>;
  const props = o.properties as Record<string, unknown> | undefined;
  if (props && typeof props === "object" && Object.prototype.hasOwnProperty.call(props, name)) return true;
  return Object.values(o).some((v) => (Array.isArray(v) ? v.some((x) => schemaNames(x, name)) : schemaNames(v, name)));
}

/**
 * Whether the hub takes a harness's own switch for each model (section 8.3, gap `harness-models`): its record of
 * settings lists `harness.set_model` with `source` in its args. Read from the record, never by sending to see.
 */
export function harnessModelsTaken(settings: readonly Row[] | null | undefined): boolean {
  const command = (settings ?? []).flatMap((x) => (x.commands as Row[] | undefined) ?? []).find((c) => c.name === "harness.set_model");
  return !!command && schemaNames(command.args, "source");
}

/** The harness's own word on each model on one source: true on, false off; a model left out follows the source. */
export function harnessModelsOf(routing: Row | null | undefined, harness: string, source: string | null): Record<string, boolean> {
  const all = (routing?.harness_models ?? {}) as Record<string, Record<string, Record<string, boolean>>>;
  return (source && all[harnessId(harness)]?.[source]) || {};
}

/**
 * Whether a source has a model on for a harness with no word of its own, as the hub reads it: the switch every harness
 * on it shares and, on pill-router, what is on for this one by default (`pillRouterModelDefaultFor`).
 */
export function sourceModelOn(auth: Auth, model: string, pillRouter: Row | null, harness: string): boolean {
  const key = model.trim();
  const catalogOn = (account: Row | null | undefined): boolean => {
    if (!account) return false;
    const entries = (((account.catalog as Row | undefined)?.models as Row | undefined) ?? {}) as Row;
    const served = ((account.models as Row | undefined) ?? {}) as Row;
    if (!Object.keys(entries).length && !Object.keys(served).length) return true;
    if (Object.prototype.hasOwnProperty.call(entries, key)) return (entries[key] as Row | undefined)?.enabled !== false;
    return Object.prototype.hasOwnProperty.call(served, key);
  };
  if (auth.mode === "pill_router") {
    const m = ((pillRouter?.models ?? {}) as Record<string, Row>)[key];
    return !m || typeof m !== "object" || pillRouterModelDefaultFor(pillRouter, harness, m);
  }
  if (auth.mode === "api") return !!auth.provider && catalogOn(auth.provider);
  if (auth.mode === "account" && auth.account) {
    const entry = ((((auth.account.catalog as Row | undefined)?.models as Row | undefined) ?? {}) as Row)[key] as Row | undefined;
    return !entry || entry.enabled !== false;
  }
  return true;
}

/**
 * Whether a model is on for this harness, as the hub has it (`harness_model_enabled_linked`, #9980; Hive's ruling on
 * review 1, P2-3, over section 7.12's "off from any other provider"): its own word where it has one, else the source's
 * own switch. So the page never says "0 of N on" while the harness runs them.
 */
export function harnessModelOn(word: boolean | undefined, sourceOn: boolean): boolean {
  return word ?? sourceOn;
}

/**
 * Whether a harness's page draws its Models section: the hub takes its switches, it has a source to run on, and it
 * could run, or has its own word on, at least one model. With none (its provider turned off, whatever its catalog, or
 * pill-router with every model off and no word kept for this harness) the section is left out, as with nothing set up:
 * Models never reads "0 of 0 on" (#28877, #14045). `picks`: its models are picked in the Add models sheet from here,
 * so the section stays with none on, for the button that opens it.
 */
export function showsHarnessModels(ready: boolean, source: string | null, listed: number, picks = false): boolean {
  return ready && !!source && (listed > 0 || picks);
}

/** "Models" on a harness's page: a switch for each model its source lists, held for this harness and source alone. */
function HarnessModels(props: { harness: string; auth: Auth; d: ReturnType<typeof useModelsData>; onPick: () => void }): JSX.Element {
  const models = useRows("model", () => ({ kind: "model", order: [{ field: "name" }] }));
  const routing = () => props.d.routing();
  const settings = useSettings();
  const ready = () => harnessModelsTaken(settings());
  // The hub's `source_key_for_auth`: null with no provider to run on (one removed, or Pi not set up).
  const source = () => sourceKey(props.harness, props.auth);
  const words = () => harnessModelsOf(routing(), props.harness, source());
  const added = () => props.d.items().filter(props.d.installed).map((i) => str(props.d.rowOf(i)?.name) || i.name);
  // An AI lab's harness lists only what it runs itself, whatever its provider or pill-router serves besides.
  const native = createMemo(() => nativeBound(props.harness, props.auth, models(), props.d.accounts(), props.d.pillRouter()));
  const listed = createMemo(() =>
    models().filter(
      (m) => native()(m) && !hiddenFromHarness(props.harness, m, props.d.accounts(), props.auth, props.d.pillRouter()) && (couldRun(m, added(), props.d.accounts(), props.d.authOf, props.d.pillRouter()).includes(props.harness) || offByDefault(m, props.harness, props.d.accounts(), props.auth, props.d.pillRouter()) || words()[str(m.name)] !== undefined),
    ),
  );
  const switches = createModelSwitches({
    lane: () => `harness:${harnessId(props.harness)}:${source() ?? ""}`,
    command: (model, enabled) => ({ name: "harness.set_model", args: { harness: harnessId(props.harness), source: source(), model, enabled } }),
    rev: () => rev(),
    named: (model) => labelOf(models().find((m) => str(m.name) === model) ?? ({ name: model } as Row)),
  });
  // On an API provider a model goes by the name the provider's own list gives it, as in the Add models sheet.
  const labels = createMemo(() => (props.auth.mode === "api" && props.auth.provider ? modelLabels(catalogOf(props.auth.provider).models) : new Map<string, string>()));
  const labelOf = (m: Row) => labels().get(str(m.name)) || str(m.label) || str(m.name);
  // Muse Code on pill-router: what it is named for, some of it off until it is turned on.
  const onRouter = () => props.auth.mode === "pill_router" && harnessId(props.harness) === "muse";
  // Its models are picked from what the provider lists, or pill-router names Muse Code for (none: nothing to add): the
  // way back to that sheet, whatever is on.
  const picks = () => picksModels() && ((props.auth.mode === "api" && !!props.auth.provider) || (onRouter() && routedTo(props.harness, props.d.pillRouter()).length > 0)) && runnable(props.auth, props.d.pillRouter());
  // How each is paid for, which is what has one on or off by default for Muse Code on pill-router: said only where they
  // differ, as the sheet does.
  const paid = createMemo(() => {
    const by = new Map<string, Origin[]>();
    if (!onRouter()) return by;
    for (const m of listed()) {
      const routed = routedModel(props.d.pillRouter(), str(m.name));
      if (routed) by.set(str(m.name), originsOf(routed));
    }
    return new Set([...by.values()].flat()).size > 1 ? by : new Map<string, Origin[]>();
  });
  /** Each model on or off by the hub's word, whatever is pressed since. */
  const enabled = createMemo(() => new Map(listed().map((m) => [str(m.name), harnessModelOn(words()[str(m.name)], sourceModelOn(props.auth, str(m.name), props.d.pillRouter(), props.harness))] as const)));
  const on = (m: Row) => switches.on(str(m.name), enabled().get(str(m.name)) ?? false);
  const count = createMemo(() => switches.tally(enabled()));
  // Switched here, a row stays though it is no longer what is shown, until something else is asked for.
  const [stays, setStays] = createSignal<ReadonlySet<string>>(new Set<string>(), { ownedWrite: true });
  // Another source by its key: an effect compares nothing, so on `source` itself every row the hub writes would clear it.
  const from = createMemo(source);
  createEffect(from, () => void setStays(new Set<string>()));
  const { q, type, asked, found } = createFind(listed, (m) => `${str(m.name)} ${labelOf(m)}`);
  const [show, setShow] = createSignal<"on" | "all">("all");
  const shown = createMemo(() => (show() === "all" ? found() : found().filter((m) => on(m) || stays().has(str(m.name)))));
  const rev = () => Number(props.d.m.workspace()?.rev ?? 0);
  const set = (m: Row, enabled: boolean) => {
    setStays((was) => new Set(was).add(str(m.name)));
    switches.press(str(m.name), enabled);
  };
  const sid = uid("hm");
  if (props.d.several(props.harness)) return <SourcedModels harness={props.harness} label={props.d.labelOf(props.harness)} accounts={props.d.accounts()} auth={props.auth} routing={routing()} pillRouter={props.d.pillRouter()} models={models()} rev={rev()} onPick={props.onPick} />;
  return (
    <Show when={showsHarnessModels(ready(), source(), listed().length, picks())}>
      <Sec title={t("settings.harnesses.models2")} id={sid} class={picks() ? (listed().length ? "u-set-sec ms-models pr-adds" : "u-set-sec ms-models") : "u-set-sec"}>
        <Show when={picks()}>
          <div class="u-set-head-act">
            <Btn kind="pri" icon="i-plus" aria-haspopup="dialog" onClick={props.onPick}>
              {t("settings.pillRouter.addModels")}
            </Btn>
          </div>
        </Show>
        <Show when={listed().length}>
          <span class="u-set-note">{t("settings.harnesses.modelsOn", { n: count(), n2: listed().length })}</span>
        </Show>
        <Show when={listed().length > 8}>
          <div class="u-set-bar">
            <label class="u-set-find">
              <span class="sr">{t("settings.harnesses.searchModels")}</span>
              <input class="u-input" type="search" autocorrect="off" spellcheck="false" value={q()} placeholder={t("settings.harnesses.searchModels")} onInput={(e) => (setStays(new Set<string>()), type(e.currentTarget.value))} />
            </label>
            <Select aria-label={t("settings.updates.show")} value={show()} options={[{ value: "on", name: t("settings.places.on") }, { value: "all", name: t("settingsInline.advancedWords.all") }]} onChange={(v) => (setStays(new Set<string>()), setShow(v as "on" | "all"))} />
          </div>
        </Show>
        <Show when={shown().length} fallback={<p class="u-set-none">{asked() ? t("settings.harnesses.noModelCalled", { q: asked() }) : t("settings.harnesses.noModel")}</p>}>
          <ul class="u-list" data-models aria-labelledby={sid}>
            <VirtualRows each={shown()} by={(m) => str(m.name)}>
              {(m) => {
                const said = uid("hms");
                const kinds = uid("hmp");
                const origins = () => paid().get(str(m().name)) ?? [];
                return (
                  <li data-model={str(m().name)}>
                    <Toggle
                      label={labelOf(m())}
                      hint={labelOf(m()) !== str(m().name) ? str(m().name) : undefined}
                      note={
                        <>
                          <Show when={origins().length}>
                            <span id={kinds}>
                              <EntryMeta e={{ origins: origins(), caps: [], context: "", available: true }} />
                            </span>
                          </Show>
                          <SwitchSays of={switches} model={str(m().name)} id={said} />
                        </>
                      }
                      describedBy={[origins().length ? kinds : "", switches.why(str(m().name)) ? said : ""].filter(Boolean).join(" ") || undefined}
                      checked={on(m())}
                      onChange={(v) => set(m(), v)}
                    />
                  </li>
                );
              }}
            </VirtualRows>
          </ul>
        </Show>
      </Sec>
    </Show>
  );
}

/**
 * An account (a sign-in, never an API provider): its sign-in with Sign in again and Sign out (asked first), its models,
 * its usage and its banked resets. No "Access": the hub binds an account to no project (G43), so this page writes no
 * reach, and it sends no `api_provider.*`: those are an API provider's alone (review 1, P1-2).
 */
export function AccountPage(props: { name: string; d: ReturnType<typeof useModelsData> }): JSX.Element {
  const a = () => props.d.accounts().find((x) => str(x.name) === props.name) ?? null;
  // OpenAI's sign-in on a workspace that added Codex Security but not Codex speaks for Codex Security.
  const added = () => props.d.harnesses().filter((h) => h.state !== "available").map((h) => str(h.name));
  const harness = () => (a() ? accountPageHarness(a()!, added()) : null);
  const ids = { acct: uid("ap"), models: uid("am"), use: uid("au") };
  // A ledger like every page of Models (section 7.12, "A page is a ledger"): the account, its models in a section of
  // their own (as an API provider's page and pill-router's), then its usage. Nothing boxed.
  return (
    <Show when={a()} fallback={<p class="u-set-none">{props.d.loaded() ? t("settings.harnesses.accountGone") : ""}</p>}>
      {(acct) => (
        <div class="u-set-col u-set-models acx">
          <Sec title={t("settingsInline.harnesses.account")} id={ids.acct} class="u-set-sec hx-acct">
            {/* The account row itself goes to the panel (review 2 of U5-B, R2-4): an own sign-in beside a leased one, an
                older key account and one no harness signs in each act on the account this page names. */}
            <AccountPanel harness={harness() ?? ""} label={harness() ? props.d.labelOf(harness()!) : accountLabel(acct())} accounts={props.d.accounts()} account={str(acct().name)} />
          </Sec>
          {/* Its models once it is signed in: never an empty Models heading and Add a model while a sign-in waits or failed. */}
          <Show when={signedIn(acct())}>
            <Sec title={t("settings.harnesses.models2")} id={ids.models} class="u-set-sec acx-models-sec">
              <ModelsPanel account={acct()} sub={subFor(providerOf(acct()))} discovers={accountDiscovers(acct()) && !isLeased(acct())} labelledBy={ids.models} />
            </Sec>
          </Show>
          <Show when={hasUsage(acct())}>
            <Sec title={t("settings.harnesses.usage")} id={ids.use} class="u-set-sec hx-use">
              <ul class="u-list acx-rows acx-usage" aria-labelledby={ids.use}>
                <UsageWindows account={acct()} />
              </ul>
              <div class="acx-banked">
                <BankedRows account={acct()} />
              </div>
            </Sec>
          </Show>
        </div>
      )}
    </Show>
  );
}

/** Providers just added here whose rows are still on their way: their page waits for them, never "gone". */
const [arrivingOf, setArriving] = createSignal<ReadonlySet<string>>(new Set<string>(), { ownedWrite: true });
// Another hub's accounts may go by the same names (`links` goes the same way, in Auth.tsx).
onHubSwitch(() => void setArriving(new Set<string>()));

/** The sign-in links whose account's row has been here since: what each said was coming has come. */
const landedLinks = new WeakSet<object>();

/**
 * Whether an account with no row is on its way, just added or its sign-in link come first, rather than gone. Each add
 * and each link speaks for one row: once that is in (`rowsLanded`) it is spent, so the account removed after is gone,
 * and one added later by the same name is waited for afresh.
 */
function onItsWay(name: string): boolean {
  const link = links()[name];
  return arrivingOf().has(name) || (!!link && !landedLinks.has(link));
}

/** These accounts' rows are in: the adds and the links that spoke for them are spent. */
function rowsLanded(names: readonly string[], sent: ReturnType<typeof links>, adding: ReadonlySet<string>): void {
  for (const name of names) if (sent[name]) landedLinks.add(sent[name]!);
  if (names.some((name) => adding.has(name))) setArriving((was) => new Set([...was].filter((name) => !names.includes(name))));
}

/**
 * `models/provider/<name>`: an API provider's own page, or a sign-in account's (no Access, no `api_provider.*`). Chosen
 * once the accounts are read, and again if the row changes kind, so an account never opens as an API provider. An
 * account whose sign-in link came before its row is on its way: neither page (an API provider's Remove would send
 * `api_provider.remove` for it) until its row is in.
 */
function ProviderOrAccount(props: { name: string; d: ReturnType<typeof useModelsData> }): JSX.Element {
  const acct = () => props.d.accounts().find((x) => str(x.name) === props.name) ?? null;
  const isAccount = () => !!acct() && !isApiProvider(acct()!);
  const adding = () => arrivingOf().has(props.name);
  const arriving = () => !acct() && onItsWay(props.name);
  // Drawn once, it stays while its row is here, or on its way. The accounts are not all in for a moment whenever one is
  // added anywhere (its name comes before its row) and through a reconnect's catch-up: a page put away then and drawn
  // again would lose what is open on it, such as a model's capabilities half changed, and one just added would blink. One
  // that was here and is gone is not on its way.
  const ready = createMemo<boolean>((was) => props.d.loaded() || (was === true && (!!acct() || arriving())));
  return (
    <Show when={ready()}>
      <Show
        when={isAccount()}
        fallback={
          <Show when={!arriving()} fallback={<p class="us-none" role="status">{adding() ? t("settings.harnesses.addingProvider") : t("settings.harnesses.addingAccount")}</p>}>
            <ProviderPage name={props.name} accounts={props.d.accounts()} harnesses={props.d.runningOn(props.name)} />
          </Show>
        }
      >
        <AccountPage name={props.name} d={props.d} />
      </Show>
    </Show>
  );
}

/** Which page of Models an address draws. `provider` alone is the page Models: Back from a provider lands there. */
export type ModelsPageKind = "models" | "naming" | "prices" | "provider-add" | "router-connect" | "router" | "provider" | "harness-add" | "harness";
export function modelsPageOf(path: readonly string[]): ModelsPageKind {
  const [a, b, c] = path;
  if (!a) return "models";
  if (a === "naming") return "naming";
  if (a === "prices") return "prices";
  if (a === "provider") {
    if (!b) return "models";
    if (b === "add") return c === "router" ? "router-connect" : "provider-add";
    return b === "router" ? "router" : "provider";
  }
  return b === "add" ? "harness-add" : "harness";
}

/**
 * Where Back leads from a page of Models (the shell's `up`): a provider's page, adding one and pill-router's go to the
 * page Models (never to `models/provider`, which is the same page: review 2 of U5-B); a page under one of them goes to
 * it; a fallback of "Naming threads" and a model's price go to their list.
 */
export function modelsUp(path: readonly string[]): string[] {
  const [a, b, c] = path;
  if (a === "provider") {
    if (path.length <= 2) return [];
    // "Connect pill-router" and an API preset's form are under "Add provider".
    if (b === "add") return path.length === 3 ? ["provider", "add"] : ["provider", "add", c!];
    return ["provider", b!];
  }
  if (a === "naming" || a === "prices") return path.length > 1 ? [a] : [];
  return path.length > 1 ? [a!] : [];
}

/** A provider added for a harness that is not on it: which, and the one press that tries again. */
function Unswitched(props: { label: string; provider: string; busy: boolean; onRetry: () => void }): JSX.Element {
  return (
    <div class="u-set-col u-set-models hx-missed" role="alert">
      <p class="u-set-fail">{t("settings.harnesses.didntSwitch", { label: props.label, provider: props.provider })}</p>
      <Btn disabled={props.busy} onClick={props.onRetry}>
        {t("settingsInline.settings.tryAgain")}
      </Btn>
    </div>
  );
}

/** The area Models: the page at `path`, inside Settings (the shell draws the bar from `modelsTitle`). */
export function ModelsArea(props: { path: string[]; go: ModelsGo }): JSX.Element {
  const d = useModelsData();
  // Presses on the pages the window also draws go to this area's addresses while it is on screen.
  createEffect(
    () => props.go,
    (go) => void setModelsGo((path, opts) => go("models", path, opts)),
  );
  onCleanupArea(() => setModelsGo(null));
  // A sign-in link names its account: the page of the harness it signs in.
  const at = () => props.path.join("/");
  // The Add models sheet, drawn once over every page: a page only says which harness it is for.
  const [picking, setPicking] = createSignal<Picking | null>(null);
  const models = useRows("model", () => ({ kind: "model", order: [{ field: "name" }] }));
  const [missed, setMissed] = createSignal<{ harness: string; added: Added; was: string } | null>(null, { ownedWrite: true });
  const waysOf = (harness: string) => waysKey(d.authOf(harness), d.several(harness) ? sourcesNow(harness, d.accounts(), d.routing(), d.authOf(harness)) : undefined);
  // Put on that provider by hand, or on anything else: that it didn't switch is no longer so, or no longer wanted.
  createEffect(
    () => !!missed() && waysOf(missed()!.harness) !== missed()!.was,
    (moved) => void (moved && setMissed(null)),
  );
  const [moving, setMoving] = createSignal(false);
  // A provider added for a harness: its page again, the harness put on the provider, then the provider's models to pick
  // from, unless the one it has was named by hand (it lists none) or the member has gone elsewhere meanwhile.
  const connect = async (harness: string, added: Added) => {
    setMissed(null);
    setMoving(true);
    const ok = await connectProvider(harness, added.provider, d.several(harness) ? sourcesNow(harness, d.accounts(), d.routing(), d.authOf(harness)) : undefined);
    setMoving(false);
    if (!ok) return void setMissed({ harness, added, was: waysOf(harness) });
    if (picksModels() && !added.named && at() === harness) setPicking({ harness, label: d.labelOf(harness), added: `api:${added.provider}` });
  };
  const addedTo = (harness: string, added: Added) => {
    props.go("models", [harness], { replace: true });
    void connect(harness, added);
  };
  // Added for none in particular: its own page.
  const addedAlone = (added: Added) => {
    setArriving((was) => new Set([...was, added.provider]));
    props.go("models", ["provider", added.provider], { replace: true });
  };
  // A thing that is gone (removed here or elsewhere) leaves its page for the area's own, once the rows are in. An
  // account whose sign-in link came before its row (the hub's link opens its page as it is added) is on its way, not
  // gone: it leaves only once it was here and is no longer. Every account's row counts, not only the one on screen.
  createEffect(
    () => ({ names: d.accounts().map((x) => str(x.name)), sent: links(), adding: arrivingOf() }),
    ({ names, sent, adding }) => rowsLanded(names, sent, adding),
  );
  createEffect(
    () => {
      if (!d.loaded()) return "";
      const [a, b] = props.path;
      if (!a || a === "naming" || a === "prices") return "";
      if (a === "provider") {
        if (!b || b === "add") return "";
        if (b === "router") return d.pillRouter() ? "" : "gone";
        return d.accounts().some((x) => str(x.name) === b) || onItsWay(b) ? "" : "gone";
      }
      return d.items().some((i) => i.name === a) ? "" : "gone";
    },
    // In place of the gone page (or back onto Models when it is the screen behind): Back from Models never lands on it
    // again to be sent on once more (Disconnect, Remove).
    (gone) => void (gone && props.go("models", [], { replace: true })),
  );
  return (
    <>
    <PickModels picking={picking()} onClose={() => setPicking(null)} accounts={d.accounts()} authOf={d.authOf} routing={d.routing()} pillRouter={d.pillRouter()} models={models()} />
    <Show when={at()} fallback={<ModelsPage go={props.go} d={d} />} keyed>
      {(p) => {
        const [a = "", b] = props.path;
        const kind = modelsPageOf(props.path);
        if (kind === "models") return <ModelsPage go={props.go} d={d} />;
        if (kind === "naming") return <NamingPage />;
        // `#/settings/models/prices/<model>` (Usage's "Set prices" with one unpriced model): its editor opens on it.
        if (kind === "prices") {
          if (b) priceFor(b);
          return <ModelPricesPart />;
        }
        // Connecting: the harnesses it could serve, those not set up chosen to start (none that runs already).
        if (kind === "router-connect") return <PillRouterConnectPage harnesses={d.routable().map((h) => ({ name: h.name, label: h.label, ready: runnable(h.auth, null), words: harnessRowWords(h.auth, null, null, { harness: h.name, accounts: d.accounts() }).words, sources: h.sources }))} />;
        // pill-router first while none is connected: the one way in that serves every harness.
        if (kind === "provider-add") return <AddProviderFlow done={() => props.go("models")} onAdded={addedAlone} onPillRouter={d.pillRouter() ? undefined : () => props.go("models", ["provider", "add", "router"])} />;
        if (kind === "harness-add")
          return <AddProviderFlow harness={{ id: harnessId(a), label: d.labelOf(a) }} switches={!d.several(a) && runnable(d.authOf(a), d.pillRouter())} done={() => props.go("models", [a], { replace: true })} onAdded={(added) => addedTo(a, added)} />;
        if (kind === "router") return <PillRouterPage harnesses={d.onPillRouter()} routes={d.routable()} accounts={d.accounts()} several={d.sourcesOffered()} />;
        if (kind === "provider") return <ProviderOrAccount name={b ?? ""} d={d} />;
        void p;
        return (
          <>
          <Show when={missed()?.harness === a && missed()}>
            {(m) => <Unswitched label={d.labelOf(a)} provider={m().added.provider} busy={moving()} onRetry={() => void connect(a, m().added)} />}
          </Show>
          <HarnessPage
            harness={a}
            label={d.labelOf(a)}
            accounts={d.accounts()}
            auth={d.authOf(a)}
            pillRouter={d.pillRouter()}
            routing={d.routing()}
            row={d.byName().get(a.toLowerCase())}
            onAdd={() => props.go("models", [a, "add"])}
            onOpenPlaces={() => props.go("places")}
            go={props.go}
            several={d.several(a)}
            models={
              <Show when={d.several(a) ? a : false} keyed fallback={<HarnessModels harness={a} auth={d.authOf(a)} d={d} onPick={() => setPicking({ harness: a, label: d.labelOf(a) })} />}>
                <HarnessModels harness={a} auth={d.authOf(a)} d={d} onPick={() => setPicking({ harness: a, label: d.labelOf(a) })} />
              </Show>
            }
          />
          </>
        );
      }}
    </Show>
    </>
  );
}
