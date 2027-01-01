// pill-router as a first-class way in, with no page and no hub (#39412): what switching a harness off pill-router
// sends (its account; an API-only harness's first provider that can serve it, or nothing the hub would refuse), which
// harnesses pill-router can be offered for, and the source contracts of the surfaces that offer it (the guide's
// harnesses step and agent mode, Home's Getting started, Add provider, the connect page and pill-router's page).

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const H = await load("settings/harnessAuth");
const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const read = (f) => asEnglish(readFileSync(resolve(SRC, f), "utf8"));
const code = (f) => read(f).replace(/\/\/.*$|\/\*[\s\S]*?\*\//gm, "");
const api = (name, wire, state = "ok") => ({ name, kind: "key", state, api: { preset: "custom", label: name, wire, harnesses: [], tested: null } });

test("off pill-router: an account harness goes back to its account; Pi to an API provider, one on before one off, or nothing", () => {
  for (const h of ["claude-code", "codex", "opencode", "antigravity", "muse", "codex-security"]) assert.deepEqual(H.pillRouterOffArgs(h, []), { harness: h, mode: "account" }, h);
  // The hub refuses an account for an API-only harness, and an API route with no provider: nothing to send.
  assert.equal(H.pillRouterOffArgs("pi", []), null);
  assert.equal(H.setAuthArgs("pi", "account"), null, "Pi has no account");
  const off = api("Acme", "openai_compatible", "off");
  const on = api("Zeta", "openai_compatible");
  assert.deepEqual(H.pillRouterOffArgs("pi", [off, on]), { harness: "pi", mode: "api", provider: "Zeta" }, "one on before one off");
  assert.deepEqual(H.pillRouterOffArgs("pi", [off]), { harness: "pi", mode: "api", provider: "Acme" }, "one off rather than none");
  assert.deepEqual(H.pillRouterOffArgs("pi", [api("Beta", "openai_compatible"), api("Alpha", "openai_compatible")]), { harness: "pi", mode: "api", provider: "Alpha" }, "by name");
});

test("pill-router is offered for each harness it serves, never one left on its own sign-in", () => {
  for (const h of ["claude-code", "codex", "codex-security", "antigravity", "opencode", "pi", "muse"]) assert.equal(H.pillRouterRoutable(h), true, h);
  assert.equal(H.pillRouterRoutable("my-own-harness"), false);
});

test("the guide: pill-router folded under Advanced, a way in of each harness only once connected, neutral words, and no subscription pushed", () => {
  const step = code("onboarding/HarnessesStep.tsx");
  // Its section last, folded under Advanced (closed to start), connected in place with the shared connect
  // (`useRouterConnect`); how it stands said on the fold once it is connected.
  assert.equal(step.split("<RouterSection s={s} />").length, 2);
  assert.ok(step.indexOf("More harnesses") < step.indexOf("<RouterSection s={s} />"));
  assert.match(step, /const \[advanced, setAdvanced\] = createSignal\(false/);
  assert.match(step, /<CollapsibleTrigger class="onb-lk">\s*Advanced[\s\S]*?<Show when=\{s\.pillRouter\(\)\}>[\s\S]*?\{routerTag\(s\.pillRouter\(\)\)\}[\s\S]*?<CollapsiblePanel>\s*<RouterSection s=\{s\} \/>/);
  // Not connected and not set on this harness: never a way in of its own, in the choice or in the row's words.
  assert.match(step, /const routerOffered = \(s: Setup, name: string\) => !!s\.pillRouter\(\) \|\| !!s\.sourcesOf\(name\)\?\.pill_router \|\| s\.authOf\(name\)\.mode === "pill_router";/);
  assert.match(step, /const router = \(\) => pillRouterRoutable\([^;]*\) && routerOffered\(s, name\(\)\);/);
  assert.match(step, /const c = useRouterConnect\(\);/);
  assert.match(step, /const done = await c\.connect\(props\.route\(\), props\.sourcesOf\);/);
  // The form goes once connected, before each harness answered: one refused is said in a toast, which outlives it.
  assert.match(step, /if \(done\.ok && done\.missed\.length\) toast\(\{ text: `[^`]+ not moved to pill-router`, tone: "fault" \}\)/);
  assert.match(step, /spellcheck="false"/);
  // One tap: add what is installed, then put every compatible harness not on it yet on it.
  assert.match(step, /for \(const h of adds\) \{\s*if \(await s\.addHarness\(h\)\) continue;\s*failed\.add\(h\);/);
  // One the hub didn't add is never routed.
  assert.match(step, /for \(const h of route\) \{\s*if \(failed\.has\(h\)\) continue;/);
  // Not set up, with pill-router connected and serving it: pill-router is its way in to start.
  assert.match(step, /mode === "none" && s\.pillRouter\(\) && router\(\)\)\) return "pill_router"/);
  // Its accessible name starts with the words on it (WCAG 2.5.3).
  assert.match(step, /aria-label=\{!moving\(\) && all\(\)\.length > 1 \? `Use for \$\{all\(\)\.length\} harnesses: \$\{listOf\(named\(\)\)\}` : undefined\}/);
  assert.match(step, /<Ic i="i-rout" class="ic pg" \/>/);
  assert.match(step, /const way = wayInCommand\(h, "pill_router", s\.sourcesOf\(h\)\);\s*if \(way && !\(await act\(way\.name, way\.args\)\)\)/);
  // The way in: Account and API provider, pill-router between them where it is offered. No dead end to Settings.
  assert.match(step, /\["account", "Account"\] as const/);
  assert.match(step, /\["pill_router", "pill-router"\] as const/);
  assert.match(step, /\["api", "API provider"\] as const/);
  assert.match(step, /fallback=\{<RouterForm route=\{\(\) => \[name\(\)\]\} sourcesOf=\{s\.sourcesOf\} \/>\}/);
  assert.doesNotMatch(step, /Change how it gets in from Settings, Models/);
  assert.doesNotMatch(step, /Sign in with the subscription|"Sign in"|Choose provider|"Not signed in"/);
  assert.match(step, /Sign in with an account or an API provider\./);
  assert.doesNotMatch(step, /lede="[^"]*pill-router/);
  assert.match(step, /aria-label=\{`Set up \$\{h\(\)\.label\}`\} onClick=\{props\.onToggle\}>Set up</);
  assert.doesNotMatch(step, /[·—–]/);
  // The guide's preview of models: set up, never sign in.
  assert.doesNotMatch(code("onboarding/MiniPreview.tsx"), /Sign in to \$\{/);
  assert.match(code("onboarding/MiniPreview.tsx"), /how: stands\(id, sh, ready \? "Ready" : "Not ready"\)/);
  // Agent mode: its sign-in line offers every way in too.
  assert.doesNotMatch(code("onboarding/AgentStep.tsx"), /choice=\{false\}/);
  // Home: connect, by name where one AI is left to set up, never sign in.
  const home = readFileSync(resolve(SRC, "home/GettingStartedCard.tsx"), "utf8");
  assert.match(home, /<span class="one">\{only\(\) \? t\("panels\.steps\.connect", \{[^}]*\}\) : t\("panels\.steps\.setUp"\)\}<\/span>/);
  assert.doesNotMatch(read("home/GettingStartedCard.tsx"), /Sign in a harness/);
});

test("Settings: Add provider offers pill-router first, connecting routes the chosen harnesses, its page switches each", () => {
  const auth = code("settings/Auth.tsx");
  assert.match(auth, /export function AddProviderFlow\(props: AddingFor & \{ done: \(\) => void; onPillRouter\?: \(\) => void \}\)/);
  assert.ok(auth.indexOf('class="u-set-sec acx-router"') < auth.indexOf('<Sec title="API providers"'), "pill-router before the API providers");
  const hn = code("settings/Harnesses.tsx");
  assert.match(hn, /onPillRouter=\{d\.pillRouter\(\) \? undefined : \(\) => props\.go\("models", \["provider", "add", "router"\]\)\}/);
  assert.match(hn, /ready: runnable\(h\.auth, null\)/);
  assert.match(hn, /<PillRouterPage harnesses=\{d\.onPillRouter\(\)\} routes=\{d\.routable\(\)\} accounts=\{d\.accounts\(\)\} several=\{d\.sourcesOffered\(\)\} \/>/);
  const pr = code("settings/PillRouter.tsx");
  // Connect: chosen to start are those not set up; its page opens only once every harness chosen has answered.
  assert.match(pr, /const chosen = \(h: RouteChoice\) => picked\(\)\[h\.name\] \?\? !h\.ready;/);
  assert.match(pr, /\(\) => !!pr\(\) && !c\.connecting\(\),\s*\(on\) => \{\s*if \(on\) swapModels\(PR_PAGE, "pill-router"\);/);
  // Its page: no read-only Harnesses fact; a Harnesses section between Connection and Models.
  assert.doesNotMatch(pr, /<Fact class="acx-wrap" name="Harnesses"/);
  const page = pr.slice(pr.indexOf("export function PillRouterPage"));
  assert.ok(page.indexOf('title="Connection"') < page.indexOf('title="Harnesses"') && page.indexOf('title="Harnesses"') < page.indexOf('title="Models"'));
  assert.match(page, /h\.sources \? routerSourceArgs\(h\.name, h\.sources, on, props\.accounts \?\? \[\]\) : on \? setAuthArgs\(h\.name, "pill_router"\) : pillRouterOffArgs\(h\.name, props\.accounts \?\? \[\]\)/);
  assert.match(page, /disabled=\{moves\.busy\(\) \|\| stuck\(\)\} describedBy=\{hint\}/);
  assert.match(page, /"Add an API provider to switch off pill-router"/);
  // Disconnect still names the harnesses on it.
  assert.match(page, /<h2>Harnesses on it<\/h2>/);
  for (const f of ["settings/PillRouter.tsx", "settings/Auth.tsx", "settings/Harnesses.tsx", "onboarding/HarnessesStep.tsx"]) assert.doesNotMatch(code(f), /[·—–]/, f);
  assert.doesNotMatch(read("onboarding/onboarding.css") + read("design/accounts.css"), /\.dot\b.*pr-|onb-pr.*\.dot\b/);
});
