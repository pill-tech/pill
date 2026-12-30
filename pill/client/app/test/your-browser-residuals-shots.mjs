// Pictures of Your Browser's follow-ups (itm_01MAGFSHY1TSQS9TD1BRST01GJ, itm_01MAVJTPRFAQ89Z9H4KWJA1N0G,
// itm_01MAW0KE7FV8EEEAZRPA2AABEM, itm_01MAWPPZJT2CZQ073D4VWJE42W), in the real app against its own hub, for the UI
// quality gate (engineering/ui-quality-gate): desktop 1440x900 (a mouse), tablet 834x1194 and phone 390x844 (a finger),
// each in Ink (dark) and Paper (light). Not a test: it says what it could not reach, and exits 1 for it.
//
//   offer            the page before anything is connected: Dia's setup under Your Browser's; offer-steps: its steps open
//   tool-missing     Dia connected and well, its tool gone since: Tool for Dia, Not installed; Install & check
//   installing       that tool on its way; installing-slow: the wait every slow install turns to
//   tool-imessage    the same words for iMessage, whose tool is not there yet; install-failed: still Not installed;
//                    still-missing: installed, and Not found, its permissions Unchecked; reinstalling: the same as it installs again
//   away             Chrome closed on one Mac, Dia's Mac away: Affects names both, Machines both
//   two-macs         Dia on two Macs, one no longer allowed: its machine named; confirm-two-macs: Disconnect, before it
//   runs-on-bare     Your Browser with no browser paired yet beside Dia: Other browsers in Runs on; access-bare: in Access
//   project-levels   a project given Dia on two Macs at two levels: each Mac named whole in its Integrations row;
//   access-levels    and in Your Browser's Access
//   confirm-bare     Disconnect with nothing paired and no Dia: Your Browser, its machine, no extension; refused-bare: refused
//   unpaired         the page with nothing paired and no Dia: None paired yet under Profiles, Pair browser the one way on;
//                    unpaired-dia: the same beside a Dia
//   confirm-stops    Disconnect while projects use it; refused-stops: refused, why under the list; remove-stops and
//                    refused-remove-stops: the same for a tool with no sign-in, which is removed
//   refused-closed   Disconnect cancelled while it ran, then refused for Dia: the toast; reopened: the dialog after it
//   refused-left     the page left while it ran, then refused for Dia: the toast over Integrations; left-back: pressed again
//                    on the page, the toast still up
//   leave-closed     iMessage's Disconnect cancelled, then refused: the toast; leave-reopened: the dialog after it;
//                    remove-closed and remove-reopened: a profile's Remove
//   access-folded    many projects alike at two levels: one row, both levels under its name, its arrow at the end
//   dia-renamed      Dia on a Mac renamed since: its new name on the Machine row, no Account; imessage-renamed,
//                    imessage-profile-renamed, imessage-access-renamed and browser-access-renamed: iMessage's pages and Access,
//                    and Access to a browser paired there
//   confirm-shared   another integration's Disconnect with nothing using it; refused-shared: refused
//   stopped          Disconnect refused for Dia after Chrome's went through
//   dia-profile      a Dia named after its machine: Dia in its title; dia-profile-remove: its Disconnect Dia
//   page-ocrmypdf / page-flighty   their Setup; connect-flighty: the same note in Flighty's sheet
//
//   CHROME=… node test/your-browser-residuals-shots.mjs <folder>     SHOTS_VIEWS=desktop,tablet,phone

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { STUB } from "./integrations-stand-in.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const out = resolve(process.argv[2] ?? "your-browser-residuals-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const taken = [];
const missed = [];
const MAC_OS = "macOS 26.1";
const VIEWS = [["desktop", 1440, 900, false], ["tablet", 834, 1194, true], ["phone", 390, 844, true]].filter(([v]) => !process.env.SHOTS_VIEWS || process.env.SHOTS_VIEWS.split(",").includes(v));
const MODES = [["ink", "dark"], ["paper", "light"]];
const SHEET = `document.querySelector('.um-int-sheet')`;
const DIALOG = `([...document.querySelectorAll('[role=dialog], [role=alertdialog]')].filter((d) => d.getClientRects().length).at(-1)?.innerText ?? '')`;
const SEC = (n) => `(document.querySelector('section[data-sec-name="${n}"]')?.innerText ?? '')`;

