import { capsuleArt, capsuleOf } from "./craft/capsules";
import { createSignal } from "solid-js";
import type { JSX } from "@solidjs/web";
import onDark from "./design/pill-dev-lockup-on-dark.svg?raw";
import onLight from "./design/pill-dev-lockup-on-light.svg?raw";
import { usePicture } from "./pictures";
import { turns } from "./turns";
import { GEMINI_D, ICONS, MUSE_D, PI_D } from "./board/pillPal/icons";
import { clock, dur, fullTime, isoDuration, isoTime, known, spanTitle } from "./times";

/** An icon from the boards' sprite. */
export function Ic(props: { i: string; class?: string }): JSX.Element {
  return (
    <svg class={`${props.class ?? "ic"}${props.i.startsWith("h-") ? " ic-hm" : ""}`} data-turns={turns(props.i)} aria-hidden="true">
      <use href={`#${props.i}`} />
    </svg>
  );
}

/**
 * Words that keep their own order on a right-to-left page (itm_01MADYCBPSW7G1PF692D8NJ60M): a label of Latin letters,
 * numbers and punctuation ("8 s ago", "0 of 8 active", "+14155550100", "Give it a name.") in a `<bdi>`, an isolate
 * whose direction its own first strong letter decides (none, as in a phone number: left to right). Inline, so the line
 * it stands in keeps its page's start edge and alignment; a block's `direction` is never turned. A value that is not
 * plain words (a control, a drawn part) is left as it is.
 */
export function iso(v: JSX.Element): JSX.Element {
  return (typeof v === "string" && v !== "") || typeof v === "number" ? <bdi>{v}</bdi> : v;
}

/** Pi's mark (pi.dev): its three blocks, one colour in steps of tone. */
const PI_MARK: ReadonlyArray<readonly [d: string, opacity: number]> = [
  [PI_D[0], 1],
  [PI_D[1], 0.45],
  [PI_D[2], 0.7],
];

/** The marks the boards' sprite does not carry, drawn in place in the harness's one quiet colour. */
const MARKS: Readonly<Record<string, { viewBox: string; paths: ReadonlyArray<readonly [d: string, opacity: number]> }>> = {
  // Antigravity runs Gemini and wears its mark.
  antigravity: { viewBox: "0 0 24 24", paths: [[GEMINI_D, 1]] },
  muse: { viewBox: "0 0 287.56 191", paths: MUSE_D.map((d) => [d, 1] as const) },
  pi: { viewBox: "165 165 470 470", paths: PI_MARK },
};

/** Which mark a harness wears: a sprite id, one of MARKS, Codex Security's own, or the server for one this client has none for. */
export function markOf(harness: string | null | undefined): string | null {
  const h = (harness ?? "").trim().toLowerCase();
  if (!h) return null;
  const bare = h.split("@")[0]!.replace(/[^a-z0-9]/g, "");
  if (h.includes("claude")) return "pg-claude";
  // Codex Security wears its own mark, never Codex's: asked before the `codex` it contains.
  if (/codex[\s_-]?security/.test(h) || bare === "codexsecurity") return "codex-security";
  if (h.includes("codex")) return "pg-codex";
  if (h.includes("opencode")) return "pg-opencode";
  if (h.includes("antigravity") || bare === "agy") return "antigravity";
  if (h.includes("muse")) return "muse";
  if (bare === "pi") return "pi";
  return "i-server";
}

/** Each Codex Security mark's own gradient id: two on one page never share one (nor lose it when the first goes). */
let shieldSeq = 0;

/**
 * What Codex Security's mark draws, read from Pill Pal's (`ICONS["codex-security"]`) so the two can't drift: its
 * frame, the teal shield's gradient, OpenAI's knot, and a gradient id of its own for this drawing.
 */
export function codexSecurityMark() {
  const icon = ICONS["codex-security"];
  const shield = icon.layers[0]!;
  const knot = icon.layers[1]!;
  return {
    id: `pg-cs-${++shieldSeq}`,
    viewBox: icon.viewBox.join(" "),
    shield: { d: shield.d, grad: shield.grad! },
    // The knot is white in either theme: one fill, never a { dark, light } pair.
    knot: { d: knot.d, fill: knot.fill as string, rule: knot.rule },
  };
}

/**
 * Codex Security's mark, the owner's Variant A (solid teal): OpenAI's knot in white on a teal shield, the same in
 * either theme, as Pill Pal wears it.
 */
