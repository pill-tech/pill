// OpenCode's own account, signed in once at the hub like every account harness, and a sign-in panel that says only
// what is true while a first sign-in waits or failed: no page and no hub. OpenCode is an account harness (Free or Go)
// with the Account / API Provider toggle; its static subscription is the hub's (`providers/opencode.json`); its
// windows read by their names; Models and Sign out wait for a sign-in there is; Copy says Copied; the sign-in page's
// button is never underlined.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const H = await load("settings/harnessAuth");
const M = await load("thread/modelHarnesses");
const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (path) => asEnglish(readFileSync(resolve(SRC, path), "utf8"));
const AUTH = read("settings/Auth.tsx");
const CSS = read("design/accounts.css");
/** A function's body in a source, from its `export function` to the closing brace at the line's start. */
const body = (src, name) => {
  const at = src.search(new RegExp(`export function ${name}\\b`));
  assert.ok(at >= 0, name);
  return src.slice(at, src.indexOf("\n}\n", at));
};

test("OpenCode is an account harness: its provider and every name it goes by, the toggle, both wires, pill-router", () => {
  assert.equal(H.ACCOUNT_HARNESSES.opencode, "opencode");
  for (const name of ["opencode", "OpenCode", "open-code", "opencode@2.0.22"]) {
    assert.equal(H.harnessId(name), "opencode", name);
    assert.equal(H.accountProviderOf(name), "opencode", name);
    assert.ok(H.accountCapable(name) && H.hasToggle(name) && !H.apiOnly(name) && !H.signsInOnNodes(name) && H.pillRouterCapable(name), name);
  }
  assert.deepEqual([...H.WIRES_FOR.opencode], ["anthropic", "openai_compatible"]);
  assert.ok(H.speaks("opencode", "anthropic") && H.speaks("opencode", "openai_compatible") && !H.speaks("opencode", "gemini"));
  // Pi alone runs on API providers alone now.
  assert.ok(H.apiOnly("pi") && !H.accountCapable("pi"));
  assert.deepEqual([...M.API_ONLY], ["pi"]);
  // Its sign-in is added under its provider's name and signed in at the hub, as Claude Code's or Muse Code's.
  const steps = H.signInSteps("opencode", [], { id: "opencode", format: "responses", address: "https://opencode.ai/zen/v1" });
  assert.deepEqual(steps.map((s) => s.name), ["account.add", "account.sign_in"]);
  assert.deepEqual(steps[0].args, { name: "opencode", provider: "opencode", kind: "sign_in", format: "responses", address: "https://opencode.ai/zen/v1", serves: { kind: "any" }, models: {} });
  // Once it holds one, Sign in again signs that one in again.
  const go = { name: "opencode", kind: "sign_in", provider: "opencode-go", state: "ok", plan: "Go" };
  assert.deepEqual(H.signInSteps("opencode", [go], { id: "opencode", format: "", address: "" }), [{ name: "account.sign_in", args: { account: "opencode" } }]);
  assert.deepEqual(H.effectiveAuth("opencode", [go], null), { mode: "account", account: go, explicit: false });
  assert.deepEqual(H.authWords(H.effectiveAuth("opencode", [go], null)), { words: "Signed in", bad: false });
  // Signed in, its sign-in can run turns; with none, it is not set up.
  assert.ok(M.setUp("opencode", { mode: "account", account: go, explicit: false }));
  assert.ok(!M.setUp("opencode", { mode: "account", account: null, explicit: true }));
});

test("every account harness signs in once, at the hub: none on each node", () => {
  assert.deepEqual([...H.SIGNS_IN_ON_NODES], []);
  assert.deepEqual(Object.keys(H.ACCOUNT_HARNESSES).sort(), ["antigravity", "claude-code", "codex", "codex-security", "muse", "opencode"]);
  for (const h of Object.keys(H.ACCOUNT_HARNESSES)) {
    assert.ok(!H.signsInOnNodes(h), h);
    assert.deepEqual(H.accountViews(h, false, true), { account: true, nodes: false }, h);
    assert.ok(H.TOGGLE_HARNESSES.includes(h), `${h} has the toggle`);
  }
});

