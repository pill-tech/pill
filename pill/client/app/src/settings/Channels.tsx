// The Assistant tab of the system window (it was Channels): the channels people
// reach the assistant on, each added in the Assistant's channel setup wizard
// (W9: its add drawer is retired; "Add a channel" opens `#/assistant/lines/add`),
// grouped under the channel plugin each runs through, with a custom
// plugin built by an agent (an unsent brief). Contacts live in the Assistant
// itself, by channel, and so does how the assistant writes on each channel.
// Each channel's row opens its own page: its state with Enable and a link out to
// its provider, the plan its plugin detects (what it can and can't do), its
// settings and who may use it, edited in place, and Remove.

import { For, Show, createEffect, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Menu, MenuContent, MenuItem, MenuTrigger } from "@ui-sdk/solid/menu";
import { Switch as Toggle } from "@ui-sdk/solid/switch";
import { caughtUps, read, useHealth, useRows, useRowsLoaded } from "../sync";
import { go } from "../route";
import { Ic, str } from "../ui";
import { BuildWithAgent } from "./Places";
import { closeDetail, closeWhenGone, detailOn, openDetail } from "./detail";
import { FormRow, NumIn, SelectIn, TextIn, Why, uid, useAct } from "./Form";
import { AccessSection, DangerZone, NavRow, OutLink, PageHead, SaveBar, Section, safeHref, siteName } from "./DetailParts";
export { siteName };
import { Drawer } from "./Overlay";
import { newChannelPlugin } from "./briefs";
import { placeLabel, runsOnPlaces } from "./placesWords";
import { AttachPlugin } from "./AttachPlugin";
import { BUILT_IN, LINES_SEL, builtIn, channelNameOf, declared, featureOf, fieldsOf, oneEach, pluginAbout, providerName, removable, requiredFilled, shownAddress, wordsOf, type Declared } from "./channelPlugins";
export { BUILT_IN, FEATURE, builtIn, channelNameOf, declared, defaultChannelName, featureOf, oneEach, providerName, requiredFilled, viaOf, type Declared } from "./channelPlugins";
import "../design/r5b-ops.css";
import "../design/places2.css";
import "../i18n/catalogs/en/settings";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import { factComma } from "./commas";
import { shownLine, shownName } from "./shownText";
import { labelled } from "../i18n/join";

const hhmm = (at: number) => new Date(at).toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" });
const STATE: Record<string, string> = { get degraded() { return t("settings.channels.degraded"); }, get down() { return t("settings.channels.down"); }, get signed_out() { return t("settingsInline.deviceConnections.signedOut"); } };

const MIN = 60_000;

// ------------------------------------------------------------ what a plugin declares

/**
 * Where a plugin is set up outside pill.dev (its provider's dashboard), and what to get there: as the hub's catalog
 * entry for it says (`channels.catalog[].setup_url`, read from its manifest), else as the built-in's says.
 */
export function setupOf(plugin: Row | undefined, catalog?: Catalog | null): { url: string; note: string; description: string } {
  if (!plugin) return { url: "", note: "", description: "" };
  const id = str(plugin.id);
  const cat = catalog?.plugins.find((p) => p.id === id);
  const b = BUILT_IN[id];
  const listed = safeHref(cat?.setupUrl);
  if (listed) return { url: listed, note: cat!.setupNote, description: b?.description ?? "" };
  return { url: safeHref(b?.setup_url), note: cat?.setupNote || b?.setup_note || "", description: b?.description ?? "" };
}

/** On a channel that keeps a sign-in already: its field stays empty, and empty keeps it. */
const SAVED = () => t("settingsInline.sandboxes.savedPasteReplace");

/** One sign-in as a field: pasted, sent once as its value and kept by the hub, never shown again. */
function SecretIn(props: { id: string; label: string; value: string; onInput: (v: string) => void; saved?: boolean; optional?: boolean; help?: string }): JSX.Element {
  return (
    <FormRow label={props.label} id={props.id} help={props.help}>
      <TextIn id={props.id} type="password" value={props.value} onInput={props.onInput} placeholder={props.saved ? SAVED() : props.optional ? t("settings.places.optional") : ""} />
    </FormRow>
  );
}

