// A sign-in's return caught on the member's own machine (`feat:oauth_loopback_capture`), in the built app on a real hub
// told to offer it, for the UI quality gate's Layer 3: desktop 1440x900 with a mouse, tablet 834x1194 and phone 390x844
// with a finger, Ink and Paper. Each picture is checked as it is taken; exits 1 when one is not as asked.
//
// Codex's own page of Models (the hub's real `account.sign_in` and `account.finish_sign_in`: its address, its state, its
// refusals; nothing is ever sent to a provider, as the one return handed over says the member declined):
//   acc-idle       a phone's or tablet's app, its page not pressed yet
//   acc-listening  this device listens on 1455         acc-late       "Not working?" beside it, a minute on
//   acc-help       that pressed: the link pasted       acc-help-miss  another site's link pasted there
//   acc-help-refused  the hub's own refusal of one
//   acc-finishing  its return is with the hub          acc-refused    the return said access_denied
//   acc-timeout    its time ran out                    acc-closed     the page closed (a phone's or tablet's app)
//   acc-in-use     1455 taken here, no machine         acc-web        a browser, and no machine that listens
//   acc-off        a hub that does not offer it: as it was
// PagerDuty's sheet (its loopback address, 51130, with no line straight to the hub; the four sign-in calls answered in the page):
//   int-idle, int-listening, int-late, int-help, int-help-miss, int-finishing, int-refused, int-closed (a phone's or
//   tablet's app), int-in-use, int-none (a browser), int-machine (a machine of the member's listens, by the hub's word: a
//   desktop's alone), int-hub-help (a return to the hub), int-bounce-late, int-bounce-help (to the app's page), int-off
//   int-open, int-opened: its page held back by the browser (no fresh press, or WebKit), then pressed open
//   int-open-late, int-open-help, int-bounce-open-help: "Not working?" over a page never opened, and that pressed
//   int-none-open, int-in-use-open (a phone's or tablet's app): the same, where the link is to be pasted
// Google Analytics' sheet, a program put on its machine before its sign-in begins (the install held in the page):
//   setup-quick    just pressed                        setup-slow     the install proved slow
//   setup-done     the program there: its return waited for, in the same place
//   setup-open     in a browser, the install outlasting the press: its page is the member's to open
// The rebuilt setup guide's Connect, Codex open: onb-listening, onb-late, onb-help
//
// The minute before "Not working?" is not waited out: the page's own timers of 60 s are kept, and run as asked
// (`__oac.late()`), while no other device's finish is followed, which waits as long.
//
// The device's own bridge is stood in: `window.__PILL_DESKTOP__` on the desktop, and on a tablet and a phone the iOS app's
// (Capacitor's global and a `PillNative` that opens the page itself), with an iPad's and an iPhone's user agent.
//
//   CHROME=… node test/oauth-capture-shots.mjs [folder]    SHOTS_PRINT=<name prefixes>: printed small, as webp
//   SHOTS_WALKS=account,integration,program,onboarding    SHOTS_VIEWS=desktop,tablet,phone    those alone

import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { DEVICE } from "./oauth-capture-device.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const out = resolve(process.argv[2] ?? "/tmp/oauth-capture-shots");
mkdirSync(out, { recursive: true });
const J = JSON.stringify;
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const PRINT = (process.env.SHOTS_PRINT ?? "").split(",").filter(Boolean);
const taken = [];
const missed = [];
const printed = [];

/** What a waiting sign-in shows, read off the page. */
const FACTS = `(() => {
  const root = document.querySelector('.u-sheet') ?? document.querySelector('.onb') ?? document.querySelector('.us-page');
  const seen = (e) => !!e && e.getClientRects().length > 0 && getComputedStyle(e).visibility !== 'hidden';
  const field = [...(root?.querySelectorAll('input') ?? [])].filter(seen);
  const chip = root?.querySelector('.oac .u-chip');
  const boxed = [...(root?.querySelectorAll('.oac, .oac *') ?? [])].filter((e) => !e.closest('.u-spin') && !e.closest('.fld, .u-field') && parseFloat(getComputedStyle(e).borderTopWidth) > 0 && !/^rgba\\(.*, 0\\)$|^transparent$/.test(getComputedStyle(e).borderTopColor)).map((e) => e.className);
  const small = matchMedia('(pointer: coarse)').matches ? [...(root?.querySelectorAll('.oac button, .oac a.btn, .oac-f summary, .um-int-steps button, .um-int-steps input, .u-sheet-f button') ?? [])].filter(seen).filter((e) => e.getBoundingClientRect().height < 43.5).map((e) => e.textContent.trim() || e.tagName) : [];
  return {
    text: (root?.innerText ?? '').replace(/\\s+/g, ' '),
    chip: chip?.textContent.trim() ?? '', round: chip ? parseFloat(getComputedStyle(chip).borderTopLeftRadius) >= chip.getBoundingClientRect().height / 2 : true,
    paste: field.some((f) => /Starts with|Paste the (address|link)/.test(f.placeholder)),
    // A fold's line is pressed as a button is.
    buttons: [...(root?.querySelectorAll('button, a.btn, summary') ?? [])].filter(seen).map((b) => b.textContent.trim()).filter(Boolean),
    boxed, small, sideways: document.documentElement.scrollWidth - innerWidth,
  };
})()`;

async function shot(app, name, tag, want, no = []) {
  const file = `${name}-${tag}.png`;
  const wrong = (f) => {
    const bad = [];
    for (const k of ["chip", "paste"]) if (k in want && f[k] !== want[k]) bad.push(`${k} ${J(f[k])}, not ${J(want[k])}`);
    for (const w of want.says ?? []) if (!f.text.includes(w)) bad.push(`missing "${w}"`);
    for (const w of no) if (f.text.includes(w)) bad.push(`says "${w}"`);
    for (const b of want.buttons ?? []) if (!f.buttons.includes(b)) bad.push(`no "${b}"`);
    for (const b of want.without ?? []) if (f.buttons.includes(b)) bad.push(`has "${b}"`);
    if (!f.round) bad.push("the chip is no pill");
    if (f.boxed.length) bad.push(`boxed: ${f.boxed.join(" | ")}`);
    if (f.small.length) bad.push(`under 44px: ${f.small.join(" | ")}`);
    if (f.sideways > 0) bad.push(`sideways ${f.sideways}px`);
    return bad;
  };
  let f;
  for (let i = 0; i < 60; i++) {
    f = await app.run(FACTS);
    if (!wrong(f).length) break;
    await wait(200);
  }
  await wait(350);
  const g = await app.send("Page.captureScreenshot", { format: "png" });
  writeFileSync(join(out, file), Buffer.from(g.data, "base64"));
  taken.push(file);
  if (PRINT.some((p) => file.startsWith(p))) {
    const w = await app.send("Page.captureScreenshot", { format: "webp", quality: 55 });
    printed.push(`===SHOT_BEGIN:${file}===\n${w.data}\n===SHOT_END:${file}===`);
  }
  // As it stood in the picture, not as it did before it: what goes by itself is no picture of it.
  f = await app.run(FACTS);
  const bad = wrong(f);
  console.log(`${file}: ${bad.length ? `FAIL ${bad.join("; ")}\n  it said: ${f.text.slice(0, 700)}` : "ok"}`);
  if (bad.length) missed.push(file);
}
const check = (tag, what, ok, saw) => {
  console.log(`${tag}: ${what}: ${ok ? "ok" : `FAIL ${J(saw)}`}`);
  if (!ok) missed.push(`${tag}: ${what}`);
};

