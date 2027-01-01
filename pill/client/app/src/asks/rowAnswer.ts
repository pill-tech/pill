// What a row in Needs you prints, and what its tick sends (Asks v2, slice 4; owner, 8 Dec 2026: "Have it with an
// answer in the row. All rows should have ticks"). A row prints the answer its tick will send, and the tick presses the
// ask's main button with exactly that: the member's own pick or words where they made them on the open ask (`held.ts`),
// else the asker's recommendation, else a yes for a part that acts. Several answers print the first and "+N". When
// nothing is ready to send there is no tick and the row says why. Pure: what the member picked is read through `held`.

import type { Row } from "@pill/sync";
import { APPROVABLE, choicesOf, optionLabel, recommendationOf } from "./quick";
import type { QuickStep } from "./quick";
import { matchesInboxScope } from "./inboxScope";
import { activePartIds } from "./when";
import { heldYes, isLinkSpendPart, onItsWay, readLinkSpend, statusWord } from "./spendApproval";
import { preflightRowWords } from "./preflightRow";
import { CARD_SAVE_ROW, UNLOCK_ROW, isCardSavePart, takesVaultPassword } from "./vaultLocked";
import { isCardApprovalPart } from "./cardApprovalKind";
import type { Value } from "./when";
import type { Held } from "./held";
import { pluginAsked, primaryLabel } from "./native";
import { filesLabel } from "./fileWords";
import { noticePreviewParts } from "./mobileInbox";
import { askPageIds, firstOpenPart, notesAnswer, notesText, sendNotesLabel } from "./askReviewNotes";
import { createProjectLabel, editDirty, initialOf, isProjectSetup, modelAnswer, modelAnswerWords, setupName, setupTicks } from "./askEdits";
import type { Program, RunsOn } from "./sweepApprove";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/inbox";

const str = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));
const specOf = (p: Row) => (p.spec ?? {}) as Row;
const kindOf = (p: Row) => str(specOf(p).kind);

/** The id Answer in words is picked under, apart from every option's. */
export const WORDS = "\u0000words";
/** The id Skip this one is picked under, on a part that need not be answered. */
export const SKIP = "\u0000skip";

export { optionLabel };

/**
 * What a row prints where its answer would be when its asker rewrote a part since the member read it (`held.ts`:
 * `changed`): no tick, so nothing made before the rewrite goes unseen; it is looked at on the ask.
 */
export const REWRITTEN_ROW = (): string => t("inbox.row.rewritten");

/** What a row prints for an outward draft: no tick, it is read and sent from its ask. */
export const OUTWARD_ROW = (): string => t("inbox.out.review");

/** What a row prints for a secret lease: no tick, it is unlocked and approved on its ask. */
export const LEASE_ROW = (): string => t("inbox.lease.row");

/** What a row with a secret part to answer prints where its answer would be, after a key icon: it has no tick. */
export const SECRET_ROW = (): string => t("inbox.secret.kind");

/**
 * What a row with computer use to set up prints where its answer would be, after a laptop icon: it has no tick, as it
 * is set up on the machine and answered by itself once the machine is ready.
 */
export const CUA_ROW = (): string => t("inbox.row.cua");

/**
 * What a row with a sign-in part prints where its answer would be, after a lock: it has no tick, as it is signed in,
 * allowed or paired again on the ask (or answered by itself once a check passes). One word for every kind of sign-in,
 * the one `native.ts` names the part by.
 */
export const CONNECT_ROW = (): string => t("inbox.cat.account");

/** What a row with a spend approved in Link prints where its answer would be: no tick, it is approved in Link. */
export const LINK_SPEND_ROW = (): string => t("inbox.row.link");
/** The same, once Link approved it and Pill could not take that as a yes: only to look at there. */
export const LINK_HELD_ROW = (): string => t("inbox.row.linkHeld");

/** What a row says of a share to approve: never ticked in passing. */
export const SHARE_ROW = (): string => t("inbox.row.share");

/** What a row says of a plugin of the member's own to approve: never ticked, its ask is opened first. */
export const PLUGIN_ROW = (): string => t("inbox.row.plugin");

