// A cloud sandbox's screen as the stand-ins draw it: a made-up Windows, macOS, Linux or Android one, with no one's logo or
// wallpaper. Its pictures (`sessionFixtures.ts`) and its stream (`fakeScreen.ts`) are drawn here alike, so the one lies
// over the other as a real one's do. Only a test harness loads it.

export type ScreenOs = "windows" | "macos" | "linux" | "android";

/** What stands on the screen: the step the agent is at, what was typed there, and the pointer. */
export interface Scene {
  step: number;
  typed: string;
  pointer: { x: number; y: number; down: boolean } | null;
  /** The phone's app is a dark one. */
  dark?: boolean;
}

const SANS = "system-ui, -apple-system, sans-serif";
const box = (c: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, r: number | number[], fill: string) => {
  c.fillStyle = fill;
  c.beginPath();
  c.roundRect(x, y, w, h, r);
  c.fill();
};
const text = (c: CanvasRenderingContext2D, words: string, x: number, y: number, font: string, fill: string) => {
  c.font = font;
  c.fillStyle = fill;
  c.fillText(words, x, y);
};

const ROWS: ReadonlyArray<readonly [string, string, string]> = [
  ["Invoice 1042", "Northwind", "$1,280.00"],
  ["Invoice 1043", "Contoso", "$640.00"],
  ["Invoice 1044", "Fabrikam", "$2,115.50"],
  ["Invoice 1045", "Tailspin", "$96.00"],
  ["Invoice 1046", "Litware", "$3,400.00"],
  ["Invoice 1047", "Adatum", "$275.25"],
];

/** The app's window every desktop shows: a ledger with a search field, the step's row lit. */
function ledger(c: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, top: number, s: Scene, accent: string): void {
  box(c, x, y + top, w, h - top, [0, 0, 10, 10], "#ffffff");
  box(c, x, y + top, 200, h - top, [0, 0, 0, 10], "#f3f4f7");
  ["Invoices", "Customers", "Reports", "Settings"].forEach((word, i) => {
    if (i === 0) box(c, x + 12, y + top + 16, 176, 36, 8, "#e2e6ef");
    text(c, word, x + 28, y + top + 40 + i * 44, `${i === 0 ? 600 : 500} 16px ${SANS}`, i === 0 ? "#15181f" : "#5a6272");
  });
  text(c, "Invoices", x + 228, y + top + 48, `700 28px ${SANS}`, "#15181f");
  box(c, x + 228, y + top + 68, w - 256, 42, 21, "#eef0f4");
  text(c, s.typed || "Search", x + 248, y + top + 95, `400 17px ${SANS}`, s.typed ? "#15181f" : "#7a8294");
  if (s.typed) {
    c.font = `400 17px ${SANS}`;
    box(c, x + 250 + c.measureText(s.typed).width, y + top + 79, 2, 20, 0, accent);
  }
  const each = 54;
  ROWS.forEach((r, i) => {
    const at = y + top + 126 + i * each;
    if (at + each > y + h - 8) return;
    if (i === s.step % ROWS.length) box(c, x + 220, at, w - 240, each - 6, 10, "#e3ebff");
    text(c, r[0], x + 240, at + 30, `600 16px ${SANS}`, "#15181f");
    text(c, r[1], x + 240 + (w - 260) * 0.4, at + 30, `400 16px ${SANS}`, "#5a6272");
    c.textAlign = "right";
    text(c, r[2], x + w - 36, at + 30, `500 16px ${SANS}`, "#15181f");
    c.textAlign = "left";
  });
}

function pointer(c: CanvasRenderingContext2D, x: number, y: number, down: boolean): void {
  if (down) {
    c.strokeStyle = "#3b6cf6";
    c.lineWidth = 3;
    c.beginPath();
    c.arc(x, y, 18, 0, Math.PI * 2);
    c.stroke();
  }
  c.fillStyle = "#ffffff";
  c.strokeStyle = "#15181f";
  c.lineWidth = 1.5;
  c.beginPath();
  c.moveTo(x, y);
  c.lineTo(x, y + 21);
  c.lineTo(x + 5.5, y + 16);
  c.lineTo(x + 9.5, y + 24);
  c.lineTo(x + 13, y + 22.5);
  c.lineTo(x + 9.2, y + 14.8);
  c.lineTo(x + 16, y + 14.5);
  c.closePath();
  c.fill();
  c.stroke();
}

