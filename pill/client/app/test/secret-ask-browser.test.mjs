// The secret ask in a real page against a real hub (Secret ask T5, Review 1 P2-5): the covered field's attributes;
// copy and cut stopped while it is covered and let through when shown; covered again when the page is hidden; a name
// saved meanwhile (a list read before it) refused by the hub as `secret_exists`, the question Replace opening with the
// value kept and the way of answering left as it was; "Keep the saved one" keeping the value; Replace sending it with
// `replace: true`, the record holding how it was kept and never the value; after the save no string on the page or in
// the page's storage holding the value (Build order 9); and the field empty when the page is left and opened again.
// A sealed project's ask (itm_01M9X40MC31XC15EBZ6F7QMV1V, the hub's `secrets.list { ask, part }`): its own ask-saved
// secret offered under "From vault", picked and used, nothing kept outside its wall offered; and a name kept outside
// its wall said blocked as the part is drawn, with no field and no primary.
// A saved one gone and back (Minor 4, backlog M3): picked, dropped on the hub meanwhile and refused as no longer saved
// (no longer offered, the part back on a paste); saved again on the hub and listed again by a read the hub answers since
// (a paste refused as `secret_exists`), so offered again under "From vault", picked and used.
// On the phone, where the bar is not docked: what a refusal says is brought onto the screen, on
// the ask's page and on its card in a thread; it goes as the member edits what was refused, never as the part empties
// its own fields. A custom secret with nothing filled in is never sent.
// Sample values are put together when the test runs, so no file here holds a string a scanner would match.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const J = JSON.stringify;
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", J({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const cmd = (hub, name, args) => JSON.parse(execFileSync(HUB, ["cmd", name, J(args), "--data", hub]).toString());
const keep = (hub, name, value) => execFileSync(HUB, ["secret", name, "--data", hub], { input: value, stdio: ["pipe", "ignore", "pipe"] });
const drop = (hub, name) => execFileSync(HUB, ["secret", name, "--drop", "--data", hub], { stdio: ["ignore", "ignore", "pipe"] });
const step = (what) => console.log(`step: ${what}`);

