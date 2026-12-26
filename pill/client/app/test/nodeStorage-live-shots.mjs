// Pictures of a machine's Storage and Disk cleanup (Settings, Places, a machine's page) with a real machine's figures:
// a release `pill-node` paired with the demo's real hub, whose folder holds real files. nodeStorage-shots.mjs plays the
// machine and measures the page; here nothing stands in between the files and the page: Refresh asks the node, which
// walks its folder and says what it holds, what is in use, what would go and what its own settings come to, and Run
// cleanup removes files. What is written here first is what a machine would hold:
//
// - harnesses' sessions where each harness keeps them, some of them a thread's here, so in use, and some no thread's
//   (about 15 GB with the worktrees, taken on the disk where it can, so what is free agrees; else sparse files, as the
//   node counts a file's length);
// - threads' own folders, and real git worktrees in some: archived 5 hours ago and clean but for a build's files and the
//   node's own, archived and not committed, archived with a `.env` and a local database git ignores, and of an open thread.
//
// The desktop's and the phone's machine goes by the built-in values. The tablet's has its environment set three: a cap
// and a week for archived threads' folders, which the node says, and an archived worktree's keep, which it does not: the
// page must be right about each. With
// `rtl` the whole run is right to left.
//
//   CHROME=… node test/nodeStorage-live-shots.mjs <folder> [rtl]        (needs pill-hub, pill-node and the stand-in node)

