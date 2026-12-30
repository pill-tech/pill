// The member's theme in a mini-app made with Pill's card kit (`kit: 1`, `cards2/kit`). The kit holds Pill Default's
// colours in Dark and in Light, and its page, in a sandboxed frame, cannot see the app's: so the app says them again
// over the kit's, by the kit's own names, and says them anew as the theme changes. Its place is right after the kit's
// sheet and no heavier than it: under the policy as ever, over the kit, and under whatever the page says for itself.
//
// Two things are said. Which of Dark and Light it is, outright: the kit asks `prefers-color-scheme`, and WebKit may answer
// a frame with the device's, not the app's, which draws a white page on a dark card. Those colours are the kit's own, read
// from its sheet in the page. And, over them, what a palette changes; Pill Default changes nothing. The data's hues, a rise
// and a fall are the same in every theme, as on a card the app draws (design/cards2.css). An accent is not said: a card's
// own controls are its ink.
//
// At pill.link none of this is there: a public page has the kit's own colours. Pure: `InAppCard.tsx` does the asking.

import { contrast, isHex, onFill, toneOf } from "../appearance/color";
import type { Palette, Shade } from "../appearance/types";
import { POLICY_FIRST } from "../views/fonts";

/** Which of the two a page is: by the ground, never the mode's name, as the frame's own scheme is (a member's Light may
 *  have a dark ground). */
const toneIn = (p: Palette, shade: Shade): Shade => toneOf(p[shade].ground, shade);

/** The kit's names a palette says, worked out as the app's sheets work out what each stands for (`tools/gen-card-kit.mjs`
 *  TOKENS); card-kit-theme.test.mjs holds the two together. `--thumb` is the ink's in Dark alone: Light's is paper. */
export function kitColors(p: Palette, shade: Shade): Record<string, string> {
  const m = p[shade];
  const dark = toneIn(p, shade) === "dark";
  const ink = (share: number, on = "transparent") => `color-mix(in srgb, ${m.text} ${share}%, ${on})`;
  return {
    "--text": m.text,
    "--soft": m.text_muted,
    "--card": m.panel,
    "--raised": m.control,
    // On the ink, whatever a theme's own button is.
    "--on": contrast(m.ground, m.text) >= 4.5 ? m.ground : onFill(m.text),
    "--well": ink(dark ? 9 : 8),
    "--mark": ink(dark ? 18 : 16),
    "--ground": m.ground,
    ...(dark ? { "--thumb": ink(20) } : {}),
    "--quiet": ink(38, m.panel),
  };
}

/** Where the kit's sheet is in a page the hub starts as it starts one of the kit's: the policy, the bridge's script, then it. */
function kitSheet(page: string): { from: number; end: number } | null {
  const past = (tag: string, from: number) => {
    const end = page.startsWith(`<${tag}>`, from) ? page.indexOf(`</${tag}>`, from) : -1;
    return end < 0 ? -1 : end + tag.length + 3;
  };
  let at = POLICY_FIRST.exec(page)?.[0].length ?? -1;
  if (at < 0) return null;
  for (let next = past("script", at); next > 0; next = past("script", at)) at = next;
  const end = past("style", at);
  return end < 0 ? null : { from: at + "<style>".length, end };
}

/** How the kit's sheet starts (`gen-card-kit.mjs` `tokensCss`): Dark's on the root, then those of Light that differ. */
const MODES = /^:root\{([^{}]*)\}@media \(prefers-color-scheme: ?light\)\{:root\{([^{}]*)\}\}/;
const said = (block: string): Record<string, string> =>
  Object.fromEntries(block.split(";").flatMap((d) => (d.includes(":") ? [[d.slice(0, d.indexOf(":")).trim(), d.slice(d.indexOf(":") + 1).trim()]] : [])));

/** The theme as the sheet `page` takes: its scheme, the kit's own colours for it, and a palette's over them. Nothing where
 *  the kit's sheet does not start so (a hub of another version): a scheme without its colours is dark words on a dark card. */
export function kitTheme(page: string, p: Palette, shade: Shade): string {
  const sheet = kitSheet(page);
  if (!sheet) return "";
  const tone = toneIn(p, shade);
  const modes = MODES.exec(page.slice(sheet.from, sheet.end));
  const [inDark, inLight] = [modes?.[1], modes?.[2]];
  if (!inDark || !inLight) return "";
  const [dark, light] = [said(inDark), said(inLight)];
  const own = tone === "light" ? light : Object.fromEntries(Object.keys(light).map((k) => [k, dark[k] ?? ""]));
  const m = p[shade];
  // A colour that is none reaches no page.
  const worn = p.id === "pill" || ![m.text, m.text_muted, m.panel, m.control, m.ground].every(isHex) ? {} : kitColors(p, shade);
  return `:root{${Object.entries({ ...own, "color-scheme": tone, ...worn }).map(([k, v]) => `${k}:${v}`).join(";")}}`;
}

/** What tells a kit page its theme has changed; heard by {@link afterKit}'s script and by nothing of the page's own. */
export const themeMessage = (css: string): { pillCard: "theme"; css: string } => ({ pillCard: "theme", css });

/** Its `parent` is taken as it starts, before the page can give that name to something of its own (`const parent`). */
const HEAR = `<script>(function(s,p){addEventListener("message",function(e){var d=e.data;if(e.source!==p||!d||d.pillCard!=="theme")return;e.stopImmediatePropagation();s.textContent=d.css})})(document.currentScript.previousElementSibling,parent)</script>`;

/** `page` with `css` in a sheet of its own right after the kit's, and what hears it change. As it came where there is no
 *  `css` to say, or it does not start as the hub starts a kit page. */
export function afterKit(page: string, css: string): string {
  const end = kitSheet(page)?.end;
  return end === undefined || !css ? page : `${page.slice(0, end)}<style>${css}</style>${HEAR}${page.slice(end)}`;
}
