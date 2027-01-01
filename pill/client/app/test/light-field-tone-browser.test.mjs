// A field in focus, and a tag, on a control's tone (design/light-control-on-panel): on the running app, in Ink and Paper,
// each reads at 4.5:1 and still shows. A model chip's source; Request changes on a pull request, in focus and empty; a
// vault's credential for one lease, in focus, its verifier's chip and Show; and the vault password's field. A field in
// focus is a smaller step on a panel than on the page: each is read on both. The base's half of a pull request on an ask's
// card shows on it.
//
//   LIGHT_SHOTS=<folder> also keeps a picture of each.

import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { openApp } from "./browser.mjs";
import { HUB, cmd, rows } from "./deliverables-seed.mjs";
import { seedPrDeliverables } from "../demo/pr-deliverables.mjs";
import { CELLS, setCell } from "./ask-answer-bar-lib.mjs";
import { signInSeeded } from "./integrations-signed-in.mjs";
import { away, pointAt, tone } from "./light-control-tone-lib.mjs";
import { SONNET, seedSources, startRouter } from "./multi-source-seed.mjs";
import { PASSWORD, openLock, openVault, press, setPassword, keySaved, stock, unlockSettings, vaultApp } from "./vault-password-world.mjs";

const J = JSON.stringify;
const SHOTS = process.env.LIGHT_SHOTS ? resolve(process.env.LIGHT_SHOTS) : "";
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const cell = (name) => CELLS.find((c) => c.name === name);
const DESK = cell("desktop-page"), PHONE = cell("phone");
const q = (sel) => `document.querySelector(${J(sel)})`;
/** The app on a hub told to offer `features` by name, with `more` in its machines' environment as it starts. */
async function offering(features, more, open) {
  const had = Object.fromEntries(["PILL_DEMO_HUB_ENV", ...Object.keys(more)].map((k) => [k, process.env[k]]));
  Object.assign(process.env, { PILL_DEMO_HUB_ENV: J({ PILL_HUB_FEATURES: features }) }, more);
  try {
    return await open();
  } finally {
    for (const [k, v] of Object.entries(had)) if (v === undefined) delete process.env[k]; else process.env[k] = v;
  }
}
const eventually = async (ok, what, ms = 20_000) => {
  for (const end = Date.now() + ms; !ok(); await sleep(150)) if (Date.now() > end) throw new Error(`not in time: ${what}`);
};
const done = (out, what) => {
  assert.notEqual(out?.ok, false, `${what}: ${J(out).slice(0, 500)}`);
  return out;
};
const shot = async (app, name, mode) => {
  if (SHOTS) await app.shot(join(SHOTS, `${name}-${mode === "paper" ? "light" : "dark"}.png`));
};
/** What of a tone is short of reading: words under 4.5:1, or a fill under `least` off what it stands on. */
const short = (m, least) => [m.words >= 4.5 ? "" : `words ${m.words}`, m.off >= least ? "" : `fill ${m.off}`].filter(Boolean).join(", ");
/** Two fills' contrast. */
const ratio = (a, b) => {
  const lum = (c) => c.map((v) => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((n, v, i) => n + v * [0.2126, 0.7152, 0.0722][i], 0);
  const [x, y] = [lum(a), lum(b)].sort((m, n) => n - m);
  return Math.round(((x + 0.05) / (y + 0.05)) * 1000) / 1000;
};
/** How far two fills are apart, at their widest channel. */
const apart = (a, b) => Math.max(...a.map((v, i) => Math.abs(v - b[i])));
const blur = (app) => app.run(`(document.activeElement?.blur?.(), true)`).then(() => sleep(300));

test("a model chip's source reads on its tag", async (t) => {
  const router = await startRouter();
  t.signal.addEventListener("abort", router.close, { once: true });
  const app = await offering("multi_source_harnesses", {}, () => openApp({ width: DESK.width, height: DESK.height, hover: true, signal: t.signal }));
  const faults = [];
  try {
    const run = (name, args) => done(cmd(app.hub, name, args), name);
    await seedSources({ cmd: run, rows: (kind) => rows(app.hub, kind), synced: (ok) => eventually(ok, "pill-router's models"), url: router.url });
    run("thread.create", { project: null, title: "On OpenRouter", model: SONNET, harness: "opencode", source: "api:OpenRouter" });
    const thread = rows(app.hub, "thread").find((x) => x.title === "On OpenRouter").id;
    for (const mode of ["ink", "paper"]) {
      await setCell(app, DESK, mode);
      await app.run(`__pill.go({ project: null, screen: { kind: "thread", id: ${J(thread)} } })`);
      await app.until(`${q(".cmp .u-mp-chip-src")}?.textContent === 'OpenRouter'`, 20_000);
      await sleep(500);
      const m = await app.run(tone(q(".cmp .u-mp-chip-src")));
      console.log(`source ${mode} ${J(m)}`);
      if (short(m, 1.12)) faults.push(`${mode}: ${short(m, 1.12)}: ${J(m)}`);
      await shot(app, "source-chip-desktop", mode);
    }
    assert.deepEqual(faults, []);
  } finally {
    router.close();
    await app.close();
  }
});

test("Request changes on a pull request, in focus and empty, on an ask's page and on its card in a thread: its placeholder reads, the focus is seen, and so is its base's half on the card", async (t) => {
  const app = await offering("git_forges_pr_card", {}, () => openApp({ width: DESK.width, height: DESK.height, hover: true, signal: t.signal }));
  const faults = [];
  try {
    const w = seedPrDeliverables(app.hub);
    assert.ok(w.ask, "an ask that pins the pull request");
    // On its question's surface or on the card's panel, half the step it takes on the bare page.
    const PLACES = { page: { root: `.main.akv[data-ask="${w.ask}"]`, screen: { kind: "needs", ask: w.ask }, least: 1.07 }, card: { root: ".th .nip-inl[data-category=pull_request]:has(.fpr-changes)", screen: { kind: "thread", id: w.thread }, least: 1.07 } };
    for (const mode of ["ink", "paper"]) {
      await setCell(app, DESK, mode);
      for (const [place, { root, screen, least }] of Object.entries(PLACES)) {
        const at = `${mode} ${place}`;
        await app.run(`__pill.go(${J({ project: w.project, screen })})`);
        // A card reads its file, and so draws its actions, once it is near the screen.
        await app.until(`(() => { document.querySelector('.th .nip-inl .fpp-card')?.scrollIntoView({ block: 'center' }); return !!${q(`${root} .fpr-changes`)}; })()`, 30_000);
        await sleep(600);
        await app.run(`(() => { const s = document.querySelector(${J(root)}); s.dataset.at = 'compose'; s.querySelector('.fpr-changes').click(); return true; })()`);
        const box = q("[data-at=compose] .fpr-compose"), words = q("[data-at=compose] .fpr-compose textarea");
        await app.until(`!!${words}`, 8000);
        await sleep(200);
        await blur(app);
        const rest = await app.run(tone(box));
        await app.run(`(${box}.scrollIntoView({ block: 'center' }), ${words}.focus({ preventScroll: true }), true)`);
        await sleep(400);
        const on = await app.run(tone(box)), said = await app.run(tone(words, "::placeholder"));
        assert.equal(await app.run(`${words}.value === '' && !!${words}.placeholder && ${box}.matches(':focus-within')`), true, `${at}: empty, in focus`);
        assert.equal(await app.run(`!!${box}.closest('.u-on-panel')`), place === "card", `${at}: on a panel or on the page`);
        console.log(`request changes ${at} ${J({ rest, on, said, step: ratio(rest.face, on.face) })}`);
        if (said.words < 4.5) faults.push(`${at}: the placeholder ${said.words}`);
        if (ratio(rest.face, on.face) < least) faults.push(`${at}: the focus is not seen, ${ratio(rest.face, on.face)}: ${J({ rest, on })}`);
        if (place === "card") {
          // The pull request's own card on it: its base's half, blocked, is a tile that shows.
          const base = await app.run(tone(q("[data-at=compose] .fpp-live .fpr-cap[data-tone=blocked]>.fpr-to")));
          assert.ok(base, `${at}: a blocked pull request's base`);
          console.log(`request changes ${at} base ${J(base)}`);
          if (short(base, 1.07)) faults.push(`${at}: the base's half, ${short(base, 1.07)}`);
        }
        if (place === "card" && SHOTS) {
          // The pull request's own card whole over the box: its top just under the thread's head.
          const live = q("[data-at=compose] .fpp-live");
          const framed = await app.run(`(async () => {
            const card = ${live}, box = ${box};
            let by = card.parentElement;
            while (by && !(/auto|scroll/.test(getComputedStyle(by).overflowY) && by.scrollHeight > by.clientHeight + 1)) by = by.parentElement;
            by.scrollBy({ top: card.getBoundingClientRect().top - by.getBoundingClientRect().top - 16, behavior: 'instant' });
            await new Promise((r) => setTimeout(r, 600));
            const a = card.getBoundingClientRect(), b = box.getBoundingClientRect(), x = b.left + b.width / 2;
            const seen = (el, y) => { const at = document.elementFromPoint(x, y); return !!at && el.contains(at); };
            return { top: a.top, bottom: b.bottom, high: innerHeight, whole: seen(card, a.top + 4) && seen(box, b.bottom - 4) };
          })()`);
          if (!framed.whole) faults.push(`${at}: not whole in its picture: ${J(framed)}`);
          await shot(app, "request-changes-card-desktop", mode);
        }
      }
    }
    assert.deepEqual(faults, []);
  } finally {
    await app.close();
  }
});

/** The iOS app as the page sees it: Capacitor's global and Face ID (as ni-w4-vault-lease-shots.mjs has it). Notifications
 * are answered already: unasked, the app's one-time "Turn on notifications" sheet comes up over the page and keeps the focus. */
const IOS = `(() => {
  const plugin = { biometricsAvailable: async () => ({ kind: "face", secure: true }), biometricsAuthenticate: async () => ({ ok: true }), pushPermission: async () => ({ state: "denied" }), qrScan: async () => ({ text: null }), keyboardInset: async () => ({ height: 0 }), appUrlOpen: async () => ({ url: null }), quickAnswersTake: async () => ({ answers: [] }), getPendingShare: async () => ({ share: null }), addListener: () => ({ remove() {} }) };
  window.Capacitor = { isNativePlatform: () => true, getPlatform: () => "ios", registerPlugin: () => plugin };
})();`;
/** What a member types there: made up. */
const CREDENTIAL = ["orbit", "Lantern", "42"].join("-");

test("a vault's credential, in focus, on an ask's page and on its card: its label, its verifier's chip and Show read on it", async (t) => {
  const app = await offering("vault_lease", { PILL_STAND_IN_VAULTS: "1" }, () => openApp({ width: DESK.width, height: DESK.height, hover: true, signal: t.signal }));
  const faults = [];
  try {
    const run = (name, args) => done(cmd(app.hub, name, args), name);
    run("thread.create", { title: "DNS rotation", harness: "claude-code" });
    const thread = rows(app.hub, "thread").find((x) => x.title === "DNS rotation").id;
    const studio = rows(app.hub, "node").find((n) => !n.revoked && !n.sandbox && /studio/i.test(String(n.name)));
    run("integration.connect", { integration_id: "bitwarden", default_node: studio.id });
    run("integration.profile_add", { integration_id: "bitwarden", name: "Work", account_label: "sam@northfield.example", fields: { server: "https://vault.bitwarden.eu", client_id: "user.6f1c2a9e-4b7d-4e0a-9c3f-2d8b5e7a1f04" } });
    assert.deepEqual(signInSeeded(HUB, app.hub, (p) => p.integration_id === "bitwarden").refused, []);
    const vault = rows(app.hub, "integration_profile").find((p) => p.integration_id === "bitwarden" && p.name === "Work").id;
    const title = "Use the Cloudflare token for DNS";
    run("ask.raise", { thread, title, context: "The DNS rotation needs the Cloudflare token for one run.", parts: [{ id: "p1", kind: "secret_lease", vault_integration: "bitwarden", vault_profile: "Work", vault_profile_id: vault, item_name: "Cloudflare API token", item_ref: "Infra/Cloudflare/DNS", target_host: "api.cloudflare.com", env: "CLOUDFLARE_API_TOKEN", ttl_secs: 900, why: "Rotate the DNS records for the new release host" }] });
    const ask = rows(app.hub, "ask").find((a) => a.title === title).id;
    const PLACES = { page: { root: `.main.akv[data-ask="${ask}"]`, go: { project: null, screen: { kind: "needs", ask } } }, card: { root: `.th article.ask[aria-label="${title}"]`, go: { project: null, screen: { kind: "thread", id: thread } } } };
    // The web on a desktop, then the iOS app on a phone, which alone says how it checks (Face ID).
    for (const [what, c, verifier] of [["desktop", DESK, "session"], ["phone", PHONE, "biometric"]]) {
      if (what === "phone") await app.send("Page.addScriptToEvaluateOnNewDocument", { source: IOS });
      for (const mode of ["ink", "paper"]) {
        await setCell(app, c, mode);
        for (const [place, { root, go }] of Object.entries(PLACES)) {
          const at = `${what} ${mode} ${place}`, box = q(`${root} .nip-cred`), field = q(`${root} .nip-cred-in`), chip = q(`${root} .nip-cred-via`), eye = q(`${root} .nip-cred-eye`);
          await app.run(`__pill.go(${J(go)})`);
          await app.until(`!!${field} && ${q(`${root} .nip-sl`)}?.dataset.verifier === ${J(verifier)}`, 30_000);
          await sleep(700);
          const seen = {};
          for (const when of ["rest", "focus"]) {
            if (when === "rest") await blur(app);
            else {
              await app.run(`(() => { const f = ${field}; ${box}.scrollIntoView({ block: 'center' }); f.focus({ preventScroll: true }); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(f, ${J(CREDENTIAL)}); f.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`);
              await sleep(400);
            }
            if (when === "focus") assert.equal(await app.run(`${box}.matches(':focus-within')`), true, `${at}: in focus`);
            seen[when] = await app.run(tone(box));
            const label = await app.run(tone(q(`${root} .nip-cred-k`)));
            if (label.words < 4.5) faults.push(`${at} ${when}: the label ${label.words}`);
            if (verifier === "biometric") {
              const m = (seen[`chip ${when}`] = await app.run(tone(chip)));
              if (short(m, 1.12)) faults.push(`${at} ${when}: the chip ${short(m, 1.12)}: ${J(m)}`);
            }
          }
          if (apart(seen.rest.face, seen.focus.face) < 7) faults.push(`${at}: the focus is not seen: ${J(seen)}`);
          await shot(app, `credential-${place}-${what}`, mode);
          if (what === "desktop") {
            await pointAt(app, eye);
            const m = (seen.eye = await app.run(tone(eye)));
            if (short(m, 1.12)) faults.push(`${at}: Show pointed at, ${short(m, 1.12)}: ${J(m)}`);
            await away(app);
          }
          console.log(`credential ${at} ${J(seen)}`);
        }
      }
    }
    assert.deepEqual(faults, []);
  } finally {
    await app.close();
  }
});

test("the vault password's field in focus, on Settings' page and on a sheet: quiet words read on it, and the focus is seen", async (t) => {
  const app = await vaultApp({ width: DESK.width, height: DESK.height, hover: true, signal: t.signal });
  const faults = [];
  try {
    stock(app);
    await setPassword(app, PASSWORD);
    await keySaved(app);
    /** The field at rest and in focus, and the quiet ink on it, as a placeholder there is. */
    const read = async (at, field, least) => {
      const box = `${field}.closest('.vpf-box')`;
      await app.until(`!!${field}`, 10_000);
      await sleep(500);
      await blur(app);
      const rest = await app.run(tone(box));
      await app.run(`(${field}.focus(), true)`);
      await sleep(400);
      assert.equal(await app.run(`${box}.matches(':focus-within')`), true, `${at}: in focus`);
      const on = await app.run(tone(box));
      const quiet = await app.run(`(() => { const i = document.createElement('i'); i.id = 'quiet'; i.style.color = 'var(--u-text-2)'; ${box}.append(i); return true; })()`).then(() => app.run(tone(q("#quiet"))));
      await app.run(`(${q("#quiet")}.remove(), true)`);
      console.log(`vault ${at} ${J({ rest, on, quiet, step: ratio(rest.face, on.face) })}`);
      if (quiet.words < 4.5) faults.push(`${at}: quiet words ${quiet.words}`);
      if (ratio(rest.face, on.face) < least || on.page) faults.push(`${at}: the focus is not seen, ${ratio(rest.face, on.face)}: ${J({ rest, on })}`);
    };
    for (const mode of ["ink", "paper"]) {
      await setCell(app, DESK, mode);
      // The page was loaded again, and a vault is locked to a page just loaded.
      await openVault(app);
      await read(`${mode} page`, q("#vt-gate-pw"), 1.15);
      await unlockSettings(app);
      // Its rows stand behind the vault's gear.
      await openLock(app, true);
      await app.run(press(".vt-lock", "Change"));
      await read(`${mode} sheet`, q("#vt-lk-pw"), 1.07);
      await shot(app, "vault-password-sheet-desktop", mode);
    }
    assert.deepEqual(faults, []);
  } finally {
    await app.close();
  }
});