import { execFileSync } from "node:child_process";
import { randomUUID } from "node:crypto";
import { closeSync, existsSync, ftruncateSync, lutimesSync, mkdirSync, openSync, readdirSync, statfsSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { openApp } from "./browser.mjs";
import { PILL_NODE, liveNode, missing, rows, withHubEnv } from "./integrations-live-node.mjs";

const why = missing();
if (why) {
  console.error(why);
  process.exit(2);
}
const out = resolve(process.argv[2] ?? "node-storage-live-shots");
mkdirSync(out, { recursive: true });
const RTL = process.argv[3] === "rtl";
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const MB = 1024 ** 2;
const GB = 1024 ** 3;
const HOUR = 3_600_000;
const VIEWS = [
  ["desktop", 1440, 900, false, {}],
  ["tablet", 834, 1194, true, { PILL_NODE_HARNESS_MAX_MB: "6144", PILL_NODE_WORKTREE_KEEP_HOURS: "2", PILL_NODE_THREAD_DIR_KEEP_HOURS: "168" }],
  ["phone", 390, 844, true, {}],
];
const facts = [];
const misses = [];
function hold(at, what, ok, got) {
  facts.push({ at, what, ok: !!ok, got });
  if (!ok) misses.push(`${at}: ${what} ${J(got)}`);
  console.log(`${ok ? "ok  " : "MISS"} ${at}: ${what} ${J(got)}`);
}

// ------------------------------------------------------------------ what the machine holds
const ago = (hours) => Date.now() - hours * HOUR;
/** A path last written `hours` ago, and for a folder all in it. */
function aged(path, hours, deep = false) {
  if (deep) for (const e of readdirSync(path, { withFileTypes: true })) aged(join(path, e.name), hours, e.isDirectory());
  lutimesSync(path, ago(hours) / 1000, ago(hours) / 1000);
}
/** Whether files take their room on the disk: never where that is memory (tmpfs), nor with little of it left. */
const disk = statfsSync(tmpdir());
let takes = disk.type !== 0x01021994 && disk.bavail * disk.bsize > 20 * GB;
/** A file of `size` bytes with nothing written in it. */
function blank(path, size, hours) {
  mkdirSync(dirname(path), { recursive: true });
  const bytes = Math.round(size);
  if (takes) {
    try {
      execFileSync("fallocate", ["-l", String(bytes), path], { stdio: "ignore" });
    } catch {
      takes = false;
    }
  }
  if (!takes) {
    const f = openSync(path, "w");
    ftruncateSync(f, bytes);
    closeSync(f);
  }
  aged(path, hours);
}
const git = (cwd, ...args) => execFileSync("git", ["-c", "user.name=Sam", "-c", "user.email=sam@example.com", "-c", "commit.gpgsign=false", ...args], { cwd, stdio: ["ignore", "pipe", "pipe"] }).toString();
let made = 0;
const threadId = () => `thr_01MAR0${String(++made).padStart(20, "0")}`;
const day = (hours) => new Date(ago(hours)).toISOString();
const SESSION = {
  "claude-code": (id) => `claude-code/.claude/projects/-work-atlas/${id}.jsonl`,
  codex: (id, hours) => `codex/sessions/${day(hours).slice(0, 10).replaceAll("-", "/")}/rollout-${day(hours).slice(0, 19).replaceAll(":", "-")}-${id}.jsonl`,
  antigravity: (id) => `antigravity/.gemini/antigravity-cli/brain/${id}/transcript.jsonl`,
  pi: (id) => `pi/agent/sessions/-work-atlas/20261220_${id}.jsonl`,
};
/**
 * The machine's folder `data` filled, before its node starts, and what its node's own store has to say of it (`rows`,
 * written once the node has made the store): `{ rows, clean, dirty, open, secret, kept }`, the paths a cleanup must take and leave.
 */
function fill(data, repo) {
  const threads = [];
  const sessions = [];
  const thread = ({ harness = "claude-code", active = 1, archived = null, folder = null } = {}) => {
    const id = threadId();
    const dir = join(data, "threads", id);
    mkdirSync(dir, { recursive: true });
    threads.push({ id, harness, folder: folder?.(dir) ?? dir, active: ago(active), archived: archived === null ? null : ago(archived) });
    return { id, dir };
  };
  const session = (harness, size, hours, of = null) => {
    const id = randomUUID();
    blank(join(data, "homes", SESSION[harness](id, hours)), size, hours);
    if (of) sessions.push({ harness, id, of: of.id, at: ago(hours) });
  };
  // In use: the last session of each open thread. No thread's: superseded, some past the age every session goes at.
  for (let i = 0; i < 14; i++) session("claude-code", (300 + 41 * i) * MB, 2 + i, thread({ active: 2 + i }));
  for (let i = 0; i < 96; i++) session("claude-code", (1 + (i % 5)) * MB, 80 + i);
  for (let i = 0; i < 9; i++) session("codex", (140 + 18 * i) * MB, 3 + i, thread({ harness: "codex", active: 3 + i }));
  for (let i = 0; i < 31; i++) session("codex", (2 + (i % 4)) * MB, 5 + i);
  for (let i = 0; i < 4; i++) session("antigravity", (110 + 30 * i) * MB, 4 + i, thread({ harness: "antigravity", active: 4 + i }));
  for (let i = 0; i < 12; i++) session("pi", (3 + i) * MB, 6 + i);

  mkdirSync(repo, { recursive: true });
  git(repo, "init", "-q", "-b", "main");
  writeFileSync(join(repo, ".gitignore"), "target/\n.env\n*.sqlite\n.claude/\n");
  writeFileSync(join(repo, "atlas.ts"), "export const atlas = 1;\n");
  git(repo, "add", ".");
  git(repo, "commit", "-q", "-m", "Atlas");
  const worktree = (size, more) => {
    const { id, dir } = thread({ ...more, folder: (own) => join(own, "tree") });
    const tree = join(dir, "tree");
    git(repo, "worktree", "add", "-q", "-b", `pill/${id}`, tree);
    blank(join(tree, "target/atlas"), size, 30);
    return { dir, tree };
  };
  const clean = [worktree(1.3 * GB, { archived: 5 }), worktree(0.9 * GB, { archived: 6 })];
  const dirty = worktree(0.4 * GB, { archived: 5 });
  const open = worktree(1.1 * GB, { active: 20 });
  writeFileSync(join(dirty.tree, "atlas.ts"), "export const atlas = 2;\n");
  // Nothing git would show: what a person put there by hand, and in the clean ones what the node lays out for a turn.
  const secret = worktree(0.3 * GB, { archived: 5 });
  writeFileSync(join(secret.tree, ".env"), "ATLAS_KEY=example\n");
  blank(join(secret.tree, "data/local.sqlite"), 3 * MB, 30);
  for (const { tree } of clean) {
    mkdirSync(join(tree, ".claude/skills/atlas"), { recursive: true });
    writeFileSync(join(tree, ".claude/skills/atlas/.pill-hub-skill"), "atlas\n");
    writeFileSync(join(tree, ".claude/skills/atlas/SKILL.md"), "# Atlas\n");
  }
  const kept = join(clean[0].dir, "recording.mov");
  blank(kept, 420 * MB, 30);
  blank(join(open.dir, "notes.md"), 2 * MB, 30);
  for (const { tree } of [...clean, dirty, open, secret]) aged(tree, 30, true);
  return { rows: { threads, sessions }, clean: clean.map((w) => w.tree), dirty: dirty.tree, open: open.tree, secret: secret.tree, kept };
}
/** The node's own store told of the threads its folder holds, as it would have written them itself. */
function tell(data, { threads, sessions }) {
  const db = new DatabaseSync(join(data, "node.sqlite3"));
  db.exec("PRAGMA busy_timeout = 10000; BEGIN IMMEDIATE");
  const t = db.prepare("INSERT INTO threads (thread, chat, title, harness, folder, created_at, last_active_at, archived_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)");
  for (const r of threads) t.run(r.id, randomUUID(), "Atlas", r.harness, r.folder, r.active, r.active, r.archived);
  const s = db.prepare("INSERT INTO run_sessions (harness, session, thread, at) VALUES (?, ?, ?, ?)");
  for (const r of sessions) s.run(r.harness, r.id, r.of, r.at);
  db.exec("COMMIT");
  db.close();
}

// ------------------------------------------------------------------ the page
const SEC = (name) => `document.querySelector('.us-page section[data-sec-name=${J(name)}]')`;
const FOLD = `${SEC("Disk cleanup")}.querySelector('button[aria-expanded]')`;
const text = (app, name) => app.run(`${SEC(name)}?.innerText ?? ''`);
const press = (app, label) => app.run(`([...${SEC("Storage")}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${J(label)}).click(), true)`);
const pick = (app, name, value) =>
  app.run(`(() => { const s = [...${SEC("Disk cleanup")}.querySelectorAll('li')].find((l) => l.querySelector('.us-row-n')?.textContent.trim() === ${J(name)}).querySelector('select'); s.value = ${J(value)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`);
async function until(test, what, ms = 60_000) {
  for (const end = Date.now() + ms; Date.now() < end; await wait(200)) {
    const got = await test();
    if (got) return got;
  }
  throw new Error(`not in time: ${what}`);
}
async function open(app, node, mode) {
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}` });
  await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)} && !!document.querySelector('.col, .main') && __pill.the().status.caughtUp === true`, 30_000);
  if (RTL) await app.run(`(document.documentElement.dir = 'rtl', true)`);
  await wait(400);
  await app.run(`(__pill.go(${J({ project: null, screen: { kind: "settings-page", area: "places", path: [node.id] } })}), true)`);
  await app.until(`!!${SEC("Storage")} && !!${SEC("Disk cleanup")}`, 20_000);
  await wait(400);
}
/** "Does this delete my work?" pressed, and its sheet as it opens; `closeWork` presses its Got it. */
const WORK = `document.querySelector('.u-sheet.nsto-work')`;
async function askWork(app) {
  await app.run(`([...${SEC("Disk cleanup")}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Does this delete my work?').click(), true)`);
  await app.until(`!!${WORK}?.querySelector('.nsto-work-lead')`, 5_000);
  await wait(400);
  return app.run(`${WORK}.innerText`);
}
async function closeWork(app) {
  await app.run(`([...${WORK}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Got it').click(), true)`);
  await app.until(`!${WORK}`, 5_000);
}
/** What is on screen, as it stands. */
async function picture(app, name) {
  const { data } = await app.send("Page.captureScreenshot", { format: "png", captureBeyondViewport: false });
  writeFileSync(join(out, `${name}.png`), Buffer.from(data, "base64"));
  console.log(`shot ${name}.png`);
}
async function shoot(app, name, section) {
  await app.run(`(() => { const s = ${SEC(section)}; s.scrollIntoView({ block: 'start' }); for (let p = s.parentElement; p; p = p.parentElement) if (p.scrollHeight > p.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(p).overflowY)) { p.scrollTop -= 24; break; } return true; })()`);
  await wait(400);
  await picture(app, name);
}
/** A size as the page says it (`sizeSaid`), worked out apart from it. */
const size = (b) => {
  const at = b < 1024 ? 0 : Math.floor(Math.log2(b) / 10);
  const v = b / 1024 ** at;
  return `${at > 1 && v < 9.95 ? v.toFixed(1).replace(/\.0$/, "") : Math.round(v)} ${["B", "KB", "MB", "GB", "TB"][at]}`;
};

