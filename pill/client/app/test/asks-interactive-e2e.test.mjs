// Interactive asks (slice 2) against a real hub and the real Inbox (P2-3 of the Step 3 audit): the asks raised as agents
// raise them (test/asks-interactive-world.mjs), answered on Inbox's own ask page and read back in the thread's card.
//   a) A text part that starts filled: typed into, it stays the field typed in (never swapped mid-word: P1-2), says
//      Edited with Reset, and sends the words as edited.
//   b) A model part: its suggestion chosen and sent; its page reads the model back, never "Given" (P2-8).
//   c) A proposed rule: Edit, Reset (the fields put away), Edit again, then its button: the edit goes first (`ask.edit`)
//      and the rule made is the member's words.
//   d) A whole project: its icon, its name and its team, and no other section; edited, Create project (edited) makes it
//      as edited and lands in its Project setup discussion, handed what the agent learned. Its answered ask says Open
//      Project setup, which goes there again.
//   e) An edit the hub refuses (the project's name cleared): said where it is answered in words that say what to fix,
//      never "Try again", nothing made and the screen where it was; named again, it is made.
//   f) The same yes from the thread's card, from its own page opened over the thread and from the row's tick each land in the discussion made; a
//      member who moved on before the hub answered stays where they went.
//   g) One role alone: every grant it would have is said, and why it was proposed once, by the ask. A role changed: titled
//      by what the member picks (its model, not that model's harness and effort too), each value beside what it was. The
//      harness and the effort it keeps are said, by the harness it is in and never the catalogue's first; and a bundle
//      about another project's role and rule says whose they are.
//   h) What a rule was, beside its new words; a long rule whose words stay, and a long list that stays, read whole and
//      never as taken away.

import { test } from "node:test";
import assert from "node:assert/strict";
import { openApp } from "./browser.mjs";
import { J, askOf, cmd, madeId, rows, seedAsks, seedRoleAsks, seedWasAsks, sleep, waitFor } from "./asks-interactive-world.mjs";

