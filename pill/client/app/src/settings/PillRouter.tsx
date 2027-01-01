// The workspace's pill-router, in Settings, Harnesses: one router, local or remote, a harness may be put on instead of
// its own account or an API provider. Not connected, a small card with the way to connect it; connected, one row that
// opens its page (`pr:`): its address and key, on or off, how it answered, the harnesses on it, the models it routes
// (each on or off) and disconnecting it. Connecting first looks at the address (`pill_router.probe`, the app's own read:
// with the key typed, never the one the hub keeps), then sends `pill_router.connect`. A key goes in once and is never
// shown again: the hub keeps it, the record says only whether there is one.
//
// A harness's own page offers pill-router beside Account and API Provider (Harnesses.tsx); while one runs on it, the
// panel here says what it gets.

import { For, Show, createEffect, createMemo, createSignal } from "solid-js";
import { useRows } from "../sync";
import { AddModelsModal } from "./AddModelsModal";
import { routerApiEntries } from "./addModels";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Switch as Toggle } from "@ui-sdk/solid/switch";
import { hasFeature } from "../features";
import { useModel } from "../model";
import { the } from "../sync";
import { Pg, now, str } from "../ui";
import { shortAgo } from "../shell/threadOrder";
import { agoTight } from "../hive/agoSaid";
import { FormRow, Sheet, TextIn, Why, uid, useAct } from "./Form";
import { SwitchSays, createModelSwitches } from "./modelSwitches";
import { VirtualRows, createFind } from "./virtualList";
import { Confirm } from "./Overlay";
import { Btn } from "../kit/Button";
import { Row as LRow, Sec } from "../kit/Row";

import { Fact, RowSwitch, closeModels, openModels, readAccounts, swapModels } from "./Auth";
import {
  PILL_ROUTER_DEFAULT_URL,
  changeRouterArgs,
  changeRouterNeedsKey,
  harnessId,
  harnessRowWords,
  inputModalityTags,
  offWords,
  pillRouterModels,
  pillRouterOffArgs,
  pillRouterState,
  pillRouterTraits,
  probeWords,
  routerMoved,
  routerRefusal,
  routerSourceArgs,
  routerUrlProblem,
  setAuthArgs,
  tierKinds,
  wayInCommand,
  wireTags,
} from "./harnessAuth";
import type { Auth, HarnessSources } from "./harnessAuth";
import { harnessLabel, pillRouterCouldOffer, pillRouterOffers } from "../thread/modelHarnesses";
import { toast } from "../kit/Toast";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import { factComma, nameComma } from "./commas";

/** pill-router's page, under Harnesses. */
export const PR_PAGE = "pr:";
/** Connecting pill-router, under Harnesses. */
export const PR_CONNECT = "pr:connect";
/** Whether a Harnesses detail key is one of pill-router's. */
export const isPillRouterKey = (key: string | null | undefined) => !!key && key.startsWith(PR_PAGE);

/** The workspace's pill-router (`workspace.pill_router`), null where none is connected. */
export function usePillRouter(): () => Row | null {
  const m = useModel();
  return () => (m.workspace()?.pill_router as Row | undefined) ?? null;
}

/** The hub's reason as said here, as the connect page says it too (`routerRefusal`). */
const causeWords = (cause: unknown, fallback = t("settings.pillRouter.pillRouterDidntAnswerExpected")) => routerRefusal(cause, fallback);

/** What is wrong with the address typed, under its field: nothing while it is empty (the button waits instead). */
export function AddressProblem(props: { url: string; class?: string }): JSX.Element {
  const problem = () => (props.url.trim() ? routerUrlProblem(props.url) : "");
  return (
    <Show when={problem()}>
      <p class={props.class ?? "q bad pr-why"} role="status">
        {problem()}
      </p>
    </Show>
  );
}

/**
 * How pill-router stands, for its page: when it was last looked at and what it said, each a short fact of its own
 * (`facts`), or why not. `words`: all of it in a line.
 */
