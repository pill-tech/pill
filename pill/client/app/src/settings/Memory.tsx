// Memory in the system window. What it holds and how far its index has come (live from the hub's health row), the
// model it answers with (the built-in `recall` role, auto until one is picked), a search and a question over it
// (`recall.search`, `recall.ask`: the same reads agents use), and past work brought in: the harness sessions each
// connected machine has, imported with a tap and read by the hub (`memory.detect`, `source.add`), and session files
// in the open format picked on this device, checked here line by line, then uploaded in batches
// (`memory.import_sessions`). Memory also grows on its own from threads and discussions. Imported sessions are
// for Memory only: searched and read, never carried on as threads.

import { For, Show, createEffect, createMemo, createRoot, runWithOwner, createSignal, onCleanup, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { copyWhole, read, send, useHealth, useRows, useRowsIn, useRowsLoaded } from "../sync";
import { useModel } from "../model";
import { Ic, Pg, str } from "../ui";
import { Collapsible, CollapsiblePanel, CollapsibleTrigger } from "@ui-sdk/solid/collapsible";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/solid/segmented-control";
import { Picker } from "../thread/Picker";
import { pillRouterSwitches, runsBare } from "./harnessAuth";
import { lagWords } from "../shell/lag";
import { plainWords } from "../shell/refusals";
import { hasFeature } from "../features";
import { hubIsThisComputer } from "../shell/link";
import { addsOf, foundRows, harnessLabel, lineOf, rowNow, severalMachines, titleOf } from "../memory/found";
import type { FoundRow as Found, RowNow } from "../memory/found";
import { modelWords } from "../thread/modelWords";
import { WHENS, WHEN_LABEL, askedOf, day, hitsOf, whenArgs } from "./memoryWords";
import type { Asked, Hit, When } from "./memoryWords";
import { Why, useAct } from "./Form";
import { Confirm } from "./Overlay";
import { LActs, LDanger, LEmpty, LModel, LPage, LRow, LRows, LSection } from "./DetailParts";
import { toast } from "../kit/Toast";
import { BATCH_BYTES_MOST, FILES_MOST, FILE_BYTES_MOST, agentPrompt, batches, codeRuns, sessionChecker, sessionFilesOf, tooBig } from "./sessionFormat";
import type { Checked, FormatInfo } from "./sessionFormat";
import { machineAwayWord } from "./nodeStorageModel";
import { awaySaid, awayWord, machineHealth } from "./placesWords";
import type { Away } from "./placesWords";
import "../design/memory.css";
import "../design/r5b-ops.css";
import { notFound } from "./shared";
import "../i18n/catalogs/en/memory";
import "../i18n/catalogs/en/settingsInline";
import { t } from "../i18n/t";
import { factComma } from "./commas";

type Folder = { folder?: string; exists?: boolean; count?: number; bytes?: number; newest?: number | null };
type Harness = { harness?: string; installed?: boolean; sessions?: Folder | null; usage_only?: boolean; error?: string | null };
type Machine = { node?: string; name?: string; connected?: boolean; harnesses?: Harness[]; error?: string | null };
type Detected = { machines?: Machine[]; uploaded?: number; format?: FormatInfo };

const count = (n: number, one: string) => `${n.toLocaleString("en-GB")} ${n === 1 ? one : `${one}s`}`;
const REACH = /no answer from the hub|not reached|unreachable|timed? ?out|network|offline|not connected|closed/i;
const SOURCE_STATE: Record<string, string> = { get indexing() { return t("memory.memory.reading"); }, get failed() { return t("memory.memory.notRead"); } };

/** How a source stands. `away`: why its machine is away while it is, said with the machine named ("Machine updating"): the row is the folder's. */
function stateOf(s: Row, away: Away) {
  const st = (s.state ?? {}) as Row;
  const k = typeof s.state === "string" ? s.state : str(st.kind);
  return { kind: k, word: k === "offline" ? machineAwayWord(away) : (SOURCE_STATE[k] ?? ""), bad: k === "failed" };
}

/** How far a folder read in place has come, in a few words. */
function progress(s: Row, away: Away): string {
  const st = stateOf(s, away);
  const n = Number(s.sessions ?? 0);
  const done = Number(s.indexed ?? 0);
  if (st.kind === "indexing") return n ? t("memory.memory.reading2", { done: done.toLocaleString("en-GB"), n: n.toLocaleString("en-GB") }) : t("memory.memory.reading");
  if (st.word) return st.word;
  return n ? t(n === 1 ? "memory.count.moreSessions.noOne" : "memory.count.moreSessions.noMany", { n }) : t("memory.memory.imported");
}

/** A problem as the hub writes it, its fields and values in code. */
function Problem(props: { text: string }): JSX.Element {
  return (
    <li>
      <For each={codeRuns(props.text)}>{(r) => (r.code ? <code>{r.text}</code> : <>{r.text}</>)}</For>
    </li>
  );
}

/** Per file: its name and what is wrong with it. */
function Refused(props: { files: Array<{ name: string; problems: string[] }>; label: string }): JSX.Element {
  return (
    <ul class="mmbad" aria-label={props.label}>
      <For each={props.files} keyed={(f) => f.name}>
        {(f) => (
          <li>
            <b class="one">{f().name}</b>
            <ul class="mmpr">
              <For each={f().problems}>{(p) => <Problem text={p} />}</For>
            </ul>
          </li>
        )}
      </For>
    </ul>
  );
}

/** Harness folders on the connected machines, each imported with a tap. */
type Picked = Checked & { file: File; bytes: number };
/** What an upload came to; `left`: the files a failed batch and the ones after it never got to the hub. */
type Told = { accepted: number; refused: Array<{ name: string; problems: string[] }>; why: string; left: Picked[] };

const uploadRefusal = (e: unknown): string => {
  const m = e instanceof Error ? e.message : str(e);
  if (REACH.test(m)) return t("memory.memory.couldntReachHubTryAgain");
  if (/at most/i.test(m)) return t("memory.memory.tooMuchOneUploadPick");
  return t("memory.memory.couldntUploadTryAgain");
};

/** Session files picked on this device: checked here, then the right ones uploaded. */
// An upload outlives its page (P2-7): what was checked, how far it went, what was refused and what is left to Retry
// are kept here, so Back and a return find it as it was, and Memory's row in the list of areas can say "{n} not sent".
const [checking, setChecking] = createSignal(false, { ownedWrite: true });
const [picked, setPicked] = createSignal<Picked[] | null>(null, { ownedWrite: true });
const [skipped, setSkipped] = createSignal(0, { ownedWrite: true });
const [sending, setSending] = createSignal<{ done: number; of: number } | null>(null, { ownedWrite: true });
const [told, setTold] = createSignal<Told | null>(null, { ownedWrite: true });
let pick = 0;

/** How many sessions an upload has left to send (its Retry): 0 when none waits. */
export const notSent = (): number => told()?.left.length ?? 0;

function Upload(props: { format: FormatInfo | undefined; uploaded: () => void }): JSX.Element {
  let folderIn!: HTMLInputElement;
  let filesIn!: HTMLInputElement;
  const good = () => (picked() ?? []).filter((p) => p.ok);
  const bad = () => (picked() ?? []).filter((p) => !p.ok);
  const take = async (list: FileList | null, fromFolder: boolean) => {
    const all = [...(list ?? [])];
    if (!all.length) return;
    const mine = ++pick;
    setTold(null);
    setChecking(true);
    const { sessions, skipped: passed } = fromFolder ? sessionFilesOf(all) : { sessions: all, skipped: 0 };
    const most = props.format?.file_bytes_most ?? FILE_BYTES_MOST;
    const check = sessionChecker(most);
    // One file at a time, its text dropped once checked: Upload reads it again, a batch at a time.
    const checked: Picked[] = [];
    for (const file of sessions) {
      if (file.size > most) {
        // Too big to be taken: said from its size, never read in.
        checked.push({ ...tooBig(file.name, most), file, bytes: file.size });
        continue;
      }
      const text = await file.text().catch(() => null);
      if (mine !== pick) return;
      const c = text === null ? { name: file.name, ok: false, entries: 0, problems: [t("memory.memory.fileCouldntReadDevice")] } : check(file.name, text);
      checked.push({ name: c.name, ok: c.ok, id: c.id, entries: c.entries, problems: c.problems, file, bytes: file.size });
    }
    if (mine !== pick) return;
    setPicked(checked);
    setSkipped(passed);
    setChecking(false);
    folderIn.value = "";
    filesIn.value = "";
  };
  const clear = () => {
    pick++;
    setPicked(null);
    setSkipped(0);
    setTold(null);
    setChecking(false);
  };
  /** Uploads the files, a batch at a time, each file's text read only for its batch. A retry carries on the count. */
  const upload = async (retry = false) => {
    const before = retry ? told() : null;
    const files = before ? before.left : good();
    if (!files.length || sending()) return;
    const groups = batches(files, props.format?.files_most ?? FILES_MOST, props.format?.batch_bytes_most ?? BATCH_BYTES_MOST);
    const out: Told = { accepted: before?.accepted ?? 0, refused: [...(before?.refused ?? [])], why: "", left: [] };
    setSending({ done: 0, of: files.length });
    let done = 0;
    for (const group of groups) {
      try {
        const sent = await Promise.all(group.map(async (p) => ({ name: p.name, text: await p.file.text() })));
        const a = await read<{ accepted?: number; files?: Array<{ name?: string; accepted?: boolean; problems?: string[] }> }>("memory.import_sessions", { files: sent });
        for (const f of a.files ?? []) {
          if (f.accepted) out.accepted += 1;
          else out.refused.push({ name: str(f.name), problems: f.problems?.length ? f.problems : [t("memory.memory.notTaken")] });
        }
      } catch (e) {
        // Nothing dropped: this batch and every one after it are kept for Retry.
        out.why = uploadRefusal(e);
        out.left = files.slice(done);
        break;
      }
      done += group.length;
      setSending({ done, of: files.length });
    }
    setSending(null);
    setPicked(null);
    setSkipped(0);
    setTold(out);
    if (out.accepted) props.uploaded();
  };
  const summary = () => {
    const parts = [t(good().length === 1 ? "memory.memory.sessionsReady.one" : "memory.memory.sessionsReady.many", { n: good().length })];
    if (bad().length) parts.push(t("memory.memory.cantRead", { n: bad().length.toLocaleString("en-GB") }));
    if (skipped()) parts.push(t(skipped() === 1 ? "memory.memory.otherFilesSkipped.one" : "memory.memory.otherFilesSkipped.many", { n: skipped() }));
    return parts.join(factComma());
  };
  return (
    <LSection find="Session files" name={t("memory.memory.sessionFiles")} id="mm-ul" class="mmul">
      <input
        ref={(el: HTMLInputElement) => {
          folderIn = el;
          el.setAttribute("webkitdirectory", "");
          el.webkitdirectory = true;
        }}
        class="mmfi"
        type="file"
        multiple
        hidden tabindex="-1" aria-hidden="true" data-pick="folder" onChange={(e) => void take(e.currentTarget.files, true)} />
      <input ref={(el: HTMLInputElement) => (filesIn = el)} class="mmfi" type="file" multiple accept=".jsonl,application/jsonl,application/x-ndjson" hidden tabindex="-1" aria-hidden="true" data-pick="files" onChange={(e) => void take(e.currentTarget.files, false)} />
      <Show when={!picked() && !sending()}>
        <LActs>
          <button type="button" class="u-btn" disabled={checking()} onClick={() => folderIn.click()}>
            <Ic i="i-folder" class="ic s" />
            {t("memory.memory.chooseFolder")}
          </button>
          <button type="button" class="u-btn" disabled={checking()} onClick={() => filesIn.click()}>
            <Ic i="i-doc" class="ic s" />
            {t("memory.memory.chooseFiles")}
          </button>
          <Show when={checking()}>
            <span class="q" role="status">
              {t("memory.memory.checking")}
            </span>
          </Show>
        </LActs>
      </Show>
      <Show when={picked()}>
        <div class="mmck">
          <p class="mmsum" role="status">
            {summary()}
          </p>
          <Show when={bad().length}>
            <Refused files={bad()} label={t("memory.memory.filesCantRead")} />
          </Show>
          <LActs>
            <button type="button" class="u-btn pri" disabled={!good().length || !!sending()} onClick={() => void upload()}>
              <Show when={sending()} fallback={good().length ? t(good().length === 1 ? "memory.memory.uploadSessions.one" : "memory.memory.uploadSessions.many", { n: good().length }) : t("memory.memory.upload")}>
                {(s) => t("memory.memory.uploading", { done: s().done.toLocaleString("en-GB"), of: s().of.toLocaleString("en-GB") })}
              </Show>
            </button>
            <button type="button" class="u-btn" disabled={!!sending()} onClick={clear}>
              {t("memory.memory.cancel")}
            </button>
          </LActs>
        </div>
      </Show>
      <Show when={told()}>
        {(one) => (
          <div class="mmdone">
            <p class="mmsum" role="status">
              {[one().accepted ? t(one().accepted === 1 ? "memory.memory.sessionsImported.one" : "memory.memory.sessionsImported.many", { n: one().accepted }) : "", one().refused.length ? t("memory.memory.refused", { n: one().refused.length.toLocaleString("en-GB") }) : "", one().left.length ? t("memory.memory.notSent", { n: one().left.length.toLocaleString("en-GB") }) : ""].filter(Boolean).join(factComma()) || (one().why ? "" : t("memory.memory.nothingImported"))}
            </p>
            <Show when={one().refused.length}>
              <Refused files={one().refused} label={t("memory.memory.filesHubRefused")} />
            </Show>
            <Why why={one().why} />
            <Show when={one().left.length}>
              <LActs>
                <button type="button" class="u-btn pri" disabled={!!sending()} onClick={() => void upload(true)}>
                  <Show when={sending()} fallback={t(one().left.length === 1 ? "memory.memory.retrySessions.one" : "memory.memory.retrySessions.many", { n: one().left.length })}>
                    {(s) => t("memory.memory.uploading", { done: s().done.toLocaleString("en-GB"), of: s().of.toLocaleString("en-GB") })}
                  </Show>
                </button>
                <button type="button" class="u-btn" disabled={!!sending()} onClick={() => setTold(null)}>
                  {t("memory.memory.cancel")}
                </button>
              </LActs>
            </Show>
          </div>
        )}
      </Show>
      <CopyPrompt format={props.format} />
    </LSection>
  );
}

/** The prompt that tells an agent the format, copied with a tap. */
function CopyPrompt(props: { format: FormatInfo | undefined }): JSX.Element {
  const [state, setState] = createSignal<"" | "copied" | "failed">("");
  let timer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(timer));
  const text = () => agentPrompt(props.format);
  const copy = async () => {
    const t = text();
    let ok = false;
    try {
      await navigator.clipboard.writeText(t);
      ok = true;
    } catch {
      // No clipboard permission (an insecure page, a strict browser): the old way, through a selection.
      const area = document.createElement("textarea");
      area.value = t;
      area.setAttribute("readonly", "");
      area.style.position = "fixed";
      area.style.opacity = "0";
      document.body.append(area);
      area.select();
      try {
        ok = document.execCommand("copy");
      } catch {
        ok = false;
      }
      area.remove();
    }
    setState(ok ? "copied" : "failed");
    clearTimeout(timer);
    if (ok) timer = setTimeout(() => setState(""), 2000);
  };
  return (
    <div class="mmcp">
      <span class="q">{t("memory.memory.sessionsAnotherFormat")}</span>
      <button type="button" class="u-btn" data-copied={state() === "copied" ? "" : undefined} aria-label={state() === "copied" ? t("memory.memory.promptCopied") : t("memory.memory.copyPrompt")} onClick={() => void copy()}>
        <Ic i={state() === "copied" ? "i-check" : "i-copy"} class="ic s" />
        {state() === "copied" ? t("memory.memory.copied") : t("memory.memory.copyPrompt")}
      </button>
      <Show when={state() === "failed"}>
        <label class="mmpt">
          <span class="sr">{t("memory.memory.prompt")}</span>
          <textarea readonly rows={6} value={text()} onFocus={(e) => e.currentTarget.select()} />
        </label>
      </Show>
    </div>
  );
}

