// Pictures of Windows' High Contrast (`forced-colors: active`) in the running app, before and after its fifth wave
// (itm_01MB2N39BWANX9Z1TCTA56Q3K2, and itm_01MB4HEXR7MN426KVH7FJCMCHY in the file viewer): every other button, chip, tab and
// key, whose clear border was drawn as a thick ring or whose fill was lost; what floats, which had no edge; an icon, which
// kept the theme's grey; and what the fourth wave left in the viewer. The sizes, how a pair is taken and what makes it a
// failure are the third wave's (high-contrast-wave3-shots.mjs); the places are high-contrast-forced-colors.test.mjs's too.
// Not a test of the suite.
//
//   CHROME=… node test/high-contrast-wave5-shots.mjs <folder> <an older build's dist>
//   (VIEWS=phone,tablet, MODES=ink and SCENES=^search take some of them; PART=app or PART=terminal one of the two apps;
//   MERGE=<folder>,<folder> puts together what was taken apart; SHEETS=only puts the sheets together again)
//
// The Terminal is on a real `pill-node` (integrations-live-node.mjs), in an app of its own.

import { cpSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { inflateRawSync } from "node:zlib";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { zip } from "./archive-fixtures.mjs";
import { select } from "./ask-cite-lib.mjs";
import { openApp } from "./browser.mjs";
import { cmd, registerKept, rows } from "./deliverables-seed.mjs";
import { MODES, mouse, offering, wait } from "./high-contrast-forced-colors-shots.mjs";
import { followups } from "./high-contrast-followup-shots.mjs";
import { BAR, HOME, MAIN, PLACE, click, framed, go, named, seen, sheets, take } from "./high-contrast-wave3-shots.mjs";
import { fours, openFour } from "./high-contrast-wave4-shots.mjs";
import { liveNode, missing } from "./integrations-live-node.mjs";
import { activeKey, sees, typeLine } from "./terminal-page.mjs";
import { KEYBOARD, WATCH, doubleTap, keyTap, still, toDeck } from "./terminal-touch.mjs";

const J = JSON.stringify;
const PPTX = "application/vnd.openxmlformats-officedocument.presentationml.presentation";

/** The files of a zip, by name, in its own order. */
function unzip(b) {
  const out = [];
  for (let at = b.readUInt32LE(b.lastIndexOf(Buffer.from("PK\u0005\u0006")) + 16); b.readUInt32LE(at) === 0x02014b50; ) {
    const [method, size, name, extra, note, from] = [b.readUInt16LE(at + 10), b.readUInt32LE(at + 20), b.readUInt16LE(at + 28), b.readUInt16LE(at + 30), b.readUInt16LE(at + 32), b.readUInt32LE(at + 42)];
    const start = from + 30 + b.readUInt16LE(from + 26) + b.readUInt16LE(from + 28), raw = b.subarray(start, start + size);
    out.push({ name: b.subarray(at + 46, at + 46 + name).toString(), data: method === 8 ? inflateRawSync(raw) : Buffer.from(raw) });
    at += 46 + name + extra + note;
  }
  return out;
}
/** The showcase's deck with its first slide hidden, as PowerPoint writes it. */
async function hiddenDeck() {
  const { showcaseFiles } = await import("../demo/deliverables-showcase.mjs");
  const files = unzip(Buffer.from((await showcaseFiles()).find((f) => f.key === "pptx").revisions[0].bytes));
  const first = files.find((f) => f.name === "ppt/slides/slide1.xml");
  first.data = Buffer.from(first.data.toString("utf8").replace("<p:sld ", '<p:sld show="0" '));
  return zip(files);
}

/** A page with words and a square drawn round some of them, as another program leaves one. */
function squaredPdf() {
  const text = "BT /F1 18 Tf 72 700 Td (Invoice 2026 total due) Tj ET", look = "0.8 0.1 0.1 RG 2 w 1 1 158 38 re S";
  const objs = [
    "<</Type/Catalog/Pages 2 0 R>>", "<</Type/Pages/Kids[4 0 R]/Count 1>>", "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
    "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents 5 0 R/Annots[6 0 R]>>",
    `<</Length ${text.length}>>stream\n${text}\nendstream`,
    "<</Type/Annot/Subtype/Square/Rect[72 600 232 640]/C[0.8 0.1 0.1]/BS<</W 2>>/P 4 0 R/F 4/AP<</N 7 0 R>>>>",
    `<</Type/XObject/Subtype/Form/BBox[0 0 160 40]/Length ${look.length}>>stream\n${look}\nendstream`,
  ];
  let body = "%PDF-1.7\n";
  const at = objs.map((o, i) => { const from = body.length; body += `${i + 1} 0 obj${o}endobj\n`; return from; }), xref = body.length;
  return Buffer.from(`${body}xref\n0 ${objs.length + 1}\n0000000000 65535 f \n${at.map((a) => `${String(a).padStart(10, "0")} 00000 n \n`).join("")}trailer<</Size ${objs.length + 1}/Root 1 0 R>>\nstartxref\n${xref}\n%%EOF\n`, "latin1");
}

const KEPT = [["STRIPE_LIVE_KEY", "api_key", "Stripe live"], ["OPENAI_API_KEY", "api_key", "OpenAI"], ["RESEND_API_KEY", "api_key", "Resend"], ["DEPLOY_SSH_KEY", "generic", "Deploy key"], ["STUDIO_WIFI", "generic", "Studio Wi-Fi"]];
/** A reply to a request, a doc and a board of its own, a vault with something kept, and a deck whose open slide is hidden, beside the fourth wave's files. */
export async function openFive(o) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = ["appearance_customization", "multi_source_harnesses", "roles_ux_v2", "token_efficiency_settings_ui"].reduce(offering, had);
  const app = await openFour(o).finally(() => { if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV; else process.env.PILL_DEMO_HUB_ENV = had; });
  try {
    const { project, thread, files } = app.wave;
    files.hidden = registerKept(app.hub, { project, thread, name: "Quarter review, one hidden.pptx", mime: PPTX, bytes: Buffer.from(await hiddenDeck()) });
    files.squared = registerKept(app.hub, { project, thread, name: "Invoice, marked.pdf", mime: "application/pdf", bytes: squaredPdf() });
    // OpenCode on two sources, so Add models has both to filter by.
    for (const [name, args] of [["harness.add", { name: "opencode", version: "1" }], ["account.turn_on", { account: "OpenRouter" }]]) try { cmd(app.hub, name, args); } catch { /* there already */ }
    for (const [model, id, enabled] of [["claude-sonnet-4-6", "anthropic/claude-sonnet-4.6", true], ["kimi-k2.5", "moonshotai/kimi-k2.5", true], ["mistral-large-4", "mistralai/mistral-large-4", false], ["qwen3.5-coder", "qwen/qwen3.5-coder", false]]) cmd(app.hub, "account.set_model", { account: "OpenRouter", model, id, enabled, caps: { supports_tools: true, context_window: 200_000 } });
    cmd(app.hub, "api_provider.add", { name: "Acme Router", preset: "custom", base_url: "https://router.example/v1", wire: "openai_compatible", models: { "acme-large": "acme-large" }, harnesses: [], verify: false, key: "demo-acme-router" });
    cmd(app.hub, "harness.set_sources", { harness: "opencode", account: true, pill_router: false, providers: ["OpenRouter", "Acme Router"] });
    for (const [name, kind, label] of KEPT) cmd(app.hub, "secret.save", { name, kind, label, value: `sample_${name.toLowerCase()}_not_real` });
    const node = rows(app.hub, "node").find((n) => !n.revoked && !n.sandbox && /studio/i.test(n.name)) ?? rows(app.hub, "node").find((n) => !n.revoked && !n.sandbox);
    app.five = { node, role: rows(app.hub, "role").find((r) => r.scope?.project === app.ids.project).id, board: rows(app.hub, "thread").find((t) => app.world.projects.includes(t.project))?.project ?? project };
    return app;
  } catch (e) {
    await app.close();
    throw e;
  }
}

