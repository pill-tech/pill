// The secret part of an ask (SECRET_ASK_UNIFIED_SPEC.md, `more/secret`): an agent asks for a secret by name
// (`PartSpec::Secret`); the member pastes the value into a covered field (`kit/SealedSecretField.tsx`) or picks one
// saved already; the value goes to the hub's key store in one `ask.answer` of its own, with no note, never in a batch.
// The asker, the thread and the record get the name it is kept under, never the value. One component for the ask's own
// page and for its card (in a thread, and wherever the card is drawn), open and answered alike.
//
// The value lives in the field alone: not in a signal, `held.ts`, a draft, the outbox (`disk.ts`), the drawn copy
// (`predict.ts` draws nothing of it ahead of the hub, Open point 20) or any string on the page once it is saved.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, untrack } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { buildPayload, fieldSpecsOf, payloadText } from "@pill/sync";
import { send, the, useRow, useRows } from "../sync";
import { Ic } from "../ui";
import { phone } from "../route";
import { Seg } from "../kit/Field";
import { useChosenThreads } from "../settings/Reach";
import { Sheet } from "../kit/Sheet";
import { SealedSecretField } from "../kit/SealedSecretField";
import type { SealedSecretFieldHandle } from "../kit/SealedSecretField";
import { tooBigSecret } from "../kit/sealedSecret";
import { askerName } from "./DismissAsk";
import { answerFelt } from "./answerFelt";
import { expectRev } from "./expect";
import { refusedAsRewritten, release } from "./held";
import type { BeforeSend, EnsureActive } from "./AskCard";
import type { Value } from "./when";
import { GIVEN } from "./planOwn";
import { REWRITTEN, isRewrittenRefusal, secretRefusal } from "./refusal";
import { looksSecret } from "./secretGuard";
import { NONE_REFUSED, askReach, askerChain, heldFor, keyHolds, offeredSaved, partKeyOf, partSecretsNow, reachAtOf, reconcileMissing, refreshPartSecrets, savedHas, watchPartSecrets } from "./secretNames";
import type { AskReach, HeldPartSecrets, PartSecrets, Refused } from "./secretNames";
import { DONE, SAY, aliasHelp, blockedLine, deniedLine, howKeptOf, isTypedSecret, looksLine, onMac, reachDone, secretQuestion, secretSpec, sendingWords, trustLine, whoCanUse, whyNot } from "./secretWords";
import { TypedSecretFields } from "../secret-form/TypedSecretFields";
import { saveWord } from "../secret-form/words";
import type { TypedSecretHandle } from "../secret-form/TypedSecretFields";
import { KindChip } from "./SecretKindChip";
import type { ReachAt } from "./secretWords";


const str = (v: unknown): string => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));
const specOf = (p: Row) => (p.spec ?? {}) as Row;

/** Whether a part is a `secret` part. */
export const isSecretPart = (p: Row | null | undefined): boolean => str(specOf(p ?? {}).kind) === "secret";

/** Whether an ask has a `secret` part still to answer. */
export const hasOpenSecret = (ask: Row | null | undefined): boolean =>
  str(ask?.state) === "open" && ((ask?.parts as Row[] | undefined) ?? []).some((p) => isSecretPart(p) && !p.answer);

// ---- The way in from the thread's composer: an open card's field, by its thread ----

type Fill = (text: string) => boolean;
const fills = new Map<string, Map<string, Fill>>();

/** A card's field takes words moved in from its thread's composer while it is open there. */
function registerFill(thread: string, key: string, fill: Fill): () => void {
  let m = fills.get(thread);
  if (!m) fills.set(thread, (m = new Map()));
  m.set(key, fill);
  return () => {
    m?.delete(key);
    if (m && !m.size) fills.delete(thread);
  };
}

/**
 * Moves words typed in a thread's composer into the covered field of that thread's open secret card (the last drawn):
 * true when a field took them. Nothing is sent.
 */
export function fillSecretInThread(thread: string, text: string): boolean {
  const all = [...(fills.get(thread)?.values() ?? [])];
  for (const fill of all.reverse()) if (fill(text)) return true;
  return false;
}

/** Words moved from a thread's composer to an ask's page, by ask: taken by its open secret part once drawn (in memory). */
const moved = new Map<string, string>();

/**
 * Hands words from a thread's composer to the ask's own page, where its secret part takes them into its covered field
 * as it is drawn: nothing is sent, nothing is written anywhere but memory.
 */
export function handOverToAsk(ask: string, text: string): void {
  moved.set(ask, text);
}

/**
 * Asks whose drawn secret part cannot save or use the asked name: no field to hand words to (in memory). Held by each
 * place drawing such a part, counted: an ask drawn twice (its card in a thread and its page) stays blocked until both
 * let go.
 */
const blockedAsks = keyHolds();

/** Whether a drawn secret part of this ask has no field for words (its asked name blocked): the composer keeps them. */
export const secretAskBlocked = (ask: string): boolean => blockedAsks.has(ask);

/**
 * Key A on an ask's page with a secret part open: the focus to where the answer is given (the field, the saved one
 * picked, the words), never a send. True when there was one.
 */
