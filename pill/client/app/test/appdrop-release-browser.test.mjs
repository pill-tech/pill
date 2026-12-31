// AppDrop Slice 2 / NI-P2 in a real headless Chrome (waves/active #35694): the lab (test/fixtures/appdrop-release-lab:
// the real Deliverable Surface and release adapter under the app's stylesheets, the hub stood in) pressed as the member
// presses it. Pinned here:
// - at a desk the link is a scannable QR code on its light plate, Copy share link copies exactly
//   `https://appdrop.app/d/<id>` (and says Copied), Open link opens it with no opener or referrer;
// - iPhone's first-time setup is collapsed until asked for, then three steps; the Tailscale relay is offered only with
//   Tailscale connected, and its Copy copies the command (never runs it);
// - Android shows its hint and the glyph for a missing icon, never iPhone's setup; a Mac build downloads, its code one
//   tap away;
// - an Apple Vision Pro build on an iPhone app's link says visionOS and Apple Vision Pro's hint, never iPhone's setup,
//   relay, Install on this device or a code for a phone to scan;
// - a phone with room for one bar (on its side, or a 512-600px window) shows the address and keeps its buttons inside the
//   bar; a long label keeps the facts on one line;
// - on the iOS or Android app (and an iPad's PWA) Install on this device leads, 44px or more, in place of the code;
// - Compare sets Rev 1 against Rev 2 as a ledger; the panel has the surface's own chrome and no cloud document's bar;
// - a snapshot whose link is a manage link draws no card, and no manage link reaches the page;
// - every frame passes the contact sheet's measures (appdrop-release-shots.mjs `AUDIT`).
//
//   CHROME=/path/to/chrome node --test test/appdrop-release-browser.test.mjs

import { test, before, after, describe } from "node:test";
import assert from "node:assert/strict";
import { AUDIT, FRAMES, browser, serveLab } from "./appdrop-release-shots.mjs";

const chrome = process.env.CHROME;
if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");

const SHARE = "https://appdrop.app/d/k7Qm2xLp9a";
/** Puts a stand-in clipboard in the page that keeps what was written (a headless page may not write the real one). */
const CLIP = `(() => { window.__copied = []; Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async (t) => { window.__copied.push(t); } } }); return true; })()`;
const text = (sel) => `(document.querySelector(${JSON.stringify(sel)})?.textContent ?? "").replace(/\\s+/g, " ").trim()`;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
/** Presses the button whose words (or name) are `label` inside the card. */
const press = (label) => `(() => { const b = [...document.querySelectorAll(".rbc button, .rbc summary")].find((x) => x.textContent.replace(/\\s+/g, " ").trim() === ${JSON.stringify(label)} || x.getAttribute("aria-label") === ${JSON.stringify(label)}); if (!b) return false; b.click(); return true; })()`;

let lab;
let desk;
let finger;

before(async () => {
  lab = await serveLab();
  desk = await browser(chrome, false);
  await desk.frame(FRAMES.desk);
  finger = await browser(chrome, true);
});
after(async () => {
  desk?.close();
  finger?.close();
  await lab?.close();
});