/**
 * What a sign-in does, where its kind alone does not say: a webhook secret, which a third-party plugin may still declare,
 * proves a message came from the provider. The built-in plugins declare none.
 */
const helpOf = (f: { kind?: string }) => (f.kind === "webhook_secret" ? t("settings.channels.provesNewMessagesComeProvider") : undefined);

/** The channel's own-line toggle, as it reads on the wizard and on the channel's page. */
const MINE = { get label() { return t("settings.channels.messageAssistantHere"); }, get help() { return t("settings.channels.whatSendChannelGoesAssistant"); } };

/** A channel plugin as the hub's catalog lists it (`channels.catalog`): one entry a service and provider (`via`), its debounce read-only. */
export interface CatalogPlugin {
  id: string;
  name: string;
  via: string;
  version: string;
  builtIn: boolean;
  waits: string;
  channels: string[];
  /** Where it is set up outside pill.dev, and what to get there, as its manifest says. */
  setupUrl: string;
  setupNote: string;
  /** Whom it reaches (`contacts`, `groups`, `self_only`), as its row's `offers.audience` says. */
  audience: string;
  /** The keys and settings it declares (`auth[]`, `settings[]`): a channel's page draws a row for each. */
  auth: Declared[];
  settings: Declared[];
  /** Its own one-line summary, for its page. */
  summary: string;
}

export interface Catalog {
  plugins: CatalogPlugin[];
  /** By channel name: the plugin it runs on and how it waits, as its plugin declares. */
  channels: Map<string, { plugin: string; waits: string }>;
}

const waitsOf = (d: unknown) => str(((d ?? {}) as Row).label).replace(/\s*[\u2014\u2013]\s*/g, ", ");

export function catalogOf(a: Row): Catalog {
  const plugins = ((a.plugins as Row[] | undefined) ?? [])
    .filter((p) => str(p.id))
    .map((p) => ({
      id: str(p.id),
      // A plugin's own words, written out as the hub does (an older one serves them as they were kept).
      name: shownName(str(p.name)) || t("settings.channels.plugin"),
      via: shownName(str(p.via)),
      version: shownName(str(p.version)),
      builtIn: p.built_in === true,
      waits: waitsOf(p.debounce),
      channels: ((p.channels as unknown[] | undefined) ?? []).map(str).filter(Boolean),
      setupUrl: str(p.setup_url),
      setupNote: shownLine(str(p.setup_note)),
      audience: str(p.audience),
      // Only the kinds the owner pastes are keys (8.2): a `pairing` or `webhook_secret` entry draws no row.
      auth: fieldsOf(p.auth).filter((f) => f.kind === "secret" || f.kind === "oauth"),
      settings: fieldsOf(p.settings),
      summary: shownLine(str(p.summary)),
    }));
  const channels = new Map(((a.channels as Row[] | undefined) ?? []).filter((c) => str(c.channel)).map((c) => [str(c.channel), { plugin: str(c.plugin), waits: waitsOf(c.debounce) }] as const));
  return { plugins, channels };
}

/**
 * The hub's channel catalog, read again when the plugins or channels change and once on each line, after it caught up
 * (`caughtUps`): a page drawn from the device's copy before its line opened had its first read refused (`offline`), or
 * lost it with the line. Keyed on the catch-up, not the line's opening (`link`): the socket opens while the copy still
 * says caught up from the line before, and the welcome then says it is not, so a key on `link` read twice per line.
 * Read once both lists have loaded, so their rows coming in from the copy as the page opens are not a change (nor a
 * second read). Null until it answers, or on an older hub; a newer answer replaces the one held, a failed read keeps it.
 */
export function useCatalog(): () => Catalog | null {
  const plugins = useRowsLoaded("plugin", () => ({ kind: "plugin" }));
  const channels = useRowsLoaded("channel", () => ({ kind: "channel" }));
  const [got, setGot] = createSignal<Catalog | null>(null, { ownedWrite: true });
  // Through a memo: an effect runs again on every run of its compute, even for the same key (status moves often).
  const asked = createMemo(() =>
    plugins.loaded() && channels.loaded()
      ? `${caughtUps()}|${plugins.rows().map((p) => `${str(p.id)}:${str(p.version)}`).join(",")}|${channels.rows().map((c) => `${str(c.name)}:${str(c.plugin ?? c.kind)}`).join(",")}`
      : "",
  );
  let n = 0;
  createEffect(asked, (key) => {
    if (!key) return;
    const mine = ++n;
    void read<Row>("channels.catalog")
      .then((a) => mine === n && setGot(catalogOf(a)))
      .catch(() => {});
  });
  return got;
}

