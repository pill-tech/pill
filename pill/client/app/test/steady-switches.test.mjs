// The switches of a list of models (settings/steady.ts, modelSwitches.tsx), with no page: each moves as it is pressed, on
// its own; pressed again while its first is on its way, only where it ends up is sent; it is held until its row is at the
// revision the hub applied it at, so it never goes back and forth; refused, it goes back and says why; and a list keeps
// the order it opened in.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { load } from "./ts.mjs";

const S = await load("settings/steady");
const later = () => {
  let done;
  const p = new Promise((r) => (done = r));
  return { p, done };
};
const tick = () => new Promise((r) => setTimeout(r, 0));

let lanes = 0;
function lane() {
  const sent = [];
  const moves = new Map();
  const faults = new Map();
  const p = S.presses({
    lane: `test-${++lanes}`,
    send: (key, on) => {
      const w = later();
      sent.push({ key, on, answer: w.done });
      return w.p;
    },
    change: (key, move) => void (move ? moves.set(key, move) : moves.delete(key)),
    fault: (key, why) => void (why ? faults.set(key, why) : faults.delete(key)),
  });
  return { sent, moves, faults, press: (key, on) => void p.press(key, on), forget: p.forget };
}

test("a switch moves at once, and one on its way holds no other: five pressed quickly all hold", async () => {
  const l = lane();
  for (const k of "abcde") l.press(k, true);
  assert.deepEqual([...l.moves.values()], Array(5).fill({ on: true, rev: null }), "moved before anything is sent");
  await tick();
  assert.deepEqual(l.sent.map((s) => s.key), [..."abcde"], "all are out, none waits");
  l.sent[1].answer({ ok: false, why: "no" });
  l.sent[4].answer({ ok: true, rev: 9 });
  await tick();
  assert.deepEqual([l.moves.get("a"), l.moves.has("b"), l.moves.get("e")], [{ on: true, rev: null }, false, { on: true, rev: 9 }], "the refused one alone goes back");
});

test("taken, it is held at the revision it was applied at, not let go on the answer", async () => {
  const l = lane();
  l.press("a", true);
  await tick();
  l.sent[0].answer({ ok: true, rev: 42 });
  await tick();
  assert.deepEqual(l.moves.get("a"), { on: true, rev: 42 });
});

test("pressed again and again while one is out, only the last choice is sent", async () => {
  const l = lane();
  l.press("a", true);
  await tick();
  for (const on of [false, true, false]) l.press("a", on);
  assert.deepEqual([l.sent.length, l.moves.get("a")], [1, { on: false, rev: null }]);
  l.sent[0].answer({ ok: true, rev: 5 });
  await tick();
  assert.deepEqual(l.sent.map((s) => s.on), [true, false]);
  assert.equal(l.moves.get("a").on, false, "the first's answer moves nothing");
  l.sent[1].answer({ ok: true, rev: 6 });
  await tick();
  assert.deepEqual([l.sent.length, l.moves.get("a")], [2, { on: false, rev: 6 }]);
  // There and back: nothing more to send, and held to the revision of the one that went.
  l.press("b", true);
  await tick();
  l.press("b", false);
  l.press("b", true);
  l.sent[2].answer({ ok: true, rev: 7 });
  await tick();
  assert.deepEqual([l.sent.length, l.moves.get("b")], [3, { on: true, rev: 7 }]);
});

test("refused, or never answered, a switch goes back with why on its own row; pressed again, that goes", async () => {
  const l = lane();
  l.press("a", true);
  await tick();
  l.sent[0].answer({ ok: false, why: "Not today" });
  await tick();
  assert.deepEqual([l.moves.has("a"), l.faults.get("a")], [false, "Not today"]);
  l.press("a", true);
  assert.equal(l.faults.has("a"), false);
  await tick();
  l.sent[1].answer(Promise.reject(new Error("gone")));
  await tick();
  assert.deepEqual([l.moves.has("a"), l.faults.get("a")], [false, "Not changed"]);
});

test("refused after one that held, it goes back to that one, not to a row still behind it", async () => {
  const l = lane();
  l.press("a", true);
  await tick();
  l.press("a", false);
  l.sent[0].answer({ ok: true, rev: 11 });
  await tick();
  l.sent[1].answer({ ok: false, why: "no" });
  await tick();
  assert.deepEqual([l.moves.get("a"), l.faults.get("a")], [{ on: true, rev: 11 }, "no"]);
  l.forget("a");
  l.press("a", true);
  await tick();
  assert.equal(l.sent.length, 3, "its row caught up: a press is sent as any other");
});

test("at a provider's limit the reason says what to do", () => {
  assert.equal(S.limitWords("a provider serves at most 200 models"), "200 models at most. Turn one off first.");
  assert.equal(S.limitWords("`Lab` would serve 201 models with these on, and a provider serves at most 200: turn others off first"), "200 models at most. Turn one off first.");
  assert.equal(S.limitWords("no model is called `x`"), "");
});

