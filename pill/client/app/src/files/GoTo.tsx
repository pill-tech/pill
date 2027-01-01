// Go to file (spec 7.6; slices F5 and F6): any file on a machine, by its name or by its path, from anywhere in the app.
// No address: ⌘P or Ctrl P anywhere on the desktop (beside the search palette's ⌘K), the "Go to file" button in Files'
// bar, and on the phone the search field on the root and the search button in a folder's bar (`openGoTo`).
//
// Desktop: a palette 640px wide, 96px from the top, the one floating surface with a shadow; a combobox over a listbox,
// the arrows walk the results, Enter opens, ⌘ Enter (Ctrl Enter) shows the hit in its folder, Tab completes a path one
// part at a time, Esc closes. Phone: full screen with the keyboard up, the field kept in view above it (the sheet is the shell's `--app-h`; 3.5), "Cancel", and
// the "Search in" picker under the field; a hit ends in one thing, when the file changed ("Show in folder" is in the
// file's own menu there).
//
// The wire (8.1): `files.find` 120ms after the last key, numbered so only the latest answer is drawn; one find with
// an empty query when it opens (it warms the index and names the project folders to the node); `files.recent` for
// the empty field (the twelve newest files of the locations and the threads' folders together); `files.volumes` every
// 3 seconds while it is open, through the poll Files shares (`useVolumes`). Every `PathJump` status has its row.
//
// Mount once, beside the search palette (`App.tsx`):
//   import { GoTo } from "./files/GoTo";
//   <GoTo />

import { For, Match, Show, Switch, createEffect, createMemo, createSignal, onCleanup, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Dialog, DialogBackdrop, DialogContent, DialogTitle } from "@ui-sdk/solid/dialog";
import { isMachine } from "@pill/sync";
import type { Row } from "@pill/sync";
import { isImeComposing } from "../kit/ime";
import { Btn, Kbd } from "../kit/Button";
import { Empty, Fail, Note } from "../kit/States";
import { useLeaving } from "../kit/leaving";
import { go, phone } from "../route";
import { Select } from "../Select";
import { useHealth, useRowsLoaded } from "../sync";
import { macOf } from "../cua/access";
import { filesOnNode } from "./filesReads";
import { PressPill } from "../settings/Form";
import { Ic, str } from "../ui";
import { useVolumes } from "./Locations";
import { MidPath } from "./MidPath";
import {
  FIND_QUERY_MOST,
  KEPT_HIDDEN,
  KEPT_NODE,
  changed,
  cutLine,
  debounced,
  gotoAsks,
  gotoNotes,
  guardedFolder,
  jumpFolder,
  gotoRecent,
  hitPlace,
  iconOf,
  isJumpQuery,
  keepValue,
  keptValue,
  markFile,
  markedRuns,
  mountName,
  nodeOnline,
  nothingWords,
  parentOf,
  pickNode,
  plainPath,
  searchIn,
  setReveal,
  tabTarget,
  troubleOf,
  upOneFolder,
  volumeAt,
  baseName,
} from "./explorer";
import type { FilesTrouble, FindAnswer, FindHit, RecentAnswer } from "./explorer";
import { asked, closeGoTo } from "./goToState";
import "../i18n/catalogs/en/files";
import "../i18n/catalogs/en/filesScreen";
import { t as tr } from "../i18n/t";
import "../design/files-explorer.css";

export { closeGoTo, goToOpen, openGoTo } from "./goToState";

/** The key that goes with P and Enter: ⌘ on Apple's systems, Ctrl elsewhere. */
export const modKey = () => (typeof navigator !== "undefined" && /Mac|iPhone|iPad|iPod/i.test(navigator.platform || navigator.userAgent) ? "⌘" : "Ctrl");

/** One result row: a hit, or a recent file shaped as one, with its place (a location, or a thread's title). */
interface Shown {
  hit: FindHit;
  place: string;
  /** "Go to path": the path itself, its whole path as the second line. */
  title?: string;
  whole?: boolean;
}