// ------------------------------------------------------------ the index, live

const num = (n: number) => n.toLocaleString("en-GB");

// ------------------------------------------------------------ the model

type Pick = { model?: string | null; harness?: string | null; effort?: string | null };
type JobModel = { set?: string; is_auto?: boolean; effort_set?: string | null; auto?: Pick | null; in_use?: Pick | null };

// ------------------------------------------------------------ search and ask

function HitRow(props: { hit: Hit }): JSX.Element {
  const [open, setOpen] = createSignal(false);
  const more = () => props.hit.full && props.hit.full !== props.hit.snippet;
  return (
    <li class="mmh">
      <Collapsible open={open()} onOpenChange={(o: boolean) => setOpen(o)}>
        <CollapsibleTrigger class="mmht" disabled={!more()}>
          <span class="mmhn">
            <b class="one">{props.hit.title}</b>
            <span class="q one">{[props.hit.source, day(props.hit.at)].filter(Boolean).join(factComma())}</span>
          </span>
          <Show when={more()}>
            <Ic i="i-chev" class="ic s mmhv" />
          </Show>
        </CollapsibleTrigger>
        <Show when={!open()}>
          <p class="mmhs">{props.hit.snippet}</p>
        </Show>
        <CollapsiblePanel class="mmhp">
          <p class="mmhs mmhf">{props.hit.full}</p>
        </CollapsiblePanel>
      </Collapsible>
    </li>
  );
}