test("a list keeps the order it opened in, and what a refresh finds joins its end by name", () => {
  const places = new Map();
  const names = (rows) => S.inPlaces(rows, (r) => r, places, (a, b) => a.localeCompare(b)).join("");
  assert.equal(names(["m", "a", "c"]), "mac", "as it opened: on first");
  assert.equal(names(["a", "c", "m"]), "mac", "sorted anew: nothing moves");
  assert.equal(names(["z", "a", "b", "c", "m"]), "macbz");
});

test("all four lists have the one switch: never disabled, with no read of the accounts after it, and predicted nowhere", () => {
  const read = (f) => readFileSync(new URL(`../src/${f}`, import.meta.url), "utf8");
  for (const [f, command] of [["Auth", "account.set_model"], ["PillRouter", "pill_router.set_model"], ["MultiSource", "harness.set_model"], ["Harnesses", "harness.set_model"]]) {
    const src = read(`settings/${f}.tsx`);
    assert.equal(src.match(/createModelSwitches\(\{/g)?.length, 1, f);
    assert.match(src, /<li (?:class="acx-m" )?data-model=\{/, `${f}: its rows are found by their model, so a refusal in sight is said once`);
    assert.doesNotMatch(src, new RegExp(`act\\("${command.replace(".", "\\.")}", \\{[^}]*enabled(?:: on)? \\}`), `${f}: no switch of its own`);
  }
  const hook = read("settings/modelSwitches.tsx");
  assert.doesNotMatch(hook, /readAccounts|useAct/);
  assert.match(hook, /m\.rev !== null && of\.rev\(\) >= m\.rev/, "held to the row's revision");
  for (const c of ["account.set_model", "harness.set_model", "pill_router.set_model"]) assert.doesNotMatch(read("../../sync/src/predict.ts"), new RegExp(`^\\s*"${c}":`, "m"), c);
  for (const f of ["Auth", "PillRouter"]) {
    assert.match(read(`settings/${f}.tsx`), /models(?:\(\))?\.length > 8/, `${f}: a search over a long list`);
    assert.match(read(`settings/${f}.tsx`), /of \$\{[^}]*\.length\} on`/, `${f}: how many are on`);
  }
});

// ------------------------------------------------------------ the hook, over the same presses

/** `modelSwitches.tsx` with signals that are read and set by hand: effects run as `flush` is called, writes as answered. */
const world = (globalThis.__switches = { effects: [], sent: [], toasts: [], up: new Map(), hubs: [], gone: [] });
const HOOK = await load("settings/modelSwitches", {
  "solid-js": `const W = globalThis.__switches, untrack = (f) => f(), onCleanup = (f) => void W.gone.push(f), Show = null, createMemo = (f) => f, createSignal = (v) => [() => v, (n) => (v = typeof n === "function" ? n(v) : n)], createEffect = (read, run) => void W.effects.push({ read, run, was: undefined });`,
  "../sync": `const send = (name, args) => ({ answer: new Promise((answer) => globalThis.__switches.sent.push({ name, args, answer })) });`,
  "../shell/hubSwitch": `const onHubSwitch = (f) => (globalThis.__switches.hubs.push(f), () => void globalThis.__switches.hubs.splice(globalThis.__switches.hubs.indexOf(f), 1)), hubSwitched = () => {};`,
  "../shell/refusals": `const plainWords = (r, or) => r || or;`,
  "../kit/Toast": `const T = globalThis.__switches, toast = (t) => { const id = "t" + T.toasts.push(t.text); T.up.set(id, t.text); return id; }, dismissToast = (id) => void T.up.delete(id);`,
  "../ui": `const str = (v) => (typeof v === "string" ? v : "");`,
});
/** What the module itself hears of a hub switch, for as long as the app runs: no page's leaving takes it. */
const always = [...world.hubs];
/** The page these switches are on is left. */
const leave = () => world.gone.splice(0).forEach((f) => f());
const switchHub = () => [...world.hubs].forEach((f) => f());
const flush = () => world.effects.forEach((e) => e.run(e.read()));

let hooks = 0;
/** A harness's switches on `source`, which changes under them, every row of theirs in sight. */
function hook() {
  for (const list of [world.effects, world.sent, world.toasts, world.gone]) list.length = 0;
  world.up.clear();
  world.hubs.splice(0, Infinity, ...always);
  globalThis.document = { querySelector: () => ({ getBoundingClientRect: () => ({ height: 48, top: 0, bottom: 48 }) }) };
  globalThis.CSS ??= { escape: (s) => s };
  globalThis.innerHeight = 800;
  const n = ++hooks;
  const at = { source: "api:A", rev: 0 };
  const s = HOOK.createModelSwitches({
    lane: () => `hook-${n}:${at.source}`,
    command: (model, enabled) => ({ name: "harness.set_model", args: { source: at.source, model, enabled } }),
    rev: () => at.rev,
    named: (model) => `${model} on ${at.source}`,
  });
  return { at, s, sent: () => world.sent.map((c) => [c.args.source, c.args.model, c.args.enabled]) };
}

test("a write that waits its turn goes to the source it was pressed on, though the harness is on another by then", async () => {
  const { at, s, sent } = hook();
  s.press("m", true);
  await tick();
  s.press("m", false);
  at.source = "api:B";
  flush();
  world.sent[0].answer({ ok: true, rev: 3 });
  await tick();
  assert.deepEqual(sent(), [["api:A", "m", true], ["api:A", "m", false]]);
  world.sent[1].answer({ ok: true, rev: 4 });
  await tick();
  s.press("m", true);
  await tick();
  assert.deepEqual(sent().at(-1), ["api:B", "m", true]);
});

test("another source starts clean: no move, saving or refusal of the last one's on a model of the same name", async () => {
  const { at, s } = hook();
  s.press("m", true);
  s.press("n", true);
  await tick();
  world.sent[1].answer({ ok: false, reason: "no" });
  await tick();
  assert.deepEqual([s.on("m", false), s.why("n")], [true, "no"]);
  at.source = "api:B";
  flush();
  assert.deepEqual([s.on("m", false), s.why("n"), s.saving("m")], [false, "", false]);
  // Refused after: said away from B's row of that name, by the name it had.
  world.sent[0].answer({ ok: false, reason: "no" });
  await tick();
  assert.deepEqual([s.on("m", false), s.why("m"), world.toasts], [false, "", ["m on api:A not turned on"]]);
});

test("pressed before the page has caught up with the change, it is the new source's", async () => {
  const { at, s, sent } = hook();
  s.press("m", true);
  at.source = "api:B";
  s.press("m", true);
  await tick();
  assert.deepEqual(sent(), [["api:A", "m", true], ["api:B", "m", true]]);
  flush();
  assert.equal(s.on("m", false), true, "and the change itself, once seen, takes nothing from it");
});

test("on another hub nothing of the last one's stands, settled refusals too, and what waited is never sent", async () => {
  const { s } = hook();
  s.press("a", true);
  s.press("b", true);
  await tick();
  world.sent[0].answer({ ok: false, reason: "no" });
  await tick();
  assert.equal(s.why("a"), "no");
  s.press("b", false);
  switchHub();
  assert.deepEqual([s.why("a"), s.on("b", false)], ["", false]);
  world.sent[1].answer({ ok: false, reason: "gone" });
  await tick();
  assert.deepEqual([world.sent.length, s.why("b"), world.toasts], [2, "", []]);
});

test("a refusal said away from its row goes as its list does: another source, another hub, or the page left", async () => {
  const away = { source: ({ at }) => ((at.source = "api:B"), flush()), hub: switchHub, page: leave };
  for (const [what, go] of Object.entries(away)) {
    const h = hook();
    globalThis.document = { querySelector: () => null };
    h.s.press("m", false);
    await tick();
    world.sent[0].answer({ ok: false, reason: "no" });
    await tick();
    assert.deepEqual([...world.up.values()], ["m on api:A not turned off"], `${what}: out of sight, it is said`);
    flush();
    assert.equal(world.up.size, 1, `${what}: and stays while the list does`);
    go(h);
    assert.equal(world.up.size, 0, what);
  }
});

test("what waited is never sent to the next hub, whether the source changed or the page was left before it", async () => {
  for (const go of [({ at }) => ((at.source = "api:B"), flush()), leave]) {
    const h = hook();
    h.s.press("m", true);
    await tick();
    h.s.press("m", false);
    go(h);
    switchHub();
    world.sent[0].answer({ ok: true, rev: 3 });
    await tick();
    await tick();
    assert.deepEqual([h.sent(), world.toasts], [[["api:A", "m", true]], []]);
  }
  const h = hook();
  switchHub();
  h.s.press("m", true);
  await tick();
  assert.equal(h.sent().length, 1, "pressed on the new hub, it goes");
});

test("held until its row is at the revision, then the row's own word", async () => {
  const { at, s } = hook();
  s.press("m", true);
  await tick();
  world.sent[0].answer({ ok: true, rev: 7 });
  await tick();
  flush();
  assert.equal(s.on("m", false), true);
  at.rev = 7;
  flush();
  assert.equal(s.on("m", false), false);
});

test("what says why is tied to its switch by an id with no space in it, whatever the model or provider is called", () => {
  for (const f of ["Auth", "PillRouter", "MultiSource", "Harnesses"]) {
    const src = readFileSync(new URL(`../src/settings/${f}.tsx`, import.meta.url), "utf8");
    assert.match(src, /<SwitchSays of=\{switches\} model=\{[^}]*\} id=\{(?:said|whyId)\} \/>/, f);
    assert.match(src, /const (?:said|whyId) = uid\("/, f);
  }
});
