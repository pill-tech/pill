// An approval's amount is drawn with the decimals the hub compares it by (NI-W6, waves/active #73554 E6): one ISO 4217
// table on both sides, never `Intl`'s own count, which draws IQD, HUF and IDR with none. No page.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const C = await load("asks/currency");
const S = await load("asks/spendApproval");
const P = await load("asks/preflightApproval");

test("the app's table is the hub's, code for code", () => {
  const list = (src, name) => [...(new RegExp(`const ${name}\\b[^=]*= \\[([^\\]]*)\\]`).exec(src) ?? assert.fail(`no ${name}`))[1].matchAll(/"([A-Z]{3})"/g)].map((m) => m[1]);
  const rs = readFileSync(resolve(HERE, "../../../crates/hub/src/integrations/preflight/hosted/bind.rs"), "utf8");
  const hub = rs.slice(rs.indexOf("fn minor_digits("), rs.indexOf("fn stripe_digits("));
  const app = readFileSync(resolve(HERE, "../src/asks/currency.ts"), "utf8");
  for (const [name, digits] of [["NONE", 0], ["THREE", 3], ["FOUR", 4]]) {
    const codes = list(hub, name);
    assert.ok(codes.length >= 2, name);
    assert.deepEqual(list(app, name), codes, name);
    for (const code of codes) assert.equal(C.minorDigits(code), digits, code);
  }
});

test("an amount in minor units is drawn as the hub says it", () => {
  // The same rows as the hub's `step_4_amounts_follow_their_currencys_decimals`.
  const rows = [["USD", 4900, "49.00"], ["EUR", 4900, "49.00"], ["JPY", 4900, "4900"], ["KWD", 1250, "1.250"], ["IQD", 1000, "1.000"], ["HUF", 490000, "4900.00"], ["IDR", 490000, "4900.00"], ["COP", 490000, "4900.00"], ["PKR", 490000, "4900.00"], ["ISK", 4900, "4900"], ["UGX", 4900, "4900"], ["CLF", 12345, "1.2345"]];
  // The figure alone, whatever the reader's language groups and points with.
  const point = new Intl.NumberFormat(undefined, { minimumFractionDigits: 1 }).formatToParts(1.5).find((p) => p.type === "decimal").value;
  const figure = (words) => words.split("").filter((c) => /\d/.test(c) || c === point).join("").replace(point, ".");
  for (const [code, minor, want] of rows) {
    assert.equal(figure(S.amountWords(minor, code)), want, code);
    assert.equal(P.money(minor, code.toLowerCase()), S.amountWords(minor, code), `${code}: the approval card`);
  }
  assert.equal(S.amountWords(null, "USD"), "");
  assert.equal(S.amountWords(2500, ""), "25.00");
  assert.match(C.minorWords(2500, "not a code"), /^25\.00 NOT A CODE$/);
});