/** One declared setting as a field: a phone number, an address or words, by its kind. */
function SettingIn(props: { id: string; field: Declared; value: string; onInput: (v: string) => void }): JSX.Element {
  const type = () => (props.field.kind === "phone" ? "tel" : props.field.kind === "url" ? "url" : "text");
  return (
    <FormRow label={props.field.label} id={props.id}>
      <TextIn id={props.id} type={type()} inputMode={props.field.kind === "url" ? "url" : undefined} value={props.value} onInput={props.onInput} placeholder={props.field.default ?? ""} required={props.field.required} />
    </FormRow>
  );
}

// ------------------------------------------------------------ adding a channel: the Assistant's wizard (W9)

/**
 * Adds a channel. There is one way (W9; ruling 26): the channel setup wizard on the Assistant's screen
 * (`#/assistant/lines/add`, section 7.7), opened at a plugin when its own "Add a channel" is pressed (`add:<plugin>`).
 * The add drawer that lived here is retired; Settings' window closes first, so the wizard is not left behind it.
 */
export function addChannel(plugin?: string, close?: () => void): void {
  close?.();
  go({ project: null, screen: plugin ? { kind: "assistant", tab: "lines", sel: LINES_SEL.addWith(plugin) } : { kind: "assistant", tab: "lines", add: true } });
}

// ------------------------------------------------------------ a channel's own page

/** What a channel's plan can and can't do, as its plugin detects it (`health.checks[].tier`). */
interface Tier {
  id: string;
  label: string;
  source: string;
  available: string[];
  unavailable: Array<{ feature: string; label: string; reason: string }>;
}

const tierOf = (check: Row | undefined): Tier | null => {
  const t = check?.tier as Row | undefined | null;
  if (!t || typeof t !== "object") return null;
  return {
    id: str(t.id),
    label: str(t.label) || str(t.id),
    source: str(t.source),
    available: ((t.available as unknown[] | undefined) ?? []).map(str).filter(Boolean),
    unavailable: ((t.unavailable as Row[] | undefined) ?? []).map((u) => ({ feature: str(u.feature), label: str(u.label) || featureOf(str(u.feature)), reason: str(u.reason) })).filter((u) => u.feature || u.label),
  };
};

/**
 * The plan the channel is on, what it can do, and what it can't with the reason. A plan still `unknown` reads as
 * pending, never as a plan; a plugin that reports no plan has no card at all, never one that only says so.
 */
function PlanCard(props: { check: Row | undefined }): JSX.Element {
  const tier = () => tierOf(props.check);
  const pending = () => tier()?.id === "unknown";
  return (
    <Show when={tier()}>
      {(one) => (
        <Section title={t("settings.channels.planCapabilities")} class="dst">
          <div class={{ tier: true, pend: pending() }}>
            <p class="tln">
              <Show when={!pending()} fallback={<span class="tnd">{one().label && one().label !== "unknown" ? one().label : t("settings.channels.planPendingDetection")}</span>}>
                <b>{one().label}</b>
              </Show>
              <Show when={!pending() && one().source === "config"}>
                <span class="q">{t("settings.channels.set")}</span>
              </Show>
            </p>
            <Show when={one().available.length}>
              <ul class="tcl" aria-label={t("settings.updates.available2")}>
                <For each={one().available}>
                  {(f) => (
                    <li>
                      <Ic i="i-check" />
                      <span>{featureOf(f)}</span>
                    </li>
                  )}
                </For>
              </ul>
            </Show>
            <Show when={one().unavailable.length}>
              <ul class="tcl no" aria-label={t("settings.channels.notPlan")}>
                <For each={one().unavailable}>
                  {(u) => (
                    <li>
                      <Ic i="i-lock" />
                      <span>
                        <b>{u.label}</b>
                        <Show when={u.reason}>
                          <span class="q">{u.reason}</span>
                        </Show>
                      </span>
                    </li>
                  )}
                </For>
              </ul>
            </Show>
          </div>
        </Section>
      )}
    </Show>
  );
}