describe("at a desk", () => {
  test("an iOS build: its icon and facts, the link as a QR code on its light plate, Copy share link copies exactly the link", async () => {
    const drew = await desk.open(lab.base, { surface: "thread", state: "ios" });
    assert.ok(drew.card, "the card is drawn");
    assert.equal(await desk.run(text(".rlc-name")), "Tideline");
    assert.deepEqual(await desk.run(`[...document.querySelectorAll(".rlc-chip")].map((c) => c.textContent.trim())`), ["Update #2", "iOS", "1.4 (42)", "15 MB", "release/1.4"]);
    assert.equal(await desk.run(`document.querySelector(".rlc-icon img")?.getAttribute("src")?.startsWith("data:image/png;base64,iVBORw0KGgo")`), true);
    // The code: an SVG on the light plate, dark modules, a name for a screen reader.
    assert.equal(await desk.run(`document.querySelector(".rlc-qr svg rect")?.getAttribute("fill")`), "#F4F4F1");
    assert.equal(await desk.run(`document.querySelector(".rlc-qr svg path")?.getAttribute("fill")`), "#121311");
    assert.match(await desk.run(`document.querySelector(".rlc-qr svg")?.getAttribute("aria-label") ?? ""`), /QR code for Tideline/);
    assert.equal(await desk.run(text(".rlc-cue")), "Scan with phone camera");
    // No Install on a desk: the phone in hand scans.
    assert.equal(await desk.run(`!!document.querySelector(".rlc-install")`), false);
    await desk.run(CLIP);
    assert.equal(await desk.run(press("Copy share link")), true);
    await sleep(100);
    assert.deepEqual(await desk.run("window.__copied"), [SHARE]);
    assert.match(await desk.run(text(".rlc-btns .u-btn.pri")), /Copied/);
    const open = await desk.run(`(() => { const a = [...document.querySelectorAll(".rbc a")].find((x) => x.textContent.trim() === "Open link"); return a && { href: a.getAttribute("href"), target: a.target, rel: a.rel, drag: a.getAttribute("draggable") }; })()`);
    assert.deepEqual(open, { href: SHARE, target: "_blank", rel: "noopener noreferrer", drag: "false" });
    assert.deepEqual(await desk.run(AUDIT), []);
  });

  test("iPhone's first-time setup is collapsed, then three steps; no relay while Tailscale is off", async () => {
    await desk.open(lab.base, { surface: "thread", state: "ios" });
    assert.equal(await desk.run(`document.querySelector('[data-more="ios-setup"]')?.open`), false);
    assert.equal(await desk.run(`!!document.querySelector('[data-more="relay"]')`), false);
    assert.equal(await desk.run(press("First time on iPhone? (1-time setup)")), true);
    await sleep(50);
    assert.equal(await desk.run(`document.querySelector('[data-more="ios-setup"]').open`), true);
    const steps = await desk.run(`[...document.querySelectorAll('[data-more="ios-setup"] .rlc-steps > li')].map((l) => l.textContent.replace(/\\s+/g, " ").trim())`);
    assert.equal(steps.length, 3);
    assert.match(steps[0], /Safari.*Tuft/);
    assert.match(steps[1], /Apple ID.*Pill never sees your Apple ID/);
    assert.match(steps[2], /Developer Mode/);
  });

  test("with Tailscale connected an iOS build offers the relay, whose Copy copies the command and runs nothing", async () => {
    await desk.open(lab.base, { surface: "thread", state: "ios", tailscale: "on" });
    assert.equal(await desk.run(`document.querySelector('[data-more="relay"]')?.open`), false, "collapsed");
    assert.equal(await desk.run(press("Install over Tailscale relay")), true);
    assert.equal(await desk.run(text('[data-more="relay"] .rlc-cmd code')), "npx appdrop relay");
    assert.equal(await desk.run(text('[data-more="relay"] .rlc-note')), "For a different iPhone, run npx appdrop relay --relink.");
    assert.equal(await desk.run(text('[data-more="relay"] .rlc-why')), "iOS runs one VPN at a time, so with Tailscale on, a relay on a computer in your tailnet stands in for AppDrop's.");
    assert.deepEqual(await desk.run(`[...document.querySelectorAll('[data-more="relay"] .rlc-steps > li')].map((l) => l.textContent.trim())`), [
      "Run the command on a computer in your tailnet.",
      "Scan the QR code it shows with your iPhone, then tap Allow in the browser you set up AppDrop in.",
      "Keep it running: installs and updates go through it.",
    ]);
    await desk.run(CLIP);
    assert.equal(await desk.run(press("Copy command")), true);
    await sleep(100);
    assert.deepEqual(await desk.run("window.__copied"), ["npx appdrop relay"]);
    // Never on another platform's build.
    await desk.open(lab.base, { surface: "thread", state: "android", tailscale: "on" });
    assert.equal(await desk.run(`!!document.querySelector('[data-more="relay"]') || !!document.querySelector('[data-more="ios-setup"]')`), false);
  });

  test("Android Build #1: the glyph for its missing icon and its one-line hint", async () => {
    await desk.open(lab.base, { surface: "thread", state: "android" });
    assert.equal(await desk.run(`document.querySelector(".rlc-icon")?.dataset.fallback`), "true");
    assert.equal(await desk.run(`!!document.querySelector(".rlc-icon img")`), false);
    assert.equal(await desk.run(text(".rlc-chip.is-badge")), "Build #1");
    assert.equal(await desk.run(text(".rlc-hint")), "Tap to download & install");
    assert.deepEqual(await desk.run(AUDIT), []);
  });

  test("a Mac build downloads; its code is one tap away", async () => {
    await desk.open(lab.base, { surface: "thread", state: "macos" });
    assert.equal(await desk.run(text(".rlc-btns .u-btn.pri")), "Download for Mac");
    assert.equal(await desk.run(`document.querySelector(".rlc-btns a.pri")?.getAttribute("href")`), "https://appdrop.app/d/Mc9vE3hYb7");
    assert.equal(await desk.run(text(".rlc-hint")), "Download & open on Mac");
    assert.equal(await desk.run(`!!document.querySelector(".rlc-qr")`), false);
    assert.equal(await desk.run(press("Show QR code")), true);
    await sleep(50);
    assert.equal(await desk.run(`!!document.querySelector(".rlc-qr-more .rlc-qr svg")`), true);
    assert.equal(await desk.run(`document.querySelector(".rlc-qr-t").getAttribute("aria-expanded")`), "true");
  });

  test("the panel beside a thread has the surface's own chrome, never a cloud document's bar", async () => {
    await desk.open(lab.base, { surface: "panel", state: "ios" });
    assert.equal(await desk.run(`!!document.querySelector(".dlv-bar")`), true);
    assert.equal(await desk.run(`!!document.querySelector(".dlv-prov-row, .dlv-prov, .dlv-prov-badge")`), false);
    assert.equal(await desk.run(`!!document.querySelector(".rlc-bundle")`), true, "the bundle id outside a thread's card");
    assert.match(await desk.run(text(".rlc-bundle")), /dev\.pill\.tideline/);
    assert.deepEqual(await desk.run(AUDIT), []);
  });

  test("Compare: Rev 1 against Rev 2, a ledger of what moved, read from a held snapshot and a fetched one", async () => {
    const drew = await desk.open(lab.base, { surface: "compare", state: "ios" });
    assert.ok(drew.delta, "the ledger is drawn");
    const rows = await desk.run(`[...document.querySelectorAll(".rlc-delta .rlc-dr:not(.rlc-dh)")].map((r) => [r.dataset.key, r.dataset.changed, r.querySelector(".rlc-db").textContent.trim(), r.querySelector(".rlc-da").textContent.replace(/\\s+/g, " ").trim()])`);
    assert.deepEqual(rows, [
      ["version", "true", "1.4 (41)", "1.4 (42)"],
      ["size", "true", "14 MB", "15 MB +614 KB"],
      ["revision", "true", "Build #1", "Update #2"],
      ["label", "true", "main", "release/1.4"],
      ["warnings", "true", "None", "1 warning"],
    ]);
    // A table to a screen reader: its header row read, a row header and two cells per field.
    const table = await desk.run(`(() => { const t = document.querySelector(".rlc-delta [role=table]"); if (!t) return null; const h = t.querySelector(".rlc-dh"); return { label: t.getAttribute("aria-label"), headHidden: h.getAttribute("aria-hidden"), headRole: h.getAttribute("role"), heads: [...h.querySelectorAll("[role=columnheader]")].map((c) => c.textContent.trim()), rows: t.querySelectorAll("[role=row]").length, cells: [...t.querySelectorAll(".rlc-dr:not(.rlc-dh)")].map((r) => [r.querySelectorAll("[role=rowheader]").length, r.querySelectorAll("[role=cell]").length]) }; })()`);
    assert.deepEqual(table, { label: "What changed", headHidden: null, headRole: "row", heads: ["Field", "Build #1", "Update #2"], rows: 6, cells: Array(5).fill([1, 2]) });
    // The stepper walks the five fields, never "No differences" beside the ledger.
    assert.equal(await desk.run(`document.body.innerText.includes("No differences")`), false);
  });

  test("Expanded offers no Download, no Upload revised file and no raw Open in appdrop: the card's own links are the way out", async () => {
    const drew = await desk.open(lab.base, { surface: "fullpage", state: "ios" });
    assert.ok(drew.card);
    assert.equal(await desk.run(`!!document.querySelector(".dlv-bar")`), true, "the surface's own chrome");
    assert.equal(await desk.run(`!!document.querySelector(".dlv-download-btn")`), false, "no Download icon");
    assert.equal(await desk.run(`(() => { const b = document.querySelector('.dlv-bar [aria-label="More"]'); if (!b) return false; b.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0, pointerType: "mouse" })); b.click(); return true; })()`), true);
    await sleep(150);
    const items = await desk.run(`[...document.querySelectorAll(".dlv-menu .mi")].map((m) => m.textContent.trim())`);
    assert.ok(items.includes("Copy link"), `More is open: ${items}`);
    for (const gone of ["Download", "Upload revised file", "Open in appdrop", "Open in AppDrop", "Dim paper"]) assert.ok(!items.includes(gone), `${gone} in ${items}`);
    assert.equal(await desk.run(`document.querySelectorAll('.dlv-menu [role="separator"]').length`), 0, "one group of rows, so no rule beside it");
    await desk.run(`document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }))`);
  });

  test("two groups of rows in More have one rule between them, and none before or after", async () => {
    const drew = await desk.open(lab.base, { surface: "fullpage", state: "ios", menu: "files" });
    assert.ok(drew.card);
    assert.equal(await desk.run(`(() => { const b = document.querySelector('.dlv-bar [aria-label="More"]'); if (!b) return false; b.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, button: 0, pointerType: "mouse" })); b.click(); return true; })()`), true);
    await sleep(150);
    const drawn = await desk.run(`[...document.querySelectorAll('.dlv-menu :is(.mi, [role="separator"])')].map((m) => (m.matches(".mi") ? m.textContent.trim() : "---"))`);
    assert.deepEqual(drawn, ["Open in Files", "---", "Copy link"]);
    await desk.run(`document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }))`);
  });

  test("with nothing to put in More there is no More, dark or light, Expanded or beside a thread", async () => {
    const more = `!!document.querySelector('.dlv-bar [aria-label="More"]')`;
    for (const mode of ["ink", "paper"]) {
      for (const surface of ["fullpage", "panel"]) {
        await desk.open(lab.base, { surface, state: "ios", mode });
        assert.equal(await desk.run(more), true, `${surface} ${mode}: More, for its Copy link`);
        const drew = await desk.open(lab.base, { surface, state: "ios", mode, menu: "empty" });
        assert.ok(drew.card, `${surface} ${mode}`);
        assert.equal(await desk.run(`!!document.querySelector(".dlv-bar")`), true, `${surface} ${mode}: the bar stays`);
        assert.equal(await desk.run(more), false, `${surface} ${mode}: no More with nothing in it`);
      }
    }
  });

  test("a snapshot whose link is a manage link draws no card, and no manage link reaches the page", async () => {
    const drew = await desk.open(lab.base, { surface: "thread", state: "bad" });
    assert.equal(drew.card, false);
    assert.equal(drew.refused, true);
    assert.equal(await desk.run(`/\\/manage|mk_secret/.test(document.body.innerHTML)`), false);
  });
});

