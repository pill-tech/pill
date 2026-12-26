// Pictures of the composer as one shape (thread/Composer.tsx, design/composer-next.css; waves/active #64919), for looking
// at by eye, on the real app against a real hub that offers `composer_ux_v2`: a thread at rest and written in, a turn
// running (nothing typed, words typed, with a model and with none), the queue open with a row's actions, a queued message
// edited, the @ list, a word typed in it and what it puts in the words, a long draft opened on a thread, on a project's page and under an
// unfolded brief, a file dragged over and a recording. On a desktop (1440 by 900), a tablet upright (834 by 1194, a
// finger) and a phone (390 by 844, a finger), in Dark and in Light, and in a short window (1440 by 560).
// Each picture is checked as it is shot: nothing past the window sideways, the composer whole on the screen, no button of
// its row cut or over another, under a finger every one 44px. What fails is named in manifest.json and the script exits 1
// once every picture is taken.
//
//   CHROME=… node test/composer-ux-v2-shots.mjs <folder> [--only desktop-dark,phone-light] [--states running,queue]

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openAppWithRoom, ownThread } from "./browser.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const argv = process.argv.slice(2);
const list = (flag) => (argv.includes(flag) ? argv[argv.indexOf(flag) + 1].split(",") : null);
const out = resolve(argv[0] && !argv[0].startsWith("--") ? argv[0] : "composer-ux-v2-shots");
mkdirSync(out, { recursive: true });

const FRAMES = [
  { name: "desktop", width: 1440, height: 900 },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true, phone: true },
  { name: "short", width: 1440, height: 560, states: ["expanded-thread", "expanded-project", "expanded-brief", "brief"] },
];
const MODES = [["ink", "dark"], ["paper", "light"]];

const DRAFT = "Compare the two quotes and say which one covers delivery";
const LONG = `Before we pick a supplier, I want one page that puts the two quotes side by side.

What each one covers: materials, delivery, assembly, and who pays if a date slips. Say where a price is for the whole order and where it is for one unit, since the two are not written the same way.

What is missing: the second quote has no lead time for the oak, and the first leaves out the return trip. Ask both for the missing line rather than guess it.

What we would lose by waiting a week:
- the workshop's slot in March
- the early order price, which ends on Friday
- the driver who knows the building

Then a recommendation in two sentences, and the one question that would change it.

Keep the numbers in a table. Round nothing. If a figure comes from an email and not from the quote itself, say so beside it.

When it is ready, send me the page first. I will read it before it goes to anyone else, and I may want to change the order of the sections.

One more thing: last year's order had the same problem with the return trip. Look at how we settled it then, and whether the supplier kept to it.`;
const QUEUED = ["Then check the delivery dates against the March plan", "Put the totals in a table, in euros and in dollars", "Ask the workshop for the missing lead time"];
const BRIEF = (project) => ({
  project,
  kind: "Objections",
  subject: "It costs too much",
  title: "Objection: It costs too much",
  facts: [["Heard", "12 deals, last 90 days"], ["Outcome", "5 won, 4 lost, 3 open"], ["Answer used most", "Compare the cost of a month of manual work with a year of the plan, then offer a pilot with one team before the whole company signs."]],
  instruction: `Read these twelve deals where price came up as the objection and tell me what the ones we won had in common. Then draft one short answer our team can give the next time a buyer says it costs too much, and say which of the open deals to try it on first.\n\n${["Northwind Logistics", "Contoso Retail Group", "Fabrikam Manufacturing", "Tailspin Outdoor", "Wide World Importers", "Adventure Works Cycles", "Litware Health", "Proseware Education"].map((d, i) => `${i + 1}. ${d}: note when price first came up, who raised it and what we answered.`).join("\n")}\n\nKeep it to one page.`,
});

