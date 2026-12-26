// The theme builder (wiki design/appearance-and-theming/ui-and-palettes/screens, section 2): `#/settings/appearance/
// builder` makes a theme, `#/settings/appearance/custom/<id>` changes one. Every edit goes to the draft kept on this
// device (`appearance/drafts.ts`); the hub hears of it once, on Save. What is changed elsewhere meanwhile never touches
// an open draft.

import { For, Show, createEffect, createMemo, createSignal, onCleanup, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Popover, PopoverContent, PopoverTrigger } from "@ui-sdk/solid/popover";
import { NEW, isThemeId, draftNow, draftOf, putDraft } from "../../appearance/drafts";
import { copyName } from "../../appearance/importExport";
import type { ThemeDraft } from "../../appearance/importExport";
import { PALETTES, baseOf, paletteFor, paletteOfCustom, presetOf } from "../../appearance/palettes";
import { NAME_MOST, themeName } from "../../appearance/prefs";
import { prefsInForce, synced } from "../../appearance/store";
import { GROUPS, fixAll, fixRow, lowIn, mayBeAuto, rowsOf, saidIn, sameTheme, startFrom, withColor } from "../../appearance/themeRows";
import type { Chip, ThemeRow, Token } from "../../appearance/themeRows";
import type { CustomTheme, Hex, Shade } from "../../appearance/types";
import { Btn } from "../../kit/Button";
import { Seg } from "../../kit/Field";
import { Menu } from "../../kit/Menu";
import type { MenuLine } from "../../kit/Menu";
import { toast } from "../../kit/Toast";
import { mode } from "../../theme";
import { scrollPane } from "../../shell/scrollWithin";
import { Ic } from "../../ui";
import { LChoice, LWords } from "../Form";
import { LPage, LRows, LSection } from "../DetailParts";
import { deleteTheme, discardDraft, duplicateTheme, saveTheme, syncedLive, themesFull, themesNow } from "./acts";
import { Preview } from "./Preview";
import { ColorWell, HexField } from "./parts";
import { ExportSheet } from "./ThemeFiles";

/** A path under Appearance as the theme it is about: `NEW`, what may be a theme's id, or null for one that names nothing. */
export function keyOf(path: readonly string[]): string | null {
  if (path[0] === "builder" && path.length === 1) return NEW;
  return path[0] === "custom" && path.length === 2 && isThemeId(path[1]!) ? path[1]! : null;
}

const plain = ({ id: _, ...t }: CustomTheme): ThemeDraft => t;

/** The new theme before it is touched: a copy of the palette in use. */
function fresh(): ThemeDraft {
  const p = synced();
  const taken = (p.custom_themes ?? []).map((t) => t.name);
  const now = paletteFor(p);
  const own = p.custom_themes?.find((t) => `custom:${t.id}` === now.id);
  return own ? { ...plain(own), name: copyName(own.name, taken) } : startFrom(now.id, copyName(now.name, taken));
}
/** What is saved under a key: a theme of the list, or the start of a new one. Null: no such theme. */
function savedOf(key: string): ThemeDraft | null {
  if (key === NEW) return fresh();
  const t = synced().custom_themes?.find((x) => x.id === key);
  return t ? plain(t) : null;
}

/** The theme the builder is open on, as last drawn: one deleted elsewhere meanwhile stays, to be saved again. */
const [open, setOpen] = createSignal<{ key: string; theme: ThemeDraft } | null>(null, { ownedWrite: true });

/** The theme at a key as the builder draws it: its draft, what is saved, or the one it is open on. Null: there is none. */
export function themeAt(key: string): ThemeDraft | null {
  const last = () => (open()?.key === key ? open()!.theme : null);
  return draftOf(key) ?? savedOf(key) ?? last();
}
/** The builder's title: the theme's name as it is typed, or "Not found". */
export const builderTitle = (key: string): string => themeAt(key)?.name ?? "Not found";
export const DraftChip = (props: { of: string }): JSX.Element => (
  <Show when={draftOf(props.of)}>
    <span class="u-chip ap-draft">Draft</span>
  </Show>
);

