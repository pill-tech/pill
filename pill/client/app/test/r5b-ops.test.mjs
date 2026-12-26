// Slice R5B-1 against a real hub: the Status panel's Memory lag and a Fix on every item that is wrong (a template
// thread whose brief is the hub's diagnostic, folded); Settings, Memory (no folder on a machine, the Memory model on
// auto, the index live, Search and Ask on the reads agents use); Channels and Cloud sandboxes' Attach a plugin (each
// check said); Devices' Relay and Pair a device by the way its link goes. Pure parts first: lag words and a node's VM
// caps against what its machine can give. Read at 1440 and 390, dark and light, for a mid-dot, an em dash or an id.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash, generateKeyPairSync } from "node:crypto";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { load } from "./ts.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const HUB = resolve(here, "../../../target/release/pill-hub");
process.env.PILL_HUB_TAILSCALE_URL = "https://test.tailnet.ts.net";
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const ws = (hub) => rows(hub, "workspace")[0] ?? {};
const J = JSON.stringify;
const step = (what) => console.log(`step: ${what}`);
const settle = async (ok, ms = 15_000) => {
  for (let i = 0; i < ms / 100 && !ok(); i++) await new Promise((r) => setTimeout(r, 100));
  return ok();
};
const button = (within, words) => `[...${within}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${J(words)})`;
const click = (within, words) => `(${button(within, words)}).click()`;
/** Attach a plugin, a page of the Assistant's Lines (`AttachPage`, assistant/Lines.tsx) where the drawer was. */
/** Attach a plugin, as "Add a channel" opens it in its own place (#14612). */
const DRAWER = `document.querySelector('main.asx.asetup .uw-attach')`;
/** "Add a channel"'s step 1: the services, then Custom plugins. */
const CHOOSE = `document.querySelector('main.asx.asetup .uw-choose')`;
/** The Settings page on show (not the phone's list of areas): one page at an address, its name `#us-t`. */
const PART = `document.querySelector('.us-page:not(.us-root)')`;
const type = (sel, words) => `(() => { const i = ${sel}; Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, ${J(words)}); i.dispatchEvent(new Event('input', { bubbles: true })); return true; })()`;
/** What a part of the page says that it must not: a mid-dot, an em dash, a raw id or a read's name. */
const leaks = (within) =>
  `(() => { const t = ${within}?.innerText ?? ''; const out = []; if (t.includes('\\u00b7')) out.push('a mid-dot'); if (t.includes('\\u2014')) out.push('an em dash'); const id = t.match(/\\b(prj|thr|ctc|nod|plc|sbx|enr|gac|con|acc|prv|chn)_[0-9A-Za-z]{6,}/); if (id) out.push(id[0]); const key = t.match(/\\b(git_account|connection|account|channel|provider|sandbox_provider):\\S+/); if (key) out.push(key[0]); const state = t.match(/\\b(signed_out|not_well)\\b/); if (state) out.push(state[0]); const rpc = t.match(/\\b(recall\\.search|recall\\.ask|plugin\\.validate|plugin\\.attach|node\\.capacity|sandbox_provider\\.\\w+|workspace\\.set_connection)\\b/); if (rpc) out.push(rpc[0]); for (const w of ['Job server', 'Already on the hub', 'folder on a machine', 'Continue session', 'continue session', 'Coming later']) if (t.includes(w)) out.push(w); return out; })()`;

/** Connect on the relay's question, pressed until it is taken: a press in its first half second is let go (SignIn.tsx, `UNREAD_MS`). */
const CONNECT = `(() => { const q = document.querySelector('.gate [data-relay-confirm]'); [...(q?.querySelectorAll('button') ?? [])].find((b) => b.textContent.trim() === 'Connect')?.click(); return !q; })()`;

/** A pill.link hub key and the id a relay routes it by (`hubIdFromKey`): sha256("pill-link/v1/hub-id" ‖ key), 20 bytes, base32. */
function relayHub() {
  const raw = generateKeyPairSync("ed25519").publicKey.export({ format: "der", type: "spki" }).subarray(-32);
  const digest = createHash("sha256").update("pill-link/v1/hub-id").update(raw).digest().subarray(0, 20);
  const abc = "abcdefghijklmnopqrstuvwxyz234567";
  let out = "";
  let buffer = 0;
  let bits = 0;
  for (const b of digest) {
    buffer = (buffer << 8) | b;
    bits += 8;
    while (bits >= 5) {
      out += abc[(buffer >>> (bits - 5)) & 31];
      bits -= 5;
    }
  }
  return { k: raw.toString("base64url"), hub: out };
}

/**
 * Opens a page of Settings as the member does (UNIFIED_SPEC 7.12, the retired window's tab column gone): the
 * workspace button to Settings, then the area's row, on the desktop in the side list (`.us-side`), on a phone in the
 * list of areas (`.us-root`); the page is open once its bar names it (`#us-t`). `name` may also be a row or button on
 * the page on show that leads into a page inside it ("Connection" in Places, "Pair a device" in Devices).
 */
async function part(app, name) {
  const AREA = `[...document.querySelectorAll('.us-side .us-side-row > span:not(.us-side-n), .us-root .us-row .us-row-n')].find((n) => n.textContent.trim() === ${J(name)})?.closest('button')`;
  const INSIDE = `[...(${PART}?.querySelectorAll('.us-row .us-row-n, button') ?? [])].find((n) => n.textContent.trim() === ${J(name)})?.closest('button')`;
  if (!(await app.run(`!!(${INSIDE})`))) {
    // The workspace button at the sidebar's foot; where the sidebar draws none (a phone), Settings' own address.
    if (!(await app.run(`!!(${AREA})`))) await app.run(`(() => { const b = document.querySelector('.sft .wsb'); if (b) b.click(); else __pill.go({ project: null, screen: { kind: "settings-page" } }); return true; })()`);
    await app.until(`!!(${AREA})`);
    await app.run(`(${AREA}).click()`);
  } else await app.run(`(${INSIDE}).click()`);
  await app.until(`${PART}?.querySelector('#us-t')?.textContent === ${J(name)}`);
}

