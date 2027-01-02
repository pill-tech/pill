// Channels and routines (section 7.8): the Assistant's own list of channels and routines, and the page each row
// opens. Plugins have no list here: "Attach a plugin" and "Create a plugin with an agent" are ways on from "Add a
// channel" (the wizard's step 1), and a channel's page links to its plugin's. A channel is the one channel row (R1,
// ruling 22): its icon, name, a second line and one state word; a half-made one ("Finish setting up") resumes the
// channel setup wizard (ruling 1), every other opens its own page (Assistant 1, ruling 2), which is the page the
// shipped Settings form became: each row saves by itself, there is no save bar, and a channel at fault says why with
// one button that names what mends it (never "Fix"). A plugin opens its own page (Assistant 2): its facts, its
// channels with "Add a channel", and "Remove plugin" or why it stays (Delta 4); "Attach a plugin" and "Create a plugin
// with an agent" keep their pages at their addresses. A routine opens its page, with its own threads, its Latest and
// History, as they open from Routines. A channel a plugin runs waits as its plugin declares (`channels.catalog`):
// shown, never set here. Only a channel with no plugin keeps a debounce of its own.

import { For, Match, Show, Switch, createContext, createEffect, createMemo, createSignal, useContext } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Switch as Toggle } from "@ui-sdk/solid/switch";
import type { Row } from "@pill/sync";
import { ASSISTANT_NAME, Ic, cap, str } from "../ui";
import { isInAppChannel } from "../chat/inApp";
import { cardsOnHub } from "../chat/cardsData";
import { ActiveLinks, PUBLIC_LINKS_HINT, PUBLIC_LINKS_NAME, SHARING_SEL } from "../chat/SharedLinks";
import { discussBrief, go } from "../route";
import type { Brief } from "../route";
import { targetOf, targetWords } from "../runs/target";
import { RunThreads, ownsThreads } from "../runs/Runs";
import { current, refocus, refocusOnceGone, useAs } from "./Assistant";
import type { Ctx } from "./Assistant";
import { act } from "./data";
import type { AssistantData } from "./data";
import { DEBOUNCE_OPTIONS, POLICY_MODES, channelKind, lineIcon, modeName, scheduleWords, when } from "./logic";
import { Badge, ChannelRow, Sel, say } from "./parts";
import { addChannel, setupOf, useCatalog } from "../settings/Channels";
import type { Catalog, CatalogPlugin } from "../settings/Channels";
import { AttachPlugin, Said } from "../settings/AttachPlugin";
import { shownName } from "../settings/shownText";
import { OutLink, siteName } from "../settings/DetailParts";
import { ReachSection } from "../settings/Reach";
import { newChannelPlugin } from "../settings/briefs";
import { runsOnPlaces, stoppedWords } from "../settings/placesWords";
import {
  LINES_SEL,
  attachedByHand,
  channelHolders,
  channelRowSel,
  channelSecond,
  channelState,
  dashboardName,
  declared,
  faultAction,
  faultFoundAt,
  faultOf,
  faultWords,
  featureOf,
  isSelfOnly,
  linesTarget,
  pageStateWord,
  placedAway,
  pluginStays,
  providerName,
  removable,
  shipsWithPill,
  shownAddress,
  viaOf,
  waitsValue,
  wordsOf,
} from "../settings/channelPlugins";
import type { Declared, FaultAction } from "../settings/channelPlugins";
import { liveCheck } from "./channelCheck";
import { resumeCheck } from "./setup/setupModel";
import { emptyField } from "./setup/setupWords";
import { status, useHealth, useRows, useRowsLoaded } from "../sync";
import { StyleField } from "../chat/StyleField";
import { DEFAULT_STYLE, ownOn, styleOf } from "../chat/chat";
import type { Style } from "../chat/chat";
import { Confirm, Field, Sheet, StateWord } from "../kit";
import { midSentence } from "../asks/saidWith";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/assistant";
import { joinFacts } from "../i18n/join";

/** A style as a command sends it: left out, the default holds. */
const sentStyle = (s: Style | null) => (s ? (s.instructions ? { preset: s.preset, instructions: s.instructions } : { preset: s.preset }) : undefined);

const MIN = 60_000;

/**
 * The channel catalog (`channels.catalog`), read once for the whole Channels view, however many channels are picked.
 * Null outside that view (Approved, Pre-approve): a context with no provider and no default throws.
 */
const CatalogContext = createContext<ReturnType<typeof useCatalog> | null>(null);
export function LinesCatalog(props: { children: JSX.Element }): JSX.Element {
  const catalog = useCatalog();
  return <CatalogContext value={catalog}>{props.children}</CatalogContext>;
}

/**
 * Whether a channel reaches only you (WhatsApp's agent line): no contact is reached on it, and your own account there
 * is learned from your first message, so no handle is ever asked for it. Read from the catalog when the Channels view
 * has read it, else its plugin's row, else the built-in's own word.
 */
export function useSelfOnly(): (line: string) => boolean {
  const ctx = useAs();
  const plugins = useRows("plugin", () => ({ kind: "plugin" }));
  const catalog = useContext(CatalogContext);
  return (line) => {
    const c = ctx.line(line);
    if (!c) return false;
    const id = str(c.plugin ?? c.kind);
    return isSelfOnly(plugins().find((p) => str(p.id) === id) ?? { id }, catalog?.());
  };
}

/** A channel's own address as it may be shown: never a provider's opaque id (Telegram's bot id, WhatsApp's `user:…`). */
const ownShown = (c: Row) => shownAddress(c.own_address as Row | undefined);

const LINE_KEY = LINES_SEL.channel;
export function linesFirst(d: AssistantData): string | null {
  const c = d.channels().find((x) => x.setting_up !== true);
  return c ? LINE_KEY(str(c.name)) : str(d.routines()[0]?.id) || null;
}
const on = (r: Row) => str(r.state) === "on";
/** No line to the hub (7.8, States: offline): "Add a channel" and "On" are off, and what was read stays. */
export const offline = () => status()?.line === "offline";

/** A channel's health check, kept by the hub once something is wrong with it. */
function useChecks(): (name: string) => Row | undefined {
  const health = useHealth();
  return (name) => ((health()?.checks as Row[] | undefined) ?? []).find((h) => (h.of as Row | undefined)?.kind === "channel" && (h.of as Row).channel === name);
}

/** The plugin a channel runs on, by id: as the catalog has it, else its own row. */
const pluginIdOf = (c: Row, catalog: Catalog | null | undefined) => catalog?.channels.get(str(c.name))?.plugin || str(c.plugin ?? c.kind);

/** A catalog entry's name in a list: the service, with its provider when another entry offers the same service. */
function entryName(p: CatalogPlugin, all: readonly CatalogPlugin[]): string {
  const shared = all.filter((o) => o.name.toLowerCase() === p.name.toLowerCase()).length > 1;
  return providerName(p.name, p.via, shared);
}

/** A routine's one owner: You, or the contact it was made for (their agent's routines are theirs too). */
function Owner(props: { r: Row }): JSX.Element {
  const ctx = useAs();
  const contact = () => str((props.r.assistant as Row | undefined)?.contact);
  const ownerId = () => str(ctx.owner()?.id);
  const name = () => (!contact() || contact() === ownerId() ? t("assistant.w.you") : ctx.contactName(contact()) || t("assistant.w.you"));
  return (
    <Badge kind="who" icon={name() === t("assistant.w.you") ? "i-key" : "i-user"}>
      {name()}
    </Badge>
  );
}

