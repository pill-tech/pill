// The vault's typed secrets as the client knows them (wiki `security/native-vault-cards-and-secret-forms`, VC-3): the
// kinds, the safe metadata the hub lists (`secrets.list`), the owner's access policies (the workspace row's
// `vault_policies`), the owner-only commands' arguments (`secret.save`, `secret.delete`, `secret.set_policy`), and the
// pure checks a form runs before a value leaves the device (a card's number by Luhn and brand, its expiry, its CVV; a
// TOTP seed as Base32 or an `otpauth://` address). Nothing here keeps a value: each function takes what a form read
// and gives back what the hub is sent, once, in memory. No storage, no log, no console.

/** What a vault secret is (`SecretKind`): `generic`, as every secret was before, is a plain string. */
export type SecretKind = "generic" | "api_key" | "password" | "totp" | "card" | "custom";
export const SECRET_KINDS: readonly SecretKind[] = ["generic", "api_key", "password", "totp", "card", "custom"];
/** The kinds a member picks from when adding one: `generic` is an older secret's, and reads as an API key. */
export const PICKED_KINDS: readonly SecretKind[] = ["card", "password", "totp", "api_key", "custom"];
export const isSecretKind = (k: unknown): k is SecretKind => typeof k === "string" && (SECRET_KINDS as readonly string[]).includes(k);
/** A kind as the hub may say it, read: anything unknown is `generic` (a plain string). */
export const kindOf = (k: unknown): SecretKind => (isSecretKind(k) ? k : "generic");

/** How a field of a typed secret is typed in (`SecretFieldInput`). */
export type SecretFieldInput = "secret" | "text" | "card_number" | "expiry" | "cvv" | "totp" | "multiline";
export const FIELD_INPUTS: readonly SecretFieldInput[] = ["secret", "text", "card_number", "expiry", "cvv", "totp", "multiline"];

/** One field of a `custom` secret (`SecretFieldSpec`, at most 16): its key, its label, how it is typed, whether it must be. */
export interface SecretFieldSpec {
  key: string;
  label: string;
  input: SecretFieldInput;
  required?: boolean;
}
export const MAX_CUSTOM_FIELDS = 16;
const FIELD_KEY = /^[a-z0-9_.-]{1,64}$/;
// Control and format characters (`Cc`, `Cf`) are never in a label.
const CONTROL = /[\p{Cc}\p{Cf}]/u;

/** A custom secret's fields as the hub sent them: each one well formed, at most 16, no key twice. */
export function fieldSpecsOf(raw: unknown): SecretFieldSpec[] {
  if (!Array.isArray(raw)) return [];
  const out: SecretFieldSpec[] = [];
  const seen = new Set<string>();
  for (const f of raw) {
    if (!f || typeof f !== "object") continue;
    const o = f as Record<string, unknown>;
    const key = typeof o.key === "string" ? o.key : "";
    const label = typeof o.label === "string" ? o.label.trim() : "";
    const input = (FIELD_INPUTS as readonly string[]).includes(String(o.input)) ? (o.input as SecretFieldInput) : "secret";
    if (!FIELD_KEY.test(key) || seen.has(key) || !label || label.length > 80 || CONTROL.test(label)) continue;
    seen.add(key);
    out.push({ key, label, input, required: o.required !== false });
    if (out.length === MAX_CUSTOM_FIELDS) break;
  }
  return out;
}

// ---- The safe metadata `secrets.list` gives (never a value) ----

export type CardBrand = "visa" | "mastercard" | "amex" | "discover" | "jcb" | "diners" | "unionpay" | "card";
export interface CardMeta {
  brand: CardBrand;
  last4: string;
  exp_month: number;
  exp_year: number;
  cardholder?: string;
}
export interface PasswordMeta {
  username?: string;
  /** A v1 login's one address. */
  url?: string;
  /** A v2 login's addresses (VS-1), and their hosts. */
  urls?: string[];
  domains?: string[];
  /** It carries a one-time code key of its own. */
  has_totp?: boolean;
}
export interface TotpMeta {
  issuer?: string;
  account?: string;
  digits?: number;
  period?: number;
}
export interface CustomMeta {
  field_keys: string[];
}
export type SecretMeta = CardMeta | PasswordMeta | TotpMeta | CustomMeta | null;

/** `ask_each_time`: every use is an ask; `blanket`: used without one, within the cap. */
export type PolicyMode = "ask_each_time" | "blanket";
export interface PolicyGrant {
  mode: PolicyMode;
  /** The most one use may spend, in minor units; null: no cap. */
  max_amount_minor?: number | null;
  currency?: string | null;
  note?: string;
}
/** Who may use one vault secret without asking (the workspace row's `vault_policies`), owner-set alone. */
export interface VaultPolicy {
  secret: string;
  assistant: PolicyGrant;
  channels_may_approve: boolean;
  /**
   * Home's other threads (AVW-1): work in no project that is not the Assistant's own. Left out where the row has none: a
   * hub from before it is never sent a field it does not know.
   */
  home?: PolicyGrant;
  projects: Record<string, PolicyGrant>;
  allow_projects_list: boolean;
  /** A login's (VS-1): it fills only on pages of these domains, narrowing its own addresses; none: its own alone. */
  allow_domains: string[];
  /**
   * Sent alone (VS-1R2), never read: the policy is let go, whatever else it says, and a synced login has its source's
   * default again. Without it an `ask_each_time` written for a synced login is kept as its own.
   */
  clear?: boolean;
}
/** One secret as `secrets.list` gives it: its name and kind, a label, safe metadata, its policy in short. */
export interface VaultEntry {
  name: string;
  version?: number;
  kind: SecretKind;
  label?: string | null;
  meta?: SecretMeta;
  policy?: { mode: PolicyMode; channels_may_approve?: boolean; max_amount_minor?: number | null; currency?: string | null } | null;
  hub_owned?: boolean;
  reachable?: boolean;
  /** A synced item's (VS-1): the source it came from, its manager, how its sync stands, whether it is written back. */
  source_id?: string;
  provider?: VaultProvider;
  sync_state?: SyncState;
  /** Synced, though the hub cannot read how it stands (SEC-7A): no `sync_state`, at times no `source_id`. Never the owner's own, nor synced and well. */
  provenance_unread?: boolean;
  read_only?: boolean;
  synced_at?: number;
  external_updated_at?: number;
  upstream_deleted?: boolean;
  /** One an agent made (AVW-1, `secret.store`): which thread of which project (none: Home's), and who wrote it last. */
  origin?: "agent";
  created_by_thread?: string;
  created_by_project?: string;
  created_at?: number;
  updated_by_kind?: SecretAuthor;
  updated_by_thread?: string;
  updated_at?: number;
  /** Who reaches it, where the owner's screen can change it (`secret.set_owner`). */
  owner?: SecretOwner;
  /** How many earlier versions are kept of it (`secret.history`). */
  history_count?: number;
}
/** Who wrote a version of a secret: one of the agents, or the owner. */
export type SecretAuthor = "agent" | "owner";
/** Who reaches a kept secret: every project, Home alone, or one project. */
export type SecretOwner = "workspace" | "home" | `project:${string}`;

/**
 * `secret.save` (owner-only, never in an agent's tools, never kept in the device's outbox): `value` is the plain string,
 * or the typed payload as JSON. A name kept already is refused (`secret_exists`) unless `replace` says so.
 */
export interface SecretSaveArgs {
  name: string;
  kind: SecretKind;
  label?: string;
  value: string;
  owner?: string;
  replace?: boolean;
}
/** `secret.delete` (owner-only): the secret and its policy go. */
export interface SecretDeleteArgs {
  name: string;
}
/** `secret.set_policy` (owner-only). */
export type SecretSetPolicyArgs = VaultPolicy;

/** The read of a secret's earlier versions (AVW-1, `pill_proto::reads::SECRET_HISTORY_READ`). */
export const SECRET_HISTORY_READ = "secret.history";
/** `secret.history` (owner-only): the earlier versions kept of one secret. */
export interface SecretHistoryArgs {
  name: string;
}
/** `secret.restore_version` (owner-only): an earlier version put back, as a new one; the one it replaces is kept. */
export interface SecretRestoreVersionArgs {
  name: string;
  version: number;
}
/** `secret.set_owner` (owner-only). */
export interface SecretSetOwnerArgs {
  name: string;
  owner: SecretOwner;
}
/** One earlier version as `secret.history` tells it: when it was written, by whom, and its safe metadata. Never a value. */
export interface SecretHistoryVersion {
  version: number;
  set_at: number;
  kind: SecretKind;
  label: string | null;
  meta: SecretMeta;
  by_kind: SecretAuthor;
  by_thread: string | null;
  by_project: string | null;
}

/** How a grant reads wherever one is chosen or shown. */
export const ACCESS_WORDS: Readonly<Record<PolicyMode, string>> = { ask_each_time: "Ask each time", blanket: "Always allow" };
export const DEFAULT_GRANT: PolicyGrant = { mode: "ask_each_time", max_amount_minor: null, currency: null, note: "" };

/** A policy as the workspace row holds it, read: anything missing is the safe default (ask each time). */
export function policyOf(raw: unknown, secret: string): VaultPolicy {
  const o = raw && typeof raw === "object" ? (raw as Record<string, unknown>) : {};
  const projects: Record<string, PolicyGrant> = {};
  const p = o.projects && typeof o.projects === "object" ? (o.projects as Record<string, unknown>) : {};
  for (const [id, g] of Object.entries(p)) if (/^prj_[0-9A-HJKMNP-TV-Z]{26}$/.test(id)) projects[id] = grantOf(g);
  return {
    secret,
    assistant: grantOf(o.assistant),
    // Fail closed, as the hub reads it: channels approve a use of the card only once the owner turned it on.
    channels_may_approve: o.channels_may_approve === true,
    // The hub takes a policy whole: Home's grant left out of the next one sent would be taken away.
    ...(o.home && typeof o.home === "object" ? { home: grantOf(o.home) } : {}),
    projects,
    allow_projects_list: o.allow_projects_list !== false,
    allow_domains: Array.isArray(o.allow_domains) ? o.allow_domains.filter((d): d is string => typeof d === "string" && domainOk(d)) : [],
  };
}

export function grantOf(raw: unknown): PolicyGrant {
  const o = raw && typeof raw === "object" ? (raw as Record<string, unknown>) : {};
  const cap = typeof o.max_amount_minor === "number" && Number.isSafeInteger(o.max_amount_minor) && o.max_amount_minor > 0 ? o.max_amount_minor : null;
  const currency = typeof o.currency === "string" && /^[A-Z]{3}$/.test(o.currency) ? o.currency : null;
  return { mode: o.mode === "blanket" ? "blanket" : "ask_each_time", max_amount_minor: cap, currency: cap === null ? null : currency, note: typeof o.note === "string" ? o.note : "" };
}

/** The policy kept for a secret among the workspace row's `vault_policies`, or the default. */
export function policyFor(policies: unknown, secret: string): VaultPolicy {
  const list = Array.isArray(policies) ? policies : [];
  return policyOf(list.find((p) => p && typeof p === "object" && (p as { secret?: unknown }).secret === secret), secret);
}

/** Whether a secret has a policy of its own among the workspace row's `vault_policies` (a synced login's override). */
export const policyKept = (policies: unknown, secret: string): boolean => Array.isArray(policies) && policies.some((p) => !!p && typeof p === "object" && (p as { secret?: unknown }).secret === secret);

/** What `secret.set_policy` is sent to let a secret's own policy go: a synced login then follows its source again. */
export const policyCleared = (secret: string): VaultPolicy => ({ ...policyOf(null, secret), clear: true });

// ---- Cards ----

/** The digits of what was typed, nothing else. */
export const digitsOf = (s: string): string => s.replace(/\D+/g, "");

/** Whether a card number's digits pass the Luhn check. */
export function luhnOk(digits: string): boolean {
  if (!/^\d+$/.test(digits)) return false;
  let sum = 0;
  let double = false;
  for (let i = digits.length - 1; i >= 0; i--) {
    let d = digits.charCodeAt(i) - 48;
    if (double) {
      d *= 2;
      if (d > 9) d -= 9;
    }
    sum += d;
    double = !double;
  }
  return sum % 10 === 0;
}

/** The card's brand by its first digits (as many as were typed); `card` when none is known. */
export function cardBrand(digits: string): CardBrand {
  const d = digitsOf(digits);
  const n = (len: number) => Number(d.slice(0, len));
  if (/^4/.test(d)) return "visa";
  if (/^3[47]/.test(d)) return "amex";
  if (/^3(0[0-5]|[68])/.test(d)) return "diners";
  if (/^35(2[89]|[3-8])/.test(d)) return "jcb";
  if (/^5[1-5]/.test(d) || (d.length >= 4 ? n(4) >= 2221 && n(4) <= 2720 : /^2[2-7]/.test(d))) return "mastercard";
  if (/^(6011|64[4-9]|65)/.test(d)) return "discover";
  if (/^62/.test(d)) return "unionpay";
  return "card";
}

export const BRAND_NAMES: Readonly<Record<CardBrand, string>> = {
  visa: "Visa",
  mastercard: "Mastercard",
  amex: "Amex",
  discover: "Discover",
  jcb: "JCB",
  diners: "Diners",
  unionpay: "UnionPay",
  card: "Card",
};