const M = `document.querySelector('.cmp #msg')`;
const ENDS = `[...document.querySelectorAll('.cmp .sendc button')].filter((b) => b.getClientRects().length).map((b) => b.getAttribute('aria-label') || b.textContent.trim())`;
const LIST = `document.querySelector('[data-slot=trigger-menu-content][data-open]')`;
/** What a picture shows, as it is laid out. */
const LOOK = `(() => {
  const box = (e) => { if (!e || !e.getClientRects().length) return null; const b = e.getBoundingClientRect(); return { l: b.left, r: b.right, t: b.top, b: b.bottom, w: b.width, h: b.height }; };
  const cmp = document.querySelector('.cmp'), form = cmp?.querySelector('form.comp'), bar = form?.querySelector('.comp-bar');
  const of = (e) => (e.getAttribute('aria-label') || e.textContent.trim() || e.className).slice(0, 40);
  const on = [...(bar?.querySelectorAll('button') ?? [])].filter((b) => b.getClientRects().length && getComputedStyle(b).visibility !== 'hidden');
  const chip = bar?.querySelector('.u-mp-chip'), name = chip?.querySelector('.u-mp-chip-n');
  return {
    vw: innerWidth, vh: innerHeight, over: document.documentElement.scrollWidth - innerWidth, coarse: matchMedia('(pointer: coarse)').matches,
    cmp: box(cmp), form: box(form), words: box(form?.querySelector('.rte')), bar: box(bar), brief: box(cmp?.querySelector(':scope > .brc')), briefRoom: cmp?.querySelector('.brp:not([hidden])')?.clientHeight ?? null,
    buttons: on.map((b) => ({ n: of(b), ...box(b) })),
    parts: [...(bar?.children ?? [])].filter((e) => getComputedStyle(e).display !== 'contents' && getComputedStyle(e).visibility !== 'hidden').map((e) => ({ n: e.className, cut: e.matches('.comp-r:not(.has-vcd), .comp-hst') && e.scrollWidth > e.clientWidth + 1, ...box(e) })).filter((e) => e.w),
    chip: chip && box(chip) ? { name: name?.textContent, shown: !!box(name), cut: !!box(name) && name.scrollWidth > name.clientWidth + 1, fit: chip.parentElement.dataset.pkFit ?? null, w: box(chip).w } : null,
    // The place's name, where it is drawn: whole, or cut with some eight letters left.
    stub: (() => { const n = bar?.querySelector('.u-mp-place-n'); return !!n?.getClientRects().length && n.scrollWidth > n.clientWidth + 1 && n.clientWidth < 64 && !bar.querySelector('.u-mp-chip'); })(),
    list: box(${LIST}), cls: form?.className,
  };
})()`;

const app = await (async () => {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "none,composer_superpowers,composer_ux_v2" });
  try {
    // Software WebGL: the owner's Pill Pals are drawn, as they are for everyone.
    return await openAppWithRoom({ width: 1440, height: 900, hover: true, webgl: true });
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
})();
const manifest = { shots: [], fails: [] };
const project = app.world.projects[0];
const words = (text) => app.run(`(() => { const t = ${M}; t.focus(); t.value = ${J(text)}; t.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
const typed = async (before, text) => (await words(before), await app.run(`(getSelection().selectAllChildren(${M}), getSelection().collapseToEnd(), true)`), await app.send("Input.insertText", { text }));
const press = (label) => app.run(`(() => { const b = [...document.querySelectorAll('.cmp button')].filter((x) => x.getClientRects().length).find((x) => (x.getAttribute('aria-label') || x.textContent.trim()) === ${J(label)}); b?.click(); return !!b; })()`);
const key = async (k, code) => { for (const type of ["rawKeyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: k, code: k, windowsVirtualKeyCode: code, nativeVirtualKeyCode: code }); };
const point = (sel) => app.run(`(() => { const r = document.querySelector(${J(sel)}).getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
const mouse = async (sel) => app.send("Input.dispatchMouseEvent", { type: "mouseMoved", ...(await point(sel)) });
const away = () => app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 4, y: 4 });
const tap = async (sel) => { const p = await point(sel); await app.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [p] }); await app.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] }); };
const go = async (at, screen, seen = `!!${M}`) => {
  await app.run(`(__pill.go(${J({ project: at, screen })}), true)`);
  await app.until(`${screen.id ? `location.hash.includes(${J(screen.id)}) && ` : ""}${seen}`, 20_000);
  await sleep(300);
};
const created = async (args) => {
  const made = await app.run(`__pill.the().send("thread.create", ${J({ harness: "claude-code", ...args })}).answer`);
  if (!made.ok) throw new Error(J(made));
  mine.push(made.output.row.id);
  return made.output.row.id;
};
/** The frame's own threads, put away as it ends: the next one's sidebar starts as this one's did. */
let mine = [];
/** A thread with a turn running in it, on screen: the stand-in plays it for some twenty seconds. */
const running = async (args) => {
  const id = await created(args);
  await go(args.project ?? null, { kind: "thread", id });
  await app.run(`__pill.the().send("thread.send", ${J({ thread: id, text: "show me live work" })}).answer.then(() => true)`);
  await app.until(`(${ENDS}).includes('Stop')`, 40_000);
  return id;
};