/** A list's way on at its foot ("Add a channel"): a quiet button on the list's start edge. */
function ListAction(props: { icon: string; label: string; onClick: () => void; disabled?: boolean }): JSX.Element {
  return (
    <li class="lna">
      <button type="button" class="u-btn quiet" disabled={props.disabled} onClick={() => props.onClick()}>
        <Ic i={props.icon} class="u-ic" />
        <span>{props.label}</span>
      </button>
    </li>
  );
}

export function LinesList(): JSX.Element {
  const ctx = useAs();
  const checkOf = useChecks();
  const plugins = useRows("plugin", () => ({ kind: "plugin" }));
  const catalog = useContext(CatalogContext);
  /** The provider a channel goes through, said while it is being set up: as the catalog has it, else its plugin's row. */
  const providerOf = (c: Row) => {
    const id = pluginIdOf(c, catalog?.());
    const listed = catalog?.()?.plugins.find((p) => p.id === id);
    const row = plugins().find((p) => str(p.id) === id);
    return listed?.via || (row ? viaOf(row) : "") || listed?.name || shownName(str(row?.name));
  };
  return (
    <>
      <div class="alg">
        <h2 class="alab">
          {t("assistant.channels")}<span class="rc num">{ctx.d.channels().length}</span>
        </h2>
        <ul>
          <Show when={ctx.d.channels().length > 0} fallback={<li class="aempty"><bdi>{t("assistant.lines.noChannels")}</bdi></li>}>
            <For each={ctx.d.channels()} keyed={(c) => str(c.name)}>
              {(c) => (
                <li>
                  <ChannelRow
                    icon={lineIcon(channelKind(c()), str(c().name))}
                    name={ctx.label(str(c().name))}
                    second={channelSecond(c(), providerOf(c()))}
                    state={channelState(c(), checkOf(str(c().name)))}
                    dataId={LINE_KEY(str(c().name))}
                    current={current(ctx, channelRowSel(c()))}
                    onOpen={() => ctx.pick("lines", channelRowSel(c()))}
                  />
                </li>
              )}
            </For>
          </Show>
          {/* "Add a channel" opens the wizard (section 7.7, W9): the one way to add a channel. */}
          <ListAction icon="i-plus" label={t("assistant.addAChannel")} disabled={offline()} onClick={() => addChannel()} />
        </ul>
      </div>
      <div class="alg">
        <h2 class="alab">
          {t("assistant.routines")}<span class="rc num">{ctx.d.routines().length}</span>
        </h2>
        <ul>
          <Show when={ctx.d.routines().length > 0} fallback={<li class="aempty"><bdi>{t("assistant.lines.noRoutines")}</bdi></li>}>
            <For each={ctx.d.routines()} keyed={(r) => str(r.id)}>
              {(r) => (
                <li>
                  <button type="button" class="ait" data-id={str(r().id)} aria-current={current(ctx, str(r().id))} onClick={() => ctx.pick("lines", str(r().id))}>
                    <span class="apic aplg" aria-hidden="true">
                      <Ic i="i-loop" class="ic s" />
                    </span>
                    <span class="al1">
                      <span class="anm">{str(r().name)}</span>
                    </span>
                    <span class="aat">{on(r()) ? t("assistant.w.on") : t("assistant.w.off")}</span>
                    <span class="al2">{scheduleWords(r().when)}</span>
                    <span class="al3">
                      <Owner r={r()} />
                      <span>{ctx.label(str((r().assistant as Row | undefined)?.line))}</span>
                    </span>
                  </button>
                </li>
              )}
            </For>
          </Show>
          <ListAction icon="i-loop" label={t("assistant.lines.allRoutines")} onClick={() => go({ project: null, screen: { kind: "runs" } })} />
        </ul>
      </div>
      {/* PC-3: the Assistant's public pill.link shares (blanket approval) and its open links, one page; only on a hub with cards on. */}
      <Show when={cardsOnHub()}>
        <div class="alg">
          <h2 class="alab">{t("assistant.lines.sharing")}</h2>
          <ul>
            <li>
              <button type="button" class="ait" data-id={SHARING_SEL} aria-current={current(ctx, SHARING_SEL)} onClick={() => ctx.pick("lines", SHARING_SEL)}>
                <span class="apic aplg" aria-hidden="true">
                  <Ic i="i-link" class="ic s" />
                </span>
                <span class="al1">
                  <span class="anm">{t("assistant.lines.sharedLinks")}</span>
                </span>
                <span class="aat">{publicOn(ctx.d) ? t("assistant.lines.alwaysAllowed") : t("assistant.lines.askFirst")}</span>
                <span class="al2">{PUBLIC_LINKS_NAME()}</span>
              </button>
            </li>
          </ul>
        </div>
      </Show>
    </>
  );
}

/** Whether the Assistant shares public pill.link cards without asking (`AssistantSettings.allow_public_pill_links`). */
const publicOn = (d: AssistantData): boolean => ((d.workspace()?.assistant as Row | undefined)?.allow_public_pill_links ?? false) === true;

/** The Assistant's Sharing page: its blanket approval for public pill.link shares, then its open links. */
function SharingPage(): JSX.Element {
  const ctx = useAs();
  const [sent, setSent] = createSignal<boolean | null>(null, { ownedWrite: true });
  createEffect(
    () => publicOn(ctx.d),
    () => {
      setSent(null);
    },
  );
  const on = () => sent() ?? publicOn(ctx.d);
  const flip = async (v: boolean) => {
    setSent(v);
    const out = await act("card.set_public_links", { allow: v });
    if (!out.ok) {
      setSent(null);
      say(out.reason);
    }
  };
  return (
    <>
      <Head icon="i-link" name={t("assistant.lines.sharedLinks")} />
      <LSec>
        <LRow name={PUBLIC_LINKS_NAME()} sub={PUBLIC_LINKS_HINT()}>
          <Toggle class="u-switch" checked={on()} disabled={offline()} aria-label={PUBLIC_LINKS_NAME()} onCheckedChange={(v: boolean) => void flip(v)}>
            <i />
          </Toggle>
        </LRow>
      </LSec>
      <section class="ads lns">
        <ActiveLinks scope={{ assistant: true }} class="ln-shl" />
      </section>
    </>
  );
}

export function LinesDetail(props: { sel: string }): JSX.Element {
  const ctx = useAs();
  const target = createMemo(() => linesTarget(props.sel));
  const line = createMemo(() => {
    const t = target();
    return t.kind === "channel" ? ctx.d.channels().find((c) => str(c.name) === t.name) : undefined;
  });
  const routine = createMemo(() => {
    const t = target();
    return t.kind === "routine" ? ctx.d.routines().find((r) => str(r.id) === t.id) : undefined;
  });
  const pluginId = () => {
    const t = target();
    return t.kind === "plugin" ? t.id : null;
  };
  // Read once for the Channels view (`LinesCatalog`): never again for each channel picked. Outside one, read here.
  const catalog = useContext(CatalogContext) ?? useCatalog();
  return (
    <Switch fallback={<p class="aempty">{ctx.stack() ? t("assistant.lines.nothingHere") : t("assistant.lines.nothingPicked")}</p>}>
      <Match when={props.sel === SHARING_SEL && cardsOnHub()}>
        <SharingPage />
      </Match>
      <Match when={line() && isInAppChannel(line())}>
        <InAppPage c={line()!} />
      </Match>
      <Match when={line()}>{(c) => <ChannelPage c={c()} catalog={catalog} />}</Match>
      <Match when={pluginId()}>{(id) => <PluginPage id={id()} catalog={catalog} />}</Match>
      <Match when={target().kind === "attach"}>
        <AttachPage />
      </Match>
      <Match when={target().kind === "create"}>
        <CreatePage />
      </Match>
      <Match when={routine()}>{(r) => <Routine r={r()} />}</Match>
    </Switch>
  );
}