type Scope = { when: When; from: string; to: string };

/** Search Memory, or ask it a question: the same reads, ranks and reach an agent's `recall_search` and `recall_ask` have. */
function RecallSearch(): JSX.Element {
  const [mode, setMode] = createSignal<"search" | "ask">("search");
  const [q, setQ] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [why, setWhy] = createSignal("", { ownedWrite: true });
  const [hits, setHits] = createSignal<Hit[] | null>(null, { ownedWrite: true });
  const [asked, setAsked] = createSignal<Asked | null>(null, { ownedWrite: true });
  const [when, setWhen] = createSignal<When>("all");
  const [from, setFrom] = createSignal("");
  const [to, setTo] = createSignal("");
  // The range as last picked, kept beside the signals: a signal set in a handler reads its old value until the
  // next flush, so a search started by that same handler takes the range from here.
  const scope: Scope = { when: "all", from: "", to: "" };
  let n = 0;
  const run = async () => {
    const words = q().trim();
    if (!words) return;
    const mine = ++n;
    const range = whenArgs(scope.when, scope.from, scope.to, Date.now());
    setBusy(true);
    setWhy("");
    try {
      if (mode() === "search") {
        const a = await read<Row>("recall.search", { query: words, limit: 20, ...range });
        if (mine !== n) return;
        setHits(hitsOf(a));
      } else {
        const a = await read<Row>("recall.ask", { question: words, ...range });
        if (mine !== n) return;
        setAsked(askedOf(a));
      }
    } catch (e) {
      if (mine === n) setWhy(plainWords(e, mode() === "search" ? t("memory.memory.couldntSearchTryAgain") : t("memory.memory.couldntAskTryAgain")));
    } finally {
      if (mine === n) setBusy(false);
    }
  };
  const switchTo = (m: "search" | "ask") => (n++, setMode(m), setBusy(false), setWhy(""));
  // A new range searches again at once; an answer from another range is not left standing.
  const rescope = (next: Partial<Scope>) => {
    Object.assign(scope, next);
    if (next.when !== undefined) setWhen(next.when);
    if (next.from !== undefined) setFrom(next.from);
    if (next.to !== undefined) setTo(next.to);
    if (mode() === "search" && q().trim() && (hits() || busy())) return void run();
    n++;
    setBusy(false);
    setWhy("");
    if (mode() === "ask") setAsked(null);
  };
  return (
    <LSection find="Search or ask" name={t("memory.memory.searchAsk")} id="mm-q" class="mmq">
      <div class="mmqm">
        <SegmentedControl class="u-seg" aria-label={t("memory.memory.searchAsk")} value={mode()} onValueChange={(v: string | null) => v && switchTo(v as "search" | "ask")}>
          <SegmentedControlItem value="search">{t("memory.memory.search")}</SegmentedControlItem>
          <SegmentedControlItem value="ask">{t("memory.memory.ask")}</SegmentedControlItem>
        </SegmentedControl>
      </div>
      <form
        class="mmqf"
        role="search"
        onSubmit={(e) => {
          e.preventDefault();
          void run();
        }}
      >
        <label class="fld srch">
          <Ic i={mode() === "search" ? "i-search" : "i-memory"} class="ic s" />
          <span class="sr">{mode() === "search" ? t("memory.memory.searchMemory") : t("memory.memory.askMemory")}</span>
          <input type="search" value={q()} placeholder={mode() === "search" ? t("memory.memory.wordsNamesFiles") : t("memory.memory.whatDidWeDecideAbout")} autocorrect={mode() === "search" ? "off" : undefined} spellcheck="false" autocomplete="off" onInput={(e) => setQ(e.currentTarget.value)} />
        </label>
        <button type="submit" class="u-btn pri" disabled={busy() || !q().trim()}>
          {mode() === "search" ? t("memory.memory.search") : t("memory.memory.ask")}
        </button>
      </form>
      <div class="mmqw">
        <SegmentedControl class="u-seg" aria-label={t("memory.memory.when")} value={when()} onValueChange={(v: string | null) => v && rescope({ when: v as When })}>
          <For each={WHENS}>{(w) => <SegmentedControlItem value={w}>{WHEN_LABEL[w]}</SegmentedControlItem>}</For>
        </SegmentedControl>
        <Show when={when() === "dates"}>
          <div class="mmqds">
            <label class="mmqd">
              <span class="kl">{t("memory.memory.from")}</span>
              <span class="fld num">
                <input type="date" value={from()} max={to() || undefined} onChange={(e) => rescope({ from: e.currentTarget.value })} />
              </span>
            </label>
            <label class="mmqd">
              <span class="kl">{t("memory.memory.to")}</span>
              <span class="fld num">
                <input type="date" value={to()} min={from() || undefined} onChange={(e) => rescope({ to: e.currentTarget.value })} />
              </span>
            </label>
          </div>
        </Show>
      </div>
      <Show when={busy()}>
        <p class="q mmqb" role="status">
          {mode() === "search" ? t("memory.memory.searching") : t("memory.memory.readingWhatMemoryHolds")}
        </p>
      </Show>
      <Why why={why()} />
      <Show when={!busy() && mode() === "search" && hits()}>
        {(list) => (
          <Show when={list().length} fallback={<p class="q nil">{t("memory.memory.nothingFound")}</p>}>
            <ul class="mmhl" aria-label={t("memory.memory.results")}>
              <For each={list()} keyed={(h) => h.key}>
                {(h) => <HitRow hit={h()} />}
              </For>
            </ul>
          </Show>
        )}
      </Show>
      <Show when={!busy() && mode() === "ask" && asked()}>
        {(a) => (
          <div class="mman">
            <Show when={a().answer} fallback={<p class="q nil">{t("memory.memory.memoryHasNothing")}</p>}>
              <Show when={!(a().snippets && a().evidence.length)} fallback={<p class="mmant mmnone">{a().why ? t("memory.memory.noSummaryWhyFound", { why: a().why! }) : t("memory.memory.noSummaryFound")}</p>}>
                <p class="mmant">{a().answer}</p>
              </Show>
            </Show>
            <Show when={a().evidence.length}>
              <h3 class="mmanh">{t("memory.memory.sources")}</h3>
              <ol class="mmev">
                <For each={a().evidence}>
                  {(e) => (
                    <li>
                      <span class="q one">{[e.who, e.source, day(e.at)].filter(Boolean).join(factComma())}</span>
                      <span class="mmevt">{e.text}</span>
                    </li>
                  )}
                </For>
              </ol>
            </Show>
          </div>
        )}
      </Show>
    </LSection>
  );
}

