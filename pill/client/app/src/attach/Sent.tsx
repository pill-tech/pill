// A sent message that carried attachments, drawn as the person made them:
// the references as chips that open what they name, each comment under
// where it is, and a view's events; the agent's plain list and the block
// are not shown again.

import { For, Match, Show, Switch, createEffect, createMemo } from "solid-js";
import { render } from "@solidjs/web";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { go, openThread, taskRefPlace } from "../route";
import { status, useRow } from "../sync";
import { Ic, str } from "../ui";
import { choicesOf, notePlace, refIcon, refWhere } from "./format";
import type { Attached, ResolvedRef, SentFile, SentNodeFile } from "./format";
import { blocksOf, piecesOf } from "./userText";
import { PASTE_KIND_ICON, detectPasteKind, hidePastes, lineCount } from "../thread/sentPaste";
import { openSentPaste } from "../thread/sentPasteView";
import type { Block, Piece } from "./userText";
import { cardsIn, namesCard } from "../md/split";
import { CardWaiting, ThreadCard } from "../chat/ThreadCard";
import { cardsFeatureState } from "../chat/cardsData";
import { ChipLead, EntityChip, FileChip } from "./EntityChip";
import { VaultChip } from "./VaultChip";
import { entityOf, openEntity, remoteOf, resolveIds, rowLeft } from "./entities";
import { chipState } from "./entityMeta";
import { piecesOf as tagPieces } from "../thread/mentions";
import { Words } from "../md/Words";
import { openKeptFile, openThreadFile } from "../files/threadFile";
import { nameOf } from "../files/fileLinks";
import { fileIcon, fileKind } from "./fileIcon";
import { keptFileAddress, nodeFileAddress, stagesForDrag } from "../deliverables/hubBridge";
import { desktopFilesAvailable, isLocalAbsolutePath, localNodeOr, mintedStage, useNativeFileDrag } from "../files/desktopNative";
import { useThisComputer } from "../thread/thisComputer";
import type { DragOut, NativeFileDrag } from "../files/desktopNative";

/**
 * Opens a file a message carried, the hub's copy: in Review (a picture, a phone's photo by its preview, a PDF, a
 * recording, a video), words in the sheet, anything else named with Download. `messageable`: comments on it go on the
 * thread's draft; a thread that takes no messages (or none, a new discussion) only shows it.
 */
const openSent = (thread: string | undefined, id: string, name: string, messageable: boolean) => void openKeptFile(thread ?? null, id, name, messageable && !!thread);

/**
 * A file the hub keeps, dragged out (the desktop app, Wave N4): staged from its stream address, or read over the line
 * where there is none.
 */
const keptDragOut = (drag: NativeFileDrag, thread: string | undefined, id: string, name: string): DragOut | null =>
  drag.available && stagesForDrag()
    ? { kind: "stage", key: `att:${id}`, name, from: mintedStage((r) => keptFileAddress(id, thread ?? null, name, { most: r.most, stopped: r.stopped, noProbe: true }, "attachment")) }
    : null;

/**
 * A file on a machine a message named, dragged out: from where it is when that machine is this computer and its path is
 * absolute, else staged from the machine's copy (where the thread runs, for one that names none).
 */
const nodeDragOut = (drag: NativeFileDrag, here: boolean, thread: string | undefined, f: { node?: string; path: string; name?: string }): DragOut | null => {
  if (!drag.available || (!thread && !f.node)) return null;
  const name = f.name?.trim() || nameOf(f.path);
  if (here && f.node && isLocalAbsolutePath(f.path)) return { kind: "local", path: f.path, name };
  if (!stagesForDrag()) return null;
  return {
    kind: "stage",
    key: `node:${f.node ?? ""}:${thread ?? ""}:${f.path}`,
    name,
    from: mintedStage((r) => nodeFileAddress(f.node ?? null, f.path, thread ?? null, { most: r.most, stopped: r.stopped, noProbe: true }, "attachment")),
  };
};

