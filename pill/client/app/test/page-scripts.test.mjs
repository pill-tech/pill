// pageScripts and toBlank (page-scripts.mjs), without a browser: a stand-in for Chrome that numbers each tab's scripts as
// it does, or is a while leaving a page. A real tab renewed is browser-renew.test.mjs's; a real page that asks before it
// is left, browser-launch-cleanup.test.mjs's.
import { test } from "node:test";
import assert from "node:assert/strict";
import { pageScripts, toBlank } from "./page-scripts.mjs";

const ADD = "Page.addScriptToEvaluateOnNewDocument";
const REMOVE = "Page.removeScriptToEvaluateOnNewDocument";

/** A browser that numbers each tab's scripts from 1, as Chrome does; `tabs` is what each tab holds. */
function chrome() {
  const tabs = {};
  const send = async (method, params, tab) => {
    const t = (tabs[tab] ??= { n: 0, scripts: new Map() });
    if (method === ADD) return t.scripts.set(String(++t.n), params.source), { identifier: String(t.n) };
    if (method === REMOVE && !t.scripts.delete(params.identifier)) throw new Error("Script not found");
    return { method, params, tab };
  };
  return { send, holds: (tab) => [...(tabs[tab]?.scripts.values() ?? [])] };
}

test("a page's scripts go to its next tab, in order, but for one taken off; each keeps its name", async () => {
  const { send, holds } = chrome();
  let tab = "one";
  const scripts = pageScripts(send, () => tab);
  const a = await scripts.send(ADD, { source: "a" });
  const b = await scripts.send(ADD, { source: "b" });
  const c = await scripts.send(ADD, { source: "c" });
  await scripts.send(REMOVE, a);
  assert.deepEqual(holds("one"), ["b", "c"]);

  tab = "two";
  await scripts.again();
  assert.deepEqual(holds("two"), ["b", "c"]);
  // Chrome's own number for `d` here is the one `c` had in the first tab: each name still takes off its own script.
  const d = await scripts.send(ADD, { source: "d" });
  await scripts.send(REMOVE, c);
  assert.deepEqual(holds("two"), ["b", "d"]);
  await scripts.send(REMOVE, b);
  await scripts.send(REMOVE, d);
  assert.deepEqual(holds("two"), []);

  tab = "three";
  await scripts.again();
  assert.deepEqual(holds("three"), []);
  await assert.rejects(scripts.send(REMOVE, c), /Script not found/, "one already taken off is refused, as Chrome refuses it");
  assert.deepEqual(await scripts.send("Page.navigate", { url: "x" }), { method: "Page.navigate", params: { url: "x" }, tab: "three" }, "any other call goes as it is");
});

/** A page being left: each `location.href` asked for gets the next of `hrefs` (the last from then on), an Error thrown. */
function leaving(hrefs, answer = { frameId: "f" }) {
  const calls = [];
  const send = async (method, params, tab) => {
    calls.push(`${method} ${params.url ?? params.expression} ${tab}`);
    if (method === "Page.navigate") return answer;
    const href = hrefs.length > 1 ? hrefs.shift() : hrefs[0];
    if (href instanceof Error) throw href;
    return { result: { value: href } };
  };
  return { send, calls };
}

test("about:blank by app.send is answered once the page is there, not as Chrome answers; any other page goes as it is", async () => {
  const { send, calls } = leaving(["http://app/", new Error("Inspected target navigated or closed (Runtime.evaluate)"), "about:blank"]);
  const scripts = pageScripts(send, () => "one");
  assert.deepEqual(await scripts.send("Page.navigate", { url: "about:blank" }), { frameId: "f" }, "Chrome's own answer");
  const ask = "Runtime.evaluate location.href one";
  assert.deepEqual(calls.splice(0), ["Page.navigate about:blank one", ask, ask, ask]);
  await scripts.send("Page.navigate", { url: "http://app/" });
  assert.deepEqual(calls, ["Page.navigate http://app/ one"]);
});

test("toBlank: a page not left in time is said to be; a stalled call or a browser gone is thrown at once, as it is", async () => {
  await assert.rejects(toBlank(leaving(["http://app/"]).send, "one", { ms: 60, every: 5 }), /^Error: Page\.navigate: the page was not left for about:blank in 60 ms$/);
  await assert.rejects(toBlank(leaving(["http://app/"], { errorText: "net::ERR_ABORTED" }).send, "one", { ms: 20, every: 5 }), /in 20 ms \(net::ERR_ABORTED\)$/);
  for (const e of [Object.assign(new Error("Runtime.evaluate: no answer from the browser in 60000 ms"), { stalled: true }), new Error("Runtime.evaluate: the browser's debugging socket is closed")]) {
    const { send, calls } = leaving([e]);
    await assert.rejects(toBlank(send, "one"), (x) => x === e);
    assert.equal(calls.length, 2, "not asked again");
  }
});
