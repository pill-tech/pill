// Metered sessions as a test harness puts them in (NI-P4): a Run Cloud iOS simulator, an Android emulator, a Browser
// Use Cloud browser and a vault left unlocked, with frames drawn here on a canvas so a screenshot shows a real-looking
// screen. Only a test harness loads it (`__pill.sessions.fixture`, `App.tsx`), never a shipped build. Nothing here goes
// on the wire: the stand-in answers the stops itself and keeps them for the test to read (`sent`).

import { setSessionFixture, sessionFixture } from "../thread/sessionStore";
import { screenPicture } from "./desktopPaint";
import type { ScreenOs } from "./desktopPaint";
import { fakeScreen } from "./fakeScreen";
import type { FakeScreen } from "./fakeScreen";
export { loseLines } from "./fakeScreen";
import type { SessionFixture } from "../thread/sessionStore";
import type { SessionRow, ShownFrame } from "../thread/liveSession";

// `two_ios`: two iOS Sims (2 iOS Sims); `two`: an iOS and an Android Sim (2 Devices); `multi`: an iOS Sim, an Android
// Sim and a browser (3 Live); `ipad`: an iPad alone (a tablet's own shape, upright and on its side); `multi_devices_4`:
// two iOS Sims, an Android Sim and two browsers (5 Live), the paid cloud sessions alone (the chrome pill never says a
// vault, dec_01MABF7QFWH76ANC4TTM7CNTP8); `vault`: one left unlocked, which the chrome pill must not say; `ios_vault`: an
// iOS Sim and a vault (the pill says the iOS Sim alone); `unknown`: a kind a newer hub knows and this client does not
// (Session); `ios_browser`: an iOS Sim and a browser in one thread (the switch between two live views).
// A cloud sandbox's screen: `win`, `mac` and `linux` (16:10), `linux_169` (16:9), `sbx_android` (a phone's), drawn live by
// VNC, or framed with `stream: "iframe"`; `win_connecting` (it never answers), `win_reconnecting` (drawn, then lost),
// `win_frames` (its pictures alone), `win_control` (a person's, the agent held back), `win_shared` (a person's, the agent
// not held back), `win_ios` and `two_win` (the switch: beside a simulator, and between two of one name).
export const SCENARIOS = ["ios", "android", "browser", "vault", "unknown", "multi", "two", "ipad", "two_ios", "multi_devices_4", "ios_vault", "ios_browser", "win", "mac", "linux", "linux_169", "sbx_android", "win_connecting", "win_reconnecting", "win_frames", "win_control", "win_shared", "win_ios", "two_win", "none"] as const;
export type Scenario = (typeof SCENARIOS)[number];

export interface FixtureOpts {
  /** The thread on screen: the sessions of a scenario that belong to a thread are its, unless `other` takes them. */
  thread?: string;
  /** Another thread, for the sessions that run elsewhere. */
  other?: string;
  project?: string | null;
  /** How many frames a session with a screen has (12 by default, 40 at most). */
  frames?: number;
  /** A session already on its way to stop (by id or kind): shows `Stopping` or `Locking`. */
  stopping?: string[];
  /** A session whose stop failed (by id or kind): `teardown_failed`, its scrubbed reason kept. */
  failed?: string[];
  /**
   * A live view framed (true by default): the demo's own pages on this origin (`demo/run.mjs`) stand in for the
   * providers' viewers, which a test harness cannot reach: `/__demo/live-browser` for Browser Use's, `/__demo/live-device`
   * for a Run Cloud simulator's stream. False: the picture alone (a page whose policy refused the frame, a viewer gone).
   */
  embed?: boolean;
  /** How a cloud sandbox's screen is drawn live: by VNC (as it is unless told), or in its provider's viewer's stand-in. */
  stream?: "vnc" | "iframe";
  /** How its line fails, on a desktop of Windows: no room for another viewer, or one the viewer cannot take. */
  line?: "full" | "unfit";
  /** The phone's app is a dark one. */
  dark?: boolean;
  /** A sandbox's session with no label of its own: named by what it runs alone. */
  unnamed?: boolean;
  /** What a take over and a hand back are answered with (`SessionFixture.takes`). */
  takes?: SessionFixture["takes"];
}

