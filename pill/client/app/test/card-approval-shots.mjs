// Pictures of a share's approval (N3b, N3c) on the live app, for the visual audit, the design polish round and the
// owner's sign-off: at a computer's 1440x900 with a mouse, an iPad's 834x1194 and a phone's 390x844 with a finger, in
// Ink (dark) and Paper (light). The asks are real rows of the demo hub, raised by a thread in the gate's own shape
// (`card-approval-ask.mjs`); the chat's messages are a stand-in conversation on that thread.
//
//   inbox-row          Its row in the Inbox list: "Public link", no tick.
//   inbox-split        That row opened: the ask beside the list (1240 and over).
//   inbox              The ask's page in Inbox: the link's terms and password, the answers.
//   inbox-shown        A password typed there, and shown.
//   inbox-password     A password too short: said, Allow held.
//   inbox-guarded      The agent set a password of its own; Home work, so never Always.
//   inbox-replaces     The agent puts its own password in place of the member's: said in the terms.
//   inbox-live         A change to a link that is out already: its status, and what each no leaves of it.
//   thread-live        The same change as its card in its thread.
//   chat-live          The same change in the In-app chat.
//   chat-kept          Keep in-app pressed there: the line in its place, the link taken down.
//   chat-failed        A change whose terms the hub could not read: what each no does of any live link.
//   chat-moved         On a phone, as its details land and move its answers: all four held, for about half a second.
//   inbox-hours        A live link that ends within hours: how many, never "In 0 days".
//   inbox-kept         That ask's page once answered.
//   inbox-allowed      A share's page once allowed.
//   inbox-declined     A live link's change declined: its page, the link still public.
//   inbox-always       A project's share always allowed: its page. (inbox-always-home: the Assistant's.)
//   inbox-loading      A live link's change, its terms on their way: a still bar for each value.
//   answered-loading   An answered share's page, its terms on their way.
//   inbox-long         A card whose title wraps. (thread-long: in its thread.)
//   inbox-failed       Its terms not read: the ask's own words back over it. (thread-failed: in its thread.)
//   chat-expired       An expired card whose files were let go, in the chat.
//   thread-expired     The same card named in a thread.
//   thread-waiting     A thread opened cold with its hub away, no welcome yet: the quiet place where a card is named.
//   thread             The same ask as its card in the project thread.
//   chat               The In-app chat: the assistant's share, asked for in a bubble.
//   chat-password      A password typed there: the link's preview turns Hidden.
//   chat-answered      Allowed once from the chat: a line in its place.
//
// Each picture's page is read for what it must show; anything found is noted in notes.json and the script exits 1.
// SHOTS_DEVICES=desktop,phone and SHOTS_MODES=ink take only those. Each device and mode ends as one sheet, its scenes
// named (`sheet-<device>-<mode>.png`), a live link's change and the quiet place first: what the owner signs off on.
// CHROME=… node test/card-approval-shots.mjs <folder>

import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { approvalAsk, approvalTerms } from "./card-approval-ask.mjs";
import { pub, view } from "./cards-fixture.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const out = resolve(process.argv[2] ?? "card-approval-shots");
mkdirSync(join(out, "webp"), { recursive: true });
const J = JSON.stringify;
const wait = (ms = 500) => new Promise((r) => setTimeout(r, ms));
const notes = [];
const screens = [];
const ONLY = (process.env.SHOTS_DEVICES ?? "").split(",").filter(Boolean);
const MODES = (process.env.SHOTS_MODES ?? "ink,paper").split(",").filter(Boolean);
const DEVICES = [
  { name: "desktop", width: 1440, height: 900, finger: false, split: true, columns: 4, tile: 640 },
  { name: "tablet", width: 834, height: 1194, finger: true, columns: 5, tile: 417 },
  { name: "phone", width: 390, height: 844, finger: true, columns: 5, tile: 300 },
].filter((d) => !ONLY.length || ONLY.includes(d.name));

/** Each scene as its sheet names it, in the sheet's order. */
const NAMES = {
  "inbox-live": "Inbox, already public",
  "thread-live": "In the thread, already public",
  "chat-live": "In-app chat, already public",
  "chat-kept": "In-app chat, kept in-app",
  "chat-failed": "In-app chat, details not loaded",
  "chat-moved": "In-app chat, just moved",
  "inbox-hours": "Inbox, ends within hours",
  "inbox-kept": "Inbox, answered: kept in-app",
  "inbox-allowed": "Inbox, answered: allowed",
  "inbox-declined": "Inbox, answered: declined",
  "inbox-always": "Inbox, answered: always, project",
  "inbox-always-home": "Inbox, answered: always, Assistant",
  "inbox-loading": "Inbox, link details loading",
  "answered-loading": "Inbox, answered, loading",
  "inbox-long": "Inbox, long title",
  "thread-long": "In the thread, long title",
  "inbox-failed": "Inbox, details not loaded",
  "thread-failed": "In the thread, details not loaded",
  "chat-expired": "In-app chat, card expired",
  "thread-expired": "In the thread, card expired",
  "thread-waiting": "A card while connecting",
  "inbox-row": "Inbox, its row",
  "inbox-split": "Inbox, beside the list",
  inbox: "Inbox, its page",
  "inbox-shown": "Password shown",
  "inbox-password": "Password too short",
  "inbox-guarded": "Agent's own password, Home",
  "inbox-replaces": "Agent replaces yours",
  thread: "In the thread",
  chat: "In-app chat",
  "chat-password": "In-app chat, password typed",
  "chat-answered": "In-app chat, allowed",
};