describe("an Apple Vision Pro build", () => {
  /** What a visionOS card draws, wherever it stands. */
  const drawn = (b) =>
    b.run(`(() => ({
      chip: document.querySelector(".rlc-chip.is-platform")?.textContent.trim(),
      build: document.querySelector(".rbc")?.dataset.build,
      hint: document.querySelector(".rlc-hint")?.textContent.trim(),
      pri: [...document.querySelectorAll(".rlc-btns > .u-btn")].map((x) => [x.textContent.replace(/\\s+/g, " ").trim(), x.classList.contains("pri")]),
      install: !!document.querySelector("a.rlc-install"),
      qr: !!document.querySelector(".rlc-qr, .rlc-qr-t, .rlc-cue"),
      iphone: !!document.querySelector('[data-more="ios-setup"], [data-more="relay"]') || /iPhone|Tailscale/.test(document.querySelector(".rbc")?.textContent ?? ""),
    }))()`);
  /** Where the card's parts stand: the name's row, the facts' lines, the link bar's, and the thread card's shell. */
  const laid = (b) =>
    b.run(`(() => {
      const box = (s) => document.querySelector(s)?.getBoundingClientRect();
      const mid = (r) => r && Math.round(r.top + r.height / 2);
      const facts = [...document.querySelectorAll(".rlc-chips > .rlc-chip")].map((c) => Math.round(c.getBoundingClientRect().top));
      const crop = document.querySelector(".dlc[data-release=true] > .dlc-crop.dlc-live");
      return {
        badgeOnNameRow: Math.abs(mid(box(".rlc-name")) - mid(box(".rlc-chip.is-badge"))) <= 2,
        factLines: new Set(facts).size,
        bar: getComputedStyle(document.querySelector(".rlc-link")).display,
        urlBesideButtons: Math.abs(mid(box(".rlc-url")) - mid(box(".rlc-btns"))) <= 2,
        inset: crop ? getComputedStyle(crop).marginLeft : null,
        canvas: [".dlv", ".dlv-canvas"].map((c) => getComputedStyle(document.querySelector(".dlc-live " + c)).backgroundColor).join(" "),
      };
    })()`);
  const VISION = { chip: "visionOS", build: "visionos", hint: "Open the link in Safari on Apple Vision Pro", pri: [["Copy share link", true], ["Open link", false]], install: false, qr: false, iphone: false };

  test("at a desk: visionOS, Copy share link leads, no code to scan, and none of iPhone's setup or relay with Tailscale on", async () => {
    await desk.open(lab.base, { surface: "thread", state: "visionos", tailscale: "on" });
    assert.deepEqual(await drawn(desk), VISION);
    // One surface under the head (no page inset in a frame), the pill on the name's row, the facts on one line, and the
    // address and its buttons one bar.
    assert.deepEqual(await laid(desk), { badgeOnNameRow: true, factLines: 1, bar: "flex", urlBesideButtons: true, inset: "0px", canvas: "rgba(0, 0, 0, 0) rgba(0, 0, 0, 0)" });
    await desk.run(CLIP);
    assert.equal(await desk.run(press("Copy share link")), true);
    await sleep(100);
    assert.deepEqual(await desk.run("window.__copied"), [SHARE], "the iPhone app's own link");
    assert.deepEqual(await desk.run(AUDIT), []);
  });

  test("on the iOS app, a phone's browser and a tablet: never Install on this device, never a code", async () => {
    for (const [frame, q] of [
      [FRAMES.phone, { device: "ios" }],
      [FRAMES.phone, { ua: "iphone" }],
      [FRAMES.tablet, {}],
    ]) {
      await finger.frame(frame);
      await finger.open(lab.base, { surface: "thread", state: "visionos", tailscale: "on", ...q });
      assert.deepEqual(await drawn(finger), VISION, `${frame.name} ${JSON.stringify(q)}`);
      const at = await laid(finger);
      assert.equal(at.badgeOnNameRow, true, frame.name);
      assert.equal(at.factLines, 1, `${frame.name}: visionOS, version, size and label on one line, no orphan`);
      // A phone's card is too narrow for one bar: the address over the buttons, stacked the card's width.
      if (frame === FRAMES.phone) assert.deepEqual([at.bar, at.urlBesideButtons], ["grid", false]);
      assert.deepEqual(await finger.run(AUDIT), []);
    }
  });
});

