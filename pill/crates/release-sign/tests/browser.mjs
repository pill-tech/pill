// The console in a real Chrome, with Chrome's own virtual security key: a key
// enrolled, a draft release checked, signed with two taps and published
// (stand-ins for gh, curl and aws), over HTTPS on the site's own name. What
// Chrome made is then checked by pill-release and by install.sh's own
// functions. Each page is also measured for overflow at a phone's, a tablet's
// and a desktop's width, dark and light, and pictured when --shots is given.
//
//   cargo build -p pill-release -p pill-release-sign
//   node crates/release-sign/tests/browser.mjs --bin target/debug [--shots <dir>]
//
// CI's rust-workspace job runs it. Needs Chrome (e2e/lib/chrome.mjs finds it: PILL_CHROME_BIN), openssl and bash.

import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { chmodSync, cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:https";
import http from "node:http";
import { tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { exceptionSaid } from "../../../client/app/test/eval-in-session.mjs";
import { findChrome, launchChrome } from "../../../e2e/lib/chrome.mjs";

const { values: opt } = parseArgs({ options: { bin: { type: "string" }, shots: { type: "string" } } });
const bin = resolve(opt.bin ?? "target/debug");
const pill = fileURLToPath(new URL("../../..", import.meta.url));
const RP = "release-sign.pill.dev";
const COMMIT = "0123456789abcdef0123456789abcdef01234567";
const PORT = 7440;
const dir = mkdtempSync(join(tmpdir(), "release-sign-browser-"));
const at = (...path) => join(dir, ...path);
const program = (path, text) => (writeFileSync(path, text), chmodSync(path, 0o755));
if (opt.shots) mkdirSync(opt.shots, { recursive: true });

for (const d of ["gh/dist", "bin", "work", "up"]) mkdirSync(at(d), { recursive: true });
const files = ["pill-v1.2.3-linux-x86_64.tar.gz", "pill-v1.2.3-linux-aarch64.tar.gz", "pill-v1.2.3-macos-universal.tar.gz", "Pill-v1.2.3-macos-universal.dmg", "Pill-v1.2.3-linux-x86_64.deb", "Pill-v1.2.3-linux-x86_64.rpm", "Pill-v1.2.3-linux-x86_64.AppImage", "pill-vm-image-v1.2.3-linux-x86_64.tar.gz", "pill-web-ui-v1.2.3.zip"];
// The disk image is large enough to be watched on its way.
const DMG = "Pill-v1.2.3-macos-universal.dmg";
for (const f of files) writeFileSync(at("gh/dist", f), f.repeat(f === DMG ? 800_000 : 40_000));
execFileSync(join(bin, "pill-release"), ["sums", "--dist", at("gh/dist")]);
const draft = (isDraft) => writeFileSync(at("gh/view"), JSON.stringify({ tagName: "v1.2.3", isDraft, isPrerelease: false, targetCommitish: COMMIT }));
draft(true);
const item = (id, title) => ({ id, title, description: "It works the way you would expect, on every device you use." });
writeFileSync(at("gh/stable.json"), JSON.stringify({ schema: 1, channel: "stable", releases: [{ version: "1.2.3", released_at: "2026-12-23", title: "Smoother updates", summary: "Updates arrive on their own and say what changed.", highlights: [item("one", "Updates on their own"), item("two", "Faster search")], sections: [{ id: "fixes", title: "Fixes & polish", items: [item("three", "Clearer errors")] }] }] }));
writeFileSync(at("gh/ota-compat.json"), JSON.stringify({ schema_version: 1, min_native_version: "1.0.0", current_native_version: "1.0.2" }));
program(at("bin/gh"), `#!/bin/sh
case "$1 $2" in
  "release view") while [ -e '${at("view-waits")}' ]; do sleep 0.05; done; case "$*" in *"--json assets") cat '${at("gh/assets")}' ;; *) cat '${at("gh/view")}' ;; esac ;;
  "auth token") echo test-token ;;
  "release upload") cp "$4" "$5" '${at("up")}/' ;;
  "release edit" | "attestation verify") ;;
  "api repos/pill-tech/pill") echo main ;;
  "api repos/pill-tech/pill/commits/"*) echo "HTTP 422" >&2; exit 1 ;;
  "api repos/pill-tech/pill/compare/${COMMIT}...refs%2Fheads%2Fmain") echo identical ;;
  "api --paginate") echo v1.2.3 ;;
  "api -H") case "$4" in *wire.rs*) cat '${join(pill, "crates/proto/src/wire.rs")}' ;; *ota-compat.json*) cat '${at("gh/ota-compat.json")}' ;; *) cat '${at("gh/stable.json")}' ;; esac ;;
  *) exit 9 ;;
esac
`);
// There is no live release. A draft's file is asked for on stdin, by its place in the draft.
program(at("bin/curl"), `#!/bin/sh
to=; last=; id=
for a; do
  case "$last" in -o) to=$a ;; -K) id=$(sed -n 's|^url = ".*/\\([0-9]*\\)"$|\\1|p') ;; esac
  last=$a
done
[ -n "$id" ] || { printf 404; exit; }
set -- '${at("gh/dist")}/'*
shift $((id - 1))
case "$1" in *.dmg)
  n=0
  while [ "$(cat '${at("download")}' 2>/dev/null)" = moves ]; do
    dd if="$1" bs=100000 skip=$n count=1 2>/dev/null >>"$to"; n=$((n+1)); sleep 0.25
  done
  while [ -e '${at("download")}' ]; do sleep 0.05; done ;;
esac
cp "$1" "$to"; printf 200
`);
const held = execFileSync("sh", ["-c", 'for f in "$1"/*; do echo "$f"; done', "sh", at("gh/dist")]).toString().trim().split("\n");
writeFileSync(at("gh/assets"), JSON.stringify({ assets: held.map((f, i) => ({ name: basename(f), size: statSync(f).size, apiUrl: `https://api.github.com/repos/pill-tech/pill/releases/assets/${i + 1}`, state: "uploaded" })) }));
// As `aws s3 cp` says how far it is: over the same line, again and again.
const aws = `#!/bin/sh
case "$3" in *.dmg) n=0; while [ -e '${at("upload")}' ]; do n=$((n+1)); printf 'Completed %s.0 KiB/23.7 MiB (0.8 MiB/s) with 1 file(s) remaining\\r' $((n*100)); sleep 0.25; done ;; esac
`;
program(at("bin/aws"), aws);

// The site: HTTPS on its own name, in front of the console's loopback port.
execFileSync("openssl", ["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1", "-subj", `/CN=${RP}`, "-addext", `subjectAltName=DNS:${RP}`, "-keyout", at("key.pem"), "-out", at("cert.pem")], { stdio: "ignore" });
const spki = execFileSync("bash", ["-c", `openssl x509 -in '${at("cert.pem")}' -pubkey -noout | openssl pkey -pubin -outform der | openssl dgst -sha256 -binary | openssl enc -base64`]).toString().trim();
const proxy = createServer({ key: readFileSync(at("key.pem")), cert: readFileSync(at("cert.pem")) }, (req, res) => {
  const up = http.request({ host: "127.0.0.1", port: PORT, path: req.url, method: req.method, headers: req.headers }, (r) => (res.writeHead(r.statusCode, r.headers), r.pipe(res)));
  up.on("error", () => res.destroy());
  req.pipe(up);
});
await new Promise((r) => proxy.listen(0, "127.0.0.1", r));

let console_ = null;
async function start(root) {
  if (console_) await new Promise((r) => (console_.once("exit", r), console_.kill()));
  writeFileSync(at("root.json"), JSON.stringify(root));
  const env = { ...process.env, PATH: `${at("bin")}:${process.env.PATH}`, R2_ENDPOINT: "https://r2.example" };
  console_ = spawn(join(bin, "pill-release-sign"), ["--bind", `127.0.0.1:${PORT}`, "--root", at("root.json"), "--work", at("work"), "--pill-release", join(bin, "pill-release")], { env, stdio: ["ignore", "inherit", "inherit"] });
  for (let i = 0; ; i++) {
    const up = await fetch(`http://127.0.0.1:${PORT}/healthz`).then((r) => r.ok, () => false);
    if (up) return;
    if (i > 100) throw new Error("the console did not start");
    await new Promise((r) => setTimeout(r, 50));
  }
}

const chrome = findChrome();
program(at("chrome"), `#!/bin/sh\nexec '${chrome}' --host-resolver-rules='MAP ${RP}:443 127.0.0.1:${proxy.address().port}' --ignore-certificate-errors-spki-list='${spki}' "$@"\n`);
const plain = JSON.parse(execFileSync(join(bin, "pill-release"), ["root", "test"]).toString()).keys[0];
const root = { schema: 1, root_version: 1, threshold: 1, keys: [{ ...plain, id: "yubikey-primary" }], revoked: [] };
let browser = null;

try {
  await start(root);
  browser = await launchChrome({ chrome: at("chrome"), tmp: dir });
  const page = await browser.newPage({ width: 834, height: 1194 });
  // What went wrong in the page, less any exception Chrome takes back.
  const faults = [];
  const thrown = new Map();
  page.cdp.on((m) => {
    exceptionSaid(faults, thrown, m);
    if (m.method === "Log.entryAdded" && m.params.entry.level === "error" && !/40[0-9]|410|ERR_INTERNET_DISCONNECTED/.test(m.params.entry.text)) faults.push({ level: "error", text: m.params.entry.text });
  });
  await page.send("Log.enable");
  await page.send("WebAuthn.enable");
  const security = (more = {}) => page.send("WebAuthn.addVirtualAuthenticator", { options: { protocol: "ctap2", transport: "usb", hasResidentKey: false, hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true, ...more } }).then((r) => r.authenticatorId);
  const go = (path) => page.navigate(`https://${RP}${path}`);
  const click = (id) => page.send("Runtime.evaluate", { expression: `document.getElementById(${JSON.stringify(id)}).click()`, userGesture: true });
  const text = (id) => page.run(`document.getElementById(${JSON.stringify(id)}).textContent`);
  const faultIn = () => page.run(`document.getElementById("fault").closest(".step")?.id`);
  const ready = (id, ms) => page.until(`!document.getElementById(${JSON.stringify(id)}).disabled`, ms);

  let looked = 0;
  const look = async (name) => {
    for (const [size, width, height] of [["phone", 390, 844], ["tablet", 834, 1194], ["tablet-wide", 1194, 834], ["desktop", 1440, 900]]) {
      for (const theme of ["dark", "light"]) {
        await page.setViewport(width, height, { mobile: width <= 1194 });
        await page.setTheme(theme);
        const seen = await page.run(`(() => {
          for (const a of document.getAnimations()) if (a instanceof CSSTransition) a.finish();
          const w = document.documentElement.clientWidth;
          const shown = [...document.querySelectorAll("body *")].filter((e) => e.getClientRects().length && !e.closest("pre"));
          const over = shown.filter((e) => { const r = e.getBoundingClientRect(); return r.right > w + 0.5 || r.left < -0.5; }).map((e) => e.outerHTML.slice(0, 80));
          const small = shown.filter((e) => e.matches("button, input, summary, a") && e.getBoundingClientRect().height < 44).map((e) => e.outerHTML.slice(0, 80));
          const wrapped = shown.filter((e) => e.matches(".chip, button, .button") && e.getBoundingClientRect().height > (e.matches(".chip") ? 28 : 44)).map((e) => e.outerHTML.slice(0, 80));
          const asks = shown.filter((e) => e.matches(".pri:not(:disabled)")).map((e) => e.textContent);
          return { w, wrapped, asks, window: innerWidth, scroll: document.documentElement.scrollWidth, over, small, ground: getComputedStyle(document.body).backgroundColor };
        })()`);
        assert.equal(seen.window, width, `${name} ${size}`);
        assert.ok(seen.scroll <= seen.w && !seen.over.length, `${name} ${size} ${theme} overflows: ${JSON.stringify(seen)}`);
        assert.deepEqual(seen.small, [], `${name} ${size}: a target under 44px`);
        assert.deepEqual(seen.wrapped, [], `${name} ${size}: a chip or a button on two lines`);
        assert.ok(seen.asks.length <= 1, `${name} ${size}: asks for more than one thing: ${seen.asks}`);
        assert.equal(seen.ground, theme === "dark" ? "rgb(18, 19, 17)" : "rgb(244, 244, 241)");
        // The bar's own movement is not among the animations above: it gets to
        // where it is said to be.
        if (opt.shots && (await page.run(`[...document.querySelectorAll(".meter")].some((e) => e.getClientRects().length)`))) await new Promise((r) => setTimeout(r, 650));
        if (opt.shots) await page.screenshot(join(opt.shots, `${name}-${size}-${theme}.png`), { fullPage: true });
        looked++;
      }
    }
    await page.setViewport(834, 1194);
  };

  // A passkey that syncs is refused, and the page can be used again.
  let key = await security({ transport: "usb", defaultBackupEligibility: true, defaultBackupState: true });
  await go("/enroll");
  await ready("register");
  // Which YubiKey it is, first: it is not asked for a touch till then.
  await click("register");
  await page.until(`!document.getElementById("fault").hidden`);
  assert.match(await text("fault"), /Name the YubiKey first/);
  await look("enroll-unnamed");
  await page.run(`document.getElementById("device").value = "Stick 2"`);
  await click("register");
  await page.until(`/^Only letters/.test(document.getElementById("fault").textContent)`);
  await page.run(`document.getElementById("device").value = "stick-2"`);
  await click("register");
  await page.until(`/passkey/.test(document.getElementById("fault").textContent)`);
  assert.match(await text("fault"), /synced passkey/);
  assert.equal(await faultIn(), "new");
  await look("enroll-refused");
  await page.send("WebAuthn.removeVirtualAuthenticator", { authenticatorId: key });

  // A security key: registered, tried, shown.
  key = await security();
  await go("/");
  await look("home");
  await go("/enroll");
  await ready("register");
  await look("enroll");
  await page.run(`document.getElementById("device").value = "stick-2"`);
  await click("register");
  await ready("test");
  await look("enroll-registered");
  await click("test");
  await page.until(`!document.getElementById("done").hidden`);
  const entry = JSON.parse(await text("entry"));
  assert.equal(entry.require_uv, true);
  assert.equal(entry.device, "stick-2");
  assert.match(entry.key, /^webauthn-es256 release-sign\.pill\.dev \S+ \S+$/);
  await look("enroll-done");

  // The root with it, as a rotation would leave it; and a release signed.
  await start({ ...root, keys: [...root.keys, entry] });
  await go("/");
  await look("home-enrolled");
  await go("/r/1.2.3");
  await look("release");
  // One published already is refused, in the step that found it out.
  draft(false);
  await click("prepare");
  await page.until(`!document.getElementById("fault").hidden`, 60_000);
  assert.match(await text("fault"), /^v1\.2\.3 is not a draft/);
  assert.equal(await faultIn(), "check");
  await look("release-failed");
  // How far it is: not known at first, then of the files on their way, one
  // of which stops coming.
  const shown = (id, part) => page.run(`(() => { const e = document.querySelector(${JSON.stringify(`#${id} ${part}`)}); return e.getClientRects().length ? e.textContent.replace(/\\u00a0/g, " ") : null; })()`);
  const bar = (id) => page.run(`document.querySelector("#${id} .meter").position`);
  const stage = () => page.run(`document.getElementById("stage").textContent`);
  const offline = (is) => page.send("Network.emulateNetworkConditions", { offline: is, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
  await page.send("Network.enable");
  draft(true);
  writeFileSync(at("download"), "moves");
  await click("prepare");
  await page.until(`document.querySelector("#checking code").textContent === ${JSON.stringify(DMG)} && document.querySelector("#checking .metrics").textContent.includes("left")`, 30_000);
  assert.equal(await shown("checking", ".phase b"), "Downloading files");
  assert.equal(await text("checking-count"), "3/5");
  assert.match(await shown("checking", ".metrics"), /^9 \/ 10 files\d+\.\d \/ \d+\.\d MB[\d.]+ [KM]B\/s~\d+[sm] left$/);
  assert.equal(await shown("checking", ".file code"), DMG);
  assert.equal(await shown("checking", ".stalled"), null);
  assert.match(await stage(), /^Checking · \d+%$/);
  const before = await bar("checking");
  assert.ok(before > 0 && before < 1, `${before}`);
  await look("release-checking-download");
  // The page asks how far it is now and then: the views above can be quicker.
  await page.until(`document.querySelector("#checking .meter").position > ${before}`, 10_000);
  // With no network it says so, in the step that runs alone, and goes on after.
  await offline(true);
  await page.until(`!document.querySelector("#checking .stalled").hidden`);
  assert.equal(await shown("checking", ".stalled"), "Reconnecting");
  assert.equal(await shown("checking", ".pace"), null);
  assert.equal(await page.run(`document.querySelector("#publishing .stalled").textContent`), "");
  await look("release-reconnecting");
  await offline(false);
  await page.until(`document.querySelector("#checking .stalled").hidden`);
  assert.match(await shown("checking", ".pace"), /left$/);
  writeFileSync(at("download"), "stops");
  await page.until(`!document.querySelector("#checking .stalled").hidden`, 45_000);
  assert.match(await shown("checking", ".stalled"), /^Stalled · \d+s$/);
  assert.doesNotMatch(await shown("checking", ".metrics"), /left|\/s/);
  await look("release-checking-stalled");
  // Another check begun elsewhere ends this one: how far it was is not left.
  await page.run(`fetch("/api/release/1.2.3/prepare", { method: "POST", headers: { "Content-Type": "application/json" }, body: "{}" }).then((r) => r.ok)`);
  await page.until(`!document.getElementById("fault").hidden`);
  assert.match(await text("fault"), /start again/);
  assert.equal(await page.run(`document.getElementById("stage").getClientRects().length`), 0);
  assert.equal(await shown("checking", ".phase b"), null);
  assert.equal(await page.run(`document.body.innerText.includes("%")`), false);
  await look("release-gone");
  rmSync(at("download"));
  await click("prepare");
  await page.until(`document.getElementById("stage").getClientRects().length > 0`);
  await ready("sign-manifest", 60_000);
  assert.equal(await shown("checking", ".phase b"), null);
  assert.equal(await stage(), "Ready to sign");
  // A tablet that loses the network while it checks finds it again after.
  writeFileSync(at("view-waits"), "");
  await click("prepare");
  await page.until(`!document.getElementById("checking").hidden`);
  assert.equal(await shown("checking", ".phase b"), "Checking draft");
  assert.match(await shown("checking", ".amount"), /^\d:\d\d$/);
  assert.equal(await bar("checking"), -1, "not known how far");
  assert.equal(await stage(), "Checking");
  await look("release-checking");
  await offline(true);
  await page.until(`!document.querySelector("#checking .stalled").hidden`);
  rmSync(at("view-waits"));
  await offline(false);
  await ready("sign-manifest", 60_000);
  assert.equal(await text("oldest-app"), "1.0.0", "the commit's own");
  // An address that names an earlier one is refused, and a later one is shown and signed.
  await go("/r/1.2.3?min_native_version=0.9.0");
  await click("prepare");
  await page.until(`!document.getElementById("fault").hidden`, 60_000);
  assert.match(await text("fault"), /0\.9\.0, is below 1\.0\.0/);
  await go("/r/1.2.3?min_native_version=1.0.2");
  await click("prepare");
  await ready("sign-manifest", 60_000);
  assert.equal(await text("oldest-app"), "1.0.2");
  await look("release-checked");
  // A hash cut to fit a phone is copied whole.
  await page.cdp.send("Browser.grantPermissions", { origin: `https://${RP}`, permissions: ["clipboardReadWrite", "clipboardSanitizedWrite"] });
  await page.send("Emulation.setFocusEmulationEnabled", { enabled: true });
  await page.setViewport(390, 844);
  assert.equal(await page.run(`(() => { const head = document.querySelector("#commit > span"); return head.scrollWidth > head.clientWidth; })()`), true, "cut");
  await page.send("Runtime.evaluate", { expression: `document.querySelector("#facts [data-copy]").click()`, userGesture: true });
  await page.until(`document.querySelector("#facts [data-copy]").classList.contains("copied")`);
  assert.equal(await page.run(`navigator.clipboard.readText()`), COMMIT);
  await page.setViewport(834, 1194);
  await page.run(`document.querySelectorAll("details").forEach((d) => (d.open = true))`);
  assert.equal(await page.run(`document.querySelector("#notes .notes").innerText.includes("Fixes & polish")`), true);
  await look("release-evidence");
  await page.run(`document.querySelectorAll("details").forEach((d) => (d.open = false))`);
  await click("sign-manifest");
  await ready("sign-whats-new");
  await look("release-half-signed");
  await click("sign-whats-new");
  await ready("dry");
  await click("dry");
  await page.until(`!document.getElementById("plan").hidden`);
  await look("release-signed");
  // A publication that fails says so in its own step, with where the signed
  // files are; the release is then checked, signed and published again.
  program(at("bin/aws"), "#!/bin/sh\necho 'upload refused' >&2\nexit 1\n");
  await click("go");
  await page.until(`document.getElementById("stage").textContent === "Failed"`, 60_000);
  assert.match(await text("fault"), /Signed files kept in /);
  assert.equal(await faultIn(), "publish");
  await look("release-publish-failed");
  program(at("bin/aws"), aws);
  await click("prepare");
  await ready("sign-manifest", 60_000);
  assert.equal(await page.run(`document.getElementById("fault").hidden`), true);
  await click("sign-manifest");
  await ready("sign-whats-new");
  await click("sign-whats-new");
  await ready("go");
  writeFileSync(at("upload"), "");
  await click("go");
  await page.until(`document.querySelector("#publishing code").textContent === ${JSON.stringify(DMG)} && document.querySelector("#publishing .metrics").textContent.includes("left")`, 60_000);
  assert.equal(await shown("publishing", ".phase b"), "Uploading files");
  assert.equal(await text("publishing-count"), "2/2");
  assert.match(await shown("publishing", ".metrics"), /^5 \/ \d+ steps\d+\.\d \/ \d+\.\d MB[\d.]+ [KM]B\/s~\d+[sm] left$/);
  assert.equal(await shown("publishing", ".file code"), DMG);
  assert.match(await stage(), /^Publishing · \d+%$/);
  await look("release-publishing");
  rmSync(at("upload"));
  await page.until(`document.getElementById("stage").textContent === "Published"`, 60_000);
  await look("release-published");
  assert.deepEqual(faults, []);

  // What Chrome made, by the two programs that check it.
  const up = at("up/manifest.json");
  execFileSync(join(bin, "pill-release"), ["verify", "--root", at("root.json"), "--manifest", up, "--sig", `${up}.sig`], { stdio: "inherit" });
  writeFileSync(at("keys"), execFileSync(join(bin, "pill-release"), ["webauthn-keys", "--root", at("root.json")]));
  const sh = readFileSync(join(pill, "scripts/install.sh"), "utf8");
  const functions = sh.slice(sh.indexOf("\nwebauthn_bytes() {"), sh.indexOf('\ncat >"$tmp/allowed_signers"'));
  writeFileSync(at("check.sh"), `set -euo pipefail\n${functions}\nwebauthn_ok "$1" "$1.sig" "$2" "$3" || exit $?\n`);
  execFileSync("bash", [at("check.sh"), up, at("keys"), at("wa")], { stdio: "inherit" });
  cpSync(up, at("edited"));
  cpSync(`${up}.sig`, at("edited.sig"));
  writeFileSync(at("edited"), " ", { flag: "a" });
  assert.throws(() => execFileSync("bash", [at("check.sh"), at("edited"), at("keys"), at("wa")], { stdio: "ignore" }));
  console.log(`browser: enrolled, signed and published; both programs take Chrome's signature; ${looked} views with no overflow`);
} finally {
  await browser?.close();
  console_?.kill();
  proxy.close();
  rmSync(dir, { recursive: true, force: true });
}