const MIN = 60_000;
const ID = {
  ios: "ise_01JD00000000000000000000A1",
  ipad: "ise_01JD00000000000000000000A3",
  android: "ise_01JD00000000000000000000A2",
  browser: "ise_01JD00000000000000000000B1",
  browser2: "ise_01JD00000000000000000000B2",
  vault: "ise_01JD00000000000000000000V1",
  unknown: "ise_01JD00000000000000000000U1",
  windows: "ise_01JD00000000000000000000W1",
  windows2: "ise_01JD00000000000000000000W2",
  macos: "ise_01JD00000000000000000000M1",
  linux: "ise_01JD00000000000000000000N1",
  sbxAndroid: "ise_01JD00000000000000000000P1",
} as const;

const IOS_STEPS = ["Booted iPhone 16 Pro", "Installed Expo Go", "Opened the app", "Tapped \"Sign in\"", "Typed the email", "Tapped \"Continue\"", "Typed the code", "Opened Home", "Scrolled the feed", "Opened a post", "Tapped \"Like\"", "Opened Settings", "Toggled dark mode", "Took a screenshot"];
const ANDROID_STEPS = ["Booted Pixel 9", "Installed the APK", "Opened the app", "Granted notifications", "Tapped \"Get started\"", "Typed the name", "Opened Home", "Opened Search", "Typed \"running shoes\"", "Opened a result"];
const BROWSER_STEPS = ["Opened shop.example.com", "Accepted cookies", "Clicked \"Pricing\"", "Clicked \"Team plan\"", "Typed in search", "Opened a product", "Clicked \"Add to cart\"", "Opened the cart", "Clicked \"Checkout\"", "Typed the address", "Picked US shipping", "Read the total"];

const DESKTOP_STEPS = ["Started the desktop", "Opened Ledger", "Clicked \"Invoices\"", "Typed in search", "Opened Invoice 1044", "Clicked \"Export\"", "Saved the file", "Took a screenshot"];
const PHONE_STEPS = ["Booted Android", "Installed the APK", "Opened Orders", "Tapped \"Order 2042\"", "Swiped up", "Took a screenshot"];

type Paint = (c: CanvasRenderingContext2D, w: number, h: number, i: number) => void;

function picture(width: number, height: number, paint: Paint, i: number): string {
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const c = canvas.getContext("2d");
  if (!c) return "";
  paint(c, width, height, i);
  return canvas.toDataURL("image/png");
}

const round = (c: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, r: number, fill: string) => {
  c.fillStyle = fill;
  c.beginPath();
  c.roundRect(x, y, w, h, r);
  c.fill();
};

/** A phone app's screen: status bar, a title, a feed of cards, a tab bar; the step's row lit. */
const phonePaint =
  (accent: string, title: string): Paint =>
  (c, w, h, i) => {
    c.fillStyle = "#f6f7f9";
    c.fillRect(0, 0, w, h);
    c.fillStyle = "#111318";
    c.font = "600 30px system-ui, -apple-system, sans-serif";
    c.fillText("9:41", 36, 52);
    round(c, w - 92, 30, 56, 24, 8, "#111318");
    c.font = "700 44px system-ui, -apple-system, sans-serif";
    c.fillText(title, 32, 150);
    round(c, 32, 176, w - 64, 56, 16, "#e8eaef");
    c.fillStyle = "#6b7280";
    c.font = "400 26px system-ui, sans-serif";
    c.fillText("Search", 64, 214);
    for (let k = 0; k < 5; k++) {
      const y = 264 + k * 210;
      if (y > h - 220) break;
      const lit = k === i % 5;
      round(c, 32, y, w - 64, 186, 24, "#ffffff");
      if (lit) {
        c.strokeStyle = accent;
        c.lineWidth = 4;
        c.beginPath();
        c.roundRect(32, y, w - 64, 186, 24);
        c.stroke();
      }
      round(c, 56, y + 24, 96, 96, 20, k % 2 ? "#dfe6f5" : "#e6efe6");
      round(c, 176, y + 34, w - 280, 22, 8, "#c9ced8");
      round(c, 176, y + 72, w - 340, 18, 8, "#e1e4ea");
      round(c, 56, y + 140, 120, 28, 14, lit ? accent : "#eceef2");
    }
    c.fillStyle = "#ffffff";
    c.fillRect(0, h - 150, w, 150);
    for (let k = 0; k < 4; k++) round(c, 60 + k * ((w - 120) / 3) - 24, h - 112, 48, 48, 14, k === i % 4 ? accent : "#d4d8e0");
    round(c, w / 2 - 110, h - 28, 220, 10, 5, "#111318");
  };

