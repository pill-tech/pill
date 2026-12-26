// A pre-flight approval (`PartSpec::PreflightApproval`, NI-P3): one action an integration takes outside Pill (a
// signature, a payment, a deploy, a pull request merged, any other change), read as facts before the member approves it.
// Here, the pure reading of such a part: its facts, its chips, the Deliverables it pins, the order its signers sign in,
// its debit and credit lines with their totals, and whether those totals balance. The hub decides what a yes does; this
// only says what the part shows. Pure.

import { amountWords } from "./spendApproval";
import { prSettled } from "./prPreflight";

type Obj = Record<string, unknown>;
const s = (v: unknown): string => (typeof v === "string" ? v : typeof v === "number" ? String(v) : "");
const o = (v: unknown): Obj => (v && typeof v === "object" && !Array.isArray(v) ? (v as Obj) : {});
const list = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);
const int = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? Math.trunc(v) : null);

export const PREFLIGHT_APPROVAL = "preflight_approval";

/** A string as it is drawn: control characters gone, runs of space one, cut to `most`. */
export function clean(v: unknown, most = 240): string {
  const line = s(v).replace(/[\u0000-\u001f\u007f]+/g, " ").replace(/\s+/g, " ").trim();
  // Counted as the record counts them (Unicode scalar values): one within its bound is never cut here.
  return line.length <= most ? line : [...line].slice(0, most).join("");
}

export type PreflightCategory = "mutation" | "signature" | "finance" | "deploy" | "pull_request";
const CATEGORIES: readonly PreflightCategory[] = ["mutation", "signature", "finance", "deploy", "pull_request"];

export type FactTone = "normal" | "emphasis" | "fault";
export interface Fact {
  label: string;
  value: string;
  tone: FactTone;
}

export type ChipTone = "ok" | "fault" | "quiet";
export interface PreflightChip {
  label: string;
  value: string;
  tone: ChipTone;
}

export interface PinnedDeliverable {
  deliverable: string;
  title: string;
  revision: string;
  mediaType: string;
}

export interface Signer {
  name: string;
  email: string;
  role: string;
  order: number | null;
  status: string;
}

export interface LineItem {
  description: string;
  account: string;
  quantity: string;
  amount: number | null;
  debit: number | null;
  credit: number | null;
  tax: number | null;
}

export interface Totals {
  currency: string;
  subtotal: number | null;
  tax: number | null;
  total: number | null;
  debitTotal: number | null;
  creditTotal: number | null;
}

export interface Preflight {
  category: PreflightCategory;
  action: string;
  target: string;
  undo: string;
  integration: string;
  profile: string;
  facts: Fact[];
  chips: PreflightChip[];
  deliverables: PinnedDeliverable[];
  signers: Signer[];
  lineItems: LineItem[];
  totals: Totals | null;
  approveLabel: string;
  declineLabel: string;
  outwardKind: string;
  outwardActionId: string;
}

/** The ids the record mints (`dlv_…`, `drv_…`, `oac_…`): letters, digits and `_` alone, or none. */
export const idOf = (v: unknown): string => (/^[A-Za-z0-9_]{1,64}$/.test(s(v).trim()) ? s(v).trim() : "");

/** One fact, read defensively: none without a label and a value. */
export function readFact(raw: unknown): Fact | null {
  const r = o(raw);
  // The record's own bounds: what is approved is read whole.
  const label = clean(r.label, 80);
  const value = clean(r.value, 400);
  if (!label || !value) return null;
  const t = s(r.tone);
  return { label, value, tone: t === "emphasis" || t === "fault" ? t : "normal" };
}

/** Facts, at most `most`. */
export const readFacts = (raw: unknown, most = 16): Fact[] =>
  list(raw)
    .map(readFact)
    .filter((f): f is Fact => !!f)
    .slice(0, most);

function readChip(raw: unknown): PreflightChip | null {
  const r = o(raw);
  const label = clean(r.label, 48);
  if (!label) return null;
  const t = s(r.tone);
  return { label, value: clean(r.value, 64), tone: t === "ok" || t === "fault" ? t : "quiet" };
}

function readPinned(raw: unknown): PinnedDeliverable | null {
  const r = o(raw);
  const deliverable = idOf(r.deliverable);
  if (!deliverable) return null;
  return { deliverable, title: clean(r.title, 120), revision: idOf(r.revision), mediaType: clean(r.media_type, 80) };
}

function readSigner(raw: unknown): Signer | null {
  const r = o(raw);
  const name = clean(r.name, 120);
  if (!name) return null;
  const order = int(r.order);
  return { name, email: clean(r.email, 254), role: clean(r.role, 60), order: order !== null && order >= 0 ? order : null, status: clean(r.status, 40).toLowerCase() };
}

