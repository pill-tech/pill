// #38756 (itm_01MAAK59B3D8V5ERM60XV2NJ08): a chat (`chat/ChannelChat.tsx`) reads older messages by itself as it is
// scrolled near its top, with no Show earlier to press, and what was on screen stays exactly where it was while they
// land above it. Checked three ways:
//
//   - the pure rules of `chat/chatScroll.ts` (loaded): how near the top a load goes, the cap of loads in a row with no
//     hand on the transcript, the keys that read back by hand;
//   - the chat's source and sheet: no button, a 1px line at the column's top, the quiet loading line and Try again,
//     `overflow-anchor: none` on the transcript and each run keyed (`data-key`), the loads' order kept (#32663);
//   - in a real headless Chrome (CHROME=…), `keepScroll` itself on a transcript under the chat's own sheet: a bubble on
//     screen moves at most 1px (sampled before the frame is painted) as older runs land above it in chunks, as an older
//     message is taken into the top run (the run drawn again under a new key), as a day line and the loading line come
//     and go, and as the transcript is resized; at its foot it keeps its foot as a message comes in, and scrolled up a
//     new message at the foot moves nothing; a transcript shorter than its screen fills itself, at most six loads in a
//     row with no hand on it, and a wheel up reads on;
//   - Step 4 (Review 1): the loading and error pills float over the transcript (no shift, never in its log), a failed
//     hub page stops only the step that needs it, a page's rows not yet in the copy count as loading, Find's reveal is
//     never taken back, a disposed keeper never loads, and an at-foot frame never yanks a scroll begun in it;
//   - in Safari's engine (Playwright WebKit, PLAYWRIGHT_DIR=…, as test/webkit-qa/boat.sh installs it) at Desktop
//     1440x900, iPad landscape 1194x834 and Phone 390x844 (touch): a fling up into a load moves each frame by exactly
//     the fling (≤1px), older runs landing in chunks move nothing, the pill shifts nothing, and no page error (a
//     ResizeObserver loop above all).

