// The assistant's picture (Wave 2 of board waves/active #45157): optional, none by default, and with none every surface
// draws what it drew before. Settings > General sets, changes and removes it under "Assistant name" (found by
// "picture", "photo", "avatar"); the setup guide's assistant step offers it, never in the way of Continue; the Assistant's
// first visit and its empty pane, its contact transcripts, a channel chat's runs, and a Home thread of the assistant (its
// intro and its turns) wear it where it is set, as Home's In-app card does. A project's threads never do. Every picture
// chosen goes up a square JPEG of at most 512px on white (`prepareAvatarUpload`), so each channel that sets a profile
// photo takes it.
//
// The search and the surfaces' sources are read here; the flows run in the real app against a real hub (demo/run.mjs).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { openAppWithRoom as openApp } from "./browser.mjs";
import { IN_APP_CARD, J, choose, hubRows, photo, pictureFiles, wait, workspaceOf } from "./assistant-picture-lab.mjs";

// The setup guide as it was is drawn only on a hub that does not offer the rebuilt one (`onboarding/flow/on.ts`): the
// demo's is told to leave that out.
process.env.PILL_DEMO_HUB_ENV = JSON.stringify({ PILL_HUB_FEATURES: "-onboarding_flow" });

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (f) => readFileSync(resolve(SRC, f), "utf8");
const code = (t) => t.replace(/\/\*[\s\S]*?\*\//g, "").replace(/^\s*\/\/.*$/gm, "");
const AT = /^sha256:[0-9a-f]{64}$/;

// ---------------------------------------------------------------------------
// Read: the search, and what each surface draws with none set
// ---------------------------------------------------------------------------

const F = await load("settings/find");

test("Settings' search finds Assistant picture on General by picture, photo, avatar and profile; the hub's own row is not offered twice", () => {
  const record = [["Assistant's name", "Assistant"], ["Assistant's picture", "Assistant"], ["Your name", "System"]].map(([name, tab]) => ({ name, tab, scope: "system" }));
  const general = F.generalFinds(record);
  const names = general.map((g) => g.name);
  assert.equal(names[names.indexOf("Assistant name") + 1], "Assistant picture", "right under Assistant name");
  const areas = [{ tab: "System", area: "general", entries: general }];
  for (const q of ["picture", "photo", "avatar", "assistant pic"]) {
    const got = F.findSettings(q, false, record, true, areas).map((f) => [f.area, f.words, f.path]);
    assert.deepEqual(got, [["general", "Assistant picture", []]], q);
  }
  // "profile" finds Your name too (a member's profile): the picture among them.
  assert.ok(F.findSettings("profile", false, record, true, areas).some((f) => f.words === "Assistant picture"), "profile");
  assert.ok(F.MOVED.has("Assistant's picture"), "the hub's setting is General's row, never a line of the Assistant tab");
});

test("a hub from before the assistant's picture (its record names no such setting): no row, no search hit, no picker", () => {
  const older = [["Assistant's name", "Assistant"], ["Your name", "System"]].map(([name, tab]) => ({ name, tab, scope: "system" }));
  assert.equal(F.generalDrawn(older).assistantPicture, false);
  const general = F.generalFinds(older);
  assert.ok(!general.some((g) => g.name === "Assistant picture"), "no find");
  const areas = [{ tab: "System", area: "general", entries: general }];
  for (const q of ["picture", "photo", "avatar"]) assert.deepEqual(F.findSettings(q, false, older, true, areas), [], q);
  // The row and the setup guide's picker are drawn only when the record names it.
  assert.match(code(read("settings/Settings.tsx")), /<Show when=\{drawn\(\)\.assistantPicture\}>\s*<AssistantPictureRow \/>\s*<\/Show>/);
  assert.match(code(read("onboarding/steps.tsx")), /<Show when=\{generalDrawn\(settings\(\) \?\? \[\]\)\.assistantPicture\}>\s*<AssistantPicturePick s=\{props\.s\} \/>\s*<\/Show>/);
});

test("with no picture set, every surface keeps what it drew: its pal, its harness's mark, or nothing", () => {
  const avatar = code(read("assistant/AssistantAvatar.tsx"));
  assert.match(avatar, /<Show when=\{drawn\(\)\} fallback=\{props\.fallback\}>/, "none set, or one that cannot be had: the surface's own figure");
  assert.match(avatar, /const drawn = \(\) => !!at\(\) && !\(failed\(\) === at\(\) && !src\(\)\)/, "a read that gave nothing falls back, never a blank circle for good");
  assert.match(avatar, /assistant_picture/);
  assert.match(avatar, /data-aav=\{src\(\) \? "shown" : "waiting"\}/, "set and not yet read: a quiet circle, never a broken image");

  const assistant = code(read("assistant/Assistant.tsx"));
  assert.equal((assistant.match(/<AssistantAvatar[\s\S]{0,160}fallback=\{<PalStage role="assistant"/g) ?? []).length, 2, "Welcome and the empty pane: the pal when none is set");
  const thread = code(read("thread/Thread.tsx"));
  assert.match(thread, /props\.assistant \? <AssistantAvatar size=\{28\} fallback=\{<Pg harness=\{props\.turn\.harness \?\? props\.harness\} \/>\} \/> : <Pg harness=\{props\.turn\.harness \?\? props\.harness\} \/>/);
  assert.match(thread, /const assistantThread = \(\) => !!row\(\) && !row\(\)!\.project && !str\(row\(\)!\.role\)/, "Home, no role (read off the thread's own row): never a project's thread");
  const desk = code(read("thread/Desk.tsx"));
  assert.match(desk, /props\.assistant \? \(\s*<AssistantAvatar size=\{DESK\.picture\} fallback=\{<DeskPal owner=\{props\.owner\} size=\{DESK\.intro\} clip=\{props\.clip\} \/>\} \/>\s*\) : \(\s*<DeskPal owner=\{props\.owner\} size=\{DESK\.intro\} clip=\{props\.clip\} \/>/);
  const mini = code(read("onboarding/MiniPreview.tsx"));
  assert.match(mini, /<Show when=\{!props\.s\.picture\(\)\}>\s*<RoleBotAvatar role="assistant"/, "the pal on the preview's floor when none is set; never a picture perched outside the window");
  assert.match(mini, /<Msg who=\{name\(\)\} pic=\{props\.s\.picture\(\)\}/, "a picture is worn inside the preview, beside the greeting");
  assert.doesNotMatch(mini, /onb-desk-aav/);
  const inApp = code(read("chat/InAppChat.tsx"));
  assert.match(inApp, /<AssistantAvatar\s+size=\{props\.big \? 56 : 26\}[\s\S]{0,80}fallback=\{\s*<span class=\{props\.big \? "iac-av big" : "iac-av"\} aria-hidden="true">\s*<img src=\{mascot\} alt="" \/>/, "the In-app chat: its mark, as ever, when none is set");
  assert.equal((inApp.match(/<img src=\{mascot\}/g) ?? []).length, 1, "every mark goes through Avatar");
  const side = code(read("shell/Sidebar.tsx"));
  const entry = side.slice(side.indexOf("function InAppEntry"), side.indexOf("export function Column"));
  assert.match(entry, /<AssistantAvatar\s+size=\{24\}\s+class="ia-aav"\s+fallback=\{\s*<span class="ia-mark" aria-hidden="true">\s*<Ic i="i-bubble" class="ic s" \/>\s*<\/span>\s*\}\s*\/>/, "Home's In-app card: the bubble in its well, as ever, when none is set");
  assert.doesNotMatch(entry, /\balt=/, "decoration: the assistant's name stands beside it");
  const chat = code(read("chat/ChannelChat.tsx"));
  assert.match(chat, /<Show when=\{props\.part\.who === "assistant" && picture\(\)\} fallback=\{<Stamp at=\{props\.part\.end\} class="chts" \/>\}>/, "a run's time alone, as before, with none");
  const approved = code(read("assistant/Approved.tsx"));
  assert.match(approved, /m\(\)\.from === "assistant" \|\| m\(\)\.from === "your_agent"\) && view\(\) === "messages" && !m\(\)\.name/, "never on Your agent or a named sender");
});

test("the picture's look: a circle covering it, flat tone steps, pill controls, no outline, shadow or orange", () => {
  const css = read("design/assistant-avatar.css");
  const rules = code(css);
  assert.match(rules, /\.aav\{[^}]*border-radius:50%[^}]*background:color-mix\(in srgb,var\(--u-text,var\(--text\)\) 9%,transparent\)/, "a step that reads on paper too (Light --u-control is the page's own paper)");
  assert.match(rules, /\.aav>img\{[^}]*object-fit:cover/);
  assert.doesNotMatch(rules, /box-shadow|outline:|border:\s*1px|inset 0 0 0/);
  assert.doesNotMatch(rules, /#[0-9a-f]{3,8}\b|orange|rgba?\(|hsla?\(|--u-accent/i, "no colour of its own (never orange): the theme's tokens alone");
  assert.doesNotMatch(rules, /\.aavr-acts>\.u-btn\{/, "the kit's pill, never restated");
  assert.match(rules, /\.onb \.onb-opt\{[^}]*border-radius:999px/);
});

// ---------------------------------------------------------------------------
// Live: the real app against a real hub
// ---------------------------------------------------------------------------

const files = pictureFiles();
const ROW = `[...document.querySelectorAll('.us-rows>li.aavr')][0]`;
const rowState = `(() => { const r = ${ROW}; if (!r) return null; return { img: !!r.querySelector('.aav>img'), none: !!r.querySelector('.aav-none'), acts: [...r.querySelectorAll('.aavr-acts>.u-btn')].map((b) => b.textContent.trim()), why: r.querySelector('[role=alert]')?.textContent ?? '', name: r.querySelector('.us-row-n')?.textContent ?? '', above: r.previousElementSibling?.querySelector('.us-row-n')?.textContent ?? '' }; })()`;

test("live: set, change and remove the assistant's picture in Settings; a Home thread and the Assistant wear it; a project's thread never does", { timeout: 240_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
    assert.equal(workspaceOf(app.hub).assistant_picture, undefined, "none by default");

    // Home's In-app card with none set: the bubble in its well, no picture.
    await app.run(`__pill.inApp.standIn({ feed: { messages: [] } })`);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('.col .ia-card[data-in-app]>.ia-mark')`, 15_000);
    const unset = await app.run(IN_APP_CARD);
    assert.deepEqual([unset.state, unset.mark], [null, [24, 24]], J(unset));
    await app.run(`__pill.inApp.standIn(null)`);

    // None set: Settings offers Upload under Assistant name; the Assistant's first visit shows its pal.
    await app.run(`(location.hash = '#/settings/general', true)`);
    await app.until(`!!${ROW}`, 15_000);
    let row = await app.run(rowState);
    assert.deepEqual([row.name, row.above, row.img, row.none, row.acts], ["Assistant picture", "Assistant name", false, true, ["Upload"]]);
    assert.equal(await app.run(`document.querySelectorAll('.aav>img').length`), 0, "no picture anywhere");
    await app.run(`__pill.assistant.fixture({ firstTime: true })`);
    await app.run(`__pill.go({ project: null, screen: { kind: "assistant" } })`);
    await app.until(`!!document.querySelector('.awel .awel-pal')`, 15_000);
    assert.equal(await app.run(`!!document.querySelector('.awel-pal .aav')`), false, "the pal, as before");
    await app.run(`__pill.assistant.clear()`);

    // Something that is no picture: refused in place, nothing sent.
    await app.run(`(location.hash = '#/settings/general', true)`);
    await app.until(`!!${ROW}`, 15_000);
    await choose(app, ".aavr", files.notPicture);
    await app.until(`!!(${rowState})?.why`, 15_000);
    assert.match((await app.run(rowState)).why, /isn't a picture we can use/);
    assert.equal(workspaceOf(app.hub).assistant_picture, undefined);

    // Upload: a square JPEG of 512px on white goes up, is set, and drawn at once.
    await choose(app, ".aavr", files.wide);
    await app.until(`(${rowState})?.img === true`, 20_000);
    row = await app.run(rowState);
    assert.deepEqual([row.acts, row.why], [["Change", "Remove"], ""]);
    const first = workspaceOf(app.hub).assistant_picture;
    assert.match(first, AT);
    const drawn = await app.run(`(async () => {
      const r = await __pill.the().picture(${J(first)});
      const img = new Image();
      img.src = 'data:' + r.media_type + ';base64,' + r.data;
      await img.decode();
      const c = document.createElement('canvas');
      c.width = img.naturalWidth; c.height = img.naturalHeight;
      const x = c.getContext('2d');
      x.drawImage(img, 0, 0);
      const corner = [...x.getImageData(2, 2, 1, 1).data];
      const middle = [...x.getImageData(c.width / 2, c.height / 2, 1, 1).data];
      return { type: r.media_type, w: img.naturalWidth, h: img.naturalHeight, corner, middle, bytes: r.data.length * 3 / 4 };
    })()`);
    assert.equal(drawn.type, "image/jpeg");
    assert.deepEqual([drawn.w, drawn.h], [512, 512], "square, 512px");
    assert.ok(drawn.corner.slice(0, 3).every((v) => v > 240), `transparent corners on white: ${J(drawn.corner)}`);
    assert.ok(drawn.middle.slice(0, 3).some((v) => v < 200), `the picture itself in the middle: ${J(drawn.middle)}`);
    assert.ok(drawn.bytes <= 512 * 1024);
    const shown = await app.run(`(() => { const i = ${ROW}.querySelector('.aav>img'); const r = i.getBoundingClientRect(); const cs = getComputedStyle(i.parentElement); return { w: Math.round(r.width), h: Math.round(r.height), radius: cs.borderTopLeftRadius, fit: getComputedStyle(i).objectFit }; })()`);
    assert.deepEqual(shown, { w: 40, h: 40, radius: "50%", fit: "cover" });

    // Change: another picture, set in its place.
    await choose(app, ".aavr", files.second);
    let second = null;
    for (let i = 0; i < 100 && !second; i++, await wait(100)) {
      const at = workspaceOf(app.hub).assistant_picture;
      if (at && at !== first) second = at;
    }
    assert.match(second ?? "", AT, "changed");

    // The Assistant: its first visit and its empty pane wear the picture.
    await app.run(`__pill.assistant.fixture({ firstTime: true })`);
    await app.run(`__pill.go({ project: null, screen: { kind: "assistant" } })`);
    await app.until(`!!document.querySelector('.awel-pal>.aav>img')`, 15_000);
    assert.equal(await app.run(`document.querySelector('.awel-pal>.aav').getBoundingClientRect().width`), 148);
    assert.equal(await app.run(`!!document.querySelector('.awel-pal .pps')`), false, "no pal beside it");
    // A contact's transcript: the assistant's runs named with its picture before the name.
    await app.run(`__pill.assistant.fixture({})`);
    await app.run(`__pill.go({ project: null, screen: { kind: "assistant", tab: "approved", sel: ${J(`ctc_01JDAS${"2".padStart(20, "0")}`)} } })`);
    await app.until(`!!document.querySelector('.asx .adp .aviewh [data-slot=segmented-control-item]')`, 15_000);
    await app.run(`[...document.querySelectorAll('.asx .adp .aviewh [data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === 'Chat').click()`);
    await app.until(`!!document.querySelector('.athr .atmh>.aav>img')`, 15_000);
    assert.equal(await app.run(`[...document.querySelectorAll('.athr .atmh')].filter((h) => h.querySelector('.aav')).every((h) => h.querySelector('b')?.textContent.trim() !== 'Sam')`), true, "only on the assistant's runs");
    assert.equal(await app.run(`document.querySelector('.athr .atmh>.aav').getBoundingClientRect().width`), 20);
    // An empty pane (a tab with nothing in it), where there is one: the picture in the pal's place.
    for (const tab of ["requests", "lines", "approved"]) {
      await app.run(`__pill.go({ project: null, screen: { kind: "assistant", tab: ${J(tab)} } })`);
      await wait(600);
      if (await app.run(`!!document.querySelector('.as-welcome')`)) {
        await app.until(`!!document.querySelector('.as-welcome>.aav>img')`, 10_000);
        assert.equal(await app.run(`!!document.querySelector('.as-welcome .pps')`), false);
      }
    }
    await app.run(`__pill.assistant.clear()`);

    // A Home thread of the assistant: its intro, then its turn's header.
    const made = await app.run(`__pill.the().send("thread.create", { project: null, title: "Picture check", harness: "claude-code" }).answer`);
    assert.equal(made.ok, true, J(made));
    const home = made.output.row.id;
    await app.until(`!!__pill.the().row('thread', ${J(home)})`);
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(home)} } })`);
    await app.until(`!!document.querySelector('.desk[data-desk=new] .desk-intro>.aav>img')`, 20_000);
    const sent = await app.run(`__pill.the().send("thread.send", { thread: ${J(home)}, text: "Hello there" }).answer`);
    assert.equal(sent.ok, true, J(sent));
    await app.until(`!!document.querySelector('article.ag>.hd>.aav>img')`, 60_000);
    assert.equal(await app.run(`document.querySelector('article.ag>.hd>.aav').getBoundingClientRect().width`), 28);
    assert.equal(await app.run(`!!document.querySelector('article.ag>.hd>.pg')`), false, "the picture in the mark's place");

    // A project's thread: never the assistant's picture.
    const project = hubRows(app.hub, "thread").find((t) => t.project && t.state !== "archived" && !t.parent);
    assert.ok(project, "the seed has a project's thread to look at");
    await app.run(`__pill.go({ project: ${J(project.project)}, screen: { kind: "thread", id: ${J(project.id)} } })`);
    await app.until(`!!document.querySelector('#th-title')`, 20_000);
    await wait(1500);
    assert.equal(await app.run(`document.querySelectorAll('.th .aav').length`), 0, "a project's thread is the project's own");

    // Home's In-app card: the picture in the well's place and at its size, whole in its circle, the card no taller.
    await app.run(`__pill.inApp.standIn({ feed: { messages: [] } })`);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('.col .ia-card[data-in-app]>.aav[data-aav="shown"]>img')`, 15_000);
    const worn = { state: "shown", size: [24, 24], img: [24, 24], fit: "cover", radius: "50%", ring: "none 0px none", hidden: "true", mark: null };
    assert.deepEqual(await app.run(IN_APP_CARD), { ...unset, ...worn }, "all else as with none set");
    // Under a finger: the well's 28px (in-app.css), over the size AssistantAvatar says.
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.until(`document.querySelector('.col .ia-card>.aav').getBoundingClientRect().width === 28`, 5_000);
    const finger = await app.run(IN_APP_CARD);
    assert.deepEqual([finger.size, finger.img], [[28, 28], [28, 28]]);
    await app.send("Emulation.setTouchEmulationEnabled", { enabled: false });
    await app.until(`document.querySelector('.col .ia-card>.aav').getBoundingClientRect().width === 24`, 5_000);

    // The In-app chat: the picture in the header's round frame and on the empty chat's hello, no ring around it.
    await app.run(`__pill.inApp.standIn({ feed: { messages: [] } })`);
    await app.run(`__pill.go({ project: null, screen: { kind: "in-app" } })`);
    await app.until(`!!document.querySelector('.iac-h .aav.iac-aav>img') && !!document.querySelector('.iac-hello>.aav.iac-aav>img')`, 15_000);
    assert.equal(await app.run(`document.querySelectorAll('.iac-h .iac-av, .iac-hello .iac-av').length`), 0, "the mark gives way to the picture");
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.iac-h .aav, .iac-hello>.aav')].map((e) => [Math.round(e.getBoundingClientRect().width), getComputedStyle(e).boxShadow])`), [[26, "none"], [56, "none"]]);
    await app.run(`__pill.inApp.standIn(null)`);

    // The setup guide: Change and Remove beside the name; Continue goes on as ever.
    await app.run(`__pill.onboarding.open("assistant")`);
    await app.until(`!!document.querySelector('.onb .onb-pic .aav>img')`, 15_000);
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.onb .onb-pic-a>button')].map((b) => b.textContent.trim())`), ["Change", "Remove"]);
    // The preview wears it inside its window, beside the greeting; nothing perched on the desk outside it.
    await app.until(`!!document.querySelector('.onb .onb-msg>b.onb-msg-who>.aav>img')`, 15_000);
    assert.equal(await app.run(`document.querySelectorAll('.onb .onb-desk .aav, .onb .onb-desk .ab-av').length`), 0);

    // Remove, from the setup guide, by keyboard: none again, everywhere, and the focus left on Add picture.
    await app.run(`(() => { const b = document.querySelector('.onb .onb-pic-a>button[aria-label="Remove assistant picture"]'); b.focus(); b.click(); return true; })()`);
    await app.until(`!document.querySelector('.onb .onb-pic .aav>img')`, 15_000);
    for (let i = 0; i < 50 && workspaceOf(app.hub).assistant_picture !== undefined; i++) await wait(100);
    assert.equal(workspaceOf(app.hub).assistant_picture, undefined, "removed: left out of the row");
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.onb .onb-pic-a>button')].map((b) => b.textContent.trim())`), ["Add picture"]);
    await app.until(`document.activeElement?.getAttribute('aria-label') === 'Add assistant picture'`, 5_000);
    // Unset again, the preview's pal stands on its desk as ever.
    await app.until(`!!document.querySelector('.onb .onb-desk .ab-av, .onb .onb-desk .pps')`, 15_000).catch(() => {});
    await app.run(`[...document.querySelectorAll('.onb .onb-acts button')].find((b) => b.textContent.trim() === 'Continue').click()`);
    // Continue goes on to the next step (its heading changes), the picture never in its way.
    await app.until(`!!document.querySelector('#onb-h') && document.querySelector('#onb-h').textContent.trim() !== 'Name your assistant'`, 15_000);
    await app.run(`__pill.onboarding.close()`);

    // Removed: Home's In-app card is back to the bubble in its well.
    await app.run(`__pill.inApp.standIn({ feed: { messages: [] } })`);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('.col .ia-card[data-in-app]>.ia-mark') && !document.querySelector('.col .ia-card>.aav')`, 15_000);
    assert.deepEqual(await app.run(IN_APP_CARD), unset);
    await app.run(`__pill.inApp.standIn(null)`);

    // Removed: the Home thread is back to the harness's mark, Settings to Upload.
    await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(home)} } })`);
    await app.until(`!!document.querySelector('article.ag>.hd') && !document.querySelector('article.ag>.hd>.aav')`, 20_000);
    await app.run(`(location.hash = '#/settings/general', true)`);
    await app.until(`(${rowState})?.none === true`, 15_000);
    assert.deepEqual((await app.run(rowState)).acts, ["Upload"]);

    // Remove from Settings by keyboard leaves the focus on Upload, never on the page.
    await choose(app, ".aavr", files.photo);
    await app.until(`(${rowState})?.img === true`, 20_000);
    await app.run(`(() => { const b = document.querySelector('.aavr .aavr-rm'); b.focus(); b.click(); return true; })()`);
    await app.until(`(${rowState})?.none === true`, 15_000);
    await app.until(`document.activeElement?.getAttribute('aria-label') === 'Upload assistant picture'`, 5_000);
    for (let i = 0; i < 50 && workspaceOf(app.hub).assistant_picture !== undefined; i++) await wait(100);
    assert.equal(workspaceOf(app.hub).assistant_picture, undefined);
  } finally {
    await app.close();
  }
});