/** What that row prints: computer use and the machine it is on, as its words say a machine ("on Mac Studio"). */
export function cuaRowWords(machine: string): string {
  const m = machine.trim();
  return m ? t("inbox.row.cuaOn", { what: CUA_ROW(), machine: m }) : CUA_ROW();
}

/** The most characters a text answer prints on a row: the row is scanned, the whole answer read on the ask. */
export const ROW_WORDS_MOST = 120;

/** A text answer as a row prints it: its first line, cut with an ellipsis past `ROW_WORDS_MOST`. Sent whole. */
export function rowWords(text: string): string {
  const first = text.trim().split(/\r?\n/)[0]!.trim();
  const more = first.length < text.trim().length;
  if (first.length > ROW_WORDS_MOST) return `${first.slice(0, ROW_WORDS_MOST - 1).trimEnd()}…`;
  return more ? `${first} …` : first;
}

/** What a yes reads as on a part that acts, as its main button names it. */
const YES: Record<string, string> = { get approve() { return t("inbox.w.approve"); }, get spend() { return t("inbox.w.approve"); }, get draft() { return t("inbox.w.send"); }, get sign_off() { return t("inbox.signOff"); }, get change() { return t("inbox.makeIt"); }, get page() { return t("inbox.w.approve"); } };

/** One part's answer as a row sends it, and how it reads. */
export type Planned = {
  part: Row;
  /** What it says on the row: an option's label, the words, a verdict. */
  says: string[];
  step: QuickStep;
  /** The member's own: picked, written or uploaded on the open ask, or a proposal they edited, not the asker's recommendation. */
  mine: "pick" | "words" | "file" | "edit" | null;
  /** A comment of the member's goes with it. */
  note: boolean;
  /** Notes of the member's on what the ask brings go with it (`askNotes.ts`): sent in its note, or after its words. */
  notes: number;
  /** It sends the member's notes back (`Send notes`), not an answer picked. */
  sendsNotes?: true;
};

export type RowAnswer =
  | { ok: true; parts: Planned[]; says: string[]; own: string; label: string }
  | { ok: false; why: string };

/**
 * The ids picked for a part: the member's (held), else the recommendation's, else none. With notes of the member's
 * waiting (`notes`, `askReviewNotes.ts`) and nothing picked by them, a yes or a no stands at no (the notes, sent back)
 * and a choice at nothing: the recommendation is never picked for them over their notes.
 */
export function pickedOf(part: Row, held: Held, notes = 0): string[] {
  if (held.picked !== undefined) return held.picked;
  const by = notesAnswer(part, held, notes);
  if (by === "words") return [];
  if (by === "no") return choicesOf(part).some((c) => c.id === "no") || kindOf(part) === "page" ? ["no"] : [];
  const rec = str(part.recommended);
  if (!rec) return [];
  return choicesOf(part).some((c) => c.id === rec) ? [rec] : [];
}

/**
 * The value a part's state stands for, before it is sent: what is picked (an option, a yes or a no), the words written
 * under Answer in words or for a part that asks for words, or nothing yet. Skipped: nothing, and `skipped`. With notes
 * waiting and nothing picked by the member (`notes`), a yes or a no is a no, and a choice sends the notes in words (its
 * comment, or `LEFT_NOTES` when sent with none): `sendsNotes`.
 */
export function stagedValue(part: Row, held: Held, notes = 0): { value: Value | null; skipped: boolean; words: boolean; sendsNotes: boolean } {
  const k = kindOf(part);
  const by = notesAnswer(part, held, notes);
  if (by === "words") return { value: { kind: "text", text: notesText(held.note) }, skipped: false, words: false, sendsNotes: true };
  if (by === "no") return { value: { kind: "no" }, skipped: false, words: false, sendsNotes: true };
  const r = stagedOwn(part, held, k);
  return { ...r, sendsNotes: false };
}