/**
 * A channel's settings, edited right on its page: when a talk starts fresh, where it runs, its plugin's settings and
 * sign-ins, and whether it is your own. A sign-in kept already shows empty; left empty it stays, pasted it is
 * replaced. What the assistant is called is the workspace's, in System. Save and Reset show once something changed.
 */
function Configuration(props: { channel: Row }): JSX.Element {
  const c = () => props.channel;
  const plugins = useRows("plugin", () => ({ kind: "plugin", order: [{ field: "name" }] }));
  const places = useRows("place", () => ({ kind: "place", order: [{ field: "name" }] }));
  const nodes = useRows("node", () => ({ kind: "node" }));
  const workspaces = useRows("workspace", () => ({ kind: "workspace" }));
  const set = () => (c().settings ?? {}) as Row;
  const fields = () => declared(plugins().find((p) => p.id === (c().plugin ?? c().kind)));
  const wasFresh = () => (set().fresh_after ? Math.round(Number(set().fresh_after) / MIN) : null);
  // What the member changed, undefined where untouched: the page shows the record's value until then.
  const [fresh, setFresh] = createSignal<number | null | undefined>(undefined);
  const [where, setWhere] = createSignal<string | undefined>(undefined);
  const [mine, setMine] = createSignal<boolean | undefined>(undefined);
  const [values, setValues] = createSignal<Record<string, string>>({});
  const [pasted, setPasted] = createSignal<Record<string, string>>({});
  const freshNow = () => (fresh() === undefined ? wasFresh() : fresh()!);
  const whereNow = () => where() ?? str(c().place);
  const runsOn = createMemo(() => runsOnPlaces(places(), nodes(), str(workspaces()[0]?.local_node), str(c().place)));
  const mineNow = () => mine() ?? !!c().assistant;
  // The names the hub keeps this channel's sign-ins under: sent back as they are for each sign-in not pasted again.
  const had = () => ((c().secrets as Row[] | undefined) ?? []).map((x) => ({ name: str(x.name), secret_ref: str(x.secret_ref) })).filter((x) => x.name && x.secret_ref);
  const { why, busy, act, setWhy } = useAct(() => t("settingsInline.form.notChanged"));
  const id = uid("ch");
  const valueOf = (f: Declared) => values()[f.name] ?? str(set()[f.name]);
  const savedOf = (name: string) => had().some((x) => x.name === name);
  // The sign-ins shown: those the plugin declares, else those the channel keeps.
  const signIns = (): Array<{ name: string; label: string; kind?: string; optional?: boolean }> => (fields().auth.length ? fields().auth : had().map((x) => ({ name: x.name, label: wordsOf(x.name) })));
  const now = () => Object.entries(pasted()).map(([name, v]) => [name, v.trim()] as const).filter(([, v]) => v);
  const dirty = () =>
    freshNow() !== wasFresh() ||
    whereNow() !== str(c().place) ||
    mineNow() !== !!c().assistant ||
    Object.entries(values()).some(([k, v]) => v.trim() !== str(set()[k])) ||
    now().length > 0;
  // The adapter's own settings stay as they are; those named here are set or emptied. A name the channel once kept
  // for the assistant goes: every channel uses the workspace's.
  const adapter = () => ({
    ...Object.fromEntries(Object.entries(set()).filter(([k]) => k !== "assistant_name" && k !== "fresh_after")),
    ...Object.fromEntries(Object.entries(values()).map(([k, v]) => [k, v.trim()])),
  });
  // Given, `secrets` replaces the whole list: every sign-in, pasted ones by their value, the rest by the name kept.
  // Nothing pasted: left out, all stay as they are.
  const secrets = () => {
    if (!now().length) return undefined;
    const given = new Map(now());
    const names = [...new Set([...signIns().map((x) => x.name), ...had().map((x) => x.name)])];
    return names.flatMap((name): Array<{ name: string; secret_ref?: string; value?: string }> => (given.has(name) ? [{ name, value: given.get(name)! }] : had().filter((x) => x.name === name)));
  };
  const reset = () => {
    setFresh(undefined);
    setWhere(undefined);
    setMine(undefined);
    setValues({});
    setPasted({});
    setWhy("");
  };
  const save = async () => {
    if (!dirty() || busy()) return;
    const given = secrets();
    const ok = await act("channel.update", {
      channel: str(c().name),
      settings: { ...adapter(), ...(freshNow() ? { fresh_after: freshNow()! * MIN } : {}) },
      ...(given ? { secrets: given } : {}),
      assistant: mineNow(),
      ...(whereNow() ? { place: whereNow() } : c().place ? { clear_place: true } : {}),
    });
    if (ok) reset();
  };
  return (
    <Section title={t("settings.channels.configuration")}>
      <form
        class="stf dsf"
        aria-label={t("settings.auth.change", { name: str(c().name) })}
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <div class="stfb">
          <FormRow label={t("settings.channels.freshAfter")} id={`${id}-f`} help={t("settings.channels.conversationQuietLongStartsFresh")}>
            <NumIn id={`${id}-f`} value={freshNow()} onInput={(v) => setFresh(v)} min={1} placeholder={t("settingsInline.advancedWords.never")} unit="min" />
          </FormRow>
          <Show when={runsOn().length > 0}>
            <FormRow label={t("settingsInline.channels.runs")} id={`${id}-r`}>
              <SelectIn id={`${id}-r`} value={whereNow()} options={[{ value: "", name: t("settings.channels.hub") }, ...runsOn().map((p) => ({ value: p.id, name: p.name }))]} onChange={(v) => setWhere(v)} />
            </FormRow>
          </Show>
          <FormRow label={MINE.label} id={`${id}-l`} help={MINE.help}>
            <Toggle class="u-switch" checked={mineNow()} aria-labelledby={`${id}-l`} onCheckedChange={(v: boolean) => setMine(v)}>
              <i />
            </Toggle>
          </FormRow>
          <For each={fields().settings}>{(f, i) => <SettingIn id={`${id}-s${i()}`} field={f} value={valueOf(f)} onInput={(v) => setValues({ ...values(), [f.name]: v })} />}</For>
          <For each={signIns()}>
            {(f, i) => <SecretIn id={`${id}-k${i()}`} label={f.label} value={pasted()[f.name] ?? ""} onInput={(v) => setPasted({ ...pasted(), [f.name]: v })} saved={savedOf(f.name)} optional={f.optional} help={helpOf(f)} />}
          </For>
        </div>
        <SaveBar label={t("settings.channels.configuration")} dirty={dirty()} busy={busy()} can={requiredFilled(fields().settings, valueOf)} why={why()} onReset={reset} onSave={() => void save()} />
      </form>
    </Section>
  );
}

