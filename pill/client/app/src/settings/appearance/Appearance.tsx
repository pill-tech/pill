// Settings' Appearance (wiki design/appearance-and-theming/ui-and-palettes/screens): the app in small over the choices
// that change it, `#/settings/appearance`; under it the theme builder. Each section says once whether its choices are the
// member's on every device or this device's; a row that differs from its section says so itself.
//
// Drawn only where the choices have a page (`appearanceListed`): on a hub that does not keep them, its address is
// General's. While a hub that does is still out of reach, what is synced is shown and waits, and this device's is changed.

import { Show, createEffect, createMemo, createSignal, onSettled } from "solid-js";
import type { JSX } from "@solidjs/web";
import { CODE_STEPS, READING_STEPS, TEXT_STEPS } from "../../appearance/device";
import { CODE_FACES, READING_FACES, SPECIMEN, UI_FACES } from "../../appearance/faces";
import { PALETTES, paletteFor, paletteOfCustom } from "../../appearance/palettes";
import type { ThemeDraft } from "../../appearance/importExport";
import { THEMES_MOST } from "../../appearance/prefs";
import { appearanceListed, appearanceOffered, changeDevice, device, synced } from "../../appearance/store";
import type { Density, MotionChoice, Palette, ReadingWidth } from "../../appearance/types";
import { phone } from "../../kit/frame";
import { Btn } from "../../kit/Button";
import { Empty, Skeleton } from "../../kit/States";
import { getPlatform } from "../../platform";
import { isApplePlatform } from "../../shell/newShortcut";
import { THEMES, mode, setTheme, shownTheme, theme } from "../../theme";
import type { Theme } from "../../theme";
import { LActs, LPage, LRow, LRows, LSection } from "../DetailParts";
import { LChoice, LSwitch } from "../Form";
import type { AreaDef, GoTo } from "../Settings";
import { Builder, BuilderTools, DraftChip, builderTitle, fromTop, keyOf, themeAt } from "./Builder";
import { Preview } from "./Preview";
import { ExportSheet, ImportSheet } from "./ThemeFiles";
import { choose, deleteTheme, deviceIsDefault, duplicateTheme, matchCode, readTerminal, resetAll, resetDevice, resetSynced, syncedIsDefault, syncedLive, terminalSize, themesFull, themesNow } from "./acts";
import { AccentRow, FacePicker, PaletteGrid, SizeStep } from "./parts";
import type { Tile } from "./parts";
import "../../design/appearance-settings.css";

const DENSITIES: Array<{ value: Density; name: string }> = [
  { value: "compact", name: "Compact" },
  { value: "default", name: "Default" },
  { value: "comfortable", name: "Comfortable" },
];
const WIDTHS: Array<{ value: ReadingWidth; name: string }> = [
  { value: "narrow", name: "Narrow" },
  { value: "default", name: "Default" },
  { value: "wide", name: "Wide" },
  { value: "full", name: "Full" },
];
const MOTIONS: Array<{ value: MotionChoice; name: string }> = [
  { value: "system", name: "System" },
  { value: "full", name: "Full" },
  { value: "reduced", name: "Reduced" },
];
/** A size of its own, or the text's: "" is the latter. */
const sizes = (steps: readonly number[]) => [{ value: "", name: "Same as text size" }, ...steps.map((n) => ({ value: String(n), name: `${n}%` }))];
const sizeOf = (v: string): number | null => (v ? Number(v) : null);

/** Whether Cmd or Ctrl with + and − steps the text here: a browser tab keeps those keys for its own zoom (`main.tsx`). */
const keysHere = (): boolean => getPlatform().kind === "desktop" || window.matchMedia("(display-mode: standalone)").matches;