const step = (what) => console.log(`step: ${what}`);
const page = (ask) => `document.querySelector(${J(`.main.akv[data-ask="${ask}"]`)})`;
const typeInto = (el, text) => `(() => { const f = ${el}; if (!f) return false; const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(f), 'value').set; set.call(f, ${J(text)}); f.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;
const clickText = (scope, sel, text) => `(() => { const b = [...(${scope}?.querySelectorAll(${J(sel)}) ?? [])].find((x) => x.textContent.trim() === ${J(text)}); b?.click(); return !!b; })()`;
const askRow = (hub, id) => rows(hub, "ask").find((a) => a.id === id);

test("interactive asks on Inbox's own page, against a real hub", { timeout: 420_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  await app.listen();
  try {
    const project = app.world.projects[0];
    const asks = seedAsks(app.hub, project);
    // Step g's, raised before any ask here is answered: a thread the member has just answered acts on their word, and
    // the hub makes its role's change at once, with nothing asked.
    const was = seedWasAsks(app.hub, project);
    const roles = seedRoleAsks(app.hub, project, askRow(app.hub, asks.bundle.id).thread);
    const open = async (ask) => {
      const where = askRow(app.hub, ask.id)?.project ?? null;
      await app.run(`__pill.go({ project: ${J(where)}, screen: { kind: "needs", ask: ${J(ask.id)} } })`);
      await app.until(`!!${page(ask.id)}`, 20_000);
    };

    step("a) a text proposal: typed into, it stays the field typed in, and says Edited with Reset");
    await open(asks.text);
    const field = `${page(asks.text.id)}.querySelector('.aki-prop textarea')`;
    await app.until(`!!${field}`, 15_000);
    await app.run(`(() => { const t = ${field}; t.dataset.typed = "here"; t.focus(); t.setSelectionRange(t.value.length, t.value.length); return true; })()`);
    for (const ch of [" ", "M", "o", "r", "e"]) {
      await app.send("Input.insertText", { text: ch });
      // Never swapped for another field mid-word: the one typed in keeps the focus, and is still the one drawn.
      assert.equal(await app.run(`document.activeElement?.dataset?.typed ?? null`), "here", `focus kept after ${J(ch)}`);
    }
    assert.equal(await app.run(`${field}.isConnected && ${field}.dataset.typed`), "here", "the same field, still drawn");
    await app.until(`${page(asks.text.id)}.querySelector('.aki-prop .aki-tag')?.textContent.trim() === 'Edited' && !!${page(asks.text.id)}.querySelector('.aki-prop .aki-reset')`, 5_000);
    assert.equal(await app.run(`!!${page(asks.text.id)}.querySelector('.akb .akf textarea')`), false, "no second field in the bar");
    await app.run(`${page(asks.text.id)}.querySelector('.akb .btn.pri').click()`);
    const text = await waitFor("the text answered", () => askRow(app.hub, asks.text.id)?.parts?.[0]?.answer);
    assert.equal(text.value.kind, "text");
    assert.ok(String(text.value.text).endsWith("approve it. More"), J(text.value));

    step("b) a model part: the suggestion chosen and sent, then read back by name in the thread");
    await open(asks.model);
    await app.until(`!!${page(asks.model.id)}.querySelector('.aki-model .u-mp-chip')`, 15_000);
    assert.equal(await app.run(`${page(asks.model.id)}.querySelector('.aki-model .aki-why')?.textContent.trim()`), "Strongest at long, careful drafts");
    assert.equal(await app.run(`${page(asks.model.id)}.querySelector('.akb .btn.pri')?.textContent.trim()`), "Choose");
    await app.run(`${page(asks.model.id)}.querySelector('.akb .btn.pri').click()`);
    const model = await waitFor("the model answered", () => askRow(app.hub, asks.model.id)?.parts?.[0]?.answer);
    assert.equal(model.value.kind, "model");
    assert.equal(model.value.model?.model, "claude-opus-5-5");
    // Answered, its own page reads the model back (as a thread's chip opens it): never "Given".
    await open(asks.model);
    await app.until(`(${page(asks.model.id)}?.innerText ?? '').includes('claude-opus-5-5, high')`, 20_000);
    assert.ok(!(await app.run(`${page(asks.model.id)}.innerText`)).includes("Given"), "never Given");

    step("c) a proposed rule: Edit, Reset, Edit, then its button; the rule made is the member's words");
    await open(asks.rule);
    const rp = page(asks.rule.id);
    await app.until(`!!${rp}.querySelector('button.aki-edit')`, 15_000);
    // Its reason is in the ask's own words over it, "so nothing merges unread": never said again under it.
    assert.equal(await app.run(`!!${rp}.querySelector('.aki-card [data-fact="why"]')`), false, "why, once");
    await app.run(`${rp}.querySelector('button.aki-edit').click()`);
    await app.until(`!!${rp}.querySelector('.aki-ed-box textarea')`, 5_000);
    await app.run(typeInto(`${rp}.querySelector('.aki-ed-box textarea')`, "Every change gets one reviewer, and two for billing."));
    // Edited and Reset take Edit's place on the question's own line: what is under it does not move.
    await app.until(`${rp}.querySelector('.akq-act .aki-tag')?.textContent.trim() === 'Edited'`, 5_000);
    assert.equal(await app.run(`${rp}.querySelector('.akq-h .akv-q')?.textContent.trim()`), "Add this rule?");
    const top = `Math.round(${rp}.querySelector('.akq-b').getBoundingClientRect().top - ${rp}.querySelector('.akq-h').getBoundingClientRect().top)`;
    const edited = await app.run(top);
    await app.run(`${rp}.querySelector('.akq-act .aki-reset').click()`);
    await app.until(`!${rp}.querySelector('.aki-ed-box') && !!${rp}.querySelector('.akq-act button.aki-edit')`, 5_000);
    assert.equal(await app.run(top), edited, "nothing moved under the question");
    await app.until(`document.activeElement?.matches('button.aki-edit') === true`, 5_000);
    await app.run(`${rp}.querySelector('button.aki-edit').click()`);
    await app.until(`${rp}.querySelector('.aki-ed-box textarea')?.value === 'Every change gets one reviewer before it merges.'`, 5_000);
    const words = "Every change gets one reviewer, and two for billing.";
    await app.run(typeInto(`${rp}.querySelector('.aki-ed-box textarea')`, words));
    assert.ok(await app.run(clickText(`${rp}.querySelector('.akb')`, ".btn", "Add rule")), "Add rule");
    await waitFor("the edited rule made", () => rows(app.hub, "rule").find((r) => r.text === words));
    const ruleAsk = askRow(app.hub, asks.rule.id);
    assert.equal(ruleAsk.parts[0].edited_by_member, true, "the edit went first");
    assert.equal(ruleAsk.parts[0].answer?.value?.kind, "yes");

    step("c) a bundle's rule and role: each its own card, nothing said twice; the role made is the member's");
    await open(asks.bundle);
    const bp = page(asks.bundle.id);
    const roleQ = `${bp}.querySelector('.akq:has(.aki-card[data-kind="role"])')`;
    await app.until(`${bp}.querySelectorAll('.aki-card').length === 2 && !!${roleQ}`, 15_000);
    assert.deepEqual(await app.run(`[...${bp}.querySelectorAll('.akq-h .akv-q')].map((h) => h.textContent.trim())`), ["Add this rule?", "Create this role?"]);
    assert.deepEqual(await app.run(`[...${bp}.querySelectorAll('.aki-card .aki-facts dt')].map((d) => d.textContent.trim())`), ["Why", "Why"], "why, once each, and nothing for a field left alone");
    assert.equal(await app.run(`!!${bp}.querySelector('.akq .rbks, .akq .ak-raw')`), false, "no list of the change under it");
    // Edit, and out again with nothing changed: read as before, the keyboard on Edit.
    await app.run(`${roleQ}.querySelector('button.aki-edit').click()`);
    await app.until(`!!${roleQ}.querySelector('.aki-ed-box') && !!${roleQ}.querySelector('button.aki-cancel')`, 5_000);
    assert.equal(await app.run(`document.activeElement?.closest('.aki-ed-box')?.dataset.kind ?? null`), "role", "the keyboard in its first field");
    await app.run(`${roleQ}.querySelector('button.aki-cancel').click()`);
    await app.until(`!${roleQ}.querySelector('.aki-ed-box') && document.activeElement?.matches('button.aki-edit') === true`, 5_000);
    await app.run(`${roleQ}.querySelector('button.aki-edit').click()`);
    await app.until(`!!${roleQ}.querySelector('.aki-ed-box textarea')`, 5_000);
    const when = "Reads each change before it merges, and every billing change twice.";
    await app.run(typeInto(`${roleQ}.querySelector('.aki-f-name input')`, "careful-reviewer"));
    await app.run(typeInto(`${roleQ}.querySelector('.aki-ed-box textarea')`, when));
    await app.until(`${roleQ}.querySelector('.akq-act .aki-tag')?.textContent.trim() === 'Edited'`, 5_000);
    for (const yes of ["Add rule", "Create role"]) await app.run(`(() => { const o = [...${bp}.querySelectorAll('.aop-o')].find((x) => x.querySelector('b')?.textContent.trim() === ${J(yes)}); o.querySelector('input').click(); return true; })()`);
    // Every one a yes, however it was picked: the bundle's button says so (asks-cross-project-bundle-browser.test.mjs).
    await app.until(`${bp}.querySelector('.akb .btn.pri')?.textContent.trim() === 'Approve all 2'`, 5_000);
    await app.run(`${bp}.querySelector('.akb .btn.pri').click()`);
    const reviewer = await waitFor("the edited role made", () => rows(app.hub, "role").find((r) => r.name === "careful-reviewer"));
    assert.deepEqual([reviewer.text, reviewer.at_once], [when, 2]);

    /** The project `name` made, its setup discussion on screen, and nothing else pressed. */
    const landedIn = async (name) => {
      const made = await waitFor(`${name} made`, () => rows(app.hub, "project").find((p) => p.name === name));
      assert.ok(made.setup_thread, `${name} names its setup discussion`);
      await app.until(`location.hash === ${J(`#/p/${made.id}/t/${made.setup_thread}`)}`, 20_000);
      await app.until(`document.querySelector('.th h1')?.textContent.trim() === 'Project setup'`, 20_000);
      return made;
    };

    step("d) an accounting project: its name and its team alone; edited, Create project (edited) lands in Project setup");
    await open(asks.accounting);
    const ap = page(asks.accounting.id);
    await app.until(`!!${ap}.querySelector('.aki-ps')`, 15_000);
    assert.deepEqual(await app.run(`[...${ap}.querySelectorAll('.aki-ps .aki-h')].map((h) => h.textContent.trim())`), ["Project", "Team"]);
    assert.deepEqual(await app.run(`[...${ap}.querySelectorAll('.aki-ps .aki-role-n')].map((h) => h.textContent.trim())`), ["Hive", "Workhorse"]);
    assert.equal(await app.run(`${ap}.querySelectorAll('.aki-ps .aki-in').length`), 1, "one field: its name");
    assert.equal(await app.run(`${ap}.querySelector('.akb .btn.pri')?.textContent.trim()`), "Create project");
    await app.run(typeInto(`${ap}.querySelector('.aki-ps-h input')`, "Bookkeeping Studio"));
    await app.until(`${ap}.querySelector('.akb .btn.pri')?.textContent.trim() === 'Create project (edited)'`, 5_000);
    await app.run(`${ap}.querySelector('.akb .btn.pri').click()`);
    const books = await landedIn("Bookkeeping Studio");
    const made = askRow(app.hub, asks.accounting.id).parts[0].spec.of;
    assert.deepEqual([made.made, made.setup_thread], [books.id, books.setup_thread], "the ask names both");
    // Its answered ask, opened again: the way back into the discussion.
    await open(asks.accounting);
    await app.until(`!!${ap}?.querySelector('.aki-go > a')`, 20_000);
    assert.equal(await app.run(`${ap}.querySelector('.aki-go > a').textContent.trim()`), "Open Project setup");
    await app.run(`${ap}.querySelector('.aki-go > a').click()`);
    await landedIn("Bookkeeping Studio");

    step("e) an edit the hub refuses: said in words, never Try again, and the screen stays");
    await open(asks.engineering);
    const ep = page(asks.engineering.id);
    await app.until(`!!${ep}.querySelector('.aki-ps')`, 15_000);
    const before = await app.run("location.hash");
    await app.run(typeInto(`${ep}.querySelector('.aki-ps-h input')`, ""));
    await app.run(`${ep}.querySelector('.akb .btn.pri').click()`);
    await app.until(`(${ep}.querySelector('.akb')?.innerText ?? '').includes('Name the project.')`, 15_000);
    assert.ok(!(await app.run(`${ep}.querySelector('.akb').innerText`)).includes("Try again"), "a refusal the same edit meets again is never Try again");
    assert.equal(await app.run(`${ep}.querySelector('.aki-ps-h input').value`), "", "the name as the member left it");
    assert.equal(askRow(app.hub, asks.engineering.id).state, "open", "nothing answered");
    assert.equal(await app.run("location.hash"), before, "the screen stays");
    await app.run(typeInto(`${ep}.querySelector('.aki-ps-h input')`, "Atlas Web"));
    await sleep(100);
    await app.run(`${ep}.querySelector('.akb .btn.pri').click()`);
    await landedIn("Atlas Web");

    // A new proposal of one name, each from a Home thread of its own.
    const propose = (name) => {
      const thread = madeId(cmd(app.hub, "thread.create", { title: `Plan ${name}` }));
      const ask = askOf(cmd(app.hub, "project.propose", { name, context: "You asked for a project. This makes it, with its team." }, thread));
      assert.ok(ask?.id, `${name} is asked`);
      return { ...ask, thread };
    };
    const card = `document.querySelector('article.ask')`;
    const toCard = async (ask) => {
      await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(ask.thread)} } })`);
      await app.until(`!!${card}?.querySelector('.aki-ps')`, 20_000);
    };

    step("f) from the thread's card");
    await toCard(propose("Podcast"));
    assert.ok(await app.run(clickText(card, ".btn", "Create project")), "Create project on the card");
    await landedIn("Podcast");

    step("f) from its own page, opened over the thread: Back returns to the thread, never to the answered ask");
    const garden = propose("Garden");
    await toCard(garden);
    const fromThread = await app.run("location.hash");
    await app.run(`(__pill.go({ project: null, screen: { kind: "needs", ask: ${J(garden.id)} } }, { via: "jump" }), true)`);
    const gardenPage = page(garden.id);
    await app.until(`!!${gardenPage}?.querySelector('.akb .btn.pri')`, 15_000);
    assert.ok(await app.run(clickText(`${gardenPage}.querySelector('.akb')`, ".btn", "Create project")), "Create project on its page");
    await landedIn("Garden");
    await app.run("(history.back(), true)");
    await app.until(`location.hash === ${J(fromThread)}`, 10_000);

    step("f) from its row's tick in the Inbox");
    const trip = propose("Trip");
    await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
    const tick = `document.querySelector(${J(`.main.akn li[data-ask-id="${trip.id}"] .apr`)})`;
    // Folded past its first rows (the demo's own asks may lead): shown whole, as a person does.
    await app.until(`document.querySelectorAll('.main.akn li[data-ask-id]').length > 0`, 20_000);
    await app.run(`(() => { for (const b of document.querySelectorAll('.main .gp h2 .fw[aria-expanded=false]')) b.click(); for (const b of document.querySelectorAll('.main .gp .sa')) b.click(); return true; })()`);
    await app.until(`!!${tick}`, 20_000).catch(async (e) => {
      throw new Error(`${e.message}\n${J(await app.run(`[...document.querySelectorAll('.main.akn li[data-ask-id]')].map((l) => [l.dataset.askId, l.innerText.replace(/\\s+/g, ' ').slice(0, 80), !!l.querySelector('.apr')])`))}`);
    });
    // A press on a row that has only just come waits (`focusQueue.ts` HOLD).
    await sleep(1_000);
    await app.run(`${tick}.click()`);
    await landedIn("Trip");

    step("f) moved on before the hub answered: the member stays where they went");
    const choir = propose("Choir");
    await toCard(choir);
    await app.run(clickText(card, ".btn", "Create project"));
    await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
    await waitFor("Choir made", () => rows(app.hub, "project").find((p) => p.name === "Choir"));
    await sleep(4_000);
    assert.equal(await app.run("location.hash"), "#/inbox", "never yanked");

    step("g) one role alone: every grant said, and why once; a role changed: titled by its picks, new beside old");
    await open(roles.grants);
    const grantsPage = page(roles.grants.id);
    await app.until(`!!${grantsPage}.querySelector('.aki-card .aki-facts')`, 15_000);
    assert.deepEqual(await app.run(`[...${grantsPage}.querySelectorAll('.aki-card .aki-facts dt')].map((d) => d.textContent.trim())`), ["Fallbacks", "Where it runs", "Read only", "Approval level", "Can approve", "Integrations", "Places", "Why"]);
    assert.equal(await app.run(`${grantsPage}.querySelector('.aki-card [data-fact="why"] dd').textContent.trim()`), "It holds a release itself, so it needs to approve deploys", "a reason the ask does not give");
    // A fallback names its harness to a screen reader, beside the mark that says it to everyone else.
    assert.deepEqual(await app.run(`[...${grantsPage}.querySelectorAll('.aki-card [data-fact="fallbacks"] .aki-m')].map((m) => [!!m.querySelector('.u-mp-mk'), m.querySelector('.sr')?.textContent])`), [[true, "Claude"], [true, "Claude"]]);
    await open(roles.update);
    const up = page(roles.update.id);
    await app.until(`!!${up}.querySelector('.aki-card .aki-facts')`, 15_000);
    assert.equal(askRow(app.hub, roles.update.id).title, "Change the role Tester: model, threads at once and read only");
    assert.deepEqual(await app.run(`[...${up}.querySelectorAll('.aki-card .aki-facts > div')].map((r) => [r.querySelector('dt').textContent.trim(), r.querySelector('.aki-was').textContent.trim()])`), [["Model", "was GPT-6 Sol, ChatGPT, Medium"], ["At once", "was no limit"], ["Read only", "was off"]]);

    step("g) a new model alone: the harness and the effort kept are said; Edit goes to its chip, which stays in that harness");
    await open(roles.kept);
    const kp = page(roles.kept.id);
    await app.until(`!!${kp}.querySelector('.aki-card .aki-facts [data-fact="harness"]')`, 15_000);
    const said = `[...${kp}.querySelectorAll('.aki-card .aki-facts > div')].map((r) => [r.querySelector('dt').textContent.trim(), r.querySelector('dd').innerText.replace(/\\s+/g, ' ').trim()])`;
    const rowsOf = async () => Object.fromEntries(await app.run(said));
    await app.until(`${kp}.querySelector('.aki-card .aki-facts > div .sr')?.textContent === 'OpenCode'`, 15_000);
    const kept = await rowsOf();
    assert.deepEqual(Object.keys(kept), ["Model", "Harness", "Effort", "Fallbacks"]);
    assert.deepEqual([kept.Harness, kept.Effort], ["OpenCode", "Medium"]);
    assert.match(kept.Model, /was Haiku 5\.5$/, "nothing that stays reads as taken away");
    assert.match(kept.Fallbacks, /Haiku 5\.5.*studio-runner.*Low/, "a harness with no mark of its own, in sight");
    await app.run(`${kp}.querySelector('button.aki-edit').click()`);
    await app.until(`document.activeElement?.matches('.aki-f-model button') === true`, 5_000);
    assert.equal(await app.run(`document.activeElement.getAttribute('aria-label')`), "Model: Sonnet 5.5, OpenCode");
    assert.equal(await app.run(`[...${kp}.querySelectorAll('.aki-facts dd[data-was] > *')].map((e) => e.textContent.trim()).join('|')`), "Model|Haiku 5.5", "what it was, by its field's name");
    const editing = await rowsOf();
    assert.deepEqual(Object.keys(editing), ["Harness", "Effort", "Was", "Fallbacks"], "what stays is right under the open field, then what it was");
    assert.deepEqual([editing.Harness, editing.Effort], ["OpenCode", "Medium"]);
    await app.run(`${kp}.querySelector('button.aki-cancel').click()`);

    step("g) a bundle about another project's role and rule: each says whose it is");
    await open(roles.elsewhere);
    const xp = page(roles.elsewhere.id);
    await app.until(`${xp}.querySelectorAll('.aki-card [data-fact="scope"]').length === 2`, 15_000);
    assert.deepEqual(await app.run(`[...${xp}.querySelectorAll('.aki-card')].map((c) => [c.dataset.kind, c.querySelector('.aki-facts > div dt').textContent.trim(), c.querySelector('.aki-facts > div dd').textContent.trim()])`), [["role", "Scope", "Harbor launch"], ["rule", "Scope", "Harbor launch"]]);
    assert.equal(await app.run(`${xp}.querySelector('.aki-card[data-kind="role"] .aki-role-n').textContent.trim()`), "Press");
    // The hub says what the rule was, and the card shows it under the new words.
    assert.deepEqual(await app.run(`[...${xp}.querySelectorAll('.aki-card[data-kind="rule"] p.aki-words, .aki-card[data-kind="rule"] p.aki-was')].map((e) => e.textContent.trim())`), ["Every invitation names the harbor hall.", "was “Every invitation names the old pier.”"]);
    assert.equal(await app.run(`!!${up}?.querySelector('[data-fact="scope"]')`), false, "a role of the ask's own project does not");

    step("h) what a rule was; a long one whose words stay, and a long list that stays, are read whole and never as taken away");
    const drawn = async (ask) => {
      await open(ask);
      const p = page(ask.id);
      await app.until(`!!${p}.querySelector('.aki-card, .rbk')`, 15_000);
      await sleep(300);
      return app.run(`(() => { const p = ${p}; return { was: p.querySelector('.aki-card p.aki-was')?.textContent.trim() ?? null, diffs: p.querySelectorAll('.rbk-diff').length, quotes: [...p.querySelectorAll('.rbk-quote')].map((q) => q.querySelector('.qt').textContent.trim()) }; })()`);
    };
    assert.deepEqual(await drawn(was.ruleShort), { was: "was “Ads run in the morning paper.”", diffs: 0, quotes: [] });
    const longRule = await drawn(was.ruleLong);
    assert.deepEqual([longRule.was, longRule.diffs, longRule.quotes], [null, 1, []]);
    const secret = await drawn(was.rulePrivate);
    assert.deepEqual([secret.diffs, secret.quotes.length], [0, 1], "nothing of the rule goes");
    assert.match(secret.quotes[0], /^Every press note names the old pier.*until the week itself\.$/s);
    const list = await drawn(was.fallbacks);
    assert.deepEqual([list.diffs, list.quotes], [0, []]);
    const kept8 = `[...${page(was.fallbacks.id)}.querySelectorAll('.aki-card [data-fact="fallbacks"] .aki-m')].map((m) => m.textContent.replace(/\\s+/g, ' ').trim())`;
    await app.until(`${kept8}.length === 8`, 10_000);
    const lines = await app.run(kept8);
    assert.match(lines[0], /Opus 5\.5.*High/, "a line each, as every model reads");
    assert.match(lines[7], /Haiku 5\.5.*Low/);
  } finally {
    await app.close();
  }
});
