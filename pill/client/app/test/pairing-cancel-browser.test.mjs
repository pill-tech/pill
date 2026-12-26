// Cancel on the pairing screens (home/SignIn.tsx, main.tsx), in the built app. It is there while the hub is reached and
// while an approval is waited for; it gives the pairing up at once; and an approval that crosses it signs nothing in.
// Nor does one for a link a newer link replaced, or what either is still told afterwards.
//
// The page's network is the test's (`NET`): every ask for `/pill.json` and every line it opens is kept, answered when
// the test says, and a message can be heard on a line that was already closed, as one queued just before is. The presses
// that a second one follows are the browser's own input, mouse and touch, as a scripted click has no place on the page.
// The last test is against the real hub, for its side of a Cancel.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash, generateKeyPairSync } from "node:crypto";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { J, KEY, wait } from "./tailnet-gate.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");

const NET = `(() => {
  const q = new URLSearchParams(location.search);
  const net = (window.__net = { asks: [], own: [], lines: [], kept: [] });
  // This page's own address, asked beside a pairing, carries no signal; a pairing's own ask, and the field's, do.
  window.fetch = (u, o) => {
    if (!String(u?.url ?? u).endsWith("/pill.json")) return Promise.reject(new TypeError("not in this test"));
    const mine = !!o?.signal;
    return new Promise((res, rej) => {
      const ask = { aborted: false, answer: (body, status = 200) => res(new Response(body, { status, headers: { "content-type": "application/json" } })) };
      (mine ? net.asks : net.own).push(ask);
      o?.signal?.addEventListener("abort", () => ((ask.aborted = true), rej(o.signal.reason)));
      if (!q.has(mine ? "holdask" : "holdown")) mine ? ask.answer('{"url":"/"}') : ask.answer("", 404);
    });
  };
  window.WebSocket = class {
    constructor(url) { this.url = String(url); this.binaryType = ""; this.sent = []; this.closed = 0; this.heard = {}; net.lines.push(this); if (q.has("auto")) setTimeout(() => (this.open(), this.waits()), 30); }
    set onopen(f) { if (f) this.heard.open = f; }
    set onmessage(f) { if (f) this.heard.message = f; }
    set onclose(f) { if (f) this.heard.close = f; }
    set onerror(f) { if (f) this.heard.error = f; }
    send(b) { this.sent.push(JSON.parse(new TextDecoder().decode(new Uint8Array(b).subarray(2)))); }
    close() { this.closed++; }
    open() { this.heard.open({}); }
    say(frame) { const j = new TextEncoder().encode(JSON.stringify(frame)); const o = new Uint8Array(j.length + 2); o[0] = 1; o.set(j, 2); this.heard.message({ data: o.buffer }); }
    waits() { this.say({ t: "pair_waiting", request: "prq_" + net.lines.indexOf(this), expires_at: Date.now() + 900000 }); }
    approve() { const n = net.lines.indexOf(this) + 1; this.say({ t: "paired", device: "dev_" + n, member: "mem_1", token: "token-" + n, hub_key: ${J(KEY)} }); }
    fail() { this.heard.error({}); }
    deny() { this.say({ t: "bye", why: "unpaired", reason: "this screen was denied: ask for a new link" }); }
  };
  // Every config this page ever kept, though a sign-in with no hub behind it may drop it again.
  const set = Storage.prototype.setItem;
  Storage.prototype.setItem = function (k, v) { if (k === "pill.hub") net.kept.push(JSON.parse(v)); return set.call(this, k, v); };
  // Every button a click reaches, and whether the browser made it of real input.
  net.clicks = [];
  addEventListener("click", (e) => net.clicks.push({ on: e.target.closest?.("button")?.textContent.trim() ?? "", at: e.timeStamp, real: e.isTrusted }), true);
  // A newer link opened in this tab, heard in this same task.
  window.__open = (token) => { history.replaceState(null, "", "#k=" + ${J(KEY)} + "&t=" + token); dispatchEvent(new HashChangeEvent("hashchange")); };
})();`;

