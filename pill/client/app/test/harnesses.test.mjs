// Settings, Models against a real hub: each harness's one way in. Settings is
// a place (UNIFIED_SPEC 7.12): its list of areas holds no Accounts; an old
// link to Accounts lands on Models, and a sign-in link on the account's own
// page, where the sign-in goes on. Each harness's row says how it gets in. Claude Code and Codex toggle between their account and an API
// provider (`harness.set_auth`); Antigravity has its account alone, and its
// hub-run Google sign-in is finished on its page (a real button level with
// the address field; the address, or Google's bare code, pasted back).
// Signing in again signs the one account in again, never a second; a first
// sign-in is added under the provider's name, with no node. An API key is
// tried by the hub before it is kept. No removed command is ever sent, and
// no mid-dot or dash is shown.

import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createServer } from "node:http";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { openApp } from "./browser.mjs";
import { withHubEnv } from "./integrations-live-node.mjs";
import { back, backLeavesModels } from "./settings-back.mjs";

const HUB = resolve(dirname(fileURLToPath(import.meta.url)), "../../../target/release/pill-hub");
const rows = (hub, kind) => JSON.parse(execFileSync(HUB, ["get", "rows", JSON.stringify({ kind }), "--data", hub]).toString()).result.map((r) => r.row);
const settle = async (ok) => {
  for (let i = 0; i < 100 && !ok(); i++) await new Promise((r) => setTimeout(r, 100));
  return ok();
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const J = JSON.stringify;
const BAD = /[·—–]/;
const REMOVED = ["account.prioritize_unlock", "workspace.set_routing", "workspace.set_api_routing", "account.set_order", "account.set_cap"];
// Settings is a place with addresses, not a window (UNIFIED_SPEC 7.12): a page is `.us-page`, its bar's name `#us-t`.
const dialog = `document.querySelector('.us-page')`;
const title = `document.querySelector('.us-page #us-t')?.textContent.trim()`;
// A harness's row on the page Models: an installed one is one button opening its page, ending in how it gets in.
const hnRow = (label) => `[...document.querySelectorAll('.us-page ul[aria-label=Harnesses] > li button.u-row')].find((el) => el.querySelector('.u-row-n')?.textContent === ${J(label)})`;
const hnWords = (label) => `${hnRow(label)}?.querySelector('.u-set-v')?.textContent`;
const hnBad = (label) => `!!${hnRow(label)}?.querySelector('.u-set-v.fault')`;
const providerNav = (name) => `document.querySelector(${J(`.us-page ul[aria-label=Providers] > li[data-provider="${name}"] button.u-row`)})`;
const confirmBox = `document.querySelector('.pcf')`;
const seg = `document.querySelector('.us-page .hx-seg')`;
const segItem = (words) => `[...${seg}.querySelectorAll('[data-slot=segmented-control-item]')].find((b) => b.textContent.trim() === ${J(words)})`;
const panel = (name) => `document.querySelector('.us-page .acx .acx-acct[aria-label=${J(name)}]')`;
const AREAS = ["General", "Notifications", "Agents", "Models", "Skills", "Integrations", "Memory", "Vault", "Voice", "Places", "Isolated VMs", "Devices", "Updates"];
/** The list of areas: the sidebar's body on the desktop, `#/settings` itself on the phone. */
const areaNames = `(() => {
  const side = [...document.querySelectorAll('.us-side .us-side-g[role=group] .us-side-row > span:not(.us-side-n)')];
  if (side.length) return side.map((e) => e.textContent.trim());
  return [...document.querySelectorAll('.us-root .us-row-n')].map((e) => e.textContent.trim()).slice(0, ${AREAS.length});
})()`;
const button = (within, words) => `[...${within}.querySelectorAll('button')].find((b) => b.textContent.trim() === ${J(words)})`;
const field = (form, label) => `[...${form}.querySelectorAll('.stfr')].find((r) => r.querySelector('.kl')?.textContent.trim() === ${J(label)})?.querySelector('input')`;
const typeIn = (input, words) => `(() => { const e = ${input}; if (!e) return false; e.focus(); e.value = ${J(words)}; e.dispatchEvent(new InputEvent('input', { bubbles: true })); return true; })()`;

/** Every command the page sends, kept in `window.__sent` and passed on to the hub as it is. */
const RECORD = `(() => {
  if (window.__sent) return true;
  const p = __pill.the();
  window.__sent = [];
  const send = p.send.bind(p);
  p.send = (name, args, opts) => (window.__sent.push({ name, args }), send(name, args, opts));
  return true;
})()`;

async function openHarnesses(app) {
  await app.run(`window.__pill.openSystem("Harnesses")`);
  await app.until(`${title} === 'Models'`, 15_000);
  await app.until(`!!${hnRow("Claude Code")}?.querySelector('.u-set-v')`, 15_000);
}

for (const [width, height] of [[1440, 900], [390, 844]]) {
  test(`harnesses at ${width}px: the areas hold no Accounts, Accounts lands on Models and a sign-in link on its account, each row says how it gets in, a crisp Google sign-in`, async (t) => {
    // `AREAS` on any release track: a hub with no Appearance area. Its Google sign-in is the one finished by hand: a hub
    // that catches the return draws another form (oauth-capture.test.mjs).
    const app = await withHubEnv({ PILL_HUB_FEATURES: "-appearance_customization,-oauth_loopback_capture" }, () => openApp({ width, height, signal: t.signal }));
    try {
      if (width <= 600) await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
      await app.run(RECORD);
      // The list of areas (7.12, "The place"): no Accounts, no Usage; the window's nine tabs are gone.
      await app.run(`window.__pill.openSystem()`);
      await app.until(`${areaNames}.length === ${AREAS.length}`, 15_000);
      assert.deepEqual(await app.run(areaNames), AREAS);

      // An old link to Accounts opens Models.
      await app.run(`window.__pill.openSystem("Accounts", null, true)`);
      await app.until(`${title} === 'Models'`);
      await app.until(`!!${hnRow("Claude Code")}?.querySelector('.u-set-v')`, 15_000);
      // Each row: how it gets in. Claude Code's one sign-in needs signing in; Codex runs on the provider listing it,
      // which the demo switches off (demo/seed.mjs): "{provider}: Off" in the fault colour (7.12, Models; ruling 46).
      assert.equal(await app.run(hnWords("Claude Code")), "Signed out");
      assert.equal(await app.run(`!!document.querySelector('li.hx-out > .u-btn[aria-label="Sign in to Claude Code"]')`), true, "its Sign in beside it");
      assert.equal(await app.run(hnBad("Claude Code")), true);
      assert.equal(await app.run(hnWords("Codex")), "OpenRouter: Off");
      assert.equal(await app.run(hnBad("Codex")), true);
      assert.equal(await app.run(`!!document.querySelector('.us-page ul[aria-label=Providers]')`), true, "the providers on the same page");
      // No pool, no routing across accounts, nothing that is an id.
      const list = await app.run(`${dialog}.textContent`);
      assert.doesNotMatch(list, /Routing|Quota-aware|Expiry-aware|API fallback|Prioritiz|Combine|Subscriptions|google-antigravity/);
      assert.ok(!BAD.test(list), "a mid-dot or a dash on Harnesses");

      // A sign-in link (as a thread is given): the account's own page, its sign-in waiting (7.12, "Ways in").
      await app.run(`(() => { const a = document.createElement('a'); a.href = 'pill://sign-in/' + encodeURIComponent('Antigravity Ultra'); a.textContent = 'sign in'; document.body.append(a); a.click(); a.remove(); return true; })()`);
      await app.until(`location.hash === ${J(`#/settings/models/provider/${encodeURIComponent("Antigravity Ultra")}`)}`, 15_000);
      const OAUTH = `document.querySelector('.us-page form[aria-label="Finish signing in to Antigravity"]')`;
      await app.until(`!!${OAUTH}`, 15_000);
      // The harness's page holds the same sign-in: Antigravity has its account or an API provider, a toggle, on its account.
      await back(app, "Models");
      await app.until(`!!${hnRow("Antigravity")}`, 15_000);
      await app.run(`${hnRow("Antigravity")}.click()`);
      await app.until(`${title} === 'Antigravity'`, 15_000);
      await app.until(`!!${seg}`, 15_000);
      assert.equal(await app.run(`${segItem("Account")}?.getAttribute('aria-checked')`), "true", "Antigravity's toggle, on Account");
      await app.until(`!!${OAUTH}?.querySelector('.acx-open .btn')`, 15_000);
      // The harness's page names what the member signs in to, never the account's own name. (A sign-in started from
      // it then goes on on the account's own page, 7.12 "Ways in", whose name is the account's.)
      assert.equal(await app.run(title), "Antigravity");
      const harnessPage = await app.run(`${dialog}.textContent`);
      assert.ok(!BAD.test(harnessPage), "a mid-dot or a dash on Antigravity's page");
      assert.doesNotMatch(harnessPage, /Antigravity Ultra|google-antigravity/, "the account's own name is not what the member signs in to");
      const LOOKS = `(() => {
        const open = ${OAUTH}.querySelector('.acx-open');
        const fld = open.querySelector('.fld');
        const mid = (r) => r.top + r.height / 2;
        return [...open.querySelectorAll('.btn')].map((b) => {
          const s = getComputedStyle(b);
          const range = document.createRange();
          range.selectNodeContents(b);
          const words = range.getBoundingClientRect();
          const box = b.getBoundingClientRect();
          return { tag: b.tagName, words: b.textContent.trim(), underline: s.textDecorationLine, display: s.display, align: s.alignItems, height: box.height,
            textOff: Math.abs(mid(words) - mid(box)), fieldOff: Math.abs(mid(box) - mid(fld.getBoundingClientRect())), fieldHeight: fld.getBoundingClientRect().height,
            sameLine: box.top < fld.getBoundingClientRect().bottom && fld.getBoundingClientRect().top < box.bottom };
        });
      })()`;
      const looks = [];
      if (await app.run(`!${OAUTH}.querySelector('.acx-open a')`)) {
        looks.push(...(await app.run(LOOKS)));
        await app.run(`${OAUTH}.querySelector('.acx-open button').click()`);
      }
      await app.until(`!!${OAUTH}?.querySelector('.acx-open a')`, 15_000);
      looks.push(...(await app.run(LOOKS)));
      assert.ok(looks.some((b) => b.tag === "A"), J(looks));
      for (const b of looks) {
        assert.equal(b.words, "Open Google sign-in");
        assert.equal(b.underline, "none", `an underlined ${b.tag}`);
        assert.match(b.display, /flex/, `${b.tag} ${b.display}`);
        assert.equal(b.align, "center", `${b.tag} words not centred`);
        assert.ok(b.textOff <= 1.5, `${b.tag}'s words sit ${b.textOff}px off its middle`);
        if (width > 600) {
          assert.ok(b.sameLine && b.fieldOff <= 1, `${b.tag} not level with the address field: ${J(b)}`);
          assert.equal(b.height, b.fieldHeight, `${b.tag} and the field differ in height`);
        } else assert.ok(b.height >= 44, `${b.tag} under 44px on a phone`);
      }
      const page = await app.run(`${dialog}.textContent`);
      assert.ok(!BAD.test(page), "a mid-dot or a dash on the sign-in's page");
      assert.ok(await app.run(`document.scrollingElement.scrollWidth <= document.scrollingElement.clientWidth + 1`), "the page scrolls sideways");
      assert.deepEqual((await app.run(`window.__sent.map((c) => c.name)`)).filter((n) => REMOVED.includes(n)), []);
    } finally {
      await app.close();
    }
  });
}

test("Claude Code signs its one account in again; Codex goes from its API provider to its account, added under its provider's name; nothing removed is sent", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await app.run(RECORD);
    // Claude Code's page: Account chosen, a toggle of two.
    await openHarnesses(app);
    await app.run(`${hnRow("Claude Code")}.click()`);
    await app.until(`${title} === 'Claude Code'`, 15_000);
    await app.until(`${segItem("Account")}?.getAttribute('aria-checked') === 'true'`);
    assert.deepEqual(await app.run(`[...${seg}.querySelectorAll('[data-slot=segmented-control-item]')].map((b) => b.textContent.trim())`), ["Account", "API Provider"]);
    assert.equal(await app.run(`${seg}.matches('[role=radiogroup]') || !!${seg}.querySelector('[role=radiogroup]')`), true, "the toggle is a radio group");
    // A link to its sign-in opens the account's own page (7.12, "Ways in"): its one sign-in needing signing in.
    await app.run(`window.__pill.openSystem("Accounts", "Claude Max")`);
    await app.until(`location.hash === ${J(`#/settings/models/provider/${encodeURIComponent("Claude Max")}`)}`, 15_000);
    const claude = `document.querySelector('.us-page .acx .acx-acct')`;
    await app.until(`!!${claude}?.querySelector('.acx-state .u-set-v.fault')`, 15_000);
    const act = await app.run(`(() => { const b = ${claude}.querySelector('.acx-state button'); return b && { words: b.textContent.trim(), label: b.getAttribute('aria-label') }; })()`);
    assert.deepEqual(act, { words: "Sign in", label: "Sign in: Claude Code" });
    await app.run(`${claude}.querySelector('.acx-state button').click()`);
    await app.until(`window.__sent.some((c) => c.name === 'account.sign_in')`, 15_000);
    assert.deepEqual(await app.run(`window.__sent.filter((c) => c.name.startsWith('account.')).map((c) => [c.name, c.args.account ?? c.args.name])`), [["account.sign_in", "Claude Max"]], "signing in again adds nothing");
    // The sign-in goes on here: the hub's link for it lands on this page (7.12, "Ways in"), so it is let in before
    // moving on, or it would bring the member back here from Codex.
    await app.until(`!!${claude}?.querySelector('form, .acx-dev, .acx-open') || /Finish signing in|Enter code|Waiting for the code|Paste the token|Signing in/.test(${claude}?.textContent ?? '')`, 15_000);
    await sleep(500);
    assert.equal(await app.run(`location.hash`), `#/settings/models/provider/${encodeURIComponent("Claude Max")}`);
    // Back retraces the way here: to Claude Code's page the link was followed from, then to Models.
    await back(app, "Claude Code");
    await back(app, "Models");
    await app.until(`!!${hnRow("Codex")}`);

    // Codex: on its API provider; its page shows the picker on it.
    await app.run(`${hnRow("Codex")}.click()`);
    await app.until(`${title} === 'Codex'`);
    await app.until(`${segItem("API Provider")}?.getAttribute('aria-checked') === 'true'`);
    const select = `document.querySelector('.us-page .hx-api select')`;
    await app.until(`!!${select}`);
    assert.equal(await app.run(`${select}.selectedOptions[0]?.value`), "OpenRouter");
    // To its account: the hub is told, and keeps it.
    await app.run(`${segItem("Account")}.click()`);
    await app.until(`window.__sent.some((c) => c.name === 'harness.set_auth')`);
    assert.deepEqual(await app.run(`window.__sent.find((c) => c.name === 'harness.set_auth').args`), { harness: "codex", mode: "account" });
    assert.ok(await settle(() => rows(app.hub, "workspace")[0]?.routing?.harnesses?.codex?.mode === "account"), J(rows(app.hub, "workspace")[0]?.routing));
    // No sign-in yet: one press adds it under its provider's name, with no node, and starts it. Its panel is the same
    // on the harness's page and on the account's own page, where the sign-in then goes on.
    const codex = `document.querySelector('.us-page .acx .acx-acct')`;
    await app.until(`${codex}?.querySelector('.acx-state .u-set-v')?.textContent === 'Not signed in'`, 15_000);
    await app.run(`${button(`${codex}.querySelector('.acx-state')`, "Sign in")}.click()`);
    await app.until(`window.__sent.filter((c) => c.name === 'account.sign_in').length === 2`, 15_000);
    const adds = await app.run(`window.__sent.filter((c) => c.name === 'account.add').map((c) => c.args)`);
    assert.equal(adds.length, 1);
    assert.deepEqual([adds[0].name, adds[0].provider, adds[0].kind], ["codex", "codex", "sign_in"]);
    assert.deepEqual(await app.run(`window.__sent.filter((c) => c.name === 'account.sign_in').at(-1).args`), { account: "codex" });
    assert.ok(await settle(() => rows(app.hub, "account").some((a) => a.name === "codex" && a.kind === "sign_in")));
    // The hub's link for the sign-in leaves the member on Codex's page, where they pressed Sign in: its title and its
    // Account | API Provider toggle stay, and the sign-in goes on in its panel there.
    await app.until(`!!document.querySelector('.us-page .acx-acct :is(.acx-open, .acx-dev, form)')`, 15_000).catch(async (e) => {
      const at = await app.run(`({ hash: location.hash, title: document.querySelector('.us-page #us-t')?.textContent ?? null, sent: window.__sent?.filter((c) => /^account\\./.test(c.name)).map((c) => c.name) })`);
      throw new Error(`${e.message}\n${JSON.stringify(at)}`);
    });
    await sleep(500);
    assert.equal(await app.run(`location.hash`), "#/settings/models/codex", "never taken off the harness's page");
    assert.equal(await app.run(title), "Codex");
    assert.ok(await app.run(`!!${segItem("Account")} && !!${segItem("API Provider")}`), "the toggle stays");
    await app.until(`!!${codex}`, 15_000);
    // Pressed again (Try again or Sign in): still the one account.
    await app.until(`!!${codex}?.querySelector('.acx-state button:not([disabled])') || !!${codex}?.querySelector('form, .acx-dev')`, 15_000);
    // Looked for and pressed in one go: the panel is drawn again as the sign-in moves on (the account's row coming in
    // after its link), so a button seen a moment ago may be another by the time it is pressed.
    if (await app.run(`(() => { const b = ${codex}?.querySelector('.acx-state button:not([disabled])'); if (!b) return false; b.click(); return true; })()`)) {
      await app.until(`window.__sent.filter((c) => c.name === 'account.sign_in').length === 3`, 15_000);
    }
    assert.equal(await app.run(`window.__sent.filter((c) => c.name === 'account.add').length`), 1, "a second sign-in added");
    assert.equal(rows(app.hub, "account").filter((a) => a.kind === "sign_in" && /^(codex|openai|chatgpt)$/i.test(a.provider)).length, 1);

    // Back to the provider, on Codex's page: picked from the list, sent with its name.
    await back(app, "Models");
    await app.until(`!!${hnRow("Codex")}`, 15_000);
    await app.run(`${hnRow("Codex")}.click()`);
    await app.until(`${title} === 'Codex'`, 15_000);
    await app.until(`!!${segItem("API Provider")}`, 15_000);
    await app.run(`${segItem("API Provider")}.click()`);
    await app.until(`!!${select}`);
    await app.run(`(() => { const s = ${select}; s.value = 'OpenRouter'; s.dispatchEvent(new Event('change', { bubbles: true })); })()`);
    await app.until(`window.__sent.filter((c) => c.name === 'harness.set_auth').length === 2`);
    assert.deepEqual(await app.run(`window.__sent.filter((c) => c.name === 'harness.set_auth').at(-1).args`), { harness: "codex", mode: "api", provider: "OpenRouter" });
    assert.ok(await settle(() => rows(app.hub, "workspace")[0]?.routing?.harnesses?.codex?.provider === "OpenRouter"));

    assert.deepEqual((await app.run(`window.__sent.map((c) => c.name)`)).filter((n) => REMOVED.includes(n)), [], "a removed command was sent");
    assert.ok(!BAD.test(await app.run(`${dialog}.textContent`)), "a mid-dot or a dash on Codex's page");
  } finally {
    await app.close();
  }
});

// Background auto-compact on a harness's page (Slice B), against the real hub: on by default where Pill can switch it
// (Claude Code, Codex, OpenCode), off sent as `background_compaction: "false"` on `harness.set` and kept across a
// reload, two taps at once one change, a refusal said under it with the switch back, OpenCode's Behavior with both
// switches (it and Code mode), and a page opened again drawing Behavior from the last `harness.versions` answer before
// this visit's read lands. The demo's hub is told to offer the switch by name (`PILL_HUB_FEATURES`), at whatever stage
// it is.
test("Behavior: background auto-compact is on by default on Claude Code and Codex, off is kept across a reload, two taps send one, a refusal puts it back, OpenCode has it beside Code mode, and a page opened again draws it at once", async (t) => {
  process.env.PILL_DEMO_HUB_ENV = J({ PILL_HUB_FEATURES: "background_compaction" });
  const app = await openApp({ width: 1440, height: 900, signal: t.signal }).finally(() => delete process.env.PILL_DEMO_HUB_ENV);
  const beh = `document.querySelector('.us-page .hx-beh')`;
  const sw = `${beh}?.querySelector('[role=switch]')`;
  const on = `${sw}?.getAttribute('aria-checked')`;
  const harnessRow = (name) => rows(app.hub, "harness").find((h) => h.name === name);
  const openPage = async (name, label) => {
    await app.run(`(location.hash = ${J(`#/settings/models/${name}`)}, true)`);
    await app.until(`${title} === ${J(label)}`, 15_000);
  };
  try {
    await app.run(RECORD);
    // On by default on both, with nothing said on their rows; Behavior stands between Models and Installation.
    for (const [name, label] of [["claude-code", "Claude Code"], ["codex", "Codex"]]) {
      await openPage(name, label);
      await app.until(`!!${sw}`, 15_000);
      assert.equal(await app.run(on), "true", `${label}: on by default`);
      assert.equal(harnessRow(name)?.settings?.background_compaction, undefined, `${label}: nothing said on its row`);
      assert.equal(await app.run(`${beh}.querySelector('h2')?.textContent.trim()`), "Behavior");
      assert.equal(await app.run(`${beh}.querySelector('.u-toggle-n')?.textContent.trim()`), "Background auto-compact");
      assert.equal(await app.run(`!!(${beh}.compareDocumentPosition(document.querySelector('.us-page .hx-ver')) & Node.DOCUMENT_POSITION_FOLLOWING)`), true, `${label}: Behavior before Installation`);
    }

    // Codex: two taps in one moment are one change, off, sent with the word the hub reads.
    await app.run(`(() => { const s = ${sw}; s.click(); s.click(); return true; })()`);
    await app.until(`window.__sent.some((c) => c.name === 'harness.set')`, 15_000);
    assert.ok(await settle(() => harnessRow("codex")?.settings?.background_compaction === "false"), J(harnessRow("codex")?.settings));
    await sleep(300);
    assert.deepEqual(await app.run(`window.__sent.filter((c) => c.name === 'harness.set').map((c) => c.args)`), [{ harness: "codex", settings: { background_compaction: "false" } }], "two taps, one change");
    await app.until(`${on} === 'false'`, 15_000);
    // Claude Code is left as it was.
    assert.equal(harnessRow("claude-code")?.settings?.background_compaction, undefined);

    // Kept across a reload: the page again, from the hub's row.
    await app.renew();
    await app.run(RECORD);
    await openPage("codex", "Codex");
    await app.until(`!!${sw}`, 15_000);
    assert.equal(await app.run(on), "false", "off after a reload");

    // Refused by the hub: said under the switch, in plain words, and the switch is back where the row has it.
    await app.run(`(() => {
      const p = __pill.the();
      const real = p.send.bind(p);
      window.__refuse = true;
      p.send = (name, args, opts) => {
        if (name === 'harness.set' && window.__refuse) {
          window.__sent.push({ name, args, refused: true });
          return { id: 'stub', answer: Promise.resolve({ id: 'stub', ok: false, reason: 'answered here', rejected: { why: 'invalid' } }) };
        }
        return real(name, args, opts);
      };
      return true;
    })()`);
    await app.run(`${sw}.click()`);
    await app.until(`${beh}?.querySelector('.why')?.textContent === 'Answered here'`, 15_000);
    assert.equal(await app.run(on), "false", "the switch back to the row's word");
    assert.deepEqual(await app.run(`window.__sent.filter((c) => c.name === 'harness.set').map((c) => c.args)`), [{ harness: "codex", settings: { background_compaction: "true" } }]);
    assert.equal(harnessRow("codex")?.settings?.background_compaction, "false", "a refused change changed nothing");
    await app.run(`(window.__refuse = false, true)`);

    // Opened again with `harness.versions` held unanswered: Behavior is drawn at once from the last answer, Installation
    // under it from the start (no section mounting late above it).
    await app.run(`(() => {
      const p = __pill.the();
      const read = p.read.bind(p);
      window.__held = 0;
      p.read = (name, args, ...rest) => (name === 'harness.versions' && window.__hold ? (window.__held++, new Promise(() => {})) : read(name, args, ...rest));
      window.__hold = true;
      return true;
    })()`);
    await back(app, "Models");
    await app.until(`!!${hnRow("Codex")}`, 15_000);
    await app.run(`${hnRow("Codex")}.click()`);
    await app.until(`${title} === 'Codex' && !!document.querySelector('.us-page .hx-ver')`, 15_000);
    assert.ok((await app.run(`window.__held`)) >= 1, "the page read harness.versions again");
    assert.equal(await app.run(`!!${sw}`), true, "Behavior drawn before the read answers");
    assert.equal(await app.run(on), "false");
    assert.equal(await app.run(`!!(${beh}.compareDocumentPosition(document.querySelector('.us-page .hx-ver')) & Node.DOCUMENT_POSITION_FOLLOWING)`), true);
    await app.run(`(window.__hold = false, true)`);

    // OpenCode, added: its Behavior has both switches, as the hub says Pill can switch its background auto-compact too.
    await app.run(`__pill.the().send('harness.add', { name: 'opencode', version: '1' }).answer.then((a) => a.ok)`);
    assert.ok(await settle(() => !!harnessRow("opencode") && harnessRow("opencode").state !== "available"), J(harnessRow("opencode")));
    const said = await app.run(`__pill.the().read('harness.versions', {}).then((r) => r.harnesses.find((h) => h.harness === 'opencode')?.background_compaction)`);
    assert.deepEqual(said, { supported: true, default: true });
    await openPage("opencode", "OpenCode");
    await app.until(`!!document.querySelector('.us-page .hx-ver')`, 15_000);
    await sleep(500);
    assert.deepEqual(await app.run(`[...document.querySelectorAll('.us-page .hx-beh .u-toggle-n')].map((n) => n.textContent.trim())`), ["Background auto-compact", "Code mode"], "OpenCode's Behavior");
    assert.equal(await app.run(`window.__sent.filter((c) => c.name === 'harness.set' && c.args.harness === 'opencode').length`), 0);
  } finally {
    await app.close();
  }
});

test("the toggle takes one change at a time; Sign in pressed twice at once adds one account; Sign out always asks first", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await app.run(RECORD);
    await openHarnesses(app);
    await app.run(`${hnRow("Codex")}.click()`);
    await app.until(`${title} === 'Codex'`);
    await app.until(`${segItem("API Provider")}?.getAttribute('aria-checked') === 'true'`);
    // Account, then API Provider in the same moment: the second waits on the first, so only the first is sent.
    await app.run(`(() => { ${segItem("Account")}.click(); ${segItem("API Provider")}.click(); return true; })()`);
    await app.until(`window.__sent.some((c) => c.name === 'harness.set_auth')`);
    assert.ok(await settle(() => rows(app.hub, "workspace")[0]?.routing?.harnesses?.codex?.mode === "account"));
    await sleep(300);
    assert.deepEqual(await app.run(`window.__sent.filter((c) => c.name === 'harness.set_auth').map((c) => c.args.mode)`), ["account"]);
    await app.until(`${segItem("Account")}?.getAttribute('aria-checked') === 'true'`);

    // Sign in pressed twice in one moment: one account added, under its provider's name.
    const codex = `document.querySelector('.us-page .acx .acx-acct')`;
    await app.until(`${codex}?.querySelector('.acx-state .u-set-v')?.textContent === 'Not signed in'`, 15_000);
    await app.run(`(() => { const b = ${button(`${codex}.querySelector('.acx-state')`, "Sign in")}; b.click(); b.click(); return true; })()`);
    await app.until(`window.__sent.some((c) => c.name === 'account.sign_in')`, 15_000);
    await sleep(500);
    assert.equal(await app.run(`window.__sent.filter((c) => c.name === 'account.add').length`), 1, "two accounts added");
    assert.equal(await app.run(`window.__sent.filter((c) => c.name === 'account.sign_in').length`), 1);
    assert.ok(await settle(() => rows(app.hub, "account").some((a) => a.name === "codex")));

    // A first sign-in still waiting offers Cancel, never Sign out (nothing to sign out of yet). The member stays on
    // Codex's page, where they pressed Sign in, and its panel goes on with the sign-in there.
    await app.until(`!!document.querySelector('.us-page .acx-acct :is(.acx-open, .acx-dev, form)')`, 15_000).catch(async (e) => {
      const at = await app.run(`({ hash: location.hash, title: document.querySelector('.us-page #us-t')?.textContent ?? null, sent: window.__sent?.filter((c) => /^account\\./.test(c.name)).map((c) => c.name) })`);
      throw new Error(`${e.message}\n${JSON.stringify(at)}`);
    });
    await sleep(500);
    assert.equal(await app.run(`location.hash`), "#/settings/models/codex", "never taken off the harness's page");
    assert.ok(await app.run(`!!${segItem("Account")} && !!${segItem("API Provider")}`), "the toggle stays");
    assert.ok(!(await app.run(`!!document.querySelector('.us-page .acx button[aria-label="Sign out of Codex"]')`)), "Sign out on a first sign-in still waiting");
    assert.ok(!(await app.run(`!!document.querySelector('.us-page .acx .acx-acct .acx-models')`)), "Models before it is signed in");
    // Cancel calls that first sign-in off and takes its row with it: nothing is left standing that was never signed in.
    await app.run(`${button(`document.querySelector('.us-page .acx .acx-acct')`, "Cancel")}.click()`);
    assert.ok(await settle(() => !rows(app.hub, "account").some((a) => a.name === "codex")), "a first sign-in called off leaves no row");
    assert.deepEqual(await app.run(`window.__sent.filter((c) => /^account\\.(cancel_sign_in|remove)$/.test(c.name)).map((c) => c.name)`), ["account.cancel_sign_in", "account.remove"]);
    // Still on Codex's page, back to Not signed in: never sent to the account's page nor back to Models.
    await app.until(`document.querySelector('.us-page .acx .acx-acct .acx-state .u-set-v')?.textContent === 'Not signed in'`, 15_000);
    assert.equal(await app.run(`location.hash`), "#/settings/models/codex");
    assert.equal(await app.run(title), "Codex");

    // A first sign-in that ended some other way (called off elsewhere, failed, lapsed) offers Remove, asked nothing,
    // never Sign out; Remove takes the row, and Models counts no fault for it before or after.
    const at = await app.run(`(async () => { const p = __pill.the(); const added = await p.send('account.add', { name: 'codex', provider: 'codex', kind: 'sign_in', format: 'responses', address: 'https://chatgpt.com/backend-api/codex', serves: { kind: 'any' }, models: {} }).answer; await p.send('account.sign_in', { account: 'codex' }).answer; const off = await p.send('account.cancel_sign_in', { account: 'codex' }).answer; return { added: added.rev, off: off.rev }; })()`);
    assert.ok(await settle(() => rows(app.hub, "account").some((a) => a.name === "codex" && a.state === "sign_in")));
    await app.run(`location.hash = '#/settings/models/codex'`);
    await app.until(`${title} === 'Codex' && !!document.querySelector('.us-page .acx .acx-acct')`, 15_000);
    // The page draws the row it holds, and the one removed by Cancel above looks the same as the one just added: Remove
    // acts on the new one only once the page holds it (and its sign-in called off), else the hub refuses the old one.
    await app.until(`(__pill.the().row('account', 'codex')?.rev ?? 0) >= ${at.added} && (__pill.the().row('sign_in', 'codex')?.rev ?? 0) >= ${at.off}`, 15_000);
    const remove = `document.querySelector('.us-page .acx button[aria-label="Remove sign-in: Codex"]')`;
    await app.until(`!!${remove}`, 15_000);
    assert.ok(!(await app.run(`!!document.querySelector('.us-page .acx button[aria-label="Sign out of Codex"]')`)), "Sign out on a first sign-in that ended");
    assert.equal(await app.run(`document.querySelector('.us-page .acx .acx-acct .acx-state .u-set-v')?.textContent`), "Not signed in");
    await app.run(`${remove}.click()`);
    assert.ok(await settle(() => !rows(app.hub, "account").some((a) => a.name === "codex")), "Remove takes the row");
    assert.ok(!(await app.run(`!!document.querySelector('.pcf')`)), "Remove asks nothing");
    // Still on Codex's page, Not signed in, its toggle there.
    await app.until(`document.querySelector('.us-page .acx .acx-acct .acx-state .u-set-v')?.textContent === 'Not signed in'`, 15_000);
    assert.equal(await app.run(`location.hash`), "#/settings/models/codex");
    assert.ok(await app.run(`!!${segItem("Account")} && !!${segItem("API Provider")}`));

    // Sign out asks first, with nothing running on it too, and nothing is sent until it is confirmed: Claude Code's
    // sign-in, kept with its plan, offers it.
    await app.run(`location.hash = '#/settings/models/claude-code'`);
    await app.until(`${title} === 'Claude Code'`, 15_000);
    // Its sign-in is "Claude Max", a name of its own (not its provider's): Sign in there keeps the member on Claude
    // Code's page too, its title and toggle with it, never taken to the account's page.
    const claudeAcct = `document.querySelector('.us-page .acx .acx-acct')`;
    await app.until(`!!${button(`${claudeAcct}?.querySelector('.acx-state')`, "Sign in")}`, 15_000);
    await app.run(`${button(`${claudeAcct}.querySelector('.acx-state')`, "Sign in")}.click()`);
    await app.until(`window.__sent.some((c) => c.name === 'account.sign_in' && c.args.account === 'Claude Max')`, 15_000);
    await app.until(`!!document.querySelector('.us-page .acx-acct :is(.acx-open, .acx-dev, form)')`, 15_000).catch(() => null);
    await sleep(1500);
    assert.equal(await app.run(`location.hash`), "#/settings/models/claude-code", "never taken to Claude Max's own page");
    assert.equal(await app.run(title), "Claude Code");
    assert.ok(await app.run(`!!${segItem("Account")} && !!${segItem("API Provider")}`), "the toggle stays");
    // Called off again: it was signed in before (its plan kept), so its row stays.
    const cancelClaude = button(`document.querySelector('.us-page .acx .acx-acct')`, "Cancel");
    if (await app.run(`!!${cancelClaude}`)) await app.run(`${cancelClaude}.click()`);
    assert.ok(await settle(() => rows(app.hub, "account").some((a) => a.name === "Claude Max")));
    const signOut = `document.querySelector('.us-page .acx button[aria-label="Sign out of Claude Code"]')`;
    await app.until(`!!${signOut}`, 15_000);
    await app.run(`${signOut}.click()`);
    await app.until(`!!${confirmBox}`);
    assert.equal(await app.run(`${confirmBox}.querySelector('h2').textContent`), "Sign out of Claude Code?");
    assert.match(await app.run(`${confirmBox}.textContent`), /Its sign-in and models are removed\./);
    assert.equal(await app.run(`window.__sent.filter((c) => c.name === 'account.remove' && c.args.account === 'Claude Max').length`), 0);
    await app.run(`${button(confirmBox, "Cancel")}.click()`);
    await app.until(`!${confirmBox}`);
    assert.equal(await app.run(`window.__sent.filter((c) => c.name === 'account.remove' && c.args.account === 'Claude Max').length`), 0, "signed out without asking");
    assert.ok(rows(app.hub, "account").some((a) => a.name === "Claude Max"));
    // Confirmed: gone.
    await app.run(`${signOut}.click()`);
    await app.until(`!!${confirmBox}`);
    await app.run(`${button(confirmBox, "Sign out")}.click()`);
    assert.ok(await settle(() => !rows(app.hub, "account").some((a) => a.name === "Claude Max")));
  } finally {
    await app.close();
  }
});