function connectionLine(pr: Row): { words: string; bad: boolean; facts?: string[] } {
  const state = pillRouterState(pr);
  const status = (pr.status ?? null) as Row | null;
  if (state === "off") return { words: t("settingsInline.advancedWords.off"), bad: false };
  if (state === "checking" || !status) return { words: t("settingsInline.updates.checking"), bad: false };
  if (state === "key" || state === "down") return { words: causeWords(status.cause), bad: true };
  const at = Number(status.checked_at ?? 0);
  const facts = [at ? t("settings.pillRouter.synced", { shortAgo: agoTight(shortAgo(at, now())) }) : t("settings.pillRouter.synced2"), ...pillRouterTraits(status, pillRouterModels(pr).length)];
  return { words: facts.join(factComma()), bad: false, facts };
}

/** What a look found, as the hub answers `pill_router.probe`. */
interface Probed {
  url?: string;
  status?: Row | null;
  models?: Row[] | null;
}

/**
 * Connecting pill-router, as its connect page and the setup guide both draw it: its address (this machine's, to
 * start) checked as typed (`routerUrlProblem`), a key where it takes one, a look first if wanted (`pill_router.probe`,
 * the app's own read with the key typed, never the one the hub keeps), then `pill_router.connect` and each harness
 * chosen put on it (`harness.set_auth`). `connecting` holds from the first press until the last of them has answered.
 */
export function useRouterConnect() {
  const [url, setUrlNow] = createSignal(PILL_ROUTER_DEFAULT_URL);
  const [key, setKeyNow] = createSignal("");
  const [found, setFound] = createSignal<{ words: string; bad: boolean } | null>(null);
  const [testing, setTesting] = createSignal(false);
  const [connecting, setConnecting] = createSignal(false);
  const { why, busy, act, setWhy } = useAct(() => t("settingsInline.harnesses.notConnected"), (r) => routerRefusal(r, ""));
  const ready = () => !!url().trim() && !routerUrlProblem(url());
  // Each look is numbered: an answer for a look that is no longer the latest (the address or key changed since, or
  // another look began) is dropped, so the line never speaks of an address no longer in the field.
  let probeSeq = 0;
  const edited = () => {
    probeSeq++;
    setFound(null);
    setTesting(false);
  };
  const setUrl = (v: string) => (setUrlNow(v), edited());
  const setKey = (v: string) => (setKeyNow(v), edited());
  const test = async () => {
    if (testing() || !ready()) return;
    const mine = ++probeSeq;
    setTesting(true);
    setFound(null);
    try {
      const k = key().trim();
      const got = await the().read<Probed>("pill_router.probe", { url: url().trim(), ...(k ? { api_key: k } : {}) });
      if (mine === probeSeq) setFound(probeWords(got));
    } catch (e) {
      if (mine === probeSeq) setFound({ words: routerRefusal(e, t("settings.pillRouter.couldntTestCheckAddress")), bad: true });
    } finally {
      if (mine === probeSeq) setTesting(false);
    }
  };
  /**
   * Connects, then puts each harness named (by the name its row has) on it, one after another. True once connected;
   * a harness the hub refused stays as it was, and is named (`missed`). `sources`: what a harness on several runs on
   * now, so pill-router joins them rather than taking their place.
   */
  const connect = async (route: readonly string[] = [], sources: (harness: string) => HarnessSources | undefined = () => undefined): Promise<{ ok: boolean; missed: string[] }> => {
    if (!ready() || connecting()) return { ok: false, missed: [] };
    setConnecting(true);
    try {
      const k = key().trim();
      if (!(await act("pill_router.connect", { url: url().trim(), ...(k ? { key: k } : {}) }))) return { ok: false, missed: [] };
      setKeyNow("");
      const missed: string[] = [];
      let fault = "";
      for (const h of route) {
        const way = wayInCommand(h, "pill_router", sources(h));
        if (way && !(await act(way.name, way.args))) {
          missed.push(h);
          fault ||= why();
        }
      }
      if (fault) setWhy(fault);
      void readAccounts();
      return { ok: true, missed };
    } finally {
      setConnecting(false);
    }
  };
  return { url, setUrl, key, setKey, found, testing, test, connect, connecting, ready, why, busy: () => busy() || connecting() };
}