test("OpenCode's static subscription is the hub's provider file, offered until the hub answers", async () => {
  const sub = AUTH.match(/\{\s*id: "opencode",[\s\S]*?\n {2}\},/)?.[0] ?? "";
  assert.ok(sub, "an OpenCode entry in SUBSCRIPTIONS");
  for (const line of [
    'name: "OpenCode"',
    'provider: "opencode"',
    'aliases: ["opencode-go", "opencode-zen"]',
    'plans: ["Free", "Go"]',
    'format: "responses"',
    'address: "https://opencode.ai/zen/v1"',
    'harness: ["opencode"]',
    'paste: ""',
    'signIn: "oauth"',
    'ways: ["device"]',
    'source: "discovered"',
  ])
    assert.ok(sub.includes(line), line);
  // A way in is one the sign-in knows (`SignInWay`): `device`, as the hub lists OpenCode's (`sign_in_ways`).
  assert.match(AUTH, /ways\?: SignInWay\[\];/);
  const A = await load("settings/authModel");
  assert.equal(A.signInMode({ ways: ["device"], oauth: true }), "device", "a device code from the static entry alone");
  // The hub's own provider file, where this checkout has it, says the same address, format and plans.
  let file = null;
  try {
    file = JSON.parse(readFileSync(resolve(SRC, "../../../providers/opencode.json"), "utf8"));
  } catch {}
  if (file) {
    assert.equal(file.address, "https://opencode.ai/zen/v1");
    assert.equal(file.format, "responses");
    assert.deepEqual(file.plans.map((p) => p.name).sort(), ["Free", "Go"]);
  }
});

