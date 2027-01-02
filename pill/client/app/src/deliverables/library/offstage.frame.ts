// What runs in the frame a file is drawn in (`offstage.ts`): it reads an SVG file or a web page, leaves nothing in it that
// could run or ask (`still.ts`), has the browser draw it as a picture, and hands points back. All of that is here, the
// reading too: whatever a file makes slow is slow in this frame, on a thread of its own, and ends with it.
//
// Built by itself (`?worker&url`) and put in the frame's page as text, so it is one file that imports nothing. It holds
// nothing of the app: an opaque origin, no storage, no address to ask for anything, one port to the app.
//
// The app's shell puts the same file in a page of its own, in a web view that is never shown (`nativeStage.ts`): at the top
// of it, with no app to send a port to. There the shell's page gives it the two ways it has (`offstageNative`), and what it
// says goes as text, its points as a PNG.

import { svgUrl } from "../../md/imageRef";
import { wellFormed } from "./bounds";
import { drawingStill, siteStill, sizedTo } from "./still";
import type { Asked, Told } from "./offstage";

/** What it answers with, so that the app knows it: given to it by the page it is put in (`offstage.ts`, `pageOf`). */
declare const offstageToken: string;
/** In the shell's page alone (`page` in `pill/desktop/src/offstage.rs`, and in a phone's `Offstage.swift` and `OffstageDesk.kt`), and nowhere on its `window`: what is said there, and what is asked. */
declare const offstageNative: { say(said: string): void; hear(on: (asked: Asked) => void): void } | undefined;

/** What is open: drawn once it is first painted, so that what a page calls itself is said however long that takes. */
let drawing: (() => Promise<HTMLImageElement>) | null = null;

/** Not `decode()`, which waits for a frame of a page that is never on the screen: a drawing is whole once it has loaded. */
const pictureOf = (svg: string): Promise<HTMLImageElement> =>
  new Promise((ok, no) => {
    const i = new Image();
    i.onload = () => ok(i);
    i.onerror = () => no(new Error("Not a drawing"));
    i.src = svgUrl(new TextEncoder().encode(svg));
  });

function open({ as, text, side }: Extract<Asked, { t: "open" }>): { drawn: boolean; title: string; blurb: string } {
  let svg: string | null;
  let [title, blurb] = ["", ""];
  if (as === "site") ({ svg, title, blurb } = siteStill(text, "apart"));
  else {
    const got = drawingStill(text, "apart");
    // With a picture left out of it a drawing is not that file; a slide is still that slide.
    svg = got && !(got.short && as === "drawing") ? sizedTo(got.svg, side) : null;
  }
  let made: Promise<HTMLImageElement> | undefined;
  drawing = svg === null ? null : () => (made ??= pictureOf(svg));
  return { drawn: !!drawing, title: wellFormed(title), blurb: wellFormed(blurb) };
}

type Points = CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D;

/** On a canvas that is drawn by this frame's own thread (`willReadFrequently`), never on the graphics card: that is one for all the browser, goes on with what it was given when the frame has gone, and holds up the app meanwhile. */
async function paint(ctx: Points | null, { x, y, w, h }: Extract<Asked, { t: "paint" }>): Promise<void> {
  if (!drawing) throw new Error("Nothing to draw");
  const img = await drawing();
  if (!ctx) throw new Error("No canvas");
  ctx.imageSmoothingQuality = "high";
  ctx.drawImage(img, x, y, w, h);
}

/** Painted, to hand over as it is. */
async function bitmap(asked: Extract<Asked, { t: "paint" }>): Promise<ImageBitmap> {
  const c = new OffscreenCanvas(asked.across, asked.down);
  const ctx = c.getContext("2d", { willReadFrequently: true });
  await paint(ctx, asked);
  return c.transferToImageBitmap();
}

/** Painted, as a PNG in base64. On a canvas of the page's own: not every WebKit has the other kind. */
async function png(asked: Extract<Asked, { t: "paint" }>): Promise<string> {
  const c = document.createElement("canvas");
  c.width = asked.across;
  c.height = asked.down;
  const ctx = c.getContext("2d", { willReadFrequently: true });
  try {
    await paint(ctx, asked);
    const [head, body] = c.toDataURL("image/png").split(",", 2);
    if (head !== "data:image/png;base64" || !body) throw new Error("No PNG");
    return body;
  } finally {
    // Its points are let go at once, drawn or not, and not when the next is made.
    c.width = c.height = 0;
  }
}

const shell = typeof offstageNative === "undefined" || window.parent !== window ? null : offstageNative;
if (shell) {
  const say = (said: { n: number; t: string } & Record<string, unknown>) => shell.say(JSON.stringify({ type: "pill-offstage-native", token: offstageToken, ...said }));
  shell.hear(async (asked) => {
    const { n } = asked;
    try {
      if (asked.t === "open") say({ n, t: "opened", ...open(asked) });
      else if (asked.t === "paint") say({ n, t: "painted", png: await png(asked) });
      else say({ n, t: "failed" });
    } catch {
      say({ n, t: "failed" });
    }
  });
  say({ n: 0, t: "ready" });
} else {
  const { port1: port, port2 } = new MessageChannel();
  const tell = (said: Told, take: Transferable[] = []) => port.postMessage(said, take);
  port.onmessage = async ({ data }: MessageEvent<Asked>) => {
    const { n } = data;
    try {
      if (data.t === "spin") {
        const from = Date.now();
        while (Date.now() - from < data.ms);
        tell({ n, t: "spun", from, to: Date.now() });
      } else if (data.t === "open") tell({ n, t: "opened", ...open(data) });
      else {
        const points = await bitmap(data);
        tell({ n, t: "painted", points }, [points]);
      }
    } catch {
      tell({ n, t: "failed" });
    }
  };
  parent.postMessage({ type: "pill-offstage", token: offstageToken }, "*", [port2]);
}
