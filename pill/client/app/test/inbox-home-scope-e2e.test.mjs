// Home's own Inbox (`#/inbox/home`, waves/active #76924) in a real browser against a real hub: picked from the scope
// picker it lists what belongs to no project alone (asks, access requests, notices); what is open from it, a reload and
// Back stay in it; Quick review runs over its asks alone; its History asks the hub for Home's alone and has no Project
// filter; All is never drawn in its place; and a look at it leaves a project's ask new in All. On the desktop, then the phone.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { HUB, cmd, rows } from "./deliverables-seed.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";

const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const made = (o) => o?.result?.output?.row?.id ?? o?.output?.row?.id ?? o?.result?.row?.id ?? o?.row?.id ?? null;
// The demo's hub is told to offer Inbox History by name (`features.ts`), so it is there at whatever stage it is.
process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "inbox_history" });

/** An ask of a thread's. Blocking, so its group stands open among the demo's own asks (Non-blocking is folded beside it). */
function raise(hub, thread, title) {
  cmd(hub, "ask.raise", { title, blocking: true, context: "Nothing else waits on it.", parts: [{ kind: "approve", action: title, does: "One change.", where: "here", undo: "Revert it." }] }, thread);
  return rows(hub, "ask").find((a) => a.title === title).id;
}

/** A project's ask and notice, and Home's: two asks, a notice, and an access request. */
async function seed(hub) {
  const thread = (title, project) => made(cmd(hub, "thread.create", { ...(project ? { project } : {}), title, harness: "claude-code" })) ?? rows(hub, "thread").find((t) => t.title === title)?.id;
  const notice = (t, text, key, project) => {
    cmd(hub, "notice.post", { ...(project ? { project } : {}), thread: t, text, key }, t);
    return rows(hub, "notice").find((n) => n.text === text).id;
  };
  const atlas = made(cmd(hub, "project.create", { name: "Atlas Launch" })) ?? rows(hub, "project").find((p) => p.name === "Atlas Launch").id;
  const work = thread("Launch prep", atlas);
  const errands = thread("Errands", null);
  const theirs = { ask: raise(hub, work, "Ship the release notes"), notice: notice(work, "The launch checklist is up to date.", "ihs-atlas", atlas) };
  const ours = { asks: [raise(hub, errands, "Renew the car insurance"), raise(hub, errands, "Book the dentist")], notice: notice(errands, "Dinner is booked for Friday at 8.", "ihs-home", null) };
  const studio = rows(hub, "node").find((x) => /studio/i.test(String(x.name))) ?? rows(hub, "node")[0];
  cmd(hub, "integration.connect", { integration_id: "github", default_node: studio?.id });
  cmd(hub, "integration.profile_add", { integration_id: "github", name: "Work", account_label: "octo-work", capability_tier: "standard", git: { forge: "github", clone_mode: "ssh", prs_enabled: true } });
  assert.deepEqual(signInSeeded(HUB, hub).refused, []);
  const profile = rows(hub, "integration_profile").find((p) => p.integration_id === "github" && p.name === "Work").id;
  cmd(hub, "integration.set_access", { place: { kind: "home" }, integration_id: "github", all_profiles: false, max_capability_tier: "standard", profiles: [{ profile, max_capability_tier: "read_only" }] });
  cmd(hub, "thread.send", { thread: thread("Tidy the dotfiles", null), text: "show me integrations" });
  for (let i = 0; i < 60 && !rows(hub, "integration_access_request").length; i++) await sleep(500);
  const request = rows(hub, "integration_access_request")[0];
  assert.ok(request, "the access request came");
  assert.notEqual(request.place?.kind, "project", "Home's");
  return { threads: { work, errands }, theirs, ours: { ...ours, request: request.id } };
}

const DRAWN = `[...document.querySelectorAll('.main.akn li:is([data-ask-id], [data-request-id], [data-notice-id])')].filter((e) => e.getClientRects().length > 0).map((e) => e.dataset.askId ?? e.dataset.requestId ?? e.dataset.noticeId)`;
const PILL = `document.querySelector('.main.akn .isp-pill .ntp-pn')?.textContent`;
const SHOWN_ASK = `([...document.querySelectorAll('.main.akv[data-ask]')].find((e) => e.getClientRects().length > 0)?.dataset.ask ?? null)`;

