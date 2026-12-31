// NI-W1, the Web Deploy Release Card's pure rules and wiring (waves/active #51886): a `web_deploy` snapshot read
// fail-closed (the five providers only, their own names, a public `https://` address and nothing else, bounded
// warnings), the card's words (no sentence, no mid-dot), Compare's ledger, the card head's word, and the wiring across
// the thread, Inbox's pre-flight and the device's outbox. No page: web-deploy-release-browser.test.mjs draws it, and
// web-deploy-live-shots.mjs shoots it in the real app on a real hub.

import { test, describe } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { load } from "./ts.mjs";
import { asEnglish } from "./i18n-english.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const SRC = resolve(HERE, "../src");
const LAB = resolve(HERE, "fixtures/web-deploy-release-lab");
const source = (rel) => asEnglish(readFileSync(resolve(SRC, rel), "utf8"), { tr: "" });
/** A file's source without its comments. */
const code = (rel) => source(rel).replace(/\/\*[\s\S]*?\*\//g, "").replace(/(^|[^:"'`\\])\/\/[^\n]*/g, "$1");
const fixture = (name) => JSON.parse(asEnglish(readFileSync(resolve(LAB, `${name}.json`), "utf8"), { tr: "" }));
/**
 * A top-level test module's opening lines: `#[cfg(test)]`, or an `all(…)` with `test` itself among its arguments (never
 * `not(test)`, nor a feature named "test"), then any attributes, `//` comments and blank lines, then its `mod`.
 */
const TEST_MOD =
  /^#\[cfg\((?:test|all\((?:(?:[^()\n]|\([^()\n]*\))*,\s*)?test\s*(?:,[^\n]*)?\))\)\][ \t]*(?:\/\/[^\r\n]*)?\r?\n(?:[ \t]*(?:(?:#\[|\/\/)[^\r\n]*)?\r?\n)*(?:pub(?:\([^)]*\))?\s+)?mod\s+/m;
/** Rust up to its test module. Not up to its first `#[cfg(test)]`: that may be one import, with shipped code after it. */
const shippedRustSource = (src) => src.split(TEST_MOD, 1)[0];
const shippedRust = (path) => shippedRustSource(readFileSync(path, "utf8"));

const R = await load("deliverables/release/releaseTypes");
const P = await load("thread/deliverablePlacement");
const PF = await load("asks/preflightApproval");
const D = await load("../../sync/src/disk");
const A = await load("deliverables/release/webDeployApi", { "../../sync": "const send = () => ({ answer: Promise.resolve({ ok: true, output: {} }) }); const status = () => globalThis.__wdStatus;", "./sync": "const status = () => globalThis.__wdStatus;" });

const PREVIEW = fixture("vercel-preview-r1");
const PROD = fixture("vercel-prod-r2");
const ROLLED = fixture("vercel-rolled-r3");
const APPDROP = JSON.parse(readFileSync(resolve(HERE, "fixtures/appdrop-release-lab/ios-r2.json"), "utf8"));

describe("the snapshot, read fail-closed", () => {
  test("a whole Vercel preview reads as itself, the card's own provider name", () => {
    const r = R.parseReleasePayload(PREVIEW);
    assert.ok(r);
    assert.equal(r.kind, "web_deploy");
    assert.equal(r.provider, "vercel");
    assert.equal(r.provider_name, "Vercel");
    assert.equal(r.environment, "preview");
    assert.equal(r.status, "ready");
    assert.equal(r.revision, 1);
    assert.equal(r.can_promote, true);
    assert.equal(r.can_rollback, false);
    assert.equal(r.commit, "6386e62a91b0c4d2f1e9a7b3c5d8e0f1a2b3c4d5");
    assert.deepEqual(R.parseReleasePayload(JSON.stringify(PREVIEW)), r);
    assert.deepEqual(R.parseReleasePayload(new TextEncoder().encode(JSON.stringify(PREVIEW))), r);
  });

  test("each of the five providers reads, its name the card's own whatever the snapshot said", () => {
    const names = { vercel: "Vercel", cloudflare: "Cloudflare", netlify: "Netlify", railway: "Railway", flyctl: "Fly.io" };
    for (const [provider, name] of Object.entries(names)) {
      const r = R.parseReleasePayload({ ...PREVIEW, provider, provider_name: "Evil Corp" });
      assert.ok(r, provider);
      assert.equal(r.provider_name, name);
      assert.ok(R.isWebDeployProvider(provider));
    }
    for (const provider of ["appdrop", "heroku", "aws", "VERCEL", "", null, 7]) assert.equal(R.parseReleasePayload({ ...PREVIEW, provider }), null, String(provider));
  });

  test("an address that is not a public https one is no card: scheme, credentials, loopback, private, metadata, controls, length", () => {
    for (const url of [
      "http://pill-site.vercel.app",
      "javascript:alert(1)",
      "data:text/html,hi",
      "https://user:pass@pill-site.vercel.app",
      "https://user@pill-site.vercel.app",
      "https://localhost/",
      "https://app.localhost/",
      "https://printer.local/",
      "https://metadata.google.internal/",
      "https://intranet/",
      "https://127.0.0.1/",
      "https://127.1/",
      "https://0x7f.0.0.1/",
      "https://2130706433/",
      "https://10.0.0.8/",
      "https://172.20.1.1/",
      "https://192.168.1.10/",
      "https://169.254.169.254/latest/meta-data/",
      "https://100.100.100.200/",
      "https://0.0.0.0/",
      "https://[::1]/",
      "https://[::]/",
      "https://[fd00:ec2::254]/",
      "https://[fe80::1]/",
      "https://[::ffff:127.0.0.1]/",
      "https://[::ffff:a9fe:a9fe]/",
      "https://pill-site.vercel.app/\u0000x",
      "https://pill-site.vercel.app/ x",
      "https://pill-site.vercel.app\\@evil.example",
      "https://pill-site.vercel.app/\u2028",
      " https://pill-site.vercel.app",
      `https://pill-site.vercel.app/${"a".repeat(2048)}`,
      "",
      null,
      42,
    ]) {
      assert.equal(R.parseReleasePayload({ ...PREVIEW, url }), null, String(url).slice(0, 80));
      assert.equal(R.safeDeployUrl(url), null, String(url).slice(0, 80));
    }
    for (const url of ["https://pill-site.vercel.app", "https://pill-site-git-main.vercel.app/path?x=1", "https://pill.dev", "https://0xcafe-app.pill.dev/"]) assert.equal(R.safeDeployUrl(url), url, url);
    // As the hub: an IP literal is never a deploy's address, public or not, nor one with an invisible format mark.
    for (const url of ["https://8.8.8.8/", "https://[2606:4700::1111]/", "https://2130706433/", "https://pill\u200b.dev/"]) assert.equal(R.safeDeployUrl(url), null, url);
  });

  test("a previous deploy's bad address is dropped alone; ids, branches and commits are held to their shapes", () => {
    const r = R.parseReleasePayload({ ...PROD, previous_healthy_url: "https://169.254.169.254/", branch: "-rf", commit: "xyz", target_domain: "Not A Domain", profile: "../etc" });
    assert.ok(r);
    assert.equal(r.previous_healthy_url, null);
    assert.equal(r.previous_healthy_deploy_id, PROD.previous_healthy_deploy_id);
    assert.equal(r.branch, null);
    assert.equal(r.commit, null);
    assert.equal(r.target_domain, null);
    assert.equal(r.profile, null);
    assert.equal(R.parseReleasePayload({ ...PROD, branch: "feat/a..b" }).branch, null);
    assert.equal(R.parseReleasePayload({ ...PROD, commit: "ABCDEF1" }).commit, "abcdef1");
    assert.equal(R.parseReleasePayload({ ...PROD, target_domain: "PILL.dev" }).target_domain, "pill.dev");
    for (const deploy_id of ["", "../x", "a b", "a".repeat(129), "<script>", null]) assert.equal(R.parseReleasePayload({ ...PROD, deploy_id }), null, String(deploy_id));
  });

  test("an environment, a status, a name or a revision that does not hold is no card", () => {
    assert.equal(R.parseReleasePayload({ ...PREVIEW, schema: 2 }), null);
    assert.equal(R.parseReleasePayload({ ...PREVIEW, environment: "dev" }), null);
    assert.equal(R.parseReleasePayload({ ...PREVIEW, status: "error" }), null);
    assert.equal(R.parseReleasePayload({ ...PREVIEW, name: "  " }), null);
    assert.equal(R.parseReleasePayload({ ...PREVIEW, revision: 0 }), null);
    assert.equal(R.parseReleasePayload({ ...PREVIEW, revision: 1.5 }), null);
    assert.equal(R.parseReleasePayload({ ...PREVIEW, kind: "app_build" }), null, "an app build's reading, never a deploy's fields");
  });

  test("warnings: at most 8, each one line of at most 300 characters", () => {
    const r = R.parseReleasePayload({ ...PREVIEW, warnings: [...Array(12)].map((_, i) => `w${i}\u0007 ${"x".repeat(400)}`) });
    assert.equal(r.warnings.length, 8);
    for (const w of r.warnings) {
      assert.ok([...w].length <= 300);
      assert.ok(!/[\u0000-\u001f]/.test(w));
    }
    assert.deepEqual(R.parseReleasePayload({ ...PREVIEW, warnings: "nope" }).warnings, []);
  });

  test("Promote holds only for a ready deploy that is not production; Roll back only with a previous healthy deploy", () => {
    assert.equal(R.parseReleasePayload({ ...PREVIEW, status: "building" }).can_promote, false);
    assert.equal(R.parseReleasePayload({ ...PREVIEW, environment: "production" }).can_promote, false);
    assert.equal(R.parseReleasePayload({ ...PREVIEW, can_promote: "yes" }).can_promote, false);
    assert.equal(R.parseReleasePayload(PROD).can_rollback, true);
    assert.equal(R.parseReleasePayload({ ...PROD, previous_healthy_deploy_id: null }).can_rollback, false);
    assert.equal(R.parseReleasePayload({ ...PROD, previous_healthy_deploy_id: PROD.deploy_id }).can_rollback, false);
    assert.equal(R.parseReleasePayload(ROLLED).can_rollback, false);
    assert.ok(R.offersPromote(R.parseReleasePayload(PREVIEW)));
    assert.ok(R.offersRollback(R.parseReleasePayload(PROD)));
  });

  test("an AppDrop build still reads as it did", () => {
    const r = R.parseReleasePayload(APPDROP);
    assert.equal(r.kind, "app_build");
    assert.equal(r.share_url, "https://appdrop.app/d/k7Qm2xLp9a");
    assert.equal(R.parseReleasePayload({ ...APPDROP, kind: "web_deploy" }), null);
  });
});

describe("the card's words", () => {
  test("labels: environment, status, badge, commit, duration, address, rollback target", () => {
    assert.deepEqual(["production", "preview", "staging"].map(R.webDeployEnvLabel), ["Prod", "Preview", "Staging"]);
    assert.deepEqual(["ready", "building", "queued", "failed", "canceled", "rolled_back"].map(R.webDeployStatusLabel), ["Ready", "Building", "Queued", "Failed", "Canceled", "Rolled back"]);
    assert.equal(R.deployBadgeLabel(3), "Deploy #3");
    assert.equal(R.shortCommit("6386e62a91b0"), "6386e62");
    assert.equal(R.shortCommit(null), "");
    assert.deepEqual([0, 400, 42_000, 65_000, 3_725_000, null, -1].map(R.formatDeployDuration), ["0s", "0s", "42s", "1m 05s", "1h 02m", "", ""]);
    assert.equal(R.urlLabel("https://pill-site.vercel.app/"), "pill-site.vercel.app");
    assert.equal(R.rollbackTargetLabel(R.parseReleasePayload(PROD)), "1f0e9d8");
    assert.equal(R.rollbackTargetLabel({ previous_healthy_commit: null, previous_healthy_deploy_id: "dpl_7hY2kQ9vR4mN8pL3xW6t" }), "dpl_7hY2kQ9vR4m…");
  });

  test("Compare's ledger: Environment, Status, Domain, URL, Branch, Commit, Revision, Warnings; what moved marked", () => {
    const d = R.webDeployDeltas(R.parseReleasePayload(PREVIEW), R.parseReleasePayload(PROD));
    assert.deepEqual(
      d.map((x) => x.key),
      ["environment", "status", "domain", "url", "branch", "commit", "revision", "warnings"],
    );
    const by = Object.fromEntries(d.map((x) => [x.key, x]));
    assert.deepEqual([by.environment.before, by.environment.after, by.environment.changed], ["Preview", "Prod", true]);
    assert.equal(by.status.changed, false);
    assert.deepEqual([by.revision.before, by.revision.after], ["Deploy #1", "Deploy #2"]);
    assert.equal(by.commit.changed, false);
    const back = R.webDeployDeltas(R.parseReleasePayload(PROD), R.parseReleasePayload(ROLLED));
    assert.deepEqual(back.find((x) => x.key === "status"), { key: "status", label: "Status", before: "Ready", after: "Rolled back", changed: true });
  });

  test("no mid-dot, status dot or orange anywhere in the release files or the lab's snapshots", () => {
    const dir = resolve(SRC, "deliverables/release");
    for (const f of readdirSync(dir)) {
      const t = asEnglish(readFileSync(resolve(dir, f), "utf8"), { tr: "" });
      assert.ok(!t.includes("\u00b7"), `${f}: a mid-dot`);
      assert.ok(!/orange|#(?:ff8c00|ffa500|ff7a00|f97316|fb923c|ea580c|f38020|faae40)\b/i.test(t), `${f}: orange`);
    }
    for (const f of readdirSync(LAB).filter((f) => f.endsWith(".json"))) assert.ok(!asEnglish(readFileSync(resolve(LAB, f), "utf8"), { tr: "" }).includes("\u00b7"), f);
  });

  test("the card's sheet: pill controls, tone steps, no box outline, ring or shadow at rest, a light QR plate", () => {
    const css = source("deliverables/release/web-deploy-card.css").replace(/\/\*[\s\S]*?\*\//g, "");
    assert.ok(!/box-shadow/.test(css), "no shadow and no inset ring");
    assert.ok(!/(^|[;{])\s*border(-(top|right|bottom|left))?\s*:\s*[^;}]*\b1px\b/m.test(css), "no 1px border");
    assert.ok(!/outline\s*:/.test(css) && !/:focus/.test(css), "no focus ring of its own");
    assert.match(css, /\.wdc-pill\{[^}]*border-radius:var\(--u-r-pill\)/);
    assert.match(css, /\.wdc-url\{[^}]*border-radius:var\(--u-r-pill\)/);
    assert.match(css, /\.wdc-qr\{[^}]*background:#f4f4f1/);
    assert.match(css, /@media \(pointer:coarse\)\{\s*\.wdc \.u-btn\{min-height:44px;min-width:44px\}/);
    // The QR code's own colours (qr.ts): the plate and the modules, at least 15:1 in Dark and Light alike.
    const lum = (hex) => {
      const c = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
      return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    };
    const qr = source("qr.ts");
    const plate = /<rect [^>]*fill="(#[0-9A-Fa-f]{6})"/.exec(qr)?.[1];
    const dark = /<path [^>]*fill="(#[0-9A-Fa-f]{6})"/.exec(qr)?.[1];
    assert.ok(plate && dark);
    assert.ok((lum(plate) + 0.05) / (lum(dark) + 0.05) >= 15, `${plate} on ${dark}`);
    assert.equal(plate.toLowerCase(), "#f4f4f1");
  });
});

describe("the wiring", () => {
  test("the card head says Web deploy for the five hosts, App build for AppDrop; the old word stays exported", () => {
    const card = code("thread/DeliverableCard.tsx");
    assert.match(card, /export const RELEASE_CARD_WORD = "App build";/);
    assert.match(card, /export function releaseCardWord\(d: \{ source\?: \{ kind\?: string; provider\?: string \} \| null \}\): string \{\s*return isWebDeploySource\(d\.source\) \? "Web deploy" : "App build";/);
    assert.match(card, /fallback=\{<span class="dlc-name">\{releaseCardWord\(props\.deliverable\)\}<\/span>\}/);
    assert.equal(R.WEB_DEPLOY_CARD_WORD, "Web deploy");
    for (const provider of ["vercel", "cloudflare", "netlify", "railway", "flyctl"]) assert.ok(R.isWebDeploySource({ kind: "provider", provider }), provider);
    assert.ok(!R.isWebDeploySource({ kind: "provider", provider: "appdrop" }));
    assert.ok(!R.isWebDeploySource({ kind: "artifact", provider: "vercel" }));
    assert.ok(!R.isWebDeploySource(null));
    assert.match(code("asks/NoticeView.tsx"), /\{release\(\) \? releaseCardWord\(loaded\(\)\?\.deliverable \?\? \{\}\) : p\(\)\.name\}/, "Inbox's notice card says what the release is (Web deploy or App build)");
  });

  test("a deploy run by integration_exec anchors its card to the turn that ran it, by tool id or label", () => {
    const w = (toolId, text) => P.writesDeliverable({ kind: "action", toolId, text });
    assert.ok(w("integration_exec"));
    assert.ok(w("mcp__pill__integration_exec"));
    assert.ok(w("mcp:pill:integration_exec"));
    assert.ok(w(undefined, "Used an integration"));
    assert.ok(!w("integration_catalog") && !w("integration_exec_status"));
    assert.ok(w("integration_appdrop_publish") && w("mcp__pill__deliverable_register"), "the others still");
  });

  test("Inbox's pre-flight names a release as Release", () => {
    assert.equal(PF.mimeWord("application/vnd.pill.release+json"), "Release");
    assert.equal(PF.mimeWord("application/pdf"), "PDF");
  });

  test("Promote and Roll back are sent from memory, never kept in the outbox for a replay", () => {
    for (const name of ["integration.web_deploy_promote_ask", "integration.web_deploy_rollback"]) assert.ok(D.keptOffDevice(name, { deliverable: "dlv_1" }), name);
    assert.equal(A.PROMOTE_ASK_COMMAND, "integration.web_deploy_promote_ask");
    assert.equal(A.ROLLBACK_COMMAND, "integration.web_deploy_rollback");
  });

  test("the raised ask's id is read only when it is an ask's", () => {
    assert.equal(A.raisedAskId({ kind: "raised", ask: { id: "ask_01MAFA48M40DVG5MNW0KQVKYTF" } }), "ask_01MAFA48M40DVG5MNW0KQVKYTF");
    assert.equal(A.raisedAskId({ kind: "raised", ask: { id: "javascript:x" } }), null);
    assert.equal(A.raisedAskId({}), null);
    assert.equal(A.raisedAskId(null), null);
  });

  test("the adapter draws a web deploy with its own card and ledger, its stylesheet its own", () => {
    const a = code("deliverables/release/ReleaseAdapter.tsx");
    assert.match(a, /import "\.\/web-deploy-card\.css";/);
    assert.match(a, /<Show when=\{webDeployOf\(now\(\)\)\}>/);
    assert.match(a, /<Show when=\{props\.compareWith \? webDeployOf\(before\(\)\) : null\}>\{\(earlier\) => <WebDeployDeltaLedger before=\{earlier\(\)\} after=\{deploy\(\)\} \/>\}<\/Show>/);
    assert.match(a, /superseded=\{liveLink\(deploy\(\)\.revision\)\.superseded\}/);
    assert.ok(!source("deliverables/release/release-card.css").includes("wdc"), "release-card.css untouched by the web deploy card");
  });

  test("the card's actions: head only, never in Compare; Promote raises the ask, Roll back confirms first", () => {
    const c = code("deliverables/release/WebDeployCard.tsx");
    assert.match(c, /const acts = \(\) => !props\.superseded && props\.placement !== "compare" && \(props\.actions \?\? hubSupportsWebDeployActions\(\)\);/);
    assert.match(c, /Promote to Prod/);
    assert.match(c, /Pre-flight in Inbox/);
    assert.match(c, /Open in Inbox/);
    assert.match(c, /const openLeads = \(\) => !props\.superseded && props\.placement !== "compare" && !offers\.promote\(\) && !confirming\(rollback\(\)\);/, "one solid button a card");
    assert.match(c, /Confirm rollback/);
    assert.match(c, /onClick=\{\(\) => setRollback\(\{ s: "confirm" \}\)\}/, "Roll back opens the confirm, never rolls back at once");
    for (const m of c.matchAll(/<a\b[^>]*>/g)) {
      assert.match(m[0], /target="_blank"/);
      assert.match(m[0], /rel="noopener noreferrer"/);
      assert.match(m[0], /draggable="false"/);
    }
    assert.match(c, /try \{\s*return qrSvg\(url, \{ ecc: "M", quiet: 3, label \}\);\s*\} catch \{\s*return "";/, "a code that cannot be drawn is left out, never the card");
    assert.ok(!/innerHTML=\{(?!qrOrNone\(props\.url,)/.test(c), "nothing but the QR code is set as HTML");
  });

  test("the two actions wait for a hub that says it takes them and offers them", async () => {
    const F = await load("../../sync/src/frames");
    assert.equal(A.WEB_DEPLOY_ACTIONS_FEATURE, F.WEB_DEPLOY_ACTIONS);
    assert.match(source("deliverables/release/webDeployApi.ts"), /hasFeature\("web_deploy_release"\)/, "the product feature is asked of features.ts, its ids the hub's");
    assert.ok(!F.FEATURES.includes("feat:web_deploy_release"), "the hub's to say, never this app's hello");
    assert.ok(F.FEATURES.includes(F.WEB_DEPLOY_ACTIONS), "said in the hello, so the hub says it back");
    for (const [status, want] of [[undefined, false], [null, false], [{}, false], [{ features: [] }, false], [{ features: ["app_version"] }, false], [{ features: ["app_version", "web_deploy_actions"] }, false], [{ features: ["app_version", "feat:web_deploy_release"] }, false], [{ features: "web_deploy_actions feat:web_deploy_release" }, false], [{ features: ["app_version", "web_deploy_actions", "feat:web_deploy_release"] }, true]]) {
      globalThis.__wdStatus = status;
      assert.equal(A.hubSupportsWebDeployActions(), want, JSON.stringify(status));
    }
    delete globalThis.__wdStatus;
  });

  test("a Rust file is read up to its test module, however that is written, and past anything else kept for tests", () => {
    const shipped = "fn shipped() {}\n";
    for (const mod of [
      "#[cfg(test)]\nmod tests {",
      "#[cfg(test)]\r\nmod tests {",
      "#[cfg(all(test, unix))]\r\n#[allow(dead_code)]\r\npub(crate) mod tests {",
      "#[cfg(all(unix, test))]\n/// Its tests.\n\n// On a real disk.\npub mod tests {",
      '#[cfg(all(not(windows), test, feature = "slow"))]\nmod tests {',
      "#[cfg(all(test, not(windows)))]\nmod tests {",
    ]) assert.equal(shippedRustSource(`${shipped}${mod}\n    "said only in a test"\n}\n`), shipped, mod);
    for (const src of [
      "#[cfg(not(test))]\nmod prod {}\n",
      "#[cfg(all(unix, not(test)))]\nmod prod {}\n",
      '#[cfg(all(unix, feature = "test"))]\nmod prod {}\n',
      "#[cfg(test)]\nuse foo;\nfn shipped() {}\n",
      "#[cfg(test)]\nuse foo;\nmod prod {}\n",
      "#[cfg(test)]\n#[allow(dead_code)]\nfn helper() {}\nmod prod {}\n",
    ]) assert.equal(shippedRustSource(src), src, src);
    assert.equal(shippedRustSource(`#[cfg(test)]\nuse foo;\n${shipped}#[cfg(test)]\nmod tests {}\n`), `#[cfg(test)]\nuse foo;\n${shipped}`, "one import for tests, then shipped code, then the module");
  });

  test("each of the hub's refusals is still written as the card reads it, and a provider's words never pass for one", () => {
    const HUB = resolve(HERE, "../../../crates/hub/src/integrations");
    // Each refusal is looked for in the one file that says it to the card. Never in the two joined, nor in the whole
    // folder: other modules say some of the same words, and would hide a rewording here.
    const webDeploy = shippedRust(resolve(HUB, "web_deploy.rs"));
    const ownerSetup = shippedRust(resolve(HUB, "owner_setup.rs"));
    const OWNER_ONLY_REFUSAL = "an integration's setup is the owner's alone";
    assert.ok(A.HUB_FAULTS.length > 10);
    assert.ok(A.HUB_FAULTS.some(({ hub }) => hub === OWNER_ONLY_REFUSAL), "the card still reads the owner's-alone refusal");
    for (const command of ["WEB_DEPLOY_PROMOTE_ASK_COMMAND", "WEB_DEPLOY_ROLLBACK_COMMAND"]) assert.match(webDeploy, new RegExp(`^\\s*owner_only\\([^)\\n]*\\b${command}\\)`, "m"), `${command} is still refused by owner_setup.rs's owner_only`);
    for (const { hub, word } of A.HUB_FAULTS) {
      const [file, rust] = hub === OWNER_ONLY_REFUSAL ? ["owner_setup.rs", ownerSetup] : ["web_deploy.rs", webDeploy];
      assert.ok(rust.includes(`"${hub}`), `${file} no longer says: ${hub}`);
      const said = hub.replace(/\{[^}]*\}/g, "studio-mac");
      const want = word("Vercel");
      // As it comes: on its own, as `Rejected::Failed` is sent, and as a rollback not run.
      for (const reason of [said, `the store failed: ${said}`, `the store failed: the rollback did not go through: ${said}`]) assert.equal(A.faultOf(reason, "Vercel", "Rollback failed").word, want, reason);
      // The same words, said by the provider.
      for (const by of [`Vercel refused the rollback: ${said}`, `the store failed: Vercel refused the rollback: Error: ${said}`]) assert.equal(A.faultOf(by, "Vercel", "Rollback failed").word, "Rollback failed", by);
    }
    // The three wrappers the card strips or tells apart are the hub's own too.
    for (const says of ['"the rollback did not go through: {why}"', '"{said} refused the rollback: {why}"']) assert.ok(webDeploy.includes(says), says);
    const events = readFileSync(resolve(HUB, "../../../proto/src/event.rs"), "utf8");
    assert.match(events, /#\[error\("the store failed: \{error\}"\)\]\s*Failed \{/);
    assert.deepEqual(A.faultOf("", "Vercel", "Not raised"), { word: "No answer", reason: "" });
    assert.equal(A.faultOf("the store failed: Vercel refused the rollback: Error: 404", "Vercel", "Rollback failed").reason, "Vercel refused the rollback: Error: 404", "the store is not what failed");
  });

  test("an address is held to 2048 bytes, as the hub counts them, so its QR code always fits", async () => {
    const Q = await load("qr");
    const wide = `https://pill.dev/${"\u00e9".repeat(1100)}`;
    assert.ok(wide.length < 2048 && new TextEncoder().encode(wide).length > 2048);
    assert.equal(R.safeDeployUrl(wide), null);
    assert.equal(R.parseReleasePayload({ ...PREVIEW, url: wide }), null);
    const full = `https://pill.dev/${"a".repeat(2048 - 17)}`;
    assert.equal(full.length, 2048);
    assert.equal(R.safeDeployUrl(full), full);
    assert.match(Q.qrSvg(full, { ecc: "M", quiet: 3, label: "x" }), /^<svg/);
    assert.throws(() => Q.qrSvg("a".repeat(2400), { ecc: "M" }), RangeError, "what the card catches");
  });

  test("Compare's ledger is a table to a screen reader, its header row read", () => {
    const c = code("deliverables/release/WebDeployCard.tsx");
    const ledger = c.slice(c.indexOf("export function WebDeployDeltaLedger"));
    assert.match(ledger, /role="table"/);
    assert.match(ledger, /filter\(\(d\) => d\.key !== "warnings" \|\| warned\(\)\)/, "Warnings only when either deploy has one");
    assert.match(ledger, /<div class="wdc-dr wdc-dh" role="row">/);
    assert.equal((ledger.match(/role="columnheader"/g) ?? []).length, 3);
    assert.match(ledger, /role="rowheader"/);
    assert.equal((ledger.match(/role="cell"/g) ?? []).length, 2);
  });
});