test("removing an API provider names the harnesses on it; such a harness is then Off, and its page says what to do", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await app.run(RECORD);
    // Codex chosen on OpenRouter.
    await app.run(`__pill.the().send('harness.set_auth', { harness: 'codex', mode: 'api', provider: 'OpenRouter' }).answer.then(() => true)`);
    assert.ok(await settle(() => rows(app.hub, "workspace")[0]?.routing?.harnesses?.codex?.provider === "OpenRouter"));
    await openHarnesses(app);
    // The provider's row opens its own page: no row unfolds in place.
    await app.until(`!!${providerNav("OpenRouter")}`, 15_000);
    assert.equal(await app.run(`document.querySelectorAll('.us-page ul[aria-label=Providers] [aria-expanded]:not(.inf)').length`), 0);
    await app.run(`${providerNav("OpenRouter")}.click()`);
    await app.until(`${title} === 'OpenRouter'`);
    await app.until(`!!${button(dialog, "Remove OpenRouter")}`, 15_000);
    await app.run(`${button(dialog, "Remove OpenRouter")}.click()`);
    await app.until(`!!${confirmBox}`);
    const listed = await app.run(`[...${confirmBox}.querySelectorAll('.stp-g')].find((g) => g.querySelector('h2')?.textContent === 'Harnesses on it')?.textContent ?? ''`);
    assert.match(listed, /Codex/, "the harnesses on it are named before it goes");
    assert.equal(await app.run(`window.__sent.filter((c) => c.name === 'api_provider.remove').length`), 0);
    await app.run(`${button(confirmBox, "Remove")}.click()`);
    assert.ok(await settle(() => !rows(app.hub, "account").some((a) => a.name === "OpenRouter")));
    // Codex stays on API, with no provider: never moved to an account.
    assert.deepEqual(rows(app.hub, "workspace")[0]?.routing?.harnesses?.codex, { mode: "api" });
    await app.until(`${title} === 'Models'`, 15_000);
    // The removed provider's page was written over: Back from Models leaves Settings, never onto the page that went to be
    // sent on to Models again (N1 of #36130). Then Models again, as the steps below read it.
    await backLeavesModels(app);
    await openHarnesses(app);
    await app.until(`${hnWords("Codex")} === 'Off'`, 15_000);
    assert.equal(await app.run(hnBad("Codex")), true);
    await app.run(`${hnRow("Codex")}.click()`);
    await app.until(`${title} === 'Codex'`);
    await app.until(`!!document.querySelector('.us-page .hx-off')`, 15_000);
    assert.equal(await app.run(`document.querySelector('.us-page .hx-off').textContent.trim()`), "No API provider is set. Choose a provider or switch to Account.");
    assert.equal(await app.run(`${segItem("API Provider")}?.getAttribute('aria-checked')`), "true");
  } finally {
    await app.close();
  }
});