/**
 * Whether machine `node` is this computer: asked only in the desktop app with Finder interop, so a browser, the PWA and
 * the phone never open the workspace's rows for it.
 */
const useLocalMachine = (node: () => string): (() => boolean) => (desktopFilesAvailable() ? localNodeOr(node, useThisComputer(node)) : () => false);

/** Whether a chip stages for a drag that started now ("Preparing file…"). */
const stagingOf = (drag: NativeFileDrag, src: DragOut | null) => !!src && src.kind === "stage" && drag.staging() === src.key;

/** A file on a node a message named: opened where it is (its node), else where the thread runs. */
const openNodeFile = (thread: string | undefined, f: { node?: string; path: string }, messageable: boolean) => {
  if (thread) void openThreadFile(thread, f.path, messageable, f.node ? { node: f.node } : {});
};

/**
 * Opens what a reference names. A task opens on its outcome's page, or its project's "Other" when it has none; one the
 * device does not hold (closed, never synced) is read from the hub first, so it never lands on "Other" for want of its
 * outcome. `local`: the device's row of what it names, if it holds one. One whose project neither the reference nor
 * the device's row says (a bubble drawn before the hub's copy, `refWhere`) is opened as the hub resolves it.
 */
function open(r: ResolvedRef, local: { project: string | null; outcome?: string } | null): void {
  if (r.kind === "project") return go({ project: r.id, screen: { kind: "none" } });
  const { kind, project } = refWhere(r, local);
  if (project === undefined) return void openEntity(kind, r.id);
  if (kind === "outcome") go({ project, screen: { kind: "outcome", id: r.id } });
  else if (kind === "item") {
    const to = taskRefPlace(project, r.id, local);
    if (to) go(to);
    else void openEntity("item", r.id);
  } else if (kind === "thread") openThread(r.id, project);
  // An ask, a page, a routine, a wiki page or a board post: opened where it is, as a chip in the words opens it.
  else void openEntity(kind, r.id);
}

/** Where the device's row of what a reference names puts it: its project (null: in none) and a task's outcome. */
function localOf(kind: string, item: Row | null | undefined, thread: Row | null | undefined, outcome: Row | null | undefined): { project: string | null; outcome?: string } | null {
  const row = kind === "item" ? item : kind === "thread" ? thread : kind === "outcome" ? outcome : null;
  if (!row) return null;
  return { project: str(row.project) || null, ...(kind === "item" && str(row.outcome) ? { outcome: str(row.outcome) } : {}) };
}

function SentRef(props: { r: ResolvedRef }): JSX.Element {
  // The kind as the wire's ids spell it: a reference's `task` is an item, its `discussion` a thread.
  const kind = () => (props.r.kind === "task" ? "item" : props.r.kind === "discussion" ? "thread" : props.r.kind);
  const item = useRow("item", () => (kind() === "item" ? props.r.id : null));
  const thread = useRow("thread", () => (kind() === "thread" ? props.r.id : null));
  // Read only for a reference that says no project (`open`): an outcome's project, from the device's row of it.
  const outcome = useRow("outcome", () => (kind() === "outcome" && !props.r.project ? props.r.id : null));
  // A task or thread the device keeps no row of (a closed task, another project's thread) is asked of the hub, as an
  // `EntityChip` asks it: its state then shows from the answer.
  createEffect(
    () => props.r.id,
    (id) => {
      const k = kind();
      if ((k === "item" || k === "thread") && (k === "item" ? item() : thread()) == null && entityOf(id) === undefined) void resolveIds([id]);
    },
  );
  // A task says where it stands, a running thread turns its ring, both live; hovering shows its card (`EntityHover`).
  // A task that closes leaves the device's copy: its chip then asks the hub how it ended, and says so.
  const own = () => (kind() === "item" ? item() : kind() === "thread" ? thread() : null);
  let had = false;
  createEffect(
    () => own() != null,
    (here) => {
      if (here) had = true;
      else if (had) {
        had = false;
        void rowLeft(props.r.id);
      }
    },
  );
  const state = createMemo(() => chipState(kind(), own(), own() ? null : remoteOf(props.r.id), status()?.member ?? null));
  return (
    <li class="ach chr">
      <button
        type="button"
        class="acb"
        data-entity={props.r.id}
        data-kind={kind()}
        data-state={state()?.key}
        onClick={() => open(props.r, localOf(kind(), item(), thread(), outcome()))}
      >
        <Show when={state()} fallback={<Ic i={refIcon(props.r.kind)} class="ic s" />}>
          <ChipLead kind={kind()} state={state()} />
        </Show>
        <span class="acw">{props.r.title}</span>
        <Show when={state()?.labelled}>
          <span class="echs">{state()!.look.label}</span>
        </Show>
        <Show when={props.r.project_name}>
          <span class="acm">{props.r.project_name}</span>
        </Show>
      </button>
    </li>
  );
}

