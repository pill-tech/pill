// A Link spend the member said no to, that Link let through all the same, in the real app on a real hub: its page still
// opens it in Link and checks it again, and never takes a second answer. A check that fails says so on the page; one that
// finds it not cancelled leaves it as it is; one that finds it cancelled is read from the hub's record at once, and the
// two buttons go. Beside it, the thread's card of a held one: its chips and quiet buttons are told apart from the card.
// And the page left open while the hub hears what Link did: it says so by itself, with a notice in the Inbox until Link
// cancels the payment.
//
// No Link account is ever reached. In the first, the first check is the hub's own (no machine keeps the account, so it is
// refused); what the later two say, and what the record then says of the ask, is stood in on the sync worker's line. In
// the others nothing is stood in: the hub says by itself that it could not ask Link to cancel one, its demo seat says what
// became of the payment after, and the record, the line and the page do the rest.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { openApp } from "./browser.mjs";
import { HUB, cmd, rows } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const REQUEST = "lsrq_9RecoverExample";

/** The icon beside the toast that says `words`. */
const iconBeside = (app, words) => app.run(`[...document.querySelectorAll('.u-toast-card')].find((t) => t.textContent.includes(${J(words)}))?.querySelector('.u-toast-ic use')?.getAttribute('href')?.split('#').pop() ?? null`);

/** While `__link` is set, a check answers with it (`status` and `settled`, where it names them), or, where it `fails`, that it
 *  could not be done, with no reason; once one has answered `over`, the record's ask holds no reason any more, and once one has
 *  answered `through`, that Link let it through: a read asked before that, as the check before it asks for, still says what was
 *  so. One that `waits` answers when the test calls `__answer`. The record's own reads are counted (`__reads`): the next `holds`
 *  of them are never answered (`__heldReads`), and while it is `unread`, none is. `__moves(spec)`: the ask the copy holds moves
 *  on, as the hub's line says it. */
const LINK_STUB = `(() => {
  const reads = new Map();
  let left = "";
  const held = new Map();
  let moved = null, rev = 0;
  const ours = (row) => row?.parts?.some?.((p) => p.spec?.spend_request_id === ${J(REQUEST)});
  const now = (row) => ({ ...row, parts: row.parts.map((p) => (p.spec?.spend_request_id === ${J(REQUEST)} ? { ...p, spec: { ...p.spec, ...moved } } : p)) });
  globalThis.__reads = 0;
  globalThis.__heldReads = 0;
  globalThis.__moves = (spec) => {
    moved = { ...moved, ...spec };
    for (const { from, value } of [...held.values()]) from.dispatchEvent(new MessageEvent("message", { data: { op: "values", values: [{ ...value, value: now(value.value) }], rev } }));
    return held.size;
  };
  const Real = globalThis.Worker;
  globalThis.__checks = [];
  globalThis.__answers = 0;
  globalThis.Worker = class extends Real {
    constructor(...a) {
      super(...a);
      this.addEventListener("message", (ev) => {
        const d = ev.data;
        if (ev.isTrusted && d?.op === "values") {
          rev = d.rev;
          for (const v of d.values) {
            if (!ours(v.value)) continue;
            held.set(v.sub, { from: this, value: { ...v } });
            if (moved) v.value = now(v.value);
          }
        }
        const then = d?.op === "reply" ? reads.get(d.req) : undefined;
        if (!then) return;
        reads.delete(d.req);
        for (const row of d.value?.rows ?? []) for (const p of row.parts ?? []) {
          if (p.spec?.spend_request_id !== ${J(REQUEST)}) continue;
          p.spec.approval_status = then === "over" ? "canceled" : "requires_action";
          if (then === "over") delete p.spec.next_action;
          else p.spec.next_action = { kind: "not_cancelled", display_message: "Check the payment in Link." };
        }
      });
    }
    postMessage(m, ...rest) {
      if (m?.op === "get" && m.ask?.name === "record.rows") {
        if (left) reads.set(m.req, left);
        globalThis.__reads++;
        const link = globalThis.__link;
        if (link?.holds) return void (link.holds--, globalThis.__heldReads++);
        if (link?.unread) return void setTimeout(() => this.dispatchEvent(new MessageEvent("message", { data: { op: "reply", req: m.req, failed: "the hub is busy" } })), 50);
      }
      if (m?.op === "cmd" && m.name === "ask.answer") globalThis.__answers++;
      if (m?.op === "cmd" && m.name === "integration.spend_check") {
        globalThis.__checks.push(m.args);
        const says = globalThis.__link;
        if (says) {
          const output = { kind: "integration_spend_checked", spend_request_id: ${J(REQUEST)}, approval_status: says.status ?? (says.over ? "canceled" : "requires_action"), settled: says.settled ?? !!says.over };
          const answer = () => {
            if (says.over || says.through) left = says.over ? "over" : "through";
            const answer = says.fails ? { id: m.id, ok: false, code: "failed", reason: "" } : { id: m.id, ok: true, rev: 0, output };
            this.dispatchEvent(new MessageEvent("message", { data: { op: "answer", answer } }));
          };
          if (says.waits) globalThis.__answer = answer;
          else setTimeout(answer, 50);
          return;
        }
      }
      return super.postMessage(m, ...rest);
    }
  };
})();`;

function raised(hub, thread, title, request, kind) {
  const spec = { id: "spend", kind: "spend", vendor: "Corner Catering", item: "Lunch for ten", amount: 14000, currency: "usd", how_often: "once", integration_id: "stripe-link", approval_url: `https://app.link.com/spend-requests/${request}`, spend_request_id: request, approval_status: "requires_action", next_action: { kind, display_message: "Check the payment in Link." } };
  execFileSync(HUB, ["cmd", "ask.raise", J({ thread, title, context: "This thread asked to pay with Stripe Link.", parts: [spec], blocking: false }), "--as-hub", "--data", hub], { stdio: ["ignore", "pipe", "pipe"], timeout: 20_000 });
  const ask = rows(hub, "ask").find((a) => a.title === title);
  assert.ok(ask, `${title} raised`);
  return ask.id;
}

/** The hub takes a no to Link itself, and Link is not on the test's machine: once it has said so on the ask, nothing it writes
 *  comes after what the test does. */
async function notHeard(hub, ask) {
  const until = Date.now() + 30_000;
  while (rows(hub, "ask").find((a) => a.id === ask)?.parts[0].spec.next_action?.resolution !== "cancel_unconfirmed") {
    assert.ok(Date.now() < until, "the hub said that Link did not confirm it");
    await new Promise((done) => setTimeout(done, 200));
  }
}