function readLine(raw: unknown): LineItem | null {
  const r = o(raw);
  const description = clean(r.description, 160);
  if (!description) return null;
  const q = r.quantity;
  return {
    description,
    account: clean(r.account, 80),
    quantity: typeof q === "number" && Number.isFinite(q) ? String(q) : clean(q, 24),
    amount: int(r.amount),
    debit: int(r.debit),
    credit: int(r.credit),
    tax: int(r.tax),
  };
}

function readTotals(raw: unknown): Totals | null {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
  const r = o(raw);
  return {
    currency: clean(r.currency, 8).toUpperCase(),
    subtotal: int(r.subtotal),
    tax: int(r.tax),
    total: int(r.total),
    debitTotal: int(r.debit_total),
    creditTotal: int(r.credit_total),
  };
}

/** Signers in the order they sign: by `order` (those without one last, as listed). */
export function signingOrder(signers: Signer[]): Signer[] {
  return signers
    .map((x, i) => ({ x, i }))
    .sort((a, b) => (a.x.order ?? Number.MAX_SAFE_INTEGER) - (b.x.order ?? Number.MAX_SAFE_INTEGER) || a.i - b.i)
    .map((e) => e.x);
}

export function readPreflight(spec: unknown): Preflight {
  const x = o(spec);
  const c = s(x.category) as PreflightCategory;
  const category: PreflightCategory = CATEGORIES.includes(c) ? c : "mutation";
  return {
    category,
    action: clean(x.action, 120),
    target: clean(x.target, 200),
    undo: clean(x.undo, 240),
    integration: clean(x.integration_id, 128),
    profile: clean(x.profile, 120),
    facts: readFacts(x.facts),
    chips: list(x.chips).map(readChip).filter((v): v is PreflightChip => !!v).slice(0, 12),
    deliverables: list(x.deliverables).map(readPinned).filter((v): v is PinnedDeliverable => !!v).slice(0, 4),
    signers: signingOrder(list(x.signers).map(readSigner).filter((v): v is Signer => !!v).slice(0, 16)),
    lineItems: list(x.line_items).map(readLine).filter((v): v is LineItem => !!v).slice(0, 48),
    totals: readTotals(x.totals),
    // A document to sign says what the yes does (NI-W6): `Approve to sign`, unless the asker named its own.
    approveLabel: clean(x.approve_label, 40) || (category === "signature" ? "Approve to sign" : "Approve"),
    declineLabel: clean(x.decline_label, 40) || "Decline",
    outwardKind: clean(x.outward_kind, 64),
    outwardActionId: idOf(x.outward_action_id),
  };
}

/** Whether a part's spec is a pre-flight approval. */
export const isPreflightSpec = (spec: unknown): boolean => s(o(spec).kind) === PREFLIGHT_APPROVAL;
export const isPreflightPart = (part: unknown): boolean => isPreflightSpec(o(part).spec);

/** The category, as its chip names it. */
export function categoryWord(c: PreflightCategory): string {
  return c === "signature" ? "Signature" : c === "finance" ? "Finance" : c === "deploy" ? "Deploy" : c === "pull_request" ? "Pull request" : "Change";
}

/** What a row in Inbox prints for one: it has no tick, it is reviewed on its ask. */
export function preflightRowWords(spec: unknown): string {
  const c = readPreflight(spec).category;
  return c === "signature" ? "Review to sign" : c === "finance" ? "Review payment" : c === "deploy" ? "Review deploy" : c === "pull_request" ? "Review pull request" : "Review change";
}

/** Whether any line or total carries a debit or a credit: then it is a ledger, read in two columns. */
export const isLedger = (p: Pick<Preflight, "lineItems" | "totals">): boolean =>
  p.lineItems.some((l) => l.debit !== null || l.credit !== null) || (!!p.totals && (p.totals.debitTotal !== null || p.totals.creditTotal !== null));

/** How a ledger stands: balanced, its debits and credits apart (`off`), or totals that say other than its lines. */
export type Balance = { debit: number; credit: number; balanced: boolean; diff: number; totalsDiffer: boolean };

/**
 * The ledger's two totals and whether they balance. The lines decide wherever they carry a debit or a credit: their
 * sums must be equal, and a total the part states must be its own sum (else `totalsDiffer`, never balanced, so a total
 * typed to match can never pass for lines that do not). Only a ledger with no debit or credit on any line reads its
 * stated totals. None for a part with no debit or credit at all.
 */
