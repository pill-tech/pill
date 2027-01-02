// A machine's live telemetry on its page (Settings → Places → a machine): cards for CPU, Memory, GPU, Disk, Network and
// Battery, each a big tabular figure, a minute of history and three facts, then Memory by type and the apps holding the
// most memory and spending the most power, their helpers folded in (`node.telemetry`, read from the machine's own OS by
// its pill-node and relayed only while this page is open).
//
// Read every 2.5 s only while the page is open, the window shown and the machine online: closed, hidden or offline, it
// asks nothing, and the machine's sampler stops by itself. A part the machine cannot say has no card (no Battery on a
// desktop, no GPU where none is reported); a machine that cannot answer (offline, or from before telemetry) shows
// nothing at all. High load (80% and past) reads in the fault tone with the fault mark and "High", never a dot.

import { For, Show, createEffect, createMemo, createSignal, onCleanup } from "solid-js";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/solid/segmented-control";
import type { JSX } from "@solidjs/web";
import { read } from "../sync";
import { Ic } from "../ui";
import { LEmpty, LSection } from "./DetailParts";
import { phone } from "../kit/frame";
import "../i18n/catalogs/en/settings";
import { t } from "../i18n/t";
import { factComma, nameComma } from "./commas";
import "./machineTelemetry.css";

/** How often the page reads while it is open (ms). */
export const TELEMETRY_POLL_MS = 2500;
/** A share at or past this reads as high load. */
export const HIGH_PCT = 80;
/** Failed reads in a row after which the last sample is no longer shown. */
export const STALE_AFTER = 3;
/** The points a history holds (a minute at the machine's 2 s). */
const SLOTS = 30;

/**
 * How the hub's refusals of `node.telemetry` that no later read changes begin: the reader is not the workspace's owner
 * (`MACHINES_OWNER_ONLY`), it came by the hub's local key while a device is paired (`DEVICE_ONLY`), it is no one who may
 * read a machine, or the machine is none of the workspace's. Any other permission or not-found word is one too.
 */
const REFUSED = /^(?:only the workspace's owner |a device is already paired with this hub|a machine's telemetry is read by a member or a thread|no node\b|forbidden\b|unauthori[sz]ed\b|permission denied\b|not (?:allowed|found|permitted)\b)/i;

/**
 * Whether a failed read was refused for good, not for a moment: asked again, it would only be refused again. A line
 * down, a machine slow to answer or one not sampled yet is for a moment.
 */
export function permanentRefusal(e: unknown): boolean {
  return REFUSED.test(e instanceof Error ? e.message : typeof e === "string" ? e : "");
}

type Segment = { label: string; bytes: number };
type AppMemory = { app_name: string; bytes: number; pct: number; process_count: number };
type AppPower = { app_name: string; cpu_pct: number; energy_score: number; process_count: number };
/** `node.telemetry`'s answer, as `pill_proto::telemetry::MachineTelemetry` says it, with `available` and `why`. */
export type Telemetry = {
  available?: boolean;
  why?: string;
  os?: string;
  cpu?: { usage_pct: number; user_pct?: number; system_pct?: number; cores: number; load_1m?: number; history_pct?: number[] };
  memory?: { used_bytes: number; total_bytes: number; used_pct: number; pressure?: string; breakdown?: Segment[]; history_pct?: number[] };
  gpu?: { name: string; usage_pct: number; memory_used_bytes?: number; memory_total_bytes?: number; history_pct?: number[] };
  disk?: { volume_name: string; used_bytes: number; total_bytes: number; used_pct: number; available_bytes: number };
  network?: { rx_bytes_per_sec: number; tx_bytes_per_sec: number; history_rx?: number[]; history_tx?: number[] };
  battery?: { charge_pct: number; charging: boolean; power_source: string; time_remaining_mins?: number; health_pct?: number };
  memory_by_app?: AppMemory[];
  power_by_app?: AppPower[];
};