export function focusSecretIn(root: ParentNode): boolean {
  const sec = root.querySelector<HTMLElement>(".um-secret[data-mode]:not([data-mode=sealed])");
  if (!sec) return false;
  const mode = sec.dataset.mode;
  const at =
    mode === "saved"
      ? (sec.querySelector<HTMLElement>(".um-secret-pick input:checked") ?? sec.querySelector<HTMLElement>(".um-secret-pick input"))
      : mode === "words"
        ? sec.parentElement?.querySelector<HTMLElement>(".um-secret-bar textarea")
        : sec.querySelector<HTMLElement>(".um-secret-in");
  at?.focus();
  return !!at;
}

// ---- Who can use it: the sides of the work an ask is for ----

let drawn = 0;

type Mode = "paste" | "saved" | "words";

export interface SecretPartProps {
  ask: Row;
  part: Row;
  /** Inside a card (a thread's, the Inbox's): the bar in the flow, Dismiss in its row, no words of its own. */
  inline?: boolean;
  /** The question's heading level; false when the page draws it already. */
  heading?: "h3" | "h4" | false;
  /** Answerable here now: the member's, open, nothing settling. */
  live: boolean;
  /** Answer in words is offered (the ask's page). */
  words?: boolean;
  /** What ends the card's row (Open thread, Dismiss). */
  trail?: JSX.Element;
  /** The ask's hold: false keeps a press from sending (an update to look at, a press too soon). */
  beforeSend?: BeforeSend;
  /** The parts this one waits on, answered first where they are not yet (`EnsureActive`): why not, or null. */
  ensureActive?: EnsureActive;
  /** Its bar stays at the pane's foot: only when it is the one answer bar on the ask's page. */
  stick?: boolean;
  /** The value was kept, under this name (never the value): the Inbox's toast says so (`askToast.ts`). */
  onKept?: (name: string) => void;
}