// One thread with something said in it, at rest: what a composer is read under.
const { id: talked } = await ownThread(app, "Supplier quotes for the oak", project);
for (const text of ["Which of the two quotes covers delivery?", "Keep the totals in euros"]) {
  await app.run(`__pill.the().send("thread.send", ${J({ thread: talked, text })}).answer.then(() => true)`);
  await sleep(1_500);
  await app.until(`(() => { const r = __pill.the().row('thread', ${J(talked)}); return !!r && r.state !== 'running' && r.state !== 'queued' && !(r.queued ?? []).length; })()`, 90_000);
}

const wanted = list("--only"), wantedStates = list("--states");
let touched = false;
for (const f of FRAMES) {
  for (const [mode, theme] of MODES) {
    if (wanted && !wanted.includes(`${f.name}-${theme}`)) continue;
    // A Chrome that had touch loses the launch flags' mouse: a mouse's frame starts in a fresh tab.
    if (!f.finger && touched) (await app.renew(), (touched = false));
    if (f.finger) (await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 }), (touched = true));
    await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 0, mobile: !!f.finger });
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
    await app.until(`document.documentElement.dataset.mode === ${J(mode)} && typeof __pill !== 'undefined' && !!document.querySelector('.col, .app') && __pill.the().status.caughtUp && (__pill.the().status.features ?? []).includes('feat:composer_ux_v2')`, 40_000);
    await app.run(`document.fonts.ready.then(() => true)`);
    if (!f.finger) await away();

    const shot = async (state, { cut = false } = {}) => {
      await sleep(350);
      const name = `${f.name}-${theme}-${state}`, look = await app.run(LOOK);
      await app.shot(join(out, `${name}.png`));
      const fail = (why) => manifest.fails.push({ name, why });
      if (look.over > 0) fail(`${look.over}px past the window sideways`);
      if (look.coarse !== !!f.finger) fail("the wrong pointer");
      if (look.form && (look.form.t < -0.5 || look.form.b > look.vh + 0.5)) fail(`the composer past the screen: ${J(look.form)}`);
      if (look.words && look.bar && look.words.b > look.bar.t + 1 && look.words.t < look.bar.t && !look.cls.includes("comp-rest")) fail(`the words over the row of controls: ${J([look.words, look.bar])}`);
      if (look.brief && look.form && look.brief.b > look.form.t + 1) fail(`the brief over the words: ${J([look.brief, look.form])}`);
      const across = [...look.buttons].sort((a, b) => a.l - b.l);
      across.forEach((b, i) => {
        if (look.form && (b.l < look.form.l - 0.5 || b.r > look.form.r + 0.5)) fail(`${b.n} past the box`);
        if (i && b.l < across[i - 1].r - 0.5 && b.t < across[i - 1].b && across[i - 1].t < b.b) fail(`${b.n} over ${across[i - 1].n}`);
        // The dictated mark's own remove has its 44 by its `::before` (dictation-wave.css).
        if (f.finger && b.n !== "Remove dictated mark" && (b.w < 43.5 || b.h < 43.5)) fail(`${b.n} is ${b.w} by ${b.h}`);
      });
      // Each part of the row clear of the next, words as well as buttons, and none holding more than it has room for.
      const parts = [...look.parts].sort((a, b) => a.l - b.l);
      parts.forEach((p, i) => {
        if (i && p.l < parts[i - 1].r - 0.5 && p.t < parts[i - 1].b && parts[i - 1].t < p.b) fail(`${p.n} over ${parts[i - 1].n}`);
        if (p.cut) fail(`${p.n} holds more than its room`);
      });
      if (look.stub) fail("the place's name is a stub");
      if (look.chip?.cut && !cut) fail(`the model's name is cut: ${J(look.chip)}`);
      manifest.shots.push({ name, look });
      console.log(`shot ${name}${look.chip ? ` chip ${J(look.chip)}` : ""}`);
    };
    const state = async (name, run) => {
      if ((f.states && !f.states.includes(name)) || (wantedStates && !wantedStates.includes(name))) return;
      try {
        await run();
      } catch (e) {
        manifest.fails.push({ name: `${f.name}-${theme}-${name}`, why: String(e?.message ?? e).slice(0, 600) });
        console.log(`FAIL ${f.name}-${theme}-${name}: ${String(e?.message ?? e).slice(0, 300)}`);
        await app.shot(join(out, `${f.name}-${theme}-${name}-FAILED.png`)).catch(() => {});
      }
      await app.run(`(document.querySelector('.cmp #msg') && (() => { const t = ${M}; t.value = ''; t.dispatchEvent(new InputEvent('input', { bubbles: true })); t.blur(); })(), __pill.briefs.set(null), true)`).catch(() => {});
      if (!f.finger) await away();
    };
    const opened = async (shut) => {
      await app.until(`document.querySelector('.comp-full')?.getAttribute('aria-pressed') === 'false'`, 8_000);
      if (shut) await shot(shut);
      await app.run(`(document.querySelector('.comp-full').click(), true)`);
      await app.until(`document.querySelector('form.comp').classList.contains('comp-tall')`, 5_000);
    };

    await state("rest", async () => {
      await go(project, { kind: "thread", id: talked });
      await app.run(`(document.activeElement?.blur?.(), true)`);
      if (f.phone) await app.until(`!!document.querySelector('form.comp.comp-rest')`, 5_000);
      await shot("rest");
    });
    await state("active", async () => {
      await go(project, { kind: "thread", id: talked });
      if (f.finger) await tap(".cmp #msg");
      await words(DRAFT);
      await shot("active");
    });
    await state("home", async () => {
      const id = await created({ project: null, title: "Supplier quotes", model: "Sonnet 5.5", effort: "High" });
      await go(null, { kind: "thread", id });
      if (f.finger) await tap(".cmp #msg");
      await words(DRAFT);
      await shot("home-active");
    });
    await state("running", async () => {
      await running({ project: null, title: "Two quotes, no model picked" });
      await shot("running-empty", { cut: false });
      await words(DRAFT);
      await app.until(`(${ENDS}).join() === 'Stop,Queue,Steer'`, 8_000);
      await shot("running-no-model");
    });
    await state("running-model", async () => {
      await running({ project: null, title: "Two quotes", model: "Sonnet 5.5", effort: "High" });
      await words(DRAFT);
      await app.until(`(${ENDS}).join() === 'Stop,Queue,Steer'`, 8_000);
      await shot("running-model");
    });
    await state("queue", async () => {
      await running({ project, title: "Supplier shortlist" });
      await app.run(`(${M}.focus(), true)`);
      await key("ArrowUp", 38);
      await app.until(`!!document.querySelector('.comp-hst')`, 5_000);
      await shot("past-running");
      await key("Escape", 27);
      await app.until(`!document.querySelector('.comp-hst') && ${M}.value === ''`, 5_000);
      for (const text of QUEUED) {
        await words(text);
        if (!(await press("Queue"))) throw new Error("no Queue");
        await app.until(`${M}.value === ''`, 5_000);
      }
      await app.until(`document.querySelector('.qs .qn')?.textContent.trim() === '3'`, 8_000);
      await app.run(`(document.activeElement?.blur?.(), true)`);
      await shot("queue-folded");
      await app.run(`(document.querySelector('.qs .qh').click(), true)`);
      await app.until(`document.querySelectorAll('.qs .qr').length === 3`, 5_000);
      if (f.finger) {
        await shot("queue-open");
        await tap(".qs .qr:nth-child(2) .qm");
        await app.until(`[...document.querySelectorAll('.qmenu [role=menuitem]')].some((i) => i.textContent.trim() === 'Send now')`, 5_000);
        await shot("queue-send-now");
        await key("Escape", 27);
        await app.until(`!document.querySelector('.qmenu [role=menuitem]')`, 5_000).catch(() => {});
        await tap(".qs .qr:nth-child(2) .qm");
        await app.until(`!!document.querySelector('.qmenu [role=menuitem]')`, 5_000);
        await app.run(`([...document.querySelectorAll('.qmenu [role=menuitem]')].find((i) => i.textContent.trim() === 'Edit in the composer').click(), true)`);
      } else {
        await mouse(".qs .qr:nth-child(2) .qt");
        await app.until(`[...document.querySelectorAll('.qs .qr:nth-child(2) .qw')].some((b) => b.getClientRects().length && getComputedStyle(b).opacity === '1')`, 5_000);
        await shot("queue-send-now");
        await away();
        // By the keyboard: the same three, on the row that holds the focus.
        await app.run(`(document.querySelector('.qs .qr:nth-child(1) .qg').focus(), true)`);
        await key("Tab", 9);
        await shot("queue-focus");
        await app.run(`(document.querySelector('.qs .qr:nth-child(2) [aria-label="Edit in the composer"]').click(), true)`);
      }
      await app.until(`!!document.querySelector('.cmp-ed')`, 5_000);
      await shot("queue-edit");
      await press("Cancel");
    });
    await state("cite", async () => {
      await go(project, { kind: "thread", id: talked });
      if (f.finger) await tap(".cmp #msg");
      await typed("Same cause as ", "@");
      await app.until(`!!${LIST} && [...${LIST}.querySelectorAll('.mng-lbl')].some((l) => l.textContent === 'Tasks')`, 15_000);
      // Each role's Pill Pal is drawn in turn, slowly with no GPU: every one in view waited for.
      await app.until(`[...${LIST}.querySelectorAll('.mnm > .mnv')].filter((e) => { const r = e.getBoundingClientRect(), l = ${LIST}.getBoundingClientRect(); return r.height && r.top < l.bottom && r.bottom > l.top; }).every((e) => e.dataset.pal === '3d')`, 60_000);
      await shot("cite-list");
      // A word the demo's threads, outcomes and tasks all hold: each kind in view under its own name.
      await app.send("Input.insertText", { text: "si" });
      await app.until(`['Threads', 'Outcomes', 'Tasks'].every((k) => [...(${LIST}?.querySelectorAll('.mng') ?? [])].some((g) => g.querySelector('.mng-lbl')?.textContent === k && [...g.querySelectorAll('.mni-ref')].some((e) => e.getClientRects().length)))`, 15_000);
      await sleep(300);
      await shot("cite-match");
      await typed("Same cause as ", "@");
      await app.until(`!!${LIST} && [...${LIST}.querySelectorAll('.mng-lbl')].some((l) => l.textContent === 'Tasks')`, 15_000);
      const first = await app.run(`(() => { const o = [...${LIST}.querySelectorAll('.mni:not(.mni-ref)')].find((x) => x.getClientRects().length); const n = o.querySelector('.pkn').textContent; o.click(); return n; })()`);
      await app.until(`${M}.value.includes(${J(`@${first}`)})`, 5_000);
      await app.send("Input.insertText", { text: "check " });
      for (const kind of ["Threads", "Outcomes", "Tasks"]) {
        await app.send("Input.insertText", { text: "@" });
        await app.until(`!!${LIST} && [...${LIST}.querySelectorAll('.mng-lbl')].some((l) => l.textContent === ${J(kind)})`, 15_000);
        await app.run(`([...${LIST}.querySelectorAll('.mng')].find((g) => g.querySelector('.mng-lbl')?.textContent === ${J(kind)}).querySelector('.mni-ref:not(.mni-more)').click(), true)`);
        await app.until(`!${LIST}`, 5_000);
        await sleep(200);
        await app.send("Input.insertText", { text: kind === "Tasks" ? " first" : " and " });
      }
      await shot("cite-words");
    });
    await state("past", async () => {
      await go(project, { kind: "thread", id: talked });
      await app.run(`(${M}.focus(), true)`);
      await key("ArrowUp", 38);
      await app.until(`!!document.querySelector('.comp-hst')`, 5_000);
      await shot("past-message");
      await key("Escape", 27);
    });
    await state("expanded-thread", async () => {
      await go(project, { kind: "thread", id: talked });
      if (f.finger) await tap(".cmp #msg");
      await words(LONG);
      await opened(f.name === "short" ? null : "long-draft");
      await shot("expanded-thread");
      await press("Expanded");
    });
    await state("expanded-project", async () => {
      // A phone's project page has no composer: a new discussion is where a draft starts there.
      await go(project, { kind: f.phone ? "new" : "none" }, f.phone ? `!!${M}` : `!!document.querySelector('.main.dk > .cmp #msg')`);
      if (!f.phone) await shot("project");
      await words(LONG);
      await opened();
      await shot(f.phone ? "expanded-new" : "expanded-project");
      await press("Expanded");
    });
    const briefed = async () => {
      await go(project, { kind: "new" });
      await app.run(`(__pill.briefs.set(${J(BRIEF(project))}), true)`);
      await app.until(`!!document.querySelector('.th.fresh > .cmp > .brc .brt')`, 5_000);
      await app.run(`(document.querySelector('.brc .brt').click(), true)`);
      await app.until(`document.querySelector('.brc .brt').getAttribute('aria-expanded') === 'true'`, 5_000);
      await sleep(400);
    };
    await state("brief", async () => {
      await briefed();
      await shot("brief");
    });
    await state("expanded-brief", async () => {
      await briefed();
      await words(LONG);
      await opened(f.name === "short" ? null : "brief-long-draft");
      await shot("expanded-brief");
      await press("Expanded");
    });
    await state("drop", async () => {
      await go(project, { kind: "thread", id: talked });
      await words(DRAFT);
      await app.run(`(() => { const d = new DataTransfer(); d.items.add(new File(['x'], 'quote.pdf', { type: 'application/pdf' })); document.querySelector('.cmp .comp-bar').dispatchEvent(new DragEvent('dragover', { dataTransfer: d, bubbles: true, cancelable: true })); return true; })()`);
      await app.until(`document.querySelector('form.comp').classList.contains('drop')`, 3_000);
      await shot("drop");
      await app.run(`(window.dispatchEvent(new Event('dragend')), document.querySelector('.cmp .comp-bar').dispatchEvent(new DragEvent('dragleave', { bubbles: true })), true)`);
    });
    await state("dictation", async () => {
      await go(project, { kind: "thread", id: talked });
      await words("Compare the two quotes and");
      await app.run(`(__pill.dictation.levels("demo"), __pill.dictation.stage("recording", { since: Date.now() - 4200 }), true)`);
      await app.until(`!!document.querySelector('form.comp.comp-rec .vcb canvas')`, 5_000);
      await sleep(900);
      await shot("dictation");
      await app.run(`(() => { const m = document.querySelector('form.comp [data-mic]').dataset.mic; return __pill.dictation.stage(null, { who: m, text: "say which one covers delivery" }); })()`);
      await app.until(`!!document.querySelector('form.comp .vcd-pill')`, 5_000);
      await shot("dictated");
    });
    for (const thread of mine) await app.run(`__pill.the().send("thread.archive", ${J({ thread })}).answer.then(() => true)`).catch(() => {});
    mine = [];
  }
}
await app.close();
writeFileSync(join(out, "manifest.json"), J(manifest, null, 1));
console.log(`${manifest.shots.length} pictures, ${manifest.fails.length} not as they should be`);
for (const x of manifest.fails) console.log(`FAIL ${x.name}: ${x.why}`);
process.exit(manifest.fails.length ? 1 : 0);