function phone(c: CanvasRenderingContext2D, w: number, h: number, s: Scene): void {
  const u = w / 720;
  const [ground, ink, quiet, field, card, lit, bar, tab, on] = s.dark
    ? ["#121411", "#eceee9", "#a3aba0", "#232822", "#1b1f1a", "#264a2c", "#1a1d19", "#2a2f29", "#35663d"]
    : ["#f4f6f3", "#1a1c19", "#5d655a", "#e3e8e0", "#ffffff", "#cfe8d2", "#e9ede6", "#dbe1d8", "#b9dcbe"];
  c.fillStyle = ground!;
  c.fillRect(0, 0, w, h);
  text(c, "9:41", 40 * u, 52 * u, `600 ${28 * u}px ${SANS}`, ink!);
  text(c, "Orders", 40 * u, 170 * u, `700 ${56 * u}px ${SANS}`, ink!);
  box(c, 40 * u, 210 * u, w - 80 * u, 88 * u, 44 * u, field!);
  text(c, s.typed || "Search orders", 80 * u, 265 * u, `400 ${30 * u}px ${SANS}`, s.typed ? ink! : quiet!);
  for (let k = 0; k < 5; k++) {
    const y = (330 + k * 168) * u;
    if (y > h - 300 * u) break;
    box(c, 40 * u, y, w - 80 * u, 148 * u, 32 * u, k === s.step % 5 ? lit! : card!);
    box(c, 68 * u, y + 28 * u, 92 * u, 92 * u, 24 * u, s.dark ? (k % 2 ? "#2c3550" : "#2a3a2d") : k % 2 ? "#dfe6f5" : "#e6efe6");
    text(c, `Order ${2041 + k}`, 188 * u, y + 66 * u, `600 ${32 * u}px ${SANS}`, ink!);
    text(c, ["Packed", "On its way", "Delivered", "Packed", "New"][k]!, 188 * u, y + 108 * u, `400 ${27 * u}px ${SANS}`, quiet!);
  }
  box(c, 0, h - 150 * u, w, 150 * u, 0, bar!);
  for (let k = 0; k < 3; k++) box(c, w * ((k + 0.5) / 3) - 48 * u, h - 122 * u, 96 * u, 52 * u, 26 * u, k === 0 ? on! : tab!);
  box(c, w / 2 - 100 * u, h - 26 * u, 200 * u, 8 * u, 4 * u, ink!);
  if (s.pointer?.down) {
    c.fillStyle = "rgba(31,157,107,.35)";
    c.beginPath();
    c.arc(s.pointer.x, s.pointer.y, 36 * u, 0, Math.PI * 2);
    c.fill();
  }
}