/** What the member picked or wrote stands for, notes aside. */
function stagedOwn(part: Row, held: Held, k: string): { value: Value | null; skipped: boolean; words: boolean } {
  const picked = pickedOf(part, held);
  if (picked.includes(SKIP)) return { value: null, skipped: true, words: false };
  if (picked.includes(WORDS) || (held.open && k !== "text")) {
    const text = str(held.words).trim();
    return { value: text ? { kind: "text", text } : null, skipped: false, words: true };
  }
  // Files uploaded for it, by the ids the hub gave them: never what the hub kept of them, which it says itself.
  if (k === "file") {
    const files = (held.files ?? []).map((f) => f.id);
    return { value: files.length ? { kind: "files", files } : null, skipped: false, words: false };
  }
  if (k === "text") {
    // The member's words, else the proposal the part starts filled with (`initial`), else the recommendation.
    const text = held.words !== undefined ? str(held.words).trim() : (initialOf(part) || str(part.recommended)).trim();
    return { value: text ? { kind: "text", text } : null, skipped: false, words: held.words !== undefined };
  }
  // A model: the member's pick (Use default, where allowed), else the asker's suggestion.
  if (k === "model") return { value: modelAnswer(part, held.model) as Value | null, skipped: false, words: false };
  if (k === "choice" || k === "pick") return { value: picked.length ? { kind: "chosen", options: picked } : null, skipped: false, words: false };
  if (YES[k]) {
    const v = picked[0];
    return { value: v === "yes" || v === "no" ? { kind: v } : null, skipped: false, words: false };
  }
  return { value: null, skipped: false, words: false };
}

/**
 * What a row's tick sends for an ask, and how the row prints it; or why it has no tick. Every part asked now and still
 * to answer is planned in order: a draft goes as it reads now, a page with notes of the member's is sent back with them,
 * a part that acts is approved, any other takes the member's pick or words or the recommendation. A part that need not
 * be answered and has nothing planned is left out. A plan that would bring a follow-up in (a pick a part's `when` waits
 * on), or take an asked part out, has no tick: it is read on the ask, never sent unseen behind "+N" (S3c).
 * `blockNotes`: how many notes of the member's on what the ask brings go with a part's answer (`askNotes.ts`). A script
 * approval is ticked like any other part that acts ("Create routine"); its programs can be read on its open ask.
 */
