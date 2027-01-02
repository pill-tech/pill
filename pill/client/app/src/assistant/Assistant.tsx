// The Assistant (section 7.8): a split inbox in the shell. Three tabs, in this
// order: Approved (where it opens), Channels and routines, then Requests, each a
// list beside the one it opens; on a phone, or wherever the two cannot sit side
// by side (under 832px of pane), the list, then what it opens. The bar says
// Assistant, then the tabs, and at its end the Assistant's model (its one home,
// R2) right before Pre-approve, nothing else; on the phone the bar holds the
// screen's one name and the tabs take their own row, the middle one reading
// "Channels" and read out in full. Adding a channel is the channel setup wizard
// (section 7.7), drawn here in place of the tabs at `#/assistant/lines/add` and
// the addresses the Channels tab writes for it. With no channel yet it is a
// walkthrough instead: what the assistant (Pill-E, until named) is, and the way
// to its first channel.

import { Match, Show, Switch, createContext, createEffect, createMemo, createRoot, createSignal, onCleanup, untrack, useContext } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Tabs, TabsList, TabsPanel, TabsTab } from "@ui-sdk/solid/tabs";
import type { Row } from "@pill/sync";
import { ASSISTANT_TABS, go, goBack, phone, place } from "../route";
import { shownScreen } from "../shell/shownPlace";
import type { AssistantTab } from "../route";
import { climb, isCrumbOf, type Crumb } from "../shell/breadcrumbs";
import { ScreenTrail } from "../shell/ScreenTrail";
import { ASSISTANT_NAME, Ic, str } from "../ui";
import { useAssistantData } from "./data";
import type { AssistantData } from "./data";
import { channelKind, defaultTarget, handleKindFor, lineLabelAmong, targetGroups, tierOf } from "./logic";
import type { HandleKind, TargetGroup } from "./logic";
import { RequestsDetail, RequestsList, preName, requestsFirst, who as requestName } from "./Requests";
import { ApprovedDetail, ApprovedList, approvedFirst, nameOf as contactShown } from "./Approved";
import { LinesCatalog, LinesDetail, LinesList, linesFirst } from "./Lines";
import { ChannelSetup } from "./setup/ChannelSetup";
import { PreapproveDialog, openPreapprove } from "./Preapprove";
import { AssistantModelPicker } from "../settings/Settings";
import { useSettings } from "../settings/state";
import { addChannel } from "../settings/Channels";
import { cardsOnHub } from "../chat/cardsData";
import { SHARING_SEL } from "../chat/SharedLinks";
import { linesTarget } from "../settings/channelPlugins";
import { shownName } from "../settings/shownText";
import { useRows } from "../sync";
import { PalStage } from "../board/pillPal/Stage";
import { AssistantAvatar } from "./AssistantAvatar";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/assistant";

export interface Ctx {
  d: AssistantData;
  groups: Accessor<TargetGroup[]>;
  /** The hub's own machine, by node id: named by its container it reads "Pill hub". */
  localNode: Accessor<string | null>;
  /** The safest target, a new contact's default; null when Places has none to offer. */
  safe: Accessor<string | null>;
  tab: Accessor<AssistantTab>;
  /** What is open: as the address says, or (beside the list) the first thing in it. */
  sel: Accessor<string | null>;
  /** The list, then what it opens, one at a time: on a phone, or too narrow for the two side by side. */
  stack: Accessor<boolean>;
  /** One at a time (`stack`): what is open fills the screen. */
  detail: Accessor<boolean>;
  /** `replace`: the address is written over, not added to (a tab change; a page whose thing was removed). */
  pick: (tab: AssistantTab, sel: string | null, opts?: { replace?: boolean }) => void;
  /**
   * Taken as a command is sent: whether what was open then is still open, asked once the hub has answered. An answer
   * closes only what it was for: whoever has opened something else meanwhile is left there, and their focus with them.
   * A bare tab shows its first one beside the list: that one's own row pressed names it in the address, still open.
   */
  stay: () => () => boolean;
  line: (name: string) => Row | undefined;
  /** A line's name as every row, choice and toast here says it: never two lines alike (`lineLabelAmong`). */
  label: (line: string) => string;
  handleKind: (line: string) => HandleKind;
  owner: Accessor<Row | undefined>;
  contactName: (id: string | null | undefined) => string;
}

