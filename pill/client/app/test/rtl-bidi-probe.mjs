// The live half of rtl-bidi-chevrons.test.mjs (itm_01MADYCBPSW7G1PF692D8NJ60M, waves/active #48844), and the pages
// rtl-bidi-shots.mjs pictures: the real app on the demo hub (`openApp`, the realistic seed), with a wiki page of
// English sentences, an inline code span and a fenced block, in a headless Chrome.
//
//   marks   Every sprite chevron, Back and Forward on the page (deliverables aside), measured left to right and then
//           right to left on the same page: where its tip points, from its glyph swapped for a dot at its tip and
//           then at its middle (so a mark's own transform, its svg's, its `<use>`'s and any ancestor's all count).
//           Right to left it points the mirror of its left-to-right way: a closed fold left, an open one still down,
//           Back right; turned twice it would point as left to right and is failed. A row whose chevron's ink a
//           `<use>` translate draws onto the column's end edge keeps that edge: its ink as far from the row's left
//           right to left as from its right left to right.
//   words   Mixed labels right to left: their characters in their own order (the first left of the last), their
//           line never turned (its own direction still rtl), and who asked ("Cobalt, Hive") in that order.
//   panes   A page's own side padding (`.app > .main`) mirrored: what it keeps left to right on its left it keeps right to
//           left on its right, and its end the same (a physical `padding-right` left beside the pane's logical start would
//           put a row on the window's edge).
//   own     Words that may be cut, each written its own way (`dir="auto"`): a cut one shows its first letters and is cut
//           at its own end, one that fits stands on its box's start edge right to left, its characters in their order.
//   sides   A sheet's head and body, a table's cells: the room each keeps at its start and its end, mirrored as a page's is.
//   stand   A box no wider than its words, on its row's own start edge either way the words run.
//   ends    Every line of Latin words under a part, whatever its class: opened on its first character and closed by its last
//           ("Waiting for scan…", never "…Waiting for scan"), a paragraph's last line on the page's start edge.
//   comma   Agent Activity's second line: the comma before its time drawn by the words it follows, so it is cut with them,
//           and gone with the time on a long swipe left.
//   todo    A to-do list's boxes: in one column on the list's start edge right to left, English and Arabic items alike, as
//           high in their line and as near their words as left to right.
//   fit     A chart's own numbers inside its plot, never run off the page's edge ("$40" cut to "40").
//   prose   A wiki doc's blocks right to left: an English sentence ends at its full stop, an Arabic one reads right to
//           left, every one from the page's start edge.
//   code    A fenced block's lines and an inline code span left to right, the prose and the block's header right
//           to left.
//   shadow  A turn's changes drawn by @pierre/diffs: inside its shadow root (where the page's sheets never reach) the
//           code left to right, adopted from md/pierre.ts's SHADOW_CODE_LTR; a review note slotted into the lines
//           (`.chg .pzn`) right to left again.

import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { CODE as TG_CODE, PASSWORD, PHONE, SHEET, field, offerInAppLogin, openSheet, passwordField, press, sheetText, telegramNode, type, typePassword, until } from "./integrations-telegram-live.mjs";
import { rows } from "./deliverables-seed.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
const J = JSON.stringify;
export const wait = (ms) => new Promise((r) => setTimeout(r, ms));
export const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());

export const VIEWS = [
  { name: "desktop", width: 1440, height: 900, finger: false },
  { name: "tablet", width: 834, height: 1194, finger: true },
  { name: "phone", width: 390, height: 844, finger: true },
];
export const MODES = [
  ["dark", "ink"],
  ["light", "paper"],
];
const COARSE = [
  { name: "hover", value: "none" },
  { name: "pointer", value: "coarse" },
  { name: "any-hover", value: "none" },
  { name: "any-pointer", value: "coarse" },
];
const FINE = [
  { name: "hover", value: "hover" },
  { name: "pointer", value: "fine" },
  { name: "any-hover", value: "hover" },
  { name: "any-pointer", value: "fine" },
];

/** The wiki page the code probe and the pictures read: English sentences, an inline span, a fenced block. */
export const CODE_SLUG = "rtl/code-and-words";
const CODE_BODY = [
  "## Rolling back",
  "",
  "Run `npm run build` once, then deploy v2.4.1 to 3 machines. Each step takes 8 s.",
  "",
  "```ts",
  "const total = items.filter((x) => x.ok).length; // 14 of 20",
  "export function rollback(id: string): Promise<void> {",
  "  return hub.cmd(\"job.stop\", { id, at: Date.now() });",
  "}",
  "```",
  "",
  "Ask @sam_example or call +14155550100 if it fails.",
  "",
  "- Keep 2 machines on v2.4.0.",
  "- Is the edge back? Then stop.",
  "",
  "| Step | Note |",
  "| --- | --- |",
  "| Roll back | Takes 8 s. |",
  "",
  "Before the next one:",
  "",
  "- [x] Drain the edge first.",
  "- [ ] Is the queue empty? Then roll.",
  "- [ ] \u0634\u063a\u0651\u0644 \u0627\u0644\u0623\u0645\u0631 build \u0645\u0631\u0629 \u0648\u0627\u062d\u062f\u0629.",
  "",
  "And after it:",
  "",
  "- [ ] Tell the team it is done.",
  "",
  "- [x] Close PR 42.",
  "",
  "\u0634\u063a\u0651\u0644 \u0627\u0644\u0623\u0645\u0631 build \u0645\u0631\u0629 \u0648\u0627\u062d\u062f\u0629.",
].join("\n");

/** A board channel whose name is longer than the tree's column and whose topic is longer than any frame's line, and a task
 *  on it with words under its title: what the realistic seed's short ones never show cut. */
const BOARD_CHANNEL = "waves/incident-response-and-follow-ups";
const BOARD_TOPIC = "Active waves: who holds each file, what merges next, and the step each one is on, from the first draft to the merge. Read it before you start, and say here what you take, so that no two agents ever change one file at once.";
const BOARD_TASK = "Roll back the edge, then tell 3 teams.\nRun `npm run build` once. Ask #dev/hub.";

/** Nothing read yet on this device (src/seen.ts): a fresh profile otherwise takes all that is older than its first load
 * as read, so the sidebar's unread count was drawn only when a seeded thread happened to be told after it. */
const UNREAD = `try { localStorage.setItem('pill.seen.threads', '{"base":0,"at":{}}'); } catch {}`;

/** Waits for the seed to come to rest: every realistic thread's first turn told, and `thread`'s own (a lean one, which
 * that line does not count). Until then rows sit under Working, and a thread may hold no changes yet. */
export async function settled(app, thread, { ms = 240_000, signal = null } = {}) {
  const end = Date.now() + ms;
  const told = () => {
    const t = rows(app.hub, "thread").find((x) => x.id === thread);
    return !!t?.last_turn && !t.turn;
  };
  for (;;) {
    // First: an abort stops the hub `told` asks, whose error would hide why.
    signal?.throwIfAborted();
    if (app.demoLog().includes("realistic: settled") && told()) return;
    if (Date.now() > end) throw new Error(`the seed did not settle in ${ms / 1000} s: ${app.demoLog().slice(-1500)}`);
    await wait(500);
  }
}

/** A hub on the Redpill track (Inbox History, Telegram's sign-in), told to offer the vault's managers too. */
const OFFERS = JSON.stringify({ PILL_HUB_REDPILL: "1", PILL_HUB_FEATURES: "vault_sync_ui" });

/** The app, seeded at production density and at rest, every thread unread, plus the code page. `telegram`: with a machine
 * that can sign in to Telegram. `signal`: a test's own (`openApp`'s). */
export async function openSeeded({ telegram = false, signal = null } = {}) {
  const had = process.env.PILL_DEMO_HUB_ENV;
  if (telegram) offerInAppLogin();
  else process.env.PILL_DEMO_HUB_ENV = OFFERS;
  let app;
  try {
    app = await openApp({ realistic: true, signal });
  } finally {
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
  // A profile with no read marks takes what is older than its first load as read (src/seen.ts), so the sidebar's unread
  // count would hang on whether the seed's threads told their first turns before or after it: every thread unread, as
  // demo/realistic.mjs says to, from a page loaded anew.
  await app.run(`(localStorage.setItem('pill.seen.threads', '{"base":0,"at":{}}'), window.__rtlOld = true, true)`);
  await app.send("Page.reload");
  await app.until(`!window.__rtlOld && typeof __pill !== 'undefined'`, 30_000);
  let node = null;
  if (telegram) {
    try {
      node = await telegramNode(app);
    } catch (e) {
      await app.close?.();
      throw e;
    }
  }
  const project = app.world.projects[0];
  // The lean seed's first thread: a turn's changes, three files (gateway/gateway.yaml among them).
  const thread = app.world.threads[0];
  try {
    await settled(app, thread, { signal });
    // A new document: an address that differs by its hash alone (`at`) loads none, and the marks are read as one starts.
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: UNREAD });
    await app.run("window.__before = true");
    await app.send("Page.reload");
    await app.until(`!window.__before && typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
  } catch (e) {
    await node?.stop?.();
    await app.close?.();
    throw e;
  }
  try {
    cmd(app.hub, "wiki.write", { project, slug: CODE_SLUG, title: "Code and words", summary: "Rolling back in 3 steps.", body: CODE_BODY, expected_version: 0, change_summary: "New doc" });
  } catch (e) {
    console.log(`note: the code page was not written: ${String(e.message ?? e).slice(0, 200)}`);
  }
  let post = null;
  try {
    cmd(app.hub, "board.create_channel", { project, path: BOARD_CHANNEL, topic: BOARD_TOPIC });
    post = cmd(app.hub, "board.task_create", { project, channel: BOARD_CHANNEL, text: BOARD_TASK, labels: { kind: "feature" } })?.result?.output?.board?.seq ?? null;
  } catch (e) {
    console.log(`note: the board's channel was not made: ${String(e.message ?? e).slice(0, 200)}`);
  }
  // A task of this project's under an outcome, for that page's address: its pane keeps 16px at its start and none at its end.
  const item = rows(app.hub, "item").find((i) => i.project === project && i.outcome);
  const task = item ? `/p/${encodeURIComponent(project)}/o/${encodeURIComponent(item.outcome)}/i/${encodeURIComponent(item.id)}` : null;
  return { app, project, thread, task, post, node };
}