test("a secret ask, end to end: covered, Replace after the hub's secret_exists, and no value left anywhere", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const thread = rows(app.hub, "thread").find((t) => t.title === "Weekend plans" && !t.project)?.id;
    assert.ok(thread, "the seeded thread");
    const NAME = "browser-test-token";
    const VALUE = ["ghp", "BROWSER", "not", "a", "real", "token", "42"].join("_");
    const OLD = ["old", "value", "kept", "before"].join("-");
    const raise = (title, name) => {
      const out = cmd(app.hub, "ask.raise", { thread, title, context: "The release pipeline needs it to push the tagged build.", parts: [{ id: "s", kind: "secret", name, what: "A token to push the release with", service: "GitHub" }] });
      assert.ok(out.ok !== false, J(out).slice(0, 400));
      return rows(app.hub, "ask").find((a) => a.title === title && a.state === "open")?.id;
    };
    const ask = raise("Add a token for the browser test", NAME);
    const page = `.main.akv[data-ask="${ask}"]`;
    const field = `${page} .um-secret-in`;
    const open = async (id) => {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/inbox/${id}` });
      await app.until(`!!document.querySelector('.main.akv[data-ask="${id}"] .um-secret-in')`, 30_000);
    };
    const value = () => app.run(`document.querySelector(${J(field)})?.value ?? null`);
    const press = (sel) => app.run(`(() => { const b = document.querySelector(${J(sel)}); if (!b) return false; b.click(); return true; })()`);
    const leaks = () =>
      app.run(`(() => {
        const v = ${J(VALUE)};
        const inPage = document.documentElement.outerHTML.includes(v);
        const inFields = [...document.querySelectorAll('textarea, input')].some((el) => String(el.value).includes(v));
        const store = (s) => { try { return JSON.stringify(Object.entries(s)).includes(v); } catch { return false; } };
        return { inPage, inFields, local: store(localStorage), session: store(sessionStorage) };
      })()`);

    step("the field: a covered textarea, out of every password manager's way");
    await open(ask);
    const attrs = await app.run(`(() => { const el = document.querySelector(${J(field)}); return { tag: el.tagName, type: el.getAttribute('type'), form: !!el.closest('form'), ac: el.getAttribute('autocomplete'), sc: el.getAttribute('spellcheck'), op: el.hasAttribute('data-1p-ignore'), lp: el.getAttribute('data-lpignore'), bw: el.hasAttribute('data-bwignore'), ft: el.getAttribute('data-form-type'), sec: getComputedStyle(el).webkitTextSecurity }; })()`);
    assert.deepEqual(attrs, { tag: "TEXTAREA", type: null, form: false, ac: "off", sc: "false", op: true, lp: "true", bw: true, ft: "other", sec: "disc" });

    step("typed: counted, never said");
    await app.run(`document.querySelector(${J(field)}).focus(); true`);
    await app.send("Input.insertText", { text: VALUE });
    await app.until(`(document.querySelector(${J(`${page} .um-secret-n`)})?.textContent ?? '').includes('characters')`, 5_000);
    assert.equal(await value(), VALUE);
    assert.deepEqual(await leaks(), { inPage: false, inFields: true, local: false, session: false }, "only in the field itself");

    step("covered: copy and cut are stopped; shown, they go");
    const stopped = (kind) => app.run(`(() => { const e = new ClipboardEvent(${J(kind)}, { bubbles: true, cancelable: true }); document.querySelector(${J(field)}).dispatchEvent(e); return e.defaultPrevented; })()`);
    assert.equal(await stopped("copy"), true);
    assert.equal(await stopped("cut"), true);
    await press(`${page} .um-secret-b[aria-label="Show secret"]`);
    await app.until(`document.querySelector(${J(`${page} .um-secret-box`)}).hasAttribute('data-shown')`, 5_000);
    assert.equal(await stopped("copy"), false, "shown, the member may copy it");

    step("the page hidden: covered again");
    await app.run(`(() => { Object.defineProperty(document, 'hidden', { configurable: true, get: () => true }); document.dispatchEvent(new Event('visibilitychange')); return true; })()`);
    await app.until(`!document.querySelector(${J(`${page} .um-secret-box`)}).hasAttribute('data-shown')`, 5_000);
    await app.run(`(() => { delete document.hidden; return true; })()`);
    assert.equal(await stopped("copy"), true);

    step("a name saved meanwhile: the hub refuses with secret_exists, the question Replace opens with the value kept");
    keep(app.hub, NAME, OLD);
    await press(`${page} .um-secret-bar .u-btn.pri`);
    await app.until(`!!document.querySelector('.um-secret-rs')`, 15_000);
    assert.equal(await value(), VALUE, "the value is still in the field");
    assert.equal(await app.run(`document.querySelector(${J(`${page} .um-secret`)}).dataset.mode`), "paste", "not switched to a saved one under the member's hand");

    step("Keep the saved one: nothing sent, the value stays, the way of answering stays");
    await press(".um-secret-rs .um-secret-keep");
    await app.until(`!document.querySelector('.um-secret-rs')`, 5_000);
    // The hub's answer read again after the refusal, now listing the name saved meanwhile, taken by the page: never a
    // fixed wait.
    await app.until(`!!__pillSecretNames.partSecretsNow(${J(ask)}, "s")?.secrets.some((x) => x.name === ${J(NAME)})`, 15_000);
    assert.equal(await value(), VALUE);
    assert.equal(await app.run(`document.querySelector(${J(`${page} .um-secret`)}).dataset.mode`), "paste");
    assert.equal(rows(app.hub, "ask").find((a) => a.id === ask)?.state, "open", "nothing was answered");

    step("Replace: sent with replace, kept as replaced, the record never holding the value");
    await app.until(`/Replace/.test(document.querySelector(${J(`${page} .um-secret-bar .u-btn.pri`)}).textContent)`, 10_000);
    await press(`${page} .um-secret-bar .u-btn.pri`);
    await app.until(`!!document.querySelector('.um-secret-rs')`, 10_000);
    await press(".um-secret-rs .u-btn.danger");
    await app.until(`!!document.querySelector(${J(`${page} .um-secret[data-mode=sealed]`)})`, 20_000);
    const row = rows(app.hub, "ask").find((a) => a.id === ask);
    assert.equal(row.parts[0].answer.value.kept, NAME);
    assert.equal(row.parts[0].answer.value.how_kept, "replaced");
    assert.doesNotMatch(J(row), new RegExp(VALUE), "the record holds the name alone");
    assert.match(await app.run(`document.querySelector(${J(`${page} .um-secret-done`)}).textContent`), new RegExp(`Replaced ${NAME}`));

    step("after the save no string on the page, in its fields or in its storage holds the value");
    assert.deepEqual(await leaks(), { inPage: false, inFields: false, local: false, session: false });

    step("left and opened again: the field is empty");
    const other = raise("Another token for the browser test", "browser-test-other");
    await open(other);
    const otherField = `.main.akv[data-ask="${other}"] .um-secret-in`;
    await app.run(`document.querySelector(${J(otherField)}).focus(); true`);
    await app.send("Input.insertText", { text: VALUE });
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/inbox` });
    await app.until(`!document.querySelector(${J(otherField)})`, 10_000);
    await open(other);
    assert.equal(await app.run(`document.querySelector(${J(otherField)}).value`), "", "nothing restored: the value lived in the field alone");
    assert.deepEqual(await leaks(), { inPage: false, inFields: false, local: false, session: false });
  } finally {
    await app.close();
  }
});