function CodexSecurityMark(): JSX.Element {
  const m = codexSecurityMark();
  const g = m.shield.grad;
  return (
    <svg class="pg" viewBox={m.viewBox} aria-hidden="true">
      <defs>
        <linearGradient id={m.id} gradientUnits="userSpaceOnUse" x1={g.x1} y1={g.y1} x2={g.x2} y2={g.y2}>
          {g.stops.map(([offset, color]) => (
            <stop offset={offset} stop-color={color} />
          ))}
        </linearGradient>
      </defs>
      <path d={m.shield.d} fill={`url(#${m.id})`} />
      <path d={m.knot.d} fill={m.knot.fill} fill-rule={m.knot.rule} />
    </svg>
  );
}

/** The logo of the harness a turn runs in (none when unset): its own picture (`icon`, where the hub keeps it) when it has one, else its mark. */
export function Pg(props: { harness?: string | null; icon?: string | null }): JSX.Element {
  const id = () => markOf(props.harness);
  const drawn = () => MARKS[id() ?? ""];
  const picture = usePicture(() => (props.harness && props.icon) || null);
  return (
    <>
      {picture() ? (
        <img class="pg pgi" src={picture()!} alt="" />
      ) : id() === "codex-security" ? (
        <CodexSecurityMark />
      ) : drawn() ? (
        <svg class="pg" viewBox={drawn()!.viewBox} aria-hidden="true">
          {drawn()!.paths.map(([d, opacity]) => (
            <path d={d} fill="currentColor" opacity={opacity < 1 ? opacity : undefined} />
          ))}
        </svg>
      ) : id() ? (
        <Ic i={id()!} class={id() === "i-server" ? "ic pg" : "pg"} />
      ) : null}
    </>
  );
}

/**
 * How this client draws each of the record's glyphs (`pill_proto::GLYPHS`,
 * which the settings list carries as the enum of `project.set_icon`): the
 * name a person reads, and the drawing from board 9a's icon picker.
 */
export const GLYPH_DRAWINGS: Readonly<Record<string, readonly [label: string, sprite: string]>> = {
  anchor: ["Anchor", "i-harbor"],
  arrows: ["Arrows", "i-swap"],
  shield: ["Shield", "i-shield"],
  house: ["House", "i-home"],
  folder: ["Folder", "i-folder"],
  server: ["Server", "i-server"],
  laptop: ["Laptop", "i-laptop"],
  page: ["Page", "i-doc"],
  gear: ["Gear", "i-gear"],
  star: ["Star", "i-star"],
  heart: ["Heart", "i-heart"],
  bolt: ["Bolt", "i-bolt"],
  flag: ["Flag", "i-flag"],
  book: ["Book", "i-book"],
  box: ["Box", "i-box"],
  chart: ["Chart", "i-chart"],
  code: ["Code", "i-code"],
  bag: ["Bag", "i-bag"],
  leaf: ["Leaf", "i-leaf"],
  mountain: ["Mountain", "i-peak"],
  briefcase: ["Briefcase", "i-case"],
  calendar: ["Calendar", "i-cal"],
};
/** A glyph's drawing, or none for a name this client cannot draw. */
export const glyphSprite = (name: string | null | undefined): string | null => (name && GLYPH_DRAWINGS[name]?.[1]) || null;

/**
 * A project's icon: its picture, which the hub keeps and sends when asked,
 * else its capsule or a built-in glyph, else the first letter of its name (also while the
 * picture is on its way).
 */
export function ProjectIcon(props: { name: string; icon?: unknown; class?: string }): JSX.Element {
  const icon = () => (props.icon ?? null) as { kind?: string; glyph?: string; at?: string } | null;
  const picture = usePicture(() => (icon()?.kind === "picture" ? icon()!.at || null : null));
  const sprite = () => (icon()?.kind === "glyph" ? glyphSprite(icon()!.glyph) : null);
  const capsule = () => capsuleOf(icon());
  const extra = () => (props.class ? ` ${props.class}` : "");
  return (
    <>
      {picture() ? (
        // Never the drag itself: a project dragged by its picture drags the project (a reference, a place along the rail),
        // never the picture as a file. The string, not `{false}`: Solid 2 drops a false attribute, which leaves an
        // image draggable by default.
        <img class={`pic${extra()}`} src={picture()!} alt="" draggable="false" />
      ) : capsule() ? (
        <span class={`pic cap${extra()}`} style={capsuleArt(capsule()!)} aria-hidden="true" />
      ) : sprite() ? (
        <Ic i={sprite()!} class={props.class ? `ic ${props.class}` : undefined} />
      ) : (
        <span class={`pic ltr${extra()}`} aria-hidden="true">
          {(props.name.trim()[0] ?? "?").toUpperCase()}
        </span>
      )}
    </>
  );
}

