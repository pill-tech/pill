// A model test (anomalyco/tear, `tear test`) of a phone's push registration and lock-screen answers kept by the
// platform bridge's runtime (`platform/bridgeRuntime.ts`, `startBridgeRuntime`), the real module over a stand-in iPhone
// and line (as `notifications.test.mjs` stands them in), every answer the device gives answered by the model: the OS's
// `push.register` answering late, with nothing or with a throw, while the member signs out, turns push off, the device
// pairs anew (another hub's id, another device's), the push service rotates the token, the app comes back to the front
// (`onResume`), the page is put away (`pagehide`), lock-screen answers are given before and after the copy catches up,
// and the runtime's own clock (`RuntimeClock`, run by hand) moves on.
//
// The app's own glue is as `shell/BridgeRuntime.tsx` has it: a change of the member's or this device's rows (signed
// out, push off, paired anew) is `refreshPush()`; `ids()` and `pushWanted()` read what holds now.
//
// What it holds the code to:
//   - no-stale-token-after-logout: once nothing is in flight, the line's last word for a device signed out or with push
//     off is a let-go (or none), and `registered()` says no.
//   - no-old-device-token-on-repair: every registration sent while paired carries a token the OS gave for the hub and
//     device this is then (never one asked for before it paired anew), and once nothing is in flight the line holds
//     the token of the pairing this is now.
//   - serialized-registration-converges: one `push.register` out at a time; once nothing is in flight, `registered()`
//     says what the line was last told, and a device that wants pushes and whose last registration went through is
//     registered with the newest token.
//   - quick-answer-not-dropped-before-catchup: a lock-screen answer taken off the device is sent, kept or still on the
//     device until the copy has caught up since; once it has, every answer to the open approval is sent, once, and an
//     answer to an ask closed or gone is never sent.
//   - focus-told: the hub was last told what `focused()` says (a page put away is not in use).
//
// Planted bug (`--plant-bug`): `drops-change-mid-register`, a copy of `bridgeRuntime.ts` whose registration loop never
// looks again at a change made while a run was out (`next = dirty` taken out).
//
//   bash pill/scripts/tear-run.sh test pill/client/app/test/push-lifecycle.tear.ts --runs 200
//   bash pill/scripts/tear-run.sh test pill/client/app/test/push-lifecycle.tear.ts --plant-bug

import { assert, choice, expect, host, test, type Choice } from "@anomaly/tear/mbt";

