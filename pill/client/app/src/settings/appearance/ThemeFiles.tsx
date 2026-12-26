// A theme in and out as a file (wiki design/appearance-and-theming/ui-and-palettes/screens, section 3): read and made on
// this device, sent nowhere. What a file says is a theme only through `appearance/importExport.ts`.

import { Show, createEffect, createMemo, createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import { IMPORT_MOST, addHalf, exportName, exportTheme, importTheme } from "../../appearance/importExport";
import type { Imported, ThemeDraft } from "../../appearance/importExport";
import { paletteOfCustom } from "../../appearance/palettes";
import { THEMES_MOST } from "../../appearance/prefs";
import { prefsInForce } from "../../appearance/store";
import type { Shade } from "../../appearance/types";
import { saveFileData } from "../../files/download";
import { Btn } from "../../kit/Button";
import { CopyButton } from "../../kit/Code";
import { Seg } from "../../kit/Field";
import { phone } from "../../kit/frame";
import { Sheet } from "../../kit/Sheet";
import { mode } from "../../theme";
import { addTheme, themesFull } from "./acts";
import { Preview } from "./Preview";

const NAMES: Readonly<Record<Shade, string>> = { dark: "Dark", light: "Light" };
const TOO_LARGE = "Too large, 1 MB at most";
const other = (s: Shade): Shade => (s === "dark" ? "light" : "dark");

/** The one mode a VS Code file has; null for a Pill file, which has both. */
const onlyMode = (g: Imported): Shade | null => (g.filled ? other(g.filled) : null);

export function ImportSheet(props: { open: boolean; onClose: () => void; onAdded: () => void }): JSX.Element {
  const [text, setText] = createSignal("");
  const [got, setGot] = createSignal<Imported | null>(null);
  /** A second VS Code file, for the mode the first has not. */
  const [half, setHalf] = createSignal<Imported | null>(null);
  /** The second file is being asked for. */
  const [more, setMore] = createSignal(false);
  const [asIs, setAsIs] = createSignal(false);
  const [why, setWhy] = createSignal("");
  const [shade, setShade] = createSignal<Shade>("dark");
  const [over, setOver] = createSignal(false);
  let file: HTMLInputElement | undefined;
  createEffect(
    () => props.open,
    (open) => {
      if (!open) return;
      setText("");
      setGot(null);
      setHalf(null);
      setMore(false);
      setAsIs(false);
      setWhy("");
      setOver(false);
    },
  );
  /** What is missing still: the mode Pill Default stands in for. */
  const missing = (): Shade | null => (got() && !half() ? got()!.filled : null);
  const read = (words: string) => {
    const r = importTheme(words);
    if (!r.ok) return void setWhy(r.why);
    const first = got();
    if (first && more()) {
      if (onlyMode(r) !== first.filled) return void setWhy(`Not a ${NAMES[first.filled!]} theme`);
      setHalf(r);
      setMore(false);
      setShade(first.filled!);
    } else {
      setGot(r);
      setHalf(null);
      setShade(onlyMode(r) ?? (mode() === "ink" ? "dark" : "light"));
    }
    setWhy("");
    setText("");
  };
  const typed = (words: string) => {
    setText(words);
    setWhy("");
    if (words.trim()) read(words);
  };
  const take = async (f: File | null | undefined) => {
    if (!f) return;
    if (f.size > IMPORT_MOST) return void setWhy(TOO_LARGE);
    try {
      read(await f.text());
    } catch {
      setWhy("Not a theme file");
    }
  };
  const draft = createMemo((): ThemeDraft | null => {
    const g = got();
    if (!g) return null;
    const one = asIs() ? g.original : g.fixed;
    const h = half();
    return (h && addHalf(one, h, asIs())) || one;
  });
  const palette = createMemo(() => (draft() ? paletteOfCustom({ id: "import", ...draft()! }) : null));
  const adjusted = () => (got()?.adjusted ?? 0) + (half()?.adjusted ?? 0);
  const facts = () => {
    const n = (got()?.colors ?? 0) + (half()?.colors ?? 0);
    return [`${n} ${n === 1 ? "color" : "colors"}`, ...(adjusted() ? [asIs() ? "0 adjusted" : `${adjusted()} adjusted`] : [])].join(" · ");
  };
  const add = () => {
    const t = draft();
    if (!t) return;
    if (!addTheme(t, true)) return void setWhy(`${THEMES_MOST} of ${THEMES_MOST} themes`);
    props.onAdded();
    props.onClose();
  };
  const asking = () => !got() || more();
  return (
    <Sheet
      open={props.open}
      title={more() && got() ? `Add ${NAMES[got()!.filled!]}` : "Import theme"}
      class="ap-sheet ap-import"
      wide={!phone()}
      initialFocus="textarea"
      onClose={props.onClose}
      foot={
        <Show when={!asking()} fallback={more() ? <Btn onClick={() => (setMore(false), setWhy(""), setText(""))}>Back</Btn> : undefined}>
          <Show when={missing()}>{(m) => <Btn onClick={() => (setMore(true), setWhy(""))}>{`Add ${NAMES[m()]}`}</Btn>}</Show>
          <Btn kind="pri" disabled={themesFull()} onClick={add}>
            Add theme
          </Btn>
        </Show>
      }
    >
      <Show
        when={asking()}
        fallback={
          <div class="ap-got">
            <div class="ap-got-h">
              <span class="ap-got-n">{draft()!.name}</span>
              <Seg label="Mode" value={shade()} options={[{ value: "dark", name: "Dark" }, { value: "light", name: "Light" }]} onChange={setShade} />
            </div>
            <Preview palette={palette()!} shade={shade()} wrap={prefsInForce().code_wrap === true} />
            <div class="ap-got-f">
              <span>{facts()}</span>
              <Show when={missing() === shade()}>
                <span class="u-chip">From Pill Default</span>
              </Show>
              <Show when={adjusted()}>
                <Seg label="Colors" value={asIs() ? "original" : "adjusted"} options={[{ value: "adjusted", name: "Adjusted" }, { value: "original", name: "Original" }]} onChange={(v) => setAsIs(v === "original")} />
              </Show>
            </div>
          </div>
        }
      >
        <div
          class="ap-drop"
          data-over={over() ? "" : undefined}
          onDragOver={(e) => (e.preventDefault(), setOver(true))}
          onDragLeave={(e) => e.currentTarget.contains(e.relatedTarget as Node | null) || setOver(false)}
          onDrop={(e) => {
            e.preventDefault();
            setOver(false);
            void take(e.dataTransfer?.files?.[0]);
          }}
        >
          <textarea class="u-input mono ap-paste" aria-label="Theme JSON" placeholder="Paste Pill or VS Code theme JSON" value={text()} rows={8} autocorrect="off" spellcheck="false" autocomplete="off" autocapitalize="off" onInput={(e) => typed(e.currentTarget.value)} />
          <div class="ap-drop-f">
            <Btn onClick={() => file?.click()}>Choose file</Btn>
            <Show when={!phone()}>
              <span class="ap-drop-w">or drop it here</span>
            </Show>
          </div>
          <input ref={(el) => (file = el)} type="file" accept=".json,.jsonc,application/json" hidden aria-hidden="true" tabindex={-1} onChange={(e) => (void take(e.currentTarget.files?.[0]), (e.currentTarget.value = ""))} />
        </div>
      </Show>
      <Show when={why()}>
        <p class="u-note fault ap-why" role="alert">
          {why()}
        </p>
      </Show>
    </Sheet>
  );
}

/** A theme as Pill's file: its words to copy, or the file. */
export function ExportSheet(props: { theme: ThemeDraft | null; onClose: () => void }): JSX.Element {
  const words = createMemo(() => (props.theme ? exportTheme(props.theme) : ""));
  return (
    <Sheet
      open={!!props.theme}
      title="Export theme"
      class="ap-sheet"
      onClose={props.onClose}
      foot={
        <Btn kind="pri" icon="i-dl" onClick={() => props.theme && void saveFileData({ data: words(), name: exportName(props.theme.name), mime: "application/json" })}>
          Download
        </Btn>
      }
    >
      <div class="ap-out">
        <div class="ap-out-h">
          <span>{props.theme ? exportName(props.theme.name) : ""}</span>
          <CopyButton text={words} label="Copy" />
        </div>
        <pre tabindex="0" role="group" aria-label="Theme JSON">
          {words()}
        </pre>
      </div>
    </Sheet>
  );
}