/** The Cancel on screen, if there is one. */
const CANCEL = `[...document.querySelectorAll('.gate button')].find((b) => b.textContent.trim() === 'Cancel')`;
const pairing = (state) => `document.querySelector('.gpw[data-pairing]')?.dataset.pairing === '${state}'`;
const SIGN_IN = `!!document.querySelector('.gate form input') && !document.querySelector('.gpw')`;
/** What this page kept and shows: its devices, the fault said, and whether it is the sign-in page. */
const STANDS = `(() => ({ kept: __net.kept.map((c) => c.device ?? 'none'), held: localStorage.getItem('pill.hub'), said: document.querySelector('#si-e')?.textContent ?? null, signIn: ${SIGN_IN} }))()`;
const NOTHING = { kept: [], held: null, said: null, signIn: true };

/** Cancel as a person finds it: in view, on top, a finger's height, its words, not focused by itself; then pressed. */
async function pressCancel(page) {
  const seen = await page.run(`(() => {
    const b = ${CANCEL};
    if (!b) return null;
    const r = b.getBoundingClientRect();
    const top = document.elementFromPoint((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    return { onTop: b === top || b.contains(top), inView: r.top >= 0 && r.bottom <= innerHeight, tall: r.height >= 44, focused: document.activeElement === b, only: document.querySelectorAll('.gate .si-a button').length, tab: b.tabIndex };
  })()`);
  assert.deepEqual(seen, { onTop: true, inView: true, tall: true, focused: false, only: 1, tab: 0 }, J(seen));
  await page.run(`(${CANCEL}.click(), true)`);
}