test("a sealed project's secret ask: its own saved one offered and used, one kept outside its wall blocked at once", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const ok = (out) => {
      assert.ok(out.ok !== false, J(out).slice(0, 400));
      return out;
    };
    const OUTSIDE = "workspace-outside-token";
    const OWN = "sealed-own-token";
    const OWN_VALUE = ["sealed", "own", "value", "not", "real", "7"].join("_");

    step("a project in a sealed compartment, its thread, and a secret kept for the workspace outside its wall");
    ok(cmd(app.hub, "compartment.create", { name: "Secret vault", sealed: true }));
    const compartment = rows(app.hub, "compartment").find((c) => c.name === "Secret vault")?.id;
    ok(cmd(app.hub, "project.create", { name: "Vault work" }));
    const project = rows(app.hub, "project").find((p) => p.name === "Vault work")?.id;
    assert.ok(compartment && project, "made");
    ok(cmd(app.hub, "project.set_compartment", { project, compartment }));
    ok(cmd(app.hub, "thread.create", { project, title: "Vault deploy", harness: "claude-code" }));
    const thread = rows(app.hub, "thread").find((t) => t.project === project && t.title === "Vault deploy")?.id;
    assert.ok(thread, "the sealed project's thread");
    keep(app.hub, OUTSIDE, ["outside", "value", "not", "real", "9"].join("_"));

    const raise = (title, name) => {
      ok(cmd(app.hub, "ask.raise", { thread, title, context: "The vault's deploy needs it to push the tagged build.", parts: [{ id: "s", kind: "secret", name, what: "A token for the vault's deploy" }] }));
      const id = rows(app.hub, "ask").find((a) => a.title === title && a.state === "open")?.id;
      assert.ok(id, `${title} raised`);
      return id;
    };
    const at = (id) => `.main.akv[data-ask="${id}"]`;
    const open = async (id) => {
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/inbox/${id}` });
      await app.until(`!!document.querySelector(${J(`${at(id)} .um-secret[data-mode]`)})`, 30_000);
    };
    const fact = (id, k) => app.run(`(() => { for (const d of document.querySelectorAll(${J(`${at(id)} .um-secret-facts > div`)})) if (d.querySelector('dt')?.textContent === ${J(k)}) return d.querySelector('dd')?.textContent ?? ''; return null; })()`);
    const press = (sel) => app.run(`(() => { const b = document.querySelector(${J(sel)}); if (!b) return false; b.click(); return true; })()`);
    const answerOf = (id) => rows(app.hub, "ask").find((a) => a.id === id)?.parts[0].answer?.value;

    step("the sealed project's first ask: nothing outside its wall offered, a value pasted is kept for the project alone");
    const first = raise("Add the vault's own token", OWN);
    await open(first);
    // The hub's own answer for this part (`secrets.list { ask, part }`, its `target` naming the asked name) taken by the
    // page, never a fixed wait: what is drawn next is drawn from it, not from the copy's reading before it.
    await app.until(`__pillSecretNames.partSecretsNow(${J(first)}, "s")?.target?.name === ${J(OWN)}`, 15_000);
    await app.until(`[...document.querySelectorAll(${J(`${at(first)} .um-secret-facts dd`)})].some((d) => d.textContent === 'Vault work only')`, 15_000);
    assert.deepEqual(await app.run(`__pillSecretNames.partSecretsNow(${J(first)}, "s").secrets.filter((x) => x.reachable).map((x) => x.name)`), [], "the hub offers nothing outside the wall");
    assert.equal(await fact(first, "Who can use it"), "Vault work only");
    assert.equal(await app.run(`!!document.querySelector(${J(`${at(first)} .um-secret-seg`)})`), false, "no saved one to pick: the workspace's is outside the wall");
    assert.equal(await app.run(`document.querySelector(${J(`${at(first)} .um-secret`)}).dataset.mode`), "paste");
    await app.run(`document.querySelector(${J(`${at(first)} .um-secret-in`)}).focus(); true`);
    await app.send("Input.insertText", { text: OWN_VALUE });
    await app.until(`(document.querySelector(${J(`${at(first)} .um-secret-n`)})?.textContent ?? '').includes('characters')`, 5_000);
    await press(`${at(first)} .um-secret-bar .u-btn.pri`);
    await app.until(`!!document.querySelector(${J(`${at(first)} .um-secret[data-mode=sealed]`)})`, 20_000);
    assert.equal(answerOf(first).kept, OWN);
    assert.equal(answerOf(first).how_kept, "saved");

    step("a second ask for it: offered From vault, alone, picked, and used");
    const second = raise("Use the vault's own token", OWN);
    await open(second);
    await app.until(`document.querySelector(${J(`${at(second)} .um-secret`)})?.dataset.mode === 'saved'`, 15_000);
    const offered = await app.run(`[...document.querySelectorAll(${J(`${at(second)} .vfd-r`)})].map((i) => [i.dataset.name, i.getAttribute('aria-selected') === 'true'])`);
    assert.deepEqual(offered, [[OWN, true]], "its own alone, picked; never the workspace's");
    assert.equal(await app.run(`document.querySelector(${J(`${at(second)}`)}).textContent.includes(${J(OUTSIDE)})`), false, "the workspace's is never named");
    assert.match(await app.run(`document.querySelector(${J(`${at(second)} .um-secret-bar .u-btn.pri`)}).textContent`), new RegExp(`Use ${OWN}`));
    assert.match((await fact(second, "Who can use it")) ?? "", /^Vault work added$/);
    await press(`${at(second)} .um-secret-bar .u-btn.pri`);
    await app.until(`!!document.querySelector(${J(`${at(second)} .um-secret[data-mode=sealed]`)})`, 20_000);
    assert.equal(answerOf(second).kept, OWN);
    assert.equal(answerOf(second).how_kept, "used_saved");
    assert.match(await app.run(`document.querySelector(${J(`${at(second)} .um-secret-done`)}).textContent`), new RegExp(`Using saved ${OWN}`));

    step("an ask for the name kept outside its wall: blocked as it is drawn, no field, no primary");
    const outside = raise("Use the workspace's token from the vault", OUTSIDE);
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/inbox/${outside}` });
    await app.until(`!!document.querySelector(${J(`${at(outside)} .um-secret-blocked`)})`, 15_000);
    const drawn = await app.run(`(() => { const p = document.querySelector(${J(at(outside))}); return { field: !!p.querySelector('.um-secret-in'), primary: !!p.querySelector('.um-secret-bar .u-btn.pri'), seg: !!p.querySelector('.um-secret-seg'), who: [...p.querySelectorAll('.um-secret-facts dt')].some((d) => d.textContent === 'Who can use it'), line: p.querySelector('.um-secret-blocked').textContent }; })()`);
    assert.deepEqual({ ...drawn, line: undefined }, { field: false, primary: false, seg: false, who: false, line: undefined });
    assert.match(drawn.line, new RegExp(`Your hub keeps ${OUTSIDE} for other work`));
    assert.equal(rows(app.hub, "ask").find((a) => a.id === outside)?.state, "open", "nothing was answered");
    assert.equal(await app.run(`document.documentElement.outerHTML.includes(${J(OWN_VALUE)})`), false, "no value on the page");
  } finally {
    await app.close();
  }
});