const anyLow = (t: ThemeDraft): boolean => lowIn(t, "dark") + lowIn(t, "light") > 0;

/**
 * Every page of Settings scrolls in the one pane, which stays where the page before was read to: this one starts at its
 * top. Nothing is returned: `scrollTo` answers a promise in Chromium, which `onSettled` would take for its cleanup.
 */
export function fromTop(el: HTMLElement): void {
  scrollPane(el)?.scrollTo(0, 0);
}

/** From this width of the page's column the colors stand beside the preview, and every one of Save's choices in the bar. */
export const WIDE = 900;
/**
 * Whether it has that width, said once for the bar's tools here and (`data-ap-wide` on the page) for the styles: the bar
 * stands outside the column, so no container query of the column reaches it. The column's, never the window's: a sidebar
 * takes what it is wide.
 */
const [wide, setWide] = createSignal(false, { ownedWrite: true });
function followWidth(column: HTMLElement): () => void {
  const page = column.closest(".us-page");
  const look = () => {
    const w = column.getBoundingClientRect().width >= WIDE;
    setWide(w);
    page?.toggleAttribute("data-ap-wide", w);
  };
  look();
  const seen = new ResizeObserver(look);
  seen.observe(column);
  return () => {
    seen.disconnect();
    page?.removeAttribute("data-ap-wide");
    setWide(false);
  };
}

/** The bar's tools: More, Discard, Save. Where it is tight Discard, and saving as it is, wait in More. */
export function BuilderTools(props: { of: string; leave: () => void; open: (key: string) => void }): JSX.Element {
  const [out, setOut] = createSignal<ThemeDraft | null>(null);
  const tight = () => !wide();
  const draft = () => draftOf(props.of);
  const now = () => themeAt(props.of);
  const isNew = () => props.of === NEW;
  const low = createMemo(() => !!now() && anyLow(now()!));
  // As it stands, with nothing changed: a new theme, as a copy is a theme, and one deleted elsewhere while it is open here,
  // which is then a theme again. None before the hub is here to take it: the draft is kept.
  const can = () => syncedLive() && (!!draft() || isNew() || !savedOf(props.of));
  const save = (fix: boolean) => {
    const t = now();
    if (!t || !can()) return;
    if (saveTheme(props.of, fix ? fixAll(t) : t)) props.leave();
  };
  const discard = () => {
    const key = props.of;
    discardDraft(key, () => props.open(key));
    props.leave();
  };
  const items = (): MenuLine[] => [
    ...(tight() && draft() ? [{ value: "discard", label: "Discard", icon: "i-undo" }] : []),
    ...(tight() && low() && can() ? [{ value: "as-is", label: "Save anyway", icon: "i-save" }] : []),
    ...(isNew() ? [] : [{ value: "duplicate", label: "Duplicate", icon: "i-copy", disabled: themesFull() || !syncedLive() }]),
    { value: "export", label: "Export", icon: "i-dl" },
    ...(isNew() ? [] : (["-", { value: "delete", label: "Delete", danger: true, disabled: !syncedLive() }] as MenuLine[])),
  ];
  const act = (v: string) => {
    if (v === "discard") discard();
    else if (v === "as-is") save(false);
    else if (v === "duplicate") duplicateTheme(props.of, now());
    else if (v === "export") setOut(now());
    else if (v === "delete") (deleteTheme(props.of), props.leave());
  };
  return (
    <Show when={now()}>
      <Menu label="More" trigger={<Ic i="i-more" class="u-ic" />} items={items()} onSelect={act} align="end" />
      <Show when={!tight() && draft()}>
        <Btn kind="quiet" onClick={discard}>
          Discard
        </Btn>
      </Show>
      <Show when={!tight() && low()}>
        <Btn kind="quiet" disabled={!can()} onClick={() => save(false)}>
          Save anyway
        </Btn>
      </Show>
      <Btn kind="pri" disabled={!can()} onClick={() => save(low())}>
        {low() ? "Fix and save" : "Save"}
      </Btn>
      <ExportSheet theme={out()} onClose={() => setOut(null)} />
    </Show>
  );
}

