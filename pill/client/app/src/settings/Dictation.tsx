// Settings, Dictation: what writes speech down (a verified model run on the
// hub, or a cloud provider by its key), the cleanup that tidies it (one of
// the member's own harness models), and the vocabulary both are given.
// Every mic in the app goes through these, on the hub.

import { For, Show, createEffect, createMemo, createRoot, runWithOwner, createSignal, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { SegmentedControl, SegmentedControlItem } from "@ui-sdk/solid/segmented-control";
import { Switch as Toggle } from "@ui-sdk/solid/switch";
import { link, send, the, useRow, useRows, useRowsLoaded } from "../sync";
import { cap, str } from "../ui";
import { Picker } from "../thread/Picker";
import { keptEffort } from "../thread/effortChoice";
import { choiceKey, cleanupFollow } from "./cleanupFollow";
import { cleanupPick } from "./effortPick";
import { cleanupModels, couldRun } from "../thread/modelHarnesses";
import { runsBare } from "./harnessAuth";
import { routingRead } from "./sourcesOn";
import { useModel } from "../model";
import { useAuthOf } from "./Auth";
import { HeldCount, SelectIn, Why, uid, useAct } from "./Form";
import { plainError, setSetupHint, setupHint } from "../dictation/record";
import { ffmpegNote } from "../dictation/wav";
import { modelView, setupSays } from "../dictation/models";
import type { CatalogItem, ModelAct } from "../dictation/models";
import { parseVocabCsv, searchVocab, vocabCsv } from "../dictation/vocab";
import { ReadAloudPart } from "./ReadAloud";
import { SHORT_WORDS_LEAST, SHORT_WORDS_MOST, shortSupported, shortWords, skipsShort, wordsUnit } from "../dictation/shortSkip";
import type { ShortSkipCleanup } from "../dictation/shortSkip";
import { Btn } from "../kit/Button";
import { Row as LRow, Sec } from "../kit/Row";
import { Confirm } from "../kit/Sheet";
import { SetupWait } from "../kit/States";
import { toast } from "../kit/Toast";
import { saveFileData } from "../files/download";
import type { VocabEntry } from "../dictation/vocab";

interface Preset {
  id: string;
  label: string;
  base_url: string;
  wire_format: string;
  example: string;
}
interface Status {
  configured: boolean;
  key_present: boolean;
  effective_prompt: string;
  default_prompt: string;
  catalog: CatalogItem[];
  presets: Preset[];
  runners: Record<string, string>;
  /** Whether the hub's machine has ffmpeg: a channel's voice note (OGG, CAF, M4A) needs it to become a WAV. */
  ffmpeg?: boolean;
  /** Cleanup as the hub keeps it: an older hub says nothing of short dictations here (`shortSupported`). */
  cleanup?: ShortSkipCleanup;
}

/** The area Voice's `go` while it is on screen: "Open API providers" then opens Models there, not the window. */
const [voiceGo, setVoiceGo] = createSignal<((area: string, path?: string[]) => void) | null>(null, { ownedWrite: true });

/** Opens Harnesses at its API providers; set by the settings module so this one stays free of it. */
let openProviders: () => void = () => {};
export const onOpenProviders = (open: () => void) => (openProviders = open);

/** A refusal as this screen says it: never a field's, a model's or a command's name. */
const useSaid = (fallback: string) => useAct(fallback, plainError);

/**
 * Drops `said`'s refusal once what it answers is `gone` from the page, one that lands after that too: hidden alone, it
 * would come back, no longer true, with the row or the button it answered.
 */
const dropWhen = (said: ReturnType<typeof useSaid>, gone: () => boolean) =>
  createEffect(
    () => gone() && !!said.why(),
    (stale) => void (stale && said.setWhy("")),
  );

const size = (n: number) => (n >= 1e9 ? `${(n / 1e9).toFixed(1)} GB` : `${Math.round(n / 1e6)} MB`);
const FORMATS = [
  { value: "audio_transcriptions", name: "Transcriptions endpoint" },
  { value: "chat_input_audio", name: "Chat with audio" },
];

/**
 * The dictation row, its parts, and the hub's dictation status, read again on a reconnect, on a change of the row, each
 * second while a download runs and every few seconds otherwise. The area Voice reads it.
 */
function useDictation() {
  const row = useRow("dictation", () => "dictation");
  const t = () => ((row()?.transcription as Row | undefined) ?? {}) as Row;
  const c = () => ((row()?.cleanup as Row | undefined) ?? {}) as Row;
  const channels = useRows("channel", () => ({ kind: "channel" }));
  const vocab = createMemo(() => ((row()?.vocab as Partial<VocabEntry>[] | undefined) ?? []).map((e) => ({ term: str(e.term), aliases: e.aliases ?? [], note: str(e.note) })));
  const [status, setStatus] = createSignal<Status | null>(null, { ownedWrite: true });
  /** Reads the hub's status again; what it read, or null when it could not. */
  const refresh = () =>
    the()
      .dictationStatus<{ status?: Status } & Status>()
      .then((s) => {
        const read = (s.status ?? s) as Status;
        setStatus(() => read);
        return read;
      })
      .catch(() => null);
  createEffect(link, () => void refresh());
  createEffect(() => Number(row()?.rev ?? 0), () => void refresh());
  // A download is the hub's, not the record's: its progress is read again
  // each second while one runs, and every few seconds otherwise.
  const downloading = () => (status()?.catalog ?? []).some((m) => m.state === "downloading" || m.runner === "downloading");
  let ticks = 0;
  const poll = setInterval(() => (downloading() || ++ticks % 3 === 0) && void refresh(), 1000);
  onCleanup(() => clearInterval(poll));
  return { row, t, c, channels, vocab, status, refresh };
}

/** `onSend`: told as it is sent. `offs`: how often Turn off was pressed, which clears what a send was refused with. */
function CloudForm(props: { t: Row; status: Status | null; onSend: () => void; offs: number }): JSX.Element {
  const presets = () => props.status?.presets ?? [];
  const [provider, setProvider] = createSignal(str(props.t.provider) || "openrouter");
  const preset = () => presets().find((p) => p.id === provider());
  const [model, setModel] = createSignal(str(props.t.model));
  const [base, setBase] = createSignal(str(props.t.base_url));
  const [format, setFormat] = createSignal(str(props.t.wire_format) || "chat_input_audio");
  const [key, setKey] = createSignal("");
  const [language, setLanguage] = createSignal(str(props.t.language));
  const act = useSaid("Not saved");
  createEffect(
    () => props.offs,
    () => void act.setWhy(""),
  );
  const pick = (id: string) => {
    setProvider(id);
    const p = presets().find((x) => x.id === id);
    if (p) (setBase(p.base_url), setFormat(p.wire_format));
  };
  createEffect(presets, (ps) => {
    // A first visit takes the chosen preset's address.
    if (ps.length && !base()) pick(provider());
  });
  // A new address clears the kept key on the hub, so the key is asked for again.
  const same = () => str(props.t.provider) === provider() && props.t.mode === "api" && base().trim().replace(/\/+$/, "") === str(props.t.base_url);
  const keyKept = () => same() && !!props.status?.key_present;
  const ids = { p: uid("cp"), m: uid("cm"), b: uid("cb"), f: uid("cf"), k: uid("ck"), l: uid("cl") };
  const can = () => !!model().trim() && !!base().trim() && (keyKept() || !!key() || /^http:\/\/(localhost|127\.0\.0\.1|\[::1\])/.test(base()));
  const submit = () => {
    props.onSend();
    void act
      .act("dictation.set_transcription", {
        mode: "api",
        provider: provider(),
        model: model().trim(),
        base_url: base().trim(),
        wire_format: format(),
        language: language().trim(),
        ...(key() ? { key: key() } : {}),
      })
      .then((ok) => ok && setKey(""));
  };
  return (
    <form
      class="u-set-form"
      aria-label="Cloud transcription"
      onSubmit={(e) => {
        e.preventDefault();
        if (can() && !act.busy()) submit();
      }}
    >
      <ul class="u-list">
        <FieldRow name="Provider" id={ids.p}>
          <SelectIn id={ids.p} value={provider()} options={presets().map((p) => ({ value: p.id, name: p.label }))} onChange={pick} />
        </FieldRow>
        <FieldRow name="Model" id={ids.m} second="As the provider names it">
          <LedgerIn id={ids.m} value={model()} onInput={setModel} placeholder={preset()?.example} mono hinted />
        </FieldRow>
        <Show when={provider() === "custom" || base() !== (preset()?.base_url ?? "")}>
          <FieldRow name="Address" id={ids.b}>
            <LedgerIn id={ids.b} value={base()} onInput={setBase} inputMode="url" placeholder="https://" mono />
          </FieldRow>
        </Show>
        <FieldRow name="Format" id={ids.f}>
          <SelectIn id={ids.f} value={format()} options={FORMATS} onChange={setFormat} />
        </FieldRow>
        <FieldRow name="API key" id={ids.k}>
          <LedgerIn id={ids.k} type="password" value={key()} onInput={setKey} placeholder={keyKept() ? "Kept on the hub" : ""} />
        </FieldRow>
        <FieldRow name="Language" id={ids.l} second="Leave empty to detect it">
          <LedgerIn id={ids.l} value={language()} onInput={setLanguage} placeholder="en" hinted />
        </FieldRow>
      </ul>
      <Why why={act.why()} />
      <div class="u-set-foot">
        <Btn type="submit" kind="pri" disabled={act.busy() || !can()}>
          {props.t.mode === "api" ? "Save" : "Use this provider"}
        </Btn>
      </div>
    </form>
  );
}

/**
 * A ledger row that holds a field: its name (`id` labels the field) on the start edge, the field on the end edge. Its
 * second line, if any, is `${id}-h`: the field that says `hinted` is described by it.
 */
function FieldRow(props: { name: string; id: string; second?: string; children: JSX.Element }): JSX.Element {
  return (
    <li>
      <LRow class="u-set-in" name={<span id={props.id}>{props.name}</span>} second={props.second ? <span id={`${props.id}-h`}>{props.second}</span> : undefined} trail={props.children} />
    </li>
  );
}

/** A text field on the ledger, named by its row. A key is the hub's to keep: no browser offer to save or fill it. */
function LedgerIn(props: { id: string; value: string; onInput: (v: string) => void; placeholder?: string; type?: string; inputMode?: "url" | "text"; mono?: boolean; /** Its row has a second line, `${id}-h`, that describes it. */ hinted?: boolean }): JSX.Element {
  const key = () => props.type === "password";
  return (
    <input
      class={props.mono ? "u-input mono" : "u-input"}
      type={props.type ?? "text"}
      inputmode={props.inputMode}
      value={props.value}
      placeholder={props.placeholder}
      aria-labelledby={props.id}
      aria-describedby={props.hinted ? `${props.id}-h` : undefined}
      autocomplete={key() ? "new-password" : "off"}
      data-1p-ignore={key() ? "true" : undefined}
      data-lpignore={key() ? "true" : undefined}
      data-bwignore={key() ? "true" : undefined}
      data-form-type={key() ? "other" : undefined}
      autocapitalize="off"
      autocorrect="off"
      spellcheck="false"
      onInput={(e) => props.onInput(e.currentTarget.value)}
    />
  );
}

function Cleanup(props: { c: Row; rev: number; status: Status | null; reread: () => Promise<Status | null>; id: string }): JSX.Element {
  const harnessList = useRowsLoaded("harness", () => ({ kind: "harness", order: [{ field: "name" }] }));
  const modelList = useRowsLoaded("model", () => ({ kind: "model", order: [{ field: "name" }] }));
  const accountList = useRowsLoaded("account", () => ({ kind: "account" }));
  const harnesses = harnessList.rows;
  const models = modelList.rows;
  const accounts = accountList.rows;
  /** Every list the choice is made from is in: before that, a model missing from them is not yet known to be gone. */
  const loaded = () => harnessList.loaded() && modelList.loaded() && accountList.loaded();
  const workspace = useModel().workspace;
  const pillRouter = () => (workspace()?.pill_router as Row | undefined) ?? null;
  const routing = () => routingRead(workspace()?.routing);
  const { authOf } = useAuthOf(accounts, routing, pillRouter);
  // Cleanup is a system job: only a harness that runs it bare (never Codex Security or Muse Code), as the hub's `set_cleanup` takes it.
  const added = createMemo(() => harnesses().filter((h) => h.state !== "available" && runsBare(str(h.name))).map((h) => str(h.name)));
  /** Whether a harness runs a model, as the hub decides it: a harness on an API provider or pill-router runs only what that serves it. */
  const runs = (m: Row, harness: string) => couldRun(m, added(), accounts(), authOf, pillRouter(), routing()).includes(harness);
  /** Models an account of the member's that is on serves, that a harness set up runs: never one that is off. */
  const served = createMemo(() => cleanupModels(models(), added(), accounts(), authOf, pillRouter(), routing()));
  const [harness, setHarness] = createSignal(str(props.c.harness));
  const [model, setModel] = createSignal(str(props.c.model));
  /** The effort asked of the model: empty for the model's lowest. */
  const [effort, setEffort] = createSignal(str(props.c.effort));
  /** The efforts a model offers, as its row has them. */
  const effortsOf = (name: string) => ((models().find((m) => str(m.name) === name)?.efforts as string[] | undefined) ?? []).filter(Boolean);
  /** Of those, the ones the chosen harness runs. */
  const fits = createMemo(() => served().filter((m) => runs(m, harness())));
  const [prompt, setPrompt] = createSignal("");
  // The field follows the hub's prompt when that changes (first read, saved, reset), never over the member's own
  // edit: the status is read again every few seconds, and a read that brings the same prompt changes nothing.
  let followed: string | undefined;
  createEffect(
    () => props.status?.effective_prompt,
    (p) => {
      if (p === undefined || p === followed) return;
      const edited = followed !== undefined && prompt() !== followed;
      followed = p;
      if (!edited) setPrompt(p);
    },
  );
  // First, a harness that runs one of the member's served models.
  createEffect(added, (hs) => {
    if (harness() || !hs[0]) return;
    setHarness(hs.find((h) => served().some((m) => runs(m, h))) ?? hs[0]);
  });
  // The model follows the harness: one it does not run is replaced by one it does. Only once the lists are in: a
  // list still loading would drop the saved model and its effort.
  createEffect(
    () => (loaded() ? fits() : null),
    (ms) => {
      if (!ms || ms.some((m) => str(m.name) === model())) return;
      const next = str(ms[0]?.name ?? "");
      setModel(next);
      // The effort stays only where the new model offers it, as the hub keeps it.
      setEffort(keptEffort(effort() || null, effortsOf(next)) ?? "");
    },
  );
  const act = useSaid("Not saved");
  // The card follows the hub's choice as it changes (the row read late, or changed elsewhere), never over a change of its
  // own still on its way, nor over a pick not yet sent (Cleanup off) for a row that names the same choice again or only
  // echoes a save of the card's (`cleanupFollow`).
  const held = cleanupFollow();
  const kept = () => [str(props.c.harness), str(props.c.model), str(props.c.effort)] as const;
  /** Shows the hub's choice: none while the hub names no model. */
  const follow = ([h, m, e]: readonly [string, string, string]) => {
    if (!m) return;
    setHarness(h);
    setModel(m);
    setEffort(e);
  };
  const setCleanup = (enabled?: boolean, choice?: ReturnType<typeof cleanupPick>) => {
    const save = { choice: choice ? choiceKey(choice.harness, choice.model, choice.effort) : null, enabled };
    held.sending(save);
    let at: number | null = null;
    return act
      .act("dictation.set_cleanup", { ...(enabled === undefined ? {} : { enabled }), ...choice })
      .then((saved) => (at = saved ? act.rev() : null))
      .finally(() => {
        // Refused: the row did not move, so nothing else brings the card back to what the hub keeps.
        if (held.answered(save, at, choiceKey(...kept()), props.rev)) follow(kept());
      });
  };
  createEffect(
    () => ({ now: kept(), rev: props.rev }),
    ({ now, rev }) => {
      // A row not come yet, or that names no model, is no choice to follow.
      if (now[1] && held.row(choiceKey(...now), rev)) follow(now);
    },
  );
  /** The hub's status read again after a save, tried a few times over a lost read: null only when none came back. */
  const reread = async () => {
    for (let tries = 1; ; tries++) {
      const read = await props.reread();
      if (read || tries === 3) return read;
      await new Promise((r) => setTimeout(r, 500));
    }
  };
  /**
   * Saves or resets the prompt; once the hub has it, the field takes it as the hub keeps it (trimmed, or the default
   * for an empty one) from a read made after. A save replaces only the words it sent: anything typed since is kept.
   * A reset always takes the hub's. If no read comes back, the status as last read stands in, when it has moved on.
   */
  const keep = (args: Record<string, unknown>) => {
    const reset = args.reset_prompt === true;
    const sent = prompt();
    const was = props.status?.effective_prompt;
    void act.act("dictation.set_cleanup", args).then(async (ok) => {
      if (!ok) return;
      const read = await reread();
      const last = props.status?.effective_prompt;
      const kept = read?.effective_prompt ?? (last !== was ? last : undefined);
      if (kept === undefined) return;
      followed = kept;
      if (reset || prompt() === sent) setPrompt(kept);
    });
  };
  // One pick, the shared model picker: a model an account serves, and the harness it was listed under (else the
  // first harness that runs it), since the hub keeps both.
  // The picker says the model, then, where it offers efforts, the effort chosen: each is sent as it comes.
  const pick = (name: string, under: string | null, chosen: string | null) => {
    const row = served().find((m) => str(m.name) === name);
    const h = (under && row && runs(row, under) ? under : "") || (added().find((x) => row && runs(row, x)) ?? "") || harness();
    setHarness(h);
    setModel(name);
    setEffort(chosen ?? "");
    // Just turned on, the row still reads off until its echo comes: the pick is sent all the same.
    if (held.on(on(), props.rev)) void setCleanup(undefined, cleanupPick(h, name, chosen));
  };
  const on = () => props.c.enabled === true;
  // Short dictations: kept as spoken, never asked of the model. On (and 40 words) unless the member says otherwise; a
  // row from before the setting has neither field. Its writes are its own, so a pick or a prompt never waits on them.
  // Drawn only where the hub keeps it: an older hub would answer each write as done and keep nothing.
  const shortAct = useSaid("Not saved");
  const shortShown = () => shortSupported(props.c, props.status?.cleanup);
  const savedSkip = () => skipsShort(props.c);
  /** The switch as pressed while its write is out; a refusal puts back what is saved, and the row's echo takes over. */
  const [skipChosen, setSkipChosen] = createSignal<boolean | null>(null, { ownedWrite: true });
  const skipShort = () => skipChosen() ?? savedSkip();
  // Solid 2 runs this again whenever the row changes (a vocabulary edit too): only the switch's own value moving is its
  // echo.
  createEffect(savedSkip, (saved, was) => {
    if (was !== undefined && saved !== was) setSkipChosen(null);
  });
  const flipSkip = (v: boolean) => {
    setSkipChosen(v);
    void shortAct.act("dictation.set_cleanup", { skip_short: v }).then((ok) => {
      if (ok) {
        // Its echo came first (or there was none to come: it was so already).
        if (savedSkip() === v) setSkipChosen(null);
        return;
      }
      setSkipChosen(null);
      toast({ text: shortAct.why() || "Not saved", tone: "fault" });
    });
  };
  const savedShort = () => shortWords(props.c);
  const writeShort = (n: number) => shortAct.act("dictation.set_cleanup", { short_max_words: n }).then((ok) => ok || shortAct.why() || "Not saved");
  const ids = { p: uid("cpr") };
  // Turning it off says nothing else: the hub refuses an effort the model no longer offers, and off would be refused too.
  const save = (enabled: boolean) => setCleanup(enabled, enabled ? cleanupPick(harness(), model(), effort() || null) : undefined);
  return (
    <Sec title="Cleanup" id={props.id} class="u-set-sec">
      <Show when={served().length || on()} fallback={
        <>
          <p class="u-set-none">Cleanup needs an API provider</p>
          <div class="u-set-foot">
            <Btn onClick={() => (voiceGo() ? voiceGo()!("models") : openProviders())}>Open API providers</Btn>
          </div>
        </>
      }>
        <ul class="u-list">
          <li>
            <LRow
              name="Clean up dictated text"
              second={"Tidies fillers, false starts and self-corrections. Keeps your words if it fails or takes over 30\u00a0s."}
              trail={
                <Toggle class="u-switch" checked={on()} aria-label="Clean up dictated text" disabled={act.busy() || (!on() && (!harness() || !model()))} onCheckedChange={(v: boolean) => void save(v)}>
                  <i />
                </Toggle>
              }
            />
          </li>
          <Show when={shortShown()}>
            <li>
              <LRow
                name="Skip short dictations"
                trail={
                  <Toggle class="u-switch" checked={skipShort()} aria-label="Skip short dictations" disabled={shortAct.busy() || act.busy()} onCheckedChange={(v: boolean) => flipSkip(v)}>
                    <i />
                  </Toggle>
                }
              />
            </li>
            <Show when={skipShort()}>
              <li>
                <LRow
                  name="Short under"
                  trail={
                    <span class="u-set-short-ctrl">
                      <HeldCount bare name="Short under, words" saved={savedShort()} min={SHORT_WORDS_LEAST} max={SHORT_WORDS_MOST} refused="Not saved" unit={wordsUnit} write={writeShort} />
                    </span>
                  }
                />
              </li>
            </Show>
          </Show>
          <li>
            <LRow
              name="Model"
              trail={
                <span class="cr mc">
                  {/* Standard only: the cleanup takes no speed (`dictation.set_cleanup`). */}
                  <Picker
                    placeless
                    allowSpeed={false}
                    side="bottom"
                    none="Choose a model"
                    label={`Cleanup model: ${model() || "none"}${effort() ? `, ${effort()} effort` : ""}`}
                    only={(m) => served().some((x) => x.name === m.name)}
                    harnesses={runsBare}
                    value={{ model: model() || null, harness: harness() || null, effort: effort() || null, place: null }}
                    onChange={(c) => c.model && pick(c.model, c.harness, c.effort)}
                  />
                </span>
              }
            />
          </li>
        </ul>
        <div class="u-set-field">
          <label for={ids.p}>Prompt</label>
          <textarea id={ids.p} class="u-input mono u-set-area" rows="6" value={prompt()} spellcheck="false" onInput={(e) => setPrompt(e.currentTarget.value)} />
        </div>
        <Why why={act.why()} />
        <div class="u-set-foot">
          <Show when={str(props.c.prompt) !== ""}>
            <Btn onClick={() => keep({ reset_prompt: true })}>Reset default</Btn>
          </Show>
          <Btn disabled={act.busy() || !props.status || prompt() === props.status.effective_prompt} onClick={() => keep({ prompt: prompt() })}>
            Save prompt
          </Btn>
        </div>
      </Show>
    </Sec>
  );
}

function Vocabulary(props: { entries: VocabEntry[]; id: string }): JSX.Element {
  const [query, setQuery] = createSignal("");
  const [term, setTerm] = createSignal("");
  const [aliases, setAliases] = createSignal("");
  const [note, setNote] = createSignal("");
  const [editing, setEditing] = createSignal<string | null>(null);
  const [importing, setImporting] = createSignal(false);
  /** The term whose removal is being asked about: removing asks first (section 7.12, Voice). */
  const [removing, setRemoving] = createSignal<string | null>(null);
  const act = useSaid("Not saved");
  const remove = (term: string) =>
    void act.act("dictation.vocab_remove", { term }).then((ok) => {
      setRemoving(null);
      if (ok) toast(`${term} removed`);
    });
  const shown = createMemo(() => searchVocab(props.entries, query()));
  const split = (s: string) => s.split(/[;,|]/).map((a) => a.trim()).filter(Boolean);
  const add = () =>
    void act.act("dictation.vocab_add", { term: term().trim(), aliases: split(aliases()), note: note().trim(), ...(editing() ? { was: editing() } : {}) }).then((ok) => {
      if (ok) (setTerm(""), setAliases(""), setNote(""), setEditing(null));
    });
  const edit = (e: VocabEntry) => (setEditing(e.term), setTerm(e.term), setAliases(e.aliases.join("; ")), setNote(e.note));
  const exportCsv = () => void saveFileData({ data: new Blob([vocabCsv(props.entries)], { type: "text/csv" }), name: "vocabulary.csv", mime: "text/csv" });
  const clear = () => (setEditing(null), setTerm(""), setAliases(""), setNote(""));
  return (
    <Sec title="Terms" id={props.id} class="u-set-sec">
      <form
        class="u-set-vadd"
        aria-label={editing() ? `Change ${editing()}` : "Add a term"}
        onSubmit={(e) => {
          e.preventDefault();
          if (term().trim()) add();
        }}
      >
        <input class="u-input" aria-label="Term" value={term()} placeholder="Term" autocorrect="off" spellcheck="false" autocomplete="off" onInput={(e) => setTerm(e.currentTarget.value)} />
        <input class="u-input" aria-label="Heard as" value={aliases()} placeholder="Heard as" autocorrect="off" spellcheck="false" autocomplete="off" onInput={(e) => setAliases(e.currentTarget.value)} />
        <input class="u-input" aria-label="Note" value={note()} placeholder="Note" autocomplete="off" onInput={(e) => setNote(e.currentTarget.value)} />
        <span class="u-set-acts">
          <Show when={editing()}>
            <Btn onClick={clear}>Cancel</Btn>
          </Show>
          <Btn type="submit" disabled={!term().trim() || act.busy()}>
            {editing() ? "Save" : "Add"}
          </Btn>
        </span>
      </form>
      <Why why={act.why()} />
      <Show when={props.entries.length > 8}>
        <div class="u-set-bar">
          <span class="u-set-find">
            <input class="u-input" type="search" autocorrect="off" spellcheck="false" aria-label="Search the vocabulary" value={query()} placeholder="Search" autocomplete="off" onInput={(e) => setQuery(e.currentTarget.value)} />
          </span>
        </div>
      </Show>
      <Show when={props.entries.length} fallback={<p class="u-set-none">No terms yet</p>}>
        <ul class="u-list" aria-label="Terms">
          <For each={shown()} keyed={(e) => e.term}>
            {(e) => (
              <li>
                <LRow
                  name={e().term}
                  second={e().aliases.length || e().note ? [e().aliases.length ? `heard as ${e().aliases.join(", ")}` : "", e().note].filter(Boolean).join("; ") : undefined}
                  trail={
                    <span class="u-set-acts">
                      <Btn kind="quiet" aria-label={`Edit ${e().term}`} onClick={() => edit(e())}>
                        Edit
                      </Btn>
                      <Btn kind="quiet" aria-label={`Remove ${e().term}`} onClick={() => (act.setWhy(""), setRemoving(e().term))}>
                        Remove
                      </Btn>
                    </span>
                  }
                />
              </li>
            )}
          </For>
        </ul>
        <Show when={query() && !shown().length}>
          <p class="u-set-none">No match</p>
        </Show>
      </Show>
      <div class="u-set-foot">
        <Btn onClick={() => setImporting(!importing())} aria-expanded={importing() ? "true" : "false"}>
          Import CSV
        </Btn>
        <Btn disabled={!props.entries.length} onClick={exportCsv}>
          Export CSV
        </Btn>
      </div>
      <Show when={importing()}>
        <ImportCsv kept={props.entries.length} onDone={() => setImporting(false)} />
      </Show>
      <Confirm
        open={!!removing()}
        title={`Remove ${removing() ?? ""}?`}
        lead="Dictation may mishear it again."
        ok="Remove"
        danger
        busy={act.busy()}
        why={removing() ? act.why() : ""}
        onCancel={() => setRemoving(null)}
        onOk={() => removing() && remove(removing()!)}
      />
    </Sec>
  );
}

function ImportCsv(props: { kept: number; onDone: () => void }): JSX.Element {
  const [csv, setCsv] = createSignal("");
  const [mode, setMode] = createSignal<"merge" | "replace">("merge");
  const [why, setWhy] = createSignal("");
  const [busy, setBusy] = createSignal(false);
  const [done, setDone] = createSignal<{ added: number; updated: number; skipped: number; total: number } | null>(null);
  const read = createMemo(() => (csv().trim() ? parseVocabCsv(csv()) : null));
  const ids = { f: uid("if"), p: uid("ip") };
  // Replace all over a vocabulary that has terms asks once more, on the button itself, for a few seconds.
  const [arming, setArming] = createSignal(false);
  let disarm: ReturnType<typeof setTimeout> | undefined;
  const calm = () => (clearTimeout(disarm), setArming(false));
  onCleanup(() => clearTimeout(disarm));
  const wipes = () => mode() === "replace" && props.kept > 0;
  const submit = () => {
    if (wipes() && !arming()) {
      setArming(true);
      clearTimeout(disarm);
      disarm = setTimeout(() => setArming(false), 4000);
      return;
    }
    calm();
    void go();
  };
  const go = async () => {
    setBusy(true);
    setWhy("");
    try {
      const a = await send("dictation.vocab_import_csv", { csv: csv(), mode: mode() }).answer;
      if (!a.ok) setWhy(plainError(a.reason) || "Not imported");
      else setDone(a.output as unknown as { added: number; updated: number; skipped: number; total: number });
    } catch {
      setWhy("Not imported");
    } finally {
      setBusy(false);
    }
  };
  return (
    <Show
      when={!done()}
      fallback={
        <div class="u-set-vdone" role="status">
          <p class="u-set-lead">
            {done()!.added} added, {done()!.updated} changed, {done()!.skipped} skipped. {done()!.total} terms now.
          </p>
          <div class="u-set-foot">
            <Btn onClick={() => props.onDone()}>Done</Btn>
          </div>
        </div>
      }
    >
      <form
        class="u-set-form u-set-vimp"
        aria-label="Import CSV"
        onSubmit={(e) => {
          e.preventDefault();
          if (read()?.entries.length && !busy()) submit();
        }}
      >
        <div class="u-set-field">
          <label for={ids.f}>File</label>
          <input
            id={ids.f}
            type="file"
            accept=".csv,text/csv,text/plain"
            aria-describedby={`${ids.f}-h`}
            onChange={(e) => {
              const f = e.currentTarget.files?.[0];
              if (f) void f.text().then((t) => (calm(), setCsv(t)));
            }}
          />
          <p class="u-set-hint" id={`${ids.f}-h`}>
            A term per line, then what it's heard as (split by ;) and a note. A header line is optional.
          </p>
        </div>
        <div class="u-set-field">
          <label for={ids.p}>Or paste</label>
          <textarea id={ids.p} class="u-input mono u-set-area" rows="4" value={csv()} autocorrect="off" spellcheck="false" placeholder="term,aliases,note" onInput={(e) => (calm(), setCsv(e.currentTarget.value))} />
        </div>
        <div class="u-set-mode">
          <SegmentedControl class="u-seg" aria-label="Import as" value={mode()} onValueChange={(v: string | null) => v && (calm(), setMode(v as "merge" | "replace"))}>
            <SegmentedControlItem value="merge">Merge</SegmentedControlItem>
            <SegmentedControlItem value="replace">Replace all</SegmentedControlItem>
          </SegmentedControl>
        </div>
        <Show when={read()}>
          <p class="u-set-lead" role="status">
            {read()!.entries.length} {read()!.entries.length === 1 ? "term" : "terms"}
            {read()!.skipped ? `, ${read()!.skipped} lines skipped` : ""}
          </p>
        </Show>
        <Why why={why()} />
        <div class="u-set-foot">
          <Btn onClick={() => props.onDone()}>Cancel</Btn>
          <Btn type="submit" kind="pri" disabled={busy() || !read()?.entries.length}>
            {wipes() ? (arming() ? `Replace ${props.kept} ${props.kept === 1 ? "term" : "terms"}?` : "Replace all") : "Import"}
          </Btn>
        </div>
      </form>
    </Show>
  );
}

// ================================================================== Settings > Voice, the area (section 7.12, Voice)
//
// Dictation and reading aloud as pages of the place Settings: `voice` (Transcription, Cleanup, the vocabulary's row and
// Read aloud), `voice/transcription` (the hub's models or a cloud provider), `voice/transcription/<model>` (a model the
// hub holds) and `voice/vocabulary` (the terms, adding, importing and exporting them). The shell draws the bar from
// `voiceTitle` and mounts `VoiceArea`; `go` moves inside Settings. Every section is a ledger section: no boxed card.

type Go = (area: string, path?: string[]) => void;

// The hub's models by id, as the area last read them: the bar's title and the search read them with no hook.
const [modelNames, setModelNames] = createSignal<Array<{ id: string; label: string }>>([], { ownedWrite: true });

/** The bar's name for a page of the area. */
export function voiceTitle(path: string[]): string {
  if (!path.length) return "Voice";
  if (path[0] === "vocabulary") return "Vocabulary";
  if (path[0] === "transcription") return path[1] ? modelNames().find((m) => m.id === path[1])?.label || "Model" : "Transcription";
  return "Voice";
}

/** What the search of Settings finds in the area, area-relative. */
export function voiceIndex(): Array<{ words: string; name: string; path: string[] }> {
  return [
    { name: "Transcription", path: ["transcription"], words: "dictation speech to text whisper parakeet cloud model microphone mic" },
    { name: "Cleanup", path: [], words: "dictation tidy fillers prompt model skip short words threshold" },
    { name: "Vocabulary", path: ["vocabulary"], words: "names terms heard as import export csv" },
    { name: "Read aloud", path: [], words: "voice pace speak listen for an answer play" },
    ...modelNames().map((m) => ({ name: m.label, path: ["transcription", m.id], words: "transcription model" })),
  ];
}

/** The hub's own name, as Places names it (the place whose kind is the hub's); "the hub" until it is read. */
export function hubNameOf(places: readonly Row[]): string {
  const hub = places.find((p) => str(p.kind) === "hub" || (!str(p.kind) && p.where === "here"));
  return str(hub?.name) || "the hub";
}
function useHubName(): () => string {
  const places = useRows("place", () => ({ kind: "place" }));
  return () => hubNameOf(places());
}

/** What Voice says of itself on the list of areas: "Off", the hub's model by its name, or "Cloud". It counts nothing. */
export function voiceSaysOf(t: Row | null | undefined, labels: ReadonlyArray<{ id: string; label: string }>): string {
  const mode = str(t?.mode) || "off";
  if (mode === "off") return "Off";
  if (mode === "api") return "Cloud";
  const id = str(t?.local_model);
  return labels.find((m) => m.id === id)?.label || id || "Off";
}
/** The hub's models it holds, by id and short name, from its catalog: what the bar, the search and the list read. */
const heldNames = (catalog: readonly CatalogItem[]) => catalog.filter((m) => m.state === "installed").map((m) => ({ id: m.id, label: m.label }));
let voiceLook: (() => Row | null | undefined) | null = null;
export const voiceSays = (): string => {
  voiceLook ??= runWithOwner(null, () =>
    createRoot(() => {
      const row = useRow("dictation", () => "dictation");
      // The model in use by its short name before Voice has been opened (review 2 of U5-B, R2-3): the hub's catalog is
      // read once for a model it names that no page has read yet, never on a timer.
      createEffect(
        () => {
          const id = str((row()?.transcription as Row | undefined)?.local_model);
          return id && !modelNames().some((m) => m.id === id) ? id : "";
        },
        (id) => {
          if (!id) return;
          try {
            void the()
              .dictationStatus<{ status?: Status } & Status>()
              .then((s) => void setModelNames(heldNames(((s.status ?? s) as Status).catalog ?? [])))
              .catch(() => {});
          } catch {
            // No hub yet: the id until it is read.
          }
        },
      );
      return row;
    }),
  )!;
  return voiceSaysOf((voiceLook()?.transcription as Row | undefined) ?? null, modelNames());
};

/** What "Transcription" ends in on the page Voice: the model or the provider in use, or what stops its runner. */
function transcriptionSays(t: Row, status: Status | null): { value: string; second: string; fault: boolean } {
  const mode = str(t.mode) || "off";
  if (mode === "off") return { value: "Off", second: "", fault: false };
  if (mode === "api") {
    const p = (status?.presets ?? []).find((x) => x.id === str(t.provider));
    return { value: str(t.provider) === "custom" || !p ? "Custom provider" : p.label, second: "", fault: false };
  }
  const m = (status?.catalog ?? []).find((x) => x.id === str(t.local_model));
  if (!m) return { value: str(t.local_model) || "Off", second: "", fault: false };
  const v = modelView(m, true, status?.runners);
  if (v.runner === "failed") return { value: "Runner failed", second: m.label, fault: true };
  if (v.runner === "missing" || v.runner === "auto_installable") return { value: "Runner not installed", second: m.label, fault: true };
  return { value: m.label, second: "", fault: false };
}

/** The page "Voice": Dictation (Transcription, Cleanup), the vocabulary's row, and Read aloud. */
function VoicePage(props: { go: Go; d: ReturnType<typeof useDictation> }): JSX.Element {
  const said = () => transcriptionSays(props.d.t(), props.d.status());
  const ids = { d: uid("vd"), cl: uid("vc"), v: uid("vv") };
  return (
    <div class="u-set-col u-set-voice">
      <Sec title="Dictation" id={ids.d} class="u-set-sec">
        <ul class="u-list">
          <li>
            <LRow
              name="Transcription"
              second={said().second || undefined}
              trail={<span class={said().fault ? "u-set-v fault" : "u-set-v"}>{said().value}</span>}
              chevron
              onClick={() => props.go("voice", ["transcription"])}
            />
          </li>
        </ul>
      </Sec>
      <Cleanup c={props.d.c()} rev={Number(props.d.row()?.rev ?? 0)} status={props.d.status()} reread={props.d.refresh} id={ids.cl} />
      <Sec title="Vocabulary" id={ids.v} class="u-set-sec">
        <ul class="u-list">
          <li>
            <LRow
              name="Names and terms"
              trail={<span class="u-set-v num">{props.d.vocab().length ? String(props.d.vocab().length) : "None"}</span>}
              chevron
              onClick={() => props.go("voice", ["vocabulary"])}
            />
          </li>
        </ul>
      </Sec>
      <ReadAloudPart />
    </div>
  );
}

/**
 * The buttons a model's row ends in. A model the hub holds is one button to its page and holds none of its own (a
 * button in a button: a press on Cancel would open the page too); a model it lacks ends in what gets it.
 */
export function rowActions<T>(held: boolean, actions: readonly T[]): T[] {
  return held ? [] : [...actions];
}

/** A model of the hub's catalog: one it holds opens its page; one it lacks ends in what gets it. */
function ModelRow(props: { m: CatalogItem; t: Row; status: Status | null; go: Go; act: ReturnType<typeof useSaid> }): JSX.Element {
  const inUse = () => props.t.mode === "local" && props.t.local_model === props.m.id;
  const view = () => modelView(props.m, inUse(), props.status?.runners);
  const held = () => props.m.state === "installed";
  // Its runner on its way, or its download not yet a percent in: said in words beside the spinner, and on the second
  // line how long to expect, in place of what it is. A held model's progress and Cancel are on its own page.
  const setup = () => setupSays(props.m, view());
  const second = () =>
    setup() ? "May take a few minutes" : [props.m.language, size(props.m.bytes), props.m.note ? props.m.note.toLowerCase() : ""].filter(Boolean).join(", ");
  const word = () => {
    const v = view();
    if (setup()) return "";
    if (v.fetching) return `${v.pct}%`;
    if (v.line?.error) return v.runner === "failed" ? "Runner failed" : "Download failed";
    if (inUse() && (v.runner === "missing" || v.runner === "auto_installable")) return "Runner not installed";
    if (inUse()) return "In use";
    return held() ? "Downloaded" : "";
  };
  const run = (what: ModelAct) => {
    const model_id = props.m.id;
    if (what === "install") return props.act.act("dictation.local_model_download", { model_id, activate: true });
    if (what === "download") return props.act.act("dictation.local_model_download", { model_id });
    if (what === "use") return props.act.act("dictation.set_transcription", { mode: "local", local_model: model_id });
    if (what === "cancel_runner") return props.act.act("dictation.local_model_remove", { model_id, runner_only: true });
    return props.act.act("dictation.local_model_remove", { model_id });
  };
  // A model the hub holds is one button to its own page, with no button inside it (review 1, P2-9): Use, Remove and
  // the runner's Cancel are on that page. A model it lacks ends in what gets it, and Cancel while it downloads.
  const here = () => rowActions(held(), view().actions);
  const trail = () => (
    <span class="u-set-acts">
      <Show when={setup()}>{(says) => <SetupWait inline title={says()} />}</Show>
      <Show when={word()}>
        <span class={view().line?.error || word() === "Runner not installed" ? "u-set-v fault" : "u-set-v num"}>{word()}</span>
      </Show>
      <For each={here()} keyed={(a) => a.act}>
        {(a) => (
          <Btn kind={a().look === "pri" ? "pri" : a().look === "lk" ? "quiet" : ""} onClick={() => void run(a().act)}>
            {a().act === "install" && props.m.state === "failed" ? "Try again" : a().label}
          </Btn>
        )}
      </For>
    </span>
  );
  // The kit's row decides once whether it is a button: a model that comes to be held (or goes) is drawn again as the
  // other row, so it opens its page as soon as it is held and stops opening it once it is gone (review 2 of U5-B, R2-1).
  return (
    <li data-state={props.m.state} data-runner={view().runner}>
      <Show when={held()} keyed fallback={<LRow name={props.m.label} second={second()} trail={trail()} />}>
        {(_held) => <LRow name={props.m.label} second={second()} trail={trail()} chevron onClick={() => props.go("voice", ["transcription", props.m.id])} />}
      </Show>
    </li>
  );
}

/** The page "Transcription": the hub's models or a cloud provider; Turn off last, unless it is off, its refusal under it. */
function TranscriptionPage(props: { go: Go; d: ReturnType<typeof useDictation>; hub: string }): JSX.Element {
  const act = useSaid("Not changed");
  const off = useSaid("Not changed");
  // One refusal at a time: what is pressed next clears Turn off's, as Turn off clears a model's and the Cloud form's
  // own (kept in the form, so it goes with its tab).
  const [offs, setOffs] = createSignal(0);
  const rows: typeof act = { ...act, act: (...a) => (off.setWhy(""), act.act(...a)) };
  const mode = () => str(props.d.t().mode) || "off";
  dropWhen(off, () => mode() === "off");
  const [shown, setShown] = createSignal<string | null>(null);
  const tab = () => shown() ?? (mode() === "off" ? "local" : mode());
  return (
    <div class="u-set-col u-set-voice">
      <Show when={setupHint() && !props.d.status()?.configured}>
        <p class="u-set-lead" role="status">
          Choose a transcription model to start dictating.
        </p>
      </Show>
      <div class="u-set-mode">
        <SegmentedControl class="u-seg" aria-label="Transcribe with" value={tab()} onValueChange={(v: string | null) => v && setShown(v)}>
          <SegmentedControlItem value="local">On this hub</SegmentedControlItem>
          <SegmentedControlItem value="api">Cloud</SegmentedControlItem>
        </SegmentedControl>
      </div>
      <Show when={tab() === "local"} fallback={<Sec title="Cloud" id={uid("vk")} class="u-set-sec"><CloudForm t={props.d.t()} status={props.d.status()} onSend={() => off.setWhy("")} offs={offs()} /></Sec>}>
        <Sec title={`Models on ${props.hub}`} id={uid("vm")} class="u-set-sec">
          <ul class="u-list" aria-label="Models">
            <For each={props.d.status()?.catalog ?? []} keyed={(m) => m.id}>
              {(m) => <ModelRow m={m()} t={props.d.t()} status={props.d.status()} go={props.go} act={rows} />}
            </For>
          </ul>
          <Why why={act.why()} />
        </Sec>
      </Show>
      <Show when={ffmpegNote(props.d.row(), props.d.status()?.ffmpeg, props.d.channels().length)}>
        <p class="u-set-lead" role="note">
          Voice notes from channels need ffmpeg on the hub.
        </p>
      </Show>
      <Show when={mode() !== "off"}>
        <div class="u-set-foot">
          <Btn onClick={() => (act.setWhy(""), setOffs((n) => n + 1), void off.act("dictation.set_transcription", { mode: "off" }))}>Turn off</Btn>
          <Why why={off.why()} />
        </div>
      </Show>
    </div>
  );
}

/**
 * A model the hub holds: its details, Use, and Remove last behind a confirm (or, in use, why it can't go yet). What is
 * refused is said under what was pressed, in its own words, one at a time (`only`), and goes with it (`dropWhen`): a
 * Remove refused as the model is put in use elsewhere is said by that sentence alone.
 */
function ModelPage(props: { id: string; go: Go; d: ReturnType<typeof useDictation>; hub: string }): JSX.Element {
  const runner = useSaid("Not changed");
  const use = useSaid("Not changed");
  const removal = useSaid("Not removed");
  const only = (a: ReturnType<typeof useSaid>) => ([runner, use, removal].forEach((x) => x !== a && x.setWhy("")), a);
  const m = createMemo(() => (props.d.status()?.catalog ?? []).find((x) => x.id === props.id) ?? null);
  const inUse = () => props.d.t().mode === "local" && props.d.t().local_model === props.id;
  const view = () => (m() ? modelView(m()!, inUse(), props.d.status()?.runners) : null);
  const [asking, setAsking] = createSignal(false);
  const has = (what: ModelAct) => !!view()?.actions.some((a) => a.act === what);
  const runnerSays = () => {
    const v = view();
    if (!v) return "";
    if (v.runner === "downloading") return "Setting up";
    if (v.runner === "failed") return "Failed";
    if (v.runner === "missing" || v.runner === "auto_installable") return "Not installed";
    return "";
  };
  dropWhen(runner, () => !runnerSays());
  dropWhen(removal, inUse);
  dropWhen(use, () => !has("use"));
  const remove = () =>
    void removal.act("dictation.local_model_remove", { model_id: props.id }).then((ok) => {
      setAsking(false);
      if (!ok) return;
      props.go("voice", ["transcription"]);
      toast(`${m()?.label ?? "Model"} removed`);
    });
  return (
    <Show when={m()} fallback={<p class="u-set-none">{props.d.status() ? `${cap(props.hub)} doesn't hold this model any more.` : ""}</p>}>
      <div class="u-set-col u-set-voice">
        <Sec title="Details" id={uid("vmd")} class="u-set-sec">
          <ul class="u-list">
            <li>
              <LRow name="Language" trail={<span class="u-set-v">{m()!.language}</span>} />
            </li>
            <li>
              <LRow name="Size" trail={<span class="u-set-v num">{size(m()!.bytes)}</span>} />
            </li>
            <Show when={runnerSays()}>
              <li>
                <LRow
                  name="Runner"
                  second={view()?.line?.error ? view()!.line!.text : view()?.runner === "downloading" ? (view()!.pct ? `${view()!.pct}%` : "May take a few minutes") : undefined}
                  trail={
                    <span class="u-set-acts">
                      <Show
                        when={view()?.runner === "downloading"}
                        fallback={<span class={runnerSays() === "Failed" || (inUse() && runnerSays() === "Not installed") ? "u-set-v fault" : "u-set-v num"}>{runnerSays()}</span>}
                      >
                        {/* Its second line says how long to expect, then how far it is: beside Cancel, a phone has no room for either. */}
                        <SetupWait inline title={runnerSays()} />
                      </Show>
                      <Show when={has("cancel_runner")}>
                        <Btn kind="quiet" onClick={() => void only(runner).act("dictation.local_model_remove", { model_id: props.id, runner_only: true })}>
                          Cancel
                        </Btn>
                      </Show>
                      <Show when={has("install")}>
                        <Btn onClick={() => void only(runner).act("dictation.local_model_download", { model_id: props.id, activate: true })}>{runnerSays() === "Failed" ? "Try again" : "Install runner"}</Btn>
                      </Show>
                    </span>
                  }
                />
              </li>
            </Show>
          </ul>
          <Why why={runnerSays() ? runner.why() : ""} />
        </Sec>
        <Show when={has("use")}>
          <div class="u-set-foot">
            <Btn kind="pri" onClick={() => void only(use).act("dictation.set_transcription", { mode: "local", local_model: props.id })}>
              Use
            </Btn>
            <Why why={use.why()} />
          </div>
        </Show>
        {/* Always here, so a screen reader hears it as the model is put in use; until then an empty line, not drawn. */}
        <p class={inUse() ? "u-set-lead" : "u-sr"} role="status">
          {inUse() ? "In use. To remove it, choose another model first." : ""}
        </p>
        <Show when={!inUse() && has("remove")}>
          <div class="u-set-danger">
            <Btn kind="danger" onClick={() => (only(removal).setWhy(""), setAsking(true))}>{`Remove ${m()!.label}`}</Btn>
          </div>
        </Show>
        <Why why={asking() || inUse() ? "" : removal.why()} />
        <Confirm
          open={asking()}
          title={`Remove ${m()!.label}?`}
          lead={`Frees ${size(m()!.bytes)} on ${props.hub}.`}
          ok="Remove"
          danger
          busy={removal.busy()}
          why={asking() ? removal.why() : ""}
          onCancel={() => setAsking(false)}
          onOk={remove}
        />
      </div>
    </Show>
  );
}

/** The area Voice: the page at `path`, inside Settings (the shell draws the bar from `voiceTitle`). */
export function VoiceArea(props: { path: string[]; go: Go }): JSX.Element {
  const d = useDictation();
  createEffect(
    () => props.go,
    (go) => void setVoiceGo(() => go),
  );
  onCleanup(() => setVoiceGo(null));
  const hub = useHubName();
  createEffect(
    () => d.status()?.catalog,
    (cat) => void (cat && setModelNames(heldNames(cat))),
  );
  // Leaving the area lets the microphone's "set it up first" line go.
  onCleanup(() => setSetupHint(false));
  const at = () => props.path.join("/");
  return (
    <Show when={at()} fallback={<VoicePage go={props.go} d={d} />} keyed>
      {(p) =>
        p === "transcription" ? (
          <TranscriptionPage go={props.go} d={d} hub={hub()} />
        ) : p.startsWith("transcription/") ? (
          <ModelPage id={props.path[1] ?? ""} go={props.go} d={d} hub={hub()} />
        ) : p.startsWith("vocabulary") ? (
          <div class="u-set-col u-set-voice">
            <Vocabulary entries={d.vocab()} id={uid("vv")} />
          </div>
        ) : (
          <VoicePage go={props.go} d={d} />
        )
      }
    </Show>
  );
}
