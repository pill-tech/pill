// A browser sign-in that gives a link and no code (Fly.io, Netlify, Heroku), beside the code ways (Railway,
// PlanetScale): what the bundled roster says of each, the sheet's words for a link, and what an older machine's refusal
// reads as there. No page: the sheet's source, and the modules that need none.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (rel) => readFileSync(resolve(SRC, rel), "utf8");
const { BUNDLED_MANIFESTS } = await load("settings/integrations/roster.gen");
const KINDS = source("settings/integrations/SetupKinds.tsx");
const at = KINDS.indexOf("function DeviceKind");
const DEVICE = KINDS.slice(at, KINDS.indexOf("\nfunction ", at + 10));

const WAYS = { flyctl: ["api_token", true], railway: ["api_token", false], netlify: ["api_token", true], heroku: ["api_token", true], planetscale: ["service_token", false] };

test("each of the five opens on its browser sign-in, its token one pick away and an old profile's own", () => {
  for (const [folder, [token, link]] of Object.entries(WAYS)) {
    const { auth, ...rest } = BUNDLED_MANIFESTS.find((m) => m.folder === folder);
    assert.deepEqual(auth.providers.map((w) => [w.id, w.name, w.flow]), [["browser", "Browser sign-in", "device_code"], [token, token === "api_token" ? "API token" : "Service token", "api_key_guided"]], folder);
    assert.equal(auth.providers_label, "How to connect", folder);
    assert.equal(auth.legacy_provider, token, folder);
    assert.equal(auth.providers[0].login_url_only, link || undefined, `${folder}: a link alone, or a code`);
    assert.equal(auth.providers[0].login_same_network, folder === "heroku" || undefined, `${folder}: approved from its machine's own network, or anywhere`);
    assert.deepEqual(auth.providers[0].login_complete_args, folder === "flyctl" ? ["auth", "login", "--code", "{code}"] : undefined, `${folder}: a code its page may show`);
    // How it is kept apart is the machine's business, never a screen's.
    assert.doesNotMatch(JSON.stringify({ auth, rest }), /isolate_home|login_terminal|client_id/, folder);
  }
});

test("a link alone is never spoken of as a code, and its wait is over once the link comes", () => {
  for (const w of [
    "`Getting a sign-in link from ${who}.`",
    '"Sign-in link ready"',
    '"This sign-in link expired."',
    '"Get a new link"',
    "Copy link",
    '"Link copied"',
    "aria-label={`Sign-in link for ${x.entry.name}`}",
    "Approve access in your browser",
    '"Get sign-in link"',
    "`Approve access on ${x.hostName()}'s network`",
    "`${who} only accepts approval from the same network as ${x.hostName()}.`",
  ])
    assert.ok(DEVICE.includes(w), w);
  assert.doesNotMatch(DEVICE, /Approve it in your browser|which you enter on its sign-in page/, "no idle sentence for what the button says");
  assert.match(DEVICE, /const ready = \(\) => !!\(found\(\)\.code \|\| found\(\)\.url\);/);
  assert.match(DEVICE, /const waits = useStoppable\(x, ready\);/, "no word of a stall once the link is shown");
  assert.match(DEVICE, /const now = page \? \{ \.\.\.f, code: undefined \} : f;/, "a stray word is never shown as its code");
  // The clock starts with whichever comes, and the link opens only through `openOut`, as a member's own press.
  assert.match(DEVICE, /else if \(now\.url && !now\.code && now\.url !== was\.url\) \{\s*setSeen\(Date\.now\(\)\);\s*setWent\(false\);\s*x\.say\("Sign-in link ready"\);/);
  assert.match(DEVICE, /\{ label: opens\(went\(\)\), icon: "i-open", on: visit \}/, "Open Fly.io, and again only once it was");
  assert.match(DEVICE, /const visit = \(\) => void \(openOut\(found\(\)\.url\) && setWent\(true\)\);/);
  assert.match(DEVICE, /<Show when=\{found\(\)\.expiresIn !== undefined\}>/, "a clock only where the sign-in said how long");
  assert.equal((DEVICE.match(/\{lasts\(\)\}/g) ?? []).length, 2, "one clock, drawn for a code and for a link");
});

test("the link and its copy button are pill-shaped on a flat step, with no line drawn round them", () => {
  const css = source("design/integrations.css");
  const rules = [...css.matchAll(/([^{}]*\.um-int-(?:code|approve)\b[^{}]*)\{([^{}]*)\}/g)];
  assert.ok(rules.length >= 4);
  for (const [, selector, body] of rules) assert.doesNotMatch(body, /(?:^|;)\s*(?:border|outline)(?:-(?:top|bottom|left|right|width))?:\s*[^;]*1px|box-shadow/, selector.trim());
  assert.match(css, /\.um-int-code > \.u-btn \{\s*flex: none;\s*border-radius: var\(--u-r-pill\);/);
});

test("a machine that needs updating says so in the sheet, in its own words", async () => {
  const { failureCopy } = await load("settings/integrations/failureCopy");
  for (const why of [
    "MacBook Pro runs a Pill from before this browser sign-in: update Pill on that machine, then try again",
    "MacBook Pro runs a Pill from before sign-ins that open their own window: update Pill on that machine, then try again",
    "MacBook Pro needs a newer Pill for this integration: update Pill on that machine, then try again",
  ])
    assert.equal(failureCopy(why, "The sign-in was not approved.", "hub").summary.replace(/\.$/, ""), why);
});