const cmd = (hub, name, args) => {
  let a;
  try {
    a = JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
  } catch (e) {
    a = { ok: false, error: String(e.stderr || e.message).slice(0, 300) };
  }
  if (a?.ok === false) missed.push(`${name}: ${J(a).slice(0, 250)}`);
  return a;
};
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const projectOf = (hub) => rows(hub, "project").find((p) => !p.archived);
const connect = (hub, id, node) => cmd(hub, "integration.connect", { integration_id: id, default_node: node.id });
const dia = (hub, node, name = "Dia", slug = "dia") => cmd(hub, "integration.profile_add", { integration_id: "dia", name, slug, account_label: `Dia on ${node.name}`, node: node.id, capability_tier: "standard" });
const chrome = (hub, node) => cmd(hub, "integration.profile_add", { integration_id: "your-browser", name: "Chrome", account_label: `Chrome on ${node.name}`, node: node.id, capability_tier: "standard", fields: { browser_id: "chrome-shot", browser_app: "Google Chrome", browser_name: "Chrome" } });
const signIn = (hub, pick = () => true) => {
  const { refused } = signInSeeded(HUB, hub, (p) => (p.integration_id === "dia" || p.integration_id === "your-browser") && pick(p));
  if (refused.length) missed.push(`sign in: ${J(refused).slice(0, 250)}`);
};

async function press(app, scope, words) {
  const find = () => app.run(`(() => {
    const re = new RegExp(${J(words.source)});
    const b = [...document.querySelectorAll(${J(scope.split(", ").map((s) => `${s} button, ${s} [role=radio]`).join(", "))})].filter((b) => b.getClientRects().length && !b.disabled && (re.test(b.textContent.trim()) || re.test(b.getAttribute('aria-label') || ''))).at(-1);
    if (!b) return null; b.scrollIntoView({ block: 'center' }); const r = b.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()`);
  // Pressed only once it holds still: a page whose rows are still coming in carries it out from under the press.
  let at = await find();
  for (let i = 0; at && i < 25; i++) {
    await wait(150);
    const was = at;
    at = await find();
    if (at && Math.abs(at.x - was.x) < 0.5 && Math.abs(at.y - was.y) < 0.5) break;
  }
  if (!at) return false;
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type, x: at.x, y: at.y, button: "left", clickCount: type === "mouseMoved" ? 0 : 1 });
  return true;
}
const pressed = async (app, scope, words) => {
  for (let i = 0; i < 80; i++) {
    if (await press(app, scope, words)) return;
    await wait(125);
  }
  throw new Error(`no ${words.source} in ${scope}`);
};
const settings = async (app, title, ...path) => {
  await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "integrations", path })} }), true)`);
  await app.until(`document.querySelector('.us-page #us-t')?.textContent.trim() === ${J(title)}`, 20_000);
};
/** Scrolls `sel` into the middle of the page. */
const toMiddle = (app, sel) => app.run(`(document.querySelector(${J(sel)})?.scrollIntoView({ block: 'center' }), true)`);
const closeSheet = async (app) => {
  await app.run(`([...document.querySelectorAll('.u-sheet .u-sheet-x')].forEach((b) => b.click()), true)`);
  await app.until(`!document.querySelector('.u-sheet')`, 10_000);
};
async function shot(app, name, tag, ready) {
  const file = `${name}-${tag}.png`;
  try {
    await app.until(ready, 15_000);
  } catch {
    missed.push(`${file}: not ready; it said ${J(await app.run(`(${DIALOG} || document.querySelector('.us-page')?.innerText || '').slice(0, 500)`))}`);
  }
  await wait(700);
  if (await app.run(`document.scrollingElement.scrollWidth > innerWidth`)) missed.push(`${file}: runs sideways`);
  await app.shot(join(out, file));
  taken.push(file);
}

/** One workspace a state is seeded in, drawn in both modes at every view. `stub`: what its machines answer. */
async function scene({ also = "", stub = () => ({}), seed = () => {}, draw }) {
  for (const [view, width, height, finger] of VIEWS) {
    const app = await openApp({ width, height, hover: !finger, plugins: true, studioOs: MAC_OS, ...(also ? { alsoNode: also } : {}) });
    try {
      if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      const find = async (name) => {
        for (let i = 0; i < 100; i++) {
          const n = rows(app.hub, "node").find((x) => !x.revoked && !x.sandbox && String(x.name) === name);
          if (n) return n;
          await wait(150);
        }
        throw new Error(`no machine ${name}`);
      };
      const studio = await find("Studio server");
      const second = also ? await find(also.split("|")[0]) : undefined;
      await seed(app.hub, studio, second);
      await app.send("Page.addScriptToEvaluateOnNewDocument", { source: STUB({ poll: { kind: "pair_status", detected_browsers: ["chrome", "brave", "dia"], browsers: [], ...stub(studio, second).poll }, here: studio.id }) });
      for (const [mode, word] of MODES) {
        await app.send("Page.navigate", { url: "about:blank" });
        await wait(300);
        await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
        await app.until(`typeof __pill !== 'undefined' && !!document.querySelector('.col') && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
        await wait(400);
        await draw(app, `${view}-${word}`, studio, second).catch((e) => missed.push(`${view}-${word}: ${String(e.message ?? e).slice(0, 300)}`));
      }
    } catch (e) {
      missed.push(`${view}: ${String(e.message ?? e).slice(0, 300)}`);
    } finally {
      await app.close();
    }
  }
}

