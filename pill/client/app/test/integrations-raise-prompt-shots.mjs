// "Sign in again" on a profile kept at a level its integration no longer offers (#64359): pictures for the UI quality
// gate's Layer 3, at desktop (1440x900, a mouse), tablet (834x1194, a finger) and phone (390x844, a finger), in Ink
// (dark) and Paper (light): the real app on a real hub and a real `pill-node`.
//
//   raise-prompt      opened from the profile's own page: Read-only is no longer offered, Can do from Read-only to
//                     Standard with what that lets it do, Cancel and Raise to Standard
//   raise-confirmed   Raise to Standard pressed: Rippling's sign-in in its place, Can do now Standard alone
//
// The profile is a legacy one the way a real one is: the hub first runs on a copy of the built-in plugins whose Rippling
// still offers Read-only (as a legacy profile did), the profile is added at it, and the hub is started again on the plugins as
// they are shipped, which offer Standard alone. The hub itself refuses to add one at Read-only now.
//
// Each picture is held to its words, to no word of the other, to its buttons, to no sideways scroll, to one sheet with
// the focus in it, to finger-sized pill buttons, to no outlined box, and to nothing sent; and the two to each other: the
// sheet, its Can do row and its primary button stay where they were. Beside the pictures, on each screen: Cancel and
// Escape send nothing and leave the hub's row at Read-only; a double press on Raise stops at the sign-in; Tab and Enter
// alone raise it, the focus then on the sign-in's button; and once the sign-in has answered (its four
// `integration.remote_mcp_oauth_*` calls are answered in the page: nothing reaches Rippling, and no tab opens), the hub's
// own row is at Standard, by the sheet's own write (a real sign-in's end raises it at the hub first). Exits 1 where one
// is not as asked, or the page said an error.
//
//   CHROME=… node test/integrations-raise-prompt-shots.mjs [folder]   SHOTS_VIEWS=desktop,tablet,phone  SHOTS_MODES=ink,paper
//   SHOTS_NAME=…   another name for the profile, such as a long one: it is never cut short, so on a phone it may take a line
//                  more, off the sheet's top edge alone; Can do and the buttons stay where they were then too

import { execFileSync } from "node:child_process";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { HUB, cmd, createdId, liveNode, missing, rows, sleep } from "./integrations-live-node.mjs";
import { SHEET, press, sheetText, until } from "./integrations-telegram-live.mjs";