export function SecretPart(props: SecretPartProps): JSX.Element {
  const id = `um-secret-${++drawn}`;
  const askId = () => str(props.ask.id);
  const pid = () => str(props.part.id);
  const s = createMemo(() => secretSpec(specOf(props.part)));
  /** A card, a password, a one-time code or a custom secret: several fields, sent as one typed payload (VC-3). */
  const typed = () => isTypedSecret(s());
  const customFields = createMemo(() => fieldSpecsOf(s().fields));
  const answer = () => props.part.answer as Row | undefined;
  const value = () => ((answer()?.value ?? {}) as Row);
  const sealed = () => !!answer();
  const inWords = () => sealed() && str(value().kind) === "text";

  // Who asks, and for what work: the asking thread, its role, the task it is about, their projects.
  const thread = useRow("thread", () => str(props.ask.thread) || null);
  const role = useRow("role", () => str(thread()?.role) || null);
  const item = useRow("item", () => str(props.ask.item) || null);
  const projects = useRows("project", () => ({ kind: "project" }));
  const compartments = useRows("compartment", () => ({ kind: "compartment" }));
  const who = () => askerName(thread(), role());
  // The asker's parents, watched (on a working set asked for by id, `useChosenThreads`) as the walk up its chain
  // (`askerChain`, by `parent.thread`) names them: a parent no other view watches comes, and the walk goes on from it.
  const [parentIds, setParentIds] = createSignal<string[]>([], { ownedWrite: true });
  const parentsById = useChosenThreads(parentIds);
  createEffect(
    () => (str(props.ask.thread) ? askerChain(thread() ?? ({ id: str(props.ask.thread) } as Row), (id) => parentsById().get(id)).parents.join(",") : ""),
    (ids) => {
      setParentIds(ids ? ids.split(",") : []);
    },
  );
  // The work's reach as the copy reads it (`secretNames.ts` `askReach`): the asker's chain, the task's project. Said
  // until the hub's own word for this part is in, and for a part answered already.
  const reach = createMemo((): AskReach => {
    const sealedIds = new Set(compartments().filter((c) => c.sealed === true).map((c) => str(c.id)));
    const sealedProject = (id: string) => sealedIds.has(str(projects().find((x) => str(x.id) === id)?.compartment));
    const t = thread();
    const askProject = str(props.ask.project) || null;
    // The task's project: its row's, or (the task not in the copy) the project the ask is filed under for it.
    const taskProject = str(props.ask.item) ? str(item()?.project) || askProject : null;
    return askReach({ chain: str(props.ask.thread) ? askerChain(t ?? ({ id: str(props.ask.thread) } as Row), (id) => parentsById().get(id)).projects : [], askProject, taskProject, scope: s().scope, sealed: sealedProject });
  });
  const nameOf = (id: string | null) => (id ? str(projects().find((x) => str(x.id) === id)?.name) || null : null);

  // What the hub says of this part (`secrets.list { ask, part }`, in memory): the saved ones an answer may pick, and
  // where one answered goes. Read while the part is drawn open, again when its name, scope or revision changes or the
  // copy's reading of the work moves (a compartment sealed, a thread or task moved); kept while a press settles and
  // just after the answer (no flicker), held with the key of its part and never read for another one drawn here.
  const [held, setHeld] = createSignal<HeldPartSecrets | null>(null, { ownedWrite: true });
  const partKey = () => partKeyOf(askId(), pid());
  const partData = () => heldFor(held(), partKey());
  const listKey = () => (props.live && !sealed() ? partKey() : "");
  // The copy's reading of the work, in short: a change read again from the hub.
  const reachSig = () => {
    const r = reach();
    return JSON.stringify([r.own, r.sealed, r.newOwner, r.sides]);
  };
  let shownKey = untrack(partKey);
  let watched = "";
  let unwatch: (() => void) | undefined;
  const stopWatching = () => {
    unwatch?.();
    unwatch = undefined;
    watched = "";
  };
  onCleanup(stopWatching);
  createEffect(
    () => (listKey() ? `${listKey()}\0${s().name}\0${s().scope}\0${Number(props.part.updated_rev ?? 0)}\0${reachSig()}` : `off\0${partKey()}`),
    () => {
      // Another ask or part drawn here, open or not: nothing said of the last one is kept.
      const part = partKey();
      if (part !== shownKey) {
        shownKey = part;
        setHeld(null);
      }
      const key = listKey();
      if (key && key === watched) {
        // The same part rewritten, or its work read anew: read afresh, never joining a read from before.
        void refreshPartSecrets(askId(), pid(), { force: true });
        return;
      }
      stopWatching();
      if (!key) return;
      watched = key;
      // Nothing read yet for a part watched again (after a press settled) leaves what was shown.
      unwatch = watchPartSecrets(askId(), pid(), (got) => got && setHeld({ key, data: got }));
      void refreshPartSecrets(askId(), pid());
    },
  );
  // Names the hub refused for this part (in memory, for as long as the part is drawn): blocked ones (it will never take
  // them here) and missing ones (no longer saved: not offered to pick, but a value may still be pasted under them).
  const [refused, setRefused] = createSignal<Refused>(NONE_REFUSED, { ownedWrite: true });
  // Another ask or part drawn here: nothing refused for it yet.
  let refusedFor = untrack(partKey);
  // Each name refused as no longer saved, by the refusal that last said so: a read forced by an earlier refusal never
  // weighs it again (a later refusal of the same name, or another name, is newer than that read).
  let missingSeq = 0;
  const missingAt = new Map<string, number>();
  createEffect(partKey, (k) => {
    if (k === refusedFor) return;
    refusedFor = k;
    missingAt.clear();
    setRefused(NONE_REFUSED);
  });
  // What the hub said of this part when a name was last refused as no longer saved: never taken as word that it is
  // saved again (the forced read raised the entry's floor, so anything said after it is from a read started since).
  let saidBefore: Array<PartSecrets | null> = [];
  // A name refused as no longer saved, listed again by the hub since: offered again, on any answer taken for this part.
  createEffect(partData, (d) => {
    if (!d || saidBefore.includes(d)) return;
    const was = untrack(refused);
    const now = reconcileMissing(was, d);
    if (now !== was) setRefused(now);
  });
  const secrets = () => partData()?.secrets ?? [];
  /** Where an answer goes, as the hub said it for the name asked now (a target read for an older name is not used). */
  const target = createMemo(() => {
    const t = partData()?.target;
    return t && t.name === s().name.trim() ? t : null;
  });
  const exists = () => savedHas(secrets(), s().name) && !refused().missing.has(s().name);
  const names = createMemo(() => offeredSaved(secrets(), refused(), s().name, s().kind));
  /** The asked name is one this ask's work cannot save or use: said so, in place of a field the hub would refuse. Before
   *  the hub's word is in, the copy's reading keeps nothing for no one (sealed, no project of its own): blocked too. */
  const blocked = () => {
    const t = target();
    return refused().blocked.has(s().name) || (t ? t.name_blocked : reach().newOwner === null);
  };
  const at = createMemo((): ReachAt => reachAtOf(target(), reach(), nameOf, s().name));
  // Said to the thread's composer, so it never hands words to a part with no field for them: this place's hold on its
  // ask, let go when the part is no longer blocked, when another ask is drawn here (the new one held instead), and when
  // it is gone; another place drawing the same ask keeps its own.
  let unblock: (() => void) | undefined;
  const letGo = () => {
    unblock?.();
    unblock = undefined;
  };
  onCleanup(letGo);
  createEffect(
    () => (blocked() ? askId() : ""),
    (a) => {
      letGo();
      if (a) unblock = blockedAsks.claim(a);
    },
  );

  // How the member is answering. Kept beside its signal: a signal's new value is read only once the update has run.
  const [mode, setModeSig] = createSignal<Mode>("paste", { ownedWrite: true });
  let modeNow: Mode = "paste";
  let back: "paste" | "saved" = "paste";
  let touched = false;
  const [picked, setPickedSig] = createSignal("", { ownedWrite: true });
  let pickedNow = "";
  const setPicked = (n: string) => {
    pickedNow = n;
    setPickedSig(n);
  };
  const [empty, setEmpty] = createSignal(true);
  const [replacing, setReplacing] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const [err, setErr] = createSignal("");
  const [why, setWhy] = createSignal("");
  const [whyShown, setWhyShown] = createSignal(false);
  const [guard, setGuard] = createSignal(false);
  let field: SealedSecretFieldHandle | undefined;
  let typedFields: TypedSecretHandle | undefined;
  /** A typed secret's fields as the one string the hub takes (its payload's JSON); null, with each problem said, when
   *  something is missing or wrong. Read from the fields at the press, never kept. */
  const typedValue = (): string | null => {
    const built = buildPayload(s().kind, typedFields?.read() ?? {}, customFields());
    if (!built.ok) {
      typedFields?.show(built.problems);
      return null;
    }
    return payloadText(built.payload);
  };
  let words: HTMLTextAreaElement | undefined;
  let primary: HTMLButtonElement | undefined;
  let lastWords = "";
  /** Words to put back in the words' field when it is next drawn (Undo after an answer in words). */
  let wordsBack = "";
  let justKept = false;
  let gone = false;
  onCleanup(() => {
    gone = true;
    if (words) words.value = "";
  });

  const setMode = (m: Mode) => {
    if (m === modeNow) return;
    if (m === "words") {
      back = modeNow === "saved" ? "saved" : "paste";
      // A value is never left in a field that is not on the screen.
      field?.clear(false);
    }
    field?.cover();
    modeNow = m;
    setModeSig(m);
    setGuard(false);
    setWhyShown(false);
    setErr("");
  };
  // Rewritten by its asker under another name: a value pasted for one name is never offered to another.
  let nameNow = untrack(() => s().name);
  createEffect(
    () => s().name,
    (n) => {
      if (n === nameNow) return;
      nameNow = n;
      field?.clear(false);
      if (pickedNow && !untrack(names).includes(pickedNow)) setPicked("");
    },
  );
  // A name saved already opens on "Use a saved one", the asked name picked: the answer that changes nothing.
  createEffect(names, (n) => {
    // Never under the member's hand: once a value is in the field, or while Replace asks.
    if (touched || sealed() || untrack(replacing)) return;
    if (n.includes(s().name) && modeNow === "paste") {
      modeNow = "saved";
      setModeSig("saved");
      setPicked(s().name);
    } else if (!n.length && modeNow === "saved") {
      modeNow = "paste";
      setModeSig("paste");
    }
  });

  const answerMode = () => (mode() === "saved" ? "saved" : "paste") as "paste" | "saved";
  const ready = () => (mode() === "saved" ? !!picked() : !empty());
  // The primary's words, a name in the code face: "Save secret", "Replace NAME", "Use NAME", "Choose".
  const label = (): JSX.Element => {
    if (busy()) return sendingWords(answerMode(), exists());
    if (answerMode() === "saved") return picked() ? <>Use {code(picked())}</> : SAY.choose;
    return exists() ? <>Replace {code(s().name)}</> : typed() ? saveWord(s().kind) : SAY.save;
  };
  createEffect(
    () => [answerMode(), exists()] as const,
    ([m, e]) => {
      setWhy(whyNot(m, e));
    },
  );

  /** One `ask.answer` of its own: no note, never in a batch, the part's revision as it was read. */
  const sendValue = async (v: Record<string, unknown>): Promise<{ ok: true } | { ok: false; reason: string; rejected: Row | null }> => {
    try {
      const a = await answerFelt(askId(), pid(), v, expectRev(askId(), pid()));
      return a.ok ? { ok: true } : { ok: false, reason: str(a.reason), rejected: (a.rejected as unknown as Row) ?? null };
    } catch (e) {
      return { ok: false, reason: e instanceof Error ? e.message : "connection", rejected: null };
    }
  };

  /**
   * The parts this one waits on, answered before it is (`EnsureActive`). False: they were not, and why is said with the
   * value kept; or another ask or part was drawn here meanwhile, which a value for this one never goes to.
   */
  const readied = async (value: Value): Promise<boolean> => {
    if (!props.ensureActive) return true;
    const mine = partKey();
    const first = await props.ensureActive(value);
    if (partKey() !== mine) {
      field?.clear(false);
      setBusy(false);
      return false;
    }
    if (!first) return true;
    setBusy(false);
    setErr(first);
    return false;
  };

  /** Sends the value pasted (or the saved one picked); taken, the field is emptied first; refused, it says why. */
  const keep = async (v: Record<string, unknown>) => {
    field?.cover();
    setBusy(true);
    setErr("");
    if (!(await readied(GIVEN))) return;
    const name = str(v.saved) || s().name;
    // The part this press is for: another ask or part drawn here in its place while it is in flight is told nothing of
    // what the hub said of this one.
    const [ask, part] = [askId(), pid()];
    const pressed = partKeyOf(ask, part);
    const got = await sendValue(v);
    if (gone) return;
    setBusy(false);
    if (partKey() !== pressed) {
      // Taken or not, a value pasted for one part is never left for another; one taken lets go of its own part.
      field?.clear(false);
      if (got.ok) release(ask, part);
      // Refused as rewritten: the part pressed for counts as looked at, wherever it is drawn next.
      else if (isRewrittenRefusal(got.reason)) refusedAsRewritten(ask, part, REWRITTEN);
      return;
    }
    if (got.ok) {
      field?.clear(false);
      release(ask, part);
      justKept = true;
      // A value pasted and saved says so; a saved one only picked ("Use NAME") saved nothing new (M15).
      if (!str(v.saved)) props.onKept?.(name);
      return;
    }
    const r = secretRefusal(got.reason, got.rejected, { name, who: who(), exists: exists(), picked: !!str(v.saved) });
    // Rewritten since it was read: the refusal is the look, so the change said on the part settles and the next Save
    // goes with the revision drawn now (`held.ts`), never refused again for the same rewrite.
    if (r.rewritten) refusedAsRewritten(ask, part, r.words);
    if (r.block) setRefused((was) => ({ ...was, blocked: new Set([...was.blocked, name]) }));
    const refusal = ++missingSeq;
    if (r.missing) {
      missingAt.set(name, refusal);
      saidBefore = [untrack(partData), partSecretsNow(ask, part)];
      setRefused((was) => ({ ...was, missing: new Set([...was.missing, name]) }));
    }
    if (r.refresh) {
      void refreshPartSecrets(ask, part, { force: true }).then((got) => {
        // Saved again since the hub said it was not: offered again (a read started after the refusal says so). For a
        // part watched here the same answer comes as `partData` too; this one also covers a part no longer watched,
        // and weighs only the name this refusal named, while no later refusal has named it again.
        if (!r.missing || gone || !got || partKey() !== pressed || missingAt.get(name) !== refusal) return;
        setRefused((was) => reconcileMissing(was, got, name));
      });
    }
    if (r.unpick) setPicked("");
    if (!r.keep) field?.clear(false);
    if (r.replace) return void setReplacing(true);
    // The asked name now blocked: the part says so in place of the field; no second, nearly-same line in the bar (and
    // never "or paste a new one" beside a name nothing can be pasted under).
    if (r.block && name === s().name) return;
    setErr(r.words);
  };

  const sayWhy = () => {
    // Said on every press: emptied, then set again on the next frame.
    setWhyShown(true);
    const w = whyNot(answerMode(), exists());
    setWhy("");
    requestAnimationFrame(() => !gone && setWhy(w));
  };
  const focusMissing = () => {
    if (modeNow === "saved") {
      const root = document.getElementById(id);
      (root?.querySelector<HTMLElement>(".um-secret-pick input:checked") ?? root?.querySelector<HTMLElement>(".um-secret-pick input"))?.focus();
    } else field?.focus();
  };
  const press = (e?: Event) => {
    if (busy() || !props.live) return;
    if (!ready()) {
      sayWhy();
      return focusMissing();
    }
    if (props.beforeSend && !props.beforeSend(e)) return;
    setErr("");
    if (modeNow === "saved") return void keep({ kind: "given", saved: pickedNow });
    const v = typed() ? typedValue() : (field?.read() ?? "");
    if (v === null) return;
    if (tooBigSecret(v)) return void setErr(SAY.tooBig);
    if (exists()) return void setReplacing(true);
    void keep({ kind: "given", secret: v });
  };
  const replaceNow = () => {
    setReplacing(false);
    const v = typed() ? typedValue() : (field?.read() ?? "");
    if (!v) return;
    void keep({ kind: "given", secret: v, replace: true });
  };

  // ---- Words in place of a secret (the ask's page) ----
  const sendWords = async (sure: boolean, e?: Event) => {
    if (busy() || !props.live) return;
    const text = (words?.value ?? "").trim();
    if (!text) {
      setErr(SAY.writeAnswer);
      return void words?.focus();
    }
    if (!sure && looksSecret(text)) {
      setErr("");
      setGuard(true);
      return void requestAnimationFrame(() => document.getElementById(`${id}-gm`)?.focus());
    }
    if (props.beforeSend && !props.beforeSend(e)) return;
    setGuard(false);
    setBusy(true);
    if (!(await readied({ kind: "text", text }))) return;
    const [ask, part] = [askId(), pid()];
    const got = await sendValue({ kind: "text", text });
    if (gone) return;
    setBusy(false);
    if (got.ok) {
      lastWords = text;
      if (words) words.value = "";
      release(askId(), pid());
      justKept = true;
      return;
    }
    const r = secretRefusal(got.reason, got.rejected, { name: s().name, who: who(), exists: exists() });
    if (r.rewritten) refusedAsRewritten(ask, part, r.words);
    setErr(r.words);
  };
  /** The guard's safe way: all of the words, cleaned as a paste is, into the covered field. Nothing is sent. */
  const moveIn = (raw: string) => {
    touched = true;
    setMode("paste");
    setErr("");
    queueMicrotask(() => field?.setValueFromMove(raw));
  };
  const toField = () => {
    const t = words?.value ?? "";
    if (words) words.value = "";
    moveIn(t);
  };
  const undo = async () => {
    // Held before the answer is taken back: the record reopening the part can draw the words' field before the hub's
    // answer is read here, and the field takes them as it mounts.
    wordsBack = lastWords || str(value().text);
    const a = await send("ask.take_back", { ask: askId(), part: pid() }).answer.catch(() => ({ ok: false }));
    if (gone) return;
    if (!a.ok) {
      wordsBack = "";
      return;
    }
    touched = true;
    modeNow = "words";
    setModeSig("words");
  };
  const wordsRef = (el: HTMLTextAreaElement) => {
    words = el;
    if (wordsBack) {
      el.value = wordsBack;
      wordsBack = "";
      requestAnimationFrame(() => el.isConnected && el.focus());
    }
  };

  // Words handed over from a thread's composer: taken into the field as the ask's page draws this part.
  if (!props.inline) {
    queueMicrotask(() => {
      const text = moved.get(askId());
      // Taken off on every look, whatever is done with it: words never linger in memory.
      moved.delete(askId());
      if (text === undefined || gone || untrack(sealed) || untrack(blocked) || untrack(typed) || !untrack(() => props.live)) return;
      moveIn(text);
    });
  }

  // ---- The thread's composer: words that look like a secret go into this card's field ----
  let unfill: (() => void) | undefined;
  onCleanup(() => unfill?.());
  createEffect(
    () => (props.inline && props.live && !sealed() && !typed() ? str(props.ask.thread) : ""),
    (t) => {
      unfill?.();
      unfill = undefined;
      if (!t) return;
      const fill: Fill = (text) => {
        if (gone || untrack(sealed) || untrack(busy) || untrack(blocked)) return false;
        moveIn(text);
        requestAnimationFrame(() => document.getElementById(id)?.scrollIntoView({ block: "nearest" }));
        return true;
      };
      unfill = registerFill(t, id, fill);
    },
  );

  // ---- What is drawn ----
  const code = (name: string) => <code class="um-secret-nm">{name}</code>;
  const link = () => {
    const at = s().setup;
    if (!at) return null;
    // The mark for "opens somewhere else" stays on the line of the address's last letters: it never stands alone.
    const end = (cls: string, t: string) => {
      const cut = Math.max(0, t.length - 6);
      return (
        <>
          <Show when={cut}>
            <span class={cls}>{t.slice(0, cut)}</span>
          </Show>
          <span class={`${cls} um-secret-end`}>
            {t.slice(cut)}
            <Ic i="i-open" class="u-ic" />
          </span>
        </>
      );
    };
    return (
      <a class="um-secret-url" href={at.href} target="_blank" rel="noopener noreferrer" aria-label={`${at.host}${at.path}, opens in a new tab`}>
        <Show when={at.path} fallback={end("um-secret-host", at.host)}>
          <span class="um-secret-host">{at.host}</span>
          {end("um-secret-path", at.path)}
        </Show>
      </a>
    );
  };
  type F = { k: string; v: JSX.Element; help?: string; long?: boolean };
  const facts = createMemo((): F[] => {
    const sp = s();
    const kept = sealed() && !inWords() ? str(value().kept) || sp.name : sp.name;
    const open = !sealed();
    const out: F[] = [{ k: "Name", v: code(kept), help: open && exists() && !blocked() ? SAY.exists : undefined, long: kept.length > 24 }];
    if (sp.kind !== "generic") out.push({ k: "Kind", v: <KindChip kind={sp.kind} /> });
    if (sp.label) out.push({ k: "Label", v: sp.label, long: sp.label.length > 24 });
    if (sp.service) out.push({ k: "Service", v: sp.service, long: sp.service.length > 24 });
    if (sp.env && sp.env !== kept) out.push({ k: "Used as", v: <code>{sp.env}</code>, help: inWords() ? undefined : aliasHelp(who()), long: sp.env.length > 24 });
    // Never a sentence about a save the hub will refuse: a name this ask cannot reach says so below instead.
    if (open && mode() !== "words" && !blocked()) out.push({ k: "Who can use it", v: whoCanUse(at(), exists() || mode() === "saved") });
    if (open && sp.setup) out.push({ k: "Get one at", v: link(), long: true });
    return out;
  });

  const segValue = () => (mode() === "saved" ? "saved" : "paste") as "paste" | "saved";
  const H = (p: { children: JSX.Element }) => (props.heading === "h3" ? <h3 class="um-secret-q" id={`${id}-h`}>{p.children}</h3> : <h4 class="um-secret-q" id={`${id}-h`}>{p.children}</h4>);

  const doneLine = (children: JSX.Element) => (
    <p
      class="um-secret-done"
      tabindex="-1"
      ref={(el) => {
        if (justKept) {
          justKept = false;
          requestAnimationFrame(() => el.isConnected && el.focus({ preventScroll: true }));
        }
      }}
    >
      <Show when={!phone()}>
        <Ic i="i-check" class="u-ic" />
      </Show>
      <span>{children}</span>
    </p>
  );

  const openBar = () => (
    <>
      <div class="um-secret-acts">
        <button
          type="button"
          class="u-btn pri"
          data-hold=""
          ref={(el) => (primary = el)}
          aria-disabled={!ready() || busy() ? "true" : undefined}
          aria-busy={busy() ? "true" : undefined}
          aria-describedby={`${id}-why`}
          onClick={(e) => press(e)}
        >
          <span>{label()}</span>
        </button>
        <Show when={props.words && !props.inline && !phone()}>
          <button type="button" class="um-secret-lk" disabled={busy()} onClick={() => ((touched = true), setMode("words"), queueMicrotask(() => words?.focus()))}>
            {SAY.inWords}
          </button>
        </Show>
        {props.trail}
      </div>
      <p class="um-secret-why" id={`${id}-why`} role="status" hidden={!whyShown() || ready()}>
        {why()}
      </p>
      <p class="um-secret-err" role="alert" hidden={!err()}>
        {err()}
      </p>
      <Show when={props.words && !props.inline && phone()}>
        <div class="um-secret-lks">
          <button type="button" class="um-secret-lk" disabled={busy()} onClick={() => ((touched = true), setMode("words"), queueMicrotask(() => words?.focus()))}>
            {SAY.inWords}
          </button>
        </div>
      </Show>
    </>
  );

  // A name this ask cannot save or use: no primary; words remain (the ask's page), and the card's row its own way out.
  const blockedBar = () => (
    <>
      <div class="um-secret-acts">
        <Show when={props.words && !props.inline}>
          <button type="button" class="um-secret-lk" onClick={() => ((touched = true), setMode("words"), queueMicrotask(() => words?.focus()))}>
            {SAY.inWords}
          </button>
        </Show>
        {props.trail}
      </div>
      <p class="um-secret-err" role="alert" hidden={!err()}>
        {err()}
      </p>
    </>
  );

  const wordsBar = () => (
    <>
      <label class="um-secret-wf">
        <span class="u-sr">{SAY.yourAnswer}</span>
        <textarea
          ref={wordsRef}
          rows={1}
          class="u-input"
          placeholder={SAY.yourAnswer}
          aria-describedby={`${id}-pv`}
          readonly={busy()}
          onInput={() => (setErr(""), setGuard(false))}
        />
      </label>
      <p class="um-secret-alw" id={`${id}-pv`} hidden={guard()}>
        {"Words are kept with the ask, so leave the value itself out."}
      </p>
      <div class="um-secret-acts" hidden={guard()}>
        <button type="button" class="u-btn pri" data-hold="" aria-busy={busy() ? "true" : undefined} aria-disabled={busy() ? "true" : undefined} onClick={(e) => void sendWords(false, e)}>
          <span>{busy() ? SAY.sending : SAY.sendAnswer}</span>
        </button>
        <Show when={!phone()}>
          <button type="button" class="um-secret-lk" disabled={busy()} onClick={() => (setMode(back), queueMicrotask(() => (back === "saved" ? focusMissing() : field?.focus())))}>
            {SAY.withSecret}
          </button>
        </Show>
      </div>
      <p class="um-secret-err" role="alert" hidden={!err()}>
        {err()}
      </p>
      <div class="um-secret-guard" role="alert" hidden={!guard()}>
        <p>{looksLine(who())}</p>
        <div class="um-secret-acts">
          <button type="button" class="u-btn pri" id={`${id}-gm`} onClick={toField}>
            <span>{SAY.move}</span>
          </button>
          <button type="button" class="u-btn" onClick={(e) => void sendWords(true, e)}>
            <span>{SAY.asWords}</span>
          </button>
        </div>
      </div>
      <Show when={phone() && !guard()}>
        <div class="um-secret-lks">
          <button type="button" class="um-secret-lk" disabled={busy()} onClick={() => setMode(back)}>
            {SAY.withSecret}
          </button>
        </div>
      </Show>
    </>
  );

  const sealedBar = () => (
    <Show
      when={!inWords()}
      fallback={
        <>
          {doneLine(SAY.answeredInWords)}
          {/* Taken back as for any ask, the ask open or answered (a one-part ask is answered by its only answer). */}
          <Show when={!props.inline && (str(props.ask.state) === "open" || str(props.ask.state) === "answered")}>
            <div class="um-secret-acts">
              <button type="button" class="u-btn" onClick={() => void undo()}>
                <span>Undo</span>
              </button>
            </div>
          </Show>
        </>
      }
    >
      {(() => {
        const how = () => howKeptOf(value()) ?? "used_saved";
        return (
          <Show when={str(value().kind) === "given"} fallback={doneLine("Answered")}>
            <Show when={props.inline}>
              <p class="um-secret-ya">You answered</p>
            </Show>
            {doneLine(
              <>
                {DONE[how()]}
                {code(str(value().kept) || s().name)}
              </>,
            )}
            <p class="um-secret-reach">{reachDone(how(), at())}</p>
            <p class="um-secret-mng">{SAY.manage}</p>
          </Show>
        );
      })()}
    </Show>
  );

  return (
    <div class={{ "um-secret-wrap": true, "um-secret-inl": !!props.inline, "um-secret-stick": !!props.stick && !props.inline && !sealed() }} aria-busy={busy() ? "true" : undefined}>
      <section class="um-secret" id={id} data-part={pid()} data-kind="secret" data-mode={sealed() ? "sealed" : mode()} aria-labelledby={props.heading ? `${id}-h` : undefined} aria-label={props.heading ? undefined : secretQuestion(s())} data-secret-kind={s().kind}>
        <Show when={props.heading}>
          <H>{secretQuestion(s())}</H>
        </Show>
        <dl class="u-facts um-secret-facts">
          <For each={facts()}>
            {(f) => (
              <div class={f.long ? "long" : undefined}>
                <dt>{f.k}</dt>
                <dd>{f.v}</dd>
                <Show when={f.help}>
                  <dd class="u-facts-h">{f.help}</dd>
                </Show>
              </div>
            )}
          </For>
        </dl>
        <Show when={!sealed() && props.live && blocked() && mode() !== "words"}>
          <p class="u-note um-secret-blocked" role="status">
            <Ic i="i-lock" class="u-ic" />
            <span>{blockedLine(s().name, who())}</span>
          </p>
        </Show>
        <Show when={!sealed() && props.live && !blocked()}>
          <Show when={names().length > 0 && mode() !== "words"}>
            <Seg
              label={SAY.howLabel}
              class="um-secret-seg"
              value={segValue()}
              disabled={busy()}
              options={[
                { value: "paste", name: SAY.pasteOne },
                { value: "saved", name: SAY.useSaved },
              ]}
              onChange={(v) => {
                touched = true;
                setMode(v);
              }}
            />
          </Show>
          <div hidden={mode() !== "paste" || typed()}>
            <SealedSecretField
              id={`${id}-f`}
              name={s().name}
              placeholder={exists() ? SAY.pasteNew : SAY.paste}
              busy={busy()}
              denied={() => deniedLine(phone(), onMac())}
              onMetaChange={(m) => {
                setEmpty(m.empty);
                // A value under the member's hand: the part never switches away from it by itself.
                if (!m.empty) {
                  touched = true;
                  setWhyShown(false);
                }
              }}
              onOverLimit={(msg) => setErr(msg)}
              handleRef={(h) => {
                // Emptied, the sealed field empties a typed secret's fields with it: every path that clears the value
                // (taken, swapped in flight, refused) clears whichever fields hold it.
                field = { ...h, clear: (...a: Parameters<SealedSecretFieldHandle["clear"]>) => (h.clear(...a), typedFields?.wipe()) };
              }}
            />
          </div>
          <Show when={typed()}>
            <div class="um-secret-typed" hidden={mode() !== "paste"}>
              <TypedSecretFields
                kind={s().kind}
                fields={customFields()}
                id={`${id}-t`}
                busy={busy()}
                onFilled={(full) => {
                  setEmpty(!full);
                  if (full) {
                    touched = true;
                    setWhyShown(false);
                  }
                }}
                handleRef={(h) => (typedFields = h)}
                onEnter={() => press()}
              />
            </div>
          </Show>
          <Show when={names().length > 0}>
            <fieldset class="um-secret-pick" hidden={mode() !== "saved"} disabled={busy()}>
              <legend class="u-sr">{SAY.savedLegend}</legend>
              <For each={names()}>
                {(n) => (
                  <label class="um-secret-o">
                    <input
                      type="radio"
                      name={`${id}-pick`}
                      value={n}
                      checked={picked() === n}
                      onChange={() => {
                        touched = true;
                        setPicked(n);
                        setErr("");
                        setWhyShown(false);
                      }}
                    />
                    <span class="um-secret-ot">
                      <b>{n}</b>
                      <Show when={n === s().name}>
                        <span class="um-secret-x">{SAY.asked}</span>
                      </Show>
                    </span>
                    <Show when={phone()}>
                      <Ic i="i-check" class="u-ic um-secret-ok" />
                    </Show>
                  </label>
                )}
              </For>
            </fieldset>
          </Show>
          <Show when={mode() !== "words"}>
            <p class="u-note um-secret-trust">
              <Ic i="i-lock" class="u-ic" />
              <span>{trustLine(who(), mode() === "saved")}</span>
            </p>
          </Show>
        </Show>
      </section>
      <Show when={sealed() || props.live}>
        <div class="um-secret-bar" role="group" aria-label={SAY.yourAnswer}>
          <Show when={!sealed()} fallback={sealedBar()}>
            <Show when={mode() === "words"} fallback={blocked() ? blockedBar() : openBar()}>
              {wordsBar()}
            </Show>
          </Show>
        </div>
      </Show>
      <Sheet
        open={replacing()}
        title={
          <>
            Replace {code(s().name)}?
          </>
        }
        class="um-secret-rs"
        initialFocus=".um-secret-keep"
        onClose={() => {
          setReplacing(false);
          requestAnimationFrame(() => primary?.focus());
        }}
        foot={
          <>
            <button type="button" class="u-btn um-secret-keep" onClick={() => (setReplacing(false), requestAnimationFrame(() => primary?.focus()))}>
              <span>{SAY.keepSaved}</span>
            </button>
            <button type="button" class="u-btn danger" onClick={replaceNow}>
              <span>{SAY.replace}</span>
            </button>
          </>
        }
      >
        <p>{SAY.replaceLead}</p>
      </Sheet>
    </div>
  );
}