test("a saved one refused as no longer saved, listed again by the hub, and offered again", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const thread = rows(app.hub, "thread").find((t) => t.title === "Weekend plans" && !t.project)?.id;
    assert.ok(thread, "the seeded thread");
    const NAME = "browser-test-again";
    const VALUE = ["again", "BROWSER", "not", "a", "real", "token", "5"].join("_");
    keep(app.hub, NAME, ["first", "value", "kept"].join("-"));
    const out = cmd(app.hub, "ask.raise", { thread, title: "Use the token kept before", context: "The release pipeline needs it to push the tagged build.", parts: [{ id: "s", kind: "secret", name: NAME, what: "A token to push the release with" }] });
    assert.ok(out.ok !== false, J(out).slice(0, 400));
    const ask = rows(app.hub, "ask").find((a) => a.title === "Use the token kept before" && a.state === "open")?.id;
    assert.ok(ask, "raised");
    const page = `.main.akv[data-ask="${ask}"]`;
    const sec = `${page} .um-secret`;
    const primary = `${page} .um-secret-bar .u-btn.pri`;
    const press = (sel) => app.run(`(() => { const b = document.querySelector(${J(sel)}); if (!b) return false; b.click(); return true; })()`);
    const mode = () => app.run(`document.querySelector(${J(sec)})?.dataset.mode ?? null`);
    const offered = () => app.run(`[...document.querySelectorAll(${J(`${page} .vfd-r`)})].map((i) => i.dataset.name)`);
    const seg = (name) => app.run(`(() => { const b = [...document.querySelectorAll(${J(`${page} .um-secret-seg [data-slot=segmented-control-item]`)})].find((x) => x.textContent.trim() === ${J(name)}); b?.click(); return !!b; })()`);
    const said = (cond) => `(() => { const g = __pillSecretNames.partSecretsNow(${J(ask)}, "s"); return !!g && (${cond}); })()`;

    step("kept already: opened on From vault, the asked name picked");
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/inbox/${ask}` });
    await app.until(`document.querySelector(${J(sec)})?.dataset.mode === 'saved'`, 30_000);
    // The asked name first; the workspace's other saved ones (the demo's) after it.
    assert.equal((await offered())[0], NAME);
    assert.equal(await app.run(`document.querySelector(${J(`${page} .vfd-r[aria-selected=true]`)})?.dataset.name ?? null`), NAME);
    assert.match(await app.run(`document.querySelector(${J(primary)}).textContent`), new RegExp(`Use ${NAME}`));

    step("dropped on the hub meanwhile: Use is refused as no longer saved, and the name is no longer offered");
    drop(app.hub, NAME);
    await press(primary);
    await app.until(`(document.querySelector(${J(`${page} .um-secret-err`)})?.textContent ?? '').includes(${J(`${NAME} is no longer saved`)})`, 15_000);
    await app.until(`![...document.querySelectorAll(${J(`${page} .vfd-r`)})].some((i) => i.dataset.name === ${J(NAME)})`, 10_000);
    assert.equal((await offered()).includes(NAME), false, "not offered while it is not saved");
    assert.equal(await app.run(`!!document.querySelector(${J(`${page} .vfd-r[aria-selected=true]`)})`), false, "nothing left picked");
    // The read the refusal forced is in, and lists nothing under the name.
    await app.until(said(`!g.secrets.some((x) => x.name === ${J(NAME)})`), 15_000);
    // A new one pasted instead: "Save secret", never Replace, for a name the hub has not got.
    if ((await mode()) !== "paste") assert.ok(await seg("New value"), "the way to paste");
    await app.until(`document.querySelector(${J(sec)})?.dataset.mode === 'paste'`, 5_000);
    assert.match(await app.run(`document.querySelector(${J(primary)}).textContent`), /Save secret/);
    assert.equal(rows(app.hub, "ask").find((a) => a.id === ask)?.state, "open", "nothing was answered");

    step("saved again on the hub; a paste refused as secret_exists reads the hub afresh, which lists it again");
    keep(app.hub, NAME, ["second", "value", "kept"].join("-"));
    await app.run(`document.querySelector(${J(`${page} .um-secret-in`)}).focus(); true`);
    await app.send("Input.insertText", { text: VALUE });
    await app.until(`(document.querySelector(${J(`${page} .um-secret-n`)})?.textContent ?? '').includes('characters')`, 5_000);
    await press(primary);
    await app.until(`!!document.querySelector('.um-secret-rs')`, 15_000);
    await press(".um-secret-rs .um-secret-keep");
    await app.until(`!document.querySelector('.um-secret-rs')`, 5_000);
    await app.until(said(`g.secrets.some((x) => x.name === ${J(NAME)} && x.reachable === true)`), 15_000);

    step("offered again: back From vault, the value under the member's hand untouched");
    await app.until(`[...document.querySelectorAll(${J(`${page} .vfd-r`)})].some((i) => i.dataset.name === ${J(NAME)})`, 10_000);
    assert.equal((await offered())[0], NAME, "the asked name, first again");
    assert.equal(await mode(), "paste", "never switched away from a value under the member's hand");
    assert.equal(await app.run(`document.querySelector(${J(`${page} .um-secret-in`)}).value`), VALUE);
    assert.match(await app.run(`document.querySelector(${J(primary)}).textContent`), new RegExp(`Replace ${NAME}`), "saved again: a paste would replace it");

    step("picked and used");
    assert.ok(await seg("From vault"));
    await app.until(`document.querySelector(${J(sec)})?.dataset.mode === 'saved'`, 5_000);
    await app.run(`(() => { const i = [...document.querySelectorAll(${J(`${page} .vfd-r`)})].find((x) => x.dataset.name === ${J(NAME)}); i?.click(); return !!i; })()`);
    await app.until(`new RegExp(${J(`Use ${NAME}`)}).test(document.querySelector(${J(primary)}).textContent)`, 5_000);
    await press(primary);
    await app.until(`!!document.querySelector(${J(`${page} .um-secret[data-mode=sealed]`)})`, 20_000);
    const answer = rows(app.hub, "ask").find((a) => a.id === ask)?.parts[0].answer?.value;
    assert.equal(answer?.kept, NAME);
    assert.equal(answer?.how_kept, "used_saved");
    assert.match(await app.run(`document.querySelector(${J(`${page} .um-secret-done`)}).textContent`), new RegExp(`Using saved ${NAME}`));
    assert.equal(await app.run(`document.documentElement.outerHTML.includes(${J(VALUE)}) || [...document.querySelectorAll('textarea, input')].some((el) => String(el.value).includes(${J(VALUE)}))`), false, "the pasted value left nowhere");
  } finally {
    await app.close();
  }
});

// What the tests of a refusal share: `root`, the part as the page finds it (on the ask's page, or its card in a thread).
const errIn = (root) => `${root}?.querySelector('.um-secret-bar .um-secret-err:not([hidden])')`;
const priIn = (root) => `${root}?.querySelector('.um-secret-bar .u-btn.pri')`;
const fieldIn = (root, key) => `${root}?.querySelector(${J(`.um-secret-typed [data-key="${key}"] .vf-in`)})`;
const clickOn = (app, el) => app.run(`(() => { const b = ${el}; if (!b) throw new Error('no such button'); b.click(); return true; })()`);
const phone = async (app) => {
  await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
  await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
};
/** A secret kept already under `name` (none: `kept` left out), then asked for in the seeded thread. */
const askFor = (hub, { name, kind, kept, what, fields }) => {
  const thread = rows(hub, "thread").find((t) => t.title === "Weekend plans" && !t.project)?.id;
  assert.ok(thread, "the seeded thread");
  if (kept) {
    const saved = cmd(hub, "secret.save", { name, kind, value: J(kept) });
    assert.ok(saved.ok !== false, J(saved).slice(0, 400));
  }
  const title = `Update ${name}`;
  const out = cmd(hub, "ask.raise", { thread, title, context: "The monthly bills are due this week, and paying them needs this.", parts: [{ id: "s", kind: "secret", name, what, secret_kind: kind, ...(fields ? { fields } : {}) }] });
  assert.ok(out.ok !== false, J(out).slice(0, 400));
  const ask = rows(hub, "ask").find((a) => a.title === title && a.state === "open")?.id;
  assert.ok(ask, "raised");
  return { ask, thread, kept: !!kept, root: `document.querySelector(${J(`.main.akv[data-ask="${ask}"]`)})` };
};
/** Open to type in. One kept already has opened on From vault by then: heard later, its name would take the part back there. */
const openAsk = async (app, { ask, root, kept }) => {
  await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/inbox/${ask}` });
  await app.until(`!!${root}?.querySelector('${kept ? ".um-secret-seg" : ".um-secret-typed"}')`, 30_000);
};
/** New value picked, where the part opened on From vault, and each field typed in. */
const typeNew = async (app, root, typed) => {
  await app.run(`([...(${root}?.querySelectorAll('.um-secret-seg [data-slot=segmented-control-item]') ?? [])].find((x) => x.textContent.trim() === 'New value')?.click(), true)`);
  await app.until(`!!${root}?.querySelector('.um-secret-typed:not([hidden]) .vf-in')`, 10_000);
  for (const [key, text] of Object.entries(typed)) {
    await app.run(`(${fieldIn(root, key)}.focus(), true)`);
    await app.send("Input.insertText", { text });
  }
};
/** The button pressed and Replace said yes to. */
const replace = async (app, root) => {
  await clickOn(app, priIn(root));
  await app.until(`!!document.querySelector('.um-secret-rs .u-btn.danger')`, 10_000);
  await clickOn(app, `document.querySelector('.um-secret-rs .u-btn.danger')`);
  await app.until(`!document.querySelector('.um-secret-rs')`, 10_000);
};
/** Where the words can be read down to, in a thread: the fade over the composer (28px, thread-reading.css) begins there. */
const THREAD_FOOT = `(document.querySelector('#msg').closest('.th').querySelector(':scope > .desk').getBoundingClientRect().top - 28)`;
/** Emptied as a person empties it: all of it selected and deleted. */
const empty = (app, el) => app.run(`(() => { const f = ${el}; f.focus(); f.select(); return document.execCommand('delete') && f.value === ''; })()`);
// A login with the most websites one holds: another one is refused, with a line of its own.
const FULL_LOGIN = { kind: "password", what: "The supplier portal's login", kept: { username: "sam", password: ["kept", "before"].join("-"), urls: Array.from({ length: 32 }, (_, i) => `https://site${i + 1}.example.com`) } };
const ONE_MORE = { password: ["new", "value"].join("-"), url: "https://portal.example.org" };

