// The channel setup wizard's model, with nothing of a page in it: the catalog as typed entries grouped into services,
// and the steps walked as one state, choose, connect, hello and done. Each event gives the next state and the
// commands it needs sent; the screen sends them and feeds back what the hub answered. A pasted key never enters the
// state: the commands that carry one are built from the form's values at the moment they are sent (`checkCommand`,
// `saveCommand`), and nothing here keeps them. Where a half-made channel stopped is worked out from its rows, never
// stored (`resume`).

import type { Row as SyncRow } from "@pill/sync";
import { defaultChannelName } from "../../settings/channelPlugins";
import { shownCopy, shownLine, shownName } from "../../settings/shownText";
import { CHANGE_NAME, connectedResult, firstLine, fullName, helloResult, keysOf, offered, pairedState, pickable, stepHeading, stepLabel } from "./setupWords";
import type { AccountLine, AuthField, Checked, Entry, FoldedPlugin, Paired, PairingMode, PairingShow, SettingField, StepId } from "./setupWords";
import { t } from "../../i18n/t";
import "../../i18n/catalogs/en/assistant";

type Row = Record<string, unknown>;
const str = (v: unknown) => (typeof v === "string" ? v : "");
const list = (v: unknown): Row[] => (Array.isArray(v) ? (v.filter((x) => x && typeof x === "object") as Row[]) : []);

// ------------------------------------------------------------------ the catalog

const MODES: readonly PairingMode[] = ["link_or_code", "code", "qr", "first_message", "none"];

function authOf(f: Row): AuthField {
  return { name: str(f.name), kind: str(f.kind), label: shownLine(str(f.label)) || str(f.name), required: f.required !== false, hint: shownLine(str(f.hint)) || null, placeholder: shownLine(str(f.placeholder)) || null, pattern: str(f.pattern) || null };
}

function settingOf(f: Row): SettingField {
  const options = list(f.options)
    .map((o) => ({ value: str(o.value), label: shownLine(str(o.label)) || shownLine(str(o.value)) }))
    .filter((o) => o.value);
  return {
    name: str(f.name),
    label: shownLine(str(f.label)) || str(f.name),
    kind: str(f.kind) || "text",
    required: f.required === true,
    default: f.default == null ? null : String(f.default),
    options: options.length ? options : null,
    hint: shownLine(str(f.hint)) || null,
    placeholder: shownLine(str(f.placeholder)) || null,
    pattern: str(f.pattern) || null,
  };
}

/**
 * One `channels.catalog` entry, typed. A missing key and `null` read the same; an older hub's `null` pairing is `none`.
 * The plugin's own words are written out as the hub does (`shownText`): an older one serves them as its manifest has them.
 */
export function entryOf(p: Row): Entry {
  const pairing = (p.pairing && typeof p.pairing === "object" ? p.pairing : null) as Row | null;
  const mode = MODES.includes(str(pairing?.mode) as PairingMode) ? (str(pairing?.mode) as PairingMode) : "none";
  return {
    id: str(p.id),
    name: shownName(str(p.name)) || t("assistant.set.aChannel"),
    via: shownName(str(p.via)) || null,
    summary: shownLine(str(p.summary)) || null,
    icon_svg: str(p.icon_svg) || null,
    auth: list(p.auth).map(authOf).filter((f) => f.name),
    settings: list(p.settings).map(settingOf).filter((f) => f.name),
    setup_steps: list(p.setup_steps).map((s) => ({ text: shownLine(str(s.text)), copy: shownCopy(str(s.copy)) || null, url: str(s.url) || null })).filter((s) => s.text),
    tips: list(p.tips).map((t) => ({ title: shownLine(str(t.title)), text: shownLine(str(t.text)), copy: shownCopy(str(t.copy)) || null })).filter((t) => t.title || t.text),
    audience: str(p.audience) || "contacts",
    line_setting: str(p.line_setting) || null,
    pairing: {
      mode,
      // Required exactly for the three modes that show something to claim.
      required: pairing ? pairing.required === true : false,
      ttl_ms: typeof pairing?.ttl_ms === "number" ? pairing.ttl_ms : null,
      hint: shownLine(str(pairing?.hint)) || null,
    },
    setting_up_channels: (Array.isArray(p.setting_up_channels) ? p.setting_up_channels : []).map(str).filter(Boolean),
    // A plugin is the hub's own unless the catalog says it is not: only one attached by hand is ever offered for removal.
    built_in: p.built_in !== false,
    version: shownName(str(p.version)),
    channels: (Array.isArray(p.channels) ? p.channels : []).map(str).filter(Boolean),
    // An older hub says nothing of them: none.
    folded_plugins: list(p.folded_plugins)
      .map((f) => ({ id: str(f.id), name: shownName(str(f.name)) || shownName(str(f.id)), version: shownName(str(f.version)), channels: strs(f.channels).filter(Boolean) }))
      .filter((f) => f.id),
  };
}

/** A plugin attached by hand folded into an entry, with the entry it is folded into. */
export interface Folded {
  plugin: FoldedPlugin;
  host: Entry;
  /** Dropped beside these named providers (`offered`), not folded by the hub: they, not a newer copy, replace it. */
  beside?: Entry[];
}

/**
 * The plugins attached by hand that no channel runs on and step 1 does not offer, each once: step 1 lists them to be
 * removed. First the hub's folded plugins, in the catalog's order; then each entry `offered` drops as a bare fallback
 * beside named providers (read as step 1 reads it, `s` kept), which the hub folds only into a provider Pill ships: beside
 * providers all attached by hand it is its own entry, offered nowhere, and without this row it could not be removed.
 */