export function balanceOf(p: Pick<Preflight, "lineItems" | "totals">): Balance | null {
  if (!isLedger(p)) return null;
  const lined = p.lineItems.some((l) => l.debit !== null || l.credit !== null);
  const sum = (k: "debit" | "credit") => p.lineItems.reduce((n, l) => n + (l[k] ?? 0), 0);
  const debit = lined ? sum("debit") : (p.totals?.debitTotal ?? 0);
  const credit = lined ? sum("credit") : (p.totals?.creditTotal ?? 0);
  const stated = (v: number | null | undefined, own: number) => v === null || v === undefined || v === own;
  const totalsDiffer = lined && !(stated(p.totals?.debitTotal, debit) && stated(p.totals?.creditTotal, credit));
  // Nothing posted on either side is no entry: the hub refuses it (NI-W6, `sum(debit) == sum(credit) > 0`), so it is
  // never approved here either.
  return { debit, credit, balanced: debit === credit && debit > 0 && !totalsDiffer, diff: debit - credit, totalsDiffer };
}

/** The fault a ledger that does not balance names; "" for one that does. */
export function balanceFault(b: Balance | null, currency: string): string {
  if (!b || b.balanced) return "";
  if (b.totalsDiffer) return "Totals differ from lines";
  if (b.debit === b.credit) return "Nothing to post";
  return `Out of balance ${money(Math.abs(b.diff), currency)}`;
}

/** A file's type as its chip says it: `PDF`, `CSV`, `DOCX`; "" where it has no short name. */
export function mimeWord(type: string): string {
  const t = type.trim().toLowerCase();
  if (!t) return "";
  const known: Record<string, string> = {
    "application/pdf": "PDF",
    "text/csv": "CSV",
    "text/plain": "TXT",
    "text/markdown": "MD",
    "application/json": "JSON",
    "application/zip": "ZIP",
    "image/png": "PNG",
    "image/jpeg": "JPG",
    "image/gif": "GIF",
    "image/webp": "WEBP",
    "image/svg+xml": "SVG",
    "application/msword": "DOC",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document": "DOCX",
    "application/vnd.ms-excel": "XLS",
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet": "XLSX",
    "application/vnd.openxmlformats-officedocument.presentationml.presentation": "PPTX",
    "text/calendar": "ICS",
    "application/vnd.pill.release+json": "Release",
  };
  if (known[t]) return known[t]!;
  const sub = t.split("/")[1]?.split(/[;+]/)[0] ?? "";
  return /^[a-z0-9]{2,5}$/.test(sub) ? sub.toUpperCase() : "";
}

/** Where a pinned Deliverable opens from an ask. */
export type PinnedRoute = { beside: string } | { expanded: { project: string | null; id: string; rev: string } };

/**
 * Beside its thread only while that thread is the screen (and there is room for a Side Panel); from anywhere else (the
 * ask's page in Inbox, a phone) Expanded, under the ask's own project, so Back returns to the ask.
 */
export function pinnedRoute(i: { thread: string; screen: { kind: string; id?: string }; phone: boolean; width: number; askProject: string; placeProject: string | null }, d: Pick<PinnedDeliverable, "deliverable" | "revision">): PinnedRoute {
  const onThread = !!i.thread && i.screen.kind === "thread" && i.screen.id === i.thread;
  if (onThread && !i.phone && i.width >= 900) return { beside: i.thread };
  return { expanded: { project: i.askProject || i.placeProject, id: d.deliverable, rev: d.revision } };
}

/** An amount in minor units in the part's currency (`$1,240.00`); "" for none. */
export const money = (amount: number | null, currency: string): string => (amount === null ? "" : amountWords(amount, currency));

/** A signer's state, as its chip says it. */
export function signerWord(status: string): { word: string; tone: ChipTone } {
  if (!status) return { word: "", tone: "quiet" };
  if (status === "signed" || status === "completed") return { word: "Signed", tone: "ok" };
  if (status === "declined" || status === "voided") return { word: status === "declined" ? "Declined" : "Voided", tone: "fault" };
  if (status === "sent" || status === "delivered") return { word: status === "sent" ? "Sent" : "Delivered", tone: "quiet" };
  return { word: status.charAt(0).toUpperCase() + status.slice(1).replace(/_/g, " "), tone: "quiet" };
}

/** What a settled one's answer says, as a chip: the approve label done, or declined; a pull request's by how it settled. */
export function preflightDone(part: unknown, p: Pick<Preflight, "approveLabel" | "category">): { word: string; no: boolean } {
  // A pull request's (NI-W2): Approved, Merged or Changes requested by what the hub settled it through (`prPreflight.ts`).
  const pr = p.category === "pull_request" ? prSettled(part) : null;
  if (pr) return pr;
  const v = s(o(o(o(part).answer).value).kind);
  if (v === "no") return { word: "Declined", no: true };
  if (v === "text") return { word: "Answered in words", no: true };
  return { word: p.category === "signature" ? "Approved to sign" : "Approved", no: false };
}
