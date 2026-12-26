// Pictures for Track 5 (UI Quality Gate L2, Live-App-Only): passages quoted from a thread go into the composer as quote
// chips, each on its own line where the caret stood, a reply typed under each; then the message as sent, its quotes and
// replies in the order written, a long quote held at three lines until opened. On the real app (demo/run.mjs: a real
// hub, a stand-in node, the built app), in a thread with an agent's words: the first passage quoted through the
// selection's own Cite box (with a comment), the second as one quoted from a deliverable read beside the thread
// (`__pill.drafts.cite`, the draft's list the composer takes it from). Desktop 1440x900 (mouse), tablet 834x1194 and
// phone 390x844 (touch, coarse pointer), Ink (dark) and Paper (light).
//
// States: 1-composer (two quotes, a reply under each), 2-quote-open (a quote pressed: the passage above its comment in
// the note editor, Voice · Remove · Cancel · Save, 44px under a finger), 3-sent (the bubble, the long quote at three lines), 4-sent-open (Show full quote). Each picture's checks
// go to <folder>/notes.txt; a failed one makes the exit code 1.
// Not a test: each picture is written to <folder>, and with --print also to stdout as a JPEG between markers.
// Needs `npm run build` (dist/) and target/release/pill-hub.
// CHROME=… node test/inline-quote-tokens-shots.mjs <folder> [--print] [--only=desktop|tablet|phone] [--mode=ink|paper]

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";

const J = JSON.stringify;
const out = resolve(process.argv[2] ?? "shots/inline-quote-tokens");
const print = process.argv.includes("--print");
const only = process.argv.find((a) => a.startsWith("--only="))?.slice(7);
const modeOnly = process.argv.find((a) => a.startsWith("--mode="))?.slice(7);
const modes = ["ink", "paper"].filter((m) => !modeOnly || m === modeOnly);
mkdirSync(out, { recursive: true });
const notes = [];
let failed = 0;
const wait = (ms = 500) => new Promise((r) => setTimeout(r, ms));

const MSG = `document.querySelector('#msg')`;
const QUOTES = `document.querySelectorAll('#msg .ich[data-type=quote]')`;
const btn = (scope, text) => `[...${scope}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${J(text)})`;
const typeInto = (sel, value) =>
  `(() => { const el = ${sel}; const set = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), 'value').set; set.call(el, ${J(value)}); el.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`;
/** Selects `text` in the thread's messages, as a person's drag would: across the paragraph's text nodes. */
const pick = (text) => `(() => {
  const p = [...document.querySelectorAll('.msgs .ag p')].find((e) => e.textContent.includes(${J(text)}));
  if (!p) return false;
  const start = p.textContent.indexOf(${J(text)});
  const end = start + ${text.length};
  const walk = document.createTreeWalker(p, NodeFilter.SHOW_TEXT);
  const r = document.createRange();
  let at = 0, a = false;
  for (let n; (n = walk.nextNode()); ) {
    const len = n.data.length;
    if (!a && start <= at + len) { r.setStart(n, start - at); a = true; }
    if (a && end <= at + len) { r.setEnd(n, end - at); break; }
    at += len;
  }
  p.scrollIntoView({ block: 'center' });
  getSelection().removeAllRanges();
  getSelection().addRange(r);
  return getSelection().toString().length > 0;
})()`;

/** A picture: the whole screen, scaled down on the wide ones. */
async function shot(app, name) {
  const w = await app.run(`innerWidth`);
  const h = await app.run(`innerHeight`);
  const g = await app.send("Page.captureScreenshot", { format: "jpeg", quality: 80, clip: { x: 0, y: 0, width: w, height: h, scale: w > 600 ? 0.75 : 1 } });
  const buf = Buffer.from(g.data, "base64");
  writeFileSync(join(out, `${name}.jpg`), buf);
  if (print) console.log(`=== SHOT ${name}.jpg ${buf.length}\n${g.data}\n=== END ${name}.jpg`);
}
const check = (tag, what, got, ok) => {
  if (!ok) failed++;
  notes.push(`${ok ? "ok  " : "FAIL"} ${tag} ${what}: ${J(got)}`);
};