export function rowAnswer(ask: Row, held: (part: string) => Held, pageNotes: (page: string) => number = () => 0, blockNotes: (part: string) => number = () => 0): RowAnswer {
  const parts = (ask.parts as Row[] | undefined) ?? [];
  const planned = new Map<string, Planned>();
  const staged = (pid: string): Value | null => {
    const p = planned.get(pid);
    if (!p) return null;
    return p.step.how === "draft" ? { kind: "yes" } : (p.step.value as Value);
  };
  let why = "";
  // A plan for one part asked now and still open; or why there is none.
  const plan = (p: Row): Planned | string | null => {
    const id = str(p.id);
    const h = held(id);
    const k = kindOf(p);
    // A comment: its words, or files or references it carries, which the row says so a tick never sends them unseen.
    const note = !!str(h.note).trim() || (h.noteFiles?.length ?? 0) > 0 || (h.noteRefs?.length ?? 0) > 0;
    const notes = blockNotes(id);
    // Every note of the member's that goes with this answer: on its own pages, on what it brings, and (the first part
    // still open) on the pages the ask shows as a whole.
    const all = askPageIds(ask, p, p === firstOpen).reduce((n, pg) => n + Math.max(0, pageNotes(pg) || 0), 0) + notes;
    const optional = p.required === false;
    // A secret has no answer to read on a row: never a tick, and the row says what it asks for (Secret ask, the row).
    if (k === "secret") return SECRET_ROW();
    if (k === "computer_use") return CUA_ROW();
    // An outward draft, a pre-flight approval and a secret lease are read on their own ask: never a tick (NI-P3).
    if (k === "outward_draft") return OUTWARD_ROW();
    if (k === "preflight_approval") return preflightRowWords(p.spec);
    if (k === "secret_lease") return LEASE_ROW();
    // Nor what the Vault password answers: an item unlocked, or a purchase on a vault card while one is on (VP-2).
    if (takesVaultPassword(p)) return UNLOCK_ROW();
    // Nor a vault card saved on file, with no password on: what it risks is on its ask.
    if (isCardSavePart(p)) return CARD_SAVE_ROW();
    // Nor a share's approval: its link's terms, and the password it may get, are on its ask alone.
    if (isCardApprovalPart(p)) return SHARE_ROW();
    // Nor a plugin of the member's own to approve: what it may do is on its ask.
    if (pluginAsked(p) === "approve") return PLUGIN_ROW();
    // Rewritten since the member read it, and not looked at since: nothing on it is ticked unseen.
    if (h.changed) return REWRITTEN_ROW();
    if (k === "spend" && isLinkSpendPart(p)) {
      const x = readLinkSpend(p.spec);
      // On its way, nothing is asked of them: where it stands.
      return onItsWay(x.status) ? statusWord(x.status).word : heldYes(x) ? LINK_HELD_ROW() : LINK_SPEND_ROW();
    }
    if (k === "connect") return CONNECT_ROW();
    if (k === "private") return t("inbox.row.noRec");
    const st = stagedValue(p, h, all);
    if (st.skipped) return null;
    // A file of the comment still on its way up: never sent before it is.
    if ((h.noteUploading ?? 0) > 0) return t("inbox.uploading");
    // A file is never recommended, nor sent before it is up: a row ticks only the member's own uploaded files.
    if (k === "file" && !st.words && (h.uploading ?? 0) > 0) return t("inbox.uploading");
    // Notes of the member's and no answer picked by them: they are sent back (a no), or a choice sends them in words;
    // the row never ticks the recommendation over them.
    if (st.sendsNotes && st.value) return { part: p, says: [sendNotesLabel(all)], step: { part: p, how: "answer", value: st.value as Row }, mine: null, note, notes, sendsNotes: true };
    if (st.words) {
      if (!st.value) return optional ? null : t("inbox.row.noWords");
      return { part: p, says: [rowWords(str(st.value.text))], step: { part: p, how: "answer", value: st.value as Row }, mine: "words", note, notes };
    }
    const own = h.picked !== undefined;
    if (k === "choice" || k === "pick") {
      const ids = pickedOf(p, h);
      if (!ids.length) return optional ? null : own ? t("inbox.row.nothing") : t("inbox.row.noRec");
      const choices = choicesOf(p);
      const rec = str(p.recommended);
      const says = ids.map((i) => choices.find((c) => c.id === i)?.label ?? i);
      return { part: p, says, step: { part: p, how: "answer", value: { kind: "chosen", options: ids } }, mine: own && !(ids.length === 1 && ids[0] === rec) ? "pick" : null, note, notes };
    }
    if (k === "file") {
      if (!st.value) return optional ? null : t("inbox.row.needsFile");
      const files = h.files ?? [];
      return { part: p, says: [filesLabel(files.map((f) => f.name))], step: { part: p, how: "answer", value: st.value as Row }, mine: "file", note, notes };
    }
    if (k === "text") {
      if (!st.value) return optional ? null : t("inbox.row.noWords");
      return { part: p, says: [rowWords(str(st.value.text))], step: { part: p, how: "answer", value: st.value as Row }, mine: st.words ? "words" : null, note, notes };
    }
    // A model: the one picked or suggested, by its name and effort; with neither, nothing to tick.
    if (k === "model") {
      if (!st.value) return optional ? null : t("inbox.row.noRec");
      return { part: p, says: [modelAnswerWords(st.value as Row)], step: { part: p, how: "answer", value: st.value as Row }, mine: h.model !== undefined ? "pick" : null, note, notes };
    }
    // A whole project's setup: its row names it, and never ticks one asked from a sealed side or
    // that an older hub makes more of than it says.
    if (isProjectSetup(p)) {
      const name = setupName(p);
      const says = name ? `${createProjectLabel(false)} ${name}` : createProjectLabel(false);
      if (!setupTicks(p)) return says;
      const v = st.value?.kind ?? "yes";
      if (v === "no") return { part: p, says: [t("inbox.w.notNow")], step: { part: p, how: "answer", value: { kind: "no" } }, mine: "pick", note, notes };
      return { part: p, says: [says], step: { part: p, how: "answer", value: { kind: "yes" } }, mine: editDirty(p, h.edit) ? "edit" : null, note, notes };
    }
    if (APPROVABLE.includes(k) || k === "page") {
      const v = st.value?.kind ?? (recommendationOf(p)?.value.kind as string | undefined) ?? "yes";
      const rec = recommendationOf(p);
      const mine = own && v !== (rec?.value.kind ?? "yes") ? "pick" : null;
      if (k === "draft" && v === "yes") return { part: p, says: [t("inbox.w.send")], step: { part: p, how: "draft" }, mine, note, notes };
      const yes = primaryLabel(p, YES[k] ?? t("inbox.w.approve"));
      const label = v === "no" ? (rec && rec.value.kind === "no" ? rec.label : t("inbox.w.notNow")) : rec && rec.value.kind === "yes" ? rec.label : yes;
      // A proposal the member edited goes as they left it: the row says so, so the tick never sends an edit unseen.
      const edited = k === "change" && v !== "no" && editDirty(p, h.edit) ? "edit" : null;
      return { part: p, says: [k === "approve" && v === "no" ? t("inbox.w.decline") : label], step: { part: p, how: "answer", value: { kind: v } }, mine: edited ?? mine, note, notes };
    }
    return optional ? null : t("inbox.row.noRec");
  };
  // The parts asked now, each planned in order.
  const askedNow = activePartIds(parts);
  const firstOpen = firstOpenPart(parts, (id) => askedNow.has(id));
  for (const p of parts) {
    if (!askedNow.has(str(p.id)) || p.answer) continue;
    const got = plan(p);
    if (typeof got === "string") {
      why = got;
      break;
    }
    if (got) planned.set(str(p.id), got);
  }
  if (why) return { ok: false, why };
  // What the plan would ask next: a follow-up it brings in, or a part it takes out, is read on the ask, never ticked.
  const after = activePartIds(parts, staged);
  const opens = parts.some((p) => !p.answer && after.has(str(p.id)) && !askedNow.has(str(p.id)));
  const closes = [...askedNow].some((id) => !after.has(id));
  if (opens || closes) return { ok: false, why: t("inbox.row.followUp") };
  const list = [...planned.values()];
  if (!list.length) {
    // Only optional files asked, none uploaded (nor skipped): said as what is missing, not as a pick.
    const open = parts.filter((p) => !p.answer && askedNow.has(str(p.id)));
    const noFile =
      open.length > 0 &&
      open.every((p) => {
        const st = stagedValue(p, held(str(p.id)));
        return kindOf(p) === "file" && p.required === false && !st.skipped && !st.words && !st.value;
      });
    return { ok: false, why: noFile ? t("inbox.row.noFile") : parts.some((p) => !p.answer) ? t("inbox.row.nothing") : t("inbox.row.noRec") };
  }
  const says = list.flatMap((p) => p.says);
  const own = ownWords(list.some((p) => p.mine === "edit"), list.some((p) => p.note), list.some((p) => p.notes > 0));
  return { ok: true, parts: list, says, own, label: mainLabel(list) };
}