/** A file a message carried that its words do not name: a chip beside them, opening it as one in its words does. */
function SentFileChip(props: { file: SentFile; thread?: string; messageable: boolean }): JSX.Element {
  const drag = useNativeFileDrag();
  const src = () => keptDragOut(drag, props.thread, props.file.id, props.file.name);
  return (
    <li class="ach chf">
      <button
        type="button"
        class="acb"
        data-file={fileKind(props.file.name, props.file.mime)}
        title={stagingOf(drag, src()) ? "Preparing file…" : props.file.name}
        data-drag-out={drag.available ? "" : undefined}
        aria-busy={stagingOf(drag, src()) ? "true" : undefined}
        onPointerDown={(ev) => drag.down(ev, src())}
        onClick={() => openSent(props.thread, props.file.id, props.file.name, props.messageable)}
      >
        <Ic i={fileIcon(props.file.name, props.file.mime)} class="ic s" />
        <span class="acw">{props.file.name}</span>
      </button>
    </li>
  );
}

function SentNodeFileChip(props: { file: SentNodeFile; thread?: string; messageable: boolean }): JSX.Element {
  const name = () => props.file.name?.trim() || nameOf(props.file.path);
  const drag = useNativeFileDrag();
  const here = useLocalMachine(() => props.file.node ?? "");
  const src = () => (props.thread ? nodeDragOut(drag, here(), props.thread, props.file) : null);
  return (
    <li class="ach chf">
      <button
        type="button"
        class="acb"
        data-file={fileKind(name())}
        title={stagingOf(drag, src()) ? "Preparing file…" : props.file.path}
        disabled={!props.thread}
        data-drag-out={drag.available && props.thread ? "" : undefined}
        aria-busy={stagingOf(drag, src()) ? "true" : undefined}
        onPointerDown={(ev) => drag.down(ev, src())}
        onClick={() => openNodeFile(props.thread, props.file, props.messageable)}
      >
        <Ic i={fileIcon(name())} class="ic s" />
        <span class="acw">{name()}</span>
      </button>
    </li>
  );
}

/**
 * Files a message carried that neither its words nor its `pill-attached` block name (a line's photo, one kept before
 * the hub sent descriptors apart): chips beside the words, each opening as one in the words does.
 */
export function SentFiles(props: { files: SentFile[]; thread?: string; messageable?: boolean }): JSX.Element {
  return (
    <Show when={props.files.length > 0}>
      <ul class="acs sent" aria-label="Files">
        <For each={props.files}>{(f) => <SentFileChip file={f} thread={props.thread} messageable={props.messageable ?? true} />}</For>
      </ul>
    </Show>
  );
}

/**
 * `inline`: the ids the words already show as chips in place: not listed again. `thread`: the thread the message is
 * in, where its files open; `messageable`: whether comments on them go on its draft.
 */