const lack = missing();
if (lack) {
  console.error(lack);
  process.exit(1);
}
const out = resolve(process.argv[2] ?? process.env.SHOTS_DIR ?? "/tmp/raise-prompt-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const notes = [];
const missed = [];
let taken = 0;

const TITLE = "Sign in to Rippling again";
/** The profile's name, as the sheet says whose level it asks about. */
const NAME = process.env.SHOTS_NAME ?? "Work";
const WHY = `Read-only is no longer offered. Agents cannot use ${NAME} until you raise it.`;
const GRANTS = "Read people, the org chart and time off";
const ACCOUNT = "sam@northfield.example";
/** What the hub keeps of a hosted sign-in that was let go (`remote_mcp_oauth.rs`): the page says it once, as its state. */
const ENDED = "Signed out";
/** Of how Rippling is first set up: never said to one that has signed in before, nor beside the raise. */
const GUIDE = "MCP Gateway";

/** The built-in plugins as shipped, and a copy whose Rippling offers Read-only too. */
const SHIPPED = resolve(dirname(fileURLToPath(import.meta.url)), "../../../plugins");
const scratch = mkdtempSync(join(tmpdir(), "pill-raise-"));
const BEFORE = join(scratch, "plugins");
cpSync(SHIPPED, BEFORE, { recursive: true });
{
  const at = join(BEFORE, "integrations/rippling/pill-plugin.json");
  const m = JSON.parse(readFileSync(at, "utf8"));
  if (J(m.runtime.capability_tiers) !== J(["standard"])) throw new Error(`Rippling offers ${J(m.runtime.capability_tiers)} now: pick another integration that offers Standard alone`);
  m.runtime.capability_tiers = ["read_only", "standard"];
  writeFileSync(at, J(m));
}

/**
 * Keeps every integration command the page sends (`__sent`; its reads are not commands), and answers the hosted sign-in's
 * own in the page: started, then done at the next poll. Everything else goes to the hub.
 */
const LINE = `(() => {
  const sent = (globalThis.__sent = []);
  window.open = () => null;
  const flow = "rmf_shots";
  const answers = {
    "integration.remote_mcp_oauth_start": () => ({ kind: "integration_remote_mcp_oauth_started", flow_id: flow, authorize_url: "https://auth.example.com/authorize?state=shots", redirect_uri: location.origin + "/oauth/remote-mcp/callback", callback_mode: "hub", expires_in_secs: 600 }),
    "integration.remote_mcp_oauth_poll": () => ({ kind: "integration_remote_mcp_oauth", flow_id: flow, state: "done", tool_count: 3 }),
    "integration.remote_mcp_oauth_finish": () => ({ kind: "integration_remote_mcp_oauth", flow_id: flow, state: "done", tool_count: 3 }),
    "integration.remote_mcp_oauth_cancel": () => ({ kind: "integration_remote_mcp_oauth_cancelled", flow_id: flow, cancelled: true }),
  };
  const Real = globalThis.Worker;
  globalThis.Worker = class extends Real {
    postMessage(m, ...rest) {
      if (m && m.op === "cmd" && typeof m.name === "string" && m.name.startsWith("integration.")) {
        sent.push({ name: m.name, args: JSON.parse(JSON.stringify(m.args ?? {})) });
        const own = answers[m.name];
        if (own) return void setTimeout(() => this.dispatchEvent(new MessageEvent("message", { data: { op: "answer", answer: { id: m.id, ok: true, rev: 0, output: own() } } })), 40);
      }
      return super.postMessage(m, ...rest);
    }
  };
})();`;
const sent = (app) => app.run("globalThis.__sent.map((s) => ({ name: s.name, tier: s.args.tier ?? s.args.capability_tier ?? null }))");
const levelNow = (app, profile) => rows(app.hub, "integration_profile").find((p) => p.id === profile)?.capability_tier;

/** What the sheet is, measured in the page: its buttons, its focus, its scroll, and how the facts are drawn. */
const SEEN = `(() => {
  const s = ${SHEET};
  if (!s) return null;
  const shown = (e) => e.getClientRects().length > 0;
  const foot = [...s.querySelectorAll('.u-sheet-f button')].filter(shown);
  const box = (e) => { if (!e) return null; const r = e.getBoundingClientRect(); return { top: Math.round(r.top), height: Math.round(r.height), start: Math.round(r.left), end: Math.round(r.right) }; };
  // A box drawn as an outline: a line on all four sides, or a ring. A rule between two rows is one side alone.
  const outlined = [...s.querySelectorAll('.u-sheet-b, .u-sheet-b *')].filter(shown).filter((e) => {
    const c = getComputedStyle(e);
    return ['Top', 'Right', 'Bottom', 'Left'].every((d) => parseFloat(c['border' + d + 'Width']) > 0 && c['border' + d + 'Style'] !== 'none') || c.boxShadow !== 'none';
  });
  return {
    sideways: document.documentElement.scrollWidth - innerWidth,
    inside: Math.max(s.scrollWidth - s.clientWidth, ...[...s.querySelectorAll('.u-sheet-b')].map((b) => b.scrollWidth - b.clientWidth)),
    cut: [...s.querySelectorAll('.u-sheet-b')].some((b) => b.scrollHeight - b.clientHeight > 1),
    focus: s.contains(document.activeElement),
    on: (document.activeElement?.getAttribute('aria-label') || document.activeElement?.textContent || '').trim(),
    sheets: document.querySelectorAll('.u-sheet').length,
    foot: foot.map((b) => b.textContent.trim()),
    // As painted: a finger's button is a 44px target whose clear border holds the pill it shows (settings2.css).
    pills: foot.every((b) => {
      const c = getComputedStyle(b);
      const [x, y = x] = c.borderTopLeftRadius.split(' ').map(parseFloat);
      const half = b.clientHeight / 2 - 0.5;
      return x - parseFloat(c.borderLeftWidth) >= half && y - parseFloat(c.borderTopWidth) >= half;
    }),
    tall: Math.min(...foot.map((b) => { const r = b.getBoundingClientRect(); const a = getComputedStyle(b, '::after'); return Math.max(r.height, a.content !== 'none' && a.position === 'absolute' ? parseFloat(a.height) || 0 : 0); })),
    lined: outlined.map((e) => e.className || e.tagName).join(', '),
    at: {
      inline: s.querySelector('[data-k=can]')?.getAttribute('data-row') === 'inline',
      sheet: box(s),
      can: box(s.querySelector('[data-k=can]')),
      level: box(s.querySelector('[data-k=can] .um-int-v')),
      primary: box(foot.at(-1)),
    },
    said: [...s.querySelectorAll('[role=status]')].map((p) => p.textContent.trim()).filter(Boolean).join(' / '),
  };
})()`;

async function shot(app, name, tag, { must, never, foot, on, said, finger, from }) {
  if (on) await focusOn(app, on);
  await sleep(500);
  const words = String(await sheetText(app));
  const seen = await app.run(SEEN);
  const { data } = await app.send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(out, `${name}-${tag}.png`), Buffer.from(data, "base64"));
  taken++;
  const went = await sent(app);
  const bad = !seen
    ? ["no sheet"]
    : [
        ...[TITLE, ...must].filter((m) => !words.includes(m)).map((m) => `missing "${m}"`),
        ...never.filter((n) => words.includes(n)).map((n) => `says "${n}"`),
        ...(seen.sideways > 0 || seen.inside > 0 ? [`sideways ${seen.sideways}/${seen.inside}px`] : []),
        ...(seen.cut ? ["its words do not fit without a scroll"] : []),
        ...(seen.focus ? [] : ["the focus is not in the sheet"]),
        ...(!on || seen.on === on ? [] : [`the focus is on ${J(seen.on)}`]),
        ...(seen.sheets === 1 ? [] : [`${seen.sheets} sheets`]),
        ...(J(foot) === J(seen.foot) ? [] : [`foot ${J(seen.foot)}`]),
        ...(seen.pills ? [] : ["a foot button is no pill"]),
        ...(finger && seen.tall < 44 ? [`a foot button is ${seen.tall}px tall for a finger`] : []),
        ...(seen.lined ? [`outlined: ${seen.lined}`] : []),
        ...(seen.said === said ? [] : [`a screen reader hears ${J(seen.said)}`]),
        ...(went.length ? [`sent ${J(went)}`] : []),
        ...(from ? moved(from, seen.at) : []),
      ];
  notes.push(`${name}-${tag}: ${bad.length ? `NOT AS ASKED ${bad.join("; ")} | ${words.replace(/\s+/g, " ").slice(0, 400)}` : `ok, the sheet ${seen.at.sheet.height}px tall`}`);
  if (bad.length) missed.push(`${name}-${tag}: ${bad.join("; ")}`);
  return seen?.at;
}
/** What is not where it was a press ago, in pixels: the sheet (but with a name of its own), its Can do row and its primary. */
const moved = (was, is) =>
  Object.entries({ sheet: process.env.SHOTS_NAME ? [] : ["top", "height"], can: ["top", "height"], level: ["top", is.inline ? "end" : "start"], primary: ["top"] }).flatMap(([part, sides]) =>
    sides.filter((k) => !(Math.abs((is[part]?.[k] ?? NaN) - (was?.[part]?.[k] ?? NaN)) <= 1)).map((k) => `the ${part}'s ${k} went from ${was?.[part]?.[k]} to ${is[part]?.[k]}`),
  );

