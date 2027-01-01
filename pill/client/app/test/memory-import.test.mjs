// Memory's import (spec A.2, contract "Memory import"): the open session
// format checked in the browser exactly as the hub's strict reader checks it
// (crates/hub/src/memory_import.rs), and the Memory tab against a real hub:
// a harness folder found on a machine imported with a tap, session files
// picked through the file input, counted and refused line by line before
// anything is sent, the right one uploaded and kept on the hub, the agent
// prompt copied, and the tab at phone width with nothing overflowing.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const F = await load("settings/sessionFormat");

const GOOD = '{"pill_session": 1, "id": "fix-1", "started_at": "2026-03-04T09:12:00Z", "tool": "an editor"}\n{"from": "person", "text": "Why is the proxy\'s address logged?\\nIt should not be.", "at": "2026-03-04T09:12:00Z"}\n{"from": "agent", "action": "Ran the tests", "tool": "shell", "failed": true, "kept": 3}\n{"note": "Compacted"}\n';

test("a file in the open format is read whole", () => {
  const c = F.checkSession("fix-1.session.jsonl", GOOD);
  assert.equal(c.ok, true, c.problems.join("; "));
  assert.equal(c.id, "fix-1");
  assert.equal(c.entries, 3);
  assert.deepEqual(c.problems, []);
  const crlf = F.checkSession("fix-1.session.jsonl", GOOD.replaceAll("\n", "\r\n"));
  assert.equal(crlf.ok, true, crlf.problems.join("; "));
});

test("anything wrong refuses the file and says which line, in the hub's words", () => {
  const cases = [
    ["x.jsonl", GOOD, "ends in `.session.jsonl`"],
    ["x.session.jsonl", "", "empty"],
    ["x.session.jsonl", '{"id": "a"}\n{"from": "person", "text": "hi"}', "line 1: the first line is the session"],
    ["x.session.jsonl", '{"pill_session": 2, "id": "a"}\n{"from": "person", "text": "hi"}', "line 1: `pill_session` is 1"],
    ["x.session.jsonl", '{"pill_session": 1.0, "id": "a"}\n{"from": "person", "text": "hi"}', "line 1: `pill_session` is 1"],
    ["x.session.jsonl", '{"pill_session": 1}\n{"from": "person", "text": "hi"}', "line 1: the session needs an `id`"],
    ["x.session.jsonl", '{"pill_session": 1, "id": "  "}\n{"from": "person", "text": "hi"}', "line 1: `id` cannot be empty"],
    ["x.session.jsonl", `{"pill_session": 1, "id": "${"a".repeat(201)}"}\n{"from": "person", "text": "hi"}`, "line 1: `id` is at most 200"],
    ["x.session.jsonl", '{"pill_session": 1, "id": "a", "title": 3}\n{"from": "person", "text": "hi"}', "line 1: `title` is a string"],
    ["x.session.jsonl", '{"pill_session": 1, "id": "a", "started_at": "yesterday"}\n{"from": "person", "text": "hi"}', "line 1: `started_at`: `yesterday` is not a time"],
    ["x.session.jsonl", '{"pill_session": 1, "id": "a"}', "no entries"],
    ["x.session.jsonl", '{"pill_session": 1, "id": "a"}\n\n{"from": "person", "text": "hi"}', "line 2: a blank line"],
    ["x.session.jsonl", '{"pill_session": 1, "id": "a"}\n{"from": "robot", "text": "hi"}', "line 2: `from` is `person`"],
    ["x.session.jsonl", '{"pill_session": 1, "id": "a"}\n{"from": "agent"}', "line 2: an entry says something"],
    ["x.session.jsonl", '{"pill_session": 1, "id": "a"}\n{"from": "other", "text": "hi"}', "line 2: an entry from `other` says who"],
    ["x.session.jsonl", '{"pill_session": 1, "id": "a"}\n{"text": "hi"}', "line 2: an entry needs `from`"],
    ["x.session.jsonl", '{"pill_session": 1, "id": "a"}\n{"from": "agent", "text": "hi", "at": "2026-03-04T09:12:00"}', "line 2: `at`: `2026-03-04T09:12:00` is not a time"],
    ["x.session.jsonl", '{"pill_session": 1, "id": "a"}\n{"from": "agent", "text": "hi", "at": "2026-02-30T09:12:00Z"}', "line 2: `at`:"],
    ["x.session.jsonl", '{"pill_session": 1, "id": "a"}\n{"from": "agent", "text": "hi", "failed": "yes"}', "line 2: `failed` is true or false"],
    ["x.session.jsonl", '{"pill_session": 1, "id": "a"}\n{"from": "agent", "text": "hi", "files": ["/etc/passwd"]}', "line 2: `files` are paths under the session's file"],
    ["x.session.jsonl", '{"pill_session": 1, "id": "a"}\n{"from": "agent", "text": "hi", "files": ["a/../../b"]}', "line 2: `files` are paths under"],
    ["x.session.jsonl", '{"pill_session": 1, "id": "a"}\n[1, 2]', "line 2: not a JSON object"],
    ["x.session.jsonl", '{"pill_session": 1, "id": "a"}\n{"from": ', "line 2: not JSON"],
  ];
  for (const [name, text, want] of cases) {
    const c = F.checkSession(name, text);
    assert.equal(c.ok, false, `${want}: taken`);
    assert.ok(c.problems.some((p) => p.includes(want)), `${want}: ${JSON.stringify(c.problems)}`);
  }
  // The edges the hub takes too.
  for (const text of [
    '{"pill_session": 1, "id": "a"}\n{"from": "agent", "text": "hi", "at": "2026-03-04t09:12:00.123+04:00"}',
    '{"pill_session": 1, "id": "a", "title": null}\n{"from": null, "text": "hi"}',
    '{"pill_session": 1, "id": "a"}\n{"note": "Compacted"}',
    '{"pill_session": 1, "id": "a"}\n{"from": "other", "name": "Reviewer", "thinking": "hm", "files": ["src/a.ts"]}',
    '{"pill_session": 1, "id": "a"}\n{"from": "agent", "text": "hi", "at": "2024-02-29T23:59:60Z"}',
  ]) {
    const c = F.checkSession("a.session.jsonl", text);
    assert.equal(c.ok, true, `${text}: ${JSON.stringify(c.problems)}`);
  }
});