// Nothing connected: the offer, and the two notes that leaned on their hidden page.
await scene({
  draw: async (app, tag) => {
    await settings(app, "Your Browser", "your-browser");
    await app.until(`document.querySelectorAll('.us-page .um-int-setup-guide').length === 2`, 15_000);
    await toMiddle(app, 'section[data-sec-name="Setup"]');
    await shot(app, "offer", tag, `/For Dia, you need a Mac/.test(${SEC("Setup")}) && ![...document.querySelectorAll('.us-page .um-int-setup-guide details')].some((d) => d.open)`);
    await app.run(`(document.querySelectorAll('.us-page .um-int-setup-guide details').forEach((d) => { d.open = true; }), true)`);
    await toMiddle(app, 'section[data-sec-name="Setup"]');
    await shot(app, "offer-steps", tag, `/Pill may not find one installed by a version manager/.test(${SEC("Setup")})`);
    for (const [id, title, said] of [["ocrmypdf", "Searchable PDFs", "Needs Tesseract"], ["flighty", "Flighty", "account token"]]) {
      await settings(app, title, id);
      await app.run(`(document.querySelectorAll('.us-page .um-int-setup-guide details').forEach((d) => { d.open = true; }), true)`);
      await shot(app, `page-${id}`, tag, `${SEC("Setup")}.includes(${J(said)})`);
    }
    await app.run(`(__pill.integrations.openSetup({ integration: "flighty" }), true)`);
    await shot(app, "connect-flighty", tag, `/or its account token from your iPhone\\./.test(${DIALOG})`);
    await closeSheet(app);
    await app.run(`(globalThis.__wbFail["integration.owner_step"] = "imsg is not installed on this machine", true)`);
    await settings(app, "iMessage", "imessage");
    await app.run(`(__pill.integrations.openSetup({ integration: "imessage" }), true)`);
    await shot(app, "tool-imessage", tag, `/Tool for iMessage/.test(${DIALOG}) && /Install & check/.test(${DIALOG})`);
    const tool = (word) => `[...document.querySelectorAll('.um-int-sheet .us-row')].some((r) => /^Tool for iMessage/.test(r.innerText.trim()) && r.querySelector('.us-row-v')?.textContent === ${J(word)})`;
    await app.run(`(globalThis.__wbFail["integration.install"] = "The download did not finish.", true)`);
    await pressed(app, ".um-int-sheet .u-sheet-f", /^Install & check$/);
    await shot(app, "install-failed", tag, `/The download did not finish/.test(${DIALOG}) && ${tool("Not installed")}`);
    await app.run(`(delete globalThis.__wbFail["integration.install"], true)`);
    await pressed(app, ".um-int-sheet .u-sheet-f", /^Install & check$/);
    await shot(app, "still-missing", tag, `/The tool for iMessage was installed, but still could not be found on Studio server\\./.test(${DIALOG}) && ${tool("Not found")} && /Unchecked/.test(${DIALOG}) && !/Install first/.test(${DIALOG})`);
    await app.run(`(globalThis.__wbHold = { "integration.install": 4000 }, true)`);
    await pressed(app, ".um-int-sheet .u-sheet-f", /^Install & check$/);
    await shot(app, "reinstalling", tag, `/Setting up iMessage/.test(${DIALOG}) && ${tool("Not found")}`);
    await app.run(`(globalThis.__wbHold = {}, true)`);
    await closeSheet(app);
  },
});