export function removableFolded(entries: readonly Entry[], s?: Pick<SetupState, "saved" | "entry"> | null): Folded[] {
  const out: Folded[] = [];
  const seen = new Set<string>();
  for (const host of entries)
    for (const plugin of host.folded_plugins ?? []) {
      if (plugin.channels.length || seen.has(plugin.id)) continue;
      seen.add(plugin.id);
      out.push({ plugin, host });
    }
  const services = offeredServices(entries, s);
  const shown = new Set(services.flatMap((x) => x.entries.map((e) => e.id)));
  for (const e of entries) {
    if (shown.has(e.id) || e.built_in || e.channels.length || seen.has(e.id)) continue;
    const beside = services.find((x) => x.name.toLowerCase() === e.name.toLowerCase())?.entries.filter((x) => x.via?.trim()) ?? [];
    if (!beside.length) continue;
    seen.add(e.id);
    out.push({ plugin: { id: e.id, name: e.name, version: e.version, channels: [] }, host: beside[0]!, beside });
  }
  return out;
}

/**
 * What one attach added, from the catalog before and after it: one new entry, or no new entry and one plugin newly
 * folded into an entry (a duplicate of a built-in or newer one). Anything else (two at once, one folded beside a new
 * entry) is not surely the one attached: neither.
 */
export function freshAttached(before: readonly Entry[], after: readonly Entry[]): { entry: Entry | null; folded: Folded | null } {
  const known = new Set<string>();
  for (const e of before) {
    known.add(e.id);
    for (const f of e.folded_plugins ?? []) known.add(f.id);
  }
  const entries = after.filter((e) => !known.has(e.id));
  const folded: Folded[] = [];
  for (const host of after) for (const plugin of host.folded_plugins ?? []) if (!known.has(plugin.id) && !folded.some((f) => f.plugin.id === plugin.id)) folded.push({ plugin, host });
  if (entries.length === 1 && !folded.length) return { entry: entries[0]!, folded: null };
  if (!entries.length && folded.length === 1) return { entry: null, folded: folded[0]! };
  return { entry: null, folded: null };
}

/** The catalog's entries, in the hub's order (the client never sorts them). */
export function entriesOf(answer: unknown): Entry[] {
  const a = (answer && typeof answer === "object" ? answer : {}) as Row;
  return list(a.plugins ?? a.catalog).map(entryOf).filter((e) => e.id);
}

/** A service: the entries that share a name, one a provider. Several providers make one row with one panel. */
export interface Service {
  name: string;
  entries: Entry[];
}

/** The entries grouped by service name, in the order the hub gave the first of each. */
export function servicesOf(entries: readonly Entry[]): Service[] {
  const out: Service[] = [];
  for (const e of entries) {
    const at = out.find((s) => s.name.toLowerCase() === e.name.toLowerCase());
    if (at) at.entries.push(e);
    else out.push({ name: e.name, entries: [e] });
  }
  return out;
}

/**
 * The services step 1 shows and the wizard counts, one reading for both (`offered`): a bare fallback beside named
 * providers is no choice, unless the channel is on it (`saved`) or this setup picked it (`entry`).
 */
export const offeredServices = (entries: readonly Entry[], s?: Pick<SetupState, "saved" | "entry"> | null): Service[] => offered(servicesOf(entries), s ? [s.saved, s.entry] : []);

const serviceOf = (entries: readonly Entry[], e: Entry | undefined, s?: Pick<SetupState, "saved" | "entry"> | null) => (e ? offeredServices(entries, s).find((x) => x.name.toLowerCase() === e.name.toLowerCase()) : undefined);

// ------------------------------------------------------------------ the state

/** Step 3 as it stands. `stopped.state`: a pairing state, or `rejected` and `no_answer` for the client's own. */
export type Hello =
  | { kind: "idle" }
  | { kind: "starting" }
  | { kind: "waiting"; show: PairingShow | null; at: number }
  | { kind: "stopped"; state: "expired" | "voided" | "cancelled" | "failed" | "rejected" | "no_answer"; reason: string }
  | { kind: "paired"; label: string; address: string }
  | { kind: "skipped" }
  | { kind: "nothing" };

/** Where step 2 stood on a plugin, kept while the channel moves to another provider. */
export interface Back {
  passed: boolean;
  result: string;
  account: string;
  lines: AccountLine[];
  line: string | null;
}

/** A question that asks before it acts (ruling 19), and leaving with keys typed and not checked. */
export type Confirm = { kind: "cancel" } | { kind: "switch"; to: string } | { kind: "leave" };

export interface SetupState {
  /** The open step; `done` is the end, where nothing folds back open. */
  open: StepId | "done";
  /** Step 1's provider panel, open on this service. */
  service: string | null;
  /** The entry picked, by plugin id. */
  entry: string | null;
  /** The channel's name once it exists (`channel.add` applied, or a half-made one opened again). */
  channel: string | null;
  /** The plugin the channel runs on now. */
  saved: string | null;
  /** While the channel moves to another provider of its service: the plugin it moves from. */
  moving: string | null;
  /** Where step 2 stood on the plugin moved from, for "Keep" to go back to: its result, account and lines too. */
  back: Back | null;
  /**
   * Step 2 inside: the keys, a check out, the line picker, or a save out. While `saving` nothing sends another save:
   * a second press, or a second answer, is dropped until `saved` or `save_refused`.
   */
  phase: "keys" | "asking" | "line" | "saving";
  /** The number of the latest check sent (`check_sent`); an answer for any other is dropped. */
  check: number;
  /** The check that got no answer in time (`check_lost`): its late answer is still taken, until the form changes. */
  lost: number;
  /** Where a save that is refused goes back to. */
  savingFrom: "keys" | "line";
  /** The keys were accepted and the channel saved with them. */
  passed: boolean;
  /** Step 2 opened again with "Change" after it passed: "Keep it as it is" goes back. */
  changing: boolean;
  /** Step 2's folded result. */
  result: string;
  /** The account the last check that passed named, for the folded result once a line is picked. */
  account: string;
  /** The account's lines from the last check that passed, and the line picked. */
  lines: AccountLine[];
  line: string | null;
  /** Something was typed in step 2 since it was last saved: leaving asks first. */
  typed: boolean;
  hello: Hello;
  confirm: Confirm | null;
  /** The wizard was left: the screen goes to the channel list. */
  left: boolean;
}