/** How a color reads: the lowest of its pairs. A press lists them all. */
function ContrastChip(props: { name: string; chip: Chip }): JSX.Element {
  const words = () => [props.chip.level, props.chip.ratio ? `${props.chip.ratio}:1` : ""].filter(Boolean).join(" ");
  return (
    <Show when={props.chip.pairs.length} fallback={<span class="ap-chip" data-level={props.chip.level}>{props.chip.level}</span>}>
      <Popover>
        <PopoverTrigger class="ap-chip" data-level={props.chip.level} aria-label={`${props.name} contrast, ${words()}`}>
          <b>{props.chip.level}</b> {props.chip.ratio}:1
        </PopoverTrigger>
        <PopoverContent class="u-menu u-kit u-on-float ap-pop ap-pop-pairs" side="bottom" align="end" sideOffset={4} collisionPadding={8} aria-label={`${props.name} contrast`}>
          <dl>
            <For each={props.chip.pairs}>
              {(p) => (
                <div data-low={p.low ? "" : undefined}>
                  <dt>{`on ${p.on}`}</dt>
                  <dd>{p.ratio}</dd>
                </div>
              )}
            </For>
          </dl>
        </PopoverContent>
      </Popover>
    </Show>
  );
}

function ColorRow(props: { row: ThemeRow; onColor: (c: Hex) => void; onAuto: () => void; onFix: () => void }): JSX.Element {
  const r = () => props.row;
  /** The button goes as the color is worked out again: the keyboard moves on to the row's field, a finger's stays put. */
  const back = (e: MouseEvent & { currentTarget: HTMLElement }) => {
    const field = e.detail === 0 ? e.currentTarget.closest(".ap-color")?.querySelector<HTMLElement>(".ap-hex") : null;
    props.onAuto();
    field?.focus();
  };
  return (
    <li>
      <div class="us-row ap-color" data-token={r().token}>
        <LWords name={r().name} />
        <span class="ap-color-c">
          <Show when={mayBeAuto(r().token)}>
            <Show
              when={r().auto}
              fallback={
                <button type="button" class="ap-chip ap-auto" aria-label={`Back to auto, ${r().name}`} title="Back to auto" onClick={(e) => back(e)}>
                  <Ic i="i-undo" class="u-ic" />
                  Auto
                </button>
              }
            >
              <span class="ap-chip" data-level="Auto">
                Auto
              </span>
            </Show>
          </Show>
          <Show when={r().chip}>{(c) => <ContrastChip name={r().name} chip={c()} />}</Show>
          <Show when={r().chip?.level === "Low"}>
            <Btn class="ap-fix" aria-label={`Fix ${r().name}`} onClick={() => props.onFix()}>
              Fix
            </Btn>
          </Show>
        </span>
        <span class="ap-color-e">
          <HexField label={`${r().name} hex`} value={r().color} muted={r().auto} onPick={(c) => props.onColor(c)} />
          <ColorWell label={`${r().name} color`} value={r().color} onDrag={(c) => props.onColor(c)} />
        </span>
      </div>
    </li>
  );
}

const PRESETS = PALETTES.map((p) => ({ value: p.id, name: p.name }));