/** The app opened anew in `mode` on the profile's own page, then its Sign in again pressed. */
async function again(app, mode) {
  await app.send("Page.navigate", { url: "about:blank" });
  await sleep(200);
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
  await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path: ["rippling", "work"] })} }), true)`);
  // The hub's own catalog has come: the page says the level is no longer offered.
  await app.until("(document.querySelector('.us-page')?.innerText ?? '').includes('Read-only is no longer offered')", 20_000);
  await open(app);
}
async function open(app) {
  if (!(await press(app, /^Sign in again$/, ".us-page"))) throw new Error("the profile's page has no Sign in again");
  await app.until(`!!${SHEET}`, 10_000);
  await settled(app);
}
/** A key pressed and let go, as a keyboard sends it. */
async function key(app, name, code, text) {
  const k = { key: name, code: name, windowsVirtualKeyCode: code, nativeVirtualKeyCode: code };
  await app.send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", ...k, ...(text ? { text, unmodifiedText: text } : {}) });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...k });
  await sleep(60);
}
const focused = (app) => app.run("document.activeElement === document.body ? 'the page' : (document.activeElement?.getAttribute('aria-label') || document.activeElement?.textContent || '').trim()");
/**
 * The focus has come to `name`, or 5s have gone: whoever asks reads where it is then. The sheet hands it on at the next
 * frame, and a headless Chrome was seen to hold one back for over a second with the page itself running on.
 */
const focusOn = (app, name) => until(async () => (await focused(app)) === name, 5000);
/** Two clicks where `words`' button is, 120ms apart: a double press. */
async function pressTwice(app, words) {
  const at = await app.run(`(() => { const b = [...${SHEET}.querySelectorAll('.u-sheet-f button')].find((b) => b.textContent.trim() === ${J(words)}); const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  for (const clickCount of [1, 2]) {
    for (const type of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, ...at, button: "left", clickCount });
    await sleep(120);
  }
}
/** The sheet has come to rest: a phone's slides up for 320ms, and a press aimed at it meanwhile lands elsewhere. */
const settled = (app) => app.until(`(() => { const s = ${SHEET}; return !!s && s.getAnimations().every((a) => a.playState !== 'running'); })()`, 5000);
const closed = (app) => app.until("!document.querySelector('.u-sheet')", 5000);

