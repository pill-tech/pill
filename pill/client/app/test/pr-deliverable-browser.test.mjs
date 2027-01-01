// NI-W2 in a real headless Chrome: the lab (test/fixtures/pr-deliverable-lab: the real Deliverable Surface and pull
// request adapter, the real pre-flight approval part and its pull request actions, under the app's stylesheets, the hub
// stood in) pressed as the member presses it. Pinned here:
// - a thread's card is live: its state, `acme/atlas #4182` and its title, the capsule of its two branches, the map of its
//   files, the ring of its checks and its reviewers, each opened to its list by its tile, and only Refresh and Open on
//   GitHub at its first line's end (no action bar); its link opens with no opener or referrer and is never dragged;
// - the map says each file's name on one line, whole or cut before its extension, at every width, right to left too;
// - the Side Panel adds the actions on one row, what is recommended first (Merge once nothing stands in its way and every
//   check passed, else Approve; an ask offers what it recommends and never the other): Request changes opens one borderless composer in
//   the bar's place with its own Cancel and Request changes (never sent empty); Merge says its method, asks for a second
//   press (Cancel, Escape and any change to the card take the first back), then sends the method picked and the head it
//   was read at, and a refusal is said as the hub said it;
// - GitLab offers Squash and Merge commit (never Rebase), a draft's Merge not pressable; a merged Forgejo one no actions;
// - Compare draws each field that moved, rev 1 beside rev 2; Expanded on a desktop is one centred 720px column;
// - an ask's page in Inbox shows the live card and the actions, sent with the ask and its part, Decline its own No;
// - a snapshot that breaks its shape draws no card;
// - every frame passes the pictures' measures (pr-deliverable-shots.mjs `AUDIT`): no sideways scroll at 390, nothing
//   within 8px of the sides, every control 44px under a finger, full pills, no line, ring or shadow, no mid-dot; in
//   Windows' High Contrast every part keeps an edge in the system's colours.
//
//   CHROME=/path/to/chrome node --test test/pr-deliverable-browser.test.mjs

import { test, before, after, describe } from "node:test";
import assert from "node:assert/strict";
import { browser } from "./appdrop-release-shots.mjs";
import { freePort } from "./browser.mjs";
import { forcedColors } from "./ring.mjs";
import { AUDIT } from "./pr-deliverable-shots.mjs";
import { LAB_PATH, labServer } from "./fixtures/pr-deliverable-lab/lab.mjs";
import { GITHUB_R2, GITHUB_READY } from "./fixtures/pr-deliverable-lab/snapshots.mjs";

const chrome = process.env.CHROME;
if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");

const J = JSON.stringify;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const FRAMES = {
  desk: { name: "desk", width: 1440, height: 900, finger: false },
  tablet: { name: "tablet", width: 834, height: 1194, finger: true },
  phone: { name: "phone", width: 390, height: 844, finger: true },
};
const LAB_AUDIT = AUDIT(".fpr, .fpr-delta, .fpp-acts", { page: true });
/** Past the half second Confirm and Cancel take no press for. */
const ARMED = 600;
const REJECT = "Pull request has new commits \u2014 refresh first";

const text = (sel) => `(document.querySelector(${J(sel)})?.textContent ?? "").replace(/\\s+/g, " ").trim()`;
const texts = (sel) => `[...document.querySelectorAll(${J(sel)})].map((x) => x.textContent.replace(/\\s+/g, " ").trim())`;
/** Presses the control whose words are `label` inside `scope`. */
const press = (label, scope = ".fpr, .fpp-acts") =>
  `(() => { const b = [...document.querySelectorAll(${J(scope)})].flatMap((s) => [...s.querySelectorAll("button")]).find((x) => x.textContent.replace(/\\s+/g, " ").trim() === ${J(label)} && !x.closest("[hidden]")); if (!b) return "none"; if (b.disabled) return "disabled"; b.click(); return true; })()`;
/** Presses the one control `sel` finds: false when it is not there or not pressable. */
const hit = (sel) => `(() => { const b = document.querySelector(${J(sel)}); if (!b || b.disabled) return false; b.click(); return true; })()`;
const there = (sel) => `!!document.querySelector(${J(sel)})`;
/** The chevron of the tile named `key` (`checks`), pressed to open its list; the counts beside its drawing, as a reader hears them. */
const fold = (key) => `.fpr-tile[data-key="${key}"] .fpr-more`;
const counts = (key) => texts(`.fpr-tile[data-key="${key}"] .fpr-tally > .u-sr`);
const opened = `[...document.querySelectorAll('.fpr-more[aria-expanded="true"]')].map((b) => b.closest(".fpr-tile").dataset.key)`;
/** What each place on the map says: its name as it is drawn (none where it has no room), and its lines. */
const PLACES = `[...document.querySelectorAll(".fpr-place")].map((p) => ({ says: p.getAttribute("aria-label"), name: p.querySelector(".fpr-place-n")?.textContent ?? "", whole: p.dataset.name === "whole", lines: p.querySelector(".fpr-place-d")?.textContent ?? "" }))`;
const type = (sel, words) =>
  `(() => { const t = document.querySelector(${J(sel)}); if (!t) return false; const set = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value").set; set.call(t, ${J(words)}); t.dispatchEvent(new Event("input", { bubbles: true })); return true; })()`;
/** The card's quiet controls, by the names a reader hears. */
const UTILITY = `[...document.querySelectorAll(".fpr-util > *")].map((x) => x.getAttribute("aria-label"))`;
/** The icons at the end of the card's first line, its shell's own (Beside, Open) among them: one line, its state's own (its repository may wrap under it), one edge apart. */
const ICONS = `(() => { const x = [...document.querySelectorAll(".fpr-util > *, .dlc-act")].map((e) => e.getBoundingClientRect()).sort((a, b) => a.left - b.left), state = document.querySelector(".fpr-state").getBoundingClientRect(); return { n: x.length, step: [...new Set(x.slice(1).map((r, i) => Math.round(r.left - x[i].left)))], off: Math.max(...x.map((r) => Math.abs(r.top + r.height / 2 - state.top - state.height / 2))) <= 1, clear: state.right <= x[0].left }; })()`;
const sent = (name) => `(globalThis.__prLab.sent || []).filter((s) => s.name === ${J(name)}).map((s) => s.args)`;

/** Waits until `expr` (an expression in the page) is truthy, at most `ms`: its last value. */
async function until(b, expr, ms = 10_000) {
  const t0 = Date.now();
  let v;
  while (!(v = await b.run(expr).catch(() => null)) && Date.now() - t0 < ms) await sleep(50);
  return v;
}
/** The commands sent so far by `name`, once at least `n` were (the hub's wrappers load at the first press). */
const sentSoon = (b, name, n = 1) => until(b, `(() => { const s = ${sent(name)}; return s.length >= ${n} ? s : null; })()`).then((v) => v ?? []);

let lab;
let base;
let desk;
let finger;

/** Opens the lab at `at` and waits until it says it drew, `ms` at most. */
async function open(b, at, ms = 30_000) {
  await b.goto(`${base}?${new URLSearchParams(at)}`);
  const t0 = Date.now();
  while (!(await b.run("!!window.__prLabDrawn").catch(() => false))) {
    if (Date.now() - t0 > ms) throw new Error(`${J(at)}: the lab did not draw (${b.said.join(" | ").slice(0, 2000)})`);
    await sleep(100);
  }
  await b.run("document.fonts.ready.then(() => true)");
  await sleep(200);
  return b.run("window.__prLabDrawn");
}

before(async () => {
  const port = await freePort();
  lab = await labServer({ port });
  await lab.listen();
  base = `http://127.0.0.1:${port}${LAB_PATH}`;
  desk = await browser(chrome, false);
  await desk.frame(FRAMES.desk);
  finger = await browser(chrome, true);
  // Vite compiles the app's modules at the first page: here, not in the first test's time.
  await open(desk, { surface: "thread", state: "github" }, 180_000);
});
after(async () => {
  desk?.close();
  finger?.close();
  await lab?.close();
});