/** A web page in a cloud browser: a nav, a hero, a grid of products; the step's card lit. */
const webPaint: Paint = (c, w, h, i) => {
  c.fillStyle = "#ffffff";
  c.fillRect(0, 0, w, h);
  c.fillStyle = "#f3f4f6";
  c.fillRect(0, 0, w, 72);
  c.fillStyle = "#111827";
  c.font = "700 28px system-ui, sans-serif";
  c.fillText("Northwind", 40, 46);
  c.font = "500 20px system-ui, sans-serif";
  ["Shop", "Pricing", "Teams", "Support"].forEach((t, k) => {
    c.fillStyle = k === (i % 4) ? "#111827" : "#6b7280";
    c.fillText(t, w - 520 + k * 120, 44);
  });
  c.fillStyle = "#111827";
  c.font = "700 56px system-ui, sans-serif";
  c.fillText(["Gear for every run", "Plans for every team", "Ships free to the US"][i % 3]!, 40, 170);
  c.fillStyle = "#4b5563";
  c.font = "400 24px system-ui, sans-serif";
  c.fillText("Built to last. Priced to keep.", 40, 214);
  round(c, 40, 240, 180, 52, 26, "#111827");
  c.fillStyle = "#ffffff";
  c.font = "600 20px system-ui, sans-serif";
  c.fillText("Shop now", 82, 273);
  const cols = 4;
  const gw = (w - 80 - (cols - 1) * 24) / cols;
  for (let k = 0; k < 8; k++) {
    const x = 40 + (k % cols) * (gw + 24);
    const y = 330 + Math.floor(k / cols) * 230;
    if (y > h - 120) break;
    round(c, x, y, gw, 150, 16, k === i % 8 ? "#dbe4ff" : "#f3f4f6");
    round(c, x, y + 166, gw * 0.7, 18, 8, "#d1d5db");
    round(c, x, y + 194, gw * 0.4, 16, 8, "#e5e7eb");
  }
};

function frames(session: string, kind: string, steps: readonly string[], count: number, width: number, height: number, paint: Paint, url?: (i: number) => string): ShownFrame[] {
  const now = Date.now();
  const n = Math.max(0, Math.min(40, count));
  const out: ShownFrame[] = [];
  for (let i = 0; i < n; i++) {
    out.push({
      session,
      seq: i + 1,
      at: now - (n - i) * 22_000,
      src: picture(width, height, paint, i),
      width,
      height,
      label: steps[i % steps.length]!,
      url: url?.(i) ?? "",
    });
  }
  void kind;
  return out;
}

function row(id: string, kind: SessionRow["kind"], thread: string | null, project: string | null, label: string, startedAgo: number, more: Partial<SessionRow> = {}): SessionRow {
  const now = Date.now();
  return {
    id,
    kind,
    integration_id: kind === "vault_unlock" ? "dev.pill.bitwarden" : kind === "browser_use_cloud" ? "dev.pill.agent-browser" : "dev.pill.run-cloud",
    thread_id: thread,
    project_id: project,
    label,
    live_url: null,
    state: "active",
    started_at: now - startedAgo,
    last_activity_at: now - 20_000,
    idle_ttl_ms: 15 * MIN,
    expires_at: null,
    frame_count: 0,
    ...more,
  };
}