/** A harness the connect page offers to put on pill-router: the name its row has, its label, and how it runs now. */
export interface RouteChoice {
  name: string;
  label: string;
  /** It can run now (signed in, or on an API provider): left as it is unless chosen. */
  ready: boolean;
  /** How it runs now, in a few words (`harnessRowWords`). */
  words: string;
  /** What one on several sources runs on now; left out for a harness, or a hub, on one at a time. */
  sources?: HarnessSources;
}

/**
 * Connecting pill-router (`pr:connect`): its address (this machine's, to start), a key where it takes one, a look at it
 * first if wanted, the installed harnesses to put on it (those not set up chosen to start; one that runs already left
 * as it is unless chosen), then Connect. Once connected and every harness chosen has answered, its page opens.
 */
export function PillRouterConnectPage(props: { harnesses?: RouteChoice[] }): JSX.Element {
  const pr = usePillRouter();
  const c = useRouterConnect();
  // What the member changed; the rest as they start: a harness not set up chosen, one that runs left alone.
  const [picked, setPicked] = createSignal<Record<string, boolean>>({});
  const chosen = (h: RouteChoice) => picked()[h.name] ?? !h.ready;
  const choices = () => props.harnesses ?? [];
  const id = uid("prc");
  // Connected (here, or from another device): its page, in place of this one, so its Back never comes back here
  // to be sent on again. Not while connecting here: every harness chosen is put on it first.
  createEffect(
    () => !!pr() && !c.connecting(),
    (on) => {
      if (on) swapModels(PR_PAGE, t("settings.harnessAuth.pillRouter"));
    },
  );
  const connect = async () => {
    const route = choices().filter(chosen);
    const done = await c.connect(
      route.map((h) => h.name),
      (name) => route.find((h) => h.name === name)?.sources,
    );
    if (done.ok && done.missed.length) {
      const named = route.filter((h) => done.missed.includes(h.name)).map((h) => h.label);
      toast({ text: t("settings.pillRouter.notMovedPillRouter", { named: named.join(nameComma()) }), tone: "fault" });
    }
  };
  // A ledger section of its own (section 7.12, "A page is a ledger"): the form flat under its name, nothing boxed.
  return (
    <div class="u-set-col u-set-models acx pr">
      <Sec title={t("settings.harnesses.connectPillRouter")} id={`${id}-h`} class="u-set-sec pr-connect">
        <Sheet label={t("settings.harnesses.connectPillRouter")} ok={c.connecting() ? t("settings.devices.connecting") : t("settingsInline.pillRouter.connect")} why={c.why()} busy={c.busy()} can={c.ready()} onSubmit={() => void connect()} onCancel={() => !c.connecting() && closeModels()} holdCancel={c.connecting()}>
          <FormRow label={t("settingsInline.devices.address")} id={`${id}-u`}>
            <TextIn id={`${id}-u`} value={c.url()} onInput={c.setUrl} placeholder={PILL_ROUTER_DEFAULT_URL} inputMode="url" code required />
            <AddressProblem url={c.url()} />
          </FormRow>
          <FormRow label={t("settings.sandboxes.apiKey")} id={`${id}-k`}>
            <TextIn id={`${id}-k`} type="password" value={c.key()} onInput={c.setKey} placeholder={t("settings.pillRouter.leaveBlankIfNone")} code />
          </FormRow>
          <div class="stfr pr-test">
            <span class="ilb" aria-hidden="true" />
            <div class="stfv">
              <Btn disabled={c.testing() || !c.ready()} onClick={() => void c.test()}>
                {t("settingsInline.auth.testConnection")}
              </Btn>
              <span class={c.found()?.bad ? "q bad" : "q"} role="status" aria-live="polite">
                {c.testing() ? t("settingsInline.deviceConnections.testing") : (c.found()?.words ?? "")}
              </span>
            </div>
          </div>
          <Show when={choices().length}>
            <FormRow label={t("settings.harnesses.harnesses2")} id={`${id}-r`}>
              <ul class="u-list acx-rows pr-route">
                <For each={choices()} keyed={(h) => h.name}>
                  {(h) => (
                    <li data-harness={h().name}>
                      <LRow
                        icon={<Pg harness={h().name} />}
                        name={h().label}
                        second={h().words}
                        trail={<RowSwitch checked={chosen(h())} label={t("settings.pillRouter.putPillRouter", { label: h().label })} disabled={c.busy()} onCheckedChange={(on: boolean) => setPicked((p) => ({ ...p, [h().name]: on }))} />}
                      />
                    </li>
                  )}
                </For>
              </ul>
            </FormRow>
          </Show>
        </Sheet>
      </Sec>
    </div>
  );
}

