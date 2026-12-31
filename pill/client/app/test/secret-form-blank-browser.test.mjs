// The secret link's form (`secret-form/SecretForm.tsx`) in Chrome, pressed with nothing to send: the vault lab draws the
// real form over an intake that keeps what it is sent (`__vault.formSent`).
// - a custom secret whose fields are all optional is never sent blank, by the button or by Enter, nor once what was typed
//   is cleared or a failed send emptied it; the press goes to its first field; one field filled is enough;
// - a missing required field is still named under it by the same press.
//
//   CHROME=/path/to/chrome node --test test/secret-form-blank-browser.test.mjs

import { test, before, after } from "node:test";
import assert from "node:assert/strict";
import { freePort } from "./browser.mjs";
import { launchBrowser } from "./playwright-launch.mjs";
import { vaultLabServer } from "./vault-lab.mjs";

const skip = !process.env.CHROME && "CHROME is not set";
let server;
let browser;
let page;

const SEND = ".vf-send button";
const field = (key) => `.vf-f[data-key="${key}"] .vf-in`;
const sent = () => page.evaluate(() => globalThis.__vault.formSent ?? []);
const focused = () => page.evaluate(() => document.activeElement?.closest(".vf-f")?.dataset.key ?? null);
/** A mouse's press on the button. Forced: Playwright waits for `aria-disabled` to go, and a member's press does not. */
const press = () => page.click(SEND, { force: true });
const blur = () => page.evaluate(() => document.activeElement?.blur());
/** Two frames on: a send is made in the press's own turn, so one that was made is in by then. */
const settled = () => page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r()))));
const open = async (query) => {
  await page.goto(`http://127.0.0.1:${server.config.server.port}/test/fixtures/vault-lab/index.html?${new URLSearchParams({ surface: "form", kind: "custom", mode: "ink", ...query })}`);
  await page.waitForFunction(() => !!window.__vaultLab, null, { timeout: 60_000 });
};

before(async () => {
  if (skip) return;
  server = await vaultLabServer({ port: await freePort() });
  await server.listen();
  browser = await launchBrowser();
  page = await browser.newPage();
});
after(async () => {
  await browser?.close();
  await server?.close();
});

test("a custom secret whose fields are all optional is never sent blank from its link", { skip, timeout: 180_000 }, async () => {
  await open({ fields: "optional" });
  assert.equal(await page.getAttribute(SEND, "aria-disabled"), "true", "the button reads as unavailable");

  await press();
  await settled();
  assert.deepEqual(await sent(), [], "the button sends nothing");
  assert.equal(await focused(), "customer_id", "and the press goes to the first field");

  await blur();
  await page.focus(field("pin"));
  await page.keyboard.press("Enter");
  await settled();
  assert.deepEqual(await sent(), [], "nor does Enter in a field");
  assert.equal(await focused(), "customer_id");

  await page.focus("#vf-label");
  await page.keyboard.press("Enter");
  await settled();
  assert.deepEqual(await sent(), [], "nor Enter in the label, the form's own submit");

  await page.fill(field("pin"), "0000");
  await page.fill(field("pin"), "  ");
  await press();
  await settled();
  assert.deepEqual(await sent(), [], "nor what was typed, then cleared");
  assert.equal(await page.locator(".vf-form [aria-invalid]").count(), 0, "no optional field is called missing");

  // One is enough. Not taken, it empties the fields: the next press has nothing to send, and what was said stays.
  await page.evaluate(() => void (globalThis.__vault.formDown = true));
  await page.fill(field("pin"), "0000");
  await page.waitForSelector(`${SEND}:not([aria-disabled])`);
  await press();
  await page.waitForSelector(".vf-err:not([hidden])");
  const once = await sent();
  assert.deepEqual(once.map((b) => b.payload), [{ v: 1, kind: "custom", fields: { pin: "0000" } }]);
  const said = await page.textContent(".vf-err");
  assert.equal(await page.inputValue(field("pin")), "", "a failed send keeps no value");
  await press();
  await settled();
  assert.equal((await sent()).length, 1, "the emptied form is not sent");
  assert.equal(await page.textContent(".vf-err:not([hidden])"), said, "why it is empty is still said");

  await page.evaluate(() => void (globalThis.__vault.formDown = false));
  await page.fill(field("customer_id"), "88120931");
  await page.keyboard.press("Enter");
  await page.waitForSelector('[data-state="done"]');
  assert.deepEqual((await sent()).at(-1).payload, { v: 1, kind: "custom", fields: { customer_id: "88120931" } });
});

test("a missing required field is still named by the press", { skip, timeout: 180_000 }, async () => {
  await open({});
  await press();
  await page.waitForSelector('.vf-f[data-key="customer_id"] [role="alert"]', { timeout: 5000 });
  assert.deepEqual(await page.$$eval(".vf-form [aria-invalid]", (els) => els.map((e) => e.closest(".vf-f").dataset.key)), ["customer_id", "pin"]);
  assert.equal(await focused(), "customer_id");
  assert.deepEqual(await sent(), []);
});