async function toggle(r: Row, v: boolean) {
  const out = await act("assistant.routine.toggle", { routine: str(r.id), on: v });
  if (!out.ok) say(out.reason);
}

/**
 * A page's head: its icon and its name, which a pick moves the focus to (ruling 11), a line under the name when there
 * is one, and a state at its end (a channel's one state word) — never a second row that names the page again.
 */
function Head(props: { icon: string; name: string; class?: string; status?: JSX.Element; children?: JSX.Element }): JSX.Element {
  return (
    <div class={props.class ? `adh lnh ${props.class}` : "adh lnh"}>
      <span class="apic apxl" aria-hidden="true">
        <Ic i={props.icon} class="ic s" />
      </span>
      <div class="lnk">
        <h2 tabindex="-1">{props.name}</h2>
        {props.children}
      </div>
      <Show when={props.status}>{(s) => <div class="lnhs">{s() as JSX.Element}</div>}</Show>
    </div>
  );
}

/** One row of a ledger page: its name (and a line under it), then its value or control at its end. */
function LRow(props: { name: string; sub?: string; id?: string; children: JSX.Element }): JSX.Element {
  return (
    <div class="lnr">
      <span class="lnk" id={props.id}>
        {props.name}
        <Show when={props.sub}>
          <span class="aq"><bdi>{props.sub}</bdi></span>
        </Show>
      </span>
      <span class="lnv">{props.children}</span>
    </div>
  );
}

/** A section of a ledger page, with its heading. */
function LSec(props: { title?: string; children: JSX.Element }): JSX.Element {
  return (
    <section class="ads lns">
      <Show when={props.title}>
        <h3>{props.title}</h3>
      </Show>
      <div class="lnl">{props.children}</div>
    </section>
  );
}

// ------------------------------------------------------------ Assistant 1: a channel's page

/** What `channel.check` said, as a channel's page reads it: never a key. */
interface PageCheck {
  /** The hub's words for the fault as this was asked (`faultWords`). */
  heard?: string;
  ok: boolean;
  error_kind?: string;
  reason?: string;
  missing?: string[];
  invalid?: string[];
  conflict?: { kind?: string; channel?: string } | null;
  account_label?: string;
  tier?: Row | null;
}

const checkOfOutput = (o: Record<string, unknown>): PageCheck => ({
  ok: o.ok === true && !str(o.error_kind),
  error_kind: str(o.error_kind) || undefined,
  reason: str(o.reason) || undefined,
  missing: Array.isArray(o.missing) ? o.missing.map(str) : [],
  invalid: Array.isArray(o.invalid) ? o.invalid.map(str) : [],
  conflict: (o.conflict as PageCheck["conflict"]) ?? null,
  account_label: str(o.account_label) || undefined,
  tier: (o.tier as Row | null | undefined) ?? null,
});

/** The sheet a key's or a setting's row opens: one field, Cancel and Save. A key is pasted, sent once, never shown. */
function FieldSheet(props: { open: boolean; field: Declared | null; which: "key" | "setting"; value: string; channel: string; onClose: () => void; onSave: (v: string) => Promise<string | null> }): JSX.Element {
  const [v, setV] = createSignal("");
  const [why, setWhy] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const keyId = `lnk-${Math.random().toString(36).slice(2, 8)}`;
  createEffect(
    () => props.open,
    (open) => {
      if (open) {
        setV(props.which === "key" ? "" : props.value);
        setWhy("");
      }
    },
  );
  const save = async () => {
    if (busy()) return;
    if (props.which === "key" && !v().trim()) return void setWhy(t("assistant.lines.pasteFirst", { key: midSentence(props.field?.label ?? t("assistant.set.key")) }));
    // A setting its plugin declares required is never saved empty (as the wizard's Connect refuses it, `emptyField`).
    if (props.which === "setting" && props.field?.required && !v().trim()) return void setWhy(emptyField(props.field));
    setBusy(true);
    const refused = await props.onSave(v().trim());
    setBusy(false);
    if (refused) setWhy(refused);
    else {
      setV("");
      props.onClose();
    }
  };
  return (
    <Sheet
      open={props.open}
      title={props.field?.label ?? ""}
      label={t("assistant.lines.keyOn", { key: props.field?.label ?? "", channel: props.channel })}
      onClose={() => {
        setV("");
        props.onClose();
      }}
      initialFocus="input"
      foot={
        <>
          <button
            type="button"
            class="u-btn"
            onClick={() => {
              // A key typed and not saved goes with the sheet: never kept for the next time it opens.
              setV("");
              props.onClose();
            }}
          >
            {t("assistant.w.cancel")}
          </button>
          <button type="button" class="u-btn pri" aria-disabled={busy() ? "true" : undefined} onClick={() => void save()}>
            {t("assistant.w.save")}
          </button>
        </>
      }
    >
      <form
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <Show
          when={props.which === "key"}
          fallback={<Field label={props.field?.label ?? ""} value={v()} onInput={setV} placeholder={props.field?.default ?? ""} error={why()} />}
        >
          {/* A key: discs, and nothing a browser or a password manager offers to keep (as the wizard's KeyField). */}
          <div class="u-field" data-state={why() ? "error" : undefined}>
            <label for={keyId}>{props.field?.label ?? ""}</label>
            <input
              id={keyId}
              class="u-input mono"
              type="password"
              value={v()}
              onInput={(e) => setV(e.currentTarget.value)}
              autocomplete="off"
              autocapitalize="off"
              autocorrect="off"
              spellcheck="false"
              data-1p-ignore=""
              data-lpignore="true"
              data-form-type="other"
              aria-invalid={why() ? "true" : undefined}
              aria-describedby={`${keyId}-h`}
            />
            <p class="u-field-h" id={`${keyId}-h`} role={why() ? "alert" : undefined}>
              {why() || t("assistant.lines.keyKept")}
            </p>
          </div>
        </Show>
      </form>
    </Sheet>
  );
}

/**
 * What the plan can do (7.8, Plan & capabilities): each line "Available", or "Not on this plan" with why under its name.
 * A plugin that reports no plan has no section at all: never one that only says there is nothing to say.
 */