const COPY = "After you approve, the page may not load.";
/** Pressed as a person presses (`userGesture`). Not `fresh`, a script's bare click(): the browser holds a page back after it. */
const press = async (app, re, fresh = true) => {
  const expression = `(() => { const root = document.querySelector('.u-sheet') ?? document.querySelector('.onb') ?? document.querySelector('.us-page'); const b = [...(root?.querySelectorAll('button, summary, a.btn') ?? [])].filter((b) => b.getClientRects().length && !b.disabled && ${re}.test(b.textContent.trim())).at(-1); if (!b) return false; b.scrollIntoView({ block: 'center' }); b.click(); return true; })()`;
  if (re === "/^Stop waiting$/") await wait(600); // past the other half of a double press
  for (const by = Date.now() + 15_000; ; await wait(100)) {
    if ((await app.send("Runtime.evaluate", { expression, returnByValue: true, userGesture: fresh })).result?.value) return;
    if (Date.now() > by) throw new Error(`nothing to press: ${re}`);
  }
};
const open = async (app, mode, hash, q = "") => {
  await app.send("Page.navigate", { url: "about:blank" });
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/?mode=${mode}${q}#/` });
  await app.until(`typeof __pill !== 'undefined' && __pill.the().status.caughtUp === true && document.documentElement.dataset.mode === '${mode}' && !!document.querySelector('.col, .main')`, 40_000);
  if (hash) {
    await app.run(`(location.hash = ${J(hash)}, true)`);
    await app.until("!!document.querySelector('.us-page #us-t')?.textContent", 20_000);
  }
  await wait(500);
};
/** How far Cancel's start edge is from the row's over it. */
const CANCEL_OFF = "(() => { const at = (q) => document.querySelector(q)?.getBoundingClientRect().left ?? NaN; return Math.abs(at('.oac-f > .stfa > .btn') - at('.oac-go')); })()";
/** Where every part of the waiting sign-in stands, but what turns and the site, which "Not working?" takes the place of. */
const BOXES = "JSON.stringify([...document.querySelectorAll('.oac, .oac *, .oac-f, .oac-f > *')].filter((e) => !e.closest('.u-spin, .um-int-paste-at')).map((e) => { const r = e.getBoundingClientRect(); return [r.x, r.y, r.width, r.height].map((v) => Math.round(v * 10) / 10); }))";
/** The help's three buttons, the box each takes and what is painted of it: the same wherever it opens. As Settings has them, by screen. */
const HELP_BUTTONS = "JSON.stringify([...document.querySelectorAll('.oac-help .u-btn')].map((b) => { const s = getComputedStyle(b); const r = b.getBoundingClientRect(), n = (v) => Math.round(v * 10) / 10; return [b.textContent.trim(), n(r.width), n(r.height), n(r.height - (s.backgroundClip === 'padding-box' ? parseFloat(s.borderTopWidth) + parseFloat(s.borderBottomWidth) : 0)), s.fontWeight, s.fontSize, s.paddingInlineStart, s.borderTopLeftRadius]; }))";
const helpButtons = new Map();
const FOCUS = "(() => { const a = document.activeElement; return a?.matches('input') ? 'field' : a?.getAttribute('aria-label') || a?.textContent.trim().slice(0, 40); })()";
const key = async (app, name, code, text) => {
  const k = { key: name, code: name, windowsVirtualKeyCode: code, nativeVirtualKeyCode: code };
  await app.send("Input.dispatchKeyEvent", { type: text ? "keyDown" : "rawKeyDown", ...k, ...(text ? { text } : {}) });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", ...k });
};
/** A minute goes by: "Not working?" comes, and nothing moves for it. */
async function late(app, name, tag) {
  const was = await app.run(BOXES);
  check(`${name}-${tag}`, "no help offered yet", !(await app.run(`${FACTS}.buttons.includes('Not working?')`)), null);
  await app.run("__oac.late()");
  await waitsFor(app, `${FACTS}.buttons.includes('Not working?')`);
  const now = await app.run(BOXES);
  check(`${name}-${tag}`, "nothing moved as Not working? came", now === was, [was, now]);
}
/** The link typed into the help's field, in place of what is there. */
async function type(app, text) {
  await app.run("(() => { const i = document.querySelector('.u-sheet .um-int-steps input'); i.focus(); i.select(); return true; })()");
  await app.send("Input.insertText", { text });
}
/** Every way out of the help but the page left: back to waiting, the sign-in alive, the focus on what opened it. */
async function waysOut(app, name, tag, is, helpGone) {
  const outs = {
    Escape: () => key(app, "Escape", 27),
    Close: () => app.run("(document.querySelector('.u-sheet .u-sheet-x').click(), true)"),
    "Keep waiting": () => press(app, "/^Keep waiting$/"),
    "the backdrop": async () => {
      for (const t of ["mousePressed", "mouseReleased"]) await app.send("Input.dispatchMouseEvent", { type: t, x: 4, y: 4, button: "left", clickCount: 1 });
    },
  };
  for (const [how, go] of Object.entries(outs)) {
    if (!(await app.run(is))) await press(app, "/^Not working\\?$/");
    await waitsFor(app, is);
    await wait(250);
    await type(app, "http://localhost:1/x");
    await go();
    const back = await waitsFor(app, `${helpGone} && ${FACTS}.buttons.includes('Not working?')`);
    await wait(250);
    const s = await app.run(`({ open: __oac.open().length, ends: __oac.cmds.filter(([n]) => /cancel/.test(n)).length, focus: ${FOCUS} })`);
    check(`${name}-${tag}`, `${how} goes back to waiting and ends nothing`, back && s.open === 1 && s.ends === 0, { back, ...s });
    check(`${name}-${tag}`, `${how} gives the focus back`, s.focus === "Not working?", s.focus);
  }
}
const waitsFor = (app, js) => app.until(js, 8_000).then(() => true, () => false);

