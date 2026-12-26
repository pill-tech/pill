// What a finger's selection is offered in an ask on its own screen, for the UI gate's visual pass, each in Dark and Light:
// the toolbar in the place of the docked bar's buttons on an iPad each way round (and the bar at rest beside it, and with a
// comment begun in it), a secret's bar the same, at a phone's foot, at its head with the words at the foot, and off the bar while a comment is spoken into it; under
// the line of answers an ask of several questions reads back;
// then the cite box over an iPad's keys, with and without that recording. The running app on a real hub, the keyboard and
// the finger simulated. Not a test (`ask-cite-touch-browser.test.mjs` is):
//
//   CHROME=… node test/ask-cite-touch-shots.mjs <folder>
//
// Writes <folder>/*.png and <folder>/notes.json; exits 1 when a state was not reached, the toolbar is over the words, or
// something ran off the screen.

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { CELLS, IPADS, answerBar, askView, device, hubOf, keysDown, keysUp, offered, openAt, select, typeInto } from "./ask-cite-lib.mjs";
import { stage } from "./dictation-inputs-lib.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const out = resolve(process.argv[2] ?? "ask-cite-touch-shots");
mkdirSync(out, { recursive: true });
const PHONE = CELLS[2];
const WORDS = "holds both weeks until Friday";
const COMMENT = `document.querySelector('.slm .slc textarea')`;
const notes = [];
const missed = [];

const app = await openApp({ width: 834, height: 1194, threads: 1, hover: false });
await app.listen();

const MEASURE = `(() => {
  const box = (e) => { if (!e) return null; const r = e.getBoundingClientRect(); return [r.left, r.top, r.right, r.bottom].map(Math.round); };
  const m = document.querySelector('.slm'), s = getSelection(), bar = [...document.querySelectorAll('.main.akv :is(.akb,.um-secret-stick>.um-secret-bar)')].at(-1);
  return { viewport: [innerWidth, innerHeight], menu: box(m), dock: !!m?.matches('.slm-dock'), words: s.rangeCount && !s.isCollapsed ? box(s.getRangeAt(0)) : null, bar: box(bar), chips: [...document.querySelectorAll('.main.akv .akb-rb > .akb-i')].map((e) => [Math.round(e.getBoundingClientRect().bottom), getComputedStyle(e).visibility === 'visible']), tray: !!m?.matches('.slm-tray'), title: !!m?.matches('.slm-title'), hidden: document.querySelector('.main.akv [data-sel-dock]')?.className ?? null, over: document.documentElement.scrollWidth - innerWidth };
})()`;
async function shoot(tag, check = () => []) {
  await app.run(`document.fonts.ready.then(() => true)`);
  await sleep(500);
  await app.shot(join(out, `${tag}.png`));
  const m = await app.run(MEASURE);
  notes.push({ shot: tag, ...m });
  if (m.over > 1) missed.push(`${tag}: ${m.over}px past the window`);
  if (m.dock && m.words && m.words[3] > m.menu[1] && m.words[1] < m.menu[3]) missed.push(`${tag}: over the words: ${J(m)}`);
  if (m.menu && (m.menu[0] < 0 || m.menu[1] < 0 || m.menu[2] > m.viewport[0] || m.menu[3] > m.viewport[1])) missed.push(`${tag}: off the screen: ${J(m)}`);
  for (const p of check(m)) missed.push(`${tag}: ${p}: ${J(m)}`);
}
const docked = (inRow) => (m) => (m.dock && m.tray === inRow && !!m.hidden === inRow ? [] : [inRow ? "not docked in its bar's row" : "not docked clear of its bar"]);