test("problems stop at twenty told, then how many more; size bounds", () => {
  const lines = ['{"pill_session": 1, "id": "a"}', ...Array.from({ length: 30 }, () => '{"from": "robot", "text": "hi"}')];
  const c = F.checkSession("a.session.jsonl", lines.join("\n"));
  assert.equal(c.problems.length, 21);
  assert.equal(c.problems.at(-1), "and 10 more");
  const big = F.checkSession("a.session.jsonl", " ".repeat(F.FILE_BYTES_MOST + 1));
  assert.deepEqual(big.problems, ["a file is at most 8 MiB"]);
  const longLine = `{"pill_session": 1, "id": "a"}\n{"from": "agent", "text": "${"é".repeat(600_000)}"}`;
  assert.ok(F.checkSession("a.session.jsonl", longLine).problems.includes("line 2: a line is at most 1 MiB"));
});

test("a session id twice is refused the second time; batches stay under the hub's bounds", () => {
  const [a, b, c] = F.checkAll([
    { name: "one.session.jsonl", text: GOOD },
    { name: "two.session.jsonl", text: GOOD },
    { name: "bad.session.jsonl", text: "{}" },
  ]);
  assert.equal(a.ok, true);
  assert.equal(b.ok, false);
  assert.match(b.problems[0], /the session `fix-1` is in `one\.session\.jsonl` too/);
  assert.equal(c.ok, false);
  // One at a time, as a folder is read: the same answers, and a size bound of the hub's own.
  const check = F.sessionChecker(64);
  assert.equal(check("one.session.jsonl", '{"pill_session": 1, "id": "x"}\n{"from": "agent", "text": "hi"}\n').ok, true);
  assert.match(check("two.session.jsonl", '{"pill_session": 1, "id": "x"}\n{"from": "agent", "text": "hi"}\n').problems[0], /the session `x` is in `one\.session\.jsonl` too/);
  assert.deepEqual(check("big.session.jsonl", " ".repeat(65)).problems, ["a file is at most 64 bytes"]);
  // Too big from its size alone, never read in.
  assert.deepEqual(F.tooBig("huge.session.jsonl"), { name: "huge.session.jsonl", ok: false, entries: 0, problems: ["a file is at most 8 MiB"] });
  assert.deepEqual(F.tooBig("huge.txt", 16 << 20).problems, ["a session file's name ends in `.session.jsonl`", "a file is at most 16 MiB"]);
  const files = Array.from({ length: 250 }, (_, i) => ({ name: `${i}`, bytes: i < 3 ? 5 << 20 : 10 }));
  const out = F.batches(files);
  for (const g of out) {
    assert.ok(g.length <= F.FILES_MOST);
    assert.ok(g.reduce((s, f) => s + f.bytes, 0) <= F.BATCH_BYTES_MOST);
  }
  assert.equal(out.flat().length, 250);
  assert.deepEqual(out.slice(0, 2).map((g) => g.length), [2, 100]);
  const picked = F.sessionFilesOf([{ name: "a.session.jsonl" }, { name: "notes.md" }, { name: "._a.session.jsonl" }, { name: "b.jsonl" }]);
  assert.deepEqual(picked.sessions.map((f) => f.name), ["a.session.jsonl"]);
  assert.equal(picked.skipped, 3);
  assert.deepEqual(F.codeRuns("line 2: `from` is `person`"), [
    { code: false, text: "line 2: " },
    { code: true, text: "from" },
    { code: false, text: " is " },
    { code: true, text: "person" },
  ]);
});