for (const [view, width, height] of [["desktop", 1440, 900], ["phone", 390, 844]]) {
  test(`a denied spend Link did not cancel is looked at and checked again, never answered again (${view})`, { timeout: 240_000 }, async (t) => {
    const app = await openApp({ width, height, plugins: true, signal: t.signal });
    try {
      const hub = app.hub;
      const project = app.world.projects[0];
      cmd(hub, "thread.create", { project, title: "Book the lunch" });
      const thread = rows(hub, "thread").find((t) => t.title === "Book the lunch").id;
      const denied = raised(hub, thread, "Pay 140.00 USD to Corner Catering", REQUEST, "not_cancelled");
      raised(hub, thread, "Pay 140.00 USD to Corner Catering again", "lsrq_9HeldExample", "terms_changed");
      cmd(hub, "ask.answer", { ask: denied, part: "spend", value: { kind: "no" }, through: "the app" });
      assert.equal(rows(hub, "ask").find((a) => a.id === denied).state, "answered");

      await app.send("Page.addScriptToEvaluateOnNewDocument", { source: LINK_STUB });
      await app.send("Page.navigate", { url: "about:blank" });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/inbox/${denied}` });
      const spa = `document.querySelector('.main.akv .spa[data-request-id="${REQUEST}"]')`;
      const buttons = () => app.run(`[...(${spa}?.querySelectorAll('button') ?? [])].map((b) => [b.textContent.trim(), b.disabled])`);
      const press = () => app.run(`(() => { const b = [...${spa}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Cancel again' && !b.disabled); b?.click(); return !!b; })()`);
      const says = (words) => `[...document.querySelectorAll('.u-toast-card')].some((t) => t.textContent.includes(${J(words)}))`;
      await app.until(`!!${spa}`, 30_000);
      assert.deepEqual(await buttons(), [["Open in Link", false], ["Cancel again", false]], "to look and to check, and nothing to answer");
      assert.match(await app.run(`${spa}.textContent`), /Denied.*Approved in Link.*Not cancelled/s);
      assert.equal(await app.run(`${spa}.textContent.includes('Check the payment in Link.')`), false, "its heading and its button say so already");
      assert.deepEqual(await app.run(`[...${spa}.querySelectorAll('.slink-fault')].map((c) => c.textContent.trim())`), ["Not cancelled"], "the one loud word");

      // The hub's own answer: it cannot check it, and the page says so.
      assert.ok(await press());
      await app.until(`!!${spa}?.querySelector('.spa-why')?.textContent.trim()`, 30_000);
      assert.deepEqual(await buttons(), [["Open in Link", false], ["Cancel again", false]]);

      // One that did not go out, with nothing said of why: not sent, as a Deny that did not; never that it was not checked.
      await app.run(`(globalThis.__link = { fails: true }, true)`);
      assert.ok(await press());
      await app.until(`${spa}?.querySelector('.spa-why')?.textContent.trim() === 'Not sent'`, 15_000);

      // Still not cancelled: told so, and left as it is.
      await app.run(`(globalThis.__link = {}, true)`);
      assert.ok(await press());
      await app.until(says("Not cancelled"), 15_000);
      assert.equal(await iconBeside(app, "Not cancelled"), "i-warn", "no tick beside a payment that still stands");
      assert.deepEqual(await buttons(), [["Open in Link", false], ["Cancel again", false]]);
      assert.equal(await app.run(`!!${spa}.querySelector('.spa-why')`), false, "the last failure goes with a check that ran");

      // Cancelled now: read again at once, and nothing is left to do.
      await app.run(`(globalThis.__link = { over: true }, true)`);
      assert.ok(await press());
      await app.until(`!!${spa} && !${spa}.querySelector('button') && !${spa}.querySelector('.spa-step')`, 15_000);
      assert.deepEqual(await app.run(`[...${spa}.querySelectorAll('.u-chip')].map((c) => c.textContent.trim())`), ["Cancelled"], "said once");
      assert.deepEqual(await app.run(`[globalThis.__checks.length, globalThis.__answers]`), [4, 0], "four checks, and no second answer");
      assert.equal(rows(hub, "ask").find((a) => a.id === denied).parts[0].answer.value.kind, "no");

      // In the thread, a held one's card: every pill has a fill of its own.
      await app.run(`__pill.go({ project: ${J(project)}, screen: ${J({ kind: "thread", id: thread })} })`);
      const card = `document.querySelector('.spa.spa-inl[data-request-id="lsrq_9HeldExample"]')`;
      await app.until(`!!${card}`, 30_000);
      assert.match(await app.run(`${card}.textContent`), /Not confirmed.*Approved in Link.*Amount or currency changed/s);
      const flat = await app.run(`(() => {
        const c = ${card};
        const fill = (e) => { for (; e; e = e.parentElement) { const b = getComputedStyle(e).backgroundColor; if (b && b !== 'transparent' && !/, 0\\)$/.test(b)) return b; } return ''; };
        const under = fill(c);
        return [...c.querySelectorAll('.u-chip, .u-btn')].filter((e) => e.getClientRects().length && fill(e) === under).map((e) => e.textContent.trim());
      })()`);
      assert.deepEqual(flat, [], "none is the card's own tone");
    } finally {
      await app.close();
    }
  });
}

// One whose cancel Link did not confirm. Link had approved it, in Dark on a desktop: its page is the filled button, and a
// check the quiet one. It only waited, in Light on a phone, as a hub kept it that did not tell the two apart: Link's page,
// where it could still be approved, is not opened from here at all.
for (const [view, width, height, mode, kind, shown] of [["desktop, Dark", 1440, 900, "ink", "terms_changed", ["Open in Link*", "Cancel again"]], ["phone, Light", 390, 844, "paper", "cancel_unconfirmed", ["Cancel again"]]]) {
  test(`a denied spend whose cancel is not confirmed is checked again in place, and says so while it is not (${view})`, { timeout: 240_000 }, async (t) => {
    const app = await openApp({ width, height, plugins: true, signal: t.signal });
    try {
      const hub = app.hub;
      cmd(hub, "thread.create", { project: app.world.projects[0], title: "Book the lunch" });
      const thread = rows(hub, "thread").find((t) => t.title === "Book the lunch").id;
      const ask = raised(hub, thread, "Pay 140.00 USD to Corner Catering", REQUEST, kind);
      cmd(hub, "ask.answer", { ask, part: "spend", value: { kind: "no" }, through: "the app" });
      await notHeard(hub, ask);
      await app.send("Page.addScriptToEvaluateOnNewDocument", { source: LINK_STUB });
      await app.send("Page.navigate", { url: "about:blank" });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/inbox/${ask}` });
      const spa = `document.querySelector('.main.akv .spa[data-request-id="${REQUEST}"]')`;
      await app.until(`!!${spa}?.querySelector('.spa-acts .u-btn') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
      const buttons = () => app.run(`[...${spa}.querySelectorAll('.spa-acts .u-btn')].map((b) => b.textContent.trim() + (b.classList.contains('pri') ? '*' : ''))`);
      assert.deepEqual(await buttons(), shown);
      // The check is the last of them.
      const press = () => app.run(`(() => { const b = [...${spa}.querySelectorAll('.spa-acts .u-btn')].at(-1); if (b.disabled) return false; b.click(); return true; })()`);
      const toasts = () => app.run(`[...document.querySelectorAll('.u-toast-card')].map((t) => t.textContent)`);
      const says = (words) => `[...document.querySelectorAll('.u-toast-card')].some((t) => t.textContent.includes(${J(words)}))`;

      // While it checks: the spinner is seen on its button, and on a filled one too, and no button moves or changes its width.
      const places = () => app.run(`[...${spa}.querySelectorAll('.spa-acts .u-btn')].map((b) => { const r = b.getBoundingClientRect(); return [r.left, r.width]; })`);
      const before = await places();
      await app.run(`(globalThis.__link = { waits: true }, true)`);
      assert.ok(await press());
      await app.until(`!!${spa}.querySelector('.u-btn[aria-busy="true"] .u-spin') && !!globalThis.__answer`, 15_000);
      assert.deepEqual(await places(), before, "nothing moves under the pointer");
      const look = (filled) => app.run(`(() => {
        const b = ${spa}.querySelector('.u-btn[aria-busy="true"]'), s = b.querySelector('.u-spin'), i = s.querySelector('i');
        b.classList.toggle('pri', ${filled});
        const [at, over] = [b.getBoundingClientRect(), s.getBoundingClientRect()];
        const drawn = {
          ink: getComputedStyle(i).borderTopColor, words: getComputedStyle(b).color, fill: getComputedStyle(b).backgroundColor,
          said: getComputedStyle(b.querySelector('.spa-check-w')).visibility,
          off: Math.abs(at.left + at.width / 2 - over.left - over.width / 2),
        };
        b.classList.remove('pri');
        return drawn;
      })()`);
      for (const filled of [false, true]) {
        const drawn = await look(filled);
        assert.notEqual(drawn.ink, drawn.fill, `filled ${filled}: the spinner is not the button's own fill`);
        assert.equal(drawn.ink, drawn.words, `filled ${filled}: it is in the button's ink`);
        assert.equal(drawn.said, "hidden", "in place of its words");
        assert.ok(drawn.off < 1, `in the middle of the button: ${drawn.off}`);
      }

      // Link still did not say: never told that it was checked.
      await app.run(`(globalThis.__answer(), true)`);
      await app.until(says("Not confirmed yet"), 15_000);
      assert.equal(await iconBeside(app, "Not confirmed yet"), "i-warn", "no tick beside a cancel not known to have worked");
      assert.equal((await toasts()).some((words) => words.includes("Checked") || words.includes("Cancelled")), false, "nobody could cancel it");
      assert.deepEqual(await buttons(), shown);

      // Known now to have been let through: the check's answer reads the same, and the toast goes by the ask as it left it.
      await app.until(`![...document.querySelectorAll('.u-toast-card')].some((t) => t.textContent.includes("Not confirmed yet"))`, 20_000);
      await app.run(`(globalThis.__link = { through: true }, true)`);
      await app.until(`![...${spa}.querySelectorAll('.spa-acts .u-btn')].at(-1).disabled`, 15_000);
      assert.ok(await press());
      await app.until(says("Not cancelled"), 15_000);
      assert.equal(await iconBeside(app, "Not cancelled"), "i-warn", "no tick beside a payment that still stands");
      assert.equal((await toasts()).some((words) => words.includes("Not confirmed yet")), false, "Link gave its word");
      await app.until(`/Not cancelled/.test(${spa}?.textContent ?? '')`, 15_000);
      assert.deepEqual(await buttons(), ["Open in Link*", "Cancel again"]);
      await app.until(`!${says("Not cancelled")}`, 20_000);

      // Cancelled there now.
      await app.run(`(globalThis.__link = { over: true }, true)`);
      await app.until(`![...${spa}.querySelectorAll('.spa-acts .u-btn')].at(-1).disabled`, 15_000);
      assert.ok(await press());
      await app.until(says("Cancelled"), 15_000);
      assert.equal(await iconBeside(app, "Cancelled"), "i-check", "it is over");
      await app.until(`!!${spa} && !${spa}.querySelector('button')`, 15_000);
      assert.deepEqual(await app.run(`[globalThis.__checks.length, globalThis.__answers]`), [3, 0], "three checks, and no second answer");
    } finally {
      await app.close();
    }
  });
}

// One Link let through that is not over yet, its approval's time long past: followed still, it is neither expired, nor to be
// approved, nor denied (Link cancels none there), on its page and on its thread's card. One that only waits is all of them.
for (const [view, width, height] of [["desktop", 1440, 900], ["phone", 390, 844]]) {
  test(`a spend on its way is never called expired, nor to be approved again (${view})`, { timeout: 240_000 }, async (t) => {
    const app = await openApp({ width, height, plugins: true, signal: t.signal });
    try {
      const hub = app.hub;
      if (view === "phone") await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const project = app.world.projects[0];
      cmd(hub, "thread.create", { project, title: "Book the lunch" });
      const thread = rows(hub, "thread").find((t) => t.title === "Book the lunch").id;
      for (const [approval_status, request, heading, chips, buttons] of [
        ["submitted", "lsrq_9SentExample", "Spend in Link", ["Payment submitted"], ["Open in Link", "Check status"]],
        ["settled", "lsrq_9SettledExample", "Spend in Link", ["Settled"], ["Open in Link", "Check status"]],
        ["pending_approval", "lsrq_9LapsedExample", "Approve this spend in Link", ["Waiting for approval", "Expired"], ["Approve in Link*", "Check status", "Deny"]],
      ]) {
        const title = `Pay 140.00 USD, ${approval_status}`;
        const spec = { id: "spend", kind: "spend", vendor: "Corner Catering", item: "Lunch for ten", amount: 14000, currency: "usd", how_often: "once", integration_id: "stripe-link", approval_url: `https://app.link.com/spend-requests/${request}`, spend_request_id: request, approval_status, expires_at: Date.now() - 60_000 };
        execFileSync(HUB, ["cmd", "ask.raise", J({ thread, title, context: "This thread asked to pay with Stripe Link.", parts: [spec], blocking: false }), "--as-hub", "--data", hub], { stdio: ["ignore", "pipe", "pipe"], timeout: 20_000 });
        const ask = rows(hub, "ask").find((a) => a.title === title).id;
        const drawn = (spa) => app.run(`[[...${spa}.querySelectorAll('.u-chip')].map((c) => c.textContent.trim()), [...${spa}.querySelectorAll('.spa-acts .u-btn')].map((b) => b.textContent.trim() + (b.classList.contains('pri') ? '*' : '')).filter((w) => !/^(Open thread|Dismiss)/.test(w))]`);
        await app.run(`(location.hash = ${J(`#/inbox/${ask}`)}, true)`);
        const page = `document.querySelector('.main.akv .spa[data-request-id="${request}"]')`;
        await app.until(`!!${page}?.querySelector('.spa-acts .u-btn')`, 30_000);
        assert.equal(await app.run(`document.querySelector('.main.akv .akv-q').textContent.trim()`), heading);
        assert.deepEqual(await drawn(page), [chips, buttons], approval_status);
        await app.run(`__pill.go({ project: ${J(project)}, screen: ${J({ kind: "thread", id: thread })} })`);
        const card = `document.querySelector('.spa.spa-inl[data-request-id="${request}"]')`;
        await app.until(`!!${card}?.querySelector('.spa-acts .u-btn')`, 30_000);
        assert.deepEqual(await drawn(card), [chips, buttons], `${approval_status}, its card`);
        // The card is a phone's narrowest place for them: its two share a row there.
        if (view !== "phone" || buttons.length !== 2) continue;
        for (const wide of [360, 390]) {
          await app.send("Emulation.setDeviceMetricsOverride", { width: wide, height, deviceScaleFactor: 0, mobile: true });
          await app.until(`innerWidth === ${wide}`, 5_000);
          const at = await app.run(`(() => { const c = ${card}.getBoundingClientRect(); return [...${card}.querySelectorAll('.spa-acts .u-btn')].slice(0, 2).map((b) => { const r = b.getBoundingClientRect(); return [Math.round(r.top), r.left >= c.left && r.right <= c.right]; }); })()`);
          assert.deepEqual(at, [[at[0][0], true], [at[0][0], true]], `${approval_status}: one row at ${wide}px`);
        }
      }
    } finally {
      await app.close();
    }
  });
}

// The page is never opened again in between: what a check said while it only waited is no word on what the hub says after.
test("a spend checked while it waited is drawn as sent once it is, on the page left open", { timeout: 240_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  try {
    const hub = app.hub;
    cmd(hub, "thread.create", { project: app.world.projects[0], title: "Book the lunch" });
    const thread = rows(hub, "thread").find((t) => t.title === "Book the lunch").id;
    const title = "Pay 140.00 USD to Corner Catering";
    const spec = { id: "spend", kind: "spend", vendor: "Corner Catering", item: "Lunch for ten", amount: 14000, currency: "usd", how_often: "once", integration_id: "stripe-link", approval_url: `https://app.link.com/spend-requests/${REQUEST}`, spend_request_id: REQUEST, approval_status: "pending_approval", expires_at: Date.now() - 60_000 };
    execFileSync(HUB, ["cmd", "ask.raise", J({ thread, title, context: "This thread asked to pay with Stripe Link.", parts: [spec], blocking: false }), "--as-hub", "--data", hub], { stdio: ["ignore", "pipe", "pipe"], timeout: 20_000 });
    const ask = rows(hub, "ask").find((a) => a.title === title).id;
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: LINK_STUB });
    await app.send("Page.navigate", { url: "about:blank" });
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/inbox/${ask}` });
    const spa = `document.querySelector('.main.akv .spa[data-request-id="${REQUEST}"]')`;
    await app.until(`!!${spa}?.querySelector('.spa-acts .u-btn')`, 30_000);
    const drawn = () => app.run(`[document.querySelector('.main.akv .akv-q').textContent.trim(), [...${spa}.querySelectorAll('.u-chip')].map((c) => c.textContent.trim()), [...${spa}.querySelectorAll('.spa-acts .u-btn')].map((b) => b.textContent.trim() + (b.classList.contains('pri') ? '*' : ''))]`);
    const press = async () => {
      await app.until(`[...${spa}.querySelectorAll('.spa-acts .u-btn')].some((b) => b.textContent.trim() === 'Check status' && !b.disabled)`, 15_000);
      await app.run(`([...${spa}.querySelectorAll('.spa-acts .u-btn')].find((b) => b.textContent.trim() === 'Check status').click(), true)`);
    };
    const says = (words) => `[...document.querySelectorAll('.u-toast-card')].some((t) => t.textContent.includes(${J(words)}))`;
    const waiting = ["Approve this spend in Link", ["Waiting for approval", "Expired"], ["Approve in Link*", "Check status", "Deny"]];
    assert.deepEqual(await drawn(), waiting);
    await app.run(`(globalThis.__same = ${spa}, globalThis.__link = { status: "pending_approval", settled: false }, true)`);
    await press();
    await app.until(says("Waiting for approval"), 15_000);
    assert.deepEqual(await drawn(), waiting, "as it was");

    for (const [approval_status, word] of [["submitted", "Payment submitted"], ["settled", "Settled"]]) {
      assert.ok(await app.run(`__moves(${J({ approval_status })})`), "the page holds the ask");
      await app.until(`${spa}?.dataset.status === ${J(approval_status)}`, 15_000);
      assert.deepEqual(await drawn(), ["Spend in Link", [word], ["Open in Link", "Check status"]], approval_status);
    }
    assert.ok(await app.run(`globalThis.__same.isConnected && globalThis.__same === ${spa}`), "the same card all along");

    // Link's last word on it, as a check hears it before the ask does: nothing is left to approve or deny, and no button for
    // either is drawn on the way there.
    await app.run(`(() => {
      const acts = () => [...${spa}.querySelectorAll('.spa-acts .u-btn')].map((b) => b.textContent.trim());
      globalThis.__drawn = new Set();
      new MutationObserver(() => acts().forEach((b) => globalThis.__drawn.add(b))).observe(${spa}, { childList: true, subtree: true, characterData: true });
      globalThis.__link = { status: "succeeded", settled: true };
      return true;
    })()`);
    await press();
    await app.until(says("Completed"), 15_000);
    assert.deepEqual((await drawn()).slice(1), [["Completed"], ["Check status"]]);
    assert.deepEqual((await app.run(`[...globalThis.__drawn]`)).filter((b) => /Approve|Deny/.test(b)), [], "nor for a moment");

    // The row moves on, and waits: by its own word again.
    assert.ok(await app.run(`__moves(${J({ approval_status: "pending_approval" })})`), "the page holds the ask");
    await app.until(`${spa}?.dataset.status === "pending_approval"`, 15_000);
    assert.deepEqual(await drawn(), waiting, "asked still");
    // An ending the ask did not take: it is the member's to deny yet.
    await app.run(`(globalThis.__link = { status: "succeeded", settled: false }, true)`);
    await app.until(`!document.querySelector('.u-toast-card')`, 30_000);
    await press();
    await app.until(says("Checked"), 15_000);
    assert.deepEqual((await drawn())[2], ["Approve in Link*", "Check status", "Deny"], "no answer of theirs is taken away");
  } finally {
    await app.close();
  }
});

// A check after a no reads the record once, for the page and for what it says of it; where that read is slow or fails, it goes
// by what the page shows by then, which the hub's line may have told meanwhile.
test("a check whose read of the ask is slow or fails never says what the page no longer does", { timeout: 240_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  try {
    const hub = app.hub;
    cmd(hub, "thread.create", { project: app.world.projects[0], title: "Book the lunch" });
    const thread = rows(hub, "thread").find((t) => t.title === "Book the lunch").id;
    const ask = raised(hub, thread, "Pay 140.00 USD to Corner Catering", REQUEST, "terms_changed");
    cmd(hub, "ask.answer", { ask, part: "spend", value: { kind: "no" }, through: "the app" });
    await notHeard(hub, ask);
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: LINK_STUB });
    await app.send("Page.navigate", { url: "about:blank" });
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/inbox/${ask}` });
    const spa = `document.querySelector('.main.akv .spa[data-request-id="${REQUEST}"]')`;
    const check = `[...(${spa}?.querySelectorAll('.spa-acts .u-btn') ?? [])].at(-1)`;
    const said = (words) => `[...document.querySelectorAll('.u-toast-card')].some((t) => t.textContent.includes(${J(words)}))`;
    const press = async (link) => {
      await app.until(`!!${check} && !${check}.disabled && !document.querySelector('.u-toast-card')`, 30_000);
      await app.run(`(globalThis.__link = ${J(link)}, globalThis.__reads = 0, ${check}.click(), true)`);
    };
    await app.until(`/Cancellation not confirmed/.test(${spa}?.textContent ?? '')`, 30_000);

    await press({});
    await app.until(said("Not confirmed yet"), 15_000);
    assert.equal(await app.run(`globalThis.__reads`), 1, "read once");

    await press({ unread: true });
    await app.until(said("Not confirmed yet"), 15_000);
    assert.match(await app.run(`${spa}.textContent`), /Cancellation not confirmed/, "as the page says still");

    // Its read never comes back; the hub says meanwhile that Link let the payment through, and the page with it.
    await press({ holds: 1 });
    await app.until(`globalThis.__heldReads === 1`, 15_000);
    execFileSync(HUB, ["cmd", "hub.ask_spend_status", J({ ask, spend_request_id: REQUEST, approval_status: "requires_action", next_action: { kind: "not_cancelled", display_message: "Check the payment in Link." } }), "--as-hub", "--data", hub], { stdio: ["ignore", "pipe", "pipe"], timeout: 20_000 });
    await app.until(`/Not cancelled/.test(${spa}?.textContent ?? '') && !!document.querySelector('.u-toast-card')`, 15_000);
    assert.deepEqual(await app.run(`[${said("Not cancelled")}, ${said("Not confirmed yet")}]`), [true, false], "never what the page showed before it");

    // And again, where the hub says meanwhile that it is over: nothing is left of it to be said to stand.
    await press({ holds: 1 });
    await app.until(`globalThis.__heldReads === 2`, 15_000);
    execFileSync(HUB, ["cmd", "hub.ask_spend_status", J({ ask, spend_request_id: REQUEST, approval_status: "canceled" }), "--as-hub", "--data", hub], { stdio: ["ignore", "pipe", "pipe"], timeout: 20_000 });
    await app.until(`!!${spa} && !${spa}.querySelector('button') && !!document.querySelector('.u-toast-card')`, 15_000);
    assert.deepEqual(await app.run(`[${said("Checked")}, ${said("Not cancelled")}, ${said("Not confirmed yet")}]`), [true, false, false], "nor that one over still stands");
    assert.notEqual(await iconBeside(app, "Checked"), "i-warn");
  } finally {
    await app.close();
  }
});

