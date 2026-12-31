// What runs in the frame a file is drawn in (`offstage.ts`): it reads an SVG file or a web page, leaves nothing in it that
// could run or ask (`still.ts`), has the browser draw it as a picture, and hands points back. All of that is here, the
// reading too: whatever a file makes slow is slow in this frame, on a thread of its own, and ends with it.
//
// Built by itself (`?worker&url`) and put in the frame's page as text, so it is one file that imports nothing. It holds
// nothing of the app: an opaque origin, no storage, no address to ask for anything, one port to the app.

import { svgUrl } from "../../md/imageRef";
import { drawingStill, siteStill, sizedTo } from "./still";
import type { Asked, Told } from "./offstage";

/** What it answers with, so that the app knows it: given to it by the page it is put in (`offstage.ts`, `pageOf`). */
declare const offstageToken: string;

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
  return { drawn: !!drawing, title, blurb };
}

async function paint({ across, down, x, y, w, h }: Extract<Asked, { t: "paint" }>): Promise<ImageBitmap> {
  if (!drawing) throw new Error("Nothing to draw");
  const img = await drawing();
  const c = new OffscreenCanvas(across, down);
  // Drawn by this frame's own thread, never on the graphics card: that is one for all the browser, goes on with what it
  // was given when the frame has gone, and holds up the app meanwhile.
  const ctx = c.getContext("2d", { willReadFrequently: true });
  if (!ctx) throw new Error("No canvas");
  ctx.imageSmoothingQuality = "high";
  ctx.drawImage(img, x, y, w, h);
  return c.transferToImageBitmap();
}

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
      const points = await paint(data);
      tell({ n, t: "painted", points }, [points]);
    }
  } catch {
    tell({ n, t: "failed" });
  }
};
parent.postMessage({ type: "pill-offstage", token: offstageToken }, "*", [port2]);