/** A channel's own page: what it is and how it is (with Enable and a link out), its plan, its settings, who may use it, and removing it. */
function ChannelPage(props: { channel: Row; line: { line: string; bad: boolean } | null; check: Row | undefined; place: string; plugin: Row | undefined; catalog: CatalogPlugin | undefined; all: Catalog | null }): JSX.Element {
  const c = () => props.channel;
  const name = () => str(c().name);
  // An opaque id (Telegram's bot id, WhatsApp's `user:…`) is never shown: the Address fact is left out.
  const own = () => shownAddress(c().own_address as Row | undefined);
  const paused = () => ((c().line ?? {}) as Row).paused === true;
  const toggle = useAct(() => t("settingsInline.form.notChanged"));
  const remove = useAct(() => t("settingsInline.places.notRemoved"));
  const pluginName = () => (props.plugin ? shownName(str(props.plugin.name)) || channelNameOf(props.plugin) : props.catalog?.name ?? "");
  const version = () => props.catalog?.version || shownName(str(props.plugin?.version));
  const setup = () => setupOf(props.plugin ?? (props.catalog ? { id: props.catalog.id } : undefined), props.all);
  const state = () => (paused() ? { word: t("settings.channels.disabled") } : props.line ? { word: props.line.line.replace(/ since .*$/, ""), bad: props.line.bad } : { word: t("settings.isolatedVms.working"), ok: true });
  return (
    <section class="sdp dpg" aria-label={name()}>
      <PageHead
        name={name()}
        state={state()}
        line={!paused() && props.line ? props.line.line : undefined}
        controls={
          <label class="dpe">
            <span class="q">{paused() ? t("settings.channels.disabled") : t("settings.channels.enabled")}</span>
            <Toggle
              class="u-switch"
              checked={!paused()}
              disabled={toggle.busy()}
              aria-label={t(paused() ? "settings.channels.disable.yes" : "settings.channels.disable.no", { name: name() })}
              onCheckedChange={(on: boolean) => void toggle.act("assistant.line.update", { line: name(), paused: !on })}
            >
              <i />
            </Toggle>
          </label>
        }
        facts={[
          [t("settings.attachPlugin.plugin"), [pluginName(), version() && t("settings.channels.version", { version: version() })].filter(Boolean).join(factComma())],
          [t("settingsInline.devices.address"), own()],
          [t("settingsInline.channels.runs"), props.place || t("settings.channels.hub")],
          [t("settings.auth.assistant"), c().assistant ? t("settings.channels.messageHere") : ""],
        ]}
        foot={
          <Show when={setup().url}>
            <OutLink href={setup().url}>{t("settings.attachPlugin.openDashboard", { siteName: siteName(setup().url) })}</OutLink>
          </Show>
        }
      />
      <Why why={toggle.why()} />
      <PlanCard check={props.check} />
      <Configuration channel={c()} />
      <AccessSection target={{ kind: "channel", channel: name() }} row={c()} name={name()} />
      <DangerZone
        action={t("settings.channels.removeChannel")}
        consequence={t("settings.channels.peopleStopReachingAssistant")}
        label={t("settingsInline.form.remove", { name: name() })}
        name={name()}
        why={remove.why()}
        busy={remove.busy()}
        onAct={() => void remove.act("channel.remove", { channel: name() }).then((ok) => ok && closeDetail())}
      />
    </section>
  );
}