function Plan(props: { tier: Row | null | undefined }): JSX.Element {
  const x = () => (props.tier && typeof props.tier === "object" ? props.tier : null);
  const pending = () => str(x()?.id) === "unknown";
  const available = () => ((x()?.available as unknown[] | undefined) ?? []).map(str).filter(Boolean);
  const missing = () => ((x()?.unavailable as Row[] | undefined) ?? []).map((u) => ({ label: str(u.label) || featureOf(str(u.feature)), reason: str(u.reason) })).filter((u) => u.label);
  return (
    <Show when={x()}>
      <LSec title={t("assistant.lines.plan")}>
        <Show when={!pending()} fallback={<p class="aq">{str(x()!.label) && str(x()!.label) !== "unknown" ? str(x()!.label) : t("assistant.lines.planPending")}</p>}>
          <LRow name={t("assistant.lines.planName")}>
            <b>{str(x()!.label) || str(x()!.id)}</b>
          </LRow>
          <For each={available()}>
            {(f) => (
              <LRow name={featureOf(f)}>
                <span>{t("assistant.lines.available")}</span>
              </LRow>
            )}
          </For>
          <For each={missing()}>
            {(u) => (
              <LRow name={u.label} sub={u.reason}>
                <span class="aq">{t("assistant.lines.notOnPlan")}</span>
              </LRow>
            )}
          </For>
        </Show>
      </LSec>
    </Show>
  );
}

/**
 * A channel or a plugin removed: said, as a contact's removal is. While its page is still what is open (`here`, of
 * `ctx.stay`) that closes, to the list or to `to`, and the focus goes to what is shown then. Else nothing closes, and the
 * focus moves only if it is on nothing. Either way a channel's row (`listed`, until it goes) may have the focus and take
 * it along, later than the answer: it is looked at again then. A plugin has no row.
 */
function removed(ctx: Ctx, name: string, here: boolean, listed?: () => boolean, to: string | null = null): void {
  say(t("assistant.approved.removed", { name }));
  if (here) {
    ctx.pick("lines", to, { replace: true });
    refocus();
  }
  if (listed) refocusOnceGone(listed);
  else if (!here) refocus(null, true);
}

/** A removal refused once its page is no longer what is open: whose it was, over the hub's reason, as no page says it. */
function notRemoved(name: string, reason: string): void {
  say(t("assistant.set.cantRemove", { name }), undefined, reason);
}

/** Whether the channel `name` is still in the list. */
const channelListed = (ctx: Ctx, name: string) => () => ctx.d.channels().some((c) => str(c.name) === name);

/**
 * The In-app channel's page: the member texting their assistant inside Pill. No keys, no account and no address to
 * show: its head with Open (the chat), then whether it is on, where it stands at Home, and what it shows (notifications,
 * the three dots while the assistant writes, tapbacks). Remove takes it off Home.
 */
function InAppPage(props: { c: Row }): JSX.Element {
  const ctx = useAs();
  const name = () => str(props.c.name);
  const assistant = () => str(ctx.d.workspace()?.assistant_name) || ASSISTANT_NAME;
  const line = () => (props.c.line ?? {}) as Row;
  const settings = () => (props.c.settings ?? {}) as Row;
  const on = (key: "notifications" | "typing_indicators" | "reactions") => settings()[key] !== false;
  const [removing, setRemoving] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const pause = async (v: boolean) => {
    const out = await act("assistant.line.update", { line: name(), paused: !v });
    if (!out.ok) say(out.reason);
  };
  const flip = async (key: "notifications" | "typing_indicators" | "reactions", v: boolean) => {
    const kept: Record<string, unknown> = Object.fromEntries(Object.entries(settings()).filter(([k]) => k !== "assistant_name"));
    const out = await act("channel.update", { channel: name(), settings: { ...kept, [key]: v } });
    if (!out.ok) say(out.reason);
  };
  const remove = async () => {
    const [called, here, listed] = [ctx.label(name()), ctx.stay(), channelListed(ctx, name())];
    setBusy(true);
    const out = await act("channel.remove", { channel: name() });
    setBusy(false);
    setRemoving(false);
    if (!out.ok) return here() ? say(out.reason) : notRemoved(called, out.reason);
    removed(ctx, called, here(), listed);
  };
  return (
    <>
      <Head
        icon="i-bubble"
        name={ctx.label(name())}
        class="lnst"
        status={
          <button type="button" class="u-btn pri" onClick={() => go({ project: null, screen: { kind: "in-app" } })}>
            <span>{t("assistant.openWho", { name: assistant() })}</span>
          </button>
        }
      />
      <LSec>
        <LRow name={t("assistant.channel")}>
          <span class="lnv-t">
            <span class="aq">{line().paused ? t("assistant.w.paused") : t("assistant.w.on")}</span>
            <Toggle class="u-switch" checked={!line().paused} disabled={offline()} aria-label={t("assistant.lines.switchOn", { name: name() })} onCheckedChange={(v: boolean) => void pause(v)}>
              <i />
            </Toggle>
          </span>
        </LRow>
        <LRow name={t("assistant.lines.homeSidebar")}>
          <span>{assistant()}</span>
        </LRow>
      </LSec>
      <LSec title={t("assistant.lines.inTheChat")}>
        <LRow name={t("assistant.lines.notifications")}>
          <Toggle class="u-switch" checked={on("notifications")} disabled={offline()} aria-label={t("assistant.lines.notifications")} onCheckedChange={(v: boolean) => void flip("notifications", v)}>
            <i />
          </Toggle>
        </LRow>
        <LRow name={t("assistant.lines.typing")}>
          <Toggle class="u-switch" checked={on("typing_indicators")} disabled={offline()} aria-label={t("assistant.lines.typing")} onCheckedChange={(v: boolean) => void flip("typing_indicators", v)}>
            <i />
          </Toggle>
        </LRow>
        <LRow name={t("assistant.lines.reactions")}>
          <Toggle class="u-switch" checked={on("reactions")} disabled={offline()} aria-label={t("assistant.lines.reactions")} onCheckedChange={(v: boolean) => void flip("reactions", v)}>
            <i />
          </Toggle>
        </LRow>
      </LSec>
      <div class="ads lns lnrm">
        <button type="button" class="u-btn danger" onClick={() => setRemoving(true)}>
          <span>{t("assistant.lines.removeInApp")}</span>
        </button>
      </div>
      <Confirm open={removing()} title={t("assistant.lines.removeInAppAsk")} lead={t("assistant.lines.leavesHome", { name: assistant() })} ok={t("assistant.w.remove")} danger busy={busy()} onOk={() => void remove()} onCancel={() => setRemoving(false)} />
    </>
  );
}