/** The palette, mounted once in the app. ⌘P / Ctrl P toggles it on the desktop (heard by `App.tsx`, before this has come). */
export function GoTo(): JSX.Element {
  let win: HTMLElement | undefined;
  useLeaving(
    () => asked() !== null,
    () => win,
    () => "pop",
  );
  return (
    <Dialog open={asked() !== null} onOpenChange={(o: boolean) => o || closeGoTo()}>
      <div class="s10h fx-gw">
        <DialogBackdrop class="veil" />
        <DialogContent ref={(el: HTMLElement) => (win = el)} class="fx-goto u-kit" data-at={phone() ? "phone" : "desk"} initialFocus=".fx-g-in">
          <DialogTitle class="sr">{tr("filesScreen.goToFile")}</DialogTitle>
          <Show when={asked()} keyed>
            {(a) => <Palette node={a.node} query={a.query ?? ""} />}
          </Show>
        </DialogContent>
      </div>
    </Dialog>
  );
}

function Palette(props: { node?: string; query: string }): JSX.Element {
  const { rows: nodeRows } = useRowsLoaded("node", () => ({ kind: "node", order: [{ field: "name" }] }));
  const health = useHealth();
  const machines = createMemo(() => nodeRows().filter(isMachine));
  const isOnline = (n: Row | undefined) => !!n && nodeOnline(n, health()?.places as Row[] | undefined);
  const at = createMemo(() => pickNode(machines(), isOnline, props.node ?? null, keptValue(KEPT_NODE)));
  const node = () => str(at()?.id);
  const machine = () => str(at()?.name) || tr("filesScreen.thisMachine");
  const online = () => isOnline(at());
  const volumes = useVolumes(node, machine, online);
  const vols = () => volumes.answer()?.volumes ?? [];
  const os = () => volumes.answer()?.os ?? "";
  const macos = () => macOf(at()).macos;
  const home = () => volumes.answer()?.home ?? "";
  // The frame, read where it is drawn: the palette is drawn again when the window crosses 600px (3.1, rule 2).
  const phoneNow = phone;

  const [query, setQuery] = createSignal(props.query.slice(0, FIND_QUERY_MOST));
  const [scope, setScope] = createSignal("");
  const [found, setFound] = createSignal<FindAnswer | null>(null);
  const [recent, setRecent] = createSignal<RecentAnswer | null>(null);
  const [trouble, setTrouble] = createSignal<FilesTrouble | null>(null);
  const [active, setActive] = createSignal(0);
  // What the field held when the answer drawn was asked: the rows say what was looked for, never what is being typed.
  const [askedFor, setAskedFor] = createSignal("");
  let input: HTMLInputElement | undefined;
  let closed = false;
  onCleanup(() => (closed = true));
  // The requests: the "Search in" choice read at once, and only the newest answer drawn (`gotoAsks`).
  const asks = gotoAsks((a) => filesOnNode.find(node(), machine(), { query: a.query, volume: a.volume, hidden: keptValue(KEPT_HIDDEN) === "1", fresh: a.fresh, home: home() }));
  // Enter pressed before the answer to what is typed: the first row of that answer opens once it lands.
  let openWhenAnswered: { reveal: boolean } | null = null;

  const ask = async (fresh = false) => {
    const q = input?.value.trim() ?? query().trim();
    if (!node()) return;
    if (!q) {
      asks.clear();
      openWhenAnswered = null;
      setFound(null);
      setTrouble(null);
      setAskedFor("");
      return;
    }
    const got = await asks.ask(q, fresh);
    // An older request's answer, or the palette closed meanwhile: dropped.
    if (!got || closed) return;
    setAskedFor(got.query);
    setActive(0);
    if (!got.answer.ok) {
      setFound(null);
      openWhenAnswered = null;
      return void setTrouble(got.answer.trouble);
    }
    setTrouble(null);
    setFound(got.answer.answer);
    const pending = openWhenAnswered;
    openWhenAnswered = null;
    // The first row of this answer, worked out from it (the rows drawn from it are not read back until they settle).
    if (pending) open(rowsOf(got.answer.answer)[0], pending.reveal);
  };
  const later = debounced(() => void ask());
  onCleanup(() => later.cancel());
  /** The field set to `text` and asked at once, the caret kept in it at the end (Clear, Go up one folder). */
  const typeIn = (text: string) => {
    if (input) input.value = text;
    setQuery(text);
    later.cancel();
    void ask();
    input?.focus();
    input?.setSelectionRange(text.length, text.length);
  };
  /** "Search in" set to a location ("" is all of them), read by the request at once, and asked again. */
  const chooseScope = (v: string) => {
    asks.setScope(v);
    setScope(v);
    input?.focus();
    void ask();
  };

  // When it opens: one find with an empty query (it warms the index), the recent files, and what was typed, if any.
  let warmed = "";
  createEffect(
    () => `${node()}\u0000${online() ? 1 : 0}`,
    () => {
      const n = node();
      if (!n || !online() || warmed === n) return;
      warmed = n;
      // The empty find warms the index and names the project folders to the node. It goes out only while the field is
      // empty, so it never takes the place of a query's answer (the reads draw only the latest of their requests).
      if (!(input?.value ?? query()).trim()) void filesOnNode.find(n, machine(), { query: "" });
      else later.now();
      void filesOnNode.recent(n, machine()).then((got) => {
        if (!closed && n === node()) setRecent(got && got.ok ? got.answer : null);
      });
    },
  );

  /** An answer's rows: "Go to path" first when the path is there, then the hits; none for a path in trouble. */
  function rowsOf(f: FindAnswer): Shown[] {
    const jump = f.path_jump;
    if (jump && jump.status !== "found" && jump.status !== "not_found") return [];
    const norm = (p: string) => plainPath(p).replace(/[\\/]+$/, "");
    const self = jump?.status === "found" ? f.hits.find((h) => h.via === "path" && norm(h.path) === norm(jump.path)) : undefined;
    const out: Shown[] = [];
    if (self) out.push({ hit: self, place: "", title: tr("filesScreen.goTo.goToPath"), whole: true });
    for (const h of f.hits) if (h !== self) out.push({ hit: h, place: hitPlace(h, vols()) });
    return out;
  }
  // The rows, in order: what the arrows and Enter act on.
  const shown = createMemo<Shown[]>(() => {
    const q = askedFor();
    const f = found();
    if (!query().trim()) {
      return gotoRecent(recent())
        .filter((r) => !scope() || r.volume_id === scope() || (!r.volume_id && volumeAt(r.path, vols())?.id === scope()))
        .map((r) => ({
          hit: { path: r.path, name: r.name, parent: r.parent, kind: "file", volume_id: r.volume_id, thread_id: r.thread?.id ?? null, size: r.size, modified: r.modified, score: 0, name_matches: [], path_matches: [], via: "index" },
          place: hitPlace({ path: r.path, volume_id: r.volume_id }, vols(), r.thread?.title),
        }));
    }
    if (!f || !q) return [];
    return rowsOf(f);
  });
  const selfShown = () => !!shown()[0]?.title;
  const pathTrouble = createMemo(() => {
    const jump = found()?.path_jump;
    if (!jump || jump.status === "found" || jump.status === "not_found") return null;
    const vol = volumeAt(jump.path, vols());
    // A folder macOS guards inside Home is named as itself: the one to turn on, never Home nor the file.
    const guarded = jump.status === "needs_permission" && jump.permission_kind === "macos_files_and_folders" ? guardedFolder(jump.path, vols()) : null;
    if (guarded) return troubleOf({ ...jump, kind: null }, { name: baseName(guarded), machine: machine(), os: os(), macos: macos(), path: guarded });
    const name = vol && vol.kind !== "home" && vol.kind !== "internal" ? vol.name : mountName(jump.path);
    return troubleOf({ ...jump, kind: vol?.kind ?? null }, { name, machine: machine(), os: os(), macos: macos(), path: jump.path });
  });
  const notes = () => (query().trim() && found() && !found()!.path_jump ? gotoNotes(vols(), scope() || null) : []);
  const nothing = () => {
    const f = found();
    if (!f || !askedFor() || shown().length || pathTrouble()) return null;
    return nothingWords(askedFor(), f, vols());
  };
  // A dead end's way on: the folder above a path that is not there; every location for a name not found in one; Clear.
  const upTo = () => (found()?.path_jump ? upOneFolder(askedFor()) : null);
  const widen = () => !found()?.path_jump && !!scope();
  const recovery = () => (
    <>
      <Show when={upTo()}>
        {(up) => (
          <Btn icon="i-up" class="fx-g-up" title={up()} onClick={() => typeIn(up())}>
            {tr("filesScreen.goTo.goUpOneFolder")}
          </Btn>
        )}
      </Show>
      <Show when={widen()}>
        <Btn class="fx-g-all" onClick={() => chooseScope("")}>
          {tr("filesScreen.goTo.searchAllLocations")}
        </Btn>
      </Show>
      <Btn kind="quiet" class="fx-g-reset" onClick={() => typeIn("")}>
        {tr("filesScreen.goTo.clear")}
      </Btn>
    </>
  );
  const said = () => {
    if (machines().length === 0) return tr("filesScreen.noMachineIsPairedYet");
    if (!online()) return tr("files.read.machineOffline", { who: machine() });
    if (trouble()) return trouble()!.title;
    if (pathTrouble()) return pathTrouble()!.title;
    if (nothing()) return nothing()!.title;
    const n = shown().length;
    if (!query().trim()) return n ? tr(n === 1 ? "filesScreen.goTo.recentOne" : "filesScreen.goTo.recentMany", { n: String(n) }) : "";
    return n ? tr(n === 1 ? "filesScreen.goTo.resultOne" : "filesScreen.goTo.resultMany", { n: String(n) }) : "";
  };

  const open = (s: Shown | undefined, reveal = false) => {
    if (!s) return;
    const n = node();
    const hit = s.hit;
    keepValue(KEPT_NODE, n);
    closeGoTo();
    if (reveal) {
      setReveal(n, hit.path);
      const dir = parentOf(plainPath(hit.path)) ?? hit.path;
      return void queueMicrotask(() => go({ project: null, screen: { kind: "files", node: n, path: dir } }));
    }
    if (hit.kind !== "folder") markFile(n, hit.path);
    queueMicrotask(() => go({ project: null, screen: { kind: "files", node: n, path: plainPath(hit.path) } }));
  };
  const complete = () => {
    const q = input?.value ?? query();
    const got = asks.last(q);
    // Only from an answer to what the field holds now; an older one would complete another path.
    const text = got?.ok ? tabTarget(got.answer, q, home(), shown()[active()]?.hit ?? null) : "";
    if (!text || !input) return false;
    input.value = text;
    setQuery(text);
    later.now();
    return true;
  };
  const onKey = (e: KeyboardEvent) => {
    const n = shown().length;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (n) setActive((i) => (i + (e.key === "ArrowDown" ? 1 : -1) + n) % n);
    } else if (e.key === "Enter" && !isImeComposing(e)) {
      e.preventDefault();
      const reveal = e.metaKey || e.ctrlKey;
      // Typed faster than the answer: the row it opens is the first of the answer to what is typed now.
      if (asks.waiting(input?.value ?? "")) {
        openWhenAnswered = { reveal };
        return later.now();
      }
      later.cancel();
      open(shown()[Math.min(active(), n - 1)], reveal);
    } else if (e.key === "Tab" && !e.shiftKey && !e.metaKey && !e.ctrlKey && !e.altKey && isJumpQuery(input?.value ?? "")) {
      if (complete()) e.preventDefault();
    }
  };
  // The row the arrows are on stays in view.
  createEffect(active, (i) => {
    if (phoneNow()) return;
    queueMicrotask(() => document.getElementById(`fx-g-o-${i}`)?.scrollIntoView({ block: "nearest" }));
  });

  const choices = () => [{ value: "", name: tr("filesScreen.allLocations") }, ...searchIn(vols()).map((v) => ({ value: v.id, name: v.name }))];
  const searchInPicker = () => (
    <div class="fx-g-scope">
      <Select
        aria-label={tr("filesScreen.goTo.searchIn")}
        value={choices().some((c) => c.value === scope()) ? scope() : ""}
        options={choices()}
        // Read by the request at once: the location just chosen is the one asked for.
        onChange={(v) => chooseScope(v)}
      />
    </div>
  );

  return (
    <div class="fx-g">
      <div class="fx-g-top">
        <div class="fx-g-field">
          <Ic i="i-search" class="u-ic" />
          <input
            ref={(el) => (input = el)}
            class="fx-g-in"
            type="text"
            value={query()}
            placeholder={tr("filesScreen.goToFile")}
            maxlength={FIND_QUERY_MOST}
            autocomplete="off"
            autocapitalize="off"
            autocorrect="off"
            spellcheck="false"
            enterkeyhint="go"
            aria-label={tr("filesScreen.goToFile")}
            role={phoneNow() ? undefined : "combobox"}
            aria-expanded={phoneNow() ? undefined : shown().length > 0 ? "true" : "false"}
            aria-controls={!phoneNow() && shown().length > 0 ? "fx-g-list" : undefined}
            aria-autocomplete={phoneNow() ? undefined : "list"}
            aria-activedescendant={!phoneNow() && shown().length ? `fx-g-o-${Math.min(active(), shown().length - 1)}` : undefined}
            onInput={(e) => {
              setQuery(e.currentTarget.value);
              if (!e.currentTarget.value.trim()) {
                later.cancel();
                void ask();
              } else later.call();
            }}
            onKeyDown={onKey}
          />
          <Show when={query()}>
            <button
              type="button"
              class="fx-g-clear"
              aria-label={tr("filesScreen.goTo.clear")}
              title={tr("filesScreen.goTo.clear")}
              onClick={() => typeIn("")}
            >
              <Ic i="i-x" class="u-ic" />
            </button>
          </Show>
        </div>
        <Show when={phoneNow()} fallback={searchInPicker()}>
          <Btn kind="quiet" class="fx-g-cancel" onClick={() => closeGoTo()}>
            {tr("files.save.cancel")}
          </Btn>
        </Show>
      </div>
      <Show when={phoneNow()}>{searchInPicker()}</Show>
      <Show when={notes().length > 0}>
        <div class="fx-g-notes">
          <For each={notes()}>{(n) => <Note icon={/access/.test(n) ? "i-lock" : /can't/.test(n) ? "i-warn" : "i-tip"}>{n}</Note>}</For>
        </div>
      </Show>
      <div class="fx-g-body">
        <Switch>
          <Match when={machines().length === 0}>
            <Empty icon="i-laptop" title={tr("filesScreen.noMachineIsPairedYet")} text={tr("filesScreen.pairOne")} />
          </Match>
          <Match when={!online()}>
            <Empty icon="i-laptop" title={tr("files.read.machineOffline", { who: machine() })} text={tr("files.offline.goTo")} />
          </Match>
          <Match when={trouble()}>
            {(t) => (
              <Show when={t().kind === "older_machine" || t().kind === "offline"} fallback={<Fail text={t().title} onRetry={() => void ask(true)} />}>
                <Empty icon="i-laptop" title={t().title} text={t().sentence} />
              </Show>
            )}
          </Match>
          <Match when={pathTrouble()}>
            {(t) => (
              <div class="fx-g-trouble" data-fault={t().fault ? "true" : undefined} role="group" aria-label={t().title}>
                <Ic i={t().icon} class="u-ic" />
                <div class="fx-g-trouble-t">
                  <p class="fx-g-trouble-n">{t().title}</p>
                  <p>{t().sentence}</p>
                  <MidPath path={found()!.path_jump!.path} class="fx-mono" />
                  <div class="fx-g-trouble-a">
                    <Show when={!(phoneNow() && t().status === "needs_permission")}>
                      <PressPill label={tr("filesScreen.goTo.checkAgain")} busy={tr("filesScreen.goTo.checking")} onPress={() => ask(true)} />
                    </Show>
                    <Show when={t().status === "needs_permission"}>
                      <Btn kind={phoneNow() ? "" : "quiet"} onClick={() => open({ hit: { ...hitOfPath(found()!.path_jump!.path), kind: "folder" }, place: "" })}>
                        {tr("filesScreen.goTo.showTheSteps")}
                      </Btn>
                    </Show>
                  </div>
                </div>
              </div>
            )}
          </Match>
          <Match when={nothing()}>{(w) => <Empty icon="i-search" title={w().title} text={w().text} actions={recovery()} />}</Match>
          <Match when={!query().trim() && !shown().length}>
            <Empty icon="i-search" title={tr("filesScreen.goTo.goToAnyFile")} text={tr("filesScreen.goTo.typeAny")} />
          </Match>
          <Match when={shown().length > 0}>
            <ul class="fx-g-list" id="fx-g-list" role={phoneNow() ? undefined : "listbox"} aria-label={tr("filesScreen.goTo.results")}>
              <Show when={!query().trim()}>
                <li class="fx-g-h" role="presentation">
                  {tr("filesScreen.root.recent")}
                </li>
              </Show>
              <For each={shown()}>
                {(s, i) => (
                  <>
                    <Show when={i() === 1 && selfShown()}>
                      <li class="fx-g-h" role="presentation">
                        {tr("filesScreen.goTo.inFolder", { folder: jumpFolder(found()?.path_jump)?.name ?? baseName(s.hit.parent) })}
                      </li>
                    </Show>
                    <Hit s={s} index={i()} active={!phoneNow() && i() === active()} phone={phoneNow()} onOpen={(reveal) => open(s, reveal)} onHover={() => setActive(i())} />
                  </>
                )}
              </For>
              <Show when={found() && query().trim() && cutLine(found()!)}>
                <li class="fx-g-cut" role="presentation">
                  {cutLine(found()!)}
                </li>
              </Show>
            </ul>
          </Match>
        </Switch>
      </div>
      <Show when={!phoneNow()}>
        <footer class="fx-g-keys" aria-hidden="true">
          <Show when={shown().length > 0}>
            <span>
              <Kbd keys={["↵"]} /> {tr("filesScreen.goTo.open")}
            </span>
            <span>
              <Kbd keys={[modKey(), "↵"]} /> {tr("filesScreen.showInFolder")}
            </span>
          </Show>
          <Show when={isJumpQuery(query())}>
            <span>
              <Kbd keys={["Tab"]} /> {tr("filesScreen.goTo.complete")}
            </span>
          </Show>
          <span class="fx-g-esc">
            <Kbd keys={["Esc"]} /> {tr("filesScreen.goTo.close")}
          </span>
        </footer>
      </Show>
      <p class="sr" role="status" aria-live="polite">
        {said()}
      </p>
    </div>
  );
}

/** A folder's or a file's path as a hit of its own (a trouble row's "Show the steps"). */
function hitOfPath(path: string): FindHit {
  return { path, name: baseName(path), parent: parentOf(path) ?? "", kind: "file", volume_id: null, thread_id: null, size: 0, modified: null, score: 0, name_matches: [], path_matches: [], via: "path" };
}

/** One result: its icon, the name with its matched letters heavier, where it is, when it changed, and (off the phone) Show in folder. */
function Hit(props: { s: Shown; index: number; active: boolean; phone: boolean; onOpen: (reveal: boolean) => void; onHover: () => void }): JSX.Element {
  const hit = () => props.s.hit;
  const inner = () => (
    <>
      <Ic i={iconOf({ name: hit().name, kind: hit().kind })} class="u-ic" />
      <span class="fx-g-t">
        <span class="fx-g-n">
          <Show when={props.s.title} fallback={<For each={markedRuns(hit().name, hit().name_matches)}>{(r) => (r.on ? <b>{r.text}</b> : r.text)}</For>}>
            {props.s.title}
          </Show>
        </span>
        <span class="fx-g-s">
          <Show when={props.s.place && !props.s.whole}>
            <span class="fx-where-n">{props.s.place}</span>
          </Show>
          <MidPath path={props.s.whole ? hit().path : hit().parent} class="fx-mono" />
        </span>
      </span>
      <Show when={hit().modified}>
        <span class="fx-g-e">{changed(hit().modified)}</span>
      </Show>
    </>
  );
  return (
    <Show
      when={!props.phone}
      fallback={
        <li class="fx-g-hit">
          <button type="button" class="fx-g-open" onClick={() => props.onOpen(false)}>
            {inner()}
          </button>
        </li>
      }
    >
      <li class="fx-g-hit" id={`fx-g-o-${props.index}`} role="option" aria-selected={props.active ? "true" : "false"} onClick={() => props.onOpen(false)} onMouseMove={() => !props.active && props.onHover()}>
        <span class="fx-g-open">{inner()}</span>
        <Show when={hit().parent && !props.s.whole}>
          <button
            type="button"
            class="u-ib fx-g-show"
            tabindex={-1}
            aria-label={tr("filesScreen.goTo.showInItsFolder", { name: hit().name })}
            title={tr("filesScreen.showInFolder")}
            onClick={(e) => {
              e.stopPropagation();
              props.onOpen(true);
            }}
          >
            <Ic i="i-folder" class="u-ic" />
          </button>
        </Show>
      </li>
    </Show>
  );
}