import { existsSync, mkdtempSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

import * as Real from "../src/platform/bridgeRuntime.ts";

type RuntimeMod = typeof import("../src/platform/bridgeRuntime.ts");
type Runtime = import("../src/platform/bridgeRuntime.ts").BridgeRuntime;

const BUG = "drops-change-mid-register";

// The planted bug: the module's own source with the loop's second look taken out, imported from a copy (every
// relative import, `./deepLink`, `./quickReply`, a bare `import "…"` and whatever comes next, pointed back at the real
// file beside it).
const SRC = fileURLToPath(new URL("../src/platform/bridgeRuntime.ts", import.meta.url));
const LOOP = "next = dirty;";
const source = readFileSync(SRC, "utf8");
if (!source.includes(LOOP)) throw new Error("bridgeRuntime.ts changed: the planted bug's line is not there");
const real = (spec: string) => {
  const base = join(dirname(SRC), spec);
  const at = [base, `${base}.ts`, `${base}.tsx`, join(base, "index.ts")].find((f) => existsSync(f) && statSync(f).isFile());
  if (!at) throw new Error(`bridgeRuntime.ts imports ${spec}, which is not beside it`);
  return at;
};
const bugAt = join(mkdtempSync(join(tmpdir(), "tear-push-")), "bridgeRuntime.ts");
writeFileSync(bugAt, source.replace(LOOP, "next = null;").replace(/(from\s+|import\s*\(\s*|import\s+)(["'])(\.\.?\/[^"']+)\2/g, (_m, lead: string, _q: string, spec: string) => `${lead}${JSON.stringify(real(spec))}`));
const Buggy = (await import(pathToFileURL(bugAt).href)) as RuntimeMod;

/** The pairings this device may be in: the first, and the one it pairs anew to. */
const PAIRINGS = [
  { hub: "hub_a", device: "dev_1" },
  { hub: "hub_b", device: "dev_2" },
] as const;
type Ids = { hub: string; device: string };
const ASKS = ["ask_open", "ask_closed", "ask_gone"] as const;
type Ask = (typeof ASKS)[number];

/** The token the OS gives for a pairing, at a generation of the push service's token. */
const tokenFor = (ids: Ids, gen: number) => `${ids.device}@${ids.hub}#${gen}`;

/** A clock run by hand: `advance` fires every timer due, in order (as `notifications.test.mjs` has it). */
function manualClock() {
  let t = 1_767_225_600_000;
  const timers = new Set<{ at: number; fn: () => void; every: number }>();
  const add = (ms: number, fn: () => void, every: number) => {
    const x = { at: t + ms, fn, every };
    timers.add(x);
    return () => void timers.delete(x);
  };
  return {
    now: () => t,
    after: (ms: number, fn: () => void) => add(ms, fn, 0),
    every: (ms: number, fn: () => void) => add(ms, fn, ms),
    async advance(ms: number) {
      const end = t + ms;
      for (;;) {
        const next = [...timers].filter((x) => x.at <= end).sort((a, b) => a.at - b.at)[0];
        if (!next) break;
        t = next.at;
        if (next.every) next.at += next.every;
        else timers.delete(next);
        next.fn();
        await drain();
      }
      t = end;
    },
  };
}

function listeners<A extends unknown[] = []>() {
  const set = new Set<(...a: A) => void>();
  return { on: (fn: (...a: A) => void) => (set.add(fn), () => void set.delete(fn)), fire: (...a: A) => [...set].forEach((fn) => fn(...a)) };
}

const drain = async () => {
  for (let i = 0; i < 64; i++) await Promise.resolve();
};

interface Reg {
  id: number;
  ids: Ids;
  resolve: (v: unknown) => void;
  reject: (e: unknown) => void;
}

/** What the line was told, with what held when it was told. */
interface LineEvent {
  kind: "register" | "unregister";
  token?: string;
  ids: Ids | null;
  wanted: boolean | null;
  gen: number;
}

interface App {
  runtime: Runtime;
  clock: ReturnType<typeof manualClock>;
  ids: Ids | null;
  wanted: boolean | null;
  pairing: number;
  gen: number;
  regs: Reg[];
  /** How the last register the OS answered went. */
  lastAnswer: { ok: boolean; ids: Ids } | null;
  regsOut: number;
  maxOut: number;
  next: number;
  line: LineEvent[];
  focus: boolean[];
  device: { askId: Ask; value: string; at: number }[];
  given: { ask: Ask; catchUps: number }[];
  answered: { ask: string; part: string; value: string }[];
  catchUps: number;
  visible: string;
  fire: { token: () => void; resume: () => void; caught: () => void; pagehide: () => void; visibility: () => void };
}

type Act =
  | { op: "rows" }
  | { op: "logout" }
  | { op: "login" }
  | { op: "off" }
  | { op: "on" }
  | { op: "repair" }
  | { op: "rotate" }
  | { op: "resume" }
  | { op: "pagehide" }
  | { op: "visible"; on: boolean }
  | { op: "reg"; at: number; how: "ok" | "none" | "throw" }
  | { op: "quick"; ask: Ask }
  | { op: "catchUp" }
  | { op: "later"; ms: number };

interface Snap {
  ids: Ids | null;
  wanted: boolean | null;
  gen: number;
  regs: number;
  maxOut: number;
  lastAnswer: { ok: boolean; ids: Ids } | null;
  registered: boolean;
  line: LineEvent[];
  focus: boolean | null;
  focused: boolean;
  device: number;
  given: { ask: Ask; catchUps: number }[];
  answered: { ask: string; part: string; value: string }[];
  kept: number;
  catchUps: number;
}

const askRowOf = (app: App, id: string) => {
  // Not caught up yet: the copy cannot say (undefined), as `BridgeRuntime.tsx`'s `askRow` answers when it times out.
  if (!app.catchUps) return undefined;
  if (id === "ask_open") return { id, state: "open", parts: [{ id: "p1", spec: { kind: "approve" } }] };
  if (id === "ask_closed") return { id, state: "answered", parts: [{ id: "p1", spec: { kind: "approve" }, answer: { kind: "no" } }] };
  return null;
};

const pushHost = host<App, Act, null, Snap>({
  open(ctx) {
    const R = ctx.bug === BUG ? Buggy : (Real as RuntimeMod);
    const token = listeners();
    const resume = listeners();
    const caught = listeners();
    const win = new Map<string, () => void>();
    const doc = new Map<string, () => void>();
    const app = {
      clock: manualClock(),
      ids: { ...PAIRINGS[0] },
      wanted: true,
      pairing: 0,
      gen: 0,
      regs: [],
      lastAnswer: null,
      regsOut: 0,
      maxOut: 0,
      next: 0,
      line: [],
      focus: [],
      device: [],
      given: [],
      answered: [],
      catchUps: 0,
      visible: "visible",
    } as unknown as App;
    app.fire = {
      token: token.fire,
      resume: resume.fire,
      caught: caught.fire,
      pagehide: () => win.get("pagehide")?.(),
      visibility: () => doc.get("visibilitychange")?.(),
    };
    const said = (kind: LineEvent["kind"], tok?: string): LineEvent => ({ kind, ...(tok ? { token: tok } : {}), ids: app.ids ? { ...app.ids } : null, wanted: app.wanted, gen: app.gen });
    const platform = {
      kind: "ios",
      connectOnly: true,
      vault: { get: async () => null, set: async () => true, delete: async () => true },
      push: {
        permission: async () => "granted",
        register: (hub: string, device: string) =>
          new Promise((resolve, reject) => {
            app.regsOut++;
            app.maxOut = Math.max(app.maxOut, app.regsOut);
            app.regs.push({ id: app.next++, ids: { hub, device }, resolve, reject });
          }),
        unregister: async () => true,
        takeQuickAnswers: async () => app.device.splice(0),
        notifyLocal: async () => true,
        onTokenChange: token.on,
      },
      biometrics: { available: async () => "none", authenticate: async () => false },
      scanQr: async () => null,
      haptics: { impact: async () => {}, notify: async () => {} },
      share: { out: async () => false, pending: async () => null },
      keyboard: { inset: async () => 0, onInset: () => () => {} },
      voice: { requestPermission: async () => "denied" },
      links: { launch: async () => null, onOpen: () => () => {} },
      onResume: resume.on,
      onBackground: () => () => {},
    };
    app.runtime = R.startBridgeRuntime({
      platform: platform as unknown as Parameters<RuntimeMod["startBridgeRuntime"]>[0]["platform"],
      line: {
        sendFocus: (f) => void app.focus.push(f),
        registerPush: (r) => void app.line.push(said("register", r.device_token)),
        unregisterPush: () => void app.line.push(said("unregister")),
        onNotify: () => () => {},
        onNotifyDismiss: () => () => {},
      },
      askRow: async (id) => askRowOf(app, id),
      answer: async (ask, part, value) => (app.answered.push({ ask, part, value }), true),
      open: () => {},
      openShare: () => {},
      pair: () => {},
      ids: () => (app.ids ? { ...app.ids } : null),
      pushWanted: () => app.wanted,
      onCaughtUp: caught.on,
      clock: app.clock,
      doc: {
        get visibilityState() {
          return app.visible;
        },
        hasFocus: () => true,
        addEventListener: (t, fn) => void doc.set(t, fn),
        removeEventListener: (t) => void doc.delete(t),
      },
      win: { addEventListener: (t, fn) => void win.set(t, fn), removeEventListener: (t) => void win.delete(t) },
    });
    return app;
  },
  async act(app, a) {
    const r = app.runtime;
    switch (a.op) {
      case "rows":
        void r.refreshPush();
        break;
      case "logout":
        app.ids = null;
        void r.refreshPush();
        break;
      case "login":
        app.ids = { ...PAIRINGS[app.pairing]! };
        void r.refreshPush();
        break;
      case "off":
        app.wanted = false;
        void r.refreshPush();
        break;
      case "on":
        app.wanted = true;
        void r.refreshPush();
        break;
      case "repair":
        app.pairing = 1 - app.pairing;
        app.ids = { ...PAIRINGS[app.pairing]! };
        void r.refreshPush();
        break;
      case "rotate":
        app.gen++;
        app.fire.token();
        break;
      case "resume":
        app.visible = "visible";
        app.fire.resume();
        break;
      case "pagehide":
        app.fire.pagehide();
        break;
      case "visible":
        app.visible = a.on ? "visible" : "hidden";
        app.fire.visibility();
        break;
      case "reg": {
        const g = app.regs.splice(a.at, 1)[0];
        if (!g) break;
        app.regsOut--;
        if (a.how === "throw") g.reject(new Error("APNs said no"));
        else if (a.how === "none") g.resolve(null);
        else g.resolve({ provider: "apns", token: tokenFor(g.ids, app.gen), environment: "production", pushPub: "P".repeat(43), pushKeyId: "0123456789abcdef" });
        app.lastAnswer = { ok: a.how === "ok", ids: { ...g.ids } };
        break;
      }
      case "quick":
        app.device.push({ askId: a.ask, value: "yes", at: app.clock.now() });
        app.given.push({ ask: a.ask, catchUps: app.catchUps });
        break;
      case "catchUp":
        app.catchUps++;
        app.fire.caught();
        break;
      case "later":
        await app.clock.advance(a.ms);
        break;
    }
    await drain();
    return null;
  },
  observe(app) {
    return {
      ids: app.ids ? { ...app.ids } : null,
      wanted: app.wanted,
      gen: app.gen,
      regs: app.regs.length,
      maxOut: app.maxOut,
      lastAnswer: app.lastAnswer ? { ok: app.lastAnswer.ok, ids: { ...app.lastAnswer.ids } } : null,
      registered: app.runtime.registered(),
      line: app.line.map((e) => ({ ...e, ids: e.ids ? { ...e.ids } : null })),
      focus: app.focus.at(-1) ?? null,
      focused: app.runtime.focused(),
      device: app.device.length,
      given: app.given.map((g) => ({ ...g })),
      answered: app.answered.map((x) => ({ ...x })),
      kept: app.runtime.kept(),
      catchUps: app.catchUps,
    };
  },
});

interface State {
  /** Answers to the open approval given before the last catch-up: all sent once it came. */
  openBeforeCatchUp: number;
}

const sameIds = (a: Ids | null | undefined, b: Ids | null | undefined) => !!a && !!b && a.hub === b.hub && a.device === b.device;

export default test<Act, State, { phone: typeof pushHost }>({
  id: "push-lifecycle",
  description: "A phone's push registration follows its pairing and switches, and lock-screen answers are never lost",
  maxSteps: 18,
  bug: BUG,
  hosts: { phone: pushHost },
  allowPending: true,
  // Floors under what --runs 200 reaches on every seed (labels collected bare in `check`, as tear 0.4.0 matches a
  // `cover` key): the lowest share across seeds 1..12 less 3 binomial SD at that share, rounded down
  // (job_01MA6NF21AKR0BDCP8F50TX6MY); min..max: a stale register answered 73..82.5%, a quick answer kept 64..73.5%,
  // registered and let go 59..75%, a quick answer sent 46.5..57%. (`a register out` is reached at boot in every trial:
  // no floor.)
  cover: {
    "a stale register answered": 63,
    "a quick answer kept": 53,
    "registered and let go": 48,
    "a quick answer sent": 35,
  },
  state: () => ({ openBeforeCatchUp: 0 }),
  choices(w): Choice<Act>[] {
    const s = w.snapshots.phone;
    const out: Choice<Act>[] = [
      choice<Act>({ op: "rows" }, 1),
      choice<Act>({ op: s.ids ? "logout" : "login" }, 2),
      choice<Act>({ op: s.wanted === false ? "on" : "off" }, 1),
      choice<Act>({ op: "repair" }, 2),
      choice<Act>({ op: "rotate" }, 2),
      choice<Act>({ op: "resume" }, 2),
      choice<Act>({ op: "pagehide" }, 1),
      choice<Act>({ op: "visible", on: true }, 1),
      choice<Act>({ op: "visible", on: false }, 1),
      ...ASKS.map((ask) => choice<Act>({ op: "quick", ask }, ask === "ask_open" ? 2 : 1)),
      choice<Act>({ op: "catchUp" }, 2),
      choice<Act>({ op: "later", ms: Real.ANSWER_RETRY_MS }, 1),
    ];
    for (let at = 0; at < s.regs; at++) out.push(choice<Act>({ op: "reg", at, how: "ok" }, 6), choice<Act>({ op: "reg", at, how: "none" }, 1), choice<Act>({ op: "reg", at, how: "throw" }, 1));
    return out;
  },
  act(w, a) {
    if (a.op === "catchUp") w.state.openBeforeCatchUp = w.snapshots.phone.given.filter((g) => g.ask === "ask_open").length;
    w.hosts.phone.send(a);
  },
  check(w) {
    const s = w.snapshots.phone;
    // Every registration the line was told: while signed in and wanted, with the token of the pairing this was then.
    // (One sent as the member signs out is let go by the run after it: what the line holds once nothing is out counts.)
    for (const e of s.line) {
      if (e.kind !== "register" || !e.ids) continue;
      assert(!!e.token?.startsWith(`${e.ids.device}@${e.ids.hub}#`), "no-old-device-token-on-repair", `${e.token} was sent while paired as ${e.ids.device}@${e.ids.hub}`);
    }
    expect(s.maxOut <= 1, "serialized-registration-converges:one-out").toEqual(true);
    const last = s.line.at(-1);
    if (s.regs === 0) {
      // Nothing in flight: what the runtime says it is, the line was last told.
      expect(s.registered, "serialized-registration-converges").toEqual(last?.kind === "register");
      if (s.wanted === false || (s.wanted === true && !s.ids)) {
        assert(last?.kind !== "register", "no-stale-token-after-logout", `signed out or off, and the line still holds ${last?.token}`);
      }
      if (s.wanted === true && s.ids && s.lastAnswer?.ok) {
        assert(last?.kind === "register" && last.token?.startsWith(`${s.ids.device}@${s.ids.hub}#`), "no-old-device-token-on-repair", `paired as ${s.ids.device}@${s.ids.hub}, the line holds ${last?.kind} ${last?.token ?? ""}`);
        if (sameIds(s.lastAnswer.ids, s.ids)) expect(last?.token, "serialized-registration-converges:newest-token").toEqual(tokenFor(s.ids, s.gen));
      }
    }

    // Lock-screen answers: nothing taken off the device is lost before a catch-up; the open approval's are sent once.
    const open = s.given.filter((g) => g.ask === "ask_open").length;
    const sentOpen = s.answered.filter((x) => x.ask === "ask_open").length;
    assert(s.answered.every((x) => x.ask === "ask_open" && x.part === "p1" && x.value === "yes"), "quick-answer-not-dropped-before-catchup", `an answer to a closed or gone ask was sent: ${JSON.stringify(s.answered)}`);
    assert(sentOpen <= open, "quick-answer-not-dropped-before-catchup", `the open approval was answered ${sentOpen} times for ${open} answers`);
    const lost = s.given.length - s.device - s.answered.length - s.kept;
    assert(lost >= 0, "quick-answer-not-dropped-before-catchup", `${-lost} answers counted twice`);
    if (s.catchUps === 0) expect(lost, "quick-answer-not-dropped-before-catchup").toEqual(0);
    else {
      const droppable = s.given.filter((g) => g.ask !== "ask_open").length;
      assert(lost <= droppable, "quick-answer-not-dropped-before-catchup", `${lost} answers dropped, only ${droppable} to asks closed or gone`);
    }
    assert(sentOpen >= w.state.openBeforeCatchUp, "quick-answer-not-dropped-before-catchup", `${w.state.openBeforeCatchUp} answers to the open approval before the catch-up, ${sentOpen} sent`);

    if (s.focus !== null) expect(s.focus, "focus-told").toEqual(s.focused);

    if (s.regs) w.collect("a register out");
    if (s.line.some((e) => e.kind === "register") && s.line.some((e) => e.kind === "unregister")) w.collect("registered and let go");
    if (s.lastAnswer && s.ids && !sameIds(s.lastAnswer.ids, s.ids)) w.collect("a stale register answered");
    if (s.answered.length) w.collect("a quick answer sent");
    if (s.kept) w.collect("a quick answer kept");
  },
});