const num = (v: unknown): number => (typeof v === "number" && Number.isFinite(v) ? v : 0);
const pct = (v: number) => `${Math.round(num(v))}%`;
/** Bytes as a figure and its unit, 1 GB being 1024 MB (as Files and the OS's own monitors say memory). */
export function byteParts(n: number): [string, string] {
  let v = Math.max(0, num(n));
  const units = ["B", "KB", "MB", "GB", "TB"];
  let u = 0;
  while (v >= 1000 && u < units.length - 1) (v /= 1024), u++;
  return [u === 0 ? String(Math.round(v)) : v < 10 ? v.toFixed(1) : String(Math.round(v)), units[u]!];
}
const bytes = (n: number) => byteParts(n).join(" ");
const rate = (n: number): [string, string] => {
  const [v, u] = byteParts(n);
  return [v, `${u}/s`];
};
/** Minutes as hours and minutes, compact for a card's fact: "1h 12m", "48m". */
export function minutesWords(m: number): string {
  const h = Math.floor(m / 60);
  const r = Math.round(m % 60);
  return h ? (r ? t("settings.machineTelemetry.hoursMinutes", { h, m: r }) : t("settings.machineTelemetry.hours", { h })) : t("settings.machineTelemetry.minutes", { m: r });
}
const PRESSURE: Record<string, "settings.machineTelemetry.normal" | "settings.machineTelemetry.elevated" | "settings.machineTelemetry.critical"> = { normal: "settings.machineTelemetry.normal", warning: "settings.machineTelemetry.elevated", critical: "settings.machineTelemetry.critical" };

type Fact = { k: string; v: string };
/** One card: its name, figure and unit, high or low load, its history (0..1 each) or a meter (0..1), and facts. */
export type Card = { key: string; name: string; value: string; unit: string; flag?: "high" | "low"; spark?: number[]; meter?: number; facts: Fact[] };