/** Places, the hub's own page (its row in "Hub"), then its row "Connection": how screens reach the hub, the relay first. */
async function connection(app) {
  await part(app, "Places");
  const hub = `${PART}.querySelector('section[aria-labelledby=hub-h] button.us-row')`;
  await app.until(`!!${hub}`);
  await app.run(`${hub}.click()`);
  await app.until(`[...${PART}.querySelectorAll('.us-row .us-row-n')].some((n) => n.textContent.trim() === 'Connection')`);
  await part(app, "Connection");
}

test("lag words and Memory's state in a word", async () => {
  const { lagWords, memoryWords } = await load("shell/lag");
  assert.equal(lagWords(0), "0 s");
  assert.equal(lagWords(45), "45 s");
  assert.equal(lagWords(59.6), "1 min");
  assert.equal(lagWords(180), "3 min");
  assert.equal(lagWords(3600), "1 h");
  assert.equal(lagWords(3900), "1 h 5 min");
  assert.deepEqual(memoryWords({ state: "ok", pending: 0, behind_s: 0 }), { word: "Up to date", bad: false });
  assert.deepEqual(memoryWords({ state: "behind", pending: 3, behind_s: 45 }), { word: "45 s behind", bad: false });
  assert.deepEqual(memoryWords({ state: "error", pending: 3, behind_s: 540, answering: true }), { word: "9 min behind", bad: true });
  assert.deepEqual(memoryWords({ state: "error", answering: false }), { word: "Not answering", bad: true });
  // An older hub: no state, a fraction of a second behind.
  assert.deepEqual(memoryWords({ behind_s: 0.4 }), { word: "Up to date", bad: false });
});

test("a node's VM caps: never an overcommit offered, a 4 GB machine none, caps from before said", async () => {
  const v = await load("settings/vmCaps");
  // A 64 GB, 12 CPU machine: 48 GB and 11 CPUs to give.
  const big = { limits: { safe_ram_mb: 49152, safe_cpus: 11, most_vms_at_caps: 6, most_memory_mb_per_vm: 49152, most_cpus_per_vm: 11 } };
  const l = v.limitsOf(big);
  const caps = { maxVms: 6, memoryMb: 8192, cpus: 1 };
  assert.equal(v.fits(caps, l), true);
  assert.equal(v.fits({ ...caps, maxVms: 10 }, l), false, "10 VMs of 8 GB need 80 GB");
  assert.equal(v.mostVms(caps, l), 6);
  const count = v.vmCountOptions(caps, l);
  assert.deepEqual(count.map((o) => o.value), [1, 2, 3, 4, 5, 6]);
  assert.ok(count.every((o) => !o.disabled));
  const mem = v.memoryOptions(caps, l);
  assert.deepEqual(mem.map((o) => o.value / 1024), [1, 2, 4, 8, 16, 32]);
  assert.deepEqual(mem.filter((o) => o.disabled).map((o) => o.value / 1024), [16, 32], "6 VMs of 16 GB do not fit 48 GB");
  const cpus = v.cpuOptions(caps, l);
  assert.deepEqual(cpus.filter((o) => !o.disabled).map((o) => o.value), [1], "6 VMs of 2 CPUs need 12 of 11");
  assert.equal(v.useLine(caps, l), "At most 48 GB of 48 GB and 6 of 11 CPUs");
  // A 4 GB machine: nothing to give.
  const small = v.limitsOf({ limits: { safe_ram_mb: 0, safe_cpus: 1, most_vms_at_caps: 0, most_memory_mb_per_vm: 0, most_cpus_per_vm: 1 } });
  assert.equal(v.fits({ maxVms: 1, memoryMb: 1024, cpus: 1 }, small), false);
  // Caps set before the machine said: the current value stays shown, the rest held to what fits.
  const over = v.vmCountOptions({ maxVms: 10, memoryMb: 8192, cpus: 1 }, l);
  assert.ok(over.some((o) => o.value === 10 && o.disabled), J(over));
  // Before the machine said: no limits, the usual choices.
  assert.deepEqual(v.memoryOptions({ maxVms: 2, memoryMb: 2048, cpus: 2 }, null).map((o) => o.value / 1024), [1, 2, 4, 8]);
  assert.equal(v.limitsOf(null), null);
  assert.deepEqual(v.capsOf({ vm: { max_vms: 3, memory_mb: 4096, cpus: 2 } }), { maxVms: 3, memoryMb: 4096, cpus: 2 });
  assert.deepEqual(v.capsOf({}), { maxVms: 2, memoryMb: 2048, cpus: 2 });
  // Over on more than one: held to the machine all together, in one change.
  const fit = v.fitCaps({ maxVms: 10, memoryMb: 65536, cpus: 16 }, l);
  assert.ok(v.fits(fit, l), J(fit));
  assert.deepEqual(fit, { maxVms: 1, memoryMb: 32768, cpus: 8 });
  assert.deepEqual(v.fitCaps({ maxVms: 10, memoryMb: 8192, cpus: 1 }, l), { maxVms: 6, memoryMb: 8192, cpus: 1 }, "only the count over: only the count lowered");
  assert.deepEqual(v.fitCaps(caps, l), caps, "caps that fit are kept");
  // A machine that cannot give one VM a whole GB: half a GB offered, and fitted to.
  const tiny = v.limitsOf({ limits: { safe_ram_mb: 768, safe_cpus: 1, most_vms_at_caps: 1, most_memory_mb_per_vm: 768, most_cpus_per_vm: 1 } });
  assert.deepEqual(v.memoryOptions({ maxVms: 1, memoryMb: 2048, cpus: 1 }, tiny).filter((o) => !o.disabled).map((o) => o.value), [512]);
  assert.deepEqual(v.fitCaps({ maxVms: 2, memoryMb: 2048, cpus: 2 }, tiny), { maxVms: 1, memoryMb: 512, cpus: 1 });
  assert.ok(v.fits(v.fitCaps({ maxVms: 2, memoryMb: 2048, cpus: 2 }, tiny), tiny));
  assert.equal(
    v.fitsWords("Mac Studio's Isolated VM cannot be set so: this machine has 64 GB of memory and keeps 16 GB for itself, so its VMs may have 48 GB together: 10 VMs of 8 GB each would need 80 GB. Run at most 6 at 8 GB, or give each less memory"),
    "This machine has 64 GB of memory and keeps 16 GB for itself, so its VMs may have 48 GB together: 10 VMs of 8 GB each would need 80 GB. Run at most 6 at 8 GB, or give each less memory",
  );
});