// ------------------------------------------------------------ Memory, the area (Settings 5)
//
// UNIFIED_SPEC 7.12, Memory: the hub's memory, its index, model and search, and the past sessions put into it; the
// shipped tab's folds made pages. Addresses: `memory`, `memory/source/<source>`, `memory/search` and `memory/upload`.
// It sends what the app sends: `role.update` (the built-in `recall` role), `recall.search`, `recall.ask`,
// `memory.detect`, `source.add`, `source.remove` and `memory.import_sessions`. "Remove" asks first.

/** Where a page of an area leads (Settings.tsx's shell gives it). */
type GoTo = (area: string, path?: string[]) => void;

/** A source's part of an address: its id, never its name. */
const sourceKey = (s: Row) => str(s.id) || `${str(s.node)}:${str(s.path)}`;
/** The sources' names by their key, for the bar's title of a source's page. */
const [sourceNames, setSourceNames] = createSignal<Record<string, string>>({}, { ownedWrite: true });
/**
 * The sources as the hub lists them, read from a root of their own the first time a title asks: a source's page
 * opened by its address (a reload, a pasted link) names itself before Memory's own page was ever drawn.
 */
let sourcesRead: { rows: () => Row[]; loaded: () => boolean } | undefined;
const sourcesNow = () => (sourcesRead ??= runWithOwner(null, () => createRoot(() => useRowsLoaded("source", () => ({ kind: "source", order: [{ field: "name" }] }))))!);
/** A source's name by its key: as a page last listed it, else from the hub's list; "Not found" once that list is read without it. */
export function sourceTitle(id: string): string {
  const known = sourceNames()[id];
  if (known) return known;
  const listed = sourcesNow();
  const row = listed.rows().find((x) => sourceKey(x) === id);
  if (row) return str(row.name) || str(row.path);
  return listed.loaded() ? notFound() : "";
}