function ChannelPage(props: { c: Row; catalog: ReturnType<typeof useCatalog> }): JSX.Element {
  const ctx = useAs();
  const checkOf = useChecks();
  const plugins = useRows("plugin", () => ({ kind: "plugin" }));
  const places = useRows("place", () => ({ kind: "place", order: [{ field: "name" }] }));
  const name = () => str(props.c.name);
  const label = () => ctx.label(name());
  const line = () => (props.c.line ?? {}) as Row;
  const settings = () => (props.c.settings ?? {}) as Row;
  const traffic = () => (props.c.traffic ?? {}) as Row;
  const mode = () => str(((ctx.d.workspace()?.assistant as Row | undefined)?.unknown as Row | undefined)?.mode) || "notify_owner_line";
  const routines = createMemo(() => ctx.d.routines().filter((r) => str((r.assistant as Row | undefined)?.line) === name()));
  const declaredWaits = () => props.catalog()?.channels.get(name());
  const pluginId = () => pluginIdOf(props.c, props.catalog());
  const entry = () => props.catalog()?.plugins.find((p) => p.id === pluginId());
  const pluginRow = () => plugins().find((p) => str(p.id) === pluginId());
  /** A channel plugin runs it: it waits as the plugin declares, and its debounce is never sent from here. */
  const byPlugin = () => !!str(props.c.plugin) || !!declaredWaits()?.plugin;
  const waits = () => declaredWaits()?.waits ?? "";
  // The keys and settings its plugin declares: as the catalog says, else its plugin's row, else the built-in's.
  const fields = createMemo(() => {
    const e = entry();
    if (e && (e.auth.length || e.settings.length)) return { auth: e.auth, settings: e.settings };
    const d = declared(pluginRow() ?? (pluginId() ? { id: pluginId() } : undefined));
    return { auth: d.auth.filter((f) => f.kind === "secret" || f.kind === "oauth" || !f.kind), settings: d.settings };
  });
  const kept = () => ((props.c.secrets as Row[] | undefined) ?? []).map((x) => ({ name: str(x.name), secret_ref: str(x.secret_ref) })).filter((x) => x.name);
  const keyRows = (): Declared[] => (fields().auth.length ? fields().auth : kept().map((k) => ({ name: k.name, label: wordsOf(k.name), kind: "secret" })));
  const setup = () => setupOf(pluginRow() ?? (pluginId() ? { id: pluginId() } : undefined), props.catalog());
  const health = () => checkOf(name());
  // The settings last saved here, over the row as it was then: the hub's yes may come before the row it changed.
  let savedHere: { over: unknown; settings: Readonly<Record<string, unknown>> } | null = null;
  // What `channel.check` said of the fault the hub reports now, and whether one is out (ruling 48: "Checking"). It reads
  // `missing`, `invalid` and `conflict`, sent with no secrets as the wizard sends it when it resumes (8.2).
  const { checked, checking, check } = liveCheck<PageCheck>({
    fault: createMemo(() => faultOf(props.c, health())),
    foundAt: createMemo(() => faultFoundAt(props.c, health())),
    can: () => !!pluginId() && !away(),
    ask: async () => {
      const heard = str(health()?.reason);
      const now = savedHere && savedHere.over === props.c.rev ? savedHere.settings : settings();
      const out = await act("channel.check", resumeCheck({ name: name(), plugin: pluginId() }, now).args);
      return out.ok ? { ...checkOfOutput(out.output), heard } : null;
    },
    failed: () => say(t("assistant.lines.checkFailed")),
  });
  /** Set to a place, where nothing runs it: that is its fault whatever a check says, and the hub is what mends it. */
  const away = () => placedAway(props.c);
  /** The state as the page reads it: a passed check the member asked for wins over that fault, which the hub may still keep. */
  const atFault = () => away() || (checked() ? !checked()!.ok : channelState(props.c, health()).fault);
  const stateWord = () => (checked()?.ok && !away() && !line().paused && props.c.setting_up !== true ? t("assistant.connected") : pageStateWord(props.c, checked() && !checked()!.ok ? { state: "down" } : health(), checking()));
  const faultKind = () => checked()?.error_kind ?? (str(health()?.error_kind) || undefined);
  const faultReason = () => (away() ? stoppedWords(places(), ctx.d.nodes(), str(ctx.d.workspace()?.local_node), str(props.c.place)) : faultWords(checked(), health()));
  const fault = createMemo<FaultAction>(() => (away() ? { label: t("assistant.lines.runOnHub"), field: null, which: null } : faultAction(faultKind(), fields(), checked())));
  const update = async (patch: Row) => {
    const out = await act("assistant.line.update", { line: name(), ...patch });
    if (!out.ok) say(out.reason);
    return out.ok;
  };
  const run = async (command: string, args: Record<string, unknown>) => {
    const out = await act(command, args);
    if (!out.ok) say(out.reason);
    return out.ok;
  };
  /** The channel's settings with `patch` applied (a blank value removes one): a sent `settings` replaces the whole. */
  const settingsWith = (patch: Record<string, string | number | null>) => {
    const out: Record<string, unknown> = Object.fromEntries(Object.entries(settings()).filter(([k]) => k !== "assistant_name"));
    for (const [k, v] of Object.entries(patch)) {
      if (v === null || v === "") delete out[k];
      else out[k] = v;
    }
    return out;
  };
  /** A save on a channel at fault checks it again by itself. */
  const afterSave = () => {
    if (atFault()) void check(false);
  };
  const saveSetting = async (f: Declared, v: string): Promise<string | null> => {
    const over = props.c.rev;
    const now = settingsWith({ [f.name]: v });
    const out = await act("channel.update", { channel: name(), settings: now });
    if (!out.ok) return out.reason;
    savedHere = { over, settings: now };
    afterSave();
    return null;
  };
  // A sent `secrets` names every key the channel keeps: a kept one by the name the hub keeps it under, the new one by value.
  const saveKey = async (f: Declared, v: string): Promise<string | null> => {
    const names = [...new Set([...keyRows().map((k) => k.name), ...kept().map((k) => k.name)])];
    const secrets = names.flatMap((n): Row[] => (n === f.name ? [{ name: n, value: v }] : kept().filter((k) => k.name === n && k.secret_ref)));
    const out = await act("channel.update", { channel: name(), secrets });
    if (!out.ok) return out.reason;
    afterSave();
    return null;
  };
  const [sheet, setSheet] = createSignal<{ field: Declared; which: "key" | "setting" } | null>(null);
  const openField = (name: string, which: "key" | "setting") => {
    const f = (which === "key" ? keyRows() : fields().settings).find((x) => x.name === name);
    if (f) setSheet({ field: f, which });
  };
  // "Run on the hub" waits for the hub's answer, and is off with no line to it, as the On switch is.
  const [moving, setMoving] = createSignal(false);
  const toHub = async () => {
    setMoving(true);
    try {
      await run("channel.update", { channel: name(), clear_place: true });
    } finally {
      setMoving(false);
    }
  };
  const mendOff = () => checking() || (away() && (offline() || moving()));
  const mend = () => {
    if (away()) return void toHub();
    const a = fault();
    if (a.field && a.which) openField(a.field, a.which);
    else void check(false);
  };
  const style = () => styleOf(props.c.style);
  // The owner's own style here, over the channel's, when the owner has an address on it.
  const owner = () => ctx.owner();
  const ownerHere = () => ((owner()?.addresses as Row[] | undefined) ?? []).some((a) => str(a.channel) === name());
  const fresh = () => (settings().fresh_after ? Math.round(Number(settings().fresh_after) / MIN) : null);
  const runsOn = createMemo(() => runsOnPlaces(places(), ctx.d.nodes(), str(ctx.d.workspace()?.local_node), str(props.c.place)));
  const account = () => checked()?.account_label ?? "";
  /** What the head says under the name: the account's label, then the channel's own address, each once and never the name. */
  const idLines = createMemo(() => [...new Set([account(), ownShown(props.c)].map((s) => (s ?? "").trim()).filter((s) => s && s !== label()))]);
  const tier = () => (checked()?.tier ?? (health()?.tier as Row | null | undefined)) || null;
  const [removing, setRemoving] = createSignal<"ask" | "held" | null>(null);
  const [removeWhy, setRemoveWhy] = createSignal("");
  const [removeBusy, setRemoveBusy] = createSignal(false);
  const holders = createMemo(() => channelHolders(name(), ctx.d.routines(), ctx.d.contacts()));
  const remove = async () => {
    // Taken before it goes: the plugin it ran on, whether that was attached by hand, and the channels left after it.
    const pid = pluginId();
    const byHand = attachedByHand(entry(), pluginRow());
    const others = ctx.d.channels().filter((r) => str(r.name) !== name());
    const lastOnIt = !!pid && !others.some((r) => pluginIdOf(r, props.catalog()) === pid);
    const [called, here, listed] = [label(), ctx.stay(), channelListed(ctx, name())];
    setRemoveBusy(true);
    setRemoveWhy("");
    const out = await act("channel.remove", { channel: name() });
    setRemoveBusy(false);
    setRemoving(null);
    if (!out.ok) return here() ? void setRemoveWhy(out.reason) : notRemoved(called, out.reason);
    // The last channel on a plugin attached by hand: its page, where "Remove plugin" now shows (P1-1). With no channel
    // left at all the first visit takes the screen, so the list it is.
    removed(ctx, called, here(), listed, byHand && lastOnIt && others.length > 0 ? LINES_SEL.plugin(pid) : null);
  };
  // An id is one token: a channel's name may hold a space ("Telegram desk"), which would split an aria reference in two.
  const idKey = name().replace(/[^\w-]+/g, "_");
  const ids = { fresh: `lnf-${idKey}`, runs: `lnr-${idKey}`, unit: `lnu-${idKey}` };
  // Whether the Fresh after field holds minutes (saved, or being typed): only then does "min" follow them.
  const [freshTyped, setFreshTyped] = createSignal(fresh() != null, { ownedWrite: true });
  createEffect(fresh, (f) => {
    setFreshTyped(f != null);
  });
  return (
    <>
      {/* The head holds the state: the channel's name, under it the account's label and its own address when either says
          more than the name, and at its end one state word. No row under it names the channel again. */}
      <Head
        icon={lineIcon(channelKind(props.c), name())}
        name={label()}
        class="lnst"
        status={
          <span class="lnv" role="status">
            <StateWord word={stateWord()} stands={atFault()} fault={atFault() && !checking()} />
          </span>
        }
      >
        <Show when={idLines().length > 0}>
          <div class="ameta">
            <For each={idLines()}>{(s) => <span>{s}</span>}</For>
          </div>
        </Show>
      </Head>
      {/* A channel at fault: the hub's reason, and one filled button that names what mends it. Never "Fix". */}
      <Show when={atFault() && !line().paused}>
        <div class="ads lnfb">
          <div class="lnfault">
            <Show when={faultReason()}>
              <p>{faultReason()}</p>
            </Show>
            <button type="button" class="u-btn pri" aria-disabled={mendOff() ? "true" : undefined} onClick={() => !mendOff() && mend()}>
              <span>{fault().label}</span>
            </button>
          </div>
        </div>
      </Show>
      <LSec>
        <LRow name={t("assistant.w.on")}>
          <Toggle class="u-switch" checked={!line().paused} disabled={offline()} aria-label={t("assistant.lines.switchOn", { name: label() })} onCheckedChange={(v: boolean) => void update({ paused: !v })}>
            <i />
          </Toggle>
        </LRow>
        <LRow name={t("assistant.messages")}>
          <span class="num">
            <bdi>
              {t("assistant.lines.inOut", { in: Number(traffic().inbound ?? 0), out: Number(traffic().outbound ?? 0) })}
            </bdi>
          </span>
        </LRow>
        <Show when={pluginId()}>
          <LRow name={t("assistant.plugin")}>
            <button type="button" class="u-btn quiet lnlink" onClick={() => ctx.pick("lines", LINES_SEL.plugin(pluginId()))}>
              <span>{entry() ? entryName(entry()!, props.catalog()?.plugins ?? []) : shownName(str(pluginRow()?.name)) || shownName(pluginId())}</span>
              <Ic i="i-chev" class="u-ic" />
            </button>
          </LRow>
        </Show>
      </LSec>
      <LSec title={t("assistant.lines.howAnswers")}>
        <LRow name={t("assistant.newSenders")}>
          <Sel
            value={str(line().unknown)}
            options={[["", t("assistant.lines.asEvery", { mode: modeName(mode()) })] as const, ...POLICY_MODES().map((m) => [m.mode, m.name] as const)]}
            label={t("assistant.lines.newOn", { channel: label() })}
            onChange={(v) => update({ unknown: v || null })}
          />
        </LRow>
        <Show
          when={byPlugin()}
          fallback={
            <LRow name={t("assistant.lines.debounce")}>
              <Sel value={str(line().debounce) || "typing2000"} options={DEBOUNCE_OPTIONS()} label={t("assistant.lines.debounceOn", { channel: label() })} onChange={(v) => update({ debounce: v })} />
            </LRow>
          }
        >
          <Show when={waits()}>
            <LRow name={t("assistant.lines.waits")}>
              <span data-debounce="declared">{waitsValue(waits())}</span>
            </LRow>
          </Show>
        </Show>
        <div class="lnr lnsty">
          <StyleField label={t("assistant.lines.howWrites")} of={label()} value={style()} onChange={(st) => void run("channel.style_set", { channel: name(), style: sentStyle(st) })} />
        </div>
        <Show when={ownerHere() && owner()}>
          {(o) => (
            <div class="lnr lnsty">
              <StyleField
                label={t("assistant.lines.howWritesYou")}
                of={t("assistant.lines.youOn", { channel: label() })}
                value={ownOn(o(), name()).style}
                inherits={style() ?? DEFAULT_STYLE}
                onChange={(st) => void run("contact_channel.style_set", { contact: str(o().id), channel: name(), style: sentStyle(st) })}
              />
            </div>
          )}
        </Show>
        <LRow name={t("assistant.lines.freshAfter")} sub={t("assistant.lines.freshHow")} id={ids.fresh}>
          {/* One pill: the minutes, and "min" after them only once there are some (never "Never min"). The unit is in
              the field's description for a screen reader either way. */}
          <span class="lnnum">
            <input
              class="u-input"
              type="number"
              min="1"
              inputmode="numeric"
              placeholder={t("assistant.never")}
              aria-labelledby={ids.fresh}
              aria-describedby={ids.unit}
              value={fresh() ?? ""}
              onInput={(e) => setFreshTyped(e.currentTarget.value.trim() !== "")}
              onChange={(e) => {
                const n = Math.round(Number(e.currentTarget.value));
                const el = e.currentTarget;
                if (!(n > 0)) {
                  // 0, a negative or no number is sent as Never: the field says so at once, never "0 min" while it saves.
                  el.value = "";
                  setFreshTyped(false);
                }
                void act("channel.update", { channel: name(), settings: settingsWith({ fresh_after: n > 0 ? n * MIN : null }) }).then((out) => {
                  if (!out.ok) {
                    say(out.reason);
                    el.value = fresh() == null ? "" : String(fresh());
                    setFreshTyped(fresh() != null);
                  }
                });
              }}
            />
            <Show when={freshTyped()}>
              <span class="aq" aria-hidden="true">
                {t("assistant.min")}
              </span>
            </Show>
            <span class="sr" id={ids.unit}>
              {t("assistant.minutes")}
            </span>
          </span>
        </LRow>
      </LSec>
      <LSec title={t("assistant.lines.setup")}>
        <Show when={runsOn().length > 0}>
          <LRow name={t("assistant.runsOn")}>
            <Sel
              value={str(props.c.place)}
              options={[["", t("assistant.theHub")] as const, ...runsOn().map((p) => [p.id, p.name] as const)]}
              label={t("assistant.lines.runsOn", { channel: label() })}
              onChange={(v) => run("channel.update", v ? { channel: name(), place: v } : { channel: name(), clear_place: true })}
            />
          </LRow>
        </Show>
        <LRow name={t("assistant.lines.messageHere")} sub={t("assistant.lines.messageHereHow")}>
          <Toggle class="u-switch" checked={!!props.c.assistant} aria-label={t("assistant.lines.messageOn", { channel: label() })} onCheckedChange={(v: boolean) => void run("channel.update", { channel: name(), assistant: v })}>
            <i />
          </Toggle>
        </LRow>
        <For each={fields().settings}>
          {(f) => (
            <LRow name={f.label}>
              <span class="lnval">{str(settings()[f.name]) || f.default || t("assistant.notSet")}</span>
              <button type="button" class="u-btn quiet" aria-label={t("assistant.lines.changeWhat", { what: f.label })} onClick={() => openField(f.name, "setting")}>
                <span>{t("assistant.change")}</span>
              </button>
            </LRow>
          )}
        </For>
        <For each={keyRows()}>
          {(f) => {
            const saved = () => kept().some((k) => k.name === f.name);
            return (
              <LRow name={f.label}>
                <span class="lnval">{saved() ? t("assistant.saved") : t("assistant.w.notSaved")}</span>
                <button type="button" class="u-btn quiet" aria-label={`${saved() ? t("assistant.change") : t("assistant.add")} ${f.label}`} onClick={() => openField(f.name, "key")}>
                  <span>{saved() ? t("assistant.change") : t("assistant.add")}</span>
                </button>
              </LRow>
            );
          }}
        </For>
        <Show when={setup().url}>
          <LRow name={t("assistant.lines.provider")}>
            <OutLink href={setup().url} class="u-btn quiet lnlink">
              <span>{dashboardName(siteName(setup().url))}</span>
            </OutLink>
          </LRow>
        </Show>
      </LSec>
      <Plan tier={tier()} />
      <div class="ads lnacc">
        {/* The channel page's Access is section 7.12's own part (spec 7.8): each row holds at once, tap-sized under a
            finger, never the shipped section with its Save bar. */}
        <ReachSection target={{ kind: "channel", channel: name() }} row={props.c} name={name()} />
      </div>
      <LSec title={t("assistant.lines.routinesOn")}>
        <Show when={routines().length > 0} fallback={<p class="aq"><bdi>{t("assistant.noneYet")}</bdi></p>}>
          <For each={routines()} keyed={(r) => str(r.id)}>
            {(r) => (
              <LRow name={str(r().name)} sub={scheduleWords(r().when)}>
                <Toggle class="u-switch" checked={on(r())} aria-label={str(r().name)} onCheckedChange={(v: boolean) => void toggle(r(), v)}>
                  <i />
                </Toggle>
              </LRow>
            )}
          </For>
        </Show>
      </LSec>
      <div class="ads lns lnrm">
        <button
          type="button"
          class="u-btn danger"
          onClick={() => {
            const h = holders();
            setRemoveWhy("");
            setRemoving(h.routines.length || h.people.length ? "held" : "ask");
          }}
        >
          <span>{t("assistant.lines.removeChannel")}</span>
        </button>
        <Show when={removeWhy()}>
          <p class="lnwhy" role="alert">
            {removeWhy()}
          </p>
        </Show>
      </div>
      <FieldSheet
        open={!!sheet()}
        field={sheet()?.field ?? null}
        which={sheet()?.which ?? "setting"}
        value={sheet() ? str(settings()[sheet()!.field.name]) : ""}
        channel={label()}
        onClose={() => setSheet(null)}
        onSave={(v) => (sheet()!.which === "key" ? saveKey(sheet()!.field, v) : saveSetting(sheet()!.field, v))}
      />
      <Confirm
        open={removing() === "ask"}
        title={t("assistant.approved.removeAsk", { name: label() })}
        lead={t("assistant.lines.removeChannelHow")}
        ok={t("assistant.lines.removeChannel")}
        danger
        busy={removeBusy()}
        onOk={() => void remove()}
        onCancel={() => setRemoving(null)}
      />
      {/* A channel in use is not asked a question whose answer is no: what holds it, and Close. */}
      <Sheet
        open={removing() === "held"}
        title={t("assistant.lines.inUse", { channel: label() })}
        onClose={() => setRemoving(null)}
        foot={
          <button type="button" class="u-btn" onClick={() => setRemoving(null)}>
            {t("assistant.w.close")}
          </button>
        }
      >
        <div class="lnheld">
          <Show when={holders().routines.length}>
            <h3>{t("assistant.routines")}</h3>
            <ul>
              <For each={holders().routines}>{(r) => <li>{r}</li>}</For>
            </ul>
          </Show>
          <Show when={holders().people.length}>
            <h3>{t("assistant.lines.reachedOn")}</h3>
            <ul>
              <For each={holders().people}>{(p) => <li>{p}</li>}</For>
            </ul>
          </Show>
        </div>
      </Sheet>
    </>
  );
}

