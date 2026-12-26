// pill.link cards as the app draws them (`architecture/pill-link-cards` §4, PC-3). Pure: what the hub's reads say
// (`cards.get`, `cards.list`, the In-app feed's card messages) read into shapes the chat's components lay out, and the
// figures worked out exactly as the hub's own `qcard` templates work them out (`crates/hub/src/cards/templates.rs`), so
// a card reads the same in the chat as at its link. No page, no hub: tested alone.

import { CARD_PASSWORD_LEAST, PREVIEW_WORD, TEMPLATE_WORD, passwordTrouble } from "../secret-form/cardShareWords";

const str = (v: unknown): string => (typeof v === "string" ? v : typeof v === "number" && Number.isFinite(v) ? String(v) : "");
const obj = (v: unknown): Record<string, unknown> => (v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : {});
const list = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const num = (v: unknown): number | null => {
  const n = typeof v === "number" ? v : typeof v === "string" && v.trim() ? Number(v.trim().replace(/,/g, "")) : NaN;
  return Number.isFinite(n) ? n : null;
};

// ------------------------------------------------------------------ what the hub says of a card

export type CardStatus = "active" | "expired" | "revoked";
export type CardVisibility = "in_app_only" | "public_link";

/** A card as screens see it (`pill_proto::cards::CardView`): never its token or its password. */
export interface CardView {
  id: string;
  url: string | null;
  version: number;
  project: string | null;
  thread: string | null;
  kind: "structured" | "interactive_html" | "preview";
  subkind: string | null;
  title: string;
  visibility: CardVisibility;
  og_mode: "rich" | "minimal";
  password: boolean;
  status: CardStatus;
  created_at: number;
  updated_at: number;
  expires_at: number | null;
  revoked_at: number | null;
}

export function readView(raw: unknown): CardView | null {
  const o = obj(raw);
  const id = str(o.id);
  if (!id.startsWith("crd_")) return null;
  const kind = o.kind === "interactive_html" || o.kind === "preview" ? o.kind : "structured";
  const status = o.status === "expired" || o.status === "revoked" ? o.status : "active";
  return {
    id,
    url: str(o.url) || null,
    version: num(o.version) ?? 0,
    project: str(o.project) || null,
    thread: str(o.thread) || null,
    kind,
    subkind: str(o.subkind) || null,
    title: str(o.title),
    visibility: o.visibility === "public_link" ? "public_link" : "in_app_only",
    og_mode: o.og_mode === "minimal" ? "minimal" : "rich",
    password: o.password === true,
    status,
    created_at: num(o.created_at) ?? 0,
    updated_at: num(o.updated_at) ?? 0,
    expires_at: num(o.expires_at),
    revoked_at: num(o.revoked_at),
  };
}

/** A table as a preview's inline data gives it (`cards::app::table_of`). */
export interface CardTable {
  columns: string[];
  rows: unknown[][];
  total: number;
}

/** What `cards.get` says the card holds, by its kind. */
export type CardContent =
  | { kind: "structured"; template: string; title: string; subtitle: string; summary: string; data: Record<string, unknown>; accent: string }
  | { kind: "interactive_html"; title: string; caption: string; subcaption: string; summary: string; page: string }
  | {
      kind: "preview";
      preview: string;
      title: string;
      description: string;
      table: CardTable | null;
      page: string | null;
      picture: string | null;
      media_type: string;
      size: number | null;
      source: { kind: "attachment"; attachment: string } | { kind: "deliverable"; deliverable: string } | null;
    };

export function readContent(raw: unknown): CardContent | null {
  const o = obj(raw);
  if (o.kind === "structured") {
    return { kind: "structured", template: str(o.template), title: str(o.title), subtitle: str(o.subtitle), summary: str(o.summary), data: obj(o.data), accent: str(o.accent) };
  }
  if (o.kind === "interactive_html") {
    return { kind: "interactive_html", title: str(o.title), caption: str(o.caption), subcaption: str(o.subcaption), summary: str(o.summary), page: str(o.page) };
  }
  if (o.kind === "preview") {
    const t = obj(o.table);
    const src = obj(o.source);
    const source = src.kind === "attachment" && str(src.attachment) ? { kind: "attachment" as const, attachment: str(src.attachment) } : src.kind === "deliverable" && str(src.deliverable) ? { kind: "deliverable" as const, deliverable: str(src.deliverable) } : null;
    const picture = str(o.picture);
    return {
      kind: "preview",
      preview: str(o.preview),
      title: str(o.title),
      description: str(o.description),
      table: Array.isArray(t.columns) ? { columns: list(t.columns).map(str), rows: list(t.rows).map((r) => list(r)), total: num(t.total) ?? list(t.rows).length } : null,
      page: typeof o.page === "string" ? o.page : null,
      picture: picture.startsWith("data:image/") ? picture : null,
      media_type: str(o.media_type),
      size: num(o.size),
      source,
    };
  }
  return null;
}

