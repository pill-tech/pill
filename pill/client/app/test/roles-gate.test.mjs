// Which Roles a project has (`feat:roles_ux_v2`, roles/RolesScreen.tsx): the redesigned ones only where the
// hub says so, and Roles as it was, whole, everywhere else. Read as source, then on a real hub in Chrome: a Stable hub
// and a Redpill one told nothing, each told to leave it out, and a page left open while its hub is told one and then the
// other.
//
//   CHROME=… node --test test/roles-gate.test.mjs   (needs pill/target/release/pill-hub and a vite build)

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";
import { cmd, rows } from "./roles-ux-world.mjs";

const J = JSON.stringify;
const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (p) => readFileSync(resolve(SRC, p), "utf8");
const bare = (p) => source(p).replace(/\/\*[\s\S]*?\*\/|^\s*\/\/.*$/gm, "");

/** The screens only the redesign draws. */
const OURS = ["RolesLedger", "RolePage", "RoleNow", "AddRole", "Fallbacks", "StillUsed", "controls", "facts"];

test("the redesign is mounted in one place, behind the hub's word, and Roles as it was knows none of it", () => {
  const app = source("App.tsx");
  assert.equal((app.match(/<RolesScreen\b/g) ?? []).length, 1);
  assert.doesNotMatch(app, /<Roles\b|<RolesLedger\b/, "App mounts neither itself");
  assert.match(bare("roles/RolesScreen.tsx"), /<Show when=\{hasFeature\("roles_ux_v2"\)\} fallback=\{<Roles project=\{props\.project\} \/>\}>\s*<RolesLedger project=\{props\.project\} \/>\s*<\/Show>/);
  // Off until the hub has said so, this time: nothing kept on the device answers for it.
  for (const f of readdirSync(resolve(SRC, "roles"))) assert.doesNotMatch(source(`roles/${f}`), /localStorage/, f);
  const was = source("roles/Roles.tsx");
  for (const part of OURS) assert.doesNotMatch(was, new RegExp(`from "\\./${part}"`), part);
  // Nothing outside the folder reaches past the switch, either.
  for (const f of readdirSync(SRC, { recursive: true }).filter((p) => /\.tsx?$/.test(p) && !/^roles[\\/]/.test(p))) {
    assert.doesNotMatch(source(f), new RegExp(`roles/(?:${OURS.join("|")})"`), f);
  }
});