/** The composer as drawn: each quote chip on a line of its own (nothing else on its line), inside the field and screen. */
const COMPOSER = `(() => {
  const field = ${MSG};
  const vw = document.documentElement.clientWidth;
  const f = field.getBoundingClientRect();
  const chips = [...field.querySelectorAll('.ich[data-type=quote]')];
  const lines = (el) => { const r = el.getBoundingClientRect(); return [r.top, r.bottom]; };
  // Every other drawn piece of the field (words, chips) that shares a chip's line.
  const range = document.createRange();
  const shared = chips.map((c) => {
    const [top, bottom] = lines(c);
    const n = [];
    const walk = document.createTreeWalker(field, NodeFilter.SHOW_TEXT);
    for (let t; (t = walk.nextNode()); ) {
      if (c.contains(t) || t.parentElement?.closest('[data-token-id], [contenteditable=false], token-input-host') || !t.data.replace(/[\\u200B\\uFEFF\\n]/g, '').trim()) continue;
      range.selectNodeContents(t);
      for (const r of range.getClientRects()) if (r.width > 1 && (r.top + r.bottom) / 2 > top && (r.top + r.bottom) / 2 < bottom) n.push(JSON.stringify(t.data.slice(0, 24)) + '@' + Math.round(r.left) + ',' + Math.round(r.top) + '-' + Math.round(r.bottom) + ' chip ' + Math.round(top) + '-' + Math.round(bottom));
    }
    return n;
  });
  const status = [...document.querySelectorAll('.comp .dot, .comp [class*=dot]')].filter((d) => d.getClientRects().length).length;
  return {
    chips: chips.length,
    shared,
    inside: chips.every((c) => { const r = c.getBoundingClientRect(); return r.left >= f.left - 0.5 && r.right <= f.right + 0.5; }),
    top: chips[0] ? Math.round(chips[0].getBoundingClientRect().top - f.top) : null,
    scroll: [field.scrollTop, field.scrollHeight, field.clientHeight],
    rects: chips.map((c) => { const r = c.getBoundingClientRect(); return [Math.round(r.left), Math.round(r.right), Math.round(f.left), Math.round(f.right)]; }),
    onScreen: f.left >= -0.5 && f.right <= vw + 0.5,
    sideways: document.scrollingElement.scrollWidth > vw + 1,
    strip: document.querySelectorAll('.cts').length,
    radius: chips.map((c) => getComputedStyle(c).borderTopLeftRadius),
    value: field.value,
    status,
  };
})()`;

/** The last bubble of the member's: its parts in order (q: a quote, t: words), the long quote's lines, the toggle. */
const BUBBLE = `(() => {
  const me = [...document.querySelectorAll('.th .me')].reverse().find((m) => m.querySelectorAll('.cte').length >= 2);
  if (!me) return { found: false };
  me.scrollIntoView({ block: 'center' });
  const vw = document.documentElement.clientWidth;
  const order = [...me.querySelectorAll('.cte, p.utx')].filter((e) => !e.closest('.cte') || e.classList.contains('cte')).map((e) => e.classList.contains('cte') ? 'q' : 't');
  const ps = [...me.querySelectorAll('.cte blockquote p')];
  const long = ps.reduce((a, p) => (p.scrollHeight > (a?.scrollHeight ?? 0) ? p : a), null);
  const lh = long ? parseFloat(getComputedStyle(long).lineHeight) || 20 : 0;
  const r = me.getBoundingClientRect();
  return {
    found: true,
    order: order.join(''),
    lines: long ? Math.round(long.clientHeight / lh) : 0,
    clamped: !!long?.hasAttribute('data-clamp'),
    toggle: me.querySelector('.cte-more')?.textContent.trim() ?? null,
    comment: me.querySelector('.cte figcaption')?.textContent ?? null,
    raw: /> "|Comment:/.test(me.textContent),
    inside: r.left >= -0.5 && r.right <= vw + 0.5,
    sideways: document.scrollingElement.scrollWidth > vw + 1,
  };
})()`;

