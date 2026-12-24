// Built-in Flighty's one-click sign-in (waves/active #26461): on a Mac the machine reads the Flighty app's own sign-in,
// read-only, and keeps it sealed; the sheet never sees the token. No page here: the pure parts (localImport.ts) are
// loaded for real with the shipped roster, and what the sheet sends and says is pinned from its source text. The same
// flow against a real hub and a browser is integrations-flighty-signin-e2e.test.mjs.
//
// Pinned: the way a sheet starts on for a Mac and for Linux (and a machine not known yet); an older pasted-token
// profile may refresh from the app, another integration's ways stay fixed; each refusal the machine can give, said
// as it is; the account's name cleaned and never a token; the call's wire (no secret, a provider only where named);
// the run's order (profile, import, its take-back, test) and its rollback; the account kept on a first sign-in and
// on one signed in again; the consent's facts and buttons; the call never kept in the outbox.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";

const SRC = resolve(dirname(fileURLToPath(import.meta.url)), "../src");
const source = (rel) => readFileSync(resolve(SRC, rel), "utf8");
/** Code alone: no comment says what the screen says. */
const code = (rel) => source(rel).replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`])\/\/.*$/gm, "$1").replace(/\{\/\*[\s\S]*?\*\/\}/g, "");

const L = await load("settings/integrations/localImport");
const { BUNDLED_MANIFESTS } = await load("settings/integrations/roster.gen");
const flighty = BUNDLED_MANIFESTS.find((m) => m.id === "dev.pill.flighty");
const aws = BUNDLED_MANIFESTS.find((m) => m.id === "dev.pill.aws");
const ways = flighty.auth.providers;

test("the roster carries Flighty's two ways: the Mac app's one click, and a pasted token on a Mac or Linux", () => {
  assert.deepEqual(ways.map((w) => w.id), ["macos_app", "token"]);
  assert.equal(ways[0].local_secret_import, "flighty_macos_app");
  assert.deepEqual(ways[0].os_support, ["macos"]);
  assert.equal(ways[1].local_secret_import, undefined);
  assert.deepEqual(ways[1].os_support, ["macos", "linux"]);
  assert.equal(flighty.auth.legacy_provider, "token");
  assert.ok(L.importsLocally(ways[0]) && !L.importsLocally(ways[1]));
  assert.equal(L.appOf(ways[0], "Flighty"), "Flighty");
  assert.equal(L.appOf({ local_secret_import: "unknown_app" }, "Thing"), "Thing", "an importer the screen does not know is named by its integration");
});

test("a sheet starts on the Mac app on a Mac, on the pasted token on Linux, and as it was while the system is not known", () => {
  assert.equal(L.wayForMachine(ways, "macOS"), "macos_app");
  assert.equal(L.wayForMachine(ways, "darwin"), "macos_app", "as a node says it");
  assert.equal(L.wayForMachine(ways, "Linux"), "token");
  assert.equal(L.wayForMachine(ways, "Ubuntu 24.04", "x"), "token", "a Linux distribution is Linux (osWord, Wave 2E)");
  assert.equal(L.wayForMachine(ways, "FreeBSD 14", "x"), "x", "a system these screens do not read is not known");
  assert.equal(L.wayForMachine(ways, "linux-x86_64"), "token");
  assert.equal(L.wayForMachine(ways, "", "keep"), "keep");
  assert.equal(L.wayForMachine(ways, "Windows", "keep"), "keep", "no way fits: as it was");
  assert.equal(L.wayForMachine(aws.auth.providers, "Linux", "sso"), "sso", "ways that name no systems are the member's to pick");
  assert.ok(L.waysByMachine(ways) && !L.waysByMachine(aws.auth.providers) && !L.waysByMachine(null));
  assert.ok(L.wayFits(ways[0], "macOS") && !L.wayFits(ways[0], "Linux") && L.wayFits(ways[0], ""), "a machine not known yet is not refused");
  assert.ok(L.wayFits(ways[1], "Linux") && L.wayFits(ways[1], "macOS"));
  assert.ok(L.wayFits({}, "Windows"), "a way that names no systems fits every one");
  assert.deepEqual(L.waySystems(ways[1]), ["macOS", "Linux"]);
});

test("a profile signed in again moves between the app and a pasted token both ways; a way that keeps other secrets never joins", () => {
  assert.deepEqual(L.againWays(ways, "token").map((w) => w.id), ["macos_app", "token"]);
  // Review 1 P2-3: the app's own profile may paste a token instead (on Linux, or where the Mac refused).
  assert.deepEqual(L.againWays(ways, "macos_app").map((w) => w.id), ["macos_app", "token"], "the app's own profile may switch to Account token");
  assert.deepEqual(L.againWays(aws.auth.providers, "access_key").map((w) => w.id), ["access_key"], "AWS's ways stay fixed");
  assert.deepEqual(L.againWays(ways, "gone"), []);
  assert.deepEqual(L.againWays(null, "token"), []);
  const other = [{ id: "a", flow: "api_key_guided", secrets: [{ name: "key" }] }, { id: "b", flow: "api_key_guided", local_secret_import: "flighty_macos_app", secrets: [{ name: "token" }] }];
  assert.deepEqual(L.againWays(other, "a").map((w) => w.id), ["a"], "an importer keeping another secret is another profile's way");
  assert.deepEqual(L.againWays(other, "b").map((w) => w.id), ["b"], "and the importer's profile never joins it");
  const oauth = [{ id: "web", flow: "oauth_pkce", secrets: [{ name: "token" }] }, { id: "app", flow: "api_key_guided", local_secret_import: "flighty_macos_app", secrets: [{ name: "token" }] }];
  assert.deepEqual(L.againWays(oauth, "app").map((w) => w.id), ["app"], "only another pasted-key way, never a browser sign-in");
  assert.deepEqual(L.againWays(oauth, "web").map((w) => w.id), ["web"]);
});

test("each refusal the machine gives is said as it is, one sentence without its last stop, Pill named as Pill", () => {
  assert.equal(L.IMPORT_REFUSALS.length, 11);
  const said = Object.fromEntries(L.IMPORT_REFUSALS.map((r) => [r, L.importRefusal(r)]));
  for (const [r, { words, miss }] of Object.entries(said)) {
    // One sentence loses its last stop; two or more keep it.
    assert.ok(words, r);
    assert.equal(words.endsWith("."), /[.!?]\s/.test(words), r);
    assert.ok(miss, r);
    assert.doesNotMatch(words, /pill\.dev|~\/|\/Users\/|Library\/Containers|eyJ/, "no program's name, path or token");
  }
  assert.equal(L.importRefusal(L.IMPORT_REFUSALS[1]).miss, "access");
  assert.match(L.importRefusal(L.IMPORT_REFUSALS[1]).words, /^macOS blocked Pill from reading Flighty's app data\. Allow Full Disk Access for Pill in System Settings → Privacy & Security, then try again\.$/);
  assert.equal(L.importRefusal(L.IMPORT_REFUSALS[0]).miss, "app");
  assert.equal(L.importRefusal(L.IMPORT_REFUSALS[2]).miss, "app");
  assert.equal(L.importRefusal(L.IMPORT_REFUSALS[4]).miss, "os");
  assert.deepEqual(L.importRefusal(L.IMPORT_REFUSALS[5]), { words: "Update Pill on this machine for one-click Flighty sign-in, or switch to Account token", miss: "update" });
  assert.deepEqual(L.importRefusal(L.IMPORT_REFUSALS[6]), { words: "Pill read Flighty's sign-in but couldn't keep it on this Mac. Try again, or switch to Account token.", miss: "keep" });
  assert.equal(L.importRefusal(`  ${L.IMPORT_REFUSALS[2]}  `).miss, "app", "space around it aside");
  assert.equal(L.importRefusal(`Mac mini: ${L.IMPORT_REFUSALS[0]}`).miss, "app", "a machine's name before it");
  assert.deepEqual(L.importRefusal("database is locked"), { words: "", miss: "" }, "anything else is the sheet's to word");
  assert.deepEqual(L.importRefusal(undefined), { words: "", miss: "" });
  // Review 1 P1-1 and M3: macOS's prompt left open, an unsafe read, and a source this machine cannot read.
  assert.deepEqual(L.importRefusal(L.IMPORT_REFUSALS[8]), { words: "macOS is waiting for permission to read Flighty's app data. Answer the macOS prompt on this Mac, then try again, or switch to Account token.", miss: "access" });
  assert.equal(L.importRefusal(L.IMPORT_REFUSALS[7]).miss, "app");
  assert.equal(L.importRefusal(L.IMPORT_REFUSALS[9]).miss, "update");
  // Review 2 P2-A: a profile removed while its read was under way.
  assert.deepEqual(L.importRefusal(L.IMPORT_REFUSALS[10]), { words: "Sign-in was canceled before it finished", miss: "app" });
});

test("every sentence the machine refuses with is listed for the sheet, and each reads as plain words", async () => {
  const { plainWords } = await load("shell/refusals");
  const rust = readFileSync(resolve(SRC, "../../../crates/node/src/integrations/local_import.rs"), "utf8");
  const listed = rust.match(/pub\(super\) const REFUSALS: \[&str; \d+\] = \[([^\]]+)\]/);
  assert.ok(listed, "local_import.rs lists its refusals");
  const names = listed[1].split(",").map((n) => n.trim()).filter(Boolean);
  assert.equal(names.length, 10);
  for (const name of names) {
    const said = rust.match(new RegExp(`pub\\(super\\) const ${name}: &str = "([^"]+)";`));
    assert.ok(said, name);
    assert.ok(L.IMPORT_REFUSALS.includes(said[1]), `${name} is in IMPORT_REFUSALS: ${said[1]}`);
    // One sentence loses its last stop; two or more keep it.
    const want = /[.!?]\s/.test(said[1]) ? said[1] : said[1].replace(/\.$/, "");
    assert.equal(plainWords(said[1], "FALLBACK"), want, `${name} reads as plain words`);
  }
  for (const r of L.IMPORT_REFUSALS) {
    const { words } = L.importRefusal(r);
    assert.equal(plainWords(words, "FALLBACK"), words, `the sheet's words pass as they are: ${words}`);
  }
});