// Dia well, named after its machine by its old sheet; its tool gone from the machine since.
await scene({
  seed: (hub, studio) => {
    connect(hub, "dia", studio);
    dia(hub, studio, "Studio server");
    signIn(hub);
  },
  draw: async (app, tag) => {
    await settings(app, "Dia", "dia", "dia");
    await app.until(`!!document.querySelector('section[data-sec-name="Access"]')`, 15_000);
    if (/Dia on Studio server/.test(await app.run(`document.querySelector('.us-page').innerText`))) missed.push(`dia-profile-${tag}: Account says the title and the Machine row again`);
    await shot(app, "dia-profile", tag, `(() => { const t = document.querySelector('.us-page #us-t'); const r = t?.getBoundingClientRect(); return t?.textContent.trim() === 'Dia' && r.top >= 0 && r.bottom <= innerHeight; })()`);
    await app.run(`([...document.querySelectorAll('.us-page button')].find((b) => /^Disconnect/.test(b.textContent.trim()))?.scrollIntoView({ block: 'end' }), true)`);
    await shot(app, "dia-profile-remove", tag, `/Disconnect Dia/.test(document.querySelector('.us-page')?.innerText ?? '')`);
    await app.run(`(globalThis.__wbFail["integration.owner_step"] = "pill-dia-mcp is not installed on this machine", true)`);
    await settings(app, "Your Browser", "your-browser");
    await pressed(app, ".us-page", /^Add browser$/);
    await app.until(`!!${SHEET}?.querySelector('.um-int-chip') && !${SHEET}.querySelector('.um-int-chips[data-wait]')`, 15_000);
    await wait(400);
    await pressed(app, ".um-int-sheet .um-int-chips", /^Dia/);
    await shot(app, "tool-missing", tag, `/Tool for Dia/.test(${SHEET}?.innerText ?? '') && /Install & check/.test(${SHEET}?.innerText ?? '') && !/already connected/.test(${SHEET}?.innerText ?? '')`);
    // Held until the pictures are taken, and the sheet's turn to its slow words (`INSTALL_SLOW_MS`, 650) with it: the
    // next page is loaded afresh.
    await app.run(`(() => {
      globalThis.__wbHold = { ...globalThis.__wbHold, "integration.install": 60_000 };
      const real = globalThis.setTimeout, held = [];
      globalThis.setTimeout = (f, ms, ...a) => (ms === 650 ? (held.push(f), 0) : real(f, ms, ...a));
      globalThis.__slowNow = () => { globalThis.setTimeout = real; return held.splice(0).map((f) => f()).length; };
      return true;
    })()`);
    await pressed(app, ".um-int-sheet .u-sheet-f", /^Install & check$/);
    await shot(app, "installing", tag, `/Installing the tool for Dia on Studio server\\./.test(${SHEET}?.innerText ?? '') && !document.querySelector('.u-setup')`);
    await app.run(`globalThis.__slowNow()`);
    await shot(app, "installing-slow", tag, `/Setting up Dia\\s+This may take a few minutes on Studio\\sserver\\./.test(document.querySelector('.um-int-sheet .u-setup')?.innerText ?? '')`);
  },
});

// Chrome closed on the Studio server; Dia on another Mac, which is away.
await scene({
  also: `Second Mac|${MAC_OS}`,
  stub: () => ({ poll: { helper_installed: true, daemon_running: true, browsers: [], paired_ids: ["chrome-shot"] } }),
  seed: async (hub, studio, second) => {
    connect(hub, "your-browser", studio);
    chrome(hub, studio);
    connect(hub, "dia", second);
    dia(hub, second);
    signIn(hub);
    execFileSync("pkill", ["-f", "--", `--node ${second.id}`]);
    await wait(2000);
  },
  draw: async (app, tag) => {
    await settings(app, "Your Browser", "your-browser");
    // Said by a test: no browser answers it.
    await app.run(`(globalThis.__wbPoll = { ...globalThis.__wbPoll, browsers: [{ browser_id: "chrome-shot", name: "chrome", paired: true, online: false }] }, true)`);
    await shot(app, "away", tag, `/Affects\\s+Chrome and Dia/.test(${SEC("Health")}) && /Machines\\s/.test(${SEC("Health")})`);
  },
});