export function SentAttached(props: { attached: Attached; inline?: ReadonlySet<string>; thread?: string; messageable?: boolean }): JSX.Element {
  const refs = () => props.attached.refs.filter((r) => !props.inline?.has(r.id));
  const files = () => props.attached.attachments.filter((a) => !a.inline && !props.inline?.has(a.id));
  const nodeFiles = () => props.attached.files.filter((f) => !f.inline);
  return (
    <>
      <Show when={refs().length > 0}>
        <ul class="acs sent" aria-label="References">
          <For each={refs()}>{(r) => <SentRef r={r} />}</For>
        </ul>
      </Show>
      <Show when={files().length + nodeFiles().length > 0}>
        <ul class="acs sent" aria-label="Files">
          <For each={files()}>{(f) => <SentFileChip file={f} thread={props.thread} messageable={props.messageable ?? true} />}</For>
          <For each={nodeFiles()}>{(f) => <SentNodeFileChip file={f} thread={props.thread} messageable={props.messageable ?? true} />}</For>
        </ul>
      </Show>
      <Show when={props.attached.notes.length > 0}>
        <ol class="anl" aria-label="Comments">
          <For each={props.attached.notes}>
            {(n) => (
              <li>
                <span class="anw">
                  <Ic i={n.voice ? "i-mic" : n.anchor.on === "check" ? "i-fail" : "i-note"} class="ic s" />
                  <code>{notePlace(n.anchor)}</code>
                </span>
                <span class="anx">{n.text || (n.anchor.on === "check" ? n.anchor.text : "")}</span>
              </li>
            )}
          </For>
        </ol>
      </Show>
      <Show when={props.attached.events.length > 0}>
        <p class="anl anv">{choicesOf(props.attached.events.length)}</p>
      </Show>
    </>
  );
}

/** The ids a message surely shows as chips in its words: its links of the hub's and the composer's own tokens. */
export function inlineIds(text: string): Set<string> {
  const ids = new Set<string>();
  for (const b of blocksOf(text)) if (b.t === "text") for (const p of piecesOf(b.s)) if (p.t === "ref" || p.t === "att") ids.add(p.id);
  return ids;
}