for (const [view, width, height, finger, env] of VIEWS) {
  try {
    // The hub runs a node on its own machine too: the page of the machine the hub is on.
    await withHubEnv({ PILL_HUB_FEATURES: "disk_retention_ui", PILL_HUB_LOCAL_NODE: PILL_NODE, PILL_HUB_LOCAL_NODE_NAME: "Hub machine" }, async () => {
      const app = await openApp({ quiet: true, width, height, hover: !finger });
      let node;
      try {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: width <= 600 });
        if (finger) {
          await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
          await app.send("Emulation.setEmulatedMedia", { features: [{ name: "hover", value: "none" }, { name: "pointer", value: "coarse" }, { name: "any-hover", value: "none" }, { name: "any-pointer", value: "coarse" }] });
        }
        let held;
        node = await liveNode(app, { name: "Studio", env, prepare: (marks) => ((held = fill(join(dirname(marks), "node"), join(dirname(marks), "atlas"))), []) });
        const said = () => rows(app.hub, "node").find((n) => n.id === node.id)?.storage;
        const first = await until(() => said(), "the node's first report");
        tell(node.data, held.rows);

        for (const mode of ["ink", "paper"]) {
          const at = `${view}-${mode === "ink" ? "dark" : "light"}`;
          await open(app, node, mode);
          if (mode === "ink") {
            await press(app, "Refresh");
            await until(() => said().measured_at > first.measured_at, "the measure Refresh asked for");
            writeFileSync(join(out, `${view}-report.json`), J(said(), null, 2));
          }
          const r = said();
          await app.until(`${SEC("Storage")}.innerText.includes(${J(size(r.total_bytes))})`, 10_000);
          const storage = await text(app, "Storage");
          const over = r.harnesses.filter((h) => h.over_cap_bytes > 0);
          hold(at, "the node said what each setting comes to, and of each harness what is in use and what would go", Object.keys(r.defaults).length === 7 && r.harnesses.length === 4 && r.harnesses.every((h) => h.pinned_bytes >= 0 && h.reclaimable_bytes >= 0), { defaults: r.defaults, harnesses: r.harnesses });
          hold(at, "its totals are the page's", [r.total_bytes, r.reclaimable_bytes, r.disk_free_bytes].every((b) => storage.includes(size(b))), [r.total_bytes, r.reclaimable_bytes, r.disk_free_bytes].map(size));
          hold(at, "a harness past its cap says why, by the node's own figures", over.length === 1 && [`Over cap +${size(over[0].over_cap_bytes)}`, `In use ${size(over[0].pinned_bytes)}`, `Reclaimable ${size(over[0].reclaimable_bytes)}`].every((w) => storage.includes(w)), over);
          const lines = await app.run(`Object.values(Object.groupBy([...${SEC("Storage")}.querySelectorAll('.nsto-stats > div')], (d) => Math.round(d.getBoundingClientRect().top))).map((l) => l.length)`);
          hold(at, "with no cleanup yet, no figure left alone on a line", !storage.includes("Last cleanup") && lines.every((n) => n === lines[0]), lines);
          hold(at, "nothing that is no figure", !/NaN|undefined|null|Infinity/.test(storage), null);
          await shoot(app, `storage-${at}`, "Storage");

          const cap = env.PILL_NODE_HARNESS_MAX_MB ? "6 GB" : "4 GB";
          const cleanup = await text(app, "Disk cleanup");
          hold(at, "the rules folded: the node's own cap, under the one question", cleanup.includes(`Cap ${cap}`) && cleanup.includes("Does this delete my work?"), cleanup.split("\n").slice(-6));
          await shoot(app, `cleanup-${at}`, "Disk cleanup");
          const work = await askWork(app);
          hold(at, "does it delete my work: the node's own limits, and no time for an archived worktree, which it does not say", (env.PILL_NODE_THREAD_DIR_KEEP_HOURS ? /archived thread folders after\s\S*7 days/.test(work) && !/\bNo\. /.test(work) : work.includes("No. Your threads") && work.includes("Files in archived thread folders")) && /after\s\S*7 days\S* of inactivity for open threads, and after a short grace period/.test(work) && !/hour/.test(work), work.slice(0, 300));
          await picture(app, `work-${at}`);
          await app.run(`(() => { const b = ${WORK}.querySelector('.u-sheet-b'); b.scrollTop = b.scrollHeight; return true; })()`);
          await wait(200);
          await picture(app, `work-end-${at}`);
          await closeWork(app);
          await app.run(`(${FOLD}.click(), true)`);
          await app.until(`${SEC("Disk cleanup")}.querySelectorAll('select').length === 6`, 5_000);
          hold(at, "unfolded: every default the node's own", (await app.run(`${SEC("Disk cleanup")}.querySelector('select').selectedOptions[0].textContent`)) === `Default (${cap})`, await app.run(`[...${SEC("Disk cleanup")}.querySelectorAll('select')].map((s) => s.selectedOptions[0].textContent)`));
          await shoot(app, `rules-${at}`, "Disk cleanup");
        }

        // What the words come to on disk: with every archived limit at Always keep, a cleanup still takes an archived
        // clean worktree, and leaves what is not committed, an open thread's, and the files in the archived folder.
        const at = `${view}-cleaned`;
        for (const [name, field] of [["Archived thread folders", "thread_dir_keep_hours"], ["Archived session files", "archived_session_keep_hours"]]) {
          await pick(app, name, "0");
          await until(() => rows(app.hub, "node").find((n) => n.id === node.id)?.retention?.[field] === 0, `${name} always kept`);
        }
        const kept = await askWork(app);
        hold(at, "and says so before it: No, the archived folders' files kept, an archived clean worktree still cleaned up", kept.includes("No. Your threads") && kept.includes("Files in archived thread folders") && /Clean idle or archived worktrees/.test(kept) && /Only leftover local harness caches|idle or archived past your Retention rules/.test(kept), kept.slice(0, 300));
        await picture(app, `work-kept-${view}-light`);
        await closeWork(app);
        await open(app, node, "ink");
        await askWork(app);
        await picture(app, `work-kept-${view}-dark`);
        await closeWork(app);
        // The machine the hub runs on says so itself; every other says it of any.
        const local = await until(() => { const id = rows(app.hub, "workspace")[0]?.local_node; return id && id !== node.id && rows(app.hub, "node").find((n) => n.id === id && n.storage); }, "the hub's own node's report");
        await open(app, local, "paper");
        const own = await askWork(app);
        hold(at, "the hub's own machine says it runs both, another says it of any", own.includes("This device runs both your Hub and this machine.") && !kept.includes("This device runs both") && kept.includes("Even when your Hub and a machine run on the same device"), own.split("\n").slice(-3));
        await app.run(`(() => { const b = ${WORK}.querySelector('.u-sheet-b'); b.scrollTop = b.scrollHeight; return true; })()`);
        await wait(200);
        await picture(app, `work-hub-${view}`);
        await closeWork(app);
        await open(app, node, "paper");
        const before = said();
        await press(app, "Run cleanup");
        await until(() => said().last_sweep && said().last_sweep.at > (before.last_sweep?.at ?? 0) && !said().last_sweep.dry_run, "the cleanup's own report");
        const after = said();
        hold(at, "the archived clean worktrees are gone, two of five", held.clean.every((t) => !existsSync(t)) && after.worktrees === 3, { worktrees: [before.worktrees, after.worktrees], freed: size(after.last_sweep.bytes_freed) });
        hold(at, "an archived worktree with a .env and a local database is kept whole", existsSync(join(held.secret, ".env")) && existsSync(join(held.secret, "data/local.sqlite")) && existsSync(join(held.secret, "target/atlas")), null);
        hold(at, "it freed what the page said was reclaimable, neither of the kept ones in it", Math.abs(before.reclaimable_bytes - after.last_sweep.bytes_freed) < 64 * MB, [before.reclaimable_bytes, after.last_sweep.bytes_freed].map(size));
        hold(at, "what is not committed, an open thread's worktree and the archived folder's files are not", [held.dirty, held.open, held.kept].every((p) => existsSync(p)), null);
        await app.until(`${SEC("Storage")}.innerText.includes(${J(`Cleaned ${size(after.last_sweep.bytes_freed)}`)})`, 10_000);
        const storage = await text(app, "Storage");
        const claude = after.harnesses.find((h) => h.harness === "claude-code");
        hold(at, "still past its cap, all of it in use and nothing to reclaim", claude.over_cap_bytes > 0 === storage.includes("Over cap") && storage.includes(`In use ${size(claude.pinned_bytes)}`) && storage.includes("Reclaimable 0 B"), claude);
        await shoot(app, at, "Storage");
      } catch (e) {
        if (node) console.log(node.log().slice(-3000));
        throw e;
      } finally {
        await node?.stop();
        await app.close();
      }
    });
  } catch (e) {
    misses.push(`${view}: ${String(e.message).slice(0, 300)}`);
    console.log(`MISS ${view}: ${String(e.stack).slice(0, 900)}`);
  }
}
writeFileSync(join(out, "facts.json"), J({ facts, misses }, null, 2));
console.log(`\n${facts.length} measures, ${misses.length} missed`);
for (const m of misses) console.log(`MISS ${m}`);
process.exit(misses.length ? 1 : 0);