/** Draws a whole screen. */
export function paintScreen(c: CanvasRenderingContext2D, os: ScreenOs, w: number, h: number, s: Scene): void {
  c.textBaseline = "alphabetic";
  if (os === "android") return phone(c, w, h, s);
  const ground = c.createLinearGradient(0, 0, w, h);
  const [from, to] = os === "windows" ? ["#1f4e8c", "#6fa8dc"] : os === "macos" ? ["#40356f", "#c98a9b"] : ["#2b3440", "#4f6272"];
  ground.addColorStop(0, from!);
  ground.addColorStop(1, to!);
  c.fillStyle = ground;
  c.fillRect(0, 0, w, h);
  const [x, y, ww, hh] = [Math.round(w * 0.1), Math.round(h * 0.09), Math.round(w * 0.8), Math.round(h * 0.76)] as const;
  c.fillStyle = "rgba(0,0,0,.18)";
  c.fillRect(x + 6, y + 10, ww, hh);
  if (os === "windows") {
    box(c, x, y, ww, 36, [10, 10, 0, 0], "#e8ecf3");
    text(c, "Ledger", x + 18, y + 24, `500 15px ${SANS}`, "#15181f");
    c.strokeStyle = "#15181f";
    c.lineWidth = 1.3;
    c.strokeRect(x + ww - 74.5, y + 13.5, 10, 10);
    c.beginPath();
    c.moveTo(x + ww - 120, y + 18.5);
    c.lineTo(x + ww - 109, y + 18.5);
    c.moveTo(x + ww - 30, y + 13);
    c.lineTo(x + ww - 19, y + 24);
    c.moveTo(x + ww - 19, y + 13);
    c.lineTo(x + ww - 30, y + 24);
    c.stroke();
    ledger(c, x, y, ww, hh, 36, s, "#2563c9");
    c.fillStyle = "#e4eaf4";
    c.fillRect(0, h - 48, w, 48);
    for (let i = 0; i < 6; i++) box(c, w / 2 - 132 + i * 46, h - 38, 28, 28, 6, ["#2563c9", "#f0b429", "#3a9d6e", "#8a94a6", "#c2574a", "#5a6272"][i]!);
    text(c, "10:24", w - 66, h - 19, `500 14px ${SANS}`, "#15181f");
  } else if (os === "macos") {
    c.fillStyle = "rgba(255,255,255,.78)";
    c.fillRect(0, 0, w, 28);
    ["Ledger", "File", "Edit", "View", "Window"].forEach((word, i) => text(c, word, 24 + i * 66, 19, `${i ? 500 : 700} 14px ${SANS}`, "#15181f"));
    text(c, "Tue 10:24", w - 84, 19, `500 14px ${SANS}`, "#15181f");
    box(c, x, y, ww, 40, [10, 10, 0, 0], "#ececef");
    ["#c2574a", "#d9a441", "#4f9d5f"].forEach((fill, i) => box(c, x + 16 + i * 22, y + 13, 13, 13, 7, fill));
    ledger(c, x, y, ww, hh, 40, s, "#5b52c7");
    box(c, w / 2 - 210, h - 72, 420, 60, 18, "rgba(255,255,255,.55)");
    for (let i = 0; i < 8; i++) box(c, w / 2 - 196 + i * 50, h - 63, 42, 42, 10, ["#5b52c7", "#4a90c2", "#4f9d5f", "#d9a441", "#c2574a", "#8a94a6", "#3f7f86", "#a35f9b"][i]!);
  } else {
    c.fillStyle = "#1b2129";
    c.fillRect(0, 0, w, 30);
    text(c, "Activities", 18, 20, `600 14px ${SANS}`, "#eef1f5");
    text(c, "10:24", w / 2 - 18, 20, `600 14px ${SANS}`, "#eef1f5");
    box(c, x, y, ww, 40, [10, 10, 0, 0], "#2f3843");
    text(c, "Ledger", x + ww / 2 - 26, y + 26, `600 15px ${SANS}`, "#eef1f5");
    box(c, x + ww - 34, y + 10, 20, 20, 10, "#4a5563");
    ledger(c, x, y, ww, hh, 40, s, "#c26a2d");
    for (let i = 0; i < 5; i++) box(c, 16, 64 + i * 58, 42, 42, 10, ["#c26a2d", "#4a90c2", "#4f9d5f", "#8a94a6", "#a35f9b"][i]!);
  }
  const p = s.pointer ?? { x: x + ww * 0.5 + (s.step % 3) * 60, y: y + 200 + (s.step % ROWS.length) * 54, down: false };
  pointer(c, p.x, p.y, p.down);
}

/** One picture of it, as the agent's screenshot of a step. */
export function screenPicture(os: ScreenOs, w: number, h: number, step: number, dark = false): string {
  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  const c = canvas.getContext("2d");
  if (!c) return "";
  paintScreen(c, os, w, h, { step, typed: "", pointer: null, dark });
  return canvas.toDataURL("image/png");
}
