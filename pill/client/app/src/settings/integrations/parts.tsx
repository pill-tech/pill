// Settings → Integrations: the small parts every page of the area draws (the preview's `int-1-parts.js`): the tier
// chip, a row's name with its chip, an integration's icon, the tool's own name under "What runs", what sets an entry
// apart from the one it is taken for, what a level lets it do, and a catalog row. On the kit and the ledger's row; no
// colour, dot or mid-dot of their own.

import { For, Show } from "solid-js";
import type { JSX } from "@solidjs/web";
import { Chip } from "../../kit";
import { Ic } from "../../ui";
import { LRow } from "../DetailParts";
import { entryOf, TIER_WORD, tierChip, toolSays } from "./catalog";
import { INTEGRATION_ICONS } from "./icons.gen";
import type { IconDef, IconNode } from "./icons.gen";
import { parsePluginIcon } from "./iconParse";
import type { PluginIconDef } from "./iconParse";
import type { Entry, Fact, Health, Level, RawWay, Tier } from "./types";

/**
 * The tier, as a chip: Custom, and only Custom. Open source is the rule and says nothing, unless `always`; a vendor's
 * hosted server says nothing even then. Custom sits on a flat tone step of its own, so a member's own plugin reads apart.
 */
export function TierChip(props: { tier: Tier; always?: boolean }): JSX.Element {
  const word = () => tierChip(props.tier) || (props.always && (props.tier === "cli" || props.tier === "mcp") ? TIER_WORD.open : "");
  return (
    <Show when={word()}>
      <Chip class={props.tier === "plugin" ? "um-int-tier um-int-tier-custom" : "um-int-tier"}>{word()}</Chip>
    </Show>
  );
}

/**
 * A row's name and its tier chip right after it, on one line: the name gives way (an ellipsis), the chip never does.
 * The chip is part of the name, never the row's end, so a fault's word or a search's other name at the end never
 * puts it away.
 */
export function RowTitle(props: { name: string; tier?: Tier }): JSX.Element {
  return (
    <span class="um-int-title">
      <span class="um-int-name">{props.name}</span>
      <Show when={props.tier}>{(t) => <TierChip tier={t()} />}</Show>
    </span>
  );
}

// ------------------------------------------------------------------ icons

/** What has no icon of its own: a member's plugin, a custom connection from before Wave B, a Git account, a retired built-in. */
export type IconKind = "plugin" | "legacy" | "git" | "retired";

const LINE = { fill: "none", stroke: "currentColor", "stroke-width": "1.75", "stroke-linecap": "round", "stroke-linejoin": "round" } as const;
/** Outline glyphs on the built-ins' own grid (24, a 1.75 line), and the one an unknown built-in falls back to. */
const OWN_ICONS: Readonly<Record<IconKind | "blank", IconDef>> = {
  // A puzzle piece: something the member added.
  plugin: { attrs: LINE, nodes: [["path", { d: "M10 4.5a2 2 0 0 1 4 0V6h3.5A1.5 1.5 0 0 1 19 7.5V11h-1.5a2 2 0 0 0 0 4H19v3.5a1.5 1.5 0 0 1-1.5 1.5H14v-1.5a2 2 0 0 0-4 0V20H6.5A1.5 1.5 0 0 1 5 18.5V15h1.5a2 2 0 0 0 0-4H5V7.5A1.5 1.5 0 0 1 6.5 6H10z" }]] },
  // A plug: a CLI, an MCP server or a reader connected by hand.
  legacy: { attrs: LINE, nodes: [["path", { d: "M9 3v4" }], ["path", { d: "M15 3v4" }], ["path", { d: "M6.5 7h11v3a5.5 5.5 0 0 1-11 0z" }], ["path", { d: "M12 15.5V21" }]] },
  // A branch: a Git account.
  git: { attrs: LINE, nodes: [["circle", { cx: "6.5", cy: "5.5", r: "2" }], ["circle", { cx: "6.5", cy: "18.5", r: "2" }], ["circle", { cx: "17.5", cy: "8", r: "2" }], ["path", { d: "M6.5 7.5v9" }], ["path", { d: "M17.5 10c0 4-5 3.5-9.6 7" }]] },
  // An empty slot: a built-in Pill no longer ships.
  retired: { attrs: LINE, nodes: [["path", { d: "M4 7.5V6.5A2.5 2.5 0 0 1 6.5 4H7.5M16.5 4H17.5A2.5 2.5 0 0 1 20 6.5V7.5M20 16.5V17.5A2.5 2.5 0 0 1 17.5 20H16.5M7.5 20H6.5A2.5 2.5 0 0 1 4 17.5V16.5M11.25 4h1.5M20 11.25v1.5M12.75 20h-1.5M4 12.75v-1.5" }]] },
  blank: { attrs: LINE, nodes: [["rect", { x: "4", y: "4", width: "16", height: "16", rx: "3" }]] },
};