async function openCodePage(app) {
  if (await app.until(`!!document.querySelector('.pz-w [data-markdown=code-block] pre')`, 8_000).then(() => true, () => false)) return;
  const all = `[...document.querySelectorAll('.wk .wk-bar .u-cr-a, button')].find((e) => /All docs/.test(e.textContent) && e.getClientRects().length)`;
  if (await app.run(`!!(${all})`)) await app.run(`(${all}).click(), true`);
  const row = `[...document.querySelectorAll('.wk-row, .wkm-pl, a, button')].find((e) => e.textContent.trim() === 'Code and words' && e.getClientRects().length)`;
  // Its folder ("Rtl") folded: opened first.
  const folder = `[...document.querySelectorAll('.wk-row, button')].find((e) => e.textContent.trim() === 'Rtl' && e.getClientRects().length)`;
  await app.until(`!!(${row}) || !!(${folder})`, 20_000);
  if (!(await app.run(`!!(${row})`))) await app.run(`(${folder}).click(), true`);
  await app.until(`!!(${row})`, 10_000);
  await app.run(`(${row}).click(), true`);
  await app.until(`!!document.querySelector('.pz-w [data-markdown=code-block] pre')`, 20_000);
}

export async function at(app, view, mode, hash) {
  await app.send("Emulation.setTouchEmulationEnabled", view.finger ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await app.send("Emulation.setEmulatedMedia", { features: view.finger ? COARSE : FINE });
  await app.send("Emulation.setDeviceMetricsOverride", { width: view.width, height: view.height, deviceScaleFactor: 2, mobile: view.width <= 600 });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#${hash}` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await wait(1200);
}

export const setDir = (app, rtl) => app.run(`(${rtl ? "document.documentElement.dir = 'rtl'" : "document.documentElement.removeAttribute('dir')"}, true)`);

/** What the thread's page holds instead of its changes, and what its machine answers when asked for them now. */
const changesNow = (app, thread) =>
  app
    .run(`(async () => {
      const t = __pill.the().row('thread', ${J(thread)});
      const c = document.querySelector('.th .chg');
      const asked = await Promise.race([
        __pill.the().changes(${J(thread)}).then((g) => g.files.length + ' files', (e) => String(e?.message ?? e)),
        new Promise((r) => setTimeout(() => r('no answer in 5 s'), 5000)),
      ]);
      return { turn: !!t?.turn, told: !!t?.last_turn, card: c?.querySelector('.chh')?.textContent ?? null, files: c?.querySelectorAll('.pzfl > .pz-d').length ?? 0, asked };
    })()`)
    .catch((e) => String(e?.message ?? e));
/** A turn's changes with a review note on a changed line: its first file opened to its patch in diffs' shadow root. */
const NOTE = "Check this range against the edge before 14 shards move.";
export async function openChanges(app, project, thread) {
  await app.run(`(__pill.drafts.note(${J(thread)}, ${J(NOTE)}, { path: "gateway/gateway.yaml", line: 4 }), __pill.go({ project: ${J(project)}, screen: { kind: "thread", id: ${J(thread)} } }), true)`);
  await app.until(`document.querySelectorAll('.th .chg .pzfl > .pz-d').length === 3`, 20_000).catch(async (e) => {
    // What was waited for first: a failure is said cut short (`runProbes`), and the machine's answer may be long.
    throw new Error(`${e.message}; now ${J(await changesNow(app, thread))}`);
  });
  const row = `document.querySelector('.th .chg .pzfl > .pz-d:first-child')`;
  await app.run(`(() => { const b = ${row}.querySelector('.cfx'); if (b.getAttribute('aria-expanded') !== 'true') b.click(); return true; })()`);
  await app.until(`!!${row}.querySelector('diffs-container [data-annotation-slot] .pzn') && !!${row}.querySelector('diffs-container')?.shadowRoot?.querySelector('pre [data-code], pre[data-overflow] [data-line]')`, 20_000);
}

/** Marks a sheet of their own turns right to left (an update's fold, a detail page's row), in the app's own styles: the
 * seed draws neither, so their markup (Updates.tsx, DetailParts.tsx) is put on the page. The open fold points down. */
async function ownMarks(app) {
  await dropOwnMarks(app);
  await app.run(`(() => {
    const chev = (c) => '<svg class="ic s ' + c + '" data-turns viewBox="0 0 24 24"><use href="#i-chev"></use></svg>';
    const fold = (open) => '<details class="pfn-g upw-c"' + (open ? ' open' : '') + '><summary>' + chev('pfn-cv') + '</summary></details>';
    const d = document.createElement('div');
    d.className = 'plc';
    d.dataset.rtlProbe = 'own-marks';
    d.style.cssText = 'position:fixed;inset:100px auto auto 100px;z-index:9999;width:320px';
    d.innerHTML = '<section class="upw own-mark">' + fold(false) + '</section><section class="upw">' + fold(true) + '</section><div class="nvc own-mark"><button type="button" class="an c1 ang nvr"><span class="nvn">Row</span>' + chev('nvv') + '</button></div>';
    document.body.append(d);
    return true;
  })()`);
}

/** Takes them off the page again: the pages read after it are the app's alone. */
const dropOwnMarks = (app) => app.run(`(document.querySelectorAll('[data-rtl-probe]').forEach((e) => e.remove()), true)`);

/** Pre-approve, a name typed with no number: what that means is said under it. */
async function openPreapprove(app) {
  if (!(await app.run(`!!document.querySelector('.apd form.apf')`))) {
    await app.run(`([...document.querySelectorAll('.apreb')].find((b) => b.getClientRects().length).click(), true)`);
    await app.until(`!!document.querySelector('.apd form.apf input[name=name]')`, 10_000);
  }
  await app.run(`(() => { const i = document.querySelector('.apd form.apf input[name=name]'); i.value = 'Sam'; i.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
  await app.until(`!!document.querySelector('.apd .asafe')`, 5_000);
}
async function closePreapprove(app) {
  await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await app.until(`!document.querySelector('.apd form.apf')`, 5_000);
}

/** Settings' Vault, its first page's Connect pressed: the managers to pick from, each row ending in a chevron. */
async function openVaultWizard(app) {
  if (await app.run(`!!document.querySelector('.u-sheet .vt-pv-go')`)) return;
  await app.until(`!!document.querySelector('.vt-strip[data-vault=connect] .vt-strip-b')`, 20_000);
  await app.run(`(document.querySelector('.vt-strip[data-vault=connect] .vt-strip-b').click(), true)`);
  await app.until(`!!document.querySelector('.u-sheet .vt-pv-go')`, 10_000);
}
/** Closes the sheet a scene opened, so the next page has none over it. */
async function closeSheet(app) {
  await app.run(`(${SHEET}?.querySelector('.u-sheet-x')?.click(), true)`);
  await app.until(`!document.querySelector('.u-sheet')`, 5_000);
}
/** Telegram's page as it stands before a sign-in, its setup's steps unfolded. */
async function openTelegramPage(app) {
  await app.until(`!!document.querySelector('.us-page .um-int-setup-guide-x')`, 20_000);
  await app.run(`(document.querySelector('.us-page .um-int-setup-guide-x').open = true, true)`);
}
/** Telegram's sheet on the machine, at one step of its sign-in: each comes to as a member does, on the real node. */
const TELEGRAM_AT = {
  /** The code to scan, with the way to it on the phone. It waits for its scan the whole scene. */
  async steps(app) {
    await press(app, /^QR code$/);
    await press(app, /^Show a QR code$/);
    await app.until(`!!document.querySelector('.um-int-tg-path .u-ic') && !!document.querySelector('.um-int-qr svg')`, 60_000);
  },
  async stopped(app) {
    await TELEGRAM_AT.steps(app);
    await wait(600); // past the other half of a double press
    await press(app, /^Stop waiting$/);
    await app.until(`!!document.querySelector('.um-int-status')`, 10_000);
  },
  /** Signed in: its profile to name, and who may use it. */
  async named(app, node) {
    node.scenario({ qr: ["approve"], ttl: 300 });
    await TELEGRAM_AT.steps(app);
    node.scan();
    if (!(await until(async () => /Profile name/.test(await sheetText(app)), 60_000))) throw new Error(`not signed in: ${await sheetText(app)}`);
  },
  /** Its page, connected. */
  async connected(app, node) {
    await TELEGRAM_AT.named(app, node);
    await press(app, /^Done$/);
    await app.until(`!document.querySelector('.u-sheet') && !!document.querySelector('.us-page #int-health')`, 20_000);
  },
  /** The pasted session, over the way back. */
  async back(app) {
    await press(app, /^Use a session string instead$/);
    await app.until(`!!document.querySelector('.um-int-way[data-back] > .u-ic')`, 10_000);
  },
  /** The number, sent with nothing typed: why not, under its field. */
  async phone(app) {
    await press(app, /^Phone & code$/);
    await press(app, /^Send code$/);
    await app.until(`!!${SHEET}.querySelector('.u-field[data-state=error] .u-field-h')`, 10_000);
  },
  async code(app) {
    await press(app, /^Phone & code$/);
    await type(app, "Phone number", PHONE);
    await press(app, /^Send code$/);
    if (!(await until(() => field(app, "Code"), 60_000))) throw new Error(`no code asked for: ${await sheetText(app)}`);
  },
  /** The account's cloud password, a wrong one answered. */
  async password(app) {
    await TELEGRAM_AT.code(app);
    await type(app, "Code", TG_CODE);
    await press(app, /^Continue$/);
    await until(() => passwordField(app), 30_000);
    await typePassword(app, "a wrong one");
    await press(app, /^Continue$/);
    if (!(await until(async () => /not right/.test(await sheetText(app)), 30_000))) throw new Error(`no wrong password said: ${await sheetText(app)}`);
  },
};
const openTelegram = (node, step) => async (app) => {
  if (await app.run(`!!${SHEET}`)) await closeSheet(app);
  node.scenario({ qr: ["approve"], ttl: 300, phone: "15555550100", code: TG_CODE, password: PASSWORD, hint: "my dog", delivery: "SentCodeTypeApp" });
  await openSheet(app, { node: node.id });
  await TELEGRAM_AT[step](app, node);
};
/** Takes back what a finished sign-in made, so the next scene starts with none. */
async function forgetTelegram(app) {
  if (await app.run(`!!${SHEET}`)) await closeSheet(app);
  for (const p of rows(app.hub, "integration_profile").filter((x) => x.integration_id === "telegram")) cmd(app.hub, "integration.profile_remove", { profile: p.id });
  for (const c of rows(app.hub, "integration_connection").filter((x) => x.integration_id === "telegram")) cmd(app.hub, "integration.disconnect", { connection: c.id });
}

/** The code page at its table and its to-do lists, under the first screen's words. */
async function openLists(app) {
  await openCodePage(app);
  await app.run(`(document.querySelector('.wk-md .pz-tw').scrollIntoView({ block: 'start' }), true)`);
}

/** A thread's last words, told by its machine: its preview, and when it last moved. */
async function tell(app, thread, line) {
  const said = await fetch(`http://127.0.0.1:${app.port}/__demo/say`, { method: "POST", body: J({ thread, entries: [{ kind: "text", text: line }] }) }).then((r) => r.json());
  if (!said.ok) throw new Error(`nothing said in ${thread}: ${J(said)}`);
}

/** Home's threads, one for each way a preview's words may start: long and English (cut), Arabic, and opened by a mark. */
const HOME_THREADS = [
  ["Who signs off each release, and what has to be green before the next one goes out to every machine in the fleet?", "Batching these saves a round trip on every page load, so the list opens at once; the slow path stays only for the first visit, and the numbers from the last three nightly test requests."],
  ["\u062e\u0637\u0629 \u0627\u0644\u0625\u0637\u0644\u0627\u0642", "\u0634\u063a\u0651\u0644 \u0627\u0644\u0623\u0645\u0631 build \u0645\u0631\u0629 \u0648\u0627\u062d\u062f\u0629."],
  ["(Draft) Is the edge back?", "(3 of 4 done) Ask again at 9."],
];
async function openHome(app) {
  // A phone's Home lists its threads in rows of its own, with no preview.
  if (await app.run(`!!document.querySelector('.phn')`)) return;
  const top = () => app.run(`(document.querySelector('.ht-h')?.scrollIntoView({ block: 'start' }), true)`);
  const drawn = `(() => { const said = [...document.querySelectorAll('.htr .ht-line')].map((e) => e.textContent); return ${J(HOME_THREADS.map(([, line]) => line.slice(0, 12)))}.every((w) => said.some((x) => x.startsWith(w))); })()`;
  await app.until(`!!document.querySelector('.htr')`, 20_000);
  if (await app.run(drawn)) return top();
  for (const [title, line] of HOME_THREADS) {
    let id = rows(app.hub, "thread").find((t) => t.title === title)?.id;
    if (!id) {
      const made = await app.run(`(async () => { const p = __pill.the(), id = p.newId('thr_'); const a = await p.send('thread.create', { id, title: ${J(title)} }).answer; return { ...a, id }; })()`);
      if (made?.ok === false) throw new Error(`no thread at Home: ${J(made)}`);
      id = made.id;
    }
    await tell(app, id, line);
  }
  await app.until(drawn, 20_000);
  await top();
}

/** Agent Activity with a discussion Pill opened, its title longer than the desktop's wide column: the seed opens none. */
const AGENT_TITLE = "Reliability and incident response: who takes the next roll, when it starts, which three machines move first, who says that the edge is back, and what each team has to hear before the old version goes away?";
/** And two an agent opened: from a project's thread, its role and title longer than a phone's line, and from one of Home's
 *  titled in Arabic, with no role before it. */
const AGENT_FROM = ["Checkout redesign: the address form, the saved cards and the receipts we send after", "\u062e\u0637\u0629 \u0627\u0644\u0641\u0631\u064a\u0642"];
async function openAgents(app, project) {
  const there = `[${J(AGENT_TITLE)}, ...${J(AGENT_FROM)}].every((w) => [...document.querySelectorAll('.ags *')].some((e) => !e.childElementCount && e.textContent.includes(w)))`;
  await wait(600);
  if (await app.run(there)) return;
  const make = async (title, more) => {
    const made = await app.run(`(async () => { const p = __pill.the(), id = p.newId('thr_'); const a = await p.send('thread.create', { id, title: ${J(title)}, ...${J(more)} }).answer; return { ...a, id }; })()`);
    if (made?.ok === false) throw new Error(`no discussion to list: ${J(made)}`);
    return made.id;
  };
  await make(AGENT_TITLE, { project, origin: { kind: "hub", why: "Stale work to look at" } });
  for (const [i, title] of AGENT_FROM.entries()) {
    const from = await make(title, i === 0 ? { project } : {});
    await tell(app, await make(`Second look ${i + 1}`, { project, origin: { kind: "thread", thread: from } }), "Looked again.");
  }
  await app.until(there, 15_000);
}

/** Inbox History, its list refused as it is read again: "Not updated" and why, longer than the tabs' line leaves room for. */
const STALE_WHY = "The hub is reading too many lists at once, so this one waits its turn. What you see is from the last time it was read, a few minutes ago; press Retry to ask for it again.";
async function openStaleHistory(app) {
  if (await app.run(`!!document.querySelector('.main.ih .ih-retry')`)) return;
  // Come to inside the app, an ask opened and left again: the list is drawn from what was kept, and read again.
  await app.run(`(window.__pill.go({ project: null, screen: { kind: 'needs' } }), true)`);
  await app.until(`!document.querySelector('.main.ih')`, 10_000);
  await wait(400);
  await app.run(`(window.__pill.go({ project: null, screen: { kind: 'needs', history: true } }), true)`);
  await app.until(`document.querySelector('.main.ih #ih-list') && document.querySelector('.main.ih #ih-list').getAttribute('aria-busy') !== 'true'`, 20_000);
  const ask = `document.querySelector('.main.ih .ih-row[data-kind="ask"]')`;
  await app.until(`!!${ask}`, 20_000);
  await app.run(`(${ask}.click(), true)`);
  await app.until(`location.hash.includes('/inbox/ask_') && !document.querySelector('.main.ih')`, 10_000);
  await wait(500);
  await app.run(`(() => { const e = window.__pill.the(), own = e.read; window.__rtlUp = () => (e.read = own); e.read = (n, ...a) => (n === 'inbox.history' ? Promise.reject(new Error(${J(STALE_WHY)})) : own.call(e, n, ...a)); return true; })()`);
  await app.run(`(history.back(), true)`);
  await app.until(`!!document.querySelector('.main.ih .ih-retry')`, 10_000).catch(async () => {
    throw new Error(`the refused list says no Retry: ${await app.run(`location.hash + ' ' + (document.querySelector('.main.ih')?.innerText ?? 'no list').replace(/\\s+/g, ' ').slice(0, 160)`)}`);
  });
}
const closeStaleHistory = (app) => app.run(`(window.__rtlUp?.(), true)`);

async function openAsk(app) {
  await app.run(`(document.querySelector('.akr[data-ask], .akr .ar[data-ask], .mbi-face[data-ask], .mbi-r .mbi-face').click(), true)`);
  await app.until(`!!document.querySelector('.akv-t')`, 20_000);
}

/** In the page: each page pane's side padding as drawn. */
const PANES = `[...document.querySelectorAll('.app > .main')].filter((m) => m.getClientRects().length).map((m) => { const c = getComputedStyle(m); return { name: 'the pane .' + [...m.classList].join('.'), left: parseFloat(c.paddingLeft), right: parseFloat(c.paddingRight) }; })`;
/** In the page: the side padding of every part these name. */
const SIDES = (sels) => `${J(sels)}.flatMap((sel) => [...document.querySelectorAll(sel)].filter((m) => m.getClientRects().length).map((m) => { const c = getComputedStyle(m); return { name: sel, left: parseFloat(c.paddingLeft), right: parseFloat(c.paddingRight) }; }))`;
/** Right to left against left to right: each pane's, or part's, start and end padding on the other side. */
export function comparePanes(ltr, rtl, where) {
  const bad = [];
  if (ltr.length !== rtl.length) bad.push(`${where}: ${ltr.length} panes or parts left to right, ${rtl.length} right to left`);
  rtl.forEach((r, i) => {
    const l = ltr[i];
    if (l && (Math.abs(r.right - l.left) > 0.5 || Math.abs(r.left - l.right) > 0.5)) bad.push(`${where}: ${r.name} keeps ${r.left} and ${r.right} right to left (left, right), ${l.left} and ${l.right} left to right: not mirrored`);
  });
  return bad;
}

/** A sheet's head and body, and its title over the body's start. */
const SHEET_PARTS = { sides: [".u-sheet-h", ".u-sheet-b"], own: [".u-sheet-h > h2"] };

/** What an overview's rows say (glance/Glance.tsx), on Home and a project's page. */
const OVERVIEW = { words: [".gl-a", ".gl-x", ".gl-tl > .gl-k"], own: [".gl-t", ".gl-s", ".gl-e"] };

/** The surfaces: where each goes, what it waits for, which labels it reads. */
export const SURFACES = (project, thread, task = null, post = null) => [
  { name: "places", hash: "/settings/places", ready: ".plc2 .nds > li", words: [".plc2 .ndf-v", ".plc2 .pmeta > span", ".plc2 .pnm-h .one"] },
  {
    name: "inbox",
    hash: "/inbox",
    ready: ".akr, .mbi-r",
    words: [".akr .akr-t > .pal-t", ".akr .akr-at", ".akr .akr-g", ".akr .akr-wt", ".sb-unread", ".mbi-who", ".mbi-t > .pal-t", ".mbi-t:not(:has(.pal-t))", ".mbi-gist", ".mbi-at", ".mbi-wt"],
    // What must be there to be read: an ask behind its thread, and the sidebar's unread count where there is a sidebar.
    must: (view) => (view.name === "phone" ? [".mbi-t > .pal-t", ".mbi-wt", ".mbi-gist"] : [".akr .akr-t > .pal-t", ".akr .akr-wt", ".akr .akr-g", ".sb-unread"]),
    who: true,
  },
  { name: "assistant", hash: "/assistant/approved", ready: ".ait", words: [".ait .anm:not([dir])", ".ait .al2:not([dir])", ".ait .aat"], own: [".ait .anm[dir]", ".ait .al2[dir]"], must: () => [".ait .anm[dir]"] },
  // A value and what it is measured by ("This hub", "UTC") are two facts, each in its own order: the second after the first.
  { name: "settings-general", hash: "/settings/general", ready: ".us-rows", words: [".us-row-s", ".us-row-v:not(:has(> .us-row-o))", ".dpd"], after: [[".us-row-v", ".us-row-o"]] },
  // By its address (its slug's `/` encoded, as route.ts writes it); else opened from its wiki's tree.
  { name: "wiki-code", hash: `/p/${encodeURIComponent(project)}/wiki/${encodeURIComponent(CODE_SLUG)}`, ready: ".wk, .pz-w", words: [".wk-sum"], must: () => [".wk-sum"], code: true, prose: true, open: openCodePage },
  // The same doc at its table and its to-do lists.
  { name: "wiki-lists", hash: `/p/${encodeURIComponent(project)}/wiki/${encodeURIComponent(CODE_SLUG)}`, ready: ".wk, .pz-w", words: [], sides: [".wk-md th", ".wk-md td"], todo: true, open: openLists },
  // Every ask and notice, past ones too: a sender longer than its column is cut at its own end.
  { name: "history", hash: "/inbox/history", ready: ".ih-row", words: [".ih-at", ".ih-status", ".ih-kind"], own: [".ih-title", ".ih-prw", ".ih-who", ".ih-nl"], must: () => [".ih-at", ".ih-who", ".ih-nl"], cut: (view) => (view.name === "desktop" ? [".ih-who", ".ih-prw"] : [".ih-prw"]) },
  { name: "history-stale", hash: "/inbox/history", ready: ".ih-row", words: [], own: [".ih-nl"], must: () => [".ih-nl"], cut: (view) => (view.name === "desktop" ? [".ih-nl"] : []), open: openStaleHistory, close: closeStaleHistory, probeOnly: true },
  // Home: the overview's parts over its threads; on a phone Home is the list of threads, and the parts its overview (below).
  { name: "home", hash: "/", ready: ".gl-r, .phn", words: OVERVIEW.words, own: [...OVERVIEW.own, ".ht-name", ".ht-line"], open: openHome, must: (view) => (view.name === "phone" ? [] : [".gl-t", ".gl-a", ".ht-name", ".ht-line"]), cut: (view) => (view.name === "phone" ? [] : [".ht-line"]), arabic: (view) => (view.name === "phone" ? [] : [".ht-name", ".ht-line"]) },
  { name: "preapprove", hash: "/assistant/requests", ready: ".apreb", words: [".asafe > span", ".apf .aseg [data-slot=segmented-control-item]"], ...SHEET_PARTS, open: openPreapprove, close: closePreapprove, must: () => [".asafe > span", ".u-sheet-h > h2"] },
  { name: "usage", hash: "/usage", ready: ".uu-rh-foot, .uu-stats", words: [".uu-v", ".uu-s", ".uu-notes .u-note > span"], fit: [".uu-svg .uu-tick", ".uu-svg .uu-peak"], must: (view) => (view.name === "phone" ? [".uu-notes .u-note > span"] : [".uu-v", ".uu-s"]) },
  { name: "board", hash: `/p/${encodeURIComponent(project)}/board`, ready: ".ab-stream", words: [".ab-wide", ".ab-chn"], own: [".ab-nm", ".ab-topic", "#ab-title"], must: (view) => [".ab-chn", ".ab-topic", "#ab-title", ...(view.name === "desktop" ? [".ab-nm"] : [])], cut: (view) => (view.name === "desktop" ? [".ab-nm"] : []) },
  // One channel: its name after its "#", its topic cut at its own end; and a task on it, its title and its brief.
  { name: "board-channel", hash: `/p/${encodeURIComponent(project)}/board/${encodeURIComponent(BOARD_CHANNEL)}`, ready: ".ab-topic", words: [], own: [".ab-topic", "#ab-title"], must: () => [".ab-topic", "#ab-title"], cut: () => [".ab-topic"] },
  { name: "board-task", hash: post ? `/p/${encodeURIComponent(project)}/board/${encodeURIComponent(BOARD_CHANNEL)}/m${post}` : `/p/${encodeURIComponent(project)}/board`, ready: ".ab-th", words: [".ab-th", ".ab-brief", ".ab-meta .ab-chn", ".ab-meta .num"], must: () => [".ab-th", ".ab-brief", ".ab-meta .ab-chn"] },
  // Agent Activity: its titles and who started each, in a wide pane's table and in two lines, cut at their own end.
  { name: "agents", hash: `/p/${encodeURIComponent(project)}/agents`, ready: ".ags", words: [], own: [".ags-c1", ".ags-c2", ".ags-r2 .ags-t", ".ags-r2 .ags-by", ".ags-r2 .ags-l2"], stand: [".ags-r2 .ags-l2"], comma: (view) => view.name !== "desktop", open: (app) => openAgents(app, project), must: (view) => (view.name === "desktop" ? [".ags-c1", ".ags-c2"] : [".ags-r2 .ags-t", ".ags-r2 .ags-by", ".ags-r2 .ags-l2"]), arabic: (view) => (view.name === "desktop" ? [".ags-c2"] : [".ags-r2 .ags-l2"]), cut: (view) => (view.name === "desktop" ? [".ags-c1"] : [".ags-r2 .ags-t", ...(view.name === "phone" ? [".ags-r2 .ags-by"] : [])]) },
  // Five managers: Apple Passwords is offered no more, and Dashlane only where the hub says `vault_sync_dashlane`, which the demo hub does not.
  { name: "vault-wizard", hash: "/settings/vault", ready: ".vt-root", words: [], ...SHEET_PARTS, open: openVaultWizard, close: closeSheet, must: () => [".vt-pv-go", ".u-sheet-h > h2"], mark: "vt-pv-go", marks: 5 },
  { name: "changes", hash: "/", ready: ".app", words: [".chg .pzn.mine > span"], shadow: true, open: (app) => openChanges(app, project, thread), probeOnly: true },
  { name: "kit-code", hash: "/", ready: ".app", words: [], kit: true, probeOnly: true },
  // An ask open from the Inbox: its place among the others ("1 of 27"), where the view draws the stepper.
  { name: "ask", hash: "/inbox", ready: ".akr, .mbi-r", words: [".akv-pos", ".akv-t"], must: () => [".akv-t"], open: openAsk, probeOnly: true },
  // An overview's parts (glance/Glance.tsx), Home's and a project's: each part's way to all of it ends in a chevron.
  { name: "overview", hash: "/overview", ready: ".gl-more", ...OVERVIEW, must: () => [".gl-more > .ic", ".gl-t", ".gl-a"], mark: "gl-more" },
  { name: "project-overview", hash: `/p/${encodeURIComponent(project)}/overview`, ready: ".gl-more", ...OVERVIEW, must: () => [".gl-more > .ic", ".gl-t"], mark: "gl-more", probeOnly: true },
  { name: "own-marks", hash: "/", ready: ".app", words: [], open: ownMarks, close: dropOwnMarks, must: () => [".own-mark .pfn-cv", ".own-mark .nvv"], mark: "own-mark", marks: 2, probeOnly: true },
  // An outcome with a task open, for its pane alone: 16px at its start and none at its end, so a mirror shows.
  { name: "outcome", hash: task ?? "/", ready: ".app > .main.s10e.tko", words: [], panesOnly: true, uneven: (view) => view.name !== "phone", probeOnly: true },
];

/** What each of Telegram's scenes shares, and a step of its page's setup guide. */
const TG = { hash: "/settings/integrations/telegram", ready: ".us-page", ends: [".u-sheet"], close: closeSheet };
const TG_GUIDE = ".um-int-setup-guide-x > .um-int-steps > li > div > span:first-child";
/** Telegram's page, and its sheet at each step on a machine that can sign in to it (`openSeeded({ telegram: true })`): the
 *  way to the phone's setting, whose chevrons point on, and the pasted way's line back, which points back; and in each,
 *  every line's full stop at its own end. */
export const TELEGRAM = (node) => [
  { name: "telegram-page", ...TG, ends: [".us-page"], words: [".um-int-lead", ".um-int-about", ".um-int-setup-guide-n", TG_GUIDE], own: [".um-int-lead", ".um-int-about"], open: openTelegramPage, close: undefined, must: () => [".um-int-lead", ".um-int-about", ".um-int-setup-guide-n", TG_GUIDE] },
  { name: "telegram-steps", ...TG, words: [".um-int-qr-lead", ".um-int-tg-next", ".um-int-foot-status > span:last-child"], sides: SHEET_PARTS.sides, open: openTelegram(node, "steps"), must: (view) => [".um-int-tg-path .u-ic", ".um-int-qr-lead", ".um-int-tg-next", ...(view.name === "phone" ? [] : [".um-int-foot-status > span:last-child"])], mark: "um-int-tg-path", marks: 2 },
  { name: "telegram-stopped", ...TG, words: [".um-int-status > span", ".um-int-row-s"], open: openTelegram(node, "stopped"), must: () => [".um-int-status > span"] },
  { name: "telegram-back", ...TG, words: [".um-int-setup .u-field-h"], open: openTelegram(node, "back"), must: () => [".um-int-way > .u-ic", ".um-int-setup .u-field-h"], mark: "um-int-way", points: "right" },
  { name: "telegram-phone", ...TG, words: [".um-int-tg .u-field-h"], open: openTelegram(node, "phone"), must: () => [".um-int-tg .u-field-h"] },
  { name: "telegram-code", ...TG, words: [".um-int-tg .u-field-h"], open: openTelegram(node, "code"), must: () => [".um-int-tg .u-field-h"] },
  { name: "telegram-password", ...TG, words: [".um-int-tg-sub", ".um-int-tg-line"], open: openTelegram(node, "password"), must: () => [".um-int-tg-sub", ".um-int-tg-line"] },
  { name: "telegram-named", ...TG, words: [".um-int-setup .um-int-say"], open: openTelegram(node, "named"), close: forgetTelegram, must: () => [".um-int-setup .um-int-say"] },
  { name: "telegram-connected", ...TG, ends: [".us-page"], words: [".um-int-lead", ".um-int-about", ".us-page .us-row-s"], open: openTelegram(node, "connected"), close: forgetTelegram, must: () => [".um-int-lead", ".us-page .us-row-s"] },
];

/** In the page: every directional mark's tip vector, ink box and row box (marks kept in `__rtlMarks` for the pair). */
const MARKS = (first) => `(() => {
  // Each glyph's tip and its middle, in its own viewBox's units.
  const TIPS = { 'i-chev': [15, 12, 12, 12], 'i-forward': [16, 12, 12, 12], 'i-back': [8, 12, 12, 12], 'i-arrow-l': [4.5, 12, 12, 12] };
  if (!document.getElementById('rtl-probe-still')) {
    const st = document.createElement('style');
    st.id = 'rtl-probe-still';
    st.textContent = '*,*::before,*::after{transition:none!important;animation:none!important}';
    document.head.append(st);
  }
  if (${first}) window.__rtlMarks = [...document.querySelectorAll('svg > use')].filter((u) => TIPS[(u.getAttribute('href') || '').slice(1)] && u.parentElement.getClientRects().length && u.parentElement.checkVisibility({ visibilityProperty: true, opacityProperty: false }) && !u.parentElement.closest('[class^="dlv"], [class*=" dlv"]'));
  const uses = window.__rtlMarks.filter((u) => u.isConnected);
  const syms = Object.keys(TIPS).map((id) => document.getElementById(id)).filter(Boolean);
  const saved = syms.map((s) => s.innerHTML);
  const centre = (r) => [r.left + r.width / 2, r.top + r.height / 2];
  const at = (pick) => {
    syms.forEach((s) => { const [x, y] = pick(s.id); s.innerHTML = '<rect x="' + (x - 0.5) + '" y="' + (y - 0.5) + '" width="1" height="1"/>'; });
    return uses.map((u) => centre(u.getBoundingClientRect()));
  };
  let tip, mid;
  try { tip = at((id) => TIPS[id]); mid = at((id) => TIPS[id].slice(2)); } finally { syms.forEach((s, i) => (s.innerHTML = saved[i])); }
  const name = (el) => { const p = []; for (let a = el; a && a !== document.body && p.length < 4; a = a.parentElement) p.push(a.tagName.toLowerCase() + (a.classList.length ? '.' + [...a.classList].slice(0, 3).join('.') : '')); return p.reverse().join('>'); };
  return { syms: syms.length, marks: uses.map((u, i) => {
    const svg = u.parentElement, b = u.getBoundingClientRect(), row = (svg.closest('li') ?? svg.parentElement).getBoundingClientRect();
    return { i: window.__rtlMarks.indexOf(u), href: u.getAttribute('href'), name: name(svg), v: [tip[i][0] - mid[i][0], tip[i][1] - mid[i][1]], box: [b.left, b.right], row: [row.left, row.right], edge: !!svg.closest('.us-row-e, .us-row-go, li.ndr-p .an') };
  }) };
})()`;

/** Each mark right to left against itself left to right: its tip mirrored, and an edge row's ink on the mirrored edge. */
export function compareMarks(ltr, rtl, where) {
  const bad = [];
  const by = new Map(ltr.marks.map((m) => [m.i, m]));
  for (const r of rtl.marks) {
    const l = by.get(r.i);
    if (!l) continue;
    const [lx, ly] = l.v, [rx, ry] = r.v;
    const tag = `${where} ${r.href} ${r.name}`;
    if (Math.abs(lx) > 0.75) {
      if (Math.sign(rx) !== -Math.sign(lx) || Math.abs(rx + lx) > 1 || Math.abs(ry - ly) > 1) bad.push(`${tag}: points (${rx.toFixed(1)}, ${ry.toFixed(1)}) right to left, (${lx.toFixed(1)}, ${ly.toFixed(1)}) left to right: not mirrored${Math.sign(rx) === Math.sign(lx) ? " (turned twice, or never)" : ""}`);
    } else if (Math.abs(rx) > 0.75 || Math.abs(ry - ly) > 1) bad.push(`${tag}: points (${rx.toFixed(1)}, ${ry.toFixed(1)}) right to left, (${lx.toFixed(1)}, ${ly.toFixed(1)}) left to right: an up or down mark turned`);
    if (r.edge) {
      const fromLeft = r.box[0] - r.row[0], fromRight = l.row[1] - l.box[1];
      if (Math.abs(fromLeft - fromRight) > 1) bad.push(`${tag}: its ink ${fromLeft.toFixed(1)}px from the row's left right to left, ${fromRight.toFixed(1)}px from its right left to right: off the end edge`);
    }
  }
  return bad;
}

/** In the page, right to left: each label's characters in their own order, its line not turned. */
const WORDS = (sels) => `(() => {
  const RTLCH = /[\\u0590-\\u08FF\\uFB1D-\\uFDFF\\uFE70-\\uFEFF]/;
  const out = { read: 0, by: {}, bad: [] };
  const seen = (el) => el.getClientRects().length && el.checkVisibility({ visibilityProperty: true, opacityProperty: true });
  for (const sel of ${J(sels)}) {
    for (const el of [...document.querySelectorAll(sel)].filter(seen).slice(0, 24)) {
      const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT, { acceptNode: (t) => (t.parentElement.closest('.sr, .u-sr, svg, [aria-hidden=true] .sr') ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT) });
      const nodes = [];
      for (let t = walk.nextNode(); t; t = walk.nextNode()) if (t.textContent.trim()) nodes.push(t);
      if (!nodes.length) continue;
      const text = nodes.map((t) => t.textContent).join('');
      if (RTLCH.test(text) || !/[A-Za-z0-9]/.test(text) || text.trim().length < 2) continue;
      const a = nodes[0], z = nodes[nodes.length - 1];
      const ai = a.textContent.search(/\\S/), zi = z.textContent.length - (z.textContent.length - z.textContent.trimEnd().length) - 1;
      const rect = (t, i) => { const r = document.createRange(); r.setStart(t, i); r.setEnd(t, i + 1); return [...r.getClientRects()].find((x) => x.width > 0); };
      const fa = rect(a, ai), fz = rect(z, zi);
      if (!fa || !fz) continue;
      const dir = getComputedStyle(el).direction;
      const label = sel + ' "' + text.trim().replace(/\\s+/g, ' ').slice(0, 48) + '"';
      out.read++;
      out.by[sel] = (out.by[sel] ?? 0) + 1;
      if (dir !== 'rtl') out.bad.push(label + ': its line turned ' + dir);
      // One line: the first character left of the last, as the words read.
      if (Math.abs(fa.top - fz.top) < 2 && !(fa.left < fz.left)) out.bad.push(label + ': out of order (first at ' + Math.round(fa.left) + ', last at ' + Math.round(fz.left) + ')');
    }
  }
  return out;
})()`;

/** In the page: each visible character's box, line by line, of an element's own drawn words. */
const CHARS = `const charsOf = (el) => {
    const out = [], walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    for (let t = walk.nextNode(); t; t = walk.nextNode()) {
      if (!t.parentElement.getClientRects().length || t.parentElement.closest('.sr, .u-sr')) continue;
      for (let i = 0; i < t.textContent.length; i++) {
        if (/\\s/.test(t.textContent[i])) continue;
        const r = document.createRange();
        r.setStart(t, i); r.setEnd(t, i + 1);
        const b = r.getBoundingClientRect();
        if (b.width > 0) out.push({ e: t.parentElement, c: t.textContent[i], l: b.left, r: b.right, t: b.top, b: b.bottom });
      }
    }
    return out;
  };
  const RTLCH = /[\\u0590-\\u08FF\\uFB1D-\\uFDFF\\uFE70-\\uFEFF]/;
  const same = (a, b) => a.t < b.b - 2 && b.t < a.b - 2;`;

/** In the page, right to left: words that may be cut show their first letters, in order, on the page's edge. Arabic ones
 *  open on the box's right edge too, and are cut at their left. */
const OWN = (sels) => `(() => {
  ${CHARS}
  const out = { by: {}, cut: {}, arabic: {}, bad: [] };
  for (const sel of ${J(sels)})
    for (const el of [...document.querySelectorAll(sel)].filter((e) => e.getClientRects().length).slice(0, 24)) {
      const cs = getComputedStyle(el), box = el.getBoundingClientRect();
      // What a part inside it cuts off is not on its line.
      const all = charsOf(el), chars = all.filter((x) => { if (x.e === el || getComputedStyle(x.e).overflowX === 'visible') return true; const b = x.e.getBoundingClientRect(); return x.l >= b.left - 1 && x.r <= b.right + 1; });
      if (chars.length < 2) continue;
      const letter = chars.find((x) => /\\p{L}/u.test(x.c)), arabic = !!letter && RTLCH.test(letter.c);
      if (!arabic && chars.some((x) => RTLCH.test(x.c))) continue;
      const left = box.left + parseFloat(cs.paddingLeft) + parseFloat(cs.borderLeftWidth), right = box.right - parseFloat(cs.paddingRight) - parseFloat(cs.borderRightWidth);
      const label = sel + ' "' + el.textContent.trim().replace(/\\s+/g, ' ').slice(0, 48) + '"';
      const line = chars.filter((x) => same(x, chars[0])), end = line.at(-1);
      const cut = chars.length < all.length || Math.max(...line.map((x) => x.r)) > right + 1 || Math.min(...line.map((x) => x.l)) < left - 1;
      if (arabic) {
        out.arabic[sel] = (out.arabic[sel] ?? 0) + 1;
        if (Math.abs(chars[0].r - right) > 1.5 || line.some((x) => x.r > chars[0].r + 0.5)) out.bad.push(label + ': Arabic words off their start edge (' + Math.round(chars[0].r) + ' of ' + Math.round(right) + ')');
        if (line.length === chars.length && !cut && (RTLCH.test(end.c) || end.c === '.' ? line.some((x) => x.l < end.l - 0.5) : end.r > chars[0].l)) out.bad.push(label + ': Arabic words, out of order');
        continue;
      }
      out.by[sel] = (out.by[sel] ?? 0) + 1;
      if (cut) out.cut[sel] = (out.cut[sel] ?? 0) + 1;
      // A box turned with its words takes its own uneven sides (a hairline, its room) to the wrong end.
      if (el.hasAttribute('dir') && (cs.borderLeftWidth !== cs.borderRightWidth || cs.paddingLeft !== cs.paddingRight)) out.bad.push(label + ': its box turned with its words, sides ' + [cs.borderLeftWidth, cs.paddingLeft, cs.paddingRight, cs.borderRightWidth].join(' '));
      if (chars[0].l < left - 1 || chars[0].r > right + 1) out.bad.push(label + ': cut at its first letters');
      if (line.some((x) => x.l < chars[0].l - 0.5) || line.some((x) => x.r > end.r + 0.5)) out.bad.push(label + ': out of order');
      // What the box draws after its words (::after, the comma of who started it) stands between them and its edge.
      const drawn = /^"(.+)"$/.exec(getComputedStyle(el, '::after').content), pen = document.createElement('canvas').getContext('2d');
      pen.font = cs.font;
      if (!cut && line.length === chars.length && Math.abs(end.r + (drawn ? pen.measureText(drawn[1]).width : 0) - right) > 1.5) out.bad.push(label + ': off its start edge (' + Math.round(end.r) + ' of ' + Math.round(right) + ')');
    }
  return out;
})()`;

/** In the page, right to left: a value and the fact after it, `[value, fact]`, on one line: each in its own order, the fact
 *  wholly to the left of the value. */
const AFTER = (pairs) => `(() => {
  ${CHARS}
  const out = { by: {}, bad: [] };
  for (const [sel, fact] of ${J(pairs)})
    for (const el of [...document.querySelectorAll(sel)].filter((e) => e.getClientRects().length && e.querySelector(':scope > ' + fact)).slice(0, 24)) {
      const all = charsOf(el), two = all.filter((x) => x.e.closest(fact)), one = all.filter((x) => !x.e.closest(fact));
      const label = sel + ' "' + one.map((x) => x.c).join('') + '", "' + two.map((x) => x.c).join('') + '"';
      if (!one.length || !two.length) { out.bad.push(label + ': one of the two not drawn'); continue; }
      out.by[sel] = (out.by[sel] ?? 0) + 1;
      if (getComputedStyle(el).direction !== 'rtl') out.bad.push(label + ': its line turned');
      for (const part of [one, two]) if (!part.some((x) => RTLCH.test(x.c)) && part.some((x, i) => i && x.l < part[i - 1].l)) out.bad.push(label + ': "' + part.map((x) => x.c).join('') + '" out of order');
      if (!same(one[0], two[0]) || Math.max(...two.map((x) => x.r)) > Math.min(...one.map((x) => x.l)) + 0.5) out.bad.push(label + ': the second not after the first');
    }
  return out;
})()`;

/** In the page: how far a box as wide as its words stands from its parent's start edge. */
const STAND = (sels) => `(() => {
  const rtl = getComputedStyle(document.documentElement).direction === 'rtl';
  return ${J(sels)}.flatMap((sel) => [...document.querySelectorAll(sel)].filter((e) => e.getClientRects().length).slice(0, 24).map((e) => {
    const r = e.getBoundingClientRect(), p = e.parentElement.getBoundingClientRect(), c = getComputedStyle(e.parentElement);
    return { sel, words: e.textContent.trim().slice(0, 40), off: rtl ? p.right - parseFloat(c.paddingRight) - r.right : r.left - p.left - parseFloat(c.paddingLeft), over: r.width - p.width };
  }));
})()`;

/** In the page: each two-line row's comma. The time opens on a space; who started it draws the comma, only before a time;
 *  marked as a long swipe left marks it (kit/swipeRow.ts), a row draws neither. */
const COMMA = `(() => {
  const out = { timed: 0, untimed: 0, cut: 0, bad: [] };
  for (const li of [...document.querySelectorAll('.ags .ags-r2')].filter((e) => e.getClientRects().length)) {
    const by = li.querySelector('.ags-by'), at = li.querySelector('.ags-at'), after = () => getComputedStyle(by, '::after').content;
    const label = '"' + li.querySelector('.ags-l2').textContent.trim().slice(0, 48) + '"';
    out[at ? 'timed' : 'untimed']++;
    if (at && by.scrollWidth > by.clientWidth + 1) out.cut++;
    if (at && !/^ [^ ,]/.test(at.textContent)) out.bad.push(label + ': its time opens on ' + JSON.stringify(at.textContent.slice(0, 2)));
    if (/[,\\u060C]\\s*$/.test(by.textContent)) out.bad.push(label + ': the comma among its words');
    if (at ? after() !== '","' : after() !== 'none') out.bad.push(label + ': draws ' + after() + (at ? ' before its time' : ' with no time'));
    const was = ['data-sw-dir', 'data-sw-full'].map((n) => [n, li.getAttribute(n)]);
    li.setAttribute('data-sw-dir', 'left'); li.setAttribute('data-sw-full', '');
    if (after() !== 'none' || (at && at.checkVisibility())) out.bad.push(label + ': swiped long, still draws ' + after());
    for (const [n, v] of was) v === null ? li.removeAttribute(n) : li.setAttribute(n, v);
  }
  return out;
})()`;

/** In the page, right to left: every block of Latin words under these parts (a block: what its words' lines are laid out
 *  in), its first character leading its first line and its last closing its last; one that starts on the page's edge
 *  (not centred, not beside an icon) has its last line there too. */
const ENDS = (roots) => `(() => {
  ${CHARS}
  const out = { read: 0, closed: 0, bad: [] };
  const hosts = new Set();
  for (const root of ${J(roots)}.flatMap((r) => [...document.querySelectorAll(r)].filter((e) => e.getClientRects().length))) {
    const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    for (let t = walk.nextNode(); t; t = walk.nextNode()) {
      if (!t.textContent.trim() || t.parentElement.closest('.sr, .u-sr, svg, [hidden], [inert]') || !t.parentElement.getClientRects().length) continue;
      let host = t.parentElement;
      while (/^(inline|contents)$/.test(getComputedStyle(host).display)) host = host.parentElement;
      hosts.add(host);
    }
  }
  for (const el of hosts) {
    // Its own words: a block inside it is read by itself.
    const inner = [...hosts].filter((h) => h !== el && el.contains(h));
    const all = charsOf(el), theirs = inner.flatMap(charsOf), chars = all.filter((x) => !theirs.some((y) => y.l === x.l && y.t === x.t && y.c === x.c));
    if (chars.length < 2 || chars.some((x) => RTLCH.test(x.c)) || !chars.some((x) => /[A-Za-z0-9]/.test(x.c))) continue;
    const cs = getComputedStyle(el), end = chars.at(-1), first = chars.filter((x) => same(x, chars[0])), last = chars.filter((x) => same(x, end));
    const label = (el.className ? '.' + String(el.className).trim().replace(/\\s+/g, '.') : el.parentElement.className + ' > ' + el.tagName.toLowerCase()) + ' "' + el.textContent.trim().replace(/\\s+/g, ' ').slice(0, 60) + '"';
    out.read++;
    if (/[^A-Za-z0-9]/.test(end.c)) out.closed++;
    if (first.some((x) => x.l < chars[0].l - 0.5)) out.bad.push(label + ': does not open on its first character');
    if (last.some((x) => x.r > end.r + 0.5)) out.bad.push(label + ': "' + end.c + '" is not at its end');
    const right = el.getBoundingClientRect().right - parseFloat(cs.paddingRight) - parseFloat(cs.borderRightWidth);
    if (cs.direction === 'rtl' && /^(block|list-item|inline-block|flow-root)$/.test(cs.display) && /^(start|right)$/.test(cs.textAlign) && !inner.length && Math.abs(Math.max(...last.map((x) => x.r)) - right) > 1.5) out.bad.push(label + ': its last line off the start edge (' + Math.round(end.r) + ' of ' + Math.round(right) + ')');
  }
  return out;
})()`;

/** In the page, right to left: a wiki doc's blocks, each in its own words' order on the page's edge, none turned. */
const PROSE = `(() => {
  ${CHARS}
  const out = { ltr: 0, rtl: 0, bad: [] };
  for (const el of [...document.querySelectorAll('.wk-md :is(p, li, th, td)')].filter((e) => e.getClientRects().length && !e.querySelector('p, li, th, td'))) {
    const chars = charsOf(el);
    if (chars.length < 2) continue;
    const right = el.getBoundingClientRect().right - parseFloat(getComputedStyle(el).paddingRight), label = '"' + el.textContent.trim().slice(0, 40) + '"';
    // A to-do item's words stand beside its box, which TODO reads.
    const todo = !!el.querySelector(':scope > input[type=checkbox]:first-child');
    const arabic = RTLCH.test(chars[0].c), end = chars.at(-1), last = chars.filter((x) => same(x, end)), first = chars.filter((x) => same(x, chars[0]));
    out[arabic ? 'rtl' : 'ltr']++;
    if (getComputedStyle(el).direction !== 'rtl') out.bad.push(label + ': the block turned');
    if (arabic ? last.some((x) => x.l < end.l - 0.5) : last.some((x) => x.r > end.r + 0.5)) out.bad.push(label + ': its full stop is not at its end');
    if (arabic ? first.some((x) => x.r > chars[0].r + 0.5) : first.some((x) => x.l < chars[0].l - 0.5)) out.bad.push(label + ': does not open on its first letter');
    const edge = Math.max(...last.map((x) => x.r));
    if (!todo && Math.abs(edge - right) > 1.5) out.bad.push(label + ': off the page\\'s start edge (' + Math.round(edge) + ' of ' + Math.round(right) + ')');
  }
  return out;
})()`;

/** In the page, either way: each to-do item's box, how far it stands in from the list's start edge, down from its item's
 *  top and off its words' first letters. */
const TODO = `(() => {
  ${CHARS}
  const rtl = getComputedStyle(document.documentElement).direction === 'rtl';
  return [...document.querySelectorAll('.wk-md li')].filter((li) => li.getClientRects().length).flatMap((li) => {
    const box = li.querySelector(':scope > input[type=checkbox]:first-child, :scope > p:first-child > input[type=checkbox]:first-child');
    const chars = box ? charsOf(li) : [];
    if (!chars.length) return [];
    const b = box.getBoundingClientRect(), r = li.getBoundingClientRect(), line = chars.filter((x) => same(x, chars[0]));
    return [{ words: li.textContent.trim().slice(0, 40), para: box.parentElement !== li, arabic: RTLCH.test(chars[0].c), edge: rtl ? r.right - b.right : b.left - r.left, top: b.top - r.top, gap: rtl ? b.left - Math.max(...line.map((x) => x.r)) : Math.min(...line.map((x) => x.l)) - b.right }];
  });
})()`;
/** The boxes right to left against themselves left to right. */
export function compareTodos(ltr, rtl, where) {
  const bad = [];
  if (rtl.length !== ltr.length || rtl.filter((x) => !x.arabic).length < 4 || !rtl.some((x) => x.arabic) || rtl.filter((x) => x.para).length < 2) bad.push(`${where}: too few to-do items to read: ${J(rtl)}`);
  rtl.forEach((r, i) => {
    const l = ltr[i];
    if (!l) return;
    for (const [k, by, what] of [["edge", 1, "in from the list's start edge"], ["top", 1, "down from its item's top"], ["gap", 2, "off its words"]])
      if (Math.abs(r[k] - l[k]) > by) bad.push(`${where}: the box of "${r.words}" stands ${r[k].toFixed(1)}px ${what} right to left, ${l[k].toFixed(1)}px left to right`);
  });
  return bad;
}

/** In the page: a chart's words inside its own box, side to side. */
const FIT = (sels) => `(() => {
  const out = { by: {}, bad: [] };
  for (const sel of ${J(sels)})
    for (const t of [...document.querySelectorAll(sel)].filter((e) => e.getClientRects().length)) {
      const r = t.getBoundingClientRect(), b = t.ownerSVGElement.getBoundingClientRect();
      out.by[sel] = (out.by[sel] ?? 0) + 1;
      if (r.left < b.left - 1 || r.right > b.right + 1) out.bad.push(sel + ' "' + t.textContent + '" runs off the chart (' + [r.left, r.right].map(Math.round) + ' of ' + [b.left, b.right].map(Math.round) + ')');
    }
  return out;
})()`;

/** In the page, right to left: who asked reads "Project, Role", on its line's start edge. */
const WHO = `(() => {
  const out = { read: 0, bad: [] };
  for (const l2 of [...document.querySelectorAll('.akr .l2')].filter((e) => e.getClientRects().length).slice(0, 24)) {
    const p = l2.querySelector('.akp-n'), w = l2.querySelector('.akr-who'), by = l2.querySelector('.akr-by');
    if (!p || !w || !w.textContent.trim() || !by) continue;
    out.read++;
    const pr = p.getBoundingClientRect(), wr = w.getBoundingClientRect(), br = by.getBoundingClientRect(), lr = l2.getBoundingClientRect();
    const label = '"' + l2.textContent.trim().slice(0, 40) + '"';
    if (getComputedStyle(l2).direction !== 'rtl') out.bad.push(label + ': the line turned');
    if (!(pr.left < wr.left)) out.bad.push(label + ': the role before the project');
    if (Math.abs(lr.right - parseFloat(getComputedStyle(l2).paddingRight) - br.right) > 1.5) out.bad.push(label + ': off the line\\'s start edge (' + Math.round(br.right) + ' of ' + Math.round(lr.right) + ')');
  }
  return out;
})()`;

/** In the page, right to left: code left to right, prose and the block's header right to left. */
const CODE = `(() => {
  ${CHARS}
  // Every unindented line starts under the first: "const", "export" and the closing brace.
  const chars = charsOf(document.querySelector('.pz-w [data-markdown=code-block] pre') ?? document.createElement('pre')), all = chars.map((x) => x.c).join('');
  const starts = [all.indexOf('consttotal'), all.indexOf('exportfunction'), all.lastIndexOf('}')].map((i) => (i < 0 ? null : Math.round(chars[i].l)));
  const d = (sel) => { const e = document.querySelector(sel); return e ? getComputedStyle(e).direction + '/' + getComputedStyle(e).unicodeBidi : null; };
  return {
    starts,
    pre: d('.pz-w [data-markdown=code-block] pre'),
    inline: d('.pz-w :not(pre) > [data-markdown=code]'),
    header: d('.pz-w [data-markdown=code-header]'),
    prose: d('.pz-w > p'),
  };
})()`;

/** In the page, right to left: a diffs view's code in its shadow root, and a review note slotted into it. */
const SHADOW = `(() => {
  const d = document.querySelector('.th .chg diffs-container');
  // The code itself, never a stand-in: no pre > [data-code] reads as none (Review 2 Minor #3).
  const code = d?.shadowRoot?.querySelector('pre > [data-code]');
  const note = document.querySelector('.th .chg .pzn');
  const c = (e) => (e ? getComputedStyle(e).direction + '/' + getComputedStyle(e).unicodeBidi : null);
  return { root: getComputedStyle(document.documentElement).direction, code: c(code), pre: c(d?.shadowRoot?.querySelector('pre')), note: c(note) };
})()`;

/** In the page, right to left: code blocks (the markup their components draw, under the app's own sheets) with one short
 *  line and one wider than the block: each opens at scroll 0 on its lines' starts, the short line inside its box, its
 *  head or status line right to left (Review 2 P2-A, #48844 item 10). `plain`: kit/Code.tsx as most places draw it, its
 *  long line scrolling, wrapped on the phone (unified.css). `program`: an ask's program listing (`.rbk-prog`,
 *  ask-view.css), never wrapped. `command`: a command in a message (jobs/Play.tsx), never wrapped until asked. `output`:
 *  what it printed (jobs/Output.tsx), always wrapped. `channel`, `integration`, `toast`: what a program said, raw, under
 *  Details (ConnectStep.tsx, integrations/parts.tsx, kit/Toast.tsx), wrapped; the channel's own sheet comes with its
 *  wizard (setup.css), so before that its long line scrolls. */
const KIT_CODE = `(() => {
  const LONG = 'npm run build &amp;&amp; deploy --to staging --region eu-central-1 --wait --timeout 900 # a line far wider than the block';
  const lines = '<span data-short>ok</span>\\n<span>' + LONG + '</span>';
  const kit = '<figure class="u-code u-kit"><div class="u-code-h"><span class="u-code-t"><span class="u-code-n">deploy.sh</span></span></div>'
    + '<div class="u-code-b" tabindex="0" role="group" aria-label="deploy.sh"><pre><code>' + lines.replace(/<span/g, '<span class="u-code-l"') + '</code></pre></div></figure>';
  const read = (cls, html, box, head) => {
    const host = document.createElement('div');
    host.className = cls;
    host.style.cssText = 'position:fixed;inset:16px auto auto 16px;width:280px;z-index:50';
    host.innerHTML = html;
    document.querySelector('.bd').append(host);
    try {
      const b = host.querySelector(box), sr = host.querySelector('[data-short]').getBoundingClientRect();
      const left = b.getBoundingClientRect().left + b.clientLeft, right = left + b.clientWidth;
      return {
        dir: getComputedStyle(b).direction + '/' + getComputedStyle(b).unicodeBidi,
        header: getComputedStyle(host.querySelector(head)).direction,
        wraps: getComputedStyle(b.matches('pre') ? b : b.querySelector('pre')).whiteSpace === 'pre-wrap',
        over: b.scrollWidth - b.clientWidth,
        scrollLeft: b.scrollLeft,
        inside: sr.width > 0 && sr.left >= left - 0.5 && sr.right <= right + 0.5,
        fromLeft: Math.round(sr.left - left),
      };
    } finally {
      host.remove();
    }
  };
  return {
    plain: read('rtl-probe-kit', kit, '.u-code-b', '.u-code-h'),
    program: read('rtl-probe-kit rbk rbk-prog', kit, '.u-code-b', '.u-code-h'),
    command: read('rtl-probe-kit', '<div class="cbk"><div class="cbhd"><span class="cbl">sh</span></div><pre class="cbc" role="group"><code>' + lines + '</code></pre></div>', '.cbc', '.cbhd'),
    output: read('rtl-probe-kit', '<div class="jo" data-state="done"><pre class="jop" tabindex="0">' + lines + '</pre><div class="jos"><span class="jst done">Done</span></div></div>', '.jop', '.jos'),
    channel: read('rtl-probe-kit', '<details open><summary>Details</summary><pre class="uw-raw">' + lines + '</pre></details>', '.uw-raw', 'summary'),
    integration: read('rtl-probe-kit', '<details class="um-int-why" open><summary class="um-int-why-t"><span>Details</span></summary><pre class="um-int-why-raw">' + lines + '</pre></details>', '.um-int-why-raw', 'summary'),
    toast: read('rtl-probe-kit', '<p>Details</p><div class="u-toast-details-code-wrap"><pre class="u-toast-details-code">' + lines + '</pre></div>', '.u-toast-details-code', 'p'),
  };
})()`;

/** Every surface at the desktop, the tablet and the phone, Ink: the failures, each said. `only`: that surface, or those,
 *  alone. `telegram`: Telegram's sheet instead (`TELEGRAM`), on a real node. `signal`: the test's. */
export async function runProbes({ only = null, telegram = false, signal = null } = {}) {
  const { app, project, thread, task, post, node } = await openSeeded({ telegram, signal });
  const surfaces = telegram ? TELEGRAM(node) : SURFACES(project, thread, task, post);
  const failures = [];
  const said = (s) => console.log(s);
  try {
    for (const view of VIEWS) {
      for (const s of surfaces.filter((x) => !only || [only].flat().includes(x.name))) {
        const where = `${s.name} ${view.name}`;
        try {
          await at(app, view, "ink", s.hash);
          await setDir(app, false);
          await app.until(`!!document.querySelector(${J(s.ready)})`, 20_000).catch(() => said(`note: ${where}: ${s.ready} not seen`));
          if (s.open) await s.open(app);
          await wait(400);
          // What it must read, waited for: the seed is at rest and unread (`openSeeded`), so once drawn it stays.
          for (const m of s.must?.(view) ?? [])
            for (let i = 0; i < 5 && !(await app.until(`!!document.querySelector(${J(m)})`, 15_000).then(() => true, () => false)); i++) {
              await at(app, view, "ink", s.hash);
              if (s.open) await s.open(app);
            }
          const ltrPanes = await app.run(PANES);
          if (s.panesOnly) {
            await setDir(app, true);
            await wait(300);
            const rtlPanes = await app.run(PANES);
            said(`${where}: panes ${J(rtlPanes)}`);
            if (!rtlPanes.length) failures.push(`${where}: no page pane drawn`);
            if (s.uneven?.(view) && !ltrPanes.some((p) => Math.abs(p.left - p.right) > 1)) failures.push(`${where}: no pane with uneven sides to mirror: ${J(ltrPanes)}`);
            failures.push(...comparePanes(ltrPanes, rtlPanes, where));
            continue;
          }
          // Left to right, then right to left, each mark against itself. One the page draws anew between the two readings
          // is lost to the second (a sheet's own news from its machine), so the pair is read again, twice at most: what is
          // then still missing is failed below, and a mark that points the wrong way is failed whichever reading it is.
          let ltr, rtl, ltrSides, ltrTodos;
          for (let i = 1; ; i++) {
            ltr = await app.run(MARKS(true));
            ltrSides = s.sides ? await app.run(SIDES(s.sides)) : [];
            ltrTodos = s.todo ? await app.run(TODO) : [];
            await setDir(app, true);
            await wait(300);
            rtl = await app.run(MARKS(false));
            const mine = (r) => r.marks.filter((m) => m.name.includes(s.mark)).length;
            if (i === 3 || (rtl.marks.length === ltr.marks.length && (!s.mark || mine(rtl) >= (s.marks ?? 1)))) break;
            said(`${where}: read again: ${ltr.marks.length} marks left to right, ${rtl.marks.length} right to left${s.mark ? `; .${s.mark} ${mine(ltr)}, ${mine(rtl)}` : ""}`);
            await setDir(app, false);
            await wait(500);
          }
          said(`${where}: ${rtl.marks.length} marks (${rtl.syms} glyphs), ${rtl.marks.filter((m) => m.edge).length} on an edge row`);
          failures.push(...compareMarks(ltr, rtl, where));
          if (s.mark) {
            const mine = rtl.marks.filter((m) => m.name.includes(s.mark));
            said(`${where}: .${s.mark} ${J(mine.map((m) => ({ href: m.href, points: m.v[0] < 0 ? "left" : "right" })))}`);
            const way = s.points ?? "left";
            const wrong = mine.filter((m) => (way === "left" ? m.v[0] >= 0 : m.v[0] <= 0));
            if (wrong.length) failures.push(`${where}: ${wrong.length} of ${mine.length} .${s.mark} marks not pointing ${way} right to left`);
            const least = s.marks ?? 1;
            if (mine.length < least) failures.push(`${where}: expected >= ${least} .${s.mark} marks, read ${mine.length}${mine.length ? "" : `; the page says: ${String(await app.run("(document.querySelector('.u-sheet') ?? document.body).innerText")).replace(/\s+/g, " ").slice(0, 300)}`}`);
          }
          failures.push(...comparePanes(ltrPanes, await app.run(PANES), where));
          if (s.sides) {
            const rtlSides = await app.run(SIDES(s.sides));
            said(`${where}: sides ${J(s.sides.map((x) => rtlSides.find((y) => y.name === x) ?? `none of ${x}`))}`);
            for (const x of s.sides) if (!rtlSides.some((y) => y.name === x)) failures.push(`${where}: no ${x} on the page to read`);
            failures.push(...comparePanes(ltrSides, rtlSides, where));
          }
          if (s.todo) {
            const rtlTodos = await app.run(TODO);
            said(`${where}: to-dos ${J(rtlTodos.map((x) => [x.edge, x.top, x.gap].map(Math.round)))}, left to right ${J(ltrTodos.map((x) => [x.edge, x.top, x.gap].map(Math.round)))}`);
            failures.push(...compareTodos(ltrTodos, rtlTodos, where));
          }
          if (s.fit) {
            const f = await app.run(FIT(s.fit));
            said(`${where}: chart ${J(f.by)}`);
            for (const m of s.fit) if (!f.by[m]) failures.push(`${where}: no ${m} on the page to read`);
            failures.push(...f.bad.map((b) => `${where}: ${b}`));
          }
          if (s.words.length) {
            const w = await app.run(WORDS(s.words));
            said(`${where}: ${w.read} labels read ${J(w.by)}`);
            for (const m of s.must?.(view) ?? []) if (!w.by[m] && s.words.includes(m)) failures.push(`${where}: no ${m} on the page to read`);
            failures.push(...w.bad.map((b) => `${where}: ${b}`));
          }
          if (s.after) {
            const a = await app.run(AFTER(s.after));
            said(`${where}: a value and the fact after it ${J(a.by)}`);
            for (const [sel] of s.after) if (!a.by[sel]) failures.push(`${where}: no ${sel} with a fact after it to read`);
            failures.push(...a.bad.map((b) => `${where}: ${b}`));
          }
          if (s.own) {
            const o = await app.run(OWN(s.own));
            said(`${where}: ${J(o.by)} written their own way, cut ${J(o.cut)}, in Arabic ${J(o.arabic)}`);
            for (const m of s.must?.(view) ?? []) if (s.own.includes(m) && !o.by[m]) failures.push(`${where}: no ${m} on the page to read`);
            for (const m of s.cut?.(view) ?? []) if (!o.cut[m]) failures.push(`${where}: no ${m} longer than its room, so none to see cut`);
            for (const m of s.arabic?.(view) ?? []) if (!o.arabic[m]) failures.push(`${where}: no ${m} in Arabic to read`);
            failures.push(...o.bad.map((b) => `${where}: ${b}`));
          }
          if (s.stand) {
            const st = await app.run(STAND(s.stand));
            said(`${where}: ${st.length} boxes on their row's start edge`);
            for (const x of st) if (Math.abs(x.off) > 1 || x.over > 1) failures.push(`${where}: ${x.sel} "${x.words}" stands ${x.off.toFixed(1)}px off its row's start edge${x.over > 1 ? `, ${x.over.toFixed(1)}px wider than it` : ""}`);
          }
          if (s.comma?.(view)) {
            const c = await app.run(COMMA);
            said(`${where}: commas ${J({ timed: c.timed, untimed: c.untimed, cut: c.cut })}`);
            if (!c.timed || !c.untimed || !c.cut) failures.push(`${where}: no row with a time, without one or cut before it: ${J(c)}`);
            failures.push(...c.bad.map((b) => `${where}: ${b}`));
          }
          if (s.ends) {
            const e = await app.run(ENDS(s.ends));
            said(`${where}: ${e.read} blocks of words, ${e.closed} closed by a mark`);
            if (e.read < 4) failures.push(`${where}: too few words to read: ${J(e)}`);
            failures.push(...e.bad.map((b) => `${where}: ${b}`));
          }
          if (s.prose) {
            const p = await app.run(PROSE);
            said(`${where}: prose ${J({ ltr: p.ltr, rtl: p.rtl })}`);
            if (p.ltr < 8 || p.rtl < 1) failures.push(`${where}: too few blocks to read: ${J(p)}`);
            failures.push(...p.bad.map((b) => `${where}: ${b}`));
          }
          if (s.who) {
            const w = await app.run(WHO);
            said(`${where}: ${w.read} who-asked lines read`);
            failures.push(...w.bad.map((b) => `${where}: ${b}`));
          }
          if (s.code) {
            const c = await app.run(CODE);
            said(`${where}: code ${J(c)}`);
            if (c.pre && c.pre !== "ltr/isolate") failures.push(`${where}: a fenced block's lines ${c.pre}`);
            if (c.inline && c.inline !== "ltr/isolate") failures.push(`${where}: an inline code span ${c.inline}`);
            if (c.header && !c.header.startsWith("rtl")) failures.push(`${where}: a fenced block's header ${c.header}`);
            if (c.prose && !c.prose.startsWith("rtl")) failures.push(`${where}: prose ${c.prose}`);
            if (c.starts.some((x) => x === null || Math.abs(x - c.starts[0]) > 1)) failures.push(`${where}: a fenced block's lines do not start together: ${J(c.starts)}`);
            if (!c.pre) failures.push(`${where}: no fenced block drawn`);
          }
          if (s.kit) {
            const kit = await app.run(KIT_CODE);
            said(`${where}: kit code ${J(kit)}`);
            for (const [kind, k] of Object.entries(kit)) {
              const what = `${where}: a code block (${kind})`;
              if (k.dir !== "ltr/isolate") failures.push(`${what}: its scroller ${k.dir}`);
              if (k.header !== "rtl") failures.push(`${what}: its header ${k.header}`);
              // Where the long line scrolls it really does, so scroll 0 means something.
              const wraps = ["output", "integration", "toast"].includes(kind) || (kind === "channel" && k.wraps) || (kind === "plain" && view.name === "phone");
              if (k.wraps !== wraps || (wraps ? k.over > 1 : k.over <= 1)) failures.push(`${what}: its long line should ${wraps ? "wrap" : "scroll"}: ${J(k)}`);
              // 12px of the block's own padding before a line, no more.
              if (k.scrollLeft !== 0 || !k.inside || k.fromLeft > 24) failures.push(`${what}: does not open on its lines' starts: ${J(k)}`);
            }
          }
          if (s.shadow) {
            const sh = await app.run(SHADOW);
            said(`${where}: shadow ${J(sh)}`);
            if (sh.root !== "rtl") failures.push(`${where}: the page not right to left (${sh.root})`);
            if (sh.code !== "ltr/isolate") failures.push(`${where}: a change's code (pre > [data-code]) in diffs' shadow root ${sh.code}`);
            if (sh.pre !== "ltr/isolate") failures.push(`${where}: a change's pre in diffs' shadow root ${sh.pre}`);
            if (!sh.note || !sh.note.startsWith("rtl")) failures.push(`${where}: a review note slotted into the lines ${sh.note}`);
          }
        } catch (e) {
          failures.push(`${where}: ${String(e.message ?? e).slice(0, 240)}`);
        } finally {
          await setDir(app, false).catch(() => {});
          // What the scene put over or on the page goes with it.
          await s.close?.(app).catch((e) => failures.push(`${where}: not put back: ${String(e.message ?? e).slice(0, 160)}`));
        }
      }
    }
  } finally {
    await node?.stop?.();
    await app.close?.();
  }
  return failures;
}
