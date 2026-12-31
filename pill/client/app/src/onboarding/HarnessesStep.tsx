// Connect your harnesses: those a connected machine has installed, or Claude Code and Codex suggested where none is,
// added in one tap (`harness.add`), then each one's way in: its account (the app's own sign-in, `AccountPanel`) or an
// API provider (the app's own picker and Add a provider flow). The rest Pill ships are folded under them, and
// pill-router (one router every compatible harness can run on) under Advanced: a way in of each harness only once it is
// connected. Every account harness (Muse Code and OpenCode too) signs in once, at the hub, as Settings, Harnesses has
// it: never on each machine as well. Ready is what the hub says can run (`runnable`), never a guess.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Collapsible, CollapsiblePanel, CollapsibleTrigger } from "@ui-sdk/solid/collapsible";
import { Ic, Pg, harnessName, str } from "../ui";
import { plainWords } from "../shell/refusals";
import { Why, uid, useAct } from "../settings/Form";
import { toast } from "../kit/Toast";
import { AccountPanel, AddProviderFlow, readAccounts } from "../settings/Auth";
import { ApiSources } from "./ApiSources";
import { apiSays } from "./providers";
import { picksModels } from "../settings/picksModels";
import { captureOffered } from "../settings/accountCapture";
import { AddressProblem, useRouterConnect } from "../settings/PillRouter";
import { accountCapable, apiProvidersFor, harnessRowWords, hasToggle, isCodexSecurity, isLeased, offWords, ownSignInOnly, pillRouterMeta, pillRouterRoutable, pillRouterState, providerNameFor, setAuthArgs, severalAuths, signInOf, wayInCommand } from "../settings/harnessAuth";
import { HARNESSES, shippedHarness } from "./data";
import { squash } from "../home/installedHarnesses";
import type { Setup } from "./live";
import { setProgress } from "./live";
import { listOf } from "./state";
import { I, Pane, Seg, openOnboarding } from "./parts";
import { ModeBand } from "./ModeBand";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/onboarding";

/**
 * Connecting pill-router inside the guide, as Settings connects it (`useRouterConnect`): its address checked as typed,
 * a key where it takes one, a look first if wanted, then Connect, which puts the harnesses `route` names on it too.
 */
export function RouterForm(props: { route: () => string[]; /** What one on several sources runs on: pill-router joins them. */ sourcesOf?: Setup["sourcesOf"] }): JSX.Element {
  const c = useRouterConnect();
  const id = uid("onb-pr");
  // The form goes as soon as pill-router is connected, before each harness named has answered: one the hub refused is
  // said in a toast, which outlives it.
  const connect = async () => {
    const done = await c.connect(props.route(), props.sourcesOf);
    if (done.ok && done.missed.length) toast({ text: t("onboarding.router.notMoved", { names: listOf(done.missed.map(labelOf)) }), tone: "fault" });
  };
  return (
    <form
      class="onb-prf"
      aria-label={t("onboarding.router.connectLabel")}
      onSubmit={(e) => {
        e.preventDefault();
        if (c.ready() && !c.busy()) void connect();
      }}
    >
      <div class="onb-field">
        <label class="onb-lab" for={`${id}-u`}>
          {t("onboarding.router.address")}
        </label>
        <input class="onb-in onb-cd" id={`${id}-u`} type="text" inputmode="url" value={c.url()} autocomplete="off" autocorrect="off" spellcheck="false" autocapitalize="off" onInput={(e) => c.setUrl(e.currentTarget.value)} />
        <AddressProblem url={c.url()} class="onb-fault onb-prw" />
      </div>
      <div class="onb-field">
        <label class="onb-lab" for={`${id}-k`}>
          {t("onboarding.router.key")}
        </label>
        <input class="onb-in onb-cd" id={`${id}-k`} type="password" value={c.key()} placeholder={t("onboarding.router.noKey")} autocomplete="off" autocorrect="off" spellcheck="false" autocapitalize="off" onInput={(e) => c.setKey(e.currentTarget.value)} />
      </div>
      <div class="row">
        <button type="submit" class="onb-btn sm pri" disabled={c.busy() || !c.ready()}>
          {c.connecting() ? t("onboarding.join.connecting") : t("onboarding.step.connect")}
        </button>
        <button type="button" class="onb-btn sm" disabled={c.testing() || !c.ready()} onClick={() => void c.test()}>
          {t("onboarding.router.test")}
        </button>
        <span class={c.found()?.bad ? "onb-prs onb-fault" : "onb-prs"} role="status" aria-live="polite">
          {c.testing() ? t("onboarding.router.testing") : (c.found()?.words ?? "")}
        </span>
      </div>
      <Why why={c.why()} />
    </form>
  );
}