const settings = (area, ...path) => go(null, { kind: "settings-page", area, ...(path.length ? { path } : {}) });
const scrolled = (app, sel, block = "center") => app.run(`(${seen(sel)}?.scrollIntoView({ block: ${J(block)}, inline: 'nearest', behavior: 'instant' }), true)`).then(() => wait(250));
const boxed = (app, sel) => app.run(`(() => { const b = (${seen(sel)}).getBoundingClientRect(); return [b.left, b.top, b.width, b.height]; })()`);
const hovered = async (app, sel) => { const [x, y, w, h] = await boxed(app, sel); await mouse(app, "mouseMoved", x + w / 2, y + h / 2); await wait(350); };
/** A row swiped by a finger, toward its end or toward its start, until its tray stands open. */
export async function swipe(app, sel, way) {
  const touch = (type, x, y) => app.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y, id: 1 }] });
  for (let i = 0; i < 3; i++) {
    const [left, top, w, h] = await boxed(app, sel), x = way === "left" ? left + w - 30 : left + 60, y = top + h / 2, by = way === "left" ? -15 : 15;
    await touch("touchStart", x, y);
    for (let k = 1; k <= 7; k++) (await touch("touchMove", x + by * k, y), await wait(16));
    await touch("touchEnd");
    if (await app.until(`(${seen(sel)})?.dataset.sw === 'open'`, 3_000).then(() => true, () => false)) return wait(400);
  }
  throw new Error(`the row never stood open, swiped ${way}`);
}