test("on the phone what a refusal says is on the screen, not under its foot; done as it says, it goes, and Replace saves", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await phone(app);
    const it = askFor(app.hub, { name: "browser-test-login", ...FULL_LOGIN });
    const { root } = it;
    await openAsk(app, it);
    await typeNew(app, root, ONE_MORE);
    // The button at the screen's foot, as a thumb leaves it: the bar grows past the foot as the words come.
    await app.run(`(${priIn(root)}.scrollIntoView({ block: "end" }), true)`);
    await replace(app, root);
    await app.until(`!!${errIn(root)}?.textContent.trim()`, 20_000);
    assert.equal(await app.run(`${errIn(root)}.textContent`), "browser-test-login already has 32 websites, the most a login can hold. Leave the website blank, or remove one in Settings, Vault.");
    const at = `(() => { const r = ${errIn(root)}.getBoundingClientRect(); return { top: r.top, bottom: r.bottom, foot: innerHeight }; })()`;
    await app.until(`(() => { const r = ${at}; return r.top >= 0 && r.bottom <= r.foot; })()`, 3_000).catch(() => {});
    const r = await app.run(at);
    assert.ok(r.top >= 0 && r.bottom <= r.foot, `the words are on the screen: ${J(r)}`);

    step("Website cleared: the refusal goes, and Replace saves the new password");
    assert.equal(await empty(app, fieldIn(root, "url")), true);
    await app.until(`!${errIn(root)}`, 3_000).catch(() => {});
    assert.equal(await app.run(`!!${errIn(root)}`), false, "the refusal went with the edit");
    assert.equal(await app.run(`${fieldIn(root, "password")}.value`), ONE_MORE.password, "the password is still there");
    await replace(app, root);
    await app.until(`!!${root}?.querySelector('.um-secret[data-mode=sealed]')`, 20_000);
    assert.equal(rows(app.hub, "ask").find((a) => a.id === it.ask)?.parts[0].answer?.value?.how_kept, "replaced");
  } finally {
    await app.close();
  }
});