test("Antigravity left on API by an older `gemini: api_only` route: its page says its provider is gone, offers its Gemini providers and its toggle, and Account sets it back", async (t) => {
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await app.run(RECORD);
    // The hub's answer as it reads a workspace row written before Wave E (`read_legacy_api`): on API, none chosen.
    // No command puts it there now, so the read is shaped so until its auth is set again.
    await app.run(`(() => {
      const p = __pill.the();
      const read = p.read.bind(p);
      p.read = (name, args, ...rest) => {
        const got = read(name, args, ...rest);
        if (name !== 'accounts.list' || window.__sent.some((c) => c.name === 'harness.set_auth' && c.args.harness === 'antigravity')) return got;
        return got.then((r) => ({ ...r, routing: { ...(r.routing ?? {}), harnesses: { ...(r.routing?.harnesses ?? {}), antigravity: { mode: 'api' } } }, harness_auth: { ...(r.harness_auth ?? {}), antigravity: { mode: 'api' } } }));
      };
      return true;
    })()`);
    await openHarnesses(app);
    await app.run(`${hnRow("Antigravity")}.click()`);
    await app.until(`${title} === 'Antigravity'`, 15_000);
    await app.until(`${segItem("API Provider")}?.getAttribute('aria-checked') === 'true'`, 15_000);
    // One notice, the API picker, and the toggle back to its account.
    assert.equal(await app.run(`document.querySelectorAll('.us-page .hx-off').length`), 1);
    assert.equal(await app.run(`document.querySelector('.us-page .hx-off').textContent.trim()`), "No API provider is set. Choose a provider or switch to Account.");
    assert.equal(await app.run(`!!document.querySelector('.us-page .hx-api')`), true, "its API picker");
    assert.equal(await app.run(`!!document.querySelector('.us-page .hx-alone')`), false);
    const page = await app.run(`${dialog}.textContent`);
    assert.ok(!BAD.test(page), "a mid-dot or a dash on Antigravity's page");
    await app.run(`${segItem("Account")}.click()`);
    await app.until(`window.__sent.some((c) => c.name === 'harness.set_auth')`, 15_000);
    assert.deepEqual(await app.run(`window.__sent.filter((c) => c.name === 'harness.set_auth').map((c) => c.args)`), [{ harness: "antigravity", mode: "account" }]);
    assert.ok(await settle(() => rows(app.hub, "workspace")[0]?.routing?.harnesses?.antigravity?.mode === "account"), "the hub has it on its account");
    // On its account: the notice is gone.
    await app.until(`!document.querySelector('.us-page .hx-off')`, 15_000);
    assert.equal(await app.run(`window.__sent.filter((c) => ${J(REMOVED)}.includes(c.name)).length`), 0);
  } finally {
    await app.close();
  }
});