// ------------------------------------------------------------ the tab

/**
 * A plugin and the channels through it: Add a channel with it, and Remove it once no channel uses it, for one attached
 * by hand only (one that ships with pill.dev stays: Delta 4).
 */
function PluginGroup(props: { plugin: Row; via: string; waits: string; bundled: boolean; channels: Row[]; onAdd: () => void; item: (c: Row) => JSX.Element; catalog: Catalog | null }): JSX.Element {
  const p = () => props.plugin;
  const name = () => shownName(str(p().name)) || t("settings.channels.plugin");
  const { why, act } = useAct(() => t("settingsInline.places.notRemoved"));
  const head = uid("chg");
  // How it waits, in the plugin's own words ("Waits 2s…"): never "waits Waits" (Delta 4).
  const about = () => pluginAbout(shownName(str(p().version)), props.via, props.waits);
  const setup = () => setupOf(p(), props.catalog);
  return (
    <div class="tl k-pl chg">
      <div class="chh">
        <h3 id={head}>{name()}</h3>
        <span class="cpa">
          <button type="button" class="btn ton" aria-label={t("settings.channels.addChannel", { name: name() })} onClick={props.onAdd}>
            <Ic i="i-plus" class="ic s" />
            {t("settings.channels.addChannel2")}
          </button>
          <Show when={removable(p(), props.bundled, props.channels.length)}>
            <button type="button" class="lk" aria-label={t("settingsInline.form.remove", { name: name() })} onClick={() => void act("plugin.remove", { plugin: str(p().id) })}>
              {t("settingsInline.settings.remove3")}
            </button>
          </Show>
        </span>
      </div>
      <Show when={about() || setup().url}>
        <p class="q chm">
          {about()}
          <Show when={setup().url}>
            {" "}
            <OutLink href={setup().url} class="lk">
              {t("settings.channels.dashboard", { siteName: siteName(setup().url) })}
            </OutLink>
          </Show>
        </p>
      </Show>
      <Why why={why()} />
      <Show when={props.channels.length}>
        <ul class="num" aria-labelledby={head}>
          <For each={props.channels} keyed={(c) => str(c.name)}>
            {(c) => props.item(c())}
          </For>
        </ul>
      </Show>
    </div>
  );
}

/**
 * One channel in the list: its name and state, Your channel on the right; the row opens its page. Settings' own list
 * keeps the shipped row until the window goes (Settings 11 is a pointer): the R1 row is the Assistant's.
 */