const PICK = ".u-mp";
/** The places of this wave, each as `stand` takes it, beside the fourth's. */
export function fives(app) {
  const { project, files } = app.wave, f = fours(app), { file } = f, first = app.world.threads[0];
  const at = (name, more) => ({ ...HOME, name, ...more });
  const of = (id) => rows(app.hub, "thread").find((t) => t.id === id)?.project ?? null;
  const talk = (name, more = {}) => at(name, { open: go(of(first), { kind: "thread", id: first }), opened: `!!document.querySelector('.th .msgs [data-k]')`, ...more });
  const search = async (a, words, kind) => {
    await a.run(`(() => { const phone = innerWidth <= 600 && document.querySelector('.u-dock-b[data-tab=search]'); if (phone) phone.click(); else document.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', code: 'KeyK', metaKey: /Mac/.test(navigator.userAgent), ctrlKey: !/Mac/.test(navigator.userAgent), bubbles: true, cancelable: true })); return true; })()`);
    await a.until(`!!(${seen(":is(.srw, .srp) input")})`, 10_000);
    await a.run(`(${seen(":is(.srw, .srp) .pcm input, :is(.srw, .srp) input")}.focus(), true)`);
    if (words) await a.send("Input.insertText", { text: words });
    await wait(900);
    if (kind) await click(a, named(".skd-k", kind));
    await wait(700);
  };
  const picker = async (a) => {
    await click(a, seen(".comp .u-mp-chip"));
    await a.until(`!!(${seen(`${PICK} .u-mp-q`)}) && !!(${seen(`${PICK} .u-mp-row`)})`, 15_000);
    await wait(500);
  };
  const composer = (name, act) => at(name, { open: go(null, { kind: "new" }), opened: `!!document.querySelector('.comp .u-mp-chip')`, act });
  const page = (name, area, path, more) => at(name, { open: settings(area, ...path), opened: `!!document.querySelector('.us-page #us-t')?.textContent`, ...more });
  /** One channel of the board, or all of them. */
  const board = async (a, channel) => {
    await a.until(`document.querySelectorAll('.s10m .ab-log .ab-row').length > 1`, 20_000);
    await a.run(`((all) => ((channel => all.find((e) => e.querySelector('.ab-nm')?.textContent.trim().replace(/^#/, '') === channel))(${J(channel)}).click(), true))([...document.querySelectorAll('.s10m .ab-li')])`);
    await a.until(`!!document.querySelector('.s10m .ab-log .ab-row')`, 10_000);
    await wait(900);
  };
  const boards = (name, act, channel = "All channels") => at(name, { hash: "", open: `(localStorage.removeItem('pill.board.layout'), ${go(app.five.board, { kind: "board" })})`, opened: `!!document.querySelector('.s10m .ab-log')`, act: async (a, o) => (await board(a, channel), await act?.(a, o)) });
  const vault = (name, act) => page(name, "vault", [], { opened: `document.querySelectorAll('.vt-led .vt-r').length > 3`, act });
  const newProject = async (a) => {
    await a.run(`(window.__pillNewProject ? __pillNewProject.open() : document.querySelector('.rail button.npr').click(), true)`);
    await a.until(`!!document.querySelector('.u-sheet.np-sh .np-tile')`, 15_000);
    await wait(600);
    await a.run(`(document.querySelector('.u-sheet.np-sh .np-tile').click(), true)`);
    await a.until(`document.querySelectorAll('.np-ik .ikc').length > 2`, 10_000);
    await click(a, `document.querySelectorAll('.np-ik .ikc')[3]`);
    await wait(500);
    if (!(await a.run(`!!document.querySelector('.np-ik .ikc')`))) await click(a, `document.querySelector('.u-sheet.np-sh .np-tile')`);
    await a.until(`!!document.querySelector('.np-ik .ikc[aria-pressed=true]')`, 5_000);
  };
  const outcome = `${go(app.find.home, { kind: "outcome", id: app.find.outcome })}`;
  const row = async (a, sel, way) => (await scrolled(a, sel), await swipe(a, sel, way));
  const list = (name, act) => at(name, { sight: `!!(${seen(".col li.trw[data-sw=open]")})`, open: go(project, { kind: "none" }), opened: `document.querySelectorAll('.col li.trw > .row').length > 1`, act });
  return {
    ...f,
    // ---- 1. Inbox and Home
    inbox: () => at("inbox", { open: go(null, { kind: "needs" }), opened: `document.querySelectorAll('.main li[data-ask-id]').length > 1`, act: () => wait(500) }),
    history: () => at("inbox-history", { hash: "#/inbox/history", ready: `!!document.querySelector('.main.ih .ih-tab')`, act: () => wait(700) }),
    home: () => at("home", { open: go(null, { kind: "overview" }), opened: `!!document.querySelector('.gl .gl-do')`, act: () => wait(500) }),
    side: () => at("home-list", { open: go(null, { kind: "none" }), opened: `!!(${seen(".sh .ib, .col .ib")})`, act: () => wait(500) }),
    // ---- 2. Search, Vault, the model picker
    search: () => at("search", { act: (a) => search(a, "a", "Threads") }),
    searchProject: () => at("search-project", { act: async (a) => { await search(a, "a"); await click(a, seen(".spj-b")); await a.until(`!!document.querySelector('.spj-l')`, 5_000); await wait(400); } }),
    vault: () => vault("vault", async (a) => { await click(a, `document.querySelector('.vt-tab[data-tab=keys]')`); await wait(500); }),
    vaultPicked: () => vault("vault-picked", async (a, o) => {
      if (o.view === "phone") {
        await click(a, seen(".vt-led .vt-tool.vt-view"));
        await click(a, `[...document.querySelectorAll('[role=menuitem]')].find((x) => x.getClientRects().length && /^Select/.test(x.textContent.trim()))`);
        await wait(500);
      }
      // One, then the next: the list is drawn again as each is ticked.
      for (const n of [1, 2]) {
        await a.run(`(document.querySelectorAll('.vt-r .vt-ck input')[${n - 1}].click(), true)`);
        await a.until(`document.querySelectorAll('.vt-r .vt-ck input:checked').length === ${n}`, 5_000);
      }
      await a.until(`!!(${seen(".vt-bulk")})`, 10_000);
      await wait(600);
    }),
    // The effort of the model a new discussion starts on, as it comes and once a stop is chosen; a press outside closes it.
    model: (set) => composer(`model-${set ? "set" : "unset"}`, async (a) => {
      await picker(a);
      const row = `[...document.querySelectorAll('${PICK} .u-mp-row')].find((r) => r.getClientRects().length && r.querySelector('.u-mp-bar, .u-mp-bars'))`;
      if (await a.run(`!document.querySelector('${PICK} .u-mp-track') && !!(${row})`)) await click(a, `(${row}).querySelector('.u-mp-pick') ?? (${row})`);
      if (!(await a.run(`!!document.querySelector('${PICK} .u-mp-track')`))) await picker(a);
      await a.until(`!!(${seen(`${PICK} .u-mp-track`)})`, 10_000);
      if (set) await a.run(`((s) => (s[Math.min(2, s.length - 1)].click(), true))([...document.querySelectorAll('${PICK} .u-mp-stop')])`);
      await wait(600);
    }),
    // ---- 3. Settings
    themes: () => page("theme-builder", "appearance", ["builder"], { opened: `document.querySelectorAll('.ap-color .ap-chip').length > 4`, act: async (a) => { await scrolled(a, ".ap-color .ap-auto, .ap-color button.ap-chip"); } }),
    models: () => page("model-filters", "models", ["opencode"], { act: async (a) => { await click(a, named(".us-page button", "Add models")); await a.until(`!!(${seen(".am-filters button")})`, 15_000); await wait(700); } }),
    advanced: () => page("advanced", "agents", [], { opened: `!!(${seen(".us-page .us-row")})`, act: async (a) => { await scrolled(a, "#agt-adv"); await a.run(`(document.querySelector('#agt-adv')?.click(), true)`); await wait(500); await scrolled(a, "#agt-adv"); } }),
    roleAdvanced: () => at("role-advanced", { hash: "", open: go(app.ids.project, { kind: "roles", role: app.five.role }), opened: `!!(${seen(".main .adv-t")})`, act: (a) => scrolled(a, ".main .adv-t") }),
    guide: () => page("setup-guide", "integrations", ["nextcloud-talk"], { act: async (a) => {
      await a.until(`/^Nextcloud/.test(document.querySelector('.us-page #us-t')?.textContent.trim() ?? '')`, 20_000);
      await a.run(`(__pill.integrations.openSetup({ integration: 'nextcloud-talk' }), true)`);
      await a.until(`!!(${seen(".u-sheet .um-int-why-t")})`, 20_000);
      await wait(500);
      await a.run(`(${seen(".u-sheet .um-int-why-t")}.click(), true)`);
      await wait(400);
      await scrolled(a, ".u-sheet .um-int-setup-guide");
    } }),
    browsers: () => page("browser-chips", "integrations", ["your-browser"], { act: async (a) => {
      await a.until(`!!(${named(".us-page button", "Connect")}) || !!(${named(".us-page button", "Add browser")})`, 20_000);
      await a.run(`(__pill.integrations.openSetup({ integration: 'your-browser' }), true)`);
      await a.until(`!!(${seen(".u-sheet .um-int-chip")}) && !document.querySelector('.u-sheet .um-int-chips[data-wait]')`, 20_000);
      await a.run(`((c) => (c && c.click(), true))(document.querySelector('.u-sheet .um-int-chip[aria-checked=false]'))`);
      await wait(700);
    } }),
    icons: () => at("icon-picker", { act: newProject }),
    // ---- 4. Wiki and Board
    wikiEdit: () => at("wiki-edit", { open: go(app.ids.project, { kind: "wiki", slug: "harbor-notes" }), opened: `/berths/.test(document.querySelector('.wk .wk-read .wk-md')?.textContent ?? '')`, act: async (a) => {
      const edit = `[...document.querySelectorAll('.wk button, [role=menuitem], .u-menu button')].find((b) => b.getClientRects().length && /^Edit/.test((b.getAttribute('aria-label') ?? b.textContent).trim()))`;
      // A phone's bar has it in More.
      if (!(await a.run(`!!(${edit})`))) await click(a, seen(".wk .wk-more, .wk-more"));
      await click(a, edit);
      await a.until(`!!(${seen(".wk .wk-ed .wk-sg")})`, 15_000);
      await wait(700);
      await a.run(`(document.activeElement?.blur(), true)`);
    } }),
    wikiFind: () => ({ ...followups(app).wiki(), name: "wiki-find" }),
    board: () => boards("board-stream"),
    boardThread: () => boards("board-thread", async (a) => {
      await a.run(`([...document.querySelectorAll('.s10m .ab-log .ab-row:not(.reply)')].find((r) => r.querySelector('.ab-lbl'))?.click(), true)`);
      await a.until(`!!document.querySelector('.s10m .ab-insp.open .ab-meta')`, 10_000);
      await wait(700);
    }, "client"),
    // By a label pressed in a thread, where a finger finds each one.
    boardFilter: () => boards("board-filter", async (a) => {
      await a.run(`([...document.querySelectorAll('.s10m .ab-log .ab-row')].find((r) => r.querySelector('.ab-lbl')).click(), true)`);
      await click(a, seen(".s10m .ab-insp.open .ab-lbls button.ab-lbl, .s10m .ab-insp.open button.ab-lbl"));
      await a.run(`(document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })), true)`);
      await a.until(`!!(${seen(".s10m .ab-chips .ab-chip")}) && !document.querySelector('.s10m .ab-insp.open') && !!document.querySelector('.s10m .ab-log .ab-row')`, 10_000);
      await wait(700);
    }, "client"),
    boardNew: () => boards("board-new", async (a) => {
      const by = rows(a.hub, "thread").find((t) => t.project === a.five.board).id;
      // Enough above it to read back through: said once, then kept.
      if (!a.five.filled) cmd(a.hub, "board.post_many", { posts: Array.from({ length: 60 }, (_, i) => ({ channel: "qa/shots", body: `Check ${i + 1} of 60 passed.` })) }, by);
      a.five.filled = true;
      await wait(1500);
      await a.run(`(document.querySelector('.s10m .ab-logw').scrollTop = 0, true)`);
      await wait(600);
      cmd(a.hub, "board.post", { channel: "qa/shots", body: "The last check passed." }, by);
      await a.until(`!!document.querySelector('.s10m .ab-newp.show')`, 10_000);
      await wait(700);
    }),
    // ---- 6. What floats
    updating: () => at("updating", { act: async (a) => { await a.run(`(__pill.showUpdating('2026.12.31'), true)`); await a.until(`!!(${seen(".uphc")})`, 8_000); await wait(500); }, done: (a) => a.run(`(__pill.showUpdating(null), true)`) }),
    mini: () => talk("mini-activity", { act: async (a) => {
      const other = app.world.threads[1];
      await a.until(`!!__pill.the().row('thread', ${J(other)})`, 20_000);
      await a.run(`(__pill.split.detach(${J(other)}, ${J(of(other))}), __pill.split.collapse(false), __pill.split.corner('bottom-end'), true)`);
      await a.until(`!!(${seen(".map")})`, 10_000);
      await wait(700);
    }, done: (a) => a.run(`(__pill.split.dismiss(), true)`) }),
    split: () => talk("split-picker", { act: async (a) => {
      const other = app.world.threads[1];
      await a.until(`!!__pill.the().row('thread', ${J(other)})`, 20_000);
      await a.run(`(__pill.split.open(${J(other)}, ${J(of(other))}), true)`);
      await a.until(`!!(${seen(".sp-sw")})`, 20_000);
      await click(a, seen(".sp-sw"));
      await a.until(`!!(${seen(".sp-pop .sp-opt")})`, 10_000);
      // By a word, so the list is the same few whichever thread was at work last.
      await a.run(`(${seen(".sp-pop input")}.focus(), true)`);
      await a.send("Input.insertText", { text: "plan" });
      await wait(700);
    }, done: (a) => a.run(`(__pill.split.close(), true)`) }),
    dismiss: () => at("dismiss-ask", { open: go(null, { kind: "needs", ask: app.wave.pageAsk }), opened: `!!document.querySelector(${J(`.main.akv[data-ask="${app.wave.pageAsk}"]`)})`, act: async (a) => {
      await a.run(`(__pillDismiss.openDismiss({ ask: ${J(app.wave.pageAsk)}, asker: 'Hive', blocking: false, settled: false, from: null }), true)`);
      await a.until(`!!(${seen(".akd .akd-keep")})`, 10_000);
      await wait(600);
    } }),
    // Words chosen in an ask by a finger, beside whatever the system draws over them: the bar stands at the page's foot.
    selection: () => at("selection-bar", { open: go(null, { kind: "needs", ask: app.wave.pageAsk }), opened: `!!document.querySelector(${J(`.main.akv[data-ask="${app.wave.pageAsk}"]`)})`, act: async (a) => {
      await wait(500);
      for (let i = 0; i < 5 && !(await a.run(`!!(${seen(".slm .slb")})`)); i++) {
        if (!(await a.run(select(`document.querySelector('.main.akv .akv-b') ?? document.querySelector('.main.akv')`, "The pricing page")))) throw new Error("no words to choose");
        await wait(900);
      }
      await a.until(`!!(${seen(".slm .slb")})`, 5_000);
    } }),
    // A menu that is a phone's sheet: the answers an ask's row offers.
    menu: () => at("phone-menu", { open: go(null, { kind: "needs" }), opened: `!!(${seen(".main .akr-ch")})`, act: async (a) => {
      await click(a, seen(".main .akr-ch"));
      await a.until(`!!(${seen(".u-menu.u-menu-sheet")})`, 10_000);
      await wait(600);
    } }),
    // ---- 7. The file viewer
    zoomMenu: () => file("pdf", { name: "pdf-zoom", act: async (a) => { await click(a, seen(`${MAIN} .pdfe-zoom-pick`)); await a.until(`!!(${seen(".pdfe-menu")})`, 10_000); await wait(400); } }),
    // A page of the rail opened by a press, which leaves it the focus and no ring.
    railPressed: () => ({ ...f.pdfRail(), name: "pdf-rail-pressed", pressed: true, act: async (a, o) => {
      await f.pdfRail().act(a, o);
      const [x, y, w, h] = await boxed(a, ".pdfe-rail-item:nth-child(2) .pdfe-rail-page");
      await mouse(a, "mouseMoved", x + w / 2, y + h / 2);
      await mouse(a, "mousePressed", x + w / 2, y + h / 2, 1);
      await mouse(a, "mouseReleased", x + w / 2, y + h / 2);
      await a.until(`!!document.querySelector('.pdfe-rail-item:nth-child(2)[data-current]')`, 10_000);
      await wait(900);
    } }),
    /** And with the keyboard on it: its ring round the page's place, its mark at the picture's edge. */
    railKeys: () => ({ ...fives(app).railPressed(), name: "pdf-rail-keys", focus: `document.querySelector('.pdfe-rail-item[data-current] .pdfe-rail-page')` }),
    // A mark the file came with, chosen: its frame, and its few actions over it.
    ownMark: () => ({ ...file("pdf", { name: "pdf-own-mark" }), open: go(project, { kind: "deliverable", id: files.squared }), act: async (a) => {
      await click(a, seen(`${MAIN} .pdfe-toggle`));
      await a.until(`!!(${seen(".pdfe-mark")}) && !document.querySelector('.pdfe-opening')`, 45_000);
      await wait(600);
      const [x, y, w, h] = await boxed(a, ".pdfe-mark");
      await mouse(a, "mouseMoved", x + w / 2, y + h / 2);
      await mouse(a, "mousePressed", x + w / 2, y + h / 2, 1);
      await mouse(a, "mouseReleased", x + w / 2, y + h / 2);
      await a.until(`!!document.querySelector('.pdfe-mark[data-selected]')`, 10_000);
      await wait(500);
    } }),
    hiddenSlide: () => file("pptx", { name: "pptx-hidden", open: go(project, { kind: "deliverable", id: files.hidden }), act: async (a) => { await a.until(`!!(${seen(`${MAIN} .dlv-film[aria-current=true][data-hidden=true] .dlv-film-thumb`)})`, 30_000); await wait(900); } }),
    health: () => at("health", { open: go(null, { kind: "none" }), opened: `!!(${seen(".sft .hm")})`, act: async (a) => { await click(a, seen(".sft .hm")); await a.until(`!!(${seen(".hp")})`, 10_000); await wait(600); } }),
    // ---- 8. Rows
    swipedOff: () => list("row-swiped-end", (a) => row(a, ".col li.trw:has(> .ra):not(:has(> .row[aria-current]))", "left")),
    swipedOn: () => list("row-swiped-start", (a) => row(a, ".col li.trw:has(> .sw-lead):not(:has(> .row[aria-current]))", "right")),
    openRow: () => at("row-open", { open: `${go(project, { kind: "thread", id: app.wave.thread })}`, opened: `!!document.querySelector('.col li.trw > .row[aria-current]')`, act: async (a, o) => { await scrolled(a, ".col li.trw:has(> .row[aria-current])"); if (!o.finger) await hovered(a, ".col li.trw:has(> .row[aria-current])"); }, over: ".col li.trw:has(> .row[aria-current])" }),
    messages: () => talk("message-actions", { act: async (a, o) => { await wait(500); await scrolled(a, ".th .ag-tl"); if (!o.finger) await hovered(a, ".th .ag-tl"); }, over: ".th .ag-tl" }),
    outcomeHead: () => at("outcome-head", { open: outcome, opened: `!!(${seen(".s10e .omb")})`, act: () => wait(500) }),
    pickerOpen: () => composer("model-views", async (a) => { await picker(a); }),
  };
}