test("Antigravity's Google sign-in finished on its page: the address the browser lands on, or Google's bare code, pasted back", async (t) => {
  // A hub that catches no return: one that does asks for the address only once nothing listens (oauth-capture.test.mjs).
  const app = await withHubEnv({ PILL_HUB_FEATURES: "-oauth_loopback_capture" }, () => openApp({ width: 1440, height: 900, signal: t.signal }));
  try {
    // The account's own page (Harnesses with its account: 7.12, "Ways in"), where its sign-in goes on.
    await app.run(`window.__pill.openSystem("Harnesses", "Antigravity Ultra")`);
    await app.until(`location.hash === ${J(`#/settings/models/provider/${encodeURIComponent("Antigravity Ultra")}`)}`, 15_000);
    const form = `document.querySelector('.us-page form[aria-label="Finish signing in to Antigravity"]')`;
    const address = `${form}.querySelector('.acx-open input')`;
    await app.until(`!!${form}`, 15_000);
    await app.run(`(() => {
      const p = __pill.the();
      window.__finishes = [];
      window.__stub = '';
      const real = p.send.bind(p);
      p.send = (name, args, opts) => {
        if (name === 'account.finish_sign_in') {
          window.__finishes.push(args);
          if (window.__stub) return { id: 'stub', answer: Promise.resolve({ id: 'stub', ok: false, reason: window.__stub, rejected: { why: 'invalid' } }) };
        }
        return real(name, args, opts);
      };
    })()`);
    if (!(await app.run(`!!${form}.querySelector('.acx-open a')`))) await app.run(`${form}.querySelector('.acx-open button').click()`);
    await app.until(`!!${form}?.querySelector('.acx-open a')`, 15_000);
    assert.equal(await app.run(`${form}.querySelector('.acx-open a').target`), "_blank");
    const state = new URL(await app.run(`${form}.querySelector('.acx-open a').href`)).searchParams.get("state");
    assert.ok(state, "the sign-in page carries its state");
    assert.ok(!J(rows(app.hub, "sign_in")).includes(state), "the page's address is kept in no row");
    const LANDED = `http://localhost:8085/oauth2callback?state=${state}-other&code=4/0Ab-app-test&scope=x`;
    assert.ok(await app.run(typeIn(address, LANDED)));
    await sleep(100);
    await app.run(`${form}.requestSubmit()`);
    await app.until(`(${form}?.querySelector('.why')?.textContent ?? '').includes('its state differs')`, 15_000);
    const BARE = "4/0Ab-app-test-bare";
    await app.run(`window.__stub = 'answered here'`);
    assert.ok(await app.run(typeIn(address, BARE)));
    assert.equal(await app.run(`${address}.checkValidity()`), true, "a bare code is a valid answer");
    await sleep(100);
    await app.run(`${form}.requestSubmit()`);
    await app.until(`${form}?.querySelector('.why')?.textContent === 'Answered here'`);
    assert.deepEqual(await app.run(`window.__finishes`), [
      { account: "Antigravity Ultra", pasted: LANDED },
      { account: "Antigravity Ultra", pasted: BARE },
    ]);
    await app.run(`[...${form}.querySelectorAll('button')].find((b) => b.textContent.trim() === 'Cancel').click()`);
    await app.until(`!${form}`);
  } finally {
    await app.close();
  }
});

// The client's line carries a pasted key to `api_provider.add` (`key`, kept out of the record): the hub tries it first.
test("an API key is tried by the hub before it is kept: refused adds nothing, taken adds it", async (t) => {
  // A provider of our own on this machine: it lists its models for one key and turns any other down.
  const provider = createServer((req, res) => {
    const auth = `${req.headers.authorization ?? ""} ${req.headers["x-api-key"] ?? ""}`;
    if (req.url?.startsWith("/v1/models") && auth.includes("good-key")) {
      res.writeHead(200, { "content-type": "application/json" });
      res.end(J({ object: "list", data: [{ id: "lab-model-7", object: "model" }] }));
      return;
    }
    res.writeHead(401, { "content-type": "application/json" });
    res.end(J({ error: { message: "Incorrect API key provided", type: "invalid_request_error" } }));
  });
  await new Promise((r) => provider.listen(0, "127.0.0.1", r));
  const base = `http://127.0.0.1:${provider.address().port}`;
  const app = await openApp({ width: 1440, height: 900, signal: t.signal });
  try {
    await openHarnesses(app);
    const providerRow = providerNav;
    await app.run(`${button(dialog, "Add provider")}.click()`);
    await app.until(`[...document.querySelectorAll('.us-page .acx-add li.acx-preset .u-row-n')].some((b) => b.textContent.trim() === 'Custom')`);
    await app.run(`[...document.querySelectorAll('.us-page .acx-add li.acx-preset button.u-row')].find((o) => o.querySelector('.u-row-n').textContent.trim() === 'Custom').click()`);
    const sheet = `document.querySelector('.us-page form[aria-label="Add Custom"]')`;
    await app.until(`!!${sheet}`);
    assert.equal(await app.run(`${field(sheet, "API key")}.type`), "password");
    const fill = async (key) => {
      assert.ok(await app.run(typeIn(field(sheet, "Name"), "Lab box")));
      assert.ok(await app.run(typeIn(field(sheet, "Base URL"), base)));
      assert.ok(await app.run(typeIn(field(sheet, "API key"), key)));
    };
    // No model is named on it: what the provider lists is picked from once it is added.
    assert.deepEqual(await app.run(`[...${sheet}.querySelectorAll('.stfr .kl')].map((k) => k.textContent.trim()).filter((k) => /^Model/.test(k))`), []);
    // Turned down: said plainly, the sheet stays, nothing is added.
    await fill("bad-key");
    await app.run(`${button(sheet, "Add")}.click()`);
    assert.equal(await app.until(`${sheet}?.querySelector('.why')?.textContent`, 40_000), "The provider turned this key down");
    assert.ok(!rows(app.hub, "account").some((a) => a.name === "Lab box"), "a refused key's provider is in the record");
    assert.ok(!/401|Incorrect API key|`|key_refused/.test(await app.run(`${sheet}.textContent`)), "the hub's raw words on the sheet");
    // Taken: it works, the sheet gives way to the provider's own page, and the provider is listed under API providers.
    assert.ok(await app.run(typeIn(field(sheet, "API key"), "good-key")));
    await app.run(`${button(sheet, "Add")}.click()`);
    await app.until(`location.hash === '#/settings/models/provider/Lab%20box' && ${title} === 'Lab box' && !document.querySelector('.us-page .acx-add')`, 40_000);
    await openHarnesses(app);
    await app.until(`!!${providerRow("Lab box")}`, 15_000);
    const lab = rows(app.hub, "account").find((a) => a.name === "Lab box");
    assert.equal(lab?.kind, "key");
    assert.equal(lab?.api?.preset, "custom");
    assert.deepEqual(Object.keys(lab?.models ?? {}), [], "none was named");
    const its = () => rows(app.hub, "account").find((a) => a.name === "Lab box")?.catalog?.models ?? {};
    assert.ok(await settle(() => !!its()["lab-model-7"]), "what it lists is in its catalog");
    assert.deepEqual(Object.entries(its()).map(([m, e]) => [m, e.source, e.enabled]), [["lab-model-7", "discovered", false]], "offered, off until it is picked");
    assert.ok(!J(rows(app.hub, "account")).includes("good-key"), "the key's value is in the record");
  } finally {
    await app.close();
    provider.close();
  }
});

// ---- #25863: the sheet for a machine its own installer updates ----------------------------------------------------

/**
 * Each harness's machines as the hub reads them, with how each stands (`harness_updates`) said here: Antigravity on a
 * machine whose older node says Pill's own update brings it by its old name ("Update Zeron …"), and on one where mise
 * owns it; Codex on one where Homebrew does. What the page asks is kept in `window.__asked`.
 */
const MANUAL_STUB = `(() => {
  const p = __pill.the();
  const mac = { node: 'n-mac', name: 'Studio Mac', online: true, installed: true, version: '1.2.0' };
  const box = { node: 'n-box', name: 'Build Box', online: true, installed: true, version: '1.2.0' };
  const machines = { antigravity: [mac, box], codex: [mac] };
  const says = {
    antigravity: [
      { node: 'n-mac', state: 'available', can_apply: false, installed_version: '1.2.0', latest_version: '1.3.0', manual_command: 'Update Zeron to install this release' },
      { node: 'n-box', state: 'available', can_apply: false, installed_version: '1.2.0', latest_version: '1.3.0', manual_command: 'Installed with mise: update it with \`mise upgrade\` (or change the version mise pins)' },
    ],
    codex: [{ node: 'n-mac', state: 'available', can_apply: false, installed_version: 'codex-cli 0.167.1', latest_version: '0.168.0', manual_command: 'brew upgrade codex' }],
  };
  window.__asked = [];
  const read = p.read.bind(p);
  p.read = (name, args, ...rest) => name !== 'harness.versions' ? read(name, args, ...rest) : read(name, args, ...rest).then((r) => {
    const hs = [...(r.harnesses ?? [])];
    for (const h of Object.keys(machines)) if (!hs.some((x) => String(x.harness).toLowerCase() === h)) hs.push({ harness: h });
    return { ...r, harnesses: hs.map((x) => (machines[String(x.harness).toLowerCase()] ? { ...x, nodes: machines[String(x.harness).toLowerCase()] } : x)) };
  });
  p.harnessUpdates = async (harness, action, node) => {
    window.__asked.push({ harness, action, node: node ?? null });
    return { harness, nodes: (says[harness] ?? []).filter((n) => !node || n.node === node) };
  };
  return true;
})()`;
const SHEET = `[...document.querySelectorAll('.u-sheet')].find((s) => s.querySelector('.hx-manual'))`;
const SHEET_READ = `(() => {
  const s = ${SHEET};
  if (!s) return null;
  const foot = [...s.querySelectorAll('.u-sheet-f .u-btn')].map((b) => { const r = b.getBoundingClientRect(); return { words: b.textContent.trim(), quiet: b.classList.contains('quiet'), h: r.height, l: r.left, r: r.right, b: r.bottom }; });
  return {
    title: s.querySelector('.u-sheet-h')?.textContent.trim() ?? '',
    leads: [...s.querySelectorAll('.hx-manual > p')].map((p) => p.textContent.trim()),
    code: s.querySelector('.hx-manual .u-code')?.textContent.trim() ?? null,
    copy: s.querySelector('.hx-manual .u-copy')?.getAttribute('aria-label') ?? null,
    inline: [...s.querySelectorAll('.hx-manual .hx-code')].map((c) => c.textContent),
    text: s.textContent,
    foot,
    vw: innerWidth,
    vh: innerHeight,
  };
})()`;

for (const [width, height] of [[1440, 900], [390, 844]]) {
  test(`#25863 at ${width}px: Pill's own update leads to Updates with nothing to copy and no Zeron; mise's words are words; Homebrew's command is the one block`, async (t) => {
    const app = await openApp({ width, height, signal: t.signal });
    const phone = width <= 600;
    const openRow = async (harness, label, node) => {
      await app.run(`(location.hash = ${J(`#/settings/models/${harness}`)}, true)`);
      await app.until(`${title} === ${J(label)} && !!document.querySelector('.us-page .hx-ver li[data-node=${node}] button.u-row')`, 20_000);
      await app.run(`document.querySelector('.us-page .hx-ver li[data-node=${node}] button.u-row').click()`);
      await app.until(`!!(${SHEET_READ})?.leads.length`, 10_000);
      // Read where it stands once it has risen: a phone's sheet rises from below (`u-up`, 280ms), and read mid-rise its
      // buttons stand under the screen's foot.
      await app.until(`(${SHEET})?.getAnimations({ subtree: true }).filter((a) => a.effect?.getComputedTiming().iterations !== Infinity).every((a) => a.playState !== 'running') ?? false`, 10_000);
      return app.run(SHEET_READ);
    };
    const fits = (s) => {
      for (const b of s.foot) {
        assert.ok(b.l >= -0.5 && b.r <= s.vw + 0.5 && b.b <= s.vh + 0.5, `${b.words} off screen: ${J(b)}`);
        if (phone) assert.ok(b.h >= 44, `${b.words} under 44px on a phone: ${b.h}`);
      }
    };
    try {
      if (phone) {
        await app.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 2, mobile: true });
        await app.send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
      }
      await app.run(MANUAL_STUB);

      // Antigravity on a machine whose older node says "Update Zeron to install this release": Pill's own update.
      let s = await openRow("antigravity", "Antigravity", "n-mac");
      assert.equal(s.title, "Update Antigravity on Studio Mac");
      assert.deepEqual(s.leads, ["Update Pill on Studio Mac to install this release of Antigravity."]);
      assert.equal(s.code, null, "no block to copy");
      assert.doesNotMatch(s.text, /Zeron|Run this on|its own installer/);
      assert.deepEqual(s.foot.map((b) => [b.words, b.quiet]), [["Check again", true], ["Open Updates", false]]);
      fits(s);
      await app.run(`[...(${SHEET}).querySelectorAll('.u-sheet-f .u-btn')].find((b) => b.textContent.trim() === 'Open Updates').click()`);
      await app.until(`location.hash.includes('settings/updates') && !(${SHEET})`, 10_000);

      // Antigravity where mise owns it: its words, their code in the code face, nothing to copy, Check again alone.
      s = await openRow("antigravity", "Antigravity", "n-box");
      assert.deepEqual(s.leads, ["This machine updates Antigravity with its own installer.", "Installed with mise: update it with mise upgrade (or change the version mise pins)."]);
      assert.deepEqual(s.inline, ["mise upgrade"]);
      assert.equal(s.code, null, "words are never a block to copy");
      assert.doesNotMatch(s.text, /Run this on|`/);
      assert.deepEqual(s.foot.map((b) => b.words), ["Check again"]);
      fits(s);
      // Check again asks that machine, and the sheet closes.
      await app.run(`(window.__asked.length = 0, true)`);
      await app.run(`[...(${SHEET}).querySelectorAll('.u-sheet-f .u-btn')].find((b) => b.textContent.trim() === 'Check again').click()`);
      await app.until(`!(${SHEET}) && window.__asked.some((a) => a.action === 'check' && a.node === 'n-box' && a.harness === 'antigravity')`, 10_000);

      // Codex where Homebrew owns it: the command, as said, in the one block with its Copy.
      s = await openRow("codex", "Codex", "n-mac");
      assert.deepEqual(s.leads, ["This machine updates Codex with its own installer. Run this on Studio Mac."]);
      assert.match(s.code ?? "", /brew upgrade codex/);
      assert.equal(s.copy, "Copy the command");
      assert.deepEqual(s.foot.map((b) => [b.words, b.quiet]), [["Check again", false]]);
      fits(s);
      assert.ok(await app.run(`document.scrollingElement.scrollWidth <= document.scrollingElement.clientWidth + 1`), "the page scrolls sideways");
    } finally {
      await app.close();
    }
  });
}