/** A card message of the In-app feed: its id, its title as sent, and its view as it is now (none: not read yet). */
export interface FeedCard {
  id: string;
  title: string;
  view: CardView | null;
  gone: boolean;
}

export function readFeedCard(raw: unknown): FeedCard | null {
  const o = obj(raw);
  const id = str(o.id);
  if (!id.startsWith("crd_")) return null;
  return { id, title: str(o.title), view: readView(o.view), gone: o.gone === true };
}

// ------------------------------------------------------------------ what a card and a ledger row say of themselves


/** A card's type, one word: its template, its preview's kind, or Mini-app. For a screen reader's name of the card only:
 *  drawn, a card's content says what it is. */
export function typeWord(v: Pick<CardView, "kind" | "subkind">): string {
  if (v.kind === "interactive_html") return "Mini-app";
  const sub = v.subkind ?? "";
  return (v.kind === "preview" ? PREVIEW_WORD[sub] : TEMPLATE_WORD[sub]) ?? (v.kind === "preview" ? "Preview" : "Card");
}

const DAY = 86_400_000;
const HOUR = 3_600_000;

/** Where a link stands, as the ledger says it: `Revoked`, `Expired`, `No expiry`, `6d left`, `5h left`, `Under 1h`. */
export function expiryWord(v: Pick<CardView, "status" | "expires_at">, now: number): string {
  if (v.status === "revoked") return "Revoked";
  if (v.status === "expired" || (v.expires_at != null && v.expires_at <= now)) return "Expired";
  if (v.expires_at == null) return "No expiry";
  const left = v.expires_at - now;
  if (left >= DAY) return `${Math.floor(left / DAY)}d left`;
  if (left >= HOUR) return `${Math.floor(left / HOUR)}h left`;
  return "Under 1h";
}

/** Whether a card is live: neither revoked nor past its expiry. */
export const live = (v: Pick<CardView, "status" | "expires_at">, now: number): boolean => v.status === "active" && (v.expires_at == null || v.expires_at > now);

/**
 * What a card says of its link unasked: only what the member would act on and could not guess. It has ended, or it ends
 * within a day. A card kept in the app says nothing (that is every card's quiet default), nor does a link with days to
 * go (the ledger has them all).
 */
export function linkNote(v: Pick<CardView, "status" | "expires_at" | "visibility">, now: number): string {
  if (v.visibility !== "public_link" || v.status === "revoked") return "";
  if (!live(v, now)) return "Link expired";
  return v.expires_at != null && v.expires_at - now < DAY ? expiryWord(v, now) : "";
}

/** The ledger's rows: live links first (soonest to expire first, a link with none last), then the rest, newest first. */
export function ledgerOrder(views: readonly CardView[], now: number): CardView[] {
  const on = views.filter((v) => live(v, now)).sort((a, b) => (a.expires_at ?? Infinity) - (b.expires_at ?? Infinity) || b.updated_at - a.updated_at);
  const off = views.filter((v) => !live(v, now)).sort((a, b) => b.updated_at - a.updated_at);
  return [...on, ...off];
}

/** The expiry choices the share sheet offers, in days (0: no expiry); 7 is the default. */
export const EXPIRY_CHOICES: readonly { days: number; name: string }[] = [
  { days: 1, name: "1 day" },
  { days: 7, name: "7 days" },
  { days: 30, name: "30 days" },
  { days: 0, name: "No expiry" },
];
export const PASSWORD_LEAST = CARD_PASSWORD_LEAST;

/** `cards.share`'s arguments from the sheet's choices. */
export function shareArgs(card: string, days: number, password: string, hide: boolean): Record<string, unknown> {
  // A password always hides the preview (the hub locks a guarded card's preview whatever is sent): said so here too.
  const a: Record<string, unknown> = { card, hide_preview_metadata: hide || password.trim().length > 0 };
  if (days > 0) a.expires_in_days = days;
  else a.no_expiry = true;
  // Only a password with something in it: one of spaces alone is none (and hides nothing).
  if (password.trim()) a.password = password;
  return a;
}

