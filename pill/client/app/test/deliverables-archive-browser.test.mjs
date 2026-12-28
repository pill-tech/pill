// An archive opened in the running app (demo/run.mjs: a real hub, a stand-in node, the built app): what its list and its
// one open file do under a mouse, the keys and a finger, and what never reaches the surface round them. The readers
// themselves, and every archive made to harm: deliverables-archive.test.mjs.
//
//   CHROME=… node --test test/deliverables-archive-browser.test.mjs   (needs pill/target/release/pill-hub and a vite build)

import { after, before, test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { openApp } from "./browser.mjs";
import { seedArchives } from "./deliverables-archive-seed.mjs";

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const D = "section.dlv:not([data-placement=inline])";
let app, w, saved;
const running = new AbortController();
before(async () => {
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "deliverable_archive_browser" });
  app = await openApp({ width: 1440, height: 900, quiet: true, signal: running.signal });
  delete process.env.PILL_DEMO_HUB_ENV;
  await app.listen();
  saved = mkdtempSync(join(tmpdir(), "pill-archive-"));
  await app.cdp("Browser.setDownloadBehavior", { behavior: "allowAndName", downloadPath: saved, eventsEnabled: true });
  w = await seedArchives(app.hub);
});
after(async () => {
  running.abort();
  await app?.close();
  if (saved) rmSync(saved, { recursive: true, force: true });
});

