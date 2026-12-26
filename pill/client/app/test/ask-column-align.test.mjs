// An ask's own screen reads down one line: the question and what it is answered with (a pre-flight's card, its options)
// start where the Why above them does (itm_01MAFS30W4DS78B92S51W8T4CG: 634.5 against 638.5 at 1440), and end where the
// ask's column does (the Why's words stop at a reading measure). A question read in words and options stands on a
// surface of its own (`.akq-card`): the surface is what is measured. A question
// is `.akv-pt.akq`, two classes from two sheets of one weight (asks/ask-view.css, design/asks-focus.css), so what both
// say goes to the sheet the build puts last, and a new lazy screen is enough to swap them. So two things are held here:
// where the column stands, in every frame an ask is read in; and that the two sheets, put on in either order, draw the
// ask the same. And in its head, off the phone, the title stands on the middle of the controls beside it, a mouse's 32px
// or a finger's 44; and under it who asked, on the middle of what comes before it: a closed ask's badge, a category word,
// a request's project. PILL_SHOTS=<folder> keeps a picture of each.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const live = !!process.env.CHROME && existsSync(HUB);
const SHOTS = process.env.PILL_SHOTS || "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const J = JSON.stringify;
const cmd = (hub, name, args, as) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), ...(as ? ["--as-thread-id", as] : []), "--data", hub]).toString());
const madeId = (out, kind) => J(out).match(new RegExp(`${kind}_[0-9A-HJKMNP-TV-Z]{26}`))?.[0];
const VIEW = (id) => `document.querySelector(${J(`.main.akv[data-ask="${id}"]`)})`;
const ROW = (id) => `document.querySelector(${J(`.main.akn li[data-ask-id="${id}"] > .ar`)})`;

/** The two sheets as written, for the order check. */
const SHEETS = ["../src/asks/ask-view.css", "../src/design/asks-focus.css"].map((f) => readFileSync(resolve(here, f), "utf8"));

/** Where the Why, the ask's column, each question (its surface, else its body) and a card in it stand: `[left, right]`, CSS px. */
const COLUMN = (id) => `(() => {
  const v = ${VIEW(id)}, x = (e) => { const r = e.getBoundingClientRect(); return [r.left, r.right]; };
  const why = [...v.querySelectorAll('.akl-r')].find((r) => /why/i.test(r.querySelector('dt')?.textContent ?? ''))?.querySelector('dd');
  return { list: !!document.querySelector('.main.akn'), why: why ? x(why) : null, column: x(v.querySelector('.akl')), bodies: [...v.querySelectorAll('.akq')].map((q) => x(q.matches('.akq-card') ? q : q.querySelector(':scope > .akq-b'))), cards: [...v.querySelectorAll('.akq .nip-pf')].map(x) };
})()`;

/**
 * The head's two rows, off the phone (there the title's row is the page's bar): each row's own middle (`on`: the title's,
 * and who asked, the project's name `.akp-n`, never its tile's letter) and the middles of all that shares it, CSS px. Null
 * on the phone. `before` puts the two things only other asks have before who asked into its row while it is read: a
 * category word (an ask Pill raises itself) and a project's name (an integration's access request, whose head is this same
 * row).
 */
const HEAD = (id, before = false) => `(() => {
  const v = ${VIEW(id)}, t = v.querySelector('.akv-h > .akv-tr'), m = v.querySelector('.akv-h > .akv-m'), from = m?.querySelector(':scope > .akv-from');
  if (!t) return null;
  const mid = (e) => { const r = e.getBoundingClientRect(); return r.top + r.height / 2; };
  const put = [];
  if (${before}) {
    const word = document.createElement('span');
    word.className = 'ntc';
    word.textContent = 'Routine';
    put.push(word, from.querySelector('.akp').cloneNode(true));
    for (const e of put) m.insertBefore(e, from);
  }
  const row = (on, all) => ({ on: mid(on), at: Object.fromEntries(all.filter(([, e]) => e).map(([what, e]) => [what, mid(e)])) });
  const got = {
    title: row(t.querySelector('h1'), [['Open thread', t.querySelector('.akv-acts > .ask-src')], ['Copy ID', t.querySelector('.akv-acts > .cpi')]]),
    'who asked': row(from.querySelector('.akp-n'), [['the badge', m.querySelector(':scope > .akv-st')], ['the category word', m.querySelector(':scope > .ntc')], ["a request's project", m.querySelector(':scope > .akp > .akp-n')]]),
  };
  put.forEach((e) => e.remove());
  return got;
})()`;