test("a denied spend's open page says what Link did as the hub hears it, and the Inbox says one was not cancelled until it is", { timeout: 240_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  try {
    const hub = app.hub;
    const project = app.world.projects[0];
    const seat = (name, args) => execFileSync(HUB, ["cmd", name, J(args), "--as-hub", "--data", hub], { stdio: ["ignore", "pipe", "pipe"], timeout: 20_000 });
    cmd(hub, "thread.create", { project, title: "Print the badges" });
    const thread = rows(hub, "thread").find((t) => t.title === "Print the badges").id;
    const request = "lsrq_9LiveExample";
    const title = "Pay 86.00 USD to Lakeside Print";
    const spec = { id: "spend", kind: "spend", vendor: "Lakeside Print", item: "Forty badges", amount: 8600, currency: "usd", how_often: "once", integration_id: "stripe-link", approval_url: `https://app.link.com/spend-requests/${request}`, spend_request_id: request, approval_status: "pending_approval" };
    seat("ask.raise", { thread, title, context: "This thread asked to pay with Stripe Link.", parts: [spec], blocking: false });
    const ask = rows(hub, "ask").find((a) => a.title === title).id;
    const became = (approval_status, next_action) => seat("hub.ask_spend_status", { ask, spend_request_id: request, approval_status, ...(next_action ? { next_action } : {}) });
    const notices = () => rows(hub, "notice").filter((n) => n.key === `spend-not-cancelled:${ask}`);
    assert.throws(() => became("canceled"), "the seat says nothing of one the member has not denied");

    await app.run(`(location.hash = ${J(`#/inbox/${ask}`)}, globalThis.__sameLoad = true)`);
    const page = `document.querySelector('.main.akv')`;
    const spa = `${page}?.querySelector('.spa[data-request-id="${request}"]')`;
    const heading = () => app.run(`${page}.querySelector('.akv-q').textContent.trim()`);
    await app.until(`!!${spa}`, 30_000);
    assert.equal(await heading(), "Approve this spend in Link");

    // Denied on another device. No machine here keeps the account, so the hub cannot ask Link to cancel it, and says so by
    // itself. It only waited there: there is nothing to look at in Link, and no notice.
    cmd(hub, "ask.answer", { ask, part: "spend", value: { kind: "no" }, through: "the app" });
    await notHeard(hub, ask);
    await app.until(`/Denied.*Cancellation not confirmed/s.test(${spa}?.textContent ?? '')`, 30_000);
    assert.equal(await heading(), "Spend in Link", "never sent to Link, where it could still be approved");
    assert.deepEqual(await app.run(`[...${spa}.querySelectorAll('.u-chip')].map((c) => c.textContent.trim())`), ["Denied", "Cancellation not confirmed"], "never that Link approved it");
    const buttons = () => app.run(`[...${spa}.querySelectorAll('button')].map((b) => b.textContent.trim() + (b.classList.contains('pri') ? '*' : ''))`);
    assert.deepEqual(await buttons(), ["Cancel again"]);
    await app.run(`(globalThis.__check = ${spa}.querySelector('.spa-acts .u-btn'), globalThis.__check.focus(), true)`);
    assert.deepEqual(rows(hub, "notice").filter((n) => n.key?.endsWith(`:${ask}`)), []);
    const color = (words) => app.run(`(() => { const chip = [...${spa}.querySelectorAll('.u-chip')].find((c) => c.textContent.trim() === ${J(words)}); const p = document.createElement('i'); p.style.color = 'var(--u-fault)'; chip.append(p); const said = [getComputedStyle(chip).color, getComputedStyle(p).color]; p.remove(); return said; })()`);
    const [unconfirmed, loud] = await color("Cancellation not confirmed");
    assert.equal(unconfirmed, loud, "a fault's word is red");
    assert.notEqual((await color("Denied"))[0], loud, "the member's no is quiet beside it");

    // Link let it through: the page says so, nothing pressed and nothing loaded again.
    assert.throws(() => became("approved"), "and never that it was paid for");
    became("requires_action", { kind: "not_cancelled", display_message: "Check the payment in Link." });
    await app.until(`/Not cancelled/.test(${spa}?.textContent ?? '')`, 15_000);
    assert.equal(await heading(), "Check this spend in Link");
    const [notCancelled, red] = await color("Not cancelled");
    assert.equal(notCancelled, red, "a fault's word is red");
    const [denied, fault] = await color("Denied");
    assert.notEqual(denied, fault, "the member's no is quiet beside it");
    assert.deepEqual(await buttons(), ["Open in Link*", "Cancel again"], "known to be approved: looked at there first");
    // For another sum than was asked for, the card says for what, as its notice does, and not what to do of it.
    assert.equal(await app.run(`!!${spa}.querySelector('.spa-step-m')`), false, "for what was asked, nothing more");
    became("requires_action", { kind: "not_cancelled", display_message: "Link approved 95.00 USD. Check the payment in Link." });
    await app.until(`${spa}?.querySelector('.spa-step-m')?.textContent.trim() === 'Link approved 95.00 USD.'`, 15_000);
    assert.equal(await app.run(`document.activeElement === globalThis.__check && globalThis.__check.textContent.trim() === 'Cancel again'`), true, "the button they were on keeps the focus");
    assert.deepEqual(notices().map((n) => [n.for_member, n.past ?? false, n.thread]), [[true, false, thread]]);
    await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
    const row = `document.querySelector('.main.akn [data-notice-id="${notices()[0].id}"]')`;
    await app.until(`!!${row}`, 30_000);
    assert.match(await app.run(`${row}.textContent`), /Payment not cancelled in Link.*86\.00 USD requested for Lakeside Print\. You denied it, but Link approved a payment\. Check the amount in Link\./s);
    assert.equal(await app.run(`${row}.textContent.includes('Open in Link')`), false, "the row opens the notice, never Link");

    // Open, going to Link is its one filled button, and its link is drawn once. Dismiss is beside it, quiet.
    await app.run(`(${row}.querySelector('button[data-notice]').click(), true)`);
    const foot = `document.querySelector('.akn-focus .akn-actions')`;
    await app.until(`!!${foot}?.querySelector('a.btn.pri')`, 15_000);
    assert.deepEqual(await app.run(`[...${foot}.querySelectorAll('a, button')].slice(0, 3).map((b) => [b.tagName, b.textContent.trim(), b.classList.contains('pri')])`), [["A", "Open in Link", true], ["BUTTON", "Open ask", false], ["BUTTON", "Dismiss", false]]);
    assert.deepEqual(await app.run(`(() => { const a = ${foot}.querySelector('a.btn.pri'); return [a.href, a.target, a.rel, document.querySelectorAll('.akn-focus .rbk-link').length]; })()`), [`https://app.link.com/spend-requests/${request}`, "_blank", "noopener noreferrer", 0]);
    assert.equal(await app.run(`getComputedStyle(${foot}.querySelector('a.btn.pri')).textDecorationLine`), "none", "a button's words, never underlined as a link's");
    // An agent's notice with one link: a card with its address, and Dismiss the filled button.
    cmd(hub, "notice.post", { text: "The proofs are up\n\nLook when you can.", project, links: [{ url: "https://example.com/proofs", title: "Open in Link" }] }, thread);
    const theirs = rows(hub, "notice").find((n) => n.text.startsWith("The proofs are up")).id;
    await app.run(`(location.hash = ${J(`#/inbox/notice/${theirs}`)}, true)`);
    await app.until(`document.querySelectorAll('.akn-focus[data-notice="${theirs}"] .rbk-link').length === 1`, 15_000);
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.akn-focus[data-notice="${theirs}"] .akn-actions .pri')].map((b) => [b.tagName, b.textContent.trim()])`), [["BUTTON", "Dismiss"]]);
    assert.equal(await app.run(`document.querySelector('.akn-focus[data-notice="${theirs}"] .akn-actions').textContent.includes('Open ask')`), false, "it is about no ask");

    // From the notice to its ask, where it is cancelled again. Beside the list the ask takes the notice's place, as whatever
    // opens there does, and the notice is one press away in the list still.
    const told = notices()[0].id;
    await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
    await app.until(`!!${row}?.getClientRects().length`, 15_000);
    await app.run(`(${row}.querySelector('button[data-notice]').click(), true)`);
    const way = `[...document.querySelectorAll('.akn-focus[data-notice="${told}"] .akn-actions button')].find((b) => b.textContent.trim() === 'Open ask')`;
    await app.until(`!!${way}`, 15_000);
    const stack = await app.run("history.length");
    await app.run(`(${way}.click(), true)`);
    await app.until(`location.hash === ${J(`#/inbox/${ask}`)} && !!${spa}`, 15_000);
    assert.equal(await app.run("history.length"), stack, "written over the notice's entry");
    assert.deepEqual(await buttons(), ["Open in Link*", "Cancel again"]);
    await app.until(`!!${row}?.getClientRects().length`, 15_000);
    await app.run(`(${row}.querySelector('button[data-notice]').click(), true)`);
    await app.until(`!!${way}`, 15_000);

    // With no room for the list beside it, the notice is a page of its own, and Back from the ask is to it.
    const wide = (width) => app.send("Emulation.setDeviceMetricsOverride", { width, height: 900, deviceScaleFactor: 0, mobile: false });
    await wide(1100);
    await app.until(`!${row}?.getClientRects().length && !!${way}`, 15_000);
    await app.run(`(${way}.click(), true)`);
    await app.until(`location.hash === ${J(`#/inbox/${ask}`)} && !!${spa}`, 15_000);
    await app.run(`(history.back(), true)`);
    await app.until(`location.hash === ${J(`#/inbox/notice/${told}`)} && !!${way}`, 15_000);
    await wide(1440);

    // Cancelled there now: both say it is over.
    await app.run(`(location.hash = ${J(`#/inbox/${ask}`)}, true)`);
    await app.until(`!!${spa}?.querySelector('button')`, 30_000);
    became("canceled");
    await app.until(`!!${spa} && !${spa}.querySelector('button') && /Cancelled/.test(${spa}.querySelector('.spa-amount .u-chip')?.textContent ?? '')`, 15_000);
    assert.equal(await heading(), "Spend in Link");
    assert.equal(await app.run("globalThis.__sameLoad"), true, "the page never loaded again");
    assert.deepEqual(notices().map((n) => n.past), [true]);
    await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
    await app.until(`!!document.querySelector('.main.akn') && !${row}`, 15_000);
  } finally {
    await app.close();
  }
});

test("a denied spend whose cancel Link has not confirmed is checked again, and the Inbox says one it had approved", { timeout: 240_000 }, async (t) => {
  const app = await openApp({ width: 390, height: 844, plugins: true, signal: t.signal });
  try {
    const hub = app.hub;
    const project = app.world.projects[0];
    const seat = (name, args) => execFileSync(HUB, ["cmd", name, J(args), "--as-hub", "--data", hub], { stdio: ["ignore", "pipe", "pipe"], timeout: 20_000 });
    cmd(hub, "thread.create", { project, title: "Rent the van" });
    const thread = rows(hub, "thread").find((t) => t.title === "Rent the van").id;
    // A check after a no is answered as the hub does where Link gave no word.
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: LINK_STUB });
    await app.send("Page.navigate", { url: "about:blank" });
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/` });
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
    await app.run(`(globalThis.__link = {}, true)`);
    const HOLD = { kind: "terms_changed", display_message: "Link approved 95.00 USD. Check the payment in Link before making a new request." };
    // Over at Link, told as the hub does: of one that only waited, by their own no alone.
    for (const [request, vendor, held, buttons, words, over, last] of [
      ["lsrq_9WaitedExample", "Northwind Rentals", false, ["Cancel again"], ["Denied", "Cancellation not confirmed"], "denied", "Denied"],
      ["lsrq_9DeclinedExample", "Harbor Hotels", false, ["Cancel again"], ["Denied", "Cancellation not confirmed"], "declined", "Declined"],
      ["lsrq_9RejectedExample", "Mill Road Bakery", false, ["Cancel again"], ["Denied", "Cancellation not confirmed"], "rejected", "Rejected"],
      ["lsrq_9ApprovedExample", "Lakeside Print", true, ["Open in Link", "Cancel again"], ["Denied", "Approved in Link", "Cancellation not confirmed"], "canceled", "Cancelled"],
    ]) {
      const title = `Pay 86.00 USD to ${vendor}`;
      const url = `https://app.link.com/spend-requests/${request}`;
      const spec = { id: "spend", kind: "spend", vendor, item: "For the booth", amount: 8600, currency: "usd", how_often: "once", integration_id: "stripe-link", approval_url: url, spend_request_id: request, approval_status: held ? "requires_action" : "pending_approval", ...(held ? { next_action: HOLD } : {}) };
      seat("ask.raise", { thread, title, context: "This thread asked to pay with Stripe Link.", parts: [spec], blocking: false });
      const ask = rows(hub, "ask").find((a) => a.title === title).id;
      const notices = () => rows(hub, "notice").filter((n) => n.key === `spend-cancel-unconfirmed:${ask}`);
      await app.run(`(location.hash = ${J(`#/inbox/${ask}`)}, true)`);
      const spa = `document.querySelector('.spa[data-request-id="${request}"]')`;
      const drawn = () => app.run(`[[...${spa}.querySelectorAll('button')].map((b) => b.textContent.trim()), [...${spa}.querySelectorAll('.u-chip')].map((c) => c.textContent.trim()), [...${spa}.querySelectorAll('.slink-fault')].map((c) => c.textContent.trim())]`);
      await app.until(`!!${spa}`, 30_000);
      cmd(hub, "ask.answer", { ask, part: "spend", value: { kind: "no" }, through: "the app" });
      // No machine here keeps the account: the hub cannot ask Link, and says so by itself.
      await app.until(`/Denied.*Cancellation not confirmed/s.test(${spa}?.textContent ?? '')`, 30_000);
      assert.deepEqual(await drawn(), [buttons, words, ["Cancellation not confirmed"]], vendor);
      assert.equal(await app.run(`document.documentElement.scrollWidth <= innerWidth + 1`), true, "nothing wider than the phone");
      assert.deepEqual(notices().map((n) => [n.for_member, n.past ?? false, n.links[0].url]), held ? [[true, false, url]] : []);
      if (held) assert.match(notices()[0].text, /^Cancellation not confirmed in Link\n\n86\.00 USD requested for Lakeside Print\. You denied it, but Link approved 95\.00 USD\. Check the payment in Link\.$/);

      assert.equal(await app.run(`${spa}.querySelector('.spa-step-m')?.textContent.trim() ?? ''`), held ? "Link approved 95.00 USD." : "", "what Link approved, and nothing of a new request");
      if (!held) {
        const toasts = () => app.run(`[...document.querySelectorAll('.u-toast-card')].map((t) => t.textContent)`);
        // What the check of the one before said is gone first: it is no word on this one, whose record would move on too soon.
        await app.until(`!document.querySelector('.u-toast-card')`, 30_000);
        assert.ok(await app.run(`(() => { const b = [...${spa}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Cancel again'); b?.click(); return !!b; })()`));
        await app.until(`[...document.querySelectorAll('.u-toast-card')].some((t) => t.textContent.includes('Not confirmed'))`, 15_000);
        assert.ok(!(await toasts()).some((words) => words.includes("Checked")), "never said to be checked where Link gave no word");
        assert.deepEqual(await drawn(), [buttons, words, ["Cancellation not confirmed"]], "as it was");
      }

      seat("hub.ask_spend_status", { ask, spend_request_id: request, approval_status: over });
      await app.until(`!!${spa} && !${spa}.querySelector('button') && !${spa}.querySelector('.spa-step')`, 15_000);
      assert.deepEqual((await drawn())[1], [last]);
      if (last !== "Cancelled") {
        const red = await app.run(`(() => { const chip = ${spa}.querySelector('.spa-amount .u-chip'); const p = document.createElement('i'); p.style.color = 'var(--u-fault)'; chip.append(p); const said = [getComputedStyle(chip).color, getComputedStyle(p).color]; p.remove(); return said; })()`);
        assert.equal(red[0], red[1], "alone, it is the fault's red");
      }
      assert.deepEqual(notices().map((n) => n.past), held ? [true] : []);
    }
  } finally {
    await app.close();
  }
});

// A hub that offers the notice's reply line (`asks_notices_ux_v2`): the same notice, on its page and in its sheet.
for (const d of [
  { name: "a desktop's page", width: 1440, height: 900 },
  { name: "a phone's sheet", width: 390, height: 844, phone: true },
]) {
  test(`the notice of one not cancelled, with a reply line, on ${d.name}: Link is its one filled button till a reply is written`, { timeout: 180_000 }, async (t) => {
    const had = process.env.PILL_DEMO_HUB_ENV;
    process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "asks_notices_ux_v2" });
    const app = await openApp({ width: d.width, height: d.height, plugins: true, signal: t.signal }).finally(() => {
      if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
      else process.env.PILL_DEMO_HUB_ENV = had;
    });
    try {
      const hub = app.hub;
      if (d.phone) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const project = app.world.projects[0];
      const seat = (name, args) => execFileSync(HUB, ["cmd", name, J(args), "--as-hub", "--data", hub], { stdio: ["ignore", "pipe", "pipe"], timeout: 20_000 });
      cmd(hub, "thread.create", { project, title: "Order the lunch" });
      const thread = rows(hub, "thread").find((t) => t.title === "Order the lunch").id;
      const request = "lsrq_9ReplyExample";
      const url = `https://app.link.com/spend-requests/${request}`;
      const title = "Pay 140.00 USD to Corner Catering";
      seat("ask.raise", { thread, title, context: "This thread asked to pay with Stripe Link.", parts: [{ id: "spend", kind: "spend", vendor: "Corner Catering", item: "Lunch for ten", amount: 14000, currency: "usd", how_often: "once", integration_id: "stripe-link", approval_url: url, spend_request_id: request, approval_status: "pending_approval" }], blocking: false });
      const ask = rows(hub, "ask").find((a) => a.title === title).id;
      cmd(hub, "ask.answer", { ask, part: "spend", value: { kind: "no" }, through: "the app" });
      await notHeard(hub, ask);
      seat("hub.ask_spend_status", { ask, spend_request_id: request, approval_status: "requires_action", next_action: { kind: "not_cancelled", display_message: "Check the payment in Link." } });
      const notice = rows(hub, "notice").find((n) => n.key === `spend-not-cancelled:${ask}`).id;

      await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
      if (d.phone) {
        const tab = `[...document.querySelectorAll('.main.akn [role="tab"]')].find((b) => b.textContent.includes('Notices'))`;
        await app.until(`!!${tab}`, 30_000);
        await app.run(`(${tab}.click(), true)`);
      }
      const row = `document.querySelector('.main.akn [data-notice-id="${notice}"] button[data-notice]')`;
      await app.until(`!!${row}`, 30_000);
      await app.run(`(${row}.click(), true)`);
      const foot = d.phone ? `document.querySelector('.u-sheet.mbi-sheet .u-sheet-f')` : `document.querySelector('.akn-focus[data-notice="${notice}"] .akn-bar')`;
      const line = `${foot}?.querySelector('.nc-line textarea')`;
      await app.until(`!!${line} && !!${foot}.querySelector('a[href="${url}"]') && ${foot}.closest('.u-sheet, .akn-focus').getAnimations({ subtree: true }).every((a) => a.playState !== 'running')`, 20_000);
      // As they are read, start to end: every one whole, on one row, inside the foot, none over another.
      const buttons = () => app.run(`(() => {
        const f = ${foot}, box = f.getBoundingClientRect();
        const all = [...f.querySelectorAll('.u-btn, .akn-actions > .btn')].filter((b) => b.getClientRects().length).map((b) => ({ b, r: b.getBoundingClientRect() })).sort((x, y) => x.r.left - y.r.left);
        return {
          words: all.map(({ b }) => b.textContent.trim() + (b.classList.contains('pri') ? '*' : '')),
          whole: all.every(({ b, r }, i) => b.scrollWidth <= b.clientWidth + 1 && r.left >= box.left && r.right <= box.right + 0.5 && Math.abs(r.top - all[0].r.top) < 1 && (!i || r.left >= all[i - 1].r.right)),
          plain: getComputedStyle(f.querySelector('a')).textDecorationLine,
        };
      })()`);
      const words = (link) => ["Open ask", "Dismiss", link];
      assert.deepEqual(await buttons(), { words: words("Open in Link*"), whole: true, plain: "none" });
      assert.equal(await app.run(`document.querySelectorAll('.akn-focus .rbk-link, .mbi-sheet .rbk-link').length`), 0, "its link is said once");
      // Down to the narrowest phone each button holds its mark and words clear of its round ends, the row going to two if it must.
      const fits = async (foot, buttons) => {
        for (const width of [360, 320, d.width]) {
          await app.send("Emulation.setDeviceMetricsOverride", { width, height: d.height, deviceScaleFactor: 0, mobile: true });
          await app.until(`innerWidth === ${width} && ${foot}.getBoundingClientRect().width === ${width}`, 5_000);
          const tight = await app.run(`(() => {
            const box = ${foot}.getBoundingClientRect();
            return [...${foot}.querySelectorAll(${J(buttons)})].map((b) => {
              const r = b.getBoundingClientRect(), words = document.createRange();
              words.selectNodeContents(b);
              const w = words.getBoundingClientRect();
              return { says: b.textContent.trim(), start: Math.round(w.left - r.left), end: Math.round(r.right - w.right), inside: r.left >= box.left + 16 && r.right <= box.right - 15.5 };
            }).filter((b) => b.start < 11 || b.end < 11 || !b.inside);
          })()`);
          assert.deepEqual(tight, [], `at ${width}px`);
        }
      };
      if (d.phone) await fits(foot, ".u-btn");

      // A reply written: Send is the one filled, and both step back; emptied, Link leads again.
      await app.run(`(${line}.focus(), true)`);
      await app.send("Input.insertText", { text: "Ask for a refund." });
      await app.until(`!!${foot}.querySelector('.nc-go')`, 5_000);
      assert.deepEqual(await buttons(), { words: words("Open in Link"), whole: true, plain: "none" });
      await app.run(`(${line}.select(), true)`);
      await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8, nativeVirtualKeyCode: 8 });
      await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Backspace", code: "Backspace", windowsVirtualKeyCode: 8, nativeVirtualKeyCode: 8 });
      await app.until(`!${foot}.querySelector('.nc-go')`, 5_000);
      assert.deepEqual((await buttons()).words, words("Open in Link*"));

      // The ask, from the notice: the sheet goes with it.
      await app.run(`([...${foot}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Open ask').click(), true)`);
      const asked = `document.querySelector('.spa[data-request-id="${request}"]')`;
      await app.until(`location.hash === ${J(`#/inbox/${ask}`)} && !document.querySelector('.u-sheet.mbi-sheet') && !!${asked}`, 15_000);
      assert.ok(await app.run(`[...${asked}.querySelectorAll('button')].some((b) => b.textContent.trim() === 'Cancel again')`));

      // The same notice on a phone's page of its own, opened by its address: its three buttons as clear of their ends.
      if (d.phone) {
        await app.run(`(location.hash = ${J(`#/inbox/notice/${notice}`)}, true)`);
        const page = `document.querySelector('.akn-focus[data-notice="${notice}"] .akn-foot')`;
        await app.until(`!!${page}?.querySelector('a[href="${url}"]') && !!${page}.querySelector('.nc-line textarea')`, 15_000);
        assert.deepEqual((await app.run(`[...${page}.querySelectorAll('.akn-actions > .btn')].map((b) => b.textContent.trim())`)).sort(), ["Dismiss", "Open ask", "Open in Link"]);
        await fits(page, ".akn-actions > .btn");
      }
    } finally {
      await app.close();
    }
  });
}

test("a spend denied in words reads as any denied one, and Inbox History still says that its cancel is not confirmed", { timeout: 240_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, plugins: true, signal: t.signal });
  try {
    const hub = app.hub;
    cmd(hub, "thread.create", { project: app.world.projects[0], title: "Book the lunch" });
    const thread = rows(hub, "thread").find((t) => t.title === "Book the lunch").id;
    const seat = (name, args) => execFileSync(HUB, ["cmd", name, J(args), "--as-hub", "--data", hub], { stdio: ["ignore", "pipe", "pipe"], timeout: 20_000 });
    const denied = {};
    for (const [vendor, request, value] of [["Corner Catering", "lsrq_9WordsExample", { kind: "text", text: "Use the other card" }], ["Lakeside Print", "lsrq_9NoExample", { kind: "no" }]]) {
      const title = `Pay 140.00 USD to ${vendor}`;
      seat("ask.raise", { thread, title, context: "This thread asked to pay with Stripe Link.", parts: [{ id: "spend", kind: "spend", vendor, item: "Lunch for ten", amount: 14000, currency: "usd", how_often: "once", integration_id: "stripe-link", approval_url: `https://app.link.com/spend-requests/${request}`, spend_request_id: request, approval_status: "pending_approval" }], blocking: false });
      const ask = rows(hub, "ask").find((a) => a.title === title).id;
      cmd(hub, "ask.answer", { ask, part: "spend", value, through: "the app" });
      await notHeard(hub, ask);
      denied[vendor] = { ask, request };
    }
    const { ask, request } = denied["Corner Catering"];
    const spa = `document.querySelector('.main.akv .spa[data-request-id="${request}"]')`;
    const chips = () => app.run(`[...${spa}.querySelectorAll('.u-chip')].map((c) => c.textContent.trim())`);
    await app.run(`(location.hash = ${J(`#/inbox/${ask}`)}, true)`);
    await app.until(`!!${spa}?.querySelector('.spa-acts .u-btn')`, 30_000);
    assert.deepEqual(await chips(), ["Denied", "Cancellation not confirmed"], "never that it waits for approval");
    const entry = (id) => `(document.querySelector('.ih-row[data-entry="${id}"] .ih-pv')?.textContent ?? '')`;
    await app.run(`(location.hash = '#/inbox/history', true)`);
    await app.until(`!!${entry(ask)}`, 30_000);
    assert.deepEqual([await app.run(entry(ask)), await app.run(entry(denied["Lakeside Print"].ask))], ["Denied; Cancellation not confirmed; Use the other card", "Denied; Cancellation not confirmed"]);
    // What is left of it stands out of the row's grey, as what waits does; nothing else of the line.
    assert.deepEqual(await app.run(`(() => {
      const line = document.querySelector('.ih-row[data-entry="${ask}"] .ih-pv'), left = [...line.querySelectorAll('.ih-left')], ink = document.createElement('i');
      ink.style.color = 'var(--u-text)';
      line.append(ink);
      const said = [left.map((e) => e.textContent), getComputedStyle(left[0]).color === getComputedStyle(ink).color, getComputedStyle(line).color === getComputedStyle(ink).color];
      ink.remove();
      return said;
    })()`), [["Cancellation not confirmed"], true, false]);
    // The seat takes their words for a no as well: over at Link now, and nothing is left to say.
    seat("hub.ask_spend_status", { ask, spend_request_id: request, approval_status: "canceled" });
    await app.run(`(location.hash = ${J(`#/inbox/${ask}`)}, true)`);
    await app.until(`!!${spa} && !${spa}.querySelector('button')`, 15_000);
    assert.deepEqual(await chips(), ["Cancelled"]);
  } finally {
    await app.close();
  }
});