test("Cancel on the pairing screens", async (t) => {
  const app = await openApp({ gate: true, signal: t.signal });
  /** A page of its own opened at a pairing link, given to `use`, then closed. */
  const at = async (q, use) => {
    const page = await app.page(`http://127.0.0.1:${app.port}/?${q}#k=${KEY}&t=pd_one`, { script: NET });
    try {
      await use(page);
    } finally {
      await page.close();
    }
  };
  /** Opened at a link and waiting for an approval. */
  const waiting = (q, use) =>
    at(q, async (page) => {
      await page.until(`__net.lines.length === 1`, 20_000);
      await page.run(`(__net.lines[0].open(), __net.lines[0].waits(), true)`);
      await page.until(pairing("waiting"));
      await use(page);
    });
  try {
    await t.test("Connecting, its address still asked: the ask is aborted, no line is opened", () =>
      at("holdask=1", async (page) => {
        await page.until(`__net.asks.length === 1 && ${pairing("asking")} && !!${CANCEL}`, 20_000);
        await pressCancel(page);
        await page.until(SIGN_IN);
        // Answered all the same: nobody is there to hear it.
        await page.run(`(__net.asks[0].answer('{"url":"/"}'), true)`);
        await wait(300);
        assert.deepEqual(await page.run(STANDS), NOTHING);
        assert.deepEqual(await page.run(`({ aborted: __net.asks[0].aborted, lines: __net.lines.length, hash: location.hash })`), { aborted: true, lines: 0, hash: "" });
      }));

    await t.test("Connecting, its line still opening: closed, and an open already queued sends no token", () =>
      at("", async (page) => {
        await page.until(`__net.lines.length === 1 && ${pairing("asking")} && !!${CANCEL}`, 20_000);
        await pressCancel(page);
        await page.until(SIGN_IN);
        await page.run(`(__net.lines[0].open(), true)`);
        await wait(300);
        assert.deepEqual(await page.run(STANDS), NOTHING);
        assert.deepEqual(await page.run(`({ sent: __net.lines[0].sent.length, closed: __net.lines[0].closed })`), { sent: 0, closed: 1 });
      }));

    await t.test("Waiting for approval: the line is closed, and an approval heard after signs nothing in", () =>
      waiting("", async (page) => {
        await pressCancel(page);
        await page.until(SIGN_IN);
        assert.equal(await page.run(`__net.lines[0].closed`), 1);
        await page.run(`(__net.lines[0].approve(), true)`);
        await wait(500);
        assert.deepEqual(await page.run(STANDS), NOTHING);
        // Nor is another try made: the link is dropped.
        assert.equal(await page.run(`__net.lines.length`), 1);
      }));

    await t.test("an approval heard just before Cancel, at each step of its reading: never both signed in and cancelled", async () => {
      let dropped = 0;
      for (let steps = 0; steps < 12; steps++) {
        await waiting("", async (page) => {
          await page.run(`(async () => { __net.lines[0].approve(); for (let i = 0; i < ${steps}; i++) await null; ${CANCEL}?.click(); return true; })()`);
          await wait(400);
          const now = await page.run(STANDS);
          if (now.signIn) {
            assert.deepEqual(now, NOTHING, `${steps} steps in: cancelled, so nothing is kept`);
            dropped++;
          } else assert.equal(now.kept[0], "dev_1", `${steps} steps in: approved first, so signed in`);
        });
      }
      assert.ok(dropped >= 3, `Cancel won ${dropped} times: the race was met`);
    });

    await t.test("a newer link while the first waits: the first line closes, its late approval signs nothing in, the second signs in as itself", () =>
      waiting("", async (page) => {
        await page.run(`(location.hash = ${J(`#k=${KEY}&t=pd_two`)}, true)`);
        await page.until(`__net.lines.length === 2`);
        assert.equal(await page.run(`__net.lines[0].closed`), 1);
        await page.run(`(__net.lines[1].open(), __net.lines[1].waits(), __net.lines[0].approve(), true)`);
        await page.until(pairing("waiting"));
        await wait(400);
        const now = await page.run(STANDS);
        assert.deepEqual({ kept: now.kept, held: now.held }, { kept: [], held: null }, "the first link's approval is not this screen's");
        assert.ok(await page.run(pairing("waiting")), "and the second still waits");
        assert.deepEqual(await page.run(`__net.lines.map((l) => l.sent.map((f) => f.token))`), [["pd_one"], ["pd_two"]]);
        await page.run(`(__net.lines[1].approve(), true)`);
        await page.until(`__net.kept.length > 0`);
        const kept = await page.run(`__net.kept.map((c) => [c.device, c.token])`);
        assert.ok(kept.every(([d, k]) => d === "dev_2" && k === "token-2"), J(kept));
      }));

    await t.test("an approval heard just before a newer link, at each step of its reading: one of them, never both", async () => {
      let replaced = 0;
      for (let steps = 0; steps < 12; steps++) {
        await waiting("", async (page) => {
          await page.run(`(async () => { __net.lines[0].approve(); for (let i = 0; i < ${steps}; i++) await null; __open("pd_two"); return true; })()`);
          await wait(400);
          const now = await page.run(`({ kept: __net.kept.map((c) => c.device), lines: __net.lines.length, closed: __net.lines[0].closed })`);
          assert.equal(now.closed, 1, `${steps} steps in: the first line is closed either way`);
          if (!now.kept.length) {
            // The approval had been read when it was replaced: the device it made is signed out, on a line that says only that.
            const said = await page.run(`(__net.lines.slice(1).forEach((l) => l.open()), __net.lines.slice(1).map((l) => l.sent.map((f) => [f.t, f.name ?? "", f.token ?? f.args.device])))`);
            const out = [["hello", "", "token-1"], ["cmd", "device.revoke", "dev_1"]];
            const asks = said.filter((l) => l[0][0] === "pair");
            assert.equal(asks.length, 1, `${steps} steps in: one newer pairing: ${J(said)}`);
            assert.equal(asks[0][0][2], "pd_two");
            assert.deepEqual(said.filter((l) => l[0][0] !== "pair"), now.lines === 3 ? [out] : [], `${steps} steps in: ${J(said)}`);
            replaced++;
          } else assert.ok(now.kept.length > 0 && now.kept.every((d) => d === "dev_1"), `${steps} steps in: approved first: ${J(now)}`);
        });
      }
      assert.ok(replaced >= 3, `the newer link won ${replaced} times: the race was met`);
    });

    await t.test("refused while this page's own address is still asked, then cancelled: the refusal is not said later", () =>
      waiting("holdown=1", async (page) => {
        await page.run(`(__net.lines[0].deny(), true)`);
        await page.until(`__net.lines[0].closed === 1`);
        await pressCancel(page);
        await page.until(SIGN_IN);
        await page.run(`(__net.own[0].answer("", 404), true)`);
        await wait(400);
        assert.deepEqual(await page.run(STANDS), NOTHING);
      }));

    await t.test("refused while this page's own address is still asked, then a newer link: the refusal does not take its screen", () =>
      waiting("holdown=1", async (page) => {
        await page.run(`(__net.lines[0].deny(), true)`);
        await page.until(`__net.lines[0].closed === 1`);
        await page.run(`(location.hash = ${J(`#k=${KEY}&t=pd_two`)}, true)`);
        await page.until(`__net.lines.length === 2`);
        await page.run(`(__net.lines[1].open(), __net.lines[1].waits(), __net.own[0].answer("", 404), true)`);
        await page.until(pairing("waiting"));
        await wait(400);
        assert.ok(await page.run(pairing("waiting")), "the second link still waits");
        assert.equal(await page.run(`__net.lines[1].closed`), 0);
        await page.run(`(__net.lines[1].approve(), true)`);
        await page.until(`__net.kept.length > 0`);
        assert.equal(await page.run(`__net.kept[0].device`), "dev_2");
      }));

    await t.test("refused with this page's own address already answered, and cancelled in the same moment: the refusal is not said", async () => {
      const after = [];
      for (const steps of [1, 2, 3]) {
        await waiting("", async (page) => {
          // Cancel `steps` microtasks after the pairing says why it was refused: its caller hears of it in the first, and
          // the sign-in page is told in the third, so the second is a Cancel between the two.
          await page.run(`(() => {
            const warn = console.warn;
            const later = (n, f) => (n ? queueMicrotask(() => later(n - 1, f)) : f());
            console.warn = (...a) => { if (String(a[0]).includes("pairing refused")) later(${steps}, () => ((window.__pressed = !!${CANCEL}), ${CANCEL}?.click())); return warn(...a); };
            __net.lines[0].deny();
            return true;
          })()`);
          await page.until(SIGN_IN);
          await wait(200);
          assert.equal(await page.run(`window.__pressed`), true, `${steps} steps on: Cancel was still there to press`);
          after.push(await page.run(STANDS));
        });
      }
      assert.deepEqual(after.slice(0, 2), [NOTHING, NOTHING]);
      assert.equal(after[2].said, "Denied on your other device.", "a step later the refusal had been said: the second was the moment between");
    });

    await t.test("the same link opened again while it connects and while it waits: left to it, and its approval signs in", () =>
      at("", async (page) => {
        await page.until(`__net.lines.length === 1`, 20_000);
        await page.run(`(__open("pd_one"), true)`);
        await page.run(`(__net.lines[0].open(), __net.lines[0].waits(), true)`);
        await page.until(pairing("waiting"));
        await page.run(`(__open("pd_one"), true)`);
        await wait(400);
        assert.deepEqual(await page.run(`({ lines: __net.lines.length, closed: __net.lines[0].closed, hash: location.hash })`), { lines: 1, closed: 0, hash: "" });
        assert.ok(await page.run(pairing("waiting")));
        await page.run(`(__net.lines[0].approve(), true)`);
        await page.until(`__net.kept.length > 0`);
        assert.equal(await page.run(`__net.kept[0].device`), "dev_1");
      }));

    await t.test("the same link opened again once its hub was not reached: tried again", () =>
      at("", async (page) => {
        await page.until(`__net.lines.length === 1`, 20_000);
        await page.run(`(__net.lines[0].fail(), true)`);
        await page.until(`document.querySelector('#si-e')?.textContent === 'No answer'`);
        await page.run(`(__open("pd_one"), true)`);
        await page.until(`__net.lines.length === 2 && ${pairing("asking")}`);
      }));

    await t.test("Cancel keeps its place and the focus given it from connecting, through waiting, to a hub not reached", () =>
      at("", async (page) => {
        await page.until(`__net.lines.length === 1 && !!${CANCEL}`, 20_000);
        const stands = `(() => { const b = ${CANCEL}; const r = b.getBoundingClientRect(); return { top: r.top, left: r.left, focused: document.activeElement === b, same: b === (window.__first ??= b) }; })()`;
        await page.run(`(${CANCEL}.focus(), true)`);
        const first = await page.run(stands);
        assert.deepEqual([first.focused, first.same], [true, true]);
        await page.run(`(__net.lines[0].open(), __net.lines[0].waits(), true)`);
        await page.until(pairing("waiting"));
        assert.deepEqual(await page.run(stands), first);
        await page.run(`(__net.lines[0].fail(), true)`);
        await page.until(`document.querySelector('#si-e')?.textContent === 'No answer'`);
        assert.deepEqual(await page.run(stands), first);
      }));

    await t.test("a refusal nobody cancelled is still said", () =>
      waiting("", async (page) => {
        await page.run(`(__net.lines[0].deny(), true)`);
        await page.until(`document.querySelector('#si-e')?.textContent === 'Denied on your other device.'`);
        assert.equal(await page.run(`__net.kept.length`), 0);
      }));

    await t.test("an address asked on the sign-in page, then a pairing link opened: the address is given up, its answer signs nothing in", () =>
      at("holdask=1", async (page) => {
        await page.until(`__net.asks.length === 1 && !!${CANCEL}`, 20_000);
        await pressCancel(page);
        await page.until(SIGN_IN);
        await page.run(`(() => { const i = document.querySelector('.gate input'); i.value = '127.0.0.1:1'; i.dispatchEvent(new InputEvent('input', { bubbles: true })); i.form.requestSubmit(); return true; })()`);
        await page.until(`__net.asks.length === 2 && !!document.querySelector('.gate button[aria-busy=true]')`);
        await page.run(`(__open("pd_two"), true)`);
        await page.until(`__net.asks.length === 3 && ${pairing("asking")}`);
        assert.equal(await page.run(`__net.asks[1].aborted`), true);
        await page.run(`(__net.asks[1].answer('{"url":"/","token":"an-address-token"}'), true)`);
        await wait(400);
        assert.deepEqual(await page.run(`__net.kept`), []);
        assert.ok(await page.run(pairing("asking")), "the pairing goes on");
      }));
  } finally {
    await app.close();
  }
});

/** The query and fragment of a pairing link through a relay other than pill.link: a key, and the hub id it gives. */
const RELAY = (() => {
  const key = generateKeyPairSync("ed25519").publicKey.export({ format: "der", type: "spki" }).subarray(-32);
  const bits = [...createHash("sha256").update("pill-link/v1/hub-id").update(key).digest().subarray(0, 20)].map((b) => b.toString(2).padStart(8, "0")).join("");
  const hub = bits.match(/.{5}/g).map((b) => "abcdefghijklmnopqrstuvwxyz234567"[parseInt(b, 2)]).join("");
  return { q: `relay=${encodeURIComponent("https://relay.example.com")}&hub=${hub}`, hash: `#k=${key.toString("base64url")}&t=pd_x` };
})();
const button = (words) => `[...document.querySelectorAll('.gate button')].find((b) => b.textContent.trim() === ${J(words)})`;

test("a second press where Continue, Retry or Connect was gives nothing up; a later one, or a key's, does", async (t) => {
  const app = await openApp({ gate: true, signal: t.signal });
  const mouse = async ({ x, y }, clickCount) => {
    await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
    await app.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", buttons: 1, clickCount });
    await app.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", buttons: 0, clickCount });
  };
  const finger = async ({ x, y }) => {
    await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y, id: 1 }] });
    await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  };
  /** The middle of a button; `low`: near its lower edge instead. */
  const centre = (words, low = false) => app.run(`(() => { const r = ${button(words)}.getBoundingClientRect(); return { x: Math.round(r.left + r.width / 2), y: Math.round(${low} ? r.bottom - 6 : r.top + r.height / 2) }; })()`);
  let loads = 0;
  const open = async ([width, height, touch], q, hash) => {
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
    await app.send("Emulation.setTouchEmulationEnabled", touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    const n = ++loads;
    // Its own document each time: an address that differs in its fragment alone loads nothing.
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?n=${n}${q ? `&${q}` : ""}${hash}` });
    await app.until(`location.search.includes("n=${n}") && !!window.__net && !!document.querySelector('.gate button')`, 30_000);
  };
  /** The sign-in page's field, holding a pairing link of this page's own hub, or `link`. */
  const typed = async (link = `http://127.0.0.1:${app.port}/#k=${KEY}&t=pd_x`) => {
    await app.until(`!!document.querySelector('.gate input')`);
    await app.run(`(() => { const i = document.querySelector('.gate input'); i.value = ${J(link)}; i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
  };
  const DESKTOP = [1440, 900, false];
  const PHONE = [390, 844, true];
  const LANDSCAPE = [844, 390, true];
  const lines = `__net.lines.map((l) => l.closed)`;
  /** Where each begins, what is pressed twice, and how many lines there are once it is trying. */
  const TWICE = [
    ...[DESKTOP, PHONE].flatMap((size) => ["", "auto=1"].map((q) => ({ size, q, hash: "", press: "Continue", make: () => typed(), tries: 1 }))),
    {
      size: LANDSCAPE,
      q: "",
      hash: `#k=${KEY}&t=pd_x`,
      press: "Retry",
      make: async () => {
        await app.until(`__net.lines.length === 1`);
        await app.run(`(__net.lines[0].fail(), true)`);
        await app.until(`!!${button("Retry")}`);
      },
      tries: 2,
    },
    // On a desktop the relay's question stands higher than what follows: Cancel comes over the lower part of Connect.
    ...[DESKTOP, LANDSCAPE].map((size) => ({ size, ...RELAY, low: size === DESKTOP, press: "Connect", make: () => app.until(`!!document.querySelector('[data-relay-confirm]')`), tries: 1 })),
  ];
  try {
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: NET });
    for (const { size, q, hash, press, make, tries, low } of TWICE) {
      await t.test(`${press} pressed twice at ${size[0]} x ${size[1]}, by ${size[2] ? "touch" : "mouse"}${q === "auto=1" ? ", waiting by the second" : ""}`, async () => {
        const push = size[2] ? finger : mouse;
        // The second press has to land within the guard to say anything of it: on a busy machine it may come late, and
        // the two are pressed again.
        for (let again = 1; ; again++) {
          await open(size, q, hash);
          await make();
          // Past the relay question's own guard, and the page still.
          await wait(700);
          const spot = await centre(press, low);
          await app.run(`(__net.clicks.length = 0, true)`);
          await push(spot, 1);
          await wait(120);
          await push(spot, 2);
          await app.until(`__net.clicks.length === 2`);
          const [first, second] = await app.run(`__net.clicks`);
          assert.deepEqual([first.on, second.on], [press, "Cancel"], "Cancel stands where it was");
          assert.ok(first.real && second.real, "real input, not scripted clicks");
          if (second.at - first.at < 450) break;
          assert.ok(again < 5, "no second press landed in time");
        }
        await app.until(`__net.lines.length === ${tries}`);
        await wait(300);
        assert.ok(await app.run(`${pairing("asking")} || ${pairing("waiting")}`), "it goes on");
        assert.equal((await app.run(lines)).at(-1), 0, "its line is not closed");
        // Not muted for good: a press of its own, later, cancels.
        await wait(400);
        await push(await centre("Cancel"), 1);
        await app.until(SIGN_IN);
        assert.equal((await app.run(lines)).at(-1), 1);
      });
    }

    await t.test("Continue pressed twice on a link through another relay: its question stays up, whatever stands there", async () => {
      const [, hub] = /hub=(.+)$/.exec(RELAY.q);
      for (const [size, push] of [[DESKTOP, mouse], [PHONE, finger], [LANDSCAPE, finger]]) {
        await open(size, "", "");
        await typed(`https://relay.example.com/pair/${hub}${RELAY.hash}`);
        await wait(300);
        const spot = await centre("Continue");
        await app.run(`(__net.clicks.length = 0, true)`);
        await push(spot, 1);
        await wait(120);
        await push(spot, 2);
        await wait(400);
        const clicks = await app.run(`__net.clicks`);
        console.log(`step: ${size[0]} x ${size[1]}: the second press on ${J(clicks[1]?.on ?? "nothing")}, ${Math.round((clicks[1]?.at ?? 0) - clicks[0].at)} ms after`);
        assert.ok(await app.run(`!!document.querySelector('[data-relay-confirm]')`), `${size[0]} x ${size[1]}: ${J(clicks)}`);
        assert.equal(await app.run(`__net.lines.length`), 0, "and nothing is dialled");
      }
    });

    await t.test("Enter on a focused Cancel cancels at once", async () => {
      await open(DESKTOP, "", `#k=${KEY}&t=pd_x`);
      await app.until(`__net.lines.length === 1 && !!${CANCEL}`);
      // Tried again just now, so a pointer's press would be let go: a key's is not.
      await app.run(`(__net.lines[0].fail(), true)`);
      await app.until(`!!${button("Retry")}`);
      await app.run(`(${button("Retry")}.click(), ${CANCEL}.focus(), true)`);
      await app.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
      await app.send("Input.dispatchKeyEvent", { type: "char", key: "Enter", code: "Enter", text: "\r", windowsVirtualKeyCode: 13 });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Enter", code: "Enter", windowsVirtualKeyCode: 13 });
      await app.until(SIGN_IN);
      const { on, real } = (await app.run(`__net.clicks`)).at(-1);
      assert.deepEqual({ on, real }, { on: "Cancel", real: true });
      assert.deepEqual(await app.run(STANDS), NOTHING);
    });
  } finally {
    await app.close();
  }
});