/** What `memory.detect` found on the machines, looked at once and again on "Look again". */
function useDetect() {
  const [detected, setDetected] = createSignal<Detected | null>(null);
  const [looking, setLooking] = createSignal(false);
  const [why, setWhy] = createSignal("");
  let n = 0;
  const load = async (fresh: boolean) => {
    await null;
    const mine = ++n;
    setLooking(true);
    try {
      const a = await read<Detected>("memory.detect", fresh ? { fresh: true } : {});
      if (mine !== n) return;
      setDetected(() => a);
      setWhy("");
    } catch (e) {
      if (mine !== n) return;
      setWhy(REACH.test(e instanceof Error ? e.message : str(e)) ? t("memory.memory.couldntReachHub") : t("memory.memory.couldntLook"));
    } finally {
      if (mine === n) setLooking(false);
    }
  };
  onSettled(() => void load(false));
  return { detected, looking, why, load };
}

/** The index's state in a few words, from the health row's `recall`: Checking, Up to date, Indexing, behind, Not answering. */
export function indexWord(r: Row): string {
  const pending = Number(r.pending ?? 0);
  const state = str(r.state) || (pending ? "behind" : "ok");
  if (r.known !== true) return t("memory.memory.checking");
  if (state === "error") return r.answering === false ? t("memory.memory.notAnswering") : t("memory.memory.behind", { lagWords: lagWords(Number(r.behind_s ?? 0)) });
  if (pending > 0) return Number(r.behind_s ?? 0) > 0 ? t("memory.memory.indexingBehind", { lagWords: lagWords(Number(r.behind_s ?? 0)) }) : t("memory.memory.indexing");
  return t("memory.memory.upDate");
}

// The health row, read once for the list of areas (Memory's line there is read outside any page of Memory's).
let health: (() => Row | null | undefined) | null = null;
const recallNow = (): Row => (((health ??= runWithOwner(null, () => createRoot(() => useHealth()))!)()?.recall ?? {}) as Row) || {};

/** What Memory says of itself on the list of areas: "{n} not sent" while an upload waits, else the index's state. */
export const memorySays = (): string => (notSent() > 0 ? t("memory.memory.notSent2", { notSent: notSent() }) : indexWord(recallNow()));
/** What waits for the member in Memory: an upload with sessions not sent counts 1. */
export const memoryWaits = (): number => (notSent() > 0 ? 1 : 0);

/** The section "Index": its state over the hub's reason while in trouble, what it holds, what waits, what it could not read. */
function IndexSection(): JSX.Element {
  const health = useHealth();
  const r = () => ((health()?.recall ?? {}) as Row) || {};
  const known = () => r().known === true;
  const pending = () => Number(r().pending ?? 0);
  const state = () => str(r().state) || (pending() ? "behind" : "ok");
  const word = () => indexWord(r());
  const error = () => (state() === "error" ? plainWords(r().error, r().answering === false ? t("memory.memory.memorysSearchIsntAnswering") : "") : "");
  return (
    <LSection find="Index" name={t("memory.memory.index")} class="mmix">
      <LRows>
        <LRow find="Status" name={t("memory.memory.status")} line={error() || undefined} value={word()} fault={known() && state() === "error"} />
        <Show when={known()}>
          <LRow find="Indexed" name={t("memory.memory.indexed")} value={num(Number(r().indexed ?? 0))} />
          <Show when={pending() > 0}>
            <LRow find="Waiting" name={t("memory.memory.waiting")} value={num(pending())} />
          </Show>
          <Show when={Number(r().failed ?? 0) > 0}>
            <LRow find="Not read" name={t("memory.memory.notRead")} value={num(Number(r().failed ?? 0))} fault />
          </Show>
        </Show>
      </LRows>
    </LSection>
  );
}