/** One shape, drawn as the element it names: nothing is ever set as HTML. */
function Shape(props: { node: IconNode }): JSX.Element {
  const a = props.node[1];
  switch (props.node[0]) {
    case "path":
      return <path {...a} />;
    case "rect":
      return <rect {...a} />;
    case "circle":
      return <circle {...a} />;
    case "ellipse":
      return <ellipse {...a} />;
    case "line":
      return <line {...a} />;
    case "polyline":
      return <polyline {...a} />;
    case "polygon":
      return <polygon {...a} />;
  }
}

/**
 * The icon a row leads with: a custom plugin's own (`svg`, its kept `icon_svg`, where it reads), else a built-in's own
 * (`id`, its catalog id), else the outline glyph of its `kind`.
 */
export const iconOf = (id: string | undefined, kind?: IconKind, svg?: string): PluginIconDef => parsePluginIcon(svg) ?? (kind ? OWN_ICONS[kind] : (id && INTEGRATION_ICONS[id]) || OWN_ICONS.blank);

/**
 * An icon's shapes as one `<svg>`, each in its own paint (a brand's colour, or the text's for `currentColor`), on its own
 * grid (`viewBox`, 24 when it says none). Never given `.ic`, whose fill and stroke would wipe a brand's colours. Nothing
 * is ever set as HTML. Decoration: what it stands beside says what it is.
 */
export function IconGlyph(props: { def: PluginIconDef; class?: string }): JSX.Element {
  return (
    <svg class={props.class} viewBox={props.def.viewBox ?? "0 0 24 24"} aria-hidden="true" {...props.def.attrs}>
      <For each={props.def.nodes}>{(n) => <Shape node={n} />}</For>
    </svg>
  );
}

/**
 * An integration's icon on a soft tile: a brand's own full-colour mark as it is, a monochrome one in the text's colour
 * (`currentColor`, so it reads in Dark and Light alike); from the build's data (`icons.gen.ts`), a custom plugin's own
 * (`svg`), or the outline glyphs here. 32 in the catalog and the search, 26 in
 * the Connected table, 28 on the phone's rows, 36 on a page's head, 20 (no tile) beside a line of the sign-in sheet. Decoration: the row's name says what it is.
 */
export function IntegrationIcon(props: { id?: string; kind?: IconKind; svg?: string; size?: 20 | 26 | 28 | 32 | 36 }): JSX.Element {
  const def = () => iconOf(props.id, props.kind, props.svg);
  return (
    <span class="um-int-ic" data-kind={props.kind} data-size={String(props.size ?? 32)} aria-hidden="true">
      <IconGlyph def={def()} />
    </span>
  );
}

/** The tool behind an entry, under "What runs": its own name, then its program where that is another word. */
export function ToolSays(props: { entry: Entry }): JSX.Element {
  const t = () => toolSays(props.entry);
  return (
    <Show when={t().name} fallback={<Show when={t().program}>{(p) => <code>{p()}</code>}</Show>}>
      <Show when={t().program} fallback={<>{t().name}</>}>
        <span class="um-int-tool">
          {t().name}
          <code>{t().program}</code>
        </span>
      </Show>
    </Show>
  );
}

/**
 * What sets an entry apart (4.1, B0.6b): its `about`, then the entry it is taken for as the end of a sentence and the
 * way to its page. `own: false` draws the way alone; `onGo` runs first (a sheet closes before the page opens).
 */