test("the agent prompt carries the schema and the example, the hub's when it says them", () => {
  const own = F.agentPrompt(null);
  assert.match(own, /\.session\.jsonl/);
  assert.match(own, /"pill_session": 1/);
  assert.ok(own.includes(JSON.stringify(F.FALLBACK_SCHEMA, null, 2)));
  assert.ok(own.includes(F.FALLBACK_EXAMPLE.trimEnd()));
  // The fallback example is right by the format's own rules.
  assert.equal(F.checkSession("2026-03-04-gateway-fix.session.jsonl", F.FALLBACK_EXAMPLE).ok, true);
  const hubs = F.agentPrompt({ suffix: ".session.jsonl", version: 1, schema: { title: "the hub's" }, example: '{"pill_session": 1, "id": "x"}\n{"note": "n"}' });
  assert.match(hubs, /"title": "the hub's"/);
  assert.match(hubs, /\{"note": "n"\}/);
  assert.doesNotMatch(own + hubs, /·/);
});

// ---------------------------------------------------------------- in the app

const HUB = resolve(here, "../../../target/release/pill-hub");
const J = JSON.stringify;
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const step = (what) => console.log(`step: ${what}`);
/** Opens a Settings address (`#/settings/<area>/<path>`, UNIFIED_SPEC 7.12) and waits for its page's name. */
async function openSettings(app, area, ...path) {
  await app.run(`__pill.go({ project: null, screen: { kind: "settings-page", area: ${J(area)}${path.length ? `, path: ${J(path)}` : ""} } })`);
  await app.until(`!!document.querySelector('.us-page #us-t')?.textContent`, 15_000);
}
const btn = (within, words) => `[...document.querySelectorAll(${J(`${within} button`)})].find((b) => b.textContent.trim() === ${J(words)})`;

