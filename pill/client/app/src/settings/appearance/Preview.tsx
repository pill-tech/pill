// The app in small, drawn with a palette and an accent of its own (wiki design/appearance-and-theming/ui-and-palettes/
// screens, section 1): the member's bubble, a reply, two buttons and a switch, and a change through the app's own
// highlighter. A picture to assistive tech, and nothing in it takes the keyboard or a press.
//
// Its colors are the engine's own tokens (`paletteVars`, `accentVars`), said on its element alone: a palette pointed at,
// or a color dragged in the builder, redraws this and nothing else. The highlighter writes a theme's colors into the
// lines as it draws them, so it is given one theme whose colors stand for the tokens (`STANDS`), and each is written over
// as `var(--u-…)` once drawn: the lines are highlighted once, whatever palette they are shown in.

import { For, Show, createEffect, createMemo, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import { lineTint } from "../../appearance/color";
import { accentVars, paletteVars } from "../../appearance/sheet";
import type { Palette, PaletteMode, Shade, SyntaxStyle } from "../../appearance/types";
import { diffs, noShadowRing } from "../../md/pierre";
import { Ic } from "../../ui";

/** Each color of the highlighter's theme and the token it stands for. */
const STANDS = {
  panel: ["#A1B2C1", "--u-panel"],
  text: ["#A1B2C2", "--u-text"],
  text_muted: ["#A1B2C3", "--u-text-2"],
  control: ["#A1B2C4", "--u-control"],
  line: ["#A1B2C5", "--u-line"],
  key: ["#A1B2C6", "--u-key"],
  string: ["#A1B2C7", "--u-string"],
  number: ["#A1B2C8", "--u-number"],
  name: ["#A1B2C9", "--u-name"],
  added: ["#A1B2CA", "--u-added"],
  deleted: ["#A1B2CB", "--u-deleted"],
  modified: ["#A1B2CC", "--u-modified"],
  renamed: ["#A1B2CD", "--u-renamed"],
} as const;
const TOKEN = new Map<string, string>(Object.values(STANDS).map(([hex, token]) => [hex, `var(${token})`]));
/** Every color that stands for a token, in a style's text, as that token. */
export const asTokens = (css: string): string => css.replace(/#a1b2c[1-9a-d]\b/gi, (c) => TOKEN.get(c.toUpperCase()) ?? c);

// The first four rows are what a pinned card has room for (`appearance-settings.css`), so they hold the comment and the change;
// the one long line comes next, for Wrap long lines.
const BEFORE = `// Wait a little longer each time.
const wait = 250;
export async function fetchPage(url: string, { signal, timeout = 5000 }: FetchOptions = {}): Promise<Page> {
  return load(url, { wait, after: "retry" });
}
`;
const AFTER = BEFORE.replace("const wait = 250;", "const wait = 250 * 2 ** tries;");

const registered = new Set<SyntaxStyle>();
const themeNames = (style: SyntaxStyle) => ({ dark: `pill-preview-${style}-dark`, light: `pill-preview-${style}-light` });
function register(d: NonNullable<ReturnType<typeof diffs.get>>, style: SyntaxStyle): void {
  if (registered.has(style)) return;
  registered.add(style);
  const mode = Object.fromEntries(Object.entries(STANDS).map(([k, [hex]]) => [k, hex])) as unknown as PaletteMode;
  const stand = { id: "preview", style, dark: mode, light: mode } as Palette;
  const names = themeNames(style);
  for (const type of ["dark", "light"] as const)
    d.registerCustomTheme(names[type], async () => (await import("../../design/pill-theme.mjs")).buildPierreTheme(stand, type, names[type]) as never, "diffs");
}

/** The change, highlighted; its lines' colors are its element's tokens. */
function Change(props: { style: SyntaxStyle; wrap: boolean }): JSX.Element {
  let host: HTMLDivElement | undefined;
  let view: { cleanUp(): void } | undefined;
  diffs.load();
  onCleanup(() => {
    view?.cleanUp();
    view = undefined;
  });
  createEffect(
    () => [diffs.get(), props.style, props.wrap] as const,
    ([d, style, wrap]) => {
      if (!d || !host) return;
      view?.cleanUp();
      register(d, style);
      const f = new d.FileDiff({
        theme: themeNames(style),
        preferredHighlighter: "highlights",
        disableFileHeader: true,
        expandUnchanged: true,
        overflow: wrap ? "wrap" : "scroll",
        diffStyle: "unified",
        diffIndicators: "bars",
        lineDiffType: "word-alt",
        onPostRender: (node: HTMLElement, _v: unknown, phase: string) => {
          const root = node.shadowRoot;
          if (phase === "unmount" || !root) return;
          noShadowRing(node);
          for (const s of root.querySelectorAll("style")) {
            const css = asTokens(s.textContent ?? "");
            if (css !== s.textContent) s.textContent = css;
          }
          for (const el of root.querySelectorAll("[style]")) {
            const was = el.getAttribute("style")!;
            const css = asTokens(was);
            if (css !== was) el.setAttribute("style", css);
          }
        },
      });
      view = f;
      f.render({ oldFile: { name: "fetchPage.ts", contents: BEFORE }, newFile: { name: "fetchPage.ts", contents: AFTER }, containerWrapper: host });
    },
  );
  return <div class="ap-pv-code pz-d" data-cut={props.wrap ? undefined : ""} ref={(el) => (host = el)} />;
}

/** The tokens of one mode of a palette, every one said, so none is the page's own. */
export function previewVars(p: Palette, accent: string | null | undefined, shade: Shade): Record<string, string> {
  const m = p[shade];
  return {
    "--u-caret": m.text,
    "--u-tint-added": lineTint(m.panel, m.added, shade),
    "--u-tint-deleted": lineTint(m.panel, m.deleted, shade),
    ...paletteVars(p, shade),
    ...accentVars(accent, p, shade),
  };
}

export function Preview(props: {
  palette: Palette;
  accent?: string | null;
  shade: Shade;
  wrap?: boolean;
  /** The builder's: a menu and a fault beside the rest, so every color of a theme is somewhere in it. */
  whole?: boolean;
  class?: string;
}): JSX.Element {
  const vars = createMemo(() => previewVars(props.palette, props.accent, props.shade));
  const style = createMemo(() => props.palette.style);
  return (
    <div class={["ap-pv", props.class ?? "", props.whole ? "ap-pv-whole" : ""].filter(Boolean).join(" ")} role="img" aria-label="Preview">
      <div class="ap-pv-s" data-mode={props.shade === "dark" ? "ink" : "paper"} style={vars()} inert>
        <div class="ap-pv-th">
          <p class="ap-pv-me">Can you make the retry back off?</p>
          <p class="ap-pv-ag">
            Done. <code>fetchPage</code> backs off.
          </p>
          <div class="ap-pv-acts">
            <span class="u-btn pri">Approve</span>
            <span class="u-btn">Not now</span>
            <span class="u-switch" aria-checked="true">
              <i />
            </span>
          </div>
        </div>
        <Change style={style()} wrap={props.wrap === true} />
        <Show when={props.whole}>
          <div class="ap-pv-more">
            <div class="ap-pv-menu">
              <For each={["Open", "Rename"]}>{(n, i) => <span data-at={i() === 0 ? "" : undefined}>{n}</span>}</For>
              <span class="fault">Delete</span>
            </div>
            <ul class="ap-pv-files">
              <For each={[["retry.ts", "Added", "added"], ["page.ts", "Modified", "modified"], ["load.ts", "Renamed", "renamed"], ["wait.ts", "Deleted", "deleted"]] as const}>
                {([file, word, tone]) => (
                  <li>
                    <Ic i="i-doc" class="u-ic" />
                    <span>{file}</span>
                    <span style={{ color: `var(--u-${tone})` }}>{word}</span>
                  </li>
                )}
              </For>
            </ul>
          </div>
        </Show>
      </div>
    </div>
  );
}