/**
 * What a row's tick sends that its answer does not show: the member's edits to a proposal, a comment, notes on what the
 * ask brings. Whose the answer is goes unsaid: the row prints the pick, the words or the file it sends (owner, 26 Dec 2026).
 */
export function ownWords(edited: boolean, comment: boolean, notes: boolean): string {
  const extra = comment && notes ? t("inbox.own.both") : comment ? t("inbox.own.comment") : notes ? t("inbox.own.notes") : "";
  if (edited) return extra ? t("inbox.own.editsAnd", { extra }) : t("inbox.own.edits");
  return extra ? t("inbox.own.with", { extra }) : "";
}

/** The main button's name for what a row sends: the one verdict, the one pick, "Send notes (2)", or "Send 3 answers". */
export function mainLabel(list: Planned[]): string {
  if (list.length > 1) return t("inbox.send.answers", { n: list.length });
  const one = list[0];
  if (!one) return t("inbox.w.send");
  const k = kindOf(one.part);
  if (one.sendsNotes) return one.says[0] ?? t("inbox.notes.send");
  if (k === "text" || one.mine === "words") return t("inbox.send.answer");
  if (k === "file") return fileSendLabel(((one.step as { value?: Row }).value?.files as unknown[] | undefined)?.length ?? 0);
  if (k === "choice" || k === "pick") return one.says.length > 1 ? t("inbox.send.chooseN", { n: one.says.length }) : one.says[0] ?? t("inbox.send.choose");
  if (k === "model") return t("inbox.send.choose");
  return one.says[0] ?? t("inbox.w.send");
}