test("Memory: a found harness folder imported with a tap, files checked before upload, then uploaded and kept", async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ signal: t.signal });
  const files = mkdtempSync(join(tmpdir(), "pill-sessions-"));
  try {
    const node = rows(app.hub, "node").find((n) => !n.revoked);
    assert.ok(node, "a paired node");
    step("what the machines hold, as memory.detect says it (the stand-in node does not look around)");
    const detect = {
      machines: [
        {
          node: node.id,
          name: node.name,
          connected: true,
          harnesses: [
            { harness: "Claude Code", installed: true, sessions: { folder: "~/.claude/projects", exists: true, count: 1204, bytes: 1 << 20 } },
            { harness: "Codex", installed: true, sessions: { folder: "~/.codex/sessions", exists: false, count: 0, bytes: 0 } },
            // A tool read for its usage alone: its stores are no sessions.
            { harness: "hermes", installed: false, usage_only: true, sessions: { folder: "~/.hermes", exists: true, count: 2, bytes: 1 << 16 } },
          ],
        },
      ],
      sessions: 1204,
      uploaded: 0,
      // One file a batch, so an upload of two is two batches.
      format: { files_most: 1 },
    };
    await app.run(`(() => {
      const p = __pill.the();
      const real = p.read.bind(p);
      window.__reads = [];
      window.__imports = 0;
      window.__failImportAt = 0;
      window.__detect = ${J(detect)};
      p.read = (name, args) => {
        window.__reads.push({ name, args });
        if (name === "memory.detect") return Promise.resolve(window.__detect);
        if (name === "memory.import_sessions" && ++window.__imports === window.__failImportAt) return Promise.reject(new Error("no answer from the hub"));
        return real(name, args);
      };
      return true;
    })()`);
    // Settings is a place (UNIFIED_SPEC 7.12): Memory's page, its section "On your machines" lists what was found.
    await openSettings(app, "memory");
    const found = `document.querySelector('.mmy section.mmdt .us-rows')`;
    await app.until(`!!${found}`, 15_000);
    const rowText = await app.run(`${found}.textContent`);
    assert.match(rowText, /Claude/);
    assert.match(rowText, new RegExp(`${node.name}, 1,204 sessions`));
    assert.doesNotMatch(rowText, /ChatGPT/, "a harness with no folder of sessions is not offered");
    assert.match(rowText, new RegExp(`${node.name}, usage only`), "a usage-only tool says so, not a count of its stores");
    assert.doesNotMatch(rowText, /2 sessions/);

    step("Import sends source.add with the harness's own format, and the row says how far it has read");
    await app.run(`document.querySelector('.mmy .mmdt button[aria-label^="Import Claude"]').click()`);
    // Imported, the folder leaves "On your machines" for "Imported", its row saying how far it has read.
    const imported = `[...document.querySelectorAll('.mmy section[data-sec-name="Imported"] .us-row')].find((r) => r.querySelector('.us-row-n')?.textContent === 'Claude')`;
    await app
      .until(`!document.querySelector('.mmy .mmdt button[aria-label^="Import Claude"]') && /Reading|session|Imported|Offline/.test(${imported}?.querySelector('.us-row-v')?.textContent ?? '')`, 15_000)
      .catch(async (e) => assert.fail(`${e.message}: ${await app.run(`document.querySelector('.mmy').textContent`)}`));
    const src = rows(app.hub, "source").find((s) => s.path === "~/.claude/projects");
    assert.ok(src, "the folder is a source on the hub");
    // The machine named it Claude Code; the source keeps the record's harness, by its id.
    assert.deepEqual(src.format, { kind: "harness", harness: "claude-code" });
    assert.equal(src.node, node.id);
    await app.until(`!!${imported}`);

    step("Upload sessions: its own page, from the section Imported");
    await app.run(`[...document.querySelectorAll('.mmy section[data-sec-name="Imported"] .us-sec-a')].find((b) => b.textContent.trim() === 'Upload sessions').click()`);
    await app.until(`location.hash === '#/settings/memory/upload' && document.querySelector('.us-page #us-t')?.textContent === 'Upload sessions' && !!document.querySelector('.mmy input[data-pick=files]')`, 15_000);

    step("pick one right file and one wrong one: counted and told line by line, nothing sent yet");
    const right = join(files, "upload-1.session.jsonl");
    const wrong = join(files, "broken.session.jsonl");
    writeFileSync(right, '{"pill_session": 1, "id": "ui-upload-1", "title": "Uploaded from the browser"}\n{"from": "person", "text": "Hello", "at": "2026-03-04T09:12:00Z"}\n{"from": "agent", "text": "Hi"}\n');
    writeFileSync(wrong, '{"pill_session": 1, "id": "ui-upload-2"}\n{"from": "robot", "text": "Hello"}\n{"from": "agent", "at": "noon", "text": "x"}\n');
    const { result } = await app.send("Runtime.evaluate", { expression: `document.querySelector('.mmy input[data-pick=files]')` });
    await app.send("DOM.setFileInputFiles", { files: [right, wrong], objectId: result.objectId });
    await app.until(`document.querySelector('.mmy .mmsum')?.textContent === "1 session ready, 1 can't be read"`, 10_000);
    const bad = await app.run(`document.querySelector('.mmy .mmbad').textContent`);
    assert.match(bad, /broken\.session\.jsonl/);
    assert.match(bad, /line 2: from is person, agent or other, not robot/);
    assert.match(bad, /line 3: at: noon is not a time in RFC 3339 with a zone/);
    assert.equal(await app.run(`document.querySelectorAll('.mmy .mmbad code').length > 0`), true, "fields are drawn as code, not backticks");
    assert.doesNotMatch(bad, /`/);
    assert.equal(await app.run(`window.__reads.filter((r) => r.name === 'memory.import_sessions').length`), 0, "nothing is sent before Upload");

    step("Upload sends only the right file, and the hub keeps it");
    await app.run(`(${btn(".mmy .mmck .us-acts", "Upload 1 session")}).click()`);
    await app.until(`document.querySelector('.mmy .mmdone .mmsum')?.textContent === '1 session imported'`, 15_000);
    const sent = await app.run(`window.__reads.filter((r) => r.name === 'memory.import_sessions').map((r) => r.args.files.map((f) => f.name))`);
    assert.deepEqual(sent, [["upload-1.session.jsonl"]]);
    const kept = JSON.parse(execFileSync(HUB, ["get", "sessions", J({ source: "uploaded" }), "--data", app.hub]).toString());
    assert.match(J(kept), /ui-upload-1/, J(kept).slice(0, 500));
    assert.doesNotMatch(J(kept), /ui-upload-2/);

    step("a batch that fails keeps it and the rest, said, with Retry for them");
    const r3 = join(files, "upload-3.session.jsonl");
    const r4 = join(files, "upload-4.session.jsonl");
    writeFileSync(r3, '{"pill_session": 1, "id": "ui-upload-3"}\n{"from": "agent", "text": "Three"}\n');
    writeFileSync(r4, '{"pill_session": 1, "id": "ui-upload-4"}\n{"from": "agent", "text": "Four"}\n');
    await app.run(`(() => { window.__imports = 0; window.__failImportAt = 2; return true; })()`);
    const { result: again } = await app.send("Runtime.evaluate", { expression: `document.querySelector('.mmy input[data-pick=files]')` });
    await app.send("DOM.setFileInputFiles", { files: [r3, r4], objectId: again.objectId });
    await app.until(`document.querySelector('.mmy .mmck .mmsum')?.textContent === "2 sessions ready"`, 10_000);
    await app.run(`(${btn(".mmy .mmck .us-acts", "Upload 2 sessions")}).click()`);
    await app
      .until(`document.querySelector('.mmy .mmdone .mmsum')?.textContent === '1 session imported, 1 not sent'`, 15_000)
      .catch(async (e) => assert.fail(`${e.message}: ${await app.run(`document.querySelector('.mmy .mmul').textContent`)}`));
    assert.match(await app.run(`document.querySelector('.mmy .mmdone .why').textContent`), /Couldn't reach your hub/);
    await app.run(`(${btn(".mmy .mmdone", "Retry 1 session")}).click()`);
    await app.until(`document.querySelector('.mmy .mmdone .mmsum')?.textContent === '2 sessions imported'`, 15_000);
    const tries = await app.run(`window.__reads.filter((r) => r.name === 'memory.import_sessions').slice(-3).map((r) => r.args.files.map((f) => f.name))`);
    assert.deepEqual(tries, [["upload-3.session.jsonl"], ["upload-4.session.jsonl"], ["upload-4.session.jsonl"]]);
    const kept2 = J(JSON.parse(execFileSync(HUB, ["get", "sessions", J({ source: "uploaded" }), "--data", app.hub]).toString()));
    assert.match(kept2, /ui-upload-3/);
    assert.match(kept2, /ui-upload-4/);
    rmSync(r3);
    rmSync(r4);

    step("Copy prompt puts the format's schema on the clipboard");
    await app.cdp("Browser.grantPermissions", { origin: `http://127.0.0.1:${app.port}`, permissions: ["clipboardReadWrite", "clipboardSanitizedWrite"] }).catch(() => {});
    await app.send("Emulation.setFocusEmulationEnabled", { enabled: true }).catch(() => {});
    await app.run(`(${btn(".mmy .mmcp", "Copy prompt")}).click()`);
    await app.until(`!!document.querySelector('.mmy .mmcp .u-btn[data-copied]') || !!document.querySelector('.mmy .mmpt textarea')`);
    const copied = await app.run(`navigator.clipboard.readText().catch(() => document.querySelector('.mmy .mmpt textarea')?.value ?? '')`);
    assert.match(copied, /pill\.dev open session format, version 1/);
    assert.match(copied, /"pill_session": 1/);
    assert.match(copied, /\.session\.jsonl/);

    step("a folder picked: files that are not sessions are passed over and counted");
    writeFileSync(join(files, "notes.md"), "# not a session\n");
    const { result: dir } = await app.send("Runtime.evaluate", { expression: `document.querySelector('.mmy input[data-pick=folder]')` });
    assert.equal(await app.run(`document.querySelector('.mmy input[data-pick=folder]').webkitdirectory`), true);
    // A folder input is given the folder itself; Chrome reads what is in it.
    await app.send("DOM.setFileInputFiles", { files: [files], objectId: dir.objectId });
    await app
      .until(`document.querySelector('.mmy .mmck .mmsum')?.textContent === "1 session ready, 1 can't be read, 1 other file skipped"`, 10_000)
      .catch(async (e) => assert.fail(`${e.message}: ${await app.run(`document.querySelector('.mmy .mmul').textContent`)}`));

    step("no mid-dot, no raw ids, and nothing overflows at phone width");
    const all = await app.run(`document.querySelector('.mmy').textContent`);
    assert.doesNotMatch(all, /·|nod_[0-9A-Z]{26}/);
    await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
    // The app follows the window's new width in its own time: nothing is opened or measured until it is the phone's frame.
    await app.until(`document.documentElement.dataset.uAt === 'phone'`, 10_000);
    await openSettings(app, "memory", "upload");
    await app.until(`!!document.querySelector('.mmy .mmul')`, 10_000);
    // Upload is a ledger section (LSection): its name over the hairline, no boxed card of the retired window.
    // Its section is "Session files" (N4): the bar's title says "Upload sessions" once, the section never again.
    assert.equal(await app.run(`document.querySelector('.mmy .mmul').matches('.us-page .us-col > section.us-sec[data-sec-name="Session files"]')`), true, "Upload is a ledger section");
    assert.equal(await app.run(`document.querySelector('.us-page #us-t')?.textContent`), "Upload sessions");
    assert.notEqual(await app.run(`document.querySelector('.mmy .mmul .us-sec-h > h2').textContent`), await app.run(`document.querySelector('.us-page #us-t').textContent`), "the section's name is not the page's");
    assert.equal(await app.run(`document.querySelectorAll('.us-page .us-col .sec, .us-page .us-col .btn').length`), 0, "no card or legacy button on the page");
    // Still the phone's frame, and drawn in it (two frames), then measured.
    await app.until(`document.documentElement.dataset.uAt === 'phone' && !!document.querySelector('.mmy .mmul')`, 10_000);
    await app.run(`new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(true))))`);
    const over = await app.run(`(() => {
      const root = document.querySelector('.mmy');
      const wide = [...root.querySelectorAll('*')].filter((e) => e.getClientRects().length && e.getBoundingClientRect().right > window.innerWidth + 1).map((e) => e.className || e.tagName);
      return { doc: document.documentElement.scrollWidth - window.innerWidth, wide: wide.slice(0, 5) };
    })()`);
    assert.ok(over.doc <= 0, `the page is wider than the phone: ${J(over)}`);
    assert.deepEqual(over.wide, []);
  } finally {
    rmSync(files, { recursive: true, force: true });
    await app.close();
  }
});

