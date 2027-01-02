// Settings → Integrations, Wave B, Surface A (INTEGRATIONS_UNIFIED_SPEC 2, 5.1 to 5.3; the preview's `int-2-area.js`):
// the area's first page, Add custom plugin, its addresses and their names, what Settings search finds in it, what its
// row on the list says, and the two sections it gives a project's page and a machine's. No page: the pure parts are
// read from their sources (a `.tsx` module compiled with its JSX and its imports stood in for, the few it needs given
// for real), and what the screens say is read from the source text.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import ts from "typescript";
import { load } from "./ts.mjs";
import { AS_MARKUP, asEnglish } from "./i18n-english.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"), {}, AS_MARKUP);

/** Anything: callable, any property, iterable (`const [a, b] = createSignal()` at a module's top). */
const stub = new Proxy(function () {}, {
  get: (_, k) => (k === Symbol.iterator ? function* () { yield stub; yield stub; } : k === Symbol.toPrimitive ? () => "" : stub),
  apply: () => stub,
  construct: () => stub,
});

/** Imports `src/<rel>.tsx` with no page: its JSX draws nothing, every import stood in for but those named in `real`. */
async function loadTsx(rel, real = {}) {
  const js = ts.transpileModule(source(`${rel}.tsx`), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, jsx: ts.JsxEmit.React, jsxFactory: "__h", jsxFragmentFactory: "__F" },
  }).outputText;
  const deps = `__wba_${Math.random().toString(36).slice(2)}`;
  globalThis[deps] = { real, stub };
  const body = js
    .replace(/^import\s+["'][^"']+["'];?\s*$/gm, "")
    .replace(/^import\s+\{([^}]*)\}\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, names, spec) => {
      const list = names.split(",").map((n) => n.trim()).filter(Boolean).map((n) => n.replace(/\s+as\s+/, ": "));
      return `const { ${list.join(", ")} } = new Proxy(globalThis.${deps}.real[${JSON.stringify(spec)}] ?? {}, { get: (t, k) => (k in t ? t[k] : globalThis.${deps}.stub) });`;
    })
    .replace(/^import\s+(\w+)\s+from\s+["']([^"']+)["'];?\s*$/gm, (_, name) => `const ${name} = globalThis.${deps}.stub;`);
  assert.doesNotMatch(body, /^import\s/m, `an import of ${rel} was not stood in for`);
  const out = join(mkdtempSync(join(tmpdir(), "pill-wba-")), `${rel.replaceAll("/", "__")}.mjs`);
  writeFileSync(out, `const __h = () => null; const __F = () => null;\n${body}`);
  return import(pathToFileURL(out).href);
}

const TABS = await load("settings/tabs");
const C = await load("settings/integrations/catalog");
const { BUNDLED_MANIFESTS } = await load("settings/integrations/roster.gen");
const CAT = C.buildCatalog(BUNDLED_MANIFESTS);
const F = await load("settings/findSettings");
const str = (v) => (typeof v === "string" ? v : v === null || v === undefined ? "" : String(v));

const area = source("settings/integrations/Area.tsx");
const add = source("settings/integrations/AddPlugin.tsx");
const ints = source("settings/Integrations.tsx");
const project = source("settings/ProjectParts.tsx");
const places = source("settings/Places.tsx");
const mine = { "Area.tsx": area, "AddPlugin.tsx": add };

/** The words a source shows: its string literals and JSX text, comments left out. */
const shown = (src) => {
  const out = [];
  const scan = (n, file) => {
    if (ts.isStringLiteral(n) || ts.isNoSubstitutionTemplateLiteral(n) || ts.isJsxText(n)) out.push(n.text);
    else if (ts.isTemplateExpression(n)) out.push(n.head.text, ...n.templateSpans.map((s) => s.literal.text));
    ts.forEachChild(n, (c) => scan(c, file));
  };
  const f = ts.createSourceFile("x.tsx", src, ts.ScriptTarget.ES2022, true, ts.ScriptKind.TSX);
  scan(f, f);
  return out.join("\n");
};

// ------------------------------------------------------------------ the first page (5.1)

const plugin = { id: "plg_1", name: "Forgejo", line: "Pull requests on your own forge", cat: "software_cloud", group: "code", type: "cli", program: "fj", state: "test", node: "nod_a" };
// The real Area's pure parts (its Git accounts' states and which are left), for what the list says of the area.
const AREA = await loadTsx("settings/integrations/Area", { "./catalog": C, "../../ui": { str } });
const I = await loadTsx("settings/Integrations", {
  "../ui": { str },
  "./integrations/Area": AREA,
  "./connections": { connHealth: (c) => c.health, backendLabel: () => "CLI" },
  "./integrations/catalog": C,
  "./integrations/api": {
    useCatalog: () => () => CAT,
    usePlugins: () => () => [plugin],
    integrationRows: () => ({
      profiles: () => [
        { id: "p1", integration_id: "github", name: "Work", slug: "work" },
        { id: "p2", integration_id: "imessage", name: "Mac Studio", slug: "mac-studio", account_label: "iMessage on Mac Studio" },
      ],
      connections: () => [{ id: "k2", integration_id: "imessage", default_node_id: "nod_a" }],
      loaded: () => true,
    }),
    connectionOf: (rows, integration) => rows.find((c) => c.integration_id === integration),
    useMachines: () => () => [{ id: "nod_a", name: "Northfield" }],
    profileBySlug: (rows, integration, slug) => rows.find((p) => p.integration_id === integration && (p.slug === slug || p.id === slug)),
  },
  "./areaPage": { shared: (make) => () => make(), titleOf: (rows, loaded, id, loading, name) => rows.find((r) => r.id === id) ? name(rows.find((r) => r.id === id)) : loaded ? "Not found" : loading },
  "./tabs": TABS,
  "./Git": { gitTitle: (p) => (p.length ? "Git account" : "Integrations"), gitWide: () => false },
  "../sync": { useRowsLoaded: () => ({ rows: () => [{ id: "con_1", name: "Deploy tool" }], loaded: () => true }) },
});

