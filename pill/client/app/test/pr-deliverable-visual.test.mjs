// What the pull request card draws (NI-W2, the capsule and its canvas), its pure rules and its styles' gate: how a pull
// request stands as one tone, never ahead of the bar's own first button; the checks' order round the ring and how many
// count; a diff's shares and its map (every place inside it, none over another, areas in proportion, small files
// together, every name on one line and whole or cut before its extension, at each width a card has); people's letters and
// hues; then every radius a token, the hues in both modes, right to left, and Windows' High Contrast. No page: the
// browser test (pr-deliverable-browser.test.mjs) and the real app's pictures (pr-deliverable-shots.mjs) draw it.

import { test, describe } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { FORGEJO_MERGED, GITHUB_BALANCED, GITHUB_R1, GITHUB_R2, GITHUB_READY, GITLAB_DRAFT } from "./fixtures/pr-deliverable-lab/snapshots.mjs";

const J = JSON.stringify;
const DIR = resolve(dirname(fileURLToPath(import.meta.url)), "../src/deliverables/pullRequest");
const source = (rel) => readFileSync(resolve(DIR, rel), "utf8");
const V = await load("deliverables/pullRequest/prVisual");
const T = await load("deliverables/pullRequest/prTypes");
/** The card's sheet without its comments, and that without what it says for High Contrast alone. */
const CSS = source("pr-card.css").replace(/\/\*[\s\S]*?\*\//g, "");
const FORCED = /^( *)@media \(forced-colors:active\)\{[\s\S]*?\n\1\}/gm;
const PLAIN = CSS.replace(FORCED, "");

describe("how it stands", () => {
  test("one tone each: done, not asking yet, held, waiting, ready, open", () => {
    assert.equal(V.prTone(FORGEJO_MERGED), "merged");
    assert.equal(V.prTone({ ...GITHUB_R2, state: "closed" }), "closed");
    assert.equal(V.prTone(GITLAB_DRAFT), "draft");
    assert.equal(V.prTone(GITHUB_R2), "blocked");
    assert.equal(V.prTone({ ...GITHUB_R2, mergeable: false, mergeable_label: null }), "blocked");
    assert.equal(V.prTone({ ...GITHUB_READY, mergeable_label: "Behind" }), "waiting");
    assert.equal(V.prTone(GITHUB_R1), "waiting", "clean at the forge with checks still out: a seal never runs ahead of a check");
    assert.equal(V.prTone(GITHUB_READY), "ready");
    assert.equal(V.prTone({ ...GITHUB_READY, checks: GITHUB_R2.checks }), "blocked", "nothing in its way at the forge, but a check failed: held, never Ready");
    assert.equal(V.prTone({ ...GITHUB_READY, mergeable: null, mergeable_label: null, checks: GITHUB_R2.checks }), "blocked", "a check failed before the forge has said");
    assert.equal(V.prTone({ ...GITHUB_READY, mergeable: false, mergeable_label: "Clean" }), "open", "a forge that says it does not merge, whatever its label: never Ready");
    assert.equal(V.prTone({ ...GITHUB_READY, mergeable: null, mergeable_label: null }), "open", "the forge has not said");
    assert.equal(V.prTone({ ...GITHUB_READY, checks: [{ name: "a", state: "cancelled" }] }), "open", "a check that was cancelled never passed");
  });

  test("the seal and the bar never disagree: Ready where Merge leads, and nowhere else", () => {
    const checks = [[], ["passed"], ["passed", "skipped"], ["passed", "running"], ["queued"], ["passed", "cancelled"], ["failed", "running"]].map((l) => l.map((state) => ({ name: state, state, url: null, summary: null })));
    for (const state of ["open", "draft", "merged", "closed"])
      for (const [mergeable, mergeable_label] of [[true, "Clean"], [false, "Clean"], [true, null], [null, null], [false, null], [false, "Blocked"], [false, "Conflicts"], [true, "Behind"]])
        for (const c of checks) {
          const s = { ...GITHUB_READY, state, mergeable, mergeable_label, checks: c };
          assert.equal(V.prTone(s) === "ready", T.prControls(s, null, false)[0] === "merge", J({ state, mergeable_label, checks: c.map((x) => x.state) }));
        }
  });

  test("a word at the gate only where the state's own does not say it", () => {
    assert.equal(V.gateWord(GITHUB_R2), "Blocked");
    assert.equal(V.gateWord({ ...GITHUB_R2, mergeable_label: "Conflicts" }), "Conflicts");
    assert.equal(V.gateWord(GITHUB_READY), "Ready");
    assert.equal(V.gateWord(GITHUB_R1), "Checks running");
    assert.equal(V.gateWord({ ...GITHUB_READY, checks: [{ state: "passed" }, { state: "queued" }] }), "Checks queued", "none runs yet");
    assert.equal(V.gateWord({ ...GITHUB_READY, mergeable_label: "Behind" }), "Behind");
    assert.equal(V.gateWord({ ...GITHUB_READY, checks: GITHUB_R2.checks }), "Checks failed");
    assert.equal(V.gateWord({ ...GITHUB_READY, mergeable_label: "Behind", checks: GITHUB_R2.checks }), "Behind", "the forge's own word first");
    for (const s of [FORGEJO_MERGED, GITLAB_DRAFT, { ...GITHUB_R2, state: "closed" }]) assert.equal(V.gateWord(s), "");
  });

  test("Compare's Merge says each side as its gate does; where the gates say the same, what the forge said", () => {
    const words = (b, a) => V.mergeWords(b, a, T.prDeltas(b, a).find((d) => d.key === "mergeable"));
    assert.deepEqual(words(GITHUB_R1, GITHUB_R2), { before: "Checks running", after: "Blocked" });
    assert.deepEqual(words(GITHUB_R2, { ...GITHUB_R2, state: "merged" }), { before: "Blocked", after: "\u2014" });
    assert.deepEqual(words({ ...GITHUB_READY, mergeable_label: null }, GITHUB_READY), { before: "Mergeable", after: "Clean" }, "both Ready");
    const failed = { ...GITHUB_READY, checks: GITHUB_R2.checks };
    assert.deepEqual(words({ ...failed, mergeable: null, mergeable_label: null }, failed), { before: "\u2014", after: "Clean" }, "both Checks failed");
  });

  test("checks fill a track from what passed; a skipped one is never still to pass", () => {
    assert.deepEqual(V.checkTrack(GITHUB_R2.checks).map((c) => c.state), ["passed", "passed", "passed", "passed", "failed", "running"]);
    assert.deepEqual(V.checkScore(GITHUB_R2.checks), { passed: 4, of: 6 });
    assert.deepEqual(V.checkScore(GITLAB_DRAFT.checks), { passed: 3, of: 5 });
    assert.deepEqual(V.checkTallies(GITHUB_R2.checks).map((t) => t.words), ["1 failed", "1 running"]);
    assert.deepEqual(V.checkTallies(GITLAB_DRAFT.checks).map((t) => t.words), ["1 running", "1 queued", "1 skipped"], "the ring's figure says what passed");
    assert.deepEqual(V.heldBy(GITHUB_R2.reviews), [], "no one asked for changes: no count");
    assert.deepEqual(V.heldBy([{ verdict: "changes_requested" }, { verdict: "approved" }]).map((t) => t.words), ["1 changes requested"]);
    assert.deepEqual(V.orderedChecks(GITHUB_R2.checks).map((c) => c.state), ["failed", "running", "passed", "passed", "passed", "passed"], "a list starts with what needs looking at");
  });

  test("the capsule, whole to a reader", () => {
    assert.equal(V.capsuleWords(GITHUB_R2), "feat/settlement-stream into main, by dana-okafor, at c41d07e, Blocked");
    assert.equal(V.capsuleWords(FORGEJO_MERGED), "fix/thumb-evict into main, from a fork, by ines, at a7b8c9d");
  });
});

describe("the diff, drawn", () => {
  test("its shares add up, and a side with any line is always seen", () => {
    assert.deepEqual(V.diffShares(0, 0), { add: 0, del: 0 });
    assert.deepEqual(V.diffShares(5, 0), { add: 1, del: 0 });
    assert.deepEqual(V.diffShares(0, 5), { add: 0, del: 1 });
    assert.equal(V.diffShares(100_000, 1).del, 0.03);
    const s = V.diffShares(344, 52);
    assert.ok(Math.abs(s.add + s.del - 1) < 1e-9 && Math.abs(s.del - 52 / 396) < 1e-9);
  });

  /** Every width a card's map has had: a 320px phone, the ones above it, the Side Panel, a tablet's thread, a desktop's, Expanded's. */
  const SIZES = [[232, 120], [262, 120], [302, 120], [326, 120], [382, 120], [417, 120], [360, 228], [470, 168], [700, 168]];
  const many = Array.from({ length: 100 }, (_, i) => ({ path: `src/f${i}.ts`, status: "modified", additions: (i * 37) % 211, deletions: (i * 13) % 47 }));
  const one = [{ path: "a.ts", status: "added", additions: 3, deletions: 0 }];
  const long = [
    { path: "src/components/TransactionReconciliationSettlementPanel.stories.tsx", status: "added", additions: 90, deletions: 4 },
    { path: "src/components/TransactionReconciliationSettlementPanel.test.tsx", status: "added", additions: 80, deletions: 0 },
    { path: "docs/an_extremely_long_name_without_any_extension_at_all_in_it", status: "added", additions: 70, deletions: 0 },
  ];
  const lock = [{ path: "package-lock.json", status: "modified", additions: 18_000, deletions: 9_000 }, { path: "src/a.ts", status: "modified", additions: 2, deletions: 1 }];
  /** Edits that take out as much as they add, mostly take out, or only do. */
  const evens = [0.5, 0.45, 0.35, 0.6, 0.75].map((add, i) => ({ path: `src/ledger/rewrite_${i}.ts`, status: "modified", additions: Math.round((120 - i * 18) * add), deletions: Math.round((120 - i * 18) * (1 - add)) }));
  const cleanup = [92, 60, 31, 24].map((n, i) => ({ path: `src/old/module_${i}.ts`, status: "modified", additions: i * 4, deletions: n }));
  const DIFFS = [[GITHUB_BALANCED.files, 0], [evens, 0], [cleanup, 0], [GITHUB_R1.files, 0], [GITHUB_R2.files, 0], [GITHUB_READY.files, 0], [GITLAB_DRAFT.files, 0], [FORGEJO_MERGED.files, 0], [many, 0], [many, 240], [one, 0], [one, 9], [long, 0], [lock, 0]];
  const saidBy = (c, w, h) => V.placeWords(c.file, V.placeRoom(c, w, h).w, V.placeRoom(c, w, h).h);

  test("its map: inside its box, none over another, whole, the heaviest first, small ones together", () => {
    for (const [files, unlisted] of DIFFS)
      for (const [w, h] of SIZES) {
        const cells = V.diffMap(files, w, h, unlisted);
        const area = cells.reduce((n, c) => n + c.w * c.h, 0);
        assert.ok(Math.abs(area - w * h) < 1, `whole: ${area} of ${w * h}`);
        for (const c of cells) assert.ok(c.x > -0.01 && c.y > -0.01 && c.x + c.w < w + 0.01 && c.y + c.h < h + 0.01, "inside");
        for (const [i, a] of cells.entries()) for (const b of cells.slice(i + 1)) assert.ok(a.x + a.w < b.x + 0.01 || b.x + b.w < a.x + 0.01 || a.y + a.h < b.y + 0.01 || b.y + b.h < a.y + 0.01, "none over another");
        const named = cells.filter((c) => c.file);
        const weights = named.map((c) => V.fileWeight(c.file));
        assert.deepEqual(weights, [...weights].sort((a, b) => b - a), "the heaviest first");
        assert.equal(named.length + (cells.find((c) => !c.file)?.more ?? 0), files.length + unlisted, "every file is on it, by name or in the count");
        const per = named.map((c) => (c.w * c.h) / V.fileWeight(c.file));
        assert.ok(Math.max(...per) / Math.min(...per) < 1.001, "areas in proportion");
      }
    assert.deepEqual(V.diffMap([{ path: "x", status: "renamed", additions: 0, deletions: 0 }], 300, 120), [], "no line moved: no map");
    assert.deepEqual(V.diffMap(GITHUB_R2.files, 0, 120), [], "not on the page yet");
  });

  test("a place's name: whole on one line at every width a card has; one too long is cut before its extension, or not drawn", () => {
    for (const files of [GITHUB_R1.files, GITHUB_R2.files, GITLAB_DRAFT.files, FORGEJO_MERGED.files])
      for (const [w, h] of SIZES.filter(([w]) => w !== 360)) {
        const named = V.diffMap(files, w, h).filter((c) => c.file);
        assert.ok(named.length >= Math.min(files.length, files === FORGEJO_MERGED.files ? 2 : 3), `${files[0].path} ${w}x${h}: ${named.length} named`);
        for (const c of named) assert.equal(saidBy(c, w, h).name, "whole", `${c.file.path} at ${w}x${h}`);
      }
    for (const [files, unlisted] of DIFFS)
      for (const [w, h] of SIZES)
        for (const c of V.diffMap(files, w, h, unlisted).filter((x) => x.file)) {
          const { name, lines } = saidBy(c, w, h);
          const room = V.placeRoom(c, w, h);
          const [stem, ext] = V.nameParts(c.file.path);
          if (name === "whole") assert.ok((stem.length + ext.length) * 7.2 + 16 <= room.w, `${c.file.path} runs past ${room.w}`);
          if (name === "cut") assert.ok((ext.length + 6) * 7.2 + 16 <= room.w, `${c.file.path}: its extension and enough of its stem fit`);
          if (name !== "none") assert.ok(room.h >= 22, "a line's height");
          if (lines) assert.ok(room.h >= 46, "two lines' height");
        }
    assert.ok(long.length && V.diffMap(long, 302, 120).some((c) => c.file && saidBy(c, 302, 120).name === "cut"), "a very long name is cut rather than left out");
  });

  test("the edge between added and removed never runs through a place's words", () => {
    let foot = 0;
    let beside = 0;
    for (const [files, unlisted] of DIFFS)
      for (const [w, h] of SIZES)
        for (const c of V.diffMap(files, w, h, unlisted).filter((x) => x.file)) {
          const says = saidBy(c, w, h);
          if (says.name === "none") continue;
          foot += says.foot;
          beside += says.beside;
          assert.equal(says.beside || !says.low, true, "too low for two lines: side by side");
          if (says.beside) continue;
          const { h: tall } = V.placeRoom(c, w, h);
          const edge = tall * V.diffShares(c.file.additions, c.file.deletions).add;
          const words = says.lines ? 32 : 16;
          const top = says.foot ? tall - 7 - words : 7;
          assert.ok(edge <= 0 || edge >= tall || edge <= top || edge >= top + words, `${c.file.path} at ${w}x${h}: the edge at ${Math.round(edge)} of ${Math.round(tall)} through words at ${Math.round(top)}`);
        }
    assert.ok(foot > 5 && beside > 5, `both ways are drawn: ${foot}, ${beside}`);
  });

  test("a name in two, its extension apart", () => {
    assert.deepEqual(V.nameParts("a/b/settlement_stream.rs"), ["settlement_stream", ".rs"]);
    assert.deepEqual(V.nameParts("src/retry.test.ts"), ["retry.test", ".ts"]);
    assert.deepEqual(V.nameParts(".gitlab-ci.yml"), [".gitlab-ci", ".yml"]);
    assert.deepEqual(V.nameParts(".gitignore"), [".gitignore", ""]);
    assert.deepEqual(V.nameParts("Makefile"), ["Makefile", ""]);
    assert.deepEqual(V.nameParts("docs/v2.final-notes-of-the-meeting"), ["v2.final-notes-of-the-meeting", ""], "a dot far from the end is no extension");
    const f = (path) => ({ path, status: "modified", additions: 79, deletions: 24 });
    assert.deepEqual(V.placeWords(f("reconciler.rs"), 130, 60), { name: "whole", lines: true, low: false, foot: false, beside: false });
    assert.deepEqual(V.placeWords(f("reconciler.rs"), 98, 60), { name: "cut", lines: true, low: false, foot: false, beside: false });
    assert.deepEqual(V.placeWords(f("reconciler.rs"), 60, 60), { name: "none", lines: false, low: false, foot: false, beside: false });
    assert.deepEqual(V.placeWords(f("mod.rs"), 65, 60), { name: "whole", lines: false, low: false, foot: false, beside: false }, "its lines only where both fit");
    assert.deepEqual(V.placeWords(f("reconciler.rs"), 130, 30), { name: "whole", lines: false, low: true, foot: false, beside: true });
    assert.deepEqual(V.placeWords(f("reconciler.rs"), 130, 12), { name: "none", lines: false, low: true, foot: false, beside: true });
    const even = (additions, deletions) => ({ path: "src/queue.ts", status: "modified", additions, deletions });
    assert.deepEqual(V.placeWords(even(50, 50), 130, 100), { name: "whole", lines: true, low: false, foot: false, beside: false }, "the edge under both lines");
    assert.deepEqual(V.placeWords(even(30, 70), 130, 100), { name: "whole", lines: true, low: false, foot: true, beside: false }, "on what it removes, the larger part");
    assert.deepEqual(V.placeWords(even(50, 50), 130, 64), { name: "whole", lines: false, low: false, foot: false, beside: false }, "neither part holds both lines: the name alone");
    assert.deepEqual(V.placeWords(even(50, 50), 130, 46), { name: "whole", lines: false, low: false, foot: false, beside: true }, "neither holds the name");
    assert.deepEqual(V.placeWords(even(0, 9), 130, 60), { name: "whole", lines: true, low: false, foot: false, beside: false }, "one part alone has no edge");
  });

  test("a place holds one line, its extension kept; its whole path on the place and in the list", () => {
    const at = (sel) => CSS.slice(CSS.indexOf(`\n${sel}{`) + 1).split("}")[0];
    assert.match(at(".fpr-place-n"), /white-space:nowrap/);
    assert.match(at(".fpr-stem"), /overflow:hidden;text-overflow:ellipsis/);
    assert.match(at(".fpr-ext"), /flex:none/);
    assert.doesNotMatch(CSS, /line-clamp/);
    const t = source("PullRequestCard.tsx");
    assert.match(t, /class="fpr-place" data-name=\{words\(\)\.name\}[^>]*role="img" aria-label=\{says\(\)\} title=\{says\(\)\}/);
    assert.match(t, /props\.c\.file \? \[props\.c\.file\.path,/);
    assert.match(t, /<li class="fpr-file" title=\{`\$\{fileStatusLabel\(props\.f\.status\)\}: \$\{props\.f\.path\}`\}/);
  });
});

describe("people", () => {
  test("two letters, and no two side by side alike while hues last", () => {
    for (const [name, two] of [["dana-okafor", "DO"], ["lee.ambrose", "LA"], ["ines", "IN"], ["renovate[bot]", "RE"], ["x", "X"], ["", "?"]]) assert.equal(V.initials(name), two, name);
    for (const s of [GITHUB_R1, GITHUB_R2, FORGEJO_MERGED]) {
      const hues = V.peopleHues(V.peopleOn(s));
      assert.equal(new Set(hues.values()).size, hues.size);
      for (const h of hues.values()) assert.ok(![0, 2, 3, 4, 7].includes(h), "never a state's own red, green or blue");
    }
    assert.equal(V.peopleHues(Array.from({ length: 30 }, (_, i) => `p${i}`)).size, 30);
  });
});

describe("the drawing's gate", () => {
  const FILES = ["pr-card.css", "prParts.tsx", "PullRequestCard.tsx", "PrCompare.tsx", "prVisual.ts", "PullRequestAdapter.tsx", "index.ts"];

  test("one card: nothing left of the looks it was picked from", () => {
    for (const f of FILES) assert.doesNotMatch(source(f), /pr_style|prStyle|\bpr[v]-|\bpv[ab]-|Instrument|Bento|PullRequestDeltaLedger/, f);
    assert.throws(() => source("visual/index.tsx"));
  });

  test("a pointer's hover is drawn only where one hovers", () => {
    assert.ok(!/:hover/.test(PLAIN.replace(/@media \(hover:hover\)\{(?:[^{}]*\{[^{}]*\})*\s*\}/g, "")));
    assert.match(CSS, /@media \(hover:hover\)\{\s*@media \(forced-colors:active\)\{[^{}]*:hover/, "High Contrast's too");
  });

  test("every radius a token; no property of its own is one the app's boards already say", () => {
    for (const m of PLAIN.matchAll(/radius\s*:\s*([^;}]+)/g)) assert.match(m[1].trim(), /^(var\(--u-r-(pill|panel|window|hover)\)|var\(--(in|end)\)|inherit|0)$/, m[0]);
    for (const m of CSS.matchAll(/var\((--[a-z-]+),/g)) assert.match(m[1], /^--(fpr|u)-/, m[1]);
    assert.match(CSS, /@media \(prefers-reduced-motion:reduce\)\{\s*\.fpr-live,\.fpr-arc\[data-state=running\]\{animation:none\}/);
  });

  test("a figure's font never takes its even digits with it: the shorthand resets them", () => {
    let seen = 0;
    for (const [, sel, body] of PLAIN.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
      if (!/(?:^|[;{])\s*font:/.test(body)) continue;
      // `.fpr .num` weighs two classes: only a rule that weighs as much, or more, resets it.
      for (const one of sel.trim().split(/,(?![^(]*\))/).filter((x) => /\.fpr-(?:ring-n|diff|score|ref|n|place-d|size)(?![\w-])/.test(x.split(/[\s>]+/).at(-1)))) {
        if ((one.match(/\.[\w-]+|\[[^\]]+\]/g) ?? []).length < 2) continue;
        seen++;
        assert.match(body, /font-variant-numeric:tabular-nums/, one.trim());
      }
    }
    assert.ok(seen >= 2, `${seen} such rules`);
  });

  test("a hue in both modes, said once a mode; no orange; a state is never said by hue alone", () => {
    for (const v of ["--fpr-go", "--fpr-stop", "--fpr-run", "--fpr-done"]) assert.equal([...CSS.matchAll(new RegExp(`${v}:#`, "g"))].length, 3, `${v}: Dark, Light, and a Dark frame in Light`);
    for (const m of CSS.matchAll(/#([0-9a-f]{6})\b/g)) {
      const [r, g, b] = [0, 2, 4].map((i) => parseInt(m[1].slice(i, i + 2), 16) / 255);
      const [hi, lo] = [Math.max(r, g, b), Math.min(r, g, b)];
      const h = hi === lo ? 0 : hi === r ? (60 * ((g - b) / (hi - lo)) + 360) % 360 : 999;
      assert.ok(!(hi - lo > 0.2 && h >= 12 && h <= 50), `orange: #${m[1]}`);
    }
    const parts = source("prParts.tsx");
    for (const k of ["passed", "failed", "running", "queued", "cancelled", "skipped"]) assert.match(parts, new RegExp(`CHECK_MARK[^;]*${k}: "`), `${k} has a mark`);
  });

  test("right to left: what Git and a forge write keeps its own way, a direction drawn is turned", () => {
    const t = source("PullRequestCard.tsx") + source("prParts.tsx") + source("PrCompare.tsx");
    for (const c of ["fpr-repo", "fpr-ref num", "fpr-br", "fpr-sha", "fpr-place-n", "fpr-place-d num", "fpr-fp", "fpr-n num", "fpr-diff num", "fpr-commit", "fpr-size fpr-grew num"]) {
      const tags = [...t.matchAll(new RegExp(`<span class="${c}"[^>]*>`, "g"))];
      assert.ok(tags.length, c);
      for (const m of tags) assert.match(m[0], /dir="ltr"/, m[0]);
    }
    assert.match(t, /<p class="fpr-title">\s*<bdi>/);
    assert.match(CSS, /\.fpr-more>\.u-ic:is\(\[dir=rtl\] \*\)\{transform:rotate\(180deg\)\}/);
    assert.match(CSS, /\.fpr-delta :is\(\.fpr-then,\.fpr-revs\)>\.u-ic:is\(\[dir=rtl\] \*\)\{transform:scaleX\(-1\)\}/);
    assert.match(CSS, /\.fpr-file:is\(\[dir=rtl\] \*\)\{--fpr-way:270deg\}/, "a file's bar starts on its line's start");
    assert.match(source("PullRequestCard.tsx"), /"inset-inline-start": `\$\{props\.c\.x\}px`/);
  });

  test("Windows' High Contrast: the system's colours alone, an edge on everything a tone step held apart", () => {
    const blocks = (CSS.match(FORCED) ?? []).join("\n");
    assert.match(blocks, /forced-color-adjust:none/);
    assert.doesNotMatch(blocks, /#[0-9a-f]{3,8}\b|rgba?\(|color-mix|outline/i);
    for (const c of ["fpr-half", "fpr-seam", "fpr-place", "fpr-chip", "fpr-tile", "fpr-emblem", "fpr-face::before", "fpr-badge", "fpr-commit", "fpr-file-b"]) assert.match(blocks, new RegExp(`\\.${c}\\b[^{}]*\\{[^}]*box-shadow:var\\(--fpr-line\\)`), c);
    assert.match(blocks, /\.fpr-split,\.fpr-seg\)\{background:ButtonFace;box-shadow:inset 0 0 0 1px ButtonBorder\}/);
    assert.match(blocks, /:focus-visible[^{}]*\{[^}]*background:Highlight;color:HighlightText\}/, "the focus is seen without an outline");
    assert.match(blocks, /--fpr-stop:Highlight/);
  });
});