describe("a phone with room for one bar", () => {
  /** The link where a phone has room for one bar: the address shown, the buttons inside the bar, each a thumb's size. */
  const bar = (b) =>
    b.run(`(() => {
      const link = document.querySelector(".rlc-link").getBoundingClientRect();
      const url = document.querySelector(".rlc-url > span").getBoundingClientRect();
      const btns = [...document.querySelectorAll(".rlc-btns > .u-btn")].map((x) => x.getBoundingClientRect());
      return {
        phone: document.querySelector(".rbc")?.dataset.phone ?? null,
        bar: getComputedStyle(document.querySelector(".rlc-link")).display,
        url: url.width > 80,
        inside: btns.length === 2 && btns.every((r) => r.left >= link.left - 0.5 && r.right <= link.right + 0.5),
        thumbs: btns.every((r) => r.height >= 44),
      };
    })()`);
  const ROOM = { phone: "true", bar: "flex", url: true, inside: true, thumbs: true };

  test("a phone on its side (844x390): one bar, the address shown and both buttons inside it", async () => {
    await finger.frame({ name: "phone-l", width: 844, height: 390, finger: true });
    await finger.open(lab.base, { surface: "thread", state: "visionos" });
    assert.deepEqual(await bar(finger), ROOM);
    assert.deepEqual(await finger.run(AUDIT), []);
  });

  test("a window 560px wide (a phone's window, the link 480px or more): one bar as well", async () => {
    await desk.frame({ name: "narrow", width: 560, height: 800, finger: false });
    try {
      await desk.open(lab.base, { surface: "thread", state: "visionos" });
      assert.deepEqual(await bar(desk), ROOM);
      assert.deepEqual(await desk.run(AUDIT), []);
    } finally {
      await desk.frame(FRAMES.desk);
    }
  });

  test("a label of 60 characters on a phone keeps the facts on one line, the label cut short, never a line opening on a hairline", async () => {
    await finger.frame(FRAMES.phone);
    await finger.open(lab.base, { surface: "thread", state: "visionos" });
    const facts = await finger.run(`(() => {
      const label = document.querySelector(".rlc-chip.is-label > span");
      label.textContent = "feature/" + "x".repeat(52);
      const ul = document.querySelector(".rlc-chips").getBoundingClientRect();
      const tops = new Set([...document.querySelectorAll(".rlc-chips > .rlc-chip")].map((c) => Math.round(c.getBoundingClientRect().top)));
      const l = label.getBoundingClientRect();
      return { lines: tops.size, cut: label.scrollWidth > label.clientWidth, within: l.right <= ul.right + 0.5 };
    })()`);
    assert.deepEqual(facts, { lines: 1, cut: true, within: true });
    assert.deepEqual(await finger.run(AUDIT), []);
  });
});