/** The cards a machine's telemetry draws, in order: only those it says. */
export function cardsOf(tel: Telemetry): Card[] {
  const out: Card[] = [];
  const hist = (h: number[] | undefined) => (h ?? []).map((p) => Math.min(1, Math.max(0, num(p) / 100)));
  if (tel.cpu) {
    const c = tel.cpu;
    const split = c.user_pct !== undefined && c.system_pct !== undefined;
    const cores = { k: t("settings.machineTelemetry.cores"), v: String(num(c.cores)) };
    const load = c.load_1m !== undefined ? [{ k: t("settings.machineTelemetry.load1Min"), v: num(c.load_1m).toFixed(2) }] : [];
    const facts: Fact[] = split ? [{ k: t("settings.machineTelemetry.user"), v: pct(c.user_pct!) }, { k: t("settings.machineTelemetry.system"), v: pct(c.system_pct!) }, cores] : [...load, cores, { k: t("settings.machineTelemetry.idle"), v: pct(100 - num(c.usage_pct)) }];
    out.push({ key: "cpu", name: t("settings.machineTelemetry.cpu"), value: String(Math.round(num(c.usage_pct))), unit: "%", flag: num(c.usage_pct) >= HIGH_PCT ? "high" : undefined, spark: hist(c.history_pct), facts: facts.slice(0, 3) });
  }
  if (tel.memory && num(tel.memory.total_bytes) > 0) {
    const m = tel.memory;
    const [v, u] = byteParts(m.used_bytes);
    const pressure = m.pressure ? PRESSURE[m.pressure] : undefined;
    const high = num(m.used_pct) >= HIGH_PCT || m.pressure === "warning" || m.pressure === "critical";
    out.push({
      key: "memory",
      name: t("settings.machineTelemetry.memory"),
      value: v,
      unit: u,
      flag: high ? "high" : undefined,
      spark: hist(m.history_pct),
      facts: [{ k: t("settings.machineTelemetry.used"), v: pct(m.used_pct) }, { k: t("settings.machineTelemetry.total"), v: bytes(m.total_bytes) }, pressure ? { k: t("settings.machineTelemetry.pressure"), v: t(pressure) } : { k: t("settings.machineTelemetry.free"), v: bytes(num(m.total_bytes) - num(m.used_bytes)) }],
    });
  }
  if (tel.gpu) {
    const g = tel.gpu;
    const facts: Fact[] = [{ k: t("settings.machineTelemetry.model"), v: g.name || t("settings.machineTelemetry.gpu") }];
    if (g.memory_used_bytes !== undefined) facts.push({ k: t("settings.machineTelemetry.inUse"), v: bytes(g.memory_used_bytes) });
    if (g.memory_total_bytes !== undefined) facts.push({ k: t("settings.machineTelemetry.total"), v: bytes(g.memory_total_bytes) });
    out.push({ key: "gpu", name: t("settings.machineTelemetry.gpu"), value: String(Math.round(num(g.usage_pct))), unit: "%", flag: num(g.usage_pct) >= HIGH_PCT ? "high" : undefined, spark: hist(g.history_pct), facts });
  }
  if (tel.disk && num(tel.disk.total_bytes) > 0) {
    const d = tel.disk;
    out.push({
      key: "disk",
      name: t("settings.machineTelemetry.disk"),
      value: String(Math.round(num(d.used_pct))),
      unit: "%",
      flag: num(d.used_pct) >= HIGH_PCT ? "high" : undefined,
      meter: Math.min(1, num(d.used_pct) / 100),
      facts: [{ k: t("settings.machineTelemetry.free"), v: bytes(d.available_bytes) }, { k: t("settings.machineTelemetry.used"), v: bytes(d.used_bytes) }, { k: t("settings.machineTelemetry.total"), v: bytes(d.total_bytes) }],
    });
  }
  if (tel.network) {
    const n = tel.network;
    const rx = n.history_rx ?? [];
    const tx = n.history_tx ?? [];
    const both = rx.map((r, i) => num(r) + num(tx[i]));
    const peak = Math.max(1, ...both);
    const [v, u] = rate(num(n.rx_bytes_per_sec) + num(n.tx_bytes_per_sec));
    out.push({
      key: "network",
      name: t("settings.machineTelemetry.network"),
      value: v,
      unit: u,
      spark: both.map((b) => b / peak),
      facts: [{ k: t("settings.machineTelemetry.down"), v: rate(n.rx_bytes_per_sec).join(" ") }, { k: t("settings.machineTelemetry.up"), v: rate(n.tx_bytes_per_sec).join(" ") }, { k: t("settings.machineTelemetry.peak"), v: rate(Math.max(0, ...both)).join(" ") }],
    });
  }
  if (tel.battery) {
    const b = tel.battery;
    const state = b.charging ? t("settings.machineTelemetry.charging") : b.power_source === "ac" ? t("settings.machineTelemetry.powerAdapter") : t("settings.machineTelemetry.battery");
    const facts: Fact[] = [{ k: t("settings.machineTelemetry.power"), v: state }];
    if (b.time_remaining_mins) facts.push({ k: b.charging ? t("settings.machineTelemetry.untilFull") : t("settings.machineTelemetry.timeLeft"), v: minutesWords(b.time_remaining_mins) });
    if (b.health_pct !== undefined) facts.push({ k: t("settings.machineTelemetry.health"), v: pct(b.health_pct) });
    out.push({ key: "battery", name: t("settings.machineTelemetry.battery"), value: String(Math.round(num(b.charge_pct))), unit: "%", flag: !b.charging && b.power_source !== "ac" && num(b.charge_pct) <= 20 ? "low" : undefined, meter: Math.min(1, num(b.charge_pct) / 100), facts });
  }
  return out;
}

/** A minute of history as bars, newest at the right end: one path, so no bar is ever drawn as a dot. */
function Spark(props: { points: number[]; label: string }): JSX.Element {
  const d = createMemo(() => {
    const pts = props.points.slice(-SLOTS);
    const start = SLOTS - pts.length;
    return pts
      .map((p, i) => {
        const h = Math.max(0.6, p * 24);
        return `M${start + i + 0.15} ${(24 - h).toFixed(2)}h0.7V24h-0.7Z`;
      })
      .join("");
  });
  return (
    <svg class="mtl-spark" viewBox={`0 0 ${SLOTS} 24`} preserveAspectRatio="none" role="img" aria-label={props.label}>
      <path class="mtl-spark-base" d={`M0 23.6h${SLOTS}V24H0Z`} />
      <path class="mtl-spark-bars" d={d()} />
    </svg>
  );
}