export function Builder(props: { of: string }): JSX.Element {
  const [shade, setShade] = createSignal<Shade>(mode() === "ink" ? "dark" : "light");
  // Held from the first look: a theme changed or deleted elsewhere leaves what is on screen until a draft is made of it.
  const now = createMemo((was?: ThemeDraft): ThemeDraft => themeAt(props.of) ?? was ?? fresh());
  createEffect(now, (theme) => void setOpen({ key: props.of, theme }));
  let controls: HTMLDivElement | undefined;
  onSettled(() => {
    fromTop(controls!);
    return followWidth(controls!.parentElement!);
  });
  const of = props.of;
  onCleanup(() => setOpen((o) => (o?.key === of ? null : o)));
  const rows = createMemo(() => rowsOf(now(), shade()));
  const palette = createMemo(() => paletteOfCustom({ id: "draft", ...now() }));
  const low = createMemo(() => ({ dark: lowIn(now(), "dark"), light: lowIn(now(), "light") }));
  /** An edit: the draft alone. Back to what is saved, there is none. */
  const put = (t: ThemeDraft) => {
    const saved = props.of === NEW ? null : savedOf(props.of);
    putDraft(props.of, saved && sameTheme(saved, t) ? null : t);
  };
  const latest = (): ThemeDraft => draftNow(props.of) ?? now();
  /** A change of many colors at once, or one the member did not pick, with the way back. */
  const undoable = (t: ThemeDraft, said: string) => {
    const was = draftNow(props.of);
    put(t);
    toast({ text: said, actions: [{ label: "Undo", undo: true, run: () => putDraft(props.of, was) }] });
  };
  const color = (token: Token, c: Hex | null) => {
    const t = latest();
    if (c && saidIn(t[shade()], token) === c) return;
    put({ ...t, [shade()]: withColor(t[shade()], token, c) });
  };
  const rename = (el: HTMLInputElement) => {
    const name = themeName(el.value, "");
    if (!name) return void (el.value = latest().name);
    el.value = name;
    if (name !== latest().name) put({ ...latest(), name });
  };
  const start = (preset: string) => {
    const t = latest();
    // A name still the one it was given goes with the preset; one the member typed stays.
    const given = copyName(baseOf(t).name, themesNow().map((x) => x.name));
    const name = props.of === NEW && t.name === given ? copyName(presetOf(preset)?.name ?? "Theme", themesNow().map((x) => x.name)) : t.name;
    undoable(startFrom(preset, name), "Colors replaced");
  };
  const lowWords = () => {
    const [here, there] = [low()[shade()], low()[shade() === "dark" ? "light" : "dark"]];
    if (here) return `${here} low`;
    return there ? `${there} low in ${shade() === "dark" ? "Light" : "Dark"}` : "";
  };
  return (
    <LPage wide class="ap-page ap-build">
      <div class="ap-build-pv">
        <Preview palette={palette()} accent={prefsInForce().accent} shade={shade()} wrap={prefsInForce().code_wrap === true} whole />
      </div>
      <div class="ap-build-c" ref={(el) => (controls = el)}>
        <LRows>
          <li>
            <div class="us-row ap-name">
              <LWords name="Name" nameId="ap-name-n" />
              <input class="u-input" type="text" aria-labelledby="ap-name-n" value={now().name} maxlength={NAME_MOST} autocomplete="off" autocorrect="off" spellcheck="false" onChange={(e) => rename(e.currentTarget)} />
            </div>
          </li>
          <LChoice name="Start from" value={now().base ?? ""} none="None" options={PRESETS} onChange={(v) => (start(v), true)} />
        </LRows>
        <div class="ap-build-m">
          <Seg label="Mode" value={shade()} options={[{ value: "dark", name: "Dark" }, { value: "light", name: "Light" }]} onChange={setShade} />
          <Show when={lowWords()}>
            <span class="ap-build-l" role="status">
              {lowWords()}
            </span>
            <Btn onClick={() => undoable(fixAll(latest()), "Contrast fixed")}>Fix all</Btn>
          </Show>
        </div>
        <For each={GROUPS}>
          {(g) => (
            <LSection name={g.name}>
              <LRows>
                <For each={g.rows}>
                  {([token, name]) => (
                    <ColorRow row={rows().get(token)!} onColor={(c) => color(token, c)} onAuto={() => undoable({ ...latest(), [shade()]: withColor(latest()[shade()], token, null) }, `${name} back to auto`)} onFix={() => undoable(fixRow(latest(), shade(), token), `${name} fixed`)} />
                  )}
                </For>
              </LRows>
            </LSection>
          )}
        </For>
      </div>
    </LPage>
  );
}