async function account(app, tag, mode, offered, finger) {
  const at = "#/settings/models/codex";
  // Codex on its Account side, as a member puts it there: the seed's API provider lists it, so it starts on API.
  execFileSync(HUB, ["cmd", "harness.set_auth", J({ harness: "codex", mode: "account" }), "--data", app.hub], { stdio: "ignore" });
  const reset = async (q) => {
    try {
      execFileSync(HUB, ["cmd", "account.remove", J({ account: "codex" }), "--data", app.hub], { stdio: "ignore" });
    } catch {
      // None there yet.
    }
    await open(app, mode, at, q);
  };
  await reset("");
  if (!offered) {
    await press(app, "/^Sign in$/");
    await shot(app, "acc-off", tag, { chip: "", paste: true, buttons: ["Open the sign-in page", "Cancel", "Sign in"] }, ["Auto-capture", "Paste URL manually"]);
    const s = await app.run("({ starts: __oac.starts.length, ports: __oac.cmds.filter(([n]) => n === 'account.sign_in').map(([, a]) => a.redirect_port ?? null) })");
    check(`acc-off-${tag}`, "the device is asked nothing and no port is named", s.starts === 0 && J(s.ports) === "[null]", s);
    return;
  }
  /** Listening: from the start on a desktop, from the press of its page in a phone's app. */
  const listens = async () => {
    await press(app, "/^Sign in$/");
    if (finger) {
      await waitsFor(app, `${FACTS}.buttons.includes('Open the sign-in page')`);
      await press(app, "/^Open the sign-in page$/");
    }
    if (!(await waitsFor(app, "__oac.open().length === 1"))) throw new Error("nothing listens");
  };
  const GONE = ["Auto-capture", "Paste URL", "Finishes automatically", "Paste address", "Not signed in", "Not finished", "Port 1455"];
  // How it stands is said by the panel, never beside the account's name as well.
  const QUIET = [...GONE, "Finish signing in"];
  const HELP = ["Paste the link instead", "Approve the sign-in in your browser.", "Copy the link from the address bar of the page you land on.", "It's fine if that page doesn't load.", "Paste it here."];
  const sent = "__oac.cmds.filter(([n]) => n === 'account.finish_sign_in').length";
  if (finger) {
    await press(app, "/^Sign in$/");
    await shot(app, "acc-idle", tag, { chip: "", paste: false, says: ["Finish signing in"], buttons: ["Open the sign-in page", "Cancel"], without: ["Sign in", "Not working?"] }, [...GONE, "Waiting for sign-in"]);
    check(`acc-${tag}`, "nothing is held before the page is pressed", (await app.run("__oac.starts.length")) === 0, null);
    await reset("");
  }
  await listens();
  await shot(app, "acc-listening", tag, { chip: "", paste: false, says: ["Waiting for sign-in"], buttons: ["Open the sign-in page", "Cancel", "Use a token or auth file"], without: ["Sign in", "Not working?"] }, QUIET);
  const off = await app.run(CANCEL_OFF);
  check(`acc-${tag}`, "Cancel is on the form's own edge", off < 1, off);
  const open1 = await app.run("({ open: __oac.open(), windows: __oac.windows, ports: __oac.cmds.filter(([n]) => n === 'account.sign_in').map(([, a]) => a.redirect_port ?? null) })");
  check(`acc-${tag}`, "listening for the hub's own address and state, the start named 1455", open1.open.length === 1 && open1.open[0].path === "/auth/callback" && open1.open[0].state.length > 20 && J(open1.ports) === "[1455]", open1);
  check(`acc-${tag}`, finger ? "the page is the app's to open, once" : "the page is the browser's to open", finger ? !!open1.open[0]?.authorize_url && !open1.windows.length : !open1.open[0]?.authorize_url, open1);
  await late(app, "acc", tag);
  await shot(app, "acc-late", tag, { chip: "", paste: false, says: ["Waiting for sign-in"], buttons: ["Open the sign-in page", "Not working?", "Cancel"], without: ["Sign in"] }, QUIET);
  await press(app, "/^Not working\\?$/");
  await shot(app, "acc-help", tag, { paste: true, says: HELP, buttons: ["Open the page again", "Keep waiting", "Finish"] }, GONE);
  helpButtons.set(tag, await app.run(HELP_BUTTONS));
  const focus = await app.run(FOCUS);
  check(`acc-${tag}`, "the help opens on its field, or on Close where a keyboard would cover it", focus === (tag.startsWith("phone") ? "Close" : "field"), focus);
  await press(app, "/^Finish$/");
  check(`acc-${tag}`, "nothing pasted is said at once", await waitsFor(app, `${FACTS}.text.includes('Paste the link first.')`), null);
  await type(app, "https://auth.openai.com/oauth/authorize?state=x");
  await key(app, "Enter", 13, "\r");
  await shot(app, "acc-help-miss", tag, { paste: true, says: [...HELP, "That's a different link. It should start with localhost:1455."], buttons: ["Finish"] }, GONE);
  // Cut short before its code: kept from the hub, which would take it for the account's token.
  await type(app, "localhost:1455/auth/callback");
  await key(app, "Enter", 13, "\r");
  check(`acc-${tag}`, "a link cut short is said at once", await waitsFor(app, `${FACTS}.text.includes('That link is incomplete. Copy the whole link from the address bar.')`), null);
  check(`acc-${tag}`, "none of them was sent", (await app.run(sent)) === 0, null);
  await waysOut(app, "acc", tag, "!!document.querySelector('.u-sheet .um-int-steps')", "!document.querySelector('.u-sheet')");
  // The account's row synced again under the help (changed elsewhere): it stays, with what is typed.
  await press(app, "/^Not working\\?$/");
  await waitsFor(app, "!!document.querySelector('.u-sheet .um-int-steps')");
  await type(app, "http://localhost:1455/au");
  for (const billed_by_use of [true, false]) {
    execFileSync(HUB, ["cmd", "account.update", J({ account: "codex", billed_by_use }), "--data", app.hub], { stdio: "ignore" });
    await wait(500);
  }
  check(`acc-${tag}`, "the help and what is typed in it stay as the account is synced", (await app.run("document.querySelector('.u-sheet .um-int-steps input')?.value")) === "http://localhost:1455/au", null);
  // Another sign-in's return: the hub refuses it by its state, before any provider is asked. Said in the help alone.
  await type(app, "http://localhost:1455/auth/callback?code=c&state=another");
  await key(app, "Enter", 13, "\r");
  await shot(app, "acc-help-refused", tag, { paste: true, says: [...HELP, "That link is from a different sign-in. Open the page again, then paste the new link."], buttons: ["Open the page again", "Keep waiting", "Finish"] }, [...GONE, "state differs"]);
  check(`acc-${tag}`, "a refusal is said in the help alone, and the sign-in still waits", await app.run("!document.querySelector('.oac-f > .why') && __oac.open().length === 1"), null);
  await press(app, "/^Keep waiting$/");
  check(`acc-${tag}`, "gone back to waiting, nothing of it is left", await waitsFor(app, "!document.querySelector('.u-sheet') && !/from a different sign-in/.test(document.querySelector('.us-page').innerText)"), null);
  // The hub's no to one sent before the member went back to waiting is read by nobody, there or as it is opened again.
  const reopen = async () => {
    await press(app, "/^Not working\\?$/");
    await waitsFor(app, "!!document.querySelector('.u-sheet .um-int-steps')");
  };
  await app.run("(__oac.slow = 900, true)");
  await reopen();
  await type(app, "http://localhost:1455/auth/callback?code=c&state=another");
  await key(app, "Enter", 13, "\r");
  await press(app, "/^Keep waiting$/");
  await wait(1600);
  const leaked = await app.run("document.querySelector('.us-page').innerText.includes('different sign-in')");
  await reopen();
  check(`acc-${tag}`, "refused after Keep waiting: said nowhere", !leaked && !(await app.run(`${FACTS}.text.includes('different sign-in')`)), leaked);
  await app.run("(__oac.slow = 0, true)");
  await press(app, "/^Keep waiting$/");
  await waitsFor(app, "!document.querySelector('.u-sheet')");
  // Held on its way: Enter twice sends it once. Its return caught meanwhile closes the help by itself.
  await app.run("(__oac.hold = true)");
  const before = await app.run(sent);
  await press(app, "/^Not working\\?$/");
  await waitsFor(app, "!!document.querySelector('.u-sheet .um-int-steps')");
  await type(app, "http://localhost:1455/auth/callback?code=c&state=s");
  await key(app, "Enter", 13, "\r");
  await key(app, "Enter", 13, "\r");
  await wait(400);
  check(`acc-${tag}`, "Enter in the help sends one finish", (await app.run(sent)) === before + 1, [before, await app.run(sent)]);
  // Its return is with the hub: nothing more to press or paste.
  await app.run("(__oac.hold = true, __oac.end({ kind: 'caught', query: 'error=access_denied&state=$STATE' }))");
  check(`acc-${tag}`, "caught with the help open: it closes", await waitsFor(app, "!document.querySelector('.u-sheet')"), null);
  await shot(app, "acc-finishing", tag, { chip: "", paste: false, says: ["Signing in"], buttons: ["Cancel"], without: ["Open the sign-in page", "Sign in", "Try again", "Not working?"] }, [...QUIET, "Waiting for sign-in"]);
  await reset("");
  await listens();
  await app.run("__oac.end({ kind: 'timeout' })");
  await shot(app, "acc-timeout", tag, { chip: "Timed out", paste: false, buttons: ["Try again", "Use a token or auth file", "Cancel"], without: ["Open the sign-in page", "Sign in", "Not working?"] }, QUIET);
  await press(app, "/^Try again$/");
  check(`acc-${tag}`, "Try again starts a new one", await waitsFor(app, "__oac.cmds.filter(([n]) => n === 'account.sign_in').length === 2"), null);
  // The page left: the port is let go; back, it listens again, but in a phone's app, which waits for its page's press.
  await reset("");
  await listens();
  await app.run("(location.hash = '#/settings/usage', true)");
  check(`acc-${tag}`, "the page left, its port is let go", await waitsFor(app, "__oac.open().length === 0"), null);
  await app.run(`(location.hash = ${J(at)}, true)`);
  if (finger) await press(app, "/^Open the sign-in page$/");
  check(`acc-${tag}`, "back, it listens again", await waitsFor(app, "__oac.open().length === 1"), null);
  // The member said no at the provider: handed to the hub, which says so and trades nothing.
  await app.run("__oac.end({ kind: 'caught', query: 'error=access_denied&state=$STATE' })");
  await shot(app, "acc-refused", tag, { chip: "", paste: false, says: ["Sign-in cancelled"], buttons: ["Try again", "Use a token or auth file", "Cancel"], without: ["Open the sign-in page", "Sign in", "Not working?"] }, QUIET);
  await press(app, "/^Cancel$/");
  check(`acc-${tag}`, "called off, nothing listens", await waitsFor(app, "__oac.open().length === 0"), null);
  if (finger) {
    await reset("");
    await listens();
    await app.run("__oac.end({ kind: 'cancelled' })");
    await shot(app, "acc-closed", tag, { chip: "Page closed", paste: false, buttons: ["Open the sign-in page", "Not working?", "Cancel"], without: ["Sign in"] }, [...QUIET, "Waiting for sign-in"]);
    await press(app, "/^Not working\\?$/");
    check(`acc-${tag}`, "its page closed, the link can still be pasted", await waitsFor(app, "!!document.querySelector('.u-sheet .um-int-steps input')"), null);
  }
  // Taken here: the hub is asked, and says no machine of the member's can.
  await reset("");
  await app.run("(__oac.taken.push(1455), true)");
  await press(app, "/^Sign in$/");
  if (finger) await press(app, "/^Open the sign-in page$/");
  await shot(app, "acc-in-use", tag, { chip: "Port 1455 in use", paste: true, says: ["Finish signing in"], buttons: ["Open the sign-in page", "Sign in"], without: ["Not working?"] }, ["Waiting for sign-in"]);
  if (finger) check(`acc-${tag}`, "its page is opened in the browser instead", await waitsFor(app, "__oac.windows.length === 1"), null);
  // In a browser there is only the hub's word, heard over its own line.
  await reset("&nobridge");
  await press(app, "/^Sign in$/");
  await shot(app, "acc-web", tag, { chip: "", paste: true, says: ["Finish signing in"], without: ["Not working?"] }, [...GONE, "Waiting for sign-in"]);
  if (finger) return;
  // The page loaded again while a machine of the member's listens: the hub says so, and sends no page a second time.
  await open(app, mode, at, "&nobridge");
  await waitsFor(app, "!!document.querySelector('.oac-f')");
  await app.run("(__oac.hub({ account: 'codex', state: 'listening', port: 1455 }), true)");
  await waitsFor(app, `${FACTS}.text.includes('Waiting for sign-in')`);
  await app.run("__oac.late()");
  await press(app, "/^Not working\\?$/");
  await press(app, "/^Open the page again$/");
  const starts = "__oac.cmds.filter(([n]) => n === 'account.sign_in').length";
  check(`acc-${tag}`, "no page here to open again: a new sign-in is started, once", (await waitsFor(app, `${starts} === 1 && !document.querySelector('.u-sheet') && !!document.querySelector('.oac-go a.acx-go')`)) && (await app.run(starts)) === 1, await app.run(starts));
}