import { after, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";
import { evalInSession } from "./browser.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(here, "../src");
const source = (p) => asEnglish(readFileSync(resolve(SRC, p), "utf8"));
const CHAT = source("chat/ChannelChat.tsx");
const CSS = source("design/chat.css");
const SCROLL_TS = source("chat/chatScroll.ts");
const SEARCH_CSS = source("thread/search/search.css");
const J = JSON.stringify;

const S = await load("chat/chatScroll");

// ------------------------------------------------------------------------------------------------ pure rules

describe("the rules", () => {
  test("a load goes within 360px of the top, at most six in a row with no hand on the transcript", () => {
    assert.equal(S.NEAR_TOP_PX, 360);
    assert.equal(S.MAX_AUTO_BURSTS, 6);
    assert.equal(S.FOOT_PX, 48);
    assert.equal(S.mayLoad({ can: true, scrollTop: 0, bursts: 0 }), true);
    assert.equal(S.mayLoad({ can: true, scrollTop: 360, bursts: 5 }), true, "at the threshold");
    assert.equal(S.mayLoad({ can: true, scrollTop: 361, bursts: 0 }), false, "further down: nothing yet");
    assert.equal(S.mayLoad({ can: true, scrollTop: 0, bursts: 6 }), false, "the cap");
    assert.equal(S.mayLoad({ can: false, scrollTop: 0, bursts: 0 }), false, "nothing older, or a load under way");
  });
  test("PageUp, ArrowUp and Home read back by hand; other keys do not", () => {
    for (const k of ["PageUp", "ArrowUp", "Home"]) assert.equal(S.upKey(k), true, k);
    for (const k of ["PageDown", "ArrowDown", "End", " ", "a"]) assert.equal(S.upKey(k), false, k);
  });
  test("the keys that scroll it: none a field takes for its caret, no Space that presses a button, none already taken", () => {
    const on = (is = "", extra = {}) => ({ isContentEditable: false, closest: (sel) => (is && sel.split(",").includes(is) ? {} : null), ...extra });
    const does = (key, target, defaultPrevented = false) => S.scrollKey({ key, target, defaultPrevented });
    const pages = ["PageUp", "PageDown"];
    const caret = ["ArrowUp", "ArrowDown", "Home", "End", " "];
    for (const k of [...pages, ...caret]) {
      assert.equal(does(k, on()), true, `on the transcript: ${k}`);
      assert.equal(does(k, null), true, `on nothing: ${k}`);
      assert.equal(does(k, on(), true), false, `taken: ${k}`);
      for (const field of [on("input"), on("textarea"), on("select"), on("", { isContentEditable: true })]) assert.equal(does(k, field), pages.includes(k), `typed: ${k}`);
      for (const press of ["button", "a[href]", "summary", "[role=button]"]) assert.equal(does(k, on(press)), k !== " ", `${press}: ${k}`);
    }
    for (const k of ["a", "Enter", "Escape", "Tab", "ArrowLeft", "ArrowRight", "Shift"]) assert.equal(does(k, on()), false, k);
  });
});

describe("scrolled by hand, or only tapped (n2)", () => {
  // As the chat feeds it (ChannelChat's `byHand`, `byScroll`): where the transcript stands, and a clock of its own.
  const at = (from = 1000) => {
    const clock = { t: 5_000 };
    const h = S.handScroll(() => clock.t);
    h.clear(from);
    return { h, clock };
  };
  test("a finger that rolls while it taps Save moves the transcript 8px at most: no scroll", () => {
    assert.equal(S.HAND_SCROLL_PX, 8);
    const { h } = at();
    assert.deepEqual([h.hand(1000), h.hand(1000), h.scrolled(1004), h.hand(1004), h.scrolled(1008)], [false, false, false, false, false]);
  });
  test("a drag or a wheel past 8px is one, in one step, in small ones, or read before its scroll is said", () => {
    const one = at().h;
    assert.deepEqual([one.hand(1000), one.scrolled(880)], [false, true]);
    const slow = at().h;
    assert.deepEqual([slow.hand(1000), slow.scrolled(996), slow.hand(996), slow.scrolled(992), slow.hand(992), slow.scrolled(991)], [false, false, false, false, false, true]);
    assert.equal(at().h.hand(991), true, "the finger's own frame, its scroll event still to come");
  });
  test("moved with no hand on it (the field brought over the keys, the clamp as they go), however far: no scroll", () => {
    const { h, clock } = at();
    assert.equal(h.scrolled(700), false);
    // A roll long over, then the shell's move; and the next roll counts from where that left it.
    assert.equal(h.hand(700), false);
    clock.t += S.HAND_SCROLL_MS + 1;
    assert.equal(h.scrolled(400), false);
    assert.deepEqual([h.hand(400), h.scrolled(405)], [false, false]);
    // A roll on Save, then the field closed over it (`clear`): the keys' own clamp, in the same breath, is nobody's.
    h.hand(405);
    h.clear(405);
    assert.equal(h.scrolled(100), false);
  });
  test("the scrollbar held is a hand for as long as it is, however long it rests first; past 8px, as any", () => {
    const { h, clock } = at();
    h.hold(1000);
    clock.t += 10 * S.HAND_SCROLL_MS;
    assert.deepEqual([h.scrolled(1006), h.scrolled(992), h.scrolled(991)], [false, false, true]);
    clock.t += 10 * S.HAND_SCROLL_MS;
    assert.equal(h.letGo(991), true);
    // Let go of: what moves the transcript later is nobody's.
    clock.t += S.HAND_SCROLL_MS + 1;
    assert.deepEqual([h.scrolled(700), h.letGo(700)], [false, false]);
  });
  test("let go of before its scroll is said, or a page still sliding from a press beside the thumb: its own", () => {
    const quick = at().h;
    quick.hold(1000);
    assert.equal(quick.letGo(900), true, "read as it is let go of");
    const slide = at();
    slide.h.hold(1000);
    assert.equal(slide.h.letGo(1000), false);
    slide.clock.t += 100;
    assert.deepEqual([slide.h.scrolled(994), slide.h.scrolled(940)], [false, true]);
    // A press that moved nothing, and the shell's move well after it.
    const still = at();
    still.h.hold(1000);
    still.h.letGo(1000);
    still.clock.t += S.HAND_SCROLL_MS + 1;
    assert.equal(still.h.scrolled(700), false);
  });
  test("a field opened or closed, or Find's jump, lets go of the scrollbar too", () => {
    const { h } = at();
    h.hold(1000);
    h.clear(1000);
    assert.deepEqual([h.scrolled(500), h.letGo(500)], [false, false]);
  });
});

// ------------------------------------------------------------------------------------------------ the source

describe("a page's rows not yet in the copy (Review 1 P2-3)", () => {
  test("rows landed: more threads than when it asked, no more on the hub, or a failed page", () => {
    assert.equal(S.PAGE_SETTLE_MS, 450);
    const base = { threadsAt: 3, threads: 3, hubEarlier: true, error: false };
    assert.equal(S.rowsLanded(base), false, "answered, rows not yet in");
    assert.equal(S.rowsLanded({ ...base, threads: 4 }), true);
    assert.equal(S.rowsLanded({ ...base, hubEarlier: false }), true);
    assert.equal(S.rowsLanded({ ...base, error: true }), true);
  });
  test("no second page is asked in the gap between a page's answer and its rows, however often the top is checked", () => {
    // The chat's own rule (ChannelChat: `pageArriving` in `loadingEarlier`, cleared by `rowsLanded` or PAGE_SETTLE_MS
    // after the read ends), stepped every frame while the keeper checks the top.
    const sim = { threads: 3, hubEarlier: true, error: false, reading: false, arriving: false, threadsAt: 0, quietAt: 0, pages: 0 };
    const settle = (now) => {
      if (!sim.arriving) return;
      if (S.rowsLanded(sim)) sim.arriving = false;
      else if (!sim.reading && now - sim.quietAt >= S.PAGE_SETTLE_MS) sim.arriving = false;
    };
    const check = (now) => {
      settle(now);
      if (sim.reading || sim.arriving || !sim.hubEarlier) return;
      sim.pages += 1;
      sim.reading = true;
      sim.arriving = true;
      sim.threadsAt = sim.threads;
    };
    check(0);
    assert.equal(sim.pages, 1);
    // The page answers at 120ms; its rows reach the copy at 380ms.
    sim.reading = false;
    sim.quietAt = 120;
    for (let t = 120; t < 380; t += 16) check(t);
    assert.equal(sim.pages, 1, "nothing more asked while its rows are on their way");
    sim.threads = 6;
    check(380);
    assert.equal(sim.pages, 2, "the next page once they landed");
    // A page that brings none of this contact's (Home's pages on an older hub): the wait ends PAGE_SETTLE_MS after.
    sim.reading = false;
    sim.quietAt = 400;
    for (let t = 400; t < 400 + S.PAGE_SETTLE_MS; t += 16) check(t);
    assert.equal(sim.pages, 2);
    check(400 + S.PAGE_SETTLE_MS);
    assert.equal(sim.pages, 3);
  });
  test("Try again after a failed page: the old error still held while its read is under way never ends the wait (R2-1)", () => {
    // ChannelChat's effect, as it decodes its key: `error: failed === "1" && reading1 !== "1"`.
    const landed = (o) => S.rowsLanded({ threadsAt: o.threadsAt, threads: o.threads, hubEarlier: o.more, error: o.failed && !o.reading });
    const retry = { threadsAt: 3, threads: 3, more: true, failed: true, reading: true };
    assert.equal(landed(retry), false, "retry in flight: the hub still holds the last error (paging.ts), the load is under way");
    assert.equal(landed({ ...retry, reading: false }), true, "the retry failed too: the wait ends at once");
    assert.equal(landed({ ...retry, failed: false, reading: false, threads: 5 }), true, "the retry landed its rows");
    assert.equal(landed({ ...retry, failed: false, reading: false }), false, "answered, rows not yet in: PAGE_SETTLE_MS waits");
  });
});

describe("the line put back, by plain numbers (R2-2)", () => {
  // A transcript and a kept bubble as plain objects: the transcript's top at 0 on screen, the bubble wherever it is now.
  const fake = (scrollTop, bubbleTop) => {
    const el = { isConnected: true, getBoundingClientRect: () => ({ top: bubbleTop }) };
    const trx = { scrollTop, scrollHeight: 4000, getBoundingClientRect: () => ({ top: 0 }) };
    return { trx, el };
  };
  const anchorAt = (el, scrollTop, offset) => ({ el, runEl: null, runKey: "", at: "", text: "", offset, runOffset: 0, scrollTop, scrollHeight: 4000 });
  test("iOS pulled past the top (taken at 10, now -20): the member's own 30px is never put back", () => {
    // Taken at scrollTop 10 with the bubble 100px down; pulled to -20, it stands 30px lower, all of it the member's.
    const { trx, el } = fake(-20, 130);
    const writes = [];
    assert.equal(S.restoreAnchor(trx, anchorAt(el, 10, 100), (t) => writes.push(t)), 0);
    assert.deepEqual(writes, [], "no write: clamped first, 20px of the pull would have been taken back");
  });
  test("pulled past the top while 50px landed above: only the 50px is put back, the write never negative", () => {
    const { trx, el } = fake(-20, 180);
    const writes = [];
    assert.equal(S.restoreAnchor(trx, anchorAt(el, 10, 100), (t) => writes.push(t)), 50);
    assert.deepEqual(writes, [50]);
  });
  test("both at or above 0: what landed above is put back, the member's own move kept", () => {
    const { trx, el } = fake(200, 150);
    const writes = [];
    // Taken at 240, 100px down; scrolled up by 40 by hand (bubble at 140), and 10px landed above (150).
    assert.equal(S.restoreAnchor(trx, anchorAt(el, 240, 100), (t) => writes.push(t)), 10);
    assert.deepEqual(writes, [210]);
  });
});

// ------------------------------------------------------------------------------------------------ the source

describe("the chat's source and sheet", () => {
  test("no Show earlier: a 1px line at the column's top, a quiet pill over the transcript, Try again only where the hub's page failed", () => {
    assert.doesNotMatch(CHAT, /Show earlier/);
    assert.doesNotMatch(CHAT, /<button[^>]*class="lk more"/);
    assert.ok(CHAT.indexOf('class="cc-top"') > CHAT.indexOf('<div class="cccol">'), "the line inside the column");
    assert.ok(CHAT.indexOf('class="cc-top"') < CHAT.indexOf("<For each={visible()}"), "at its top");
    // P2-1(a), M6: the pills sit over the transcript in `.cctr`, outside the scroller and its log.
    // R2-4: one live region that stays, so each change of what it says is read out; the pills in it say nothing alone.
    const hud = CHAT.indexOf('<div class="cc-hud" role="status" aria-live="polite" data-find-skip="">');
    assert.ok(hud > CHAT.indexOf('<div class="cctr">') && hud < CHAT.indexOf('class="trx"'), "the pills before the transcript, inside .cctr");
    const log = CHAT.slice(CHAT.indexOf('class="trx"'), CHAT.indexOf('<div class="ccfoot">'));
    assert.doesNotMatch(log, /cc-more|cc-err/, "never inside the log");
    assert.match(CHAT, /<Show when=\{earlierActive\(\) && loadingEarlier\(\) && !showErr\(\)\}>\s*<p class="cc-more">\s*Loading earlier…/);
    const pills = CHAT.slice(hud, CHAT.indexOf('class="trx"'));
    assert.equal((pills.match(/role="status"|aria-live=/g) ?? []).length, 2, "the region's own two, on .cc-hud alone");
    // P2-2, M3: shown only when the hub's page is the next step; kept, and busy, while Try again reads.
    assert.match(CHAT, /const hubNext = \(\) => !piecesEarlier\(\) && threads\(\)\.length <= visible\(\)\.length && hubEarlier\(\);/);
    // R2-3: said only near the top, never over the newest messages at the foot.
    assert.match(CHAT, /const showErr = \(\) => !!earlierError\(\) && hubNext\(\) && nearTop\(\);/);
    assert.match(CHAT, /const \[nearTop, setNearTop\] = createSignal\(true, \{ ownedWrite: true \}\);/);
    assert.match(CHAT, /<Show when=\{showErr\(\)\}>\s*<p\s+class="cc-err"\s+ref=/);
    assert.match(CHAT, /<span>Couldn’t load earlier messages<\/span>\s*<button type="button" class="lk" aria-busy=\{loadingEarlier\(\) \? "true" : undefined\} onClick=\{retryEarlier\}>\s*Try again/);
    assert.match(CHAT, /const retryEarlier = \(\) => \{\s*keeper\?\.gesture\(\);\s*if \(hubNext\(\)\) earlier\(\);/);
    assert.match(CHAT, /createEffect\(showErr, \(on\) => \{\s*if \(on \|\| !errFocused\) return;[\s\S]{0,80}trx\?\.focus\(\{ preventScroll: true \}\)/, "focus to the transcript once the page came");
    // The sheet.
    assert.match(CSS, /\.s10k \.cctr\{position:relative;/);
    assert.match(CSS, /\.s10k \.cc-top\{position:absolute;inset-block-start:0;inset-inline:0;height:1px;pointer-events:none\}/, "out of flow: no room taken (M9)");
    assert.match(CSS, /\.s10k \.cc-hud\{position:absolute;inset-block-start:10px;inset-inline:0;z-index:2;display:flex;justify-content:center;pointer-events:none\}/);
    // R2-P2: under Find's bar while it is open, never under it.
    assert.match(CSS, /\.s10k \.cctr\[data-tf-open\]>\.cc-hud\{inset-block-start:calc\(var\(--tf-top,8px\) \+ var\(--tf-h,52px\) \+ 8px\)\}/);
    assert.match(CSS, /\.s10k \.cc-hud>p\{[^}]*border:1px solid var\(--u-line\);border-radius:999px;background:var\(--u-panel\);color:var\(--u-text-2\);font:var\(--u-t-small\)/);
    assert.match(CSS, /@media \(prefers-reduced-motion:reduce\)\{\.s10k \.cc-more\{animation:none\}\}/);
    assert.match(CSS, /\.s10k \.cc-err\{pointer-events:auto\}/);
    assert.match(CSS, /@media \(pointer:coarse\)\{\.s10k \.cc-err>button\{min-height:44px;margin-block:-10px\}\}/);
    assert.doesNotMatch(CSS, /\.cccol>\.more/);
  });
  test("the browser's own scroll anchoring is off on the transcript, and each run says its key", () => {
    assert.match(CSS, /\.s10k \.trx\{[^}]*overflow-anchor:none/);
    assert.match(CHAT, /class="rn"\s+data-key=\{props\.part\.key\}/);
  });
  test("the loads keep their order (#32663): a shown thread's older pieces first, then older threads, never two at once", () => {
    const earlier = CHAT.slice(CHAT.indexOf("const earlier = () => {"), CHAT.indexOf("const retryEarlier"));
    assert.match(earlier, /^const earlier = \(\) => \{\s*if \(loadingEarlier\(\) \|\| !hasEarlier\(\)\) return;\s*setEarlierActive\(true\);/);
    assert.ok(earlier.indexOf("piecesEarlier()") < earlier.indexOf("contactPage.more()"));
    assert.match(earlier, /threadsAtLoad = threads\(\)\.length;\s*setPageArriving\(true\);\s*if \(filtered\(\)\) contactPage\.more\(\);/, "P2-3: the page's rows awaited");
    assert.match(earlier, /setShown\(shown\(\) \+ SHOWN\);/);
    assert.doesNotMatch(earlier, /queueMicrotask|scrollHeight/, "the keeper keeps the place, not a guess before the read lands");
  });
  test("a page's rows not yet in the copy count as loading, until they land, the hub has no more, it failed, or 450ms after the read (P2-3)", () => {
    assert.match(CHAT, /const \[pageArriving, setPageArriving\] = createSignal\(false, \{ ownedWrite: true \}\);/);
    assert.match(CHAT, /const loadingEarlier = \(\) => contactPage\.state\(\)\.loading \|\| reading\(\) \|\| pageArriving\(\) \|\| piecesLoading\(\) \|\| feedsPending\(\);/);
    assert.match(CHAT, /if \(rowsLanded\(\{ threadsAt: threadsAtLoad, threads: Number\(n\), hubEarlier: more === "1", error: failed === "1" && reading1 !== "1" \}\)\) \{\s*setPageArriving\(false\);/, "R2-1: an old error counts only once the retry's read has ended");
    assert.match(CHAT, /if \(reading1 !== "1"\) arriveTimer = setTimeout\(\(\) => setPageArriving\(false\), PAGE_SETTLE_MS\);/);
    assert.match(CHAT, /onCleanup\(\(\) => clearTimeout\(arriveTimer\)\);/);
    assert.match(CHAT, /setShown\(SHOWN\);\s*setPageArriving\(false\);\s*setEarlierActive\(false\);\s*keeper\?\.reset\(\);/, "a new chat waits for nothing of the last");
  });
  test("a failed hub page stops only the step that needs it (P2-2); Loading earlier only for a load the chat began (M2)", () => {
    assert.match(CHAT, /const canAuto = \(\) => hasEarlier\(\) && !loadingEarlier\(\) && lineOpen\(\) && !\(earlierError\(\) && hubNext\(\)\);/);
    assert.match(CHAT, /createEffect\(loadingEarlier, \(on\) => \{\s*if \(!on\) setEarlierActive\(false\);/);
  });
  test("a name being typed: the foot let go of and the line kept; back to the foot past what came in meanwhile, unless scrolled by hand (n1, n2, m1)", () => {
    assert.match(CHAT, /keeper\?\.release\(\{ keepAnchor: true \}\);/);
    assert.match(CHAT, /heightBefore \|\|= trx\?\.scrollHeight \?\? 0;/, "from the first field opened, not the next one");
    assert.match(CHAT, /const back = fromFoot && trx\.scrollHeight - trx\.scrollTop - trx\.clientHeight <= 2 \* FOOT_PX \+ growth;\s*tallBefore = 0;\s*heightBefore = 0;\s*fromFoot = false;/);
    assert.match(CHAT, /const place = \(\) => \(trx\?\.scrollTop \?\? 0\) - \(keeper\?\.written\(\) \?\? 0\);/, "the keeper's own writes are no hand's");
    assert.match(CHAT, /senders\.close\(\);\s*tallBefore = 0;\s*heightBefore = 0;\s*fromFoot = false;/, "a new chat owes nothing of the last");
    assert.match(CHAT, /onCleanup\(\(\) => listening\?\.abort\(\)\);/);
  });
  test("the keeper: wired to the transcript, checked again as a load lands, reset by a new chat and by the line coming back; Find lets it go", () => {
    assert.match(CHAT, /keeper = keepScroll\(el, \{ canLoad: \(\) => untrack\(canAuto\), load: \(\) => untrack\(earlier\), onNearTop: setNearTop \}\);/);
    assert.match(CHAT, /onScroll=\{\(\) => keeper\?\.onScroll\(\)\}/);
    assert.match(CHAT, /createEffect\(canAuto, \(ok\) => \{\s*if \(ok\) keeper\?\.check\(\);/);
    assert.match(CHAT, /if \(on && !wasOpen\) keeper\?\.gesture\(\);/);
    assert.match(CHAT, /onCleanup\(\(\) => keeper\?\.dispose\(\)\);/);
    assert.match(CHAT, /beforeReveal: \(\) => \{\s*keeper\?\.release\(\);\s*fromFoot = false;\s*hands\.clear\(place\(\)\);\s*\},/, "P2-4; and a name's field closing later never takes it back");
    // Restored in the observer's own callback (before paint), and again in the frame; every write told from a scroll.
    assert.match(SCROLL_TS, /new MutationObserver\(changed\)/);
    assert.match(SCROLL_TS, /if \(wrote !== null && Math\.abs\(now - wrote\) <= 1\) \{/);
    assert.match(SCROLL_TS, /const delta = anchorDelta\(trx, a\) - \(a\.scrollTop - trx\.scrollTop\);/, "R2-2: the member's own move taken raw");
    assert.match(SCROLL_TS, /write\(Math\.max\(0, Math\.max\(0, trx\.scrollTop\) \+ delta\)\);/, "iOS pulled past the top counts as 0 on the write");
    assert.match(SCROLL_TS, /rootMargin: `\$\{NEAR_TOP_PX\}px 0px 0px 0px`/);
    // M4, M8.
    assert.match(SCROLL_TS, /disposed = true;\s*if \(checking !== null\) clearTimeout\(checking\);/);
    assert.match(SCROLL_TS, /if \(!\(stuck && trx\.scrollHeight === lastHeight\)\) settle\(\);/);
  });
});

// ------------------------------------------------------------------------------------------------ in Chrome

/** A headless Chrome on one page, spoken to over its debugging protocol. */
async function openChrome(url) {
  const chrome = process.env.CHROME;
  if (!chrome) throw new Error("CHROME is not set: the path to a headless Chrome");
  const profile = await mkdtemp(join(tmpdir(), "pill-chrome-"));
  const proc = spawn(chrome, ["--headless", "--remote-debugging-port=0", `--user-data-dir=${profile}`, "--no-first-run", "--disable-smooth-scrolling", "--window-size=900,700", ...(process.env.PILL_CHROME_SANDBOX === "1" ? [] : ["--no-sandbox"]), "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  const wsUrl = await new Promise((res, rej) => {
    let text = "";
    proc.stderr.on("data", (d) => {
      text += d;
      const m = text.match(/DevTools listening on (ws:\/\/\S+)/);
      if (m) res(m[1]);
    });
    proc.on("exit", (c) => rej(new Error(`the browser stopped (${c})`)));
  });
  const ws = new WebSocket(wsUrl);
  await new Promise((r) => (ws.onopen = r));
  let n = 0;
  const waiting = new Map();
  const said = [];
  ws.onmessage = (e) => {
    const m = JSON.parse(String(e.data));
    if (m.method === "Runtime.exceptionThrown") said.push(m.params.exceptionDetails?.exception?.description ?? m.params.exceptionDetails?.text ?? "exception");
    const w = waiting.get(m.id);
    if (!w) return;
    waiting.delete(m.id);
    m.error ? w.reject(new Error(m.error.message)) : w.resolve(m.result);
  };
  const send = (method, params = {}, sessionId) =>
    new Promise((resolve, reject) => {
      const id = ++n;
      waiting.set(id, { resolve, reject });
      ws.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) }));
    });
  const { targetId } = await send("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await send("Target.attachToTarget", { targetId, flatten: true });
  await send("Runtime.enable", {}, sessionId);
  await send("Page.enable", {}, sessionId);
  await send("Emulation.setDeviceMetricsOverride", { width: 900, height: 700, deviceScaleFactor: 2, mobile: false }, sessionId);
  await send("Page.navigate", { url }, sessionId);
  // The page's own exception keeps its details; a promise is held by the page till it settles (evalInSession).
  const run = (expression) => evalInSession(send, sessionId, expression);
  const until = async (expression, ms = 15_000) => {
    const end = Date.now() + ms;
    for (;;) {
      const v = await run(expression).catch(() => null);
      if (v) return v;
      if (Date.now() > end) throw new Error(`not in time: ${expression}\nthe page said: ${said.join("\n") || "(nothing)"}`);
      await new Promise((r) => setTimeout(r, 50));
    }
  };
  /** A real wheel over the transcript: the member's own hand. */
  const wheel = (deltaY, x = 450, y = 300) => send("Input.dispatchMouseEvent", { type: "mouseWheel", x, y, deltaX: 0, deltaY }, sessionId);
  const close = async () => {
    ws.close();
    proc.kill("SIGKILL");
    await new Promise((r) => setTimeout(r, 200));
    await rm(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 }).catch(() => {});
  };
  return { run, until, wheel, close, said };
}

/** The keeper, as plain JavaScript for the page: the module the app builds, its types dropped. */
const KEEPER_JS = ts.transpileModule(SCROLL_TS, { fileName: "chatScroll.ts", compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;

// A transcript as the chat draws it (`.s10k .trx > .cccol`, runs of bubbles, day lines), under the chat's own sheet,
// with a stand-in for the chat's loads: `world.load()` lands `world.batch` older runs above, in chunks a task apart.
const PAGE = `<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<style>:root{--u-read:760px;--u-gutter:16px;--u-panel:#eee;--u-line:#ccc;--u-text:#111;--u-text-2:#666;--u-t-small:500 12px/16px sans-serif;--u-t-ui:500 13px/20px sans-serif;--u-t-read:400 15px/22px sans-serif}
html,body{margin:0;height:100%}.s10k{display:grid;height:100%;grid-template-rows:minmax(0,1fr)}.s10k .bu{margin:0;padding:8px 12px;font:var(--u-t-read)}.s10k .rn{display:grid}
</style><link rel="stylesheet" href="/chat.css"><link rel="stylesheet" href="/search.css"></head>
<body><section class="s10k"><div class="cctr"><div class="cc-hud" role="status" aria-live="polite"></div><div class="trx" tabindex="0"><div class="cccol"><div class="cc-top" aria-hidden="true"></div></div></div></div></section>
<script type="module">
import { keepScroll } from "/chatScroll.js";
const trx = document.querySelector(".trx");
const col = document.querySelector(".cccol");
let seq = 1000000;
const run = (n, who, at) => {
  const r = document.createElement("div");
  r.className = "rn"; r.dataset.key = "k" + (at - n); r.dataset.from = who;
  for (let i = 0; i < n; i++) { const p = document.createElement("p"); p.className = "bu"; p.dataset.at = String(at - n + i); p.textContent = "Message " + (at - n + i) + (i % 2 ? " with a longer line of words that wraps onto a second line in the column" : ""); r.append(p); }
  return r;
};
const hud = document.querySelector(".cc-hud");
const firstRun = () => col.querySelector(".rn");
// Every error the page raised, a ResizeObserver loop above all (it comes as an error event, never an exception).
const errors = [];
addEventListener("error", (e) => errors.push(String(e.message || e.error || "error")));
const w = (window.world = { loads: 0, older: 0, batch: 4, chunked: true, loading: false, empty: false });
w.prepend = (k) => { for (let i = 0; i < k; i++) { seq -= 10; const r = run(1 + (seq % 3), seq % 2 ? "assistant" : "them", seq); col.querySelector(".cc-top").after(r); } };
w.append = () => { const r = run(2, "them", 2000000 + w.loads * 10 + Math.floor(Math.random() * 5)); col.append(r); };
// As the chat draws it: "Loading earlier…" a pill over the transcript (\`.cc-hud\`), never in its flow.
w.pill = (on) => { if (on && !hud.firstChild) { const p = document.createElement("p"); p.className = "cc-more"; p.textContent = "Loading earlier…"; hud.append(p); } else if (!on) hud.replaceChildren(); };
w.load = () => {
  w.loads++; w.loading = true;
  w.pill(true);
  const chunks = w.empty ? [] : w.chunked ? Array.from({ length: w.batch }, () => 1) : [w.batch];
  const step = () => {
    const k = chunks.shift();
    // Landed: the chat checks the top again as its loads settle (ChannelChat's \`canAuto\` effect calls \`check()\`).
    if (k === undefined) { w.pill(false); w.loading = false; w.keeper.check(); return; }
    w.prepend(k); w.older += k;
    setTimeout(step, w.delay ?? 30);
  };
  setTimeout(step, w.delay ?? 30);
};
w.can = () => !w.loading && w.older < (w.max ?? 1e9);
w.near = [];
w.keeper = keepScroll(trx, { canLoad: () => w.can(), load: () => w.load(), onNearTop: (n) => w.near.push(n) });
// Find's bar opened over the transcript, as FindBar tells its screen (\`data-tf-open\`, \`--tf-h\`).
w.find = (on) => {
  const cctr = document.querySelector(".cctr");
  cctr.querySelector(".tf-dock")?.remove();
  if (!on) { cctr.removeAttribute("data-tf-open"); cctr.style.removeProperty("--tf-h"); return; }
  const dock = document.createElement("div"); dock.className = "tf-dock";
  dock.innerHTML = '<div class="tf-float"><div class="tf-bar" style="height:52px;background:#ddd"></div></div>';
  cctr.prepend(dock); cctr.setAttribute("data-tf-open", "chat"); cctr.style.setProperty("--tf-h", "52px");
};
w.overlap = () => {
  const a = document.querySelector(".tf-float")?.getBoundingClientRect(); const b = document.querySelector(".cc-hud>p")?.getBoundingClientRect();
  if (!a || !b) return null;
  return Math.max(0, Math.min(a.right, b.right) - Math.max(a.left, b.left)) * Math.max(0, Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top));
};
w.keeper.watchTop(col.querySelector(".cc-top"));
trx.addEventListener("scroll", () => w.keeper.onScroll());
// A bubble's place on screen, every frame before it is painted (a frame callback made after the change): its time,
// how far below the transcript's top, and the worst drift seen since the mark.
w.track = (at) => {
  const top = () => { const b = trx.querySelector('.bu[data-at="' + at + '"]'); return b ? b.getBoundingClientRect().top - trx.getBoundingClientRect().top : null; };
  // \`shift\`: how far the member's own scroll (a fling) has moved it since, which is no drift.
  const t = { at, from: top(), shift: 0, worst: 0, frames: 0, missing: 0 };
  t.sample = () => {
    if (!t.on) return;
    const y = top();
    if (y === null) t.missing++;
    else if (Math.abs(y - t.from - t.shift) > t.worst) { t.worst = Math.abs(y - t.from - t.shift); t.worstAt = { frame: t.frames, y, want: t.from + t.shift, top: trx.scrollTop, h: trx.scrollHeight, loads: w.loads }; }
    t.frames++;
  };
  t.on = true; w.t = t; return t.from;
};
// Sampled as each frame is about to be painted: in a resize watch made after the keeper's (so after its own, which runs
// after layout), fed a resize every frame; a frame callback would see the frame before the keeper's resize watch.
const probe = document.createElement("div");
probe.style.cssText = "position:fixed;left:0;top:0;width:1px;height:1px;pointer-events:none";
document.body.append(probe);
new ResizeObserver(() => w.t?.sample()).observe(probe);
let flip = false;
const feed = () => { probe.style.width = (flip = !flip) ? "2px" : "1px"; requestAnimationFrame(feed); };
requestAnimationFrame(feed);
w.untrack = () => { const t = w.t; t.on = false; const b = trx.querySelector('.bu[data-at="' + t.at + '"]'); const y = b ? b.getBoundingClientRect().top - trx.getBoundingClientRect().top : null; return { from: t.from, now: y, worst: t.worst, frames: t.frames, missing: t.missing, worstAt: t.worstAt ?? null }; };
w.firstShown = () => { const top = trx.getBoundingClientRect().top; return [...trx.querySelectorAll(".bu")].find((b) => b.getBoundingClientRect().top >= top)?.dataset.at ?? null; };
w.foot = () => trx.scrollHeight - trx.scrollTop - trx.clientHeight;
w.frames = (k = 2) => new Promise((r) => { const f = () => (k-- <= 0 ? r(true) : requestAnimationFrame(f)); requestAnimationFrame(f); });
w.firstRun = firstRun;
// A run's header, as the chat draws one nothing names: its name (\`.sn-b\`), or the taller field in its place (\`.sn-e\`).
w.head = (r, open) => {
  r.querySelector(".by")?.remove();
  const h = document.createElement("div"); h.className = "by by-sn";
  const e = document.createElement(open ? "span" : "button"); e.className = open ? "sn-e" : "sn-b"; e.style.cssText = "display:block;margin:0;padding:0;border:0;height:" + (open ? 44 : 20) + "px";
  h.append(e); r.prepend(h);
};
w.fieldTop = () => { const e = trx.querySelector(".sn-e"); return e && e.getBoundingClientRect().top - trx.getBoundingClientRect().top; };
w.runsShown = () => { const box = trx.getBoundingClientRect(); return [...trx.querySelectorAll(".rn")].filter((r) => { const b = r.getBoundingClientRect(); return b.top >= box.top && b.bottom <= box.bottom; }); };
w.errors = errors;
// A fling up, as momentum draws it: the scroller moved up by a speed that decays each frame, from the member's hand
// (the keeper sees each move as theirs). Each frame's move is added to the bubble's expected place, so only what
// else moved it (a load landing, a write of the keeper's) counts as drift.
w.fling = (v0 = 70, decay = 0.965) => new Promise((done) => {
  let v = v0;
  const step = () => {
    const before = trx.scrollTop;
    trx.scrollTop = Math.max(0, before - v);
    if (w.t) w.t.shift += before - trx.scrollTop;
    v *= decay;
    if (v < 0.5 || trx.scrollTop <= 0) return done({ top: trx.scrollTop, loads: w.loads });
    requestAnimationFrame(step);
  };
  requestAnimationFrame(step);
});
w.ready = true;
</script></body></html>`;

/** The page, the keeper and the chat's sheet, served on a free port. */
async function serve() {
  const server = createServer((req, res) => {
    const path = (req.url ?? "/").split("?")[0];
    if (path === "/chatScroll.js") return res.writeHead(200, { "content-type": "text/javascript" }), res.end(KEEPER_JS);
    if (path === "/chat.css") return res.writeHead(200, { "content-type": "text/css" }), res.end(CSS);
    if (path === "/search.css") return res.writeHead(200, { "content-type": "text/css" }), res.end(SEARCH_CSS);
    res.writeHead(200, { "content-type": "text/html" });
    res.end(PAGE);
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  return { server, base: `http://127.0.0.1:${server.address().port}` };
}

/** Flung up from 1400px above the top into a load: drift beyond the fling's own moves (Chrome's CDP page or Playwright's). */
const FLING = {
  setup: "world.prepend(60); world.max = 0; world.delay = 40; world.batch = 6;",
  start: "(() => { const t = document.querySelector('.trx'); t.scrollTop = Math.min(t.scrollTop, 1400); })()",
};

describe("in Chrome: the place kept, the foot kept, older messages read by themselves", { skip: !process.env.CHROME && "CHROME is not set" }, () => {
  let server;
  let page;
  let base;
  before(async () => {
    ({ server, base } = await serve());
    page = await openChrome(`${base}/`);
    await page.until("window.world?.ready === true");
  });
  after(async () => {
    await page?.close();
    server?.close();
  });
  const fresh = async (setup) => {
    await page.run(`(world.ready = false, location.reload())`).catch(() => {});
    await page.until("window.world?.ready === true");
    await page.run(`(() => { ${setup} })()`);
    // The load the page set going as it opened (its empty column near the top) lands before the test begins: its end
    // takes the pill down and checks the top again, which would race what the test does next.
    await page.until("!world.loading");
    await page.run("world.frames(3)");
  };

  test("a transcript shorter than its screen fills itself by loads, at most six in a row with no hand on it; a wheel up reads on", async () => {
    // Loads that bring nothing: six, then it waits for the member.
    await fresh("world.empty = true; world.prepend(2);");
    await page.until("world.loads >= 6 && !world.loading", 10_000);
    await new Promise((r) => setTimeout(r, 600));
    assert.equal(await page.run("world.loads"), 6, "capped at six with no hand on the transcript");
    assert.equal(await page.run("world.keeper.bursts()"), 6);
    await page.wheel(-120);
    await page.until("world.loads >= 7", 5_000);
    // Loads that bring something: until the top is out of reach, the newest kept in view at the foot.
    await fresh("world.batch = 3; world.prepend(1);");
    await page.until("world.loads >= 1 && !world.loading && document.querySelector('.trx').scrollTop > 360 || world.loads >= 6", 15_000);
    await new Promise((r) => setTimeout(r, 400));
    const filled = await page.run("({ loads: world.loads, top: document.querySelector('.trx').scrollTop, foot: world.foot(), shown: !!document.querySelector('.cc-hud .cc-more') })");
    assert.ok(filled.loads >= 1 && filled.loads <= 6, J(filled));
    assert.ok(filled.foot < 2, `at its foot as it filled: ${J(filled)}`);
    assert.equal(filled.shown, false, "the loading line gone once nothing loads");
  });

  test("scrolled up, older runs landing above in chunks, the loading line, a day line and a run drawn again move a bubble on screen at most 1px", async () => {
    // Scrolled up near the top by the member's wheel, loads held back meanwhile (each wheel moves the screen itself).
    await fresh("world.prepend(40); world.max = 0; world.delay = 60;");
    for (let i = 0; i < 40 && (await page.run("document.querySelector('.trx').scrollTop")) > 300; i++) await page.wheel(-200);
    await page.run("world.frames(2)");
    assert.equal(await page.run("world.keeper.stuck()"), false, "scrolled up");
    // Then a load goes with no move of the screen (the hand's count back to 0, as a touch would): older runs land
    // above in chunks a task apart, the loading line in and out between them.
    const at = await page.run("world.firstShown()");
    await page.run(`world.track(${J(at)})`);
    const loads0 = await page.run("world.loads");
    await page.run("(world.max = 1e9, world.keeper.gesture())");
    await page.until(`world.loads > ${loads0} && !world.loading`, 8_000);
    await page.run("world.frames(3)");
    let d = await page.run("world.untrack()");
    assert.ok(d.frames > 0 && d.worst <= 1, `older runs landing in chunks: ${J(d)}`);
    assert.equal(d.missing, 0);
    // No more loads from here: what moves next is only what each step does.
    await page.run("world.max = world.older");

    // A day line above, a time line in and out, words changed above, in separate tasks.
    const at2 = await page.run("world.firstShown()");
    await page.run(`world.track(${J(at2)})`);
    await page.run(`(() => { const h = document.createElement('h2'); h.className = 'dy'; h.textContent = 'Mon, 3 Mar, 09:00'; document.querySelector('.cc-top').after(h); })()`);
    await page.run("world.frames(1)");
    await page.run(`(() => { const p = document.createElement('p'); p.className = 'tm'; p.id = 'gone'; p.textContent = '09:30'; document.querySelector('.cc-top').after(p); })()`);
    await page.run("world.frames(1)");
    await page.run(`document.getElementById('gone').remove()`);
    await page.run("world.frames(1)");
    await page.run(`(() => { const b = world.firstRun().querySelector('.bu'); b.firstChild.data += ' and a good deal more said, enough to wrap it onto lines of its own in the column'; })()`);
    await page.run("world.frames(3)");
    d = await page.run("world.untrack()");
    assert.ok(d.worst <= 1, `a day line, a time line in and out, words changed above: ${J(d)}`);

    // The run on screen drawn again under a new key, an older message taken into it (`grouped()`): the bubble is found
    // again by its time.
    await page.run(`(() => { const t = document.querySelector('.trx'); const top = t.getBoundingClientRect().top; const r = [...t.querySelectorAll('.rn')].find((x) => x.getBoundingClientRect().bottom > top + 40); r.scrollIntoView({ block: 'start' }); })()`);
    await page.run("world.frames(2)");
    const merge = await page.run(`(() => {
      const t = document.querySelector('.trx'); const top = t.getBoundingClientRect().top;
      const r = [...t.querySelectorAll('.rn')].find((x) => x.getBoundingClientRect().top >= top - 1);
      const b = r.querySelector('.bu'); return { key: r.dataset.key, at: b.dataset.at };
    })()`);
    await page.run(`world.track(${J(merge.at)})`);
    await page.run(`(() => {
      const r = document.querySelector('.rn[data-key="${merge.key}"]');
      const again = r.cloneNode(true); again.dataset.key = 'merged-' + r.dataset.key;
      const older = document.createElement('p'); older.className = 'bu'; older.dataset.at = String(Number(r.querySelector('.bu').dataset.at) - 1); older.textContent = 'An older message, taken into the run';
      again.prepend(older); r.replaceWith(again);
    })()`);
    await page.run("world.frames(3)");
    d = await page.run("world.untrack()");
    assert.ok(d.worst <= 1, `a run drawn again with an older message in it: ${J(d)}`);
    assert.equal(d.missing, 0);
  });

  test("at its foot a new message keeps the foot; scrolled up, a new message at the foot moves nothing", async () => {
    await fresh("world.prepend(30); world.max = 0;");
    await page.run("world.frames(2)");
    assert.ok((await page.run("world.foot()")) < 2, "it opens at its foot");
    await page.run("world.append()");
    await page.run("world.frames(2)");
    assert.ok((await page.run("world.foot()")) < 2, "kept at its foot as a message comes in");
    assert.equal(await page.run("world.keeper.stuck()"), true);

    for (let i = 0; i < 4; i++) await page.wheel(-150);
    await page.run("world.frames(2)");
    assert.equal(await page.run("world.keeper.stuck()"), false, "scrolled up");
    const at = await page.run("world.firstShown()");
    await page.run(`world.track(${J(at)})`);
    await page.run("world.append()");
    await page.run("world.frames(2)");
    await page.run("world.append()");
    await page.run("world.frames(3)");
    const d = await page.run("world.untrack()");
    assert.ok(d.worst <= 1, `new messages at the foot while scrolled up: ${J(d)}`);
    assert.ok((await page.run("world.foot()")) > 48, "still scrolled up");
  });

  test("scrolled up, the transcript resized (a rotation, a keyboard, split view) keeps the bubble on screen", async () => {
    await fresh("world.prepend(30); world.max = 0;");
    for (let i = 0; i < 6; i++) await page.wheel(-150);
    await page.run("world.frames(2)");
    const at = await page.run("world.firstShown()");
    await page.run(`world.track(${J(at)})`);
    await page.run(`document.querySelector('.s10k').style.height = '420px'`);
    await page.run("world.frames(2)");
    await page.run(`document.querySelector('.cccol').style.maxWidth = '360px'`);
    await page.run("world.frames(3)");
    const d = await page.run("world.untrack()");
    assert.ok(d.worst <= 1, `resized and rewrapped: ${J(d)}`);
    assert.deepEqual(page.said, [], "the page threw nothing");
  });

  test("the loading pill comes and goes over the transcript and moves nothing: no write, no shift (P2-1a)", async () => {
    await fresh("world.prepend(30); world.max = 0;");
    for (let i = 0; i < 6; i++) await page.wheel(-150);
    await page.run("world.frames(2)");
    const before = await page.run("({ top: document.querySelector('.trx').scrollTop, h: document.querySelector('.trx').scrollHeight })");
    const at = await page.run("world.firstShown()");
    await page.run(`world.track(${J(at)})`);
    await page.run("world.pill(true)");
    await page.run("world.frames(2)");
    const pill = await page.run("(() => { const p = document.querySelector('.cc-hud .cc-more').getBoundingClientRect(); const t = document.querySelector('.trx').getBoundingClientRect(); return { inLog: !!document.querySelector('.trx .cc-more'), top: Math.round(p.top - t.top), centred: Math.abs((p.left + p.right) / 2 - (t.left + t.right) / 2) < 2 }; })()");
    await page.run("world.pill(false)");
    await page.run("world.frames(2)");
    const d = await page.run("world.untrack()");
    const now = await page.run("({ top: document.querySelector('.trx').scrollTop, h: document.querySelector('.trx').scrollHeight })");
    assert.equal(d.worst, 0, `the bubble never moved: ${J(d)}`);
    assert.deepEqual(now, before, "no write, no height");
    assert.deepEqual(pill, { inLog: false, top: 10, centred: true }, "over the transcript's top, centred, outside its log");
  });
  test("Find's bar open: the pill comes under it, never under the bar, and moves nothing (R2-P2)", async () => {
    await fresh("world.prepend(30); world.max = 0;");
    await page.run("world.pill(true)");
    await page.run("world.frames(2)");
    assert.ok((await page.run("world.overlap()")) === null, "no bar yet");
    await page.run("world.find(true)");
    await page.run("world.frames(2)");
    const open = await page.run("(() => { const f = document.querySelector('.tf-float').getBoundingClientRect(); const p = document.querySelector('.cc-hud>p').getBoundingClientRect(); return { overlap: world.overlap(), gap: Math.round(p.top - f.bottom), z: getComputedStyle(document.querySelector('.tf-dock')).zIndex }; })()");
    assert.deepEqual(open, { overlap: 0, gap: 8, z: "41" }, "8px under the bar's foot");
    // The rule is what keeps them apart: without it the pill would sit under the bar.
    const without = await page.run("(() => { const h = document.querySelector('.cc-hud'); h.style.insetBlockStart = '10px'; const o = world.overlap(); h.style.removeProperty('inset-block-start'); return o; })()");
    assert.ok(without > 0, `without the rule they overlap: ${without}`);
    await page.run("world.find(false)");
    await page.run("world.frames(2)");
    assert.equal(await page.run("Math.round(document.querySelector('.cc-hud>p').getBoundingClientRect().top - document.querySelector('.trx').getBoundingClientRect().top)"), 10, "back at 10px once closed");
    await page.run("world.pill(false)");
  });
  test("the hud is the one live region; the pills in it say nothing alone (R2-4)", async () => {
    await fresh("world.prepend(4);");
    await page.run("world.pill(true)");
    const live = await page.run("(() => { const h = document.querySelector('.cc-hud'); return { role: h.getAttribute('role'), live: h.getAttribute('aria-live'), kids: [...h.querySelectorAll('[role],[aria-live]')].length }; })()");
    assert.deepEqual(live, { role: "status", live: "polite", kids: 0 });
    await page.run("world.pill(false)");
  });
  test("near its top is told as it changes: at the foot of a long chat no, scrolled to the top yes, a short chat yes (R2-3)", async () => {
    await fresh("world.prepend(60); world.max = 0;");
    await page.until("world.keeper.stuck() && document.querySelector('.trx').scrollTop > 360");
    assert.equal(await page.run("world.near.at(-1)"), false, "at the foot of a long chat: a failed page is not said there");
    await page.run("(() => { const t = document.querySelector('.trx'); t.scrollTop = 0; })()");
    await page.until("world.near.at(-1) === true", 5_000);
    await page.run("(() => { const t = document.querySelector('.trx'); t.scrollTop = 1000; })()");
    await page.until("world.near.at(-1) === false", 5_000);
    const told = await page.run("world.near.slice()");
    assert.ok(told.every((v, i) => i === 0 || v !== told[i - 1]), `each change told once: ${J(told)}`);
    // Back to the foot by a new chat.
    await page.run("(() => { const t = document.querySelector('.trx'); t.scrollTop = 0; })()");
    await page.until("world.near.at(-1) === true", 5_000);
    await page.run("world.keeper.reset()");
    assert.equal(await page.run("world.near.at(-1)"), false, "reset: at the foot again");
    // A chat shorter than its screen is at its top: said at once.
    await fresh("world.prepend(2); world.max = 0;");
    assert.equal(await page.run("world.near.at(-1)"), true, "short: near its top from the first");
  });

  test("Find's reveal is never taken back: let go of, the keeper neither keeps the foot nor puts the old line back (P2-4)", async () => {
    // From the foot: the reveal jumps up 400px at once (reduced motion), and the transcript changes before its scroll
    // event comes.
    await fresh("world.prepend(30); world.max = 0;");
    await page.run("world.frames(2)");
    assert.equal(await page.run("world.keeper.stuck()"), true);
    const foot = await page.run(`(() => { const t = document.querySelector('.trx'); world.keeper.release(); t.scrollTop -= 400; world.append(); return t.scrollHeight - t.scrollTop - t.clientHeight; })()`);
    await page.run("world.frames(3)");
    const after = await page.run("world.foot()");
    assert.ok(Math.abs(after - foot) <= 1 && after > 300, `stayed on the match, not pulled to the foot: ${J({ foot, after })}`);
    // Scrolled up: the reveal jumps again, a load lands above before its scroll event; the old line is not put back.
    const top = await page.run(`(() => { const t = document.querySelector('.trx'); world.keeper.release(); t.scrollTop -= 300; const at = t.scrollTop; world.prepend(1); return at; })()`);
    await page.run("world.frames(3)");
    const top2 = await page.run("document.querySelector('.trx').scrollTop");
    assert.ok(Math.abs(top2 - top) <= 1, `the reveal's place kept, not the old line: ${J({ top, top2 })}`);
  });

  test("a name being typed: older messages landing above, or joining its own run, leave its field where it is (m1, M3)", async () => {
    for (const from of ["scrolled up", "the foot"]) {
      await fresh("world.prepend(30); world.max = 0;");
      if (from === "scrolled up") for (let i = 0; i < 6; i++) await page.wheel(-150);
      await page.run("world.frames(2)");
      await page.run("(() => { const r = world.runsShown()[1]; r.id = 'named'; world.head(r, false); })()");
      await page.run("world.frames(3)");
      assert.equal(await page.run("world.keeper.stuck()"), from === "the foot");
      // As the chat has it: the foot let go of before the field is drawn.
      await page.run("(() => { world.keeper.release({ keepAnchor: true }); world.head(document.getElementById('named'), true); })()");
      await page.run("world.frames(2)");
      assert.equal(await page.run("world.keeper.stuck()"), false);
      const was = await page.run("world.fieldTop()");
      const h = await page.run("document.querySelector('.trx').scrollHeight");
      for (const k of [1, 4, 8]) {
        await page.run(`world.prepend(${k})`);
        await page.run("world.frames(2)");
      }
      assert.ok((await page.run("document.querySelector('.trx').scrollHeight")) > h + 300, "older ones landed");
      let now = await page.run("world.fieldTop()");
      assert.ok(Math.abs(now - was) <= 1, `${from}, older runs above: ${J({ was, now })}`);
      // Drawn again under another key with an older message in it, the field over all of it.
      await page.run(`(() => { const r = document.getElementById('named'); const again = r.cloneNode(true); again.dataset.key = 'merged'; const p = document.createElement('p'); p.className = 'bu'; p.dataset.at = '1'; p.textContent = 'An older message, taken into the run'; again.querySelector('.by').after(p); r.replaceWith(again); })()`);
      await page.run("world.frames(3)");
      now = await page.run("world.fieldTop()");
      assert.ok(Math.abs(now - was) <= 1, `${from}, its run drawn again: ${J({ was, now })}`);
      // Someone else's move (the field brought over a phone's keys) is theirs, before its scroll is said too (P2-1).
      const moved = await page.run("(() => { const t = document.querySelector('.trx'); t.scrollTop -= 60; document.querySelector('.s10k').style.height = '500px'; return world.fieldTop(); })()");
      await page.run("world.frames(3)");
      now = await page.run("world.fieldTop()");
      assert.ok(Math.abs(now - moved) <= 1 && Math.abs(moved - was - 60) <= 1, `${from}, brought into sight: ${J({ was, moved, now })}`);
    }
  });
  test("a name being typed near the foot: a small scroll never takes the foot up again, so a shorter screen leaves the field where it is; closed, it may", async () => {
    await fresh("world.prepend(30); world.max = 0;");
    await page.run("(() => { const r = world.runsShown()[1]; r.id = 'named'; world.keeper.release({ keepAnchor: true }); world.head(r, true); })()");
    await page.run("world.frames(2)");
    // The field brought whole into sight: a scroll of someone else's, well within FOOT_PX of the foot.
    await page.run("(() => { const t = document.querySelector('.trx'); t.scrollTop = t.scrollHeight - t.clientHeight - 20; })()");
    await page.run("world.frames(3)");
    assert.equal(await page.run("world.keeper.stuck()"), false);
    const was = await page.run("world.fieldTop()");
    for (const h of [660, 600, 540, 480]) {
      await page.run(`document.querySelector('.s10k').style.height = '${h}px'`);
      await page.run("world.frames(2)");
    }
    const now = await page.run("world.fieldTop()");
    assert.ok(Math.abs(now - was) <= 1, `the field stays: ${J({ was, now })}`);
    // Closed, back at its foot: kept there again.
    await page.run("(() => { const t = document.querySelector('.trx'); world.head(document.getElementById('named'), false); t.scrollTop = t.scrollHeight; })()");
    await page.run("world.frames(3)");
    assert.equal(await page.run("world.keeper.stuck()"), true);
  });
  test("a name left open and scrolled away from: at the foot, the chat follows what comes in; back at its field, it does not", async () => {
    await fresh("world.prepend(30); world.max = 0;");
    await page.run("(() => { const r = world.runsShown()[1]; r.id = 'named'; world.keeper.release({ keepAnchor: true }); world.head(r, true); for (let i = 0; i < 12; i++) world.append(); })()");
    await page.run("world.frames(2)");
    assert.equal(await page.run("world.keeper.stuck()"), false);
    await page.run("(() => { const t = document.querySelector('.trx'); t.scrollTop = t.scrollHeight; })()");
    await page.run("world.frames(3)");
    const away = await page.run("world.fieldTop()");
    assert.ok(away < -44, `its field is off the screen: ${away}`);
    assert.equal(await page.run("world.keeper.stuck()"), true);
    await page.run("world.append()");
    await page.run("world.frames(3)");
    const foot = await page.run("world.foot()");
    assert.ok(foot < 2, `it follows: ${foot}px off its foot`);
    await page.run("(() => { const t = document.querySelector('.trx'); t.scrollTop += world.fieldTop() - 100; })()");
    await page.run("world.frames(3)");
    assert.equal(await page.run("world.keeper.stuck()"), false);
  });
  test("a name at the very top opens where it stands: the taller field is never pushed off the top; from another field too (m1)", async () => {
    await fresh("world.prepend(30); world.max = 0;");
    for (let i = 0; i < 6; i++) await page.wheel(-150);
    await page.run("world.frames(2)");
    await page.run("(() => { const [a, b] = world.runsShown().slice(1); a.id = 'a'; b.id = 'b'; world.head(a, false); world.head(b, false); })()");
    await page.run("world.frames(2)");
    await page.run("(() => { const t = document.querySelector('.trx'); t.scrollTop += document.getElementById('a').getBoundingClientRect().top - t.getBoundingClientRect().top; })()");
    await page.run("world.frames(3)");
    const flush = await page.run("document.querySelector('#a .sn-b').getBoundingClientRect().top - document.querySelector('.trx').getBoundingClientRect().top");
    assert.ok(Math.abs(flush) <= 1, `a name at the very top: ${flush}`);
    await page.run("(world.keeper.release({ keepAnchor: true }), world.head(document.getElementById('b'), true))");
    await page.run("world.frames(3)");
    await page.run("(world.keeper.release({ keepAnchor: true }), world.head(document.getElementById('b'), false), world.head(document.getElementById('a'), true))");
    await page.run("world.frames(3)");
    const top = await page.run("world.fieldTop()");
    assert.ok(Math.abs(top - flush) <= 1, `its field stands where the name did: ${J({ flush, top })}`);
  });

  test("flung up into a load, each frame moves by the fling alone: what lands above, and the keeper's writes, move nothing", async () => {
    await fresh(FLING.setup);
    await page.run(FLING.start);
    await page.run("world.frames(3)");
    const at = await page.run("world.firstShown()");
    await page.run(`world.track(${J(at)})`);
    await page.run("world.max = 1e9");
    const f = await page.run("world.fling(70, 0.965)");
    await page.until("!world.loading", 8_000);
    await page.run("world.frames(3)");
    const d = await page.run("world.untrack()");
    assert.ok(f.loads >= 1 || (await page.run("world.loads")) >= 1, `a load went during the fling: ${J(f)}`);
    assert.ok(d.frames > 10 && d.worst <= 1, `flung into a load: ${J(d)}`);
    assert.equal(d.missing, 0);
  });

  test("a disposed keeper never loads, nor writes (M4); at the foot, a frame with nothing grown never pulls back a scroll begun in it (M8)", async () => {
    // Nothing may load until the check is made (the page's own first load, made as it opened, is let land and not
    // counted), then the keeper is disposed in the same task.
    await fresh("world.empty = true; world.max = 0;");
    await page.until("!world.loading", 5_000);
    await new Promise((r) => setTimeout(r, 100));
    await page.run("(world.loads = 0, world.max = 1e9, world.keeper.check(), world.keeper.dispose())");
    await new Promise((r) => setTimeout(r, 200));
    assert.equal(await page.run("world.loads"), 0, "the check made before dispose never loads");
    const top = await page.run("(() => { const t = document.querySelector('.trx'); world.prepend(30); return t.scrollTop; })()");
    await page.run("world.frames(2)");
    assert.equal(await page.run("document.querySelector('.trx').scrollTop"), top, "disposed: the foot not kept");

    await fresh("world.prepend(30); world.max = 0;");
    await page.run("world.frames(2)");
    // A change in the transcript that grows nothing (its observer settles at once), then, a task later and before the
    // frame's own settle, a scroll up of 20px: within FOOT_PX, so still at the foot as the frame comes.
    const up = await page.run(`new Promise((r) => { const t = document.querySelector('.trx'); world.firstRun().firstChild.firstChild.data += ''; setTimeout(() => { t.scrollTop -= 20; r(t.scrollTop); }, 0); })`);
    await page.run("world.frames(2)");
    const now = await page.run("document.querySelector('.trx').scrollTop");
    assert.ok(Math.abs(now - up) <= 1, `the scroll up kept: ${J({ up, now })}`);
    assert.deepEqual(await page.run("world.errors"), [], "no page error");
  });
});

// ------------------------------------------------------------------------------------------------ in WebKit

// Safari's engine (P2-1b), as test/webkit-qa/boat.sh installs it: PLAYWRIGHT_DIR is a folder with playwright in its
// node_modules and its WebKit installed. The cells are thread-fling.mjs's.
const PW_DIR = process.env.PLAYWRIGHT_DIR;
const WEBKIT_CELLS = [
  { id: "desktop", width: 1440, height: 900, coarse: false, dsf: 2 },
  { id: "ipad-landscape", width: 1194, height: 834, coarse: true, dsf: 2, ua: "Mozilla/5.0 (iPad; CPU OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1" },
  { id: "phone", width: 390, height: 844, coarse: true, dsf: 3, ua: "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1" },
];

describe("in WebKit: a fling into a load, chunks landing, the pill, no page error", { skip: !PW_DIR && "PLAYWRIGHT_DIR is not set" }, () => {
  let server;
  let base;
  let browser;
  before(async () => {
    ({ server, base } = await serve());
    const { webkit } = createRequire(join(resolve(PW_DIR), "package.json"))("playwright");
    browser = await webkit.launch();
  });
  after(async () => {
    await browser?.close();
    server?.close();
  });

  for (const cell of WEBKIT_CELLS) {
    test(`${cell.id} ${cell.width}x${cell.height}${cell.coarse ? " (touch)" : ""}: ≤1px across a fling into a load and chunked prepends; the pill moves nothing; no page error`, async () => {
      const ctx = await browser.newContext({ viewport: { width: cell.width, height: cell.height }, deviceScaleFactor: cell.dsf, hasTouch: cell.coarse, isMobile: cell.coarse, ...(cell.ua ? { userAgent: cell.ua } : {}) });
      const page = await ctx.newPage();
      const errs = [];
      page.on("pageerror", (e) => errs.push(String(e?.message ?? e)));
      page.on("console", (m) => m.type() === "error" && errs.push(m.text()));
      const run = (e) => page.evaluate(e);
      const until = (e, ms = 8_000) => page.waitForFunction(e, null, { timeout: ms, polling: 50 });
      const fresh = async (setup) => {
        await page.goto(`${base}/?${cell.id}-${Date.now()}`);
        await until("window.world?.ready === true", 15_000);
        await run(`(() => { ${setup} })()`);
        // As in Chrome: the load the page set going as it opened lands first.
        await until("!world.loading");
        await run("world.frames(3)");
      };
      try {
        // A fling up into a load.
        await fresh(FLING.setup);
        await run(FLING.start);
        await run("world.frames(3)");
        await run(`world.track(${J(await run("world.firstShown()"))})`);
        await run("world.max = 1e9");
        await run("world.fling(70, 0.965)");
        await until("!world.loading");
        await run("world.frames(3)");
        let d = await run("world.untrack()");
        assert.ok((await run("world.loads")) >= 1, "a load went during the fling");
        assert.ok(d.frames > 10 && d.worst <= 1 && d.missing === 0, `fling into a load: ${J(d)}`);

        // Older runs landing in chunks with no move of the screen, the pill coming and going over the transcript.
        await fresh("world.prepend(40); world.max = 0; world.delay = 60;");
        await run("(() => { const t = document.querySelector('.trx'); t.scrollTop = 200; })()");
        await run("world.frames(3)");
        const before1 = await run("document.querySelector('.trx').scrollHeight");
        await run(`world.track(${J(await run("world.firstShown()"))})`);
        // Counted from here: the load the page set going as it opened is counted already.
        const loads0 = await run("world.loads");
        await run("(world.max = 1e9, world.keeper.gesture())");
        await until(`world.loads > ${loads0} && !world.loading`);
        await run("world.frames(3)");
        d = await run("world.untrack()");
        assert.ok((await run("document.querySelector('.trx').scrollHeight")) > before1, "older runs landed");
        assert.ok(d.frames > 0 && d.worst <= 1 && d.missing === 0, `chunks landing: ${J(d)}`);
        await run("world.max = world.older");
        const top = await run("document.querySelector('.trx').scrollTop");
        await run(`world.track(${J(await run("world.firstShown()"))})`);
        await run("world.pill(true)");
        await run("world.frames(2)");
        await run("world.pill(false)");
        await run("world.frames(2)");
        d = await run("world.untrack()");
        assert.equal(d.worst, 0, `the pill moved nothing: ${J(d)}`);
        assert.equal(await run("document.querySelector('.trx').scrollTop"), top, "no write for the pill");

        // Touch: a real wheel is the desktop's; the coarse cells read on by a gesture (a touch resets the cap).
        if (!cell.coarse) {
          await fresh("world.empty = true; world.prepend(2);");
          await until("world.loads >= 6 && !world.loading");
          await page.mouse.move(cell.width / 2, cell.height / 2);
          await page.mouse.wheel(0, -120);
          await until("world.loads >= 7");
        }
        assert.deepEqual([...errs, ...(await run("world.errors"))], [], "no page error, no ResizeObserver loop");
      } finally {
        await ctx.close();
      }
    });
  }
});
