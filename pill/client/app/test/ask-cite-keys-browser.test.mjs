// A comment on an ask's words written on an iPad, its keys up: the cite box stands on the keys, where the ask's answer
// bar is docked. The two are one tone, and the bar's Send stood half out from under the box's Attach, so the bar steps
// aside while the comment is written (dictation.css, `data-citing` from SelectionMenu.tsx). In a real browser on a real
// hub, each way round: with the keys up and the box open no answer bar shows or takes a press, and the page is as long,
// and as far scrolled, as with the bar drawn; the bar is back with the keys gone, the box closed, or the words cited. A
// secret's own bar the same. With a mouse, and with no keys, the bar never moves for the box; a phone's scrolls with its
// page.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { CELLS, IN_ASK, IPADS, answerBar, askView, device, hubOf, keysDown, keysUp, key, offered, openAt, raiseAsk, select, typeInto } from "./ask-cite-lib.mjs";

const J = JSON.stringify;
const COMMENT = `document.querySelector('.slm .slc textarea')`;
const KEYS = `document.documentElement.hasAttribute('data-u-kb')`;
const CITING = `!!document.querySelector('[data-citing]')`;

test("a comment written over an iPad's keys has no answer bar under it", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, threads: 1, signal: t.signal });
  t.after(() => app.close());
  const hub = hubOf(app);
  const project = app.world.projects[0];
  hub.cmd("thread.create", { project, title: "Launch planning", harness: "claude-code" });
  const thread = hub.rows("thread").find((r) => r.title === "Launch planning").id;
  const { ask } = raiseAsk(hub, { project, thread, title: "Pick the launch week" });
  const view = askView(ask);
  const bar = () => app.run(answerBar(view));
  const openAsk = async (id = ask, foot = ".akb") => {
    await openAt(app, `#/p/${project}/inbox/${id}`);
    await app.until(`!!${answerBar(askView(id), foot)}`, 20_000);
  };
  const openCite = async (of = view) => {
    await app.until(select(`${of}.querySelector('.akv-b')`, IN_ASK, "nearest"), 10_000);
    await app.until(`!!${offered("Cite")}`, 15_000);
    await app.run(`${offered("Cite")}.click()`);
    await app.until(`document.activeElement === ${COMMENT}`, 15_000);
  };

  for (const d of IPADS) {
    await t.test(`${d.name} ${d.width}x${d.height}`, async () => {
      await device(app, d);
      await openAsk();
      await openCite();
      assert.ok(await bar(), "no keys: the bar stays under an open box");
      await app.run(typeInto(COMMENT, "Which week is cheaper?"));
      await app.run(keysUp(d.seen));
      await app.until(KEYS, 5_000);
      await app.until(`!${answerBar(view)}`, 3_000);
      const box = await app.run(`(() => { const r = document.querySelector('.slm.cit').getBoundingClientRect(); return [r.left, r.top, r.right, r.bottom].map(Math.round); })()`);
      assert.ok(box[1] >= 0 && box[3] <= d.seen, `the box is not whole above the keys: ${J(box)}`);
      // Nothing of the bar takes a press beside or under the box, across the pane's foot.
      const hit = await app.run(`(() => { const p = ${view}.getBoundingClientRect(); for (let x = p.left + 4; x < p.right - 20; x += 12) for (let y = ${d.seen} - 116; y < ${d.seen} - 2; y += 12) { const e = document.elementFromPoint(x, y)?.closest('.akb'); if (e) return [x, y]; } return null; })()`);
      assert.equal(hit, null, `the bar takes a press at ${J(hit)}`);
      // Against the bar drawn, at the same moment: the keys themselves make the pane, and so a short page, shorter.
      const page = await app.run(`(() => {
        const v = ${view}, at = () => ({ long: v.scrollHeight, down: Math.round(v.scrollTop), bar: getComputedStyle(v.querySelector('.akb')).visibility });
        const aside = at();
        delete v.dataset.citing;
        const drawn = at();
        v.dataset.citing = '';
        return { aside, drawn };
      })()`);
      assert.deepEqual([page.aside.bar, page.drawn.bar], ["hidden", "visible"]);
      assert.deepEqual([page.aside.long, page.aside.down], [page.drawn.long, page.drawn.down], "the page moved as the bar stepped aside");
      assert.equal(await app.run(`${COMMENT}.value`), "Which week is cheaper?");

      await app.run(keysDown);
      await app.until(`!${KEYS}`, 5_000);
      assert.ok(await bar(), "the keys gone: the bar is back, the box still open");

      await app.run(keysUp(d.seen));
      await app.until(`${KEYS} && !${answerBar(view)}`, 5_000);
      await key(app, "Escape");
      await app.until(`!document.querySelector('.slm')`, 5_000);
      assert.ok(await bar(), "Escape: the bar is back");
      assert.equal(await app.run(CITING), false, "nothing says a comment is being written");

      // The viewport says nothing more, so the keys are taken as gone: waited for, or a slow machine alone would see it.
      await app.until(`!${KEYS}`, 10_000);
      assert.equal(await app.run(`document.documentElement.style.getPropertyValue('--app-h')`), "", "the shell is whole again");
      await openCite();
      await app.until(`${KEYS} && !${answerBar(view)}`, 10_000);
      await app.run(`document.querySelector('.slm form.slc').requestSubmit()`);
      await app.until(`!document.querySelector('.slm')`, 5_000);
      assert.ok(await bar(), "cited: the bar is back");
      assert.equal(await app.run(CITING), false);
      await app.run(keysDown);
    });
  }

  await t.test("a secret's own bar steps aside too", async () => {
    const title = "Add the venue's token";
    hub.cmd("ask.raise", { thread, title, context: `The venue ${IN_ASK}, and its booking page needs a token.`, parts: [{ id: "s", kind: "secret", name: "venue-token", what: "A token to book the venue with", service: "The venue" }] }, thread);
    const id = hub.rows("ask").find((a) => a.title === title)?.id;
    assert.ok(id, "the secret ask");
    const FOOT = ".um-secret-stick>.um-secret-bar";
    const foot = answerBar(askView(id), FOOT);
    await device(app, IPADS[1]);
    await openAsk(id, FOOT);
    await openCite(askView(id));
    assert.ok(await app.run(foot), "no keys: it stays");
    await app.run(keysUp(IPADS[1].seen));
    await app.until(`${KEYS} && !${foot}`, 5_000);
    await key(app, "Escape");
    await app.until(`!document.querySelector('.slm') && !!${foot}`, 5_000);
    await app.run(keysDown);
  });

  await t.test("a mouse: the bar never moves for the box", async () => {
    await device(app, CELLS[0]);
    await openAsk();
    const was = await bar();
    await openCite();
    assert.deepEqual(await bar(), was);
  });

  await t.test("a phone: its bar ends the page and is not hidden", async () => {
    await device(app, CELLS[2]);
    await openAsk();
    await openCite();
    await app.run(keysUp(508));
    await app.until(KEYS, 5_000);
    assert.ok(await bar());
    await app.run(keysDown);
  });
});
