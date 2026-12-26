// Password manager sync in the app (VS-3, VS-3R; wiki `security/vault-password-manager-sync` 5): guards on the source that
// keep a source's credential out of every place it must never reach (storage, the outbox, a log, a signal), send each
// owner-only command as the wiki names it, hold the design system's rules the shots cannot see (pill radii, flat tone
// steps, no box border, no rest shadow, no orange, no dot, no mid-dot in a chip's words), and route a source's page.
// No browser, no hub: the contact sheet (vault-shots.mjs) draws every surface.

import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const HERE = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(HERE, "../src");
const src = (p) => readFileSync(resolve(SRC, p), "utf8");
const code = (p) => src(p).replace(/^\s*\/\/.*$/gm, "").replace(/\/\*[\s\S]*?\*\//g, "");

const NEW = ["settings/VaultSources.tsx", "settings/VaultSourceWizard.tsx", "settings/VaultConflictSheet.tsx", "settings/VaultList.tsx", "settings/VaultEntry.tsx", "settings/VaultAccess.tsx", "settings/VaultAuthor.tsx", "settings/VaultAdd.tsx", "settings/vaultForm.tsx", "settings/vaultMarks.tsx", "settings/vaultPlace.ts", "settings/vaultWrites.ts"];
const ALL = [...NEW, "settings/VaultSection.tsx", "settings/vaultParts.tsx"];

test("a source's command never reaches the device's outbox (VS-3 security mandate)", () => {
  const disk = readFileSync(resolve(HERE, "../../sync/src/disk.ts"), "utf8");
  const line = disk.match(/const ALWAYS_SECRET: readonly string\[\] = \[([^\]]*)\]/);
  assert.ok(line, "ALWAYS_SECRET is one list");
  for (const name of ["secret.save", "vault.source_add", "vault.source_update"]) assert.ok(line[1].includes(`"${name}"`), `${name} is always kept off the device`);
});