const flagWord = (f: "high" | "low") => (f === "high" ? t("settings.machineTelemetry.high") : t("settings.machineTelemetry.low"));

function CardView(props: { card: Card }): JSX.Element {
  const c = () => props.card;
  return (
    <article class="mtl-card" data-metric={c().key} data-flag={c().flag} aria-label={`${c().name} ${c().value}${c().unit === "%" ? "%" : ` ${c().unit}`}${c().flag ? `${factComma()}${flagWord(c().flag!)}` : ""}`}>
      <header class="mtl-h">
        <h3 class="mtl-n">{c().name}</h3>
        <Show when={c().flag}>
          {(f) => (
            <span class="mtl-flag">
              <Ic i="i-fault" class="ic s" />
              {flagWord(f())}
            </span>
          )}
        </Show>
      </header>
      <p class="mtl-fig">
        <span class="mtl-v num">{c().value}</span>
        <span class="mtl-u">{c().unit}</span>
      </p>
      <Show
        when={c().spark}
        fallback={
          <div class="mtl-meter" aria-hidden="true">
            <i style={{ width: `${Math.round((c().meter ?? 0) * 1000) / 10}%` }} />
          </div>
        }
      >
        {(s) => <Spark points={s()} label={t("settings.machineTelemetry.lastMinute", { name: c().name })} />}
      </Show>
      <dl class="mtl-kv">
        <For each={c().facts}>
          {(f) => (
            <div>
              <dt>{f.k}</dt>
              <dd class="num">{f.v}</dd>
            </div>
          )}
        </For>
      </dl>
    </article>
  );
}

/** What a type of memory is called, by the name the machine says it under (`MemorySegment::label`); one not here is said as it came. */
const TYPE: Record<string, "settings.machineTelemetry.active" | "settings.machineTelemetry.used" | "settings.machineTelemetry.wired" | "settings.machineTelemetry.cache" | "settings.machineTelemetry.compressed" | "settings.machineTelemetry.buffers" | "settings.machineTelemetry.free"> = { Active: "settings.machineTelemetry.active", Used: "settings.machineTelemetry.used", Wired: "settings.machineTelemetry.wired", Cache: "settings.machineTelemetry.cache", Compressed: "settings.machineTelemetry.compressed", Buffers: "settings.machineTelemetry.buffers", Free: "settings.machineTelemetry.free" };
const typeWord = (label: string) => (TYPE[label] ? t(TYPE[label]!) : label);

/** Memory by type, the tones stepped from the text's: no hue. */
const TONE: Record<string, string> = { Active: "t1", Used: "t1", Wired: "t2", Cache: "t2", Compressed: "t3", Buffers: "t3", Free: "t4" };

function MemoryByType(props: { segments: Segment[]; total: number }): JSX.Element {
  const share = (b: number) => (props.total > 0 ? (num(b) / props.total) * 100 : 0);
  return (
    <LSection find="Memory by type" name={t("settings.machineTelemetry.memoryByType")} class="mtl-sec" data={{ "data-mtl": "types" }}>
      <div class="mtl-stack" role="img" aria-label={props.segments.map((s) => `${typeWord(s.label)} ${bytes(s.bytes)}`).join(nameComma())}>
        <For each={props.segments.filter((s) => s.label !== "Free")}>{(s) => <i class={`mtl-part ${TONE[s.label] ?? "t3"}`} style={{ width: `${share(s.bytes).toFixed(2)}%` }} />}</For>
      </div>
      <ul class="mtl-legend">
        <For each={props.segments}>
          {(s) => (
            <li>
              <i class={`mtl-sw ${TONE[s.label] ?? "t3"}`} aria-hidden="true" />
              <span class="mtl-lk">{typeWord(s.label)}</span>
              <span class="mtl-lv num">{bytes(s.bytes)}</span>
            </li>
          )}
        </For>
      </ul>
    </LSection>
  );
}