const AssistantContext = createContext<Ctx>();

/**
 * The narrowest the screen's content holds the list beside what it opens: the list (340), the gap (12) and a detail
 * of 480, where its header, its picture, name and switch, and its sections fit without a sideways scroll. Narrower
 * (an iPad's 834 beside the sidebar), the list, then what it opens, as on a phone.
 */
export const STACK_BELOW = 340 + 12 + 480;

/** The Channels tab's list and detail, under one channel catalog read (`LinesCatalog`); any other tab as it is. */
function WithCatalog(props: { on: boolean; children: JSX.Element }): JSX.Element {
  return props.on ? <LinesCatalog>{props.children}</LinesCatalog> : <>{props.children}</>;
}
export function useAs(): Ctx {
  const c = useContext(AssistantContext);
  if (!c) throw new Error("no assistant");
  return c;
}

/** The Assistant on a tab (Approved unless named), something open in it. */
export function openAssistant(tab: AssistantTab = "approved", sel: string | null = null, opts?: { replace?: boolean }): void {
  go({ project: null, screen: { kind: "assistant", tab, ...(sel ? { sel } : {}) } }, opts);
}

export function Assistant(): JSX.Element {
  const d = useAssistantData();
  const listed = useSettings();
  const screen = () => shownScreen() as { kind: string; tab?: AssistantTab; sel?: string; add?: boolean };
  const tab = () => (ASSISTANT_TABS.includes(screen().tab as AssistantTab) ? (screen().tab as AssistantTab) : "approved");
  const localNode = () => str(d.workspace()?.local_node) || null;
  const groups = createMemo(() => targetGroups(((d.workspace()?.sandbox_providers as Row[] | undefined) ?? []) as Row[], d.nodes(), localNode(), d.places()));
  const safe = createMemo(() => defaultTarget(groups(), localNode()));
  const owner = createMemo(() => d.contacts().find((c) => tierOf(c) === "owner"));
  const channelNames = createMemo(() => d.channels().map((c) => str(c.name)));
  const firsts: Record<AssistantTab, (d: AssistantData) => string | null> = { approved: approvedFirst, lines: linesFirst, requests: requestsFirst };
  // Measured on the screen itself (its content box, which neither layout changes), so the sidebar's width, open,
  // collapsed or dragged, counts as the window's does.
  const [cramped, setCramped] = createSignal(false);
  let ro: ResizeObserver | undefined;
  onCleanup(() => ro?.disconnect());
  const measure = (el: HTMLElement) => {
    if (typeof ResizeObserver !== "function") return;
    (ro = new ResizeObserver(([e]) => e && setCramped(e.contentRect.width < STACK_BELOW))).observe(el);
  };
  const stack = () => phone() || cramped();
  const sel = createMemo(() => screen().sel ?? (stack() ? null : firsts[tab()](d)));
  // The channel setup wizard (section 7.7): its own bar and column, in place of the tabs.
  const setup = createMemo(() => {
    if (tab() !== "lines") return null;
    const t = linesTarget(screen().sel, !!screen().add);
    return t.kind === "setup" ? t.start : null;
  });
  // A pushed page's bar names what is shown (a channel, a plugin, "Attach a plugin"); the page does not say it again.
  const plugins = useRows("plugin", () => ({ kind: "plugin" }));
  const shown = createMemo(() => {
    const sel = screen().sel;
    if (!sel) return "";
    // A request's sender, a pre-approved person, or "New senders" (7.8, Phone).
    if (tab() === "requests") {
      const r = d.requests().find((x) => str(x.id) === sel);
      if (r) return requestName(r);
      const p = d.preapprovals().find((x) => str(x.id) === sel);
      return p ? preName(p) : t("assistant.newSenders");
    }
    // A contact or a group by name; the owner's own lines are "You".
    if (tab() === "approved") return /^you-\d+$/.test(sel) ? t("assistant.w.you") : contactShown(d.contacts().find((x) => str(x.id) === sel));
    if (tab() !== "lines") return "";
    // Shared links, drawn only with cards on (`LinesDetail`): its address would read as a routine's.
    if (sel === SHARING_SEL && cardsOnHub()) return t("assistant.lines.sharedLinks");
    const it = linesTarget(screen().sel);
    if (it.kind === "channel") return lineLabelAmong(it.name, channelNames());
    if (it.kind === "plugin") return shownName(str(plugins().find((p) => str(p.id) === it.id)?.name)) || t("assistant.plugin");
    if (it.kind === "attach") return t("assistant.attachPlugin");
    if (it.kind === "create") return t("assistant.createPlugin");
    if (it.kind === "routine") return str(d.routines().find((r) => str(r.id) === it.id)?.name);
    return "";
  });
  // Where focus goes once the move just asked for is drawn: the place changes in the press's own turn (Back's too, its
  // history landing later, on its popstate), its screen a flush after, so focus waits for the screen it was meant for,
  // never the one being left (`viewKey` below).
  let pendingFocus: { kind: "back"; row: string | null } | { kind: "detail" } | null = null;
  /** The open one is being closed from inside (`pick` with nothing to open, the bar's Back): it says where focus goes. */
  let ownClose = false;
  /**
   * What the address has open, the live one (a move under way counts as made); null off the Assistant. The channel setup
   * (`lines/add`) opens nothing by `sel`, as the bare Channels tab, so it is told apart by `add`.
   */
  const openNow = () =>
    untrack(() => {
      const s = place().screen;
      return s.kind === "assistant" ? `${s.tab ?? "approved"}:${s.add ? "add" : ""}:${s.sel ?? ""}` : null;
    });
  const ctx: Ctx = {
    d,
    groups,
    localNode,
    safe,
    tab,
    sel,
    stack,
    detail: () => stack() && !!screen().sel,
    pick: (t, s, opts) => {
      // One at a time, a row picked from the list hides the list: focus goes on to what it opens (its heading), never
      // to the page. Only from the list itself, so an address, a first visit or a refresh never takes focus.
      const fromList = !!s && stack() && !!document.activeElement?.closest(".asx .alp");
      // Another row picked while one is open beside the list (a contact after a contact): written over it in place, so
      // Back leaves the tab rather than walking back through every row looked at.
      const sibling = !!s && !stack() && !!screen().sel && tab() === t && screen().sel !== s;
      pendingFocus = fromList ? { kind: "detail" } : null;
      ownClose = !s && !!screen().sel;
      openAssistant(t, s, sibling ? { ...opts, replace: true } : opts);
    },
    stay: () => {
      const was = openNow();
      const named = untrack(() => (was === `${tab()}::` && sel() ? `${was}${sel()}` : was));
      return () => {
        const now = openNow();
        return now === was || now === named;
      };
    },
    line: (name) => d.channels().find((c) => str(c.name) === name),
    label: (line) => lineLabelAmong(line, channelNames()),
    handleKind: (name) => {
      const c = d.channels().find((x) => str(x.name) === name);
      return handleKindFor(channelKind(c), name);
    },
    owner,
    contactName: (id) => (id ? str(d.contacts().find((c) => str(c.id) === id)?.name) : ""),
  };
  // Back from what is open: the app's one Back, to the screen it was opened from (the tab's list, a thread's link),
  // else up to the tab's list written over it, so the two never loop. Off a phone the button goes with it, so focus
  // goes to the row it was opened from.
  const listPlace = () => ({ project: null, screen: { kind: "assistant" as const, tab: tab() } });
  const back = () => {
    const was = sel();
    pendingFocus = { kind: "back", row: was };
    ownClose = true;
    const ok = goBack(listPlace());
    if (!ok) (pendingFocus = null), (ownClose = false);
  };
  // What is shown: the tab, what is open, and whether it fills the screen. Once it changes, a focus waiting on it goes
  // where it was meant to (Back: the list's row it came from; a row picked: the heading of what it opens).
  const viewKey = createMemo(() => `${tab()}:${screen().sel ?? ""}:${ctx.detail() ? 1 : 0}`);
  // The key last shown, so a Back can tell the pane resizing under it from Back itself landing.
  let shownKey = "";
  createEffect(viewKey, (k) => {
    const left = shownKey;
    shownKey = k;
    const p = pendingFocus;
    if (!p) return;
    // Only the pane crossing STACK_BELOW (the same tab and the same one open, shown on its own or beside the list) while
    // Back's step through the history is still on its way: focus keeps waiting for Back to land.
    if (p.kind === "back" && left && k.slice(0, k.lastIndexOf(":")) === left.slice(0, left.lastIndexOf(":"))) return;
    pendingFocus = null;
    const detail = k.endsWith(":1");
    if (p.kind === "back" && !detail) refocus(p.row);
    else if (p.kind === "detail" && detail) refocus();
  });
  /** A crumb pressed: the list takes the keyboard back on the row this one was opened from. */
  const goUp = (c: Crumb) => {
    if (isCrumbOf(c, listPlace())) {
      pendingFocus = { kind: "back", row: sel() };
      ownClose = true;
      return climb(c, { focus: false });
    }
    climb(c);
  };
  // Closed off a phone by the keys or the browser's Back: focus to the row it was opened from, as its trail does. Never for a close of the Assistant's own (an
  // approve, a block, a revoke, a crumb), which says where focus goes itself, and only where focus is on nothing once the list is drawn (`refocus`): an Undo that took it meanwhile keeps it.
  let was: { tab: AssistantTab; sel: string | null } | null = null;
  createEffect(
    () => (ctx.stack() && !phone() ? { tab: tab(), sel: screen().sel ?? null } : null),
    (now) => {
      const left = was;
      was = now;
      const own = ownClose;
      ownClose = false;
      if (!own && now && left?.sel && !now.sel && now.tab === left.tab) refocus(left.sel, true);
    },
  );
  // Only Requests carries a count, read out as part of its name ("Requests, 3 waiting"); Approved's goes (R2).
  const waiting = createMemo(() => d.requests().length);
  const label: Record<AssistantTab, string> = { approved: t("assistant.approvedTab"), lines: t("assistant.channelsAndRoutines"), requests: t("assistant.requests") };
  const listName: Record<AssistantTab, string> = { approved: t("assistant.approvedContacts"), lines: t("assistant.channelsAndRoutines"), requests: t("assistant.requests") };
  // No channel yet: nothing can arrive, so there is nothing to approve. The walkthrough, until the first one is added.
  // Until the channels are read, neither the walkthrough nor the tabs: a workspace with channels never flashes it.
  const firstTime = () => !d.channelsRead() || d.channels().length === 0;
  // The bar: the trail (over what is open), the screen's one name, then (8px on) the tabs, and at its end the Assistant's
  // model right before Pre-approve (R2). Under 520px, and on the phone, the tabs take their own row under it.
  const bar = (tabs?: JSX.Element) => (
          <header class="amh">
            {/* What is open on its own stands under the Assistant's list; beside it, the list is there to press. */}
            <ScreenTrail frame={() => ({ assistant: !ctx.detail() })} onGo={goUp} />
            <h1 id="as-h" class={{ amt: true }}>
              <span>{ctx.detail() && shown() ? shown() : t("assistant.assistant")}</span>
            </h1>
            {tabs}
            {/* The Assistant's model: its one home, in the bar right before Pre-approve, on both frames (R2). */}
            <Show when={(listed() ?? []).some((x) => x.name === "Assistant model")}>
              <span class="amm">
                <AssistantModelPicker side="bottom" />
              </span>
            </Show>
            <Show when={!firstTime()}>
              <Show
                when={stack()}
                fallback={
                  <button type="button" class="btn apreb" onClick={() => openPreapprove()}>
                    <Ic i="i-plus" class="ic" />
                    {t("assistant.preapprove")}
                  </button>
                }
              >
                <button type="button" class="ib apreb" aria-label={t("assistant.preapprove")} onClick={() => openPreapprove()}>
                  <Ic i="i-plus" />
                </button>
              </Show>
            </Show>
          </header>
  );
  return (
    <AssistantContext value={ctx}>
      <main ref={measure} class={{ main: true, asx: true, astk: stack(), aphn: phone(), adet: ctx.detail(), asetup: !!setup() }} aria-labelledby={setup() ? undefined : "as-h"} aria-label={setup() ? t("assistant.addAChannel") : undefined}>
        <Show
          when={setup()}
          keyed
          fallback={
            <>
        <Show
          when={!firstTime()}
          fallback={
            <>
              {bar()}
              {d.channelsRead() ? <Welcome /> : null}
            </>
          }
        >
        <Tabs value={tab()} onValueChange={(v: string | null) => v && v !== tab() && ctx.pick(v as AssistantTab, null, { replace: true })}>
          {bar(
          <TabsList class="atabs" aria-label={t("assistant.assistant")}>
            {ASSISTANT_TABS.map((x) => (
              <TabsTab value={x}>
                <Switch>
                  <Match when={x === "requests"}>
                    {label[x]}
                    <Show when={waiting() > 0}>
                      <span class="rc num">
                        <span class="sr">, </span>
                        {waiting()}
                        <span class="sr">{" "}{t("assistant.nWaitingWord")}</span>
                      </span>
                    </Show>
                  </Match>
                  <Match when={x === "lines"}>
                    <span class="atl-l">{label[x]}</span>
                    <span class="atl-s" aria-hidden="true">
                      {t("assistant.channels")}
                    </span>
                  </Match>
                  <Match when={true}>{label[x]}</Match>
                </Switch>
              </TabsTab>
            ))}
          </TabsList>,
          )}
          {ASSISTANT_TABS.map((x) => (
            <TabsPanel value={x} class="asplit">
              <Show when={tab() === x}>
                <WithCatalog on={x === "lines"}>
                <section class="alp" aria-label={listName[x]}>
                  <Switch>
                    <Match when={x === "requests"}>
                      <RequestsList />
                    </Match>
                    <Match when={x === "approved"}>
                      <ApprovedList />
                    </Match>
                    <Match when={x === "lines"}>
                      <LinesList />
                    </Match>
                  </Switch>
                </section>
                <section class="adp" aria-label={t("assistant.w.details")}>
                  {/* Keyed on what is open; all your channels' pages (`you-N`) are one page, so a switch between them
                      keeps the page, its view and its focus (UX-15). */}
                  <Show
                    when={sel() && (/^you-\d+$/.test(sel()!) ? "you" : sel())}
                    keyed
                    fallback={
                      <Show when={!stack()}>
                        <div class="as-welcome">
                          {/* The pal (or the assistant's own picture) on its own: no tile, no name under it (the page's title names it). */}
                          <AssistantAvatar
                            size={phone() ? 120 : 148}
                            fallback={<PalStage role="assistant" harness={str((d.workspace()?.assistant_model as Row | null | undefined)?.harness) || null} size={200} clip="spawn" interactive calm />}
                          />
                        </div>
                      </Show>
                    }
                  >
                    {(s) => (
                      <Switch>
                        <Match when={x === "requests"}>
                          <RequestsDetail sel={s} />
                        </Match>
                        <Match when={x === "approved"}>
                          <ApprovedDetail sel={s} />
                        </Match>
                        <Match when={x === "lines"}>
                          <LinesDetail sel={s} />
                        </Match>
                      </Switch>
                    )}
                  </Show>
                </section>
                </WithCatalog>
              </Show>
            </TabsPanel>
          ))}
        </Tabs>
        </Show>
            </>
          }
        >
          {(start) => <ChannelSetup start={start} />}
        </Show>
        <PreapproveDialog />
      </main>
    </AssistantContext>
  );
}