// Dia on two Macs, one no longer allowed.
await scene({
  also: `Second Mac|${MAC_OS}`,
  seed: (hub, studio, second) => {
    connect(hub, "dia", studio);
    dia(hub, studio);
    dia(hub, second, "Dia", "dia-2");
    signIn(hub, (p) => p.node_id === studio.id);
    const at = (node) => rows(hub, "integration_profile").find((p) => p.integration_id === "dia" && p.node_id === node.id).id;
    cmd(hub, "integration.set_access", { place: { kind: "project", project: projectOf(hub).id }, integration_id: "dia", all_profiles: false, max_capability_tier: "standard", profiles: [{ profile: at(studio), max_capability_tier: "standard" }, { profile: at(second), max_capability_tier: "read_only" }] });
  },
  draw: async (app, tag) => {
    await settings(app, "Your Browser", "your-browser");
    await shot(app, "two-macs", tag, `/Affects\\s+Dia on Second Mac/.test(${SEC("Health")})`);
    await pressed(app, ".us-page", /^Disconnect Your Browser$/);
    await shot(app, "confirm-two-macs", tag, `/This disconnects Dia on/.test(${DIALOG})`);
    await pressed(app, "[role=dialog], [role=alertdialog]", /^Cancel$/);
    await app.run(`(__pill.go({ project: null, screen: ${J({ kind: "settings-page", area: "projects", path: [projectOf(app.hub).id] })} }), true)`);
    await app.until(`!!document.querySelector('section[data-sec-name="Integrations"]')`, 20_000);
    await toMiddle(app, 'section[data-sec-name="Integrations"]');
    const LEVELS = "Dia on Studio server, standard; Dia on Second Mac, read-only";
    /** Said whole: no element holding it is cut short. */
    const whole = (sec) => `(() => { const el = [...document.querySelectorAll('section[data-sec-name="${sec}"] span')].filter((x) => x.textContent === ${J(LEVELS)}); return el.length > 0 && el.every((x) => x.scrollWidth <= x.clientWidth || getComputedStyle(x).display === 'inline'); })()`;
    await shot(app, "project-levels", tag, whole("Integrations"));
    await settings(app, "Your Browser", "your-browser");
    await app.until(`!!document.querySelector('section[data-sec-name="Access"]')`, 15_000);
    await toMiddle(app, 'section[data-sec-name="Access"]');
    await shot(app, "access-levels", tag, whole("Access"));
  },
});

// Nothing paired and no Dia; and another integration nothing uses. Each Disconnect is refused, so both modes find it.
await scene({
  seed: (hub, studio) => {
    connect(hub, "your-browser", studio);
    connect(hub, "ocrmypdf", studio);
  },
  draw: async (app, tag) => {
    await settings(app, "Your Browser", "your-browser");
    await shot(app, "unpaired", tag, `/None paired yet/.test(${SEC("Profiles")}) && /Pair browser/.test(${SEC("Health")}) && !document.querySelector('section[data-sec-name="Profiles"] button')`);
    for (const [id, title, state, says] of [["your-browser", "Your Browser", "bare", /This disconnects Your Browser on Studio server, /], ["ocrmypdf", "Searchable PDFs", "shared", /This removes it from Studio server\./]]) {
      const k = rows(app.hub, "integration_connection").find((x) => x.integration_id === id);
      await app.run(`(globalThis.__wbRefuse["integration.disconnect"] = { connection: ${J(k.id)} }, true)`);
      await settings(app, title, id);
      await pressed(app, ".us-page", new RegExp(`^(Disconnect|Remove) ${title}$`));
      await shot(app, `confirm-${state}`, tag, `new RegExp(${J(says.source)}).test(${DIALOG}) && /Nothing uses it now/.test(${DIALOG}) && !/The extension stays/.test(${DIALOG})`);
      await pressed(app, "[role=dialog], [role=alertdialog]", /^(Disconnect|Remove)$/);
      await shot(app, `refused-${state}`, tag, `/Nothing uses it now/.test(${DIALOG}) && /The hub refused it \\(e2e\\)\\.(?!\\.)/.test(${DIALOG})`);
      await pressed(app, "[role=dialog], [role=alertdialog]", /^Cancel$/);
      await app.until(`!${DIALOG}`, 10_000);
    }
  },
});

// The same two while a project and Personal & Home use them: what stops is listed, and why it was refused is under it.
await scene({
  seed: (hub, studio) => {
    connect(hub, "your-browser", studio);
    chrome(hub, studio);
    signIn(hub);
    connect(hub, "ocrmypdf", studio);
    for (const integration_id of ["your-browser", "ocrmypdf"])
      for (const place of [{ kind: "home" }, { kind: "project", project: projectOf(hub).id }]) cmd(hub, "integration.set_access", { place, integration_id, all_profiles: true, max_capability_tier: "standard", profiles: [] });
  },
  draw: async (app, tag) => {
    for (const [id, title, state, says] of [["your-browser", "Your Browser", "stops", /This disconnects Chrome on Studio server, /], ["ocrmypdf", "Searchable PDFs", "remove-stops", /This removes it from Studio server\./]]) {
      const k = rows(app.hub, "integration_connection").find((x) => x.integration_id === id);
      await app.run(`(globalThis.__wbRefuse["integration.disconnect"] = { connection: ${J(k.id)} }, true)`);
      await settings(app, title, id);
      await pressed(app, ".us-page", new RegExp(`^(Disconnect|Remove) ${title}$`));
      await shot(app, state === "stops" ? "confirm-stops" : state, tag, `new RegExp(${J(says.source)}).test(${DIALOG}) && !!document.querySelector('.u-confirm .us-stops')`);
      await pressed(app, "[role=dialog], [role=alertdialog]", /^(Disconnect|Remove)$/);
      await shot(app, `refused-${state}`, tag, `!!document.querySelector('.u-confirm .us-stops + .u-note.fault') && /The hub refused it \\(e2e\\)\\.(?!\\.)/.test(${DIALOG})`);
      await pressed(app, "[role=dialog], [role=alertdialog]", /^Cancel$/);
      await app.until(`!${DIALOG}`, 10_000);
    }
  },
});