test("the account's name is one clean line of at most 80 characters, and never a token", () => {
  assert.equal(L.accountWords("  Jane   Flyer "), "Jane Flyer");
  assert.equal(L.accountWords("Jane\u0000\u0007Flyer\n"), "Jane Flyer");
  assert.equal(L.accountWords("eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJ4In0.c2ln"), "");
  assert.equal(L.accountWords("aaa.bbb.ccc"), "", "three dotted parts and no space read as a token");
  assert.equal(L.accountWords("J. R. Flyer"), "J. R. Flyer", "a name with dots and spaces is a name");
  assert.equal(L.accountWords(""), "");
  assert.equal(L.accountWords(42), "");
  const long = L.accountWords("x ".repeat(100));
  assert.ok(long.length <= 80 && long.endsWith("…"), long);
  // M5: counted in characters as the machine counts them, never cut inside one.
  const wide = L.accountWords("\u{1F6EB}".repeat(100));
  assert.equal(Array.from(wide).length, 80);
  assert.ok(!/[\uD800-\uDBFF]…$/.test(wide), "no half character before the ellipsis");
  assert.equal(L.accountWords("é".repeat(80)), "é".repeat(80), "80 characters stay whole");
});

test("the call names the profile, its machine and a way where given: never a secret", () => {
  const api = code("settings/integrations/api.ts");
  const from = api.indexOf("export const profileSecretImport");
  const call = api.slice(from, api.indexOf("export", from + 10));
  assert.match(call, /owned<\{ kind\?: "integration_secret_imported"; ok: boolean; saved_keys\?: string\[\]; account_label\?: string; error\?: string \}>\("integration\.profile_secret_import"/);
  assert.match(call, /integration_id: a\.integration,\s*profile_id: a\.profile,\s*\.\.\.\(a\.node \? \{ node_id: a\.node \} : \{\}\),\s*\.\.\.\(a\.provider \? \{ provider: a\.provider \} : \{\}\)/);
  assert.doesNotMatch(call, /secrets|value|token/, "nothing secret travels");
  assert.match(
    code("../../sync/src/disk.ts"),
    /const KEPT_OFF: readonly string\[\] = \[[^\]]*\n  "integration\.profile_secret_import",\n[^\]]*\];/,
    "never kept in the outbox",
  );
});