/** The button that sends a part's uploaded files: `Send file`, `Send 3 files`. */
export function fileSendLabel(n: number): string {
  return n > 1 ? t("inbox.send.files", { n }) : t("inbox.send.file");
}

/** Whether every answer a row sends is a yes to a part that acts: its toast then says Approved. */
export const approves = (list: Planned[]): boolean => list.every((p) => p.step.how === "draft" || (p.step.how === "answer" && str((p.step.value as Row).kind) === "yes"));

/** One thing letting a sweep go does, and to how many rows. */
export type SweepWord = { verb: "Approve" | "Decline" | "Answer"; n: number };

/**
 * What letting a sweep go does, as its count says it: `Approve 6`, and never "Approve" over a row that holds a no.
 * A row whose every answer is a no is declined; one that says yes to one part and no to another, answers in words, or
 * sends the member's notes back, is answered (the toast's own word for it); any other is approved. Each verb once, in
 * that order, none for no rows. `null`: an access request, which a tick grants.
 */
export function sweepWords(rows: readonly (RowAnswer | null)[]): SweepWord[] {
  const n = { Approve: 0, Decline: 0, Answer: 0 };
  for (const r of rows) {
    const parts = r?.ok ? r.parts : [];
    const no = parts.filter((p) => p.step.how === "answer" && str((p.step.value as Row).kind) === "no").length;
    n[parts.some((p) => p.sendsNotes || p.mine === "words") || (no > 0 && no < parts.length) ? "Answer" : no > 0 ? "Decline" : "Approve"]++;
  }
  return (["Approve", "Decline", "Answer"] as const).filter((verb) => n[verb] > 0).map((verb) => ({ verb, n: n[verb] }));
}

// ---- A script approval's words (Wave 3, N4; notes/spec/routines.md, Wire table 3) ----

/** The names a program's place is said by: a machine's, a place's, and the routine's project (null: the workspace). */
export interface Places {
  node?: (id: string) => string | undefined;
  place?: (id: string) => string | undefined;
  project?: string | null;
}

const NODE_KINDS: Record<string, string> = { get mac() { return t("inbox.on.mac"); }, get macos() { return t("inbox.on.mac"); }, get darwin() { return t("inbox.on.mac"); }, get linux() { return t("inbox.on.linux"); }, get windows() { return t("inbox.on.windows"); } };

/**
 * Where a program runs, in words: "Sam’s Mac Studio", "Any Mac", "Any machine at Home", "Any machine that serves
 * Atlas". `name`: the words are a machine's own name, kept as written in the middle of a sentence.
 */
export function runsOnWords(on: RunsOn | null | undefined, at: Places = {}): { words: string; name: boolean } {
  const k = str(on?.kind) || "project_default";
  if (k === "node") {
    const n = at.node?.(str(on?.node));
    return n ? { words: n, name: true } : { words: t("inbox.on.gone"), name: false };
  }
  if (k === "kind") {
    const kind = str(on?.node_kind).toLowerCase();
    return { words: NODE_KINDS[kind] ?? t("inbox.on.kind", { kind: str(on?.node_kind) }), name: false };
  }
  if (k === "place") {
    const n = at.place?.(str(on?.place));
    return { words: n ? t("inbox.on.place", { place: n }) : t("inbox.on.placeGone"), name: false };
  }
  return { words: at.project ? t("inbox.on.serves", { project: at.project }) : t("inbox.on.workspace"), name: false };
}