// Every project given Chrome at one level and Dia at another: alike, so one row for them.
await scene({
  seed: (hub, studio) => {
    connect(hub, "your-browser", studio);
    chrome(hub, studio);
    connect(hub, "dia", studio);
    dia(hub, studio);
    signIn(hub);
    for (const name of ["Client 01", "Client 02", "Client 03"]) cmd(hub, "project.create", { name });
    for (const p of rows(hub, "project").filter((x) => !x.archived))
      for (const [integration_id, max_capability_tier] of [["your-browser", "standard"], ["dia", "read_only"]]) cmd(hub, "integration.set_access", { place: { kind: "project", project: p.id }, integration_id, all_profiles: true, max_capability_tier, profiles: [] });
  },
  draw: async (app, tag) => {
    await settings(app, "Your Browser", "your-browser");
    await app.until(`!!document.querySelector('.um-int-acc-g')`, 15_000);
    await toMiddle(app, 'section[data-sec-name="Access"]');
    await shot(app, "access-folded", tag, `(() => { const g = document.querySelector('.um-int-acc-g'); return /Chrome, standard; Dia, read-only/.test(g?.innerText ?? '') && !g.querySelector('.us-row-v'); })()`);
  },
});

// A Mac renamed after Dia was allowed on it.
await scene({
  seed: (hub, studio) => {
    connect(hub, "dia", studio);
    dia(hub, studio);
    signIn(hub);
    cmd(hub, "node.rename", { node: studio.id, name: "Editing Mac" });
  },
  draw: async (app, tag) => {
    await settings(app, "Dia", "dia", "dia");
    await shot(app, "dia-renamed", tag, `/Machine\\s+Editing Mac/.test(${SEC("Permission")}) && !/Account|Studio server/.test(${SEC("Permission")})`);
  },
});

/** iMessage connected on each of `on`, its profile named after the machine, as its sheet makes it. */
const imessage = (hub, ...on) => {
  connect(hub, "imessage", on[0]);
  on.forEach((n, i) => cmd(hub, "integration.profile_add", { integration_id: "imessage", name: n.name, slug: `mac-${i + 1}`, account_label: `iMessage on ${n.name}`, node: n.id, capability_tier: "read_only" }));
  const { refused } = signInSeeded(HUB, hub, (p) => p.integration_id === "imessage");
  if (refused.length) missed.push(`sign in: ${J(refused).slice(0, 250)}`);
};

// iMessage and Chrome on a Mac renamed since.
await scene({
  seed: (hub, studio) => {
    imessage(hub, studio);
    connect(hub, "your-browser", studio);
    chrome(hub, studio);
    signIn(hub);
    for (const integration_id of ["imessage", "your-browser"]) {
      const p = rows(hub, "integration_profile").find((x) => x.integration_id === integration_id);
      cmd(hub, "integration.set_access", { place: { kind: "home" }, integration_id, all_profiles: false, max_capability_tier: p.capability_tier, profiles: [{ profile: p.id, max_capability_tier: p.capability_tier }] });
    }
    cmd(hub, "node.rename", { node: studio.id, name: "Editing Mac" });
  },
  draw: async (app, tag) => {
    const stale = `/Studio server/.test(document.querySelector('.us-page')?.innerText ?? '')`;
    await settings(app, "iMessage", "imessage");
    await app.until(`!!document.querySelector('section[data-sec-name="Profiles"]')`, 15_000);
    await toMiddle(app, 'section[data-sec-name="Profiles"]');
    await shot(app, "imessage-renamed", tag, `/Editing Mac/.test(${SEC("Profiles")}) && !${stale}`);
    const access = async (name, says) => {
      await pressed(app, 'section[data-sec-name="Access"]', /Personal & Home/);
      await shot(app, name, tag, `${says}.test(${SHEET}?.innerText ?? '') && !/Studio server/.test(${SHEET}?.innerText ?? '')`);
      await closeSheet(app);
    };
    await access("imessage-access-renamed", "/Editing Mac\\s+iMessage on Editing Mac/");
    await settings(app, "Editing Mac", "imessage", "mac-1");
    await shot(app, "imessage-profile-renamed", tag, `/Machine\\s+Editing Mac/.test(${SEC("Permission")}) && !${stale}`);
    await settings(app, "Your Browser", "your-browser");
    await app.until(`!!document.querySelector('section[data-sec-name="Access"]')`, 15_000);
    await access("browser-access-renamed", "/Chrome\\s+Chrome on Editing Mac/");
  },
});