test("a one-click run: the profile, the app read on its machine, its take-back, then the test; a refusal takes it back", () => {
  const sheet = code("settings/integrations/SetupSheet.tsx");
  const run = sheet.slice(sheet.indexOf("const run = async (f: Flow)"), sheet.indexOf("const finish = async (m: Made)"));
  const at = (re) => {
    const m = run.match(re);
    assert.ok(m, `${re} in run`);
    return m.index;
  };
  const made = at(/const p = await profile\(/);
  const read = at(/if \(f\.imports\) \{/);
  const call = at(/await profileSecretImport\(\{ integration: e\.id, profile: id, node: host\(\), \.\.\.\(provider\(\) \? \{ provider: provider\(\) \} : \{\}\) \}\)/);
  const refused = at(/if \(!s\.ok\) return fell\(\(\) => fail\(importRefusal\(s\.reason\)\.words \|\| words\(/);
  const handed = at(/ours\.handed\(id\);\s*imported = accountWords\(s\.output\.account_label\);/);
  const tested = at(/f\.phase\?\.\("test"\);\s*const t = await profileTest\(e\.id, id, host\(\)\);/);
  assert.ok(made < read && read < call && call < refused && refused < handed && handed < tested, "in that order");
  assert.match(run, /f\.phase\?\.\("import"\);\s*const s = await profileSecretImport/);
  assert.match(run, /const fell = \(then: \(\) => void\): void => \{\s*if \(!again\) ours\.fall\(\);/, "a first sign-in's failure takes back what it made");
  assert.match(run, /const account = \(f\.account\?\.\(\) \?\? ""\) \|\| imported;/, "the app's account name is the account");
});

test("the account that answered is kept on the profile, a first sign-in's and one signed in again alike", () => {
  const sheet = code("settings/integrations/SetupSheet.tsx");
  assert.match(sheet, /if \(id && m\.account && !m\.accountKept && \(!again \|\| m\.account !== again\.account_label\)\) await profileUpdate\(\{ profile: id, account_label: m\.account \}\);/);
  assert.doesNotMatch(sheet, /if \(id && m\.account && !again\) await profileUpdate/, "no longer a first sign-in's alone");
});

test("the sheet starts on the way for the machine chosen and follows it until the member picks one", () => {
  const sheet = code("settings/integrations/SetupSheet.tsx");
  assert.match(sheet, /\(\) => \(byMachine && !chosen\(\) \? wayForMachine\(openWays\(\), machine\(\)\?\.os, ""\) : ""\)/);
  assert.match(sheet, /if \(!id \|\| id === provider\(\) \|\| stage\(\) === "working" \|\| stage\(\) === "done"\) return;\s*choose\(id\);/, "never mid-sign-in");
  assert.match(sheet, /const pickWay = \(id: string\) => \{\s*setChosen\(true\);\s*choose\(id\);/, "the member's pick holds");
  assert.match(sheet, /onPick=\{pickWay\}\s*\/>/, "a pick from the ways' choice");
  assert.match(sheet, /<WaysList ways=\{ways \?\? \[\]\} label=\{wayLabel\} onPick=\{pickWay\} \/>/, "and from their list");
  assert.match(sheet, /pick: pickWay,/, "and a kind's own (Use Account token)");
  assert.match(sheet, /const \[chosen, setChosen\] = createSignal\(!!req\.provider/, "a link that names the way is a pick");
  assert.match(sheet, /const openWays = \(\): readonly RawWay\[\] => \(!ways \? \[\] : again \? againWays\(ways, ownWay\) : ways\);/);
  assert.match(sheet, /fixed=\{again \? openWays\(\)\.length < 2 : false\}/, "a new profile picks any way, on a connection there is already too");
  assert.match(sheet, /profileNameFor\(\{ way: ways && !importsLocally\(way\) && !way\.telegram_auth \?/, "a one-click way's name is never a profile's");
});

test("the consent: facts, not a paragraph; one press to connect or refresh; a machine it cannot run on says what it needs", () => {
  const kinds = code("settings/integrations/SetupKinds.tsx");
  assert.match(kinds, /case "api_key_guided":\s*\n\s*return <ApiKeyKind x=\{x\} \/>;/);
  assert.match(kinds, /function ApiKeyKind\(p: \{ x: Setup \}\): JSX\.Element \{\s*return importsLocally\(p\.x\.way\) \? <ImportKind x=\{p\.x\} \/> : <KeyKind x=\{p\.x\} \/>;/);
  const kind = kinds.slice(kinds.indexOf("function ImportKind("), kinds.indexOf("export const vaultWord"));
  for (const k of ["Source", "Stored", "Access", "Account", "Status"]) assert.match(kind, new RegExp(`k: "${k}"`), k);
  assert.match(kind, /v: `\$\{app\} app on \$\{where\(\)\}`/);
  assert.match(kind, /v: `Sealed on \$\{where\(\)\}`/);
  assert.match(kind, /k: "Access", v: "Read-only"/);
  assert.match(kind, /label: x\.again \? `Refresh from \$\{app\} app` : `Connect from \$\{app\} app`, on: connect, disabled: !fits\(\)/);
  assert.match(kind, /<Chip class="um-int-needs">\{`Needs a \$\{needs\(\)\}`\}<\/Chip>/);
  assert.match(kind, /label: `Use \$\{o\.name \?\? "another way"\}`, on: \(\) => x\.pick\(o\.id \?\? ""\)/, "the pasted way one press away");
  assert.match(kind, /void x\.run\(\{ imports: true, phase: setPhase/);
  assert.match(kind, /<SettingUp x=\{x\}>\s*<Wait label=\{phase\(\) === "test" \? "Testing" : "Reading"\}>/, "setting up, reading, then testing, is said while it waits");
  assert.doesNotMatch(kind, /<p class="um-int-say">/, "no paragraph of consent");
  assert.doesNotMatch(kind, /Field|SealedSecret|secrets:/, "nothing is typed or handed over here");
  assert.match(L.IMPORT_SOURCES.flighty_macos_app.reads, /^Flights, gates, delays, friends$/);
});