/**
 * Changing where pill-router is or its key (`pill_router.update`): a new key, or the one kept let go, never both. Its
 * key goes only to the address it was given for, so a move with a key kept waits for the key again or Clear key.
 */
function ChangeSheet(props: { pr: Row; done: () => void }): JSX.Element {
  const [url, setUrl] = createSignal(str(props.pr.url));
  const [key, setKey] = createSignal("");
  const [clear, setClear] = createSignal(false);
  const { why, busy, act } = useAct(() => t("settingsInline.form.notChanged"), (r) => routerRefusal(r, ""));
  const id = uid("prx");
  const change = () => ({ url: url(), key: key(), clear: clear() });
  const hasKey = () => props.pr.has_key === true;
  const moved = () => routerMoved(props.pr, url());
  const needsKey = () => changeRouterNeedsKey(props.pr, change());
  const args = () => (routerUrlProblem(url()) ? null : changeRouterArgs(props.pr, change()));
  const save = async () => {
    const a = args();
    if (a && (await act("pill_router.update", a))) (setKey(""), void readAccounts(), props.done());
  };
  return (
    <Sheet label={t("settings.pillRouter.changePillRouterConnection")} ok={t("settingsInline.settings.save")} why={why()} busy={busy()} can={!!args()} onSubmit={() => void save()} onCancel={props.done}>
      <FormRow label={t("settingsInline.devices.address")} id={`${id}-u`}>
        <TextIn id={`${id}-u`} value={url()} onInput={setUrl} placeholder={PILL_ROUTER_DEFAULT_URL} inputMode="url" code required />
        <AddressProblem url={url()} />
      </FormRow>
      <FormRow label={hasKey() ? t("settings.pillRouter.newApiKey") : t("settings.sandboxes.apiKey")} id={`${id}-k`}>
        <TextIn id={`${id}-k`} type="password" value={key()} onInput={(v) => (setKey(v), v.trim() && setClear(false))} placeholder={hasKey() ? t("settings.pillRouter.blankKeepsCurrentKey") : t("settings.pillRouter.leaveBlankIfNone")} code />
      </FormRow>
      <Show when={hasKey()}>
        <FormRow label={t("settings.pillRouter.clearKey")} id={`${id}-c`}>
          <Toggle class="u-switch" checked={clear()} disabled={!!key().trim()} aria-label={t("settings.pillRouter.clearSavedKey")} onCheckedChange={(on: boolean) => setClear(on)}>
            <i />
          </Toggle>
        </FormRow>
      </Show>
      <Show when={needsKey()}>
        <p class="q pr-hint" role="status">
          {t("settings.pillRouter.savedKeyOnlyGoesCurrent")}
        </p>
      </Show>
      <Show when={moved() && !routerUrlProblem(url())}>
        <p class="q pr-hint">{t("settings.pillRouter.modelsListedAgainOnceNew")}</p>
      </Show>
    </Sheet>
  );
}

/** A harness pill-router's page lists, to put on it or take off: the name its row has, its label, how it runs now. */
export interface RouteRow {
  name: string;
  label: string;
  auth: Auth;
  /** What one on several sources runs on now; left out for a harness, or a hub, on one at a time. */
  sources?: HarnessSources;
}

/**
 * pill-router's own page (`pr:`): how it stands, its address and key, on or off, its connection, each harness that can
 * run on it with its switch (`routes`), its models, and disconnecting it, which names the harnesses on it (`harnesses`,
 * by their labels).
 */