/** What the chat says once a live link's card is kept in Pill, and what a card whose files were let go says. */
const KEPT = "Kept in-app \u00b7 link taken down";
const RELEASED = "Expired \u00b7 files removed";
/** A card a thread's words name, and those words. */
const CARD = "crd_01JDPC30000000000000000012";
const NAMED = (member) => [
  { kind: "message", from: { kind: "member", member }, text: `Is this the one Lina gets?\n\n[[pill:card:${CARD}]]` },
  { kind: "text", text: `December's payroll is closed. Six people, paid on the 24th.\n\n[[pill:card:${CARD}]]\n\nIt matches the bank's file to the dirham.` },
];
// The place held for it (`CardWaiting`): on its own flat tone, round, no ring or shadow, still, nothing past its edge, and
// neither a bare token nor a card on the page.
const PLACE = `(() => {
  const boxes = [...document.querySelectorAll('.th .tcard[data-card-waiting] .iac-card')]; if (boxes.length !== 2) return { found: [boxes.length + ' places held'] };
  const found = [], places = [];
  for (const box of boxes) {
  const css = getComputedStyle(box), r = box.getBoundingClientRect(), bars = [...box.querySelectorAll('i')];
  if (css.boxShadow !== 'none' || parseFloat(css.borderTopWidth)) found.push('a ring, a line or a shadow');
  if (parseFloat(css.borderRadius) < 12) found.push('square corners');
  if (box.getAnimations({ subtree: true }).length) found.push('it moves');
  for (const b of bars) { const c = b.getBoundingClientRect(); if (c.right > r.right || c.left < r.left) found.push('a bar past the edge'); if (parseFloat(getComputedStyle(b).borderRadius) < c.height / 2) found.push('a bar is no pill'); }
  if (css.backgroundColor === getComputedStyle(box.closest('.me-b') ?? document.body).backgroundColor) found.push('no tone of its own');
  if (r.top < 0 || r.bottom > innerHeight) found.push('not whole in view');
  places.push({ width: Math.round(r.width), height: Math.round(r.height), bars: bars.map((b) => [Math.round(b.getBoundingClientRect().width), Math.round(b.getBoundingClientRect().height)]) });
  }
  if (document.querySelector('.th').innerText.includes('[[pill:card')) found.push('the bare token');
  if (__pill.the().status.features !== undefined) found.push('its hub has answered');
  return { found, places };
})()`;

// The part as drawn in `root`: whole, in view, nothing past its edge, no ring or box line, a finger's targets 44px.
const READ = (root, finger) => `(() => {
  const el = document.querySelector(${J(root)} + ' .capr'); if (!el) return { found: ['no approval part'] };
  const found = [], r = el.getBoundingClientRect();
  if (document.querySelector('.main .aop')) found.push('the options are drawn a second time');
  const words = document.querySelector('.main.akv .capr + .akv-ctl'); if (words && getComputedStyle(words).backgroundColor !== 'rgba(0, 0, 0, 0)') found.push('Answer in words in an empty panel');
  if (document.querySelector('.main.akv') && ![...(words?.querySelectorAll('button') ?? [])].some((b) => b.textContent.trim() === 'Answer in words')) found.push('no Answer in words');
  if (document.documentElement.scrollWidth > innerWidth + 1) found.push('the page scrolls sideways');
  for (const x of el.querySelectorAll('*:not(.capr-e2e, .capr-dot)')) { const b = x.getBoundingClientRect(); if (b.width && (b.right > r.right + 1 || b.left < r.left - 1)) found.push('past the edge: ' + (x.className || x.tagName)); }
  const buttons = [...el.querySelectorAll('.u-btn')];
  for (const b of buttons) { const c = b.getBoundingClientRect(), s = b.querySelector('span'); if (${finger} && c.height < 44) found.push(b.textContent + ' ' + Math.round(c.height) + 'px'); if (s && s.scrollWidth > s.clientWidth + 1) found.push(b.textContent + ' is cut'); if (parseFloat(getComputedStyle(b).borderRadius) < c.height / 2 - 1) found.push(b.textContent + ' is no pill'); }
  const input = el.querySelector('input'); if (${finger} && input && input.getBoundingClientRect().height < 44) found.push('field under 44px');
  const lines = new Map(); for (const b of buttons) { const t = Math.round(b.getBoundingClientRect().top); lines.set(t, [...(lines.get(t) ?? []), b.textContent.trim()]); }
  if (lines.size > 1 && [...lines.values()].some((l) => l.length === 1)) found.push('a button alone on its line: ' + JSON.stringify([...lines.values()]));
  if (/An agent wants to share/.test(document.querySelector('.main.akv, .th article.ask')?.innerText ?? '')) found.push('the terms are said twice');
  const alone = document.querySelector('.main.akv .akq-capr'), over = alone ? Math.round(alone.querySelector('.akq-b').getBoundingClientRect().top - alone.getBoundingClientRect().top) : 0; if (over) found.push(over + 'px kept over the terms for a question that is not shown');
  const eye = el.querySelector('.u-reveal-b')?.getBoundingClientRect(), field = input?.getBoundingClientRect(); if (field && (!eye || eye.right > field.right + 1 || eye.left < field.left || (${finger} && Math.min(eye.width, eye.height) < 44))) found.push('Show is not in its field, or under 44px');
  const who = el.querySelector('.capr-who'); if (who) { const dot = el.querySelector('.capr-dot').getBoundingClientRect(), [one, two] = [...who.children].map((x) => x.getBoundingClientRect()); if (two.top > one.top + 2 ? dot.right > who.getBoundingClientRect().left + 1 : dot.left < one.right - 13) found.push('the dot hangs, or stands on a word'); }
  const last = buttons.at(-1).getBoundingClientRect(); if (last.bottom > innerHeight || r.top < 0) found.push('not whole in view: ' + Math.round(r.top) + '..' + Math.round(last.bottom) + ' of ' + innerHeight);
  const log = el.closest('.iac-log'); if (log && last.bottom > log.getBoundingClientRect().bottom + 1) found.push('its answers are under the composer by ' + Math.round(last.bottom - log.getBoundingClientRect().bottom) + 'px');
  const edges = [...el.querySelectorAll('.nip-kv dd, .capr-does dd')].map((x) => x.getBoundingClientRect().left); if (Math.max(...edges) - Math.min(...edges) > 1) found.push('its values stand on two edges: ' + [...new Set(edges.map(Math.round))]);
  for (const x of el.querySelectorAll('.capr-does dd')) if (x.getBoundingClientRect().height > 17) found.push('wraps: ' + x.textContent);
  const first = el.querySelector('.nip-kv dd, .capr-does dd'), f = first.getBoundingClientRect(); if (!first.contains(document.elementFromPoint(f.left + 4, f.top + f.height / 2))) found.push('its first term is covered');
  if (!buttons.at(-1).contains(document.elementFromPoint(last.left + last.width / 2, last.bottom - 4))) found.push('its answers are covered');
  return { found, words: buttons.map((b) => b.textContent.trim()), facts: [...el.querySelectorAll('.nip-kv > div')].map((d) => [...d.children].map((c) => c.textContent.trim()).join(' ')), does: [...el.querySelectorAll('.capr-does > div')].map((d) => [...d.children].map((c) => c.textContent.trim()).join(' ')), held: buttons.filter((b) => b.disabled).map((b) => b.textContent.trim()), hint: el.querySelector('.u-field-h')?.textContent.trim(), who: el.querySelector('.iac-share-note')?.textContent.trim() ?? '', lines: [...lines.values()] };
})()`;

