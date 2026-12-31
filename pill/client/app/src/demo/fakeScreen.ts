// A cloud sandbox's screen by VNC with no sandbox and no hub: an RFB server in the page, in the shape of the WebSocket the
// app opens, so the app's real client (noVNC, the keys, the fingers) draws it and drives it in a test and a screenshot. It
// speaks RFB 3.8 with no password and raw rectangles alone, sends what changed since the last ask, and keeps what it was
// told: a key, a press, a paste. Only a test harness loads it (`sessionFixtures.ts`).

import type { VncSocket } from "../thread/vnc/line";
import { paintScreen } from "./desktopPaint";
import type { Scene, ScreenOs } from "./desktopPaint";

export interface FakeScreen {
  os: ScreenOs;
  width: number;
  height: number;
  /** Told each opening (`open`) and each time the app closes it (`close`), and each thing a person did there: `["key", { keysym, down }]`, `["pointer", { x, y, buttons }]`, `["paste", { text }]`. */
  heard: (what: string, said: Record<string, unknown>) => void;
  /**
   * `never`: it opens and says nothing. `drops`: the line is lost a moment after it draws, and never opens again. `full`:
   * the provider has no room for another viewer (4429). `unfit`: a line the viewer cannot take.
   */
  fails?: "never" | "drops" | "full" | "unfit";
  /** Its app is a dark one. */
  dark?: boolean;
}

/** Every line that is open now, and until when a new one waits. */
const lines = new Set<() => void>();
let away = 0;
/** Loses every line there is, as a network does; none opens again for `ms`. */
export function loseLines(ms: number): void {
  away = Date.now() + ms;
  for (const lose of [...lines]) lose();
}

/** How often the agent's work moves on. */
const STEP_MS = 1_600;
/** How long after it draws a line that drops is lost. */
const DROPS_MS = 500;