/**
 * The first visit, before any channel: what the assistant is, in its own name, and the way to a first channel: the
 * channel setup wizard (section 7.7), whose Done opens the new channel's page.
 */
function Welcome(): JSX.Element {
  const ctx = useAs();
  const name = () => str(ctx.d.workspace()?.assistant_name) || ASSISTANT_NAME;
  return (
    <section class="awel" aria-labelledby="awel-h">
      <div class="awel-pal">
        {/* The assistant's own picture where one is set (it is named just beside it); else its pal, as before. */}
        <AssistantAvatar
          size={phone() ? 120 : 148}
          fallback={<PalStage role="assistant" harness={str((ctx.d.workspace()?.assistant_model as Row | null | undefined)?.harness) || null} size={phone() ? 168 : 232} clip="spawn" interactive calm />}
        />
      </div>
      <div class="awel-tx">
        <h2 id="awel-h" tabindex="-1">{t("assistant.welcome.meet", { name: name() })}</h2>
        <p class="awel-lead">{t("assistant.welcome.lead", { name: name() })}</p>
        <ol class="awel-steps">
          <li>
            <b>{t("assistant.welcome.connect")}</b>
            <span>{t("assistant.welcome.connectHow")}</span>
          </li>
          <li>
            <b>{t("assistant.approved.addContact")}</b>
            <span>{t("assistant.welcome.knows", { name: name() })}</span>
          </li>
          <li>
            <b>{t("assistant.welcome.approve")}</b>
            <span>{t("assistant.welcome.approveHow")}</span>
          </li>
        </ol>
        <div class="awel-go">
          <button
            type="button"
            class="btn pri"
            onClick={() => addChannel()}
          >
            {t("assistant.welcome.setUp")}
          </button>
        </div>
      </div>
    </section>
  );
}