const procs = (n: number) => t(n === 1 ? "settings.machineTelemetry.procs.one" : "settings.machineTelemetry.procs.many", { n });

function AppRows(props: { kind: "memory" | "power"; rows: (AppMemory | AppPower)[] }): JSX.Element {
  const most = createMemo(() => Math.max(1e-9, ...props.rows.map((r) => (props.kind === "memory" ? num((r as AppMemory).bytes) : num((r as AppPower).energy_score)))));
  return (
    <ul class="mtl-apps" data-kind={props.kind} aria-label={props.kind === "memory" ? t("settings.machineTelemetry.memoryByApp") : t("settings.machineTelemetry.powerByApp")}>
      <li class="mtl-ah" aria-hidden="true">
        <span>{t("settings.machineTelemetry.app")}</span>
        <span>{t("settings.machineTelemetry.processes")}</span>
        <span>{props.kind === "memory" ? t("settings.machineTelemetry.memory") : t("settings.machineTelemetry.cpu")}</span>
        <Show when={props.kind === "power"}>
          <span>{t("settings.machineTelemetry.oneMinute")}</span>
        </Show>
      </li>
      <For each={props.rows}>
        {(r) => {
          const m = () => r as AppMemory;
          const p = () => r as AppPower;
          const of = () => (props.kind === "memory" ? num(m().bytes) : num(p().energy_score)) / most();
          return (
            <li class="mtl-app">
              <span class="mtl-an">{r.app_name}</span>
              <span class="mtl-bar" aria-hidden="true">
                <i style={{ width: `${Math.max(2, Math.round(of() * 100))}%` }} />
              </span>
              <span class="mtl-pc num">{procs(num(r.process_count))}</span>
              <span class="mtl-av num">{props.kind === "memory" ? bytes(m().bytes) : pct(p().cpu_pct)}</span>
              <Show when={props.kind === "power"}>
                <span class="mtl-av2 num">{pct(p().energy_score)}</span>
              </Show>
            </li>
          );
        }}
      </For>
    </ul>
  );
}

/**
 * A machine's live telemetry: read while the page is open, the window shown and the machine online, every
 * `TELEMETRY_POLL_MS`; nothing drawn until the machine answers, and nothing at all for one that cannot.
 */