test("the first page (Direction C): wide, the search and Add custom plugin side by side, its live region, what it finds, then the tabs and their panel", () => {
  for (const w of ['label="Search integrations"', 'placeholder="Search integrations"', 'class="um-int-top"', 'class="u-sr" role="status"', 'class="um-int-found"', "resultsSay(found().length)"]) assert.ok(area.includes(w), w);
  // A wide, cardless ledger: the wide column, the 1040 root inside it.
  assert.match(area, /<LPage wide>\s*<div class="um-int-root">/);
  // The search and Add custom plugin side by side in the toolbar.
  assert.match(area, /<div class="um-int-top">\s*<Search [^>]*\/>\s*<Btn icon="i-plus" onClick=\{add\}>\s*Add custom plugin\s*<\/Btn>\s*<\/div>/);
  // No results: the sentence, then the way on.
  assert.ok(area.includes('No integration matches "{typed()}". You can add your own.'));
  // While a query is on the tabs and their panel are not drawn at all; emptied, they come back. On a cold load neither
  // is drawn until what is connected is read (or the member chose a tab), so the default tab never swaps under a finger.
  assert.match(area, /<Show when=\{!typed\(\)\}>\s*<Show when=\{ready\(\) \|\| userPicked\(\)\} fallback=\{<div class="um-int-browse" aria-busy="true" \/>\}>\s*<Browse /);
  // Latched: once ready it stays ready (a reconnect's catch-up never takes the tabs away); 1.5s at most in all.
  assert.ok(area.includes("const ready = createMemo((was?: boolean) => !!was || waited() || (k.loaded() && answered() !== undefined));"));
  assert.ok(area.includes("setTimeout(() => setWaited(true), 1500)"), "a slow plugin answer holds the page a moment at most");
  // No results: the sentence alone; Add custom plugin is the toolbar's, right above it, never a second one.
  assert.equal((area.match(/Add custom plugin\s*<\/Btn>/g) ?? []).length, 1);
  // The groups' heads follow the page's h1: h2.
  assert.ok(area.includes('<h2 class="um-int-part-h">'));
  assert.ok(area.indexOf('class="um-int-top"') < area.indexOf("<Browse "), "the toolbar, then the tabs and their panel");
  // No sections of the old page: neither All integrations nor a Connected section under the catalog.
  assert.doesNotMatch(area, /<LSection/);
  assert.doesNotMatch(area, /catalogNote|um-int-conn-h|um-int-all-h/);
  // A result found by another name ends with it; a plugin is found the same way.
  assert.match(area, /by=\{f\(\)\.by \|\| undefined\}/);
  assert.ok(area.includes("findablePlugin"));
  // The search, the chosen tab and whether the member chose it outlive the page.
  assert.match(area, /^const \[query, setQuery\] = createSignal\(""/m);
  assert.match(area, /^const \[chosen, setChosen\] = createSignal<TabId>\(FIRST_CATEGORY/m);
  assert.match(area, /^const \[userPicked, setUserPicked\] = createSignal\(false/m);
  assert.match(area, /^export type TabId = "connected" \| CategoryId;/m);
});

test("the Connected table: one table of built-ins, plugins and custom connections, grouped by state, icons and Custom, the phone's rows", () => {
  for (const w of ['class="um-int-conn"', 'class="us-table" aria-label="Added integrations"', ">Integration<", "Profiles", "Runs on", "Triggers", "Status", 'class="us-table-b"', "<RowTitle name={r().name} tier={r().tier} />", "size={26}", "size={28}"]) assert.ok(area.includes(w), w);
  // The Triggers column is drawn only while some row has a trigger: header and cells alike.
  assert.ok(area.includes("const triggers = () => !props.rows.every((r) => !r.triggers);"));
  assert.equal((area.match(/<Show when=\{triggers\(\)\}>/g) ?? []).length, 2, "the head's cell and each row's");
  // Columns go by their class in a narrow column, never by position, and the chip never goes.
  for (const c of ["um-int-c-prof", "um-int-c-on", "um-int-c-trig", "um-int-c-st"]) assert.ok(area.includes(c), c);
  const css = source("design/integrations.css");
  assert.doesNotMatch(css, /\.um-int-conn tr > :nth-child|\.um-int-conn \.um-int-tier\s*\{/);
  assert.doesNotMatch(css, /(^|[\s;{])columns:\s*\d/m, "the shelf is a grid, never CSS columns");
  // No empty Connected section: with nothing connected its tab is not there at all.
  assert.ok(!area.includes("Nothing connected yet"));
  // A custom connection from before Wave B is Custom too.
  assert.match(area, /key: `con:\$\{str\(c\.id\)\}`, name: str\(c\.name\), tier: "plugin", icon: \{ kind: "legacy" \}/);
  // A member's plugin leads with its own icon where it has one (`icon_svg`), else the puzzle glyph.
  assert.match(area, /key: `plugin:\$\{p\.id\}`, name: p\.name, tier: "plugin", icon: \{ kind: "plugin", \.\.\.\(p\.iconSvg \? \{ svg: p\.iconSvg \} : \{\}\) \}/);
  assert.match(area, /key: `git:\$\{str\(g\.id\)\}`, name: gitLabel\(g\), icon: \{ kind: "git" \}/);
  // Built-ins, the member's plugins and the custom connections from before, in one list, grouped by state.
  // The Git accounts from before Wave B that no profile took over follow them, every forge's (P2-7): a failing one is
  // shown, so the sidebar's count of it has a row here.
  // One held back from the catalog, then one whose integration has left it, come after them all.
  assert.match(area, /\[\.\.\.built, \.\.\.own, \.\.\.legacy, \.\.\.accounts, \.\.\.unlisted, \.\.\.removed\]/);
  assert.ok(area.includes('path: ["git", str(g.id)]'), "a Git account's row opens its page");
  // No way to add a Git account here: the built-in GitHub and GitLab integrations are in the catalog.
  assert.ok(!area.includes('open(["git", "add"])') && !area.includes("Add a Git account"), "no Add a Git account");
  // Grouped by state, in the order read within each; the one retired row after them all.
  assert.ok(area.includes(".sort((a, b) => stateRank(a.x.state) - stateRank(b.x.state) || a.i - b.i)"));
  // A retired row's Disconnect never stands in the chevrons' cell, where it would take its width from every name.
  assert.match(area, /<td class="um-int-c-do" colspan="2">\s*<span class="um-int-do">\s*<span class="um-int-do-w">\{r\(\)\.state\.word\}<\/span>\s*<LeaveBtn /);
  // The phone: the kit's rows, "Work and Personal, on Mac Studio".
  assert.match(area, /when=\{!phone\(\)\}/);
  // The phone's second line: "Work and Personal, on Mac Studio"; a profile named after its machine is said once, and
  // "Any machine" reads "on any machine".
  assert.ok(area.includes("on ? `on ${on}` : \"\""));
  assert.ok(area.includes("r.profiles && r.profiles !== r.on ? r.profiles : \"\""));
});

test("the tabs: Connected first while anything is connected (else not there), the eight categories, one panel, a two-column grid, Next", () => {
  for (const w of [
    'class="um-int-browse"',
    'class="um-int-tabs" role="tablist" aria-label="Categories" data-scroll-x=""',
    'class="um-int-tab"',
    'role="tab"',
    'class="um-int-tab-t"',
    'class="um-int-tab-n"',
    'class="um-int-shelf" role="tabpanel" id="um-int-shelf" data-tab={active()}',
    "aria-labelledby={`um-int-tab-${active()}`}",
    "id={`um-int-tab-${one().id}`}",
    'class="um-int-parts"',
    'class="um-int-part"',
    'class="um-int-part-h"',
    '<LRows class="um-int-grid">',
    'class="um-int-next"',
    'lead="Next"',
    'name: "Other"',
  ])
    assert.ok(area.includes(w), w);
  assert.doesNotMatch(area, /um-int-idx/, "the old two-column index is gone");
  // Connected leads the row only while anything is connected; the categories follow in their order.
  // Its pill counts every row listed under it, as every other tab's does (itm_01MAESWGCG1G3ZN7BWCZR627RA); the sidebar's
  // "N connected" counts the ready ones alone.
  assert.ok(area.includes('...(props.rows.length ? [{ id: "connected" as const, name: "Added", n: props.rows.length }] : []),'));
  assert.doesNotMatch(area, /connectedCount/, "no ready-only count on the tab");
  assert.ok(area.includes("...CATEGORIES.map((c) => ({ id: c.id, name: c.name, n: size(c.id) })),"));
  // The panel: the Connected table alone, else the category's shelf.
  assert.match(area, /when=\{active\(\) === "connected"\}/);
  assert.match(area, /<ConnectedTable rows=\{props\.rows\} open=\{open\} leave=\{props\.leave\} \/>\s*<\/Show>/);
  // No Git way in under the table, under Software & Cloud, or while nothing is connected.
  assert.doesNotMatch(area, /GitWayIn|um-int-foot/);
  assert.ok(!area.includes('open(["git", "add"])') && !area.includes("Add a Git account"), "no Add a Git account");
  // A roving tabindex; the arrow keys, Home and End; each tab named with what it holds; the one moved to in sight.
  assert.match(area, /tabindex=\{active\(\) === one\(\)\.id \? 0 : -1\}/);
  for (const k of ["ArrowDown", "ArrowUp", "ArrowRight", "ArrowLeft", '"Home"', '"End"']) assert.ok(area.includes(k), k);
  assert.ok(area.includes('scrollIntoView({ inline: "nearest", block: "nearest" })'));
  assert.ok(area.includes('aria-label={one().n === 1 ? `${one().name}, ${one().n} integration` : `${one().name}, ${one().n} integrations`}'));
  // A press brings the shelf's first 120px into sight where it starts under the fold.
  assert.match(area, /if \(room < 120\)/);
  // The two columns are a grid from 480px of the root's width: a tablet's column has two, a phone's (358) one.
  const css = source("design/integrations.css");
  assert.match(css, /@container um-int-root \(min-width: 480px\) \{\s*\.um-int-grid \{\s*grid-template-columns: repeat\(2, minmax\(0, 1fr\)\);\s*column-gap: 32px;/);
  assert.match(css, /\.um-int-root \{[^}]*max-width: 1040px;[^}]*\}/);
  assert.match(css, /\.um-int-root \{[^}]*container: um-int-root \/ inline-size;/);
  assert.match(css, /\.um-int-tab\[aria-selected="true"\] \{\s*background: var\(--u-text\);\s*color: var\(--u-ground\);/);
  // Everyday & Personal first.
  assert.equal(C.FIRST_CATEGORY, "everyday_personal");
});

test("Custom, everywhere a member's own plugin or custom connection is named: the chip in the name, never its end", () => {
  assert.equal(C.TIER_WORD.plugin, "Custom");
  assert.equal(C.tierChip("plugin"), "Custom");
  // Only Custom carries a chip: a vendor's hosted server (Official Remote MCP) and open source carry none.
  assert.equal(C.tierChip("remote"), "");
  assert.equal(C.tierChip("cli"), "");
  assert.equal(C.tierChip("mcp"), "");
  for (const f of ["settings/integrations/Detail.tsx", "settings/integrations/SetupKinds.tsx"]) {
    assert.doesNotMatch(source(f), /<TierChip|um-int-tierline/, `${f} draws no tier chip`);
  }
  assert.doesNotMatch(source("design/integrations.css"), /um-int-tierline/, "no rule left for a line that is gone");
  const parts = source("settings/integrations/parts.tsx");
  // The chip sits right after the name, in RowTitle, so a fault's word or a search's other name never puts it away.
  assert.match(parts, /export function RowTitle\(props: \{ name: string; tier\?: Tier \}\)/);
  assert.match(parts, /<span class="um-int-name">\{props\.name\}<\/span>\s*<Show when=\{props\.tier\}>\{\(t\) => <TierChip tier=\{t\(\)\} \/>\}<\/Show>/);
  assert.ok(parts.includes('props.tier === "plugin" ? "um-int-tier um-int-tier-custom" : "um-int-tier"'));
  // `always` falls back to Open source for a CLI or an MCP server only, never for a vendor's hosted server.
  assert.ok(parts.includes('props.always && (props.tier === "cli" || props.tier === "mcp") ? TIER_WORD.open : ""'));
  assert.ok(parts.includes("name={<RowTitle name={props.entry.name} tier={props.entry.tier} />}"), "a catalog row");
  assert.ok(area.includes('name={<RowTitle name={props.plugin.name} tier="plugin" />}'), "a plugin's row, in a shelf or a search");
  assert.doesNotMatch(parts + area, /end=\{[^}]*TierChip/, "never the row's end");
  // A plugin's and a custom connection's own pages say Custom beside their title, in the bar (kit Page titleEnd).
  assert.doesNotMatch(ints, /um-int-tierline/);
  assert.match(ints, /titleEnd: \(path\) => \(customPage\(path\) \? <TierChip tier="plugin" \/> : undefined\),/);
  // Read once (the callback form): a change of the area's row never builds the chip twice.
  assert.match(source("kit/Page.tsx"), /<Show when=\{props\.titleEnd\}>\{\(end\) => <span class="u-bar-end">\{end\(\)\}<\/span>\}<\/Show>/);
  assert.match(source("settings/Settings.tsx"), /titleEnd=\{def\(\)\?\.titleEnd\?\.\(rest\(\)\)\}/);
  // Which pages are the member's own: a plugin's (not Add), a custom connection's; never a built-in, Git or a category.
  for (const [p, want] of [[["plugins", "plg_1"], true], [["plugins", "add"], false], [["con_1"], true], [["github"], false], [["github", "work"], false], [["git", "gia_1"], false], [["all", "software_cloud"], false], [[], false], [["con_gone"], false]])
    // No page drawn here: a chip is the stand-in's null, none is undefined.
    assert.equal(I.integrationsArea.titleEnd(p) !== undefined, want, p.join("/"));
  const css = source("design/integrations.css");
  assert.match(css, /\.um-int-tier-custom \{\s*background: var\(--u-step\);\s*color: var\(--u-text-2\);/);
  // A plugin is found by the word too.
  assert.ok(C.findablePlugin({ id: "p", name: "Weatherdesk", line: "", cat: "software_cloud" }).near.includes("Custom"));
});

test("every built-in's icon: drawn from the build's data, one for each manifest, only allowlisted shapes and attributes, nothing set as HTML", async () => {
  const { INTEGRATION_ICONS } = await load("settings/integrations/icons.gen");
  const gen = await import(pathToFileURL(resolve(SRC, "../tools/gen-integrations-roster.mjs")).href);
  const ids = Object.keys(INTEGRATION_ICONS);
  // One icon for each built-in manifest the roster carries, none beside them.
  assert.deepEqual(ids.sort(), BUNDLED_MANIFESTS.map((m) => m.folder).sort());
  for (const e of CAT) assert.ok(INTEGRATION_ICONS[e.id], `${e.id} has an icon`);
  const SHAPES = new Set(["path", "rect", "circle", "line", "polyline", "polygon", "ellipse"]);
  for (const [id, icon] of Object.entries(INTEGRATION_ICONS)) {
    assert.ok(icon.nodes.length, id);
    for (const [tag, attrs] of icon.nodes) {
      assert.ok(SHAPES.has(tag), `${id}: ${tag}`);
      // The spread `<path {...a} />` applies whatever key is there: each must be one the generator allows.
      for (const [k, v] of Object.entries(attrs)) {
        assert.ok(gen.ICON_ATTRS.includes(k), `${id}: ${k} is not an allowed attribute`);
        assert.doesNotMatch(v, /url\(|javascript:|[<>"&]/i, `${id}: ${k}=${v}`);
      }
    }
    for (const k of Object.keys(icon.attrs)) assert.ok(gen.ICON_ROOT_ATTRS.includes(k), `${id}: the root's ${k}`);
  }
  const parts = source("settings/integrations/parts.tsx");
  // A member's plugin icon is read and drawn as data too (iconParse.ts, thread/integrationIcon.ts), never as HTML.
  for (const src of [parts, area, ints, source("settings/integrations/iconParse.ts"), source("thread/integrationIcon.ts")]) assert.doesNotMatch(src, /innerHTML|outerHTML|insertAdjacentHTML|dangerouslySetInnerHTML|DOMParser|createContextualFragment/);
  assert.match(parts, /export function IntegrationIcon\(props: \{ id\?: string; kind\?: IconKind; svg\?: string; size\?: 20 \| 26 \| 28 \| 32 \| 36 \}\)/);
  // What has no mark of its own wears Pill's icon for it, from the sprite.
  for (const k of ["plugin", "legacy", "git", "retired", "blank"]) {
    assert.ok(parts.includes(`  ${k}: "i-${k}",`), `the ${k} icon`);
    assert.ok(source("design/sprite.svg").includes(`<symbol id="i-${k}"`), `i-${k} is in the sprite`);
  }
  // The generator refuses anything outside the allowlist.
  const H = '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor">';
  for (const bad of [`${H}<script>x</script></svg>`, `${H}<foreignObject/></svg>`, `${H}<style>*{}</style></svg>`, `${H}<path d="M0 0" onload="x"/></svg>`, `${H}<path d="M0 0" fill="url(#a)"/></svg>`, `${H}<use href="#a"/></svg>`, `${H}text</svg>`, `${H}<path d="M0 0&#60;"/></svg>`, `${H}<path d="M0 0"/></path></svg>`, `${H}<g opacity="0.5"><path d="M0 0"/></g></svg>`, `${H}<path d="M0 0" constructor="x"/></svg>`])
    assert.throws(() => gen.parseIcon(bad), undefined, bad);
  // A brand's own colours (hex, numeric rgb/rgba) are kept; anything that reaches outside the icon is refused.
  for (const paint of ["#F38020", "#fff", "#635BFFcc", "#0a0b", "rgb(62, 207, 142)", "rgba(0,0,0,0.5)", "rgba(255, 255, 255, .25)"]) {
    const icon = gen.parseIcon(`${H}<path d="M0 0h24" fill="${paint}" stroke="${paint}"/></svg>`);
    assert.deepEqual([icon.nodes[0][1].fill, icon.nodes[0][1].stroke], [paint, paint], paint);
  }
  for (const paint of ["url(#a)", "var(--x)", "javascript:alert(1)", "red", "inherit", "#12", "#1234567", "rgb(1,2)", "rgb(a,b,c)", "rgb(10% 20% 30% / 50%)", "hsl(0,0%,0%)", "context-fill"]) {
    assert.throws(() => gen.parseIcon(`${H}<path d="M0 0" fill="${paint}"/></svg>`), undefined, paint);
  }
  // A group's attributes are folded into its shapes.
  assert.deepEqual(gen.parseIcon(`${H}<g stroke-width="2"><circle cx="1" cy="2" r="3"/></g></svg>`).nodes, [["circle", { "stroke-width": "2", cx: "1", cy: "2", r: "3" }]]);
});

test("Area's pure parts: each built-in connection with its entry and state; a choice of category by address", async () => {
  const Git = await loadTsx("settings/Git", { "../ui": { str } });
  const A = await loadTsx("settings/integrations/Area", { "./catalog": C, "../../ui": { str }, "../Git": Git });
  assert.deepEqual(["Retired", "Disconnected", "Connected", "Needs attention"].sort((a, b) => A.stateRank({ word: a }) - A.stateRank({ word: b })), ["Needs attention", "Connected", "Disconnected", "Retired"]);
  // Not connected, the reason takes the machine's place; where the machine is what does not answer, it stays.
  const line = (profiles, on, state) => A.phoneLine({ profiles, on, state: { word: "Needs attention", fault: true, why: "", ...state } });
  assert.equal(line("Work", "Studio server", { word: "Connected" }), "Work, on Studio server");
  assert.equal(line("Work", "Studio server", { status: "Signed out", why: "Work is signed out." }), "Work, signed out");
  assert.equal(line("Work", "Studio server", { status: "Not answering", why: "Studio server is not connected." }), "Work, on Studio server, not answering");
  assert.equal(line("", "Studio server", { why: "Not answering since 14:02" }), "On Studio server, not answering since 14:02");
  assert.equal(line("", "Build server", { status: "Not working", why: "Remove it, then add it again." }), "Not working");
  assert.equal(line("", "", { why: "Its machine was removed" }), "Its machine was removed");
  assert.equal(line("Phone", "Studio server", { word: "Disconnected", status: "Unchecked", why: "Phone" }), "Phone, unchecked");
  // A hosted service's line is its profiles alone, its address on its page; the reason still follows them.
  const hosted = (profiles, state) => A.phoneLine({ profiles, on: "mcp-eu.mixpanel.com", tier: "remote", state: { word: "Connected", fault: false, why: "", ...state } });
  assert.equal(hosted("Work"), "Work");
  assert.equal(hosted("Work", { word: "Needs attention", fault: true, status: "Signed out", why: "Work is signed out." }), "Work, signed out");
  const machines = [{ id: "nod_a", name: "Mac Studio", os: "macOS", connected: true, hub: true, sandboxes: false, screen: true }];
  const conns = [
    { id: "k1", integration_id: "github", default_node_id: "nod_a" },
    { id: "k2", integration_id: "uber", default_node_id: "nod_a" },
    { id: "k3", integration_id: "not-in-the-catalog" },
  ];
  const profiles = [
    { id: "p1", integration_id: "github", name: "Work", slug: "work", auth_state: "ok" },
    { id: "p2", integration_id: "uber", name: "Personal", slug: "personal", auth_state: "expired" },
  ];
  // A legacy Git account no profile migrated is listed (Forgejo too); a failing one is a fault.
  const accounts = [{ id: "g1", forge: "github", state: "ok" }, { id: "g2", forge: "forgejo", state: "failing" }, { id: "g3", forge: "gitlab" }];
  const left = A.gitLeft(accounts, [{ id: "p9", integration_id: "github", name: "Work", git_config: { legacy_git_account: "g1" } }]);
  assert.deepEqual(left.map((g) => g.id), ["g2", "g3"]);
  // Moved onto Forgejo's profile too, it is shown once.
  assert.deepEqual(A.gitLeft(accounts, [{ id: "p8", integration_id: "forgejo", name: "Codeberg", git_config: { legacy_git_account: "g2" } }]).map((g) => g.id), ["g1", "g3"]);
  assert.deepEqual(["github", "gitlab", "forgejo", "git", "aws"].map(C.isGitForge), [true, true, true, false, false]);
  assert.deepEqual(A.gitState(accounts[1]), { word: "Needs attention", fault: true, why: "", status: "Not signing in" }, "no reason kept");
  // The reason its page says, with no full stop, so a list and the page read the same.
  assert.equal(A.gitState({ ...accounts[1], reason: "HTTP 401: Bad credentials" }).status, "The forge refused the token");
  assert.deepEqual(A.gitState(accounts[0]), { word: "Connected", fault: false, why: "" });
  assert.deepEqual(A.gitState(accounts[2]), { word: "Disconnected", fault: false, why: "", status: "Not checked yet", notYet: true });
  // Not checked yet is listed, never counted as connected; the other two carry no flag.
  assert.deepEqual([A.gitState(accounts[2]).notYet, A.gitState(accounts[0]).notYet, A.gitState(accounts[1]).notYet], [true, undefined, undefined]);
  const got = A.builtInStates(CAT, conns, profiles, machines, 0);
  assert.deepEqual(got.map((x) => [x.e.id, x.state.word, x.state.fault]), [["github", "Connected", false], ["uber", "Needs attention", true]], "an id the catalog lacks is left out");
  assert.equal(typeof A.chooseCategory, "function");
  assert.equal(A.chooseCategory("no_such_category"), false);
  assert.equal(A.chooseCategory("software_cloud"), true);
  // The tab shown: Connected leads until the member picks one, and only while anything is connected.
  assert.equal(A.activeTabOf(false, "everyday_personal", 3), "connected");
  assert.equal(A.activeTabOf(false, "software_cloud", 0), "everyday_personal");
  assert.equal(A.activeTabOf(true, "software_cloud", 3), "software_cloud");
  assert.equal(A.activeTabOf(true, "connected", 2), "connected");
  assert.equal(A.activeTabOf(true, "connected", 0), "everyday_personal", "Connected emptied falls back to the first category");
});

// ------------------------------------------------------------------ Add custom plugin (5.3)

test("Add custom plugin: one choice, one form, what it adds, one primary at a time", async () => {
  for (const w of [
    'label="How to add it"',
    '"From a file"',
    '"Ask an agent"',
    'label="Plugin file"',
    // Short enough that a phone shows the file's whole name, extension and all.
    "placeholder={`~/weatherdesk/${PLUGIN_FILE}`}",
    "hint={`The ${PLUGIN_FILE} that describes the tool.`}",
    '"Checking" : "Check file"',
    "setError(checkRefused(a.reason, machineIn(machines(), node)));",
    'name="What it adds"',
    'k: "Name"',
    'k: "Kind"',
    'k: "Listed under"',
    'k: "Runs on"',
    'k: "Starts", v: "Waiting for approval", help: "Agents cannot use it until you approve it."',
    "Add plugin",
    'label="What should it connect to?"',
    "Write the brief",
    'name="Brief" note="Not sent"',
    'class="um-int-brief"',
    "Open in a new thread",
    'class="um-int-add"',
    // m-d: one line is said when a check lands, never the whole block of facts.
    '<p class="u-sr" role="status">',
    'class="um-int-add-out">',
    // m-b: Add reads the file its machine checked; a file changed since is checked again, never added unseen.
    "file: o.file || file,",
    "if (!a.ok && addRefused(a.reason) === CHANGED_SAYS()) {",
    "pluginCheck(file, node)",
    // M1: Add is pinned to the hash the check answered; N1: what it runs, folded under what it adds.
    "pluginAdd(d.file, d.node, d.hash || undefined)",
    "hash: o.manifest_sha256 ?? \"\",",
    "runs: readRuns(o.execution),",
    '<TechnicalDetails runs={d().runs} machine={machineName(machines(), d().node)} others="test" shut={pluginShut(d(), d().node, machines(), machines.loaded())} program={d().program} file={d().file} hash={d().hash || undefined} hashHelp={PIN_SAYS()} />',
    "if (!a.ok) return void setWhy(addRefused(a.reason));",
    // The answer's `kind` is its own tag (`integration_plugin_checked`): an MCP server is said as one by `plugin_kind`.
    'kind: (o.plugin_kind ?? o.kind) === "mcp" ? "MCP server" : "Command-line tool"',
    // A plugin's file is on one of the member's own machines: never a cloud sandbox.
    "const hosts = createMemo(() => machines().filter((m) => m.connected && !m.cloud));",
  ])
    assert.ok(add.includes(w), w);
  // The machine only when more than one can run it.
  assert.match(add, /<Show when=\{hosts\(\)\.length > 1\}>\s*<LRows>\s*<LChoice\s+name="On"/);
  // One primary: "Check file" gives it up once the file has passed, "Write the brief" once the brief is written.
  assert.match(add, /kind=\{done\(\) \? "" : "pri"\}/);
  assert.match(add, /kind=\{written\(\) \? "" : "pri"\}/);
  const Fault = await load("settings/integrations/pluginFault");
  const P = await loadTsx("settings/integrations/AddPlugin", { "./api": { PLUGINS_NOT_HERE: "plugins-not-here" }, "./pluginFault": Fault, "../../shell/refusals": { plainWords: (r, f) => r || f } });
  // A hub without the plugin commands is said as that, never as a fault of the file or its path (P2-11).
  assert.equal(P.checkRefused("plugins-not-here", "Mac mini"), P.PLUGINS_NOT_HERE_SAYS());
  // M1: a file changed between Check and Add is said as that, with what to do.
  assert.equal(P.addRefused("/home/sam/w/pill-plugin.json changed since it was checked: check it again, then add it"), P.CHANGED_SAYS());
  assert.equal(P.CHANGED_SAYS(), "The file changed after it was checked. Check it again, then add it.");
  assert.equal(P.addRefused("com.example.w is already added"), "com.example.w is already added");
  assert.equal(P.PIN_SAYS(), "Adding it refuses the file if it changes after this check.");
  assert.equal(P.checkedSays("Weatherdesk"), "Weatherdesk passed the check. What it adds is below.");
  assert.match(add, /addRefused\(a\.reason\) === CHANGED_SAYS\(\)\) \{\s*\/\/[^\n]*\n\s*setDone\(null\);\s*setError\(CHANGED_SAYS\(\)\);/);
  assert.match(P.PLUGINS_NOT_HERE_SAYS(), /This hub cannot add your own plugins yet/);
  assert.equal(P.checkRefused("No such file or directory", "Mac mini"), "No file at that path on Mac mini.");
  assert.equal(P.checkRefused("", "Mac mini"), "This file did not pass the check.");
  // A manifest's own check that says a field is missing is the file's check, never a missing file.
  assert.equal(P.checkRefused("the plugin does not pass its checks: install is missing", "Mac mini"), "install is missing.");
  // Nor is a value the file gives that says "not found"; and Add, which checks it again, says the same.
  const notFound = "the plugin's file does not read: integration manifest: triggers_policy: unknown variant `not found`, expected `enabled` or `none`";
  assert.equal(P.checkRefused(notFound, "Mac mini"), 'triggers_policy cannot be "not found". Use one of: enabled, none.');
  assert.equal(P.addRefused(notFound), 'triggers_policy cannot be "not found". Use one of: enabled, none.');
  // No Check or Add button that can only fail: a hub whose catalog lists no plugins, or that refuses the commands by
  // name, gets the sentence in their place.
  assert.ok(add.includes("<Show when={lists() !== false && !refused()} fallback={<p class=\"us-none um-int-add-no\">{PLUGINS_NOT_HERE_SAYS()}</p>}>"));
  assert.ok(add.includes("if (!a.ok && a.reason === PLUGINS_NOT_HERE) return props.notHere();"));
  // Nor "Ask an agent" there: its brief ends "approve it in Settings", which that hub cannot do.
  assert.match(add, /<Show when=\{lists\(\) !== false\}>\s*<Seg\s+label="How to add it"/);
  assert.ok(add.includes('<Show when={how() === "agent" && lists() !== false} fallback={<FromFileOrNot go={props.go} />}>'));
  assert.equal(P.pathProblem(""), "Give the file's full path.");
  assert.equal(P.pathProblem("   "), "Give the file's full path.");
  assert.equal(P.pathProblem("~/plugins/weatherdesk/manifest.json"), "The file must be named pill-plugin.json.");
  assert.equal(P.pathProblem("~/plugins/weatherdesk/not-pill-plugin.json"), "The file must be named pill-plugin.json.");
  assert.equal(P.pathProblem("~/plugins/weatherdesk/pill-plugin.json"), "");
  assert.equal(P.pathProblem("C:\\plugins\\weatherdesk\\pill-plugin.json"), "");
  // The brief: a pill-plugin.json of the integration kind, which sign-in, a timer or a stream (no webhooks), in test.
  const lines = P.pluginBriefLines("  Track my parcels  ");
  assert.equal(lines[1], "Track my parcels");
  const all = lines.join(" ");
  for (const w of ["pill-plugin.json of the integration kind", "say which kind", "check on a timer or hold a stream: no webhooks", "Leave it in test"]) assert.ok(all.includes(w), w);
  const b = P.pluginBrief("Track my parcels");
  assert.equal(b.project, null);
  assert.deepEqual(b.facts, [["Connects to", "Track my parcels"]]);
  assert.ok(b.instruction.includes("no webhooks"));
  // Opened as `BuildWithAgent` opens one: Settings closes, the thread waits for Start.
  assert.match(add, /leaveSettings\(\);\s*discussBrief\(b\);/);
});

test("a plugin's file that does not pass says the field, the value and what may stand there", async () => {
  const { fileFault, isFileFault } = await load("settings/integrations/pluginFault");
  const reads = (why) => `the plugin's file does not read: integration manifest: ${why}`;
  const reasons = "expected one of `stateless_local_tool`, `reference_lookup`, `write_only_action`, `no_upstream_read_api`, `sensitive_or_owner_opt_out`";
  const options = "stateless_local_tool, reference_lookup, write_only_action, no_upstream_read_api, sensitive_or_owner_opt_out";
  for (const [why, said] of [
    [reads(`triggers_none_reason: unknown variant \`It is a local tool\`, ${reasons}`), `triggers_none_reason cannot be "It is a local tool". Use one of: ${options}.`],
    // A hub from before says no field.
    [reads(`unknown variant \`It is a local tool\`, ${reasons}`), `"It is a local tool" is not an allowed value. Use one of: ${options}.`],
    // The value is anyone's text: its own backticks and colons, and however long.
    [reads("triggers_policy: unknown variant `a `b`, expected: c`, expected `enabled` or `none`"), 'triggers_policy cannot be "a `b`, expected: c". Use one of: enabled, none.'],
    [reads(`triggers_policy: unknown variant \`${"x".repeat(500)}\`, expected \`enabled\` or \`none\``), `triggers_policy cannot be "${"x".repeat(59)}…". Use one of: enabled, none.`],
    [reads("runtime.comand: unknown field `comand`, expected one of `mode`, `command`"), "runtime.comand is not a known field."],
    [reads("runtime: unknown field `comand`, expected one of `mode`, `command`"), "runtime.comand is not a known field."],
    // A long path is cut from its start: the misspelt name is its end.
    [reads(`${"deep.".repeat(20)}comand: unknown field \`comand\`, expected \`command\``), `…${`${"deep.".repeat(20)}comand`.slice(-59)} is not a known field.`],
    [reads("auth.providers[0]: missing field `kind`"), "auth.providers[0].kind is missing."],
    [reads("missing field `id`"), "id is missing."],
    // A value of the wrong type: what the field takes, never a type's name in Pill's own code.
    [reads("runtime.command: invalid type: integer `5`, expected a string"), "runtime.command must be text."],
    [reads("triggers_policy: invalid type: integer `5`, expected string or map"), "triggers_policy must be text."],
    [reads('runtime: invalid type: string "npx x, expected y", expected struct IntegrationRuntime'), "runtime must be an object."],
    [reads("runtime: invalid length 0, expected struct IntegrationRuntime with 40 elements"), "runtime must be an object."],
    [reads('auth.env: invalid type: string "x", expected a map'), "auth.env must be an object."],
    // A map's own key is said as the file has it: an adapter's contract id holds an `@`.
    [reads('adapters.work.items@1: invalid type: string "x", expected struct ContractAdapterSpec'), "adapters.work.items@1 must be an object."],
    [reads('adapters.work.items@1.ops: invalid type: string "x", expected a map'), "adapters.work.items@1.ops must be an object."],
    [reads("adapters.work.items@1: missing field `mode`"), "adapters.work.items@1.mode is missing."],
    [reads("adapters.work.items@1.mode: unknown variant `rw`, expected `read_only` or `read_write`"), 'adapters.work.items@1.mode cannot be "rw". Use one of: read_only, read_write.'],
    [reads('spec: invalid type: string "one", expected u32'), "spec must be a number."],
    [reads('built_in: invalid type: string "no", expected a boolean'), "built_in must be true or false."],
    [reads('aliases: invalid type: string "x", expected a sequence'), "aliases must be a list."],
    // A number that does not fit is one already; the rest have no type to name.
    [reads("spec: invalid type: floating point `1.5`, expected u32"), "spec has a value Pill cannot read."],
    [reads("spec: invalid value: integer `-1`, expected u32"), "spec has a value Pill cannot read."],
    [reads("auth.oauth.scopes: data did not match any variant of untagged enum OauthScopes"), "auth.oauth.scopes has a value Pill cannot read."],
    // A check that words its own, after its field or not.
    [reads('triggers[0].kind: trigger kind "webhook" is refused: Pill never opens inbound webhooks'), 'triggers[0].kind: trigger kind "webhook" is refused: Pill never opens inbound webhooks.'],
    ["the plugin's file does not read: $.webhook_url, $.a.webhook names a webhook: Pill never opens inbound webhooks", "webhook_url, a.webhook names a webhook: Pill never opens inbound webhooks."],
    ['the plugin does not pass its checks: triggers_policy "none" needs triggers_none_reason: why it has none', 'triggers_policy "none" needs triggers_none_reason: why it has none.'],
    // Each rule on its own line, whatever `; ` it holds; the first five, then how many more; each cut on its own.
    ["the plugin does not pass its checks: publisher is empty\nsummary is empty; say it\nid \"x\" is not reverse-DNS, e.g. dev.example.tool", 'publisher is empty.\nsummary is empty; say it.\nid "x" is not reverse-DNS, e.g. dev.example.tool.'],
    [`the plugin does not pass its checks: ${[1, 2, 3, 4, 5, 6, 7].map((n) => `f${n} is empty`).join("\n")}`, "f1 is empty.\nf2 is empty.\nf3 is empty.\nf4 is empty.\nf5 is empty.\n+2 more"],
    [`the plugin does not pass its checks: ${"x".repeat(320)}\n${"y".repeat(321)}`, `${"x".repeat(320)}.\n${"y".repeat(319)}…`],
    // Not JSON: where first, then what should stand there, in quotes; the machine's words and the hub's alike.
    ["pill-plugin.json is not JSON: expected `,` or `}` at line 34 column 3", 'Not valid JSON at line 34, column 3: expected "," or "}".'],
    ["the plugin's file is not JSON: expected `,` or `}` at line 34 column 3", 'Not valid JSON at line 34, column 3: expected "," or "}".'],
    ["pill-plugin.json is not JSON: trailing comma at line 2 column 1", "Not valid JSON at line 2, column 1: trailing comma."],
    ["pill-plugin.json is not JSON: EOF while parsing an object at line 9 column 0", "Not valid JSON at line 9, column 0: unexpected end of file."],
    ["pill-plugin.json is not JSON: EOF while parsing a value at line 1 column 0", "This file is empty."],
    ["the plugin's file is not JSON: EOF while parsing a value at line 1 column 0", "This file is empty."],
    // The machine's own refusals (`plugin_check`, crates/node/src/integrations.rs), as it words them.
    ["pill-plugin.json names no id", "id is missing."],
    ["`` is no integration id: lowercase letters, digits, `-`, `_` or `.`, at most 64", "id is missing."],
    ['pill-plugin.json is not an integration\'s manifest ("kind": "integration")', 'kind must be "integration".'],
    ["`Not An Id` is no integration id: lowercase letters, digits, `-`, `_` or `.`, at most 64", 'id cannot be "Not An Id". Use lowercase letters, digits, "-", "_" or ".".'],
    [`\`${"a".repeat(65)}\` is no integration id: lowercase letters, digits, \`-\`, \`_\` or \`.\`, at most 64`, "id is too long. Use at most 64 characters."],
    ["dev.pill and ids starting dev.pill. are pill's own: give your plugin an id of your own", "Ids starting \"dev.pill\" are Pill's own. Use an id of your own."],
    ["the plugin does not pass its checks: dev.pill and ids starting dev.pill. are pill's own: give your plugin an id of your own", "Ids starting \"dev.pill\" are Pill's own. Use an id of your own."],
    ["pill-plugin.json is bigger than 256 KiB", "pill-plugin.json is bigger than 256 KiB."],
    ["pill-plugin.json is not a JSON object", "pill-plugin.json is not a JSON object."],
    ["pill-plugin.json is not UTF-8 text", "pill-plugin.json is not UTF-8 text."],
    ["a plugin of your own never says it is built in", "A plugin of your own never says it is built in."],
    ["icon icon.svg is not in the plugin's folder", "icon icon.svg is not in the plugin's folder."],
    ['icon "../icon.svg" is not an SVG file in the plugin\'s folder', 'icon "../icon.svg" is not an SVG file in the plugin\'s folder.'],
    ["icon is empty or not a name: leave it out, or name an SVG in the plugin's folder", "icon is empty or not a name: leave it out, or name an SVG in the plugin's folder."],
    // The hub's (`custom_entry_as`, crates/hub/src/custom_plugins.rs).
    ["the plugin's file is bigger than 256 KiB", "The plugin's file is bigger than 256 KiB."],
    ["com.example.w is a built-in integration's id: give your plugin an id of its own", "com.example.w is a built-in integration's id. Use an id of your own."],
    ["gh is a program GitHub looks for in Pill's installs. To run it, use GitHub or a copy the machine already has (install.strategy system_binary). To install another: give your plugin's program a name of its own (binary_name)", "gh is a program GitHub looks for in Pill's installs. To run it, use GitHub or a copy the machine already has (install.strategy system_binary). To install another: give your plugin's program a name of its own (binary_name)."],
    // The longest the hub says it, of a plugin whose name it cut (`bin_refused`, crates/hub/src/integrations/owner_setup.rs): whole, its fix last.
    ...[`${"g".repeat(64)} is a program WétterdeskWétterdeskW... looks for in Pill's installs. To run it, use WétterdeskWétterdeskW... or a copy the machine already has (install.strategy system_binary). To install another: give your plugin's program a name of its own (binary_name)`].map((why) => [why, `${why}.`]),
    ["com.example.w says it is built in, and only a package Pill ships may", "com.example.w says it is built in, and only a package Pill ships may."],
    ["install.allow_scripts is only for audited packages Pill ships: a plugin of your own installs with scripts off", "install.allow_scripts is only for audited packages Pill ships: a plugin of your own installs with scripts off."],
    ["runtime.tier_subcommands lists no level: say which levels it offers (runtime.capability_tiers)", "runtime.tier_subcommands lists no level: say which levels it offers (runtime.capability_tiers)."],
    ["the plugin's icon: the icon is not an SVG", "The plugin's icon: the icon is not an SVG."],
  ]) assert.equal(fileFault(why), said, why);
  // A type no field is named for (a hub from before) is not said at all.
  assert.equal(fileFault(reads("invalid type: integer `5`, expected struct IntegrationRuntime")), "");
  // Anything else is not the file's, and stays with `plainWords`; an id is never said.
  for (const why of ["", "No such file or directory", "unknown variant `integration.plugin_check`, expected one of `x`", "com.example.w is already added", "that path leads to a file not named pill-plugin.json", "the machine read a file not named pill-plugin.json", "give the file's full path", "the file cannot be read: Permission denied (os error 13)"]) assert.deepEqual([isFileFault(why), fileFault(why)], [false, ""], why);
  assert.equal(fileFault(reads("id: thr_01MB1BMAKRPXGG7H6NH46Q0P8G is not one")), "");
});

test("Check file waits for its machines to be heard from, and never says there is none before", async () => {
  const { hostSoon, machinesHeard } = await load("settings/integrations/pluginMachine", { "./api": "const hostBlocked = () => 'unknown', hostConnected = () => undefined, nodeCapabilities = () => undefined, sandboxesIntegrations = () => undefined;" });
  const mac = (over) => ({ id: "nod_a", connected: false, cloud: false, ...over });
  // As the screen reads them: a machine is one to read a file on only while it is connected.
  let machines = [], loaded = false;
  const host = () => machines.find((m) => m.connected && !m.cloud)?.id ?? "";
  const heard = () => machinesHeard(machines, loaded);

  // Not listed yet, then listed and not heard from (`heard: false`): neither is "no machine".
  assert.equal(heard(), false);
  [machines, loaded] = [[mac({ heard: false })], true];
  assert.equal(heard(), false);
  // Heard from while the press waits: that one, and only then.
  setTimeout(() => (machines = [mac({ connected: true })]), 60);
  const from = performance.now();
  assert.equal(await hostSoon(host, heard, 5_000), "nod_a");
  const waited = performance.now() - from;
  assert.ok(waited >= 40 && waited < 4_000, `${waited}`);

  // Known already: at once. Heard from and away: at once too, and none.
  assert.equal(await hostSoon(host, heard, 0), "nod_a");
  machines = [mac({})];
  assert.equal(heard(), true);
  const then = performance.now();
  assert.equal(await hostSoon(host, heard, 5_000), "");
  assert.ok(performance.now() - then < 1_000);
  // Never heard from: the wait ends, and it is still not known that there is none.
  machines = [mac({ heard: false })];
  assert.deepEqual([await hostSoon(host, heard, 60), heard()], ["", false]);
  // The form says which: no machine only once they were heard from.
  assert.match(add, /const node = await hostSoon\(host, heard\);\s*if \(my !== checkGen\) return;\s*if \(!node\) \{\s*setChecking\(false\);\s*setError\(heard\(\) \? /);
});

/**
 * "From a file" with no page: its own code, its checks answered by hand. `checks` holds each asked for, in turn;
 * `now()` is what the form shows at that moment.
 */
function fileForm({ machines = [{ id: "nod_a", name: "Mac mini" }], hostSoon = async (host) => host() } = {}) {
  const signal = (value) => [() => value, (next) => void (value = next)];
  const listed = Object.assign(() => machines.map((m) => ({ connected: true, cloud: false, ...m })), { loaded: () => true });
  const checks = [];
  const pluginCheck = (file, node) => new Promise((answer) => void checks.push({ file, node, answer }));
  const modules = {
    "solid-js": { Show: "Show", createSignal: signal, createMemo: (f) => f },
    "../../kit": { Btn: "Btn", Facts: "Facts", Field: "Field", Seg: "Seg" },
    "../DetailParts": { LActs: "LActs", LPage: "LPage", LRows: "LRows", LSection: "LSection" },
    "../Form": { LChoice: "LChoice", Why: "Why" },
    "./api": { PLUGINS_NOT_HERE: "plugins-not-here", hereMachine: () => "", pluginCheck, readRuns: () => undefined, useMachines: () => listed },
    "./catalog": { categoryOf: () => undefined, machineIn: (all, id) => all.find((m) => m.id === id)?.name ?? "", machineName: () => "" },
    "./pluginFault": { fileFault: () => "", isFileFault: () => false },
    "./pluginMachine": { hostSoon, machinesHeard: () => true, pluginShut: () => undefined },
    "../../shell/refusals": { plainWords: (r, f) => r || f },
  };
  // Drawn when asked, not once: with no page, nothing else draws it again.
  const from = 'return (\n    <>\n      <form\n        class="us-form"\n        onSubmit={(e) => {\n          e.preventDefault();\n          void check();';
  assert.equal(add.split(from).length, 2, "the form's own drawing");
  const js = ts.transpileModule(`${add.replace(from, from.replace("return (", "return () => ("))}\nexport { FromFile };`, {
    fileName: "AddPlugin.tsx",
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS, jsx: ts.JsxEmit.React, jsxFactory: "h", jsxFragmentFactory: "F" },
  }).outputText;
  const h = (tag, props, ...kids) => {
    if (tag === "Show") return props.when ? kids.map((k) => (typeof k === "function" ? k(() => props.when) : k)) : [];
    return { tag, props: props ?? {}, kids };
  };
  const exports = {};
  new Function("exports", "require", "h", "F", js)(exports, (name) => modules[name] ?? stub, h, "F");
  const draw = exports.FromFile({ go: () => {}, notHere: () => assert.fail("the hub can add plugins") });
  const all = (node, is) => (Array.isArray(node) ? node.flatMap((n) => all(n, is)) : node?.kids ? [...(is(node) ? [node] : []), ...all(node.kids, is)] : []);
  const one = (tag) => all(draw(), (n) => n.tag === tag)[0];
  const field = { focused: 0, focus: () => void field.focused++ };
  one("Field").props.ref(field);
  const settled = () => new Promise((done) => setTimeout(done));
  return {
    checks,
    settled,
    type: (path) => one("Field").props.onInput(path),
    pick: (id) => one("LChoice").props.onChange(id),
    press: async () => {
      one("form").props.onSubmit({ preventDefault: () => {} });
      await settled();
    },
    answer: async (n, a) => {
      checks[n].answer(a);
      await settled();
    },
    now: () => ({ path: one("Field").props.value, error: one("Field").props.error, busy: one("Btn").props.disabled, passed: one("Facts")?.props.facts[0].v, focused: field.focused }),
  };
}

test("a check's answer is left out once the path or machine it was asked of has changed", async () => {
  const [one, two] = ["/w/one/pill-plugin.json", "/w/two/pill-plugin.json"];
  const ok = (name) => ({ ok: true, output: { name } });
  const no = { ok: false, reason: "No such file or directory" };
  const blank = { path: two, error: undefined, busy: false, passed: undefined, focused: 0 };

  // Unchanged, it is said: passed, or what is wrong, with the field focused.
  let f = fileForm();
  f.type(one);
  await f.press();
  assert.deepEqual([f.checks.map((c) => [c.file, c.node]), f.now().busy], [[[one, "nod_a"]], true]);
  await f.answer(0, ok("One"));
  assert.deepEqual(f.now(), { ...blank, path: one, passed: "One" });
  await f.press();
  await f.answer(1, no);
  assert.deepEqual(f.now(), { ...blank, path: one, error: "No file at that path on Mac mini.", focused: 1 });

  // Changed mid-check: the new path can be checked at once, and the old one's answer, either way, says nothing of it.
  for (const late of [ok("One"), no, { ok: false, reason: "plugins-not-here" }]) {
    f = fileForm();
    f.type(one);
    await f.press();
    f.type(two);
    assert.deepEqual(f.now(), blank);
    await f.answer(0, late);
    assert.deepEqual(f.now(), blank);
  }

  // Nor does it end or speak over the new path's own check, whichever answers first.
  for (const order of [[0, 1], [1, 0]]) {
    f = fileForm();
    f.type(one);
    await f.press();
    f.type(two);
    await f.press();
    assert.deepEqual(f.checks.map((c) => c.file), [one, two]);
    for (const n of order) {
      await f.answer(n, [no, ok("Two")][n]);
      if (n === 0 && order[0] === 0) assert.deepEqual(f.now(), { ...blank, busy: true });
    }
    assert.deepEqual(f.now(), { ...blank, passed: "Two" });
  }

  // Changed while its machine is waited for: the old path is never asked of it, and no machine is said to be missing.
  for (const node of ["nod_a", ""]) {
    let heard;
    f = fileForm({ hostSoon: () => new Promise((r) => (heard = r)) });
    f.type(one);
    await f.press();
    f.type(two);
    heard(node);
    await f.settled();
    assert.deepEqual([f.checks.length, f.now()], [0, blank]);
  }

  // Another machine picked is another check too.
  f = fileForm({ machines: [{ id: "nod_a", name: "Mac mini" }, { id: "nod_b", name: "Studio" }] });
  f.type(two);
  await f.press();
  f.pick("nod_b");
  await f.answer(0, ok("Two"));
  assert.deepEqual(f.now(), blank);
  await f.press();
  assert.equal(f.checks[1].node, "nod_b");
});

// ------------------------------------------------------------------ the area's addresses, names, finds and sentence (2)

test("the area's routes: the first page, a category's address, Add custom plugin, a plugin, an integration and its profile, legacy pages, the sheet once", () => {
  for (const w of [
    'if (a === "git") return <GitArea path={props.path.slice(1)} go={props.go} root={() => <IntegrationsRoot go={props.go} />} />;',
    'if (a === "all") return <ChooseCategory id={props.path[1] ?? ""} />;',
    'if (a === "plugins") return <PluginPages path={props.path.slice(1)} go={props.go} />;',
    "if (a) return <OnePage path={props.path} go={props.go} />;",
    "<SetupHost />",
    "<AddPlugin go={props.go} />",
    '<PluginDetail id={props.path[0] ?? ""} go={props.go} />',
    "<IntegrationDetail id={id()} go={props.go} />",
    "<ProfilePage id={id()} profile={profile()} go={props.go} />",
    '<ConnectionPage id={id()} go={props.go} />',
    "chooseCategory(props.id);\n    replaceIntegrations();",
  ])
    assert.ok(ints.includes(w), w);
  // Standalone Git is retired: the first page lists no Git accounts.
  assert.doesNotMatch(ints, /<GitAccounts/);
  assert.equal(ints.match(/<SetupHost \/>/g).length, 1, "the sheet mounted once");
});

test("the pages' names: the area, a category's address, Add custom plugin, a plugin, an integration and its profile, a custom connection", () => {
  const t = I.integrationsArea.title;
  assert.equal(t([]), "Integrations");
  assert.equal(t(["all", "software_cloud"]), "Integrations");
  assert.equal(t(["all", "nope"]), "Not found");
  assert.equal(t(["plugins", "add"]), "Add custom plugin");
  assert.equal(t(["plugins", "plg_1"]), "Forgejo");
  assert.equal(t(["plugins"]), "Not found");
  assert.equal(t(["github"]), "GitHub");
  assert.equal(t(["dev.pill.github"]), "GitHub", "by its manifest id too");
  assert.equal(t(["github", "work"]), "Work");
  assert.equal(t(["imessage", "mac-studio"]), "Northfield", "a profile named after its Mac, by what the Mac is called now");
  assert.equal(t(["github", "nobody"]), "Not found");
  assert.equal(t(["github", "work", "x"]), "Not found");
  assert.equal(t(["con_1"]), "Deploy tool");
  assert.equal(t(["con_2"]), "Not found");
  assert.equal(t(["git"]), "Integrations");
  // Browser Use Cloud ships again (IC-3: its documented API-key server): a page of its own.
  assert.equal(t(["browser-use-cloud"]), "Browser Use Cloud");
});

test("Back: a profile to its integration; a plugin's pages and a category's address to the first page; the Git pages as before", () => {
  const up = I.integrationsArea.up;
  assert.deepEqual(up(["github", "work"]), ["github"]);
  assert.deepEqual(up(["github"]), []);
  assert.deepEqual(up(["plugins", "add"]), []);
  assert.deepEqual(up(["plugins", "plg_1"]), []);
  assert.deepEqual(up(["all", "software_cloud"]), []);
  assert.deepEqual(up(["git", "gia_1"]), []);
  assert.deepEqual(up(["git", "add", "forge"]), []);
  assert.deepEqual(up(["git", "gia_1", "connection"]), ["git", "gia_1"]);
  // Direction C: the first page and a category's address are wide; every other page is the reading column.
  assert.equal(I.integrationsArea.wide([]), true, "the first page is wide");
  assert.equal(I.integrationsArea.wide(["all", "software_cloud"]), true);
  assert.equal(I.integrationsArea.wide(["git"]), true, "`git` alone is the first page under another address");
  for (const p of [["github"], ["github", "work"], ["plugins", "add"], ["plugins", "plg_1"], ["con_1"], ["git", "gia_1"], ["git", "add", "forge"]]) assert.equal(I.integrationsArea.wide(p), false, p.join("/"));
});

test("Settings search in the area: Integrations, Add custom plugin, every category, every built-in by its other names, every plugin, the custom connections", () => {
  const idx = I.integrationsArea.index();
  const find = (q) => idx.filter((e) => F.wordsFound(`${e.name} ${e.words}`, q)).map((e) => `${e.name} ${e.path.join("/")}`);
  assert.ok(find("Integrations").includes("Integrations "));
  assert.ok(find("custom plugin").includes("Add custom plugin plugins/add"));
  for (const c of C.CATEGORIES) assert.ok(idx.some((e) => e.name === c.name && e.path.join("/") === `all/${c.id}`), c.name);
  assert.equal(idx.filter((e) => e.path[0] && e.path[0] !== "all" && e.path[0] !== "plugins" && !e.path[0].startsWith("con_")).length, CAT.filter((e) => !C.isUnifiedChild(e.id)).length, "every built-in once, Dia found as Your Browser");
  for (const q of ["git", "ssh", "https"]) for (const n of ["GitHub github", "GitLab gitlab"]) assert.ok(find(q).includes(n), `${q}: ${n}`);
  assert.ok(find("ffmpeg").some((x) => x.startsWith("Audio & Video Converter")), "a built-in by its tool's name");
  assert.ok(find("webdav").some((x) => x.startsWith("Nextcloud Files")), "and by a protocol it speaks");
  assert.ok(!idx.some((e) => C.HIDDEN_CATALOG_IDS.has(e.path[0])), "never one held back");
  assert.ok(find("fj").includes("Forgejo plugins/plg_1"), "a plugin by its program");
  assert.ok(find("Deploy tool").includes("Deploy tool con_1"), "a custom connection from before");
  assert.ok(idx.some((e) => e.path.join("/") === "browser-use-cloud"), "Browser Use Cloud ships again (IC-3)");
  // find.ts's own words for the tab, where no area lists for it.
  const words = (r) => r.map((f) => `${f.where} ${f.tab}: ${f.words}`);
  assert.ok(words(F.findSettings("custom plugin", false)).includes("system Integrations: Add custom plugin"));
  assert.ok(words(F.findSettings("Software", false)).includes("system Integrations: Software & Cloud"));
  assert.ok(words(F.findSettings("Searchable", false)).includes("system Integrations: Searchable PDFs"));
});

test("what the list says of the area: Needs attention, n need attention, n connected, r of n connected, Nothing connected", () => {
  const ok = { health: { word: "Connected" } };
  const W = I.integrationsWaiting;
  assert.deepEqual(W([], [], []), { waits: 0, says: "Nothing connected" });
  // A plugin in test is not usable by agents yet: never counted as connected (itm_01MA7KBN3MNKNZXSTJW38FBPSA P2-3).
  assert.deepEqual(W([], [], [{ word: "Connected", fault: false }, { word: "Disconnected", fault: false, notYet: true }]), { waits: 0, says: "1 of 2 connected" });
  assert.deepEqual(W([ok], [{ id: "g1", state: "ok" }], [{ word: "Connected", fault: false }]), { waits: 0, says: "3 connected" });
  assert.deepEqual(W([ok], [], [{ word: "Needs attention", fault: true }]), { waits: 1, says: "Needs attention" });
  assert.deepEqual(W([{ health: { word: "Needs attention", bad: true } }], [], [{ word: "Needs attention", fault: true }, { word: "Needs attention", fault: true }]), { waits: 3, says: "3 need attention" });
  assert.deepEqual(W([ok], [{ state: "failing" }], []), { waits: 1, says: "Needs attention" });
  assert.deepEqual(W([{ health: { word: "Needs attention", bad: true } }, ok], [], []), { waits: 1, says: "Needs attention" });
  // Only the Git accounts no profile took over (`gitLeft`): one moved onto a profile is never counted twice.
  assert.match(ints, /says: \(\) => integrationsWaiting\(connRows\(\)\.connections\(\), gitLeft\(gitRows\(\)\.accounts\(\), integrationRows\(\)\.profiles\(\), useCatalog\(\)\(\)\), waveStates\(\)\)\.says,/);
  assert.match(ints, /waits: \(\) => integrationsWaiting\(connRows\(\)\.connections\(\), gitLeft\(gitRows\(\)\.accounts\(\), integrationRows\(\)\.profiles\(\), useCatalog\(\)\(\)\), waveStates\(\)\)\.waits,/);
  // Every export the shell and the window still use.
  for (const e of ["integrationsArea", "IntegrationsArea", "IntegrationsPart", "hostedAreas", "legacyItem", "integrationsWaiting"]) assert.ok(e in I, e);
  assert.deepEqual(I.legacyItem("con:con_1"), ["integrations", "con_1"]);
});

// The Added tab's pill against the sidebar's words (itm_01MAESWGCG1G3ZN7BWCZR627RA): the tab counts every row listed
// under it; the sidebar counts the ready ones alone, a custom connection In test (`notYet`) never among them.
const Conn = await load("settings/connections");
const IR = await loadTsx("settings/Integrations", { "../ui": { str }, "./connections": Conn, "./integrations/catalog": C, "./integrations/Area": AREA });
const AR = AREA;
const MEMBER = { number: 1, blob: "x", by: { kind: "member", member: "mem_01JQ7Z9X8Y6W5V4T3S2R1Q0P9N" }, at: 1 };
const THREAD = { number: 2, blob: "y", by: { kind: "thread", thread: "thr_01JQ7Z9X8Y6W5V4T3S2R1Q0P9N" }, at: 2 };
const custom = (id, state, over = {}) => ({ id, name: `Tool ${id}`, state: { state }, backend: { type: "mcp", server: "docs" }, reader: { versions: [MEMBER], runs_on: { on: "kind", kind: "any" } }, ...over });
const studio = [{ id: "nod_a", name: "Mac Studio", os: "macOS", connected: true, hub: true, sandboxes: false, screen: true }];
/** The built-ins' states: an Unchecked WhatsApp (a setup left before it finished), and GitHub ready when asked. */
const builtIns = (ready) => AR.builtInStates(
  CAT,
  [{ id: "k1", integration_id: "wacli", default_node_id: "nod_a" }, ...(ready ? [{ id: "k2", integration_id: "github", default_node_id: "nod_a" }] : [])],
  [{ id: "p1", integration_id: "wacli", name: "Phone", slug: "phone", auth_state: "unchecked" }, ...(ready ? [{ id: "p2", integration_id: "github", name: "Work", slug: "work", auth_state: "ok" }] : [])],
  studio,
  0,
).map((x) => x.state);
/** The Added tab's rows, as `useConnected` lists them: every built-in, then every custom connection. */
const tabRows = (built, customs) => [...built, ...customs.map((c) => ({ word: Conn.connHealth(c).word }))];

test("the Added tab's pill counts its rows; the sidebar's N connected counts the ready ones, never one In test", () => {
  // (a) The report: one Unchecked built-in and four custom connections In test. Five rows, none ready.
  const unchecked = builtIns(false);
  assert.deepEqual(unchecked.map((h) => [h.word, h.fault, C.readyHealth(h)]), [["Disconnected", false, false]]);
  const inTest = ["c1", "c2", "c3", "c4"].map((id) => custom(id, "test"));
  for (const c of inTest) assert.deepEqual([Conn.connHealth(c).word, Conn.connHealth(c).line, Conn.connHealth(c).notYet], ["Disconnected", "In test", true]);
  assert.equal(tabRows(unchecked, inTest).length, 5, "the tab's pill: every row listed");
  assert.deepEqual(IR.integrationsWaiting(inTest, [], unchecked), { waits: 0, says: "0 of 5 connected" });
  // A state this client does not know is In test too: never counted.
  assert.deepEqual(IR.integrationsWaiting([custom("c5", "later")], [], []), { waits: 0, says: "0 of 1 connected" });
  // Nothing listed at all: Nothing connected.
  assert.deepEqual(IR.integrationsWaiting([], [], []), { waits: 0, says: "Nothing connected" });
  // (b) Mixed: one ready built-in, one Unchecked, one Connected custom connection, two In test. Five rows, two ready.
  const mixed = builtIns(true);
  assert.deepEqual(mixed.map((h) => h.word), ["Disconnected", "Connected"]);
  const customs = [custom("c1", "ok"), custom("c2", "test"), custom("c3", "test")];
  assert.equal(tabRows(mixed, customs).length, 5);
  assert.deepEqual(IR.integrationsWaiting(customs, [], mixed), { waits: 0, says: "2 of 5 connected" });
  // A ready Git account counts, in both.
  assert.deepEqual(IR.integrationsWaiting(customs, [{ id: "g1", state: "ok" }], mixed), { waits: 0, says: "3 of 6 connected" });
  // Every row listed ready: N connected.
  assert.deepEqual(IR.integrationsWaiting([custom("c1", "ok")], [{ id: "g1", state: "ok" }], builtIns(true).filter(C.readyHealth)), { waits: 0, says: "3 connected" });
  // (i) A Git account not checked yet is listed but not ready.
  assert.equal(AREA.gitState({ id: "g2", state: "unknown" }).notYet, true);
  assert.deepEqual(IR.integrationsWaiting([], [{ id: "g2", state: "unknown" }], []), { waits: 0, says: "0 of 1 connected" });
  // (ii) A Git account a profile took over is left out (`gitLeft`): its profile's built-in row stands for it, counted once.
  const taken = AREA.gitLeft([{ id: "g1", state: "ok" }, { id: "g3", state: "ok" }], [{ id: "p9", integration_id: "github", name: "Work", git_config: { legacy_git_account: "g1" } }]);
  assert.deepEqual(taken.map((g) => g.id), ["g3"]);
  assert.deepEqual(IR.integrationsWaiting([], taken, [{ word: "Connected", fault: false }]), { waits: 0, says: "2 connected" });
  // (c) A thread's CLI probe In test waits for the member's approval: still what waits, never connected.
  const waiting = custom("c6", "test", { backend: { type: "cli", program: "deployctl", health_cmd: ["deployctl", "status"] }, reader: { versions: [MEMBER, THREAD], runs_on: { on: "kind", kind: "any" } } });
  assert.equal(Conn.waitingApproval(waiting), true);
  assert.equal(Conn.connHealth(waiting).notYet, true);
  assert.deepEqual(IR.integrationsWaiting([waiting], [], []), { waits: 1, says: "Needs attention" });
  assert.deepEqual(IR.integrationsWaiting([waiting, custom("c1", "ok")], [], unchecked).waits, 1);
  // (d) The Connected table's legacy row carries the flag onto its state.
  assert.ok(area.includes("state: { word: l.word, fault: !!l.bad, why: l.line, ...(l.notYet ? { notYet: true } : {}) }, path: [str(c.id)]"));
  assert.match(ints, /const ready = healths\.filter\(readyHealth\)\.length \+ accounts\.filter\(\(g\) => readyHealth\(gitState\(g\)\)\)\.length \+ states\.filter\(readyHealth\)\.length;/);
  assert.match(ints, /const all = connections\.length \+ accounts\.length \+ states\.length;/);
});

test("a legacy Git account moved onto a forge the catalog lacks stays listed and counted; one moved onto a catalog forge is its profile's (Review 2 P2-1)", () => {
  const failing = [{ id: "g1", forge: "other", state: "failing" }];
  // (1) An Other forge's `git` profile: no catalog entry, so `builtInStates` draws no row for it. Its account stays, with
  // its fault, rather than vanish from both the table and the Settings list.
  const other = [{ id: "p1", integration_id: "git", name: "Lab", slug: "lab", auth_state: "ok", git_config: { legacy_git_account: "g1" } }];
  assert.equal(C.entryOf(CAT, "git"), undefined);
  assert.deepEqual(AREA.builtInStates(CAT, [{ id: "k1", integration_id: "git", default_node_id: "nod_a" }], other, studio, 0), []);
  assert.deepEqual(AREA.gitLeft(failing, other), [], "without the catalog, it would be hidden");
  const kept = AREA.gitLeft(failing, other, CAT);
  assert.deepEqual(kept.map((g) => g.id), ["g1"]);
  assert.deepEqual(IR.integrationsWaiting([], kept, []), { waits: 1, says: "Needs attention" });
  // (2) A GitHub profile took it over: GitHub's built-in row stands for it (Needs attention), counted once, never twice.
  const github = [{ id: "p2", integration_id: "github", name: "Work", slug: "work", auth_state: "expired", git_config: { legacy_git_account: "g1" } }];
  const states = AREA.builtInStates(CAT, [{ id: "k2", integration_id: "github", default_node_id: "nod_a" }], github, studio, 0).map((x) => x.state);
  assert.deepEqual(states.map((h) => [h.word, h.fault]), [["Needs attention", true]]);
  const left = AREA.gitLeft(failing, github, CAT);
  assert.deepEqual(left, []);
  assert.deepEqual(IR.integrationsWaiting([], left, states), { waits: 1, says: "Needs attention" });
});

// ------------------------------------------------------------------ a connection whose integration left the catalog

test("a connection whose integration left the catalog is listed by its name with its Disconnect; one that still ships, a plugin or another forge never is", () => {
  const shipped = C.shippedIds(BUNDLED_MANIFESTS, [{ id: "dev.pill.newer", name: "Newer" }], [{ id: "com.example.ledger", name: "Ledger" }]);
  const conns = [
    { id: "k1", integration_id: "github", tier: "open_source_cli" },
    { id: "k2", integration_id: "docusign", tier: "official_remote_mcp" },
    // By its manifest's id, and one with no tier kept.
    { id: "k3", integration_id: "dev.pill.actual-budget", default_node_id: "nod_a" },
    { id: "k4", integration_id: "dev.pill.github" },
    // The hub ships it and this app does not yet; held back from every list; a plugin's; another forge's.
    { id: "k5", integration_id: "newer" },
    { id: "k6", integration_id: "quickbooks", tier: "open_source_cli" },
    { id: "k7", integration_id: "com.example.weather", tier: "custom" },
    { id: "k8", integration_id: "git", tier: "custom" },
    // A live plugin connected by hand, with no tier: the hub keeps it as `open_source_cli`.
    { id: "k9", integration_id: "com.example.ledger", tier: "open_source_cli" },
  ];
  assert.equal(C.hidden("quickbooks"), true);
  assert.deepEqual(C.removedOf(conns, shipped).map((k) => k.id), ["k2", "k3"]);
  // Before the hub has said what it ships, nothing is called gone.
  assert.deepEqual(C.removedOf(conns, undefined), []);
  // No row for it as a built-in: it is never listed twice.
  assert.deepEqual(AREA.builtInStates(CAT, conns.slice(1, 3), [], studio, 0), []);

  const profiles = [
    { id: "p1", integration_id: "docusign", name: "Legal", slug: "legal", auth_state: "expired" },
    { id: "p2", integration_id: "github", name: "Work", slug: "work", auth_state: "ok" },
  ];
  const state = { word: "Retired", fault: false, why: "", notYet: true };
  assert.deepEqual(AREA.removedRow(conns[1], profiles, studio), { key: "gone:k2", name: "Docusign", icon: { kind: "retired" }, profiles: "Legal", on: "", triggers: "", state, path: [], removed: conns[1] });
  const q = AREA.removedRow(conns[2], profiles, studio);
  assert.deepEqual([q.name, q.profiles, q.on], ["Actual Budget", "", ""], "the connection's default machine is never said to hold a sign-in");
  // Listed, never counted as connected, and nothing that waits.
  assert.deepEqual(IR.integrationsWaiting([], [], [...builtIns(true).filter(C.readyHealth), state]), { waits: 0, says: "1 of 2 connected" });
  assert.match(area, /\.\.\.removedOf\(r\.connections\(\), useShipped\(\)\(\)\)\.map\(\(\) => REMOVED\)\];/);
  assert.match(source("settings/integrations/api.ts"), /shippedIds\(BUNDLED_MANIFESTS, a\.manifests, a\.plugins\)/, "the hub's plugins are among what still runs");
});

test("a retired integration's name is its id's words, but for one kept as it wrote itself", () => {
  assert.deepEqual(["papis", "dev.pill.papis", "docusign", "actual-budget", "dev.pill.actual-budget", "microsoft-365", "acme_crm"].map(C.retiredName), ["papis", "papis", "Docusign", "Actual Budget", "Actual Budget", "Microsoft 365", "Acme Crm"]);
});

/** Area with the parts of Detail it reads given for real. */
const areaWithDetail = async () => {
  const Access = await loadTsx("settings/integrations/AccessSheet", { "./catalog": C, "../../ui": { str } });
  const Detail = await loadTsx("settings/integrations/Detail", { "./catalog": C, "../../ui": { str }, "./AccessSheet": Access });
  return loadTsx("settings/integrations/Area", { "./catalog": C, "../../ui": { str }, "./AccessSheet": Access, "./Detail": Detail });
};
/** The places a routine is live in: home, and one project that is not archived. */
const LIVE_IN = [{ place: { kind: "home" }, key: "home", name: "Personal & Home" }, { place: { kind: "project", project: "prj_a" }, key: "prj_a", name: "Atlas" }];

test("where a retired connection's sign-ins are: a machine is said only where a profile names it, and a sign-in that may stay behind is only ever a maybe", async () => {
  const Area = await areaWithDetail();
  const on = (id, name, over = {}) => ({ id, name, os: "Linux", connected: true, hub: false, sandboxes: false, screen: true, ...over });
  const machines = [on("nod_a", "Studio server"), on("nod_b", "Home server", { connected: false }), on("nod_c", "Attic", { connected: false, heard: false })];
  const profile = (name, node_id) => ({ id: `p_${name}`, integration_id: "docusign", name, slug: name.toLowerCase(), ...(node_id ? { node_id } : {}) });
  /** The row's machine, the confirm's lead and what the toast adds. */
  const says = (default_node_id, profiles, loaded = true) => {
    const k = { id: "k1", integration_id: "docusign", ...(default_node_id ? { default_node_id } : {}) };
    return [AREA.removedRow(k, profiles, machines).on, Area.leavingLead(k, profiles, machines), C.removedLeft(C.removedHosts(k, profiles).maybe, machines, loaded)];
  };
  // Hosted, as setup writes it: a default machine, no tier, no machine on the profile. Pill kept that sign-in, or the
  // machine did; nothing says which, so no machine is named until one that may keep it cannot be reached.
  const legal = [profile("Legal")];
  assert.deepEqual(says("nod_a", legal), ["", "The Legal sign-in is removed.", ""]);
  assert.deepEqual(says("nod_b", legal), ["", "The Legal sign-in is removed.", " A sign-in may still be on Home server, which is not connected."]);
  assert.deepEqual(says("nod_x", legal), ["", "The Legal sign-in is removed.", " A sign-in may still be on a machine that is gone."]);
  assert.deepEqual(says("nod_x", legal, false), ["", "The Legal sign-in is removed.", ""], "before the machines come, none is gone");
  assert.deepEqual(says("", legal), ["", "The Legal sign-in is removed.", ""]);
  // The profile's own machine: connected, away, gone, and not known yet (its health, then the list).
  assert.deepEqual(says("nod_b", [profile("Finance", "nod_a")]), ["Studio server", "The Finance sign-in is removed from Studio server.", ""], "its own, never the default");
  assert.deepEqual(says("nod_a", [profile("Finance", "nod_b")]), ["Home server", "The Finance sign-in is removed from Home server.", " A sign-in may still be on Home server, which is not connected."]);
  assert.deepEqual(says("", [profile("Finance", "nod_c")]), ["Attic", "The Finance sign-in is removed from Attic.", ""]);
  assert.deepEqual(says("", [profile("Finance", "nod_x")]), [C.GONE(), "The Finance sign-in is removed.", " A sign-in may still be on a machine that is gone."]);
  assert.equal(says("", [profile("Finance", "nod_x")], false)[2], "");
  // Several: each by name, no machine; every one that may keep a sign-in is told once.
  const two = [profile("Legal"), profile("Finance", "nod_b")];
  assert.deepEqual(says("nod_b", two), ["Home server", "The Legal and Finance sign-ins are removed.", " A sign-in may still be on Home server, which is not connected."]);
  assert.equal(says("nod_x", two)[2], " A sign-in may still be on Home server and a machine that is gone, which are not connected.");
  // No profile: nothing was signed in.
  assert.deepEqual(says("nod_b", []), ["", "", ""]);
});

test("what stops with a retired integration is found by its ids, never its name: a routine it wakes, or whose check calls it, is in the confirm", async () => {
  const Area = await areaWithDetail();
  const routine = (name, integration_id, trigger_id) => ({ id: name, name, state: "on", when: { kind: "integration_trigger", integration_id, profile_id: "work", trigger_id }, scope: { kind: "workspace" } });
  const routines = [
    routine("File signed contracts", "docusign", "envelope.completed"),
    routine("Balance the budget", "dev.pill.actual-budget", "sync.finished"),
    routine("Review PRs", "github", "prs.opened"),
    routine("Look into failed deploys", "netlify", "deploys.failed"),
    { id: "poll", name: "Check for unsigned contracts", state: "on", when: { kind: "every", interval: 3_600_000 }, gate: { script: { kind: "inline", interpreter: "bash", content: "cat" }, integration_poll: { integration_id: "docusign", profile_id: "legal", args: ["envelopes"] } }, scope: { kind: "workspace" } },
    // The form no hub takes (`integration.<id>.<trigger>` is no event the record keeps): nothing it could set off.
    { id: "old", name: "Never made", state: "on", when: { kind: "on", event: "integration.docusign.envelope.completed" }, scope: { kind: "workspace" } },
    // Off: it stops nothing.
    { ...routine("Off already", "docusign", "envelope.completed"), state: "off" },
  ];
  const stops = (integration_id) => Area.removedStops({ id: "k", integration_id }, [], LIVE_IN, [], routines).find((g) => g.name === "Routines").items;
  assert.deepEqual(stops("docusign"), ["File signed contracts", "Check for unsigned contracts"]);
  assert.deepEqual(stops("dev.pill.docusign"), ["File signed contracts", "Check for unsigned contracts"]);
  assert.deepEqual(stops("dev.pill.actual-budget"), ["Balance the budget"]);
  assert.deepEqual(stops("actual-budget"), ["Balance the budget"], "either id names it");
  // One held back is asked about by the same confirm.
  assert.deepEqual([stops("netlify"), stops("dev.pill.netlify")], [["Look into failed deploys"], ["Look into failed deploys"]]);
  // What becomes of each kind is said, so a routine is never read as deleted.
  const all = [{ place: LIVE_IN[1].place, integration_id: "docusign", all_profiles: true }];
  assert.deepEqual(Area.removedStops({ id: "k", integration_id: "docusign" }, [], LIVE_IN, all, routines), [
    { name: "Places", items: ["Atlas"], note: "Access removed" },
    { name: "Routines", items: ["File signed contracts", "Check for unsigned contracts"], note: "Won't run" },
  ]);
  assert.match(area, /groups: removedStops\(k, ps, places\(\), rows\.policies\(\), props\.routines\)/);
});

test("a confirm opened before the profiles have come is read again once they have, and never once the record lets go of them", async () => {
  const Area = await areaWithDetail();
  const k = { id: "k", integration_id: "quickbooks", default_node_id: "nod_a" };
  let profiles = [];
  let reads = 0;
  const read = (of) => (reads++, { name: "QuickBooks", lead: Area.leavingLead(of, profiles, studio), hosts: C.removedHosts(of, profiles).maybe, groups: [] });
  const first = Area.leavingNow(undefined, k, 0, read);
  assert.doesNotMatch(first.lead, /Work/);
  assert.equal(Area.leavingNow(first, k, 0, read), first, "nothing more has come");
  profiles = [{ id: "p1", integration_id: "quickbooks", name: "Work", slug: "work" }];
  const then = Area.leavingNow(first, k, 2, read);
  assert.deepEqual([then.lead, then.k, reads], ["The Work sign-in is removed from Mac Studio.", k, 2]);
  // Disconnected, or a list let go of and come again (the line dropped): what it said stands while it closes.
  profiles = [];
  assert.deepEqual([Area.leavingNow(then, k, 1, read), Area.leavingNow(then, k, 2, read), Area.leavingNow(then, null, 2, read), reads], [then, then, then, 2]);
  assert.notEqual(Area.leavingNow(then, { ...k }, 2, read), then, "opened again, it is read again");
  assert.match(area, /const come = \(\) => Number\(rows\.profilesLoaded\(\)\) \+ Number\(rows\.policiesLoaded\(\)\);/);
});

test("a connection made before its built-in was held back is listed Unlisted, by its own name and icon, with its Disconnect; none is without one", () => {
  const conns = [
    { id: "k1", integration_id: "github", default_node_id: "nod_a" },
    { id: "k2", integration_id: "quickbooks", default_node_id: "nod_a" },
    { id: "k3", integration_id: "dev.pill.microsoft-sentinel" },
    // Retired, a plugin's, and a custom one that only shares a held-back id.
    { id: "k4", integration_id: "docusign" },
    { id: "k5", integration_id: "com.example.weather", tier: "custom" },
    { id: "k6", integration_id: "microsoft-sentinel", tier: "custom" },
  ];
  assert.deepEqual(C.unlistedOf([]), [], "nothing connected, nothing listed");
  assert.deepEqual(C.unlistedOf(conns).map(({ k, e }) => [k.id, e.id]), [["k2", "quickbooks"], ["k3", "microsoft-sentinel"]]);
  // Never two rows for one connection: not a built-in's, and not a retired one's.
  assert.deepEqual(AREA.builtInStates(CAT, conns, [], studio, 0).map((x) => x.k.id), ["k1"]);
  assert.deepEqual(C.removedOf(conns, C.shippedIds(BUNDLED_MANIFESTS)).map((k) => k.id), ["k4"]);

  const profiles = [{ id: "p1", integration_id: "quickbooks", name: "Work", slug: "work", auth_state: "expired" }, { id: "p2", integration_id: "github", name: "Home", slug: "home", auth_state: "ok" }];
  const routine = (id, trigger_id, state = "on") => ({ id, name: id, state, when: { kind: "integration_trigger", integration_id: "quickbooks", profile_id: "work", trigger_id }, scope: { kind: "workspace" } });
  const [bare, sentinel] = C.unlistedOf(conns);
  // None held back has a trigger today, so this one is lent one: its row says what a routine uses, as any other's does.
  const quickbooks = { ...bare, e: { ...bare.e, triggers: [{ id: "deploys.failed", name: "Deploy failed" }] } };
  const state = { word: "Unlisted", fault: false, why: "", notYet: true };
  // It still runs, so where it does is said; no page, whatever its sign-in's state no fault.
  assert.deepEqual(AREA.unlistedRow(quickbooks, profiles, studio, [routine("r1", "deploys.failed"), routine("r2", "deploys.failed")], LIVE_IN), { key: "gone:k2", name: "QuickBooks", icon: { id: "quickbooks" }, profiles: "Work", on: "Mac Studio", triggers: "Deploy failed", state, path: [], removed: conns[1] });
  assert.deepEqual([C.settingsPathOf(quickbooks.e), AREA.unlistedRow(sentinel, profiles, studio, [], LIVE_IN).name], [[], "Microsoft Sentinel"]);
  // Listed, never counted as connected, and nothing that waits.
  assert.deepEqual(IR.integrationsWaiting([], [], [...builtIns(true).filter(C.readyHealth), state]), { waits: 0, says: "1 of 2 connected" });
  assert.match(area, /\.\.\.unlistedOf\(r\.connections\(\), saidBy\(catalog\)\)\.map\(\(\) => UNLISTED\)/);
  assert.match(area, /const unlisted = unlistedOf\(r\.connections\(\), saidBy\(catalog\)\)\.map\(/);
  assert.match(area, /const saidBy = \(catalog: CatalogList\): Entry\[\] \| undefined => \(catalog\.loaded\(\) \? catalog\(\) : undefined\);/, "one offered on Redpill alone is called Unlisted on the hub's own answer only");
  // Its icon is drawn from its id wherever its row is: the table, a search's result, the phone.
  assert.equal((area.match(/<IntegrationIcon id=\{(?:r\(\)|props\.row)\.icon\.id\}/g) ?? []).length, 4);
  // Its confirm asks by the same name, and says neither that it is retired nor that it left the catalog.
  assert.deepEqual(["quickbooks", "dev.pill.microsoft-sentinel", "docusign", "papis"].map(C.pagelessName), ["QuickBooks", "Microsoft Sentinel", "Docusign", "papis"]);
  assert.match(area, /name: pagelessName\(k\.integration_id\), lead: leavingLead\(k, ps, machines\(\)\)/);
  assert.equal(AREA.unlistedRow(quickbooks, profiles, studio, [routine("r1", "deploys.failed", "off")], LIVE_IN).triggers, "", "an Off routine uses no trigger");
});

test("an Unlisted connection's confirm names the machine its row does; a retired one's still never says its default", async () => {
  const Area = await areaWithDetail();
  const machines = [...studio, { ...studio[0], id: "nod_b", name: "Home server" }];
  const sign = (integration_id, name, node_id) => ({ id: `p_${name}`, integration_id, name, slug: name.toLowerCase(), ...(node_id ? { node_id } : {}) });
  const lead = (integration_id, default_node_id, ...ps) => Area.leavingLead({ id: "k", integration_id, ...(default_node_id ? { default_node_id } : {}) }, ps, machines);
  // Its profile names no machine: the connection's default is where its sign-in is, as its row says.
  assert.equal(lead("quickbooks", "nod_a", sign("quickbooks", "Work")), "The Work sign-in is removed from Mac Studio.");
  assert.equal(lead("dev.pill.quickbooks", "nod_a", sign("dev.pill.quickbooks", "Work")), "The Work sign-in is removed from Mac Studio.");
  assert.equal(lead("railway", "nod_a", sign("railway", "Work")), "The Work sign-in is removed from Mac Studio.", "one held back on this hub alone too");
  // Several on one machine; one that is gone, or none, is not named.
  assert.equal(lead("quickbooks", "nod_a", sign("quickbooks", "Work"), sign("quickbooks", "Home")), "The Work and Home sign-ins are removed from Mac Studio.");
  assert.equal(lead("quickbooks", "nod_x", sign("quickbooks", "Work")), "The Work sign-in is removed.");
  assert.equal(lead("quickbooks", "", sign("quickbooks", "Work")), "The Work sign-in is removed.");
  assert.equal(lead("quickbooks", "nod_a"), "", "nothing was signed in");
  // A profile with a machine of its own is wiped there, whatever the connection's default is; on two, neither is named.
  assert.equal(lead("quickbooks", "nod_a", sign("quickbooks", "Work", "nod_b")), "The Work sign-in is removed from Home server.");
  assert.equal(lead("quickbooks", "nod_a", sign("quickbooks", "Work", "nod_b"), sign("quickbooks", "Home")), "The Work and Home sign-ins are removed.");
  // It goes as from an integration's own page, so what its machine would not forget is said; a retired one, which no
  // machine can be asked of by name, by the disconnect alone.
  assert.match(area, /const done = held \? await disconnectAll\(k\.integration_id, id, ps, \{ pair: held\.auth === "extension_pair", node: k\.default_node_id \}\) : await disconnect\(id\);/);
  assert.match(area, /return void toast\(doneToast\(`\$\{a\.name\} disconnected`, leftAfter\(held, k, ps, done, at\)\)\);/);
  // Retired: only what its lone profile names.
  assert.equal(lead("docusign", "nod_a", sign("docusign", "Legal")), "The Legal sign-in is removed.");
  assert.equal(lead("docusign", "nod_a", sign("docusign", "Legal", "nod_b")), "The Legal sign-in is removed from Home server.");
  assert.equal(lead("docusign", "nod_a", sign("docusign", "Legal", "nod_b"), sign("docusign", "Tax", "nod_b")), "The Legal and Tax sign-ins are removed.");
  // A vendor's own server (Drata): Pill keeps its sign-ins, so the default machine setup keeps is named neither in the
  // confirm nor in the row, which says the server each profile reaches.
  assert.deepEqual(["drata", "quickbooks", "microsoft-sentinel"].map((id) => C.namedEntry(CAT, id).tier === "remote"), [true, false, false]);
  assert.equal(lead("drata", "nod_a", sign("drata", "Work")), "The Work sign-in is removed.");
  assert.equal(lead("dev.pill.drata", "nod_a", sign("dev.pill.drata", "Work"), sign("dev.pill.drata", "Home")), "The Work and Home sign-ins are removed.");
  const k = { id: "k", integration_id: "drata", default_node_id: "nod_a" };
  const on = (...ps) => AREA.unlistedRow(C.unlistedOf([k])[0], ps, machines, [], LIVE_IN).on;
  const eu = { ...sign("drata", "Work"), fields: { region: "eu" } };
  assert.deepEqual([on(), on(eu), on(eu, { ...sign("drata", "Home"), fields: { region: "us" } })], ["mcp.drata.com", "mcp-euc1.drata.com", "2 servers"]);
});

test("a routine counts only while its trigger is watched: on, and in a place that is not archived", () => {
  const github = C.entryOf(CAT, "github");
  const r = (state, scope) => ({ state, scope, when: { kind: "integration_trigger", integration_id: "github", profile_id: "work", trigger_id: "prs.opened" } });
  const project = (id) => ({ kind: "project", project: id });
  const used = (...rs) => AREA.triggersUsed(rs, github, LIVE_IN);
  assert.deepEqual([used(r("on", { kind: "workspace" })), used(r("on", project("prj_a")))], [["prs.opened"], ["prs.opened"]]);
  for (const state of ["off", "test", "proposed", undefined]) assert.deepEqual(used(r(state, project("prj_a"))), [], String(state));
  // `usePlaces` lists no archived project, nor one that is gone.
  assert.deepEqual(used(r("on", project("prj_archived"))), []);
  assert.match(source("settings/integrations/AccessSheet.tsx"), /\.filter\(\(p\) => !p\.archived && str\(p\.state\) !== "archived" && str\(p\.id\)\)/);
  assert.match(area, /triggersUsed\(routines\(\), x\.e, places\(\)\)/);
  assert.match(area, /unlistedRow\(x, r\.profiles\(\), m, routines\(\), places\(\), here\)/);
});

test("a paused or stopped project's routine still counts: it goes on when the project does, and a pause may keep it running", async () => {
  const projects = ["active", "paused", "stopped", "archived"].map((state) => ({ id: `prj_${state}`, name: state, state }));
  const Access = await loadTsx("settings/integrations/AccessSheet", { "./catalog": C, "../../ui": { str }, "../../model": { useModel: () => ({ projects: () => projects }) }, "solid-js": { createMemo: (f) => f } });
  const places = Access.usePlaces()();
  assert.deepEqual(places.map((p) => p.key), ["prj_active", "prj_paused", "prj_stopped", "home"]);
  const live = (project, state = "on") => C.liveRoutine({ state, scope: { kind: "project", project } }, places);
  assert.deepEqual(projects.map((p) => live(p.id)), [true, true, true, false]);
  assert.deepEqual([live("prj_paused", "off"), live("prj_stopped", "off")], [false, false], "one that is off is off there too");
});

test("the triggers a connection's routines use, each once, by either id", () => {
  const github = C.entryOf(CAT, "github");
  const on = (integration_id, trigger_id) => ({ state: "on", scope: { kind: "workspace" }, when: { kind: "integration_trigger", integration_id, profile_id: "work", trigger_id } });
  assert.deepEqual(AREA.triggersUsed([on("github", "prs.opened"), on("dev.pill.github", "issues.created"), on("github", "prs.opened"), on("gitlab", "prs.opened")], github, LIVE_IN), ["prs.opened", "issues.created"]);
  // Two routines on one trigger are one trigger, said by its name.
  assert.equal(C.triggersSay(github, AREA.triggersUsed([on("github", "prs.opened"), on("github", "prs.opened")], github, LIVE_IN)), "Pull request opened");
  // Nothing else is one: another kind, a row with no `when`, one half read.
  for (const r of [{}, { when: null }, { when: { kind: "every", interval: 1 } }, { when: { kind: "on", event: "integration.github.prs.opened" } }, { when: { kind: "integration_trigger", integration_id: "github" } }]) assert.equal(C.triggerIn(r, github), undefined, JSON.stringify(r));
  // A plugin goes by its whole id.
  assert.equal(C.triggerIn(on("com.example.desk", "deploys.failed"), { id: "com.example.desk", manifestId: "com.example.desk" }), "deploys.failed");
});

test("the search finds a held-back connection by its name, its other names and its id, once it is connected", () => {
  const quickbooks = C.findableRemoved("gone:k2", { integration_id: "quickbooks" });
  const found = (items, q) => C.search(items, q).map((f) => f.key);
  for (const q of ["QuickBooks", "quickbooks", "quickb"]) {
    assert.ok(found([...CAT.map(C.findableEntry), quickbooks], q).includes("gone:k2"), q);
    assert.ok(!found(CAT.map(C.findableEntry), q).some((k) => k === "quickbooks" || k.startsWith("gone:")), q);
  }
  assert.equal(C.findableRemoved("g", { integration_id: "dev.pill.google-search-console" }).name, "Google Search Console");
  assert.match(area, /\.\.\.removed\(\)\.map\(\(r\) => findableRemoved\(r\.key, r\.removed!\)\)/, "only what has a connection's row");
});

test("the search finds a retired connection by its name and by the id it is kept under", () => {
  const found = (id, query) => C.search([...CAT.map(C.findableEntry), C.findableRemoved("gone:k1", { integration_id: id })], query).map((f) => f.key);
  for (const q of ["docusign", "Docusign", "docu"]) assert.ok(found("docusign", q).includes("gone:k1"), q);
  for (const q of ["Actual Budget", "actual-budget", "budget", "dev.pill.actual-budget"]) assert.ok(found("dev.pill.actual-budget", q).includes("gone:k1"), q);
  assert.ok(!found("docusign", "github").includes("gone:k1"));
  // Its result is the row with its Disconnect: it has no page to open.
  assert.match(area, /if \(f\(\)\.key\.startsWith\("gone:"\)\) return <RemovedLine row=\{it as ConnectedRow\} leave=\{leave\} \/>;/);
});

// ------------------------------------------------------------------ a project's page and a machine's (2)

test("a project's Integrations: each connection it can use and how, the legacy rows, or one row None that leads to Integrations", () => {
  const part = project.slice(project.indexOf("export function ProjectIntegrations("), project.indexOf("// ------------------------------------------------------------ pause, stop, archive"));
  assert.ok(part.includes('<LSection name="Integrations" id="ps-int" class="pji"'));
  assert.ok(part.includes('const policy = policyFor(ints.policies(), { kind: "project", project: id() }, k.integration_id);'));
  assert.ok(part.includes("const says = accessSays(policy, profiles, on);"));
  // Your Browser's and Dia's alone: a Dia on one of two Macs is told by its machine (`accessNames`).
  assert.ok(part.includes("const on = unifiedIds(shownAs(e.id)).length > 1 ? (p: ProfileRow) => machineName(machines(), profileMachine(k, p)) : undefined;"));
  // Dia is a browser of Your Browser: one row, what each may do said together (`accessAcross`).
  assert.ok(part.includes("was.says = accessAcross(was.parts);"));
  assert.ok(part.includes('says === "No access" ? []'));
  assert.ok(part.includes('<LRow name="None" line="Give this project a profile from an integration\'s page." onOpen={() => openIntegrations()} />'));
  assert.ok(part.includes('action={{ label: "Add integration with agent"'));
  for (const w of ['openSystem("Integrations", `git:', 'openSystem("Integrations", `con:']) assert.ok(part.includes(w), w);
  assert.doesNotMatch(part, /class="sec|nvls|NavRow|plc/, "on the ledger's rows, no legacy markup");
});

test("a machine's Integrations kept here: what it keeps, a per-machine entry by the profiles on it only, each with its state word", () => {
  assert.ok(places.includes('<LSection name="Integrations kept here">'));
  // On the machine's page (the UUX ledger, 63d1ef90e): after "Screen and files", before "Turn off machine" is last.
  const kept = places.indexOf("<KeptHere node={str(n().id)} go={props.go} />");
  assert.ok(kept > places.indexOf('<LSection name="Screen and files">') && kept < places.indexOf('<LDanger label="Turn off machine"'), "kept here sits between Screen and files and Turn off machine");
  assert.match(places, /const here = own \? all\.filter\(\(p\) => profileMachine\(k, p\) === props\.node\) : all;/);
  assert.match(places, /if \(own \? !here\.length : k\.default_node_id !== props\.node\) return \[\];/);
  assert.match(places, /e\.tier === "remote"/, "a vendor's server is kept on no machine");
  assert.match(places, /line=\{withReason\(x\(\)\.line, statusShort\(x\(\)\.s\)\) \|\| undefined\} value=\{x\(\)\.s\.word \|\| undefined\} fault=\{x\(\)\.s\.fault\}/, "its state, and why in its second line");
});

// ------------------------------------------------------------------ hard rules

test("hard rules: no mid-dot, no password field, no status dot, Inbox and Machine words, no orange, no webhook offered", () => {
  for (const [file, src] of Object.entries(mine)) {
    const words = shown(src);
    assert.doesNotMatch(src, /[\u00b7\u2022]|&middot;/, `${file}: a mid-dot`);
    assert.doesNotMatch(src, /type="password"|type: "password"/, `${file}: a password field`);
    assert.doesNotMatch(words, /Needs you/, `${file}: Inbox, never "Needs you"`);
    assert.doesNotMatch(words, /\bNodes?\b/, `${file}: Machine, never Node`);
    assert.doesNotMatch(src, /orange|status-dot|u-dot/i, file);
    assert.doesNotMatch(words, /webhook (url|address)|inbound address/i, file);
    assert.doesNotMatch(src, /class="sec |\bnvls\b|\bplc\b/, `${file}: legacy markup`);
    assert.doesNotMatch(src, /\bsend\(|\bread\(/, `${file}: every call goes through api.ts`);
  }
  // The new words for a project's and a machine's sections too.
  assert.doesNotMatch(shown(places.slice(places.indexOf("function KeptHere("), places.indexOf("/** boat.dev regions"))), /[\u00b7]|\bNodes?\b/);
});