export function Apart(props: { entry: Entry; catalog: readonly Entry[]; onGo: (id: string) => void; own?: boolean; class?: string }): JSX.Element {
  const other = () => (props.entry.instead ? entryOf(props.catalog, props.entry.instead.id) : undefined);
  const says = () => (props.own === false ? "" : (props.entry.about ?? ""));
  return (
    <Show when={says() || other()}>
      <p class={props.class ? `um-int-say ${props.class}` : "um-int-say"}>
        {says()}
        <Show when={other()}>
          {(o) => (
            <>
              {says() ? " " : ""}
              {`${props.entry.instead!.says} `}
              <a
                class="um-int-to"
                href={`#/settings/integrations/${encodeURIComponent(o().id)}`}
                data-k="instead"
                onClick={(e) => {
                  e.preventDefault();
                  props.onGo(o().id);
                }}
              >
                {o().name}
              </a>
              .
            </>
          )}
        </Show>
      </p>
    </Show>
  );
}

/** What a level lets it do, a line each, in the manifest's own words (`permissionsFor`). */
export function Scopes(props: { lines: readonly string[]; label?: string }): JSX.Element {
  return (
    <Show when={props.lines.length}>
      <ul class="um-int-scopes" aria-label={props.label}>
        <For each={props.lines}>
          {(l) => (
            <li>
              <Ic i="i-check" class="u-ic" />
              <span>{l}</span>
            </li>
          )}
        </For>
      </ul>
    </Show>
  );
}

/**
 * What a level lets agents do by this way in, in words: the way's own `permissions` alone. Never the scopes its sign-in
 * asks for, nor what its key's page is ticked with (a secret's `permissions`, the setup step's own); none where the
 * manifest has no words, and the caller says the level's own (`CAN`).
 */
export function permissionsFor(way: RawWay | undefined, level: Level): string[] {
  return way?.permissions?.[level] ?? [];
}

/**
 * A catalog row (5.1): its icon, the name with its tier chip after it (when it is not the usual tier), one plain line,
 * and the state word at its end when connected. `by`: the other name a search found it by, said at its end instead.
 */
export function CatRow(props: { entry: Entry; health?: Health; by?: string; onOpen: () => void; detailKey?: string }): JSX.Element {
  const word = () => props.by || props.health?.word || "";
  return (
    <LRow
      class="um-int-row"
      lead={<IntegrationIcon id={props.entry.id} kind={props.entry.tier === "plugin" ? "plugin" : undefined} />}
      name={<RowTitle name={props.entry.name} tier={props.entry.tier} />}
      line={props.entry.line || undefined}
      value={word() || undefined}
      fault={!props.by && !!props.health?.fault}
      onOpen={props.onOpen}
      detailKey={props.detailKey ?? `int:${props.entry.id}`}
    />
  );
}

/**
 * What a failure said in full, folded under a "Details" pill toggle: the tool's output cleaned (`failureCopy`), in a
 * box of its own that scrolls, reachable from the keyboard. Nothing where there is nothing more to say. `whole`: the box
 * is as tall as what it holds (a sheet's, whose body scrolls), so it is no stop of its own for the keyboard.
 */
export function WhyDetails(props: { details?: string; whole?: boolean }): JSX.Element {
  return (
    <Show when={props.details}>
      {(d) => (
        <details class="um-int-why">
          <summary class="um-int-why-t">
            <span>Details</span>
            <Ic i="i-chev" class="ic s um-int-why-i" />
          </summary>
          <pre class="um-int-why-raw" tabindex={props.whole ? undefined : 0} aria-label="What it said">
            {d()}
          </pre>
        </details>
      )}
    </Show>
  );
}

/**
 * A failure, said plainly (`failureCopy`): its one line, and what the tool said under a "Details" disclosure where it
 * said more. A group, not a paragraph, so the disclosure is valid inside it; the line stays the note's own words.
 */
export function FaultNote(props: { text: string; details?: string }): JSX.Element {
  return (
    <div class="u-note fault um-int-fault">
      <Ic i="i-fault" class="u-ic" />
      <div class="um-int-fault-b">
        <span>{props.text}</span>
        <WhyDetails details={props.details} whole />
      </div>
    </div>
  );
}

/** Labelled facts, a row each. */
export function FactRows(props: { facts: readonly Fact[] }): JSX.Element {
  return <For each={props.facts}>{(f) => <LRow name={f.name} line={f.line} value={f.value} />}</For>;
}

/**
 * "Last error"'s Details, as a row of its own under it: what the check's tool said in full (`healthErrorDetails`),
 * folded under a pill toggle. Nothing where the line already says it all.
 */
export function ErrorDetailsRow(props: { details: string }): JSX.Element {
  return (
    <Show when={props.details}>
      <li class="um-int-err-x">
        <WhyDetails details={props.details} />
      </li>
    </Show>
  );
}