test("On your machines: each harness's own folder where the hub offers no more; with it, the setup guide's own rows, none offered twice", async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { CLAUDE, CODEX, NODE, folder, machine, reload, sessionsIn } = await import("./memory-layer.mjs");
  const { shipped } = await import("./deliverables-seed.mjs");
  const orca = { ...CODEX, sessions_extra: [folder("~/.codex/archived_sessions", 1200, { label: "archive" }), folder("~/.config/orca/x/sessions", 38, { via: "Orca" })] };
  const had = process.env.PILL_DEMO_HUB_ENV;
  for (const offered of [false, true]) {
    process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: offered ? "onboarding_memory_import" : "none" });
    const app = await openApp({ bare: true, signal: t.signal });
    try {
      step(offered ? "offered" : "not offered");
      shipped(app.hub);
      // nothing here can run: the guide would open by itself over Settings
      await app.run("(localStorage.setItem('pill.welcome-seen', '1'), true)");
      await sessionsIn(app, { machines: [machine([orca, CLAUDE, { harness: "Devin", sessions: folder("~/.devin", 3) }])] });
      await reload(app);
      const source = (args) => JSON.parse(execFileSync(HUB, ["cmd", "source.add", J({ node: NODE.studio, format: { kind: "harness", harness: "claude-code" }, ...args }), "--data", app.hub]).toString());
      await openSettings(app, "memory");
      const list = () => app.run(`[...document.querySelectorAll('.mmy .mmdt li .us-row')].map((r) => [r.querySelector('.us-row-n').textContent.trim(), r.querySelector('.us-row-s')?.textContent.trim() ?? '', (r.querySelector('.us-row-v') ?? r.querySelector('button'))?.textContent.trim() ?? ''])`);
      const shows = async (want) => {
        // The words themselves waited for: what is put in Memory leaves the list as the hub says so.
        for (const until = Date.now() + 15_000; Date.now() < until && J((await list()).map(([n, l]) => [n, l])) !== J(want); ) await new Promise((r) => setTimeout(r, 50));
        assert.deepEqual((await list()).map(([n, l]) => [n, l]), want);
      };
      const devin = ["Devin", "Studio, 3 sessions"];
      await shows(offered ? [["Claude", "Studio, 412 sessions"], ["ChatGPT", "Studio, 1,312 sessions"], ["ChatGPT", "Studio, Orca, 38 sessions"], devin] : [["ChatGPT", "Studio, 112 sessions"], ["Claude", "Studio, 412 sessions"], devin]);
      assert.match(await app.run(`document.querySelector('.mmy .mmdt').textContent`), /Not installed/);
      // In Memory already, with a slash at its end: offered again only as it always was, without the feature.
      source({ path: "~/.claude/projects/", name: "Claude" });
      if (offered) await shows([["ChatGPT", "Studio, 1,312 sessions"], ["ChatGPT", "Studio, Orca, 38 sessions"], devin]);
      else {
        await app.until(`/Claude/.test(document.querySelector('.mmy section[data-sec-name="Imported"]').textContent)`, 10_000);
        await shows([["ChatGPT", "Studio, 112 sessions"], ["Claude", "Studio, 412 sessions"], devin]);
      }
      await app.run(`(document.querySelector('.mmy .mmdt button[aria-label="Import ChatGPT from Studio"]').click(), true)`);
      const paths = offered ? ["~/.codex/sessions", "~/.codex/archived_sessions"] : ["~/.codex/sessions"];
      await app.until(`window.__mem.sent.length === ${paths.length} && !document.querySelector('.mmy .mmdt button[aria-label="Import ChatGPT from Studio"]')`, 10_000);
      assert.deepEqual(await app.run("window.__mem.sent.map(([, a]) => [a.path, a.name])"), [["~/.codex/sessions", "ChatGPT"], ["~/.codex/archived_sessions", "ChatGPT archive"]].slice(0, paths.length));
      assert.doesNotMatch(await app.run(`document.querySelector('.mmy').textContent`), /·/);
      if (offered) assert.equal(await app.run(`!!document.querySelector('.mmy .mmdt button[aria-label="Import ChatGPT (Orca) from Studio"]')`), true);
    } finally {
      await app.close();
      if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
      else process.env.PILL_DEMO_HUB_ENV = had;
    }
  }
});