// ------------------------------------------------------------ Assistant 2: the plugin pages

function PluginPage(props: { id: string; catalog: ReturnType<typeof useCatalog> }): JSX.Element {
  const ctx = useAs();
  const checkOf = useChecks();
  const plugins = useRows("plugin", () => ({ kind: "plugin" }));
  const entry = () => props.catalog()?.plugins.find((p) => p.id === props.id);
  const row = () => plugins().find((p) => str(p.id) === props.id);
  const name = () => (entry() ? entryName(entry()!, props.catalog()?.plugins ?? []) : shownName(str(row()?.name)) || shownName(props.id));
  const channels = createMemo(() => ctx.d.channels().filter((c) => pluginIdOf(c, props.catalog()) === props.id));
  const bundled = () => shipsWithPill(entry(), row());
  const setup = () => setupOf(row() ?? { id: props.id }, props.catalog());
  const via = () => entry()?.via || (row() ? viaOf(row()!) : "");
  const version = () => entry()?.version || shownName(str(row()?.version));
  const [asking, setAsking] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [why, setWhy] = createSignal("");
  const remove = async () => {
    const [called, here] = [name(), ctx.stay()];
    setBusy(true);
    const out = await act("plugin.remove", { plugin: props.id });
    setBusy(false);
    setAsking(false);
    if (!out.ok) return here() ? void setWhy(out.reason) : notRemoved(called, out.reason);
    removed(ctx, called, here());
  };
  return (
    <Show when={entry() || row()} fallback={<p class="aempty">{ctx.stack() ? t("assistant.lines.nothingHere") : t("assistant.lines.nothingPicked")}</p>}>
      <Head icon="i-plug" name={name()} />
      <LSec>
        <Show when={entry()?.summary}>
          <p class="aq"><bdi>{entry()!.summary}</bdi></p>
        </Show>
        <Show when={via()}>
          <LRow name={t("assistant.lines.provider")}>
            <span>{via()}</span>
          </LRow>
        </Show>
        <Show when={version()}>
          <LRow name={t("assistant.version")}>
            <span class="num"><bdi>{version()}</bdi></span>
          </LRow>
        </Show>
        <LRow name={t("assistant.source")}>
          <span>{bundled() ? t("assistant.lines.shipsWith") : t("assistant.lines.byHand")}</span>
        </LRow>
        <Show when={entry()?.waits}>
          <LRow name={t("assistant.lines.waits")}>
            <span>{waitsValue(entry()!.waits)}</span>
          </LRow>
        </Show>
        <Show when={setup().url}>
          <div class="lnr">
            <OutLink href={setup().url}>{dashboardName(siteName(setup().url))}</OutLink>
          </div>
        </Show>
      </LSec>
      <section class="ads lns">
        <h3>{t("assistant.channels")}</h3>
        <ul class="lnl">
          <For each={channels()} keyed={(c) => str(c.name)}>
            {(c) => (
              <li>
                <ChannelRow
                  icon={lineIcon(channelKind(c()), str(c().name))}
                  name={ctx.label(str(c().name))}
                  second={channelSecond(c(), via())}
                  state={channelState(c(), checkOf(str(c().name)))}
                  onOpen={() => ctx.pick("lines", channelRowSel(c()))}
                />
              </li>
            )}
          </For>
          <ListAction icon="i-plus" label={t("assistant.addAChannel")} disabled={offline()} onClick={() => addChannel(props.id)} />
        </ul>
      </section>
      <div class="ads lns lnrm">
        <Show when={removable(row() ?? { id: props.id }, bundled(), channels().length)} fallback={<p class="aq"><bdi>{pluginStays(bundled(), channels().length)}</bdi></p>}>
          <button type="button" class="u-btn danger" onClick={() => (setWhy(""), setAsking(true))}>
            <span>{t("assistant.lines.removePlugin")}</span>
          </button>
        </Show>
        <Show when={why()}>
          <p class="lnwhy" role="alert">
            {why()}
          </p>
        </Show>
      </div>
      <Confirm open={asking()} title={t("assistant.approved.removeAsk", { name: name() })} lead={t("assistant.lines.removePluginHow")} ok={t("assistant.lines.removePlugin")} danger busy={busy()} onOk={() => void remove()} onCancel={() => setAsking(false)} />
    </Show>
  );
}