/** Code drawn as a fenced block again, its fence longer than any run of backticks inside it. */
export function fenced(lang: string, code: string): string {
  const longest = Math.max(0, ...(code.match(/`+/g) ?? []).map((r) => r.length));
  const fence = "`".repeat(Math.max(3, longest + 1));
  return `${fence}${lang}\n${code}\n${fence}`;
}

/**
 * A kept file named in the words, as a chip in place: opened from the hub's copy, and (the desktop app, Wave N4) dragged
 * out as a chip beside the words is. Its own component, so only a file's piece holds a drag.
 */
function SentAttChip(props: { p: Extract<Piece, { t: "att" }>; thread?: string; messageable: boolean }): JSX.Element {
  const drag = useNativeFileDrag();
  return (
    <FileChip
      name={props.p.name}
      image={props.p.image}
      onOpen={() => openSent(props.thread, props.p.id, props.p.name, props.messageable)}
      dragOut={drag.available ? { drag, src: () => keptDragOut(drag, props.thread, props.p.id, props.p.name) } : undefined}
    />
  );
}

/** A file on a machine named in the words, as a chip in place: opened where it is, and dragged out on the desktop. */
function SentFileRefChip(props: { p: Extract<Piece, { t: "file" }>; thread?: string; messageable: boolean }): JSX.Element {
  const drag = useNativeFileDrag();
  const here = useLocalMachine(() => props.p.node);
  return (
    <FileChip
      name={props.p.name}
      title={props.p.path}
      // A file on a named machine opens there; one with none, where the thread runs.
      onOpen={props.thread ? () => openNodeFile(props.thread, props.p, props.messageable) : undefined}
      dragOut={drag.available && props.thread ? { drag, src: () => nodeDragOut(drag, here(), props.thread, props.p) } : undefined}
    />
  );
}

/**
 * A long paste sent with the message, as the chip it was in the composer: its kind and how many lines, read off its words
 * here and never off anything the message says of them. Pressed, it opens to read (`PasteModal`).
 */
export function SentPasteChip(props: { id: string; text: string }): JSX.Element {
  const kind = createMemo(() => detectPasteKind(props.text));
  const lines = createMemo(() => {
    const n = lineCount(props.text);
    return `${n} ${n === 1 ? "line" : "lines"}`;
  });
  return (
    <button
      type="button"
      class="ech"
      data-paste={kind()}
      aria-haspopup="dialog"
      aria-label={`Open pasted ${kind()}, ${lines()}`}
      onClick={(e) => {
        e.preventDefault();
        e.stopPropagation();
        openSentPaste({ id: props.id, text: props.text });
      }}
    >
      <Ic i={PASTE_KIND_ICON[kind()]} class="ic s" />
      <span class="echt">
        {kind()}
        <span class="echt-m"> {lines()}</span>
      </span>
    </button>
  );
}

/** Whether words are long pastes and nothing else (the breaks between them aside): their bubble frames the chips evenly. */
const onlyPastes = (pieces: Piece[]): boolean => pieces.some((p) => p.t === "paste") && pieces.every((p) => p.t === "paste" || (p.t === "text" && !p.s.trim()));

/** One piece of a message's words, drawn. */
function SentPiece(props: { p: Piece; mentions?: Row[]; thread?: string; messageable: boolean; tag: (m: Row) => JSX.Element }): JSX.Element {
  return (
    <Switch>
      <Match when={props.p.t === "text" && (props.p as Extract<Piece, { t: "text" }>)}>
        {(p) => (
          <Show when={props.mentions?.length} fallback={p().s}>
            <For each={tagPieces(p().s, props.mentions!)}>{(x) => ("tag" in x ? props.tag(x.mention) : x.text)}</For>
          </Show>
        )}
      </Match>
      <Match when={props.p.t === "code" && (props.p as Extract<Piece, { t: "code" }>)}>{(p) => <code>{p().s}</code>}</Match>
      <Match when={props.p.t === "ref" && (props.p as Extract<Piece, { t: "ref" }>)}>{(p) => <EntityChip kind={p().kind} id={p().id} label={p().label} sure fallback={<span>{p().label || p().id}</span>} />}</Match>
      <Match when={props.p.t === "id" && (props.p as Extract<Piece, { t: "id" }>)}>
        {(p) => <EntityChip kind={p().kind} id={p().id} fallback={p().code ? <code>{p().id}</code> : <span>{p().id}</span>} />}
      </Match>
      <Match when={props.p.t === "att" && (props.p as Extract<Piece, { t: "att" }>)}>
        {/* A chip in place, as it stood in the composer: a picture (a phone's photo too), a document, a recording,
            any file, opened from the hub's copy where it can be shown, else named with Download. Never drawn here,
            so a photo the browser cannot decode never leaves the words broken. */}
        {(p) => <SentAttChip p={p()} thread={props.thread} messageable={props.messageable} />}
      </Match>
      <Match when={props.p.t === "file" && (props.p as Extract<Piece, { t: "file" }>)}>
        {(p) => <SentFileRefChip p={p()} thread={props.thread} messageable={props.messageable} />}
      </Match>
      <Match when={props.p.t === "vault" && (props.p as Extract<Piece, { t: "vault" }>)}>{(p) => <VaultChip name={p().name} label={p().label} />}</Match>
      <Match when={props.p.t === "paste" && (props.p as Extract<Piece, { t: "paste" }>)}>{(p) => <SentPasteChip id={p().id} text={p().text} />}</Match>
    </Switch>
  );
}

/** Words cut where they name a card (`cardsIn`), each long paste among them kept whole: a card's token in one is its own.
 *  `allowTokens` false: no paste is read, as nowhere in such a message. */
function cardCuts(s: string, allowTokens: boolean): Drawn[] {
  const hidden = allowTokens ? hidePastes(s) : s;
  let at = 0;
  return cardsIn(hidden).flatMap((p): Drawn[] => {
    const said = p.kind === "card" ? p.raw : p.text;
    const from = hidden.indexOf(said, at);
    at = from + said.length;
    if (p.kind === "card") return [{ t: "card", id: p.id }];
    const words = s.slice(from, at).replace(/^\n+|\n+$/g, "");
    return words ? [{ t: "text", s: words }] : [];
  });
}

/**
 * A message of the member's, drawn as written: line breaks, indents and lists kept as typed, fenced code as code, and
 * the entities, attachments, files and long pastes it names as chips in place. `tag` draws an @tag.
 */
/**
 * A message's words drawn as written. `allowTokens` false (`mayCarryInline`: a message a channel brought in, a
 * contact's): no token, link or id in it is read as a chip (`piecesOf`), all are its sender's words; on by default.
 * `cards`: in a thread or a discussion, cut the message where it names a card on its own line and draw the card there
 * (PC-3b); only for a message that may carry blocks (`mayCarryAttached`), never words that came in from outside.
 */
export function SentText(props: { text: string; mentions?: Row[]; thread?: string; messageable?: boolean; allowTokens?: boolean; cards?: boolean; tag: (m: Row) => JSX.Element }): JSX.Element {
  // In a thread or a discussion, a card the message names (`[[pill:card:crd_…]]`, outside code) is drawn in its place
  // between the words, as an agent's reply draws one (PC-3b); never inside a paragraph. On a hub with cards off, its
  // words stay whole; before its first welcome the card's place is held (a memo of its own: the line's status moves often,
  // and the blocks are drawn anew when cut anew, never as the card comes into the place held for it).
  const cards = createMemo(() => !!props.cards && !!props.thread && namesCard(props.text) && cardsFeatureState() !== "off");
  const blocks = createMemo((): Drawn[] =>
    blocksOf(props.text, { allowTokens: props.allowTokens !== false }).flatMap((b): Drawn[] => (b.t === "text" && cards() && namesCard(b.s) ? cardCuts(b.s, props.allowTokens !== false) : [b])),
  );
  return (
    <For each={blocks()}>
      {(b) => (
        <Switch>
          <Match when={b.t === "code" && (b as Extract<Block, { t: "code" }>)}>{(c) => <Words class="utc" text={fenced(c().lang, c().s)} />}</Match>
          <Match when={b.t === "card" && !!props.thread && (b as Extract<Drawn, { t: "card" }>)}>{(c) => (
              <Show when={cardsFeatureState() === "on"} fallback={<CardWaiting id={c().id} />}>
                <ThreadCard id={c().id} thread={props.thread!} messageable={props.messageable !== false} />
              </Show>
            )}
          </Match>
          <Match when={b.t === "text" && (b as Extract<Block, { t: "text" }>)}>
            {(t) => {
              const pieces = createMemo(() => piecesOf(t().s, { allowTokens: props.allowTokens !== false }));
              return (
                <p class="utx" data-only={onlyPastes(pieces()) ? "pastes" : undefined}>
                  <For each={pieces()}>{(p) => <SentPiece p={p} mentions={props.mentions} thread={props.thread} messageable={props.messageable ?? true} tag={props.tag} />}</For>
                </p>
              );
            }}
          </Match>
        </Switch>
      )}
    </For>
  );
}

/** A block of a member's message as drawn: its words, a fenced code block, or a card it names. */
type Drawn = Block | { t: "card"; id: string };

// For the tests only: a member's message drawn in `el` as a thread draws it, and a reference bar under it.
if ((globalThis as { __PILL_TEST__?: boolean }).__PILL_TEST__) {
  (globalThis as { __pillSent?: unknown }).__pillSent = {
    mount(el: HTMLElement, text: string, refs: ResolvedRef[] = []) {
      // Every field of `Attached`, typed: one added later fails the type check, not the browser tests.
      const attached: Attached = { words: text, refs, notes: [], events: [], attachments: [], files: [] };
      return render(
        () => (
          <>
            <SentText text={text} tag={() => null} />
            <SentAttached attached={attached} />
          </>
        ),
        el,
      );
    },
  };
}