test("On your machines waits for the harnesses' list, still Looking, so no harness the hub knows is said not installed; and never for ever", async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { CLAUDE, CODEX, folder, machine, reload, sessionsIn } = await import("./memory-layer.mjs");
  const { cmd, shipped } = await import("./deliverables-seed.mjs");
  const orca = { ...CODEX, sessions_extra: [folder("~/.config/orca/x/sessions", 38, { via: "Orca" })] };
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "onboarding_memory_import" });
  const app = await openApp({ bare: true, signal: t.signal });
  let layer = null;
  /** A page where the machines say `how`, on Memory, with everything "On your machines" has drawn kept in `__drawn`, and "Imported" in `__imported`. */
  const open = async (how) => {
    if (layer) await app.send("Page.removeScriptToEvaluateOnNewDocument", { identifier: layer });
    ({ identifier: layer } = await sessionsIn(app, { machines: [machine([CLAUDE, orca])], ...how }));
    await reload(app);
    await app.run(`(() => {
      window.__drawn = [];
      window.__imported = [];
      const look = () => {
        const i = document.querySelector('.mmy section[data-sec-name="Imported"]');
        const has = i && ([...i.querySelectorAll('li .us-row-n')].map((n) => n.textContent.trim()).join() || (i.querySelector('.us-none')?.textContent.trim() ?? ''));
        if (i && has !== window.__imported.at(-1)) window.__imported.push(has);
        const s = document.querySelector('.mmy .mmdt');
        if (!s) return;
        const now = JSON.stringify({ rows: [...s.querySelectorAll('li .us-row')].map((r) => r.textContent.trim()), action: s.querySelector('.us-sec-a')?.textContent.trim(), says: s.querySelector('[role=status]')?.textContent.trim(), empty: s.querySelector('.us-none')?.textContent.trim() ?? '' });
        if (now !== window.__drawn.at(-1)) window.__drawn.push(now);
      };
      new MutationObserver(look).observe(document.body, { childList: true, subtree: true, characterData: true });
      return true;
    })()`);
    await openSettings(app, "memory");
    await app.until(`window.__drawn.length > 0`, 15_000);
  };
  const drawn = async () => (await app.run("window.__drawn")).map((x) => JSON.parse(x));
  const last = async () => (await drawn()).at(-1);
  const imported = () => app.run("window.__imported");
  const settled = async (what) => {
    await app.until(`(() => { const d = JSON.parse(window.__drawn.at(-1)); return d.action === 'Look again' && (d.rows.length > 0 || !!d.empty); })()`, 15_000).catch(async (e) => assert.fail(`${what}: ${e.message}: ${J(await drawn())}`));
    return last();
  };
  const known = ["ClaudeStudio, 412 sessionsImport", "ChatGPTStudio, 112 sessionsImport", "ChatGPTStudio, Orca, 38 sessionsImport"];
  try {
    shipped(app.hub);
    await app.run("(localStorage.setItem('pill.welcome-seen', '1'), true)");

    step("the machines not asked: why is said, the list in or not, and never that nothing is imported");
    await open({ held: true, fails: true });
    assert.equal((await settled("not asked")).empty, "Couldn't look");
    await app.run("window.__mem.list()");
    await new Promise((r) => setTimeout(r, 300));
    assert.equal((await last()).empty, "Couldn't look");
    assert.deepEqual(await imported(), [""]);

    step("sessions uploaded and nothing else: counted once the machines answer, never first said to be none");
    await open({ answers: false, uploaded: 3 });
    await new Promise((r) => setTimeout(r, 300));
    assert.deepEqual(await imported(), [""]);
    await app.run("window.__mem.answer()");
    assert.deepEqual((await settled("uploads only")).rows, known);
    assert.deepEqual(await imported(), ["", "Uploaded"]);

    step("the list held back 2 s: Looking, and no row");
    await open({ held: true });
    await new Promise((r) => setTimeout(r, 2000));
    assert.deepEqual(await last(), { rows: [], action: "Looking", says: "Looking", empty: "" });
    assert.deepEqual(await imported(), [""], "not said that nothing is imported before it is known");
    step("the list in: each row whole from its first draw");
    await app.run("window.__mem.list()");
    assert.deepEqual((await settled("the list in")).rows, known);
    const first = (await drawn()).filter((d) => d.rows.length);
    assert.deepEqual(first[0].rows, known, "the first rows drawn are right");
    assert.ok(!J(await drawn()).includes("Not installed"), J(await drawn()));
    assert.deepEqual(await imported(), ["", "Nothing imported yet"]);

    step("the copy emptied under the page: Looking with no row, then every row whole again");
    const whole = (await drawn()).length;
    await app.run("window.__mem.empty()");
    await app.until(`JSON.parse(window.__drawn.at(-1)).action === 'Looking'`, 15_000);
    assert.deepEqual(await last(), { rows: [], action: "Looking", says: "Looking", empty: "" });
    assert.equal((await imported()).at(-1), "");
    await app.run("window.__mem.list()");
    assert.deepEqual((await settled("the list in again")).rows, known);
    for (const d of (await drawn()).slice(whole)) assert.ok(!d.rows.length || J(d.rows) === J(known), J(d));

    step("one imported: the others stay, never Looking again for the source that came");
    const before = (await drawn()).length;
    await app.run(`(document.querySelector('.mmy .mmdt button[aria-label="Import Claude from Studio"]').click(), true)`);
    await app.until(`document.querySelectorAll('.mmy .mmdt li .us-row').length === 2 && /Claude/.test(document.querySelector('.mmy section[data-sec-name="Imported"]').textContent)`, 15_000);
    for (const d of (await drawn()).slice(before)) assert.ok(d.rows.length >= 2 && d.action === "Look again", J(d));

    step("no line to the hub, over the copy this device kept: the rows are there");
    await open({ cut: true });
    // ChatGPT's own folder alone: the folders besides are offered once the hub has said it takes them, and it is not heard.
    assert.deepEqual((await settled("no line")).rows, [known[1]]);
    assert.notEqual(await app.run("__pill.the().status.line"), "open");
    assert.ok(!J(await drawn()).includes("Not installed"), J(await drawn()));

    step("a hub with no harness at all: said as it is, never Looking for ever");
    for (const h of rows(app.hub, "harness")) cmd(app.hub, "harness.remove", { harness: h.name });
    assert.equal(rows(app.hub, "harness").length, 0);
    await open({});
    await app.until(`/Not installed/.test(window.__drawn.at(-1))`, 15_000);
    assert.equal((await settled("no harness")).rows.length, 2);
  } finally {
    await app.close();
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
});