const VIEWS = [
  ["desktop", 1440, 900, false],
  ["tablet", 834, 1194, true],
  ["phone", 390, 844, true],
].filter(([view]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(view));
const MODES = ["ink", "paper"].filter((m) => !process.env.SHOTS_MODES || process.env.SHOTS_MODES.split(",").includes(m));

for (const [view, width, height, finger] of VIEWS) {
  const app = await openApp({ width, height, plugins: BEFORE, restartable: true, listen: true });
  let node;
  try {
    if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
    await app.send("Page.addScriptToEvaluateOnNewDocument", { source: LINE });
    // The page is left first, so its line is not dialled while the hub is away.
    await app.send("Page.navigate", { url: "about:blank" });
    node = await liveNode(app);
    const kept = cmd(app.hub, "integration.connect", { integration_id: "rippling", default_node: node.id });
    const added = cmd(app.hub, "integration.profile_add", { integration_id: "rippling", name: NAME, slug: "work", account_label: ACCOUNT, capability_tier: "read_only" });
    const profile = createdId(added);
    if (!profile || levelNow(app, profile) !== "read_only") throw new Error(`no Read-only profile: ${J(kept)} ${J(added)}`);
    // It was signed in, and then let go, as the hub finds each (its own demo seat, integrations-signed-in.mjs).
    for (const found of [{ auth_state: "ok" }, { auth_state: "expired", reason: ENDED, quiet: true }])
      execFileSync(HUB, ["cmd", "hub.integration_profile_checked", J({ profile, ...found }), "--as-hub", "--data", app.hub], { stdio: ["ignore", "pipe", "pipe"] });
    await app.restartHub(undefined, { PILL_HUB_PLUGINS: SHIPPED });
    const refused = cmd(app.hub, "integration.profile_add", { integration_id: "rippling", name: "New", slug: "new", capability_tier: "read_only" });
    if (createdId(refused)) missed.push(`${view}: the hub still offers Read-only for Rippling: the profile is no legacy one`);

    for (const mode of MODES) {
      const tag = `${view}-${mode === "ink" ? "dark" : "light"}`;
      try {
        await again(app, mode);
        const behind = String(await app.run("document.querySelector('.us-page')?.innerText ?? ''"));
        if (!behind.includes(ENDED) || behind.includes(`${ENDED}. `)) missed.push(`${tag}: the page behind says ${J(behind.match(/.*Signed out.*/)?.[0] ?? "no state")}`);
        if (behind.includes("Last error")) missed.push(`${tag}: the page behind says why it signed out a second time, as Last error`);
        if (mode === MODES[0]) {
          const untouched = async (how) => {
            await closed(app);
            await sleep(300);
            const went = await sent(app);
            if (went.length || levelNow(app, profile) !== "read_only") missed.push(`${tag}: ${how} sent ${J(went)}, the profile is at ${levelNow(app, profile)}`);
            else notes.push(`${tag}: ${how} sends nothing, the profile stays at read_only`);
            await open(app);
          };
          await press(app, /^Cancel$/);
          await untouched("Cancel");
          await key(app, "Escape", 27);
          await untouched("Escape");
          await pressTwice(app, "Raise to Standard");
          await sleep(600);
          const after = String(await sheetText(app));
          if (!after.includes("Continue to Rippling") || (await sent(app)).length) missed.push(`${tag}: a double press on Raise went past the sign-in: ${J(await sent(app))} ${J(after.slice(0, 200))}`);
          await press(app, /^Cancel$/);
          await untouched("a double press on Raise, then Cancel,");
          const walked = [await focused(app)];
          for (let i = 0; i < 2; i++) {
            await key(app, "Tab", 9);
            walked.push(await focused(app));
          }
          await key(app, "Enter", 13, "\r");
          await focusOn(app, "Continue to Rippling");
          walked.push(await focused(app));
          if (J(walked) !== J(["Close", "Cancel", "Raise to Standard", "Continue to Rippling"])) missed.push(`${tag}: by keyboard the focus went ${walked.join(" > ")}`);
          else notes.push(`${tag}: by keyboard, ${walked.join(" > ")}`);
          await key(app, "Escape", 27);
          await untouched("raised by keyboard, then Escape,");
        }
        const from = await shot(app, "raise-prompt", tag, {
          must: [WHY, "Can do", GRANTS, "Read-only", "Standard"],
          never: ["Sign-in kept on", "This server runs outside Pill", "Continue to", GUIDE],
          foot: ["Cancel", "Raise to Standard"],
          on: "Close",
          said: WHY,
          finger,
        });
        await press(app, /^Raise to Standard$/);
        await until(async () => (await sheetText(app)).includes("Continue to Rippling"), 5000);
        await shot(app, "raise-confirmed", tag, {
          must: ["This server runs outside Pill", "Can do", GRANTS, "Standard"],
          never: ["no longer offered", "Raise to", "Read-only", GUIDE],
          foot: ["Cancel", "Continue to Rippling"],
          on: "Continue to Rippling",
          said: "Can do: Standard",
          finger,
          from,
        });
        if (levelNow(app, profile) !== "read_only") missed.push(`${tag}: raised to ${levelNow(app, profile)} before the sign-in answered`);
        if (mode !== MODES.at(-1)) continue;
        // The sign-in answers: it was asked for at Standard, and only now is the hub's own row there.
        await press(app, /^Continue to Rippling$/);
        await closed(app);
        const at = await until(() => levelNow(app, profile) === "standard" && "standard", 5000);
        const went = await sent(app);
        const start = went.find((s) => s.name === "integration.remote_mcp_oauth_start");
        if (!at || start?.tier !== "standard") missed.push(`${tag}: signed in, the profile is at ${levelNow(app, profile)}: ${J(went)}`);
        else notes.push(`${tag}: signed in at standard, the profile is at standard: ${went.map((s) => `${s.name.replace("integration.", "")}${s.tier ? ` ${s.tier}` : ""}`).join(", ")}`);
      } catch (e) {
        missed.push(`${tag}: ${String(e.message ?? e).slice(0, 300)}`);
      }
    }
    const errors = app.said.filter((s) => s.level === "error").map((s) => s.text.slice(0, 300));
    notes.push(`${view}: ${errors.length} console or page errors`);
    if (errors.length) missed.push(`${view}: the page said ${J([...new Set(errors)].slice(0, 6))}`);
  } catch (e) {
    missed.push(`${view}: ${String(e.message ?? e).slice(0, 400)}`);
  } finally {
    await node?.stop();
    await app.close();
  }
}
rmSync(scratch, { recursive: true, force: true });
if (taken !== VIEWS.length * MODES.length * 2) missed.push(`${taken} pictures of ${VIEWS.length * MODES.length * 2}`);
writeFileSync(join(out, "notes.txt"), `${notes.join("\n")}\n\n${missed.length ? `not as asked:\n  ${missed.join("\n  ")}` : "every picture as asked"}\n`);
console.log(notes.join("\n"));
console.log(`shots: ${taken} taken in ${out}${missed.length ? `\nnot as asked:\n  ${missed.join("\n  ")}` : ""}`);
process.exitCode = missed.length ? 1 : 0;
