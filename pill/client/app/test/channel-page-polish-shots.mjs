// Pictures, and the measured check, of a channel's own page (itm_01MB28175DGF3VM94M1C54R7CB), on a real hub running the
// built-in Sendblue plugin: at a computer's 1440x900 with a mouse, a tablet's 834x1194 and a phone's 390x844 with a
// finger, in Ink (dark) and Paper (light). On each:
//   - the channel's name is seen once, and its page still has its heading;
//   - the chevron and the arrow of a link on (Plugin, Provider) end where the rows do, its fill and ring unclipped, and so do
//     the chevrons of Access's rows;
//   - New senders says its whole choice;
//   - a plugin's page, Shared links, Attach a plugin and Create a plugin say their names once too, in the bar where the page
//     stands on its own, with no line between it and what follows;
//   - Shared links' list starts where "Public pill.link shares" does, and its Revoke ends where that row's switch does;
//   - a name short enough stands on one row with the model and Pre-approve; a long one is never under half the bar.
// What it reads is in notes.json, and anything wrong fails it. `--record` reads and never fails: the page before.
// `--dist <folder>`: that build, not dist/.
//
// Needs target/release's pill-hub and pill-sendblue, the client examples the demo runs, and the built app.
//
//   CHROME=… node test/channel-page-polish-shots.mjs <folder> [--record] [--dist <folder>]

import { mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { cards } from "./cards-fixture.mjs";
import { cmd } from "./deliverables-seed.mjs";

const J = JSON.stringify;
const args = process.argv.slice(2);
const at = args.indexOf("--dist");
const dist = at < 0 ? "" : resolve(args.splice(at, 2)[1]);
const RECORD = args.includes("--record");
const out = resolve(args.find((a) => !a.startsWith("--")) ?? "channel-page-polish-shots");
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
const MODES = [
  { name: "dark", mode: "ink" },
  { name: "light", mode: "paper" },
];
const CHANNELS = [
  { key: "usual", name: "iMessage (night desk)" },
  { key: "short", name: "Front desk", oneRow: true },
  { key: "long", name: "Customer support for the Lisbon and Porto offices, nights and weekends" },
];
/** The stand-in cards Shared links lists: public, of no project, still open. */
const OPEN = cards().filter(({ card }) => card.visibility === "public_link" && !card.project && card.status === "active").length;
const notes = [];
const screens = [];

const PAGE = `(() => {
  const q = (s, e = document) => e.querySelector(s);
  const box = (e) => e.getBoundingClientRect();
  const r1 = (n) => Math.round(n * 10) / 10;
  const rtl = getComputedStyle(q('.asx')).direction === 'rtl';
  const bar = q('.asx .amh'), title = q('.amt', bar), words = title.firstElementChild ?? title, h2 = q('.asx .adp .adh h2');
  // Where an icon's own line ends, its round cap included, not its box.
  const ink = (svg) => {
    const u = q('use', svg), b = u.getBBox(), m = u.getScreenCTM(), cap = (parseFloat(getComputedStyle(u).strokeWidth) / 2) * (box(svg).width / 24);
    const xs = [b.x, b.x + b.width].map((x) => m.a * x + m.c * b.y + m.e);
    return rtl ? Math.min(...xs) - cap : Math.max(...xs) + cap;
  };
  // What would cut a box drawn there: the screen, or a parent that scrolls or hides.
  const clipped = (b, el) => {
    for (let p = el.parentElement; p; p = p.parentElement) {
      if (getComputedStyle(p).overflowX === 'visible') continue;
      const c = box(p);
      if (b.left < c.left - 0.5 || b.right > c.right + 0.5) return p.className || p.tagName;
    }
    return b.left < 0 || b.right > innerWidth ? 'screen' : '';
  };
  const links = [...document.querySelectorAll('.asx .adp .lnr .lnlink')].map((a) => {
    const row = box(a.closest('.lnr')), b = box(a), i = ink(q('svg', a));
    return { says: a.textContent.trim().slice(0, 40), short: r1(rtl ? i - row.left : row.right - i), clipped: clipped({ left: b.left - 4, right: b.right + 4 }, a) };
  });
  const ends = [...document.querySelectorAll('.asx .adp .lnr .lnv>:is(.u-switch,.sel,.lnv-t)')]
    // A control too wide for its line stands under its name, from the start edge.
    .filter((e) => box(e).top < box(q('.lnk', e.closest('.lnr'))).bottom).map((e) => r1(rtl ? box(e).left - box(e.closest('.lnr')).left : box(e.closest('.lnr')).right - box(e).right));
  const access = [...document.querySelectorAll('.asx .adp .lnacc .u-row-e>.u-ic')].map((e) => { const row = box(e.closest('.u-row')), i = ink(e); return r1(rtl ? i - row.left : row.right - i); });
  const sel = [...document.querySelectorAll('.asx .adp .lnr')].find((r) => q('.lnk', r)?.textContent.trim() === 'New senders');
  const v = sel && q('.sel-v', sel), own = sel && q('select', sel);
  // Under a mouse the select draws its own words, with no part of the page round them: theirs against its room, both read
  // as Select.tsx's clipped() does (laid out in its own type: a canvas leaves out the letter spacing, and reads them cut).
  const native = () => {
    const s = getComputedStyle(own), m = document.createElement('span'), says = own.selectedOptions[0].textContent.trim();
    m.style.cssText = 'position:absolute;visibility:hidden;white-space:pre;inset-inline-start:0;top:0';
    for (const k of ['fontStyle', 'fontWeight', 'fontSize', 'fontFamily', 'fontStretch', 'fontFeatureSettings', 'fontKerning', 'letterSpacing', 'wordSpacing', 'textTransform']) m.style[k] = s[k];
    m.textContent = says;
    own.parentElement.append(m);
    const width = box(m).width;
    m.remove();
    const room = box(own).width - ['borderInlineStartWidth', 'borderInlineEndWidth', 'paddingInlineStart', 'paddingInlineEnd'].reduce((n, k) => n + (parseFloat(s[k]) || 0), 0);
    return { says, cut: width > room + 0.5, width: r1(width), room: r1(room) };
  };
  const seen = (e) => !!e && box(e).width > 2 && box(e).height > 2;
  return {
    title: title.textContent.trim(), titleCut: words.scrollWidth > words.clientWidth, titleShare: r1(box(title).width / box(bar).width), bar: Math.round(box(bar).height),
    oneRow: [...bar.children].filter((e) => box(e).width > 0).every((e) => { const b = box(e), t = box(title); return b.top < t.bottom && b.bottom > t.top; }),
    heading: h2?.textContent.trim() ?? null, headingSeen: seen(h2), head: Math.round(box(q('.asx .adp .adh')).height),
    links, access, ends, senders: v && !box(v).width && own ? native() : v && { says: v.textContent.trim(), cut: v.scrollWidth > v.clientWidth, width: r1(box(v).width) },
    wide: document.documentElement.scrollWidth > innerWidth || q('.asx .adp').scrollWidth > q('.asx .adp').clientWidth,
  };
})()`;

const EDGES = `(() => {
  const words = (e) => { const r = document.createRange(); r.selectNodeContents(e); return r.getBoundingClientRect(); };
  const r1 = (n) => Math.round(n * 10) / 10, page = document.querySelector('.asx .adp'), all = (s) => [...page.querySelectorAll(s)];
  const over = page.querySelector('.u-switch').closest('.lnr'), name = document.createTreeWalker(over.querySelector('.lnk'), NodeFilter.SHOW_TEXT).nextNode();
  const from = words(name).left, to = over.querySelector('.u-switch').getBoundingClientRect().right;
  return {
    rows: all('.shl-r').length, from: r1(from), to: r1(to),
    starts: all('.shl-h h4, .shl-empty, .shl-t').map((e) => r1(words(e).left - from)),
    ends: all('.shl-r .iac-card-b.bad span').map((e) => r1(words(e).right - to)),
    wide: page.scrollWidth > page.clientWidth,
  };
})()`;

const app = await openApp({ width: 1440, height: 900, hover: true, plugins: true, ...(dist ? { dist } : {}) });
try {
  CHANNELS.forEach((c, n) => cmd(app.hub, "channel.add", { name: c.name, plugin: "dev.pill.sendblue", settings: { base_url: "http://127.0.0.1:9" }, secrets: [{ name: "api_key_id", value: `demo-key-id-${n}` }, { name: "api_secret", value: `demo-secret-key-${n}` }], assistant: false }));
  const size = async (d) => {
    await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: d.finger ? 2 : 0, mobile: d.finger });
    await app.send("Emulation.setTouchEmulationEnabled", d.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  };
  const settle = async () => {
    await app.run(`document.fonts.ready.then(() => new Promise((r) => requestAnimationFrame(() => r(true))))`);
    await wait(600);
  };
  const shot = (name) => app.shot(join(out, `${name}.png`));
  const LINK = (n) => `document.querySelectorAll('.asx .adp .lnr .lnlink')[${n}]`;
  for (const d of DEVICES) {
    await size(d);
    for (const m of MODES) {
      const where = `${d.name}-${m.name}`;
      const wrong = (what) => notes.push(`${where}, ${what}`);
      // A page with no state in its head says its name once: in the bar where it stands on its own, else in its heading.
      const named = async (what, name) => {
        const got = await app.run(`(() => { const h = document.querySelector('.asx .adp .adh.lnh h2'); return { bar: document.querySelector('.asx .amh .amt').textContent.trim(), heading: h.textContent.trim(), seen: h.getBoundingClientRect().width > 2, line: parseFloat(getComputedStyle(h.closest('.adh').nextElementSibling).borderTopWidth) }; })()`);
        console.log(`NAMED ${where} ${what} ${J(got)}`);
        const own = d.name !== "desktop";
        if (got.heading !== name || got.seen === own || got.bar !== (own ? name : "Assistant")) wrong(`${what}: its name (${J(got)})`);
        if (own && got.line) wrong(`${what}: a line right under the bar`);
      };
      // Shared links' own edges: its words against the switch's row over them, each read where it is drawn, not its box.
      const edges = async (what, rows) => {
        const got = await app.run(EDGES);
        console.log(`EDGES ${where} ${what} ${J(got)}`);
        if (got.rows !== rows) wrong(`${what}: ${got.rows} rows, not ${rows}`);
        if (got.starts.length !== 1 + (rows || 1) || got.starts.some((n) => Math.abs(n) > 0.5)) wrong(`${what}: starts ${J(got.starts)}px from "Public pill.link shares"`);
        if (got.ends.length !== rows || got.ends.some((n) => Math.abs(n) > 0.5)) wrong(`${what}: Revoke ends ${J(got.ends)}px from the switch`);
        if (got.wide) wrong(`${what}: wider than its pane`);
      };
      try {
        await app.send("Page.navigate", { url: "about:blank" });
        await wait(200);
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${m.mode === "paper" ? "?mode=paper" : ""}#/assistant/lines` });
        await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(m.mode)} && __pill.the().status.line === 'open' && !!document.querySelector('.asx')`, 45_000);
        for (const c of CHANNELS) {
          const say = (what) => wrong(`${c.key} name: ${what}`);
          await app.until(`!!document.querySelector(${J(`.asx [data-id="line:${c.name}"]`)})`, 40_000).catch(() => {});
          await app.run(`(__pill.go({ project: null, screen: { kind: 'assistant', tab: 'lines', sel: ${J(`line:${c.name}`)} } }), true)`);
          await app.until(`document.querySelector('.asx .adp .adh h2')?.textContent.trim() === ${J(c.name)} && document.querySelectorAll('.asx .adp .lnr .lnlink').length === 2`, 30_000);
          await settle();
          await app.run(`(document.querySelector('.asx .adp').scrollTop = 0, true)`);
          const got = await app.run(PAGE);
          screens.push({ where, channel: c.key, ...got });
          console.log(`READ ${where} ${c.key} ${J(got)}`);
          await shot(`${c.key}-${where}`);
          const own = d.name !== "desktop";
          if (got.heading !== c.name) say(`the page's heading is ${J(got.heading)}`);
          if (got.headingSeen === own) say(own ? "the name is seen twice" : "the heading is not seen");
          if (own && got.title !== c.name) say(`the bar says ${J(got.title)}`);
          for (const l of got.links) {
            if (Math.abs(l.short) > 1) say(`${J(l.says)} ends ${l.short}px short of the rows' edge`);
            if (l.clipped) say(`${J(l.says)}: its ring is cut by ${l.clipped}`);
          }
          if (got.access.length !== 2 || got.access.some((n) => Math.abs(n) > 1)) say(`Access's chevrons end ${J(got.access)}px short of the rows' edge`);
          if (got.ends.some((n) => Math.abs(n) > 1)) say(`the other rows end ${J(got.ends)}px from it`);
          if (!got.senders || got.senders.cut) say(`New senders is cut short (${J(got.senders)})`);
          if (c.oneRow && !got.oneRow) say(`the bar takes two rows (${got.bar}px)`);
          if (own && c.key === "long" && got.titleShare < 0.45) say(`a long name has ${got.titleShare} of the bar`);
          if (c.key === "usual" && got.titleCut) say("the name is cut short");
          if (got.wide) say("the page is wider than its pane");
          if (c.key !== "usual") continue;
          // The links' fill and ring, each seen whole: the arrow's under a mouse, the chevron's from the keyboard.
          await app.run(`(${LINK(1)}.scrollIntoView({ block: 'center' }), true)`);
          await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
          await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 });
          await app.run(`(${LINK(0)}.focus(), ${LINK(0)}.scrollIntoView({ block: 'center' }), true)`);
          await wait(400);
          if (!(await app.run(`${LINK(0)}.matches(':focus-visible')`))) say("the Plugin link shows no ring from the keyboard");
          await shot(`ring-${where}`);
          await app.run(`(${LINK(1)}.scrollIntoView({ block: 'center' }), true)`);
          if (!d.finger) {
            const p = await app.run(`(() => { const r = ${LINK(1)}.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
            await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: p.x, y: p.y });
          }
          await wait(400);
          await shot(`links-${where}`);
          if (!d.finger) await app.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 2, y: 2 });
          // Right to left: the same edge on the other side.
          await app.run(`(document.documentElement.dir = 'rtl', document.activeElement?.blur(), true)`);
          await wait(300);
          const rtl = await app.run(PAGE);
          if (rtl.links.some((l) => Math.abs(l.short) > 1 || l.clipped) || rtl.access.some((n) => Math.abs(n) > 1) || rtl.wide) say(`right to left: ${J({ links: rtl.links, access: rtl.access, wide: rtl.wide })}`);
          if (m.name === "dark") await shot(`rtl-${where}`);
          await app.run(`(document.documentElement.dir = 'ltr', true)`);
          // The plugin's own page: a head with no state to show.
          await app.run(`(${LINK(0)}.click(), true)`);
          await app.until(`document.querySelectorAll('.asx .adp .lnr .lnlink').length !== 2 && !!document.querySelector('.asx .adp .adh.lnh h2')`, 15_000);
          await settle();
          await named("the plugin's page", "iMessage (Sendblue)");
          await shot(`plugin-${where}`);
        }
        // Shared links, there with cards on: the same head, with no state to show.
        await app.run(`(__pill.inApp.cards({ cards: [] }), __pill.go({ project: null, screen: { kind: 'assistant', tab: 'lines', sel: 'sharing' } }), true)`);
        await app.until(`!!document.querySelector('.asx .adp .shl') && !!document.querySelector('.asx .adp .adh.lnh h2')`, 15_000);
        await settle();
        await named("Shared links", "Shared links");
        await edges("Shared links", 0);
        await shot(`sharing-${where}`);
        // And with links open: every public card of the stand-ins that is still live and of no project.
        await app.run(`(__pill.inApp.cards(${J({ cards: cards() })}), true)`);
        await app.until(`!!document.querySelector('.asx .adp .shl-r')`, 15_000);
        await settle();
        await edges("Shared links with links", OPEN);
        await shot(`sharing-links-${where}`);
        await app.run(`(__pill.inApp.cards(null), true)`);
        // The two ways to a new plugin: the same head again.
        for (const [sel, name] of [["attach", "Attach a plugin"], ["create", "Create a plugin with an agent"]]) {
          await app.run(`(__pill.go({ project: null, screen: { kind: 'assistant', tab: 'lines', sel: ${J(`plugins/${sel}`)} } }), true)`);
          await app.until(`document.querySelector('.asx .adp .adh.lnh h2')?.textContent.trim() === ${J(name)}`, 15_000);
          await settle();
          await named(name, name);
          await shot(`${sel}-${where}`);
        }
      } catch (e) {
        wrong(String(e?.stack ?? e).slice(0, 1200));
        await shot(`error-${where}`).catch(() => {});
      }
    }
  }
} finally {
  await app.close();
}
writeFileSync(join(out, "notes.json"), `${JSON.stringify({ notes, screens }, null, 2)}\n`);
for (const n of notes) console.log(`NOTE ${n}`);
console.log(`${notes.length} wrong in ${screens.length} readings`);
process.exitCode = notes.length && !RECORD ? 1 : 0;