/** Puts a scenario in: its rows and its frames, the sessions of a thread on `thread` (or `other`). */
export function install(name: string, opts: FixtureOpts = {}): { rows: SessionRow[]; sessions: string[] } {
  const here = opts.thread ?? null;
  const other = opts.other ?? here;
  const project = opts.project ?? null;
  const n = opts.frames ?? 12;
  const rows: SessionRow[] = [];
  const shots: Record<string, ShownFrame[]> = {};
  const embeds: Record<string, string> = {};
  const screens: NonNullable<SessionFixture["screens"]> = {};
  const heard: SessionFixture["sent"] = sessionFixture()?.sent ?? [];
  const embed = opts.embed !== false;
  // Run Cloud's live stream (its signed viewer, held in memory alone) stands in as the demo's own device page; the row
  // keeps no address (the viewer's, kept without its signed query, opens nothing).
  const ios = (thread: string | null) => {
    rows.push(row(ID.ios, "run_cloud_ios", thread, project, "Expo app on iPhone 16 Pro", 6 * MIN + 12_000, { frame_count: n }));
    shots[ID.ios] = frames(ID.ios, "run_cloud_ios", IOS_STEPS, n, 390, 844, phonePaint("#3b6cf6", "Discover"));
    if (embed) embeds[ID.ios] = "/__demo/live-device?platform=ios";
  };
  const ipad = (thread: string | null) => {
    rows.push(row(ID.ipad, "run_cloud_ios", thread, project, "Expo app on iPad Air", 2 * MIN + 20_000, { frame_count: Math.min(n, 6) }));
    shots[ID.ipad] = frames(ID.ipad, "run_cloud_ios", IOS_STEPS, Math.min(n, 6), 820, 1180, phonePaint("#7a5af5", "Library"));
    if (embed) embeds[ID.ipad] = "/__demo/live-device?platform=ios&device=ipad";
  };
  const android = (thread: string | null) => {
    rows.push(row(ID.android, "run_cloud_android", thread, project, "Android Emulator", 3 * MIN + 40_000, { frame_count: Math.min(n, 8) }));
    shots[ID.android] = frames(ID.android, "run_cloud_android", ANDROID_STEPS, Math.min(n, 8), 412, 915, phonePaint("#1f9d6b", "Today"));
    if (embed) embeds[ID.android] = "/__demo/live-device?platform=android";
  };
  const browser = (thread: string | null) => {
    rows.push(row(ID.browser, "browser_use_cloud", thread, project, "Checkout flow, US proxy", 4 * MIN + 5_000, { live_url: "https://cloud.browser-use.com/live/7d1e", frame_count: n }));
    shots[ID.browser] = frames(ID.browser, "browser_use_cloud", BROWSER_STEPS, n, 1280, 800, webPaint, (i) => `https://shop.example.com/${["", "pricing", "teams", "cart", "checkout"][i % 5]}`);
    if (embed) embeds[ID.browser] = "/__demo/live-browser?site=northwind";
  };
  const browser2 = (thread: string | null) => {
    rows.push(row(ID.browser2, "browser_use_cloud", thread, project, "Admin audit, DE proxy", 90_000, { live_url: "https://cloud.browser-use.com/live/9c2b", frame_count: Math.min(n, 6) }));
    shots[ID.browser2] = frames(ID.browser2, "browser_use_cloud", BROWSER_STEPS, Math.min(n, 6), 1280, 800, webPaint, (i) => `https://admin.example.de/${["", "users", "audit", "billing"][i % 4]}`);
    if (embed) embeds[ID.browser2] = "/__demo/live-browser?site=admin";
  };
  const vault = (thread: string | null) => {
    rows.push(row(ID.vault, "vault_unlock", thread, project, "Bitwarden vault", 18 * MIN, { expires_at: Date.now() + 42 * MIN + 30_000, idle_ttl_ms: 60 * MIN }));
  };
  /** A cloud sandbox's screen: its row, its pictures, and its stream's stand-in. */
  const screen = (id: string, os: ScreenOs, thread: string | null, label: string, more: Partial<SessionRow> = {}, size: [number, number] = os === "android" ? [720, 1280] : [1280, 800], fails?: FakeScreen["fails"]) => {
    const [width, height] = size;
    const count = Math.min(n, 12);
    const steps = os === "android" ? PHONE_STEPS : DESKTOP_STEPS;
    rows.push(
      row(id, os === "android" ? "sandbox_android" : "sandbox_desktop", thread, project, opts.unnamed ? "" : label, 6 * MIN + 30_000, {
        integration_id: "sandbox-screens", frame_count: count, sandbox_os: os, width, height, controller: "agent", agent_paused: false, live_stream_mode: opts.embed === false ? "frames" : (opts.stream ?? "vnc"), ...more,
      }),
    );
    const now = Date.now();
    shots[id] = Array.from({ length: count }, (_, i) => ({ session: id, seq: i + 1, at: now - (count - i) * 22_000, src: screenPicture(os, width, height, i, opts.dark), width, height, label: steps[i % steps.length]!, url: "" }));
    embeds[id] = `/__demo/live-desktop?os=${os}&w=${width}&h=${height}`;
    screens[id] = fakeScreen({ os, width, height, fails, dark: opts.dark, heard: (what, said) => heard.push([`vnc.${what}`, { session_id: id, ...said }]) });
  };
  const windows = (thread: string | null, more: Partial<SessionRow> = {}, fails?: FakeScreen["fails"]) => screen(ID.windows, "windows", thread, "Ledger export check", more, undefined, fails);
  const unknown = (thread: string | null) => {
    // A kind this client does not know yet: named plainly (`Session`), never dropped.
    rows.push(row(ID.unknown, "future_kind", thread, project, "Remote workstation", 9 * MIN, { integration_id: "dev.pill.future" }));
  };
  switch (name as Scenario) {
    case "ios":
      ios(here);
      break;
    case "android":
      android(here);
      break;
    case "browser":
      browser(here);
      break;
    case "vault":
      vault(null);
      break;
    case "unknown":
      unknown(here);
      break;
    case "multi":
      ios(here);
      android(other);
      browser(other);
      break;
    case "two":
      ios(here);
      android(here);
      break;
    case "ipad":
      ipad(here);
      break;
    case "two_ios":
      ios(here);
      ipad(here);
      break;
    case "multi_devices_4":
      ios(here);
      ipad(other);
      android(other);
      browser(other);
      browser2(other);
      break;
    case "ios_vault":
      ios(here);
      vault(null);
      break;
    case "ios_browser":
      // A simulator and a cloud browser in one thread: each its own live view, the switch between them.
      browser(here);
      ios(here);
      break;
    case "win":
      windows(here, {}, opts.line);
      break;
    case "mac":
      screen(ID.macos, "macos", here, "Installer smoke test");
      break;
    case "linux":
      screen(ID.linux, "linux", here, "Ledger on Linux");
      break;
    case "linux_169":
      screen(ID.linux, "linux", here, "Wide dashboard", {}, [1920, 1080]);
      break;
    case "sbx_android":
      screen(ID.sbxAndroid, "android", here, "Orders app");
      break;
    case "win_connecting":
      windows(here, {}, "never");
      break;
    case "win_reconnecting":
      windows(here, {}, "drops");
      break;
    case "win_frames":
      windows(here, { live_stream_mode: "frames" });
      break;
    case "win_control":
      windows(here, { controller: "human", agent_paused: true });
      break;
    case "win_shared":
      windows(here, { controller: "human", agent_paused: false });
      break;
    case "win_ios":
      ios(here);
      windows(here);
      break;
    case "two_win":
      windows(here);
      screen(ID.windows2, "windows", here, "Printer driver install on a clean image");
      break;
    case "none":
      break;
    default:
      throw new Error(`no such scenario: ${name}`);
  }
  for (const r of rows) if (opts.stopping?.includes(r.id) || opts.stopping?.includes(r.kind)) r.state = "stopping";
  for (const r of rows)
    if (opts.failed?.includes(r.id) || opts.failed?.includes(r.kind)) {
      r.state = "teardown_failed";
      r.error = "stop_simulator answered 502 Bad Gateway, 3 tries";
    }
  const f: SessionFixture = { rows, frames: shots, sent: heard, embedUrls: embeds, screens, ...(opts.takes ? { takes: opts.takes } : {}) };
  setSessionFixture(f);
  return { rows, sessions: rows.map((r) => r.id) };
}

/** Takes the stand-in out: the hub's own rows again. */
export function remove(): void {
  setSessionFixture(null);
}

/** Who drives every sandbox's screen from now on, as another device or the provider says it: the rows alone move. */
export function control(to: "human" | "agent"): void {
  const f = sessionFixture();
  if (f) setSessionFixture({ ...f, rows: f.rows.map((r) => (r.controller ? { ...r, controller: to, agent_paused: to === "human" } : r)) });
}

/** The stops pressed while the stand-in was in. */
export function sent(): Array<[string, Record<string, unknown>]> {
  return sessionFixture()?.sent ?? [];
}