type Way = "account" | "pill_router" | "api";

const labelOf = (h: string) => shippedHarness(h)?.label ?? harnessName(h);

/** Whether pill-router is a way in to offer for a harness: once it is connected, or while the harness is set to it, alone or beside its other sources. */
const routerOffered = (s: Setup, name: string) => !!s.pillRouter() || !!s.sourcesOf(name)?.pill_router || s.authOf(name).mode === "pill_router";

/** A harness's way in, once it is added: the app's own sign-in, an API provider, or pill-router where it is connected. */
export function HarnessAuth(props: {
  harness: string;
  label: string;
  s: Setup;
  /** One way in at a time, its one button first and the others quiet beside it, never a choice of tabs over a list of one (the rebuilt guide). */
  direct?: boolean;
}): JSX.Element {
  const s = props.s;
  const name = () => str(s.rowOf(props.harness)?.name) || props.harness;
  const auth = () => s.authOf(name());
  const { why, busy, act } = useAct(untrack(() => t("onboarding.notChanged")), (r) => plainWords(r, ""));
  const own = () => ownSignInOnly(name(), s.rowOf(props.harness)?.settings);
  const account = () => accountCapable(name());
  const router = () => pillRouterRoutable(name(), s.rowOf(props.harness)?.settings) && routerOffered(s, name());
  // On pill-router, alone or beside its other sources.
  const routed = () => s.sourcesOf(name())?.pill_router ?? auth().mode === "pill_router";
  const [side, setSide] = createSignal<Way | null>(null, { ownedWrite: true });
  // Which harness a provider is being added to is the guide's to know: its row never folds meanwhile.
  const adding = () => s.api.adding() === props.harness;
  const setAdding = (on: boolean) => (on ? s.api.setAdding(props.harness) : adding() && s.api.setAdding(""));
  onCleanup(() => setAdding(false));
  // Begun from outside this panel too (Connect's Bring an API key): on its API side, whatever it runs on or would first.
  createEffect(adding, (on) => void (on && setSide("api")));
  // Not set up yet, with pill-router connected and serving it: pill-router first, the way in that needs no sign-in.
  const runsOn = (): Way => {
    const mode = auth().mode;
    if (mode === "pill_router" || (mode === "none" && s.pillRouter() && router())) return "pill_router";
    return mode === "api" || !account() ? "api" : "account";
  };
  // The side pressed, while it is still offered: pill-router disconnected meanwhile takes its side with it.
  const picked = () => (side() === "pill_router" && !router() ? runsOn() : (side() ?? runsOn()));
  const providers = () => apiProvidersFor(name(), s.accounts());
  // Direct: Cancel, with no API provider there, is back at its account.
  const shown = () => (props.direct && picked() === "api" && account() && !adding() && auth().mode !== "api" && !providers().length ? "account" : picked());
  // Each way it can take: Account and API provider for a harness with an account, API provider alone for one without
  // (Pi, no control to draw); pill-router between them only where it is offered.
  const ways = (): Array<readonly [Way, string]> => [
    ...(account() && hasToggle(name()) ? [["account", t("onboarding.way.account")] as const] : []),
    ...(router() ? [["pill_router", t("onboarding.way.router")] as const] : []),
    ["api", t("onboarding.way.api")] as const,
  ];
  // Direct: what a key pressed goes as its panel comes, so the keyboard goes on to the first thing in that panel, never
  // back to the top of the page. A finger or a pointer needs none of it (and a field would bring a phone's keys up).
  // Nothing is asked again and again meanwhile: it is looked at only as this panel's own parts change, and for as long
  // as the focus is on what was pressed.
  let unfollow = () => {};
  onCleanup(() => unfollow());
  const follow = (e: MouseEvent & { currentTarget: HTMLElement }) => {
    // whatever is pressed next, and by what, the one before is over
    unfollow();
    if (!props.direct || e.detail !== 0) return;
    const root = e.currentTarget;
    // what the keyboard is on: the button pressed, or the field Enter was pressed in
    const from = document.activeElement;
    let on = from !== root && root.contains(from) ? (from as HTMLElement) : (e.target as Element).closest<HTMLElement>("a, button, input");
    if (!on) return;
    let had = from === on;
    let held = false;
    const look = () => {
      const at = document.activeElement;
      const off = !!(on as HTMLButtonElement).disabled;
      if (off) held = true;
      if (at === on) return void (had = true);
      // somewhere else by the member's own hand (not on nothing, nor on the frame the guide stands in, which takes a
      // focus that was dropped)
      if (at && !at.contains(root)) return unfollow();
      if (on!.isConnected) {
        // one that could not be pressed for a while has lost it, and has it back
        if (!off && held) (on!.focus({ preventScroll: true }), unfollow());
        else if (!off && had) unfollow();
        return;
      }
      const next = root.querySelector<HTMLElement>("a[href], button:not([disabled]), input");
      if (!next) return;
      next.focus({ preventScroll: true });
      // what is there first may be replaced in its turn (a sign-in's page, once its address is in)
      on = next;
      had = document.activeElement === next;
      held = false;
    };
    const parts = new MutationObserver(look);
    unfollow = () => parts.disconnect();
    parts.observe(root, { childList: true, subtree: true, attributeFilter: ["disabled"] });
    look();
  };
  // Direct: the ways not shown, each a quiet button. One on its way keeps the focus (K21).
  const others = () => (
    <For each={props.direct ? ways().filter(([w]) => w !== shown()) : []} keyed={(w) => w[0]}>
      {(w) => (
        <button type="button" class="onb-btn q sm onb-way" aria-disabled={busy() ? "true" : undefined} onClick={() => !busy() && choose(w()[0])}>
          {w()[0] === "account" ? t("onboarding.way.useAccount", { account: accountName() }) : w()[0] === "api" ? t("onboarding.way.useKey") : t("onboarding.way.useRouter")}
        </button>
      )}
    </For>
  );
  // Codex Security signs in with Codex's own account.
  const accountName = () => shippedHarness(isCodexSecurity(name()) ? "codex" : name())?.account ?? props.label;
  // Leased, its account is a row with nothing to sign in to (`AccountPanel`): the other ways in are under it.
  const leased = () => isLeased(signInOf(name(), s.accounts()));
  const onRouter = () => {
    const way = wayInCommand(name(), "pill_router", s.sourcesOf(name()));
    if (way) void act(way.name, way.args).then((ok) => (ok ? void readAccounts() : setSide(null)));
  };
  const choose = (v: string) => {
    const mode: Way = v === "api" ? "api" : v === "pill_router" ? "pill_router" : "account";
    setSide(mode);
    // An API key with no provider yet: the providers at once, not an empty choice of them.
    setAdding(!!props.direct && mode === "api" && !providers().length);
    // To pill-router: told at once while it is connected; else its connect form, which puts this harness on it.
    if (mode === "pill_router" && s.pillRouter() && !routed()) return onRouter();
    // Back to its account from an API provider or pill-router: the hub is told. To an API provider: the picker tells it.
    if (mode === "account" && (auth().mode === "api" || auth().mode === "pill_router")) {
      const way = wayInCommand(name(), "account", s.sourcesOf(name()));
      if (way) void act(way.name, way.args).then((ok) => (ok ? void readAccounts() : setSide(null)));
    }
  };
  const pick = (provider: string) => {
    const way = wayInCommand(name(), "api", s.sourcesOf(name()), provider);
    return way ? act(way.name, way.args).then((ok) => (ok && void readAccounts(), ok)) : Promise.resolve(false);
  };
  // Left on API or pill-router by an older hub: back on its own sign-in first.
  const stranded = () => own() && (auth().mode === "api" || auth().mode === "pill_router");
  const ownSignIn = () => {
    const args = setAuthArgs(name(), "account");
    if (args) void act("harness.set_auth", args).then((ok) => ok && void readAccounts());
  };
  // On pill-router while it can't serve (off, a key wanted, not answering): what is wrong, in its words.
  const routerOff = () => offWords(name(), props.label, { mode: "pill_router", explicit: true }, s.pillRouter());
  // On an API provider that is there but switched off: what is wrong, in its words, as the harness's page in Settings
  // says it (the picker under it hides the provider's last check while it is off).
  const providerOff = () => {
    const a = auth();
    return a.mode === "api" && a.provider?.state === "off" ? offWords(name(), props.label, a, s.pillRouter(), s.rowOf(props.harness)?.settings, s.accounts()) : "";
  };
  return (
    <div class="onb-real" onClick={follow}>
      <Show
        when={!own()}
        fallback={
          <Show
            when={!stranded()}
            fallback={
              <>
                <button type="button" class="onb-btn sm" disabled={busy()} onClick={ownSignIn}>
                  {t("onboarding.way.useOwn")}
                </button>
                <Why why={why()} />
              </>
            }
          >
            <p class="q hx-own">{t("onboarding.way.ownNote")}</p>
          </Show>
        }
      >
        <Show when={!props.direct && ways().length > 1}>
          <Seg label={t("onboarding.way.how", { name: props.label })} value={shown()} options={ways()} disabled={busy()} onPick={choose} />
        </Show>
        <Show when={shown() === "pill_router" && router()}>
          <Show
            when={s.pillRouter()}
            fallback={<RouterForm route={() => [name()]} sourcesOf={s.sourcesOf} />}
          >
            <Show
              when={routed()}
              fallback={
                <div class="onb-pra">
                  <button type="button" class="onb-btn sm" disabled={busy()} onClick={onRouter}>
                    {t("onboarding.way.useRouter")}
                  </button>
                </div>
              }
            >
              <p class={routerOff() ? "onb-prst onb-fault" : "onb-prst"}>{routerOff() || t("onboarding.router.on", { state: pillRouterMeta(s.pillRouter()).words })}</p>
            </Show>
          </Show>
        </Show>
        <Show when={shown() === "api" || (shown() === "account" && !account())}>
          <Show when={s.api.missed(props.harness)}>
            {(provider) => (
              <div class="onb-missed" role="alert">
                <p class="onb-prst onb-fault">{t("onboarding.api.missed", { name: props.label, provider: provider() })}</p>
                <button type="button" class="onb-btn sm" disabled={s.api.connecting()} onClick={s.api.retry}>
                  {t("common.tryAgain")}
                </button>
              </div>
            )}
          </Show>
          <Show
            when={!adding()}
            fallback={
              <AddProviderFlow
                harness={{ id: name(), label: props.label }}
                switches={!s.sourcesOf(name()) && auth().mode !== "none" && s.isReady(props.harness)}
                done={() => (setAdding(false), void readAccounts())}
                onAdded={(added) => void s.api.added({ row: props.harness, harness: name(), label: props.label }, added)}
              />
            }
          >
            <Show when={shown() === "api" && providerOff()}>
              <p class="onb-prst onb-fault" role="status">
                {providerOff()}
              </p>
            </Show>
            <div class="stk s10g acx">
              <ApiSources harness={name()} label={props.label} s={s} onPick={pick} onAdd={() => setAdding(true)} />
            </div>
          </Show>
        </Show>
        <Show when={shown() === "account" && account()}>
          <div class="stk s10g acx">
            {/* Every account harness (Muse Code and OpenCode too): the hub's one sign-in, never a second on each machine. */}
            <AccountPanel harness={name()} label={props.label} accounts={s.accounts()} direct={props.direct ? accountName() : undefined} beside={others()} />
          </div>
        </Show>
        <Show when={props.direct && !adding() && (!(shown() === "account" && account()) || leased()) && ways().length > 1}>
          <div class="onb-ways">{others()}</div>
        </Show>
        <Why why={why()} />
      </Show>
    </div>
  );
}