/**
 * "Attach a plugin" as a page (the shipped form, `settings/AttachPlugin.tsx`): attached, the new plugin's page takes the
 * form's place, and a toast says "{name} attached"; Cancel goes back to the list.
 */
function AttachPage(): JSX.Element {
  const ctx = useAs();
  const { rows: plugins, loaded } = useRowsLoaded("plugin", () => ({ kind: "plugin" }));
  // The plugins there before this attach, taken once their rows are read: opened by its address before they are, an
  // empty set would take the first plugin already there for the new one.
  let before: Set<string> | null = null;
  createEffect(loaded, (l) => {
    if (l && !before) before = new Set(plugins().map((p) => str(p.id)));
  });
  const [waiting, setWaiting] = createSignal(false);
  // The new plugin's row may arrive a moment after the hub's yes: its page opens once it does.
  createEffect(
    () => (waiting() && loaded() && before ? plugins().find((p) => !before!.has(str(p.id))) : undefined),
    (fresh) => {
      if (!fresh) return;
      setWaiting(false);
      ctx.pick("lines", LINES_SEL.plugin(str(fresh.id)));
    },
  );
  return (
    <>
      <Head icon="i-plug" name={t("assistant.attachPlugin")} />
      <div class="ads lns lnattach">
        <AttachPlugin
          kind="channel"
          done={(attached) => {
            if (attached === undefined) return ctx.pick("lines", null);
            say(t("assistant.lines.attached", { plugin: attached || t("assistant.lines.thePlugin") }));
            setWaiting(true);
          }}
        />
      </div>
    </>
  );
}