/** The setup guide's Connect (the rebuilt one, `onboarding_flow`): the same panel, Codex's row open. */
async function onboarding(app, tag, mode, offered, finger) {
  if (!offered) return;
  try {
    execFileSync(HUB, ["cmd", "account.remove", J({ account: "codex" }), "--data", app.hub], { stdio: "ignore" });
  } catch {
    // None there yet.
  }
  await open(app, mode, "");
  await app.run("(__pill.onboarding.open('harnesses'), true)");
  const row = `document.querySelector('.onb .onb-hr[data-harness=codex]')`;
  await app.until(`!!${row}`, 20_000);
  check(`onb-${tag}`, "the guide is the rebuilt one", await app.run("!!document.querySelector('.ofl .onb-hr')"), null);
  await app.run(`(() => { const b = ${row}.querySelector('.onb-hb'); if (b.getAttribute('aria-expanded') !== 'true') b.click(); return true; })()`);
  await app.until(`!!${row}.querySelector('.acx-acct')`, 8_000);
  await press(app, "/^Sign in with /");
  if (finger) {
    await waitsFor(app, `${FACTS}.buttons.includes('Open the sign-in page')`);
    await press(app, "/^Open the sign-in page$/");
  }
  await waitsFor(app, "__oac.open().length === 1");
  await app.run(`(${row}.scrollIntoView({ block: 'center' }), true)`);
  await shot(app, "onb-listening", tag, { chip: "", paste: false, says: ["Waiting for sign-in"], buttons: ["Open the sign-in page", "Cancel"], without: ["Not working?"] }, ["Auto-capture", "Paste URL", "Finish signing in"]);
  check(`onb-${tag}`, "its open card says nothing of it under the harness's name", !(await app.run(`${row}.querySelector('.onb-hb').innerText.includes('Waiting for you')`)), null);
  const off = await app.run(CANCEL_OFF);
  check(`onb-${tag}`, "Cancel is on the form's own edge", off < 1, off);
  if (tag.startsWith("phone")) check(`onb-${tag}`, "its page's button is as wide as its row", await app.run(`(() => { const b = ${row}.querySelector('.oac-go > .acx-go'); return Math.abs(b.getBoundingClientRect().width - b.parentElement.getBoundingClientRect().width) < 1; })()`), null);
  await late(app, "onb", tag);
  await app.run(`(${row}.scrollIntoView({ block: 'center' }), true)`);
  await shot(app, "onb-late", tag, { chip: "", paste: false, says: ["Waiting for sign-in"], buttons: ["Open the sign-in page", "Not working?", "Cancel"] }, ["Finish signing in"]);
  await press(app, "/^Not working\\?$/");
  await shot(app, "onb-help", tag, { paste: true, says: ["Paste the link instead"], buttons: ["Open the page again", "Keep waiting", "Finish"] });
  const [there, here] = [helpButtons.get(tag), await app.run(HELP_BUTTONS)];
  check(`onb-${tag}`, `the help's three buttons are as Settings draws them, ${here}`, JSON.parse(here).length === 3 && here === there, { there, here });
  await key(app, "Escape", 27);
  check(`onb-${tag}`, "Escape closes the help alone, never the guide under it", (await waitsFor(app, "!document.querySelector('.u-sheet')")) && (await app.run(`!!${row} && __oac.open().length === 1`)), null);
}

