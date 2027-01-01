// No JSX `ref` callback in the app registers a cleanup or makes a memo, effect, root or component, directly or through
// a helper, a factory or an object's property: Solid's development build throws there (CLEANUP_IN_FORBIDDEN_SCOPE,
// PRIMITIVE_IN_EFFECT_CALLBACK) and the app halts as it starts (REACTIVITY_HALTED). The production build never checks,
// so nothing else here would see it. test/dev-build.test.mjs is the same, in a page.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { propReadsOutside, refScope } from "./ref-scope.mjs";

const APP = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const FIXTURE = resolve(APP, "test/fixtures/ref-scope/refs.tsx");

/**
 * Calls inside the app's refs the scan cannot read, each read by hand and running nothing of Solid's: `[file of the
 * ref, the calls from the ref to it]`, each call as written, joined by `>`.
 */
const READ_BY_HAND = [
  // HtmlView's frame (`mount`): `handDoc` and the stop it gives hear the page's window as their `Ear` (a parameter the
  // window fills, no object of the app's), and `frameWheels` cancels a frame with its default, `cancelAnimationFrame`.
  ["src/viz/HtmlView.tsx", "mount>handDoc>ear.addEventListener"],
  ["src/viz/HtmlView.tsx", "mount>unhand>ear.removeEventListener"],
  ["src/viz/HtmlView.tsx", "mount>wheels.cancel>caf"],
  // An in-app card's frame (`mount`): the same `handDoc` and its stop, handed the page's window as their `Ear`.
  ["src/chat/InAppCard.tsx", "mount>handDoc>ear.addEventListener"],
  ["src/chat/InAppCard.tsx", "mount>unhand>ear.removeEventListener"],
  // A job's output box (`follow.attach`): Output gives `createOutputFollow` no `frame` or `cancelFrame`, so each is its
  // default, `requestAnimationFrame` and `cancelAnimationFrame` (outputFollow.ts).
  ["src/jobs/Output.tsx", "follow.attach>detach>cancelFrame"],
  ["src/jobs/Output.tsx", "follow.attach>schedule>frame"],
  // The PDF thumbnails (`thumbDrawer`, both callers): `doc` is the viewer's document accessor (`props.doc`), `root`
  // the list's element (`() => list ?? null`).
  ["src/deliverables/pdf/PdfViewTools.tsx", "thumbs.watch>draw>doc"],
  ["src/deliverables/pdf/PdfViewTools.tsx", "thumbs.watch>observer>root"],
  ["src/deliverables/pdf/PdfPageOrganizer.tsx", "thumbs.watch>draw>doc"],
  ["src/deliverables/pdf/PdfPageOrganizer.tsx", "thumbs.watch>observer>root"],
  // A channel's key fields (`KeyField`, its input's ref and its Select's): `register` is ConnectStep's
  // `(el) => c().register(f().name, el)`, where `f` is the field's `<For>` accessor (or an arrow spreading it, a fresh
  // object) read for its name, and `c().register` sets or deletes the element in ChannelSetup's `Map` (#39291).
  ["src/assistant/setup/KeyField.tsx", "props.register>f"],
  ["src/Select.tsx", "props.ref>props.register>f"],
];

/** The fixture's lines marked `{/* <mark>: …` and the element each opens. */
function marked(mark) {
  return readFileSync(FIXTURE, "utf8")
    .split("\n")
    .map((l, i) => [i + 1, l])
    .filter(([, l]) => l.includes(`{/* ${mark}:`))
    .map(([n]) => n);
}