function AppearancePage(props: { go: GoTo }): JSX.Element {
  const p = synced;
  const d = device;
  const palette = createMemo(() => paletteFor(p()));
  const accent = () => p().accent ?? null;
  const shade = () => (mode() === "ink" ? ("dark" as const) : ("light" as const));
  // What the pointer rests on, in the preview alone: a palette, or an accent (null is Default, undefined none).
  const [tryPalette, setTryPalette] = createSignal<Palette | null>(null);
  const [tryAccent, setTryAccent] = createSignal<string | null | undefined>(undefined);
  const [importing, setImporting] = createSignal(false);
  const [out, setOut] = createSignal<ThemeDraft | null>(null);
  readTerminal();
  let pin: HTMLDivElement | undefined;
  // (Back from the builder, the control that opened it takes the keyboard after this, and is brought into view.)
  onSettled(() => {
    fromTop(pin!);
  });
  const tiles = createMemo((): Tile[] => [...PALETTES.map((x) => ({ palette: x })), ...(p().custom_themes ?? []).map((t) => ({ palette: paletteOfCustom(t), own: t.id }))]);
  const pick = (id: string) => (setTryPalette(null), void choose({ theme: id === "pill" ? null : id }));
  const more = (id: string, act: string) => {
    if (act === "edit") props.go("appearance", ["custom", id]);
    else if (act === "duplicate") duplicateTheme(id);
    else if (act === "export") setOut(themesNow().find((t) => t.id === id) ?? null);
    else if (act === "delete") deleteTheme(id);
  };
  const apple = isApplePlatform();
  const keys = keysHere() ? { less: apple ? "⌘−" : "Ctrl+−", more: apple ? "⌘+" : "Ctrl++" } : undefined;
  return (
    <LPage class="ap-page">
      <div class="ap-pin" ref={(el) => (pin = el)}>
        <Preview palette={tryPalette() ?? palette()} accent={tryAccent() === undefined ? accent() : tryAccent()} shade={shade()} wrap={p().code_wrap === true} />
      </div>
      <LSection name="Theme" note="Synced">
        <LRows>
          <LChoice seg name="Mode" line="This device" value={shownTheme()} options={THEMES.map(([value, name]) => ({ value, name }))} onChange={(v) => (setTheme(v as Theme), true)} />
          <li class="ap-pal">
            <PaletteGrid tiles={tiles()} value={palette().id} onPick={pick} onTry={setTryPalette} onMore={more} full={themesFull()} disabled={!syncedLive()} />
            <div class="ap-new">
              <Btn disabled={themesFull() || !syncedLive()} onClick={() => props.go("appearance", ["builder"])}>
                New theme
              </Btn>
              <Btn disabled={themesFull() || !syncedLive()} onClick={() => setImporting(true)}>
                Import
              </Btn>
              <Show when={themesFull()}>
                <span class="ap-full">{`${THEMES_MOST} of ${THEMES_MOST}`}</span>
              </Show>
            </div>
          </li>
          <AccentRow value={accent()} palette={palette()} shade={shade()} onPick={(a) => void choose({ accent: a })} onTry={setTryAccent} disabled={!syncedLive()} />
        </LRows>
      </LSection>
      <LSection name="Fonts" note="Synced">
        <LRows>
          <FacePicker name="Interface" value={p().ui_font ?? "instrument_sans"} faces={UI_FACES} specimen={SPECIMEN.ui} disabled={!syncedLive()} onPick={(v) => void choose({ ui_font: v })} />
          <FacePicker name="Reading" value={p().reading_font ?? "same"} faces={READING_FACES} specimen={SPECIMEN.read} disabled={!syncedLive()} onPick={(v) => void choose({ reading_font: v })} />
          <FacePicker name="Code" value={p().code_font ?? "jetbrains_mono"} faces={CODE_FACES} specimen={SPECIMEN.code} disabled={!syncedLive()} onPick={(v) => void choose({ code_font: v })} />
        </LRows>
      </LSection>
      <LSection name="Size and layout" note="This device">
        <LRows>
          <SizeStep name="Text size" value={d().fontScale} steps={TEXT_STEPS} keys={keys} onPick={(fontScale) => changeDevice({ fontScale })} />
          <LChoice name="Reading size" value={String(d().readingScale ?? "")} options={sizes(READING_STEPS)} onChange={(v) => (changeDevice({ readingScale: sizeOf(v) }), true)} />
          <LChoice seg name="Density" value={d().density} options={DENSITIES} onChange={(v) => (changeDevice({ density: v as Density }), true)} />
          <Show when={!phone()}>
            <LChoice seg name="Reading width" value={d().readingWidth} options={WIDTHS} onChange={(v) => (changeDevice({ readingWidth: v as ReadingWidth }), true)} />
          </Show>
        </LRows>
      </LSection>
      <LSection name="Code and Terminal" note="Synced">
        <LRows>
          <LChoice name="Code size" line="This device" value={String(d().codeScale ?? "")} options={sizes(CODE_STEPS)} onChange={(v) => (changeDevice({ codeScale: sizeOf(v) }), true)} />
          <Show when={terminalSize()}>
            {(pct) => (
              <LRow
                name="Terminal size"
                line="This device"
                value={`${pct()}%`}
                end={<Btn onClick={matchCode}>Match code</Btn>}
              />
            )}
          </Show>
          <LSwitch name="Wrap long lines" disabled={!syncedLive()} checked={p().code_wrap === true} onChange={(on) => (void choose({ code_wrap: on ? true : null }), true)} />
          <LSwitch name="Match Terminal to theme" disabled={!syncedLive()} checked={p().terminal_sync !== false} onChange={(on) => (void choose({ terminal_sync: on ? null : false }), true)} />
        </LRows>
      </LSection>
      <LSection name="Motion" note="This device">
        <LRows>
          <LChoice seg name="Motion" value={d().motion} options={MOTIONS} onChange={(v) => (changeDevice({ motion: v as MotionChoice }), true)} />
        </LRows>
      </LSection>
      <LSection name="Reset">
        <LActs>
          <Btn disabled={deviceIsDefault(d(), theme(), terminalSize())} onClick={resetDevice}>
            Reset this device
          </Btn>
          <Btn disabled={!syncedLive() || syncedIsDefault(p())} onClick={resetSynced}>
            Reset synced
          </Btn>
        </LActs>
      </LSection>
      <ImportSheet open={importing()} onClose={() => setImporting(false)} onAdded={() => setTryPalette(null)} />
      <ExportSheet theme={out()} onClose={() => setOut(null)} />
    </LPage>
  );
}