async function integration(app, tag, mode, offered, finger) {
  const rows = (kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", app.hub]).toString()).result.map((r) => r.row).filter((r) => r.integration_id === "pagerduty");
  const sheet = async (q = "") => {
    // As a member who never had it: nothing an earlier picture made is left. A sheet just stopped takes its own back at
    // the same time, so one gone meanwhile is no failure; one that stays is.
    const gone = (name, args) => {
      try {
        execFileSync(HUB, ["cmd", name, J(args), "--data", app.hub], { stdio: "ignore" });
      } catch {
        // Looked for again below.
      }
    };
    for (let i = 0; ; i++) {
      const [profiles, connections] = [rows("integration_profile"), rows("integration_connection")];
      if (!profiles.length && !connections.length) break;
      if (i === 25) throw new Error("PagerDuty could not be taken off");
      for (const p of profiles) gone("integration.profile_remove", { profile: p.id });
      for (const c of connections) gone("integration.disconnect", { connection: c.id });
      await wait(200);
    }
    await open(app, mode, "#/settings/integrations/pagerduty", q);
    await app.run(`__pill.integrations.openSetup(${J({ integration: "pagerduty" })})`);
    await app.until("!!document.querySelector('.u-sheet input')", 15_000);
    await wait(400);
  };
  const go = async (fresh = true) => {
    // A secret's sealed field is found by its own `data-k`, the client ID by its label.
    for (const [found, v] of [
      ["[...document.querySelectorAll('.u-sheet label')].filter((l) => l.textContent.trim().startsWith('Client ID')).map((l) => l.control ?? l.parentElement.querySelector('input'))[0]", "client-1"],
      ["document.querySelector('.u-sheet [data-k=client_secret] :is(.um-secret-in, input, textarea)')", "secret-1"],
    ]) {
      if (!(await app.run(`(() => { const i = ${found}; i?.scrollIntoView({ block: 'center' }); i?.focus(); return !!i; })()`))) throw new Error(`no field for ${v}`);
      await app.send("Input.insertText", { text: v });
      await wait(150);
    }
    // Typing counts as a press too, for seconds after: only once it has worn off does the browser hold a page back.
    if (!fresh) await app.until("!navigator.userActivation.isActive", 15_000);
    await press(app, offered ? "/^Connect PagerDuty$/" : "/^Continue to PagerDuty$/", fresh);
  };
  await sheet();
  if (!offered) {
    await shot(app, "int-idle-off", tag, { buttons: ["Continue to PagerDuty"], without: ["Connect PagerDuty"], says: ["then click Continue to PagerDuty"] });
    await go();
    await shot(app, "int-off", tag, { chip: "", paste: true, says: ["Waiting for you to approve in PagerDuty.", COPY], buttons: ["Finish"] }, ["Auto-capture"]);
    return;
  }
  await shot(app, "int-idle", tag, { buttons: ["Connect PagerDuty"], says: ["then click Connect PagerDuty"] }, ["Continue to PagerDuty"]);
  const GONE = ["Auto-capture", "Paste URL", "Finishes automatically", "Paste address", "Waiting for approval", "New PagerDuty profile"];
  /** The site it is approved on, at the end of the wait's line (oauth-capture-device.mjs's `authorize_url`). */
  const SITE = "auth.example.com";
  const HELP = ["Paste the link instead", "Approve the sign-in in your browser.", "Copy the link from the address bar of the page you land on.", "It's fine if that page doesn't load.", "Paste it here."];
  const turned = "!!document.querySelector('.u-sheet .um-int-steps input[placeholder^=\"Starts with\"]')";
  await go();
  await shot(app, "int-listening", tag, { chip: "", paste: false, says: ["Waiting for sign-in", SITE], buttons: ["Open the page again", "Stop waiting"], without: ["Finish", "Not working?"] }, [...GONE, COPY]);
  check(`int-${tag}`, "nothing listened for has to be pressed", await app.run("!document.querySelector('.u-sheet .u-sheet-f .u-btn.pri') && document.querySelectorAll('.u-sheet .oac [role=status], .u-sheet .oac[role=status]').length === 1"), null);
  await late(app, "int", tag);
  // "Not working?" comes where the site stood.
  await shot(app, "int-late", tag, { chip: "", paste: false, says: ["Connect PagerDuty", "Waiting for sign-in"], buttons: ["Not working?", "Open the page again", "Stop waiting"], without: ["Finish"] }, [...GONE, COPY, SITE]);
  await press(app, "/^Not working\\?$/");
  await shot(app, "int-help", tag, { paste: true, says: HELP, buttons: ["Open the page again", "Keep waiting", "Finish"], without: ["Stop waiting", "Not working?"] }, [...GONE, "Connect PagerDuty", "Waiting for sign-in"]);
  const focus = await app.run(FOCUS);
  check(`int-${tag}`, "the help opens on its field, or on Close where a keyboard would cover it", focus === (tag.startsWith("phone") ? "Close" : "field"), focus);
  check(`int-${tag}`, "one sheet, never a second over it", (await app.run("document.querySelectorAll('.u-sheet').length")) === 1, null);
  await type(app, "https://app.pagerduty.com/oauth?x=1");
  await key(app, "Enter", 13, "\r");
  await shot(app, "int-help-miss", tag, { paste: true, says: [...HELP, "That's a different link. It should start with localhost:51130."], buttons: ["Finish"] }, GONE);
  await waysOut(app, "int", tag, turned, `!${turned}`);
  // The page left under the help: the sheet goes whole, and the sign-in with it.
  await press(app, "/^Not working\\?$/");
  await waitsFor(app, turned);
  await app.run("(location.hash = '#/settings/usage', true)");
  check(`int-${tag}`, "the page left, the sheet and the sign-in go", await waitsFor(app, "!document.querySelector('.u-sheet') && __oac.open().length === 0"), null);
  await sheet();
  await go();
  await waitsFor(app, "__oac.open().some((c) => c.state === 'shots')");
  await press(app, "/^Stop waiting$/");
  check(`int-${tag}`, "stopped, its port is let go", await waitsFor(app, "__oac.open().length === 0"), null);
  await sheet();
  await go();
  await waitsFor(app, "__oac.open().some((c) => c.state === 'shots')");
  await app.run("(__oac.late(), true)");
  await press(app, "/^Not working\\?$/");
  await waitsFor(app, turned);
  await app.run("(__oac.hold = true, __oac.end({ kind: 'caught', query: 'code=c&state=$STATE' }))");
  check(`int-${tag}`, "caught with the help open: it goes", await waitsFor(app, `!${turned}`), null);
  await shot(app, "int-finishing", tag, { chip: "", paste: false, says: ["Connecting to PagerDuty"], buttons: ["Stop waiting"], without: ["Finish", "Open the page again", "Not working?"] }, [...GONE, "Waiting for sign-in", "Signing in"]);
  await sheet();
  await app.run("(__oac.refuse = 'the authorization server refused the sign-in: access_denied', true)");
  await go();
  await waitsFor(app, "__oac.open().some((c) => c.state === 'shots')");
  await app.run("__oac.end({ kind: 'caught', query: 'error=access_denied&state=$STATE' })");
  await shot(app, "int-refused", tag, { chip: "", paste: false, says: ["The sign-in was not approved."], buttons: ["Try again"], without: ["Finish", "Stop waiting"] }, [...GONE, "Waiting for"]);
  if (finger) {
    await sheet();
    await go();
    await waitsFor(app, "__oac.open().some((c) => c.state === 'shots')");
    await app.run("__oac.end({ kind: 'cancelled' })");
    await shot(app, "int-closed", tag, { chip: "Page closed", paste: false, buttons: ["Open the page again", "Not working?", "Stop waiting"], without: ["Finish"] }, [...GONE, "Waiting for"]);
    await press(app, "/^Not working\\?$/");
    check(`int-${tag}`, "its page closed, the link can still be pasted", await waitsFor(app, turned), null);
  }
  /** The page held back, then pressed open: one page for the press. WebKit's always is, unless the app opens it itself. */
  const opens = async (name) => {
    const was = await app.run("__oac.windows.length");
    const foot = await app.run("[...document.querySelectorAll('.u-sheet .u-sheet-f .u-btn.pri')].map((b) => b.textContent.trim()).join('|')");
    check(`${name}-${tag}`, "opening the page is the one primary, and has the focus", foot === "Open PagerDuty" && (await app.run(FOCUS)) === "Open PagerDuty", [foot, await app.run(FOCUS)]);
    await press(app, "/^Open PagerDuty$/");
    check(`${name}-${tag}`, "pressed, the page is opened once", (await waitsFor(app, `${FACTS}.text.includes('Waiting for sign-in')`)) && (await app.run("__oac.windows.length")) === was + 1, null);
  };
  const HELD = "Open PagerDuty to approve.";
  // Come back to the hub itself, in a browser that holds the page back.
  await sheet("&nobridge");
  await app.run("(__oac.mode = 'hub', true)");
  await go(false);
  await shot(app, "int-open", tag, { chip: "", paste: false, says: [HELD], buttons: ["Open PagerDuty", "Stop waiting"], without: ["Finish", "Open the page again", "Not working?"] }, [...GONE, "Waiting for"]);
  await opens("int-open");
  await shot(app, "int-opened", tag, { chip: "", paste: false, says: ["Waiting for sign-in"], buttons: ["Open the page again", "Stop waiting"], without: ["Finish", "Open PagerDuty"] }, [...GONE, HELD]);
  check(`int-opened-${tag}`, "the button renamed in place keeps the focus, and is no primary", (await app.run(FOCUS)) === "Open the page again" && !(await app.run("!!document.querySelector('.u-sheet .u-sheet-f .u-btn.pri')")), await app.run(FOCUS));
  // Never opened, a minute on: help offers to open it, never "again".
  await sheet("&nobridge");
  await app.run("(__oac.mode = 'hub', true)");
  await go(false);
  await waitsFor(app, `${FACTS}.text.includes(${J(HELD)})`);
  await late(app, "int-open", tag);
  await shot(app, "int-open-late", tag, { chip: "", paste: false, says: [HELD], buttons: ["Not working?", "Open PagerDuty", "Stop waiting"], without: ["Finish", "Open the page again"] }, [...GONE, "Waiting for"]);
  await press(app, "/^Not working\\?$/");
  await shot(app, "int-open-help", tag, { paste: true, says: HELP, buttons: ["Open PagerDuty", "Keep waiting", "Finish"], without: ["Open the page again", "Stop waiting", "Not working?"] }, [...GONE, "Connect PagerDuty", "Waiting for sign-in"]);
  await press(app, "/^Open PagerDuty$/");
  check(`int-open-help-${tag}`, "opened from the help, once: its button says again", (await waitsFor(app, `${FACTS}.buttons.includes('Open the page again') && !${FACTS}.buttons.includes('Open PagerDuty')`)) && (await app.run("__oac.windows.length")) === 2, await app.run("__oac.windows.length"));
  await sheet();
  await app.run("(__oac.taken.push(51130), true)");
  await go();
  if (finger) {
    await shot(app, "int-in-use-open", tag, { chip: "Port 51130 in use", paste: true, says: [HELD, COPY], buttons: ["Open PagerDuty", "Stop waiting"], without: ["Finish", "Open the page again", "Not working?"] }, [...GONE, "Waiting for"]);
    await opens("int-in-use-open");
  }
  await shot(app, "int-in-use", tag, { chip: "Port 51130 in use", paste: true, says: ["Waiting for sign-in", COPY, "Copy its link"], buttons: ["Finish", "Stop waiting"], without: ["Not working?"] }, GONE);
  if (!finger) {
    // The hub's next poll says a machine of the member's listens after all.
    await app.run("(__oac.capture = 'listening', true)");
    await shot(app, "int-machine", tag, { chip: "", paste: false, says: ["Waiting for sign-in"], without: ["Finish"] }, [...GONE, COPY]);
  }
  if (!finger) {
    await sheet("&nobridge");
    await go();
    await waitsFor(app, `${FACTS}.buttons.includes('Finish')`);
    check(`int-none-${tag}`, "a fresh press opens the page: never asked for", await app.run(`${FACTS}.text.includes('Waiting for sign-in') && !${FACTS}.buttons.includes('Open PagerDuty')`), null);
  }
  await sheet("&nobridge");
  await go(false);
  await shot(app, "int-none-open", tag, { chip: "", paste: true, says: [HELD, COPY], buttons: ["Open PagerDuty", "Stop waiting"], without: ["Finish", "Open the page again", "Not working?"] }, [...GONE, "Waiting for"]);
  await opens("int-none-open");
  await shot(app, "int-none", tag, { chip: "", paste: true, says: ["Waiting for sign-in", COPY, "Copy its link"], buttons: ["Finish", "Stop waiting"], without: ["Not working?"] }, GONE);
  // Come back to the hub itself: the same help, its own host.
  await sheet();
  await app.run("(__oac.mode = 'hub', true)");
  await go();
  if (finger) await press(app, "/^Open PagerDuty$/");
  await waitsFor(app, `${FACTS}.text.includes('Waiting for sign-in')`);
  await late(app, "int-hub", tag);
  await press(app, "/^Not working\\?$/");
  await shot(app, "int-hub-help", tag, { paste: true, says: HELP, buttons: ["Finish"] }, GONE);
  check(`int-${tag}`, "the hub's own host is said", (await app.run("document.querySelector('.u-sheet .um-int-steps input').placeholder")) === "Starts with hub.example.com", null);
  // To the app's own page, which keeps no link: nothing to paste, its page once more is the way on.
  await sheet();
  await app.run("(__oac.mode = 'bounce', true)");
  await go();
  if (finger) await press(app, "/^Open PagerDuty$/");
  await waitsFor(app, `${FACTS}.text.includes('Waiting for sign-in')`);
  await late(app, "int-bounce", tag);
  await shot(app, "int-bounce-late", tag, { chip: "", paste: false, says: ["Waiting for sign-in"], buttons: ["Not working?", "Stop waiting"], without: ["Finish"] }, GONE);
  await press(app, "/^Not working\\?$/");
  await shot(app, "int-bounce-help", tag, { paste: false, says: ["Open the page again", "Approve in the browser you started in. Pill can't hear back from another one."], buttons: ["Keep waiting", "Open the page again"], without: ["Finish"] }, [...GONE, "Paste"]);
  const windows = await app.run("__oac.windows.length");
  await press(app, "/^Open the page again$/");
  const again = await waitsFor(app, `${FACTS}.text.includes('Waiting for sign-in') && !${FACTS}.buttons.includes('Not working?')`);
  check(`int-bounce-${tag}`, "opened again: back to waiting, help a minute off", again && (await app.run("__oac.windows.length")) === windows + 1, null);
  await sheet("&nobridge");
  await app.run("(__oac.mode = 'bounce', true)");
  await go(false);
  await waitsFor(app, `${FACTS}.text.includes(${J(HELD)})`);
  await late(app, "int-bounce-open", tag);
  await press(app, "/^Not working\\?$/");
  await shot(app, "int-bounce-open-help", tag, { paste: false, says: ["Open PagerDuty", "Approve in the browser you started in. Pill can't hear back from another one."], buttons: ["Keep waiting", "Open PagerDuty"], without: ["Finish", "Open the page again"] }, [...GONE, "Paste", "Open the page again"]);
}

/** A program put on its machine first (`RemoteKind`'s `SettingUp`): nothing of the sign-in is said, or begun, until it is there. */
async function program(app, tag, mode, offered) {
  if (!offered) return;
  /** Its sheet filled in and pressed, the install held. */
  const begin = async (q = "") => {
    await open(app, mode, "#/settings/integrations/google-analytics", q);
    await app.run(`__pill.integrations.openSetup(${J({ integration: "google-analytics" })})`);
    await app.until("!!document.querySelector('.u-sheet input')", 15_000);
    await wait(400);
    for (const [found, v] of [
      ["[...document.querySelectorAll('.u-sheet label')].filter((l) => l.textContent.trim().startsWith('OAuth client ID')).map((l) => l.control ?? l.parentElement.querySelector('input'))[0]", "1234-shots.apps.googleusercontent.com"],
      ["document.querySelector('.u-sheet [data-k=client_secret] :is(.um-secret-in, input, textarea)')", "secret-1"],
    ]) {
      if (!(await app.run(`(() => { const i = ${found}; i?.scrollIntoView({ block: 'center' }); i?.focus(); return !!i; })()`))) throw new Error(`no field for ${v}`);
      await app.send("Input.insertText", { text: v });
      await wait(150);
    }
    await app.run("(__oac.install = [], __oac.mode = 'paste', true)");
    // Its first moment is shorter than a picture takes: the page's own clock for "slow" waits for this.
    await app.run("(() => { const set = globalThis.setTimeout; __oac.slowly = []; globalThis.setTimeout = (fn, ms, ...a) => (ms === 650 ? (__oac.slowly.push(() => fn(...a)), 0) : set(fn, ms, ...a)); return true; })()");
    await press(app, "/^(Connect|Continue to) /");
    if (!(await waitsFor(app, "__oac.install.length === 1"))) throw new Error("the install was not asked for");
  };
  await begin();
  const EARLY = ["Waiting for sign-in", "Waiting for Google", "Not working?", "Paste the link", COPY, "Signing in"];
  await shot(app, "setup-quick", tag, { chip: "", paste: false, says: ["Setting up…"], buttons: ["Stop waiting"], without: ["Finish", "Not working?", "Open the page again"] }, [...EARLY, "may take a few minutes"]);
  await app.run("(__oac.slowly.splice(0).forEach((f) => f()), true)");
  await shot(app, "setup-slow", tag, { chip: "", paste: false, says: ["Setting up Google Analytics", "This may take a few minutes on"], buttons: ["Stop waiting"], without: ["Finish", "Not working?", "Open the page again"] }, EARLY);
  const s = await app.run("({ starts: __oac.starts.length, begun: __oac.cmds.filter(([n]) => n === 'integration.remote_mcp_oauth_start').length, pages: __oac.windows.length, waits: document.querySelectorAll('.u-sheet .u-setup').length })");
  check(`setup-${tag}`, "nothing is listened for, begun or opened meanwhile, and one wait is drawn", s.starts === 0 && s.begun === 0 && s.pages === 0 && s.waits === 1, s);
  await app.run("(__oac.install.splice(0).forEach((f) => f()), true)");
  await shot(app, "setup-done", tag, { says: ["Waiting for sign-in"], buttons: ["Stop waiting"] }, ["Setting up", "may take a few minutes"]);
  await press(app, "/^Stop waiting$/");
  // In a browser, the install takes longer than a press stays fresh, as Chrome itself says it.
  await begin("&nobridge");
  await app.until("!navigator.userActivation.isActive", 15_000);
  await app.run("(__oac.install.splice(0).forEach((f) => f()), true)");
  await shot(app, "setup-open", tag, { chip: "", paste: true, says: ["Open Google Analytics to approve."], buttons: ["Open Google Analytics", "Stop waiting"], without: ["Finish", "Open the page again", "Not working?"] }, ["Setting up", "may take a few minutes", "Waiting for"]);
  await press(app, "/^Open Google Analytics$/");
  check(`setup-open-${tag}`, "pressed, the page is opened, then its link asked for", await waitsFor(app, `${FACTS}.text.includes('Waiting for sign-in') && ${FACTS}.buttons.includes('Finish') && __oac.windows.length === 2`), null);
  await press(app, "/^Stop waiting$/");
}

const IPHONE = "Mozilla/5.0 (iPhone; CPU iPhone OS 19_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/19.0 Mobile/15E148 Safari/604.1";
const IPAD = "Mozilla/5.0 (iPad; CPU OS 19_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/19.0 Mobile/15E148 Safari/604.1";
const only = (env, name) => !process.env[env] || process.env[env].split(",").includes(name);
const VIEWS = [["desktop", 1440, 900, ""], ["tablet", 834, 1194, IPAD], ["phone", 390, 844, IPHONE]].filter(([view]) => only("SHOTS_VIEWS", view));
for (const offered of [true, false]) {
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: offered ? "oauth_loopback_capture,onboarding_flow" : "-oauth_loopback_capture" });
  for (const [view, width, height, ua] of offered ? VIEWS : VIEWS.slice(0, 1)) {
    const finger = !!ua;
    const app = await openApp({ width, height, hover: !finger, plugins: true });
    try {
      await app.send("Page.addScriptToEvaluateOnNewDocument", { source: DEVICE });
      await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 0, mobile: finger });
      if (finger) await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      if (ua) await app.send("Emulation.setUserAgentOverride", { userAgent: ua });
      await app.send("Emulation.setScrollbarsHidden", { hidden: true });
      for (const mode of offered ? ["ink", "paper"] : ["ink"]) {
        const tag = `${view}-${mode === "ink" ? "dark" : "light"}`;
        for (const walk of [account, integration, program, onboarding].filter((w) => only("SHOTS_WALKS", w.name))) {
          await walk(app, tag, mode, offered, finger).catch(async (e) => {
            missed.push(`${walk.name}-${tag}: ${String(e.message ?? e).slice(0, 300)}`);
            console.log(`  it said: ${String(await app.run(`(document.querySelector('.u-sheet') ?? document.body).innerText`).catch(() => "")).replace(/\s+/g, " ").slice(0, 900)}`);
          });
        }
      }
    } finally {
      await app.close();
    }
  }
}
for (const p of printed) console.log(p);
console.log(`shots: ${taken.length} taken in ${out}`);
console.log(missed.length ? `shots: not as asked:\n  ${missed.join("\n  ")}` : "shots: every picture as asked");
process.exitCode = missed.length ? 1 : 0;