/** The Terminal on a real node: an app of its own, one session open in it. */
export async function openTerm({ finger, dist = "", signal = null, ...size }) {
  const why = missing();
  if (why) throw new Error(why);
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = offering(had, "terminal");
  const app = await openApp({ width: size.width, height: size.height, hover: !finger, dist, signal, webgl: true }).finally(() => { if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV; else process.env.PILL_DEMO_HUB_ENV = had; });
  let node;
  const close = app.close;
  app.close = async () => { await node?.stop?.().catch(() => {}); return close.call(app); };
  try {
    node = await liveNode(app, { env: { SHELL: "/bin/bash", PS1: "$ " } });
    cmd(app.hub, "node.remote_commands_configure", { node: node.id, enabled: true });
    app.term = { node: node.id };
    return app;
  } catch (e) {
    await app.close();
    throw e;
  }
}
export function terms(app) {
  const at = (name, more) => ({ ...HOME, name, ...more });
  /** Its one session, made the first time and gone back to after. */
  const open = async (a) => {
    await a.run(`(${WATCH}, ${KEYBOARD}, true)`);
    const { node, session } = a.term;
    await a.run(`(__pill.go({ project: null, screen: ${J({ kind: "terminal", node, ...(session ? { session } : { cwd: "~" }) })} }), true)`);
    await a.until(`/^#\\/terminal\\/[^/?]+\\/[^/?]+/.test(location.hash) && !!document.querySelector('.tm-view')`, 30_000);
    a.term.session ??= (await activeKey(a)).split("/")[1];
    await sees(a, /[$#]\s*$/m);
    if (!a.term.said) (await typeLine(a, "clear; printf 'All six checks passed.\\n'"), await sees(a, /six checks/));
    a.term.said = true;
    await a.run(`(document.activeElement?.blur(), true)`);
    await wait(500);
  };
  const deck = async (a, set) => {
    await a.until(`!!document.querySelector('.tm-foot')`, 10_000);
    if ((await a.run(`document.querySelector('.tm-foot')?.dataset.panel`)) !== "deck") await toDeck(a);
    if (set && (await a.run(`!!document.querySelector('.tm-foot [data-k="set-${set}"]')`))) await keyTap(a, `set-${set}`);
    await still(a);
    await wait(400);
  };
  const ctrl = (name, act) => at(name, { act: async (a) => { await open(a); await deck(a, "keys"); await act?.(a); await wait(400); }, done: async (a) => { if (await a.run(`!!document.querySelector('.tm-foot [data-k="ctrl"][data-mod]')`)) await keyTap(a, "ctrl"); } });
  return {
    bar: () => at("term-bar", { act: open }),
    keys: () => ctrl("term-keys"),
    held: () => ctrl("term-ctrl-next", async (a) => { await keyTap(a, "ctrl"); await a.until(`document.querySelector('.tm-foot [data-k="ctrl"]')?.dataset.mod === 'next'`, 3_000); }),
    locked: () => ctrl("term-ctrl-locked", async (a) => { await doubleTap(a, "ctrl"); await a.until(`document.querySelector('.tm-foot [data-k="ctrl"]')?.dataset.mod === 'locked'`, 3_000); }),
    tools: () => at("term-tools", { act: async (a) => { await open(a); await deck(a, "tools"); } }),
    // Its program over: Restart and Close.
    ended: () => at("term-ended", { act: async (a) => { const kept = { ...a.term }; delete a.term.session; a.term.said = true; await open(a); await typeLine(a, "exit"); await a.until(`!!(${seen(".tm-exit .tm-pill")})`, 20_000); await a.run(`(document.activeElement?.blur(), true)`); await wait(600); Object.assign(a.term, kept); } }),
  };
}

/** The pictures of the sheets, at one size: each place, and the parts of it that are shown. */
function pictures(app, v) {
  const f = fives(app), { at, keyed } = framed(v), page = { wide: ".main", pad: 0 }, loose = { wide: "", pad: 14 }, near = { wide: "", pad: 24 }, all = "phone tablet desktop";
  const rowsOf = (list, n) => `${list}:nth-child(-n+${n})`;
  return [
    ...at(all, f.inbox(), [".main .mbi-tabs", ".main .ih-tabs", ".main .aknh", rowsOf(".main li[data-ask-id]", 4)], page),
    ...at(all, f.history(), [".main.ih .ih-tabs", ".main.ih .ih-tools"], page),
    ...at("tablet desktop", f.home(), [".gl"], page),
    ...at("tablet desktop", f.side(), [".app > .sh", ".col .cl-h", ".app > .sft"], loose),
    ...at("phone desktop", f.search(), [":is(.srw, .srp) .pcm", ":is(.srw, .srp) .sfr", rowsOf(":is(.srw, .srp) .rr", 5)], loose),
    ...at("phone desktop", f.vault(), [".vt-top", ".vt-bar", ".vt-r:nth-child(-n+3)"], page),
    ...at("phone desktop", f.model(false), [".u-mp"], loose),
    ...at("phone desktop", f.model(true), [".u-mp"], loose),
    ...at("phone tablet", f.themes(), [".ap-color:nth-child(-n+4)"], page),
    ...at("phone tablet", f.models(), [".am-find", ".am-filters", ".am-tools"], near),
    ...at("phone tablet", f.roleAdvanced(), [".main .adv-t"], near),
    ...at("phone tablet", f.guide(), [".u-sheet .um-int-setup-guide"], near),
    ...at("phone tablet", f.browsers(), [".u-sheet .um-int-chips"], near),
    ...at("phone tablet", f.icons(), [".np-ik"], near),
    ...at(all, f.wikiEdit(), [".wk .wk-mdbar", ".wk .wk-acts", ".wk .wk-ed-h"], { ...page, wide: ".wk" }),
    ...at(all, f.boardThread(), [".s10m"], loose),
    ...at(all, f.boardFilter(), [".s10m .ab-bar", ".s10m .ab-chips", rowsOf(".s10m .ab-log .ab-row", 3)], page),
    ...at(all, f.boardNew(), [".s10m .ab-newp"], { wide: ".main", pad: 60 }),
    // What floats.
    ...at(all, f.updating(), [".uphc"], { wide: "body", pad: 8 }),
    ...at("tablet desktop", f.mini(), [".map"], near),
    ...at("desktop", f.split(), [".sp-pop"], near),
    // The page under it is a frame of its own, whose words the crop cannot read: far enough out to have them whole.
    ...at(all, f.dismiss(), [".akd"], { wide: "", pad: v.view === "phone" ? 24 : 56 }),
    ...at(all, f.wikiFind(), [".wk .wk-find"], near),
    ...at("phone tablet", f.selection(), [".slm .slb"], near),
    ...at(all, f.vaultPicked(), [".vt-bulk"], near),
    ...at("phone", f.menu(), [".u-menu"], loose),
    // The file viewer.
    ...at(all, f.archive(), [`${BAR}`, `${MAIN} .dlva-lhead`, `${MAIN} .dlva-list > .dlva-facts`, rowsOf(`${MAIN} .dlva-row`, 4)], { wide: MAIN, pad: 0 }),
    ...at(all, f.filter(), [".dlv-filter-pop"], loose),
    ...at("tablet desktop", f.health(), [".hp", ".app > .sft"], loose),
    ...at("phone", f.altText(), [".dlv-docalt"], near),
    ...at("tablet desktop", f.railPressed(), [rowsOf(".pdfe-rail-item", 3)], near),
    ...at("tablet desktop", f.railKeys(), [rowsOf(".pdfe-rail-item", 3)], near),
    ...at("tablet", f.zoomMenu(), [".pdfe-menu"], { wide: MAIN, pad: 24 }),
    ...at("desktop", f.zoomMenu(), [".pdfe-menu"], near),
    ...at("phone", f.pdfPages(), [".pdfe-organizer"], loose),
    ...at("phone", f.pdfForm(), [".pdfe-fsheet"], loose),
    ...at(all, f.ownMark(), [".pdfe-mark", ".pdfe-pop"], near),
    ...at(all, f.hiddenSlide(), [`${MAIN} .dlv-od-film > li:nth-child(-n+3)`], near),
    // Rows.
    ...at("phone tablet", f.swipedOff(), [".col li.trw[data-sw=open]"], near),
    ...at("phone tablet", f.swipedOn(), [".col li.trw[data-sw=open]"], near),
    ...at("desktop", f.openRow(), [".col li.trw:has(> .row[aria-current])"], near),
    ...at(all, f.messages(), [".th .ag:has(.ag-tl) .ag-tl"], { wide: ".th", pad: 40 }),
    ...at("tablet", f.outcomeHead(), [".s10e .mh.omh"], page),
    // Where the keyboard is.
    ...keyed("tablet desktop", f.side(), "icon", seen(".app > .sh .ib"), [".app > .sh"]),
    ...keyed("phone tablet", f.roleAdvanced(), "chip", seen(".main .adv-t"), [".main .adv-t"], { pad: 24 }),
    ...keyed("phone desktop", f.vault(), "vault-tab", seen(".vt-tab[aria-selected=true]"), [".vt-tabs"]),
    ...keyed(all, f.wikiEdit(), "wiki-switch", seen(".wk-sg[aria-pressed=true]"), [".wk-seg"]),
    ...keyed("phone desktop", f.search(), "search-filter", seen(".skd-k[aria-checked=true]"), [".skd"]),
    ...keyed("tablet", f.outcomeHead(), "head", seen(".s10e .mh.omh > .omc"), [".s10e .mh.omh"], { wide: ".main", pad: 0 }),
    ...keyed(all, f.altText(), "alt-text", seen(".dlv-docalt-input"), [".dlv-docalt"], { pad: 24 }),
  ];
}
function terminal(app, v) {
  const f = terms(app), { at, keyed } = framed(v), foot = [".tm-foot"], pane = { wide: ".tm-host", pad: 0 }, both = "phone tablet";
  return [
    ...at(both, f.bar(), [".u-bar", ".tm-foot"], pane),
    ...at(both, f.keys(), foot, pane),
    ...at(both, f.held(), foot, pane),
    ...at(both, f.locked(), foot, pane),
    ...at(both, f.tools(), foot, pane),
    ...at(both, f.ended(), [".tm-exit"], { wide: "", pad: 24 }),
    ...keyed(both, f.keys(), "terminal-key", seen('.tm-foot .tm-key[data-k="esc"], .tm-foot .tm-key:not([data-mod], [aria-selected=true])'), foot, pane),
  ];
}

/** What each picture is of, on a sheet. */
const SAYS = {
  inbox: "Inbox", "inbox-history": "Inbox history", home: "Home", "home-list": "The sidebar's buttons",
  search: "Search, Threads chosen", vault: "Vault, Keys chosen", "model-unset": "The model picker", "model-set": "The model picker, an effort chosen",
  "theme-builder": "A theme's chips", "model-filters": "Add models, its filters", "role-advanced": "A role's Advanced", "setup-guide": "An integration's guide", "browser-chips": "Add a browser", "icon-picker": "A project's icon",
  "wiki-edit": "Wiki, editing a doc", "board-thread": "Board, a thread open", "board-filter": "Board, filtered", "board-new": "Board, new messages",
  "term-bar": "Terminal", "term-keys": "Its keys", "term-ctrl-next": "Ctrl, for the next key", "term-ctrl-locked": "Ctrl, locked", "term-tools": "Its tools", "term-ended": "Ended",
  updating: "Updating", "mini-activity": "Mini activity", "split-picker": "The split's picker", "dismiss-ask": "Dismiss ask", "wiki-find": "Wiki, Find", "selection-bar": "Words chosen in an ask", "vault-picked": "Vault, two chosen", "phone-menu": "A menu",
  "archive-list": "An archive", "xlsx-filter": "Excel, a column's filter", health: "Health, something wrong", "docx-alt": "Word, a picture's alt text", "pdf-rail-pressed": "PDF, a page pressed in the rail", "pdf-rail-keys": "PDF, the keyboard on that page", "pdf-zoom": "PDF, zoom", "pdf-pages": "PDF, its pages", "pdf-form": "PDF, a form's field", "pdf-own-mark": "PDF, a mark of the file's chosen", "pptx-hidden": "PowerPoint, a hidden slide open",
  "row-swiped-end": "Swiped left", "row-swiped-start": "Swiped right", "row-open": "The open row", "message-actions": "A reply's actions", "outcome-head": "An outcome's head",
  "keys-icon": "An icon button", "keys-chip": "A chip", "keys-vault-tab": "A Vault tab", "keys-wiki-switch": "The Wiki's switch", "keys-search-filter": "Search's filter", "keys-head": "An outcome's Copy", "keys-alt-text": "Alt text, being typed", "keys-terminal-key": "A Terminal key",
};
const COUNTED = (result) => {
  const { same, rounded } = result, whole = same.length + rounded.length;
  return `${same.length} of ${whole} pairs are the same, pixel for pixel.${rounded.length ? ` In the other ${rounded.length}, at most ${Math.max(...rounded.map((x) => x.pixels + x.moving))} pixels are up to ${Math.max(...rounded.map((x) => x.steps))} of 255 steps lighter or darker.` : ""}`;
};
function deck(result) {
  const taken = (scene, view) => result.taken.some((x) => x.scene === scene && x.view === view);
  const modes = MODES.map((mode) => [mode, mode === "ink" ? "dark" : "light"]), group = (view, scenes, mode, words = "") => ({ head: `${PLACE[view]}${words}`, view, mode, scenes });
  // Each size shows what it has of a sheet's places.
  const rowsFor = (scenes, mode, words = "") => ["phone", "tablet", "desktop"].map((view) => group(view, scenes.filter((x) => taken(x, view)), mode, words)).filter((g) => g.scenes.length);
  const both = (scenes) => modes.flatMap(([mode, word]) => rowsFor(scenes, mode, `, ${word}`));
  const apart = (n, title, scenes) => modes.map(([mode, word]) => ({ name: `${n}-${word}`, title: `High Contrast, ${word}: ${title}`, rows: rowsFor(scenes, mode) }));
  return [
    ...apart(1, "Inbox and Home", ["inbox", "inbox-history", "home", "home-list"]),
    ...apart(2, "Search, Vault and the model picker", ["search", "vault", "model-unset", "model-set"]),
    ...apart(3, "Settings", ["theme-builder", "model-filters", "role-advanced", "setup-guide", "browser-chips", "icon-picker"]),
    ...apart(4, "Wiki and Board", ["wiki-edit", "board-thread", "board-filter", "board-new"]),
    ...apart(5, "Terminal", ["term-bar", "term-keys", "term-ctrl-next", "term-ctrl-locked", "term-tools", "term-ended"]),
    { name: "6", title: "High Contrast: what floats", rows: both(["updating", "mini-activity", "split-picker", "dismiss-ask", "wiki-find", "selection-bar", "vault-picked", "phone-menu"]) },
    ...apart(7, "the file viewer", ["archive-list", "xlsx-filter", "health", "docx-alt", "pdf-rail-pressed", "pdf-rail-keys", "pdf-zoom", "pdf-pages", "pdf-form", "pdf-own-mark", "pptx-hidden"]),
    { name: "8", title: "High Contrast: rows", rows: both(["row-swiped-end", "row-swiped-start", "row-open", "message-actions", "outcome-head"]) },
    { name: "9", title: "High Contrast: where the keyboard is", rows: both(Object.keys(SAYS).filter((k) => k.startsWith("keys-"))) },
    { name: "10", title: "With High Contrast off, Dark and Light: nothing changes", normal: true, foot: COUNTED(result), rows: both(["inbox", "home-list", "vault", "model-set", "setup-guide", "wiki-edit", "term-keys", "dismiss-ask", "pdf-own-mark", "message-actions"]) },
  ];
}

async function main() {
  const out = resolve(process.argv[2] ?? "high-contrast-wave5-shots"), older = process.argv[3], part = process.env.PART ?? "";
  mkdirSync(out, { recursive: true });
  let result;
  if (process.env.MERGE) {
    result = { taken: [], same: [], rounded: [], meant: [], failed: [] };
    for (const from of process.env.MERGE.split(",").map((p) => resolve(p))) {
      for (const f of readdirSync(from).filter((n) => /\.png$/.test(n) && !/^sheet-/.test(n))) cpSync(join(from, f), join(out, f));
      const one = JSON.parse(readFileSync(join(from, "result.json"), "utf8"));
      for (const k of Object.keys(result)) result[k].push(...one[k]);
    }
  } else if (process.env.SHEETS === "only") result = JSON.parse(readFileSync(join(out, "result.json"), "utf8"));
  else {
    const none = { taken: [], same: [], rounded: [], meant: [], failed: [] };
    const app = part === "terminal" ? none : await take(out, older, { wave: 5, open: openFive, of: pictures });
    const views = process.env.VIEWS;
    process.env.VIEWS = (views ?? "phone,tablet").split(",").filter((v) => v === "phone" || v === "tablet").join(",");
    const term = part === "app" ? none : await take(out, older, { wave: 5, open: openTerm, of: terminal });
    if (views === undefined) delete process.env.VIEWS; else process.env.VIEWS = views;
    result = Object.fromEntries(Object.keys(none).map((k) => [k, [...app[k], ...term[k]]]));
  }
  writeFileSync(join(out, "result.json"), J(result, null, 1));
  if (process.env.SHEETS !== "none") await sheets(out, result, { deck, says: SAYS });
  console.log(`High Contrast off: ${COUNTED(result)} ${result.taken.length} pairs taken, ${result.failed.length} failed`);
  for (const m of result.failed) console.log(`FAIL ${m}`);
  process.exit(result.failed.length ? 1 : 0);
}
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await main();