test("a pill.link redirect link: its relay and hub made a /pair link again, an unsafe relay refused, the query left clean", async () => {
  const { redirectedLink, withoutRelay, pastedRelayLink, relayKey } = await load("home/relayLink");
  const hub = "a".repeat(32);
  const key = "a-b_c".padEnd(43, "Z");
  const frag = `#k=${key}&t=pd_tok`;
  assert.equal(redirectedLink(`?relay=${encodeURIComponent("https://pill.link")}&hub=${hub}`, frag), `https://pill.link/pair/${hub}${frag}`);
  // pill.link sends its origin; anything after it is not the relay's.
  assert.equal(redirectedLink(`?relay=${encodeURIComponent("https://relay.example.com/")}&hub=${hub}&x=1`, frag), `https://relay.example.com/pair/${hub}${frag}`);
  assert.equal(redirectedLink(`?relay=${encodeURIComponent("http://127.0.0.1:8080")}&hub=${hub}`, frag), `http://127.0.0.1:8080/pair/${hub}${frag}`);
  assert.equal(redirectedLink(`?relay=${encodeURIComponent("http://localhost:8080")}&hub=${hub}`, frag), `http://localhost:8080/pair/${hub}${frag}`);
  assert.equal(redirectedLink(`?relay=${encodeURIComponent("http://[::1]:8080")}&hub=${hub}`, frag), `http://[::1]:8080/pair/${hub}${frag}`);
  for (const bad of ["http://evil.example", "javascript:alert(1)", "ftp://pill.link", "not a url", "https://u:p@pill.link"]) assert.equal(redirectedLink(`?relay=${encodeURIComponent(bad)}&hub=${hub}`, frag), null, bad);
  assert.equal(redirectedLink(`?relay=${encodeURIComponent("https://pill.link")}`, frag), null, "no hub");
  assert.equal(redirectedLink(`?hub=${hub}`, frag), null, "no relay");
  assert.equal(redirectedLink(`?relay=${encodeURIComponent("https://pill.link")}&hub=${hub}`, `#k=${key}`), null, "no token");
  assert.equal(redirectedLink(`?relay=${encodeURIComponent("https://pill.link")}&hub=${hub}`, "#t=pd_tok"), null, "no key");
  assert.equal(redirectedLink("", frag), null, "a direct link is left as it is");
  // Pasted into Sign in whole, after the redirect: the same relay link; anything else is left to the other readers.
  const relay = encodeURIComponent("https://pill.link");
  assert.equal(pastedRelayLink(` https://app.pill.dev/connect?relay=${relay}&hub=${hub}${frag} `), `https://pill.link/pair/${hub}${frag}`);
  assert.equal(pastedRelayLink(`app.pill.dev/connect?mode=paper&relay=${relay}&hub=${hub}${frag}`), `https://pill.link/pair/${hub}${frag}`);
  assert.equal(pastedRelayLink(`https://pill.link/pair/${hub}${frag}`), null, "the short link");
  assert.equal(pastedRelayLink(`https://hub.example.com${frag}`), null, "a direct link");
  assert.equal(pastedRelayLink(`https://app.pill.dev/connect?relay=${encodeURIComponent("http://evil.example")}&hub=${hub}${frag}`), null, "an unsafe relay");
  assert.equal(pastedRelayLink(`https://app.pill.dev/connect#k=${key}&t=x?relay=${relay}&hub=${hub}`), null, "a query after the fragment");
  // Only a relay key is read as the relay's: a direct `hpk_` key carrying a relay and hub stays a direct link.
  assert.equal(relayKey("A".repeat(43)), true);
  assert.equal(relayKey("a-b_c".padEnd(43, "Z")), true);
  assert.equal(relayKey(`hpk_${"A".repeat(39)}`), false, "a direct key, even 43 long");
  assert.equal(relayKey("hpk_abc"), false);
  assert.equal(relayKey("A".repeat(42)), false);
  assert.equal(relayKey(`${"A".repeat(42)}=`), false);
  for (const direct of ["hpk_abc", `hpk_${"A".repeat(39)}`]) {
    const at = `#k=${direct}&t=pd_tok`;
    assert.equal(redirectedLink(`?relay=${relay}&hub=${hub}`, at), null, `opened with a direct key: ${direct.length} long`);
    assert.equal(pastedRelayLink(`https://app.pill.dev/connect?relay=${relay}&hub=${hub}${at}`), null, `pasted with a direct key: ${direct.length} long`);
  }
  for (const short of ["abc", "A".repeat(42)]) assert.equal(redirectedLink(`?relay=${relay}&hub=${hub}`, `#k=${short}&t=pd_tok`), null, `not a relay key: ${short}`);
  assert.equal(withoutRelay(`?relay=x&hub=y`), "");
  assert.equal(withoutRelay(`?mode=paper&relay=x&hub=y&keep=1`), "?mode=paper&keep=1");
  assert.equal(withoutRelay(""), "");
});