/** What the screen does for an event: a command with no key in it, a save built from the form, or leaving. */
export type Effect = { send: string; args: Row } | { save: "add" | "update" | "move" } | { go: "lines" };

export interface Step {
  state: SetupState;
  effects: Effect[];
}

/** Where the wizard leaves to. */
export const LINES_ADDRESS = "#/assistant/lines";

const BLANK: SetupState = {
  open: "choose",
  service: null,
  entry: null,
  channel: null,
  saved: null,
  moving: null,
  back: null,
  phase: "keys",
  check: 0,
  lost: 0,
  savingFrom: "keys",
  passed: false,
  changing: false,
  result: "",
  account: "",
  lines: [],
  line: null,
  typed: false,
  hello: { kind: "idle" },
  confirm: null,
  left: false,
};

/** The wizard as an address opens it: `add` (step 1), `add-imessage` (the providers), `add-telegram`, `add-whatsapp` (step 2). */
export function start(address: string, entries: readonly Entry[]): SetupState {
  const at = address.replace(/^#?\/?assistant\/lines\//, "").replace(/^add-?/, "");
  if (!at) return { ...BLANK };
  const service = offeredServices(entries).find((s) => s.name.toLowerCase() === at.toLowerCase());
  if (!service) return { ...BLANK };
  if (service.entries.length > 1) return { ...BLANK, service: service.name };
  return { ...BLANK, open: "connect", entry: service.entries[0]!.id };
}

/**
 * A half-made channel opened again (`setting_up`): it runs on `plugin`. Its Health row decides where it stops: good,
 * or none, opens step 3 and starts the hello again; a trouble opens step 2, where the screen checks it with the
 * channel named (`channel.check { plugin, channel, settings, secrets: [] }`) to learn the fields.
 */
export function resume(entries: readonly Entry[], channel: { name: string; plugin: string }, health?: { state?: string | null } | null): Step {
  const e = entries.find((x) => x.id === channel.plugin);
  const state: SetupState = { ...BLANK, entry: channel.plugin, channel: channel.name, saved: channel.plugin, passed: true, result: t("assistant.connected") };
  const good = !health?.state || health.state === "good";
  if (!good || !e) return { state: { ...state, open: "connect", passed: false, result: "" }, effects: [] };
  return enterHello(state, e);
}

const entryIn = (entries: readonly Entry[], id: string | null) => (id ? entries.find((e) => e.id === id) : undefined);
const pairs = (mode: PairingMode) => mode === "link_or_code" || mode === "code" || mode === "qr";
const outstanding = (h: Hello) => h.kind === "starting" || h.kind === "waiting";

/** A pairing still out is cancelled first: before a new show, a change, a skip, a switch or a removal. */
function cancelPairing(s: SetupState, e: Entry | undefined): Effect[] {
  return s.channel && e && pairs(e.pairing.mode) && outstanding(s.hello) ? [{ send: "channel.pair_cancel", args: { channel: s.channel } }] : [];
}

/** Ends the setup: the channel is no longer `setting_up`, and Done opens. */
function finish(s: SetupState, hello: Hello): Step {
  return { state: { ...s, open: "done", hello }, effects: s.channel ? [{ send: "channel.update", args: { channel: s.channel, setting_up: false } }] : [] };
}

/** Step 3 opens: a pairing starts where the plugin pairs; `first_message` waits with no command; `none` ends at once. */
function enterHello(s: SetupState, e: Entry): Step {
  const at = { ...s, open: "hello" as const, phase: "keys" as const, changing: false, confirm: null };
  if (e.pairing.mode === "none") return finish(at, { kind: "nothing" });
  if (e.pairing.mode === "first_message") return { state: { ...at, hello: { kind: "waiting", show: null, at: 0 } }, effects: [] };
  return { state: { ...at, hello: { kind: "starting" } }, effects: [...cancelPairing(s, e), { send: "channel.pair_start", args: { channel: s.channel } }] };
}

/** The events the screen feeds the model. `now`: the clock, where a time is kept. */
export type SetupEvent =
  | { t: "open_service"; name: string }
  | { t: "other_channels" }
  | { t: "pick"; entry: string }
  | { t: "confirm" }
  | { t: "keep" }
  | { t: "typed" }
  | { t: "check_sent" }
  | { t: "checked"; n: number; answer: Checked; typed?: string | null }
  | { t: "check_lost"; n: number }
  | { t: "pick_line"; address: string }
  | { t: "use_line" }
  | { t: "save_without_checking" }
  | { t: "saved"; channel: string }
  | { t: "save_refused" }
  | { t: "pairing"; show: PairingShow; now: number }
  | { t: "paired"; answer: Paired }
  | { t: "pair_refused" }
  | { t: "pair_lost" }
  | { t: "expired" }
  | { t: "new_show" }
  | { t: "skip" }
  | { t: "change"; step: StepId }
  | { t: "keep_as_is" }
  | { t: "cancel_setup" }
  | { t: "leave" }
  | { t: "done" }
  | { t: "add_another" };

/**
 * The next state for an event, and the commands it needs. An event that does not fit the state (a "Change" on Done,
 * an answer for a step that is no longer open) leaves it as it was and sends nothing.
 */
export function next(s: SetupState, ev: SetupEvent, entries: readonly Entry[]): Step {
  const same: Step = { state: s, effects: [] };
  const e = entryIn(entries, s.entry);
  if (s.left) return same;
  switch (ev.t) {
    case "open_service": {
      if (s.open !== "choose") return same;
      const service = offeredServices(entries, s).find((x) => x.name === ev.name);
      if (!service) return same;
      if (service.entries.length === 1) return next(s, { t: "pick", entry: service.entries[0]!.id }, entries);
      return { state: { ...s, service: service.name }, effects: [] };
    }
    case "other_channels":
      return s.open === "choose" ? { state: { ...s, service: null }, effects: [] } : same;
    case "pick": {
      if (s.open !== "choose") return same;
      const to = entryIn(entries, ev.entry);
      if (!to) return same;
      const fresh = { ...s, service: null, open: "connect" as const, phase: "keys" as const, lost: 0, typed: false, changing: false, lines: [], line: null, account: "" };
      // No channel yet: the pick is free.
      if (!s.channel || !s.saved) return { state: { ...fresh, entry: to.id, passed: false, result: "" }, effects: [] };
      // "Keep X": back to where it was; a hello that was stopped by the change starts again.
      if (to.id === s.saved) {
        const was = s.moving ? s.back : snapshot(s);
        const back: SetupState = {
          ...s,
          service: null,
          entry: to.id,
          moving: null,
          back: null,
          typed: false,
          confirm: null,
          lost: 0,
          passed: !!was?.passed,
          result: was?.result ?? "",
          // The lines and the account are the kept provider's again, never the one backed out of.
          account: was?.account ?? "",
          lines: was?.lines ?? [],
          line: was?.line ?? null,
        };
        if (!back.passed) return { state: { ...back, open: "connect", phase: "keys" }, effects: [] };
        return back.hello.kind === "idle" ? enterHello(back, to) : { state: { ...back, open: "hello" }, effects: [] };
      }
      const now = entryIn(entries, s.saved);
      // Another provider of the same service: the channel moves once the new one accepts the keys.
      if (now && now.name.toLowerCase() === to.name.toLowerCase()) return { state: { ...fresh, entry: to.id, moving: s.saved, back: s.moving ? s.back : snapshot(s), passed: false, result: "" }, effects: [...cancelPairing(s, now)] };
      // Another service: asks first, since the channel that was started goes.
      return { state: { ...s, confirm: { kind: "switch", to: to.id } }, effects: [] };
    }
    case "confirm": {
      const c = s.confirm;
      if (!c) return same;
      const now = entryIn(entries, s.saved);
      const remove: Effect[] = s.channel ? [...cancelPairing(s, now), { send: "channel.remove", args: { channel: s.channel } }] : [];
      // The check numbers go on counting, so an answer to a check of the channel that went can never pass for a new one.
      if (c.kind === "switch") return { state: { ...BLANK, open: "connect", entry: c.to, check: s.check }, effects: remove };
      if (c.kind === "cancel") return { state: { ...s, confirm: null, left: true, channel: null }, effects: [...remove, { go: "lines" }] };
      // Leaving with keys typed: nothing typed was ever kept; a channel that was made stays.
      return { state: { ...s, confirm: null, left: true }, effects: [{ go: "lines" }] };
    }
    case "keep":
      return s.confirm ? { state: { ...s, confirm: null }, effects: [] } : same;
    case "typed":
      // The form changed: a late answer to a lost check no longer says how it stands.
      return s.open === "connect" ? { state: { ...s, typed: true, lost: s.phase === "keys" ? 0 : s.lost }, effects: [] } : same;
    case "check_sent":
      // Numbered: the screen tags the request with `state.check` and feeds the number back with its answer.
      return s.open === "connect" && s.phase === "keys" ? { state: { ...s, phase: "asking", check: s.check + 1, lost: 0 }, effects: [] } : same;
    case "checked": {
      if (s.open !== "connect" || !e || ev.n !== s.check) return same;
      // The latest check's answer, while it is out, or late after it was given up on (8.2: a late answer is still
      // taken). An answer to an earlier check, or one more while a save is out, is dropped.
      const late = s.phase === "keys" && s.lost === ev.n;
      if (s.phase !== "asking" && !late) return same;
      const a = ev.answer;
      // `ok` and `error_kind` decide; `state` never does.
      if (!(a.ok === true && !a.error_kind)) return { state: { ...s, phase: "keys", lost: 0 }, effects: [] };
      const lines = a.lines ?? [];
      const result = connectedResult(a);
      const account = (a.account_label ?? "").trim();
      // The typed line comes first, then the account's own, then the first that can be picked.
      if (e.line_setting && lines.length) return { state: { ...s, phase: "line", lost: 0, lines, line: firstLine(lines, ev.typed ?? null, a.own_address?.address ?? null), result, account }, effects: [] };
      return { state: { ...s, phase: "saving", savingFrom: "keys", lost: 0, result, account, lines: [], line: null }, effects: [{ save: saveKind(s) }] };
    }
    case "check_lost":
      return s.open === "connect" && s.phase === "asking" && ev.n === s.check ? { state: { ...s, phase: "keys", lost: ev.n }, effects: [] } : same;
    case "pick_line":
      return s.phase === "line" && s.lines.some((l) => l.address === ev.address && pickable(l)) ? { state: { ...s, line: ev.address }, effects: [] } : same;
    case "use_line": {
      if (s.phase !== "line" || !s.line) return same;
      const line = s.lines.find((l) => l.address === s.line) ?? null;
      if (!line || !pickable(line)) return same;
      return { state: { ...s, phase: "saving", savingFrom: "line", result: connectedResult({ ok: true, account_label: s.account }, line) }, effects: [{ save: saveKind(s) }] };
    }
    case "save_without_checking":
      return s.open === "connect" && s.phase === "keys" ? { state: { ...s, phase: "saving", savingFrom: "keys", lost: 0, result: t("assistant.set.savedUnchecked") }, effects: [{ save: saveKind(s) }] } : same;
    case "saved": {
      if (s.open !== "connect" || s.phase !== "saving" || !e) return same;
      const saved: SetupState = { ...s, channel: ev.channel, saved: e.id, moving: null, back: null, passed: true, typed: false, phase: "keys" };
      return enterHello(saved, e);
    }
    case "save_refused":
      return s.open === "connect" && s.phase === "saving" ? { state: { ...s, phase: s.savingFrom }, effects: [] } : same;
    case "pairing":
      return s.open === "hello" && s.hello.kind === "starting" ? { state: { ...s, hello: { kind: "waiting", show: ev.show, at: ev.now } }, effects: [{ send: "channel.pair_finish", args: { channel: s.channel } }] } : same;
    case "paired": {
      if (s.open !== "hello" || s.hello.kind !== "waiting") return same;
      const a = ev.answer;
      const state = pairedState(a);
      if (state === "paired") return finish(s, { kind: "paired", label: (a.label ?? "").trim(), address: (a.member_address?.address ?? "").trim() });
      // Each finish is held about 20 seconds and answers `waiting`: ask again.
      if (state === "waiting") return { state: s, effects: [{ send: "channel.pair_finish", args: { channel: s.channel } }] };
      const stopped = state === "expired" || state === "voided" || state === "cancelled" ? state : "failed";
      return { state: { ...s, hello: { kind: "stopped", state: stopped, reason: (a.reason ?? "").trim() } }, effects: [] };
    }
    case "pair_refused":
      return s.open === "hello" && outstanding(s.hello) ? { state: { ...s, hello: { kind: "stopped", state: "rejected", reason: "" } }, effects: [] } : same;
    case "pair_lost":
      return s.open === "hello" && s.hello.kind === "starting" ? { state: { ...s, hello: { kind: "stopped", state: "no_answer", reason: "" } }, effects: [] } : same;
    case "expired":
      return s.open === "hello" && s.hello.kind === "waiting" && s.hello.show ? { state: { ...s, hello: { kind: "stopped", state: "expired", reason: "" } }, effects: [] } : same;
    case "new_show":
      return s.open === "hello" && e && pairs(e.pairing.mode) ? enterHello(s, e) : same;
    case "skip": {
      if (s.open !== "hello" || !e || e.pairing.required) return same;
      const ended = finish(s, { kind: "skipped" });
      return { state: ended.state, effects: [...cancelPairing(s, e), ...ended.effects] };
    }
    case "change": {
      // Every choice can be changed until Done, and none after. Nor while a save is out: its answer would find the
      // wizard moved on and be dropped, and the channel the hub made with it lost (made again by the next Connect).
      if (s.open === "done" || s.confirm || s.phase === "saving") return same;
      if (ev.step === "choose") {
        const service = serviceOf(entries, e, s);
        return { state: { ...s, open: "choose", service: service && service.entries.length > 1 ? service.name : null, hello: outstanding(s.hello) ? { kind: "idle" } : s.hello }, effects: cancelPairing(s, e) };
      }
      if (ev.step === "connect") {
        if (!s.entry) return same;
        return { state: { ...s, open: "connect", phase: "keys", lost: 0, changing: s.passed, typed: false, hello: outstanding(s.hello) ? { kind: "idle" } : s.hello }, effects: cancelPairing(s, e) };
      }
      // "Say hello again".
      return s.passed && e ? enterHello(s, e) : same;
    }
    case "keep_as_is":
      // Not while a save is out: its answer would find step 3 open and be dropped, the keys it saved never said.
      return s.open === "connect" && s.changing && s.phase !== "saving" && e ? enterHello({ ...s, typed: false }, e) : same;
    case "cancel_setup":
      if (s.channel) return { state: { ...s, confirm: { kind: "cancel" } }, effects: [] };
      return next(s, { t: "leave" }, entries);
    case "leave":
      // Keys typed and not saved are lost on leaving: ask once. A channel that was made stays, to finish later.
      if (s.typed && s.open === "connect") return { state: { ...s, confirm: { kind: "leave" } }, effects: [] };
      return { state: { ...s, left: true }, effects: [{ go: "lines" }] };
    case "done":
      return s.open === "done" ? { state: { ...s, left: true }, effects: [{ go: "lines" }] } : same;
    case "add_another":
      return s.open === "done" ? { state: { ...BLANK, check: s.check }, effects: [] } : same;
  }
  return same;
}

/** Where step 2 stands now, kept for "Keep" while the channel moves to another provider. */
const snapshot = (s: SetupState): Back => ({ passed: s.passed, result: s.result, account: s.account, lines: s.lines, line: s.line });

/** How the passed keys are saved: a new channel, the same plugin's keys changed, or a move to another provider. */
function saveKind(s: SetupState): "add" | "update" | "move" {
  if (!s.channel) return "add";
  return s.moving || (s.saved && s.saved !== s.entry) ? "move" : "update";
}

// ------------------------------------------------------------------ the steps as drawn

export interface StepView {
  id: StepId;
  state: "open" | "done" | "not_started";
  heading: string;
  /** The folded line: what was chosen, connected or said. */
  result: string;
  /** The name a screen reader reads for the step. */
  label: string;
  /** "Change" shows on a folded step until Done, and not while a save is out. */
  change: boolean;
  changeName: string;
}

/** The three steps as they stand: each open, folded with its result, or not started. */
export function stepsOf(s: SetupState, entries: readonly Entry[]): StepView[] {
  const e = entryIn(entries, s.entry);
  const order: StepId[] = ["choose", "connect", "hello"];
  const openAt = s.open === "done" ? 3 : order.indexOf(s.open);
  const reached = (i: number) => (i === 0 ? !!e : i === 1 ? s.passed : s.open === "done");
  const results: Record<StepId, string> = {
    choose: e ? fullName(e) : "",
    connect: s.result,
    hello: s.hello.kind === "paired" ? helloResult({ kind: "paired", label: s.hello.label, address: s.hello.address }) : s.hello.kind === "skipped" ? helloResult({ kind: "skipped" }) : s.hello.kind === "nothing" ? helloResult({ kind: "nothing" }) : "",
  };
  return order.map((id, i) => {
    const heading = stepHeading(id, id === "connect" ? e : null);
    const state = i === openAt ? "open" : i < openAt || reached(i) ? "done" : "not_started";
    return { id, state, heading, result: state === "done" ? results[id] : "", label: stepLabel(id, state, heading, results[id]), change: state === "done" && s.open !== "done" && s.phase !== "saving", changeName: CHANGE_NAME[id] };
  });
}

// ------------------------------------------------------------------ the commands that carry what was typed

type Values = Readonly<Record<string, string>>;

/** Every setting as typed, by name; a blank one is left out. The stored settings are never merged in. */
function settingsOf(e: Entry, values: Values): Record<string, string> {
  const out: Record<string, string> = {};
  for (const f of e.settings) {
    const v = (values[f.name] ?? "").trim();
    if (v) out[f.name] = v;
  }
  return out;
}

/** The pasted keys, by the names the entry's `auth` has: a blank one is left out, which reads the same as blank. */
function secretsOf(e: Entry, values: Values): Array<{ name: string; value: string }> {
  return keysOf(e)
    .map((f) => ({ name: f.name, value: (values[f.name] ?? "").trim() }))
    .filter((k) => k.value);
}

/**
 * `channel.check`, sent by Connect: the entry's plugin, the channel being changed when there is one (a key left blank
 * is then its kept one), every setting as typed, and the keys as pasted.
 */
export function checkCommand(s: SetupState, e: Entry, values: Values): { name: "channel.check"; args: Row } {
  return { name: "channel.check", args: { plugin: e.id, ...(s.channel ? { channel: s.channel } : {}), settings: settingsOf(e, values), secrets: secretsOf(e, values) } };
}

/** The check a half-made channel is opened again with: its stored settings, no keys, to learn `missing` and `invalid`. */
export function resumeCheck(channel: { name: string; plugin: string }, settings: Readonly<Record<string, unknown>>): { name: "channel.check"; args: Row } {
  const plain: Record<string, string> = {};
  for (const [k, v] of Object.entries(settings)) if (typeof v === "string" && v.trim()) plain[k] = v;
  return { name: "channel.check", args: { plugin: channel.plugin, channel: channel.name, settings: plain, secrets: [] } };
}

/**
 * The save a passed check (or "Save without checking") asks for. A new channel: `channel.add` with the service's name
 * (and its provider when the service has a second channel), `assistant: true` and `setting_up: true`. Changing the
 * keys: `channel.update` naming every key the channel keeps, a kept one by its name alone. Moving provider:
 * `channel.update` with the new `plugin` and its full settings and keys. The picked line fills the line setting and
 * the channel's own address.
 */
export function saveCommand(s: SetupState, e: Entry, values: Values, channels: readonly Row[] = []): { name: "channel.add" | "channel.update"; args: Row } {
  const settings = settingsOf(e, values);
  const own = s.line && e.line_setting ? { kind: s.lines.find((l) => l.address === s.line)?.kind || "phone", address: s.line } : null;
  if (own && e.line_setting) settings[e.line_setting] = own.address;
  const kind = saveKind(s);
  if (kind === "add") {
    const name = defaultChannelName({ name: e.name, via: e.via ?? "" }, channels as unknown as SyncRow[]);
    return { name: "channel.add", args: { name, plugin: e.id, settings, secrets: secretsOf(e, values), assistant: true, ...(own ? { own_address: own } : {}), setting_up: true } };
  }
  if (kind === "move") return { name: "channel.update", args: { channel: s.channel, plugin: e.id, settings, secrets: secretsOf(e, values), ...(own ? { own_address: own } : {}) } };
  // The same plugin: a sent `secrets` names every key the channel keeps; one left blank keeps its value by its name.
  const secrets = keysOf(e).map((f) => {
    const value = (values[f.name] ?? "").trim();
    return value ? { name: f.name, value } : { name: f.name };
  });
  return { name: "channel.update", args: { channel: s.channel, settings, secrets, ...(own ? { own_address: own } : {}) } };
}

/** The rule for new senders picked on Done: `assistant.line.update` for the channel's line. */
export function ruleCommand(channel: string, unknown: "notify_owner_line" | "hold_silent" | "ignore"): { name: "assistant.line.update"; args: Row } {
  return { name: "assistant.line.update", args: { line: channel, unknown } };
}

// ------------------------------------------------------------------ the page around the model (W2 to W8)

/** How the Assistant opens the wizard: a fresh add (with a service named by the address), a plugin's own, or a half-made channel. */
export type SetupStart = { kind: "add"; service?: string } | { kind: "resume"; channel: string } | { kind: "plugin"; plugin: string };

/**
 * The state a fresh add or a plugin's page opens on. `add` reads the address grammar (`add`, `add-imessage`,
 * `add-telegram`); a plugin opens step 2 at that entry, or the providers of its service when it is not in the catalog.
 * A half-made channel is `resume`'s, which needs its rows.
 */
export function openAt(at: Exclude<SetupStart, { kind: "resume" }>, entries: readonly Entry[]): SetupState {
  if (at.kind === "add") return start(at.service ? `add-${at.service}` : "add", entries);
  const e = entries.find((x) => x.id === at.plugin);
  if (!e) return start("add", entries);
  return { ...start("add", entries), open: "connect", entry: e.id };
}

/** The phone's Back, as an event: one step back inside the wizard, and out of it from the first screen and Done. */
export function phoneBack(s: SetupState): SetupEvent {
  if (s.open === "done") return { t: "done" };
  if (s.open === "choose") return s.service ? { t: "other_channels" } : { t: "leave" };
  if (s.open === "connect") return s.phase === "line" ? { t: "change", step: "connect" } : { t: "change", step: "choose" };
  return { t: "change", step: "connect" };
}

/** Whether the phone's bar shows Close: only where Back is a step back inside the wizard and not the way out. */
export const phoneClose = (s: SetupState): boolean => s.open !== "done" && !(s.open === "choose" && !s.service);

/**
 * Whether step 2 offers "Remove plugin": a plugin attached by hand that no channel runs on, while its keys are asked
 * for and before any channel is made or changed (P1-1). One that ships with Pill, or that a channel uses, stays.
 */
export const pluginRemovable = (s: SetupState, e: Pick<Entry, "built_in" | "channels"> | undefined): boolean =>
  !!e && !e.built_in && e.channels.length === 0 && !s.channel && !s.changing && s.open === "connect" && s.phase === "keys";

/** The desktop bar's one quiet tool: "Cancel" before the channel exists, "Finish later" once it does; none on Done. */
export const leaveWord = (s: SetupState): string | null => (s.open === "done" ? null : s.channel ? t("assistant.set.finishLater") : t("assistant.w.cancel"));

/** The phone's bar, one screen a step: the step's name (the service while its providers are listed), then Done's own. */
export function phoneTitle(s: SetupState, entries: readonly Entry[], channel: string): string {
  const e = entryIn(entries, s.entry);
  if (s.open === "done") return t("assistant.set.isConnected", { channel: channel || e?.name || t("assistant.set.theChannel") });
  if (s.open === "choose") return s.service ?? stepHeading("choose");
  return stepHeading(s.open, s.open === "connect" ? e : null);
}

/** The phone's second line in the bar: "Step 2 of 3"; none on Done. */
export const phoneStep = (s: SetupState): string => (s.open === "done" ? "" : t("assistant.set.stepOf", { n: s.open === "choose" ? 1 : s.open === "connect" ? 2 : 3 }));

/** The least time between two `channel.pair_finish` sent for one pairing: a hub that answers at once is never asked in a tight loop. */
export const PAIR_GAP_MS = 2_000;

/** The keys the hub already keeps for a channel on this entry, which may stay empty: every key, less those `missing` names. */
export function keptKeys(s: SetupState, e: Entry | undefined, missing: readonly string[] = []): Set<string> {
  if (!e || !s.channel || s.saved !== e.id || s.moving) return new Set();
  return new Set(keysOf(e).map((k) => k.name).filter((n) => !missing.includes(n)));
}

// ------------------------------------------------------------------ a catalog icon, made safe

const SVG_TAGS = new Set(["svg", "g", "path", "circle", "ellipse", "rect", "line", "polyline", "polygon", "title", "desc"]);
const SVG_ATTRS = new Set([
  "xmlns",
  "viewbox",
  "width",
  "height",
  "d",
  "cx",
  "cy",
  "r",
  "rx",
  "ry",
  "x",
  "y",
  "x1",
  "y1",
  "x2",
  "y2",
  "points",
  "fill",
  "fill-rule",
  "fill-opacity",
  "clip-rule",
  "stroke",
  "stroke-width",
  "stroke-linecap",
  "stroke-linejoin",
  "stroke-opacity",
  "opacity",
  "transform",
]);

/**
 * A package's own icon (`icon_svg`, which the hub does not sanitise) as plain shapes only: the elements of a drawing
 * and their geometry and paint, and nothing else. No script, no handler, no link, no style, no reference out of the
 * file. Anything the client cannot vouch for (another element, an entity, a value that points somewhere) gives null,
 * and the app's own icon stands in. The result is only ever a mask image (`iconMask`), never put into the page.
 */
export function safeIcon(svg: string | null | undefined): string | null {
  const src = (svg ?? "").replace(/<\?xml[^>]*\?>/g, "").replace(/<!--[\s\S]*?-->/g, "").trim();
  if (!src || src.length > 8192 || !/^<svg[\s>]/i.test(src) || /<!|&|\bjavascript:|\burl\s*\(/i.test(src)) return null;
  const tag = /<(\/?)([a-zA-Z][\w:-]*)((?:\s+[^\s=>/]+\s*=\s*(?:"[^"<>]*"|'[^'<>]*'))*)\s*(\/?)>/g;
  let out = "";
  let at = 0;
  let depth = 0;
  for (let m = tag.exec(src); m; m = tag.exec(src)) {
    // Between tags: only white space, or the words of a title.
    const between = src.slice(at, m.index);
    if (/[<>]/.test(between)) return null;
    out += between.replace(/[^\w\s.,'-]/g, "");
    at = tag.lastIndex;
    const [, close, name, attrs, self] = m;
    const el = name!.toLowerCase();
    if (!SVG_TAGS.has(el)) return null;
    if (close) {
      depth--;
      out += `</${el}>`;
      continue;
    }
    let kept = "";
    for (const a of attrs!.matchAll(/([^\s=>/]+)\s*=\s*("([^"]*)"|'([^']*)')/g)) {
      const key = a[1]!.toLowerCase();
      const value = a[3] ?? a[4] ?? "";
      if (!SVG_ATTRS.has(key)) continue;
      kept += ` ${key === "viewbox" ? "viewBox" : key}="${value.replace(/"/g, "")}"`;
    }
    if (el === "svg" && !/\sxmlns=/.test(kept)) kept += ' xmlns="http://www.w3.org/2000/svg"';
    out += `<${el}${kept}${self ? "/" : ""}>`;
    if (!self) depth++;
  }
  if (src.slice(at).trim() || depth !== 0) return null;
  return out;
}

/** A safe icon as a picture's address. */
export const iconSrc = (safe: string) => `data:image/svg+xml;charset=utf-8,${encodeURIComponent(safe)}`;

/**
 * A safe icon as a CSS mask (`url("data:...")`): the shapes cut the mark's own `currentColor` fill, so the icon takes
 * the theme's ink in Dark and Light alike. A picture (`<img>`) is a document of its own, where `currentColor` is
 * always black. Every double quote, backslash and line break is percent-encoded, so the value never leaves its
 * `url("...")`.
 */
export const iconMask = (safe: string) => `url("${iconSrc(safe)}")`;

// ------------------------------------------------------------------ the hub's answers, typed

const strs = (v: unknown): string[] => (Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : []);
const addressOf = (v: unknown): { kind: string; address: string } | null => {
  const a = (v && typeof v === "object" ? v : null) as Row | null;
  return a && str(a.address) ? { kind: str(a.kind), address: str(a.address) } : null;
};
const num = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);

/** `channel_checked` (an applied command's `output`) as the wizard reads it; null for any other answer. */
export function checkedOf(output: unknown): Checked | null {
  const o = (output && typeof output === "object" ? output : null) as Row | null;
  if (!o || (o.kind !== undefined && o.kind !== "channel_checked") || typeof o.ok !== "boolean") return null;
  const tier = (o.tier && typeof o.tier === "object" ? o.tier : null) as Row | null;
  const conflict = (o.conflict && typeof o.conflict === "object" ? o.conflict : null) as Row | null;
  return {
    ok: o.ok,
    state: str(o.state),
    error_kind: str(o.error_kind) || null,
    reason: str(o.reason) || null,
    detail: str(o.detail) || null,
    missing: strs(o.missing),
    invalid: strs(o.invalid),
    conflict: conflict ? { kind: str(conflict.kind), channel: str(conflict.channel) || null } : null,
    retry_after_ms: num(o.retry_after_ms),
    account_label: str(o.account_label) || null,
    own_address: addressOf(o.own_address),
    tier: tier ? { label: str(tier.label) || null, unavailable: list(tier.unavailable).map((u) => ({ feature: str(u.feature), label: str(u.label) || null, reason: str(u.reason) || null })) } : null,
    lines: list(o.lines)
      .map((l) => ({ address: str(l.address), kind: str(l.kind) || "phone", label: str(l.label) || null, shared: l.shared === true, status: str(l.status) || null, in_use_by: str(l.in_use_by) || null }))
      .filter((l) => l.address),
    // Only an https address is ever opened.
    chat_url: /^https:\/\//i.test(str(o.chat_url)) ? str(o.chat_url) : null,
  };
}

/** `channel_pairing`'s `show`; null when the answer is not one. */
export function showOf(output: unknown): PairingShow | null {
  const o = (output && typeof output === "object" ? output : null) as Row | null;
  const s = (o && (o.kind === undefined || o.kind === "channel_pairing") && o.show && typeof o.show === "object" ? o.show : null) as Row | null;
  if (!s || !str(s.value)) return null;
  return { kind: str(s.kind), value: str(s.value), code: str(s.code) || null, to: str(s.to) || null, expires_at: num(s.expires_at), ttl_ms: num(s.ttl_ms) };
}

/** `channel_paired`; null when the answer is not one. */
export function pairedOf(output: unknown): Paired | null {
  const o = (output && typeof output === "object" ? output : null) as Row | null;
  if (!o || (o.kind !== undefined && o.kind !== "channel_paired") || typeof o.paired !== "boolean") return null;
  return {
    channel: str(o.channel),
    paired: o.paired,
    state: str(o.state) || null,
    member_address: addressOf(o.member_address),
    own_address: addressOf(o.own_address),
    label: str(o.label) || null,
    reason: str(o.reason) || null,
    chat_url: /^https:\/\//i.test(str(o.chat_url)) ? str(o.chat_url) : null,
  };
}

/** An entry's settings at their defaults, as the fields first show them. */
export function defaultsOf(e: Entry | undefined): Record<string, string> {
  const out: Record<string, string> = {};
  for (const f of e?.settings ?? []) if (f.default != null && f.default !== "") out[f.name] = f.default;
  return out;
}

/** A half-made channel's stored settings, as the fields show them again (strings only; never a key). */
export function storedSettings(e: Entry | undefined, settings: unknown): Record<string, string> {
  const s = (settings && typeof settings === "object" ? settings : {}) as Row;
  const out = defaultsOf(e);
  for (const f of e?.settings ?? []) if (typeof s[f.name] === "string" && str(s[f.name]).trim()) out[f.name] = str(s[f.name]);
  return out;
}