/** Why the sheet's password cannot be sent, or "" when it can (none, or 6 to 256 characters). */
export { passwordTrouble };

// ------------------------------------------------------------------ figures, as the templates work them out

const SYMBOL: Record<string, string> = { USD: "$", EUR: "€", GBP: "£", JPY: "¥", INR: "₹" };

/** `decimals` as a template takes it: 0 to 8, else none. */
export function decimalsOf(d: Record<string, unknown>): number | null {
  const n = num(d.decimals);
  return n != null && Number.isInteger(n) && n >= 0 && n <= 8 ? n : null;
}

/** A number with thousands separators: `decimals`, or 0 from 1,000 up, 2 from 1 up, 4 below (the templates' `grouped`). */
export function grouped(v: number, decimals: number | null = null): string {
  const a = Math.abs(v);
  const dec = decimals ?? (a >= 1000 ? 0 : a >= 1 ? 2 : 4);
  const digits = a.toFixed(dec);
  const [int, frac] = digits.split(".") as [string, string | undefined];
  const withCommas = int.replace(/\B(?=(\d{3})+(?!\d))/g, ",");
  const neg = v < 0 && /[1-9]/.test(digits);
  return `${neg ? "-" : ""}${withCommas}${frac !== undefined ? `.${frac}` : ""}`;
}

/** A number with its currency: the sign of a known one (`$1,250`), else its code (`AED 1,250`). */
export function money(v: number, currency: string | null, decimals: number | null = null): string {
  const s = grouped(v, decimals);
  if (!currency) return s;
  const sym = SYMBOL[currency];
  return sym ? `${sym}${s}` : `${currency} ${s}`;
}

/** `+` for a rise (or none), the true minus for a fall. */
export const sign = (v: number): string => (v >= 0 ? "+" : "\u2212");
const pct = (a: number, b: number) => (b !== 0 ? ((a - b) / b) * 100 : 0);

/** The big figure: its currency's code apart (drawn small before it), the figure itself, and its unit apart. */
export interface Big {
  code: string;
  text: string;
  unit: string;
}
function big(value: unknown, currency: string | null, unit: string | null, dec: number | null): Big {
  const n = typeof value === "number" ? value : null;
  const text = n != null && Number.isFinite(n) ? grouped(n, dec) : str(value).trim();
  const sym = currency ? SYMBOL[currency] : undefined;
  return { code: currency && !sym ? currency : "", text: n != null && sym ? `${sym}${text}` : text, unit: unit ?? "" };
}

export interface Row {
  label: string;
  value: string;
  note: string;
  tone: "up" | "down" | "";
}
function rows(d: Record<string, unknown>): Row[] {
  return list(d.rows)
    .slice(0, 30)
    .map((r) => {
      const o = obj(r);
      return { label: str(o.label), value: str(o.value), note: str(o.note), tone: o.tone === "up" || o.tone === "down" ? o.tone : "" };
    });
}

/** Points: `[x, v]` pairs, or bare values at their index. */
export function points(raw: unknown): Array<[number, number]> {
  return list(raw).flatMap((p, i): Array<[number, number]> => {
    if (Array.isArray(p) && p.length === 2) {
      const x = num(p[0]);
      const v = num(p[1]);
      return x != null && v != null ? [[x, v]] : [];
    }
    const v = num(p);
    return v != null ? [[i, v]] : [];
  });
}

/** A line through `pts` in a `w` by `h` box: its path and the area under it (SVG `d`), evenly spaced. */
export function spark(pts: ReadonlyArray<readonly [number, number]>, w: number, h: number, pad = 2): { line: string; area: string } {
  if (pts.length === 0) return { line: "", area: "" };
  const vs = pts.map((p) => p[1]);
  const lo = Math.min(...vs);
  const hi = Math.max(...vs);
  const span = hi - lo || 1;
  const step = pts.length > 1 ? (w - pad * 2) / (pts.length - 1) : 0;
  const xy = pts.map((p, i) => [pad + i * step, pad + (h - pad * 2) * (1 - (p[1] - lo) / span)] as const);
  if (xy.length === 1) xy.push([w - pad, xy[0]![1]]);
  const f = (n: number) => (Math.round(n * 10) / 10).toString();
  const line = xy.map(([x, y], i) => `${i ? "L" : "M"}${f(x)} ${f(y)}`).join(" ");
  const area = `${line} L${f(xy.at(-1)![0])} ${f(h)} L${f(xy[0]![0])} ${f(h)} Z`;
  return { line, area };
}