/**
 * pill-router, under Advanced: not connected, a calm row whose Connect opens its form in place; connected, how it stands and
 * one tap that adds each compatible harness this machine has and puts every one not on it yet on it, so no harness
 * needs a sign-in of its own.
 */
export function RouterSection(props: { s: Setup }): JSX.Element {
  const s = props.s;
  const [open, setOpen] = createSignal(false, { ownedWrite: true });
  const [moving, setMoving] = createSignal(false, { ownedWrite: true });
  const { why, act } = useAct(untrack(() => t("onboarding.router.notMovedShort")), (r) => plainWords(r, ""));
  const pr = () => s.pillRouter();
  const id = (h: string) => shippedHarness(h)?.id ?? h;
  // Installed here and not added yet, that pill-router serves: added first.
  const toAdd = createMemo(() => s.installed().filter((i) => pillRouterRoutable(i.harness)).map((i) => id(i.harness)));
  // Added, that pill-router serves, not on it yet: by the name its row has.
  const routed = (name: string) => s.sourcesOf(name)?.pill_router ?? s.authOf(name).mode === "pill_router";
  const toRoute = createMemo(() => s.added().filter((r) => pillRouterRoutable(str(r.name), r.settings) && !routed(str(r.name))).map((r) => str(r.name)));
  const onIt = createMemo(() => s.added().filter((r) => routed(str(r.name))).length);
  const all = () => [...new Set([...toAdd(), ...toRoute()])];
  const named = () => all().map(labelOf);
  const [said, setSaid] = createSignal("", { ownedWrite: true });
  // Taken as they stand at the press: adding one moves it from installed to added under the loop's feet.
  const useIt = async () => {
    if (moving()) return;
    const adds = toAdd();
    const route = all();
    setMoving(true);
    setSaid("");
    let fault = "";
    try {
      // One the hub didn't add has no row to route: it is said, and left off.
      const failed = new Set<string>();
      for (const h of adds) {
        if (await s.addHarness(h)) continue;
        failed.add(h);
        fault ||= s.whyFor(h) ?? t("onboarding.harness.notAdded", { name: labelOf(h) });
      }
      for (const h of route) {
        if (failed.has(h)) continue;
        const way = wayInCommand(h, "pill_router", s.sourcesOf(h));
        if (way && !(await act(way.name, way.args))) fault ||= why();
      }
      void readAccounts();
    } finally {
      setMoving(false);
    }
    if (fault) setSaid(fault);
  };
  const meta = () => pillRouterMeta(pr());
  const sub = () => {
    if (!pr()) return t("onboarding.router.off");
    const on = onIt();
    return listOf([meta().words, on ? (on === 1 ? t("onboarding.router.oneOnIt") : t("onboarding.router.manyOnIt", { n: on })) : ""].filter(Boolean));
  };
  return (
    <div class="onb-prg">
      <div class={{ "onb-hr": true, "onb-pr": true, open: open() && !pr() }} data-router="">
        <Ic i="i-rout" class="ic pg" />
        <div class="onb-hb">
          <span class="nm">{t("onboarding.way.router")}</span>
          <span class={pr() && meta().bad ? "st2 onb-fault" : "st2"}>{sub()}</span>
        </div>
        <Show
          when={pr()}
          fallback={
            <Show when={!open()}>
              <button type="button" class="onb-btn sm" aria-label={t("onboarding.router.connectLabel")} onClick={() => setOpen(true)}>
                {t("onboarding.step.connect")}
              </button>
            </Show>
          }
        >
          <Show
            when={all().length}
            fallback={
              <Show when={onIt()}>
                <span class="ok">
                  <I i="i-check" s />
                  {t("onboarding.harness.ready")}
                </span>
              </Show>
            }
          >
            <button type="button" class="onb-btn sm pri" aria-label={!moving() && all().length > 1 ? t("onboarding.router.useForLabel", { n: all().length, names: listOf(named()) }) : undefined} title={listOf(named())} disabled={moving()} onClick={() => void useIt()}>
              {moving() ? t("onboarding.router.moving") : all().length === 1 ? t("onboarding.router.useFor", { name: named()[0]! }) : t("onboarding.router.useForMany", { n: all().length })}
            </button>
          </Show>
        </Show>
        <Show when={open() && !pr()}>
          <div class="onb-hx">
            <RouterForm route={() => []} />
          </div>
        </Show>
        <Show when={said()}>
          <p class="onb-fault onb-hx" role="alert">
            {said()}
          </p>
        </Show>
      </div>
    </div>
  );
}