test("a Status check named from its row: never a key, an id or a stored state", async () => {
  const { checkName, checkFacts, checkWord, RAW } = await load("shell/checks");
  const git = { kind: "git_account", git_account: "gac_01JQ7Z9X8Y6W5V4T3S2R1Q0P9N" };
  assert.equal(checkName(git, { id: git.git_account, forge: "github", host: "github.com", login: "octocat" }), "GitHub (octocat)");
  assert.equal(checkName(git, null), "Git account", "not synced yet: a plain word");
  assert.equal(checkName({ kind: "channel", channel: "iMessage" }, null), "iMessage");
  assert.equal(checkName({ kind: "channel", channel: "chn_01JQ7Z9X8Y6W5V4T3S2R1Q0P9N" }, null), "A channel");
  assert.equal(checkName({ kind: "connection", connection: "con_01JQ7Z9X8Y6W5V4T3S2R1Q0P9N" }, { name: "Linear" }), "Linear");
  assert.equal(checkName({ kind: "connection", connection: "con_01JQ7Z9X8Y6W5V4T3S2R1Q0P9N" }, null), "Connection");
  assert.equal(checkName({ kind: "account", account: "acc_01JQ7Z9X8Y6W5V4T3S2R1Q0P9N" }, { provider: "anthropic" }), "Anthropic account");
  assert.equal(checkName({ kind: "account", account: "acc_01JQ7Z9X8Y6W5V4T3S2R1Q0P9N" }, null), "Account");
  assert.equal(checkName({ kind: "provider", provider: "openai" }, null), "OpenAI");
  assert.equal(checkName({ kind: "provider", provider: "prv_01JQ7Z9X8Y6W5V4T3S2R1Q0P9N" }, null), "Provider");
  assert.equal(checkName({}, null), "A check");
  assert.equal(checkWord("signed_out"), "Signed out");
  assert.equal(checkWord("whatever"), "Not well");
  // The hub's diagnostic of a signed-out git account (health.rs): its item and state as stored.
  const facts = checkFacts([
    ["Item", "git_account:gac_01JQ7Z9X8Y6W5V4T3S2R1Q0P9N"],
    ["State", "signed_out"],
    ["Reason", "the token was revoked"],
    ["Since", "2026-12-01 09:00:00 UTC"],
    ["Next check", "none planned"],
  ]);
  assert.deepEqual(facts, [
    ["State", "Signed out"],
    ["Reason", "The token was revoked"],
    ["Since", "2026-12-01 09:00:00 UTC"],
    ["Next check", "none planned"],
  ]);
  for (const [, v] of facts) assert.ok(!RAW.test(v) && !/_/.test(v), v);
  assert.deepEqual(checkFacts([["Reason", "git_account:gac_01JQ7Z9X8Y6W5V4T3S2R1Q0P9N failed at reads.rs:511"]]), [], "a reason with a key in it is not said");
});

test("Memory's search and ask said plainly: speakers, source tags, search marks", async () => {
  const { askedOf, hitsOf, speakerWord } = await load("settings/memoryWords");
  assert.equal(speakerWord("them"), "Contact");
  assert.equal(speakerWord("owner"), "You");
  assert.equal(speakerWord("agent"), "Agent");
  assert.equal(speakerWord("Moni"), "Moni");
  const hits = hitsOf({
    memories: [{ thread: "t1", at: 1, speaker: "them", snippet: "[Message assistant \u2014 Contact] we picked the [proxy] \u00b7 again", source: { label: "iMessage \u2014 Moni" } }],
    transcripts: [{ thread: "t2", seq: 1, at: 2, who: "owner", snippet: "the [proxy] stays" }],
  });
  assert.deepEqual(hits.map((h) => h.title), ["Contact", "You"]);
  assert.equal(hits[0].snippet, "we picked the proxy, again");
  assert.equal(hits[0].source, "iMessage, Moni");
  assert.equal(hits[1].snippet, "the proxy stays");
  const a = askedOf({ answer: "[Message assistant \u2014 Contact\u2026] We kept the [proxy].", synthesized_by: "snippets", evidence: [{ who: "them", source: "iMessage", at: 1, text: "kept the [proxy]" }] });
  assert.equal(a.answer, "We kept the proxy.");
  assert.equal(a.snippets, true);
  assert.equal(a.why, "");
  const late = askedOf({ answer: "x", synthesized_by: "snippets", synthesis_error: "the answer was not written\nwithin 30 s", evidence: [] });
  assert.equal(late.why, "the answer was not written within 30 s");
  // Why is never cut short: the whole reason, however long.
  const long = "Memory cannot run on claude-code: " + "e".repeat(400);
  assert.equal(askedOf({ answer: "x", synthesis_error: long, evidence: [] }).why, long);
  const emoji = askedOf({ answer: "x", synthesis_error: "😀".repeat(300), evidence: [] }).why;
  assert.equal(Array.from(emoji).length, 300);
  assert.ok(!emoji.endsWith("…"));
  assert.ok(!/[\uD800-\uDBFF](?![\uDC00-\uDFFF])|(?<![\uD800-\uDBFF])[\uDC00-\uDFFF]/.test(emoji), "no half of a character");
  assert.deepEqual(a.evidence.map((e) => [e.who, e.text]), [["Contact", "kept the proxy"]]);
  assert.ok(!("by" in a));
  for (const t of [a.answer, ...hits.flatMap((h) => [h.title, h.snippet, h.source])]) assert.ok(!/[\u00b7\u2014[\]]/.test(t), t);
});