test("a window reads by its name: 5-hour, Weekly and Monthly, each kept to a model by both, a provider's own as it is", () => {
  // `windowName` and the tables it reads, as Auth.tsx has them, compiled on their own.
  const start = AUTH.indexOf("const WINDOW_NAMES");
  const end = AUTH.indexOf("\n}\n", AUTH.indexOf("export function windowName")) + 3;
  assert.ok(start > 0 && end > start, "windowName and its tables");
  const src = AUTH.slice(start, end).replaceAll("export ", "");
  const windowName = new Function("bracketed", `${ts.transpileModule(src, { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText}; return windowName;`)((words, inner) => `${words} (${inner})`);
  const cases = [
    ["five_hour", "5-hour"],
    ["seven_day", "Weekly"],
    ["monthly", "Monthly"],
    // Claude's own scoped windows.
    ["seven_day_opus", "Weekly (Opus)"],
    ["seven_day_sonnet", "Weekly (Sonnet)"],
    ["seven_day_oauth_apps", "Weekly (OAuth apps)"],
    ["five_hour_haiku", "5-hour (Haiku)"],
    // As the hub names them (`quota/claude.rs`, `quota/antigravity.rs`).
    ["fable-week", "Weekly (Fable)"],
    ["gemini-5h", "5-hour (Gemini)"],
    ["gemini-week", "Weekly (Gemini)"],
    ["gemini-argon-5h", "5-hour (Gemini Argon)"],
    ["gemini-argon-week", "Weekly (Gemini Argon)"],
    ["3p-5h", "5-hour (3P)"],
    ["3p-week", "Weekly (3P)"],
    ["gemini-day", "Daily (Gemini)"],
    ["gemini-3.8-flash-day", "Daily (Gemini 3.8 Flash)"],
    ["gemini-3.8-flash-quota", "Gemini 3.8 Flash quota"],
    ["gemini-4-neon-high-quota", "Gemini 4 Neon High quota"],
    // Anything else stays as named, a prototype's key among them.
    ["Session", "Session"],
    ["seven_dayish", "seven_dayish"],
    ["seven_day_", "seven_day_"],
    ["-week", "-week"],
    ["constructor", "constructor"],
    ["toString", "toString"],
    ["__proto__", "__proto__"],
    ["hasOwnProperty", "hasOwnProperty"],
  ];
  for (const [name, said] of cases) assert.equal(windowName(name), said, name);
  assert.match(AUTH, /const WINDOW_NAMES = \(\): ReadonlyMap<string, string> => new Map\(/, "a Map: a prototype's key is no window");
  const uw = body(AUTH, "UsageWindows");
  assert.match(uw, /const named = \(\) => windowName\(str\(w\.name\)\);/);
  assert.match(uw, /name=\{named\(\)\}/);
  assert.match(uw, /aria-label=\{`\$\{named\(\)\} used`\}/);
  // What a window covers is still read from its own name (`gemini-3.8-flash-day` over its one model).
  assert.match(AUTH, /const name = str\(w\.name\);\s*if \(!models\.length \|\| \(models\.length === 1 && name\.startsWith\(models\[0\]!\)\)\) return "";/);
});

test("a first sign-in waiting or failed shows no Models and no Sign out; one that ended offers Remove; a lapsed one keeps Sign out", () => {
  // The rule itself, as harnessAuth.ts exports it.
  assert.equal(H.hadSignIn({ state: "sign_in", credential: "", plan: "" }), false, "a first sign-in waiting, failed or called off");
  assert.equal(H.hadSignIn({ state: "sign_in" }), false, "an older row with neither");
  assert.equal(H.hadSignIn({ state: "sign_in", credential: "stored", plan: "" }), true, "a sign-in that lapsed");
  assert.equal(H.hadSignIn({ state: "sign_in", credential: "", plan: "Max" }), true, "one with a plan kept");
  assert.equal(H.hadSignIn({ state: "ok" }), true, "signed in");
  assert.equal(H.hadSignIn(null), false);
  assert.ok(!/export const hadSignIn/.test(AUTH), "one rule, harnessAuth.ts's");
  // Never signed in: not set up on the harness's row, never a fault; lapsed: Sign in again.
  const first = { name: "opencode", kind: "sign_in", provider: "opencode", state: "sign_in", credential: "", plan: "" };
  assert.deepEqual(H.authWords({ mode: "account", account: first, explicit: true }), { words: "Not set up", bad: false });
  assert.deepEqual(H.authWords({ mode: "account", account: { ...first, credential: "stored" }, explicit: true }), { words: "Sign in again", bad: true });
  const panel = body(AUTH, "AccountPanel");
  // Never a model list in the panel (one Models section a page, #32222): the harness's page lists them in its own Models
  // section, and the account's page in a Models section of its own, once it is signed in, never the empty heading and
  // Add a model before.
  assert.doesNotMatch(panel, /<ModelsPanel\b/, "no model list inside the account panel");
  const page = body(read("settings/Harnesses.tsx"), "AccountPage");
  assert.match(page, /<Show when=\{signedIn\(acct\(\)\)\}>\s*<Sec title="Models" id=\{ids\.models\} class="u-set-sec acx-models-sec">\s*<ModelsPanel account=\{acct\(\)\} sub=\{subFor\(providerOf\(acct\(\)\)\)\} discovers=\{accountDiscovers\(acct\(\)\) && !isLeased\(acct\(\)\)\} labelledBy=\{ids\.models\} \/>\s*<\/Sec>\s*<\/Show>/);
  // The discovered rule is one, Auth.tsx's.
  assert.match(AUTH, /export function accountDiscovers\(account: Row\): boolean \{\s*return modelSourceOf\(str\(account\.name\)\) === "discovered" \|\| subFor\(providerOf\(account\)\)\?\.source === "discovered";\s*\}/);
  // Sign out (and the footer) where there is a sign-in to leave; Remove, asked nothing, where a first one ended.
  assert.match(panel, /<Show when=\{!isLeased\(a\(\)\) && hadSignIn\(a\(\)\)\}>\s*<div class="u-set-foot acx-acts">/);
  assert.match(panel, /<Show when=\{!isLeased\(a\(\)\) && !hadSignIn\(a\(\)\) && !waiting\(\) && !starting\(\)\.busy\}>\s*<div class="u-set-foot acx-acts">\s*<Btn aria-label=\{`Remove sign-in: \$\{props\.label\}`\} disabled=\{rm\.busy\(\)\} onClick=\{\(\) => void removeFirst\(\)\}>\s*Remove sign-in\s*<\/Btn>\s*<\/div>\s*<Why why=\{rm\.why\(\)\} \/>/);
  // Its own words when it can't, and removed only at the revision shown (never one signed in meanwhile).
  assert.match(panel, /const rm = useAct\("Couldn't remove sign-in"/);
  assert.match(panel, /const removeFirst = async \(\) => \{[\s\S]*?added = "";[\s\S]*?rm\.act\("account\.remove", \{ account: was \}, \{ kind: "account", row: a \}\)[\s\S]*?readAccounts\(\)/);
  // A row removed here is added again on the next Sign in, never signed in where it is gone.
  assert.match(panel, /createEffect\(account, \(a\) => \{[^}]*if \(a \|\| hadRow\) added = "";\s*hadRow = !!a;\s*\}\);/);
  // Its line: Not signed in (or its cause) for one never signed in, never "Sign in again"; a device code is not said twice.
  assert.match(panel, /if \(!signedIn\(a\) && !hadSignIn\(a\)\) return \{ line: plainWords\(a\.cause, "Not signed in"\), bad: !!str\(a\.cause\)\.trim\(\)/);
  assert.match(panel, /mode\(\) === "device" \? \(link\(\)\?\.code \? "Finish signing in" : "Waiting for the code"\)/);
  assert.ok(!/`Enter code \$\{/.test(panel), "the code said once, large, under the row");
  // A sign-in the member called off is never said as a failure, even where this device holds its link.
  assert.match(panel, /if \(e && \/called off\/i\.test\(str\(e\.cause\)\)\) return undefined;\s*if \(link\(\)\) return e;/);
  // Cancel on a first sign-in takes its row with it.
  const si = body(AUTH, "SignInPanel");
  assert.match(si, /const first = !hadSignIn\(props\.account\);\s*void off\.act\("account\.cancel_sign_in", \{ account: name\(\) \}\)\.then\(\(ok\) => \{\s*if \(!ok \|\| !first\) return;[\s\S]*?const row = props\.account;\s*if \(!row \|\| hadSignIn\(row\)\) return;\s*const was = str\(row\.name\);[\s\S]*?send\("account\.remove", \{ account: was \}, \{ expect: \[\{ row: \{ kind: "account", id: was \}, rev: Number\(row\.rev \?\? 0\) \}\] \}\)/);
  // Models counts no fault for it.
  const H2 = read("settings/Harnesses.tsx");
  assert.match(H2, /return hadSignIn\(a\) \|\| !!str\(a\.cause\)\.trim\(\) \? \{ value: "Sign in again", fault: true \} : \{ value: "Not signed in", fault: false \};/);
  // One the hub gave a cause (a node's sign-in it retired) is a fault on its harness's row too, as on its page.
  assert.deepEqual(H.authWords({ mode: "account", account: { ...first, cause: "retired: node-held sign-in" }, explicit: true }), { words: "Sign in again", bad: true });
});

test("Copy copies with the app's own copy and says Copied for a moment; a screen reader hears Code copied once", () => {
  const si = body(AUTH, "SignInPanel");
  assert.match(AUTH, /export const COPIED_MS = 1500;/);
  assert.match(AUTH, /import \{ copyText \} from "\.\.\/clipboard";/);
  assert.match(si, /const \[copied, setCopied\] = createSignal\(false\);/);
  assert.match(si, /void copyText\(code\)\.then\(\(ok\) => \{\s*if \(ok !== true\) return;\s*setCopied\(true\);\s*clearTimeout\(copiedFor\);\s*copiedFor = setTimeout\(\(\) => setCopied\(false\), COPIED_MS\);/);
  assert.ok(!/navigator\.clipboard/.test(si), "never the browser's clipboard alone");
  assert.match(si, /onCleanup\(\(\) => clearTimeout\(copiedFor\)\);/);
  // Its name stays the same; what it shows is hidden from a screen reader, which hears one status, only as it copies.
  assert.match(si, /aria-label=\{`Copy the code \$\{code\(\)\}`\} onClick=\{\(\) => copy\(code\(\)\)\}>/);
  assert.match(si, /<span aria-hidden="true">\{copied\(\) \? "Copied" : "Copy"\}<\/span>/);
  assert.match(si, /<span class="sr" role="status" aria-live="polite">\s*\{copied\(\) \? "Code copied" : ""\}\s*<\/span>/);
  assert.match(si, /<Ic i=\{copied\(\) \? "i-check" : "i-copy"\} class="ic s" \/>/);
});

test("the sign-in page's button is never underlined, wherever it stands; Copy keeps its width", () => {
  assert.match(CSS, /\.acx :is\(a, button\)\.btn\.acx-go\{[^}]*text-decoration:none/);
  assert.match(CSS, /a\.btn\.acx-go,a\.btn\.acx-go:is\(:link, :visited, :hover, :focus, :focus-visible, :active\)\{text-decoration:none\}/);
  assert.match(CSS, /\.acx \.acx-code-row > \.btn\.acx-cp \{\s*justify-content: center;\s*min-width: 104px;\s*\}/);
  // The sign-in's row keeps its name whole (never `Ope` / `nCo` / `de` beside a long failure), its status and button one
  // group beside it or under it, and a phone's failure the whole width under the name.
  assert.match(CSS, /\.acx \.acx-rows \.acx-state \.u-row-n \{\s*white-space: nowrap;\s*overflow-wrap: normal;\s*word-break: normal;\s*\}/);
  assert.match(CSS, /\.acx \.acx-rows \.acx-state \.u-row > \.u-row-t \{\s*flex: 1 0 auto;\s*\}/);
  assert.match(CSS, /html\[data-u-at="phone"\] \.acx \.acx-rows \.acx-state \.u-row:has\(\.u-set-v\.fault\) > \.u-row-e \{\s*flex-basis: 100%;/);
  // One rule says an underline never shows; the old scoped one it covers is gone.
  assert.ok(!CSS.includes(".acx a.btn.acx-go:is(:hover, :focus, :visited){text-decoration:none}"));
});

test("onboarding says who OpenCode and Muse Code sign in with", async () => {
  const D = await load("onboarding/data");
  assert.deepEqual(
    D.HARNESSES.map((h) => [h.id, h.account ?? null]),
    [
      ["claude-code", "Claude"],
      ["codex", "ChatGPT"],
      ["antigravity", "Google"],
      ["opencode", "OpenCode"],
      ["pi", null],
      ["muse", "Meta"],
    ],
  );
});

test("the hub's sign-in link leaves the member on the harness's page, the account's page or onboarding; elsewhere it opens the account's page", () => {
  const S = (at) => ["models", ...at];
  const claudeMax = { name: "Claude Max", kind: "sign_in", provider: "Anthropic", state: "sign_in", plan: "Max" };
  const codex = { name: "codex", kind: "sign_in", provider: "codex", state: "sign_in" };
  const key = { name: "OpenRouter", kind: "key", api: { wire: "openai_compatible" } };
  // On the harness's own page: its sign-in by name, one named for its provider before its row comes in, or its row.
  assert.ok(H.signInLinkStays("settings-page", S(["opencode"]), "opencode", []), "OpenCode, no row yet");
  assert.ok(H.signInLinkStays("settings-page", S(["opencode"]), "opencode-2", []), "the next free name");
  assert.ok(H.signInLinkStays("settings-page", S(["muse"]), "muse", []), "Muse Code, no row yet");
  assert.ok(H.signInLinkStays("settings-page", S(["claude-code"]), "claude", []), "Claude Code, no row yet");
  assert.ok(H.signInLinkStays("settings-page", S(["claude-code"]), "Claude Max", [claudeMax, key]), "Claude Code's own sign-in");
  assert.ok(H.signInLinkStays("settings-page", S(["codex"]), "codex", [codex]));
  // Another harness's sign-in, or an account no harness here signs in with: its own page.
  assert.ok(!H.signInLinkStays("settings-page", S(["codex"]), "Claude Max", [claudeMax, codex]));
  assert.ok(!H.signInLinkStays("settings-page", S(["claude-code"]), "opencode", []));
  assert.ok(!H.signInLinkStays("settings-page", S(["pi"]), "opencode", []), "Pi signs in with nothing");
  // On the account's own page: stays; another's page or another part of Models: goes.
  assert.ok(H.signInLinkStays("settings-page", S(["provider", "Claude Max"]), "Claude Max", [claudeMax]));
  assert.ok(!H.signInLinkStays("settings-page", S(["provider", "OpenRouter"]), "Claude Max", [claudeMax]));
  assert.ok(!H.signInLinkStays("settings-page", S([]), "codex", [codex]), "the page Models itself");
  assert.ok(!H.signInLinkStays("settings-page", S(["prices"]), "codex", [codex]));
  // Onboarding keeps the member in the guide; any other screen opens the account's page.
  assert.ok(H.signInLinkStays("onboarding", [], "opencode", []));
  assert.ok(!H.signInLinkStays("thread", [], "opencode", []));
  assert.ok(!H.signInLinkStays("settings-page", ["voice"], "opencode", []));
  // Settings asks it with the rows of the device's copy, and goes to the account's page only when it says no.
  const settings = read("settings/Settings.tsx");
  assert.match(settings, /if \(!signInLinkStays\(screen\.kind, settingsPath\(screen\), l\.account, accounts\)\) go\(settingsAt\("models", "provider", l\.account\)\);/);
  // The device's copy keeps a list per spec: Models and onboarding watch the accounts by name, so that list first.
  assert.match(settings, /const keys = p\.list\(\{ kind: "account", order: \[\{ field: "name" \}\] \}\) \?\? p\.list\(\{ kind: "account" \}\) \?\? \[\];/);
});

test("an account named only as its provider is titled as people know it", () => {
  for (const n of ["opencode", "muse", "codex", "codex-2", "claude", "google-antigravity", "OpenCode"]) assert.ok(H.namedAsProvider(n), n);
  for (const n of ["Claude Max", "Antigravity Ultra", "my-work", ""]) assert.ok(!H.namedAsProvider(n), n);
  assert.equal(H.accountLabel({ name: "opencode", kind: "sign_in", provider: "opencode" }), "OpenCode");
  assert.equal(H.accountLabel({ name: "muse", kind: "sign_in", provider: "muse" }), "Muse");
  assert.match(read("settings/Harnesses.tsx"), /label: isApiProvider\(a\) \? str\(a\.name\) : isLeased\(a\) \? LEASED_PROVIDER_LABEL\(\) : namedAsProvider\(str\(a\.name\)\) \? accountLabel\(a\) : providerLabel\(a\)/);
});

test("one model list a page (#32222): the account panel lists none, Manage account opens the account's own page, whose Models is a section of its own", () => {
  const panel = body(AUTH, "AccountPanel");
  const harnesses = read("settings/Harnesses.tsx");
  const harnessPage = body(harnesses, "HarnessPage");
  const accountPage = body(harnesses, "AccountPage");
  const step = read("onboarding/HarnessesStep.tsx");
  // The panel: status, its sign-in and its actions alone, never ModelsPanel (the harness's page listed two before).
  assert.doesNotMatch(panel, /<ModelsPanel\b/);
  assert.match(panel, /onManageAccount\?: \(accountName: string\) => void;/);
  // Manage account calls back with the account's own name, beside Sign in again where it is signed in and nothing waits,
  // and alone under a leased account (nothing to sign in to there); never without the callback.
  assert.match(panel, /const manage = \(label: string\) => \(\s*<Btn class="acx-manage" aria-label=\{`Manage account: \$\{label\}`\} onClick=\{\(\) => props\.onManageAccount\?\.\(name\(\)\)\}>\s*Manage account\s*<\/Btn>/);
  assert.match(panel, /<Show when=\{props\.onManageAccount && !waiting\(\) && signedIn\(a\(\)\)\}>\{manage\(props\.label\)\}<\/Show>\s*<Show when=\{!waiting\(\) && signedIn\(a\(\)\)\}>\s*<Btn aria-label=\{`Sign in again: \$\{props\.label\}`\}/);
  assert.match(panel, /<Show when=\{props\.onManageAccount\}>\s*<div class="u-set-foot acx-acts">\{manage\(props\.label\)\}<\/div>/);
  // The harness's page: Source holds the panel with Manage account to the account's page, and no model list; its one
  // Models section is HarnessModels', in every source mode.
  assert.match(harnessPage, /const manageAccount = props\.go \? \(name: string\) => props\.go!\("models", \["provider", name\]\) : undefined;/);
  assert.match(harnessPage, /<AccountPanel harness=\{props\.harness\} label=\{props\.label\} accounts=\{props\.accounts\} onManageAccount=\{manageAccount\} \/>/);
  assert.doesNotMatch(harnessPage, /<ModelsPanel\b/);
  // The account's page: Account (no Manage account, it is that page), then Models, then Usage.
  assert.doesNotMatch(accountPage, /onManageAccount/);
  const at = (re) => accountPage.search(re);
  assert.ok(at(/<Sec title="Account"/) >= 0 && at(/<Sec title="Account"/) < at(/<Sec title="Models"/) && at(/<Sec title="Models"/) < at(/<Sec title="Usage"/), "Account, Models, Usage in order");
  // Onboarding: the panel compact, no Manage account and no models.
  assert.doesNotMatch(step, /onManageAccount|<ModelsPanel\b/);
  // ModelsPanel is drawn by pages alone: an API provider's, and an account's.
  assert.equal((AUTH.match(/<ModelsPanel\b/g) ?? []).length, 1, "ProviderPage's alone in Auth.tsx");
  assert.equal((harnesses.match(/<ModelsPanel\b/g) ?? []).length, 1, "AccountPage's alone in Harnesses.tsx");
});

test("ModelsPanel always stands in a page's Models section: labelledBy is required and it draws no heading of its own (#32222 residual)", () => {
  const models = body(AUTH, "ModelsPanel");
  assert.match(AUTH, /export function ModelsPanel\(props: \{ account: Row; sub: Sub \| undefined; discovers: boolean; \/\*\*[^*]*\*\/ labelledBy: string \}\)/);
  assert.doesNotMatch(models, /<h3\b|acx-sub|listedBy/, "no fallback Models heading: every caller passes its section's");
  assert.match(models, /<div class="acx-models" role="group" aria-labelledby=\{props\.labelledBy\}>/);
  assert.match(models, /<ul class="u-list acx-rows acx-ml" data-models aria-labelledby=\{props\.labelledBy\}>/);
});

test("the account panel's buttons are named by the words they show first (WCAG 2.5.3 Label in Name, #32222 residual)", () => {
  const panel = body(AUTH, "AccountPanel");
  // Manage account, Sign in again and the sign-in button: the visible words, then which account.
  assert.match(panel, /aria-label=\{`Manage account: \$\{label\}`\} onClick=\{\(\) => props\.onManageAccount\?\.\(name\(\)\)\}>\s*Manage account\s*</);
  assert.match(panel, /aria-label=\{`Sign in again: \$\{props\.label\}`\} onClick=\{\(\) => void start\(\)\}>\s*Sign in again\s*</);
  assert.match(panel, /aria-label=\{labelled\(label, props\.label\)\}/);
  assert.match(panel, /aria-label=\{`Remove sign-in: \$\{props\.label\}`\} disabled=\{rm\.busy\(\)\} onClick=\{\(\) => void removeFirst\(\)\}>\s*Remove sign-in\s*</);
  assert.doesNotMatch(panel, /`Manage \$\{label\} account`|`Sign in to \$\{props\.label\} again`|`Remove \$\{props\.label\}'s sign-in`/);
});

test("onboarding's provider picker is named by the label it shows (WCAG 2.5.3 Label in Name, #33290 residual)", () => {
  // The guide's own rows and Settings' picker alike: the row reads "Provider" and its select's name carries that word.
  const step = read("onboarding/HarnessesStep.tsx");
  assert.match(step, /<ApiSources harness=\{name\(\)\} label=\{props\.label\}/);
  assert.doesNotMatch(step, /Choose provider|Choose a provider for/, "no button of its own whose name hides its words");
  for (const picker of [body(AUTH, "ApiPicker"), asEnglish(read("onboarding/ApiSources.tsx"))]) {
    assert.match(picker, /<Fact\s+class="u-set-choice"\s+name="Provider"/);
    const named = picker.match(/<Select\s+class="hx-sel"\s+aria-label=\{`([^`]*)`\}/);
    assert.ok(named, "the select is named");
    assert.match(named[1], /\bprovider\b/i, "its name holds the visible label Provider");
  }
});