function ChannelRow(props: { channel: Row; line: { line: string; bad: boolean } | null; plugin: string }): JSX.Element {
  const c = () => props.channel;
  const name = () => str(c().name);
  const paused = () => ((c().line ?? {}) as Row).paused === true;
  return (
    <NavRow
      name={name()}
      onOpen={() => openDetail("Assistant", `chn:${name()}`, name())}
      detailKey={`chn:${name()}`}
      meta={paused() ? t("settings.channels.disabled") : props.line?.line || (props.plugin && props.plugin !== name() ? props.plugin : undefined)}
      bad={!paused() && !!props.line?.bad}
      right={
        <Show when={c().assistant}>
          <span class="n">{t("settings.channels.channel")}</span>
        </Show>
      }
    />
  );
}

export function ChannelsPart(props: { close?: () => void }): JSX.Element {
  const { rows: channels, loaded } = useRowsLoaded("channel", () => ({ kind: "channel", order: [{ field: "name" }] }));
  const plugins = useRows("plugin", () => ({ kind: "plugin", order: [{ field: "name" }] }));
  const places = useRows("place", () => ({ kind: "place" }));
  const nodes = useRows("node", () => ({ kind: "node" }));
  const workspaces = useRows("workspace", () => ({ kind: "workspace" }));
  const health = useHealth();
  const healthOf = (name: string) => ((health()?.checks as Row[] | undefined) ?? []).find((h) => (h.of as Row | undefined)?.kind === "channel" && (h.of as Row).channel === name);
  // In words only: since when, never the plugin's own reason.
  const lineOf = (name: string) => {
    const h = healthOf(name);
    const word = STATE[str(h?.state)];
    if (!h || !word) return null;
    const since = Number(h.since ?? 0);
    return { line: since ? t("settings.channels.since", { word, hhmm: hhmm(since) }) : word, bad: h.state !== "degraded" };
  };
  const placeName = (id: unknown) => placeLabel(places().find((p) => p.id === id), nodes(), str(workspaces()[0]?.local_node));
  const pluginOf = (c: Row) => plugins().find((x) => x.id === (c.plugin ?? c.kind));
  const pluginName = (c: Row) => {
    const p = pluginOf(c);
    return p ? channelNameOf(p) : "";
  };
  // Plugins that carry channels: those of kind channel, and any of no kind a channel runs through; one a service and provider.
  const local = createMemo(() => oneEach(plugins().filter((p) => !p.kind || p.kind === "channel" || channels().some((c) => c.plugin === p.id || c.kind === p.id)), channels()));
  const catalog = useCatalog();
  const catalogOfChannel = (c: Row) => {
    const cat = catalog();
    if (!cat) return undefined;
    const id = cat.channels.get(str(c.name))?.plugin || str(c.plugin ?? c.kind);
    return cat.plugins.find((p) => p.id === id);
  };
  // The hub's catalog when it answers (one entry a service and provider, pill.dev's own first), else the same folded here.
  const channelPlugins = createMemo(() => {
    const c = catalog();
    if (!c) return local().map((p) => ({ row: p, via: "", waits: "", bundled: builtIn(p), uses: channels().filter((x) => x.plugin === p.id || x.kind === p.id).map((x) => str(x.name)) }));
    const shared = (name: string) => c.plugins.filter((o) => o.name.toLowerCase() === name.toLowerCase()).length > 1;
    return c.plugins.map((e) => ({
      row: { ...(plugins().find((p) => str(p.id) === e.id) ?? {}), id: e.id, name: providerName(e.name, e.via, shared(e.name)), version: e.version } as Row,
      via: e.via,
      waits: e.waits,
      bundled: e.builtIn,
      uses: e.channels,
    }));
  });
  // Each plugin with the channels that run through it; channels with no plugin known here under Other.
  const groups = createMemo(() => {
    const plugins = channelPlugins().map((p) => ({
      id: str(p.row.id),
      plugin: p,
      channels: channels().filter((c) => p.uses.includes(str(c.name)) || (!!str(c.plugin ?? c.kind) && str(c.plugin ?? c.kind) === str(p.row.id))),
    }));
    const placed = new Set(plugins.flatMap((g) => g.channels.map((c) => str(c.name))));
    return { plugins, other: channels().filter((c) => !placed.has(str(c.name))) };
  });
  const [attaching, setAttaching] = createSignal(false);
  // A channel's own page (`chn:<name>` on the Assistant tab), opened from its row.
  const focus = detailOn("Assistant");
  const mine = () => (focus()?.startsWith("chn:") ? focus()!.slice(4) : null);
  const of = (n: string) => channels().find((c) => str(c.name) === n);
  closeWhenGone(mine, loaded, (n) => !!of(n));
  return (
    <Show
      when={mine() && of(mine()!) ? mine() : undefined}
      keyed
      fallback={
        <div class="stk s10g plc asg">
          <section class="sec pls" aria-labelledby="ch-h">
            <div class="plh">
              <h2 id="ch-h">{t("settingsInline.channels.channels")}</h2>
              <span class="cpa">
                <button type="button" class="btn ton" onClick={() => addChannel(undefined, props.close)}>
                  <Ic i="i-plus" class="ic s" />
                  {t("settings.channels.addChannel2")}
                </button>
                <button type="button" class="btn ton" onClick={() => setAttaching(true)}>
                  <Ic i="i-plug" class="ic s" />
                  {t("settings.sandboxes.attachPlugin")}
                </button>
                <BuildWithAgent label={t("settings.sandboxes.createPluginAgent")} class="btn ton" brief={newChannelPlugin} close={props.close} />
              </span>
            </div>
            <Show when={groups().plugins.length || groups().other.length} fallback={<p class="q nil">{t("settings.channels.noChannelsYet")}</p>}>
              <For each={groups().plugins} keyed={(g) => g.id}>
                {(g) => (
                  <PluginGroup
                    plugin={g().plugin.row}
                    via={g().plugin.via}
                    waits={g().plugin.waits}
                    bundled={g().plugin.bundled}
                    channels={g().channels}
                    onAdd={() => addChannel(g().id, props.close)}
                    catalog={catalog()}
                    item={(c) => <ChannelRow channel={c} line={lineOf(str(c.name))} plugin={pluginName(c)} />}
                  />
                )}
              </For>
              <Show when={groups().other.length}>
                <div class="tl k-pl chg">
                  <div class="chh">
                    <h3 id="ch-o">{t("settings.nodeStorageModel.other")}</h3>
                  </div>
                  <ul class="num" aria-labelledby="ch-o">
                    <For each={groups().other} keyed={(c) => str(c.name)}>
                      {(c) => <ChannelRow channel={c()} line={lineOf(str(c().name))} plugin={pluginName(c())} />}
                    </For>
                  </ul>
                </div>
              </Show>
            </Show>
          </section>
          <Drawer open={attaching()} title={t("settings.sandboxes.attachPlugin")} onClose={() => setAttaching(false)}>
            <AttachPlugin kind="channel" done={() => setAttaching(false)} />
          </Drawer>
        </div>
      }
    >
      {(n) => (
        <div class="stk s10g plc asg">
          <Show when={of(n)}>
            {(c) => <ChannelPage channel={c()} line={lineOf(str(c().name))} check={healthOf(str(c().name))} place={placeName(c().place)} plugin={pluginOf(c())} catalog={catalogOfChannel(c())} all={catalog()} />}
          </Show>
        </div>
      )}
    </Show>
  );
}

/** A chip that opens a short list: one of a fixed set (a place, a format). */
function Choose(props: { label: string; value: string; options: Array<{ value: string; name: string }>; onChange: (v: string) => void }): JSX.Element {
  const name = () => props.options.find((o) => o.value === props.value)?.name ?? props.label;
  return (
    <Menu onAction={(v: string) => props.onChange(v)}>
      <MenuTrigger class="chip" aria-label={labelled(props.label, name())}>
        {name()}
        <Ic i="i-down" class="ic s" />
      </MenuTrigger>
      <MenuContent class="pop upop" side="bottom" align="start" sideOffset={4} collisionPadding={8}>
        <For each={props.options}>
          {(o) => (
            <MenuItem class="mi" value={o.value}>
              {o.name}
            </MenuItem>
          )}
        </For>
      </MenuContent>
    </Menu>
  );
}