describe("right to left", () => {
  // Each isolate's characters, line by line, in the order they are written: "15 MB", never "MB 15"; a sentence's full
  // stop after its last word. An element whose own direction is right to left is failed, not passed over.
  const ORDER = `(() => {
    const out = { said: [], bad: [] };
    for (const el of document.querySelectorAll(".rbc bdi, .rbc [dir], .rlc-delta bdi")) {
      if (!el.getClientRects().length) continue;
      const words = el.textContent.replace(/\\s+/g, " ").trim(), chars = [];
      const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
      for (let t = walk.nextNode(); t; t = walk.nextNode())
        for (let i = 0; i < t.data.length; i++) {
          if (!t.data[i].trim()) continue;
          const r = document.createRange();
          r.setStart(t, i); r.setEnd(t, i + 1);
          const b = r.getBoundingClientRect();
          if (b.width > 0) chars.push(b);
        }
      if (!chars.length) continue;
      out.said.push(words);
      for (let i = 1; i < chars.length; i++) {
        const a = chars[i - 1], b = chars[i], line = a.top < b.bottom - 2 && b.top < a.bottom - 2;
        if (line && b.left < a.left) { out.bad.push(words); break; }
      }
    }
    return out;
  })()`;
  const rtl = (on) => `(${on ? 'document.documentElement.dir = "rtl"' : 'document.documentElement.removeAttribute("dir")'}, true)`;

  test("a size, a version, an extension and every sentence keep their order (itm_01MAFXPBTZTMNYBWS13W6NRHXF)", async () => {
    try {
      for (const [b, frame] of [[desk, FRAMES.desk], [finger, FRAMES.phone]]) {
        await b.frame(frame);
        await b.open(lab.base, { surface: b === desk ? "fullpage" : "mobile", state: "ios-setup" });
        await b.run(rtl(true));
        await sleep(100);
        const { said, bad } = await b.run(ORDER);
        for (const token of ["15 MB", "1.4 (42)", ".ipa"]) assert.ok(said.includes(token), `${token} is an isolate of its own: ${JSON.stringify(said)}`);
        assert.ok(said.filter((s) => s.endsWith(".")).length >= 5, `the setup's and the relay's sentences: ${JSON.stringify(said)}`);
        assert.deepEqual(bad, [], "out of order right to left");
        // The hairline before the label stays between it and the size, on the label's right.
        assert.equal(await b.run(`(() => { const li = document.querySelector(".rlc-chip.is-label"), w = li.querySelector("span"); return getComputedStyle(li).direction === "rtl" && w.getBoundingClientRect().right < li.getBoundingClientRect().right - 8; })()`), true, "the label's hairline on the row's side");
      }
      await desk.open(lab.base, { surface: "compare", state: "ios" });
      await desk.run(rtl(true));
      await sleep(100);
      const { said, bad } = await desk.run(ORDER);
      for (const token of ["14 MB", "15 MB", "1.4 (41)", "1.4 (42)", "+614 KB"]) assert.ok(said.includes(token), `${token} in the ledger: ${JSON.stringify(said)}`);
      assert.deepEqual(bad, [], "Compare's ledger out of order right to left");
    } finally {
      for (const b of [desk, finger]) await b.run(rtl(false));
      await desk.frame(FRAMES.desk);
    }
  });
});