/** What differs in any computed style on the ask between the two sheets put on last in one order and in the other. */
const ORDER = (id) => `(() => {
  const v = ${VIEW(id)}, all = [v, ...v.querySelectorAll('*')];
  const still = document.createElement('style');
  still.textContent = '*,*::before,*::after{transition:none!important;animation:none!important}';
  document.head.append(still);
  const read = (sheets) => {
    const on = sheets.map((css) => { const s = document.createElement('style'); s.textContent = css; document.head.append(s); return s; });
    const got = all.map((e) => { const c = getComputedStyle(e), o = {}; for (const p of c) if (!p.startsWith('--')) o[p] = c.getPropertyValue(p); return o; });
    on.forEach((s) => s.remove());
    return got;
  };
  const [a, b] = ${J(SHEETS)}, ab = read([a, b]), ba = read([b, a]);
  still.remove();
  return all.flatMap((e, i) => Object.keys(ab[i]).filter((p) => ab[i][p] !== ba[i][p]).map((p) => e.tagName.toLowerCase() + '.' + (e.getAttribute('class') ?? '').trim().replace(/\\s+/g, '.') + ' ' + p + ': ' + ab[i][p] + ' | ' + ba[i][p]));
})()`;

function seed(hub) {
  const project = madeId(cmd(hub, "project.create", { name: "Harbor Labs" }), "prj");
  const thread = madeId(cmd(hub, "thread.create", { project, title: "December close" }), "thr");
  const raise = (title, context, parts) => {
    const id = madeId(cmd(hub, "ask.raise", { title, context, parts }, thread), "ask");
    assert.ok(id, title);
    return id;
  };
  const choice = (id, question) => ({ id, kind: "choice", question, recommended: "a", options: [{ id: "a", label: "The hall", consequence: "Indoors, with a projector." }, { id: "b", label: "The park", consequence: "Free, outdoors." }] });
  const asks = {
    card: raise("Refund the duplicate Northfield charge", "The card was charged twice for the same invoice, and Northfield asked for the second charge back this morning.", [
      {
        id: "p1", kind: "preflight_approval", action: "Refund charge", target: "Northfield Supply, duplicate charge", undo: "A refund cannot be taken back: charge again to reverse it", category: "finance", integration_id: "stripe",
        facts: [{ label: "Customer", value: "Northfield Supply" }, { label: "Reason", value: "Duplicate" }],
        line_items: [{ description: "Annual plan, duplicate", amount: 129_000 }],
        totals: { currency: "USD", total: 129_000 },
        outward_kind: "payment",
      },
    ]),
    choice: raise("Pick the offsite venue", "The offsite is in two weeks and the venue must be booked by Friday, so the team can send invites.", [choice("venue", "Where do we hold it?")]),
    // Taller than every frame, so a desktop's pane scrolls.
    long: raise("Plan the whole offsite", "The offsite is in two weeks and everything below must be settled by Friday, so the team can send invites.", ["Where do we meet?", "Where do we eat?", "Where do we stay?", "Where do we talk?", "Where do we play?", "Where do we rest?", "Where do we end?"].map((q, i) => choice(`q${i}`, q))),
  };
  // Answered, so its head has a badge before who asked and no More after Copy ID. It leaves the Inbox's list.
  const closed = raise("Pick the poster colour", "The posters go to print on Thursday, and the printer needs the colour today.", [choice("colour", "Which colour leads?")]);
  cmd(hub, "ask.answer", { ask: closed, part: "colour", value: { kind: "chosen", options: ["a"] } });
  return { project, thread, asks, closed };
}

// `from`: a thread's own way to its ask fills the page with it (centred, 752px at most); a row of the Inbox's list, from
// 1240px, opens it beside the list (shell/inboxSplit.ts).
const FRAMES = [
  { name: "desktop", width: 1440, height: 900, from: "thread" },
  { name: "desktop-beside-the-list", width: 1440, height: 900, from: "list" },
  { name: "desktop-narrow", width: 1200, height: 900, from: "list" },
  { name: "ipad", width: 834, height: 1194, finger: true, from: "list" },
  { name: "ipad-landscape", width: 1194, height: 834, finger: true, from: "list" },
  { name: "phone", width: 390, height: 844, finger: true, from: "thread" },
];