test("the scan finds every way a ref breaks the rule, reads none of the ways that keep it as one, and says which it cannot read", () => {
  const { violations, unresolved } = refScope(APP, [FIXTURE]);
  const line = (at) => Number(at.replace(/^.*:/, ""));
  const bad = [...new Set(violations.map((v) => line(v.at)))].sort((a, b) => a - b);
  assert.deepEqual(bad, marked("bad"), JSON.stringify(violations, null, 1));
  assert.equal(bad.length, 20, "every bad case is in the fixture");
  // Each found by its own path, the primitive at its end.
  const ends = Object.fromEntries(violations.map((v) => [line(v.at), v.path.at(-1).replace(/ \(.*/, "")]));
  assert.deepEqual(Object.values(ends), ["onCleanup", "createEffect", "createMemo", "createSignal", "onCleanup", "onCleanup", "<Show>", "<Inner>", "onCleanup", "createEffect", "onCleanup", "later", "onCleanup", "onCleanup", "onCleanup", "onCleanup", "onCleanup", "onCleanup", "onCleanup", "onCleanup"]);
  assert.deepEqual(violations.find((v) => line(v.at) === marked("bad")[4]).path.map((p) => p.replace(/ \(.*/, "")), ["watch", "listen", "onCleanup"], "a cleanup two helpers away is followed to it");
  assert.deepEqual(violations.find((v) => line(v.at) === marked("bad")[13]).path.map((p) => p.replace(/ \(.*/, "")), ["keeper.hold", "onCleanup"], "a type's member is read as the object the app fills it with");
  const [ref, call, deep] = marked("unresolved");
  assert.deepEqual(
    unresolved.map((u) => [line(u.at), u.ref, (u.path ?? []).map((p) => p.replace(/ \(.*/, ""))]),
    [
      [ref, "props.take", []],
      [call, "(el) => props.take(el)", ["props.take"]],
      [deep, "(el) => via(el, props.take)", ["via", "f"]],
    ],
    "a ref, or a call in one, it cannot read is said, never passed over",
  );
});

test("no ref in the app registers a cleanup or makes a memo, effect, root or component, and every ref is read", () => {
  const { violations, unresolved } = refScope(APP);
  assert.deepEqual(
    violations.map((f) => `${f.at}: ref -> ${f.path.join(" -> ")}`),
    [],
    "move it to the component that draws the element (its body, or a <Show> child that takes an argument), the ref only keeping the element",
  );
  // A ref whose function the scan cannot find, or a call in one it cannot read (a parameter, a member nothing of the
  // app's fills), is not checked: one appearing here is read by hand, then either made readable or listed with why.
  const calls = (u) => u.path.map((p) => p.replace(/ \(.*/, "")).join(">");
  const listed = (u, [file, path]) => !!u.path && u.at.startsWith(`${file}:`) && calls(u) === path;
  const byHand = (u) => READ_BY_HAND.some((e) => listed(u, e));
  assert.deepEqual(unresolved.filter((u) => !byHand(u)).map((u) => `${u.at}: ${u.ref}${u.path ? ` -> ${u.path.join(" -> ")}` : ""}`), [], "every ref, and every call in one, is read");
  for (const e of READ_BY_HAND) assert.ok(unresolved.some((u) => listed(u, e)), `${e.join(": ")} is read now: take it off READ_BY_HAND`);
});

test("Words reads what its caller gives in its own computations alone, never in its ref, an effect's callback or a frame", () => {
  // Every way it once did, and the ways that are its own.
  const was = `function Words(props: { text: string; live?: boolean; wiki?: string }) {
  let root!: HTMLElement;
  const kept = createMemo(() => ({ text: props.text }));
  const wiki = () => props.wiki;
  createEffect(() => props.live, () => paint(props.text));
  requestAnimationFrame(() => root.append(props.text));
  return <div ref={(el) => { root = el; el.textContent = props.text; }} class={props.live ? "on" : ""}>{props.text}</div>;
}`;
  assert.deepEqual(propReadsOutside(was, "Words").map((r) => Number(r.split(":")[0])), [4, 5, 5, 6, 7], "each read outside is found, a memo's and the JSX's own are not");
  assert.deepEqual(
    propReadsOutside(readFileSync(resolve(APP, "src/md/Words.tsx"), "utf8"), "Words"),
    [],
    "a caller's `text={shut() ? \"\" : words()}` makes a memo as it is read, which halts the app in dev there (PRIMITIVE_IN_EFFECT_CALLBACK): read it in `words` or `given`, and use `told`",
  );
});