for (const phone of [false, true]) {
  test(`Home's own Inbox on the ${phone ? "phone" : "desktop"}: its rows alone, kept through an ask, a reload, Back, Quick review and History`, async (t) => {
    const app = await openApp({ width: phone ? 390 : 1440, height: phone ? 844 : 900, hover: !phone, signal: t.signal });
    try {
      const { threads, theirs, ours } = await seed(app.hub);
      const at = (hash) => app.until(`location.hash === ${J(hash)}`, 10_000);
      const pick = async (scope) => {
        await app.run(`(document.querySelector('.main.akn .isp-pill').click(), true)`);
        await app.until(`!!document.querySelector('.isp .ntp-o[data-scope=${J(scope)}]')`, 10_000);
        await app.run(`(document.querySelector('.isp .ntp-o[data-scope=${J(scope)}]').click(), true)`);
      };
      const tab = (which) => (phone ? app.run(`(document.querySelector('#mbi-tab-${which}').click(), true)`) : null);
      const drawn = async (id) => {
        await app.until(`${DRAWN}.includes(${J(id)})`, 15_000);
        return app.run(DRAWN);
      };
      /** Home's own list: all of ours, none of theirs, on whichever tab holds each. */
      const homeList = async () => {
        await at("#/inbox/home");
        await app.until(`${PILL} === 'Home'`, 10_000);
        await tab("asks");
        const asks = await drawn(ours.asks[0]);
        assert.ok(asks.includes(ours.asks[1]) && asks.includes(ours.request), J(asks));
        assert.ok(!asks.includes(theirs.ask), "never a project's ask");
        await tab("notices");
        const told = await drawn(ours.notice);
        assert.ok(!told.includes(theirs.notice), "never a project's notice");
        await tab("asks");
      };

      step("every place's Inbox holds both; Home, picked, its own alone");
      await app.run(`(window.__pill.go({ project: null, screen: { kind: "needs" } }), true)`);
      await app.until(`${PILL} === 'All'`, 20_000);
      await tab("asks");
      const all = await drawn(theirs.ask);
      assert.ok(all.includes(ours.asks[0]), "All: Home's with a project's");
      await pick("home");
      await homeList();
      assert.ok((await app.run(`JSON.parse(localStorage.getItem("pill.seen.rev") ?? "{}").needs_you?.home ?? 0`)) > 0, "Home's own look, under its own name");

      step("an ask opened from it, read again by its address, and Back");
      await app.run(`(document.querySelector('.main.akn li[data-ask-id=${J(ours.asks[0])}] button.ar').click(), true)`);
      await at(`#/inbox/home/${ours.asks[0]}`);
      await app.until(`${SHOWN_ASK} === ${J(ours.asks[0])}`, 10_000);
      await app.send("Page.reload");
      await app.until(`typeof __pill !== 'undefined' && ${SHOWN_ASK} === ${J(ours.asks[0])}`, 30_000);
      await app.run(`(history.back(), true)`);
      await homeList();

      step("Quick review: what waits at Home alone, its access request first, and Escape back to Home");
      const REVIEW = phone ? ".main.mbi .mbi-tabs > .mbi-rq" : ".main.akn .rq-go";
      await app.until(`!!document.querySelector(${J(REVIEW)})`, 10_000);
      // As the head counts them: the access request, and every ask that waits, those under a fold too.
      const waiting = await app.run(phone ? `Number(document.querySelector('#mbi-tab-asks .mbi-tab-n').textContent)` : `Number(document.querySelector('.main.akn .rq-cnt').textContent)`);
      assert.ok(waiting >= 3, `Home's three at the least: ${waiting}`);
      await app.run(`(document.querySelector(${J(REVIEW)}).click(), true)`);
      await app.until(`location.hash === ${J(`#/inbox/home/${ours.request}`)} && !!document.querySelector('.main.akv[data-review-queue] .rq-pos')`, 10_000);
      const pos = await app.run(`document.querySelector('.main.akv[data-review-queue] .rq-pos').textContent.replace(/\\s+/g, ' ')`);
      assert.match(pos, new RegExp(`\\b${waiting}\\b`), `counts Home's ${waiting}: ${pos}`);
      assert.equal(await app.run(SHOWN_ASK), ours.request, "the access request first, as on the list");
      await app.run(`(document.querySelector('.main.akv .rq-exit').click(), true)`);
      await homeList();

      step("its History: Home's alone, no Project filter, and Back to Home");
      await app.run(`(document.querySelector('.main.akn .ih-link').click(), true)`);
      await at("#/inbox/home/history");
      await app.until(`!!document.querySelector('.main.ih .ih-row[data-entry=${J(ours.asks[0])}]')`, 15_000);
      const past = await app.run(`[...document.querySelectorAll('.main.ih .ih-row')].map((e) => e.dataset.entry)`);
      assert.ok(past.includes(ours.notice) && !past.includes(theirs.ask) && !past.includes(theirs.notice), J(past));
      assert.equal(await app.run(`!!document.querySelector('.main.ih .ih-sel[aria-label="Project"]')`), false);
      await app.run(`(document.querySelector('.main.ih .ih-row[data-entry=${J(ours.asks[0])}]').click(), true)`);
      await at(`#/inbox/home/${ours.asks[0]}`);
      await app.run(`(history.back(), true)`);
      await at("#/inbox/home/history");
      await app.run(`(history.back(), true)`);
      await homeList();

      step("All again: drawn afresh, a project's with Home's");
      await pick("");
      await at("#/inbox");
      await app.until(`${PILL} === 'All'`, 10_000);
      assert.ok((await drawn(theirs.ask)).includes(ours.asks[0]));

      step("an ask of each comes: looked at in Home, then in All, the project's is still new there and Home's is not");
      const late = { theirs: raise(app.hub, threads.work, "Approve the launch post"), ours: raise(app.hub, threads.errands, "Pick the restaurant") };
      await drawn(late.theirs);
      await drawn(late.ours);
      await pick("home");
      await homeList();
      await drawn(late.ours);
      await pick("");
      await at("#/inbox");
      await drawn(late.theirs);
      await drawn(late.ours);
      const isNew = (id) => app.run(`document.querySelector('.main.akn li[data-ask-id=' + CSS.escape(${J(id)}) + ']').textContent.includes(', new')`);
      assert.deepEqual({ theirs: await isNew(late.theirs), ours: await isNew(late.ours) }, { theirs: true, ours: false });

      if (phone) return;
      step("a notice dismissed in Home: its toast's View opens it in Home again");
      await pick("home");
      await homeList();
      await app.run(`(document.querySelector('.main.akn li[data-notice-id=${J(ours.notice)}] > .akno-x').click(), true)`);
      const VIEW = `[...document.querySelectorAll('.u-toast-card .u-toast-a')].find((b) => /^View/.test(b.textContent.trim()))`;
      await app.until(`!!${VIEW}`, 10_000);
      await app.run(`(${VIEW}.click(), true)`);
      await at(`#/inbox/home/notice/${ours.notice}`);
    } finally {
      await app.close();
    }
  });
}