export interface RowItem {
  id: string;
  label: string;
  account?: string;
  /** A connected machine has it installed. */
  here: boolean;
  signedInHere: boolean;
  /** Here, but only in a version Pill rules out: its first use installs it anew. */
  outdated?: boolean;
}

export function HarnessRow(props: { h: RowItem; s: Setup; open: boolean; onToggle: () => void; onAdded: (id: string) => void; direct?: boolean }): JSX.Element {
  const s = props.s;
  const h = () => props.h;
  const added = () => !!s.rowOf(h().id);
  const ready = () => s.isReady(h().id);
  const waiting = () => s.signInHarnesses().includes(h().id);
  const name = () => str(s.rowOf(h().id)?.name) || h().id;
  const auth = () => s.authOf(name());
  // Added, on a provider or sign-in that is there but switched off: which, and Off, in the fault colour (as Settings'
  // Models rows say it), never "Not set up".
  const switchedOff = () => {
    if (!added() || waiting()) return false;
    const a = auth();
    return (a.mode === "api" && a.provider?.state === "off") || (a.mode === "account" && a.account?.state === "off");
  };
  // On API providers, where their models are picked here: what it runs on and how many it has on, a word each.
  const says = () => {
    if (!added() || switchedOff() || waiting() || !picksModels()) return null;
    const ways = severalAuths(name(), s.accounts(), s.api.routing()) ?? [auth()];
    if (!ways.some((a) => a.mode === "api" && a.provider)) return null;
    return apiSays(name(), ways, s.api, (p) => providerNameFor(p, { harness: name(), accounts: s.accounts() }));
  };
  const sub = () => {
    if (ready()) return auth().mode === "api" ? t("onboarding.harness.onApi") : auth().mode === "pill_router" ? t("onboarding.harness.onRouter") : t("onboarding.harness.signedIn");
    if (switchedOff()) return harnessRowWords(auth(), s.pillRouter(), null, { harness: name(), accounts: s.accounts() }).words;
    if (added()) return waiting() ? (props.open && captureOffered() ? "" : t("onboarding.harness.waitsSignIn")) : ownSignInOnly(h().id) ? t("onboarding.harness.eachMachine") : t("onboarding.harness.notSetUp");
    if (h().here && h().outdated) return t("onboarding.harness.updatesOnFirstUse");
    if (h().here) return h().signedInHere ? t("onboarding.harness.installedSignedIn") : t("onboarding.harness.installed");
    if (ownSignInOnly(h().id)) return t("onboarding.harness.eachMachine");
    // Every machine has answered, and none has it: said only then, so one on a machine not heard from is never called missing.
    if (s.allLooked()) return t("onboarding.harness.onFirstUse");
    // Every way in it can take, none pushed over the others; pill-router only once it is connected.
    if (s.pillRouter() && pillRouterRoutable(h().id)) return accountCapable(h().id) ? t("onboarding.harness.waysAll") : t("onboarding.harness.waysRouterApi");
    return accountCapable(h().id) ? t("onboarding.harness.waysAccountApi") : t("onboarding.way.api");
  };
  const busy = () => s.busy() === h().id;
  // Added: its way in opens at once (unless it can run already), so the next step is right there.
  const add = () => void s.addHarness(h().id).then((ok) => ok && props.onAdded(h().id));

  return (
    <div class={{ "onb-hr": true, open: props.open }} data-harness={h().id}>
      <Pg harness={h().id} />
      <button type="button" class="onb-hb" aria-expanded={props.open ? "true" : "false"} onClick={props.onToggle}>
        <span class="nm">{h().label}</span>
        <Show when={says()} fallback={<span class={switchedOff() ? "st2 onb-fault" : "st2"}>{sub()}</span>}>
          {(w) => (
            <span class="st2 ms-says">
              <For each={w().words}>{(x) => <span class="ms-tok">{x}</span>}</For>
            </span>
          )}
        </Show>
      </button>
      <Show
        when={ready()}
        fallback={
          <Show when={!added()} fallback={<Show when={!props.open && !says()?.looking}><Show when={says()?.none} fallback={<button type="button" class="onb-btn sm" aria-label={t("onboarding.harness.setUpOne", { name: h().label })} onClick={props.onToggle}>{t("onboarding.harness.setUp")}</button>}><button type="button" class="onb-btn sm onb-pick" aria-haspopup="dialog" aria-label={t("onboarding.api.addModelsTo", { name: h().label })} onClick={() => s.api.pick({ harness: name(), label: h().label, setup: true })}>{t("common.kit.pick.add")}</button></Show></Show>}>
            <button type="button" class="onb-btn sm onb-add" aria-label={t("onboarding.harness.addOne", { name: h().label })} disabled={busy()} onClick={add}>
              {busy() ? t("onboarding.harness.adding") : t("common.add")}
            </button>
          </Show>
        }
      >
        <span class="ok">
          <I i="i-check" s />
          {t("onboarding.harness.ready")}
        </span>
      </Show>
      <Show when={s.whyFor(h().id)}>
        {(w) => (
          <p class="onb-fault onb-hx" role="alert">
            {w()}
          </p>
        )}
      </Show>
      <Show when={props.open && added()}>
        <div class="onb-hx">
          <HarnessAuth harness={h().id} label={h().label} s={s} direct={props.direct} />
        </div>
      </Show>
      <Show when={props.open && !added()}>
        <div class="onb-hx">
          <p>{h().here ? t("onboarding.harness.addHere", { name: h().label }) : t("onboarding.harness.addFar", { name: h().label })}</p>
        </div>
      </Show>
    </div>
  );
}