/** The lockup (Glossy Buddy + wordmark), pasted from the brand folder: one drawing for Dark mode, one for Light.
 * Both sit in the DOM at once, so their gradient ids differ (lkd* / lkl*), as the brand files ship them. */
export const LOCKUP = onDark + onLight;

/** How long ago, as the boards write it: `9 min`, `3 h`, `2 d`. */
export function ago(at: number | null | undefined, now = Date.now()): string {
  if (!at) return "";
  const s = Math.max(0, (now - at) / 1000);
  if (s < 60) return "now";
  if (s < 3600) return `${Math.floor(s / 60)} min`;
  if (s < 86_400) return `${Math.floor(s / 3600)} h`;
  return `${Math.floor(s / 86_400)} d`;
}

/** What the workspace's assistant is called until it is named. */
export const ASSISTANT_NAME = "Pill-E";

export function str(v: unknown): string {
  return typeof v === "string" ? v : v === null || v === undefined ? "" : String(v);
}

export { clock, dur, fullTime, isoDuration, isoTime, spanTitle };

/**
 * The time, moved on every 20 s: enough for anything said in minutes. Not while the page is hidden (nothing
 * reads it then): the timer stops, and the time is moved on at once when the page shows again.
 */
const TICK_MS = 20_000;
const [tick, setTick] = createSignal(Date.now());
if (typeof window !== "undefined" && typeof document !== "undefined") {
  let timer: ReturnType<typeof setInterval> | undefined;
  const follow = () => {
    if (document.visibilityState === "hidden") {
      clearInterval(timer);
      timer = undefined;
    } else if (timer === undefined) {
      setTick(Date.now());
      timer = setInterval(() => setTick(Date.now()), TICK_MS);
    }
  };
  document.addEventListener("visibilitychange", follow);
  follow();
}
export const now = tick;

/** A moment, quiet: its short local time, with the full date and time on hover. Nothing when it is not known. */
export function Stamp(props: { at: number | null | undefined; class?: string; hidden?: boolean }): JSX.Element {
  return (
    <>
      {known(props.at) ? (
        <time class={`ts num${props.class ? ` ${props.class}` : ""}`} datetime={isoTime(props.at)} title={fullTime(props.at)} aria-hidden={props.hidden ? "true" : undefined}>
          <bdi>{clock(props.at, now())}</bdi>
        </time>
      ) : null}
    </>
  );
}

/**
 * A run of time, quiet: when it started, then how long it took (from a second), with start, finish and duration on
 * hover. Nothing when its start is not known.
 */
export function Span(props: { from: number | null | undefined; to: number | null | undefined; running?: boolean; class?: string; hidden?: boolean }): JSX.Element {
  const took = () => (!props.running && known(props.from) && known(props.to) ? dur(props.to - props.from) : "");
  return (
    <>
      {known(props.from) ? (
        <time
          class={`ts num${props.class ? ` ${props.class}` : ""}`}
          datetime={isoTime(props.from)}
          title={spanTitle(props.from, props.to, props.running, now())}
          aria-hidden={props.hidden ? "true" : undefined}
        >
          <span>
            <bdi>{clock(props.from, now())}</bdi>
          </span>
          {took() ? (
            <span class="tsd">
              <bdi>{took()}</bdi>
            </span>
          ) : null}
        </time>
      ) : null}
    </>
  );
}

/** How long something has run, in whole minutes (at least one), then hours and minutes. */
export function ran(ms: number): string {
  const m = Math.max(1, Math.floor(ms / 60_000));
  if (m < 60) return `${m} min`;
  return m % 60 ? `${Math.floor(m / 60)} h ${m % 60} min` : `${m / 60} h`;
}

/** A role's name as a person reads it: the record keeps built-in names lowercase (`hive`). */
export function cap(name: string): string {
  return name ? name.charAt(0).toUpperCase() + name.slice(1) : name;
}

const HARNESS_NAMES: Record<string, string> = { claudecode: "Claude Code", claude: "Claude Code", codex: "Codex", codexsecurity: "Codex Security", opencode: "OpenCode", antigravity: "Antigravity", acpgemini: "Gemini CLI", geminicli: "Gemini CLI", gemini: "Gemini", pi: "Pi", muse: "Muse Code", musecode: "Muse Code" };

/** A harness's name as a person reads it (`claude-code` is Claude Code); one this client does not know, as it is named. */
export function harnessName(name: string | null | undefined): string {
  const n = str(name);
  return HARNESS_NAMES[n.toLowerCase().replace(/[^a-z0-9]/g, "")] ?? n;
}