test("past 16 fields: what the refusal says stays as the fields are emptied, until one is typed in", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const kept = { fields: Object.fromEntries(Array.from({ length: 15 }, (_, i) => [`field${i + 1}`, "kept"])) };
    const it = askFor(app.hub, { name: "browser-test-bank", kind: "custom", what: "The bank's sign-in", kept, fields: [{ key: "user", label: "User number", input: "text" }, { key: "pin", label: "PIN", input: "secret" }] });
    const { root } = it;
    await openAsk(app, it);
    await typeNew(app, root, { user: "1234567", pin: "0000" });
    await replace(app, root);
    await app.until(`!!${errIn(root)}?.textContent.trim()`, 20_000);
    await new Promise((r) => setTimeout(r, 600));
    assert.deepEqual(await app.run(`[${fieldIn(root, "user")}.value, ${fieldIn(root, "pin")}.value]`), ["", ""], "the fields are emptied");
    assert.match(await app.run(`${errIn(root)}?.textContent ?? ''`), /^With what browser-test-bank already holds, this is over 16 fields\. .+ has to ask for another name\.$/);
    await app.run(`(${fieldIn(root, "user")}.focus(), true)`);
    await app.send("Input.insertText", { text: "1" });
    await app.until(`!${errIn(root)}`, 3_000);
  } finally {
    await app.close();
  }
});