test("the redesign's stylesheet can reach nothing Roles as it was draws: every rule asks for a class of its own", () => {
  const css = source("design/roles-ux.css").replace(/\/\*[\s\S]*?\*\//g, "");
  const OWN = /\.(?:rx[cgsbham](?![\w])|rx-[\w-]+|rxg-off|rp(?:-[\w-]+)?(?![\w]))/;
  const split = (sel) => {
    const out = [""];
    let deep = 0;
    for (const c of sel) {
      if ("([".includes(c)) deep++;
      if (")]".includes(c)) deep--;
      if (c === "," && !deep) out.push("");
      else out[out.length - 1] += c;
    }
    return out.map((x) => x.trim());
  };
  /** Where the bracket opened at `i` closes. */
  const shut = (sel, i) => {
    let deep = 0;
    for (let k = i; k < sel.length; k++) if (sel[k] === "(") deep++; else if (sel[k] === ")" && --deep === 0) return k;
    throw new Error(`never closed: ${sel}`);
  };
  /** Each of the elements a selector may mean: one for every choice of an `:is()`; what it says it is not (`:not()`) asks for nothing. */
  const each = (sel) => {
    const no = sel.indexOf(":not("), is = sel.indexOf(":is(");
    if (no >= 0) return each(sel.slice(0, no) + sel.slice(shut(sel, no + 4) + 1));
    if (is < 0) return [sel];
    const end = shut(sel, is + 3);
    return split(sel.slice(is + 4, end)).flatMap((one) => each(sel.slice(0, is) + one + sel.slice(end + 1)));
  };
  assert.deepEqual(each(".rlp :is(.rx-tag,.b:not(.rx-c))"), [".rlp .rx-tag", ".rlp .b"]);
  const selectors = [...css.matchAll(/([^{}]+)\{/g)].map((m) => m[1].trim()).filter((x) => !x.startsWith("@")).flatMap(split).flatMap(each);
  assert.ok(selectors.length > 150, `${selectors.length} selectors read`);
  assert.deepEqual(selectors.filter((x) => !OWN.test(x)), []);
  // And none of those is a class Roles as it was gives anything.
  const drawn = [...source("roles/Roles.tsx").matchAll(/class="([^"]+)"/g)].flatMap((m) => m[1].split(/\s+/));
  assert.ok(drawn.includes("rlc") && drawn.includes("rl-edit"));
  assert.deepEqual(drawn.filter((c) => OWN.test(`.${c}`)), []);
});

const chrome = { skip: !process.env.CHROME && "CHROME is not set", timeout: 240_000 };
const open = (t, env, opts = {}) => withHubEnv(env, () => openApp({ width: 1440, height: 900, hover: true, ...opts, signal: t.signal }));
const ready = (app) => app.until("typeof __pill !== 'undefined' && !!document.querySelector('.col') && __pill.the().status.caughtUp === true", 30_000);
/** Which Roles is drawn, and what of the redesign's own is on the screen. */
const DRAWN = `(() => {
  const n = (s) => document.querySelectorAll(s).length;
  return { was: n('.rlp .rlc') > 0, rows: n('.rlp .rxc') > 0, page: n('.rlp .rp') > 0, now: n('.rlp .rp-now'), off: n('.rlp .rx-gh'), fallbacks: n('.rx-fb, .rp-fb'), into: n('.rlp .rx-go'), edit: n('.rlp .rl-edit') > 0 };
})()`;
const WAS = { was: true, rows: false, page: false, now: 0, off: 0, fallbacks: 0, into: 0, edit: true };
const menuOf = async (app, name) => {
  await app.run(`document.querySelector('.rlp [aria-label=${J(`More for ${name}`)}]').click()`);
  await app.until(`document.querySelectorAll('[data-slot=menu-content] .mi').length > 0`);
  const words = await app.run(`[...document.querySelectorAll('[data-slot=menu-content] .mi')].map((m) => m.textContent.trim())`);
  await app.send("Input.dispatchKeyEvent", { type: "keyDown", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await app.send("Input.dispatchKeyEvent", { type: "keyUp", key: "Escape", code: "Escape", windowsVirtualKeyCode: 27 });
  await app.until(`document.querySelectorAll('[data-slot=menu-content] .mi').length === 0`);
  return words;
};

for (const [name, env, on] of [
  ["a Stable hub told to leave it out", { PILL_HUB_FEATURES: "-roles_ux_v2" }, false],
  ["a Redpill hub told to leave it out", { PILL_HUB_REDPILL: "1", PILL_HUB_FEATURES: "-roles_ux_v2" }, false],
  ["a Redpill hub told nothing", { PILL_HUB_REDPILL: "1" }, true],
  ["a Stable hub told nothing", {}, true],
]) {
  test(`${name}: ${on ? "the redesigned Roles, and a role's address is its page" : "Roles as it was, and a role's address is its list"}`, chrome, async (t) => {
    const app = await open(t, env, { listen: true });
    try {
      await ready(app);
      const project = app.world.projects[0];
      const list = `#/p/${encodeURIComponent(project)}/roles`;
      const role = rows(app.hub, "role").find((r) => r.scope?.project === project && !r.project_role);
      const label = role.name[0].toUpperCase() + role.name.slice(1);
      // One with its auto start off and a fallback: what the redesign alone draws in the list.
      cmd(app.hub, "role.update", { role: role.id, auto_dispatch: false, fallbacks: [{ model: "Sonnet 5.5", harness: "claude-code", effort: "High" }] });
      await app.run(`location.hash = ${J(list)}`);
      await app.until(`document.querySelectorAll('.rlp ${on ? ".rxc" : ".rlc"}').length > 1`, 20_000);
      if (on) await app.until(`document.querySelectorAll('.rlp .rx-gh').length === 1 && document.querySelectorAll('.rlp .rx-fb').length === 1`, 20_000);
      else assert.deepEqual(await app.run(DRAWN), WAS);
      assert.deepEqual(await menuOf(app, label), on ? ["Refine with Hive", "Duplicate", "Remove"] : ["Refine with Hive", "Remove"]);

      // A link to the role, from inside the app and then opened cold.
      for (const cold of [false, true]) {
        await app.run(`location.hash = "#/inbox"`);
        await app.until(`!document.querySelector('.rlp')`, 20_000);
        await app.run(`location.hash = ${J(`${list}/${role.id}`)}`);
        if (cold) {
          await app.run(`setTimeout(() => location.reload(), 0); true`);
          await new Promise((r) => setTimeout(r, 500));
          await ready(app);
        }
        const how = cold ? "opened cold" : "followed";
        if (on) {
          await app.until(`document.querySelector('.rlp .rp-name')?.textContent.trim() === ${J(label)} && !!document.querySelector('.rlp .rp')`, 20_000);
          assert.equal(await app.run("location.hash"), `${list}/${role.id}`, how);
        } else {
          await app.until(`location.hash === ${J(list)} && document.querySelectorAll('.rlp .rlc').length > 1`, 20_000);
          assert.deepEqual(await app.run(DRAWN), WAS, how);
          assert.equal(await app.run(`document.querySelector('.rlp #rl-h').textContent.trim()`), "Roles", how);
        }
      }
      const bad = app.said.filter((x) => x.level === "error").map((x) => x.text);
      assert.deepEqual(bad, [], "nothing thrown on the way");
    } finally {
      await app.close();
    }
  });
}

test("on a phone, a role's address on a hub that does not offer it: the list, and one Back leaves it", chrome, async (t) => {
  const app = await open(t, { PILL_HUB_FEATURES: "-roles_ux_v2" }, { width: 390, height: 844 });
  try {
    await ready(app);
    const project = app.world.projects[0];
    const list = `#/p/${encodeURIComponent(project)}/roles`;
    const role = rows(app.hub, "role").find((r) => r.scope?.project === project);
    await app.run(`location.hash = ${J(`${list}/${role.id}`)}`);
    await app.until(`location.hash === ${J(list)} && document.querySelectorAll('.rlp .rlc').length > 1`, 20_000);
    await app.run(`document.querySelector('.rlp .pgh .ib').click()`);
    await app.until(`!/\\/roles/.test(location.hash) && !document.querySelector('.rlp')`, 20_000);
  } finally {
    await app.close();
  }
});

test("a page left open follows its hub, with no reload: a role's page, then the list as it was, then the redesigned list", chrome, async (t) => {
  const app = await open(t, { PILL_HUB_FEATURES: "roles_ux_v2" }, { restartable: true });
  try {
    await ready(app);
    await app.run("(window.__samePage = true)");
    const project = app.world.projects[0];
    const list = `#/p/${encodeURIComponent(project)}/roles`;
    const role = rows(app.hub, "role").find((r) => r.scope?.project === project);
    await app.run(`location.hash = ${J(`${list}/${role.id}`)}`);
    await app.until(`!!document.querySelector('.rlp .rp')`, 20_000);
    await app.restartHub("0.1.1+abc123", { PILL_HUB_FEATURES: "-roles_ux_v2" });
    await app.until(`location.hash === ${J(list)} && document.querySelectorAll('.rlp .rlc').length > 1`, 40_000);
    assert.deepEqual(await app.run(DRAWN), WAS);
    assert.equal(await app.run("window.__samePage === true"), true, "never reloaded");

    // Opened again on that hub, on a device that has seen the redesign: not drawn even while the hub has yet to speak.
    const { identifier } = await app.send("Page.addScriptToEvaluateOnNewDocument", { source: `window.__drew = []; new MutationObserver(() => { for (const e of document.querySelectorAll('.rlp .rxc, .rlp .rp, .rlp .rp-mh')) window.__drew.push(e.className); }).observe(document, { childList: true, subtree: true });` });
    await app.run(`location.hash = ${J(`${list}/${role.id}`)}`);
    await app.run(`setTimeout(() => location.reload(), 0); true`);
    await new Promise((r) => setTimeout(r, 500));
    await ready(app);
    await app.until(`location.hash === ${J(list)} && document.querySelectorAll('.rlp .rlc').length > 1`, 20_000);
    assert.deepEqual(await app.run("window.__drew"), [], "the redesign was never on the screen");
    await app.send("Page.removeScriptToEvaluateOnNewDocument", { identifier });
    await app.run("(window.__samePage = true)");
    await app.restartHub("0.1.1+abc123", { PILL_HUB_FEATURES: "roles_ux_v2" });
    await app.until(`document.querySelectorAll('.rlp .rxc').length > 1 && !document.querySelector('.rlp .rlc')`, 40_000);
    assert.equal(await app.run("window.__samePage === true"), true, "never reloaded");
  } finally {
    await app.close();
  }
});