/** "Memory model": the model row of the built-in `recall` role, "Auto" for none; a plain row where the hub has none. */
function MemoryModelRow(): JSX.Element {
  const roles = useRows("role", () => ({ kind: "role" }));
  const role = () => roles().find((r) => str(r.built_in) === "recall");
  const m = useModel();
  const [defaults, setDefaults] = createSignal<JobModel | null>(null, { ownedWrite: true });
  let n = 0;
  // The default model, each harness's auth, its own model toggles (`routing`) and pill-router's switches move Auto too,
  // as on Naming.
  createEffect(
    () => `${str(role()?.model)}\u0001${str(role()?.harness)}\u0001${str(role()?.effort)}\u0001${JSON.stringify(m.workspace()?.default_model ?? null)}\u0001${JSON.stringify(m.workspace()?.routing ?? null)}\u0001${pillRouterSwitches(m.workspace())}`,
    () => {
      const mine = ++n;
      void read<Row>("settings.defaults")
        .then((d) => mine === n && setDefaults(() => (d.memory_model ?? null) as JobModel | null))
        .catch(() => {});
    },
  );
  const auto = () => {
    const chosen = str(role()?.model);
    return !chosen || chosen.toLowerCase() === "auto";
  };
  const autoLine = () => {
    const p = defaults()?.in_use ?? defaults()?.auto ?? null;
    // The model as the workspace lists it, else its slug in words (`claude-haiku-5-5` is Claude Haiku 5.5), never the slug.
    return p?.model ? t("memory.memory.autoUses", { modelWords: modelWords(p.model, m.models()) }) : t("memory.memory.autoUsesDefaultModel");
  };
  const change = async (c: { model: string | null; harness: string | null; effort: string | null }) => {
    const r = role();
    if (!r) return;
    // Auto clears the model and its harness; the effort the member chose stays. Refused: the row is what is saved.
    try {
      const a = await send(
        "role.update",
        c.model
          ? { role: str(r.id), model: c.model, ...(c.harness ? { harness: c.harness } : {}), ...(c.effort ? { effort: c.effort } : {}) }
          : { role: str(r.id), clear: ["model", "harness"], ...(c.effort ? { effort: c.effort } : {}) },
      ).answer;
      if (!a.ok) toast({ text: t("memory.memory.notChanged"), tone: "fault" });
    } catch {
      toast({ text: t("memory.memory.couldntReachHubTryAgain"), tone: "fault" });
    }
  };
  return (
    <Show when={role()} fallback={<LRow find="Memory model" name={t("memory.memory.memoryModel")} value={autoLine()} />}>
      {(r) => (
        <LModel find="Memory model" name={t("memory.memory.memoryModel")} line={auto() ? autoLine() : undefined}>
            {/* Standard only: memory's cleanup is a system job, never faster than Standard. */}
            <Picker
              placeless
              allowSpeed={false}
              none={t("memory.memory.auto")}
              clear={t("memory.memory.auto")}
              label={auto() ? t("memory.memory.memoryModelAuto") : t("memory.memory.memoryModel2", { model: str(r().model) })}
              harnesses={runsBare}
              value={{ model: auto() ? null : str(r().model) || null, harness: auto() ? null : str(r().harness) || null, effort: str(r().effort) || null, place: null }}
              onChange={(c) => void change(c)}
            />
        </LModel>
      )}
    </Show>
  );
}

/** Sessions found on a machine and not all imported: the harness over the machine and its sessions, then Import. */
function FoundRow(props: { r: Found; now: RowNow; many: boolean; extra: boolean; go: GoTo }): JSX.Element {
  const name = () => titleOf(props.r);
  const { why, busy, act, rejected, setWhy } = useAct(() => t("memory.memory.notImported"), (r) => (REACH.test(r) ? t("memory.memory.couldntReachHubTryAgain") : /not a harness the record knows/.test(r) ? t("memory.memory.addHarnessHarnessesFirst") : /exists|already/.test(r) ? t("memory.memory.alreadyImported") : ""));
  const add = async () => {
    for (const a of addsOf(props.r, props.now.missing, props.many)) {
      if (await act("source.add", a)) continue;
      // One of several there already (another device was first): the rest go on.
      if (!props.extra || rejected() !== "exists") return;
      setWhy("");
    }
    toast(t("memory.memory.imported2", { name: name() }));
  };
  const facts = () => lineOf(props.r, { machine: true, more: props.now.had > 0 ? props.now.left : 0 });
  // Whose they are (`~/.claude-work`) goes to the next line whole, never broken at its hyphen; one longer than a line wraps.
  const line = (): JSX.Element =>
    props.r.via ? (
      <bdi>
        {facts().map((x, i, all) => [i ? " " : "", <span class={x === props.r.via ? "mm-via" : undefined}>{i < all.length - 1 ? `${x},` : x}</span>])}
      </bdi>
    ) : (
      facts().join(factComma())
    );
  return (
    <>
      <Show
        when={props.r.known}
        fallback={<LRow lead={<Pg harness={props.r.said} />} name={name()} line={line()} value={t("settingsInline.harnesses.notInstalled")} onOpen={() => props.go("models")} label={t("memory.memory.notInstalledOpenModels", { name: name() })} />}
      >
        <LRow
          lead={<Pg harness={props.r.said} />}
          name={props.r.name}
          line={line()}
          end={
            <button type="button" class="u-btn pri" disabled={busy()} aria-label={t("memory.memory.import", { name: name(), machine: props.r.machine })} onClick={() => void add()}>
              {t("memory.memory.import2")}
            </button>
          }
        />
      </Show>
      <Show when={why()}>
        <li class="us-why">
          <Why why={why()} />
        </li>
      </Show>
    </>
  );
}