test("On your machines, on a phone: whose sessions they are is never broken at a hyphen, and one longer than its line wraps inside it", async (t) => {
  const { openApp } = await import("./browser.mjs");
  const { CLAUDE, folder, machine, reload, sessionsIn } = await import("./memory-layer.mjs");
  const { shipped } = await import("./deliverables-seed.mjs");
  const LONG = "~/.claude-the-second-account-of-mine-at-work";
  const had = process.env.PILL_DEMO_HUB_ENV;
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "onboarding_memory_import" });
  const app = await openApp({ bare: true, width: 390, height: 844, signal: t.signal });
  try {
    shipped(app.hub);
    await app.run("(localStorage.setItem('pill.welcome-seen', '1'), true)");
    await sessionsIn(app, { machines: [machine([{ ...CLAUDE, sessions_extra: ["~/.claude-work", LONG].map((via) => folder(`${via}/projects`, 57, { via })) }], { name: "MacBook Pro" })] });
    await reload(app);
    for (const width of [390, 360]) {
      await app.send("Emulation.setDeviceMetricsOverride", { width, height: 844, deviceScaleFactor: 2, mobile: true });
      await openSettings(app, "memory");
      await app.until(`document.querySelectorAll('.mmy .mmdt .mm-via').length === 2`, 15_000);
      const seen = await app.run(`[...document.querySelectorAll('.mmy .mmdt .mm-via')].map((e) => { const line = e.closest('.us-row-s'); const [r, l] = [e, line].map((x) => x.getBoundingClientRect()); return { says: line.textContent, lines: Math.round(r.height / parseFloat(getComputedStyle(e).lineHeight)), inside: r.right <= l.right + .5 && e.scrollWidth <= e.clientWidth + 1 }; })`);
      assert.deepEqual(seen[0], { says: "MacBook Pro, ~/.claude-work, 57 sessions", lines: 1, inside: true }, `at ${width}`);
      assert.equal(seen[1].says, `MacBook Pro, ${LONG}, 57 sessions`);
      assert.deepEqual([seen[1].lines > 1, seen[1].inside], [true, true], `at ${width}: ${J(seen[1])}`);
      assert.ok(await app.run(`document.documentElement.scrollWidth <= innerWidth`), `at ${width}: nothing sideways`);
    }
  } finally {
    await app.close();
    if (had === undefined) delete process.env.PILL_DEMO_HUB_ENV;
    else process.env.PILL_DEMO_HUB_ENV = had;
  }
});