describe("in hand", () => {
  test("the iOS app on a phone: Install on this device leads, a thumb's size, with Copy share link and no code", async () => {
    await finger.frame(FRAMES.phone);
    await finger.open(lab.base, { surface: "thread", state: "ios", device: "ios" });
    const install = await finger.run(`(() => { const a = document.querySelector("a.rlc-install"); if (!a) return null; const r = a.getBoundingClientRect(); return { href: a.getAttribute("href"), target: a.target, rel: a.rel, pri: a.classList.contains("pri"), h: Math.round(r.height), words: a.textContent.trim() }; })()`);
    assert.deepEqual(install, { href: SHARE, target: "_blank", rel: "noopener noreferrer", pri: true, h: install?.h, words: "Install on this device" });
    assert.ok(install.h >= 44, `${install.h}px`);
    assert.equal(await finger.run(`!!document.querySelector(".rlc-qr")`), false, "no code on the phone in hand");
    assert.equal(await finger.run(`!!document.querySelector(".rlc-qr-t")`), false, "nor one a tap away");
    await finger.run(CLIP);
    assert.equal(await finger.run(press("Copy share link")), true);
    await sleep(100);
    assert.deepEqual(await finger.run("window.__copied"), [SHARE]);
    assert.deepEqual(await finger.run(AUDIT), []);
  });

  test("an Android build on the iOS app is not offered to install here; on the Android app it is", async () => {
    await finger.frame(FRAMES.phone);
    await finger.open(lab.base, { surface: "thread", state: "android", device: "ios" });
    assert.equal(await finger.run(`!!document.querySelector("a.rlc-install")`), false);
    assert.equal(await finger.run(text(".rlc-btns .u-btn.pri")), "Copy share link", "Copy share link leads when it can't install here");
    await finger.open(lab.base, { surface: "thread", state: "android", device: "android" });
    assert.equal(await finger.run(text("a.rlc-install")), "Install on this device");
    assert.equal(await finger.run(text(".rlc-hint")), "Tap to download & install");
  });

  test("in a phone's browser, a build for the other system is not offered to install; for its own it is", async () => {
    await finger.frame(FRAMES.phone);
    await finger.open(lab.base, { surface: "thread", state: "ios", ua: "android" });
    assert.equal(await finger.run(`!!document.querySelector("a.rlc-install")`), false, "an iOS build in Android's Chrome");
    assert.equal(await finger.run(text(".rlc-btns .u-btn.pri")), "Copy share link");
    await finger.open(lab.base, { surface: "thread", state: "android", ua: "iphone" });
    assert.equal(await finger.run(`!!document.querySelector("a.rlc-install")`), false, "an Android build in iPhone's Safari");
    await finger.open(lab.base, { surface: "thread", state: "ios", ua: "iphone" });
    assert.equal(await finger.run(text("a.rlc-install")), "Install on this device");
    await finger.open(lab.base, { surface: "thread", state: "android", ua: "android" });
    assert.equal(await finger.run(text("a.rlc-install")), "Install on this device");
  });

  test("a Mac build on a phone: Copy share link leads, above Open link, each a thumb's size", async () => {
    await finger.frame(FRAMES.phone);
    await finger.open(lab.base, { surface: "thread", state: "macos" });
    const btns = await finger.run(`[...document.querySelectorAll(".rlc-btns > .u-btn")].map((b) => { const r = b.getBoundingClientRect(); return { words: b.textContent.trim(), pri: b.classList.contains("pri"), top: Math.round(r.top), h: Math.round(r.height) }; })`);
    assert.deepEqual(btns.map((b) => [b.words, b.pri]), [["Copy share link", true], ["Open link", false]]);
    assert.ok(btns[0].top < btns[1].top, "the primary on top");
    assert.ok(btns.every((b) => b.h >= 44), JSON.stringify(btns));
    assert.deepEqual(await finger.run(AUDIT), []);
  });

  test("a tablet (an iPad's PWA, no app): Install on this device, and its code one tap away for another phone", async () => {
    await finger.frame(FRAMES.tablet);
    await finger.open(lab.base, { surface: "thread", state: "ios" });
    assert.equal(await finger.run(text("a.rlc-install")), "Install on this device");
    assert.equal(await finger.run(`!!document.querySelector(".rlc-qr")`), false);
    assert.equal(await finger.run(press("Show QR code")), true);
    await sleep(50);
    assert.equal(await finger.run(`!!document.querySelector(".rlc-qr-more svg")`), true);
    assert.deepEqual(await finger.run(AUDIT), []);
  });

  test("the phone's Full screen and a Notice's page in Inbox draw the card whole, with every measure clean", async () => {
    await finger.frame(FRAMES.phone);
    for (const surface of ["mobile", "notice"]) {
      for (const mode of ["ink", "paper"]) {
        const drew = await finger.open(lab.base, { surface, state: "ios", mode });
        assert.ok(drew.card, `${surface} ${mode}`);
        assert.deepEqual(await finger.run(AUDIT), [], `${surface} ${mode}`);
        assert.deepEqual(finger.said, [], `${surface} ${mode}: nothing thrown`);
      }
    }
  });
});