describe("at a desk", () => {
  test("a thread's card: the capsule, the map, the ring and the reviewers, each opened by its tile; only Refresh and Open on GitHub", async () => {
    const drew = await open(desk, { surface: "thread", state: "github" });
    assert.ok(drew.card, "the card is drawn");
    assert.equal(await desk.run(text(".fpr-repo")), "acme/atlas");
    assert.equal(await desk.run(text(".fpr-ref")), "#4182");
    assert.equal(await desk.run(text(".fpr-state")), "Open");
    assert.equal(await desk.run(text(".fpr-title")), GITHUB_R2.title);
    assert.equal(await desk.run(`document.querySelector(".fpr-mark")?.dataset.forge`), "github");
    // The capsule: its two branches, held apart by what stands in the way.
    assert.deepEqual(await desk.run(texts(".fpr-cap .fpr-br")), ["feat/settlement-stream", "main"]);
    assert.equal(await desk.run(text(".fpr-author")), "dana-okafor");
    assert.equal(await desk.run(text(".fpr-sha")), "c41d07e");
    assert.equal(await desk.run(text(".fpr-word")), "Blocked");
    assert.deepEqual(await desk.run(`(() => { const c = document.querySelector(".fpr-cap"); return { tone: c.dataset.tone, says: c.getAttribute("aria-label"), gate: !!c.querySelector(".fpr-seam > .fpr-disc") }; })()`), { tone: "blocked", says: "feat/settlement-stream into main, by dana-okafor, at c41d07e, Blocked", gate: true });
    // The board: figures and counts, an arc a check, a face a reviewer.
    assert.deepEqual(await desk.run(texts(".fpr-tile .fpr-diff > *")), ["+344", "\u221252"]);
    assert.deepEqual(await desk.run(counts("changes")), ["10 files", "5 commits"]);
    assert.equal(await desk.run(text(".fpr-ring-n")), "4/6");
    assert.deepEqual(await desk.run(`[...document.querySelectorAll(".fpr-arc")].map((a) => a.dataset.state)`), ["passed", "passed", "passed", "passed", "failed", "running"]);
    assert.deepEqual(await desk.run(counts("checks")), ["1 failed", "1 running"]);
    assert.deepEqual(await desk.run(`[...document.querySelectorAll(".fpr-jury .fpr-face")].map((f) => f.dataset.verdict)`), ["approved", "approved", "commented"]);
    assert.equal(await desk.run(text(".fpr-jury .fpr-score")), "2/3approved");
    // Every tile closed until it is pressed; one opens in the other's place; pressed again, closed again.
    assert.deepEqual(await desk.run(opened), []);
    assert.equal(await desk.run(there(".fpr-chips, .fpr-files")), false);
    assert.equal(await desk.run(hit(fold("changes"))), true);
    await sleep(80);
    assert.equal(await desk.run(`document.querySelectorAll(".fpr-files > .fpr-file").length`), 10);
    assert.deepEqual(await desk.run(`[...document.querySelectorAll(".fpr-file")].slice(0, 3).map((x) => [x.querySelector(".fpr-fs").textContent.trim(), x.querySelector(".fpr-fp").textContent])`), [["A", "crates/ledger/src/settlement/stream.rs"], ["M", "crates/ledger/src/reconciler.rs"], ["M", "crates/ledger/src/settlement/mod.rs"]], "the heaviest first");
    // Each side of a file's lines alone where it has one; the name never cut.
    const figures = await desk.run(`Object.fromEntries([...document.querySelectorAll(".fpr-file")].map((li) => [li.querySelector(".fpr-fp").textContent, [...li.querySelectorAll(".fpr-n")].map((x) => x.textContent)]))`);
    assert.deepEqual(figures["crates/ledger/src/settlement/stream.rs"], ["+164", ""]);
    assert.deepEqual(figures["crates/ledger/src/legacy_batch_writer.rs"], ["", "\u22128"]);
    assert.deepEqual(figures["crates/ledger/src/reconciler.rs"], ["+79", "\u221224"]);
    assert.deepEqual(figures["Cargo.lock"], ["", ""]);
    assert.equal(await desk.run(`[...document.querySelectorAll(".fpr-fp .fpr-keep")].every((n) => n.scrollWidth <= n.clientWidth + 1)`), true, "every file's name whole");
    assert.deepEqual(await desk.run(LAB_AUDIT), []);
    await desk.run(hit(fold("checks")));
    await sleep(80);
    assert.deepEqual(await desk.run(opened), ["checks"], "in the files' place");
    assert.deepEqual(await desk.run(`[...document.querySelectorAll(".fpr-ck")].map((li) => [li.querySelector(".fpr-chip-n").textContent, li.querySelector(".u-sr").textContent])`), [
      ["ci / unit (node 24)", "Failed"],
      ["e2e / chromium", "Running"],
      ["ci / build", "Passed"],
      ["ci / unit (node 22)", "Passed"],
      ["lint", "Passed"],
      ["codecov/patch", "Passed"],
    ], "a failure first");
    assert.equal(await desk.run(`document.querySelector(".fpr-ck .fpr-chip").title`), "Failed: 2 failed: settlement_stream::resumes_after_gap");
    assert.deepEqual(await desk.run(LAB_AUDIT), []);
    // Pressed anywhere, a tile opens as its chevron does.
    await desk.run(`(document.querySelector('.fpr-tile[data-key="reviews"] .fpr-jury').click(), true)`);
    await sleep(80);
    assert.deepEqual(await desk.run(opened), ["reviews"]);
    assert.deepEqual(await desk.run(`[...document.querySelectorAll(".fpr-rv")].map((li) => [li.querySelector(".fpr-chip-n").textContent, li.querySelector(".fpr-chip-v").textContent])`), [["priya-n", "Approved"], ["marcus-lindqvist", "Approved"], ["tomas-k", "Commented"]]);
    assert.deepEqual(await desk.run(LAB_AUDIT), []);
    await desk.run(hit(fold("reviews")));
    await sleep(80);
    assert.deepEqual(await desk.run(opened), []);
    // Refresh and Open on GitHub, and nothing that acts on the pull request.
    assert.deepEqual(await desk.run(UTILITY), ["Refresh", "Open on GitHub"]);
    assert.equal(await desk.run(`document.querySelector(".fpr").lastElementChild.className`), "fpr-board", "nothing under its tiles");
    assert.deepEqual(await desk.run(ICONS), { n: 3, step: [32], off: true, clear: true }, "Refresh, Open on GitHub and Beside, one line");
    assert.equal(await desk.run(`!!document.querySelector(".fpr-bar")`), false);
    const out = await desk.run(`(() => { const a = document.querySelector(".fpr-out"); return a && { href: a.getAttribute("href"), target: a.target, rel: a.rel, drag: a.getAttribute("draggable") }; })()`);
    assert.deepEqual(out, { href: GITHUB_R2.url, target: "_blank", rel: "noopener noreferrer", drag: "false" });
    assert.equal(await desk.run(`!!document.querySelector(".dlc-crop.dlc-live [inert], .dlc-crop.dlc-live[aria-hidden]")`), false, "pressed where it is");
    assert.deepEqual(await desk.run(LAB_AUDIT), []);
  });

  test("the map: each file on one line, whole, its path on its place; right to left it starts on the right, its words as they are", async () => {
    for (const [at, first] of [
      [{ surface: "thread", state: "github" }, "stream.rs"],
      [{ surface: "panel", state: "github" }, "stream.rs"],
      [{ surface: "fullpage", state: "github" }, "stream.rs"],
      [{ surface: "panel", state: "gitlab" }, "plan_diff.tf"],
      [{ surface: "panel", state: "forgejo" }, "thumbs.go"],
    ]) for (const dir of ["ltr", "rtl"]) {
      await open(desk, { ...at, dir });
      const places = await desk.run(PLACES);
      const named = places.filter((p) => !/ more files?$/.test(p.says));
      assert.equal(named[0].name, first, J({ at, dir }));
      assert.ok(named.length >= 2 && named.every((p) => p.whole && p.name === p.says.split(", ")[0].split("/").pop()), J({ at, dir, places }));
      const side = await desk.run(`(() => { const m = document.querySelector(".fpr-map").getBoundingClientRect(), p = document.querySelector(".fpr-place").getBoundingClientRect(); return { left: Math.round(p.left - m.left), right: Math.round(m.right - p.right) }; })()`);
      assert.equal(side[dir === "rtl" ? "right" : "left"], 0, J({ at, dir, side }));
      assert.deepEqual(await desk.run(LAB_AUDIT), [], J({ at, dir }));
    }
    await open(desk, { surface: "thread", state: "github" });
    assert.equal((await desk.run(PLACES))[0].says, "crates/ledger/src/settlement/stream.rs, +164");
  });

  test("one check alone is a whole ring; two or more an arc each", async () => {
    const arcs = `[...document.querySelectorAll(".fpr-gauge .fpr-arc")].map((a) => ({ state: a.dataset.state, drawn: a.getTotalLength() }))`;
    await open(desk, { surface: "thread", state: "balanced" });
    const [one, ...rest] = await desk.run(arcs);
    assert.deepEqual([one.state, rest.length], ["passed", 0]);
    assert.ok(Math.abs(one.drawn - 2 * Math.PI * 33) < 2, `the whole circle: ${one.drawn}`);
    assert.equal(await desk.run(text(".fpr-ring-n")), "1/1");
    await open(desk, { surface: "thread", state: "github" });
    assert.ok((await desk.run(arcs)).every((a) => a.drawn > 5));
  });

  test("a closed Checks tile says every count to a reader, once, what passed too", async () => {
    const heard = `(() => { const t = document.querySelector('.fpr-tile[data-key="checks"] .fpr-gauge').cloneNode(true); t.querySelectorAll("[aria-hidden=true]").forEach((x) => x.remove()); return t.textContent.trim(); })()`;
    for (const [state, says] of [["github", "1 failed, 1 running, 4 passed"], ["gitlab", "1 running, 1 queued, 3 passed, 1 skipped"], ["balanced", "1 passed"]]) {
      await open(desk, { surface: "thread", state });
      assert.equal(await desk.run(heard), says, state);
    }
  });

  test("a rewrite's map: no edge through a name, at a desk and beside a thread, right to left too", async () => {
    for (const surface of ["thread", "panel", "fullpage"]) for (const dir of ["ltr", "rtl"]) for (const mode of ["ink", "paper"]) {
      await open(desk, { surface, state: "balanced", dir, mode });
      assert.ok((await desk.run(PLACES)).length >= 3);
      assert.deepEqual(await desk.run(LAB_AUDIT), [], J({ surface, dir, mode }));
    }
    // Low places are split side to side, from the side the line starts on.
    const ways = `[...new Set([...document.querySelectorAll(".fpr-place[data-beside]")].map((p) => /^linear-gradient\\((\\d+deg)/.exec(getComputedStyle(p).backgroundImage)?.[1]))]`;
    for (const [dir, way] of [["ltr", "90deg"], ["rtl", "270deg"]]) {
      await open(desk, { surface: "thread", state: "github", dir });
      assert.deepEqual(await desk.run(ways), [way], dir);
    }
    // The audit sees an edge through a name when there is one.
    await open(desk, { surface: "thread", state: "github" });
    await desk.run(`(() => { const p = document.querySelector(".fpr-place"); p.style.setProperty("--add", ((15 / p.offsetHeight) * 100) + "%"); return true; })()`);
    assert.ok((await desk.run(LAB_AUDIT)).some((f) => /an edge through/.test(f)));
  });

  test("Compare's earlier side: its shapes faded, its words read as well as any; the audit sees one that fades them", async () => {
    for (const mode of ["ink", "paper"]) {
      await open(desk, { surface: "compare", state: "github", mode });
      const faded = await desk.run(`[...document.querySelectorAll(".fpr-side[data-side=before] *")].filter((x) => Number(getComputedStyle(x).opacity) < 1).map((x) => (x.className?.baseVal ?? x.className) || x.tagName)`);
      assert.deepEqual([...new Set(faded)].sort(), ["fpr-mini", "fpr-ribbon", "svg"], mode);
      assert.deepEqual(await desk.run(LAB_AUDIT), [], mode);
      await desk.run(`(document.querySelectorAll(".fpr-side[data-side=before] > .fpr-side-g").forEach((x) => (x.style.opacity = "0.72")), true)`);
      assert.ok((await desk.run(LAB_AUDIT)).some((f) => /^contrast/.test(f)), mode);
    }
  });

  test("Compare: a file more with no line more is drawn, not only said", async () => {
    await open(desk, { surface: "compare", state: "picture" });
    assert.deepEqual(await desk.run(texts(".fpr-move .fpr-k")), ["Changes"]);
    assert.deepEqual(await desk.run(texts(".fpr-move .fpr-side-g .fpr-diff")), ["+236\u2212251", "+236\u2212251"]);
    assert.deepEqual(await desk.run(texts(".fpr-move .fpr-side-g .fpr-tally > .num")), ["6", "7"]);
    assert.deepEqual(await desk.run(LAB_AUDIT), []);
  });

  test("Compare: a bar is one capsule in two halves, its shares true, never a dot; the audit sees one that is", async () => {
    for (const dir of ["ltr", "rtl"]) for (const mode of ["ink", "paper"]) {
      await open(desk, { surface: "compare", state: "grown", dir, mode });
      const bars = await desk.run(`[...document.querySelectorAll(".fpr-ribbon")].map((x) => { const r = x.getBoundingClientRect(), h = [...x.children].map((c) => c.getBoundingClientRect().width); return { long: r.width / r.height, add: h[0] / (h[0] + h[1]) }; })`);
      assert.ok(bars.length === 2 && bars.every((b) => b.long > 1.5), J(bars));
      assert.ok(Math.abs(bars[0].add - 86 / 107) < 0.02, `+86 and 21 out, drawn as ${bars[0].add} added`);
      assert.deepEqual(await desk.run(LAB_AUDIT), [], J({ dir, mode }));
    }
    await desk.run(`(document.querySelectorAll(".fpr-rib").forEach((x) => (x.style.cssText += ";flex:none;min-width:0;width:14px;border-radius:999px")), true)`);
    assert.ok((await desk.run(LAB_AUDIT)).some((f) => /^a status dot/.test(f)));
  });

  test("Compare: a check that failed behind its base is what the red gate says", async () => {
    await open(desk, { surface: "compare", state: "behind" });
    assert.deepEqual(await desk.run(texts('.fpr-move[data-key="mergeable"] .fpr-gate')), ["Ready", "Checks failed"]);
    assert.deepEqual(await desk.run(texts(".fpr-word")), ["Ready", "Checks failed"], "each revision's own card, the earlier one first");
    assert.deepEqual(await desk.run(LAB_AUDIT), []);
  });

  test("Compare: a check failed on both sides, the gate says so and the forge's words, which moved, stand under it in no hue of the gate's", async () => {
    const said = `[...document.querySelectorAll('.fpr-move[data-key="mergeable"] .fpr-gate')].map((g) => [g.textContent.trim(), g.dataset.hue])`;
    for (const mode of ["ink", "paper"]) {
      await open(desk, { surface: "compare", state: "caught-up", mode });
      assert.deepEqual(await desk.run(said), [["Checks failed", "stop"], ["Behind", "rest"], ["Checks failed", "stop"], ["Clean", "rest"]], mode);
      assert.deepEqual(await desk.run(texts('.fpr-move[data-key="mergeable"] .fpr-side > .u-sr')), ["Checks failed, Behind", "Checks failed, Clean"], mode);
      assert.deepEqual(await desk.run(LAB_AUDIT), [], mode);
    }
    await open(desk, { surface: "compare", state: "behind" });
    assert.deepEqual(await desk.run(said), [["Ready", "go"], ["Checks failed", "stop"]], "the gate's own words keep its hue");
  });

  test("Compare past three reviewers: the one who moved is a face on both sides, their verdict seen to change", async () => {
    await open(desk, { surface: "compare", state: "jury" });
    assert.deepEqual(await desk.run(texts(".fpr-move .fpr-k")), ["Reviews"]);
    const faces = (side) => desk.run(`[...document.querySelectorAll('.fpr-move .fpr-side[data-side=${side}] .fpr-face')].map((f) => f.title || f.textContent.trim())`);
    assert.deepEqual(await faces("before"), ["dana-okafor: Commented", "priya-n: Approved", "+5"]);
    assert.deepEqual(await faces("after"), ["dana-okafor: Changes requested", "priya-n: Approved", "+5"]);
    assert.deepEqual(await desk.run(LAB_AUDIT), []);
  });

  test("Compare: two reviewers swap verdicts, every count as it was: Reviews is drawn and says who moved", async () => {
    await open(desk, { surface: "compare", state: "swap" });
    assert.deepEqual(await desk.run(texts(".fpr-move .fpr-k")), ["Reviews"]);
    assert.deepEqual(await desk.run(texts(".fpr-move .fpr-side > .u-sr")), ["ines: Approved, dana-okafor: Commented", "ines: Commented, dana-okafor: Approved"]);
    const faces = (side) => desk.run(`[...document.querySelectorAll('.fpr-move .fpr-side[data-side=${side}] .fpr-face')].map((f) => f.title)`);
    assert.deepEqual(await faces("before"), ["ines: Approved", "dana-okafor: Commented"]);
    assert.deepEqual(await faces("after"), ["ines: Commented", "dana-okafor: Approved"]);
    assert.deepEqual(await desk.run(LAB_AUDIT), []);
  });

  test("the file list's bars end before the figures, all on one measure", async () => {
    for (const state of ["balanced", "github-ready"]) {
      await open(desk, { surface: "fullpage", state });
      const rows = await desk.run(`[...document.querySelectorAll(".fpr-file")].map((r) => { const b = r.querySelector(".fpr-file-b")?.getBoundingClientRect(), n = r.querySelector(".fpr-n").getBoundingClientRect(); return { bar: b ? Math.round(b.right) : 0, figures: Math.round(n.left), share: parseFloat(r.style.getPropertyValue("--w")), wide: b?.width ?? 0 }; })`);
      assert.equal(new Set(rows.map((r) => r.figures)).size, 1, "one column of figures");
      assert.ok(rows.every((r) => r.bar <= r.figures), J(rows));
      const measure = rows.filter((r) => r.share > 5).map((r) => r.wide / r.share);
      assert.ok(Math.max(...measure) / Math.min(...measure) < 1.01, J(rows));
    }
  });

  test("right to left: the capsule turns, branches, commits and figures do not; a chevron and Compare's arrows point the other way", async () => {
    await open(desk, { surface: "thread", state: "github", dir: "rtl" });
    const cap = await desk.run(`(() => { const r = (s) => document.querySelector(s).getBoundingClientRect(); const c = getComputedStyle(document.querySelector(".fpr-from")); return { order: r(".fpr-from").left > r(".fpr-to").right, round: c.borderTopRightRadius, flat: c.borderTopLeftRadius }; })()`);
    assert.deepEqual(cap, { order: true, round: "28px", flat: "8px" });
    const ways = await desk.run(`Object.fromEntries([".fpr-br", ".fpr-sha", ".fpr-ref", ".fpr-repo", ".fpr-tile .fpr-diff", ".fpr-place-n", ".fpr-place-d", ".fpr-ring-n"].map((s) => [s, [...new Set([...document.querySelectorAll(s)].map((e) => getComputedStyle(e).direction))].join()]))`);
    for (const [sel, way] of Object.entries(ways)) assert.equal(way, "ltr", sel);
    // The sign stands before its figure, the added before the removed, on the page and not only in its text.
    const signs = await desk.run(`(() => { const [a, d] = [...document.querySelectorAll(".fpr-tile .fpr-diff > *")]; const at = (e, i) => { const r = document.createRange(); r.setStart(e.firstChild, i); r.setEnd(e.firstChild, i + 1); return r.getBoundingClientRect().left; }; return [at(a, 0) < at(a, 1), at(d, 0) < at(d, 1), a.getBoundingClientRect().left < d.getBoundingClientRect().left]; })()`);
    assert.deepEqual(signs, [true, true, true]);
    assert.equal(await desk.run(`getComputedStyle(document.querySelector(".fpr-more > .u-ic")).transform`), "matrix(-1, 0, 0, -1, 0, 0)");
    for (const key of ["changes", "checks", "reviews"]) {
      await desk.run(hit(fold(key)));
      await sleep(80);
      assert.deepEqual(await desk.run(LAB_AUDIT), [], key);
    }
    await open(desk, { surface: "compare", state: "github", dir: "rtl" });
    assert.deepEqual(await desk.run(`[...new Set([...document.querySelectorAll(".fpr-then > .u-ic, .fpr-revs > .u-ic")].map((x) => getComputedStyle(x).transform))]`), ["matrix(-1, 0, 0, 1, 0, 0)"]);
    assert.deepEqual(await desk.run(LAB_AUDIT), []);
  });

  test("Windows' High Contrast: every part keeps an edge, the solid button is the system's selection, the focus is seen", async () => {
    try {
      for (const mode of ["ink", "paper"]) for (const at of [{ surface: "panel", state: "github" }, { surface: "fullpage", state: "github-ready" }, { surface: "compare", state: "github" }, { surface: "inbox", state: "github", compose: "1" }]) {
        await open(desk, { ...at, mode });
        await desk.send("Emulation.setEmulatedMedia", { features: [{ name: "forced-colors", value: "active" }, { name: "prefers-color-scheme", value: mode === "ink" ? "dark" : "light" }] });
        assert.equal(await until(desk, `matchMedia("(forced-colors: active)").matches`), true);
        await sleep(300);
        const flat = await desk.run(`[...document.querySelectorAll(".fpr-half, .fpr-tile, .fpr-place, .fpr-chip, .fpr-emblem, .fpr-badge, .fpr-commit, .fpr-mini > i")].filter((e) => e.getClientRects().length && !/inset/.test(getComputedStyle(e).boxShadow)).map((e) => e.className)`);
        assert.deepEqual(flat, [], `${J(at)} ${mode}: a part with no edge`);
        // Each colour one of the system's: the arcs and discs are seen on the page's own.
        const faint = await desk.run(`(() => { const probe = (v) => { const s = document.createElement("i"); s.style.cssText = "forced-color-adjust:none;color:" + v; document.body.append(s); const c = getComputedStyle(s).color; s.remove(); return c; }; const page = probe("Canvas"), ok = ["CanvasText", "Highlight", "LinkText", "GrayText"].map(probe); return [...document.querySelectorAll(".fpr-arc")].map((a) => getComputedStyle(a).stroke).concat([...document.querySelectorAll(".fpr-disc-g")].map((a) => getComputedStyle(a).fill)).filter((c) => c === page || !ok.includes(c)); })()`);
        assert.deepEqual(faint, [], `${J(at)} ${mode}`);
        assert.deepEqual(await desk.run(LAB_AUDIT), [], `${J(at)} ${mode}`);
      }
      await open(desk, { surface: "panel", state: "github-ready" });
      await forcedColors({ send: desk.send, until: (x, ms) => until(desk, x, ms) }, true);
      const system = `((v) => { const s = document.createElement("i"); s.style.cssText = "forced-color-adjust:none;background:" + v; document.body.append(s); const c = getComputedStyle(s).backgroundColor; s.remove(); return c; })`;
      const ground = (sel) => `getComputedStyle(document.querySelector(${J(sel)})).backgroundColor`;
      assert.equal(await desk.run(`${ground(".fpr-split.pri")} === ${system}("Highlight")`), true);
      await desk.run(`(document.querySelector(".fpr-refresh").focus({ focusVisible: true }), true)`);
      assert.equal(await desk.run(`${ground(".fpr-refresh")} === ${system}("Highlight")`), true, "the focus");
    } finally {
      await desk.send("Emulation.setEmulatedMedia", { features: [] });
    }
  });

  test("Refresh asks the hub for the pull request again, by its deliverable", async () => {
    await open(desk, { surface: "thread", state: "github" });
    assert.equal(await desk.run(hit(".fpr-refresh")), true);
    assert.deepEqual(await sentSoon(desk, "integration.pr_refresh"), [{ deliverable: "del_01MAF00000000000000000PR01" }]);
  });

  test("the Side Panel: Request changes opens one borderless composer, never sent empty, then sends the words", async () => {
    await open(desk, { surface: "panel", state: "github" });
    assert.deepEqual(await desk.run(texts(".fpr-bar button")), ["Approve", "Request changes", "Squash & merge", ""], "one row; the last its method's chevron");
    assert.equal(await desk.run(`new Set([...document.querySelectorAll(".fpr-bar button")].map((b) => Math.round(b.getBoundingClientRect().top))).size`), 1, "on one line in the Side Panel");
    assert.equal(await desk.run(press("Request changes")), true);
    await sleep(80);
    assert.equal(await desk.run(there(".fpr-bar-row")), false, "the composer stands in the bar's place");
    assert.equal(await desk.run(`document.activeElement?.classList.contains("fpr-ta")`), true, "its words take the focus");
    assert.deepEqual(await desk.run(texts(".fpr-compose-acts button")), ["Cancel", "Request changes"]);
    const look = await desk.run(`(() => { const c = getComputedStyle(document.querySelector(".fpr-compose")), t = getComputedStyle(document.querySelector(".fpr-ta")); return { radius: c.borderTopLeftRadius, border: c.borderTopWidth, ta: t.borderTopWidth, bg: t.backgroundColor, spell: document.querySelector(".fpr-ta").getAttribute("spellcheck") }; })()`);
    assert.deepEqual(look, { radius: "16px", border: "0px", ta: "0px", bg: "rgba(0, 0, 0, 0)", spell: "true" });
    assert.equal(await desk.run(press("Request changes", ".fpr-compose")), "disabled", "never sent empty");
    await desk.run(type(".fpr-ta", "Split the reconciler change out."));
    await sleep(50);
    assert.equal(await desk.run(press("Request changes", ".fpr-compose")), true);
    assert.deepEqual(await sentSoon(desk, "integration.pr_action"), [{ deliverable: "del_01MAF00000000000000000PR01", action: "request_changes", comment: "Split the reconciler change out.", head_sha: GITHUB_R2.head_sha }], "at the head drawn");
    assert.equal(await until(desk, `${text(".fpr-done")} || null`), "Changes requested");
    assert.equal(await desk.run(`!!document.querySelector(".fpr-compose")`), false);
    assert.equal(await desk.run(there(".fpr-bar-row")), true, "the actions are back");
    assert.deepEqual(await desk.run(LAB_AUDIT), []);
    // Cancel: nothing sent, the actions back, the keyboard where it was.
    await open(desk, { surface: "panel", state: "github", compose: "1" });
    assert.equal(await desk.run(press("Cancel", ".fpr-compose")), true);
    assert.equal(await until(desk, `document.activeElement?.classList.contains("fpr-changes")`), true);
    assert.deepEqual(await desk.run(sent("integration.pr_action")), []);
    // Escape is Cancel, and goes no further than the composer.
    await open(desk, { surface: "panel", state: "github", compose: "1" });
    await desk.run(`(window.__escaped = 0, addEventListener("keydown", () => window.__escaped++), true)`);
    await until(desk, `document.activeElement?.classList.contains("fpr-ta")`);
    await desk.run(`document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }))`);
    assert.equal(await until(desk, `!document.querySelector(".fpr-compose") && ${there(".fpr-bar-row")}`), true);
    assert.equal(await until(desk, `document.activeElement?.classList.contains("fpr-changes")`), true);
    assert.equal(await desk.run("window.__escaped"), 0);
  });

  test("Merge asks for a second press in place, then sends the method and the head it was read at; a refusal is said as the hub said it", async () => {
    await open(desk, { surface: "panel", state: "github" });
    assert.equal(await desk.run(text(".fpr-merge-b")), "Squash & merge");
    const first = await desk.run(`(() => { const r = document.querySelector(".fpr-merge-b").getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    assert.equal(await desk.run(hit(".fpr-merge-b")), true);
    await sleep(80);
    assert.deepEqual(await desk.run(texts(".fpr-bar button")), ["Confirm squash & merge", "Cancel"], "one decision, in the bar's place");
    assert.deepEqual(await desk.run(sent("integration.pr_action")), [], "nothing sent by the first press");
    assert.equal(await until(desk, `document.activeElement?.classList.contains("fpr-confirm-x")`), true, "the keyboard on Cancel: a held Return never merges");
    assert.equal(await desk.run(`!!document.elementFromPoint(${first.x}, ${first.y})?.closest(".fpr-confirm-b")`), false, "a double press never lands on Confirm");
    assert.deepEqual(await desk.run(LAB_AUDIT), []);
    await sleep(ARMED);
    assert.equal(await desk.run(hit(".fpr-confirm-b")), true);
    assert.deepEqual(await sentSoon(desk, "integration.pr_action"), [{ deliverable: "del_01MAF00000000000000000PR01", action: "merge", merge_method: "squash", head_sha: GITHUB_R2.head_sha }]);
    // Another method; refused: the hub's words, and Merge asks again.
    await open(desk, { surface: "panel", state: "github", reject: "1" });
    assert.equal(await desk.run(there(".fpr-seg")), false, "the methods folded away");
    await desk.run(hit(".fpr-merge-m"));
    await sleep(50);
    assert.deepEqual(await desk.run(texts(".fpr-seg-b")), ["Squash", "Merge commit", "Rebase"]);
    assert.equal(await desk.run(`document.querySelector('.fpr-seg-b[aria-checked="true"]')?.textContent.trim()`), "Squash");
    assert.deepEqual(await desk.run(LAB_AUDIT), []);
    await desk.run(hit('.fpr-seg-b[data-method="rebase"]'));
    await sleep(50);
    assert.equal(await desk.run(there(".fpr-seg")), false, "picked: folded again");
    assert.equal(await desk.run(text(".fpr-merge-b")), "Rebase & merge");
    await desk.run(hit(".fpr-merge-b"));
    await sleep(50);
    assert.equal(await desk.run(text(".fpr-confirm-b")), "Confirm rebase & merge");
    await sleep(ARMED);
    await desk.run(hit(".fpr-confirm-b"));
    assert.equal((await sentSoon(desk, "integration.pr_action"))[0]?.merge_method, "rebase");
    assert.equal(await until(desk, `${text(".fpr-bar .fpr-err")} || null`), REJECT, "verbatim");
    assert.equal(await desk.run(`!!document.querySelector(".fpr-done")`), false);
    assert.equal(await desk.run(there(".fpr-confirm")), false, "a refused merge is asked for again from its first press");
    assert.equal(await until(desk, `document.activeElement?.classList.contains("fpr-merge-b")`), true, "the keyboard back on Merge");
  });

  test("Merge's first press is taken back by Cancel, Escape, or a pull request that moved", async () => {
    const arm = async () => {
      assert.equal(await desk.run(hit(".fpr-merge-b")), true);
      assert.equal(await until(desk, there(".fpr-confirm")), true);
    };
    await open(desk, { surface: "panel", state: "github", moves: "1" });
    await arm();
    await sleep(ARMED);
    await desk.run(hit(".fpr-confirm-x"));
    assert.equal(await until(desk, `document.activeElement?.classList.contains("fpr-merge-b")`), true, "Cancel leaves the keyboard on Merge");
    await arm();
    await until(desk, `document.activeElement?.classList.contains("fpr-confirm-x")`);
    await desk.run(`document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }))`);
    assert.equal(await until(desk, `!${there(".fpr-confirm")}`), true, "Escape");
    // A refresh that finds a new commit: the press was made on another head.
    await arm();
    await desk.run(hit(".fpr-refresh"));
    assert.equal(await until(desk, `${text(".fpr-sha")} === "0f1e2d3"`), true);
    assert.equal(await until(desk, `!${there(".fpr-confirm")} && ${there(".fpr-merge-b")}`), true, "asked for again on the new head");
    assert.deepEqual(await desk.run(sent("integration.pr_action")), [], "nothing was merged");
  });

  test("what is recommended leads: Merge once nothing is in its way, else Approve; a draft is offered no Merge", async () => {
    const lead = `(() => { const b = document.querySelector(".fpr-bar-row > :first-child"); return { pri: b.classList.contains("pri"), solid: document.querySelectorAll(".fpr-bar .pri").length, words: b.textContent.trim() }; })()`;
    await open(desk, { surface: "panel", state: "github-ready" });
    assert.deepEqual(await desk.run(texts(".fpr-bar button")), ["Squash & merge", "", "Approve", "Request changes"]);
    assert.deepEqual(await desk.run(lead), { pri: true, solid: 1, words: "Squash & merge" });
    assert.deepEqual(await desk.run(`(() => { const c = document.querySelector(".fpr-cap"); return [c.dataset.tone, c.querySelector(".fpr-word").textContent]; })()`), ["ready", "Ready"], "the capsule sealed");
    assert.equal(await desk.run(text('.fpr-tile[data-key="checks"] .fpr-tallies')), "Passed");
    assert.equal(await desk.run(`new Set([...document.querySelectorAll(".fpr-bar button")].map((b) => Math.round(b.getBoundingClientRect().top))).size`), 1, "on one line in the Side Panel");
    assert.deepEqual(await desk.run(LAB_AUDIT), []);
    // Pressed first in the bar: Cancel takes its very place, Confirm stands beside it.
    const at = await desk.run(`(() => { const r = document.querySelector(".fpr-split").getBoundingClientRect(); return { l: Math.round(r.left), w: Math.round(r.width), x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
    await desk.run(hit(".fpr-merge-b"));
    await until(desk, there(".fpr-confirm"));
    assert.deepEqual(await desk.run(texts(".fpr-bar button")), ["Cancel", "Confirm squash & merge"]);
    assert.deepEqual(await desk.run(`(() => { const r = document.querySelector(".fpr-confirm-x").getBoundingClientRect(); return { l: Math.round(r.left), w: Math.round(r.width) }; })()`), { l: at.l, w: at.w });
    assert.equal(await desk.run(`!!document.elementFromPoint(${at.x}, ${at.y})?.closest(".fpr-confirm-x")`), true);
    assert.deepEqual(await desk.run(LAB_AUDIT), []);
    await sleep(ARMED);
    await desk.run(hit(".fpr-confirm-b"));
    assert.equal((await sentSoon(desk, "integration.pr_action"))[0]?.head_sha, GITHUB_READY.head_sha);
    await open(desk, { surface: "panel", state: "github" });
    assert.deepEqual(await desk.run(lead), { pri: true, solid: 1, words: "Approve" }, "blocked");
    await open(desk, { surface: "panel", state: "gitlab" });
    assert.deepEqual(await desk.run(texts(".fpr-bar button")), ["Approve", "Request changes"], "a draft");
  });

  test("while its checks run Approve leads the pull request's own card, Merge once they pass; an ask to merge leads with Merge all along", async () => {
    const solid = texts(".fpr-bar .pri");
    for (const surface of ["panel", "fullpage", "mobile"]) {
      await open(desk, { surface, state: "github-r1" });
      assert.equal(await desk.run(text(".fpr-word")), "Checks running", surface);
      assert.deepEqual(await desk.run(texts(".fpr-bar button")), ["Approve", "Request changes", "Squash & merge", ""], surface);
      assert.deepEqual(await desk.run(solid), ["Approve"], surface);
      assert.equal(await desk.run(`document.querySelector(".fpr-merge-b").disabled`), false, "Merge is still there to press");
      assert.deepEqual(await desk.run(LAB_AUDIT), [], surface);
    }
    // The checks pass: the capsule seals, and Merge takes the lead in the same card.
    await open(desk, { surface: "panel", state: "github-r1", moves: "passed" });
    assert.deepEqual(await desk.run(solid), ["Approve"]);
    await desk.run(hit(".fpr-refresh"));
    assert.equal(await until(desk, `${text(".fpr-word")} === "Ready"`), true);
    assert.deepEqual(await desk.run(texts(".fpr-bar button")), ["Squash & merge", "", "Approve", "Request changes"]);
    assert.deepEqual(await desk.run(solid), ["Squash & merge"]);
    assert.equal(await desk.run(`document.querySelector(".fpr-cap").dataset.tone`), "ready");
    // An ask to merge: one press, whatever its checks say. A review ask: Approve, no Merge.
    await open(desk, { surface: "inbox", state: "github-r1" });
    assert.deepEqual(await desk.run(texts(".fpp-acts .fpr-bar button")), ["Squash & merge", "", "Request changes", "Decline"]);
    await desk.run(hit(".fpp-acts .fpr-merge-b"));
    assert.equal((await sentSoon(desk, "integration.pr_action"))[0]?.action, "merge");
    assert.equal(await desk.run(there(".fpr-confirm")), false);
    await open(desk, { surface: "inbox", state: "github-r1", intent: "approve" });
    assert.deepEqual(await desk.run(texts(".fpp-acts .fpr-bar button")), ["Approve", "Request changes", "Decline"]);
    assert.deepEqual(await desk.run(solid), ["Approve"]);
  });

  test("Approve names the head it was read at", async () => {
    await open(desk, { surface: "panel", state: "github" });
    assert.equal(await desk.run(press("Approve")), true);
    assert.deepEqual(await sentSoon(desk, "integration.pr_action"), [{ deliverable: "del_01MAF00000000000000000PR01", action: "approve", head_sha: GITHUB_R2.head_sha }]);
    assert.equal(await until(desk, `${text(".fpr-done")} || null`), "Approved");
  });

  test("the merge method: one Tab stop, the arrows and Home and End move the choice and the focus, right to left too", async () => {
    await open(desk, { surface: "panel", state: "github" });
    assert.deepEqual(await desk.run(`(() => { const m = document.querySelector(".fpr-merge-m"); return { open: m.getAttribute("aria-expanded"), name: m.getAttribute("aria-label") }; })()`), { open: "false", name: "Merge method: Squash" });
    await desk.run(hit(".fpr-merge-m"));
    assert.equal(await until(desk, `document.activeElement?.dataset?.method === "squash"`), true, "opened, the keyboard on the method picked");
    const tabs = `[...document.querySelectorAll(".fpr-seg-b")].map((b) => b.tabIndex)`;
    const key = (k) => `(() => { const a = document.activeElement; a.dispatchEvent(new KeyboardEvent("keydown", { key: ${J(k)}, bubbles: true, cancelable: true })); return true; })()`;
    const at = `(() => { const a = document.activeElement; return a?.classList.contains("fpr-seg-b") ? { focus: a.dataset.method, checked: document.querySelector('.fpr-seg-b[aria-checked="true"]')?.dataset.method } : null; })()`;
    assert.deepEqual(await desk.run(tabs), [0, -1, -1], "only the checked one");
    await desk.run(key("ArrowRight"));
    await sleep(50);
    assert.deepEqual(await desk.run(at), { focus: "merge", checked: "merge" });
    assert.deepEqual(await desk.run(tabs), [-1, 0, -1]);
    await desk.run(key("End"));
    await sleep(50);
    assert.deepEqual(await desk.run(at), { focus: "rebase", checked: "rebase" });
    await desk.run(key("ArrowDown"));
    await sleep(50);
    assert.deepEqual(await desk.run(at), { focus: "squash", checked: "squash" }, "round at the end");
    await desk.run(key("ArrowUp"));
    await sleep(50);
    assert.deepEqual(await desk.run(at), { focus: "rebase", checked: "rebase" });
    await desk.run(key("Home"));
    await sleep(50);
    assert.deepEqual(await desk.run(at), { focus: "squash", checked: "squash" });
    // Right to left: Right goes back, Left goes on.
    await desk.run(`document.documentElement.dir = "rtl"`);
    await sleep(50);
    await desk.run(key("ArrowLeft"));
    await sleep(50);
    assert.deepEqual(await desk.run(at), { focus: "merge", checked: "merge" });
    await desk.run(key("ArrowRight"));
    await sleep(50);
    assert.deepEqual(await desk.run(at), { focus: "squash", checked: "squash" });
    await desk.run(`document.documentElement.removeAttribute("dir")`);
    await desk.run(key("End"));
    await sleep(50);
    assert.equal(await desk.run(text(".fpr-merge-b")), "Rebase & merge", "the button says the method the keys are on");
    await desk.run(key("Escape"));
    assert.equal(await until(desk, `!${there(".fpr-seg")} && document.activeElement?.classList.contains("fpr-merge-m")`), true, "Escape folds the methods away");
    await desk.run(hit(".fpr-merge-b"));
    await until(desk, there(".fpr-confirm"));
    await sleep(ARMED);
    await desk.run(hit(".fpr-confirm-b"));
    assert.equal((await sentSoon(desk, "integration.pr_action"))[0]?.merge_method, "rebase", "the method the keys left");
  });

  test("GitLab: Squash and Merge commit only, never Rebase; a draft offered no Merge; its number with a bang", async () => {
    await open(desk, { surface: "panel", state: "gitlab-open" });
    await desk.run(hit(".fpr-merge-m"));
    await until(desk, there(".fpr-seg"));
    assert.deepEqual(await desk.run(texts(".fpr-seg-b")), ["Squash", "Merge commit"]);
    assert.deepEqual(await desk.run(LAB_AUDIT), []);
    await open(desk, { surface: "panel", state: "gitlab" });
    assert.equal(await desk.run(text(".fpr-ref")), "!57");
    assert.equal(await desk.run(text(".fpr-state")), "Draft");
    assert.equal(await desk.run(text(".fpr-repo")), "platform/infra/deploy-tools");
    assert.deepEqual(await desk.run(`(() => { const c = document.querySelector(".fpr-cap"); return [c.dataset.tone, !!c.querySelector(".fpr-word, .fpr-seam > *")]; })()`), ["draft", false], "a draft's halves apart, nothing at a gate");
    assert.equal(await desk.run(text(".fpr-jury")), "None");
    assert.equal(await desk.run(there(".fpr-split")), false);
    assert.equal(await desk.run(`document.querySelector(".fpr-approve").disabled`), false, "a draft is still reviewed");
    assert.deepEqual(await desk.run(UTILITY), ["Refresh", "Open on GitLab"]);
    assert.deepEqual(await desk.run(LAB_AUDIT), []);
  });

  test("a merged Forgejo pull request: no actions, its state and its fork said", async () => {
    await open(desk, { surface: "panel", state: "forgejo" });
    assert.equal(await desk.run(text(".fpr-state")), "Merged");
    assert.equal(await desk.run(`!!document.querySelector(".fpr-bar")`), false);
    assert.equal(await desk.run(`document.querySelector(".fpr-cap").getAttribute("aria-label")`), "fix/thumb-evict into main, from a fork, by ines, at a7b8c9d", "its branches and its fork, no mergeability");
    assert.equal(await desk.run(there(".fpr-cap[data-tone=merged] .fpr-by .u-ic")), true, "the fork drawn too");
    assert.deepEqual(await desk.run(UTILITY), ["Refresh", "Open on Forgejo"]);
    assert.deepEqual(await desk.run(LAB_AUDIT), []);
  });

  test("Compare: rev 1 beside rev 2, a tile for each of the five fields that moved, both sides in words to a reader", async () => {
    const drew = await open(desk, { surface: "compare", state: "github" });
    assert.ok(drew.delta);
    assert.equal(await desk.run(text(".fpr-revs")), "Rev 1Rev 2");
    assert.deepEqual(await desk.run(texts(".fpr-move .fpr-k")), ["Merge", "Checks", "Changes", "Reviews", "Commit"], "its state did not move");
    const said = await desk.run(`Object.fromEntries([...document.querySelectorAll(".fpr-move")].map((m) => [m.dataset.key, [...m.querySelectorAll(".fpr-side > .u-sr")].map((x) => x.textContent)]))`);
    assert.deepEqual(said, {
      mergeable: ["Checks running", "Blocked"],
      checks: ["1 running, 3 queued, 2 passed", "1 failed, 1 running, 4 passed"],
      diff: ["+312, \u221247, 9 files", "+344, \u221252, 10 files"],
      reviews: ["1 commented", "2 approved, 1 commented"],
      head: ["8f3c2a1", "c41d07e"],
    });
    assert.deepEqual(await desk.run(texts(".fpr-move .fpr-gate")), ["Checks running", "Blocked"]);
    assert.deepEqual(await desk.run(texts(".fpr-move .fpr-ring-n")), ["2/6", "4/6"]);
    assert.deepEqual(await desk.run(texts(".fpr-move .fpr-commit")), ["8f3c2a1", "c41d07e"]);
    assert.deepEqual(await desk.run(texts(".fpr-grew > *")), ["+32", "\u22125"]);
    assert.deepEqual(await desk.run(opened), [], "the card under it closed");
    assert.equal(await desk.run(`!!document.querySelector(".fpr-bar")`), false, "no action in Compare");
    assert.deepEqual(await desk.run(LAB_AUDIT), []);
  });

  test("Expanded on a desktop: one centred column of at most 720px, its actions under it", async () => {
    await open(desk, { surface: "fullpage", state: "github" });
    const box = await desk.run(`(() => { const c = document.querySelector(".fpr-id").getBoundingClientRect(), h = document.querySelector(".fpr-host").getBoundingClientRect(); return { w: Math.round(c.width), l: Math.round(c.left - h.left), r: Math.round(h.right - c.right) }; })()`);
    assert.ok(box.w <= 720 && box.w > 600, J(box));
    assert.ok(Math.abs(box.l - box.r) <= 2, `centred: ${J(box)}`);
    assert.equal(await desk.run(`!!document.querySelector(".fpr-bar")`), true);
    assert.deepEqual((await desk.run(opened)).sort(), ["changes", "checks"], "its checks and its files open where there is room");
    assert.deepEqual(await desk.run(LAB_AUDIT), []);
  });

  test("an ask in Inbox: the live card and its actions, sent with the ask and its part; Decline is the ask's own No", async () => {
    const drew = await open(desk, { surface: "inbox", state: "github" });
    assert.ok(drew.bar, "the actions are drawn once the card has read the pull request");
    assert.equal(await desk.run(`!!document.querySelector(".fpp-live .fpr")`), true);
    assert.equal(await desk.run(`!!document.querySelector(".nip-acts .u-btn.pri")`), false, "never the part's own Approve");
    assert.deepEqual(await desk.run(texts(".fpp-acts .fpr-bar button")), ["Squash & merge", "", "Request changes", "Decline"], "what the ask recommends, and no Approve beside it");
    assert.deepEqual(await desk.run(texts(".fpp-acts .pri")), ["Squash & merge"]);
    assert.equal(await desk.run(`new Set([...document.querySelectorAll(".nip-kv dd")].map((x) => Math.round(x.getBoundingClientRect().left))).size`), 1, "the ask's own facts on one edge");
    // What the card says is not said again over it; what it does not say is.
    assert.equal(await desk.run(there(".nip-who")), false);
    assert.deepEqual(await desk.run(texts(".nip-kv dt")), ["Release", "Undo"]);
    await desk.run(hit(".fpp-acts .fpr-merge-b"));
    const [m] = await sentSoon(desk, "integration.pr_action");
    assert.deepEqual({ ask: m.ask, part: m.part, action: m.action, merge_method: m.merge_method, head_sha: m.head_sha, deliverable: m.deliverable }, { ask: "ask_01MAF00000000000000000ASK1", part: "p1", action: "merge", merge_method: "squash", head_sha: GITHUB_R2.head_sha, deliverable: "del_01MAF00000000000000000PR01" }, "the pull request drawn, always named");
    await open(desk, { surface: "inbox", state: "github" });
    assert.equal(await desk.run(press("Decline")), true);
    const [no] = await sentSoon(desk, "ask.answer");
    assert.deepEqual({ ask: no.ask, part: no.part, value: no.value, through: no.through }, { ask: "ask_01MAF00000000000000000ASK1", part: "p1", value: { kind: "no" }, through: "web" });
    await open(desk, { surface: "inbox", state: "github", compose: "1" });
    assert.equal(await desk.run(`!!document.querySelector(".fpp-acts .fpr-compose textarea")`), true);
    assert.deepEqual(await desk.run(LAB_AUDIT), []);
  });

  test("an ask offers what it recommends: a review no Merge, a merge no Approve; one that says neither, both", async () => {
    const bar = texts(".fpp-acts .fpr-bar button");
    for (const [intent, says] of [
      ["merge", ["Squash & merge", "", "Request changes", "Decline"]],
      ["words", ["Squash & merge", "", "Request changes", "Decline"]],
      ["approve", ["Approve", "Request changes", "Decline"]],
      ["none", ["Approve", "Request changes", "Squash & merge", "", "Decline"]],
    ]) {
      await open(desk, { surface: "inbox", state: "github", intent });
      assert.deepEqual(await desk.run(bar), says, intent);
      assert.equal(await desk.run(`document.querySelectorAll(".fpp-acts .pri").length`), 1, `${intent}: one solid button`);
      assert.deepEqual(await desk.run(LAB_AUDIT), [], intent);
    }
    // A review ask of a pull request ready to merge offers no Merge all the same, and sends the approval at its first press.
    await open(desk, { surface: "inbox", state: "github-ready", intent: "approve" });
    assert.deepEqual(await desk.run(bar), ["Approve", "Request changes", "Decline"]);
    await desk.run(hit(".fpp-acts .fpr-approve"));
    assert.equal((await sentSoon(desk, "integration.pr_action"))[0]?.action, "approve");
  });

  test("an ask that does not say to merge leads with Approve, and its Merge is confirmed first; one that does merges at one press", async () => {
    const bar = texts(".fpp-acts .fpr-bar button");
    const solid = texts(".fpp-acts .pri");
    // Ready to merge, its own button's word Merge: still never one press.
    for (const action of ["Update pull request?", "Close pull request?", "Rebase onto main", "Merge main into feat/x", "Merge conflicts fixed, review again"]) {
      await open(desk, { surface: "inbox", state: "github-ready", action, label: "Merge" });
      assert.deepEqual(await desk.run(bar), ["Approve", "Request changes", "Squash & merge", "", "Decline"], action);
      assert.deepEqual(await desk.run(solid), ["Approve"], action);
      await desk.run(hit(".fpp-acts .fpr-merge-b"));
      assert.equal(await until(desk, there(".fpp-acts .fpr-confirm")), true, action);
      await sleep(200);
      assert.deepEqual(await desk.run(sent("integration.pr_action")), [], `${action}: nothing merged at the first press`);
      assert.deepEqual(await desk.run(LAB_AUDIT), [], action);
    }
    await sleep(ARMED);
    await desk.run(hit(".fpp-acts .fpr-confirm-b"));
    assert.equal((await sentSoon(desk, "integration.pr_action"))[0]?.action, "merge", "at its second");
    for (const at of [{ action: "Merge pull request?" }, { action: "Merge acme/atlas #4182" }, { intent: "merge" }]) {
      await open(desk, { surface: "inbox", state: "github-ready", ...at });
      assert.deepEqual(await desk.run(solid), ["Squash & merge"], J(at));
      await desk.run(hit(".fpp-acts .fpr-merge-b"));
      assert.equal((await sentSoon(desk, "integration.pr_action"))[0]?.action, "merge", J(at));
      assert.equal(await desk.run(there(".fpr-confirm")), false, J(at));
    }
  });

  test("an ask that names another base than its pull request's says so over the card", async () => {
    await open(desk, { surface: "inbox", state: "github", facts: "other" });
    assert.deepEqual(await desk.run(texts(".nip-kv dt")), ["Into", "Release", "Undo"]);
    assert.equal(await desk.run(text(".nip-kv dd")), "production from feat/settlement-stream");
  });

  test("an ask whose pin is a file kept under the pull request's media type: no pull request card or actions, the part's own", async () => {
    const drew = await open(desk, { surface: "inbox", state: "github", spoof: "1" });
    assert.ok(!drew.card && !drew.bar, J(drew));
    assert.equal(await desk.run(`!!document.querySelector(".fpp-live, .fpr-bar, .fpr-merge-b, .fpr-approve")`), false, "no pull request actions");
    assert.equal(await desk.run(`!!document.querySelector(".nip-acts .u-btn.pri")`), true, "the part's own Approve");
    assert.equal(await desk.run(`document.querySelectorAll(".nip-files .nip-file").length`), 1, "its pin a file's row");
    assert.equal(await desk.run(`(globalThis.__prLab.sent || []).some((s) => s.name === "integration.pr_action")`), false);
  });

  test("an ask whose pin declares no media type, to a forge's card: the live card and its actions all the same", async () => {
    const drew = await open(desk, { surface: "inbox", state: "github", untyped: "1" });
    assert.ok(drew.card && drew.bar, J(drew));
    assert.equal(await desk.run(`!!document.querySelector(".fpp-live .fpr")`), true);
    assert.equal(await desk.run(press("Squash & merge")), true);
    const [a] = await sentSoon(desk, "integration.pr_action");
    assert.deepEqual({ action: a.action, deliverable: a.deliverable, head_sha: a.head_sha }, { action: "merge", deliverable: "del_01MAF00000000000000000PR01", head_sha: GITHUB_R2.head_sha });
  });

  test("a hub that does not take the pull request commands: the card read-only, its link alone; an ask answered by its own buttons", async () => {
    for (const surface of ["thread", "panel", "fullpage"]) {
      const drew = await open(desk, { surface, state: "github", hub: "old" });
      assert.ok(drew.card && !drew.bar, `${surface}: ${J(drew)}`);
      assert.deepEqual(await desk.run(UTILITY), ["Open on GitHub"], surface);
      assert.deepEqual(await desk.run(LAB_AUDIT), []);
    }
    const drew = await open(desk, { surface: "inbox", state: "github", hub: "old" });
    assert.ok(drew.card && !drew.bar, J(drew));
    assert.equal(await desk.run(`!!document.querySelector(".fpr-refresh, .fpr-approve, .fpr-merge-b, .fpr-changes")`), false);
    assert.deepEqual(await desk.run(texts(".nip-acts .u-btn")), ["Merge", "Decline"], "the part's own");
    await desk.run(`document.querySelector(".nip-acts .u-btn.pri").click()`);
    const [yes] = await sentSoon(desk, "ask.answer");
    assert.deepEqual({ part: yes.part, value: yes.value, through: yes.through }, { part: "p1", value: { kind: "yes" }, through: "web" });
    assert.deepEqual(await desk.run(`(globalThis.__prLab.sent || []).map((s) => s.name).filter((n) => n.startsWith("integration.pr_"))`), [], "neither command sent");
  });

  test("a hub that does not offer the card: a plain file in every place, the ask's target and own buttons, no word of the card", async () => {
    for (const surface of ["thread", "panel", "fullpage", "inbox", "card"]) {
      const drew = await open(desk, { surface, state: "github", hub: "hidden" });
      assert.ok(!drew.card && !drew.bar && !drew.refused, `${surface}: ${J(drew)}`);
      if (surface === "inbox" || surface === "card") {
        assert.deepEqual(await desk.run(texts(".nip-acts .u-btn")), ["Merge", "Decline"], surface);
        assert.equal(await desk.run(`document.querySelectorAll(".nip-files .nip-file").length`), 1, `${surface}: its pin is a file's row`);
      } else {
        assert.equal(await desk.run(`!!document.querySelector(".dlv-fallback")`), true, surface);
      }
      assert.equal(await desk.run(`!!document.querySelector(".fpr, .fpr-host, .fpr-wait, .fpr-bar, .fpp-acts")`), false, surface);
    }
  });

  test("before the hub says what it takes, an ask offers no Merge that would only answer it, and no card", async () => {
    const drew = await open(desk, { surface: "inbox", state: "github", hub: "away" });
    assert.ok(!drew.card && !drew.bar, J(drew));
    assert.equal(await desk.run(`!!document.querySelector(".fpr-wait")`), true);
    assert.equal(await desk.run(`!!document.querySelector(".nip-acts .u-btn, .fpr, .fpr-refresh, .dlv-fallback")`), false);
  });

  test("a part that waits on an earlier one: that answered first, then the forge; not yet, nothing is sent", async () => {
    const names = `(globalThis.__prLab.sent || []).filter((s) => s.name !== "deliverables.get").map((s) => s.name + (s.args.part ? ":" + s.args.part : ""))`;
    await open(desk, { surface: "inbox", state: "github", waits: "ok" });
    await desk.run(hit(".fpp-acts .fpr-merge-b"));
    const [act] = await sentSoon(desk, "integration.pr_action");
    assert.equal(act.head_sha, GITHUB_R2.head_sha, "at the head read as it was pressed");
    assert.deepEqual(await desk.run(names), ["ask.answer:p0", "integration.pr_action:p1"]);
    assert.deepEqual((await desk.run(sent("ask.answer")))[0].before, { kind: "yes" }, "told the yes a merge settles it with");
    await open(desk, { surface: "inbox", state: "github", waits: "ok" });
    await desk.run(hit(".fpp-acts .fpr-decline"));
    await sentSoon(desk, "ask.answer", 2);
    assert.deepEqual(await desk.run(names), ["ask.answer:p0", "ask.answer:p1"], "Decline waits alike");
    assert.deepEqual((await desk.run(sent("ask.answer")))[0].before, { kind: "no" });
    for (const press of [".fpr-merge-b", ".fpr-decline"]) {
      await open(desk, { surface: "inbox", state: "github", waits: "stuck" });
      await desk.run(hit(`.fpp-acts ${press}`));
      assert.match(await until(desk, `${text(".fpp-acts .fpr-err")} || null`), /Answer the question above first\./, press);
      assert.deepEqual(await desk.run(names), [], `${press}: nothing sent`);
    }
    await open(desk, { surface: "inbox", state: "github", reject: "inactive" });
    await desk.run(hit(".fpp-acts .fpr-merge-b"));
    assert.match(await until(desk, `${text(".fpp-acts .fpr-err")} || null`), /Answer the earlier question first, then try again\./);
  });

  test("an action the forge took on an ask it did not settle: what was done where, the ask still open", async () => {
    await open(desk, { surface: "inbox", state: "github", unsettled: "1" });
    await desk.run(`document.querySelector(".fpp-acts .fpr-merge-b").click()`);
    assert.equal(await until(desk, `${text(".fpp-acts .fpr-done")} || null`), "Merged on GitHub \u2014 ask still open");
    assert.equal(await desk.run(`!!document.querySelector(".fpp-acts .fpr-err")`), false);
    assert.equal(await desk.run(there(".fpp-acts .fpr-decline")), false, "No is no answer to a merge that happened");
    assert.deepEqual(await desk.run(LAB_AUDIT), []);
    // An approval the ask was not settled with: No still answers it.
    await open(desk, { surface: "inbox", state: "github", intent: "approve", unsettled: "1" });
    await desk.run(hit(".fpp-acts .fpr-approve"));
    assert.equal(await until(desk, `${text(".fpp-acts .fpr-done")} || null`), "Approved on GitHub \u2014 ask still open");
    assert.equal(await desk.run(there(".fpp-acts .fpr-decline")), true);
    // As a merge does, answered with the pull request merged: the bar leaves the page, the words stay.
    await open(desk, { surface: "inbox", state: "github", unsettled: "merged" });
    await desk.run(hit(".fpp-acts .fpr-merge-b"));
    assert.equal(await until(desk, `${text(".fpr-state")} === "Merged"`), true);
    assert.equal(await desk.run(there(".fpp-acts .fpr-bar")), false);
    assert.equal(await desk.run(text(".fpp-acts .fpr-done")), "Merged on GitHub \u2014 ask still open");
    assert.deepEqual(await desk.run(texts(".fpp-acts button")), [], "nor Decline under them");
    assert.deepEqual(await desk.run(LAB_AUDIT), []);
  });

  test("an ask opened with the hub's line down: no buttons however long, then its card and actions once a line opens", async () => {
    await open(desk, { surface: "inbox", state: "github", line: "down" });
    const buttons = `[...document.querySelectorAll(".akq-b :is(.nip-acts, .fpp-acts) button")].map((b) => b.textContent.trim())`;
    assert.deepEqual(await desk.run(buttons), []);
    // Longer than a refused read is asked again for (0, 1.5, 4.5 and 10.5 s).
    for (let s = 0; s < 12; s++) {
      await sleep(1000);
      assert.deepEqual(await desk.run(buttons), [], `${s + 1} s: never a Merge that only answers the ask`);
    }
    await desk.run(`(window.__prLab.back(), true)`);
    assert.equal(await until(desk, there(".fpp-acts .fpr-merge-b")), true, "the pull request's own actions");
    assert.equal(await desk.run(there(".fpp-live .fpr")), true, "on its live card");
    assert.equal(await desk.run(there(".nip-acts .u-btn.pri")), false);
    await desk.run(hit(".fpp-acts .fpr-merge-b"));
    const [m] = await sentSoon(desk, "integration.pr_action");
    assert.deepEqual({ action: m?.action, deliverable: m?.deliverable, head_sha: m?.head_sha }, { action: "merge", deliverable: "del_01MAF00000000000000000PR01", head_sha: GITHUB_R2.head_sha });
    assert.deepEqual(await desk.run(sent("ask.answer")), []);
  });

  test("a snapshot whose link is not on its host draws no card", async () => {
    const drew = await open(desk, { surface: "panel", state: "bad" });
    assert.ok(drew.refused && !drew.card);
    assert.equal(await desk.run(`document.body.innerHTML.includes("evil.example")`), false);
  });
});

describe("under a finger", () => {
  // The card's shell is a target of the held finger's menu (kit/ContextMenuHost.tsx), its words never picked there; what
  // is live in it is read and copied where it stands, an open ask's words among them.
  test("a live card's words are selected at rest, in an open ask and in a thread; its shell's never", async () => {
    const pick = (sel) => finger.run(`(() => { const e = document.querySelector(${J(sel)}); if (!e) return null; const s = getSelection(); s.removeAllRanges(); const r = document.createRange(); r.selectNodeContents(e); s.addRange(r); const got = s.toString().replace(/\\s+/g, " ").trim(); s.removeAllRanges(); return { got, all: e.textContent.replace(/\\s+/g, " ").trim(), may: getComputedStyle(e).userSelect }; })()`);
    for (const frame of ["tablet", "phone"]) {
      await finger.frame(FRAMES[frame]);
      for (const surface of ["inbox", "thread"]) {
        await open(finger, { surface, state: "github" });
        assert.equal(await finger.run(`matchMedia("(any-pointer: coarse)").matches`), true);
        assert.equal(await until(finger, there("[data-deliverable] .dlc-live .fpr-title")), true);
        for (const sel of [".fpr-title", ".fpr-br", ".fpr-sha"]) {
          const at = await pick(`[data-deliverable] .dlc-live ${sel}`);
          assert.ok(at?.all && at.got === at.all && at.may !== "none", `${frame}, ${surface}, ${sel}: ${J(at)}`);
        }
        const name = await pick("[data-deliverable] > .dlc-head .dlc-name");
        assert.deepEqual([name.got, name.may], ["", "none"], `${frame}, ${surface}, the card's head: ${J(name)}`);
      }
    }
  });

  for (const [frame, at] of [
    ["phone", { surface: "thread", state: "github" }],
    ["phone", { surface: "mobile", state: "github" }],
    ["phone", { surface: "mobile", state: "gitlab" }],
    ["phone", { surface: "mobile", state: "github-ready" }],
    ["phone", { surface: "inbox", state: "github-ready", intent: "approve" }],
    ["phone", { surface: "compare", state: "github" }],
    ["phone", { surface: "inbox", state: "github", compose: "1" }],
    ["phone", { surface: "card", state: "github" }],
    ["tablet", { surface: "fullpage", state: "github" }],
    ["tablet", { surface: "thread", state: "forgejo" }],
    ["tablet", { surface: "inbox", state: "github", compose: "1" }],
  ]) {
    test(`${frame}: ${at.surface} ${at.state}${at.compose ? " with Request changes open" : ""}: no sideways scroll, 44px targets, the gate`, async () => {
      await finger.frame(FRAMES[frame]);
      for (const mode of ["ink", "paper"]) {
        const drew = await open(finger, { ...at, mode });
        assert.ok(drew.card, J(drew));
        assert.equal(await finger.run(`matchMedia("(pointer: coarse)").matches`), true);
        assert.deepEqual(await finger.run(LAB_AUDIT), [], `${mode}`);
        // Opened, its lists hold a thumb too.
        for (const key of ["changes", "checks", "reviews"]) {
          await finger.run(`(document.querySelector('.fpr-tile[data-key="${key}"] .fpr-more[aria-expanded="false"]')?.click(), true)`);
          await sleep(80);
          assert.deepEqual(await finger.run(LAB_AUDIT), [], `${mode}: ${key} opened`);
        }
        if (["thread", "inbox", "card"].includes(at.surface)) assert.deepEqual(await finger.run(ICONS), { n: 3, step: [44], off: true, clear: true }, `${mode}: one line on ${frame}`);
        const boxes = await finger.run(`(() => { const r = [...document.querySelectorAll(".fpr :is(button, a), .dlc-act")].filter((x) => x.getClientRects().length).map((x) => x.getBoundingClientRect()); return r.some((p, i) => r.some((q, j) => j > i && p.left < q.right - 0.5 && q.left < p.right - 0.5 && p.top < q.bottom - 0.5 && q.top < p.bottom - 0.5)); })()`);
        assert.equal(boxes, false, `${mode}: no two boxes meet`);
      }
    });
  }

  // A double tap as a thumb makes one, at the end of the page, where the bar's lines are the last thing on it.
  // In the bar's last place (blocked, Approve first) and in its first (ready).
  for (const [height, gap, methods, state] of [
    [844, 150, false, "github"],
    [844, 300, false, "github"],
    [664, 150, false, "github"],
    [664, 300, false, "github"],
    [844, 150, true, "github"],
    [844, 150, false, "github-ready"],
    [844, 300, false, "github-ready"],
    [664, 300, false, "github-ready"],
    [844, 150, true, "github-ready"],
  ]) {
    test(`a phone 390x${height}, ${state}: Merge tapped twice ${gap} ms apart${methods ? " with its methods open" : ""} never merges`, async () => {
      await finger.frame({ ...FRAMES.phone, height });
      await open(finger, { surface: "mobile", state });
      const end = `(() => { for (let a = document.querySelector(".fpr-bar"); a; a = a.parentElement) a.scrollTop = 1e6; return true; })()`;
      if (methods) {
        await finger.run(hit(".fpr-merge-m"));
        assert.equal(await until(finger, there(".fpr-seg")), true);
      }
      await finger.run(end);
      await sleep(100);
      const at = await finger.run(`(() => { const r = document.querySelector(".fpr-merge-b").getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
      // Each tap says when it was made, as a real one does: a slow machine handles them late, never further apart.
      const tap = async (ms) => {
        await finger.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: at.x, y: at.y }], timestamp: ms / 1000 });
        await finger.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [], timestamp: ms / 1000 });
      };
      const tall = await finger.run(`document.querySelector(".fpr-bar").offsetHeight`);
      await finger.run(`(window.__taps = [], window.__tapsAt = [], addEventListener("click", (e) => (window.__taps.push(e.target.closest("button")?.className ?? ""), window.__tapsAt.push(e.timeStamp)), true), true)`);
      const first = Date.now();
      await tap(first);
      await sleep(gap);
      await tap(first + gap);
      await sleep(400);
      const taps = await finger.run("window.__taps");
      assert.equal(taps.length, 2, `both taps landed: ${J(taps)}`);
      const apart = await finger.run("window.__tapsAt[1] - window.__tapsAt[0]");
      assert.ok(Math.abs(apart - gap) < 2, `the premise, ${gap} ms apart as the page is told: ${apart}`);
      assert.match(taps[0], /fpr-merge-b/);
      assert.match(taps[1], /fpr-confirm-x/, "Cancel is where Merge was, Confirm never");
      assert.equal(await finger.run(`document.querySelector(".fpr-bar").offsetHeight`), tall, "nothing on the page moved");
      assert.deepEqual(await finger.run(sent("integration.pr_action")), [], "nothing merged");
      assert.equal(await finger.run(there(".fpr-confirm")), true, "still asked: the second tap did not take it back either");
      assert.deepEqual(await finger.run(LAB_AUDIT), []);
      // Pressed on purpose, it merges.
      await sleep(ARMED);
      await finger.run(hit(".fpr-confirm-b"));
      assert.equal((await sentSoon(finger, "integration.pr_action"))[0]?.action, "merge");
    });
  }

  // A second tap after the half second, near Merge's far end, on every phone's width: Cancel or nothing, never Confirm.
  // Ready (Merge first), blocked (Approve first), and an ask that leaves Merge to be confirmed.
  for (const width of [390, 412, 420, 430]) {
    test(`a phone ${width} wide: a tap where Merge was never lands on Confirm, however late`, async () => {
      await finger.frame({ ...FRAMES.phone, width });
      for (const at of [
        { surface: "mobile", state: "github-ready" },
        { surface: "mobile", state: "github" },
        { surface: "inbox", state: "github-ready", intent: "none" },
        { surface: "card", state: "github", intent: "none" },
      ]) {
        const said = `${width} ${J(at)}`;
        await open(finger, at);
        await finger.run(`(() => { document.querySelector(".fpr-bar").scrollIntoView({ block: "end" }); return true; })()`);
        await sleep(100);
        const m = await finger.run(`(() => { const r = document.querySelector(".fpr-merge-b").getBoundingClientRect(), s = document.querySelector(".fpr-split").getBoundingClientRect(); return { l: s.left, r: s.right, x: r.right - 6, y: r.top + r.height / 2, top: r.top, bottom: r.bottom }; })()`);
        const tall = await finger.run(`document.querySelector(".fpr-bar").offsetHeight`);
        const tap = async () => {
          await finger.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: m.x, y: m.y }] });
          await finger.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
        };
        await tap();
        assert.equal(await until(finger, there(".fpr-confirm")), true, said);
        // Everywhere Merge and its method stood, and the whole of its line: Cancel is there, Confirm nowhere on it.
        const over = await finger.run(`[...document.querySelectorAll(".fpr-confirm > *")].map((b) => { const r = b.getBoundingClientRect(); return [b.textContent.trim(), Math.round(r.width) === Math.round(b.parentElement.getBoundingClientRect().width), r.top < ${m.bottom - 1} && r.bottom > ${m.top + 1}]; })`);
        assert.deepEqual(over.sort(), [["Cancel", true, true], ["Confirm squash & merge", true, false]], said);
        assert.equal(await finger.run(`document.querySelector(".fpr-bar").offsetHeight`), tall, `${said}: nothing on the page moved`);
        assert.deepEqual(await finger.run(LAB_AUDIT), [], said);
        await sleep(650);
        await tap();
        await sleep(300);
        assert.deepEqual(await finger.run(sent("integration.pr_action")), [], `${said}: nothing merged`);
        assert.equal(await finger.run(there(".fpr-confirm")), false, `${said}: taken back`);
      }
    });
  }

  test("Confirm takes no press within half a second of the first, wherever it is", async () => {
    await finger.frame(FRAMES.phone);
    await open(finger, { surface: "mobile", state: "github" });
    await finger.run(hit(".fpr-merge-b"));
    assert.equal(await until(finger, there(".fpr-confirm")), true);
    await finger.run(hit(".fpr-confirm-b"));
    await sleep(100);
    assert.deepEqual(await finger.run(sent("integration.pr_action")), []);
    await sleep(ARMED);
    await finger.run(hit(".fpr-confirm-b"));
    assert.equal((await sentSoon(finger, "integration.pr_action")).length, 1);
  });

  test("a phone's file list cuts a long path in its folders, never in the file's name", async () => {
    await finger.frame(FRAMES.phone);
    await open(finger, { surface: "mobile", state: "github" });
    assert.deepEqual(await finger.run(opened), [], "folded on a phone: the whole card and its actions on one screen");
    assert.equal(await finger.run(`document.querySelector(".fpr-bar").getBoundingClientRect().bottom <= innerHeight`), true);
    await finger.run(hit(fold("changes")));
    await until(finger, there(".fpr-file"));
    const cut = `(sel) => [...document.querySelectorAll(sel)].filter((n) => n.scrollWidth > n.clientWidth).map((n) => n.textContent)`;
    assert.ok((await finger.run(`(${cut})(".fpr-fp .fpr-cut")`)).length > 0, "a folder is cut at this width");
    assert.deepEqual(await finger.run(`(${cut})(".fpr-fp .fpr-keep")`), []);
  });

  // A test a width: each opens the lab 20 times, and all five in one came near the runner's limit for a test.
  for (const width of [320, 344, 360, 390, 430])
    test(`the map on a phone and beside a thread, ${width} wide: names on one line, never broken in a word or an extension`, async () => {
      await finger.frame({ ...FRAMES.phone, width });
      for (const surface of ["thread", "mobile", "inbox", "card"])
        for (const state of ["github", "github-ready", "balanced", "gitlab", "forgejo"]) {
          const at = `${surface} ${state} ${width}`;
          await open(finger, { surface, state });
          const places = (await finger.run(PLACES)).filter((p) => !/ more files?$/.test(p.says));
          assert.ok(places.length >= 2, `${at}: ${J(places)}`);
          for (const p of places) assert.ok(p.whole && p.name === p.says.split(", ")[0].split("/").pop(), `${at}: ${J(p)}`);
          assert.deepEqual(await finger.run(LAB_AUDIT), [], at);
        }
    });

  test("the audit sees a map's name broken over two lines, and one cut in its extension", async () => {
    await finger.frame(FRAMES.phone);
    await open(finger, { surface: "mobile", state: "github" });
    await finger.run(`(document.querySelector(".fpr-place-n").style.cssText = "display:block;white-space:normal;width:24px;overflow-wrap:anywhere", true)`);
    assert.ok((await finger.run(LAB_AUDIT)).some((f) => /on two lines/.test(f)));
    await finger.run(`(document.querySelector(".fpr-place-n").style.cssText = "width:50px;overflow:hidden", document.querySelector(".fpr-ext").style.cssText = "flex:0 1 auto;min-width:0;overflow:hidden;width:8px", true)`);
    assert.ok((await finger.run(LAB_AUDIT)).some((f) => /an extension cut|a name cut/.test(f)));
  });

  test("a pull request at the edges of what a snapshot holds: nothing runs past its tile, at any width", async () => {
    for (const width of [320, 344, 360, 390, 834])
      for (const surface of ["thread", "mobile", "inbox"])
        for (const dir of ["ltr", "rtl"]) {
          const at = `${surface} ${width} ${dir}`;
          await finger.frame({ ...(width === 834 ? FRAMES.tablet : FRAMES.phone), width });
          await open(finger, { surface, state: "crowded", dir });
          const past = `[...document.querySelectorAll(".fpr-tile, .fpr-half")].flatMap((t) => { const b = t.getBoundingClientRect(); return [...t.querySelectorAll("*")].filter((c) => { const r = c.getBoundingClientRect(); return r.width && !c.closest(".u-sr") && (r.right > b.right + 1 || r.left < b.left - 1); }).map((c) => t.className + " > " + (c.className?.baseVal ?? c.className)); })`;
          assert.deepEqual(await finger.run(past), [], at);
          assert.equal(await finger.run(`document.querySelectorAll(".fpr-jury .fpr-face").length`), 4, "three faces and how many more");
          assert.equal(await finger.run(text(".fpr-face-more")), "+4");
          for (const key of ["changes", "checks", "reviews"]) {
            await finger.run(hit(fold(key)));
            await sleep(80);
            assert.deepEqual(await finger.run(LAB_AUDIT), [], `${at}: ${key}`);
          }
        }
    await finger.frame(FRAMES.phone);
  });

  test("a phone's merge ask says which commit it merges; one beside a long name drops out whole, never cut", async () => {
    await finger.frame(FRAMES.phone);
    const sha = `(() => { const l = document.querySelector(".fpr-by"), s = l.querySelector(".fpr-sha").getBoundingClientRect(), a = l.querySelector(".fpr-author"), b = l.getBoundingClientRect(); return { seen: s.top < b.bottom - 1, whole: s.right <= b.right + 0.5 && s.left >= b.left - 0.5, author: a.scrollWidth <= a.clientWidth + 1, short: Math.max(0, Math.round(a.offsetWidth + 6 + s.width - b.width)) }; })()`;
    for (const surface of ["inbox", "card", "thread", "mobile"]) {
      await open(finger, { surface, state: "github" });
      assert.deepEqual(await finger.run(sha), { seen: true, whole: true, author: true, short: 0 }, surface);
    }
    await open(finger, { surface: "inbox", state: "crowded" });
    assert.equal((await finger.run(sha)).seen, false);
    // The gate's disc stands clear of its sides.
    await open(finger, { surface: "inbox", state: "github" });
    assert.ok(await finger.run(`(() => { const g = document.querySelector(".fpr-seam").getBoundingClientRect(), d = document.querySelector(".fpr-seam > .fpr-disc").getBoundingClientRect(); return Math.min(d.left - g.left, g.right - d.right); })()`) >= 4.5);
  });

  test("a fork's mark stays on its author's line at any width: the name is cut short instead", async () => {
    const line = `(() => { const l = document.querySelector(".fpr-by"), b = l.getBoundingClientRect(), i = l.querySelector(".u-ic").getBoundingClientRect(), a = l.querySelector(".fpr-author"), n = a.getBoundingClientRect(); return { mark: i.width === 16 && i.top >= b.top - 0.5 && i.bottom <= b.bottom + 0.5 && i.left >= b.left - 0.5 && i.right <= b.right + 0.5, clear: i.left >= n.right || i.right <= n.left, name: n.width >= 24, cut: a.scrollWidth > a.clientWidth }; })()`;
    for (const width of [320, 344, 360, 390])
      for (const surface of ["thread", "inbox", "mobile"])
        for (const state of ["fork", "fork-ready"])
          for (const dir of ["ltr", "rtl"]) {
            const at = `${surface} ${state} ${width} ${dir}`;
            await finger.frame({ ...FRAMES.phone, width });
            await open(finger, { surface, state, dir });
            const drawn = await finger.run(line);
            assert.deepEqual({ ...drawn, cut: true }, { mark: true, clear: true, name: true, cut: true }, at);
            if (width === 320) assert.equal(drawn.cut, true, at);
            assert.deepEqual(await finger.run(LAB_AUDIT), [], at);
          }
    // The audit sees a mark that dropped out of the line.
    await finger.run(`(document.querySelector(".fpr-who").style.display = "contents", document.querySelector(".fpr-author").style.cssText = "flex:none;width:100%", true)`);
    assert.ok((await finger.run(LAB_AUDIT)).some((f) => /^a fork's mark/.test(f)));
    await finger.frame(FRAMES.phone);
  });

  test("Compare's Merge on a phone: the gate's word and the forge's under it, both whole in their tile", async () => {
    const past = `(() => { const t = document.querySelector('.fpr-move[data-key="mergeable"]').getBoundingClientRect(), g = [...document.querySelectorAll('.fpr-move[data-key="mergeable"] .fpr-gate')].map((x) => x.getBoundingClientRect()), a = document.querySelector('.fpr-move[data-key="mergeable"] .fpr-then').getBoundingClientRect(); return { n: g.length, in: g.every((r) => r.left >= t.left + 8 && r.right <= t.right - 8 && r.bottom <= t.bottom - 8), clear: g.every((r) => r.right <= a.left || r.left >= a.right) }; })()`;
    for (const width of [320, 360, 390]) for (const dir of ["ltr", "rtl"]) for (const mode of ["ink", "paper"]) {
      await finger.frame({ ...FRAMES.phone, width });
      await open(finger, { surface: "compare", state: "caught-up", dir, mode });
      assert.deepEqual(await finger.run(past), { n: 4, in: true, clear: true }, J({ width, dir, mode }));
      assert.deepEqual(await finger.run(LAB_AUDIT), [], J({ width, dir, mode }));
    }
    await finger.frame(FRAMES.phone);
  });

  test("the repository is whole at any width: it wraps after a slash, never cut nor under the card's icons; right to left too", async () => {
    const whole = `(() => {
      const id = document.querySelector(".fpr-id"), box = id.getBoundingClientRect(), words = document.createRange();
      words.selectNodeContents(id.querySelector(".fpr-repo"));
      const drawn = [...words.getClientRects(), id.querySelector(".fpr-ref").getBoundingClientRect(), id.querySelector(".fpr-state").getBoundingClientRect()];
      const inside = (r) => r.left >= box.left - 1 && r.right <= box.right + 1 && r.top >= box.top - 1 && r.bottom <= box.bottom + 1;
      return {
        cut: !drawn.every(inside),
        // Each part of it stands on one line of its own.
        broken: [...id.querySelectorAll(".fpr-repo > span")].some((n) => { const r = document.createRange(); r.selectNodeContents(n); return new Set([...r.getClientRects()].map((x) => Math.round(x.top))).size > 1; }),
        icons: [...document.querySelectorAll(".fpr-util svg, .dlc-act svg")].every((x) => { const r = x.getBoundingClientRect(); return drawn.every((w) => r.left >= w.right || r.right <= w.left || r.top >= w.bottom || r.bottom <= w.top); }),
      };
    })()`;
    for (const width of [320, 360, 390])
      for (const [surface, state, words] of [["thread", "github", "acme/atlas"], ["mobile", "gitlab", "platform/infra/deploy-tools"], ["thread", "gitlab", "platform/infra/deploy-tools"], ["card", "gitlab-open", "platform/infra/deploy-tools"], ["inbox", "gitlab-open", "platform/infra/deploy-tools"], ["inbox", "github-ready", "northwind/courier"]])
        for (const dir of ["ltr", "rtl"]) {
          const at = `${surface} ${state} ${width} ${dir}`;
          await finger.frame({ ...FRAMES.phone, width });
          await open(finger, { surface, state, dir });
          assert.equal(await finger.run(text(".fpr-repo")), words, at);
          assert.deepEqual(await finger.run(whole), { cut: false, broken: false, icons: true }, at);
          assert.deepEqual(await finger.run(LAB_AUDIT), [], at);
        }
    await finger.frame(FRAMES.phone);
  });

  test("too narrow for one line, the solid button takes one of its own and the rest share the next, every edge on the bar's", async () => {
    const lines = `(() => { const bar = document.querySelector(".fpr-bar-row"), box = bar.getBoundingClientRect(), by = {}; for (const b of bar.children) { const r = b.getBoundingClientRect(); (by[Math.round(r.top)] ??= []).push({ words: b.textContent.trim(), l: Math.round(r.left - box.left), r: Math.round(box.right - r.right) }); } return Object.values(by); })()`;
    const words = (at) => at.map((line) => line.map((b) => b.words));
    const flush = (at) => at.every((line) => line[0].l === 0 && line.at(-1).r === 0);
    for (const [frame, at, says] of [
      ["phone", { surface: "card", state: "github" }, [["Squash & merge"], ["Request changes", "Decline"]]],
      ["phone", { surface: "inbox", state: "github" }, [["Squash & merge"], ["Request changes", "Decline"]]],
      ["phone", { surface: "inbox", state: "github", intent: "approve" }, [["Approve"], ["Request changes", "Decline"]]],
      ["phone", { surface: "mobile", state: "github" }, [["Approve"], ["Request changes", "Squash & merge"]]],
      ["phone", { surface: "mobile", state: "github-ready" }, [["Squash & merge"], ["Approve", "Request changes"]]],
      ["phone", { surface: "mobile", state: "gitlab" }, [["Approve", "Request changes"]]],
    ]) {
      await finger.frame(FRAMES[frame]);
      await open(finger, at);
      const drawn = await finger.run(lines);
      assert.deepEqual(words(drawn), says, J(at));
      assert.ok(flush(drawn), `${J(at)}: ${J(drawn)}`);
    }
    await finger.frame(FRAMES.tablet);
    await open(finger, { surface: "card", state: "github" });
    assert.deepEqual(words(await finger.run(lines)), [["Squash & merge", "Request changes", "Decline"]], "a tablet: one line");
  });
});