/** How a connected pill-router stands, on Advanced while it is folded: what stops it where something does. */
export const routerTag = (pr: ReturnType<Setup["pillRouter"]>): string => {
  const { words, bad } = pillRouterMeta(pr);
  return t("onboarding.router.tag", { state: bad || pillRouterState(pr) === "off" ? words.toLowerCase() : t("onboarding.router.connected") });
};

/** What to start with where no machine has a harness yet, in this order. */
export const SUGGESTED: readonly string[] = ["claude-code", "codex"];

/** The harnesses a guide lists, in their groups, and which one is open on its way in. */
export function useHarnessList(s: Setup) {
  const [stay, setStay] = createSignal<string[]>([], { ownedWrite: true });
  // The machine's harnesses (installed, or added already), the two suggested where it has none, then the rest Pill
  // ships, folded: each harness in one of them.
  const items = createMemo(() => {
    const out = new Map<string, RowItem>();
    const put = (name: string, here: boolean, signedInHere: boolean, outdated?: boolean) => {
      const shipped = shippedHarness(name);
      const id = shipped?.id ?? name;
      const was = out.get(squash(id));
      out.set(squash(id), { id, label: shipped?.label ?? harnessName(name), account: shipped?.account, here: here || !!was?.here, signedInHere: signedInHere || !!was?.signedInHere, outdated });
    };
    for (const r of s.added()) put(str(r.name), false, false);
    for (const i of s.installed()) put(i.harness, true, i.signedIn, i.outdated);
    const shipped = (h: (typeof HARNESSES)[number]): RowItem => out.get(squash(h.id)) ?? { id: h.id, label: h.label, account: h.account, here: false, signedInHere: false };
    // Suggested stays where it is as one of them is added, so the other never leaves from under the hand.
    const first = new Set(s.noneInstalled() ? SUGGESTED.map(squash) : []);
    const suggested = HARNESSES.filter((h) => first.has(squash(h.id))).map(shipped);
    // A harness added from the folded list stays where it was pressed for this visit: its row, and the focus in it, kept.
    const kept = new Set(stay().map(squash));
    const mine = [...out.entries()].filter(([k]) => !kept.has(k) && !first.has(k)).map(([, h]) => h);
    const rest = HARNESSES.filter((h) => !first.has(squash(h.id)) && (!out.has(squash(h.id)) || kept.has(squash(h.id)))).map(shipped);
    return { mine, suggested, rest };
  });
  const [open, setOpen] = createSignal<string>("", { ownedWrite: true });
  const toggle = (id: string) => setOpen((o) => (o === id ? "" : id));
  // After Add: the row opens on its way in, and the keyboard lands on its header, never on the page.
  const added = (id: string, folded: boolean) => {
    if (folded) setStay((ids) => (ids.includes(id) ? ids : [...ids, id]));
    if (!s.isReady(id)) setOpen(id);
    const head = () => document.querySelector(`.onb .onb-hr[data-harness="${CSS.escape(id)}"] .onb-hb`) as HTMLElement | null;
    const row = () => head()?.closest(".onb-hr");
    // A frame later the row is drawn open; checked once more a frame after that, in case the Add button leaving (the
    // guide's own dialog finding the focus dropped) took it with it.
    requestAnimationFrame(() => {
      head()?.focus();
      requestAnimationFrame(() => {
        const at = document.activeElement;
        if (!at || !row()?.contains(at)) head()?.focus();
      });
    });
  };
  return { items, open, toggle, added };
}

