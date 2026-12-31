// Wave SP-0b, cloud sandbox sizing in Settings, Places, Cloud sandboxes (settings/Sandboxes.tsx, `#/settings/places/sandboxes`),
// read with no page: a provider's max job size in the words the hub tells threads (`max_job_words`, crates/proto/src/
// places.rs), its GPUs while GPU jobs are on, a built-in provider's setup fields packed as its key is checked
// (`integrated_key_ok`), which built-in providers resume, and each setup page titled by the hub's list. The pure words
// are run from the source (the `.tsx` compiled with its JSX and imports stood in for, as test/uux-wave5-c/sandboxes.mjs
// does); the pages and what they send are read from the source text. Threads always run at a provider's base size:
// nothing outside the provider's settings sets a size.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, readdirSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { asEnglish } from "./i18n-english.mjs";
import { hubHidden } from "./hub-hidden.mjs";
import { load } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"));

/** Anything: callable, any property, iterable (`const [a, b] = createSignal()` at a module's top). */
const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () { yield stub; yield stub; } : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
  construct: () => stub,
});

/** How a plugin's own words are shown: a module with nothing of a page in it, so always the real one. */
const SHOWN = await load("settings/shownText");

/** `src/<rel>.tsx` with no page: JSX draws nothing (or what `h` makes of it), imports are `stub` but those named in `real`. */
async function loadTsx(rel, real = {}, h = () => null) {
  const js = ts.transpileModule(source(`${rel}.tsx`), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
  }).outputText;
  const deps = `__sp0b_${Math.random().toString(36).slice(2)}`;
  globalThis[deps] = { real: { "./shownText": SHOWN, ...real }, stub, h };
  const body = js
    .replace(/^import\s+["'][^"']+["'];?\s*$/gm, "")
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names, spec) => {
      const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${list.join(", ")} } = new Proxy(globalThis.${deps}.real[${JSON.stringify(spec)}] ?? {}, { get: (t, k) => (k in t ? t[k] : globalThis.${deps}.stub) });`;
    })
    .replace(/^import\s+(\w+)\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, name) => `const ${name} = globalThis.${deps}.stub;`);
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  const out = join(mkdtempSync(join(tmpdir(), "pill-sp0b-")), `${rel.replaceAll("/", "__")}.mjs`);
  writeFileSync(out, `const __h = globalThis.${deps}.h; const __F = () => null;\n${body}`);
  return import(pathToFileURL(out).href);
}

const str = (v) => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));
const cap = (name) => (name ? name.charAt(0).toUpperCase() + name.slice(1) : name);
/** A signal that holds a value, as Solid's does outside a page: enough for the area's books. */
const createSignal = (v) => {
  let x = v;
  return [() => x, (n) => (x = typeof n === "function" ? n(x) : n)];
};
const hubWords = (r, fallback) => str(r) || fallback;
const sb = await loadTsx("settings/Sandboxes", { "../ui": { str, cap }, "solid-js": { createSignal }, "./AttachPlugin": { hubWords } });
const badges = await loadTsx("settings/sandboxBadges");
const S = source("settings/Sandboxes.tsx");
const P = source("settings/Places.tsx");

// The hub's `integrated_sandbox_providers` (crates/proto/src/places.rs `integrated_resources`, `integrated_setup`), as
// `places.list` hands them over: three of the nine.
const size = (name, vcpu, ram_gb) => ({ name, vcpu, ram_gb });
const four = (a, b, c, d) => [size("small", ...a), size("default", ...b), size("large", ...c), size("xlarge", ...d)];
const key = (where, placeholder) => ({ name: "api_key", label: "API key", kind: "secret", required: true, where, ...(placeholder ? { placeholder } : {}) });
const INTEGRATED = [
  {
    id: "boat.dev",
    name: "boat.dev",
    verify: "format",
    setup_url: "https://boat.dev/dashboard",
    setup: [key("boat.dev → Settings → API keys")],
    resources: { sizes: four([2, 4], [4, 8], [8, 16], [16, 32]), default_vcpu: 4, default_ram_gb: 8 },
  },
  {
    id: "daytona.io",
    name: "daytona.io",
    verify: "live",
    setup_url: "https://app.daytona.io/dashboard/keys",
    setup: [
      key("Daytona → Dashboard → Keys"),
      { name: "url", label: "API URL", kind: "url", required: false, env_var: "DAYTONA_API_URL", where: "Self-hosted Daytona only", placeholder: "https://app.daytona.io/api" },
      { name: "target", label: "Target region", kind: "text", required: false, where: "Daytona → Dashboard → Settings", placeholder: "us" },
    ],
    resources: {
      sizes: four([1, 2], [2, 4], [4, 8], [8, 16]),
      default_vcpu: 1,
      default_ram_gb: 1,
      max_vcpu: 8,
      max_ram_gb: 16,
      // Its Macs (v2 keys): a model Daytona picks, full Xcode, a day's lease (MAC-2).
      macos: { min_lease_hours: 24, xcode_preinstalled: true },
    },
  },
  {
    id: "modal.com",
    name: "Modal",
    verify: "format",
    setup_url: "https://modal.com/settings/tokens",
    setup: [
      { name: "token_id", label: "Token ID", kind: "secret", required: true, env_var: "MODAL_TOKEN_ID", where: "Modal → Settings → API tokens", placeholder: "ak-…" },
      { name: "token_secret", label: "Token secret", kind: "secret", required: true, env_var: "MODAL_TOKEN_SECRET", where: "Modal → Settings → API tokens", placeholder: "as-…" },
    ],
    resources: {
      sizes: [size("small", 1, 2), size("default", 2, 4), size("large", 4, 8), size("xlarge", 8, 16), size("max", 16, 32)],
      default_vcpu: 2,
      default_ram_gb: 4,
      max_vcpu: 16,
      max_ram_gb: 32,
      gpus: ["T4", "L4", "A10", "L40S", "A100-40GB", "A100-80GB", "H100", "H200", "B200", "B300"],
    },
  },
];
/** A workspace's provider row of a built-in provider, kept before v1.2: no resources of its own. */
const row = (plugin, sizing) => ({ id: `sbx_${plugin}`, name: plugin, kind: "integrated", plugin, ...(sizing ? { sizing } : {}) });

test("max job size: the words threads read, the size named only while the member set one or no number", () => {
  // boat.dev at its standard size, and its largest.
  assert.equal(sb.maxJobWords(row("boat.dev"), INTEGRATED), "default · 4c/8G");
  assert.equal(sb.maxJobWords(row("boat.dev", { max_size: "xlarge" }), INTEGRATED), "xlarge · 16c/32G");
  // Daytona's unsized sandbox is 1c/1G; its ceiling is its `default` size, never 1c/1G.
  assert.equal(sb.maxJobWords(row("daytona.io"), INTEGRATED), "default · 2c/4G");
  // Numbers alone: no size named.
  assert.equal(sb.maxJobWords(row("modal.com", { max_vcpu: 8, max_ram_gb: 16 }), INTEGRATED), "8c/16G");
  // A size and a number: the least of each, the size named.
  assert.equal(sb.maxJobWords(row("modal.com", { max_size: "large", max_vcpu: 2 }), INTEGRATED), "large · 2c/8G");
  // A cleared ceiling (`""`, 0) is none.
  assert.equal(sb.maxJobWords(row("modal.com", { max_size: "", max_vcpu: 0, max_ram_gb: 0 }), INTEGRATED), "default · 2c/4G");
  // A size the provider no longer names: its standard one.
  assert.equal(sb.maxJobWords(row("boat.dev", { max_size: "huge" }), INTEGRATED), "default · 4c/8G");
  // A plugin's own resources win over the built-in table; a custom plugin's alone are read.
  assert.equal(sb.maxJobWords({ ...row("boat.dev"), resources: { sizes: [size("default", 6, 12)] } }, INTEGRATED), "default · 6c/12G");
  assert.equal(sb.maxJobWords({ kind: "custom", plugin: "/opt/pool", resources: { default_vcpu: 2 } }, INTEGRATED), "2c");
  assert.equal(sb.maxJobWords({ kind: "custom", plugin: "/opt/pool" }, INTEGRATED), "default");
  // As parts, for the row's chip: the hub's words split at the dot.
  assert.deepEqual(sb.maxJobParts(row("boat.dev"), INTEGRATED), ["default", "4c/8G"]);
});

test("a fraction of a GiB is said as it is: E2B's stock 0.5 GiB sandbox", () => {
  const e2b = {
    id: "e2b.dev",
    name: "E2B",
    resources: {
      sizes: [size("default", 2, 0.5), size("small", 1, 1), size("medium", 2, 4), size("large", 4, 8), size("xlarge", 8, 8)],
      default_vcpu: 2,
      default_ram_gb: 0.5,
    },
  };
  const all = [...INTEGRATED, e2b];
  assert.equal(sb.maxJobWords(row("e2b.dev"), all), "default \u00b7 2c/0.5G");
  assert.deepEqual(sb.maxJobParts(row("e2b.dev"), all), ["default", "2c/0.5G"]);
  assert.equal(sb.maxJobWords(row("e2b.dev", { max_size: "medium" }), all), "medium \u00b7 2c/4G");
  assert.deepEqual(sb.sizeChoices(sb.effectiveResources(row("e2b.dev"), all)).slice(0, 2), [
    { value: "", name: "default, 2 vCPU, 0.5 GiB" },
    { value: "small", name: "small, 1 vCPU, 1 GiB" },
  ]);
});

test("GPUs: a range in the provider's order, only while GPU jobs are on", () => {
  assert.equal(sb.supportsGpus(row("modal.com"), INTEGRATED), true);
  assert.equal(sb.supportsGpus(row("boat.dev"), INTEGRATED), false);
  assert.equal(sb.gpuWords(row("modal.com"), INTEGRATED), "", "off by default");
  assert.equal(sb.gpuWords(row("modal.com", { allow_gpu: true, max_gpu: "L4" }), INTEGRATED), "T4–L4");
  assert.equal(sb.gpuWords(row("modal.com", { allow_gpu: true, max_gpu: "l4" }), INTEGRATED), "T4–L4", "case aside");
  assert.equal(sb.gpuWords(row("modal.com", { allow_gpu: true }), INTEGRATED), "T4–B300", "every one with no ceiling");
  assert.equal(sb.gpuWords(row("modal.com", { allow_gpu: true, max_gpu: "T4" }), INTEGRATED), "T4");
  assert.equal(sb.gpuWords(row("boat.dev", { allow_gpu: true }), INTEGRATED), "", "a provider with none");
  assert.equal(sb.gpuWords(row("modal.com", { allow_gpu: true, max_gpu: "TPU-v9" }), INTEGRATED), "", "a Max GPU it no longer lists: closed, never the whole range");
  // A custom plugin that says no default is held to its smallest size, as the hub holds it.
  assert.equal(sb.maxJobWords({ kind: "custom", plugin: "/opt/pool", resources: { sizes: [size("big", 8, 16), size("tiny", 1, 2)] } }, INTEGRATED), "tiny · 1c/2G");

  // The row's chips: Max wherever it names sizes, GPUs only while they are on; none for a provider that says nothing.
  assert.deepEqual(sb.sizeChips(row("modal.com"), INTEGRATED), [{ k: "Max", parts: ["default", "2c/4G"] }]);
  assert.deepEqual(sb.sizeChips(row("modal.com", { allow_gpu: true, max_gpu: "L4" }), INTEGRATED), [
    { k: "Max", parts: ["default", "2c/4G"] },
    { k: "GPUs", parts: ["T4–L4"] },
  ]);
  assert.deepEqual(sb.sizeChips(row("boat.dev", { allow_gpu: true }), INTEGRATED), [{ k: "Max", parts: ["default", "4c/8G"] }]);
  assert.deepEqual(sb.sizeChips({ kind: "custom", plugin: "/opt/pool" }, INTEGRATED), []);
});

// instabox.sh as the hub's table says it (v1.3): Macs of one size, the Command Line Tools alone.
const INSTABOX = {
  id: "instabox.sh",
  name: "instabox.sh",
  resources: { sizes: four([2, 4], [4, 8], [8, 16], [16, 32]), default_vcpu: 4, default_ram_gb: 8, max_vcpu: 16, max_ram_gb: 32, macos: { min_lease_hours: 24, vcpu: 12, ram_gb: 24 } },
};

test("macOS: had where the provider says Macs, a chip only while macOS jobs are on, its line tokens alone", () => {
  const WITH = [...INTEGRATED, INSTABOX];
  assert.equal(sb.supportsMacos(row("instabox.sh"), WITH), true);
  for (const linux of ["boat.dev", "modal.com"]) assert.equal(sb.supportsMacos(row(linux), WITH), false, linux);
  // Daytona's Macs (MAC-2): full Xcode and a day's lease, no fixed size; its chip only while macOS jobs are on.
  assert.equal(sb.supportsMacos(row("daytona.io"), WITH), true);
  assert.deepEqual(sb.sizeChips(row("daytona.io"), WITH), [{ k: "Max", parts: ["default", "2c/4G"] }]);
  assert.deepEqual(sb.sizeChips(row("daytona.io", { allow_macos: true }), WITH), [
    { k: "Max", parts: ["default", "2c/4G"] },
    { k: "macOS", parts: ["Xcode", "24h min"] },
  ]);
  assert.equal(sb.macosHelp(sb.effectiveResources(row("daytona.io"), WITH).macos), "Apple Silicon · 24h min lease · Xcode + iOS Simulator");
  // Off by default: no chip; on, the lease (and Xcode where it comes with it).
  assert.deepEqual(sb.sizeChips(row("instabox.sh"), WITH), [{ k: "Max", parts: ["default", "4c/8G"] }]);
  assert.deepEqual(sb.sizeChips(row("instabox.sh", { allow_macos: true }), WITH), [
    { k: "Max", parts: ["default", "4c/8G"] },
    { k: "macOS", parts: ["24h min"] },
  ]);
  // A plugin whose Macs come with full Xcode says so.
  const xcode = { kind: "custom", plugin: "/opt/mac", sizing: { allow_macos: true }, resources: { sizes: [size("default", 2, 4)], macos: { min_lease_hours: 24, xcode_preinstalled: true } } };
  assert.deepEqual(sb.sizeChips(xcode, WITH), [
    { k: "Max", parts: ["default", "2c/4G"] },
    { k: "macOS", parts: ["Xcode", "24h min"] },
  ]);
  // One that says only its Macs: no Linux max job size, its macOS chip alone (and none while off).
  const macOnly = { kind: "custom", plugin: "/opt/mac-only", resources: { macos: { min_lease_hours: 24 } } };
  assert.deepEqual(sb.sizeChips(macOnly, WITH), []);
  assert.deepEqual(sb.sizeChips({ ...macOnly, sizing: { allow_macos: true } }, WITH), [{ k: "macOS", parts: ["24h min"] }]);
  // Beside GPUs, after them.
  assert.deepEqual(
    sb.sizeChips({ ...row("instabox.sh", { allow_macos: true, allow_gpu: true }), resources: { ...INSTABOX.resources, gpus: ["L4"] } }, WITH).map((c) => c.k),
    ["Max", "GPUs", "macOS"],
  );
  // A Linux-only provider allowed by an old row: never a chip (the hub turns it off).
  assert.deepEqual(sb.sizeChips(row("boat.dev", { allow_macos: true }), WITH), [{ k: "Max", parts: ["default", "4c/8G"] }]);
  // A plugin's own resources that say no Macs win over the built-in table.
  assert.equal(sb.supportsMacos({ ...row("instabox.sh"), resources: { sizes: [size("default", 4, 8)] } }, WITH), false);
  // Read as the row carries it: `{}` still has Macs; numbers kept only when they are numbers.
  assert.deepEqual(sb.resourcesOf({ macos: {} }), { macos: {} });
  assert.deepEqual(sb.resourcesOf({ macos: { min_lease_hours: "x", vcpu: 0, ram_gb: 16, xcode_preinstalled: "yes" } }), { macos: { ram_gb: 16 } });
  assert.deepEqual(sb.resourcesOf({ macos: null }), {});
  assert.deepEqual(sb.sizingOf(row("instabox.sh")), { allow_gpu: false });
  assert.deepEqual(sb.sizingOf(row("instabox.sh", { allow_macos: true })), { allow_gpu: false, allow_macos: true });
  // The note: structured tokens, never a sentence.
  assert.equal(sb.macosHelp(INSTABOX.resources.macos), "Apple Silicon · 12c/24G · 24h min lease · Xcode CLT");
  assert.equal(sb.macosHelp({ min_lease_hours: 24, xcode_preinstalled: true }), "Apple Silicon · 24h min lease · Xcode + iOS Simulator");
  assert.equal(sb.macosHelp({}), "Apple Silicon · Xcode CLT");
  for (const said of [sb.macosHelp(INSTABOX.resources.macos), sb.macosHelp({ min_lease_hours: 24, xcode_preinstalled: true })]) {
    assert.doesNotMatch(said, /\.\s|\b(is|are|has|have|runs|takes)\b/, `no prose: ${said}`);
  }
  assert.deepEqual(sb.macosParts({}), [], "no lease said: no empty part");
});

test("the built-in providers' list is asked again when a read is refused, before it is said to be none", () => {
  assert.equal(sb.INTEGRATED_TRIES, 6);
  const body = S.slice(S.indexOf("function useIntegrated()"), S.indexOf("export const INTEGRATED_TRIES"));
  assert.match(body, /if \(\+\+tries < INTEGRATED_TRIES\) again = setTimeout\(load, 500 \* tries\);\s*else setIntegratedBook\(\(b\) => \(\{ \.\.\.b, loaded: true \}\)\);/);
  assert.match(body, /return \(\) => \(\(alive = false\), clearTimeout\(again\)\);/, "nothing asked once the page is gone");
});

test("the page: one macOS switch below Allow GPUs, only where Macs are, its line the structured tokens in view, sent alone", () => {
  assert.equal((S.match(/name="Allow macOS"/g) ?? []).length, 1);
  assert.ok(S.indexOf('name="Allow GPUs"') < S.indexOf('name="Allow macOS"'), "below Allow GPUs");
  // The lease on the row's own line, seen before the switch is turned on: never behind a help mark.
  assert.match(S, /<Show when=\{mac\(\)\}>\s*\{\(m\) => <LSwitch name="Allow macOS" line=\{macosHelp\(m\(\)\)\} checked=\{!!sizing\(\)\.allow_macos\} refused="Not changed" onChange=\{\(v\) => update\(\{ allow_macos: v \}\)\} \/>\}/);
  assert.doesNotMatch(S, /name="Allow macOS" help=/);
  // Add cloud sandboxes tells the providers with Macs apart, as with GPUs, in the words Attach a plugin has.
  assert.match(S, /const chips = \(\): MetaChipWords\[\] => capabilityChips\(e\(\)\.resources, e\(\)\.capabilities, hasFeature\("sandbox_screens"\)\);/);
  // Nothing but its settings turns macOS on.
  assert.doesNotMatch(S.replace(/update\(\{ allow_macos: v \}\)/, ""), /update\(\{[^}]*allow_macos/);
});

const WINDOWS = { sizes: [size("large", 8, 16), size("default", 4, 8), size("xlarge", 16, 32)], default_vcpu: 4, default_ram_gb: 8, license_surcharge: true };

test("Windows: off until it is turned on, its sizes smallest to largest and its licence, never a price; Android has no switch", () => {
  const SCREENS = { ...INSTABOX, resources: { ...INSTABOX.resources, windows: WINDOWS, android: {} }, capabilities: { screen: true, screen_vnc: true } };
  const WITH = [...INTEGRATED, SCREENS];
  const res = sb.effectiveResources(row("instabox.sh"), WITH);
  assert.equal(sb.windowsHelp(res.windows), "4c/8G–16c/32G · License extra");
  assert.equal(sb.windowsHelp({ sizes: [size("one", 4, 8)] }), "4c/8G", "one size: that one");
  assert.equal(sb.windowsHelp({ sizes: [] }), "");
  assert.deepEqual(sb.resourcesOf({ windows: {}, android: {} }), { windows: { sizes: [] }, android: true });
  assert.deepEqual(sb.resourcesOf({ windows: null, android: [] }), {});
  // The Providers list: its chip only while it is allowed, on a hub that offers it; neither it nor Android is a Linux size.
  assert.deepEqual(sb.sizeChips(row("instabox.sh"), WITH), [{ k: "Max", parts: ["default", "4c/8G"] }]);
  assert.deepEqual(sb.sizeChips(row("instabox.sh", { allow_windows: true }), WITH).at(-1), { k: "Windows", parts: ["4c/8G–16c/32G"] });
  assert.equal(sb.sizeChips(row("instabox.sh", { allow_windows: true }), WITH, false).length, 1);
  assert.deepEqual(sb.sizeChips({ kind: "custom", plugin: "/opt/w", resources: { windows: WINDOWS, android: {} } }, WITH), [], "no Linux max job size to show");
  assert.deepEqual(sb.sizingOf(row("instabox.sh", { allow_windows: true })), { allow_gpu: false, allow_windows: true });
  // The page: right under Allow macOS, its line in view, sent alone.
  assert.equal((S.match(/name="Allow Windows"/g) ?? []).length, 1);
  assert.match(S, /update\(\{ allow_macos: v \}\)\} \/>\}\s*<\/Show>\s*(?:\{\/\*[\s\S]*?\*\/\}\s*)?<Show when=\{windows\(\)\}>\s*\{\(w\) => <LSwitch name="Allow Windows" line=\{windowsHelp\(w\(\)\)\} checked=\{!!sizing\(\)\.allow_windows\} refused="Not changed" onChange=\{\(v\) => update\(\{ allow_windows: v \}\)\} \/>\}/);
  assert.match(S, /const windows = \(\) => \(offered\(\) \? res\(\)\.windows : undefined\);/);
  assert.match(S, /gpus\(\) \|\| !!mac\(\) \|\| !!windows\(\);/, "Windows alone still has a Jobs section");
  assert.doesNotMatch(S, /Allow Android/);
});

test("Supports: each thing a provider's sandboxes may be, a word; no row for Linux alone with no screens", () => {
  const words = (r, screens) => sb.supportsWords(sb.resourcesOf(r), screens);
  assert.deepEqual(words({ ...INSTABOX.resources, windows: WINDOWS, android: {} }, true), ["Linux", "macOS", "Windows", "Android", "Screens"]);
  assert.deepEqual(words({ sizes: [size("default", 2, 4)] }, false), []);
  assert.deepEqual(words({}, false), [], "one that says nothing");
  assert.deepEqual(words({ sizes: [size("default", 2, 4)] }, true), ["Linux", "Screens"]);
  assert.deepEqual(words({ windows: WINDOWS }, false), ["Windows"], "a Windows-only provider");
  assert.equal(sb.hasScreens(row("instabox.sh"), [{ id: "instabox.sh", capabilities: { screen: true } }]), true, "a built-in one's, as the hub's list says");
  assert.equal(sb.hasScreens({ ...row("boat.dev"), capabilities: { screen: true } }, [{ id: "boat.dev" }]), false);
  assert.equal(sb.hasScreens({ kind: "custom", capabilities: { screen: true } }, []), true, "a plugin's own word");
  assert.ok(S.indexOf('name="Supports"') > 0 && S.indexOf('name="Supports"') < S.indexOf('name="Used by"'), "before Used by");
  assert.deepEqual(badges.capabilityChips({ macos: { min_lease_hours: 24 }, windows: WINDOWS, android: {} }, { screen: true }), [
    { k: "macOS", parts: ["24h min"] },
    { k: "Windows", parts: ["4c/8G–16c/32G"] },
    { k: "Android", parts: [] },
    { k: "Screens", parts: [] },
  ]);
  assert.deepEqual(badges.capabilityChips({ windows: WINDOWS, android: {} }, { screen: true }, false), [], "a hub that offers none of it");
  assert.deepEqual(badges.capabilityChips(undefined, { screen: true }), [{ k: "Screens", parts: [] }]);
});

test("Max job size and Max GPU: the standard size first as the default, each GPU in order after Any", () => {
  const boat = sb.effectiveResources(row("boat.dev"), INTEGRATED);
  assert.deepEqual(sb.sizeChoices(boat), [
    { value: "", name: "default, 4 vCPU, 8 GiB" },
    { value: "small", name: "small, 2 vCPU, 4 GiB" },
    { value: "large", name: "large, 8 vCPU, 16 GiB" },
    { value: "xlarge", name: "xlarge, 16 vCPU, 32 GiB" },
  ]);
  assert.equal(sb.sizeValue(boat, sb.sizingOf(row("boat.dev"))), "");
  assert.equal(sb.sizeValue(boat, sb.sizingOf(row("boat.dev", { max_size: "default" }))), "", "the standard size by name is the default");
  assert.equal(sb.sizeValue(boat, sb.sizingOf(row("boat.dev", { max_size: "xlarge" }))), "xlarge");
  // A standard size by its numbers alone is marked; with none, the first choice is the provider's default.
  assert.equal(sb.sizeChoices({ sizes: [size("s", 1, 2), size("m", 2, 4)], default_vcpu: 2, default_ram_gb: 4 })[0].name, "m, 2 vCPU, 4 GiB (default)");
  // A provider that says no default is held to its smallest size, as the hub holds it (never an open "Default").
  assert.deepEqual(sb.sizeChoices({ sizes: [size("m", 2, 4), size("s", 1, 2)] })[0], { value: "", name: "s, 1 vCPU, 2 GiB (default)" });
  assert.deepEqual(sb.sizeChoices({})[0], { value: "", name: "Default" });
  // A saved size the provider no longer names stays a choice, so the row says it.
  assert.deepEqual(sb.sizeChoices(boat, "huge").at(-1), { value: "huge", name: "huge" });

  const modal = sb.effectiveResources(row("modal.com"), INTEGRATED);
  const gpus = sb.gpuChoices(modal);
  assert.deepEqual(gpus[0], { value: "", name: "Any" });
  assert.deepEqual(gpus.slice(1).map((g) => g.value), modal.gpus);
  assert.equal(sb.gpuValue(modal, sb.sizingOf(row("modal.com", { allow_gpu: true, max_gpu: "h100" }))), "H100");

  // Max vCPU and Max RAM, typed: 1 to what the provider gives, blank or 0 clearing it.
  assert.equal(sb.ceilingProblem("8", "Max vCPU", 16), "");
  assert.equal(sb.ceilingProblem("", "Max vCPU", 16), "");
  assert.equal(sb.ceilingProblem("0", "Max vCPU", 16), "");
  assert.equal(sb.ceilingProblem("17", "Max vCPU", 16), "Max vCPU is 1 to 16, or blank for the default");
  assert.equal(sb.ceilingProblem("2.5", "Max RAM", 32), "Max RAM is 1 to 32, or blank for the default");
});

test("Default template: Provider default first, then each the provider offers in order, a saved one it does not list kept, sent alone", () => {
  const insta = sb.resourcesOf({ ...INSTABOX.resources, templates: ["t3os", " minimal ", "", 0] });
  assert.deepEqual(insta.templates, ["t3os", "minimal", "0"]);
  const r = { templates: ["t3os", "agent-browser"] };
  const offered = [
    { value: "", name: "Provider default" },
    { value: "t3os", name: "t3os" },
    { value: "agent-browser", name: "agent-browser" },
  ];
  for (const saved of [undefined, "", "t3os", "T3OS"]) assert.deepEqual(sb.templateChoices(r, saved), offered, String(saved));
  assert.deepEqual(sb.templateChoices(r, "t3os@v1"), [...offered, { value: "t3os@v1", name: "t3os@v1" }]);
  // A saved one stays a choice where the provider lists none any more, so it can be cleared.
  assert.deepEqual(sb.templateChoices({}, "t3os"), [{ value: "", name: "Provider default" }, { value: "t3os", name: "t3os" }]);
  assert.equal(sb.templateValue({}, "t3os"), "t3os");
  assert.equal(sb.templateValue(r, ""), "");
  assert.equal(sb.templateValue(r, "T3OS"), "t3os", "the provider's own spelling");
  assert.equal(sb.templateValue(r, "t3os@v1"), "t3os@v1");
  assert.equal(sb.resourcesOf({ templates: "t3os" }).templates, undefined);
  // A built-in provider's come from the hub's table until its plugin says its own.
  const WITH = [{ ...INSTABOX, resources: { ...INSTABOX.resources, templates: ["t3os"] } }];
  assert.deepEqual(sb.effectiveResources(row("instabox.sh"), WITH).templates, ["t3os"]);
  // The row: under "Provider", as it holds for threads and jobs alike, only where templates are or one is saved.
  assert.match(S, /<Show when=\{\(res\(\)\.templates \?\? \[\]\)\.length > 0 \|\| !!str\(p\(\)\.default_image\)\}>\s*<LChoice name="Default template" value=\{templateValue\(res\(\), str\(p\(\)\.default_image\)\)\} refused="Not saved" options=\{templateChoices\(res\(\), str\(p\(\)\.default_image\)\)\} onChange=\{\(v\) => update\(\{ default_image: v \}, "Not saved"\)\} \/>/);
  assert.equal((S.match(/name="Default template"/g) ?? []).length, 1);
  assert.ok(S.indexOf('name="Priority"') < S.indexOf('name="Default template"') && S.indexOf('name="Default template"') < S.indexOf('name="Used by"'));
});

test("setup fields: packed as the hub checks them, the key alone sent plain, any more as one JSON object by name", () => {
  const [boat, daytona, modal] = INTEGRATED.map((e) => sb.setupOf(e));
  assert.deepEqual(boat.map((f) => [f.name, f.kind, f.required]), [["api_key", "secret", true]]);
  assert.equal(sb.packCredential(boat, { api_key: "  boat_0123456789  " }), "boat_0123456789");
  // Daytona with its key alone: plain, as before; with an optional field: JSON, blanks left out.
  assert.equal(sb.packCredential(daytona, { api_key: "dtn_0123456789", url: " ", target: "" }), "dtn_0123456789");
  assert.equal(sb.packCredential(daytona, { api_key: "dtn_0123456789", target: " eu " }), JSON.stringify({ api_key: "dtn_0123456789", target: "eu" }));
  // Modal needs both its fields: always JSON once it can be sent.
  assert.equal(sb.packCredential(modal, { token_id: "ak-01234567", token_secret: "as-01234567" }), JSON.stringify({ token_id: "ak-01234567", token_secret: "as-01234567" }));
  // A field it does not ask for is never sent; nothing typed is nothing.
  assert.equal(sb.packCredential(boat, { api_key: "boat_0123456789", teleport: "x" }), "boat_0123456789");
  assert.equal(sb.packCredential(modal, {}), "");

  // Sent only once every field it needs is filled and an address is an https one.
  assert.equal(sb.credentialReady(modal, { token_id: "ak-01234567" }), false);
  assert.equal(sb.credentialReady(modal, { token_id: "ak-01234567", token_secret: "as-01234567" }), true);
  assert.equal(sb.credentialReady(daytona, { api_key: "dtn_0123456789", url: "http://daytona.example" }), false);
  assert.equal(sb.credentialReady(daytona, { api_key: "dtn_0123456789", url: "https://daytona.example/api" }), true);
  assert.equal(sb.fieldProblem(daytona[1], "http://x"), "API URL starts with https://");
  assert.equal(sb.fieldProblem(daytona[1], ""), "", "an empty optional field is never wrong");
  // An entry with no fields asks for its key.
  assert.deepEqual(sb.setupOf(undefined).map((f) => f.name), ["api_key"]);
});

test("built-in providers: every one resumes a thread's sandbox but Modal; a setup page titled by the hub's list", () => {
  for (const id of ["boat.dev", "instabox.sh", "daytona.io", "e2b.dev", "boxd.sh", "sprites.dev", "blaxel.ai", "morph.so"]) assert.equal(sb.providerResumes({ kind: "integrated", plugin: id }), true, id);
  assert.equal(sb.providerResumes({ kind: "integrated", plugin: "modal.com" }), false);
  assert.equal(sb.providerResumes({ kind: "integrated", plugin: "other.dev" }), false, "one the hub does not know");
  assert.equal(sb.providerResumes({ kind: "custom", capabilities: { resume: true } }), true);
  assert.equal(sb.providerResumes({ kind: "custom" }), false);

  assert.equal(sb.integratedSlug("boat.dev"), "boat");
  assert.equal(sb.integratedSlug("modal.com"), "modal");
  // Before the hub's list is read, by the names known; after, by the hub's.
  assert.equal(sb.sandboxStepTitle("boat"), "boat.dev");
  assert.equal(sb.sandboxStepTitle("modal"), "Modal");
  assert.equal(sb.sandboxStepTitle("modal", [{ id: "modal.com", name: "Modal Labs" }]), "Modal Labs");
  assert.equal(sb.sandboxStepTitle("nope"), "Not found");
  assert.equal(sb.sandboxesTitle(["add", "boat"]), "boat.dev");
  assert.equal(sb.sandboxesTitle(["add", "morph"]), "Morph Cloud");
  assert.equal(sb.sandboxesTitle(["add", "modal", "x"]), "Not found");
  assert.equal(sb.sandboxesTitle(["add", "attach"]), "Attach a plugin");
  // Each is found by its name in Settings' search, at its own setup page.
  const finds = sb.sandboxesIndex();
  for (const [name, slug] of [["boat.dev", "boat"], ["E2B", "e2b"], ["Modal", "modal"]]) assert.ok(finds.some((f) => f.name === name && f.path.join("/") === `sandboxes/add/${slug}`), name);
});

test("the pages: every built-in provider from the hub's list, one GPU switch, sizing sent alone, no title held to boat.dev", () => {
  // Add cloud sandboxes lists what the hub offers; the setup page is any one's.
  assert.match(S, /<For each=\{integrated\(\)\} keyed=\{\(e\) => str\(e\.id\)\}>/);
  assert.match(S, /act\("sandbox_provider\.add", \{ kind: "integrated", plugin: str\(props\.entry\.id\), key: key\(\)/);
  assert.match(S, /return <IntegratedPage go=\{props\.go\} slug=\{b\} \/>;/);
  assert.doesNotMatch(S, /plugin === "boat\.dev"|plugin: "boat\.dev"|return "boat\.dev"|label="boat\.dev"/, "nothing held to boat.dev");
  // What Save checks, as a chip.
  assert.match(S, /\{live\(\) \? "Live check" : "Format check"\}/);
  // Sizing: each part sent alone to the provider, one GPU switch, its ceiling only while it is on.
  for (const w of ["update({ max_size: v }", "update({ max_vcpu: ceilingOf(v, most()) }", "update({ max_ram_gb: ceilingOf(v, most()) }", "update({ allow_gpu: v })", "update({ max_gpu: v }"]) assert.ok(S.includes(w), w);
  assert.equal((S.match(/name="Allow GPUs"/g) ?? []).length, 1);
  assert.doesNotMatch(S, /GPU heavy jobs/);
  assert.match(S, /<Show when=\{sizing\(\)\.allow_gpu\}>\s*<LChoice name="Max GPU"/);
  // No mid-dot drawn: the chip's parts stand apart by a gap (the hub's words keep theirs, written as an escape).
  assert.doesNotMatch(S, /·/);
  // Places titles the sandbox pages through the area's own names, never a provider's held in place.
  assert.match(P, /if \(a === "sandboxes"\) return sandboxesTitle\(path\.slice\(1\)\);/);
  assert.doesNotMatch(P, /(title|label)=\{?"boat\.dev"|return "boat\.dev"/);
});

test("threads always run at a provider's base size: no size, vCPU, RAM or GPU knob outside its settings", () => {
  const walk = (dir, out = []) => {
    for (const n of readdirSync(dir)) {
      const p = join(dir, n);
      if (statSync(p).isDirectory()) walk(p, out);
      else if (/\.(ts|tsx)$/.test(n)) out.push(p);
    }
    return out;
  };
  const knobs = /\b(max_size|max_vcpu|max_ram_gb|allow_gpu|max_gpu)\b/;
  const users = walk(SRC).filter((p) => knobs.test(readFileSync(p, "utf8"))).map((p) => p.slice(SRC.length + 1));
  assert.deepEqual(users, ["settings/Sandboxes.tsx"]);
});

test("threads run on the built-in providers with a private address, in lockstep with the hub's table", () => {
  const rust = readFileSync(resolve(SRC, "../../../crates/proto/src/places.rs"), "utf8");
  const body = rust.slice(rust.indexOf("pub fn integrated_capabilities"), rust.indexOf("pub fn integrated_binds_all"));
  const endpoint = new Set();
  for (const m of body.matchAll(/^\s*((?:"[a-z0-9.]+"\s*\|?\s*)+)=>[^\n]*caps\((true|false)/gm)) {
    if (m[2] === "true") for (const id of m[1].matchAll(/"([a-z0-9.]+)"/g)) endpoint.add(id[1]);
  }
  assert.ok(endpoint.has("boat.dev") && !endpoint.has("boxd.sh") && !endpoint.has("morph.so"), [...endpoint].join(","));
  const ts = source("thread/execLocation.ts");
  const said = ts.match(/INTEGRATED_THREADS[^=]*=\s*new Set\(\[([^\]]*)\]\)/);
  assert.ok(said, "INTEGRATED_THREADS is a Set of ids");
  const threads = new Set([...said[1].matchAll(/"([a-z0-9.]+)"/g)].map((m) => m[1]));
  assert.deepEqual([...threads].sort(), [...endpoint].sort());
  const mirror = readFileSync(resolve(SRC, "../test/uux-wave5-c/sandboxes.mjs"), "utf8").match(/const INTEGRATED_THREADS = new Set\(\[([^\]]*)\]\)/);
  assert.deepEqual([...mirror[1].matchAll(/"([a-z0-9.]+)"/g)].map((m) => m[1]).sort(), [...endpoint].sort(), "the test stub too");
});

// The Attach a plugin list (settings/AttachPlugin.tsx): a found sandbox plugin's GPUs and Macs, as its manifest says
// them (`plugins.available[].resources`), as chips beside its name, in Add cloud sandboxes' words
// (settings/sandboxBadges.tsx).
const A = source("settings/AttachPlugin.tsx");

test("Attach a plugin: GPU and macOS badges where a sandbox plugin's manifest says them, in the Providers list's words", () => {
  assert.deepEqual(badges.capabilityChips({ max_vcpu: 8, gpus: ["L4", "H100"] }), [{ k: "GPUs", parts: ["L4–H100"] }]);
  assert.deepEqual(badges.capabilityChips({ gpus: [" T4 ", ""] }), [{ k: "GPUs", parts: ["T4"] }]);
  assert.deepEqual(badges.capabilityChips({ macos: { min_lease_hours: 24, xcode_preinstalled: true } }), [{ k: "macOS", parts: ["Xcode", "24h min"] }]);
  assert.deepEqual(badges.capabilityChips({ gpus: ["L4"], macos: {} }), [
    { k: "GPUs", parts: ["L4"] },
    { k: "macOS", parts: [] },
  ]);
  for (const none of [undefined, null, "lots", [], {}, { sizes: [size("default", 2, 4)] }, { macos: null }, { macos: [] }]) {
    assert.deepEqual(badges.capabilityChips(none), [], JSON.stringify(none));
  }
  // The same words as Add cloud sandboxes' chips for the same provider (instabox.sh, Daytona).
  for (const e of [INSTABOX, INTEGRATED.find((i) => i.id === "daytona.io")]) {
    const mac = sb.resourcesOf(e.resources).macos;
    assert.deepEqual(badges.capabilityChips(e.resources).find((c) => c.k === "macOS")?.parts, sb.macosParts(mac), e.id);
  }
  // Read for sandbox plugins alone, beside each found plugin's name and version (both kinds of row).
  assert.match(A, /badges: p\.kind === "sandbox" \? capabilityChips\(p\.resources, p\.capabilities, hasFeature\("sandbox_screens"\)\) : \[\]/);
  assert.equal((A.match(/<BadgeLine chips=\{p\.badges\} class="apb"( id=\{`\$\{rid\}-b`\})? \/>/g) ?? []).length, 2);
  // The setup-URL row's radio is named by its badges too (a plain row's label holds them).
  assert.match(A, /aria-labelledby=\{p\.badges\.length \? `\$\{rid\}-n \$\{rid\}-b` : `\$\{rid\}-n`\}/);
  // On the card's step fill, each badge stands on the ground (A1).
  assert.match(source("design/r5b-ops.css"), /\.us-page \.stf\.apf \.popt \.u-chip\.sbx-chip\{background-color:var\(--u-ground\)\}/);
  // Chips, never a sentence.
  for (const c of badges.capabilityChips({ gpus: ["L4", "H100"], macos: { min_lease_hours: 24, xcode_preinstalled: true } })) {
    assert.doesNotMatch(c.parts.join(" "), /\.\s|\b(is|are|has|have|runs|takes)\b/, `no prose: ${c.parts}`);
  }
});

test("Attach a plugin: off until every check passed, but for its own bad name with another typed", async () => {
  const { attachable } = await loadTsx("settings/AttachPlugin");
  const v = (...failed) => ({ ok: failed.length === 0, checks: [{ name: "manifest", ok: true, detail: "" }, ...failed.map((name) => ({ name, ok: false, detail: "" }))] });
  assert.equal(attachable(null, "Lab"), false, "not checked, or its path changed since");
  assert.equal(attachable(v(), ""), true, "every check passed");
  for (const failed of ["path", "manifest", "program", "secret", "describe", "errors", "count", "probe"]) {
    assert.equal(attachable(v(failed), "Lab"), false, `${failed} failed`);
  }
  assert.equal(attachable(v("name", "errors"), "Lab"), false, "more than its name failed");
  assert.equal(attachable({ ok: false, checks: [] }, "Lab"), false, "not checked whole");
  for (const blank of ["", "  "]) assert.equal(attachable(v("name"), blank), false, "no other name");
  // A sandbox plugin's or a channel's alike: the hub takes the one typed for either.
  assert.equal(attachable(v("name"), "Lab"), true);
});

test("Attach a plugin: a failed check is said once, in its row, on one panel wherever the form is drawn", async () => {
  const { checkDetail } = await loadTsx("settings/AttachPlugin");
  for (const [name, detail, want] of [
    ["describe", "describe: the plugin did not answer in JSON", "the plugin did not answer in JSON"],
    ["count", "no `active` number", "no `active` number"],
    ["name", "names differ", "names differ"],
    ["errors", "pill-probe-unknown: the plugin exited 3", "pill-probe-unknown: the plugin exited 3"],
    ["probe: sends a reply", "probe: sends a reply: none came", "none came"],
    ["probe: sends a reply", "sends none", "sends none"],
    ["program", "", ""],
  ]) {
    assert.equal(checkDetail({ name, detail }), want);
  }
  // Hidden only where a failed check's row says it: "the plugin was not checked whole", with every row passed, is drawn.
  const form = source("settings/AttachPlugin.tsx");
  assert.match(form, /const told = \(\) => props\.v\.checks\.some\(\(c\) => !c\.ok\);/);
  assert.match(form, /class=\{props\.v\.ok \? "aps" : told\(\) \? "aps bad sr" : "aps bad"\}/);
  // Named by its parent, so the page's list reset takes its inset nowhere: Settings, the wizard, the Assistant's page.
  const css = source("design/r5b-ops.css");
  assert.match(css, /\.apv>\.apc\{[^}]*padding:4px 12px;border-radius:var\(--u-r-panel\);background:var\(--u-panel\)/);
  assert.match(css, /html\[data-u-at="phone"\] \.apv>\.apc\{padding-inline:16px;border-radius:var\(--u-r-window\)\}/);
});

test("Attach a plugin: the Name field's placeholder is the plugin's own name, never one that turns or hides text", async () => {
  const { ownName, shownName } = await loadTsx("settings/AttachPlugin");
  const v = (name, ...failed) => ({ name, checks: [{ name: "manifest", ok: true, detail: "" }, ...failed.map((f) => ({ name: f, ok: false, detail: "" }))] });
  for (const good of ["Lab Boxes", "Café 沙箱", "Lab \u{1F468}\u200D\u{1F4BB}", "Lab \u2601\uFE0F", "می\u200Cخواهم", "क्\u200Dष", "葛\u{E0100}"]) {
    assert.equal(ownName(v(good)), good);
    assert.equal(ownName(v(good, "errors")), good, "another check's failing is no matter of its name");
    assert.equal(ownName(v(good, "name")), "", "the hub refused it");
  }
  assert.equal(ownName(null), "", "not checked");
  for (const bad of ["", "  ", "Lab\u202Eved", "Lab\u2066x\u2069", "Lab\nx", "Lab\u2028x", "Lab\u3164", "Lab\uFFF9x", "Lab\uFFF0", "\u200D", "\uFE0F", "\u200C\uFE0E", "\u{E0100}", "\u2800", " \u200D "]) {
    assert.equal(ownName(v(bad)), "", JSON.stringify(bad));
  }
  // The field takes it from there alone, else the default.
  assert.match(A, /<TextIn id=\{`\$\{id\}-n`\} value=\{name\(\)\} onInput=\{setName\} placeholder=\{ownName\(current\(\)\) \|\| "[^"]+"\} \/>/);
  // As the hub's `check_sandbox_provider_name` (crates/proto/src/places.rs), every code point: what a name may hold, and
  // what is a name alone.
  const proto = readFileSync(resolve(SRC, "../../../crates/proto/src/places.rs"), "utf8");
  assert.match(proto, /pub fn sandbox_provider_name_takes\(c: char\) -> bool \{\s*!\(c\.is_control\(\) \|\| matches!\(c, '\\u\{2028\}' \| '\\u\{2029\}'\) \|\| crate::invisible::hidden\(c, crate::invisible::Joiners::Allowed\)\)\s*\}/);
  const shapes = proto.match(/let shapes = matches!\(c, ([^)]*)\);/)[1].split(" | ").map((part) => [...part.matchAll(/\\u\{([0-9A-F]+)\}/g)].map((m) => parseInt(m[1], 16)));
  assert.match(proto, /sandbox_provider_name_takes\(c\) && !\(c\.is_whitespace\(\) \|\| c == '\\u\{2800\}' \|\| shapes\)/);
  const hidden = hubHidden();
  const differ = [];
  for (let cp = 0; cp <= 0x10ffff && differ.length <= 16; cp++) {
    if (cp >= 0xd800 && cp <= 0xdfff) continue; // a Rust char is never a surrogate
    const c = String.fromCodePoint(cp);
    const takes = !(cp <= 0x1f || (cp >= 0x7f && cp <= 0x9f) || cp === 0x2028 || cp === 0x2029 || hidden(cp));
    const shows = takes && !(/\p{White_Space}/u.test(c) || cp === 0x2800 || shapes.some(([lo, hi = lo]) => cp >= lo && cp <= hi));
    // Written out as Rust's `escape_unicode` has it, where the hub's `shown_name` does: what a name may not hold, and all
    // but a plain space of one that shows nothing (the white space around it gone first).
    const out = `\\u{${cp.toString(16)}}`;
    const alone = /\p{White_Space}/u.test(c) ? "" : shows ? c : out;
    if ((ownName(v(`a${c}b`)) !== "") !== takes || (ownName(v(c)) !== "") !== shows || shownName(`a${c}b`) !== `a${takes ? c : out}b` || shownName(c) !== alone) differ.push(cp.toString(16).padStart(4, "0"));
  }
  assert.deepEqual(differ, [], "code points the hub takes and the placeholder or a shown name does not, or the other way");
});

test("Attach a plugin: a plugin's own name is written out where it would turn, hide or break text, else said as it is", async () => {
  const { shownName } = await loadTsx("settings/AttachPlugin");
  for (const same of ["", "Lab Boxes", "iMessage (Sendblue)", "Café 沙箱", "Lab \u{1F468}\u200D\u{1F4BB}", "Lab \u2601\uFE0F", "می\u200Cخواهم", "क्\u200Dष", "葛\u{E0100}", "1.0.0-rc.1+build.5", "Lab\\u{202e}ved"]) {
    assert.equal(shownName(same), same);
  }
  for (const [name, said] of [
    ["  Lab \n", "Lab"],
    ["Lab\u202Eved", "Lab\\u{202e}ved"],
    ["Lab\nattached", "Lab\\u{a}attached"],
    ["Lab\u200B\u3164\u{E0041}", "Lab\\u{200b}\\u{3164}\\u{e0041}"],
    ["\u200D \uFE0F", "\\u{200d} \\u{fe0f}"],
    ["\u2800", "\\u{2800}"],
  ]) {
    assert.equal(shownName(name), said);
  }
});

test("Attach a plugin: a long run of spaces in a plugin's words is read once, not once a space", async () => {
  const { shownName, shownLine } = await loadTsx("settings/AttachPlugin");
  const long = `a${" ".repeat(60_000)}b`;
  const began = performance.now();
  assert.equal(shownName(`\n ${long} \n`), long);
  assert.equal(shownLine(` ${long}\n`), long);
  assert.equal(shownName(" ".repeat(60_000)), "");
  // Some 3 s when each space began the run again; a few ms now, with room for a busy machine.
  const took = performance.now() - began;
  assert.ok(took < 1_000, `${took} ms`);
});

test("Attach a plugin: a plugin's setup note reads on along one line, written out where it would turn or hide text", async () => {
  const { shownLine } = await loadTsx("settings/AttachPlugin");
  for (const same of ["", "Make a key on its developer page, then paste it.", "می\u200Cخواهم \u2601\uFE0F", "a  b", "a\u00A0b"]) {
    assert.equal(shownLine(same), same);
  }
  // As the hub's `escape_unseen_line` (crates/proto/src/places.rs) puts them.
  for (const [note, said] of [
    ["Make a key.\r\n\r\n\t- Paste it. \n", "Make a key. - Paste it."],
    ["Safe\u202Eti\u200B\nx", "Safe\\u{202e}ti\\u{200b} x"],
    ["a\u00A0b\u00A0\nc", "a\u00A0b c"],
    ["a\u2028b\u0085c\vd\x1B[2K", "a\\u{2028}b\\u{85}c\\u{b}d\\u{1b}[2K"],
    [" \n\t ", ""],
  ]) {
    assert.equal(shownLine(note), said);
    assert.equal(shownLine(said), said, "once");
  }
});

test("Attach a plugin: its list and what `done` hears (the channel's \"{name} attached\") say a plugin's own name so", async () => {
  // The form run with no page: its signals kept between draws by their order, its elements as plain objects.
  const For = () => null;
  const Show = () => null;
  const h = (tag, props, ...kids) => {
    if (tag === For) return (props.each ?? []).map((item, i) => kids[0](item, () => i));
    if (tag === Show) return props.when ? kids.map((k) => (typeof k === "function" ? k(() => props.when) : k)) : (props.fallback ?? null);
    return { tag, props: props ?? {}, kids };
  };
  const walk = (node) => (Array.isArray(node) ? node.flatMap(walk) : node && typeof node === "object" ? [node, ...walk(node.kids)] : []);
  const words = (node) => (Array.isArray(node) ? node.map(words).join("") : node && typeof node === "object" ? words(node.kids) : typeof node === "string" ? node : "");
  const BAD = "Lab\u202Eved\nx";
  const SAID = "Lab\\u{202e}ved\\u{a}x";
  const plugin = (path, name, more = {}) => ({ id: `dev.example.${path}`, name, version: "1.0.0", path, kind: "channel", ...more });
  const list = [plugin("good", "Lab \u{1F468}\u200D\u{1F4BB}"), plugin("bad", BAD, { version: "1.0.0-\u202Ex" }), plugin("setup", BAD, { setup_url: "https://example.com/keys", setup_note: "Make\u202E a\nkey" }), { ...plugin("unnamed", ""), id: "dev.example\u200B" }, plugin("spaces", " \n\u00A0")];
  for (const [typed, own, heard, failed] of [
    // An older hub, which checks no channel plugin's name.
    ["", BAD, SAID],
    ["", " Lab \u{1F468}\u200D\u{1F4BB} ", "Lab \u{1F468}\u200D\u{1F4BB}"],
    [" Mine ", BAD, "Mine", "name"],
    ["", "", ""],
  ]) {
    const held = [];
    let at = 0;
    const createSignal = (first) => {
      const i = at++;
      if (!(i in held)) held[i] = first;
      return [() => held[i], (n) => (held[i] = typeof n === "function" ? n(held[i]) : n)];
    };
    const read = async (name) => (name === "plugins.available" ? { plugins: list } : { ok: !failed, summary: "", name: own, version: "1.0.0", checks: [{ name: "manifest", ok: true, detail: "" }, ...(failed ? [{ name: failed, ok: false, detail: "" }] : [])] });
    const sent = [];
    const send = (name, args) => (sent.push([name, args]), { answer: Promise.resolve({ ok: true }) });
    const { AttachPlugin } = await loadTsx("settings/AttachPlugin", { "solid-js": { createSignal, For, Show }, "../sync": { read, send }, "../ui": { str }, "./DetailParts": { safeHref: str, siteName: str }, "./Form": { uid: () => "ap" } }, h);
    const done = [];
    const draw = async () => {
      at = 0;
      const drawn = AttachPlugin({ kind: "channel", done: (name) => done.push(name) });
      await new Promise((r) => setTimeout(r));
      return walk(drawn);
    };
    await draw();
    const all = await draw();
    // Each row by its radio: its name in `b`, its version beside it. A setup page's row is drawn as the others are.
    const rows = all.filter((n) => (n.tag === "label" || n.tag === "div") && n.props.class?.popt).map((n) => walk(n));
    assert.deepEqual(
      rows.map((row) => [words(row.find((n) => n.tag === "b")), words(row.filter((n) => n.tag === "span" && n.props.class === "q"))]),
      [["Lab \u{1F468}\u200D\u{1F4BB}", "1.0.0"], [SAID, "1.0.0-\\u{202e}x"], [SAID, "1.0.0"], ["dev.example\\u{200b}", "1.0.0"], ["dev.example.spaces", "1.0.0"], ["Another folder", ""]],
    );
    assert.deepEqual(all.filter((n) => n.tag === "span" && n.props.class === "chxd").map(words), ["Make\\u{202e} a key"]);
    // Picked by its folder, checked, then attached: only what is said changes, never what is sent.
    all.find((n) => n.tag === "input" && n.props.value === "bad").props.onChange();
    await new Promise((r) => setTimeout(r));
    if (typed) all.find((n) => n.props.id === "ap-n" && n.props.onInput).props.onInput(typed);
    all.find((n) => n.tag === "form").props.onSubmit({ preventDefault() {} });
    await new Promise((r) => setTimeout(r));
    assert.deepEqual(sent, [["plugin.attach", { kind: "channel", path: "bad", ...(typed ? { name: typed.trim() } : {}) }]]);
    assert.deepEqual(done, [heard]);
  }
  // Both channel pages toast what `done` hears.
  assert.match(source("assistant/Lines.tsx"), /done=\{\(attached\) => \{\s*if \(attached === undefined\) return ctx\.pick\("lines", null\);\s*say\(`\$\{attached \|\| "The plugin"\} attached`\)/);
});