const go = (screen) => app.run(`__pill.go({ project: ${J(w.project)}, screen: ${J(screen)} })`);
const has = (sel) => app.run(`!!document.querySelector(${J(sel)})`);
const until = (sel, ms = 20_000) => app.until(`!!document.querySelector(${J(sel)})`, ms);
const gone = (sel, ms = 10_000) => app.until(`!document.querySelector(${J(sel)})`, ms);
const words = (sel) => app.run(`(document.querySelector(${J(sel)})?.innerText ?? "").replace(/\\s+/g, " ").trim()`);
const click = (sel) => app.run(`(document.querySelector(${J(sel)}).click(), true)`);
const row = (name) => `[...document.querySelectorAll(${J(`${D} .dlva-row`)})].find((r) => r.querySelector(".dlva-name").textContent === ${J(name)})`;
const press = (name) => app.run(`(${row(name)}.click(), true)`);
const title = () => app.run(`document.querySelector(${J(`${D} .dlva-title`)}).textContent`);
const key = async (k, code = k, extra = {}) => {
  const text = k.length === 1 ? { text: k } : k === "Enter" ? { text: "\r" } : {};
  const codes = { ArrowDown: 40, ArrowUp: 38, ArrowLeft: 37, ArrowRight: 39, Enter: 13, Escape: 27, Home: 36, End: 35 };
  await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: k, code, windowsVirtualKeyCode: codes[k] ?? k.toUpperCase().charCodeAt(0), ...text, ...extra });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: k, code, ...extra });
};
const type = async (s) => { for (const c of s) await key(c); };
const focused = () => app.run(`(() => { const e = document.activeElement; return e?.closest(".dlva-row") ? "row:" + e.querySelector(".dlva-name").textContent : e?.className || e?.tagName; })()`);
const open = async (id, ready = `${D} .dlva-row`) => {
  await go({ kind: "none" });
  await gone(D);
  await go({ kind: "deliverable", id });
  await until(ready);
};
const screen = async (width, height, touch) => {
  await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
  await app.send("Emulation.setTouchEmulationEnabled", touch ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
  await sleep(300);
};

test("a kit opens split, its README drawn, its figures said once, and the bar says nothing of the file inside", async () => {
  await open(w.files.kit.id, `${D} .dlva[data-layout=split] .dlva-body .dla-md`);
  assert.equal(await title(), "README.md");
  assert.match(await words(`${D} .dlva-facts`), /^15 files · 4 folders · [\d.]+ [KM]B 3 hidden$/);
  assert.equal(await app.run(`document.querySelectorAll(${J(`${D} .dlva-facts`)}).length`), 1);
  assert.doesNotMatch(await words(`${D} .dlv-bar`), /Read-only|README/);
  assert.equal((await words(`${D} .dlv-bar`)).match(/launch-kit/g).length, 1);
  // A viewer's rules for a narrow surface read the pane's width, never the archive's.
  assert.equal(await app.run(`getComputedStyle(document.querySelector(${J(`${D} .dlva-preview`)})).containerName`), "dlv");
});

test("each kind of file in it is drawn by the app's own viewer, or says why not, with one Download and never two", async () => {
  await open(w.files.kit.id);
  const downloads = () => app.run(`[...document.querySelectorAll(${J(`${D} .dlva-preview button`)})].filter((b) => /Download/.test(b.getAttribute("aria-label") ?? b.textContent) && b.getClientRects().length).map((b) => b.getAttribute("aria-label") ?? b.textContent.trim())`);
  const cases = [
    ["hero.png", ".dla-image img", ["Download file"]],
    ["mark.svg", ".dla-image img", ["Download file"]],
    ["brief.pdf", ".dla-pdf-page canvas, .dla-pdf-view canvas", ["Download file"]],
    ["launch-plan.docx", ".dlv-office", ["Download file"]],
    ["budget.xlsx", ".dlv-office", ["Download file"]],
    ["pricing.csv", ".dla-grid", ["Download file"]],
    ["plans.ts", ".dla-code-host", ["Download file"]],
    ["index.html", "iframe", ["Download file"]],
    ["firmware.bin", ".dlva-card", ["Download file"], "No preview for this kind of file BIN 4 KB"],
    ["old-assets.zip", ".dlva-card", ["Download file"], "Nested archive ZIP "],
    ["signed-terms.pdf", ".dlva-card", ["Download archive"], "Encrypted PDF 1.2 MB"],
  ];
  for (const [name, sel, want, said] of cases) {
    await press(name);
    await app.until(`document.querySelector(${J(`${D} .dlva-title`)})?.textContent === ${J(name)} && !!document.querySelector(${J(sel.split(", ").map((s) => `${D} .dlva-body ${s}`).join(", "))})`, 30_000).catch(async () => assert.fail(`${name}: ${await words(`${D} .dlva-preview`)}`));
    assert.deepEqual(await downloads(), want, name);
    if (said) assert.ok((await words(`${D} .dlva-card`)).startsWith(said), `${name}: ${await words(`${D} .dlva-card`)}`);
    assert.doesNotMatch(await words(`${D} .dlv-bar`), /Read-only/, name);
  }
  // A short code file is on the well's own tone to its foot, never the list's from its last line down.
  await press("plans.ts");
  await until(`${D} .dlva-body .dla-code-host diffs-container`);
  const tones = await app.run(`[".dlva-body", ".dlva-body .dla-code-host", ".dlva-list"].map((q) => getComputedStyle(document.querySelector(${J(`${D} `)} + q)).backgroundColor)`);
  assert.equal(tones[1], tones[0]);
  assert.notEqual(tones[1], tones[2]);
  // Untrusted pages run in the app's own sandboxed frame, never as a page of its origin.
  await press("index.html");
  await until(`${D} .dlva-body iframe`);
  assert.doesNotMatch(await app.run(`document.querySelector(${J(`${D} .dlva-body iframe`)}).getAttribute("sandbox") ?? "none"`), /allow-same-origin|none/);
});

test("a file of it is saved by its own name and bytes, and the bar's Download is the archive", async () => {
  await open(w.files.kit.id);
  const save = async (sel, name) => {
    const had = app.downloads.length;
    await click(sel);
    for (let i = 0; i < 100 && app.downloads[had]?.state !== "completed"; i++) await sleep(100);
    const d = app.downloads[had];
    assert.equal(d?.name, name);
    assert.ok(existsSync(join(saved, d.guid)));
    return readFileSync(join(saved, d.guid));
  };
  await press("pricing.csv");
  await until(`${D} .dlva-body .dla-grid`);
  assert.match((await save(`${D} .dlva-dl`, "pricing.csv")).toString(), /^Plan,Monthly,Seats\nDock,12,3/);
  await press("firmware.bin");
  await until(`${D} .dlva-card [data-download]`);
  assert.equal((await save(`${D} .dlva-card [data-download]`, "firmware.bin")).length, 4096);
});

test("the keys: arrows rest on a file to open it, left and right fold, letters find, Enter goes to the file", async () => {
  await open(w.files.kit.id, `${D} .dlva-body .dla-md`);
  assert.equal(await app.run(`document.querySelectorAll(${J(`${D} .dlva-row[tabindex="0"]`)}).length`), 1, "one tab stop");
  await app.run(`(document.querySelector(${J(`${D} .dlva-row[tabindex="0"]`)}).focus(), true)`);
  assert.equal(await focused(), "row:README.md");
  await key("Home");
  assert.equal(await focused(), "row:brand");
  await key("ArrowLeft");
  assert.equal(await has(`${D} .dlva-row[aria-expanded=false]`), true);
  await key("ArrowRight");
  await key("ArrowRight");
  assert.equal(await focused(), "row:hero.png");
  await app.until(`document.querySelector(${J(`${D} .dlva-title`)}).textContent === "hero.png"`, 5000);
  assert.equal(await focused(), "row:hero.png", "the keys stay in the list");
  await key("ArrowLeft");
  assert.equal(await focused(), "row:brand");
  await sleep(600);
  await type("fi");
  assert.equal(await focused(), "row:firmware.bin");
  await key("Enter");
  assert.match(await focused(), /dlva-title/);
  assert.equal(await title(), "firmware.bin");
});

test("the filter: Cmd or Ctrl+F and / open it, every word matches, Escape clears it and then goes back to the list", async () => {
  await open(w.files.kit.id, `${D} .dlva-body .dla-md`);
  await app.run(`(document.querySelector(${J(`${D} .dlva-row[tabindex="0"]`)}).focus(), true)`);
  await key("/", "Slash");
  assert.equal(await app.run(`document.activeElement.type`), "search");
  await type("site pr");
  await app.until(`document.querySelectorAll(${J(`${D} .dlva-row`)}).length === 1`, 5000);
  assert.match(await words(`${D} .dlva-row`), /^pricing\.csv site\/data/);
  assert.match(await words(`${D} .dlva-facts`), /^1 of 15 files/);
  assert.equal(await app.run(`document.querySelector(${J(`${D} .dlva-rows`)}).getAttribute("role")`), "listbox");
  await type("zzz");
  await app.until(`!!document.querySelector(${J(`${D} .dlva-none`)})`, 5000);
  assert.equal(await words(`${D} .dlva-none`), "No match");
  assert.match(await words(`${D} .dlva-facts`), /^0 of 15 files/);
  await key("Escape");
  await until(`${D} .dlva-rows[role=tree]`);
  assert.ok(await has(D), "the file is still open");
  await key("Escape");
  assert.match(await focused(), /^row:/);
});

test("macOS's own files are left out, counted, and shown when asked for", async () => {
  await open(w.files.kit.id);
  assert.equal(await app.run(`!!${row("__MACOSX")}`), false);
  await click(`${D} .dlva-hidden`);
  await app.until(`!!${row("__MACOSX")}`, 5000);
  assert.equal(await app.run(`document.querySelector(${J(`${D} .dlva-hidden`)}).getAttribute("aria-pressed")`), "true");
});

test("12,000 entries: the first 10,000, a window of them drawn, the keys going anywhere", async () => {
  await open(w.files.many.id);
  await app.run(`(document.querySelector(${J(`${D} .dlva-lhead input`)}).focus(), true)`);
  await type("frame");
  await app.until(`document.querySelector(${J(`${D} .dlva-facts`)}).innerText.startsWith("10,000 of")`, 10_000);
  const drawn = () => app.run(`document.querySelectorAll(${J(`${D} .dlva-row`)}).length`);
  assert.ok((await drawn()) <= 80, String(await drawn()));
  await key("ArrowDown");
  await key("End");
  await app.until(`document.activeElement.classList.contains("dlva-row") && document.activeElement.getAttribute("aria-posinset") === "10000"`, 5000);
  assert.ok((await drawn()) <= 80);
  assert.equal(await app.run(`(() => { const r = document.activeElement.getBoundingClientRect(), b = document.querySelector(${J(`${D} .dlva-rows`)}).getBoundingClientRect(); return r.top >= b.top - 1 && r.bottom <= b.bottom + 1; })()`), true, "in view");
  await key("Escape");
  await until(`${D} .dlva-rows[role=tree]`);
  assert.match(await words(`${D} .dlva-facts`), /^First 10,000 of 12,000 items$/);
});

test("what can't be listed says so in a glyph, a line and its tokens; no list, no second Download", async () => {
  const said = async (key, sel = ".dlv-fallback") => {
    await open(w.files[key].id, `${D} ${sel}`);
    return words(`${D} ${sel}`);
  };
  assert.match(await said("empty"), /^Empty archive ZIP 22 B$/);
  assert.match(await said("large"), /^No preview over 50 MB TAR\.GZ 51 MB Download$/);
  assert.match(await said("unpacked", ".dlva-card"), /^No preview over 100 MB unpacked TAR\.GZ [\d.]+ KB Download$/);
  assert.match(await said("corrupt"), /^Couldn’t read this archive ZIP 20 KB Download$/);
  await open(w.files.one.id, `${D} .dlva[data-layout=single] .dla-md`);
  assert.equal(await has(`${D} .dlva-list`), false, "one file is that file");
  await open(w.files.few.id, `${D} .dlva-row`);
  assert.equal(await has(`${D} .dlva-lhead input`), false, "too few to filter");
  // A document that is a zip inside opens as the document it is; a lone .gz is no archive.
  await open(w.files.docx.id, `${D} .dlv-office`);
  await open(w.files.gz.id, `${D} .dlv-fallback`);
  assert.match(await words(`${D} .dlv-fallback`), /No preview for this kind of file/);
});

test("one column: the list, the file in its place, and Contents, Escape, a system Back and a swipe go back to its row", async () => {
  await screen(390, 844, true);
  try {
    await open(w.files.kit.id, `${D} .dlva[data-layout=one] .dlva-row`);
    assert.equal(await has(`${D} .dlva-preview`), false, "nothing is opened by itself");
    assert.ok((await app.run(`${row("hero.png")}.getBoundingClientRect().height`)) >= 44);
    const into = async () => {
      await press("hero.png");
      await until(`${D} .dlva[data-covered] .dlva-body .dla-image img`);
      assert.match(await focused(), /dlva-title/);
      // Moved, it is let go of: held, its layer leaves the app's ground showing at a pin's corners.
      await app.until(`!document.querySelector(${J(`${D} .dlva`)}).getAnimations({ subtree: true }).some((a) => a.effect.target.matches(".dlva-list, .dlva-preview"))`, 5000);
    };
    const back = async (how) => {
      await until(`${D} .dlva:not([data-covered])`);
      assert.equal(await focused(), "row:hero.png", how);
      assert.ok(await has(D), `${how}: never out of the archive`);
    };
    await into();
    await click(`${D} .dlva-contents`);
    await back("Contents");
    await into();
    await key("Escape");
    await back("Escape");
    await into();
    assert.equal(await app.run("window.pillNativeBack?.()"), true);
    await back("Android's Back");
    // A picture keeps the touches on it, so the swipe is on a file that has none of its own.
    await press("firmware.bin");
    await until(`${D} .dlva[data-covered] .dlva-card`);
    const touch = (kind, x, at) => app.send("Input.dispatchTouchEvent", { type: kind, touchPoints: kind === "touchEnd" ? [] : [{ x, y: 640, id: 1 }], timestamp: at });
    const t = Date.now() / 1000;
    await touch("touchStart", 6, t);
    for (let i = 1; i <= 8; i++) await touch("touchMove", 6 + i * 25, t + i * 0.016);
    await touch("touchEnd", 0, t + 0.15);
    await until(`${D} .dlva:not([data-covered])`);
    assert.equal(await focused(), "row:firmware.bin", "a swipe in from the edge");
    assert.ok(await has(D));
  } finally {
    await screen(1440, 900, false);
  }
});

test("folded to one column, a file the person opened stays, and one that opened by itself does not", async () => {
  await open(w.files.kit.id, `${D} .dlva[data-layout=split] .dla-md`);
  await screen(700, 900, false);
  await app.run(`document.querySelector(${J(D)}).getBoundingClientRect().width`);
  await screen(560, 900, false);
  await until(`${D} .dlva[data-layout=one]:not([data-covered])`);
  await screen(1440, 900, false);
  await until(`${D} .dlva[data-layout=split]`);
  await press("plans.ts");
  await until(`${D} .dlva-body .dla-code-host`);
  await screen(560, 900, false);
  await until(`${D} .dlva[data-layout=one][data-covered]`);
  assert.equal(await title(), "plans.ts");
  await screen(1440, 900, false);
});

test("in an ask the frame keeps its height whatever is opened, and the archive's name is drawn once", async () => {
  await go({ kind: "needs", ask: w.ask });
  await until(".akp-file .dlva[data-layout=split] .dlva-body .dla-md", 30_000);
  const tall = () => app.run(`Math.round(document.querySelector(".akp-file").getBoundingClientRect().height)`);
  const was = await tall();
  await press("firmware.bin");
  await until(".akp-file .dlva-card");
  assert.equal(await tall(), was);
});

test("a thread's cards: a zip's shows the names at its top, a tar's its size alone and reads nothing", async () => {
  await go({ kind: "thread", id: w.thread });
  const crop = (id) => `.dlc[data-deliverable="${id}"]`;
  await until(crop(w.files.kit.id), 30_000);
  await sleep(1200);
  await app.run(`(document.querySelector(${J(crop(w.files.kit.id))}).scrollIntoView({ block: "center" }), true)`);
  await until(`${crop(w.files.kit.id)} .dlva-crop-names li`);
  assert.match(await words(`${crop(w.files.kit.id)} .dlva-crop-facts`), /^ZIP · 15 files · [\d.]+ [KM]B$/);
  await app.run(`(document.querySelector(${J(crop(w.files.tgz.id))}).scrollIntoView({ block: "center" }), true)`);
  await until(`${crop(w.files.tgz.id)} .dlc-crop .dla-tile`);
  assert.equal(await app.run(`document.querySelector(${J(`${crop(w.files.tgz.id)} .dlc-crop`)}).getBoundingClientRect().height`), 72);
});

/** Every part read of a file from now on takes `ms` to come. */
const slowly = (ms) => app.run(`(() => { const real = (window.__fetch ??= window.fetch); window.fetch = async (u, i) => { if (i?.headers?.Range && /files\\/stream/.test(String(u))) await new Promise((r) => setTimeout(r, ${ms})); return real(u, i); }; return true; })()`);
const atOnce = () => app.run("((window.fetch = window.__fetch ?? window.fetch), true)");
const saved1 = async (from, n) => { for (let i = 0; i < 150 && app.downloads.slice(from).filter((d) => d.state === "completed").length < n; i++) await sleep(100); return app.downloads.slice(from).filter((d) => d.state === "completed").map((d) => d.name).sort(); };
/** The toast up that says `text`: never one leaving, nor the line a screen reader is read, which keeps the last one's words. */
const toastOf = (text) => `[...document.querySelectorAll(".u-toast-item:not([data-leaving])")].find((e) => e.textContent.includes(${J(text)}))`;
const said = (text) => app.until(`!!${toastOf(text)}`, 15_000);

test("two files of it are saved at once, one is saved though its view closes, and Download again brings back its progress", async () => {
  await open(w.files.slow.id);
  await slowly(1500);
  try {
    let had = app.downloads.length;
    for (const name of ["one.bin", "two.bin"]) {
      await press(name);
      await app.until(`document.querySelector(${J(`${D} .dlva-title`)})?.textContent === ${J(name)} && !!document.querySelector(${J(`${D} .dlva-card [data-download]:not([aria-disabled])`)})`, 10_000);
      await click(`${D} .dlva-card [data-download]`);
      await until(`${D} .dlva-card [data-download][aria-disabled=true]`);
    }
    assert.equal(app.downloads.length, had, "both on their way, neither saved yet");
    assert.deepEqual(await saved1(had, 2), ["one.bin", "two.bin"]);

    had = app.downloads.length;
    await slowly(3000);
    await app.until(`!document.querySelector(${J(`${D} .dlva-card [aria-disabled=true]`)})`, 10_000);
    await click(`${D} .dlva-card [data-download]`);
    await said("Downloading two.bin");
    await app.run(`(${toastOf("Downloading two.bin")}.querySelector("button[aria-label=Dismiss]").click(), true)`);
    await app.until(`!${toastOf("Downloading two.bin")}`, 5000);
    await click(`${D} .dlva-card [data-download]`);
    await said("Downloading two.bin");
    await go({ kind: "none" });
    await gone(D);
    assert.equal(app.downloads.length, had, "not saved yet as its view goes");
    assert.deepEqual(await saved1(had, 1), ["two.bin"], "read on, its view gone");
  } finally {
    await atOnce();
  }
});

test("a download that fails once its file is no longer in view says so", async () => {
  await open(w.files.slow.id);
  await slowly(1200);
  try {
    await press("bad.bin");
    await until(`${D} .dlva-card [data-download]`);
    await click(`${D} .dlva-card [data-download]`);
    await press("one.bin");
    await said("bad.bin did not download. It couldn’t be read.");
    assert.equal(await title(), "one.bin");
    assert.match(await words(`${D} .dlva-card`), /^No preview/, "never on another file's card");
  } finally {
    await atOnce();
  }
});

test("the archive's address stops answering: a file of it says so, and Try again reads it from a fresh one", async () => {
  await open(w.files.kit.id);
  await until(`${D} .dlva-body .dla-md`);
  // Every address in use so far is gone for good; a fresh one answers.
  await app.run(`(() => { const real = (window.__fetch ??= window.fetch), key = (u) => String(u).split("?")[0].split("/").at(-1); window.__asked = []; window.__gone = null;
    window.fetch = async (u, i) => { if (i?.headers?.Range && /files\\/stream/.test(String(u))) { window.__gone ??= key(u); window.__asked.push(key(u)); if (key(u) === window.__gone) throw new TypeError("Failed to fetch"); } return real(u, i); }; return true; })()`);
  try {
    await press("plans.ts");
    await app.until(`/This file didn’t load/.test(document.querySelector(${J(`${D} .dlva-body`)})?.innerText ?? "")`, 20_000);
    assert.equal(await app.run("new Set(window.__asked).size"), 1);
    await app.run(`([...document.querySelectorAll(${J(`${D} .dlva-body button`)})].find((b) => b.textContent.trim() === "Try again").click(), true)`);
    await until(`${D} .dlva-body .dla-code-host`);
    assert.equal(await title(), "plans.ts");
    assert.equal(await app.run("new Set(window.__asked).size"), 2, "from a fresh address");
    await press("changes.md");
    await until(`${D} .dlva-body .dla-md`);
    assert.equal(await title(), "changes.md", "and the rest from it too");
  } finally {
    await atOnce();
  }
});

test("a file past 32 MB says so; a phone, which makes none past 128 MB, offers the archive", async () => {
  await open(w.files.over.id);
  await press("film.mp4");
  await until(`${D} .dlva-card`);
  assert.equal(await words(`${D} .dlva-card`), "No preview over 32 MB MP4 214 MB Download file");
  await screen(390, 844, true);
  try {
    await open(w.files.over.id);
    await press("film.mp4");
    await until(`${D} .dlva-card`);
    assert.equal(await words(`${D} .dlva-card`), "No preview over 32 MB MP4 214 MB Download archive");
  } finally {
    await screen(1440, 900, false);
  }
});

test("a drawing that is squeezed inside never opens by itself; the next file there is does", async () => {
  await open(w.files.squeezed.id, `${D} .dlva-title`);
  await app.until(`document.querySelector(${J(`${D} .dlva-title`)})?.textContent === "notes.txt"`, 10_000);
  await press("a-drawing.svg");
  await until(`${D} .dlva-body .dla-image img`);
  assert.equal(await title(), "a-drawing.svg", "asked for, it opens");
});

test("in an archive of one file, Find in file is that file's", async () => {
  await open(w.files.one.id, `${D} .dlva[data-layout=single] .dla-md`);
  await app.run(`(document.querySelector(${J(`${D} .dlva-title`)}).focus(), true)`);
  await key("f", "KeyF", { modifiers: 2, text: undefined });
  await until(`${D} .dlv-find input`);
  await app.until(`document.activeElement?.closest(".dlv-find")`, 5000);
  await type("Thursday");
  await app.until(`/of [1-9]|[1-9] *\\/ *[1-9]/.test(document.querySelector(${J(`${D} .dlv-find`)}).innerText)`, 5000);
});

test("a name gives way before its ending does, and one size stands beside one count", async () => {
  await open(w.files.kit.id);
  const cut = await app.run(`(() => { const r = ${row("harbor-launch-partner-announcement-final-copy-approved-v3.txt")}; const s = r.querySelector(".dlva-stem"), e = r.querySelector(".dlva-ext"), n = r.querySelector(".dlva-name").getBoundingClientRect(), b = e.getBoundingClientRect(); return { cut: s.scrollWidth > s.clientWidth, ext: e.textContent, in: b.right <= n.right + 1 && b.width > 0 }; })()`);
  assert.deepEqual(cut, { cut: true, ext: ".txt", in: true });
  const foot = (await words(`${D} .dlva-facts`)).match(/[\d.]+ [KM]B/)[0];
  await go({ kind: "thread", id: w.thread });
  const crop = `.dlc[data-deliverable="${w.files.kit.id}"]`;
  await until(crop, 30_000);
  await sleep(1200);
  await app.run(`(document.querySelector(${J(crop)}).scrollIntoView({ block: "center" }), true)`);
  await until(`${crop} .dlva-crop-facts`);
  assert.equal(await words(`${crop} .dlva-crop-facts`), `ZIP · 15 files · ${foot}`);
});

test("on a hub that does not offer it an archive is a file with no preview, as before", async (t) => {
  await app.run(`(__pill.the(), true)`);
  const errors = app.said.filter((s) => s.level === "error" && !/Failed to load resource/.test(s.text));
  assert.deepEqual(errors.slice(0, 3), [], "the page threw nothing");
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "-deliverable_archive_browser" });
  const off = await openApp({ width: 1440, height: 900, quiet: true, signal: t.signal }).finally(() => delete process.env.PILL_DEMO_HUB_ENV);
  try {
    const { registerKept, rows } = await import("./deliverables-seed.mjs");
    const id = registerKept(off.hub, { project: w.project && rows(off.hub, "project")[0]?.id, thread: rows(off.hub, "thread")[0].id, name: "launch-kit.zip", mime: "application/zip", bytes: w.files.kit.bytes });
    await off.run(`__pill.go({ project: ${J(rows(off.hub, "project")[0]?.id ?? null)}, screen: { kind: "deliverable", id: ${J(id)} } })`);
    await off.until(`!!document.querySelector(${J(`${D} .dlv-fallback`)})`, 30_000);
    assert.match(await off.run(`document.querySelector(${J(`${D} .dlv-fallback`)}).innerText`), /No preview for this kind of file/);
    assert.equal(await off.run(`!!document.querySelector(".dlva")`), false);
  } finally {
    await off.close();
  }
});