/** The page "Memory": its first sentence, then Index, Search, On your machines and Imported. */
function MemoryPage(props: { go: GoTo }): JSX.Element {
  const d = useDetect();
  const sourcesIn = useRowsIn("source", () => ({ kind: "source", order: [{ field: "name" }] }));
  const sources = sourcesIn.rows;
  const harnesses = useRowsIn("harness", () => ({ kind: "harness" }));
  // The same rows as the setup guide's Memory step, with the folders besides each harness's own, where the hub offers it.
  const extra = () => hasFeature("onboarding_memory_import");
  const workspaces = useRowsIn("workspace", () => ({ kind: "workspace" }));
  const first = () => (hubIsThisComputer() ? str(workspaces.rows()[0]?.local_node) : "");
  // What the machines hold is named, offered and put in order by these lists: until they are in, a harness the hub knows
  // would say "Not installed", and a folder in Memory already be offered again. In once, a row added later holds nothing
  // up; only a copy emptied does.
  const listsIn = createMemo((was?: boolean): boolean => copyWhole() && (!!was || (harnesses.loaded() && sourcesIn.loaded() && (!hubIsThisComputer() || workspaces.loaded()))));
  const machines = () => (listsIn() ? (d.detected()?.machines ?? []) : []);
  const looking = () => d.looking() || (!!d.detected() && !d.why() && !listsIn());
  const all = createMemo(() => foundRows(machines() as Row[], harnesses.rows(), { extra: extra(), first: first() }));
  const found = createMemo(() => all().map((r) => ({ r, now: rowNow(r, sources(), extra()) })).filter((x) => x.now.state === "new"));
  const unseen = createMemo(() => machines().filter((m) => m.error && !(m.harnesses ?? []).length));
  const many = createMemo(() => severalMachines(machines() as Row[]));
  const health = useHealth();
  const away = (node: unknown, name?: unknown) => awayWord(machineHealth(health(), { id: node, name }));
  const listed = () => found().length > 0 || unseen().length > 0;
  const uploaded = () => Number(d.detected()?.uploaded ?? 0);
  // That nothing is imported is said once it is known: the sources are in, and the machines' answer, which counts the uploads.
  const importedIn = () => listsIn() && !!d.detected();
  createEffect(sources, (list) => {
    setSourceNames(Object.fromEntries(list.map((s) => [sourceKey(s), str(s.name) || str(s.path)])));
  });
  return (
    <LPage lead={t("memory.memory.growsOwnThreadsDiscussions")}>
      <IndexSection />
      <LSection find="Search" name={t("memory.memory.search")}>
        <LRows>
          <LRow find="Search memory" name={t("memory.memory.searchMemory")} onOpen={() => props.go("memory", ["search"])} detailKey="memory:search" />
          <MemoryModelRow />
        </LRows>
      </LSection>
      {/* "Looking" is said by the action that looks (K21): the button stays where it is, the focus with it, drawn as a
          quiet status while it waits (UX-25, memory.css), never a dimmed button. Its live region is always there, empty
          until it looks, so a screen reader hears it start. The empty line waits for what it finds. */}
      <LSection find="On your machines" name={t("memory.memory.machines")} class="mmdt" action={{ label: t("memory.memory.lookAgain"), busy: looking() ? t("memory.memory.looking") : undefined, onPress: () => void d.load(true) }}>
        <span class="sr" role="status">
          {looking() ? t("memory.memory.looking") : ""}
        </span>
        <Show
          when={listed()}
          fallback={<Show when={!looking()}><LEmpty text={d.why() || (all().length ? t("memory.memory.nothingNewFound") : t("memory.memory.noPastSessionsFound"))} /></Show>}
        >
          <LRows label={t("memory.memory.pastSessionsFound")}>
            <For each={found()} keyed={(f) => f.r.key}>
              {(f) => <FoundRow r={f().r} now={f().now} many={many()} extra={extra()} go={props.go} />}
            </For>
            <For each={unseen()}>{(m) => <LRow name={str(m.name)} value={m.connected === false ? awaySaid(away(m.node, m.name)) : t("memory.memory.notChecked")} onOpen={() => props.go("places", [str(m.node)])} />}</For>
          </LRows>
        </Show>
      </LSection>
      <LSection find="Imported" name={t("memory.memory.imported")} action={{ label: t("memory.memory.uploadSessions2"), onPress: () => props.go("memory", ["upload"]) }}>
        <Show when={sources().length || uploaded() || notSent()} fallback={<Show when={importedIn()}><LEmpty text={t("memory.memory.nothingImportedYet")} /></Show>}>
          <LRows>
            <For each={sources()} keyed={(s) => sourceKey(s)}>
              {(s) => <LRow name={str(s().name) || str(s().path)} value={progress(s(), away(s().node))} fault={stateOf(s(), away(s().node)).bad} onOpen={() => props.go("memory", ["source", sourceKey(s())])} detailKey={`memory:${sourceKey(s())}`} />}
            </For>
            <Show when={uploaded() || notSent()}>
              <LRow find="Uploaded" name={t("memory.memory.uploaded")} value={notSent() ? t("memory.memory.notSent2", { notSent: notSent() }) : t(uploaded() === 1 ? "memory.count.moreSessions.noOne" : "memory.count.moreSessions.noMany", { n: uploaded() })} fault={notSent() > 0} onOpen={() => props.go("memory", ["upload"])} />
            </Show>
          </LRows>
        </Show>
      </LSection>
    </LPage>
  );
}