/** How each call opens it, as `SessionFixture.screens` holds one. */
export function fakeScreen(o: FakeScreen): () => VncSocket {
  let opened = 0;
  const scene: Scene = { step: 11, typed: "", pointer: null, dark: o.dark };
  return () => {
    const again = opened++ > 0;
    o.heard("open", {});
    const canvas = document.createElement("canvas");
    canvas.width = o.width;
    canvas.height = o.height;
    const c = canvas.getContext("2d", { willReadFrequently: true })!;
    let before: Uint32Array | null = null;
    let wants = false;
    let stage: "version" | "security" | "init" | "on" = "version";
    let held = new Uint8Array(0);
    let step: ReturnType<typeof setInterval> | undefined;
    const socket: VncSocket = {
      binaryType: "arraybuffer",
      readyState: 0,
      onopen: null,
      onmessage: null,
      onclose: null,
      onerror: null,
      send: (data) => take(new Uint8Array(ArrayBuffer.isView(data) ? data.buffer.slice(data.byteOffset, data.byteOffset + data.byteLength) : (data as ArrayBuffer))),
      close: () => {
        if (socket.readyState !== 3) o.heard("close", {});
        end(1000);
      },
    };
    const lose = () => end(1006);
    lines.add(lose);
    if (o.fails === "unfit")
      Object.defineProperty(socket, "binaryType", {
        set() {
          throw new Error("this line carries words alone");
        },
      });
    const state = (n: 0 | 1 | 2 | 3) => void ((socket as { readyState: number }).readyState = n);
    const say = (bytes: Uint8Array | number[]) => {
      const data = Uint8Array.from(bytes).buffer;
      setTimeout(() => socket.readyState === 1 && socket.onmessage?.call(socket as never, new MessageEvent("message", { data })), 0);
    };
    function end(code: number): void {
      if (socket.readyState === 3) return;
      state(3);
      lines.delete(lose);
      clearInterval(step);
      setTimeout(() => socket.onclose?.call(socket as never, new CloseEvent("close", { code })), 0);
    }
    /** What changed since the last picture, as one raw rectangle; nothing while nothing did. */
    const draw = () => {
      if (!wants) return;
      paintScreen(c, o.os, o.width, o.height, scene);
      const now = new Uint32Array(c.getImageData(0, 0, o.width, o.height).data.buffer);
      let [x0, y0, x1, y1] = [o.width, o.height, -1, -1];
      for (let i = 0; i < now.length; i++) {
        if (before && before[i] === now[i]) continue;
        const [x, y] = [i % o.width, Math.floor(i / o.width)];
        if (x < x0) x0 = x;
        if (x > x1) x1 = x;
        if (y < y0) y0 = y;
        if (y > y1) y1 = y;
      }
      if (x1 < 0) return;
      const first = !before;
      before = now;
      wants = false;
      const [w, h] = [x1 - x0 + 1, y1 - y0 + 1];
      const out = new Uint8Array(16 + w * h * 4);
      const v = new DataView(out.buffer);
      v.setUint16(2, 1);
      [x0, y0, w, h].forEach((n, i) => v.setUint16(4 + i * 2, n));
      const all = new Uint8Array(now.buffer);
      for (let y = 0; y < h; y++) out.set(all.subarray(((y0 + y) * o.width + x0) * 4, ((y0 + y) * o.width + x0 + w) * 4), 16 + y * w * 4);
      say(out);
      if (first && o.fails === "drops") setTimeout(() => end(1006), DROPS_MS);
    };
    /** Reads what the client said, message by message; what is short waits for the rest. */
    function take(bytes: Uint8Array): void {
      const all = new Uint8Array(held.length + bytes.length);
      all.set(held);
      all.set(bytes, held.length);
      held = all;
      for (let used = one(); used > 0; used = one()) held = held.slice(used);
    }
    function one(): number {
      const v = new DataView(held.buffer, held.byteOffset, held.byteLength);
      const has = (n: number) => held.length >= n;
      if (stage === "version") return has(12) ? ((stage = "security"), say([1, 1]), 12) : 0;
      if (stage === "security") return has(1) ? ((stage = "init"), say([0, 0, 0, 0]), 1) : 0;
      if (stage === "init") {
        if (!has(1)) return 0;
        stage = "on";
        const name = new TextEncoder().encode("Pill demo");
        const init = new Uint8Array(24 + name.length);
        const w = new DataView(init.buffer);
        w.setUint16(0, o.width);
        w.setUint16(2, o.height);
        init.set([32, 24, 0, 1, 0, 255, 0, 255, 0, 255, 0, 8, 16], 4);
        w.setUint32(20, name.length);
        init.set(name, 24);
        say(init);
        return 1;
      }
      if (!has(1)) return 0;
      switch (held[0]) {
        case 0:
          return has(20) ? 20 : 0;
        case 2:
          return has(4) && has(4 + v.getUint16(2) * 4) ? 4 + v.getUint16(2) * 4 : 0;
        case 3:
          if (!has(10)) return 0;
          wants = true;
          if (!held[1]) before = null;
          setTimeout(draw, 0);
          return 10;
        case 4: {
          if (!has(8)) return 0;
          const [down, keysym] = [held[1] === 1, v.getUint32(4)];
          o.heard("key", { keysym, down });
          if (down && keysym === 0xff08) scene.typed = scene.typed.slice(0, -1);
          else if (down && keysym >= 0x20 && keysym <= 0xff) scene.typed = (scene.typed + String.fromCharCode(keysym)).slice(-28);
          draw();
          return 8;
        }
        case 5: {
          if (!has(6)) return 0;
          const [buttons, x, y] = [held[1]!, v.getUint16(2), v.getUint16(4)];
          o.heard("pointer", { x, y, buttons });
          scene.pointer = { x, y, down: buttons > 0 };
          draw();
          return 6;
        }
        case 6: {
          if (!has(8) || !has(8 + Math.abs(v.getInt32(4)))) return 0;
          const n = Math.abs(v.getInt32(4));
          o.heard("paste", { text: String.fromCharCode(...held.slice(8, 8 + n)) });
          return 8 + n;
        }
        default:
          // Nothing else is offered, so nothing else is said.
          o.heard("unknown", { type: held[0] });
          return held.length;
      }
    }
    if (o.fails === "never" || (o.fails === "drops" && again)) return socket;
    setTimeout(() => {
      if (socket.readyState !== 0) return;
      state(1);
      socket.onopen?.call(socket as never, new Event("open"));
      if (o.fails === "full") return end(4429);
      say(new TextEncoder().encode("RFB 003.008\n"));
      step = setInterval(() => {
        // A person's pointer stays where they left it: the agent's moves only while it drives.
        if (!scene.pointer) scene.step++;
        draw();
      }, STEP_MS);
    }, Math.max(60, away - Date.now()));
    return socket;
  };
}