try {
  const hub = hubOf(app);
  const project = app.world.projects[0];
  hub.cmd("thread.create", { project, title: "Launch planning", harness: "claude-code" });
  const thread = hub.rows("thread").find((r) => r.title === "Launch planning").id;
  const raise = (title, context, parts) => {
    hub.cmd("ask.raise", { thread, title, context, parts }, thread);
    return hub.rows("ask").find((a) => a.title === title).id;
  };
  const story = [
    "We have two weeks to choose from for the launch, and the venue needs an answer before the end of this week.",
    "The first week is cheaper by about a tenth, and the room is free from the Monday, so the stage can be built a day early. The second week gives the film another five days, which the edit would use.",
    `The venue ${WORDS}, and the team needs to know which one to plan for.`,
    "If we take the first week, the invitations go out tomorrow and the caterer is booked the same day. If we take the second, both can wait until Monday.",
    "Either way the talk, the demo and the evening stay as they are, and nobody who has already booked travel has to change it.",
  ].join("\n\n");
  const ask = raise("Pick the launch week", story, [{ id: "go", kind: "approve", action: "Book the first week", does: "Books the room from Monday to Friday.", where: "The venue", undo: "Cancel by Friday." }]);
  // Longer than a phone's screen above the words, so they can stand at its foot.
  const long = raise(
    "Pick the week for the launch",
    [
      "The launch has been planned around one week since the summer, and three things have moved since then: the film, the room and the people who have to travel.",
      "The film is cut and the sound is not. The mix needs four days with everybody in one place, and the studio is only free in the week before the first of our two weeks.",
      "The room can be ours from the Monday of either week. In the first, the stage can be built a day early and tested with the film the same evening. In the second, another event leaves on the Monday night, so the build starts on Tuesday.",
      "Eleven people travel. Six have flights they can change until the end of the month, and five have not booked. The hotel holds twelve rooms for us in both weeks at the same price.",
      "The press list goes out ten days before the day itself, so with the first week it has to be ready by Wednesday, and with the second there is time to add the two names we are still waiting on.",
      `The venue ${WORDS}, and the team needs to know which one to plan for.`,
      "If we take the first week, the invitations go out tomorrow. If we take the second, they can wait until Monday.",
    ].join("\n\n"),
    [{ id: "go", kind: "approve", action: "Book the first week", does: "Books the room from Monday to Friday.", where: "The venue", undo: "Cancel by Friday." }],
  );
  const always = (() => {
    const title = "Send the launch email";
    hub.cmd("ask.raise", { thread, title, context: `The venue ${WORDS}, and the announcement goes out once this is approved.`, gate: "outside", parts: [{ id: "p", kind: "approve", action: "Send the launch email", does: "Sends the announcement to the 240 people on the beta list.", where: "The team's mail account", undo: "It cannot be unsent." }] }, thread);
    return hub.rows("ask").find((a) => a.title === title).id;
  })();
  const secret = raise("Add the venue's token", `The venue ${WORDS}, and its booking page needs a token to hold the one we choose.`, [{ id: "s", kind: "secret", name: "venue-token", what: "A token to book the venue with", service: "The venue" }]);

  // Several questions, the last one's words those picked: on a phone they stand right over the bar's line of answers.
  const several = raise("Plan the launch week", "Three things are open before the invitations go out.", [
    { id: "week", kind: "choice", question: "Which week?", options: [{ id: "one", label: "The first week", consequence: "Cheaper by a tenth." }, { id: "two", label: "The second week", consequence: "Five more days for the film." }] },
    { id: "who", kind: "choice", question: "Who tells the venue?", options: [{ id: "sam", label: "Sam", consequence: "They know the venue." }, { id: "ops", label: "The events team", consequence: "They hold the booking." }] },
    { id: "say", kind: "text", question: `The venue ${WORDS}. What should we tell them?` },
  ]);
  const answered = async (mode) => {
    await open(several, mode);
    const v = askView(several);
    await app.run(`(${v}.querySelector('.akq[data-part=week] .aop-o, .akq[data-part=week] .akv-o')?.click(), true)`);
    await app.run(typeInto(`${v}.querySelector('.akq[data-part=say] textarea')`, "The first week, if the film is cut by then"));
    await app.until(`${v}.querySelectorAll('.akb-rb > .akb-i').length === 3`, 5_000);
  };
  const chips = (m) => (m.chips?.length === 3 && m.chips.every((c) => c[1] && c[0] <= m.menu[1] + 4) ? [] : ["the answers read back are not in sight, clear over the toolbar"]);

  const open = async (id, mode, foot = ".akb") => {
    await openAt(app, `#/p/${project}/inbox/${id}`, { mode });
    await app.until(`!!${answerBar(askView(id), foot)}`, 20_000);
  };
  const pick = async (id, block) => {
    await app.until(select(`${askView(id)}.querySelector('.akv-b')`, WORDS, block), 10_000);
    await app.until(`!!${offered("Cite")}`, 5_000);
  };
  const cite = async (seen) => {
    await app.run(`${offered("Cite")}.click()`);
    await app.until(`document.activeElement === ${COMMENT}`, 5_000);
    await app.run(typeInto(COMMENT, "Which week is cheaper once the film is in?"));
    await app.run(keysUp(seen));
    await app.until(`document.documentElement.hasAttribute('data-u-kb')`, 5_000);
    await sleep(400);
  };
  /** Opened from its row in the Inbox's list, its stepper beside Back. */
  const fromList = async (id, mode) => {
    await openAt(app, `#/p/${project}/inbox`, { mode });
    const row = `document.querySelector(${J(`.main .akrl > li[data-ask-id="${id}"] .ar`)})`;
    await app.until(`(() => { if (${row}) return true; for (const b of document.querySelectorAll('.main .gp h2 .fw[aria-expanded=false], .main .gp .sa')) b.click(); return false; })()`, 15_000);
    await app.run(`${row}.click()`);
    await app.until(`!!${answerBar(askView(id))}`, 20_000);
  };
  const atHead = (m) => (m.dock && m.title && !m.tray ? [] : ["not in the title's place"]);
  const tried = (tag, fn) => fn().catch((e) => void missed.push(`${tag}: ${String(e?.message ?? e).slice(0, 300)}`));

  for (const [mode, light] of [["ink", "dark"], ["paper", "light"]]) {
    for (const d of IPADS) {
      const at = `${d.name}-${light}`;
      await tried(at, async () => {
        await device(app, d);
        await open(ask, mode);
        await shoot(`${at}-ask-0-at-rest`);
        await pick(ask, "center");
        await shoot(`${at}-ask-1-selected`, docked(true));
        await cite(d.seen);
        await shoot(`${at}-ask-2-cite-over-keys`);
        await app.run(keysDown);
        await open(ask, mode);
        // Folded to an icon where the bar is narrow: opened first.
        await app.run(`(() => { const i = ${askView(ask)}.querySelector('.akb .akb-cm'); if (i?.getClientRects().length) i.click(); return true; })()`);
        await app.run(typeInto(`${askView(ask)}.querySelector('.akb textarea')`, "The first one, if the film is cut by then"));
        await pick(ask, "center");
        await shoot(`${at}-ask-3-comment-begun`, docked(true));
        await app.run(typeInto(`${askView(ask)}.querySelector('.akb textarea')`, ""));
        await open(secret, mode, ".um-secret-stick>.um-secret-bar");
        await pick(secret, "nearest");
        await shoot(`${at}-secret-selected`, docked(true));
        await answered(mode);
        await pick(several, "center");
        await shoot(`${at}-questions-selected`, (m) => [...docked(true)(m), ...chips(m)]);
        await open(ask, mode);
        await stage(app, `${askView(ask)}.querySelector('.akb')`, "recording");
        await app.until(`!!${askView(ask)}.querySelector('.akb .vcb-done')`, 10_000);
        await pick(ask, "center");
        await shoot(`${at}-recording-1-selected`, atHead);
        await cite(d.seen);
        await shoot(`${at}-recording-2-cite-over-keys`, (m) => (m.menu[3] <= m.bar[1] ? [] : ["the cite box is over the recording"]));
        await app.run(keysDown);
      });
    }
    await tried(`list-${light}`, async () => {
      await device(app, IPADS[0]);
      await fromList(ask, mode);
      await stage(app, `${askView(ask)}.querySelector('.akb')`, "recording");
      await app.until(`!!${askView(ask)}.querySelector('.akb .vcb-done')`, 10_000);
      await pick(ask, "center");
      await shoot(`${IPADS[0].name}-${light}-recording-3-from-the-list`, atHead);
    });
    const at = `phone-${light}`;
    await tried(at, async () => {
      await device(app, PHONE);
      await open(ask, mode);
      await pick(ask, "center");
      await shoot(`${at}-ask-1-foot`, (m) => (m.dock && m.menu[3] > m.viewport[1] - 60 ? [] : ["not at the foot"]));
      await app.run(`${offered("Cite")}.click()`);
      await app.until(`document.activeElement === ${COMMENT}`, 5_000);
      await app.run(typeInto(COMMENT, "Which week is cheaper once the film is in, and who tells the venue?"));
      await shoot(`${at}-ask-3-cite`);
      await answered(mode);
      await pick(several, "nearest");
      await app.run(`(${askView(several)}.querySelector('.akb').scrollIntoView({ block: 'end' }), true)`);
      await sleep(500);
      await shoot(`${at}-questions-selected`, (m) => [...docked(true)(m), ...chips(m)]);
      await open(long, mode);
      await pick(long, "end");
      await shoot(`${at}-ask-2-head`, atHead);
      await open(always, mode);
      await pick(always, "nearest");
      await app.run(`(${askView(always)}.querySelector('.akb').scrollIntoView({ block: 'end' }), true)`);
      await sleep(500);
      await shoot(`${at}-always-selected`, docked(true));
      await open(secret, mode, ".um-secret-stick>.um-secret-bar");
      await pick(secret, "nearest");
      await shoot(`${at}-secret-selected`, docked(true));
    });
  }
} finally {
  writeFileSync(join(out, "notes.json"), J({ notes, missed, errors: app.said.filter((x) => x.level === "error").map((x) => String(x.text).slice(0, 200)) }, null, 2));
  await app.close();
}
console.log(`${notes.length} pictures; ${missed.length ? `missed:\n${missed.join("\n")}` : "nothing missed"}`);
process.exit(missed.length ? 1 : 0);