for (const finger of [false, true]) {
  test(`an ask's questions and cards stand under its Why, whichever sheet comes last: ${finger ? "a finger" : "a mouse"}`, { skip: !live && "needs CHROME and a built pill-hub" }, async (t) => {
    const app = await openApp({ width: 1440, height: 900, hover: !finger, signal: t.signal });
    const wrong = [];
    let read = 0;
    const rowed = new Set();
    try {
      if (finger) {
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
        await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
      }
      const { project, thread, asks, closed } = seed(app.hub);
      const fromThread = async (id) => {
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
        await app.until(`location.hash.includes(${J(thread)}) && !document.querySelector('.main.akn')`, 15_000);
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs", ask: ${J(id)} } })`);
      };
      const settled = () => app.run(`Promise.race([document.fonts.ready.then(() => Promise.all(document.getAnimations().filter((a) => a.effect?.getComputedTiming().endTime !== Infinity).map((a) => a.finished.catch(() => null)))), new Promise((r) => setTimeout(r, 1500))]).then(() => true)`);
      const shot = async (name) => {
        if (SHOTS) writeFileSync(join(SHOTS, `ask-column-${name}.png`), Buffer.from((await app.send("Page.captureScreenshot", { format: "png" })).data, "base64"));
      };
      /** Everything on a row of the head, on that row's own middle; the things `wants` names were there to be read. */
      const headOnOneLine = (at, head, wants) => {
        const all = Object.assign({}, ...Object.values(head).map((r) => r.at));
        for (const w of wants) assert.ok(typeof all[w] === "number", `${at}: ${w} drawn: ${J(head)}`);
        console.log(`${at}: head: ${J(head)}`);
        for (const [row, r] of Object.entries(head)) for (const [what, y] of Object.entries(r.at)) if (Math.abs(y - r.on) > 0.75) wrong.push(`${at}: ${what} on ${y}, ${row} on ${r.on}`);
      };
      for (const f of FRAMES.filter((x) => !!x.finger === finger)) {
        await app.send("Emulation.setDeviceMetricsOverride", { width: f.width, height: f.height, deviceScaleFactor: 2, mobile: f.width <= 600 });
        for (const mode of ["ink", "paper"]) {
          await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
          await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && innerWidth === ${f.width} && !!document.querySelector('.col, .main')`, 30_000);
          for (const [name, id] of Object.entries(asks)) {
            const at = `${f.name} ${mode} ${name}`;
            if (f.from === "list") {
              await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
              await app.until(`!!${ROW(id)}`, 20_000);
              await app.run(`${ROW(id)}.click()`);
            } else await fromThread(id);
            await app.until(`!!${VIEW(id)}?.querySelector('.akq > .akq-b') && !!${VIEW(id)}.querySelector('.akl-r')`, 20_000);
            await settled();
            const c = await app.run(COLUMN(id));
            assert.equal(c.list, f.name === "desktop-beside-the-list", `${at}: beside the list or not, as the frame says`);
            assert.ok(c.why && c.bodies.length && (name !== "card" || c.cards.length === 1), `${at}: drawn: ${J(c)}`);
            console.log(`${at}: why ${c.why.join("..")} question ${c.bodies[0].join("..")}${c.cards.length ? ` card ${c.cards[0].join("..")}` : ""}`);
            for (const [what, xs] of [["a question", c.bodies], ["a card", c.cards]]) for (const x of xs) if (Math.abs(x[0] - c.why[0]) > 0.1 || Math.abs(x[1] - c.column[1]) > 0.1) wrong.push(`${at}: ${what} at ${x.join("..")}, the Why at ${c.why.join("..")} in a column at ${c.column.join("..")}`);
            const head = await app.run(HEAD(id));
            if (head) {
              rowed.add(f.name);
              headOnOneLine(at, head, ["Open thread", "Copy ID"]);
            }
            if (mode === "ink") for (const d of new Set(await app.run(ORDER(id)))) wrong.push(`${at}: by the sheets' order: ${d}`);
            await shot(`${f.name}-${mode}-${name}`);
            read++;
          }
          // The answered ask, off the phone.
          if (rowed.has(f.name)) {
            const at = `${f.name} ${mode} answered`;
            await fromThread(closed);
            await app.until(`!!${VIEW(closed)}?.querySelector('.akv-m > .akv-st') && !!${VIEW(closed)}.querySelector('.akv-acts > .ask-src') && !!${VIEW(closed)}.querySelector('.akv-from .akp-n')`, 20_000);
            await settled();
            headOnOneLine(at, await app.run(HEAD(closed)), ["the badge", "Open thread", "Copy ID"]);
            headOnOneLine(`${at}, with what other asks have`, await app.run(HEAD(closed, true)), ["the badge", "the category word", "a request's project", "Open thread", "Copy ID"]);
            await shot(`${f.name}-${mode}-answered`);
          }
        }
      }
      assert.equal(read, FRAMES.filter((x) => !!x.finger === finger).length * 2 * 3, "every ask read in every frame, Dark and Light");
      assert.deepEqual([...rowed], finger ? ["ipad", "ipad-landscape"] : ["desktop", "desktop-beside-the-list", "desktop-narrow"], "the head read in every frame but the phone's");
      assert.deepEqual(wrong, []);
    } finally {
      await app.close();
    }
  });
}