test("Memory's search says Board posts and Wiki pages plainly, in the hub's order", async () => {
  const { hitsOf } = await load("settings/memoryWords");
  // As the hub gives them (registry.rs `BoardHit`, `WikiHit`): each with its `[Board: …]` or `[Wiki: …]` label first.
  const hits = hitsOf({
    board: [
      {
        project: "prj_01JQ7Z9X8Y6W5V4T3S2R1Q0P9N",
        project_name: "Pill",
        channel: "waves/active",
        seq: 442,
        thread_seq: 440,
        handle: "agent",
        at: 3,
        text: "Wave H3 \u2014 the [okapi] scorer \u00b7 shipped",
        snippet: "[Board: waves/active #442 | Project: Pill] Wave H3 \u2014 the [okapi] scorer \u00b7 shipped",
        source: { label: "[Board: waves/active #442 | Project: Pill]" },
        found_by: "words",
      },
      { project: "prj_01JQ7Z9X8Y6W5V4T3S2R1Q0P9N", project_name: "Pill", channel: "ops", seq: 7, handle: "workhorse", at: 2, text: "Deploy queued", snippet: "[Board: ops #7 | Project: Pill] Deploy queued", source: { label: "[Board: ops #7 | Project: Pill]" }, found_by: "recent" },
    ],
    wiki: [
      { project: "prj_01JQ7Z9X8Y6W5V4T3S2R1Q0P9N", project_name: "Pill", slug: "ranking", title: "Ranking \u2014 how", summary: "How Memory ranks", version: 2, updated_at: 1, snippet: "[Wiki: ranking | Project: Pill] The **okapi** scorer \u00b7 decides...", source: { label: "[Wiki: ranking | Project: Pill]" } },
      { project: "prj_01JQ7Z9X8Y6W5V4T3S2R1Q0P9N", project_name: "Pill", slug: "notes", title: "", summary: "Loose notes", version: 1, updated_at: 5, snippet: "", source: { label: "[Wiki: notes | Project: Pill]" } },
    ],
  });
  assert.deepEqual(
    hits.map((h) => [h.title, h.source, h.at]),
    [
      ["Agent", "Pill, Board waves/active #442", 3],
      ["workhorse", "Pill, Board ops #7", 2],
      ["Ranking, how", "Pill, Wiki", 1],
      ["notes", "Pill, Wiki", 5],
    ],
    "the wiki's most relevant page stays first, however old",
  );
  assert.equal(hits[0].snippet, "Wave H3, the okapi scorer, shipped");
  assert.equal(hits[0].full, "Wave H3, the okapi scorer, shipped");
  assert.equal(hits[2].snippet, "The okapi scorer, decides...");
  assert.equal(hits[2].full, "How Memory ranks");
  assert.equal(hits[3].snippet, "Loose notes", "no snippet: its summary");
  assert.equal(new Set(hits.map((h) => h.key)).size, hits.length);
  for (const t of hits.flatMap((h) => [h.title, h.snippet, h.full, h.source])) {
    assert.ok(!/[\u00b7\u2014[\]|]/.test(t), t);
    assert.ok(!/\*\*/.test(t), t);
    assert.ok(!/\bprj_/.test(t), t);
  }
  assert.deepEqual(hitsOf({ board: [], wiki: [] }), []);
});

test("Memory's range: Usage's spans back from now, or two dates on this device's clock, whole days", async () => {
  const { WHENS, WHEN_LABEL, whenArgs } = await load("settings/memoryWords");
  assert.deepEqual(WHENS.map((w) => WHEN_LABEL[w]), ["All", "24h", "7d", "30d", "Dates"]);
  const now = Date.UTC(2026, 11, 7, 15, 0);
  assert.deepEqual(whenArgs("all", "2026-12-01", "2026-12-02", now), {}, "All: no range, whatever dates were picked");
  assert.deepEqual(whenArgs("24h", "", "", now), { after: now - 864e5 });
  assert.deepEqual(whenArgs("7d", "", "", now), { after: now - 7 * 864e5 });
  assert.deepEqual(whenArgs("30d", "", "", now), { after: now - 30 * 864e5 });
  const start = (y, m, d) => new Date(y, m - 1, d).getTime();
  assert.deepEqual(whenArgs("dates", "2026-12-01", "2026-12-03", now), { after: start(2026, 12, 1), before: start(2026, 12, 4) }, "To is a whole day");
  assert.deepEqual(whenArgs("dates", "2026-12-03", "2026-12-01", now), { after: start(2026, 12, 1), before: start(2026, 12, 4) }, "backwards: swapped");
  assert.deepEqual(whenArgs("dates", "2026-12-01", "2026-12-01", now), { after: start(2026, 12, 1), before: start(2026, 12, 2) }, "one day");
  assert.deepEqual(whenArgs("dates", "2026-12-01", "", now), { after: start(2026, 12, 1) });
  assert.deepEqual(whenArgs("dates", "", "2026-12-31", now), { before: start(2027, 1, 1) }, "the year turns");
  assert.deepEqual(whenArgs("dates", "", "", now), {});
  assert.deepEqual(whenArgs("dates", "soon", "12/01/2026", now), {}, "not a date: left open");
});