/** How a brand's numbers group: Amex 4-6-5, Diners (14) 4-6-4, every other 4-4-4-4 then the rest. */
function groupsOf(brand: CardBrand, len: number): number[] {
  if (brand === "amex") return [4, 6, 5];
  if (brand === "diners" && len <= 14) return [4, 6, 4];
  return [4, 4, 4, 4, 3];
}
/** The most digits a brand's number has. */
export const cardMost = (brand: CardBrand): number => (brand === "amex" ? 15 : brand === "diners" ? 14 : 19);
/** The fewest. */
export const cardLeast = (brand: CardBrand): number => (brand === "amex" ? 15 : brand === "diners" ? 14 : brand === "card" ? 12 : 16);

/** A card number as it is shown while typed: its digits, grouped by its brand, at most as many as the brand has. */
export function formatCardNumber(raw: string): string {
  const all = digitsOf(raw);
  const brand = cardBrand(all);
  const d = all.slice(0, cardMost(brand));
  const out: string[] = [];
  let at = 0;
  for (const g of groupsOf(brand, d.length)) {
    if (at >= d.length) break;
    out.push(d.slice(at, at + g));
    at += g;
  }
  if (at < d.length) out.push(d.slice(at));
  return out.join(" ");
}

/** What is wrong with a card number, or "" when nothing is; "" too while it is still being typed (`done` false). */
export function cardNumberProblem(raw: string, done = true): string {
  const d = digitsOf(raw);
  if (!d) return done ? "Required" : "";
  const brand = cardBrand(d);
  if (d.length < cardLeast(brand)) return done ? "Too short" : "";
  if (d.length > 19 || !luhnOk(d)) return "Check the number";
  return "";
}

/** An expiry as typed (`12/28`, `1228`, `12/2028`, `1/28`): its month and four-digit year, or null. */
export function parseExpiry(raw: string): { month: number; year: number } | null {
  const t = raw.trim();
  const m = /^(\d{1,2})\s*[/\-. ]?\s*(\d{2}|\d{4})$/.exec(t.includes("/") || t.length !== 4 ? t : `${t.slice(0, 2)}/${t.slice(2)}`);
  if (!m) return null;
  const month = Number(m[1]);
  const year = m[2]!.length === 2 ? 2000 + Number(m[2]) : Number(m[2]);
  if (month < 1 || month > 12 || year < 2000 || year > 2099) return null;
  return { month, year };
}

/** An expiry as it is shown while typed: `MM/YY`, the slash put in once the month is whole. */
export function formatExpiry(raw: string, deleting = false): string {
  const d = digitsOf(raw).slice(0, 4);
  if (!d) return "";
  // A first digit above 1 can only be a month of its own: `4` is `04/`.
  const mm = d.length === 1 && Number(d) > 1 ? `0${d}` : d.slice(0, 2);
  const rest = d.length === 1 && Number(d) > 1 ? "" : d.slice(2);
  if (mm.length < 2) return mm;
  if (!rest) return deleting ? mm : `${mm}/`;
  return `${mm}/${rest}`;
}

/** What is wrong with an expiry, or "": malformed, or a month already past (`now` in ms). */
export function expiryProblem(raw: string, now = Date.now(), done = true): string {
  if (!raw.trim()) return done ? "Required" : "";
  const e = parseExpiry(raw);
  if (!e) return done || digitsOf(raw).length >= 4 ? "Use MM/YY" : "";
  const at = new Date(now);
  const y = at.getUTCFullYear();
  const m = at.getUTCMonth() + 1;
  if (e.year < y || (e.year === y && e.month < m)) return "Expired";
  return "";
}

/** What is wrong with a CVV for a brand (Amex 4 digits, any other 3; 3 or 4 when the brand is not known), or "". */
export function cvvProblem(raw: string, brand: CardBrand, done = true): string {
  const d = raw.trim();
  if (!d) return done ? "Required" : "";
  if (!/^\d+$/.test(d)) return "Digits only";
  const ok = brand === "amex" ? d.length === 4 : brand === "card" ? d.length === 3 || d.length === 4 : d.length === 3;
  if (!ok) return done ? (brand === "amex" ? "4 digits" : brand === "card" ? "3 or 4 digits" : "3 digits") : "";
  return "";
}

/** A card as `Visa 4242`: its brand and last four, never more of its number. */
export function cardLabel(meta: Pick<CardMeta, "brand" | "last4"> | null | undefined): string {
  if (!meta) return "Card";
  const brand = BRAND_NAMES[meta.brand] ?? "Card";
  return /^\d{4}$/.test(meta.last4 ?? "") ? `${brand} ${meta.last4}` : brand;
}
/** A card's expiry as `12/28`. */
export function expiryText(meta: Pick<CardMeta, "exp_month" | "exp_year"> | null | undefined): string {
  if (!meta || !meta.exp_month || !meta.exp_year) return "";
  return `${String(meta.exp_month).padStart(2, "0")}/${String(meta.exp_year % 100).padStart(2, "0")}`;
}
/** A card's metadata as `secrets.list` gives it, read: null when it is not a card's. */
export function cardMetaOf(raw: unknown): CardMeta | null {
  if (!raw || typeof raw !== "object") return null;
  const o = raw as Record<string, unknown>;
  const last4 = typeof o.last4 === "string" && /^\d{4}$/.test(o.last4) ? o.last4 : "";
  if (!last4) return null;
  const brand = (Object.keys(BRAND_NAMES) as CardBrand[]).includes(o.brand as CardBrand) ? (o.brand as CardBrand) : "card";
  const month = Number(o.exp_month);
  const year = Number(o.exp_year);
  return {
    brand,
    last4,
    exp_month: Number.isInteger(month) && month >= 1 && month <= 12 ? month : 0,
    exp_year: Number.isInteger(year) && year >= 2000 && year <= 2099 ? year : 0,
    ...(typeof o.cardholder === "string" && o.cardholder ? { cardholder: o.cardholder } : {}),
  };
}

// ---- One-time codes ----

const BASE32 = /^[A-Z2-7]+$/;
/** A Base32 seed as typed: upper case, spaces, dashes and padding taken out. */
export const base32Of = (s: string): string => s.toUpperCase().replace(/[\s-]+/g, "").replace(/=+$/, "");
/** Whether a seed is Base32 of at least 80 bits (16 characters), as RFC 4226 asks at the least. */
export const base32Ok = (s: string): boolean => {
  const b = base32Of(s);
  return b.length >= 16 && b.length <= 256 && BASE32.test(b);
};

export interface OtpAuth {
  secret: string;
  issuer: string;
  account: string;
  digits: number;
  period: number;
  algorithm: "SHA1" | "SHA256" | "SHA512";
}