test("a custom secret whose fields are all optional: typed in, then cleared, it is not sent", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 1440, height: 900, hover: true, signal: t.signal });
  try {
    const it = askFor(app.hub, { name: "browser-test-optional", kind: "custom", what: "The feed's keys, if it has any", fields: [{ key: "id", label: "ID", input: "text", required: false }, { key: "hash", label: "Hash", input: "secret", required: false }] });
    const { root } = it;
    await openAsk(app, it);
    await typeNew(app, root, { id: "abc" });
    const off = `${priIn(root)}?.getAttribute('aria-disabled')`;
    await app.until(`${off} === null`, 5_000);
    assert.equal(await empty(app, fieldIn(root, "id")), true);
    await app.until(`${off} === 'true'`, 3_000).catch(() => {});
    assert.equal(await app.run(off), "true", "blank again, there is nothing to save");
    await clickOn(app, priIn(root));
    await new Promise((r) => setTimeout(r, 1_000));
    assert.equal(await app.run(`!!${errIn(root)}`), false, "nothing was sent, so nothing was refused");
    assert.equal(rows(app.hub, "ask").find((a) => a.id === it.ask)?.state, "open");
    await app.run(`(${fieldIn(root, "id")}.focus(), true)`);
    await app.send("Input.insertText", { text: "abc" });
    await app.until(`${off} === null`, 5_000);
    await clickOn(app, priIn(root));
    await app.until(`!!${root}?.querySelector('.um-secret[data-mode=sealed]')`, 20_000);
  } finally {
    await app.close();
  }
});