for (const [device, width, height] of [
  ["desktop", 1440, 900],
  ["tablet", 834, 1194],
  ["phone", 390, 844],
].filter(([d]) => !only || d === only)) {
  const touch = device !== "desktop";
  const app = await openApp({ width, height, hover: !touch, scale: 1 });
  try {
    const project = app.world.projects[0];
    const thread = app.world.threads[0];
    await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: device === "phone" });
    if (touch) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    for (const mode of modes) {
      const tag = `${device}-${width}x${height}${touch ? "-coarse" : ""}-${mode === "ink" ? "dark" : "light"}`;
      try {
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === '${mode}' && __pill.the().status.caughtUp`, 30_000);
        if (touch) await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "any-hover", value: "none" }, { name: "pointer", value: "coarse" }] });
        await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } })`);
        await app.until(`!!${MSG} && [...document.querySelectorAll('.msgs .ag p')].some((p) => p.textContent.length > 40)`, 30_000);
        // The agent's words written out in full (a reply still streaming in is not yet what a person would select).
        let was = "";
        for (let i = 0; i < 40; i++) {
          const now = await app.run(`[...document.querySelectorAll('.msgs .ag p')].map((p) => p.textContent).join('|')`);
          if (now && now === was) break;
          was = now;
          await wait(750);
        }
        await app.run(`(() => { const t = ${MSG}; t.value = ''; t.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`);
        // Two of the agent's passages: a short one, and the longest it said (several of its paragraphs, as a drag
        // across them would take), long enough to be held at three lines in the bubble.
        const said = await app.run(`[...document.querySelectorAll('.msgs .ag p')].map((p) => p.textContent.trim()).filter((t) => t.length > 40)`);
        const first = said[0].slice(0, Math.min(said[0].length, 64)).trim();
        let second = [...said].sort((a, b) => b.length - a.length).join(" ");
        while (second.length < 420) second += ` ${second}`;
        second = second.slice(0, 520);

        // 1. Quoted through the selection's Cite box, with a comment; the reply typed under it; the second quoted from
        // the draft's list (as a deliverable read beside the thread quotes), the reply under it.
        if (!(await app.run(pick(first)))) throw new Error("no passage to select");
        await app.until(`!!${btn("document.querySelector('.slm')", "Cite")}`, 5_000);
        await app.run(`${btn("document.querySelector('.slm')", "Cite")}.click()`);
        await app.until(`!!document.querySelector('.slm .slc textarea')`);
        await app.run(typeInto(`document.querySelector('.slm .slc textarea')`, "Still true after the retry change?"));
        await app.run(`document.querySelector('.slm .slc form, .slm form').requestSubmit()`);
        await app.until(`${QUOTES}.length === 1`, 10_000);
        await app.run(`${MSG}.__api.insertText("Yes for the hub, but the node still retries on its own. Can you check the backoff there?")`);
        await app.run(`__pill.drafts.cite(${J(thread)}, ${J(second)})`);
        await app.until(`${QUOTES}.length === 2`, 10_000);
        await app.run(`${MSG}.__api.insertText("This part reads long. Keep it, but move the numbers into a table.")`);
        await app.run(`document.activeElement?.blur(); getSelection().removeAllRanges(); ${MSG}.closest('.comp, form')?.scrollIntoView({ block: 'end' }); ${MSG}.scrollTop = ${MSG}.scrollHeight; true`);
        await wait(700);
        await shot(app, `${tag}-1-composer`);
        const c = await app.run(COMPOSER);
        check(tag, "composer", c, c.chips === 2 && c.shared.every((n) => n.length === 0) && c.inside && c.onScreen && !c.sideways && c.strip === 0 && c.radius.every((r) => parseFloat(r) >= 12) && /^> ".+"\nComment: Still true after the retry change\?\n\nYes for the hub[^]*\n\n> ".+"\n\nThis part reads long[^]*$/.test(c.value));

        // 2. A quote pressed: the whole passage, its comment, Remove.
        await app.run(`${QUOTES}[0].click()`);
        await app.until(`!!document.querySelector('.icq-pop .nec textarea')`, 5_000);
        await wait(400);
        await shot(app, `${tag}-2-quote-open`);
        // The note editor in it: the passage, the comment, Voice · Remove … Cancel · Save; flat (no hairline); under a
        // finger every control 44px and the field its own 15px, and nothing focused (no keyboard raised by a tap on a quote).
        const pop = await app.run(`(() => {
          const p = document.querySelector('.icq-pop');
          const r = p.getBoundingClientRect();
          const vw = document.documentElement.clientWidth;
          const cs = getComputedStyle(p);
          const t = p.querySelector('.nec textarea');
          const small = [...p.querySelectorAll('button, textarea')].filter((b) => b.getClientRects().length && getComputedStyle(b).visibility !== 'hidden').map((b) => { const q = b.getBoundingClientRect(); return { c: (b.getAttribute('aria-label') || b.textContent.trim() || b.className).toString().slice(0, 30), w: Math.round(q.width), h: Math.round(q.height) }; }).filter((q) => q.w < 43.5 || q.h < 43.5);
          return { comment: t.value, buttons: ['Remove', 'Cancel', 'Save'].filter((w) => [...p.querySelectorAll('button')].some((b) => b.textContent.trim() === w)), mic: !!p.querySelector('.vb button'), quote: p.querySelector('.nec .ctq')?.textContent.slice(0, 20) ?? '', border: cs.borderTopWidth, radius: cs.borderTopLeftRadius, font: getComputedStyle(t).fontSize, focused: document.activeElement === t, small, inside: r.left >= 7.5 && r.right <= vw - 7.5 && r.top >= 0 };
        })()`);
        const coarse = device !== "desktop";
        check(tag, "quote opened", pop, pop.comment === "Still true after the retry change?" && pop.buttons.length === 3 && pop.mic && pop.quote.length > 0 && pop.border === "0px" && pop.radius === "16px" && pop.inside && (coarse ? pop.small.length === 0 && pop.font === "15px" && !pop.focused : pop.focused));
        await app.run(`document.querySelector('.icq-pop .nec textarea').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))`);
        await app.until(`!document.querySelector('.icq-pop')`, 5_000);

        // 3. Sent: the bubble, quotes and replies in the order written. A thread waiting on an ask takes it once that is
        // answered.
        const bubbles = `[...document.querySelectorAll('.th .me')].filter((m) => m.querySelectorAll('.cte').length >= 2).length`;
        const before = await app.run(bubbles);
        await app.run(`document.querySelector('.cmp button[aria-label=Send], .comp button[aria-label=Send]').click()`);
        await app.until(`${QUOTES}.length === 0`, 10_000);
        await app.until(
          `(() => { const a = [...document.querySelectorAll('.msgs .ask button')].find((b) => b.textContent.trim() === 'Approve'); if (a) a.click(); return ${bubbles} > ${before}; })()`,
          45_000,
        );
        await wait(1_200);
        const b = await app.run(BUBBLE);
        await wait(300);
        await shot(app, `${tag}-3-sent`);
        check(tag, "sent bubble", b, b.found && b.order === "qtqt" && b.clamped && b.lines <= 3 && b.toggle === "Show full quote" && b.comment === "Still true after the retry change?" && !b.raw && b.inside && !b.sideways);

        // 4. The long quote opened.
        await app.run(`[...document.querySelectorAll('.th .me .cte-more')].at(-1).click()`);
        await wait(500);
        const o = await app.run(BUBBLE);
        await shot(app, `${tag}-4-sent-open`);
        check(tag, "sent quote opened", o, o.found && !o.clamped && o.lines > 3 && o.toggle === "Show less" && o.inside && !o.sideways);
      } catch (e) {
        failed++;
        notes.push(`FAIL ${tag} threw: ${e?.message ?? e}`);
        await shot(app, `${tag}-error`).catch(() => {});
      }
    }
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, "notes.txt"), `${notes.join("\n")}\n`);
console.log(notes.join("\n"));
console.log(`shots: ${failed ? `${failed} FAIL` : "all ok"} -> ${out}`);
process.exit(failed ? 1 : 0);