/** A source's page: its state, sessions, machine, folder, format and project; last "Remove {name}", which asks first. */
function SourcePage(props: { id: string; go: GoTo }): JSX.Element {
  const sources = useRows("source", () => ({ kind: "source", order: [{ field: "name" }] }));
  const nodes = useRows("node", () => ({ kind: "node", order: [{ field: "name" }] }));
  const projects = useRows("project", () => ({ kind: "project", order: [{ field: "name" }] }));
  const health = useHealth();
  const s = () => sources().find((x) => sourceKey(x) === props.id) ?? null;
  // Its name for the bar, when it is opened by its address before Memory's page was.
  createEffect(sources, (list) => {
    setSourceNames(Object.fromEntries(list.map((x) => [sourceKey(x), str(x.name) || str(x.path)])));
  });
  const [asking, setAsking] = createSignal(false);
  const { why, busy, act } = useAct(() => t("memory.memory.notRemoved"));
  return (
    <Show when={s()} fallback={<LEmpty text={t("memory.memory.nothingAddress")} action={{ label: t("memory.memory.openMemory"), onPress: () => props.go("memory") }} />}>
      {(src) => {
        const name = () => str(src().name) || str(src().path);
        const machine = () => str(nodes().find((n) => n.id === src().node)?.name) || str(src().node);
        const machineAway = () => awayWord(machineHealth(health(), { id: src().node, name: machine() }));
        const st = () => stateOf(src(), machineAway());
        const reason = () => str(((src().state ?? {}) as Row).reason);
        const format = () => {
          const f = (src().format ?? {}) as Row;
          return f.kind === "harness" ? harnessLabel(str(f.harness)) : t("memory.memory.openFormat");
        };
        const sessions = () => Number(src().sessions ?? 0);
        const remove = async () => {
          // The confirm closes once answered (7.12, Writes). Removed: back to Memory, and said. Refused: nothing has
          // changed, and the page says so under the button and in a toast.
          const n = name();
          setAsking(false);
          if (await act("source.remove", { node: str(src().node), path: str(src().path) })) {
            props.go("memory");
            toast(t("memory.memory.removed", { n }));
          } else toast({ text: t("memory.memory.notRemoved"), tone: "fault" });
        };
        return (
          <LPage>
            <LRows>
              <Show when={st().word}>
                <LRow find="Status" name={t("memory.memory.status")} line={st().bad ? reason() || undefined : undefined} value={progress(src(), machineAway())} fault={st().bad} />
              </Show>
              <Show when={sessions() > 0 && st().kind !== "indexing"}>
                <LRow find="Sessions" name={t("memory.memory.sessions")} value={num(sessions())} />
              </Show>
              <LRow find="Machine" name={t("memory.memory.machine")} value={machine()} onOpen={() => props.go("places", [str(src().node)])} />
              <LRow find="Folder" name={t("memory.memory.folder")} value={<span class="mono">{str(src().path)}</span>} />
              <LRow find="Format" name={t("memory.memory.format")} value={format()} />
              <Show when={str(src().project)}>
                <LRow find="Project" name={t("memory.memory.project")} value={str(projects().find((p) => p.id === src().project)?.name)} />
              </Show>
            </LRows>
            <LDanger label={t("memory.memory.remove", { name: name() })} onPress={() => setAsking(true)} why={why()} />
            <Confirm
              open={asking()}
              title={t("memory.memory.remove2", { name: name() })}
              lead={t("memory.memory.memoryForgetsTheseSessionsFiles", { machine: machine() })}
              ok={t("memory.memory.remove3")}
              strong
              busy={busy()}
              onOk={() => void remove()}
              onCancel={() => setAsking(false)}
            />
          </LPage>
        );
      }}
    </Show>
  );
}

/** The page "Upload sessions": the open format's files checked here line by line, uploaded in batches; then "Copy prompt". */
function UploadPage(): JSX.Element {
  const d = useDetect();
  return (
    <LPage lead={t("memory.memory.sessionFileEndingSessionJsonl")}>
      <Upload format={d.detected()?.format} uploaded={() => void d.load(false)} />
    </LPage>
  );
}

/** The title of a Memory page, for the bar. */
export function memoryTitle(path: string[]): string {
  // `source` alone is no page of its own: it is Memory's, where the sources are listed (P1-3).
  if (!path.length || (path[0] === "source" && path.length === 1)) return t("memory.memory.memory");
  if (path[0] === "search" && path.length === 1) return t("memory.memory.searchMemory");
  if (path[0] === "upload" && path.length === 1) return t("memory.memory.uploadSessions2");
  if (path[0] === "source" && path.length === 2) return sourceTitle(path[1] ?? "");
  return notFound();
}

/** Where Back leads from a Memory page: a source's page and the others lead to Memory's own page. */
export function memoryUp(path: string[]): string[] {
  return path[0] === "source" ? [] : path.slice(0, -1);
}

/** Memory's pages by their path. */
export function MemoryArea(props: { path: string[]; go: GoTo }): JSX.Element {
  const page = () => props.path[0] ?? "";
  return (
    <div class="mmy">
      <Show when={page() === "" || (page() === "source" && props.path.length === 1)}>
        <MemoryPage go={props.go} />
      </Show>
      <Show when={page() === "search" && props.path.length === 1}>
        <LPage>
          <RecallSearch />
        </LPage>
      </Show>
      <Show when={page() === "upload" && props.path.length === 1}>
        <UploadPage />
      </Show>
      <Show when={page() === "source" && props.path.length === 2 ? props.path[1] : null} keyed>
        {(id) => <SourcePage id={id} go={props.go} />}
      </Show>
      <Show when={memoryTitle(props.path) === notFound() && !(page() === "source" && props.path.length === 2)}>
        <LEmpty text={t("memory.memory.nothingAddress")} action={{ label: t("memory.memory.openMemory"), onPress: () => props.go("memory") }} />
      </Show>
    </div>
  );
}

/** What Memory lists for the search of Settings. */
export function memoryIndex(): Array<{ words: string; name: string; path: string[] }> {
  return [
    { name: "Memory", words: "memory recall index", path: [] },
    { name: "Search memory", words: "search memory ask recall", path: ["search"] },
    { name: "Memory model", words: "memory model recall", path: [] },
    { name: "On your machines", words: "past sessions import harness folders look again", path: [] },
    { name: "Upload sessions", words: "upload sessions import files jsonl", path: ["upload"] },
    { name: "Copy prompt", words: "sessions in another format convert agent prompt", path: ["upload"] },
    ...Object.entries(sourceNames()).map(([k, name]) => ({ name, words: `imported ${name}`, path: ["source", k] })),
  ];
}