const RANGE_ORDER = ["1H", "1D", "5D", "1W", "2W", "1M", "3M", "6M", "YTD", "1Y", "2Y", "5Y", "10Y", "MAX"];
const rangeRank = (name: string) => {
  const i = RANGE_ORDER.findIndex((r) => r.toLowerCase() === name.toLowerCase());
  return i < 0 ? RANGE_ORDER.length : i;
};

export interface PriceRange {
  name: string;
  pts: Array<[number, number]>;
  change: number;
  pct: number;
  lo: number;
  hi: number;
  up: boolean;
}
export interface PriceModel {
  big: Big;
  currency: string | null;
  decimals: number | null;
  ranges: PriceRange[];
  on: number;
  rows: Row[];
  note: string;
}
export function priceModel(d: Record<string, unknown>): PriceModel {
  const value = num(d.value) ?? 0;
  const currency = str(d.currency) || null;
  const dec = decimalsOf(d);
  const ranges: PriceRange[] = Object.entries(obj(d.series))
    .map(([name, s]) => {
      const o = obj(s);
      const pts = points(Array.isArray(s) ? s : o.points);
      const prev = num(o.prev);
      const base = prev != null && prev !== 0 ? prev : (pts[0]?.[1] ?? value);
      const vs = pts.map((p) => p[1]);
      const last = pts.at(-1);
      if (last && Math.abs(last[1] - value) > 1e-9) pts.push([last[0] + 1, value]);
      return { name, pts, change: value - base, pct: pct(value, base), lo: vs.length ? Math.min(...vs) : value, hi: vs.length ? Math.max(...vs) : value, up: value - base >= 0 };
    })
    .filter((r) => r.pts.length > 0)
    .sort((a, b) => rangeRank(a.name) - rangeRank(b.name) || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
  const wanted = str(d.range) || "1M";
  const on = Math.max(0, ranges.findIndex((r) => r.name === wanted));
  return { big: big(value, currency, null, dec), currency, decimals: dec, ranges, on, rows: rows(d), note: str(d.note) };
}

export interface StatModel {
  big: Big;
  change: string;
  up: boolean | null;
  changeNote: string;
  pts: Array<[number, number]>;
  stats: Array<{ label: string; value: string }>;
  statsTitle: string;
  rows: Row[];
  note: string;
}
export function statModel(d: Record<string, unknown>): StatModel {
  const dec = decimalsOf(d);
  const c = d.change;
  const cn = typeof c === "number" && Number.isFinite(c) ? c : null;
  return {
    big: big(d.value, str(d.currency) || null, str(d.unit) || null, dec),
    change: cn != null ? `${sign(cn)}${Math.abs(cn).toFixed(1)}%` : str(c),
    up: cn != null ? cn >= 0 : null,
    changeNote: str(d.change_note),
    pts: points(d.points),
    stats: list(d.stats)
      .slice(0, 8)
      .map((s) => ({ label: str(obj(s).label), value: str(obj(s).value) })),
    statsTitle: str(d.stats_title) || "Details",
    rows: rows(d),
    note: str(d.note),
  };
}

export interface CompareModel {
  options: Array<{ name: string; values: Record<string, string>; note: string }>;
  fields: string[];
  best: number | null;
  bestLabel: string;
  headline: string;
  verdict: string;
  note: string;
}
/** A compare value read as a number as `qcard` does: commas dropped, its last word, a leading currency sign dropped. */
export function looseNumber(shown: string): number | null {
  const word = shown.replace(/,/g, "").trim().split(/\s+/).at(-1)?.replace(/^[$€£]+/, "") ?? "";
  if (!word) return null;
  const n = Number(word);
  return Number.isFinite(n) ? n : null;
}
export function compareModel(d: Record<string, unknown>): CompareModel {
  const options = list(d.options)
    .slice(0, 6)
    .map((x) => {
      const o = obj(x);
      const values: Record<string, string> = {};
      for (const [k, v] of Object.entries(obj(o.values))) values[k] = str(v).trim();
      return { name: str(o.name).trim(), values, note: str(o.note) };
    });
  const given = list(d.fields).map(str).filter(Boolean);
  const fields = given.length ? given.slice(0, 12) : [...new Set(options.flatMap((o) => Object.keys(o.values)))].slice(0, 12);
  let best: number | null = null;
  if (typeof d.best === "number" && Number.isInteger(d.best) && d.best >= 0 && d.best < options.length) best = d.best;
  else if (typeof d.best === "string") best = options.findIndex((o) => o.name === (d.best as string).trim());
  if (best === -1) best = null;
  const by = str(d.best_by);
  if (best == null && by) {
    const max = d.best_dir === "max";
    let pick: [number, number] | null = null;
    options.forEach((o, i) => {
      const v = looseNumber(o.values[by] ?? "");
      if (v == null) return;
      if (!pick || (max && v >= pick[0]) || (!max && v < pick[0])) pick = [v, i];
    });
    best = pick ? (pick as [number, number])[1] : null;
  }
  const n = options.length;
  const win = best != null ? options[best] : undefined;
  return {
    options,
    fields,
    best,
    bestLabel: str(d.best_label) || "Best pick",
    headline: win ? win.name : `${n} options`,
    verdict: str(d.verdict) || (win ? `Best of ${n}` : ""),
    note: str(d.note),
  };
}

export interface ListModel {
  items: Array<{ text: string; done: boolean; value: string; note: string }>;
  check: boolean;
  done: number;
  headline: string;
  sub: string;
  title: string;
  note: string;
}
export function listModel(d: Record<string, unknown>, subtitle = ""): ListModel {
  let check = d.checklist === true;
  const items = list(d.items)
    .slice(0, 50)
    .map((x) => {
      if (typeof x === "string" || typeof x === "number") return { text: str(x), done: false, value: "", note: "" };
      const o = obj(x);
      if ("done" in o) check = true;
      return { text: str(o.text), done: o.done === true, value: str(o.value), note: str(o.note) };
    });
  const done = items.filter((i) => i.done).length;
  return {
    items,
    check,
    done,
    headline: check ? `${done} of ${items.length}` : String(items.length),
    sub: subtitle || (check ? "done" : "items"),
    title: str(d.list_title) || "Items",
    note: str(d.note),
  };
}

export interface TimelineModel {
  events: Array<{ when: string; text: string; note: string; state: "done" | "now" | "" }>;
  now: number;
  headline: string;
  when: string;
  title: string;
  note: string;
}
export function timelineModel(d: Record<string, unknown>): TimelineModel {
  const raw = list(d.events)
    .slice(0, 50)
    .map((x) => {
      const o = obj(x);
      return { when: str(o.when).trim(), text: str(o.text), note: str(o.note), given: str(o.state) };
    });
  const n = raw.length;
  let now = raw.findIndex((x) => x.given === "now");
  if (now < 0) now = raw.findIndex((x) => x.given !== "done");
  if (now < 0) now = Math.max(0, n - 1);
  const events = raw.map((x, i) => ({
    when: x.when,
    text: x.text,
    note: x.note,
    state: (x.given === "done" ? "done" : x.given === "now" ? "now" : x.given ? "" : i < now ? "done" : i === now ? "now" : "") as "done" | "now" | "",
  }));
  const given = str(d.big);
  return { events, now, headline: given || (raw[now]?.text ?? ""), when: given ? "" : (raw[now]?.when ?? ""), title: str(d.list_title) || "Timeline", note: str(d.note) };
}

/** The breakdown's colours, in order, as the templates give them (never orange: the logo's alone). */
export const PALETTE = ["#3E6A8A", "#22894B", "#7A62A8", "#3F8C87", "#A14D6A", "#6B665E", "#9A948A"] as const;
const HEX = /^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6})$/;