/** An address that names no theme: the bar says "Not found", and this is the way back. */
const NoTheme = (props: { go: GoTo }): JSX.Element => (
  <Empty title="No such theme" icon="i-search" actions={<Btn onClick={() => props.go("appearance", [])}>Open Appearance</Btn>} />
);

function AppearanceArea(props: { path: string[]; go: GoTo }): JSX.Element {
  // A hub that keeps no such choices: General has the mode, so an old link lands there. Before one not known here has
  // said, the page waits.
  createEffect(
    () => appearanceOffered() === false,
    (none) => {
      if (none) props.go("general", [], { replace: true });
    },
  );
  const key = createMemo(() => keyOf(props.path));
  return (
    <Show
      when={appearanceListed()}
      fallback={
        <LPage>
          <div aria-busy="true">
            <Skeleton lines={8} />
          </div>
        </LPage>
      }
    >
      <Show when={props.path.length} fallback={<AppearancePage go={props.go} />}>
        <Show when={key()} keyed fallback={<NoTheme go={props.go} />}>
          {(of) => (
            <Show when={themeAt(of)} fallback={<NoTheme go={props.go} />}>
              <Builder of={of} />
            </Show>
          )}
        </Show>
      </Show>
    </Show>
  );
}

function title(path: string[]): string {
  if (!path.length || !appearanceListed()) return "Appearance";
  const key = keyOf(path);
  return key ? builderTitle(key) : "Not found";
}

const FINDS: ReadonlyArray<readonly [name: string, words: string]> = [
  ["Mode", "appearance theme dark light system mode night day"],
  ["New theme", "custom theme builder create colors palette"],
  ["Import", "import theme vs code vscode json file"],
  ["Accent", "accent color highlight button"],
  ["Interface", "font typeface interface inter system atkinson"],
  ["Reading", "font typeface reading serif newsreader messages"],
  ["Code", "font typeface code mono monospace jetbrains fira plex"],
  ["Text size", "text size font scale zoom larger smaller"],
  ["Reading size", "reading size font scale messages"],
  ["Density", "density compact comfortable spacing"],
  ["Reading width", "reading width column narrow wide full"],
  ["Code size", "code size font scale terminal"],
  ["Wrap long lines", "wrap long lines code"],
  ["Match Terminal to theme", "terminal theme colors sync"],
  ["Motion", "motion animation reduced reduce"],
];

function index(): Array<{ name: string; words: string; path: string[]; run?: () => void }> {
  return [
    ...FINDS.filter(([name]) => name !== "Reading width" || !phone()).map(([name, words]) => ({ name, words, path: [] })),
    ...PALETTES.map((x) => ({ name: x.name, words: `theme palette ${x.variants.dark} ${x.variants.light}`, path: [] })),
    ...(synced().custom_themes ?? []).map((t) => ({ name: t.name, words: "theme palette custom", path: ["custom", t.id] })),
    { name: "Reset appearance", words: "reset defaults theme font size", path: [], run: resetAll },
  ];
}

/** What the list of areas says of it on the phone: `Dark · Nord`. */
const says = (): string => `${THEMES.find(([t]) => t === shownTheme())?.[1] ?? "Dark"} · ${paletteFor(synced()).name}`;

export const appearanceArea: AreaDef = {
  Area: AppearanceArea,
  title,
  index,
  says,
  up: () => [],
  wide: (path) => path.length > 0,
  offered: appearanceListed,
  // Its own page says so (`NoTheme`); a theme may be called "Not found".
  found: () => true,
  titleEnd: (path) => {
    const key = keyOf(path);
    return key ? <DraftChip of={key} /> : undefined;
  },
  tools: (path, go) => {
    const key = keyOf(path);
    return key && appearanceListed() ? (
      <BuilderTools of={key} leave={() => go("appearance", [])} open={(k) => go("appearance", k === key && path[0] === "builder" ? ["builder"] : path)} />
    ) : undefined;
  },
};