test("no credential is kept: no storage, no console, no outbox, no value in a signal", () => {
  for (const f of ALL) {
    const text = code(f);
    for (const bad of ["localStorage", "sessionStorage", "indexedDB", "console.", "drafts", "held("]) assert.ok(!text.includes(bad), `${f} names ${bad}`);
  }
  const wz = code("settings/VaultSourceWizard.tsx");
  // A sealed field's value is read once, at Connect (`h.read()` into the draft), never put in a signal or a store.
  assert.ok(!/set\w*\([^)]*\.read\(\)/.test(wz), "a sealed field's value is never put in a signal");
  assert.ok(!/set\w*\([^)]*clientId[^)]*\.value/.test(wz), "the Client ID is read from its field, never kept in a signal");
  assert.match(wz, /draft\(true\)/, "secrets are read only for Connect");
  // Emptied once the hub has it and as the sheet closes (`close` wipes). One it refused stays in its field, on the step
  // before the refusal: nothing is typed twice for a name too long.
  assert.match(wz, /const reset = \(\) => \{\s*wipeAll\(\);/);
  assert.match(wz, /const close = \(\) => \{\s*session\+\+;\s*reset\(\);\s*props\.onClose\(\);/, "closing wipes, whichever way");
  const connect = wz.slice(wz.indexOf("const connect = async"), wz.indexOf("const title"));
  assert.match(connect, /if \(!a\.ok\) \{\s*setBusy\(false\);\s*setWhy\(/, "a refusal empties nothing");
  assert.ok(connect.lastIndexOf("close();") > connect.indexOf("if (!a.ok)"), "taken, it is closed, so wiped");
  assert.match(wz, /onCleanup\(\(\) => \(session\+\+, wipe\(\)\)\);/, "and when the wizard is taken down, an answer still out with it");
  // Its fields stay drawn (hidden) through step 3, or a sealed field would empty itself before Connect read it.
  assert.match(wz, /when=\{step\(\) >= 2 && provider\(\)\}/);
  assert.match(wz, /hidden=\{step\(\) !== 2\}/);
  // No password or URL input the browser validates or offers to keep; every credential field is the sealed kit field.
  for (const f of NEW) assert.ok(!/type=\{?["'](password|url|email)["']/.test(code(f)), `${f}: no field type the browser keeps`);
  assert.match(code("settings/VaultSources.tsx"), /<SealedSecretField name=\{f\.label\} id=\{`vt-cred-\$\{f\.key\}`\}/, "a new credential is typed into sealed fields");
  assert.match(code("settings/VaultEntry.tsx"), /<SealedSecretField name="New password"/, "Edit password types into the sealed field");
});

test("every owner-only command is sent as the wiki names it", () => {
  const s = code("settings/VaultSources.tsx");
  const w = code("settings/VaultSourceWizard.tsx");
  const c = code("settings/VaultConflictSheet.tsx");
  const v = code("settings/VaultEntry.tsx");
  assert.match(code("settings/vaultWrites.ts"), /vaultSend\("vault\.source_update", \{ id, \.\.\.patch \}\)/);
  assert.match(s, /vaultSend\("vault\.source_update", \{ id, credential \}\)/, "a credential goes alone, never built into another change");
  assert.match(s, /vaultSend\("vault\.source_sync", \{ id: s\.id, mode, \.\.\.\(allowMass \? \{ allow_mass: true \} : \{\}\) \}\)/, "a mass removal goes through only when it was said");
  assert.match(s, /vaultSend\("vault\.source_delete", \{ id: s\.id, keep_items: keepItems\(\) && keepItemsAllowed\(s\) \}\)/, "a live-fetch source keeps nothing (M8)");
  assert.match(w, /send\("vault\.source_probe", only \? \{ provider: only \} : \{\}\)/);
  assert.match(w, /vaultSend\("vault\.source_add", built\.args\)/);
  assert.match(w, /vaultSend\("vault\.source_sync", \{ id, mode: "pull" \}\)/, "Connect & Sync pulls at once");
  assert.match(c, /vaultSend\("vault\.conflict_resolve", \{ name: e\.name, resolution \}\)/);
  assert.match(c, /"keep_upstream"/);
  assert.match(c, /"push_local"/);
  assert.match(v, /vaultSend\("secret\.save", \{ name: e\.name, kind: "password",[\s\S]*?replace: true \}\)/, "Edit password replaces, never adds");
});

test("a synced login's first policy carries its source's default for the Assistant (VS-1 Review 2)", () => {
  const v = code("settings/VaultAccess.tsx");
  assert.match(v, /vaultSourcesOf\(ws\)\.find\(\(s\) => s\.id === source\)\?\.default_policy \?\? null/);
  assert.match(v, /policy: loginPolicyFor\(ws\?\.vault_policies, name, sourceDefault\)/);
  assert.match(v, /isCard\(\) \? null : \(props\.source\?\.id \?\? null\)/);
  // Its domain narrowing writes the whole policy, the Assistant's grant with it.
  assert.match(v, /write\(\(p\) => \(\{ \.\.\.p, allow_domains: change\(p\.allow_domains\) \}\), true\)/);
});

test("a source's page is `#/settings/vault/sources/<id>`, and Back from it is the list", () => {
  const v = code("settings/VaultSection.tsx");
  assert.match(v, /const ofSources = \(\) => props\.path\[0\] === "sources";/);
  assert.match(v, /const sourceId = \(\) => \(ofSources\(\) && vaultSyncEnabled\(\) \? \(props\.path\[1\] \?\? ""\) : ""\);/);
  assert.match(v, /const secret = \(\) => \(ofSources\(\) \? "" :/, "never an entry called `sources`");
  assert.match(v, /up: \(path\) => \(path\[0\] === "sources" \? \[\] : path\.slice\(0, -1\)\)/);
  assert.match(code("settings/VaultList.tsx"), /props\.go\("vault", \["sources", s\.id\]\)/);
  assert.match(v, /wide: \(\) => true,/, "every page of it starts on the page's own start edge, under its title");
});

test("what agents keep is drawn, asked for and changed only on a hub that says so (AVW-2)", () => {
  assert.match(code("settings/vaultParts.tsx"), /export const agentWritesOn = \(\): boolean => hasFeature\("agent_vault_writes"\);/);
  const entry = code("settings/VaultEntry.tsx");
  assert.match(entry, /<Show when=\{agentWritesOn\(\) && e\(\)\.history_count\}>\s*<HistorySection/);
  assert.match(entry, /return e && agentWritesOn\(\) && !synced\(\) && /, "a key's scope");
  assert.match(code("settings/VaultAuthor.tsx"), /<Show when=\{agentMade\(props\.entry\)\}>\s*<Fact name="Origin">/);
  assert.match(code("settings/VaultAccess.tsx"), /<Show when=\{agentWritesOn\(\)\}>\s*<SetRow name="Home threads"/);
  // The commands and the read go out from one file, on the line that carries the vault's unlock.
  for (const f of ALL.filter((f) => f !== "settings/VaultAuthor.tsx")) assert.ok(!/readSecretHistory|restoreSecretVersion|setSecretOwner|secret\.(history|restore_version|set_owner)/.test(code(f)), f);
  const author = code("settings/VaultAuthor.tsx");
  assert.match(author, /readSecretHistory\(\{ read: \(n, args\) => vaultReadOne\(n, args, \{ passive \}\) \}/);
  for (const send of ["restoreSecretVersion", "setSecretOwner"]) assert.match(author, new RegExp(`${send}\\(\\{ send: vaultSend \\}`), send);
});

test("the design system's rules: pill radii, flat tone steps, no border, no rest shadow, no orange, no dot, no mid-dot", () => {
  const css = src("design/vault.css");
  const rules = css.slice(css.indexOf("Settings > Vault (VS-3R)")).replace(/^[\s\S]*?\*\//, "").replace(/\/\*[\s\S]*?\*\//g, "");
  assert.ok(rules.length > 10_000, "the vault's block is there");
  assert.ok(!/border(-[a-z-]+)?:\s*(?!0\b)[^;]*\b\d+px\b[^;]*solid/.test(rules), "no box border");
  assert.ok(!/box-shadow\s*:/.test(rules), "no shadow");
  assert.ok(!/outline\s*:\s*\d+px/.test(rules), "no outline ring");
  assert.ok(!/#[0-9a-f]{3,8}\b|orange|rgba?\(/i.test(rules), "no colour but the tokens'");
  assert.ok(!/dot/i.test(rules), "no status dot");
  // Every control of the block is a pill; a panel's, a sheet's choice and a field of chips (as round as the chips in it
  // and the gap between them: a pill while it is one row) the only other radii.
  for (const m of rules.matchAll(/border-radius:\s*([^;]+);/g)) assert.match(m[1].trim(), /^(0|var\(--u-r-(pill|panel|window)\)|calc\(var\(--u-r-window\) \+ \d+px\))$/, `radius ${m[1]}`);
  // None at all is a list in a sheet, drawn with no panel of its own.
  assert.equal([...rules.matchAll(/border-radius:\s*0;/g)].length, 1);
  for (const cls of [".vt-on", ".vt-tk", ".vt-tk-x", ".vt-offer", ".vt-tick"]) {
    const block = rules.slice(rules.indexOf(`${cls} {`), rules.indexOf("}", rules.indexOf(`${cls} {`)));
    assert.match(block, /border-radius: var\(--u-r-pill\)/, `${cls} is a pill`);
  }
  for (const f of ALL) {
    const text = code(f);
    assert.ok(!text.includes("\u00b7"), `${f}: no mid-dot`);
    assert.ok(!/class="[^"]*\bdot\b/.test(text), `${f}: no dot`);
    assert.ok(!/draggable=\{(true|false)\}|spellcheck=\{(true|false)\}/.test(text), `${f}: Solid 2 strings for draggable and spellcheck`);
  }
});

test("a choice taken stands well off its track, in Dark and Light alike", () => {
  // The kit's own takes the ground's tone, which on the desktop's page is near the track's: nothing said which was on.
  const css = src("design/vault.css");
  assert.match(css, /\.vt-seg\.u-seg > button\[aria-checked="true"\] \{\s*background: color-mix\(in srgb, var\(--u-text\) 26%, var\(--u-step\)\);\s*color: var\(--u-text\);\s*font: var\(--u-t-name\);/);
  // Every one the vault draws is that one.
  for (const f of ["settings/vaultForm.tsx", "settings/VaultAccess.tsx", "settings/VaultSourceWizard.tsx"]) for (const m of code(f).matchAll(/<Seg\b[^>]*/g)) assert.match(m[0], /class="vt-seg/, `${f}: ${m[0].slice(0, 80)}`);
});

test("all seven managers wear a mark of their own, in the text's one tone; a site's mark only on its exact domain", () => {
  const marks = code("settings/vaultMarks.tsx");
  for (const p of ["apple_passwords", "onepassword", "bitwarden", "proton_pass", "keeper", "dashlane", "keepassxc"]) assert.match(marks, new RegExp(`${p}: mark\\("[-\\d. ]+", "M`), p);
  assert.match(marks, /const FILL = \{ fill: "currentColor" \}/);
  for (const f of ALL) assert.ok(!/PROVIDER_INFO\[[^\]]+\]\.mono/.test(code(f)), `${f}: no monogram`);
  // `siteOf`, run as it is: a look-alike host never wears another's mark.
  const body = marks.slice(marks.indexOf("export function siteOf"), marks.indexOf("const KIND_GLYPH"));
  const sites = marks.slice(marks.indexOf("const SITES"), marks.indexOf("export function siteOf")).replace(/const SITES:[^=]*=/, "const SITES =");
  const siteOf = new Function("INTEGRATION_ICONS", `${sites}\n${body.replace("export function siteOf(host: string): string | null", "function siteOf(host)")}\nreturn siteOf;`)(new Proxy({}, { get: () => ({}) }));
  assert.equal(siteOf("github.com"), "github");
  assert.equal(siteOf("gist.github.com"), "github");
  assert.equal(siteOf("dashboard.stripe.com"), "stripe");
  for (const bad of ["github.example", "github.com.evil.example", "notgithub.com", "github", "com", ""]) assert.equal(siteOf(bad), null, bad);
  // Anyone's own site on a service's machines is never the service's.
  for (const theirs of ["shop.up.railway.app", "up.railway.app", "vm1.westeurope.cloudapp.azure.com"]) assert.equal(siteOf(theirs), null, theirs);
  assert.equal(siteOf("railway.app"), "railway");
  assert.equal(siteOf("portal.azure.com"), "azure");
});

test("a list says facts in columns and states in words: no slug, no chip wall, no filter that finds nothing", () => {
  const l = code("settings/VaultList.tsx");
  assert.ok(!/<code/.test(l), "a name an agent asks by is on its entry's page, never on a row");
  assert.ok(!/u-chip/.test(l), "no chips of its own: a state is a word in its column");
  assert.deepEqual([...l.matchAll(/<\w*Chip\b[^>]*>/g)].map((m) => m[0]), ['<AuthorChip by="agent" of={maker(e())} />', '<AuthorChip by="agent" />'], "but the one that says an agent made it: a phone's row, and the Source column");
  assert.match(l, /const holders = createMemo\(\(\) => sources\(\)\.filter\(\(s\) => all\(\)\.some\(\(e\) => e\.source_id === s\.id\)\)\);/, "a source with nothing in the list is never offered as a filter");
  assert.match(l, /const filtered = \(\) => holders\(\)\.length > 1 \|\| \(agents\(\) > 0 && agents\(\) < all\(\)\.length\);/, "nor is a filter offered over one, or where it would leave the list as it is");
  assert.match(l, /const narrowed = createMemo\(\(\): VaultFilter => \(filter\(\) !== "all" && \(filter\(\) === "agent" \? agentWritesOn\(\) : vaultSyncEnabled\(\)\) && all\(\)\.some\(/, "a filter whose entries are gone, or whose hub does not offer it, lets go");
  const s = code("settings/VaultSources.tsx");
  assert.ok(!/(synced|pulled|updated) \$\{?[^"`]*ago from/i.test(s), "no `Synced 12 minutes ago from…` sentence");
});

test("a page opened before its line is up waits for it, and is never said refused (cold reload)", () => {
  const p = code("settings/vaultParts.tsx");
  assert.match(p, /down: lineDown\(e\)/);
  assert.match(p, /createRoot\(\(\) => createEffect\(link, \(\) => void \(owed && refreshVault\(true, \{ passive: true \}\)\)\)\)/, "every line that opens asks for what is owed");
  assert.match(p, /if \(untrack\(link\) !== before\) return void refreshVault\(true, \{ passive: true \}\);/, "a line that opened while the read was out is not missed");
  assert.match(p, /\} else if \(!r\.down\) \{\s*owed = false;\s*setFault\(true\);/, "only a refusal is a fault");
});

// ---- VS-3 Step 4 (Review 1 #49936, Audit #49943) ----

test("P1-1: a policy written is reconciled with the one kept, never left as a guess", () => {
  const v = code("settings/VaultAccess.tsx");
  const w = code("settings/vaultWrites.ts");
  assert.match(w, /l\.taken = l\.taken\.filter\(\(t\) => t\.rev > rev\);/, "one the hub took is held over the row only until the copy is there: no timer, no guess");
  assert.ok(!/status\(\)/.test(w), "by the workspace row's own revision, never the status's, which is said before the rows are in");
  assert.ok(!/setTimeout|setMine/.test(v));
  // Every change is made to the policy it is given, in its turn: one built on what is drawn would carry a change refused.
  assert.ok(!/write\(\{/.test(v), "never a whole policy built from what is drawn");
  assert.ok(!/\.\.\.now\(\)/.test(v));
});

test("P1-2: Update credential asks for its way's own fields and seals them as the hub keeps them", () => {
  const s = code("settings/VaultSources.tsx");
  assert.match(s, /const way = \(\) => \(props\.source \? wayOfSource\(props\.source\) : "op_service"\)/);
  assert.match(s, /<For each=\{fields\(\)\}>/, "one field per credential field of the way");
  assert.match(s, /buildCredential\(way\(\), secrets, !!s\.settings\.keyfile_path\)/);
  assert.match(s, /saveCredential\(s\.id, built\.credential\)/);
  // A way that unlocks on its machine has no credential row and no Update credential.
  assert.match(s, /<Show when=\{wayHasCredential\(way\(\)\)\}>\s*<LRow\s+name="Credential"[^\n]*onOpen=\{\(\) => setCred\(true\)\} label="Update credential"/, "its row is the press that changes it");
  const w = code("settings/VaultSourceWizard.tsx");
  assert.match(w, /CREDENTIAL_FIELDS\[w\]\.filter\(\(f\) => !f\.plain\)/, "the wizard and the sheet ask for the same fields");
});

test("M2, M5: step 2 never reads a sealed field; a Connect answering late never takes the address", () => {
  const w = code("settings/VaultSourceWizard.tsx");
  const next = w.slice(w.indexOf("const next = () => {"), w.indexOf("const connect = async"));
  assert.ok(!/\.read\(\)/.test(next), "step 2 checks what each field says of itself, never its value");
  assert.match(next, /!filled\(\)\[s\.key\]/);
  const connect = w.slice(w.indexOf("const connect = async"), w.indexOf("const title"));
  assert.match(connect, /const mine = session;/);
  assert.match(connect, /if \(mine !== session\) return void toast\(/);
  assert.ok(!/onAway/.test(w), "the address moving on closes it as Close does, and lets a Connect in flight go");
});

test("P2-1, P2-2, M6: a machine let go takes its settings; Direction locks on an export or a read-only manager; a daily hour kept", () => {
  const s = code("settings/VaultSources.tsx");
  assert.match(s, /machine_pool: pool, node_settings: pruneNodeSettings\(now\.node_settings, pool\)/);
  assert.match(s, /node_settings: pruneNodeSettings\(\{ \.\.\.now\.node_settings,[^\n]*now\.machine_pool\)/);
  assert.match(s, /data="direction" value=\{locked\(\) \? "pull_only" : s\(\)\.direction\} options=\{DIRECTIONS\} locked=\{locked\(\)\}/, "what it cannot do is never shown as chosen");
  assert.match(s, /const locked = \(\) => directionLocked\(source\(\)!\);/);
  assert.match(s, /schedule: scheduleWith\(now\.schedule, v\)/);
  assert.match(s, /name=\{s\(\)\.settings\.mode === "export" \? "Export file" : "Websites from an export"\}/, "an Apple export names its file after setup too");
  assert.match(s, /<UnlockRow id="vt-unat-n"/, "the bridge's own unlock is changed after setup too, and names what it needs");
  assert.match(code("settings/VaultSourceWizard.tsx"), /<UnlockRow id="vt-wz-unat"/, "asked as Connect asks it");
});

test("P2-4, M12: Push and Delete only where the hub takes them; an upstream told nothing of says so", () => {
  const c = code("settings/VaultConflictSheet.tsx");
  assert.match(c, /const canPush = \(\) => !!props\.entry && conflictPushes\(source\(\), props\.entry\);/);
  assert.match(c, /<Show when=\{canPush\(\)\} fallback=\{[^\n]*Edits stay in[^\n]*\}>\s*<Btn wide[^\n]*resolve\("push_local"\)/, "Push only where it is taken, else why not in its place");
  assert.match(c, /known: !!up && !gone/, "a version is compared only when the hub told what it says");
  assert.match(c, /No longer in source/, "deleted there or let go by its source's scope: said the same");
  assert.ok(!/external_updated_at/.test(c), "never a time for the manager's version: the hub keeps the last synced one's, so it would be wrong");
  assert.match(c, /upstream\(\)!\.gone \? "Remove from Pill" : `Keep \$\{manager\(\)\} version`/, "keeping one that is gone is removing it: the press says so");
  const v = code("settings/VaultEntry.tsx");
  assert.match(v, /const deletable = \(\) => !synced\(\) \|\| \(vaultSyncEnabled\(\) && \(source\(\) \? !entry\(\)!\.read_only && loginDeletes\(source\(\)\) : sourcesIn\(\)\)\);/, "a source not read yet is never taken for one that is gone");
  assert.match(v, /const editable = \(\) => vaultSyncEnabled\(\) && isLogin\(\) && !gone\(\) && !conflict\(\) && \(!synced\(\) \|\| \(!entry\(\)!\.read_only && loginEdits\(source\(\)\) !== "none"\)\);/, "Edit wherever it is the owner's own, else only where the manager takes it (P1-3: the hub keeps what is not shown)");
  assert.match(v, /<Show when=\{deletable\(\)\}>\s*<LDanger/);
});

test("P2-6, P1-3, M10, M11: the count alone is announced; a code key is optional; times move on; no prototype key is a state", () => {
  const l = code("settings/VaultList.tsx");
  assert.ok(!/id="vt-results"[^>]*aria-live/.test(l), "the list itself is never live");
  assert.match(l, /<p class="sr" role="status" aria-live="polite">/);
  assert.match(code("settings/VaultEntry.tsx"), /placeholder="Leave blank to keep current"/);
  const parts = code("settings/vaultParts.tsx");
  assert.match(parts, /export function useNow\(every = 30_000\)/);
  assert.match(parts, /onCleanup\(\(\) => clearInterval\(t\)\)/);
  assert.match(parts, /Object\.hasOwn\(SYNC_STATE_WORDS, o\.sync_state\)/);
  for (const f of ["settings/VaultSources.tsx", "settings/VaultConflictSheet.tsx"]) assert.ok(!/const now = \(\) => Date\.now\(\)/.test(code(f)), `${f}: a live clock`);
});

// ---- VS-3 Step 4B (Opus 5.6 polish; the merged contracts of VS-1R2 #50450 and VS-2A..G) ----

test("VS-1R2: Reset to source default sends `clear` alone, and no later change carries it", () => {
  const v = code("settings/VaultAccess.tsx");
  assert.match(v, /const clear = \(\) => write\(\(was\) => policyCleared\(was\.secret\)\);/);
  assert.match(v, /label: "Reset to source default", add: false/);
  assert.match(v, /const overrides = \(\) => !isCard\(\) && !!props\.source && own\(\);/, "offered only over a source, and only when it has a policy of its own");
  // What is shown while it is on its way is the source's default itself, never the command (a domain added in that
  // moment would else be sent with `clear` and let go).
  assert.match(code("settings/vaultWrites.ts"), /next\.clear \? \{ \.\.\.now, policy: now\.base, own: false \} : \{ \.\.\.now, policy: next, own: true \}/);
  assert.ok(!/clear: true/.test(v), "`clear` is the command's word alone");
  // More than the Assistant's grant going with it is asked about first.
  assert.match(v, /more\(\) \? setUnsetting\(true\) : void clear\(\)/);
});

test("audit #6: on a phone an action that adds nothing is a pill, never a bare line of words", () => {
  assert.match(src("design/vault.css"), /html\[data-u-at="phone"\] \.vt-sec > \.us-row\.us-add:not\(:has\(> \.ic\)\) \{[^}]*border-radius: var\(--u-r-pill\);\s*background: var\(--u-step\);/);
});

test("projects: only those always allowed are listed, each with its way back; the rest a press away in one menu", () => {
  const v = code("settings/VaultAccess.tsx");
  assert.match(v, /const allowed = createMemo\(\(\) => projects\(\)\.filter\(\(p\) => now\(\)\.projects\[str\(p\.id\)\]\?\.mode === "blanket"\)\);/);
  assert.match(v, /<For each=\{allowed\(\)\}/, "never a row for every project");
  assert.match(v, /<Show when=\{now\(\)\.allow_projects_list && others\(\)\.length\}>/, "the menu alone goes with the switch: one allowed is still said");
  assert.match(v, /items=\{others\(\)\.map/);
  assert.match(v, /setProject\(id\(\), \(g\) => \(\{ \.\.\.g, mode: "ask_each_time" \}\)\)/, "and asked again, a card keeps its limit for the next time");
});

test("a synced login's edit form clears nothing it cannot see; Apple's changes the password alone", () => {
  const v = code("settings/VaultEntry.tsx");
  const edit = v.slice(v.indexOf("function EditLoginSheet"), v.indexOf("function Fact("));
  assert.ok(!/clear (notes|code|totp)|remove (notes|code|totp)/i.test(edit), "no control that clears notes or a code: blank keeps them");
  assert.match(edit, /placeholder="Leave blank to keep current"/);
  assert.match(edit, /username: props\.passwordOnly \? str\(meta\(\)\.username\)/, "what is not shown is sent as it is");
  assert.match(v, /passwordOnly=\{synced\(\) && loginEdits\(source\(\)\) === "password"\}/);
});

test("Connect, step 1: seven in one list, a press goes on, and only good news stands beside one", () => {
  const w = code("settings/VaultSourceWizard.tsx");
  assert.match(w, /onClick=\{\(\) => \(pick\(p\), goStep\(2\)\)\}/);
  assert.match(w, /step\(\) === 1 \? undefined :/, "no foot under the picker: nothing to press after a press");
  assert.match(w, /body\.focus\(\{ preventScroll: true \}\)/, "the pressed row goes, the focus stays in the sheet");
  assert.match(w, /setVaults\(\[\]\);\s*setDomains\(\[\]\);\s*setPool\(poolFor\(p, w\)\)/, "another manager starts clean");
  assert.ok(!/Setup required|readinessChips/.test(w), "what is missing is said where it is fixed, never in the picker");
  assert.match(w, /\/\^Ready\/\.test\(readyWords\(p, probes\(\), nameOf\)\)/);
  const css = src("design/vault.css");
  assert.match(css, /\.vt-pv-go:is\(\[dir="rtl"\], \[dir="rtl"\] \*\) \{\s*transform: scaleX\(-1\);/, "a chevron points on, whichever way the page reads");
});

test("Add source asks each manager for what its adapter takes (VS-2A, 2E, 2F)", () => {
  const w = code("settings/VaultSourceWizard.tsx");
  assert.match(w, /<TokenField id="vt-wz-seed" name="Websites to sync"[^\n]* domains/, "Apple's bridge is told its websites as it connects");
  assert.match(w, /not its one-time token/, "Keeper: the config, never the token redeeming it spends");
  assert.match(w, /opens your whole vault, like your master password/, "Dashlane: what a Service Device Key is worth is said before it is pasted");
  assert.match(w, /placeholder=\{s\.hint \?\? "Paste it here"\}/);
  assert.match(code("settings/VaultSources.tsx"), /machines\(\)\.filter\(\(n\) => machineTakes\(props\.way, isMac\(n\)\)\)/, "a service device is never offered a Mac");
  const s = code("settings/VaultSources.tsx");
  assert.ok(!/data="apple-mode"/.test(s), "the bridge and an export are never switched on a kept source: their ids differ");
  assert.match(s, /when=\{way\(\) === "apple_bridge"\}[\s\S]*?!bridgeSeeded\(change\(s\(\)\.scope\.allow_domains\), s\(\)\.settings\.export_path\) \? Promise\.resolve\(KEEP_SEED\)/, "its last website stays while no export names any");
  assert.match(s, /id="vt-sc-d" name="Never these websites" domains placeholder="None"/, "nothing denied is None, never Any");
  // The unlock key's name is the one the bridge looks for, in the owner's own Keychain.
  const bridge = readFileSync(resolve(HERE, "../../../crates/vault-sync/src/providers/apple_passwords.rs"), "utf8");
  const item = /UNLOCK_KEYCHAIN_SERVICE: &str = "([^"]+)"/.exec(bridge)?.[1];
  assert.ok(item && code("settings/vaultForm.tsx").includes(`const UNLOCK_ITEM = "${item}";`), "the Keychain item named is the one that is read");
});

test("the tabs are Integrations' own row, one line at every width, their ends heard as every strip's", () => {
  const l = code("settings/VaultList.tsx");
  assert.match(l, /class="um-int-tabs vt-tabs" role="tablist"/);
  assert.match(l, /unwatch = watchStripBoxes\(strip, fade\);/);
  assert.match(l, /unwatch\?\.\(\);/);
  assert.match(src("design/integrations.css"), /\.um-int-tabs \{\s*display: flex;\s*flex-wrap: nowrap;/);
});

// ---- VS-3R r2 (Review 1 #54993; the feature-stage gate) ----

test("password manager sync is drawn only on the hub's word, and every way to one of its commands is behind it", () => {
  const parts = code("settings/vaultParts.tsx");
  assert.match(parts, /import \{ hasFeature \} from "\.\.\/features";/);
  assert.match(parts, /export const vaultSyncEnabled = \(\): boolean => hasFeature\("vault_sync_ui"\);/, "the welcome's features and nothing else: no address, no storage, no build flag");
  assert.match(parts, /export const vaultSourcesOf = [^\n]*vaultSyncEnabled\(\) && !vaultShut\(\) \? sourcesOf\(workspace\?\.vault_sources\) : \[\]/);
  for (const f of ALL) assert.ok(!/feat:|import\.meta\.env|location\.(search|hash)/.test(code(f)), `${f}: no other way to turn it on`);
  // Each file that sends one of its commands, and the one guard all of them are drawn behind.
  const sends = ALL.filter((f) => /vaultSend\("vault\./.test(code(f))).sort();
  assert.deepEqual(sends, ["settings/VaultConflictSheet.tsx", "settings/VaultSourceWizard.tsx", "settings/VaultSources.tsx", "settings/vaultWrites.ts"]);
  const l = code("settings/VaultList.tsx");
  assert.match(l, /<Show when=\{vaultSyncEnabled\(\)\}>\s*<VaultSourceWizard[\s\S]*?<VaultConflictSheet[\s\S]*?<CredentialSheet[\s\S]*?<\/Show>/);
  assert.match(l, /vaultSyncEnabled\(\) \? \(\["-", \{ value: "source"/, "Add offers no password manager");
  assert.match(l, /const tab = \(\): TabId => \(vaultTab\(\) === "sources" && !vaultSyncEnabled\(\) \? "all" : vaultTab\(\)\);/, "a remembered Sources tab is All");
  assert.match(l, /when=\{vaultSyncEnabled\(\) && loaded\(\) && sourcesIn\(\) && !sources\(\)\.length\}/, "nor is one offered");
  const e = code("settings/VaultEntry.tsx");
  assert.match(e, /when=\{vaultSyncEnabled\(\) && synced\(\)\}/);
  assert.match(e, /if \(isLogin\(\)\) return synced\(\) \? vaultSyncEnabled\(\) && \(!!source\(\) \|\| sourcesIn\(\)\) : vaultSyncEnabled\(\) \|\| agentWritesOn\(\);/, "a login's Access is drawn with it, or, one of the owner's or an agent's, where agents keep logins");
  assert.match(e, /return isCard\(\) \|\| \(e\.kind === "totp" && agentMade\(e\)\);/, "with neither, Access is a card's alone");
  assert.match(e, /const conflict = \(\) => vaultSyncEnabled\(\) &&/);
  assert.match(code("settings/VaultSection.tsx"), /\.\.\.\(vaultSyncEnabled\(\) \? \[\{ words: "password manager/);
});

test("a sheet closes at any time, and nothing typed into one is held to be sent later", () => {
  for (const [f, from, to] of [
    ["settings/VaultAdd.tsx", "const close = ", "const save = "],
    ["settings/VaultEntry.tsx", "const close = ", "const save = "],
    ["settings/VaultSources.tsx", "const close = ", "const save = "],
    ["settings/VaultSources.tsx", "const close = () => {\n    session++;\n    setPicked", "const ready = "],
    ["settings/VaultSourceWizard.tsx", "const close = ", "onCleanup("],
    ["settings/VaultConflictSheet.tsx", "const close = ", "const resolve = "],
  ]) {
    const text = code(f);
    const close = text.slice(text.indexOf(from), text.indexOf(to, text.indexOf(from)));
    assert.match(close, /session\+\+;/, `${f}: a late answer belongs to the sheet that closed`);
    assert.ok(!/busy\(\)/.test(close), `${f}: never kept open by an answer that has not come`);
    assert.match(text, /if \(!lineUp\(\)\) return void setWhy\(NO_LINE\);/, `${f}: refused up front with the line down`);
  }
  assert.match(code("settings/vaultWrites.ts"), /if \(!lineUp\(\)\) return Promise\.resolve\(NO_LINE\);/);
});

test("every page's first name says its kind, a plain secret's row does not (owner, round 4)", () => {
  assert.match(code("settings/VaultEntry.tsx"), /<Fact name="Kind">\s*<KindChip kind=\{e\(\)\.kind\} \/>/);
});