/** Whether a colour is an orange (hue 15 to 45 degrees, saturated): the logo's alone, so a card never draws one. */
export function orange(hex: string): boolean {
  const h = hex.replace(/^#/, "");
  const full = h.length === 3 ? [...h].map((c) => c + c).join("") : h;
  const [r, g, b] = [0, 2, 4].map((i) => parseInt(full.slice(i, i + 2), 16) / 255) as [number, number, number];
  const max = Math.max(r, g, b);
  const d = max - Math.min(r, g, b);
  if (!Number.isFinite(max) || d === 0) return false;
  const hue = ((max === r ? ((g - b) / d) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4) * 60 + 360) % 360;
  return hue >= 15 && hue <= 45 && d / max >= 0.2;
}

export interface BreakdownModel {
  items: Array<{ label: string; value: number; shown: string; share: number; bar: number; colour: string }>;
  big: Big;
  totalLabel: string;
  donut: boolean;
  title: string;
  note: string;
}
export function breakdownModel(d: Record<string, unknown>): BreakdownModel {
  let parts = list(d.items)
    .slice(0, 50)
    .flatMap((x) => {
      const o = obj(x);
      const value = num(o.value);
      if (value == null || value < 0) return [];
      const c = str(o.colour ?? o.color).trim();
      return [{ label: str(o.label), value, colour: HEX.test(c) && !orange(c) ? c : "" }];
    });
  if (d.sort !== false) parts = [...parts].sort((a, b) => b.value - a.value);
  const currency = str(d.currency) || null;
  const unit = str(d.unit) || null;
  const dec = decimalsOf(d);
  const sum = parts.reduce((s, p) => s + p.value, 0);
  const sm = sum !== 0 ? sum : 1;
  const top = Math.max(0, ...parts.map((p) => p.value)) || 1;
  const total = num(d.total) ?? sum;
  return {
    items: parts.map((p, k) => ({ label: p.label, value: p.value, shown: `${money(p.value, currency, dec)}${unit ? ` ${unit}` : ""}`, share: (100 * p.value) / sm, bar: (100 * p.value) / top, colour: p.colour || PALETTE[k % PALETTE.length]! })),
    big: big(total, currency, unit, dec),
    totalLabel: str(d.total_label) || "Total",
    donut: d.kind === "donut",
    title: str(d.list_title) || "Breakdown",
    note: str(d.note),
  };
}

/** A donut's slices as SVG arcs on a circle of radius `r` about (`c`, `c`), each `[path, colour]`. */
export function donutArcs(items: ReadonlyArray<{ share: number; colour: string }>, c: number, r: number): Array<[string, string]> {
  const total = items.reduce((s, i) => s + i.share, 0) || 1;
  let at = -Math.PI / 2;
  const f = (n: number) => (Math.round(n * 100) / 100).toString();
  return items
    .filter((i) => i.share > 0)
    .map((i) => {
      const sweep = Math.min((i.share / total) * Math.PI * 2, Math.PI * 2 - 1e-4);
      const [x0, y0] = [c + r * Math.cos(at), c + r * Math.sin(at)];
      at += sweep;
      const [x1, y1] = [c + r * Math.cos(at), c + r * Math.sin(at)];
      return [`M${f(x0)} ${f(y0)} A${f(r)} ${f(r)} 0 ${sweep > Math.PI ? 1 : 0} 1 ${f(x1)} ${f(y1)}`, i.colour] as [string, string];
    });
}

/** A table cell's words: a number grouped as the templates group it, anything else as written, nothing for none. */
export function cellWords(v: unknown): string {
  if (v == null) return "";
  if (typeof v === "number") return Number.isInteger(v) ? grouped(v, 0) : grouped(v, Math.min(4, (String(v).split(".")[1] ?? "").length));
  if (typeof v === "boolean") return v ? "Yes" : "No";
  return str(v);
}
export const numericCell = (v: unknown): boolean => typeof v === "number";

/** A file's size in the app's words. */
export function sizeWords(bytes: number | null): string {
  if (bytes == null) return "";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

// ------------------------------------------------------------------ the mini-app's frame

/** What a mini-app's frame may post up (`cards::app::BRIDGE`): an action (a JSON object), or its page's height. */
export type FrameMessage = { kind: "action"; payload: Record<string, unknown> } | { kind: "size"; height: number };

export function readFrameMessage(data: unknown): FrameMessage | null {
  const o = obj(data);
  if (o.pillCard === "action") {
    const p = o.payload;
    return p && typeof p === "object" && !Array.isArray(p) ? { kind: "action", payload: p as Record<string, unknown> } : null;
  }
  if (o.pillCard === "size") {
    const h = num(o.height);
    return h != null && h >= 0 ? { kind: "size", height: Math.min(h, 100_000) } : null;
  }
  return null;
}

/** The inline height of a mini-app's bubble: its page's own, between 120 and 320. */
export const inlineHeight = (page: number | null): number => Math.round(Math.min(320, Math.max(120, page ?? 220)));

/** The sandbox a card's frame runs in: scripts and forms, never the app's origin, popups, downloads or top navigation. */
export const FRAME_SANDBOX = "allow-scripts allow-forms";