let refocusGen = 0;
/** What the newest call still waits its frames for; none once it has run. */
let refocusDue: { row?: string | null; ifLost: boolean } | null = null;
/**
 * After a pick, Back, or an approve, block or revoke changes what is open: focus goes to what is shown, never to the
 * page. One at a time (`stack`) with the list shown, to its row `row` (the one Back came from) or its first; otherwise
 * to the open one's heading, or the list's first row when nothing is open. With no channel left there is neither: to the
 * first visit's heading. `ifLost`: only while focus is on nothing once the frames have passed. One that names no row (a
 * late answer's) never replaces where a call still waiting was to put it, as Back's own row: it waits again, for that.
 */
export function refocus(row?: string | null, ifLost = false): void {
  // Only the newest call moves focus: an older one's frames, landing after it, never take focus back.
  const gen = ++refocusGen;
  if (ifLost && !row && refocusDue) ({ row, ifLost } = refocusDue);
  refocusDue = { row, ifLost };
  requestAnimationFrame(() =>
    requestAnimationFrame(() => {
      if (gen !== refocusGen) return;
      refocusDue = null;
      const at = document.activeElement;
      if (ifLost && at && at !== document.body) return;
      const rows = () => [...document.querySelectorAll<HTMLElement>(".asx .alp :is(.ait, .chrow)")];
      // Your channels share one row (UX-15): a `you-<n>` page goes back to that row, whichever channel it showed.
      const you = (id?: string) => !!id && /^you-\d+$/.test(id);
      const toRow = () => (row ? (rows().find((r) => r.dataset.id === row) ?? (you(row) ? rows().find((r) => you(r.dataset.id)) : undefined)) : undefined) ?? rows()[0];
      const next = document.querySelector(".asx.astk:not(.adet)") ? toRow() : (document.querySelector<HTMLElement>(".asx .adp .adh h2") ?? toRow());
      (next ?? document.querySelector<HTMLElement>(".asx .awel h2"))?.focus({ preventScroll: true });
    }),
  );
}

/** How long a row may outlast the answer that takes it away, in ms: its change is sent on its own, later on a slow line. */
const ROW_GOES_MS = 5_000;
/**
 * A late answer took a list row away (`listed`: whether it is still in the list), and that row may have the focus. The
 * hub's answer can come before the change to its rows, and until the row goes its focus is not lost: so it is looked at
 * once the row has gone, or after `ROW_GOES_MS`. Its own root, as the page that asked has closed.
 */
export function refocusOnceGone(listed: () => boolean): void {
  createRoot((dispose) => {
    const look = () => {
      clearTimeout(late);
      dispose();
      refocus(null, true);
    };
    const late = setTimeout(look, ROW_GOES_MS);
    createEffect(listed, (still) => {
      if (!still) look();
    });
  });
}

/** A list row's mark for the one open: `aria-current` beside the list, none on a list shown on its own. */
export function current(ctx: Ctx, id: string): "true" | undefined {
  return ctx.sel() === id && !(ctx.stack() && !ctx.detail()) ? "true" : undefined;
}