export function MachineTelemetry(props: { nodeId: string; online: boolean }): JSX.Element {
  const [sample, setSample] = createSignal<Telemetry | null>(null, { ownedWrite: true });
  const [shown, setShown] = createSignal(typeof document === "undefined" || document.visibilityState !== "hidden", { ownedWrite: true });
  const [apps, setApps] = createSignal<"memory" | "power">("memory", { ownedWrite: true });
  /** The machine said it cannot answer this pill.dev's read (one from before telemetry), or the hub refused it for good
   * (`permanentRefusal`): asked no more until the page reads it afresh (it goes offline, the window is hidden, or another
   * machine is shown). */
  let mute = false;
  let out = false;
  /** Reads failed in a row: past `STALE_AFTER`, the last sample is let go rather than shown as if live. */
  let failed = 0;
  /** Why no figures are drawn while the machine is online: it cannot answer this read, or reads keep failing or are refused. */
  const [said, setSaid] = createSignal<"" | "update" | "stale">("", { ownedWrite: true });
  let timer: ReturnType<typeof setInterval> | undefined;
  const ask = async () => {
    if (out || mute) return;
    out = true;
    const node = props.nodeId;
    try {
      const a = await read<Telemetry>("node.telemetry", { node });
      if (node !== props.nodeId) return;
      failed = 0;
      if (a?.available === false) {
        if (a.why === "update_needed") {
          mute = true;
          stop();
          setSaid("update");
        }
        setSample(null);
      } else {
        setSaid("");
        setSample(a);
      }
    } catch (e) {
      if (node !== props.nodeId) return;
      // Refused for good: the same read would be refused every 2.5 s, so it is asked no more.
      if (permanentRefusal(e)) {
        mute = true;
        stop();
        setSample(null);
        setSaid("stale");
        return;
      }
      // A failed read is said only once it keeps failing: a few in a row and the figures shown are no longer live, so
      // they go and the page says Unavailable; the next read asks again.
      if (++failed >= STALE_AFTER) {
        setSample(null);
        setSaid("stale");
      }
    } finally {
      out = false;
    }
  };
  const stop = () => {
    if (timer !== undefined) clearInterval(timer);
    timer = undefined;
  };
  const onVisibility = () => setShown(document.visibilityState !== "hidden");
  if (typeof document !== "undefined") document.addEventListener("visibilitychange", onVisibility);
  onCleanup(() => {
    stop();
    if (typeof document !== "undefined") document.removeEventListener("visibilitychange", onVisibility);
  });
  // Keyed on one string (the machine read, or none): a change to its row or the hub's health that leaves it the same
  // never restarts the timer.
  createEffect(
    () => (props.online && shown() ? props.nodeId : ""),
    (node) => {
      stop();
      mute = false;
      failed = 0;
      setSaid("");
      if (!node) return;
      void ask();
      timer = setInterval(() => void ask(), TELEMETRY_POLL_MS);
    },
  );
  const live = () => (props.online ? sample() : null);
  const cards = createMemo(() => (live() ? cardsOf(live()!) : []));
  const memRows = () => live()?.memory_by_app ?? [];
  const powRows = () => live()?.power_by_app ?? [];
  const segments = () => live()?.memory?.breakdown ?? [];
  /** What the page says when it draws no figures: one word or two, never a sentence. */
  const quiet = () => (!props.online ? t("settings.machineTelemetry.offline") : said() === "update" ? t("settings.machineTelemetry.updateRequired") : said() === "stale" ? t("settings.machineTelemetry.unavailable") : !live() || !cards().length ? t("settings.machineTelemetry.checking") : "");
  return (
    <Show when={quiet() ? null : live()} fallback={<LEmpty text={quiet()} />}>
      {(tel) => (
        <div class="mtl" data-telemetry={props.nodeId}>
          <div class="mtl-grid" data-mtl="cards" role="group" aria-label={t("settings.machineTelemetry.liveUsage")}>
            <For each={cards()}>{(c) => <CardView card={c} />}</For>
          </div>
          <Show when={segments().length && num(tel().memory?.total_bytes)}>
            <MemoryByType segments={segments()} total={num(tel().memory?.total_bytes)} />
          </Show>
          <Show when={memRows().length || powRows().length}>
            <Show
              when={phone()}
              fallback={
                <>
                  <Show when={memRows().length}>
                    <LSection find="Memory by app" name={t("settings.machineTelemetry.memoryByApp")} class="mtl-sec" data={{ "data-mtl": "memory" }}>
                      <AppRows kind="memory" rows={memRows()} />
                    </LSection>
                  </Show>
                  <Show when={powRows().length}>
                    <LSection find="Power by app" name={t("settings.machineTelemetry.powerByApp")} class="mtl-sec" data={{ "data-mtl": "power" }}>
                      <AppRows kind="power" rows={powRows()} />
                    </LSection>
                  </Show>
                </>
              }
            >
              <LSection find="By app" name={t("settings.machineTelemetry.byApp")} class="mtl-sec" data={{ "data-mtl": "apps" }}>
                <SegmentedControl class="seg mtl-seg-pick" aria-label={t("settings.machineTelemetry.appsBy")} value={apps()} onValueChange={(v: string | null) => v && setApps(v as "memory" | "power")}>
                  <SegmentedControlItem value="memory">{t("settings.machineTelemetry.memory")}</SegmentedControlItem>
                  <SegmentedControlItem value="power">{t("settings.machineTelemetry.powerUse")}</SegmentedControlItem>
                </SegmentedControl>
                <AppRows kind={apps()} rows={apps() === "memory" ? memRows() : powRows()} />
              </LSection>
            </Show>
          </Show>
        </div>
      )}
    </Show>
  );
}