test("Cancel against the real hub: the request leaves it, its link is dead, and Approve lets nobody in", async (t) => {
  const app = await openApp({ signal: t.signal });
  const hub = (...args) => JSON.parse(execFileSync(HUB, [...args, "--data", app.hub]).toString());
  const workspace = () => hub("get", "rows", J({ kind: "workspace" })).result[0].row;
  const request = () => workspace().pairing_requests?.at(-1);
  const devices = () => hub("get", "rows", J({ kind: "device" })).result.length;
  try {
    const made = hub("cmd", "device.pair_link", J({ via: "local" }));
    const link = J(made).match(/#k=[^"\\]+/)?.[0];
    assert.ok(link, J(made));
    const before = devices();
    const page = await app.page(`http://127.0.0.1:${app.port}/${link}`);
    try {
      await page.until(pairing("waiting"), 30_000);
      assert.equal(request().state, "waiting");
      await pressCancel(page);
      await page.until(SIGN_IN);
      for (let i = 0; i < 100 && request().state === "waiting"; i++) await wait(100);
      const asked = request();
      assert.equal(asked.state, "ended");
      assert.equal(workspace().enrollments.find((e) => e.id === asked.enrollment).revoked, true);
      // Refused by the hub's program with an answer or an exit code: either way, nobody is let in.
      let approved = true;
      try {
        approved = hub("cmd", "device.approve_pairing", J({ request: asked.id })).ok;
      } catch {
        approved = false;
      }
      assert.notEqual(approved, true);
      await wait(500);
      assert.equal(devices(), before, "no device was made");
      assert.equal(await page.run(`localStorage.getItem('pill.hub')`), null);
      assert.ok(await page.run(SIGN_IN));
    } finally {
      await page.close();
    }
  } finally {
    await app.close();
  }
});