/** An `otpauth://totp/...` address read: its seed, issuer, account, digits, period, algorithm; null if it is not one. */
export function parseOtpauth(text: string): OtpAuth | null {
  const t = text.trim();
  if (!/^otpauth:\/\/totp\//i.test(t)) return null;
  let url: URL;
  try {
    url = new URL(t);
  } catch {
    return null;
  }
  const q = url.searchParams;
  const secret = base32Of(q.get("secret") ?? "");
  if (!base32Ok(secret)) return null;
  let path = "";
  try {
    path = decodeURIComponent(url.pathname.replace(/^\/+/, ""));
  } catch {
    path = url.pathname.replace(/^\/+/, "");
  }
  const colon = path.indexOf(":");
  const fromPath = colon >= 0 ? path.slice(0, colon).trim() : "";
  const account = (colon >= 0 ? path.slice(colon + 1) : path).trim();
  const digits = Number(q.get("digits") ?? 6);
  const period = Number(q.get("period") ?? 30);
  const algo = (q.get("algorithm") ?? "SHA1").toUpperCase();
  return {
    secret,
    issuer: (q.get("issuer") ?? fromPath).trim(),
    account,
    digits: digits === 8 ? 8 : 6,
    period: Number.isInteger(period) && period >= 15 && period <= 120 ? period : 30,
    algorithm: algo === "SHA256" || algo === "SHA512" ? algo : "SHA1",
  };
}

/** What is wrong with a TOTP seed or address, or "". */
export function totpProblem(raw: string, done = true): string {
  const t = raw.trim();
  if (!t) return done ? "Required" : "";
  if (/^otpauth:/i.test(t)) return parseOtpauth(t) ? "" : "Check the otpauth link";
  return base32Ok(t) ? "" : done || t.length >= 16 ? "Use a Base32 key" : "";
}

// ---- The payload a typed secret is sealed as (`secret.value`) ----

export type CardPayload = { v: 1; kind: "card"; cardholder: string; number: string; exp_month: number; exp_year: number; cvv: string; billing_name?: string; billing_address?: string; billing_email?: string; notes?: string };
export type PasswordPayload = { v: 1; kind: "password"; username: string; password: string; url: string };
export type TotpPayload = { v: 1; kind: "totp"; secret: string; issuer: string; account: string; digits: number; period: number; algorithm: string };
export type CustomPayload = { v: 1; kind: "custom"; fields: Record<string, string> };
/** What a secret is sealed as: a plain string for `generic` and `api_key`, a typed object otherwise. */
export type SecretPayload = string | CardPayload | PasswordPayload | TotpPayload | CustomPayload;

/** Built: the payload and the metadata the hub will list for it; or each field's problem by its key. */
export type Built = { ok: true; payload: SecretPayload; meta: SecretMeta } | { ok: false; problems: Record<string, string> };

/** The field keys each kind's form reads (a custom secret's are its own). */
export const KIND_FIELDS: Readonly<Record<Exclude<SecretKind, "custom">, readonly string[]>> = {
  generic: ["value"],
  api_key: ["value"],
  password: ["username", "password", "url"],
  totp: ["secret", "issuer", "account"],
  card: ["cardholder", "number", "expiry", "cvv"],
};

const MOST_TEXT = 512;

/**
 * The payload a form's values make for a kind, checked as the hub checks it (wiki 2.1); `now` for a card's expiry.
 * The values are read once, here, and nothing is kept: the caller sends the payload and wipes its fields.
 */
export function buildPayload(kind: SecretKind, values: Readonly<Record<string, string>>, fields: readonly SecretFieldSpec[] = [], now = Date.now()): Built {
  const v = (k: string) => (values[k] ?? "").trim();
  const problems: Record<string, string> = {};
  const long = (k: string) => {
    if (v(k).length > MOST_TEXT) problems[k] = "Too long";
  };
  switch (kind) {
    case "generic":
    case "api_key": {
      const value = values.value ?? "";
      if (!value.trim()) return { ok: false, problems: { value: "Required" } };
      return { ok: true, payload: value, meta: null };
    }
    case "password": {
      if (!(values.password ?? "")) problems.password = "Required";
      const url = v("url");
      if (url && !/^https?:\/\/\S+$/i.test(url) && !/^[a-z0-9.-]+\.[a-z]{2,}(\/\S*)?$/i.test(url)) problems.url = "Check the address";
      long("username");
      long("url");
      if (Object.keys(problems).length) return { ok: false, problems };
      const username = v("username");
      return { ok: true, payload: { v: 1, kind: "password", username, password: values.password ?? "", url }, meta: { ...(username ? { username } : {}), ...(url ? { url } : {}) } };
    }
    case "totp": {
      const raw = v("secret");
      const p = totpProblem(raw);
      if (p) return { ok: false, problems: { secret: p } };
      const auth = parseOtpauth(raw);
      const issuer = v("issuer") || auth?.issuer || "";
      const account = v("account") || auth?.account || "";
      const digits = auth?.digits ?? 6;
      const period = auth?.period ?? 30;
      return {
        ok: true,
        payload: { v: 1, kind: "totp", secret: auth?.secret ?? base32Of(raw), issuer, account, digits, period, algorithm: auth?.algorithm ?? "SHA1" },
        meta: { ...(issuer ? { issuer } : {}), ...(account ? { account } : {}), digits, period },
      };
    }
    case "card": {
      const number = digitsOf(values.number ?? "");
      const brand = cardBrand(number);
      const np = cardNumberProblem(number);
      if (np) problems.number = np;
      const ep = expiryProblem(values.expiry ?? "", now);
      if (ep) problems.expiry = ep;
      const cp = cvvProblem(values.cvv ?? "", brand);
      if (cp) problems.cvv = cp;
      if (!v("cardholder")) problems.cardholder = "Required";
      long("cardholder");
      if (Object.keys(problems).length) return { ok: false, problems };
      const e = parseExpiry(values.expiry ?? "")!;
      const cardholder = v("cardholder");
      const extra: Record<string, string> = {};
      for (const k of ["billing_name", "billing_address", "billing_email", "notes"]) if (v(k)) extra[k] = v(k);
      return {
        ok: true,
        payload: { v: 1, kind: "card", cardholder, number, exp_month: e.month, exp_year: e.year, cvv: (values.cvv ?? "").trim(), ...extra },
        meta: { brand, last4: number.slice(-4), exp_month: e.month, exp_year: e.year, cardholder },
      };
    }
    case "custom": {
      const specs = fields.length ? fields : [];
      if (!specs.length) return { ok: false, problems: { _: "No fields" } };
      const out: Record<string, string> = {};
      for (const f of specs) {
        const raw = values[f.key] ?? "";
        const val = f.input === "multiline" || f.input === "secret" ? raw : raw.trim();
        let p = "";
        if (!val.trim()) p = f.required === false ? "" : "Required";
        else if (f.input === "card_number") p = cardNumberProblem(val);
        else if (f.input === "expiry") p = expiryProblem(val, now);
        else if (f.input === "cvv") p = cvvProblem(val, "card");
        else if (f.input === "totp") p = totpProblem(val);
        if (p) problems[f.key] = p;
        else if (val.trim()) out[f.key] = f.input === "card_number" ? digitsOf(val) : f.input === "totp" ? (parseOtpauth(val)?.secret ?? base32Of(val)) : val;
      }
      if (Object.keys(problems).length) return { ok: false, problems };
      return { ok: true, payload: { v: 1, kind: "custom", fields: out }, meta: { field_keys: specs.map((f) => f.key) } };
    }
  }
}

/** A payload as the string the hub is sent (`secret.save`'s `value`, an ask's `secret`): plain, or its JSON. */
export const payloadText = (p: SecretPayload): string => (typeof p === "string" ? p : JSON.stringify(p));

/** A kind in a word, as a chip says it. */
export const KIND_NAMES: Readonly<Record<SecretKind, string>> = {
  generic: "Secret",
  api_key: "API key",
  password: "Password",
  totp: "One-time code",
  card: "Card",
  custom: "Custom",
};

/** A secret name the hub takes (`secret_name_ok`): 1 to 128 of letters, digits and `_.-`, no space. */
export const secretNameOk = (name: string): boolean => /^[A-Za-z0-9_.-]{1,128}$/.test(name);
/** A name made from a label (`Travel card` is `TRAVEL_CARD`), for a new secret the member did not name. */
export function nameFromLabel(label: string): string {
  const n = label
    .normalize("NFKD")
    .replace(/[^\w\s.-]+/g, "")
    .trim()
    .replace(/[\s-]+/g, "_")
    .toUpperCase()
    .slice(0, 64);
  return secretNameOk(n) ? n : "";
}

// ---- A spend cap's amount: minor units, as the hub keeps them, by the currency's own exponent ----

/** How many minor digits a currency has (`JPY` 0, `USD` 2, `BHD` 3), as `Intl` knows it; 2 for one it does not. */
export function currencyDigits(currency: string): number {
  try {
    return new Intl.NumberFormat("en", { style: "currency", currency }).resolvedOptions().maximumFractionDigits ?? 2;
  } catch {
    return 2;
  }
}

/**
 * An amount typed in major units (`50.50`, `50,50`, `1,250.00`, `¥5,000`) as minor units for `currency`: null for
 * nothing typed (no cap), "bad" for anything that is not one plain amount. One `,` or `.` followed by at most the
 * currency's digits is the decimal mark; one followed by exactly three digits, or several, groups thousands.
 */
export function minorFromInput(text: string, currency: string): number | null | "bad" {
  // A currency's own sign before or after (`€`, `$`, `¥`) is let be; any other letter is no amount.
  const raw = text.replace(/[\s\u00a0\u202f]/g, "").replace(/^\p{Sc}+|\p{Sc}+$/gu, "");
  if (!raw) return null;
  if (!/^\d[\d.,]*$/.test(raw)) return "bad";
  const digits = currencyDigits(currency);
  const marks = [...raw.matchAll(/[.,]/g)].map((m) => ({ at: m.index!, ch: m[0] }));
  let whole = raw;
  let frac = "";
  if (marks.length) {
    const last = marks[marks.length - 1]!;
    const after = raw.slice(last.at + 1);
    const kinds = new Set(marks.map((m) => m.ch));
    // The last mark is the decimal one when it differs from the others, or stands alone and is not three digits from
    // the end (`1,250` is a thousand and a quarter; `50,50` and `50.5` are fifty and a half).
    const decimal = digits > 0 && after.length > 0 && after.length <= digits && (kinds.size === 2 || (marks.length === 1 && after.length !== 3));
    // A lone `.` and three digits (`50.555`) is a decimal too long or a thousands group: never guessed.
    if (!decimal && marks.length === 1 && last.ch === "." && after.length === 3) return "bad";
    // Both marks, and the last no decimal (`1,000.000`, `1.000,000`): a decimal too long, never read as a million.
    if (!decimal && kinds.size === 2) return "bad";
    if (decimal) {
      whole = raw.slice(0, last.at);
      frac = after;
      if (/[.,]/.test(whole) && [...whole.matchAll(/[.,]/g)].some((m) => m[0] === last.ch)) return "bad";
    }
    // What is left are thousands: groups of three after the first.
    if (/[.,]/.test(whole)) {
      const groups = whole.split(/[.,]/);
      if (!groups.slice(1).every((g) => g.length === 3) || !groups[0] || groups[0].length > 3) return "bad";
      whole = groups.join("");
    }
  }
  if (frac.length > digits) return "bad";
  const minor = Number(whole) * 10 ** digits + Number(frac.padEnd(digits, "0") || 0);
  return Number.isSafeInteger(minor) && minor > 0 ? minor : "bad";
}

/** Minor units as the plain amount a field shows again (`5050` USD is `50.5`, `5000` JPY is `5000`). */
export function majorText(minor: number, currency: string): string {
  const digits = currencyDigits(currency);
  const s = (minor / 10 ** digits).toFixed(digits);
  return digits ? s.replace(/\.?0+$/, "") : s;
}

/** Minor units as the ledger says money: `€500`, `$50.50`, `¥5,000`. */
export function capText(minor: number, currency: string): string {
  const digits = currencyDigits(currency);
  const major = minor / 10 ** digits;
  try {
    return new Intl.NumberFormat(undefined, { style: "currency", currency, minimumFractionDigits: Number.isInteger(major) ? 0 : digits, maximumFractionDigits: digits }).format(major);
  } catch {
    return `${major.toFixed(digits)} ${currency}`;
  }
}

/**
 * A grant's cap as the member left it: the amount typed (major units) in the currency picked, which may be picked
 * first (`currency` is the row's own pick, never only the grant's). Null when nothing changes (an empty amount with
 * no cap kept, the same cap again): a currency picked before any amount writes nothing, never a null currency over a
 * cap. "bad" for an amount that is no amount.
 */
export function capGrant(grant: PolicyGrant, typed: string, currency: string): PolicyGrant | "bad" | null {
  const minor = minorFromInput(typed, currency);
  if (minor === "bad") return "bad";
  const had = grant.max_amount_minor ?? null;
  if (minor === null) return had === null ? null : { ...grant, max_amount_minor: null, currency: null };
  if (minor === had && currency === (grant.currency ?? null)) return null;
  return { ...grant, max_amount_minor: minor, currency };
}

// ---- Password manager sources (VS-3; wiki `security/vault-password-manager-sync`) ----
//
// What the workspace row's `vault_sources` holds (metadata and counts alone, never a credential), read with safe
// defaults; the status tokens a source is shown by (separate chips, never a sentence); the vault list's search and
// filter; what the guided setup sends (`vault.source_add`, kept off the device: `disk.ts` ALWAYS_SECRET); and a synced
// login's first policy, its Assistant grant taken from its source's default so a domain narrowing never drops it.

export type VaultProvider = "apple_passwords" | "onepassword" | "bitwarden" | "proton_pass" | "keeper" | "dashlane" | "keepassxc";
export const VAULT_PROVIDERS: readonly VaultProvider[] = ["apple_passwords", "onepassword", "bitwarden", "proton_pass", "keeper", "dashlane", "keepassxc"];
export const isVaultProvider = (p: unknown): p is VaultProvider => typeof p === "string" && (VAULT_PROVIDERS as readonly string[]).includes(p);

export type SyncState = "synced" | "pending" | "conflict" | "tombstoned" | "failed";
export type SyncModeKind = "mirror" | "jit_metadata";
export type SyncDirectionKind = "pull_only" | "two_way";
export type SyncEvery = "manual" | "6h" | "daily";
export interface SyncScheduleSpec {
  every: SyncEvery;
  hour_utc?: number;
}
export type SyncLocalityKind = "hub" | "machine_pool";

/** What each manager is and can do, as the hub's adapters say it (`ProviderCapabilities`), and where to read more. */
export interface ProviderInfo {
  id: VaultProvider;
  name: string;
  /** Its monogram, drawn in one tone: never its brand's mark. */
  mono: string;
  /** What its synced items' names start with (`1p/`). */
  prefix: string;
  /** The hub can sync it 24/7 by itself (a service token sealed in the hub). */
  hub: boolean;
  /** It can sync on the owner's own machines. */
  machine: boolean;
  /** Only on a Mac. */
  mac?: boolean;
  writeback: boolean;
  /** What a login changed here can carry back to one it holds: all of it, its password alone, or nothing. */
  edits: "all" | "password" | "none";
  /** A login deleted here is deleted (or archived) there. */
  deletes: boolean;
  /** Two-way where it is not whole: what goes back and what stays, said beside the choice. */
  twoWay?: string;
  /** Live fetch (metadata kept, a value fetched when used) where the hub syncs it. */
  jit: boolean;
  /** Where its own help says how to make what the form asks for. */
  docs: string;
}

export const PROVIDER_INFO: Readonly<Record<VaultProvider, ProviderInfo>> = {
  // No longer synced (macOS lets nothing list what Passwords keeps): never offered, `CONNECT_WAYS` has no way for it. Kept so a source
  // and logins from before still read as what they are, and can be let go.
  apple_passwords: { id: "apple_passwords", name: "Apple Passwords", mono: "AP", prefix: "apw", hub: false, machine: true, mac: true, writeback: false, edits: "none", deletes: false, jit: false, docs: "https://support.apple.com/guide/passwords/welcome/mac" },
  // Its CLI drops a login's passkey on any edit, so one it holds is never edited from here (VS-2B: `op_edit_unsafe_passkeys`).
  onepassword: { id: "onepassword", name: "1Password", mono: "1P", prefix: "1p", hub: true, machine: true, writeback: true, edits: "none", deletes: true, twoWay: "New and archived logins sync back. Edits stay in 1Password to protect passkeys.", jit: true, docs: "https://developer.1password.com/docs/service-accounts/get-started/" },
  bitwarden: { id: "bitwarden", name: "Bitwarden", mono: "BW", prefix: "bw", hub: true, machine: false, writeback: true, edits: "all", deletes: true, jit: true, docs: "https://bitwarden.com/help/personal-api-key/" },
  // Its CLI takes a password only on its argument list, so one is never sent (VS-2D: titles, added websites, creates, trash).
  proton_pass: { id: "proton_pass", name: "Proton Pass", mono: "PP", prefix: "pp", hub: true, machine: false, writeback: true, edits: "none", deletes: true, twoWay: "New and deleted logins sync back. Passwords stay in Proton Pass. New ones need a one-vault token.", jit: true, docs: "https://proton.me/support/pass" },
  // `ksm` takes a record's values only on its argument list, so Keeper is never written to (VS-2E): pull and live fetch.
  keeper: { id: "keeper", name: "Keeper", mono: "KP", prefix: "kp", hub: true, machine: false, writeback: false, edits: "none", deletes: false, jit: true, docs: "https://docs.keeper.io/en/keeperpam/secrets-manager/quick-start-guide" },
  // Dashlane's CLI reads a vault and never writes one (VS-2F): pull only, values fetched live where the hub syncs it.
  dashlane: { id: "dashlane", name: "Dashlane", mono: "DL", prefix: "dl", hub: true, machine: true, mac: true, writeback: false, edits: "none", deletes: false, jit: true, docs: "https://cli.dashlane.com/" },
  keepassxc: { id: "keepassxc", name: "KeePassXC", mono: "KX", prefix: "kpx", hub: false, machine: true, writeback: true, edits: "all", deletes: true, jit: false, docs: "https://keepassxc.org/docs/" },
};

/** The manager a synced item's name says it came from (`1p/github`), if any. */
export function providerOfName(name: string): VaultProvider | null {
  const at = name.indexOf("/");
  if (at <= 0 || at === name.length - 1) return null;
  const head = name.slice(0, at);
  return VAULT_PROVIDERS.find((p) => PROVIDER_INFO[p].prefix === head) ?? null;
}

/** How a source's sync stands (`VaultSourceStatus`): metadata and counts alone. */
export interface VaultSourceStatus {
  last_pull_at?: number;
  next_pull_at?: number;
  pull_behind_since?: number;
  missed_pulls: number;
  due_when_online: boolean;
  last_push_at?: number;
  pending_writebacks: number;
  failed_writebacks: number;
  conflict_count: number;
  item_count: number;
  last_error_code?: string;
  last_error_at?: number;
  active_node?: string;
  supports_writeback: boolean;
  consecutive_failures: number;
  halted: boolean;
  /** Something of it kept here cannot be read, whatever `last_error_code` tells. False of an older hub's, which says it by that code alone. */
  unread: boolean;
  /** The vaults its last pull could not open, or not by the name its filter has: until its next sync says otherwise, whatever is edited meanwhile. None of an older hub's, which does not say which. */
  lost_vaults: LostVault[];
}
/** A manager's vault a source synced and can open no more. `in_scope`: its filter names it, and nothing is pulled while it does. */
export interface LostVault {
  /** The manager's own id of it: "" where none is known, and then no sync can be told it is gone. */
  id: string;
  /** "" where none is known. */
  name: string;
  /** How many of its logins are kept here. */
  items: number;
  in_scope: boolean;
  /** Lost by that name alone: it opens still, as this. */
  renamed_to?: string;
}

/** One password manager the workspace syncs from, as the workspace row holds it. */
export interface VaultSource {
  id: string;
  provider: VaultProvider;
  label: string;
  mode: SyncModeKind;
  direction: SyncDirectionKind;
  schedule: SyncScheduleSpec;
  locality: SyncLocalityKind;
  machine_pool: string[];
  scope: { vaults: string[]; allow_domains: string[]; deny_domains: string[] };
  default_policy: PolicyMode;
  paused: boolean;
  has_credential: boolean;
  settings: Record<string, string>;
  node_settings: Record<string, Record<string, string>>;
  created_at?: number;
  status: VaultSourceStatus;
}

const num = (v: unknown): number => (typeof v === "number" && Number.isFinite(v) && v >= 0 ? v : 0);
const at = (v: unknown): number | undefined => (typeof v === "number" && Number.isFinite(v) && v > 0 ? v : undefined);
const strs = (v: unknown): string[] => (Array.isArray(v) ? v.filter((x): x is string => typeof x === "string" && x !== "") : []);
const strMap = (v: unknown): Record<string, string> => {
  const out: Record<string, string> = {};
  if (v && typeof v === "object" && !Array.isArray(v)) for (const [k, x] of Object.entries(v)) if (typeof x === "string") out[k] = x;
  return out;
};

export function scheduleOf(raw: unknown): SyncScheduleSpec {
  const o = raw && typeof raw === "object" ? (raw as Record<string, unknown>) : {};
  if (o.every === "manual" || o.every === "6h") return { every: o.every };
  const hour = typeof o.hour_utc === "number" && Number.isInteger(o.hour_utc) && o.hour_utc >= 0 && o.hour_utc <= 23 ? o.hour_utc : undefined;
  return hour === undefined ? { every: "daily" } : { every: "daily", hour_utc: hour };
}

export function sourceStatusOf(raw: unknown): VaultSourceStatus {
  const o = raw && typeof raw === "object" ? (raw as Record<string, unknown>) : {};
  const code = typeof o.last_error_code === "string" && /^[a-z0-9_]{1,40}$/.test(o.last_error_code) ? o.last_error_code : undefined;
  return {
    last_pull_at: at(o.last_pull_at),
    next_pull_at: at(o.next_pull_at),
    pull_behind_since: at(o.pull_behind_since),
    missed_pulls: num(o.missed_pulls),
    due_when_online: o.due_when_online === true,
    last_push_at: at(o.last_push_at),
    pending_writebacks: num(o.pending_writebacks),
    failed_writebacks: num(o.failed_writebacks),
    conflict_count: num(o.conflict_count),
    item_count: num(o.item_count),
    ...(code ? { last_error_code: code } : {}),
    last_error_at: at(o.last_error_at),
    ...(typeof o.active_node === "string" && o.active_node ? { active_node: o.active_node } : {}),
    supports_writeback: o.supports_writeback === true,
    consecutive_failures: num(o.consecutive_failures),
    halted: o.halted === true,
    unread: o.unread === true,
    lost_vaults: (Array.isArray(o.lost_vaults) ? o.lost_vaults : [])
      .filter((v): v is Record<string, unknown> => !!v && typeof v === "object")
      .map((v) => ({ id: typeof v.id === "string" ? v.id : "", name: typeof v.name === "string" ? v.name : "", items: num(v.items), in_scope: v.in_scope === true, ...(typeof v.renamed_to === "string" && v.renamed_to ? { renamed_to: v.renamed_to } : {}) })),
  };
}

/** One source as the workspace row holds it, read; null for one of a newer side's (an unknown manager) or malformed. */
export function sourceOf(raw: unknown): VaultSource | null {
  if (!raw || typeof raw !== "object") return null;
  const o = raw as Record<string, unknown>;
  const id = typeof o.id === "string" && /^vs_[a-z0-9]{1,32}$/.test(o.id) ? o.id : "";
  if (!id || !isVaultProvider(o.provider)) return null;
  const scope = o.scope && typeof o.scope === "object" ? (o.scope as Record<string, unknown>) : {};
  const nodeSettings: Record<string, Record<string, string>> = {};
  if (o.node_settings && typeof o.node_settings === "object") for (const [n, m] of Object.entries(o.node_settings)) nodeSettings[n] = strMap(m);
  return {
    id,
    provider: o.provider,
    label: typeof o.label === "string" && o.label.trim() ? o.label : PROVIDER_INFO[o.provider].name,
    mode: o.mode === "jit_metadata" ? "jit_metadata" : "mirror",
    direction: o.direction === "two_way" ? "two_way" : "pull_only",
    schedule: scheduleOf(o.schedule),
    locality: o.locality === "hub" ? "hub" : "machine_pool",
    machine_pool: strs(o.machine_pool),
    scope: { vaults: strs(scope.vaults), allow_domains: strs(scope.allow_domains), deny_domains: strs(scope.deny_domains) },
    default_policy: o.default_policy === "blanket" ? "blanket" : "ask_each_time",
    paused: o.paused === true,
    has_credential: o.has_credential === true,
    settings: strMap(o.settings),
    node_settings: nodeSettings,
    ...(at(o.created_at) ? { created_at: at(o.created_at) } : {}),
    status: sourceStatusOf(o.status),
  };
}

/** The workspace row's `vault_sources`, read: each well formed, sorted by label then id. */
export function sourcesOf(raw: unknown): VaultSource[] {
  return (Array.isArray(raw) ? raw : [])
    .map(sourceOf)
    .filter((s): s is VaultSource => !!s)
    .sort((a, b) => a.label.localeCompare(b.label) || a.id.localeCompare(b.id));
}

/** How a source stands, in one word a status cell shows. */
export type SourceHealth = "synced" | "never" | "behind" | "halted" | "held" | "unread" | "paused" | "failing" | "conflicts" | "pending";
/**
 * Whether the hub holds a mass removal: more than four in five of the source's logins (20 or more) were missing at its last
 * pull, so none was let go. The pull itself went well: the hub says so by this code alone, with `halted` false and no
 * failures (`vault_sync.rs`), and the next sync that is told to goes through with it.
 */
export const massHeld = (s: Pick<VaultSource, "status">): boolean => s.status.last_error_code === "mass_tombstone_guard";
/** A lost vault as the source's page settles it: `ids`, every one of its name where the source's filter names it, as that is let go whole. */
export interface LostVaultRow {
  name: string;
  ids: string[];
  items: number;
  /**
   * What lets its logins go: a sync that says it is gone, or its name taken out of the filter first. `none` where only the
   * filter's own field settles it: no other name would be left there (with none, every vault is synced), or it is there by
   * another name. `access` where its access given back alone does: no id tells it from another.
   */
  by: "sync" | "filter" | "none" | "access";
  /** What it is called now, where it opens still: never one to let go. */
  renamed_to?: string;
}
/**
 * Whether source `s` lost vaults and no sync has said otherwise since. An edit, or a new credential, lifts its hold and
 * opens nothing by itself: it is as it was until it syncs, never `Synced`.
 */
export const lostTold = (s: Pick<VaultSource, "status">): boolean => s.status.last_error_code === "share_not_found" && s.status.lost_vaults.length > 0;
/** The vaults the hub says source `s` lost, each to be settled by its owner, as its filter is now; none once anything else is what is wrong. */
export function lostVaults(s: Pick<VaultSource, "status" | "scope">): LostVaultRow[] {
  if (!lostTold(s)) return [];
  const rows: LostVaultRow[] = [];
  // By name, those the filter named: let go whole, by the one name.
  const named = new Map<string, LostVaultRow>();
  for (const v of s.status.lost_vaults) {
    const others = withoutVault(s.scope.vaults, v.name);
    // Its name taken out since, one renamed or with nothing kept has nothing left to settle.
    if (v.in_scope && others.length === s.scope.vaults.length && (v.renamed_to || !v.items)) continue;
    const ids = v.id ? [v.id] : [];
    const same = v.in_scope ? named.get(vaultKey(v.name)) : undefined;
    if (same) {
      same.ids.push(...ids);
      same.items += v.items;
      if (v.renamed_to && !same.renamed_to) Object.assign(same, { by: "none", renamed_to: v.renamed_to });
      continue;
    }
    const by = v.renamed_to ? "none" : !v.in_scope || !s.scope.vaults.length ? (v.id ? "sync" : "access") : others.length ? "filter" : "none";
    const row: LostVaultRow = { name: v.name, ids, items: v.items, by, ...(v.renamed_to ? { renamed_to: v.renamed_to } : {}) };
    rows.push(row);
    if (v.in_scope) named.set(vaultKey(v.name), row);
  }
  return rows;
}
/** As the hub tells one name of a vault from another: ASCII's case and the spaces around it aside, and no other letter's (`Équipe` is not `équipe`). */
const vaultKey = (name: string): string => name.trim().replace(/[A-Z]/g, (c) => c.toLowerCase());
const sameVault = (a: string, b: string): boolean => vaultKey(a) === vaultKey(b);
/** A filter's names without `name`, however it is written there. */
export const withoutVault = (names: readonly string[], name: string): string[] => names.filter((n) => !sameVault(n, name));
/** `1 login`, `12 logins`. */
export const loginsWords = (n: number): string => `${n} ${n === 1 ? "login" : "logins"}`;
/**
 * Whether the hub could not read or keep something of the source's here: a login's sync, a change owed, or the vault. A pull
 * that ran past a login it could not read says so until one reads it: by this code, or beside another's, as a change its
 * manager refused in the same run takes the one code there is (`unread`; an older hub's says the code alone).
 */
export const storeFailed = (s: Pick<VaultSource, "status">): boolean => s.status.unread || s.status.last_error_code === "store_failed";
/**
 * Whether a login the hub could not read may be of source `s`, by the hub's own rule (`may_be_of`, `keys/synced.rs`): it names
 * that source, or names none and is of the same manager, or of none known. The one test of it: what a source counts and what
 * its page lists are the same logins.
 */
export const unreadMayBeOf = (e: Pick<VaultEntry, "source_id" | "provider" | "provenance_unread">, s: Pick<VaultSource, "id" | "provider">): boolean =>
  e.provenance_unread === true && (e.source_id ? e.source_id === s.id : !e.provider || e.provider === s.provider);
/** How many logins the hub could not read may be of each source, by its id (`unreadMayBeOf`); a source with none is not in it. */
export function unreadBySource(entries: readonly Pick<VaultEntry, "source_id" | "provider" | "provenance_unread">[], sources: readonly Pick<VaultSource, "id" | "provider">[]): ReadonlyMap<string, number> {
  const unread = entries.filter((e) => e.provenance_unread);
  return new Map(sources.map((s) => [s.id, unread.filter((e) => unreadMayBeOf(e, s)).length] as const).filter(([, n]) => n > 0));
}
/**
 * Whether source `s` was changed since a sync of it failed, and none has gone through yet: a new credential or another filter
 * lifts its hold and proves nothing. A sync that goes well clears the code, so one still there is not over.
 */
const unproven = (s: Pick<VaultSource, "status">): boolean =>
  !!s.status.last_error_code && !s.status.halted && !s.status.consecutive_failures && !s.status.failed_writebacks && !s.status.pending_writebacks;
/** The one word a source's status row says: the worst of what stands (never `Synced` beside a conflict, nor before a sync has gone through since one failed). */
export function sourceHealth(s: VaultSource): SourceHealth {
  if (s.paused) return "paused";
  if (massHeld(s)) return "held";
  if (s.status.halted || misplacedTo(s) || lostTold(s)) return "halted";
  if (storeFailed(s)) return "unread";
  if (s.status.pull_behind_since || s.status.due_when_online) return "behind";
  if (s.status.consecutive_failures > 0 || s.status.failed_writebacks > 0) return "failing";
  if (s.status.conflict_count > 0) return "conflicts";
  if (!s.status.last_pull_at) return "never";
  if (s.status.pending_writebacks > 0) return "pending";
  // One moved to where its manager runs is no longer in the wrong place, and has yet to sync there.
  if (unproven(s)) return s.status.last_error_code === "locality_mismatch" ? "never" : "failing";
  return "synced";
}
export const HEALTH_WORDS: Readonly<Record<SourceHealth, string>> = {
  conflicts: "Conflicts",
  pending: "Sending changes",
  synced: "Synced",
  never: "Not synced yet",
  behind: "Behind",
  halted: "Action needed",
  held: "Mass removal held",
  unread: "Pill Vault can't be read",
  paused: "Paused",
  failing: "Retrying",
};

/** How long ago, as a chip says it: `now`, `12m ago`, `3h ago`, `2d ago`. */
export function agoShort(then: number | undefined, now: number): string {
  if (!then) return "";
  const s = Math.max(0, (now - then) / 1000);
  if (s < 60) return "now";
  if (s < 3600) return `${Math.round(s / 60)}m ago`;
  if (s < 86_400) return `${Math.round(s / 3600)}h ago`;
  return `${Math.round(s / 86_400)}d ago`;
}
/** How long, as a chip says it: `40m`, `5h`, `2d`. */
export function spanShort(ms: number): string {
  const s = Math.max(0, ms / 1000);
  if (s < 3600) return `${Math.max(1, Math.round(s / 60))}m`;
  if (s < 86_400) return `${Math.round(s / 3600)}h`;
  return `${Math.round(s / 86_400)}d`;
}

/** One status token: its words and its tone (`fault` in the fault colour, `ok` in the text colour, else quiet). */
export interface SourceToken {
  key: string;
  words: string;
  tone?: "fault" | "ok" | "quiet";
}

/**
 * A source's status as separate tokens, never a sentence and never two facts in one chip: its items, when it was last
 * pulled, how long a pull has waited, what waits to be written back or failed, its conflicts, and Paused or Action
 * needed. The list's row and the source's page both draw these.
 */
export function sourceTokens(s: VaultSource, now: number): SourceToken[] {
  const st = s.status;
  const out: SourceToken[] = [];
  out.push({ key: "items", words: loginsWords(st.item_count) });
  if (s.paused) out.push({ key: "paused", words: "Paused", tone: "quiet" });
  if (st.halted || lostTold(s)) out.push({ key: "halted", words: "Action needed", tone: "fault" });
  const behind = st.pull_behind_since;
  if (behind && !s.paused) out.push({ key: "behind", words: `Behind ${spanShort(now - behind)}`, tone: "fault" });
  else if (st.due_when_online && !s.paused) out.push({ key: "behind", words: "Due when online", tone: "fault" });
  if (st.last_pull_at) out.push({ key: "pulled", words: agoShort(st.last_pull_at, now), tone: "quiet" });
  else if (!st.halted) out.push({ key: "pulled", words: "Not synced yet", tone: "quiet" });
  if (st.pending_writebacks) out.push({ key: "pending", words: `${st.pending_writebacks} pending` });
  if (st.failed_writebacks) out.push({ key: "failed", words: `${st.failed_writebacks} failed`, tone: "fault" });
  if (st.conflict_count) out.push({ key: "conflicts", words: `${st.conflict_count} ${st.conflict_count === 1 ? "conflict" : "conflicts"}`, tone: "fault" });
  return out;
}

/** A schedule as a segmented control and a status cell say it. */
export function scheduleWords(s: SyncScheduleSpec): string {
  if (s.every === "manual") return "Manual";
  if (s.every === "6h") return "Every 6h";
  return s.hour_utc === undefined ? "Daily" : `Daily ${String(s.hour_utc).padStart(2, "0")}:00 UTC`;
}

/** A sync error's code (`machine_away`) in plain words; never the code itself. */
export const SYNC_ERROR_WORDS: Readonly<Record<string, string>> = {
  bad_credential: "Sign-in refused",
  needs_permission: "Permission needed",
  not_yet_implemented: "Not supported yet",
  source_key_missing: "Key missing",
  credential_missing: "Credential missing",
  credential_incomplete: "Credential incomplete",
  machine_away: "Machine offline",
  machine_went_away: "Machine went offline",
  provider_locked: "Manager locked",
  provider_missing: "Manager not found",
  provider_unavailable: "Manager not reachable",
  provider_error: "Manager error",
  apple_passwords_removed: "No longer supported",
  invalid: "Check its settings",
  not_found: "Not found",
  read_only: "Read only",
  timed_out: "Timed out",
  timeout: "Timed out",
  mass_tombstone_guard: "Mass removal held",
  // Said by how many logins it is, where the list has them (`sourceErrorWords`).
  store_failed: "Pill Vault can't be read",
  // Said by its manager's own rule wherever the source is known (`sourceErrorWords`).
  locality_mismatch: "Wrong place to sync",
  already_running: "Already syncing",
  rate_limited: "Rate limited",
  network: "Network error",
  server_unreachable: "Server not reachable",
  server_url_https_required: "Server URL must use HTTPS",
  kdbx_inconsistent: "Database could not be saved safely",
  // A change its manager would not take, whenever it is sent: said as what does not go back. (Apple's is no longer sent: a row kept from before may hold it.)
  op_edit_unsafe_passkeys: "Edit could remove a passkey",
  apw_password_only_writeback: "Only passwords sync back",
  pass_cli_cannot_write_notes: "Notes can't sync back",
  pass_cli_cannot_update_secret_fields: "Passwords and notes can't sync back",
  pass_cli_cannot_remove_urls: "Removing websites can't sync back",
  url_with_comma: "Website addresses can't contain commas",
  // A login its manager was asked for and could not tell: its vault is not the token's any more, or two vaults hold it.
  share_not_found: "Vault access changed",
  // The one vault its settings name is none of the token's.
  unknown_vault: "Vault access changed",
  ambiguous_item_id: "Duplicate login ID",
  // Its manager answered, but not with every login it has: one not among them may be there all the same.
  pull_incomplete: "Not every login could be read",
};
/**
 * The hub's words for why a source is not disconnected with its logins kept (`KEEP_LOGINS_UNREAD`, `pill-proto`): known by
 * them, so a screen says it in its own language.
 */
export const KEEP_LOGINS_UNREAD = "Part of a login can't be read, so Pill can't tell if it was already deleted. Nothing was changed. Turn off Keep its logins to disconnect anyway.";
export function syncErrorWords(code: string | undefined): string {
  if (!code) return "";
  return Object.hasOwn(SYNC_ERROR_WORDS, code) ? SYNC_ERROR_WORDS[code]! : "Sync error";
}
/**
 * What else is wrong with a source that has something unread: how it would stand without that, and why. Null where it would be
 * at no fault: a change refused and still tried again is among those that wait (`pending_writebacks`).
 */
export function faultBesideUnread(s: VaultSource): { words: string; why: string } | null {
  const why = syncErrorWords(s.status.last_error_code);
  if (sourceHealth(s) !== "unread" || !why || s.status.last_error_code === "store_failed") return null;
  const health = sourceHealth({ ...s, status: { ...s.status, unread: false } });
  if (health !== "behind" && health !== "failing") return null;
  const n = s.status.failed_writebacks;
  const ofChange = health === "failing" && n > 0 && s.status.consecutive_failures === 0;
  return { words: ofChange ? `${n} ${n === 1 ? "change" : "changes"} not sent` : HEALTH_WORDS[health], why };
}
/** Where a manager syncs, when it is not where `s` is kept: the hub, or the owner's machines; null when it is, or for one that runs on both. */
const placeWanted = (s: Pick<VaultSource, "provider" | "locality">): SyncLocalityKind | null => {
  const info = PROVIDER_INFO[s.provider];
  if (s.locality === "hub") return info.hub ? null : "machine_pool";
  return info.machine ? null : "hub";
};
/**
 * Where a source must move before it can sync, or null. Only on the hub's own word (`locality_mismatch`): a hub that
 * says nothing of it is never second-guessed. The code outlives an edit that lifts the hold and leaves it where it is (on
 * an older hub, any), and is over once the source stands where its manager runs.
 */
export const misplacedTo = (s: Pick<VaultSource, "provider" | "locality" | "status">): SyncLocalityKind | null => (s.status.last_error_code === "locality_mismatch" ? placeWanted(s) : null);
/** Holds the place of words not known yet: a line as high as theirs, that says nothing. */
const WORDS_SOON = "\u00a0";
/**
 * A source's error in plain words: one kept where its manager does not run says where it does, one with logins not read how
 * many (`unread`: `unreadBySource`; null while the list is on its way, and nothing is said until it is in). `code`: a sync's own
 * answer, before the row says it; left out, what stands first of the source (`sourceHealth`).
 */
export function sourceErrorWords(s: VaultSource, code: string | undefined = sourceHealth(s) === "unread" ? "store_failed" : s.status.last_error_code, unread: number | null = 0): string {
  if (code === "store_failed" && unread === null) return WORDS_SOON;
  if (code === "store_failed" && unread) return `${unread} ${unread === 1 ? "login" : "logins"} can't be read`;
  const to = code === "locality_mismatch" ? placeWanted(s) : null;
  if (!to) return syncErrorWords(code);
  return to === "hub" ? "Only syncs in the cloud" : PROVIDER_INFO[s.provider].mac ? "Only syncs on a Mac" : "Only syncs on a machine";
}
/**
 * The change that moves a source to where its manager runs (`vault.source_update`), or none once it is there. To the
 * hub, its place alone: the machines it named do no harm there. To machines, those picked, with each one's database
 * (`paths`, KeePassXC's), and never live fetch, which only the hub does.
 */
export function moveSource(now: VaultSource, to: SyncLocalityKind, pool: readonly string[] = [], paths: Readonly<Record<string, string>> = {}): Partial<Pick<VaultSource, "locality" | "machine_pool" | "node_settings" | "mode">> {
  if (now.locality === to) return {};
  if (to === "hub") return { locality: "hub" };
  const own = Object.fromEntries(pool.map((n) => [n, { ...(now.node_settings[n] ?? {}), ...(paths[n]?.trim() ? { database_path: paths[n]!.trim() } : {}) }]));
  return { locality: "machine_pool", machine_pool: [...pool], node_settings: pruneNodeSettings(own, pool), ...(now.mode === "mirror" ? {} : { mode: "mirror" as const }) };
}
/**
 * What a sync came to, as a toast says it: `12 pulled`, `12 pulled, 3 removed`, `4 pushed, 1 not sent`. What left the vault is
 * always said, never only what came in.
 */
export function syncedWords(output: unknown, mode: "pull" | "push" | "both" = "both"): string {
  const o = (output && typeof output === "object" ? output : {}) as Record<string, unknown>;
  const pushed = num(o.pushed);
  return [
    mode === "push" ? "" : `${num(o.pulled)} pulled`,
    num(o.tombstoned) ? `${num(o.tombstoned)} removed` : "",
    mode === "push" || pushed ? `${pushed} pushed` : "",
    num(o.failed) ? `${num(o.failed)} not sent` : "",
  ]
    .filter(Boolean)
    .join(", ");
}
/** A sync's answer that is no fault of anything (one already running): said quietly. */
export const syncErrorQuiet = (code: string | undefined): boolean => code === "already_running";

/** A schedule changed to run `every`: a daily one keeps the hour it had. */
export function scheduleWith(prev: SyncScheduleSpec, every: SyncEvery): SyncScheduleSpec {
  return every === "daily" && prev.hour_utc !== undefined ? { every, hour_utc: prev.hour_utc } : { every };
}

/** Each pool machine's own settings, of the machines still in `pool` alone, none left empty (`VaultSource::check`). */
export function pruneNodeSettings(nodeSettings: Readonly<Record<string, Record<string, string>>>, pool: readonly string[]): Record<string, Record<string, string>> {
  const out: Record<string, Record<string, string>> = {};
  for (const [node, settings] of Object.entries(nodeSettings)) {
    if (!pool.includes(node)) continue;
    const kept = Object.fromEntries(Object.entries(settings).filter(([, v]) => v !== ""));
    if (Object.keys(kept).length) out[node] = kept;
  }
  return out;
}

/**
 * Whether a way to connect writes back at all: never Bitwarden's Secrets Manager (its CLI takes a value only on its argument
 * list), nor a manager whose CLI only reads, nor one no way connects any more (`w` null).
 */
export const wayWritesBack = (p: VaultProvider, w: ConnectWay | null): boolean => PROVIDER_INFO[p].writeback && w !== null && w !== "bw_secrets";

/**
 * Whether a source is read only, never written back: by its manager or the way it connects, or once it ran and said it
 * writes nothing back (`status.supports_writeback` after a pull).
 */
export function directionLocked(s: VaultSource): boolean {
  if (!wayWritesBack(s.provider, wayOfSource(s))) return true;
  return !!s.status.last_pull_at && !s.status.supports_writeback;
}
/** Whether its changes here are written back: two-way, and not locked read only. */
export const sourceWritesBack = (s: VaultSource | null | undefined): boolean => !!s && s.direction === "two_way" && !directionLocked(s);

/** What Edit password may change on a login of `s`: a change its manager would refuse is never offered here. */
export const loginEdits = (s: VaultSource | null | undefined): ProviderInfo["edits"] => (s && sourceWritesBack(s) && s.mode !== "jit_metadata" ? PROVIDER_INFO[s.provider].edits : "none");
/** Whether deleting a login of `s` here deletes it in its manager too. */
export const loginDeletes = (s: VaultSource | null | undefined): boolean => !!s && sourceWritesBack(s) && PROVIDER_INFO[s.provider].deletes;
/**
 * Whether a login its manager deleted can be made there again as it is here. Apple Passwords, were it written back to, takes a
 * username and a password alone: never one with a one-time code key.
 */
export const remakes = (s: VaultSource, e: Partial<Pick<VaultEntry, "kind" | "meta">>): boolean => s.provider !== "apple_passwords" || !(e.meta && (e.meta as PasswordMeta).has_totp === true);
/** Whether Pill's version of a conflicted login can go back: over the manager's own where it takes edits, or made again where it is gone. */
export const conflictPushes = (s: VaultSource | null | undefined, e: Partial<Pick<VaultEntry, "upstream_deleted" | "kind" | "meta">>): boolean =>
  !!s && sourceWritesBack(s) && (e.upstream_deleted === true ? remakes(s, e) : PROVIDER_INFO[s.provider].edits !== "none");
/** How a login of `s` syncs, in the words its source's Direction uses; one whose edits stay in its manager goes back only as it is deleted. */
export const loginDirection = (s: VaultSource | null | undefined, e: Pick<VaultEntry, "read_only">): string =>
  e.read_only || !sourceWritesBack(s) ? "Pull only" : loginEdits(s) !== "none" ? "Two-way" : loginDeletes(s) ? "Deletes only" : "Pull only";

/** Whether Disconnect may keep its items as the owner's own: never a live-fetch source's, whose values were never here. */
export const keepItemsAllowed = (s: VaultSource): boolean => s.mode !== "jit_metadata";

/** A synced item's state as its chip says it; "" for one synced and well. */
export const SYNC_STATE_WORDS: Readonly<Record<SyncState, string>> = {
  synced: "",
  pending: "Pending",
  conflict: "Conflict",
  // Deleted there, or let go by its source's scope: said the same.
  tombstoned: "No longer in source",
  failed: "Failed",
};
/** In its place, for one whose state the hub could not read (`provenance_unread`): a fault, not a doubt, as it is used by no one till then. */
export const SYNC_UNREAD_WORDS = "Can't be read";
/** Whether an entry came from a password manager, its source known or not. */
export const fromManager = (e: Pick<VaultEntry, "source_id" | "provenance_unread">): boolean => !!e.source_id || e.provenance_unread === true;

// ---- One an agent made, and its earlier versions (AVW-1, AVW-2) ----

const PROJECT_ID = /^prj_[0-9A-HJKMNP-TV-Z]{26}$/;
const THREAD_ID = /^thr_[0-9A-HJKMNP-TV-Z]{26}$/;
const idOf = (raw: unknown, shape: RegExp): string | null => (typeof raw === "string" && shape.test(raw) ? raw : null);
const timeOf = (raw: unknown): number | null => (typeof raw === "number" && Number.isFinite(raw) && raw > 0 ? raw : null);
const versionOf = (raw: unknown): number | null => (typeof raw === "number" && Number.isSafeInteger(raw) && raw > 0 ? raw : null);
const authorOf = (raw: unknown): SecretAuthor | null => (raw === "agent" || raw === "owner" ? raw : null);

/** Who reaches a secret, read: null for a word this app does not know. */
export function ownerOf(raw: unknown): SecretOwner | null {
  if (raw === "workspace" || raw === "home") return raw;
  return typeof raw === "string" && raw.startsWith("project:") && PROJECT_ID.test(raw.slice(8)) ? (raw as SecretOwner) : null;
}
/** The project a secret is kept for; null for the workspace's and Home's. */
export const ownerProject = (owner: SecretOwner | null | undefined): string | null => (owner?.startsWith("project:") ? owner.slice(8) : null);

/** Who made an entry of `secrets.list`, who wrote it last, who reaches it and how many earlier versions it has, read. */
export function authorshipOf(raw: Readonly<Record<string, unknown>>): Partial<VaultEntry> {
  const out: Partial<VaultEntry> = {};
  if (raw.origin === "agent") {
    out.origin = "agent";
    const thread = idOf(raw.created_by_thread, THREAD_ID);
    const project = idOf(raw.created_by_project, PROJECT_ID);
    const made = timeOf(raw.created_at);
    const by = authorOf(raw.updated_by_kind);
    const byThread = idOf(raw.updated_by_thread, THREAD_ID);
    const updated = timeOf(raw.updated_at);
    if (thread) out.created_by_thread = thread;
    if (project) out.created_by_project = project;
    if (made) out.created_at = made;
    if (by) out.updated_by_kind = by;
    if (byThread) out.updated_by_thread = byThread;
    if (updated) out.updated_at = updated;
  }
  const owner = ownerOf(raw.owner);
  if (owner) out.owner = owner;
  const count = versionOf(raw.history_count);
  if (count) out.history_count = count;
  return out;
}

/** A `secret.history` answer, read, newest first; one of a shape this app does not know is left out. */
export function historyOf(answer: unknown): SecretHistoryVersion[] {
  const list = (answer as { versions?: unknown } | null)?.versions;
  const out: SecretHistoryVersion[] = [];
  for (const raw of Array.isArray(list) ? list : []) {
    if (!raw || typeof raw !== "object") continue;
    const o = raw as Record<string, unknown>;
    const version = versionOf(o.version);
    if (!version) continue;
    out.push({
      version,
      set_at: timeOf(o.set_at) ?? 0,
      kind: kindOf(o.kind),
      label: typeof o.label === "string" && o.label ? o.label : null,
      meta: (o.meta && typeof o.meta === "object" ? o.meta : null) as SecretMeta,
      by_kind: authorOf(o.by_kind) ?? "owner",
      by_thread: idOf(o.by_thread, THREAD_ID),
      by_project: idOf(o.by_project, PROJECT_ID),
    });
  }
  return out.sort((a, b) => b.version - a.version);
}

/** One thing said of a version: what it is called, and its words. */
export interface VersionFact {
  name: string;
  words: string;
}
type Told = Pick<VaultEntry, "kind" | "label" | "meta">;
/** What a version's safe metadata says, each under its own name; "" where it says nothing. */
function toldOf(e: Told): VersionFact[] {
  const m = (e.meta ?? {}) as Record<string, unknown>;
  const text = (k: string) => (typeof m[k] === "string" ? (m[k] as string) : "");
  const like: VaultEntry = { name: "", kind: e.kind, label: e.label ?? null, meta: e.meta ?? null };
  return [
    { name: "Name", words: e.label ?? "" },
    { name: "Issuer", words: e.kind === "totp" ? text("issuer") : "" },
    // A code's own account: never its issuer standing in for one.
    { name: e.kind === "password" ? "Username" : e.kind === "card" ? "Card" : "Account", words: e.kind === "totp" ? text("account") : entryFacts(like).account },
    { name: "Websites", words: e.kind === "password" ? entryHosts(like).join(", ") : "" },
    { name: "Fields", words: strs(m.field_keys).join(", ") },
  ];
}
/** What of an earlier version's safe metadata is not as it is now, by name. Nothing for one that differs in its value alone. */
export function versionDiffers(was: Told, now: Told): VersionFact[] {
  const today = toldOf(now);
  return toldOf(was).filter((f, i) => f.words && f.words !== today[i]!.words);
}
/**
 * The names of what stands now and an earlier version has none of: restoring it takes them away. `said`: how a name of
 * Pill's own is drawn. A field's is its owner's, kept as they wrote it, though it be a word Pill has too.
 */
export function versionRemoves(was: Told, now: Told, said: (name: string) => string = (name) => name): string[] {
  const then = toldOf(was);
  const m = (e: Told) => (e.meta ?? {}) as Record<string, unknown>;
  const keys = strs(m(was).field_keys);
  return [
    ...toldOf(now).filter((f, i) => f.name !== "Fields" && f.words && !then[i]!.words).map((f) => said(f.name)),
    ...strs(m(now).field_keys).filter((k) => !keys.includes(k)),
    ...(m(now).has_totp === true && m(was).has_totp !== true ? [said("One-time code")] : []),
  ];
}

/**
 * The line these go out on: the app's own, which adds this screen's unlock (`settings_token`) to each while a Vault
 * password is on, and says the vault shut where the hub does.
 */
export interface VaultLine<A> {
  read(name: string, args: Record<string, unknown>): Promise<unknown>;
  send(name: string, args: Record<string, unknown>): A;
}
/** The earlier versions kept of a secret, newest first. */
export const readSecretHistory = async (line: Pick<VaultLine<unknown>, "read">, args: SecretHistoryArgs): Promise<SecretHistoryVersion[]> => historyOf(await line.read(SECRET_HISTORY_READ, { name: args.name }));
/** Puts an earlier version of a secret back. */
export const restoreSecretVersion = <A>(line: Pick<VaultLine<A>, "send">, args: SecretRestoreVersionArgs): A => line.send("secret.restore_version", { name: args.name, version: args.version });
/** Says who reaches a secret. */
export const setSecretOwner = <A>(line: Pick<VaultLine<A>, "send">, args: SecretSetOwnerArgs): A => line.send("secret.set_owner", { name: args.name, owner: args.owner });

// ---- The vault list's search and filter ----

/** What the list is filtered to: every entry, those agents made, a kind of them, the conflicted, or one source's. */
export type VaultFilter = "all" | "agent" | "cards" | "passwords" | "codes" | "api_keys" | "conflicts" | `conflicts:${string}` | `source:${string}`;

/** A login's hosts: its own `domains`, else those of its addresses. */
export function entryHosts(e: VaultEntry): string[] {
  const m = (e.meta ?? {}) as Record<string, unknown>;
  const domains = strs(m.domains);
  if (domains.length) return domains;
  const urls = [...strs(m.urls), ...(typeof m.url === "string" && m.url ? [m.url] : [])];
  const out: string[] = [];
  for (const u of urls) {
    try {
      const host = new URL(u.includes("://") ? u : `https://${u}`).hostname.replace(/^www\./, "");
      if (host && !out.includes(host)) out.push(host);
    } catch {
      /* not an address */
    }
  }
  return out;
}

/**
 * A login's addresses whole, as two versions of one are compared: each as a browser reads it (`GitHub.com` is
 * `https://github.com/`), said once, in one order whatever order its manager keeps. As the hub keeps one (`normalize_url`), without a name,
 * password, query or fragment: none of those is ever shown. One that is no address stays as typed.
 */
export function entryAddresses(e: Pick<VaultEntry, "meta">): string[] {
  const m = (e.meta ?? {}) as Record<string, unknown>;
  const whole = (u: string): string => {
    try {
      const at = new URL(u.includes("://") ? u : `https://${u}`);
      at.username = at.password = at.search = at.hash = "";
      return at.href;
    } catch {
      return u;
    }
  };
  return [...new Set([...strs(m.urls), ...(typeof m.url === "string" && m.url ? [m.url] : [])].map(whole))].sort();
}

/** Whether an entry has a one-time code: a code of its own, or a login that carries one. */
export const entryHasCode = (e: VaultEntry): boolean => e.kind === "totp" || (e.kind === "password" && ((e.meta ?? {}) as PasswordMeta).has_totp === true);

/** Whether an entry falls under a filter chip. */
export function entryInFilter(e: VaultEntry, f: VaultFilter): boolean {
  switch (f) {
    case "all":
      return true;
    case "agent":
      return e.origin === "agent";
    case "cards":
      return e.kind === "card";
    case "passwords":
      return e.kind === "password";
    case "codes":
      return entryHasCode(e);
    case "api_keys":
      return e.kind === "api_key" || e.kind === "generic";
    case "conflicts":
      return e.sync_state === "conflict";
    default:
      if (f.startsWith("conflicts:")) return e.sync_state === "conflict" && e.source_id === f.slice(10);
      return f.startsWith("source:") && e.source_id === f.slice(7);
  }
}

/** The words an entry is found by: its name, label, username, issuer and account, addresses and hosts. Lower case. */
export function entrySearchText(e: VaultEntry): string {
  const m = (e.meta ?? {}) as Record<string, unknown>;
  const bits = [e.name, e.label ?? "", typeof m.username === "string" ? m.username : "", typeof m.url === "string" ? m.url : "", ...strs(m.urls), ...entryHosts(e), typeof m.issuer === "string" ? m.issuer : "", typeof m.account === "string" ? m.account : "", typeof m.cardholder === "string" ? m.cardholder : "", typeof m.last4 === "string" ? m.last4 : ""];
  return bits.join("\n").toLowerCase();
}

// ---- What the vault's own screens say of an entry and a source (VS-3R): words and counts alone ----

/** A tab of the vault's list that holds entries: all of them, or one family. */
export type VaultTab = "all" | "passwords" | "cards" | "keys";
/** Whether an entry stands under a tab. Keys: API keys, one-time codes kept alone, custom and plain secrets. */
export function entryInTab(e: Pick<VaultEntry, "kind">, tab: VaultTab): boolean {
  if (tab === "all") return true;
  const family = e.kind === "password" ? "passwords" : e.kind === "card" ? "cards" : "keys";
  return family === tab;
}

/**
 * What an entry is called: its label; with none, a synced one's own last part (`1p/work/github` is `github`), any
 * other its name as it was typed. A name is what an agent asks for it by, never what a person reads.
 */
export function entryTitle(e: Pick<VaultEntry, "name" | "label" | "source_id" | "provider">): string {
  if (e.label) return e.label;
  return e.source_id || e.provider ? (e.name.split("/").filter(Boolean).pop() ?? e.name) : e.name;
}

/** An entry's facts as a list shows them, each its own column: whose or which (`account`), then where or until when. */
export interface EntryFacts {
  account: string;
  detail: string;
  /** It carries a one-time code. */
  code: boolean;
}
export function entryFacts(e: VaultEntry): EntryFacts {
  const m = (e.meta ?? {}) as Record<string, unknown>;
  const text = (k: string) => (typeof m[k] === "string" ? (m[k] as string) : "");
  switch (e.kind) {
    case "password":
      return { account: text("username"), detail: entryHosts(e)[0] ?? "", code: entryHasCode(e) };
    case "card": {
      const c = cardMetaOf(e.meta);
      return { account: c ? cardLabel(c) : "", detail: c ? expiryText(c) : "", code: false };
    }
    case "totp":
      return { account: text("account") || text("issuer"), detail: KIND_NAMES.totp, code: false };
    // "Secret" is the list's own name: a plain one says nothing more, every other kind says itself.
    case "generic":
      return { account: "", detail: "", code: false };
    default:
      return { account: "", detail: KIND_NAMES[e.kind], code: false };
  }
}
/** An entry's one line under its name where there is room for one (a phone's row): whose it is, else where. */
export const entryLine = (e: VaultEntry): string => ((f) => f.account || f.detail)(entryFacts(e));
/** Entries as a person looks for them: by what they are called, case and accents aside. */
export const byTitle = (a: VaultEntry, b: VaultEntry): number => entryTitle(a).localeCompare(entryTitle(b), undefined, { sensitivity: "base", numeric: true }) || a.name.localeCompare(b.name);

/** The one thing a source waits on its owner for, and what a press does about it. */
export interface SourceNeed {
  source: VaultSource;
  words: string;
  act: "credential" | "conflicts" | "move" | "review";
}
/** A failure is the owner's to look at once it kept failing; before that the hub tries again by itself. */
const FAILS_SHOWN = 3;
const DAY_MS = 86_400_000;
/**
 * What `s` needs of its owner, or null: a mass removal held, a sync held until something is done, what could not be read here
 * (`unread`: how many of its logins, `unreadBySource`), a login changed on both sides, changes its manager would not take, or a
 * pull that has waited over a day. A paused source needs nothing, nor does one that will be tried again soon, but for what
 * could not be read here: that is said at once.
 */
export function sourceNeed(s: VaultSource, now: number, unread: number | null = 0): SourceNeed | null {
  const st = s.status;
  if (s.paused) return null;
  const said = sourceErrorWords(s, undefined, unread);
  // The hub never halts for it (the pull went well), so it is read by its code: else the source would read Synced.
  if (massHeld(s)) return { source: s, words: said, act: "review" };
  if (misplacedTo(s)) return { source: s, words: said, act: "move" };
  if (st.halted || lostTold(s)) return { source: s, words: said || HEALTH_WORDS.halted, act: credentialFixes(s) ? "credential" : "review" };
  // Before a conflict, as its page lists those, and nothing there would say this.
  if (storeFailed(s)) return { source: s, words: said, act: "review" };
  if (st.conflict_count > 0) return { source: s, words: `${st.conflict_count} ${st.conflict_count === 1 ? "conflict" : "conflicts"}`, act: "conflicts" };
  if (st.failed_writebacks > 0) return { source: s, words: `${st.failed_writebacks} ${st.failed_writebacks === 1 ? "change" : "changes"} not sent`, act: "review" };
  if (st.consecutive_failures >= FAILS_SHOWN) return { source: s, words: said || HEALTH_WORDS.failing, act: "review" };
  if (st.pull_behind_since && now - st.pull_behind_since > DAY_MS) return { source: s, words: `Behind ${spanShort(now - st.pull_behind_since)}`, act: "review" };
  // Nothing tries it again by itself.
  if (s.schedule.every === "manual" && unproven(s) && sourceHealth(s) === "failing") return { source: s, words: said || HEALTH_WORDS.failing, act: "review" };
  return null;
}
/** Every source that needs its owner, those held first. `unread`: `unreadBySource`, null while the list is on its way. */
export const sourceNeeds = (sources: readonly VaultSource[], now: number, unread?: ReadonlyMap<string, number> | null): SourceNeed[] =>
  sources
    .map((s) => sourceNeed(s, now, unread === null ? null : unread?.get(s.id)))
    .filter((n): n is SourceNeed => !!n)
    .sort((a, b) => Number(held(b.source)) - Number(held(a.source)));
const held = (s: VaultSource) => s.status.halted || lostTold(s) || massHeld(s) || !!misplacedTo(s);
/** Whether a new credential is what lets a held source go on. */
export const credentialFixes = (s: VaultSource): boolean => wayHasCredential(wayOfSource(s)) && ["bad_credential", "source_key_missing", "credential_missing", "credential_incomplete"].includes(s.status.last_error_code ?? "");

/** When something last synced, as a fact beside its name: `Never`, `Just now`, `12m ago`. */
export const lastSyncWords = (then: number | undefined, now: number): string => (!then ? "Never" : now - then < 60_000 ? "Just now" : agoShort(then, now));
/** When a source syncs next, in a word or two. `online`: a machine it waits on is up now, whatever its last try said. */
export function nextSyncWords(s: VaultSource, now: number, online = false): string {
  const st = s.status;
  if (s.paused) return "Paused";
  if (st.halted || misplacedTo(s)) return "On hold";
  if (st.due_when_online) return online ? "Soon" : "When online";
  if (s.schedule.every === "manual") return "Manual";
  if (st.next_pull_at) return st.next_pull_at > now ? `In ${spanShort(st.next_pull_at - now)}` : "Soon";
  return scheduleWords({ every: s.schedule.every });
}
/** What a source's website filter comes to: "" with none, else how many it takes and leaves out. */
export function websiteFilterWords(scope: VaultSource["scope"]): string {
  const { allow_domains: only, deny_domains: never } = scope;
  return [only.length ? `Only ${only.length}` : "", never.length ? `Never ${never.length}` : ""].filter(Boolean).join(", ");
}

// ---- A synced login's policy ----

/**
 * A login's policy to edit: the one kept, or, with none kept yet, the default with its Assistant grant taken from its
 * source's default (`default_policy`). The hub lets a source's Blanket stand for the Assistant only while the item has
 * no policy of its own, so the first one written (a domain narrowing, a project's grant) must carry it, or the
 * Assistant would be asked again unasked for.
 */
export function loginPolicyFor(policies: unknown, secret: string, sourceDefault: PolicyMode | null | undefined): VaultPolicy {
  const list = Array.isArray(policies) ? policies : [];
  const kept = list.find((p) => p && typeof p === "object" && (p as { secret?: unknown }).secret === secret);
  const policy = policyOf(kept, secret);
  if (!kept && sourceDefault === "blanket") policy.assistant = { ...policy.assistant, mode: "blanket" };
  return policy;
}

/** Whether `domain` reads as a host name (`example.com`), as the hub checks one (`domain_ok`). */
export function domainOk(domain: string): boolean {
  const d = domain.trim().replace(/\.$/, "");
  return d.length <= 253 && d.includes(".") && d.split(".").every((l) => l.length > 0 && l.length <= 63 && /^[A-Za-z0-9-]+$/.test(l) && !l.startsWith("-") && !l.endsWith("-"));
}
/** A domain as typed (`https://www.GitHub.com/login`) as the host a list keeps (`www.github.com`), or "" if none. */
export function domainFromInput(raw: string): string {
  const t = raw.trim().toLowerCase();
  if (!t) return "";
  let host = t;
  try {
    host = new URL(t.includes("://") ? t : `https://${t}`).hostname;
  } catch {
    return "";
  }
  host = host.replace(/\.$/, "");
  return domainOk(host) ? host : "";
}

// ---- The guided setup (`vault.source_add`) ----

/** How a manager connects, as the wizard's second step offers it. */
export type ConnectWay =
  | "op_service"
  | "op_desktop"
  | "bw_api_key"
  | "bw_secrets"
  | "proton_pat"
  | "keeper_ksm"
  | "dashlane_service"
  | "dashlane_touch"
  | "keepass_file";

/** The ways a manager connects, the first the one offered first; none: it is no longer offered. */
export const CONNECT_WAYS: Readonly<Record<VaultProvider, readonly ConnectWay[]>> = {
  apple_passwords: [],
  onepassword: ["op_service", "op_desktop"],
  bitwarden: ["bw_api_key", "bw_secrets"],
  proton_pass: ["proton_pat"],
  keeper: ["keeper_ksm"],
  dashlane: ["dashlane_service", "dashlane_touch"],
  keepassxc: ["keepass_file"],
};

/** Whether a way syncs on the hub by itself (24/7), or on the owner's machines. */
export const wayOnHub = (w: ConnectWay): boolean => w === "op_service" || w === "bw_api_key" || w === "bw_secrets" || w === "proton_pat" || w === "keeper_ksm" || w === "dashlane_service";

/**
 * What a source's vault filter names, by how it connects, as its field says it. Keeper takes a shared folder's UID, never
 * its display name.
 */
export const SCOPE_FIELDS: Readonly<Record<ConnectWay, { name: string; hint: string }>> = {
  op_service: { name: "Vaults", hint: "Vault name" },
  op_desktop: { name: "Vaults", hint: "Vault name" },
  bw_api_key: { name: "Folders", hint: "Folder or collection" },
  bw_secrets: { name: "Projects", hint: "Project name" },
  proton_pat: { name: "Vaults", hint: "Vault name" },
  keeper_ksm: { name: "Shared folders", hint: "Shared Folder UID" },
  dashlane_service: { name: "Categories", hint: "Category name" },
  dashlane_touch: { name: "Categories", hint: "Category name" },
  keepass_file: { name: "Groups", hint: "Work/Cloud" },
};
/** What is wrong with a name typed into a way's vault filter, or "": a Keeper folder is its UID (`ksm_folder_uid`). */
export const scopeNameProblem = (w: ConnectWay | null, name: string): string => (w === "keeper_ksm" && !/^[A-Za-z0-9_-]{16,64}$/.test(name.trim()) ? "Use the folder's UID, not its name" : "");

/**
 * Whether a source may sync on a machine: Dashlane's Touch ID on a Mac alone; a Dashlane service device never on one (its
 * CLI would write over the owner's own key in the login keychain). One no way connects any more (`w` null: Apple
 * Passwords, kept from before) stays a Mac's.
 */
export function machineTakes(w: ConnectWay | null, mac: boolean): boolean {
  if (w === null || w === "dashlane_touch") return mac;
  return w !== "dashlane_service" || !mac;
}

/** The Bitwarden servers offered, and a self-hosted one's own address. */
export const BITWARDEN_SERVERS: ReadonlyArray<{ value: string; name: string; url: string }> = [
  { value: "us", name: "Bitwarden US", url: "https://vault.bitwarden.com" },
  { value: "eu", name: "Bitwarden EU", url: "https://vault.bitwarden.eu" },
  { value: "self", name: "Self-hosted", url: "" },
];

/** What the wizard read from its fields (secret ones only while it is open; wiped when it closes). */
export interface SourceDraft {
  provider: VaultProvider;
  way: ConnectWay;
  label: string;
  direction: SyncDirectionKind;
  schedule: SyncEvery;
  mode: SyncModeKind;
  default_policy: PolicyMode;
  machine_pool: string[];
  vaults: string[];
  allow_domains: string[];
  /** Non-secret fields by key (`server`, `server_url`, `keyfile_path`). */
  fields: Record<string, string>;
  /** Secret fields by key (`token`, `client_id`, `client_secret`, `master_password`, `password`). */
  secrets: Record<string, string>;
  /** Per machine, its own `.kdbx` path (KeePassXC). */
  node_paths?: Record<string, string>;
}

/** A field a way's credential is typed into: sealed unless `plain` (a client id), required unless `optional`. */
export interface CredentialField {
  key: string;
  label: string;
  /** What the field is empty with: the shape of what goes in it. */
  hint?: string;
  optional?: boolean;
  plain?: boolean;
}
/** The credential fields each way asks for, in order; none: the way has no credential (it unlocks on the machine). */
export const CREDENTIAL_FIELDS: Readonly<Record<ConnectWay, readonly CredentialField[]>> = {
  op_service: [{ key: "token", label: "Service account token", hint: "Paste the ops_… token" }],
  op_desktop: [],
  bw_api_key: [
    { key: "client_id", label: "Client ID", plain: true },
    { key: "client_secret", label: "Client secret" },
    { key: "master_password", label: "Master password" },
  ],
  bw_secrets: [{ key: "token", label: "Access token" }],
  proton_pat: [{ key: "token", label: "Personal access token" }],
  keeper_ksm: [{ key: "token", label: "Base64 KSM config", hint: "Paste the config, eyJ…" }],
  dashlane_service: [{ key: "token", label: "Service Device Key", hint: "Paste the dls_… value only" }],
  dashlane_touch: [],
  keepass_file: [{ key: "password", label: "Master password", optional: true }],
};
/** Whether a way keeps a credential in the hub at all; none (`w` null) keeps none. */
export const wayHasCredential = (w: ConnectWay | null): boolean => w !== null && CREDENTIAL_FIELDS[w].length > 0;

/**
 * A way's credential as the hub seals it (`credential`): one string, a single token as typed, several values as one
 * JSON object (`{client_id, client_secret, master_password}`, `{access_token}`, `{password}`); undefined with nothing to
 * keep. Each required field empty is a problem by its key. `keyfile`: KeePassXC opens with a key file alone.
 */
export function buildCredential(way: ConnectWay, secrets: Readonly<Record<string, string>>, keyfile = false): { credential?: string; problems: Record<string, string> } {
  const problems: Record<string, string> = {};
  const sec = (k: string) => secrets[k] ?? "";
  for (const f of CREDENTIAL_FIELDS[way]) if (!f.optional && !sec(f.key).trim()) problems[f.key] = "Required";
  if (Object.keys(problems).length) return { problems };
  // The two most easily pasted wrong, said before they are sent: a one-time token is spent by redeeming it, and the key
  // comes out of Dashlane's CLI inside an `export` line.
  if (way === "keeper_ksm" && /^[a-z]{2,4}:\S+$/i.test(sec("token").trim())) return { problems: { token: "That is a one-time token. Paste the config" } };
  if (way === "dashlane_service" && !/^dls_[^\s_]+_\S+$/.test(sec("token").trim())) return { problems: { token: "Paste the dls_… value only" } };
  switch (way) {
    case "op_service":
    case "proton_pat":
    case "keeper_ksm":
    case "dashlane_service":
      return { credential: sec("token").trim(), problems };
    case "bw_secrets":
      return { credential: JSON.stringify({ access_token: sec("token").trim() }), problems };
    case "bw_api_key":
      return { credential: JSON.stringify({ client_id: sec("client_id").trim(), client_secret: sec("client_secret").trim(), master_password: sec("master_password") }), problems };
    case "keepass_file":
      if (!sec("password") && !keyfile) return { problems: { password: "A password or a key file" } };
      return sec("password") ? { credential: JSON.stringify({ password: sec("password") }), problems } : { problems };
    default:
      return { problems };
  }
}

/** The way a kept source connects, read from its manager and its settings (`auth`, `mode`); null: its manager is no longer offered. */
export function wayOfSource(s: Pick<VaultSource, "provider" | "settings" | "locality">): ConnectWay | null {
  const mode = s.settings.mode ?? "";
  switch (s.provider) {
    case "apple_passwords":
      return null;
    case "onepassword":
      return mode === "desktop" || (!mode && s.locality === "machine_pool") ? "op_desktop" : "op_service";
    case "bitwarden":
      return s.settings.auth === "secrets_manager" ? "bw_secrets" : "bw_api_key";
    case "proton_pass":
      return "proton_pat";
    case "keeper":
      return "keeper_ksm";
    case "dashlane":
      return mode === "touch_id" || (!mode && s.locality === "machine_pool") ? "dashlane_touch" : "dashlane_service";
    case "keepassxc":
      return "keepass_file";
  }
}

// ---- What `vault.source_probe` found, and a manager's readiness as the wizard's chips say it ----

export interface ProbeSeen {
  provider: VaultProvider;
  state: string;
  node?: string;
  supports_writeback?: boolean;
}
/** A probe's answer (`{ found }`, or `{ probes }` as the spec named it), read: each finding of a known manager. */
export function probesOf(output: unknown): ProbeSeen[] {
  const o = (output ?? {}) as Record<string, unknown>;
  const list = Array.isArray(o.found) ? o.found : Array.isArray(o.probes) ? o.probes : [];
  return list
    .filter((p): p is Record<string, unknown> => !!p && typeof p === "object" && isVaultProvider((p as { provider?: unknown }).provider))
    .map((p) => ({ provider: p.provider as VaultProvider, state: typeof p.state === "string" ? p.state : "", ...(typeof p.node === "string" && p.node ? { node: p.node } : {}), supports_writeback: p.supports_writeback === true }));
}

export interface ReadyChip {
  words: string;
  tone?: "ok" | "fault" | "quiet";
}
/**
 * A manager's readiness, each fact its own chip (never a dot, never two in one): the hub's own (`Cloud 24/7` once it
 * is ready or before it answers, a quiet `Not available yet` while its adapter is not implemented), then the best
 * machine's (`Ready` and the machine, `Needs unlock`, `Setup required`). A machine's unlock is never raised beside a
 * hub that is ready: the cloud way needs no machine.
 */
export function readinessChips(p: VaultProvider, probes: readonly ProbeSeen[] | null, nameOf: (id: string | undefined) => string): ReadyChip[] {
  const info = PROVIDER_INFO[p];
  const out: ReadyChip[] = [];
  const hub = probes?.find((x) => x.provider === p && !x.node);
  const hubReady = !!hub && hub.state === "ready";
  if (info.hub) {
    if (!hub) out.push({ words: "Cloud 24/7" });
    else if (hubReady) out.push({ words: "Cloud 24/7", tone: "ok" });
    else if (hub.state === "not_yet_implemented") out.push({ words: "Not available yet", tone: "quiet" });
    else out.push({ words: "Cloud 24/7", tone: "quiet" }, ...(hub.state === "missing" ? [{ words: "Setup required", tone: "quiet" as const }] : []));
  } else if (p === "keepassxc") out.push({ words: "Local file" });
  if (!info.machine) return out;
  if (probes === null) {
    if (!info.hub) out.push({ words: "Checking", tone: "quiet" });
    return out;
  }
  const seen = probes.filter((x) => x.provider === p && x.node);
  const ready = seen.find((x) => x.state === "ready");
  if (ready) out.push({ words: "Ready", tone: "ok" }, { words: nameOf(ready.node), tone: "quiet" });
  else if (hubReady) return out;
  else if (seen.some((x) => x.state === "locked")) out.push({ words: "Needs unlock", tone: info.hub ? "quiet" : "fault" });
  else if (!info.hub) out.push({ words: seen.length && seen.every((x) => x.state === "not_yet_implemented") ? "Not available yet" : "Setup required", tone: "quiet" });
  return out;
}

/** What a machine's (or the hub's) readiness for a manager reads as, beside it; `ok` only once it can sync now. */
export const PROBE_WORDS: Readonly<Record<string, string>> = {
  ready: "Ready",
  locked: "Needs unlock",
  needs_permission: "Needs permission",
  missing: "Needs setup",
  unavailable: "Not reachable",
  not_yet_implemented: "Not available yet",
};
/** What a probe found of `p` on `node` (the hub itself where left out), `missing`: its tool is not there; null before it answered or when it said nothing. */
export function probeOn(p: VaultProvider, probes: readonly ProbeSeen[] | null, node?: string): { words: string; ok: boolean; missing?: true } | null {
  const seen = probes?.find((x) => x.provider === p && (x.node ?? "") === (node ?? ""));
  return seen && Object.hasOwn(PROBE_WORDS, seen.state) ? { words: PROBE_WORDS[seen.state]!, ok: seen.state === "ready", ...(seen.state === "missing" ? { missing: true as const } : {}) } : null;
}
/**
 * The one good thing to say of a manager before it is picked: it is ready on a machine, or syncs in the cloud. Never
 * what is missing: that is said where it is fixed.
 */
export function readyWords(p: VaultProvider, probes: readonly ProbeSeen[] | null, nameOf: (id: string | undefined) => string): string {
  const seen = (probes ?? []).filter((x) => x.provider === p && x.state === "ready");
  const machine = seen.find((x) => x.node);
  if (machine) return `Ready on ${nameOf(machine.node)}`;
  return seen.length && PROVIDER_INFO[p].hub ? "Cloud 24/7" : "";
}

/** The arguments `vault.source_add` is sent, or each field's problem by its key. */
export type SourceBuilt = { ok: true; args: Record<string, unknown> } | { ok: false; problems: Record<string, string> };

const httpsUrl = (u: string) => /^https:\/\/[^\s/@]+(\/\S*)?$/i.test(u.trim());

/**
 * What a draft sends (`vault.source_add`), checked as the hub checks it: the credential sealed as one string (several
 * values as one JSON object), every other thing a setting (never a secret's name in a setting's key, never userinfo in
 * an address), a machine-pool source naming at least one machine, live fetch only where the hub syncs.
 */
export function buildSourceAdd(d: SourceDraft): SourceBuilt {
  const problems: Record<string, string> = {};
  const f = (k: string) => (d.fields[k] ?? "").trim();
  const info = PROVIDER_INFO[d.provider];
  const hub = wayOnHub(d.way);
  const settings: Record<string, string> = {};
  const nodeSettings: Record<string, Record<string, string>> = {};
  const keyfile = d.way === "keepass_file" ? f("keyfile_path") : "";
  const built = buildCredential(d.way, d.secrets, !!keyfile);
  Object.assign(problems, built.problems);
  const credential = built.credential;
  switch (d.way) {
    case "op_service":
      settings.mode = "service_account";
      break;
    case "op_desktop":
      settings.mode = "desktop";
      break;
    case "bw_api_key":
    case "bw_secrets": {
      const server = f("server") || "us";
      const url = server === "self" ? f("server_url") : (BITWARDEN_SERVERS.find((x) => x.value === server)?.url ?? BITWARDEN_SERVERS[0]!.url);
      if (server === "self" && !httpsUrl(url)) problems.server_url = url ? "Use an https:// address" : "Required";
      settings.server_url = url.replace(/\/+$/, "");
      settings.auth = d.way === "bw_secrets" ? "secrets_manager" : "api_key";
      break;
    }
    case "dashlane_service":
      settings.mode = "service_device";
      break;
    case "dashlane_touch":
      settings.mode = "touch_id";
      break;
    case "keepass_file": {
      const paths = d.node_paths ?? {};
      for (const n of d.machine_pool) {
        const p = (paths[n] ?? "").trim();
        if (!p) problems[`path:${n}`] = "Required";
        else if (!/\.kdbx$/i.test(p)) problems[`path:${n}`] = "A .kdbx file";
        else nodeSettings[n] = { database_path: p };
      }
      if (keyfile) settings.keyfile_path = keyfile;
      break;
    }
    default:
      break;
  }
  if (!hub && !d.machine_pool.length) problems.machine_pool = "Pick a machine";
  const label = d.label.trim() || info.name;
  if (label.length > 80) problems.label = "Too long";
  const bad = d.allow_domains.find((x) => !domainOk(x));
  if (bad) problems.allow_domains = `Not a domain: ${bad}`;
  const misnamed = d.vaults.map((x) => scopeNameProblem(d.way, x)).find(Boolean);
  if (misnamed) problems.vaults = misnamed;
  if (Object.keys(problems).length) return { ok: false, problems };
  const writeback = wayWritesBack(d.provider, d.way);
  const args: Record<string, unknown> = {
    provider: d.provider,
    label,
    mode: hub && info.jit ? d.mode : "mirror",
    direction: writeback ? d.direction : "pull_only",
    schedule: { every: d.schedule },
    locality: hub ? "hub" : "machine_pool",
    ...(hub ? {} : { machine_pool: [...d.machine_pool] }),
    scope: { ...(d.vaults.length ? { vaults: [...d.vaults] } : {}), ...(d.allow_domains.length ? { allow_domains: [...d.allow_domains] } : {}) },
    default_policy: d.default_policy,
    ...(Object.keys(settings).length ? { settings } : {}),
    ...(Object.keys(nodeSettings).length ? { node_settings: nodeSettings } : {}),
    ...(credential ? { credential } : {}),
  };
  return { ok: true, args };
}

// ---- A login changed here (`secret.save`, `replace: true`) ----

/**
 * An address as typed, whole: `github.com/login` is `https://github.com/login`, `localhost:3000` is `http://localhost:3000`
 * (nothing on one's own machine has a certificate). A bare word is no address (`github`), unless it says its scheme
 * (`http://nas`), as the hub keeps one. "" for what is none.
 */
export function addressFromInput(raw: string): string {
  const t = raw.trim();
  const schemed = /^https?:\/\//i.test(t);
  const local = /^(localhost|\[?::1\]?|127(\.\d+){3})(?=[:/]|$)/i.test(t);
  const u = schemed ? t : `${local ? "http" : "https"}://${t}`;
  try {
    const host = new URL(u).hostname;
    return host && (schemed || local || domainOk(host)) ? u : "";
  } catch {
    return "";
  }
}

/**
 * A login's new value from the Edit password sheet, as the hub seals a v2 login (`{ v: 2, kind: "password", username,
 * password, urls, totp_uri? }`): the password required, each address one line (`https://` added to a bare host). A
 * one-time code key is optional: left blank, `totp_uri` is left out and the hub keeps the one it has (VS-1R2 carries
 * omitted `totp_uri` and `notes` over on a synced login); typed, it replaces it.
 *
 * `kept`: the addresses the login has already. One of them goes back as it is, never judged again: a manager may keep what
 * would not pass as typed (`http://nas:5000`, `localhost`), and refusing it would stop a change of the password alone.
 */
export function buildLoginEdit(values: Readonly<Record<string, string>>, kept: readonly string[] = []): { ok: true; value: string; urls: string[] } | { ok: false; problems: Record<string, string> } {
  const problems: Record<string, string> = {};
  const password = values.password ?? "";
  if (!password) problems.password = "Required";
  const username = (values.username ?? "").trim();
  if (username.length > MOST_TEXT) problems.username = "Too long";
  const urls: string[] = [];
  // One kept already may hold a comma of its own: a line that is one is never cut.
  const lines = (values.urls ?? "").split("\n").flatMap((l) => (kept.includes(l.trim()) ? [l] : l.split(",")));
  for (const line of lines) {
    const t = line.trim();
    if (!t) continue;
    const u = kept.includes(t) ? t : addressFromInput(t);
    if (!u) {
      problems.urls = `Check ${t.slice(0, 40)}`;
      break;
    }
    if (!urls.includes(u)) urls.push(u);
  }
  if (urls.length > 32) problems.urls = "At most 32";
  const totp = (values.totp ?? "").trim();
  if (totp && totpProblem(totp)) problems.totp = totpProblem(totp);
  if (Object.keys(problems).length) return { ok: false, problems };
  const totp_uri = !totp ? "" : /^otpauth:/i.test(totp) ? totp : `otpauth://totp/${encodeURIComponent(username || "login")}?secret=${base32Of(totp)}`;
  return { ok: true, urls, value: JSON.stringify({ v: 2, kind: "password", username, password, urls, ...(totp_uri ? { totp_uri } : {}) }) };
}