/**
 * "Create a plugin with an agent" (A15; ruled 13 December): what the agent is asked, in plain words (the shipped brief,
 * `settings/briefs.ts`), one field, and "Open in a new thread": a new thread's composer carrying the brief with the
 * service named ("Not sent"), where the member adds anything, picks the model and presses Start. Nothing is made or
 * sent from this page.
 */
function channelPluginBrief(service: string): Brief {
  const base = newChannelPlugin();
  const named = service.trim();
  return { ...base, facts: [[t("assistant.lines.service"), named]], instruction: `The service: ${named}\n\n${base.instruction}`, prompt: t("assistant.lines.anythingElse") };
}

function CreatePage(): JSX.Element {
  const brief = newChannelPlugin();
  const [answer, setAnswer] = createSignal("");
  const [why, setWhy] = createSignal("");
  const start = () => {
    if (!answer().trim()) return void setWhy(t("assistant.lines.nameService"));
    setWhy("");
    discussBrief(channelPluginBrief(answer()));
  };
  return (
    <>
      <Head icon="i-compose" name={t("assistant.createPlugin")} />
      <section class="ads lns">
        <h3>{t("assistant.lines.asked")}</h3>
        <Said class="lnbrief" text={brief.instruction} />
      </section>
      <form
        class="ads lns"
        onSubmit={(e) => {
          e.preventDefault();
          start();
        }}
      >
        <Field label={brief.prompt ?? t("assistant.lines.whichService")} value={answer()} onInput={setAnswer} error={why()} />
        <div class="lnact">
          <button type="submit" class="u-btn pri">
            <span>{t("assistant.lines.newThread")}</span>
          </button>
        </div>
      </form>
    </>
  );
}

// ------------------------------------------------------------ a routine's page

function Routine(props: { r: Row }): JSX.Element {
  const ctx = useAs();
  const last = () => Number(props.r.last_started ?? 0);
  const does = () => (props.r.does ?? {}) as Row;
  return (
    <>
      <div class="adh">
        <span class="apic apxl" aria-hidden="true">
          <Ic i="i-loop" class="ic s" />
        </span>
        <div>
          <h2 tabindex="-1">{str(props.r.name)}</h2>
          <div class="ameta">
            <Owner r={props.r} />
            <span>{scheduleWords(props.r.when)}</span>
          </div>
        </div>
      </div>
      <div class="ads">
        <div class="akv">
          <div>
            <span class="ak">{t("assistant.w.on")}</span>
            <span class="av">
              <Toggle class="u-switch" checked={on(props.r)} aria-label={str(props.r.name)} onCheckedChange={(v: boolean) => void toggle(props.r, v)}>
                <i />
              </Toggle>
            </span>
          </div>
          <div>
            <span class="ak">{t("assistant.lines.lastRun")}</span>
            <span class="av">
              <b class="num"><bdi>{last() ? when(last()) : t("assistant.lines.notYet")}</bdi></b>
            </span>
          </div>
          <div>
            <span class="ak">{t("assistant.lines.repliesOn")}</span>
            <span class="av">
              <b>{ctx.label(str((props.r.assistant as Row | undefined)?.line))}</b>
            </span>
          </div>
          <Show when={str(does().model)}>
            <div>
              <span class="ak">{t("assistant.runsOn")}</span>
              <span class="av">
                <b>{str(does().effort) ? joinFacts([str(does().model), cap(str(does().effort))]) : str(does().model)}</b>
              </span>
            </div>
          </Show>
          <div>
            <span class="ak">{t("assistant.lines.goesTo")}</span>
            <span class="av">
              <b>{targetWords(targetOf(props.r.does), false, () => "")}</b>
            </span>
          </div>
        </div>
      </div>
      <RunThreads routine={str(props.r.id)} owns={ownsThreads(props.r)} class="ads" />
    </>
  );
}