for (const d of DEVICES) {
  const app = await openApp({ width: d.width, height: d.height, hover: !d.finger, restartable: true });
  const go = (place) => app.run(`__pill.go(${J(place)})`);
  const type = (root, words) => app.run(`(() => { const i = document.querySelector(${J(root)} + ' .capr input'); i.value = ${J(words)}; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
  const center = (root) => app.run(`(document.querySelector(${J(root)} + ' .capr').scrollIntoView({ block: 'center' }), true)`);
  const eye = (root) => app.run(`(document.querySelector(${J(root)} + ' .capr .u-reveal-b').click(), true)`);
  const rows = () => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind: "ask" }), "--data", app.hub]).toString()).result.map((x) => x.row);
  try {
    await app.send("Emulation.setDeviceMetricsOverride", { width: d.width, height: d.height, deviceScaleFactor: 2, mobile: d.width <= 600 });
    if (d.finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    const member = await app.run(`__pill.the().status.member`);
    const project = app.world.projects[0];
    const thread = async (args) => (await app.run(`__pill.the().send("thread.create", ${J({ harness: "claude-code", ...args })}).answer`)).output.row.id;
    const raise = (id, opts) => {
      execFileSync(HUB, ["cmd", "ask.raise", J({ thread: id, to: member, ...approvalAsk(opts) }), "--as-thread-id", id, "--data", app.hub]);
      return rows().filter((a) => a.thread === id && a.state === "open").at(-1).id;
    };
    const work = await thread({ project, title: "December close" });
    const asked = raise(work, {});
    const guarded = raise(await thread({ title: "Flat hunt" }), { title: "Flats in Dubai Marina", project: false, always: false, password: true, expires: "expires in 1 day" });
    const replaces = raise(await thread({ project, title: "Health check" }), { title: "Weight trend", password: true, expires: "expires in 30 days" });
    const extend = await thread({ project, title: "Payroll link" });
    const live = raise(extend, { live: true, expires: "expires in 30 days" });
    const chat = await thread({ title: "Assistant" });
    const named = await thread({ project, title: "December payroll" });
    const said = await fetch(`http://127.0.0.1:${app.port}/__demo/say`, { method: "POST", body: J({ thread: named, entries: NAMED(member) }) }).then((r) => r.json());
    if (!said.ok) notes.push(`${d.name}: ${J(said)}`);
    const sheets = [];
    for (const mode of MODES) {
      const tiles = [];
      sheets.push({ mode, tiles });
      const shot = async (scene, root, check) => {
        await wait(700);
        const file = `${d.name}-${mode === "ink" ? "dark" : "light"}-${scene}.png`;
        await app.shot(join(out, file));
        tiles.push({ scene, file });
        const g = await app.send("Page.captureScreenshot", { format: "webp", quality: 70, clip: { x: 0, y: 0, width: d.width, height: d.height, scale: d.name === "phone" ? 1 : 0.6 } });
        writeFileSync(join(out, "webp", file.replace(/\.png$/, ".webp")), Buffer.from(g.data, "base64"));
        const s = root ? await app.run(READ(root, d.finger)) : { found: [] };
        await check?.(s, s.found);
        screens.push({ file, ...s });
        if (s.found.length) notes.push(`${file}: ${s.found.join("; ")}`);
      };
      const same = (found, what, got, want) => J(got) !== J(want) && found.push(`${what} ${J(got)}`);
      try {
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}#/` });
        await app.until(`typeof __pill !== 'undefined' && !!__pill.inApp && document.documentElement.dataset.mode === ${J(mode)} && __pill.the().status.caughtUp`, 30_000);

        // The gate the hub's welcome opens (`feat:pill_link_cards`), and each ask's terms as `cards.approval` says them.
        await app.run(`__pill.inApp.cards(${J({ cards: [], approvals: { [asked]: approvalTerms(), [guarded]: approvalTerms({ title: "Flats in Dubai Marina", days: 1, by: "agent" }), [replaces]: approvalTerms({ title: "Weight trend", days: 30, by: "agent", replaces: true }), [live]: approvalTerms({ days: 30, live: true }) } })})`);
        await go({ project: null, screen: { kind: "needs" } });
        const row = `.main.akn li[data-ask-id="${asked}"]`;
        // Its group may be folded, and shows its first rows alone: the rest on Show more.
        await app.until(`!!document.querySelector(${J(row)}) || ([...document.querySelectorAll('.main.akn button')].filter((b) => /^Show \\d+ more/.test(b.textContent.trim()) || (/^Non-blocking/.test(b.textContent.trim()) && b.getAttribute('aria-expanded') === 'false')).forEach((b) => b.click()), false)`, 30_000);
        await app.run(`(document.querySelector(${J(row)}).scrollIntoView({ block: 'center' }), true)`);
        const listed = (s, found) => {
          s.row = s.row.replace(/\s+/g, " ").trim();
          if (!s.row.includes("Public link")) found.push(`its row says ${J(s.row)}`);
          if (/gets a public pill\.link|An agent wants/.test(s.row)) found.push("its row says its title again");
          if (s.ticks) found.push("its row has a tick");
        };
        const readRow = `(() => { const li = document.querySelector(${J(row)}); return { found: [], row: li.innerText, ticks: li.matches('.tk') || !!li.querySelector('.apr, .mbi-tick') }; })()`;
        await shot("inbox-row", null, async (s, found) => listed(Object.assign(s, await app.run(readRow)), found));
        if (d.split) {
          await app.run(`(document.querySelector(${J(row)} + ' > .ar').click(), true)`);
          await app.until(`!!document.querySelector('.main.akn') && !!document.querySelector('.main.akv .capr[data-terms="ready"] input')`, 30_000);
          await shot("inbox-split", ".main.akv");
        }
        // Opened from the list on a desktop it stands beside it: from another screen it takes the page.
        if (d.split) {
          await go({ project: null, screen: { kind: "usage" } });
          await app.until(`!document.querySelector('.main.akn')`, 15_000);
        }
        await go({ project: null, screen: { kind: "needs", ask: asked } });
        await app.until(`!!document.querySelector('.main.akv .capr input')`, 30_000);
        await center(".main.akv");
        await shot("inbox", ".main.akv", (s, found) => {
          same(found, "answers", s.words, ["Allow once", "Always in project", "Keep in-app", "Decline"]);
          same(found, "terms", s.facts, ["Card December payroll", "Type Stat", "Expires In 7 days", "Password None", "Link preview Shown"]);
        });
        await type(".main.akv", "open sesame");
        await eye(".main.akv");
        await shot("inbox-shown", ".main.akv", (s, found) => same(found, "who opens it", s.who, "Anyone with the link and password can open it · not end-to-end encrypted"));
        await eye(".main.akv");
        await type(".main.akv", "abc");
        await shot("inbox-password", ".main.akv", (s, found) => {
          same(found, "held", s.held, ["Allow once", "Always in project"]);
          same(found, "hint", s.hint, "At least 6 characters");
        });
        await go({ project: null, screen: { kind: "needs", ask: guarded } });
        await app.until(`document.querySelector('.main.akv .capr input') && document.querySelector('.main.akv .capr .nip-kv')?.innerText.includes('Set by the agent')`, 30_000);
        await shot("inbox-guarded", ".main.akv", (s, found) => {
          same(found, "answers", s.words, ["Allow once", "Keep in-app", "Decline"]);
        });
        await go({ project: null, screen: { kind: "needs", ask: replaces } });
        await app.until(`document.querySelector('.main.akv .capr .nip-kv')?.innerText.includes('in place of yours')`, 30_000);
        await center(".main.akv");
        await shot("inbox-replaces", ".main.akv", (s, found) => same(found, "password", s.facts[3], "Password Set by the agent, in place of yours"));
        const changes = (s, found) => {
          same(found, "status", s.facts[0], "Status Already public");
          same(found, "what each answer does", s.does.slice(-2), ["Keep in-app Takes down the link", "Decline Leaves the link public"]);
        };
        await go({ project: null, screen: { kind: "needs", ask: live } });
        await app.until(`document.querySelector('.main.akv .capr .nip-kv')?.innerText.includes('Already public')`, 30_000);
        await center(".main.akv");
        await shot("inbox-live", ".main.akv", changes);
        // Raised anew in each mode, as each is answered: one that ends within hours, kept in-app; and one allowed.
        const soon = raise(await thread({ project, title: "Rent reminder" }), { title: "Rent, January", live: true, expires: "expires in 5 hours" });
        const plain = raise(await thread({ project, title: "Weekly numbers" }), { title: "Weekly numbers" });
        const longer = raise(await thread({ project, title: "Roadmap link" }), { title: "Roadmap", live: true, expires: "expires in 30 days" });
        await app.run(`__pill.inApp.cards(${J({ cards: [], approvals: { [soon]: approvalTerms({ title: "Rent, January", days: 0, hours: 5, live: true }), [plain]: approvalTerms({ title: "Weekly numbers" }), [longer]: approvalTerms({ title: "Roadmap", days: 30, live: true }), [live]: approvalTerms({ days: 30, live: true }), [asked]: approvalTerms() } })})`);
        const answer = async (ask, word) => {
          await go({ project: null, screen: { kind: "needs", ask } });
          await app.until(`!!document.querySelector('.main.akv .capr[data-terms="ready"] input')`, 30_000);
          await center(".main.akv");
          if (ask === soon) await shot("inbox-hours", ".main.akv", (s, found) => {
            changes(s, found);
            if (!s.facts.includes("Expires In 5 hours")) found.push(`ends ${J(s.facts)}`);
          });
          await wait(900);
          await app.run(`([...document.querySelectorAll('.main.akv .capr .u-btn')].find((b) => b.textContent.trim() === ${J(word)}).click(), true)`);
          for (let i = 0; i < 50 && rows().find((a) => a.id === ask).state === "open"; i++) await wait(200);
        };
        const ANSWERED = `(() => { const el = document.querySelector('.main.akv'); return { found: document.documentElement.scrollWidth > innerWidth + 1 ? ['the page scrolls sideways'] : [], facts: [...el.querySelectorAll('.capr-done .nip-kv > div')].map((d) => [...d.children].map((c) => c.textContent.trim()).join(' ')), words: el.innerText.replace(/\\s+/g, ' ').trim() }; })()`;
        for (const [ask, word, scene, want] of [[soon, "Keep in-app", "inbox-kept", "Card Rent, January|Type Stat|Link Not public"], [plain, "Allow once", "inbox-allowed", "Card Weekly numbers|Type Stat|Link Public"], [longer, "Decline", "inbox-declined", "Card Roadmap|Type Stat|Link Public"]]) {
          await answer(ask, word);
          await go({ project: null, screen: { kind: "usage" } });
          await app.until(`!document.querySelector('.main.akv')`, 15_000);
          // As the hub says each once its answer is carried out: kept, its link is down; allowed, its card is out.
          if (ask !== longer) await app.run(`__pill.inApp.cards(${J({ cards: [], approvals: { [soon]: approvalTerms({ title: "Rent, January", days: 0, hours: 5, known: true }), [plain]: approvalTerms({ title: "Weekly numbers", live: true }), [longer]: approvalTerms({ title: "Roadmap", days: 30, live: true }), [live]: approvalTerms({ days: 30, live: true }), [asked]: approvalTerms() } })})`);
          await go({ project: null, screen: { kind: "needs", ask } });
          await app.until(`!!document.querySelector('.main.akv') && !!document.querySelector('.main.akv .capr-done[data-terms="ready"]')`, 30_000);
          await shot(scene, null, async (s, found) => {
            const got = await app.run(ANSWERED);
            found.push(...got.found);
            s.words = got.words;
            same(found, "its rows", got.facts.join("|"), want);
            if (/An agent wants|Recommended/.test(got.words)) found.push("the ask's own words again");
          });
        }
        // Always, in a project and in the Assistant; then its page opened with its terms still on their way.
        const always = raise(await thread({ project, title: "Team numbers" }), { title: "Team numbers" });
        const alwaysHome = raise(await thread({ title: "Trip plans" }), { title: "Lisbon trip", project: false });
        const LONG = "December payroll for the Dubai, Tallinn and Karachi teams, with the late bonuses and two November corrections";
        const longIn = await thread({ project, title: "Payroll, all teams" });
        const long = raise(longIn, { title: LONG });
        const unreadIn = await thread({ project, title: "Budget link" });
        const failed = raise(unreadIn, { title: "Budget", live: true });
        const terms = { [always]: approvalTerms({ title: "Team numbers", live: true, used: true }), [alwaysHome]: approvalTerms({ title: "Lisbon trip", live: true, used: true }), [long]: approvalTerms({ title: LONG }), [live]: approvalTerms({ days: 30, live: true }), [asked]: approvalTerms() };
        const cards = (more) => app.run(`(__pill.inApp.cards({ cards: [], approvals: { ...${J(terms)}, ${more} } }), true)`);
        const COMING = "new Promise(() => {})";
        const LOST = "Promise.reject(new Error('database is locked'))";
        const afresh = async (place, until) => {
          await go({ project: null, screen: { kind: "usage" } });
          await app.until(`!document.querySelector('.main.akv, .th')`, 15_000);
          await go(place);
          await app.until(until, 30_000);
        };
        const needs = (ask) => ({ project: null, screen: { kind: "needs", ask } });
        const BARS = (root) => `(() => { const el = document.querySelector(${J(root)}), v = [...el.querySelectorAll('.nip-kv dd, .capr-does dd.capr-w')], bar = getComputedStyle(v[0], '::before'); return v.length && v.every((d) => !d.textContent.trim() && getComputedStyle(d, '::before').width === '72px') && parseFloat(bar.borderRadius) >= 4 && bar.backgroundColor !== 'rgba(0, 0, 0, 0)' ? [] : ['no bar for each value']; })()`;
        /** What its scene is about is there: the ask's own words are said again, and it may be longer than the screen. */
        const wordsBack = (found) => found.splice(0, found.length, ...found.filter((f) => !/^(the terms are said twice|not whole in view|its first term is covered|its answers are)/.test(f)));
        await cards("");
        for (const [ask, scene, said] of [[always, "inbox-always", "Always allowed in project"], [alwaysHome, "inbox-always-home", "Always allowed in Assistant"]]) {
          await answer(ask, scene === "inbox-always" ? "Always in project" : "Always in Assistant");
          await afresh(needs(ask), `!!document.querySelector('.main.akv .capr-done[data-terms="ready"]')`);
          await shot(scene, null, async (s, found) => {
            const got = await app.run(ANSWERED);
            found.push(...got.found);
            s.words = got.words;
            if (!got.words.includes(said) || !got.facts.includes("Link Public")) found.push(`says ${J(got)}`);
          });
        }
        await cards(`${J(live)}: ${COMING}, ${J(always)}: ${COMING}`);
        await afresh(needs(live), `!!document.querySelector('.main.akv .capr[data-waiting]')`);
        await center(".main.akv");
        await shot("inbox-loading", ".main.akv", async (s, found) => {
          found.push(...(await app.run(BARS(".main.akv .capr"))));
          same(found, "held", s.held, ["Allow once", "Always in project"]);
        });
        await afresh(needs(always), `!!document.querySelector('.main.akv .capr-done[data-waiting]')`);
        await shot("answered-loading", null, async (s, found) => found.push(...(await app.run(BARS(".main.akv .capr-done")))));
        await cards(`${J(failed)}: ${LOST}`);
        await afresh(needs(long), `document.querySelector('.main.akv .capr .nip-kv')?.innerText.includes('Karachi')`);
        await center(".main.akv");
        await shot("inbox-long", ".main.akv", (s, found) => same(found, "card", s.facts[0], `Card ${LONG}`));
        await afresh({ project, screen: { kind: "thread", id: longIn } }, `document.querySelector('.th article.ask .capr .nip-kv')?.innerText.includes('Karachi')`);
        await center(".th article.ask");
        await shot("thread-long", ".th article.ask", (_, found) => wordsBack(found));
        await cards(`${J(failed)}: ${LOST}`);
        const notRead = (s, found) => {
          wordsBack(found);
          same(found, "what each no does", s.does.slice(-2), ["Keep in-app Takes down any live link", "Decline Leaves any live link public"]);
          same(found, "held", s.held, ["Allow once", "Always in project"]);
        };
        await afresh(needs(failed), `!!document.querySelector('.main.akv .capr[data-terms="failed"]')`);
        await shot("inbox-failed", ".main.akv", notRead);
        await cards(`${J(failed)}: ${LOST}`);
        await afresh({ project, screen: { kind: "thread", id: unreadIn } }, `!!document.querySelector('.th article.ask .capr[data-terms="failed"]')`);
        await center(".th article.ask");
        await shot("thread-failed", ".th article.ask", notRead);
        await cards("");
        await go({ project, screen: { kind: "thread", id: extend } });
        await app.until(`document.querySelector('.th article.ask .capr .nip-kv')?.innerText.includes('Already public')`, 30_000);
        // From its question down where its answers fit under it, else (a phone) from its status. The log follows its end
        // while it settles: put there until it holds.
        for (let i = 0; i < 5; i++) {
          await wait(500);
          const held = await app.run(`(() => {
            const a = document.querySelector('.th article.ask'), part = a.querySelector('.capr'), last = [...part.querySelectorAll('.u-btn')].at(-1);
            const seen = (el, up) => { const r = el.getBoundingClientRect(); return el.contains(document.elementFromPoint(r.left + r.width / 2, up ? r.top + 4 : r.bottom - 4)); };
            if (seen(part.querySelector('.nip-kv dd'), true) && seen(last, false)) return true;
            a.scrollIntoView({ block: 'start' });
            if (!seen(last, false)) { part.style.scrollMarginTop = '6px'; part.scrollIntoView({ block: 'start' }); }
            return false;
          })()`);
          if (held) break;
        }
        await shot("thread-live", ".th article.ask", changes);
        await go({ project, screen: { kind: "thread", id: work } });
        await app.until(`!!document.querySelector('.th article.ask .capr input')`, 30_000);
        await center(".th article.ask");
        await shot("thread", ".th article.ask");

        if (d.name === "phone") {
          // The moment itself, on a chat of its own: taken only if all four were held both before the picture and after.
          const moving = await thread({ title: "Assistant" });
          const said = [
            { message_id: "o1", side: "out", text: "Can you send Lina the December payroll?", at: Date.now() - 240_000, read_at: Date.now() - 234_000 },
            { message_id: "i1", side: "in", text: "Made it a card. It needs your OK before it goes out as a link.", at: Date.now() - 180_000 },
          ];
          await app.run(`__pill.inApp.standIn(${J({ feed: { rev: 1, thread: moving, typing: false, reactions: {}, messages: said } })})`);
          await go({ project: null, screen: { kind: "in-app" } });
          const HELD = `(() => { const b = [...document.querySelectorAll('.iac-appr .capr[data-terms="ready"] .nip-acts .u-btn')]; return b.length === 4 && b.every((x) => x.disabled || x.getAttribute('aria-disabled') === 'true'); })()`;
          const file = `${d.name}-${mode === "ink" ? "dark" : "light"}-chat-moved.png`;
          let taken = false;
          for (let i = 0; i < 5 && !taken; i++) {
            const ask = raise(moving, { project: false });
            await app.run(`(__pill.inApp.cards({ cards: [], approvals: { ${J(ask)}: new Promise((yes) => { window.__come = yes; }) } }), true)`);
            await app.until(`!!document.querySelector('.iac-appr .capr[data-terms="loading"]')`, 20_000);
            await wait(900);
            await app.run(`new Promise((done) => { __come(${J(approvalTerms())}); const look = () => (${HELD} ? requestAnimationFrame(() => done(true)) : requestAnimationFrame(look)); look(); })`);
            const picture = await app.send("Page.captureScreenshot", { format: "png", optimizeForSpeed: true });
            taken = await app.run(HELD);
            if (taken) writeFileSync(join(out, file), Buffer.from(picture.data, "base64"));
            else {
              await app.run(`__pill.the().send("ask.withdraw", ${J({ ask })}).answer.then(() => true, () => true)`);
              await app.until(`!document.querySelector('.iac-appr')`, 10_000);
            }
          }
          if (taken) {
            tiles.push({ scene: "chat-moved", file });
            screens.push({ file, found: [] });
          } else notes.push(`${file}: all four were not held for as long as a picture takes`);
        }
        const inChat = raise(chat, { project: false });
        await app.run(`__pill.inApp.cards(${J({ cards: [], approvals: { [inChat]: approvalTerms() } })})`);
        const now = Date.now();
        const at = (min) => now - min * 60_000;
        const messages = [
          { message_id: "o1", side: "out", text: "Can you send Lina the December payroll?", at: at(4), read_at: at(3.9) },
          { message_id: "i1", side: "in", text: "Made it a card. It needs your OK before it goes out as a link.", at: at(3) },
        ];
        await app.run(`__pill.inApp.standIn(${J({ feed: { rev: 1, thread: chat, typing: false, reactions: {}, messages } })})`);
        await go({ project: null, screen: { kind: "in-app" } });
        await app.until(`document.querySelectorAll('.iac-appr .capr input').length === 1`, 20_000);
        await shot("chat", ".iac-appr", (s, found) => {
          same(found, "answers", s.words, ["Allow once", "Always in Assistant", "Keep in-app", "Decline"]);
          same(found, "terms", s.facts, ["Type Stat", "Expires In 7 days", "Password None", "Link preview Shown"]);
          same(found, "who opens it", s.who, "Anyone with the link can open it · not end-to-end encrypted");
        });
        await type(".iac-appr", "open sesame");
        await shot("chat-password", ".iac-appr", (s, found) => {
          same(found, "terms", s.facts, ["Type Stat", "Expires In 7 days", "Password Set by you", "Link preview Hidden"]);
          same(found, "who opens it", s.who, "Anyone with the link and password can open it · not end-to-end encrypted");
        });
        await type(".iac-appr", "");
        await app.run(`([...document.querySelectorAll('.iac-appr .u-btn')].find((b) => b.textContent.trim() === 'Allow once').click(), true)`);
        await app.until(`!document.querySelector('.iac-appr') && [...document.querySelectorAll('.iac-stamp')].some((p) => p.textContent === 'Allowed once')`, 15_000);
        await shot("chat-answered", null);
        const again = raise(chat, { project: false, live: true, expires: "expires in 30 days" });
        await app.run(`__pill.inApp.cards(${J({ cards: [], approvals: { [again]: approvalTerms({ days: 30, live: true }) } })})`);
        await app.until(`document.querySelector('.iac-appr .capr .nip-kv')?.innerText.includes('Already public')`, 20_000);
        await shot("chat-live", ".iac-appr", changes);
        await app.run(`([...document.querySelectorAll('.iac-appr .u-btn')].find((b) => b.textContent.trim() === 'Keep in-app').click(), true)`);
        await app.until(`!document.querySelector('.iac-appr') && [...document.querySelectorAll('.iac-stamp')].some((p) => p.textContent === ${J(KEPT)})`, 15_000);
        await shot("chat-kept", null);
        // The hub's terms refused: raised as a change, and in the chat nothing else says what a no leaves.
        const unread = raise(chat, { project: false, live: true });
        await app.run(`(__pill.inApp.cards({ cards: [], approvals: { ${J(unread)}: Promise.reject(new Error("database is locked")) } }), true)`);
        await app.until(`!!document.querySelector('.iac-appr .capr[data-terms="failed"]')`, 20_000);
        await shot("chat-failed", ".iac-appr", (s, found) => {
          same(found, "what each no does", s.does.slice(-2), ["Keep in-app Takes down any live link", "Decline Leaves any live link public"]);
          same(found, "held", s.held, ["Allow once", "Always in Assistant"]);
        });
        await app.run(`([...document.querySelectorAll('.iac-appr .u-btn')].find((b) => b.textContent.trim() === 'Decline').click(), true)`);
        await app.until(`!document.querySelector('.iac-appr')`, 15_000);

        // A card past its end, its files let go: in the chat under its title, and where a thread names it.
        const ended = { ...view(12, "interactive_html", null, "Team lunch vote"), ...pub(12, -1), id: CARD, status: "expired" };
        await app.run(`(__pill.inApp.cards(${J({ cards: [{ card: ended }], released: [CARD] })}), true)`);
        const closed = [messages[0], { message_id: "i2", side: "in", text: "", at: at(2), card: { id: CARD, title: ended.title, view: ended } }];
        await app.run(`__pill.inApp.standIn(${J({ feed: { rev: 2, thread: chat, typing: false, reactions: {}, messages: closed } })})`);
        await app.until(`document.querySelector('.iac-card[data-card="${CARD}"]')?.innerText.includes(${J(RELEASED)})`, 15_000);
        await shot("chat-expired", null, async (s, found) => {
          s.words = await app.run(`document.querySelector('.iac-card[data-card="${CARD}"]').innerText.replace(/\\s+/g, ' ').trim()`);
          same(found, "the card says", s.words, `${ended.title} ${RELEASED}`);
        });
        await go({ project, screen: { kind: "thread", id: named } });
        await app.until(`document.querySelectorAll('.th .tcard .iac-card-gone').length === 2`, 30_000);
        await shot("thread-expired", null, async (s, found) => {
          s.words = await app.run(`[...document.querySelectorAll('.th .tcard')].map((c) => c.innerText.trim())`);
          same(found, "the cards say", s.words, [`Card ${RELEASED[0].toLowerCase()}${RELEASED.slice(1)}`, `Card ${RELEASED[0].toLowerCase()}${RELEASED.slice(1)}`]);
        });
        if (rows().find((a) => a.id === inChat)?.state !== "answered") notes.push(`${d.name} ${mode}: the chat's answer did not reach the hub`);

        // Opened cold with its hub away (as one updating is), from what the page keeps on the device, written up to a
        // second after it changes; then the hub is back, for the next mode.
        await go({ project, screen: { kind: "thread", id: named } });
        await app.until(`document.querySelector('.th')?.innerText.includes('to the dirham')`, 30_000);
        await wait(2_500);
        await fetch(`http://127.0.0.1:${app.port}/__demo/update`, { method: "POST", body: J({ hold_ms: 15_000 }) });
        await app.send("Page.reload");
        await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.th .tcard[data-card-waiting]')`, 14_000);
        await shot("thread-waiting", null, async (s, found) => {
          const { found: more, ...place } = await app.run(PLACE);
          found.push(...more);
          Object.assign(s, place);
        });
        await app.until(`__pill.the().status.caughtUp === true`, 60_000);
      } catch (e) {
        notes.push(`${d.name} ${mode}: ${String(e?.message ?? e).slice(0, 400)}`);
        await app.shot(join(out, `${d.name}-${mode}-error.png`)).catch(() => {});
      }
    }
    // Each mode's scenes on one sheet, named, drawn by the same browser.
    const order = Object.keys(NAMES);
    for (const { mode, tiles } of sheets) {
      tiles.sort((a, b) => order.indexOf(a.scene) - order.indexOf(b.scene));
      const width = d.columns * d.tile + (d.columns + 1) * 16;
      const tileHeight = Math.round((d.tile * d.height) / d.width);
      const height = Math.ceil(tiles.length / d.columns) * (tileHeight + 44) + 16;
      const dark = mode === "ink";
      const figures = tiles.map((t) => `<figure><img src="data:image/png;base64,${readFileSync(join(out, t.file)).toString("base64")}"><figcaption>${NAMES[t.scene]}</figcaption></figure>`).join("");
      const html = `<style>body{margin:0;padding:16px;box-sizing:border-box;width:${width}px;display:grid;grid-template-columns:repeat(${d.columns},${d.tile}px);gap:16px;background:${dark ? "#2c2c2a" : "#d9d7d2"};color:${dark ? "#eee" : "#222"};font:600 14px/20px system-ui,sans-serif}figure{margin:0}img{display:block;width:100%;height:${tileHeight}px;border-radius:10px}figcaption{padding-top:8px;height:20px;overflow:hidden;white-space:nowrap;text-overflow:ellipsis}</style>${figures}`;
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: false });
      await app.send("Page.navigate", { url: "about:blank" });
      const { frameTree } = await app.send("Page.getFrameTree");
      await app.send("Page.setDocumentContent", { frameId: frameTree.frame.id, html });
      await app.until(`document.images.length === ${tiles.length} && [...document.images].every((i) => i.complete && i.naturalWidth)`, 30_000);
      const sheet = await app.send("Page.captureScreenshot", { format: "png", clip: { x: 0, y: 0, width, height, scale: 1 } });
      writeFileSync(join(out, `sheet-${d.name}-${dark ? "dark" : "light"}.png`), Buffer.from(sheet.data, "base64"));
    }
  } finally {
    await app.close();
  }
}
writeFileSync(join(out, "notes.json"), J({ notes, screens }, null, 2));
console.log(J({ notes, screens }, null, 2));
process.exit(notes.length ? 1 : 0);