// Another integration's Disconnect, and a profile's Remove, cancelled while they ran and refused then.
await scene({
  also: `Second Mac|${MAC_OS}`,
  seed: (hub, studio, second) => imessage(hub, studio, second),
  draw: async (app, tag) => {
    for (const [title, button, ok, call, name, text, ...path] of [
      ["iMessage", "Disconnect iMessage", /^Disconnect$/, "integration.disconnect", "leave", "iMessage did not disconnect.", "imessage"],
      ["Second Mac", "Remove profile", /^Remove$/, "integration.profile_remove", "remove", "The Second Mac profile was not removed.", "imessage", "mac-2"],
    ]) {
      await settings(app, title, ...path);
      await app.run(`(globalThis.__wbFail[${J(call)}] = "The hub refused it (e2e).", globalThis.__wbHold = { ${J(call)}: true }, true)`);
      await pressed(app, ".us-page", new RegExp(`^${button}$`));
      await app.until(`!!${DIALOG}`, 15_000);
      await wait(900);
      await pressed(app, "[role=dialog], [role=alertdialog]", ok);
      await app.until(`globalThis.__wbSent.some((s) => s.name === ${J(call)})`, 15_000);
      await pressed(app, "[role=dialog], [role=alertdialog]", /^Cancel$/);
      await app.until(`!${DIALOG}`, 10_000);
      await app.run(`(globalThis.__wbHold = {}, globalThis.__wbRelease())`);
      await shot(app, `${name}-closed`, tag, `(document.querySelector('.u-toast-item:not([data-leaving])')?.innerText ?? '').replace(/\\s+/g, ' ').includes(${J(`${text} The hub refused it (e2e).`)}) && !${DIALOG}`);
      await pressed(app, ".us-page", new RegExp(`^${button}$`));
      await shot(app, `${name}-reopened`, tag, `/The hub refused it \\(e2e\\)\\./.test(${DIALOG}) && !document.querySelector('.u-toast-item:not([data-leaving])')`);
      await pressed(app, "[role=dialog], [role=alertdialog]", /^Cancel$/);
      await app.until(`!${DIALOG}`, 10_000);
    }
  },
});

// Your Browser connected with no browser paired yet, beside a Dia.
await scene({
  seed: (hub, studio) => {
    connect(hub, "your-browser", studio);
    connect(hub, "dia", studio);
    dia(hub, studio);
    signIn(hub);
  },
  draw: async (app, tag) => {
    await settings(app, "Your Browser", "your-browser");
    await shot(app, "unpaired-dia", tag, `/Pair browser/.test(${SEC("Health")}) && /Dia/.test(${SEC("Profiles")}) && ![...document.querySelectorAll('section[data-sec-name="Profiles"] button')].some((b) => /Add browser/.test(b.textContent + b.ariaLabel))`);
    await app.until(`!!document.querySelector('section[data-sec-name="Runs on"] [role=switch]')`, 15_000);
    await toMiddle(app, 'section[data-sec-name="Runs on"]');
    await shot(app, "runs-on-bare", tag, `/^\\s*Runs on\\s+Other browsers/i.test(${SEC("Runs on")})`);
    await pressed(app, 'section[data-sec-name="Access"]', /Personal & Home/);
    await app.until(`/Your Browser in/.test(${SHEET}?.innerText ?? '')`, 15_000);
    await app.run(`(() => { const s = ${SHEET}.querySelector('[role=switch]'); if (s?.getAttribute('aria-checked') === 'true') s.click(); return true; })()`);
    await shot(app, "access-bare", tag, `/Other browsers\\s+None paired yet/.test(${SHEET}?.innerText ?? '')`);
  },
});

// Disconnect refused for Dia after Chrome's went through: the last thing done in each workspace, so one mode a view.
for (const [mode, word] of MODES) {
  await scene({
    seed: (hub, studio) => {
      connect(hub, "your-browser", studio);
      chrome(hub, studio);
      connect(hub, "dia", studio);
      dia(hub, studio);
      signIn(hub);
    },
    draw: async (app, tag) => {
      if (!tag.endsWith(word)) return;
      const k = rows(app.hub, "integration_connection").find((x) => x.integration_id === "dia");
      await app.run(`(globalThis.__wbRefuse["integration.disconnect"] = { connection: ${J(k.id)} }, true)`);
      await settings(app, "Your Browser", "your-browser");
      await pressed(app, ".us-page", /^Disconnect Your Browser$/);
      await app.until(`/This disconnects Chrome and Dia/.test(${DIALOG})`, 15_000);
      // A phone's dialog slides in: pressed once it stands.
      await wait(900);
      await pressed(app, "[role=dialog], [role=alertdialog]", /^Disconnect$/);
      await shot(app, "stopped", tag, `/Dia is still connected/.test(${DIALOG})`);
    },
  });
}