describe("a release's card under a finger", () => {
  test("the command it says is selected at rest, though a held finger on its card opens the file's menu", async () => {
    const J = JSON.stringify;
    const pick = (sel) => finger.run(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return null; const s = getSelection(); s.removeAllRanges(); const r = document.createRange(); r.selectNodeContents(e); s.addRange(r); const got = s.toString().replace(/\\s+/g, " ").trim(); s.removeAllRanges(); return { got, all: e.textContent.replace(/\\s+/g, " ").trim(), may: getComputedStyle(e).userSelect }; })()`);
    for (const frame of Object.values(FRAMES).filter((f) => f.finger)) {
      await finger.frame(frame);
      await finger.open(lab.base, { surface: "thread", state: "ios", tailscale: "on" });
      assert.equal(await finger.run(`matchMedia("(any-pointer: coarse)").matches`), true);
      assert.equal(await finger.run(press("Install over Tailscale relay")), true);
      const code = await pick('[data-deliverable] .dlc-live [data-more="relay"] .rlc-cmd code');
      assert.deepEqual([code?.got, code?.may !== "none"], ["npx appdrop relay", true], `${frame.width}: ${J(code)}`);
      const head = await pick("[data-deliverable] > .dlc-head .dlc-name");
      assert.deepEqual([head.got, head.may], ["", "none"], `${frame.width}, the card's head: ${J(head)}`);
    }
  });
});