test("Memory's search with Dates: From and To a pair, a finger's 44 tall, on one row on an iPad, one edge on a phone, the pickers in the page's scheme", async (t) => {
  const { openApp } = await import("./browser.mjs");
  const app = await openApp({ signal: t.signal });
  const coarse = async (on) => {
    await app.send("Emulation.setTouchEmulationEnabled", on ? { enabled: true, maxTouchPoints: 5 } : { enabled: false });
    await app.send("Emulation.setEmulatedMedia", { features: on ? [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] : [] });
  };
  try {
    for (const [width, height, finger] of [[1440, 900, false], [834, 1194, true], [390, 844, true]]) {
      for (const mode of ["ink", "paper"]) {
        const at = `${width}x${height}${finger ? " coarse" : ""} ${mode}`;
        step(at);
        await coarse(finger);
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
        await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
        await openSettings(app, "memory", "search");
        await app.until(`!!document.querySelector('.us-page .mmqw')`, 10_000);
        await app.run(`[...document.querySelectorAll('.us-page .mmqw [data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === 'Dates').click()`);
        await app.until(`document.querySelectorAll('.us-page .mmqds > .mmqd input[type=date]').length === 2`, 10_000);
        await new Promise((r) => setTimeout(r, 300));
        const m = await app.run(`(() => {
          const R = (e) => e.getBoundingClientRect();
          const [from, to] = [...document.querySelectorAll('.us-page .mmqd')];
          return {
            words: [from.querySelector('.kl').textContent, to.querySelector('.kl').textContent],
            h: [R(from.querySelector('.fld')).height, R(to.querySelector('.fld')).height, R(document.querySelector('.us-page .mmqf > .fld.srch')).height],
            dy: Math.abs(R(from).top - R(to).top),
            dx: Math.abs(R(from.querySelector('.fld')).left - R(to.querySelector('.fld')).left),
            scheme: [...document.querySelectorAll('.us-page .mmqd input')].map((i) => getComputedStyle(i).colorScheme),
            wide: document.documentElement.scrollWidth - innerWidth,
          };
        })()`);
        assert.deepEqual(m.words, ["From", "To"], at);
        const tall = finger || width <= 600 ? 44 : 32;
        assert.deepEqual(m.h.map(Math.round), [tall, tall, tall], `${at}: From, To and the search field ${J(m)}`);
        if (width === 834) assert.ok(m.dy < 1, `${at}: From and To on two rows ${J(m)}`);
        if (width === 390) assert.ok(m.dx <= 1, `${at}: From's and To's fields off one edge ${J(m)}`);
        assert.deepEqual(m.scheme, mode === "ink" ? ["dark", "dark"] : ["light", "light"], `${at}: the pickers' scheme`);
        assert.ok(m.wide <= 0, `${at}: sideways ${J(m)}`);
      }
    }
  } finally {
    await app.close();
  }
});