test("live: Home's In-app card while its picture is read, when the hub does not answer in time, and once the chat beside it reads it", { timeout: 180_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col')`, 30_000);
    await app.run(`__pill.inApp.standIn({ feed: { messages: [] } })`);
    await app.run(`__pill.go({ project: null, screen: { kind: "none" } })`);
    await app.until(`!!document.querySelector('.col .ia-card[data-in-app]>.ia-mark')`, 15_000);
    const unset = await app.run(IN_APP_CARD);
    assert.equal(unset.edge, "none", "a flat tone step, no hairline");

    // A picture this page never read: sent straight to the hub, not through Settings (which draws what it sent). The hub's
    // answer for it is held back; every other picture is read as ever.
    const at = await app.run(`(async () => {
      const kept = await __pill.the().send("picture.upload", { data: ${J(photo(256, 256).toString("base64"))} }).answer;
      if (!kept.ok) return 'refused: ' + kept.reason;
      const pill = __pill.the(), real = pill.picture.bind(pill), at = kept.output.at;
      window.__held = { asks: 0, answer: false };
      pill.picture = (p) => (p !== at ? real(p) : (window.__held.asks++, window.__held.answer ? real(p) : new Promise(() => {})));
      document.querySelector('.col .ia-card[data-in-app]').__first = true;
      return at;
    })()`);
    assert.match(at, AT);
    const set = await app.run(`__pill.the().send("workspace.set_assistant_picture", { picture: ${J(at)} }).answer.then((a) => ({ ok: a.ok, reason: a.reason ?? '' }))`);
    assert.equal(set.ok, true, J(set));

    // Being read: a quiet circle in the well's place and at its size, no image, no bubble; the card as it was.
    await app.until(`!!document.querySelector('.col .ia-card[data-in-app]>.aav[data-aav="waiting"]')`, 10_000);
    const waiting = { state: "waiting", size: [24, 24], radius: "50%", ring: "none 0px none", hidden: "true", mark: null };
    assert.deepEqual(await app.run(IN_APP_CARD), { ...unset, ...waiting });
    assert.notEqual(await app.run(`getComputedStyle(document.querySelector('.col .ia-card>.aav')).backgroundColor`), "rgba(0, 0, 0, 0)", "the circle is a step that can be seen");

    // No answer in 15 s (`HUB_WITHIN`), the line still open: the bubble in its well again, never a blank circle for good.
    await app.until(`!!document.querySelector('.col .ia-card[data-in-app]>.ia-mark') && !document.querySelector('.col .ia-card>.aav')`, 30_000);
    assert.deepEqual(await app.run(IN_APP_CARD), unset);
    assert.equal(await app.run(`window.__held.asks`), 1, "one look, given up on");

    // The hub answers again: the In-app chat, opened beside the card, reads the picture, and the card (never drawn anew) wears it too.
    await app.run(`(window.__held.answer = true)`);
    await app.run(`__pill.go({ project: null, screen: { kind: "in-app" } })`);
    await app.until(`!!document.querySelector('.iac-h .aav.iac-aav>img')`, 15_000);
    await app.until(`!!document.querySelector('.col .ia-card[data-in-app]>.aav[data-aav="shown"]>img')`, 5_000);
    assert.equal(await app.run(`document.querySelector('.col .ia-card[data-in-app]').__first === true`), true, "the same card, mounted throughout");
    assert.equal(await app.run(`window.__held.asks`), 2, "read once for both");
    const open = await app.run(IN_APP_CARD);
    assert.deepEqual([open.state, open.img, open.mark, open.current, open.edge], ["shown", [24, 24], null, "true", "none"], "open: a tone step, no ring");
  } finally {
    await app.close();
  }
});