// The same, cancelled while Chrome's was on its way: the toast, then the dialog opened again.
for (const [, word] of MODES) {
  await scene({
    seed: (hub, studio) => {
      connect(hub, "your-browser", studio);
      chrome(hub, studio);
      connect(hub, "dia", studio);
      dia(hub, studio);
      signIn(hub);
    },
    draw: async (app, tag) => {
      if (!tag.endsWith(word)) return;
      const k = rows(app.hub, "integration_connection").find((x) => x.integration_id === "dia");
      await app.run(`(globalThis.__wbRefuse["integration.disconnect"] = { connection: ${J(k.id)} }, globalThis.__wbFail["integration.profile_secret_clear"] = "Studio server is not connected", globalThis.__wbHold = { "integration.disconnect": true }, true)`);
      await settings(app, "Your Browser", "your-browser");
      await pressed(app, ".us-page", /^Disconnect Your Browser$/);
      await app.until(`/This disconnects Chrome and Dia/.test(${DIALOG})`, 15_000);
      await wait(900);
      await pressed(app, "[role=dialog], [role=alertdialog]", /^Disconnect$/);
      await app.until(`globalThis.__wbSent.some((s) => s.name === "integration.disconnect")`, 15_000);
      await pressed(app, "[role=dialog], [role=alertdialog]", /^Cancel$/);
      await app.until(`!${DIALOG}`, 10_000);
      await app.run(`(globalThis.__wbHold = {}, globalThis.__wbRelease())`);
      await shot(app, "refused-closed", tag, `(() => { const c = document.querySelector('.u-toast-item:not([data-leaving])'); return /Dia is still connected[^]*The hub refused it/.test(c?.innerText ?? '') && [...c.querySelectorAll('.u-toast-t, .u-toast-s')].every((x) => x.scrollHeight <= x.clientHeight + 1); })() && !${DIALOG}`);
      await pressed(app, ".us-page", /^Disconnect Your Browser$/);
      await shot(app, "reopened", tag, `/Dia is still connected[^]*The hub refused it/.test(${DIALOG})`);
    },
  });
}

// The same, but the page left while Chrome's was on its way: the toast is all that says it, back on the page too.
for (const [, word] of MODES) {
  await scene({
    seed: (hub, studio) => {
      connect(hub, "your-browser", studio);
      chrome(hub, studio);
      connect(hub, "dia", studio);
      dia(hub, studio);
      signIn(hub);
    },
    draw: async (app, tag) => {
      if (!tag.endsWith(word)) return;
      const k = rows(app.hub, "integration_connection").find((x) => x.integration_id === "dia");
      await app.run(`(globalThis.__wbRefuse["integration.disconnect"] = { connection: ${J(k.id)} }, globalThis.__wbFail["integration.profile_secret_clear"] = "Studio server is not connected", globalThis.__wbHold = { "integration.disconnect": true }, true)`);
      await settings(app, "Your Browser", "your-browser");
      await pressed(app, ".us-page", /^Disconnect Your Browser$/);
      await app.until(`/This disconnects Chrome and Dia/.test(${DIALOG})`, 15_000);
      await wait(900);
      await pressed(app, "[role=dialog], [role=alertdialog]", /^Disconnect$/);
      await app.until(`globalThis.__wbSent.some((s) => s.name === "integration.disconnect")`, 15_000);
      await settings(app, "Integrations");
      await app.run(`(globalThis.__wbHold = {}, globalThis.__wbRelease())`);
      const toasted = `/Dia is still connected[^]*Chrome's sign-in is still on[^]*The hub refused it/.test(document.querySelector('.u-toast-item:not([data-leaving])')?.innerText ?? '')`;
      await shot(app, "refused-left", tag, `${toasted} && !${DIALOG}`);
      await settings(app, "Your Browser", "your-browser");
      await pressed(app, ".us-page", /^Disconnect Your Browser$/);
      await shot(app, "left-back", tag, `${toasted} && /This disconnects Dia on/.test(${DIALOG})`);
    },
  });
}

writeFileSync(join(out, "notes.json"), J({ taken, missed }, null, 2));
console.log(`shots: ${taken.length} taken, ${missed.length} not as asked`);
for (const m of missed) console.log(`  ${m}`);
process.exitCode = missed.length ? 1 : 0;