export function PillRouterPage(props: { harnesses: string[]; routes?: RouteRow[]; accounts?: Row[]; /** Several sources are offered here: its models say where each is from, and Add models picks among them. */ several?: boolean }): JSX.Element {
  const live = usePillRouter();
  // Its last row, kept while it goes (disconnected) so the page never draws empty before it closes.
  let lastRow: Row = { url: "" };
  const pr = () => {
    const r = live();
    if (r) lastRow = r;
    return lastRow;
  };
  /** What a model takes beside text, for its tags: only where the hub offers it. */
  const inputs = (m: Row) => (hasFeature("multimodal_input_controls") ? inputModalityTags(m) : []);
  const [panel, setPanel] = createSignal<"" | "change">("");
  const [asking, setAsking] = createSignal(false);
  const { why, busy, act } = useAct(() => t("settingsInline.form.notChanged"), (r) => routerRefusal(r, ""));
  const sync = useAct(() => t("settings.settings.notSynced"), (r) => routerRefusal(r, ""));
  const modelsId = uid("prm");
  const routesId = uid("prr");
  const routes = () => props.routes ?? [];
  // A harness on or off pill-router (`harness.set_auth`): on it, or back where it can run without it.
  const moves = useAct(() => t("settingsInline.form.notChanged"), (r) => routerRefusal(r, ""));
  const route = async (h: RouteRow, on: boolean) => {
    const args = routeArgs(h, on);
    if (args && (await moves.act(h.sources ? "harness.set_sources" : "harness.set_auth", args))) void readAccounts();
  };
  // One on several sources gains or loses pill-router alone: its account and providers stay on.
  const routeArgs = (h: RouteRow, on: boolean) => (h.sources ? routerSourceArgs(h.name, h.sources, on, props.accounts ?? []) : on ? setAuthArgs(h.name, "pill_router") : pillRouterOffArgs(h.name, props.accounts ?? []));
  const status = () => (pr().status ?? null) as Row | null;
  const state = () => pillRouterState(pr());
  // The header says how it stands in a word; the Connection row says why, so the cause is never said twice.
  const line = () => (state() === "off" ? { words: t("settingsInline.advancedWords.off"), bad: false } : state() === "key" ? { words: t("settings.pillRouter.keyNeeded"), bad: true } : state() === "down" ? { words: t("settingsInline.deviceConnections.unreachable"), bad: true } : { words: "", bad: false });
  const version = () => str(status()?.version);
  const conn = () => connectionLine(pr());
  const models = createMemo(() => pillRouterModels(pr()));
  const ws = useModel();
  const switches = createModelSwitches({
    lane: () => "pill_router",
    command: (model, on) => ({ name: "pill_router.set_model", args: { model, enabled: on } }),
    rev: () => Number(ws.workspace()?.rev ?? 0),
    named: (model) => model,
  });
  const modelOn = (m: Row) => switches.on(str(m.id), m.enabled !== false);
  const enabled = createMemo(() => new Map(models().map((m) => [str(m.id), m.enabled !== false] as const)));
  const count = createMemo(() => switches.tally(enabled()));
  const { q, type, asked, found: listed } = createFind(models, (m) => str(m.id));
  const rows = useRows("model", () => ({ kind: "model" }));
  const byApi = createMemo(() => (props.several ? routerApiEntries(pr(), rows()) : []));
  const origins = (m: Row) => (props.several ? tierKinds(m) : []);
  const [adding, setAdding] = createSignal(false);
  const look = useAct(() => t("settings.settings.notSynced"), (r) => routerRefusal(r, ""));
  const lookAgain = async () => {
    const ok = await look.act("pill_router.sync", {});
    void readAccounts();
    return ok ? "" : look.why();
  };
  // Gone from the record, the page closes by itself (`closeWhenGone` in Settings), with the card and its Connect
  // drawn by then, and the keyboard goes back to Connect.
  const disconnect = async () => {
    if (await act("pill_router.disconnect", {})) {
      setAsking(false);
      void readAccounts();
    }
  };
  const disconnectLead = () => {
    const key = pr().has_key === true ? t("settings.pillRouter.savedKeyDeletedHub") : "";
    if (props.harnesses.length) return t("settings.pillRouter.theseHarnessesStopRunningUntil", { key });
    return key ? key.trim() : t("settings.pillRouter.canConnectAgainAnyTime");
  };
  const connId = uid("prn");
  // A ledger like every page of Models (section 7.12, "A page is a ledger"): its connection, its models, and Disconnect
  // last, alone. Changing the connection takes the page's place.
  return (
    <div class="u-set-col u-set-models acx pr">
      <Show when={panel() === ""} fallback={<ChangeSheet pr={pr()} done={() => setPanel("")} />}>
        <Sec title={t("settingsInline.devices.connection")} id={connId} class="u-set-sec pr-conn">
          <div class="u-set-head-act">
            <Btn onClick={() => setPanel("change")}>{t("settings.pillRouter.changeConnection")}</Btn>
          </div>
          <ul class="u-list acx-rows" aria-labelledby={connId}>
            {/* How it stands in a word, said once: not while off, which On and Connection both say. */}
            <Show when={line().words && state() !== "off"}>
              <Fact name={t("settings.updates.state")} value={line().words} fault={line().bad} />
            </Show>
            <Show when={version()}>
              <Fact name={t("settingsInline.updates.version")} value={version()} />
            </Show>
            <Fact name={t("settingsInline.devices.address")} value={str(pr().url)} code title={str(pr().url)} />
            <Fact name={t("settings.sandboxes.apiKey")} value={pr().has_key === true ? t("settingsInline.form.saved") : t("settingsInline.projectPage.none")} />
            <Fact
              name={t("settings.places.on")}
              trail={<RowSwitch checked={pr().enabled !== false} label={t("settings.pillRouter.pillRouter")} disabled={busy()} onCheckedChange={(on: boolean) => void act("pill_router.update", { enabled: on }).then(() => readAccounts())} />}
            />
            <Fact
              class="acx-conn"
              name={t("settingsInline.devices.connection")}
              second={
                <span class={conn().bad ? "u-set-v fault" : "u-set-v"} role="status" aria-live="polite">
                  <Show when={!sync.busy() && conn().facts} fallback={sync.busy() ? t("settings.pillRouter.syncing") : conn().words}>
                    {(facts) => (
                      <span class="pr-facts">
                        <For each={facts()}>
                          {(f, i) => (
                            <>
                              <Show when={i()}>
                                <span class="sr">, </span>
                              </Show>
                              <span class="ms-tok">{f}</span>
                            </>
                          )}
                        </For>
                      </span>
                    )}
                  </Show>
                </span>
              }
              trail={
                <Btn disabled={sync.busy() || state() === "off"} onClick={() => void sync.act("pill_router.sync", {}).then(() => readAccounts())}>
                  {t("settings.pillRouter.syncNow")}
                </Btn>
              }
            />
          </ul>
          <Why why={sync.why()} />
        </Sec>
        <Show when={routes().length}>
          <Sec title={t("settings.harnesses.harnesses2")} id={routesId} class="u-set-sec pr-harnesses">
            <ul class="u-list acx-rows" aria-labelledby={routesId}>
              <For each={routes()} keyed={(h) => h.name}>
                {(h) => {
                  const on = () => h().sources?.pill_router ?? h().auth.mode === "pill_router";
                  // Off pill-router goes back to its account; an API-only harness (Pi) to an API provider, so with none
                  // it stays on, saying why, and nothing the hub would refuse is sent.
                  const stuck = () => on() && !routeArgs(h(), false);
                  const hint = uid("prh");
                  const words = () => (on() ? t("settings.pillRouter.pillRouter2") : harnessRowWords(h().auth, pr(), null, { harness: h().name, accounts: props.accounts ?? [] }).words);
                  return (
                    <li data-harness={h().name}>
                      <LRow
                        icon={<Pg harness={h().name} />}
                        name={h().label}
                        second={
                          <span id={hint}>
                            {stuck() ? t("settings.pillRouter.addApiProviderSwitchOff") : words()}
                          </span>
                        }
                        trail={<RowSwitch checked={on()} label={t("settings.pillRouter.pillRouter3", { label: h().label })} disabled={moves.busy() || stuck()} describedBy={hint} onCheckedChange={(v: boolean) => void route(h(), v)} />}
                      />
                    </li>
                  );
                }}
              </For>
            </ul>
            <Why why={moves.why()} />
          </Sec>
        </Show>
        <Sec title={t("settings.harnesses.models2")} id={modelsId} class={byApi().length ? "u-set-sec pr-models pr-adds" : "u-set-sec pr-models"}>
          {/* Only the models it serves by API key are picked here: what a subscription serves comes with its sign-in. */}
          <Show when={byApi().length}>
            <div class="u-set-head-act">
              <Btn kind="pri" icon="i-plus" aria-haspopup="dialog" onClick={() => setAdding(true)}>
                {t("settings.pillRouter.addModels")}
              </Btn>
            </div>
          </Show>
          <AddModelsModal open={adding()} onClose={() => setAdding(false)} entries={byApi()} harness={null} by="ability" onRefresh={lookAgain} />
          <Show when={models().length}>
            <span class="u-set-note">{t("settings.harnesses.modelsOn", { n: count(), n2: models().length })}</span>
          </Show>
          <Show when={models().length > 8}>
            <div class="u-set-bar">
              <label class="u-set-find">
                <span class="sr">{t("settings.harnesses.searchModels")}</span>
                <input class="u-input" type="search" autocorrect="off" spellcheck="false" value={q()} placeholder={t("settings.harnesses.searchModels")} onInput={(e) => type(e.currentTarget.value)} />
              </label>
            </div>
          </Show>
          <Show when={asked() && models().length && !listed().length}>
            <p class="u-set-none" role="status">{t("settings.harnesses.noModelCalled", { q: asked() })}</p>
          </Show>
          <Show when={models().length} fallback={<p class="u-set-none">{t("settings.pillRouter.noModelsSyncedYet")}</p>}>
            <ul class="u-list acx-rows acx-ml" data-models aria-labelledby={modelsId}>
              <VirtualRows each={listed()} by={(m) => str(m.id)}>
                {(m) => {
                  const said = uid("prm");
                  const says = createMemo(() => wireTags(m()).length > 0 || inputs(m()).length > 0 || origins(m()).length > 0 || m().available === false || !!switches.why(str(m().id)) || switches.saving(str(m().id)));
                  return (
                  <li class="acx-m" data-model={str(m().id)}>
                    <LRow
                      class={says() ? undefined : "pr-bare"}
                      name={str(m().id)}
                      second={
                        says() ? (
                          <span class={props.several ? "acx-mt acx-quiet" : "acx-mt"}>
                            <For each={origins(m())}>{(k) => <span class="tag pr-origin">{k === "api" ? "API" : t("settings.pillRouter.subscription")}</span>}</For>
                            <span class="ms-words">
                              <For each={[...wireTags(m()), ...inputs(m())]}>{(t) => <span class="tag">{t}</span>}</For>
                            </span>
                            <Show when={m().available === false}>
                              <span class="tag pr-off">{t("settings.places.unavailable")}</span>
                            </Show>
                            <SwitchSays of={switches} model={str(m().id)} id={said} />
                          </span>
                        ) : undefined
                      }
                      trail={<RowSwitch checked={modelOn(m())} label={t("settings.pillRouter.on", { id: str(m().id) })} describedBy={switches.why(str(m().id)) ? said : undefined} onCheckedChange={(on: boolean) => switches.press(str(m().id), on)} />}
                    />
                  </li>
                  );
                }}
              </VirtualRows>
            </ul>
          </Show>
          <Show when={!asking()}>
            <Why why={why()} />
          </Show>
        </Sec>
        <div class="u-set-danger acx-danger">
          <Btn kind="danger" disabled={busy()} onClick={() => setAsking(true)}>
            {t("settingsInline.agentManagedSandboxes.disconnect2")}
          </Btn>
        </div>
      </Show>
      <Confirm
        open={asking()}
        title={t("settings.pillRouter.disconnectPillRouter")}
        lead={disconnectLead()}
        ok={t("settingsInline.agentManagedSandboxes.disconnect2")}
        strong
        busy={busy()}
        why={asking() ? why() : ""}
        onCancel={() => setAsking(false)}
        onOk={() => void disconnect()}
      >
        <Show when={props.harnesses.length}>
          <div class="stp-b hnpf">
            <section class="stp-g">
              <h2>{t("settings.auth.harnesses")}</h2>
              <ul>
                <For each={props.harnesses}>{(h) => <li>{h}</li>}</For>
              </ul>
            </section>
          </div>
        </Show>
      </Confirm>
    </div>
  );
}