test("Status: Memory's lag, a Fix on what is wrong opening a template thread; Memory, plugins and Devices", async (t) => {
  // The built-in channel plugins (pill/plugins), as a shipped hub has them: the Lines' list of plugins is never empty,
  // and iMessage comes through three providers.
  const app = await openApp({ plugins: true, signal: t.signal });
  try {
    step("Status: the offline machine has a Fix; Memory said in a word or two");
    await app.run(`document.querySelector('.sft .hm').click()`);
    await app.until(`!!document.querySelector('.hp .hs')`);
    await app.until(`!!document.querySelector('.hp .hs[aria-label=Machines] .hl.bad .hfx')`, 20_000);
    assert.equal(await app.run(`document.querySelector('.hp .hs[aria-label=Machines] .hl.bad .hfx').getAttribute('aria-label')`), "Fix Home server");
    assert.equal(await app.run(`[...document.querySelectorAll('.hp .hl:not(.bad) .hfx')].length`), 0, "a Fix on an item that is well");
    if (await app.run(`!!document.querySelector('.hp .hs[aria-label=Memory]')`)) assert.match(await app.run(`document.querySelector('.hp .hs[aria-label=Memory] .v').textContent`), /^(Up to date|Catching up|Not answering|\d+ (s|min|h)( \d+ min)? behind)$/);
    assert.deepEqual(await app.run(leaks(`document.querySelector('.hp')`)), []);
    const threads = rows(app.hub, "thread").length;
    await app.run(`document.querySelector('.hp .hs[aria-label=Machines] .hl.bad .hfx').click()`);
    await app.until(`!document.querySelector('.hp .hs') && location.hash.endsWith('/new') && document.querySelector('.brc .brk')?.textContent === 'Fix'`, 15_000);
    const chip = await app.run(`document.querySelector('.brc h2').textContent.trim()`);
    assert.match(chip, /Home server/, chip);
    const brief = await app.run(`__pill.briefs.get()`);
    assert.match(brief.instruction, /^Investigate and fix: /, J(brief));
    assert.equal(brief.project, null, "a Home thread");
    // Folded: the textarea stays the member's; the prompt is in the brief, not dumped in the composer.
    assert.equal(await app.run(`document.querySelector('#msg')?.value ?? ''`), "");
    await new Promise((r) => setTimeout(r, 500));
    assert.equal(rows(app.hub, "thread").length, threads, "nothing sent before Start");
    await app.run(`document.querySelector('.brc [aria-label="Remove the brief"]').click()`);

    step("Settings, Memory: the index live, the model on auto, no folder on a machine");
    await part(app, "Memory");
    // Memory's page (7.12, Settings 5): the section "Index" in rows, the model's row, and Search memory a page of its own.
    const memRow = (name) => `[...${PART}.querySelectorAll('.us-rows > li')].find((li) => li.querySelector('.us-row-n')?.textContent.trim() === ${J(name)})`;
    await app.until(`!!${PART}.querySelector('.mmix') && !!${memRow("Memory model")} && !!${memRow("Search memory")}`);
    assert.match(await app.run(`${PART}.querySelector('.mmix .us-row-v')?.textContent ?? ''`), /^(Checking|Up to date|Indexing.*|Not answering|\d+ .* behind)$/);
    await app.until(`!!${memRow("Indexed")}`, 15_000);
    const indexRows = await app.run(`[...${PART}.querySelectorAll('.mmix .us-row-n')].map((d) => d.textContent.trim())`);
    assert.deepEqual(indexRows.slice(0, 2), ["Status", "Indexed"], J(indexRows));
    assert.deepEqual(indexRows.slice(2).filter((n) => !["Waiting", "Not read"].includes(n)), [], J(indexRows));
    await app.until(`/^Auto uses /.test(${memRow("Memory model")}?.querySelector('.us-row-s')?.textContent ?? '')`, 15_000);
    assert.doesNotMatch(await app.run(`${PART}.textContent`), /folder on a machine/i);

    step("Search memory: the hub's own search, then Ask");
    await part(app, "Search memory");
    await app.until(`!!${PART}.querySelector('.mmq .mmqf')`);
    await app.run(type(`${PART}.querySelector('.mmqf input')`, "proxy"));
    await app.run(`${PART}.querySelector('.mmqf button[type=submit]').click()`);
    await app.until(`!!${PART}.querySelector('.mmhl') || ${PART}.querySelector('.mmq .nil')?.textContent === 'Nothing found'`, 20_000);
    assert.equal(await app.run(`${PART}.querySelector('.mmq .why')?.textContent ?? ''`), "", "a search refused");
    step("Search memory by when: each pick searches again at once, with that pick's range");
    const whens = `[...${PART}.querySelectorAll('.mmqw [data-slot=segmented-control-item]')]`;
    assert.deepEqual(await app.run(`${whens}.map((b) => b.textContent.trim())`), ["All", "24h", "7d", "30d", "Dates"]);
    assert.equal(await app.run(`${PART}.querySelectorAll('.mmqd').length`), 0, "no dates until Dates");
    // Every read the page asks, with its arguments as sent.
    await app.run(`(() => { const c = __pill.the(); if (c.__reads) return; const orig = c.read.bind(c); c.__reads = []; c.read = (name, args) => (c.__reads.push([name, JSON.parse(JSON.stringify(args ?? {}))]), orig(name, args)); })()`);
    const searched = () => app.run(`__pill.the().__reads.filter(([n]) => n === 'recall.search').map(([, a]) => a)`);
    const next = async (had) => {
      await app.until(`__pill.the().__reads.filter(([n]) => n === 'recall.search').length > ${had}`, 10_000);
      await app.until(`!${PART}.querySelector('.mmqb') && (!!${PART}.querySelector('.mmhl') || ${PART}.querySelector('.mmq .nil')?.textContent === 'Nothing found')`, 20_000);
      assert.equal(await app.run(`${PART}.querySelector('.mmq .why')?.textContent ?? ''`), "", "a search by when refused");
      return (await searched()).at(-1);
    };
    const DAY = 864e5;
    const near = (after, back) => assert.ok(Math.abs(Date.now() - back - after) < 120_000, `after ${after} is not ${back / DAY} days back`);
    let had = (await searched()).length;
    await app.run(`${whens}.find((b) => b.textContent.trim() === '7d').click()`);
    let sent = await next(had++);
    assert.equal(sent.query, "proxy");
    near(sent.after, 7 * DAY);
    assert.equal(sent.before, undefined);
    await app.run(`${whens}.find((b) => b.textContent.trim() === '30d').click()`);
    sent = await next(had++);
    near(sent.after, 30 * DAY);
    // Two picks in a row while the first is still running: only the last one's results are kept, and it is sent.
    await app.run(`(() => { const w = ${whens}; w.find((b) => b.textContent.trim() === '24h').click(); w.find((b) => b.textContent.trim() === '7d').click(); })()`);
    sent = await next(had + 1);
    had = (await searched()).length;
    near(sent.after, 7 * DAY);
    await app.run(`${whens}.find((b) => b.textContent.trim() === 'Dates').click()`);
    await app.until(`${PART}.querySelectorAll('.mmqd input[type=date]').length === 2`);
    sent = await next(had++);
    assert.deepEqual([sent.after, sent.before], [undefined, undefined], "Dates with none picked: no range");
    assert.deepEqual(await app.run(`[...${PART}.querySelectorAll('.mmqd .kl')].map((k) => k.textContent)`), ["From", "To"]);
    const pick = (n, day) => `(() => { const i = ${PART}.querySelectorAll('.mmqd input')[${n}]; Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(i, '${day}'); i.dispatchEvent(new Event('change', { bubbles: true })); })()`;
    const start = (y, m, d) => app.run(`new Date(${y}, ${m - 1}, ${d}).getTime()`);
    await app.run(pick(0, "2020-01-01"));
    sent = await next(had++);
    assert.deepEqual([sent.after, sent.before], [await start(2020, 1, 1), undefined], "From sent as picked");
    await app.run(pick(1, "2020-01-31"));
    sent = await next(had++);
    assert.deepEqual([sent.after, sent.before], [await start(2020, 1, 1), await start(2020, 2, 1)], "To sent as picked, a whole day");
    await app.run(`${whens}.find((b) => b.textContent.trim() === 'All').click()`);
    sent = await next(had++);
    assert.deepEqual([sent.after, sent.before], [undefined, undefined], "All: no range");
    await app.run(`[...${PART}.querySelectorAll('.mmq [data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === 'Ask').click()`);
    await app.until(`${PART}.querySelector('.mmqf button[type=submit]')?.textContent === 'Ask'`);
    await app.run(type(`${PART}.querySelector('.mmqf input')`, "What did we decide about the proxy?"));
    await app.run(`${PART}.querySelector('.mmqf button[type=submit]').click()`);
    await app.until(`!!${PART}.querySelector('.mman') || !!${PART}.querySelector('.mmq .why')`, 30_000);
    assert.equal(await app.run(`${PART}.querySelector('.mmq .why')?.textContent ?? ''`), "", "an ask refused");
    assert.deepEqual(await app.run(leaks(PART)), []);

    step("Assistant: one entry a service and provider, Attach a plugin checked by the hub");
    // The channel plugins have no list of their own on the Assistant's Lines since #14612: a channel's service is
    // picked in "Add a channel" (the wizard's step 1, UNIFIED_SPEC 7.7), where "Attach a plugin" opens the shipped
    // form in the page's place.
    const LINES = `document.querySelector('.asx .alp')`;
    await app.run(`__pill.go({ project: null, screen: { kind: "assistant", tab: "lines" } })`);
    await app.until(`!!${LINES} && !!${button(LINES, "Add a channel")}`, 15_000);
    await app.run(click(LINES, "Add a channel"));
    // The services, drawn once the hub's catalog answers (`channels.catalog`): read then.
    const SERVICES = `[...(${CHOOSE}?.querySelectorAll('.uw-rows .u-row') ?? [])].filter((r) => !r.closest('.uw-more-plugins'))`;
    await app.until(`${SERVICES}.length > 0`, 20_000);
    // One entry a service: a service two plugins offer is one row ("iMessage", "Through Linq, Photon or Sendblue")
    // that opens its providers, each named by its own (`who(e)` in assistant/setup/setupWords.ts), so no two entries
    // are named alike.
    const names = await app.run(`${SERVICES}.map((r) => r.querySelector('.u-row-n').textContent.trim())`);
    assert.ok(names.length > 0, "the plugins are listed");
    assert.equal(new Set(names).size, names.length, `the same service twice: ${J(names)}`);
    assert.ok(names.includes("iMessage"), `iMessage among the services: ${J(names)}`);
    // The built-in iMessage providers (Sendblue, Linq, Photon) share the service: each named by itself; a plugin for it
    // that names no provider, by the service alone.
    await app.run(`${SERVICES}.find((r) => r.querySelector('.u-row-n').textContent.trim() === 'iMessage').click()`);
    await app.until(`${CHOOSE}?.querySelector('.uw-prov-top h3')?.textContent === 'Choose how iMessage connects'`, 15_000);
    const providers = await app.run(`[...${CHOOSE}.querySelectorAll('.uw-prov h4')].map((h) => h.textContent.trim())`);
    assert.equal(new Set(providers).size, providers.length, `a provider twice: ${J(providers)}`);
    assert.ok(providers.filter((n) => n !== "iMessage").length >= 3, `iMessage by each of its providers: ${J(providers)}`);
    assert.ok(providers.every((n) => n && !n.includes("(")), `each provider by its own name: ${J(providers)}`);
    await app.run(click(CHOOSE, "Other channels"));
    await app.until(`!!${CHOOSE}?.querySelector('.uw-more-plugins')`, 15_000);
    await app.run(`[...${CHOOSE}.querySelectorAll('.uw-more-plugins .u-row')].find((r) => r.querySelector('.u-row-n')?.textContent.trim() === 'Attach a plugin').click()`);
    await app.until(`!!${DRAWER}?.querySelector('form.apf')`);
    assert.equal(await app.run(`!!${DRAWER}.querySelector('form.apf [role=switch]')`), false, "no heavy jobs on a channel");
    // Another folder, when the hub found plugins to pick from.
    await app.until(`!!${DRAWER}.querySelector('form.apf input')`);
    await app.run(`${DRAWER}.querySelector('form.apf input[type=radio][value=""]')?.click()`);
    await app.until(`!!${DRAWER}.querySelector('form.apf input:not([type=radio])')`);
    await app.run(type(`${DRAWER}.querySelector('form.apf input:not([type=radio])')`, "relative/path"));
    await app.run(click(DRAWER, "Validate"));
    await app.until(`!!${DRAWER}.querySelector('.apc li.bad')`, 30_000);
    assert.equal(await app.run(`${button(DRAWER, "Attach")}.disabled`), true);
    assert.deepEqual(await app.run(leaks(DRAWER)), []);
    // Cancel goes back to the wizard's step 1, its Attach a plugin row there again.
    await app.run(click(DRAWER, "Cancel"));
    await app.until(`!${DRAWER} && !!${CHOOSE}?.querySelector('.uw-more-plugins')`);

    step("Places, Connection: the relay off with its state");
    // The relay moved from Devices to Places' Connection page (R13, `RelayControl`), the way a screen reaches the hub.
    await connection(app);
    await app.until(`!!${PART}.querySelector('.rly .rlys')`);
    await app.until(`${PART}.querySelector('.rly .rlys')?.textContent.trim() === 'Off'`, 15_000);
    assert.doesNotMatch(await app.run(`${PART}.textContent`), /Is it on this hub's computer/);
    assert.deepEqual(await app.run(leaks(PART)), []);

    step("Devices: Pair a device by the way its link goes");
    await part(app, "Devices");
    await part(app, "Pair a device");
    // "Pair through": the app's one select (ruling 41), each way by its name; one that cannot carry a link yet says why.
    const VIA = `${PART}.querySelector('.u-set-choice select')`;
    const LINK = `(${PART}.querySelector('.u-set-link .u-code code')?.textContent ?? '')`;
    const via = (value) => `(() => { const s = ${VIA}; s.value = ${J(value)}; s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()`;
    await app.until(`!!${VIA}`);
    assert.deepEqual(await app.run(`[...${VIA}.options].map((o) => o.textContent.split(',')[0].trim())`), ["pill.link", "Tailscale", "Your address", "Local network"]);
    assert.doesNotMatch(await app.run(`${PART}.textContent`), /Is it on this hub's computer/);
    // On a tailnet: the tailnet's link at once.
    await app.until(`!!${PART}.querySelector('.u-set-link .u-set-qr svg') && ${LINK}.startsWith('https://test.tailnet.ts.net/#k=')`, 15_000);
    step("pill.link while the relay is off: what turns it on, then its link once on");
    await app.run(via("relay"));
    await app.until(`!!${PART}.querySelector('.u-set-lack[data-via=relay]')`);
    assert.match(await app.run(`${PART}.querySelector('.u-set-lack[data-via=relay]').textContent`), /Turn on the pill\.link relay/);
    if (ws(app.hub).connection?.relay?.available) {
      await app.run(click(`${PART}.querySelector('.u-set-lack[data-via=relay]')`, "Turn on relay"));
      assert.ok(await settle(() => ws(app.hub).connection?.relay?.on === true), J(ws(app.hub).connection));
      await app.until(`${LINK}.includes('/pair/')`, 20_000);
      assert.match(await app.run(LINK), /^https:\/\/pill\.link\/pair\/[a-z2-7]{32}#k=[A-Za-z0-9_-]{43}&t=pd_/);
      step("a relay of the owner's own: the pill.link link made again for it at once, and back");
      const first = await app.run(LINK);
      execFileSync(HUB, ["cmd", "workspace.set_connection", J({ relay_url: "https://relay.example.com" }), "--data", app.hub]);
      await app.until(`${LINK}.startsWith('https://relay.example.com/pair/')`, 20_000);
      execFileSync(HUB, ["cmd", "workspace.set_connection", J({ relay_url: "" }), "--data", app.hub]);
      await app.until(`${LINK}.startsWith('https://pill.link/pair/') && ${LINK} !== ${J(first)}`, 20_000);
      step("the relay's state where it is turned off: Places, Connection");
      await connection(app);
      await app.until(`['Connecting', 'Reconnecting', "Can't reach", 'Connected'].includes(${PART}.querySelector('.rly .rlys .num')?.textContent.trim())`, 15_000);
      await app.run(`${PART}.querySelector('.rly .rlyh [role=switch]').click()`);
      assert.ok(await settle(() => ws(app.hub).connection?.relay?.on === false), "turned off again");
      await part(app, "Devices");
      await part(app, "Pair a device");
      await app.until(`!!${VIA}`);
    }
    await app.run(via("local"));

    await app.until(`!!${PART}.querySelector('.u-set-link .u-set-qr svg') && /#k=hpk_/.test(${LINK})`, 15_000);
    assert.deepEqual(await app.run(leaks(PART)), []);

    step("a pill.link link after its redirect (?relay=&hub=#k=&t=): paired through the relay it names, never refused as incomplete");
    {
      const { k, hub } = relayHub();
      // A relay on this machine that answers nothing: the link is read whole, confirmed (it is not pill.link) and
      // tried, so the relay is not reached. The address lost the link as it was read; Retry keeps it in memory.
      const safe = await app.page(`http://127.0.0.1:${app.port}/?relay=${encodeURIComponent("http://127.0.0.1:1")}&hub=${hub}&keep=1#k=${k}&t=pd_x`);
      try {
        await safe.until(`!!document.querySelector('.gate [data-relay-confirm]')`, 30_000);
        assert.equal(await safe.run(`location.search + location.hash`), "?keep=1", "the link leaves the address at once");
        await safe.until(CONNECT);
        await safe.until(`!!document.querySelector('#si-e')`, 30_000);
        assert.equal(await safe.run(`document.querySelector('#si-e').textContent`), "No answer");
        assert.equal(await safe.run(`localStorage.getItem('pill.hub')`), null);
        assert.equal(await safe.run(`location.search + location.hash`), "?keep=1", "never put back for Retry");
      } finally {
        await safe.close();
      }
      // A relay named over plain http elsewhere: never dialled, the link refused, and the address left clean.
      const unsafe = await app.page(`http://127.0.0.1:${app.port}/?relay=${encodeURIComponent("http://evil.example")}&hub=${hub}&keep=1#k=${k}&t=pd_x`);
      try {
        // Its first sentence as a heading, for a moment; then all of it on the sign-in page, which is where it ends.
        await unsafe.until(`document.querySelector('.gate form #si-e')?.textContent === "Part of the link is missing. Copy it again."`, 30_000);
        assert.equal(await unsafe.run(`location.search + location.hash`), "?keep=1");
      } finally {
        await unsafe.close();
      }
    }

    step("390 and Paper: nothing clipped or leaking in Memory and Devices");
    for (const mode of ["paper", "ink"]) {
      await app.send("Emulation.setDeviceMetricsOverride", { width: 390, height: 844, deviceScaleFactor: 2, mobile: true });
      await app.send("Page.navigate", { url: `http://127.0.0.1:${app.port}/${mode === "paper" ? "?mode=paper" : ""}#/` });
      await app.until(`typeof __pill !== 'undefined' && document.documentElement.dataset.mode === ${J(mode)}`, 30_000);
      for (const name of ["Memory", "Devices"]) {
        await part(app, name);
        await new Promise((r) => setTimeout(r, 600));
        const o = await app.run(`(() => { const d = document.documentElement; const db = ${PART}?.querySelector(':scope > .u-body'); return { doc: d.scrollWidth - d.clientWidth, db: db ? db.scrollWidth - db.clientWidth : null }; })()`);
        assert.ok(o.db !== null, `${name} at 390 (${mode}): no page body`);
        assert.ok(o.doc <= 1 && o.db <= 1, `${name} at 390 (${mode}) scrolls sideways: ${J(o)}`);
        assert.deepEqual(await app.run(leaks(PART)), [], `${name} at 390 (${mode})`);
      }
    }
  } finally {
    await app.close();
  }
});