test("on the phone a card in its thread: what a refusal says is clear of the composer, and stays there", { timeout: 300_000 }, async (t) => {
  const app = await openApp({ width: 390, height: 844, signal: t.signal });
  try {
    await phone(app);
    const { thread } = askFor(app.hub, { name: "browser-test-card", ...FULL_LOGIN });
    // Another card under it: at the thread's end, its hold on that end would bring the words up by itself.
    askFor(app.hub, { name: "browser-test-next", kind: "password", what: "The next login" });
    const root = `[...document.querySelectorAll('.um-secret-inl')].find((x) => x.textContent.includes('browser-test-card'))`;
    await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/#/t/${thread}` });
    await app.until(`!!${root}?.querySelector('.um-secret-seg') && document.querySelectorAll('.um-secret-inl').length > 1`, 30_000);
    await typeNew(app, root, ONE_MORE);
    await app.run(`(document.activeElement?.blur(), true)`);
    // Past the opening, when the thread holds itself at its end whatever is done.
    await new Promise((r) => setTimeout(r, 2_500));
    // Scrolled up by the reader's own hand until the button stands just above the composer.
    const gap = `(document.querySelector('#msg').closest('.th').querySelector(':scope > .desk').getBoundingClientRect().top - ${priIn(root)}.getBoundingClientRect().bottom)`;
    for (let i = 0; i < 12 && Math.abs((await app.run(gap)) - 6) > 4; i++) {
      await app.send("Input.dispatchMouseEvent", { type: "mouseWheel", x: 195, y: 300, deltaX: 0, deltaY: Math.round(6 - (await app.run(gap))) });
      await new Promise((r) => setTimeout(r, 400));
    }
    const before = await app.run(gap);
    assert.ok(before >= 0 && before < 24, `the button just above the composer: ${before}`);
    await replace(app, root);
    await app.until(`!!${errIn(root)}?.textContent.trim()`, 20_000);
    const seen = `(() => {
      const e = ${errIn(root)};
      const r = e.getBoundingClientRect();
      const on = (x, y) => e.contains(document.elementFromPoint(x, y));
      return { top: r.top, bottom: r.bottom, foot: ${THREAD_FOOT}, uncovered: on(r.left + 8, r.top + 3) && on(r.left + 8, r.bottom - 3) };
    })()`;
    const clear = (r) => r.top >= 0 && r.bottom <= r.foot && r.uncovered;
    await app.until(`(() => { const r = ${seen}; return r.top >= 0 && r.bottom <= r.foot && r.uncovered; })()`, 3_000).catch(() => {});
    let r = await app.run(seen);
    assert.ok(clear(r), `the words are clear of the composer: ${J(r)}`);
    step(`the words clear of the composer: ${J(r)}`);
    // The thread's own hold on its end never takes them back.
    await new Promise((r) => setTimeout(r, 2_000));
    r = await app.run(seen);
    assert.ok(clear(r), `and stay there: ${J(r)}`);
  } finally {
    await app.close();
  }
});