/** At most this many of a harness's models are named on its page; the rest are counted. */
const NAMED_MOST = 6;

/**
 * What a harness on pill-router gets, on its own page: where pill-router is, how it stands (or why its turns are
 * refused), the models it serves this harness, and the way to pill-router's page.
 */
export function PillRouterHarnessPanel(props: { harness: string; label: string; pillRouter: Row | null; routing: Row | null }): JSX.Element {
  const auth: Auth = { mode: "pill_router", explicit: true };
  const off = () => offWords(props.harness, props.label, auth, props.pillRouter);
  // What the picker offers this harness on pill-router, and nothing it leaves out (`pillRouterOffers`), with its own
  // switches (`routing.harness_models`) read as its Models section reads them: the count never disagrees with them.
  const served = createMemo(() => pillRouterModels(props.pillRouter).filter((m) => pillRouterOffers(props.pillRouter, str(m.id), props.harness, props.routing)));
  // Antigravity on a pill-router that has synced nothing yet runs on its leased account, as on its own.
  const leasedAlone = () => harnessId(props.harness) === "antigravity" && !!props.pillRouter && props.pillRouter.enabled !== false && pillRouterModels(props.pillRouter).length === 0;
  const named = () => {
    const all = served().map((m) => str(m.id));
    return all.length > NAMED_MOST ? t("settings.pillRouter.more", { all: all.slice(0, NAMED_MOST).join(nameComma()), n: all.length - NAMED_MOST }) : all.join(nameComma());
  };
  const count = () => (served().length === 1 ? t("settings.pillRouter.n1Model") : t("settings.auth.models", { n: served().length }));
  // Nothing left only because each model pill-router would serve it is turned off, by this harness or on pill-router's
  // own page for every harness: say so, not "yet" (R1 M3, #29238 m1).
  const allTurnedOff = () => !served().length && pillRouterModels(props.pillRouter).some((m) => pillRouterCouldOffer(props.pillRouter, str(m.id), props.harness));
  const conn = () => (props.pillRouter ? connectionLine(props.pillRouter) : null);
  // Flat rows of the harness's page: where pill-router is, how it answered, what it serves this harness, then the way
  // to pill-router's own page under them.
  return (
    <div class="acx-panel hx-pr" role="group" aria-label={t("settings.pillRouter.pillRouter4", { label: props.label })}>
      <Show when={off()}>
        <p class="u-set-fail hx-off" role="status">
          {off()}
        </p>
      </Show>
      <Show when={props.pillRouter}>
        {(pr) => (
          <ul class="u-list acx-rows">
            <Fact name={t("settingsInline.devices.address")} value={str(pr().url)} code title={str(pr().url)} />
            <Show when={!off() && conn()}>{(c) => <Fact name={t("settingsInline.devices.connection")} value={c().words} fault={c().bad} />}</Show>
            <Show
              when={served().length}
              fallback={<Fact name={t("settings.harnesses.models2")} value={leasedAlone() ? t("settings.pillRouter.runsLeasedAccount") : allTurnedOff() ? t("settings.pillRouter.n0") : t("settings.pillRouter.noneYet", { harnessLabel: harnessLabel(props.harness) })} />}
            >
              <Fact class="pr-hm" name={t("settings.harnesses.models2")} second={<span title={named()}>{named()}</span>} value={count()} />
            </Show>
          </ul>
        )}
      </Show>
      <div class="u-set-foot">
        <Btn onClick={() => openModels(props.pillRouter ? PR_PAGE : PR_CONNECT, props.pillRouter ? t("settings.harnessAuth.pillRouter") : t("settings.harnesses.connectPillRouter"))}>
          {props.pillRouter ? t("settings.pillRouter.openPillRouterSettings") : t("settings.harnesses.connectPillRouter")}
        </Btn>
      </div>
    </div>
  );
}