/** The words in the middle of a sentence: a machine's name as written, anything else from a small letter. */
export const midSentence = (w: { words: string; name: boolean }): string => (w.name ? w.words : w.words.charAt(0).toLowerCase() + w.words.slice(1));

/** "3 programs on Sam’s Mac Studio", "2 programs on 2 machines", "1 program on any Mac". */
export function programsWhere(programs: readonly Program[], at: Places = {}): string {
  const n = programs.length;
  const count = n === 1 ? t("inbox.on.program") : t("inbox.on.programs", { n });
  const where = [...new Map(programs.map((p) => {
    const w = runsOnWords(p.runsOn, at);
    return [w.words, w] as const;
  })).values()];
  if (where.length === 1) return t("inbox.on.one", { count, where: midSentence(where[0]!) });
  return t("inbox.on.many", { count, n: where.length });
}

// ---- Notices (section 7.4): what an agent or a project tells the member and does not ask ----

/** Every active notice is listed but the hub's own alerts: the hub's notices for the member (`for_member`) are listed too. */
export const listedNotice = (n: Row): boolean => {
  if (n.past) return false;
  return str((n.from as Row | undefined)?.kind) !== "hub" || n.for_member === true;
};

/**
 * How many listed notices the device holds in a scope (`where`, a project or Home; none: every place), as the hub's page of
 * notices counts them: the hub's own alerts and past notices left in the copy never count, so they never make a
 * phantom "Load more" nor hide one that loads real notices. One dismissed here and held back until the hub says so
 * is still listed, and counts.
 */
export const listedNoticesHeld = (rows: readonly Row[], where: string | null | undefined, projectOf: (n: Row) => string): number =>
  rows.filter((n) => listedNotice(n) && matchesInboxScope(projectOf(n), where)).length;

/**
 * A notice's words as one plain line: what names it where it has to be named. Each line read as the Inbox's row reads
 * it (`noticePreviewParts`): no heading, quote or list marks, emphasis, strikes, code ticks, link targets or pictures'
 * markdown (their alt text stays), and no rules or fences.
 */
const plainWords = (text: string) => {
  const { title, preview } = noticePreviewParts(text);
  return `${title} ${preview}`.replace(/\s+/g, " ").trim();
};

/** How many characters a lead may hold: words written with no spaces between them (Chinese, Japanese, a long URL) are one "word". */
const LEAD_MAX = 64;

/**
 * A text's user-perceived characters (graphemes): a flag, a family or a skin-toned emoji, a letter and its combining
 * marks, an Indic conjunct are each one. Where `Intl.Segmenter` is missing, code points (`Array.from`), which may split
 * those, never a surrogate pair.
 */
const graphemes: (text: string) => string[] =
  typeof Intl !== "undefined" && typeof Intl.Segmenter === "function"
    ? (() => {
        const seg = new Intl.Segmenter(undefined, { granularity: "grapheme" });
        return (text: string) => Array.from(seg.segment(text), (s) => s.segment);
      })()
    : (text: string) => Array.from(text);

/**
 * What a notice is called where it must be named ("Dismiss: …"): it has no title, so its first six words, cut at
 * `LEAD_MAX` characters (graphemes: never inside one, `graphemes`). A notice with no words (a rule, a picture with no
 * alt text) is "Notice", as its sheet and its toast call it.
 */
export function noticeLead(n: Row): string {
  const w = plainWords(str(n.text)).split(" ").filter(Boolean);
  const lead = w.length > 6 ? `${w.slice(0, 6).join(" ")}…` : w.join(" ");
  if (!lead) return t("inbox.notice");
  // Few enough UTF-16 code units are few enough graphemes: most leads are never segmented.
  if (lead.length <= LEAD_MAX) return lead;
  const chars = graphemes(lead);
  return chars.length > LEAD_MAX ? `${chars.slice(0, LEAD_MAX - 1).join("").trimEnd()}…` : lead;
}
