// Notice Focus's head: Open thread and Copy ID, and one More (`•••`, the kit's Menu) with Open in Files, Pin to sidebar and
// Copy ID, the pin on the sidebar of the project the notice came from (waves/active #30782). Held two ways: by the source (the
// menu's lines, its scope, what the embedded file is given where), and in the app against a real hub: the menu opened
// from Home's Inbox pins to the notice's project (never Home), turns to Unpin from sidebar, Open thread goes into the
// notice's project, Expanded's More has the same pin, and a finger's button is 44 by 44 at the head's end on a tablet
// and a phone. `SHOTS_DIR=<folder>` also writes the pictures the 4-layer UI gate's Step 3 looks at.

import { describe, test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { asEnglish } from "./i18n-english.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const read = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"));
/** The code alone: comments taken out, so a comment that names a thing is never read as doing it. */
const code = (text) => text.replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:\\])\/\/.*$/gm, "$1");
const J = JSON.stringify;

describe("Notice Focus's head (source)", () => {
  const view = code(read("asks/NoticeView.tsx"));
  const css = code(read("asks/ask-view.css"));
  const head = view.slice(view.indexOf("const ways = () => ("), view.indexOf('<div class="main nar akv akn-focus"'));

  test("Open thread and Copy ID in the title's row, then one kit Menu with the More icon", () => {
    assert.match(view, /import \{ Menu, type MenuLine \} from "\.\.\/kit\/Menu";/);
    assert.match(head, /<Show when=\{menuItems\(\)\.length > 0\}>\s*<span class="akn-ways">\s*<Menu label="Notice actions" trigger=\{<Ic i="i-more" class="u-ic" \/>\} align="end" items=\{menuItems\(\)\} onSelect=\{onMenuSelect\} \/>\s*<\/span>\s*<\/Show>/);
    assert.match(head, /<Show when=\{fromThread\(\)\}>\s*\{\(x\) => \(\s*<button type="button" class="btn ask-src" aria-label="Open thread" title="Open thread" onClick=\{\(\) => openThread\(x\(\)\)\}>/);
    assert.ok(head.indexOf('class="btn ask-src"') < head.indexOf('class="akn-ways"'), "Open thread first, More last");
    assert.match(head, /<CopyIdButton id=\{props\.id\} kind="notice" class="ib" \/>\s*<Show when=\{menuItems\(\)\.length > 0\}>/, "Copy ID between them, on every notice");
    // The same row on every frame: the phone's bar, the title's row elsewhere.
    assert.match(view, /<header class="pgh u-trail-h">[^]*?<ScreenTrail shape="stacked" \/>\s*\{head\(\)\}\s*\{ways\(\)\}\s*<\/header>/);
    assert.match(view, /<div class="akv-tr">\s*\{head\(\)\}\s*\{ways\(\)\}\s*<\/div>/);
  });

  test("Delivered and Start thread only on a notice that delivers something, never on a plain one", () => {
    assert.match(view, /const delivers = \(\) => \(pins\(\)\?\.length \?\? 0\) > 0 \|\| \(pinsCount\(\) \?\? 0\) > 0;/);
    assert.match(view, /<Show when=\{delivers\(\)\}>\s*<span class="akn-chip">Delivered<\/span>\s*<\/Show>/);
    assert.match(view, /<Show when=\{\(pins\(\)\?\.length \?\? 0\) > 0 \|\| \(delivers\(\) && pinPending\(\)\)\}>\s*<button type="button" class="btn" aria-busy/);
  });

  test("its lines, in order, each only where it applies; a notice of several files names none of them", () => {
    const memo = view.slice(view.indexOf("const menuItems = createMemo<MenuLine[]>"), view.indexOf("const onMenuSelect"));
    const at = (s) => memo.indexOf(s);
    assert.equal(at('value: "thread"'), -1, "Open thread is a button of its own, never a line of More too");
    assert.ok(at("if (!one) return items;") > at("const one = sole();"));
    assert.ok(at('if (inFilesOf(one.deliverable)) items.push({ value: "files", label: "Open in Files", icon: "i-folder" })') > at("if (!one) return items;"));
    assert.ok(at('if (sp) items.push({ value: "pin-sidebar", label: sp.pinned ? "Unpin from sidebar" : "Pin to sidebar", icon: "i-pin", disabled: sp.disabled })') > at('value: "files"'));
    assert.ok(at('if (items.length) items.push({ value: "copy", label: "Copy ID", icon: "i-copy" })') > at('value: "pin-sidebar"'), "Copy ID last, never a More of its own");
    assert.match(view, /const sole = \(\) => \(pins\(\)\?\.length === 1 \? pins\(\)!\[0\]! : null\);/);
  });

  test("pinned to the notice's own project first (as the Inbox files it), the file's next, else Home", () => {
    // NeedsYou.tsx's `noticeProject` (shared with an overview's Notices, `noticeProject.ts`): the project the notice
    // names, else its thread's: who posted it, else the one it is about, as `noticeThread` reads it here, never a file's.
    assert.match(code(read("asks/NeedsYou.tsx")), /const \{ projectOf: noticeProject, postersIn: postersHeld \} = useNoticeProject\(noticeRows\);/);
    assert.match(code(read("asks/noticeProject.ts")), /return text\(n\.project\) \|\| threadProject\.get\(noticeThreadOf\(n\)\) \|\| "";/);
    // `noticeThreadOf`: who posted it, else the one it is about. Where a chip of a notice opens reads it too (`attach/entities.ts`).
    assert.match(code(read("asks/mobileInbox.ts")), /return id\(\(n\.from as \{ thread\?: unknown \} \| null \| undefined\)\?\.thread\) \|\| id\(n\.thread\);/);
    assert.match(code(read("asks/noticeProject.ts")), /import \{ noticeThreadOf \} from "\.\/mobileInbox";/);
    assert.match(code(read("attach/entities.ts")), /const thread = row \? noticeThreadOf\(row\) : "";/);
    assert.match(view, /const thread = useRow\("thread", fromThread\);/);
    assert.match(view, /const fromThread = \(\) => str\(\(notice\(\)\?\.from as \{ thread\?: unknown \} \| undefined\)\?\.thread\) \|\|/);
    assert.match(view, /const noticeThread = \(\) => str\(\(notice\(\)\?\.from as \{ thread\?: unknown \} \| undefined\)\?\.thread\) \|\| str\(notice\(\)\?\.thread\) \|\| null;/);
    assert.match(view, /const noticeThreadRow = useRow\("thread", noticeThread\);/);
    assert.match(view, /const originProject = \(\) => str\(notice\(\)\?\.project\) \|\| str\(noticeThreadRow\(\)\?\.project\) \|\| null;/);
    assert.match(view, /const pinScope = \(id: string\) => originProject\(\) \|\| loadedOf\(id\)\?\.deliverable\.project \|\| null;/);
    assert.doesNotMatch(view, /pinScope = \([^)]*\) => [^;]*place\(\)/, "never where the Inbox was opened");
    assert.match(view, /pinOf\(views\(\), id, pinScope\(id\)\)/);
    // Archived is known once the file is read: before, a hidden or suggested row (put back in place) waits for it.
    assert.match(view, /deliverablePinState\(row, l \? !!l\.deliverable\.archived : !!row && row\.status !== "pinned"\)/);
    assert.match(view, /toggleDeliverablePin\(views, id, pinScope\(id\), pinned\)/);
  });

  test("a second press while one is on the wire, or a pin of an archived file, does nothing", () => {
    const fn = view.slice(view.indexOf("const toggleSidebarPin"), view.indexOf("const menuItems"));
    assert.match(fn, /if \(!sp \|\| pinning\.has\(id\) \|\| \(pinned && sp\.disabled\)\) return;/);
    assert.match(fn, /pinning\.add\(id\);/);
    assert.match(fn, /\.finally\(\(\) => void pinning\.delete\(id\)\)/);
  });

  test("Open thread goes into the notice's project, from Home's Inbox too (as its sheet does)", () => {
    assert.match(view, /const openThread = \(t: string\) => go\(\{ project: threadPlace\(\), screen: \{ kind: "thread", id: t \} \}, \{ via: "jump" \}\);/);
    // The thread of its one file, when the notice names none: opened in that thread's own project, never where the Inbox is.
    assert.match(view, /const threadPlace = \(\) => originProject\(\) \|\| str\(thread\(\)\?\.project\) \|\| place\(\)\.project;/);
    assert.match(view, /<To to=\{\{ project: threadPlace\(\), screen: \{ kind: "thread", id: x\(\) \} \}\}>/);
    assert.match(view, /onOpenThread=\{fromThread\(\) \? \(\) => openThread\(fromThread\(\)!\) : undefined\}/);
    assert.doesNotMatch(view, /go\(\{ project: place\(\)\.project, screen: \{ kind: "thread"/);
  });

  test("the embedded file pins only once it covers the head (Expanded, Compare, Full screen), or on its own bar among several", () => {
    assert.match(view, /sidebarPin=\{placementOf\(id\) !== "panel" \|\| many\(\) \? sidebarPin\(id\) : undefined\}/);
    assert.match(view, /onToggleSidebarPin=\{placementOf\(id\) !== "panel" \|\| many\(\) \? \(pinned\) => toggleSidebarPin\(id, pinned\) : undefined\}/);
    assert.match(view, /onUnpinSidebar=\{\(placementOf\(id\) !== "panel" \|\| many\(\)\) && sidebarPinRow\(id\) \? \(\) => void unpinRow\(sidebarPinRow\(id\)!\) : undefined\}/);
  });

  test("the More button stays at the head's end at every width, a finger's 44 on a coarse pointer", () => {
    assert.match(css, /\.akn-ways\{display:inline-flex;flex:none;align-items:center\}/);
    assert.match(css, /\.bd \.akv-tr>\.akv-t\{flex:1 1 auto;min-width:0\}/, "the title gives way, never the actions");
    assert.match(css, /@media \(pointer:coarse\)\{[^@]*\.akn-ways \.u-ib\{width:44px;height:44px\}/);
  });
});

// ------------------------------------------------------------------------------------------------ in the app

const HUB = resolve(here, "../../../target/release/pill-hub");
const canDrive =
  !!process.env.CHROME &&
  (() => {
    try {
      return statSync(HUB).isFile();
    } catch {
      return false;
    }
  })();
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const TRIGGER = `.akn-focus .akn-ways button[aria-label="Notice actions"]`;
const LINES = `[...document.querySelectorAll('.u-menu .u-menu-i')]`;
const LABELS = `${LINES}.map((m) => (m.querySelector('.u-menu-l')?.firstChild?.textContent ?? m.textContent).trim())`;
const pickLine = (label) => `(() => { const m = ${LINES}.find((m) => (m.querySelector('.u-menu-l')?.firstChild?.textContent ?? m.textContent).trim() === ${J(label)}); if (!m) return false; m.click(); return true; })()`;
const HEAD_FACTS = `(() => {
  // The title's row: the phone's bar, the head's own row elsewhere.
  const h = document.querySelector('.akn-focus > .pgh, .akn-focus .akv-tr');
  const b = document.querySelector(${J(TRIGGER)});
  const t = h?.querySelector('.akv-t');
  const c = document.querySelector('.akn-focus .akn-chip');
  if (!h || !b) return null;
  const R = (e) => { const r = e.getBoundingClientRect(); return { l: Math.round(r.left), r: Math.round(r.right), t: Math.round(r.top), b: Math.round(r.bottom), w: Math.round(r.width), h: Math.round(r.height) }; };
  // Its words, apart from the box a finger presses (44px on a phone): how many lines it takes.
  const words = document.createRange(); if (t) words.selectNodeContents(t);
  const cx = b.getBoundingClientRect();
  const hit = document.elementFromPoint(cx.left + cx.width / 2, cx.top + cx.height / 2);
  return { head: R(h), button: R(b), title: t ? { ...R(t), lines: Math.round(words.getBoundingClientRect().height) } : null, chip: c ? R(c) : null, hit: !!hit && b.contains(hit), coarse: matchMedia('(pointer: coarse)').matches, pills: h.querySelectorAll('.akn-ways .btn').length };
})()`;
const overlaps = (a, b) => !!a && !!b && a.l < b.r && b.l < a.r && a.t < b.b && b.t < a.b;

test("Notice Focus's More pins to the notice's own project from Home's Inbox, Expanded too, a finger's size on touch", { skip: canDrive ? false : "needs CHROME and a built pill-hub" }, async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { cmd, rows, hubRead, registerKept, seedDeliverables } = await import("./deliverables-seed.mjs");
  const shots = process.env.SHOTS_DIR ? resolve(process.env.SHOTS_DIR) : null;
  if (shots) mkdirSync(shots, { recursive: true });
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  await app.listen();
  try {
    const world = seedDeliverables(app.hub);
    const project = world.project;
    assert.ok(project, "the demo seeds the file in a project");
    assert.ok(world.notice, "the notice posted and pinned the file");
    // A second, long-titled notice on the same file, for the head's wrap on a phone.
    const longKey = `nhm-${Date.now().toString(36)}`;
    const longText = "The Q4 budget for the board pack is final after the regional review, with every line reconciled against the ledger";
    // A posted notice's id, from what the hub answered (a notice row does not carry its key back), else by its words.
    const posted = (out, text) => J(out).match(/ntc_[0-9A-HJKMNP-TV-Z]{26}/)?.[0] ?? rows(app.hub, "notice").find((n) => n.text === text)?.id;
    const longNotice = posted(cmd(app.hub, "notice.post", { text: longText, key: longKey, project, thread: world.thread }, world.thread), longText);
    assert.ok(longNotice, "the long-titled notice posted");
    cmd(app.hub, "deliverable.pin", { notice: longNotice, deliverables: [{ deliverable: world.deliverable, revision: world.head }] });

    // Two notices posted naming no project, about the thread in the project, each with a new file of the project's. The
    // thread's own is filed under its project by the hub (`notice_post`, record/src/reduce/ask.rs). The member's keeps no
    // project on its row, as the hub's own do and a thread's did before the hub filed them: its project is then its
    // thread's, as the hub pins its files (`notice_project`, record/src/reduce/deliverable.rs).
    const unnamed = [
      { by: "the thread", as: world.thread, filed: project, text: "Board pack notes are ready", name: "Board pack notes.md" },
      { by: "the member", as: undefined, filed: null, text: "Ledger notes are ready", name: "Ledger notes.md" },
    ].map((n, i) => {
      const file = registerKept(app.hub, { project, thread: world.thread, name: n.name, mime: "text/markdown", bytes: Buffer.from(`# ${n.name}\n\nRev 2 goes in.\n`, "utf8") });
      const head = hubRead(app.hub, "deliverables.get", { deliverable: file }).head?.id;
      const out = cmd(app.hub, "notice.post", { text: n.text, key: `nhm-unnamed-${i}-${Date.now().toString(36)}`, thread: world.thread }, n.as);
      const id = posted(out, n.text);
      const row = rows(app.hub, "notice").find((r) => r.id === id);
      assert.ok(row, `the notice by ${n.by} posted: ${J(out).slice(0, 400)}`);
      assert.equal(row.project ?? null, n.filed, `the project on the row of the notice by ${n.by}`);
      cmd(app.hub, "deliverable.pin", { notice: id, deliverables: [{ deliverable: file, ...(head ? { revision: head } : {}) }] });
      return { by: n.by, id, file };
    });

    const pinsOf = (del) => rows(app.hub, "sidebar_page").filter((r) => r.deliverable === del);
    const pins = () => pinsOf(world.deliverable);
    const untilHub = async (ok, what, ms = 20_000, of = pins) => {
      const end = Date.now() + ms;
      while (Date.now() < end) {
        if (ok()) return;
        await sleep(200);
      }
      assert.fail(`${what}: ${J(of())}`);
    };
    const openNotice = async (id = world.notice, from = null) => {
      await app.run(`__pill.go({ project: ${J(from)}, screen: { kind: "needs", notice: ${J(id)} } })`);
      await app.until(`!!document.querySelector(${J(TRIGGER)}) && !!document.querySelector('.akn-focus section.dlv')`, 30_000);
      await sleep(600);
    };
    const expand = async () => {
      await app.until("!!document.querySelector('.akn-focus .dlv-expand')", 15_000);
      await app.run("document.querySelector('.akn-focus .dlv-expand').click()");
    };
    const openMenu = async () => {
      await app.run(`document.querySelector(${J(TRIGGER)}).click()`);
      await app.until(`${LINES}.length > 0`, 10_000);
      await sleep(250);
    };
    /** Opens the More and waits for its lines to read so: a pin the hub took reaches the menu when it syncs. */
    const menuReads = async (want, what) => {
      await openMenu();
      await app.until(`JSON.stringify(${LABELS}) === ${J(J(want))}`, 10_000).catch(() => {});
      assert.deepEqual(await app.run(LABELS), want, what);
    };
    const closeMenu = async () => {
      for (const type of ["keyDown", "keyUp"]) await app.send("Input.dispatchKeyEvent", { type, key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
      await app.until(`${LINES}.length === 0`, 5_000).catch(() => {});
    };
    const shot = async (name) => {
      if (!shots) return;
      const g = await app.send("Page.captureScreenshot", { format: "png" });
      writeFileSync(join(shots, `${name}.png`), Buffer.from(g.data, "base64"));
    };
    const device = async ({ width, height, touch }, theme) => {
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
      await app.send("Emulation.setTouchEmulationEnabled", touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
      await app.run(`(localStorage.setItem("pill.theme", ${J(theme)}), true)`);
      await app.send("Page.reload", { ignoreCache: false });
      await sleep(500);
      await app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col')", 30_000);
      await sleep(300);
    };

    // 1. From Home's Inbox: the head holds Open thread and one More, its lines Pin to sidebar and Copy ID (the file is no machine's,
    //    so no Open in Files); the embedded file's own More, in the column, never pins it too.
    await openNotice(world.notice, null);
    const facts = await app.run(HEAD_FACTS);
    assert.equal(facts.pills, 0, "no pill buttons in the head");
    const panelMore = `.akn-focus section.dlv[data-placement="panel"] .dlv-icon-btn[aria-label="More"]`;
    if (await app.run(`!!document.querySelector(${J(panelMore)})`)) {
      await app.run(`document.querySelector(${J(panelMore)}).click()`);
      await app.until(`!!document.querySelector('.dlv-menu')`, 5_000);
      const embedded = await app.run(`[...document.querySelectorAll('.dlv-menu .mi')].map((m) => m.textContent.trim())`);
      assert.ok(!embedded.some((t) => /sidebar/i.test(t)), `the column's file never pins it twice: ${J(embedded)}`);
      await closeMenu();
    }
    await shot("desktop-dark-closed");
    await openMenu();
    assert.deepEqual(await app.run(LABELS), ["Pin to sidebar", "Copy ID"]);
    await shot("desktop-dark-menu-open");

    // 2. Pin to sidebar: on the notice's project's sidebar, never Home's, though the Inbox was Home's.
    assert.ok(await app.run(pickLine("Pin to sidebar")));
    await untilHub(() => pins().some((r) => r.status !== "draft" && r.status !== "archived"), "pinned");
    const pinned = pins();
    assert.equal(pinned.length, 1, J(pinned));
    assert.equal(pinned[0].project, project, `pinned to the notice's project, not Home: ${J(pinned[0])}`);
    await app.until(`!![...document.querySelectorAll('.u-toast-item')].find((t) => t.textContent.includes('Pinned to sidebar'))`, 10_000);

    // 3. The menu reads Unpin from sidebar now.
    await menuReads(["Unpin from sidebar", "Copy ID"]);
    await shot("desktop-dark-pinned-menu");

    // 4. Open thread goes into the notice's project.
    await closeMenu();
    assert.ok(await app.run(`(() => { const b = document.querySelector('.akn-focus .akv-acts .ask-src'); b?.click(); return !!b; })()`), "Open thread in the title's row");
    await app.until(`location.hash.includes(${J(world.thread)})`, 10_000);
    assert.ok(await app.run(`location.hash.includes(${J(encodeURIComponent(project))})`), `in the notice's project: ${await app.run("location.hash")}`);

    // 5. Expanded: the file's own More pins to the same sidebar; Unpin from sidebar there takes the pin away.
    await openNotice(world.notice, null);
    await expand();
    const expandedMore = `.akn-focus section.dlv:not([data-placement="panel"]) .dlv-icon-btn[aria-label="More"]`;
    await app.until(`!!document.querySelector(${J(expandedMore)})`, 15_000);
    await sleep(500);
    await app.run(`document.querySelector(${J(expandedMore)}).click()`);
    await app.until(`!!document.querySelector('.dlv-menu')`, 5_000);
    const more = await app.run(`[...document.querySelectorAll('.dlv-menu .mi')].map((m) => m.textContent.trim())`);
    assert.ok(more.includes("Unpin from sidebar"), `Expanded's More has the pin: ${J(more)}`);
    assert.ok(more.includes("Open thread"), `and Open thread: ${J(more)}`);
    await shot("desktop-dark-expanded-more");
    await app.run(`[...document.querySelectorAll('.dlv-menu .mi')].find((m) => m.textContent.trim() === 'Unpin from sidebar').click()`);
    await untilHub(() => pins().every((r) => r.status !== "pinned"), "unpinned from Expanded");
    // And pinned again from there, to the same project.
    await app.until(`!document.querySelector('.dlv-menu')`, 5_000).catch(() => {});
    await sleep(400);
    await app.run(`document.querySelector(${J(expandedMore)}).click()`);
    await app.until(`[...document.querySelectorAll('.dlv-menu .mi')].some((m) => m.textContent.trim() === 'Pin to sidebar')`, 10_000);
    await app.run(`[...document.querySelectorAll('.dlv-menu .mi')].find((m) => m.textContent.trim() === 'Pin to sidebar').click()`);
    await untilHub(() => pins().some((r) => r.project === project && r.status === "pinned"), "pinned again from Expanded");
    assert.ok(pins().every((r) => r.project === project), J(pins()));

    // 6. A notice posted naming no project, opened from Home's Inbox: pinned to its thread's project, never Home's;
    //    Unpin from sidebar then; Open thread goes into that project.
    await device({ width: 1440, height: 900, touch: false }, "dark");
    // The Inbox files each as its Notice Focus does: under the project's name in Home's list, and in the project's own.
    const projectName = rows(app.hub, "project").find((p) => p.id === project).name;
    for (const { by, id } of unnamed) {
      const row = `document.querySelector('.main.akn [data-notice-id="${id}"]')`;
      await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
      await app.until(`${row}?.querySelector('.akr-who')?.textContent.includes(${J(projectName)})`, 15_000).catch(() => {});
      assert.ok((await app.run(`${row}?.querySelector('.akr-who')?.textContent ?? ""`)).includes(projectName), `by ${by}: under its project's name in Home's Inbox`);
      await shot(`desktop-dark-inbox-home-${by.replace("the ", "")}`);
      await app.run(`__pill.go({ project: ${J(project)}, screen: { kind: "needs" } })`);
      await app.until(`location.hash.includes(${J(encodeURIComponent(project))}) && !!${row}`, 15_000).catch(() => {});
      assert.ok(await app.run(`!!${row}`), `by ${by}: listed in its project's own Inbox`);
      await shot(`desktop-dark-inbox-project-${by.replace("the ", "")}`);
    }
    for (const { by, id, file } of unnamed) {
      const filePins = () => pinsOf(file);
      await openNotice(id, null);
      await menuReads(["Pin to sidebar", "Copy ID"], `by ${by}`);
      assert.ok(await app.run(pickLine("Pin to sidebar")));
      await untilHub(() => filePins().some((r) => r.status === "pinned"), `the file pinned from the notice by ${by}`, 20_000, filePins);
      assert.deepEqual(filePins().map((r) => r.project ?? null), [project], `by ${by}: on its thread's project, not Home: ${J(filePins())}`);
      await menuReads(["Unpin from sidebar", "Copy ID"], `by ${by}`);
      await closeMenu();
      assert.ok(await app.run(`(() => { const b = document.querySelector('.akn-focus .akv-acts .ask-src'); b?.click(); return !!b; })()`), `by ${by}: Open thread in the title's row`);
      await app.until(`location.hash.includes(${J(world.thread)})`, 10_000);
      assert.ok(await app.run(`location.hash.includes(${J(encodeURIComponent(project))})`), `by ${by}: Open thread in its thread's project: ${await app.run("location.hash")}`);
      // Unpinned again from the head, so the sidebar is as it was.
      await openNotice(id, null);
      await menuReads(["Unpin from sidebar", "Copy ID"], `by ${by}`);
      assert.ok(await app.run(pickLine("Unpin from sidebar")));
      await untilHub(() => filePins().every((r) => r.status !== "pinned"), `unpinned from the notice by ${by}`, 20_000, filePins);
    }

    // 7. A finger: on a tablet and a phone the More is 44 by 44, at the head's end, overlapping nothing, the one hit.
    const DEVICES = [
      { name: "desktop", width: 1440, height: 900, touch: false },
      { name: "tablet", width: 834, height: 1194, touch: true },
      { name: "phone", width: 390, height: 844, touch: true },
    ];
    for (const theme of ["dark", "light"]) {
      for (const d of DEVICES) {
        await device(d, theme);
        // Home's Inbox at this size (the phone's under its Notices tab): the member's notice under its thread's project.
        const about = `document.querySelector('.main.akn [data-notice-id="${unnamed[1].id}"]')`;
        await app.run(`__pill.go({ project: null, screen: { kind: "needs" } })`);
        await app.until(`!!document.querySelector('#mbi-tab-notices') || !!${about}`, 15_000).catch(() => {});
        await app.run(`(document.querySelector('#mbi-tab-notices')?.click(), true)`);
        await app.until(`${about}?.textContent.includes(${J(projectName)})`, 15_000).catch(() => {});
        assert.ok((await app.run(`${about}?.textContent ?? ""`)).includes(projectName), `${d.name} ${theme}: the member's notice under its project's name`);
        await shot(`${d.name}-${theme}-inbox-home`);
        for (const [tag, id] of [["", world.notice], ["-long", longNotice]]) {
          if (!id) continue;
          await openNotice(id, null);
          const f = await app.run(HEAD_FACTS);
          const at = `${d.name} ${theme}${tag}: ${J(f)}`;
          assert.ok(f.hit, `the More takes its own press: ${at}`);
          assert.ok(!overlaps(f.button, f.title) && !overlaps(f.button, f.chip), `nothing under the More: ${at}`);
          assert.ok(f.head.r - f.button.r <= 6, `at the row's end (a phone's bar keeps 6px): ${at}`);
          assert.ok(f.title.lines > 0 && f.title.lines <= 32, `the title on one line, however long: ${at}`);
          if (d.name === "phone") assert.ok(f.title.h >= 44, `a finger's 44 to read it whole: ${at}`);
          if (d.touch) {
            assert.ok(f.coarse, `a coarse pointer: ${at}`);
            assert.ok(f.button.w >= 44 && f.button.h >= 44, `a finger's 44: ${at}`);
          }
          if (tag) continue;
          if (theme !== "dark" || d.name !== "desktop") await shot(`${d.name}-${theme}-closed`);
          await openMenu();
          assert.deepEqual(await app.run(LABELS), ["Unpin from sidebar", "Copy ID"], at);
          if (d.touch) {
            const rowsH = await app.run(`${LINES}.map((m) => Math.round(m.getBoundingClientRect().height))`);
            assert.ok(rowsH.every((h) => h >= 44), `the menu's rows are a finger's 44: ${J(rowsH)}`);
          }
          if (theme !== "dark" || d.name !== "desktop") await shot(`${d.name}-${theme}-menu-open`);
          await closeMenu();
        }
        if (theme === "dark" && d.name === "desktop") continue;
        // Expanded (Full screen on the phone): the file's More with the pin.
        await openNotice(world.notice, null);
        await expand();
        if (await app.until(`!!document.querySelector(${J(expandedMore)})`, 15_000).then(() => true, () => false)) {
          await sleep(500);
          await app.run(`document.querySelector(${J(expandedMore)}).click()`);
          await app.until(`!!document.querySelector('.dlv-menu')`, 5_000);
          const items = await app.run(`[...document.querySelectorAll('.dlv-menu .mi')].map((m) => m.textContent.trim())`);
          assert.ok(items.includes("Unpin from sidebar"), `${d.name} ${theme} Expanded: ${J(items)}`);
          await shot(`${d.name}-${theme}-expanded-more`);
          await closeMenu();
        } else assert.fail(`${d.name} ${theme}: no Expanded More`);
      }
    }

    const errors = app.said.filter((s) => (s.level === "error" && !s.text.startsWith("[network]")) || /PRIMITIVE_IN_EFFECT_CALLBACK|CLEANUP_IN_FORBIDDEN_SCOPE/.test(s.text));
    assert.deepEqual(errors, [], "no errors on the console");
  } finally {
    await app.close();
  }
});