export function HarnessesStep(props: { s: Setup }): JSX.Element {
  const s = props.s;
  const { items, open, toggle, added } = useHarnessList(s);
  const [more, setMore] = createSignal(false, { ownedWrite: true });
  const [advanced, setAdvanced] = createSignal(false, { ownedWrite: true });
  // The first group says what it holds: harnesses this machine has, or those added that it has not.
  const heading = () => (items().mine.every((h) => h.here) ? t("onboarding.harness.here") : t("onboarding.harness.yours"));
  const ok = () => s.ready().length > 0;
  return (
    <Pane
      h={t("onboarding.harness.titleLong")}
      lede={t("onboarding.harness.ledeLong")}
      band={<ModeBand agent={false} />}
      acts={
        <>
          <button type="button" class="onb-btn pri" aria-disabled={ok() ? undefined : "true"} aria-describedby={ok() ? undefined : "onb-why"} onClick={() => ok() && openOnboarding("devices")}>
            {t("common.continue")}
          </button>
          <button
            type="button"
            class="onb-btn q"
            onClick={() => {
              setProgress((p) => ({ ...p, skipped: { ...p.skipped, harnesses: true } }));
              openOnboarding("devices");
            }}
          >
            {t("onboarding.skip")}
          </button>
          <Show when={!ok()}>
            <p class="onb-why" id="onb-why">
              {t("onboarding.harness.whyLong")}
            </p>
          </Show>
        </>
      }
    >
      <Show when={items().mine.length || !items().suggested.length}>
        <div class="onb-grp">
          <span class="onb-lab">{heading()}</span>
          <Show when={items().mine.length} fallback={<p class="onb-note">{t("onboarding.harness.lookingLong")}</p>}>
            <For each={items().mine} keyed={(h) => h.id}>
              {(h) => <HarnessRow h={h()} s={s} open={open() === h().id} onToggle={() => toggle(h().id)} onAdded={(id) => added(id, false)} />}
            </For>
          </Show>
        </div>
      </Show>
      <Show when={items().suggested.length}>
        <div class="onb-grp">
          <span class="onb-lab">{t("onboarding.harness.suggested")}</span>
          <For each={items().suggested} keyed={(h) => h.id}>
            {(h) => <HarnessRow h={h()} s={s} open={open() === h().id} onToggle={() => toggle(h().id)} onAdded={(id) => added(id, false)} />}
          </For>
        </div>
      </Show>
      <Collapsible class="onb-grp" open={more()} onOpenChange={(o: boolean) => setMore(o)}>
        <CollapsibleTrigger class="onb-lk">
          {t("onboarding.harness.more")}
          <I i={more() ? "i-down" : "i-chev"} s />
        </CollapsibleTrigger>
        <CollapsiblePanel>
          <For each={items().rest} keyed={(h) => h.id}>
            {(h) => <HarnessRow h={h()} s={s} open={open() === h().id} onToggle={() => toggle(h().id)} onAdded={(id) => added(id, true)} />}
          </For>
        </CollapsiblePanel>
      </Collapsible>
      <Collapsible class="onb-grp onb-adv" open={advanced()} onOpenChange={(o: boolean) => setAdvanced(o)}>
        <CollapsibleTrigger class="onb-lk">
          {t("onboarding.harness.advanced")}
          <I i={advanced() ? "i-down" : "i-chev"} s />
          <Show when={s.pillRouter()}>
            <span class={pillRouterMeta(s.pillRouter()).bad ? "onb-tag onb-fault" : "onb-tag"}>{routerTag(s.pillRouter())}</span>
          </Show>
        </CollapsibleTrigger>
        <CollapsiblePanel>
          <RouterSection s={s} />
        </CollapsiblePanel>
      </Collapsible>
    </Pane>
  );
}
